//! Traps on RISC-V: one vector, `stvec` in direct mode, for every exception
//! and interrupt supervisor mode takes, saving a [`TrapFrame`] on the
//! interrupted kernel stack and handing it to `crate::trap::dispatch`.
//!
//! `sscratch` tells the entry where it came from: zero while the hart runs the
//! kernel, and while it runs a program the address just above the frame a
//! trap from it lands in. The entry swaps it with `sp`; a zero means the trap
//! interrupted the kernel, whose stack it keeps.
//!
//! `tp` is the kernel's per-CPU record and the program's thread pointer, so a
//! trap from user mode has to find the kernel's before it calls anything.
//! Every return to user mode leaves it in the word above the frame
//! ([`TP_SLOT`]), on the stack the next trap lands on, and the entry loads it
//! from there. The word is rewritten on every return, so a task that moved to
//! another hart while in the kernel carries that hart's record back out.

use core::arch::global_asm;
use core::mem::offset_of;

// The entry driven from a built frame, for the load's checks: check code, as
// AArch64's, read for ring 0 only where the load's checks are built.
#[cfg(ferrix_load_built = "ring0")]
pub mod drive_check;

/// The registers a trap saves, and the four CSRs that describe it.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct TrapFrame {
    /// `x0` to `x31`, by number: `x[0]` is never written, `x[2]` is the
    /// interrupted stack pointer.
    pub x: [u64; 32],
    /// Where to return to: the trapping instruction, or for a system call the
    /// one after it once the call has been served.
    pub(crate) sepc: u64,
    /// The interrupted mode's status: `SPP` and `SPIE` are what `sret` reads.
    pub(crate) sstatus: u64,
    /// Why: bit 63 set for an interrupt, the code below it.
    pub(crate) scause: u64,
    /// The faulting address or instruction, for the causes that have one.
    pub(crate) stval: u64,
}

/// Bytes of a [`TrapFrame`], as the entry sequence counts them.
const FRAME_SIZE: usize = 36 * 8;

const _: () = assert!(
    size_of::<TrapFrame>() == FRAME_SIZE && FRAME_SIZE % 16 == 0,
    "the trap frame and the save sequence in the assembly must agree, on a 16-byte stack"
);
const _: () = assert!(offset_of!(TrapFrame, sepc) == 32 * 8);

/// Bytes above a user frame, from the frame's top: the kernel's `tp`, then
/// one word that keeps the stack 16-byte aligned. `sscratch` points past both.
const TP_SLOT: usize = 16;

/// `sstatus.FS`, the floating-point unit's state: off, initial, clean or
/// dirty. Programs start it at initial; the hart marks it dirty when they
/// write a register.
pub(super) const SSTATUS_FS_INITIAL: u64 = 1 << 13;

/// `sstatus` for a program: user mode (`SPP` clear), interrupts open once
/// `sret` runs (`SPIE`), the floating-point unit on, and no supervisor access
/// to user pages (`SUM` clear), which the return path also clears.
pub(super) const USER_SSTATUS: u64 = super::cpu::SSTATUS_SPIE | SSTATUS_FS_INITIAL;

impl TrapFrame {
    /// Where the trapping instruction is.
    pub(crate) const fn instruction_pointer(&self) -> u64 {
        self.sepc
    }

    /// True if the trap came from user mode.
    pub(crate) const fn came_from_user(&self) -> bool {
        self.sstatus & super::cpu::SSTATUS_SPP == 0
    }

    /// True if the cause is an interrupt rather than an exception.
    const fn is_interrupt(&self) -> bool {
        self.scause >> 63 != 0
    }

    /// The cause's code, without the interrupt bit.
    const fn code(&self) -> u64 {
        self.scause & !(1 << 63)
    }
}

/// Exception codes (the privileged specification's table 22).
const ILLEGAL_INSTRUCTION: u64 = 2;
/// `ebreak`.
const BREAKPOINT: u64 = 3;
/// An `ecall` from user mode.
const ECALL_FROM_USER: u64 = 8;
/// A fetch through a missing or forbidding entry.
const INSTRUCTION_PAGE_FAULT: u64 = 12;
/// A load through one.
pub(super) const LOAD_PAGE_FAULT: u64 = 13;
/// A store through one.
pub(super) const STORE_PAGE_FAULT: u64 = 15;

/// Interrupt codes.
pub(crate) const INTERRUPT_SOFTWARE: u64 = 1;
/// The supervisor timer.
pub(crate) const INTERRUPT_TIMER: u64 = 5;
/// The external interrupt controller (the PLIC or APLIC).
pub(crate) const INTERRUPT_EXTERNAL: u64 = 9;

/// The interrupt numbers this port gives the timer and the IPI in the
/// kernel's one number space, above any controller's lines.
pub(crate) const TIMER_IRQ: u32 = 1024 + INTERRUPT_TIMER as u32;
/// The software interrupt, which another hart raises through the SBI.
pub(crate) const IPI_IRQ: u32 = 1024 + INTERRUPT_SOFTWARE as u32;

/// The generic trap path's reading of `frame`.
pub(crate) fn classify(frame: &TrapFrame) -> crate::trap::Trap {
    use crate::trap::{PageFault, Trap};
    if frame.is_interrupt() {
        return match frame.code() {
            INTERRUPT_TIMER => Trap::Interrupt(TIMER_IRQ),
            INTERRUPT_SOFTWARE => Trap::Interrupt(IPI_IRQ),
            // The controller's own number is read when the interrupt is
            // served (`service_interrupts`); this one only says it is the
            // controller's.
            INTERRUPT_EXTERNAL => Trap::Interrupt(0),
            code => Trap::Fault {
                name: "an interrupt this port does not enable",
                code: frame.scause | code,
            },
        };
    }
    let page_fault = |write, execute| {
        Trap::PageFault(PageFault {
            address: frame.stval,
            write,
            execute,
            user: frame.came_from_user(),
            // The cause does not say whether an entry existed; the fault
            // path walks the tables to find out.
            present: false,
        })
    };
    match frame.code() {
        INSTRUCTION_PAGE_FAULT => page_fault(false, true),
        LOAD_PAGE_FAULT => page_fault(false, false),
        STORE_PAGE_FAULT => page_fault(true, false),
        BREAKPOINT => Trap::Breakpoint,
        ILLEGAL_INSTRUCTION => Trap::IllegalInstruction,
        ECALL_FROM_USER => Trap::SystemCall,
        code => Trap::Fault {
            name: exception_name(code),
            code,
        },
    }
}

/// The specification's name for exception `code`.
const fn exception_name(code: u64) -> &'static str {
    match code {
        0 => "instruction address misaligned",
        1 => "instruction access fault",
        4 => "load address misaligned",
        5 => "load access fault",
        6 => "store address misaligned",
        7 => "store access fault",
        9 => "environment call from supervisor mode",
        _ => "an exception this port does not name",
    }
}

/// The architecture's own code for the trap, for a report: `scause`.
pub(crate) const fn exception_code(frame: &TrapFrame) -> u64 {
    frame.scause
}

/// Print what the kernel knows about a trap it cannot handle.
pub(crate) fn report_trap(frame: &TrapFrame) {
    crate::console::println!(
        "  trap     scause {:#x} sepc {:#x} stval {:#x} sstatus {:#x} from {}",
        frame.scause,
        frame.sepc,
        frame.stval,
        frame.sstatus,
        if frame.came_from_user() {
            "user"
        } else {
            "kernel"
        }
    );
    for (row, registers) in frame.x.chunks(4).enumerate() {
        crate::console::println!(
            "  x{:<2}     {:#018x} {:#018x} {:#018x} {:#018x}",
            row * 4,
            registers[0],
            registers[1],
            registers[2],
            registers[3]
        );
    }
}

/// The signal Linux raises for a trap a program's own instruction took and
/// nothing resolved, as `(signal, si_code, si_addr)`: a page fault `SIGSEGV`
/// at the address, a misaligned access `SIGBUS`, an access fault `SIGSEGV`,
/// an `ebreak` `SIGTRAP`, and an illegal instruction or anything else
/// `SIGILL` at the instruction (`arch/riscv/kernel/traps.c`).
pub(crate) fn fault_signal(frame: &TrapFrame, trap: &crate::trap::Trap) -> (u32, i32, u64) {
    use crate::trap::Trap;
    use ferrix_linux_abi::types::{SIGBUS, SIGILL, SIGSEGV, SIGTRAP};

    /// `SIGSEGV`: nothing mapped at the address.
    const SEGV_MAPERR: i32 = 1;
    /// `SIGSEGV`: mapped, and the access refused.
    const SEGV_ACCERR: i32 = 2;
    /// `SIGBUS`: a misaligned address.
    const BUS_ADRALN: i32 = 1;
    /// `SIGILL`: an illegal opcode.
    const ILL_ILLOPC: i32 = 1;
    /// `SIGILL`: an illegal trap.
    const ILL_ILLTRP: i32 = 4;
    /// `SIGTRAP`: a breakpoint.
    const TRAP_BRKPT: i32 = 1;

    /// Exception codes: a misaligned fetch, load and store.
    const MISALIGNED: [u64; 3] = [0, 4, 6];
    /// Exception codes: an access fault on a fetch, load and store.
    const ACCESS_FAULT: [u64; 3] = [1, 5, 7];

    match trap {
        Trap::PageFault(fault) if fault.present => (SIGSEGV, SEGV_ACCERR, fault.address),
        Trap::PageFault(fault) => (SIGSEGV, SEGV_MAPERR, fault.address),
        Trap::Breakpoint => (SIGTRAP, TRAP_BRKPT, frame.sepc),
        Trap::IllegalInstruction => (SIGILL, ILL_ILLOPC, frame.sepc),
        _ if MISALIGNED.contains(&frame.code()) => (SIGBUS, BUS_ADRALN, frame.stval),
        _ if ACCESS_FAULT.contains(&frame.code()) => (SIGSEGV, SEGV_ACCERR, frame.stval),
        _ => (SIGILL, ILL_ILLTRP, frame.sepc),
    }
}

/// Step `sepc` past the `ebreak` a breakpoint trapped on: two bytes for the
/// compressed form, four for the full one.
pub(crate) const fn advance_past_breakpoint(frame: &mut TrapFrame) {
    // `stval` holds the instruction where the hart reports it; a compressed
    // `c.ebreak` is 0x9002.
    frame.sepc += if frame.stval & 0xFFFF == 0x9002 { 2 } else { 4 };
}

// CHECKS-ONLY: object/exception_check.rs, stages_check.rs; home: in crate
/// Trap into the kernel's own breakpoint handler.
pub fn breakpoint() {
    // SAFETY: (PROBE) `ebreak` takes the breakpoint exception, which the
    // handler steps past and returns from.
    unsafe { core::arch::asm!("ebreak", options(nomem, nostack)) };
}

/// Serve a system call made from user mode with `ecall`.
///
/// The number is in `a7`, the arguments in `a0` to `a5`, and the result goes
/// back in `a0`, with any further words in `a1` to `a3`. `sepc` points at the
/// `ecall` itself, so it is stepped past before the call is served: a restart
/// steps it back (`UserContext::rewind_syscall`), as Linux does.
///
/// Interrupts are open while the call is served, as on the other ports: a
/// call may block.
///
/// # Errors
///
/// A system call from supervisor mode, which is a kernel bug.
pub fn system_call(frame: &mut TrapFrame) -> Result<(), &'static str> {
    use crate::trap::system_call as dispatch;

    if !frame.came_from_user() {
        return Err("a system call from supervisor mode");
    }
    // Past the `ecall` first: a context restricted mode saves resumes after
    // it, and a copy's exit steps it back.
    frame.sepc += 4;
    if let Some(answered) = super::restricted::on_system_call(frame) {
        return answered;
    }
    let restricted = crate::sched::running_restricted();
    let args = call_of(frame);

    // The registered filter looks at the call first, before `rt_sigreturn`
    // is answered below (`docs/SECCOMP.md` §3.3).
    let outcome = match (!restricted)
        .then(|| crate::trap::filter_system_call(&args))
        .flatten()
    {
        Some(outcome) => outcome,
        None => {
            if let Some(ferrix_linux_abi::nr::Syscall::RtSigreturn) =
                super::restricted::decoded_unless_bare(args.number)
            {
                sigreturn(frame);
                return Ok(());
            }
            // Read in place: a copy is 36 loads and stores at every call.
            let regs = UserRegs::of(frame);
            super::enable_interrupts();
            let outcome = dispatch(&args, Some(regs));
            super::disable_interrupts();
            outcome
        }
    };
    if restricted && super::restricted::call_copy_exit(frame, args.number, &outcome) {
        return Ok(());
    }
    answer(frame, outcome);
    Ok(())
}

/// The call a program's `ecall` makes: its number in `a7`, its words in
/// `a0` to `a5`.
fn call_of(frame: &TrapFrame) -> crate::trap::SyscallArgs {
    let x = &frame.x;
    crate::trap::SyscallArgs {
        abi: crate::trap::Abi::Native,
        number: x[17] as usize,
        args: [x[10], x[11], x[12], x[13], x[14], x[15]],
        ip: frame.sepc,
    }
}

/// `rt_sigreturn`, which replaces the whole frame, `a0` included, and so has
/// no return value to write.
fn sigreturn(frame: &mut TrapFrame) {
    let mut context = super::signal::UserContext::from_trap(frame);
    super::enable_interrupts();
    if let Some(path) = crate::trap::return_path() {
        (path.sigreturn)(&mut context, true);
    }
    super::disable_interrupts();
    context.store_trap(frame);
}

/// Write `outcome` into the frame the program resumes from.
fn answer(frame: &mut TrapFrame, outcome: crate::trap::Outcome) {
    use crate::trap::Outcome;
    match outcome {
        Outcome::Return(value) => frame.x[10] = value as u64,
        Outcome::ReturnWords { value, words } => {
            frame.x[10..14].copy_from_slice(&[value as u64, words[0], words[1], words[2]]);
        }
        // `execve`: the registers belong to a program that no longer exists,
        // so they are replaced rather than returned into.
        Outcome::Enter { entry, stack, .. } => {
            frame.x = [0; 32];
            frame.x[2] = stack;
            frame.sepc = entry;
            frame.sstatus = USER_SSTATUS;
        }
    }
}

/// A thread's registers, as the kernel keeps them for a program: the whole
/// trap frame, `tp` included.
#[derive(Debug, Clone, Copy, Default)]
#[repr(transparent)]
pub struct UserRegs(pub(super) TrapFrame);

impl UserRegs {
    /// The registers `frame` holds, in place.
    const fn of(frame: &TrapFrame) -> &UserRegs {
        // SAFETY: (KMEM) `UserRegs` is `repr(transparent)` over a `TrapFrame`.
        unsafe { &*core::ptr::from_ref(frame).cast::<UserRegs>() }
    }

    /// The registers a child starts with: its parent's, returning zero.
    pub const fn for_child(&self) -> UserRegs {
        let mut child = self.0;
        child.x[10] = 0;
        UserRegs(child)
    }

    /// Start the thread on `stack`.
    pub const fn set_stack(&mut self, state: &mut super::UserState, stack: u64) {
        let _ = state;
        self.0.x[2] = stack;
    }

    /// The thread's stack pointer.
    pub const fn stack_pointer(&self) -> u64 {
        self.0.x[2]
    }
}

unsafe extern "C" {
    /// Copy `frame` onto the running stack and return to user mode with it.
    fn ferrix_resume_user(frame: *const TrapFrame) -> !;
}

/// Enter user mode for the first time, at `entry` on `stack`, with `argument`
/// in `a0` and every other register zero. Does not return.
///
/// # Safety
///
/// (CONTEXT) Must be called by a user task, on its own kernel stack, with its
/// address space installed; `entry` and `stack` must be addresses inside
/// that space.
pub unsafe fn enter_user(entry: u64, stack: u64, argument: u64, abi: crate::trap::Abi) -> ! {
    // One mode of user code on this architecture.
    let _ = abi;
    let mut frame = TrapFrame {
        sepc: entry,
        sstatus: USER_SSTATUS,
        ..TrapFrame::default()
    };
    frame.x[2] = stack;
    frame.x[10] = argument;
    // SAFETY: (CONTEXT) the caller's guarantee is the assembly's contract.
    unsafe { ferrix_resume_user(&raw const frame) }
}

/// Return to user mode with `regs`, a frame a system call from this address
/// space saved. Does not return. A thread pointer `clone` gave the thread
/// (`CLONE_SETTLS`) is applied here, since on this architecture `tp` is one
/// of the frame's registers.
///
/// # Safety
///
/// (CONTEXT) Must be called by a user task with its address space installed
/// and its user state loaded, on its own kernel stack.
pub unsafe fn resume_user(regs: &UserRegs) -> ! {
    let mut frame = regs.0;
    // SAFETY: (SHARED) the running task's own record, with interrupts masked.
    let given = unsafe {
        super::disable_interrupts();
        crate::sched::with_own_user_state(super::UserState::take_thread_pointer)
    };
    if let Some(Some(pointer)) = given {
        frame.x[4] = pointer;
    }
    // SAFETY: (CONTEXT) the caller's guarantee is the assembly's contract.
    unsafe { ferrix_resume_user(&raw const frame) }
}

global_asm!(
    r#"
    .section .text.trap, "ax"
    .balign 4
    .globl ferrix_trap_vector
ferrix_trap_vector:
    // sscratch is zero in the kernel, and in a program the top of the frame
    // a trap lands in plus the kernel-tp slot above it.
    csrrw sp, sscratch, sp
    bnez  sp, 1f
    // From the kernel: the stack was the kernel's, now in sscratch, and tp
    // is already the kernel's.
    csrr  sp, sscratch
    addi  sp, sp, -{frame}
    sd    x4,  4*8(sp)
    j     2f
1:
    // From a program: its tp into the frame, the kernel's from the slot.
    addi  sp, sp, -{frame_and_slot}
    sd    x4,  4*8(sp)
    ld    x4,  {frame}(sp)
2:
    sd    x1,  1*8(sp)
    sd    x3,  3*8(sp)
    sd    x5,  5*8(sp)
    sd    x6,  6*8(sp)
    sd    x7,  7*8(sp)
    sd    x8,  8*8(sp)
    sd    x9,  9*8(sp)
    sd    x10, 10*8(sp)
    sd    x11, 11*8(sp)
    sd    x12, 12*8(sp)
    sd    x13, 13*8(sp)
    sd    x14, 14*8(sp)
    sd    x15, 15*8(sp)
    sd    x16, 16*8(sp)
    sd    x17, 17*8(sp)
    sd    x18, 18*8(sp)
    sd    x19, 19*8(sp)
    sd    x20, 20*8(sp)
    sd    x21, 21*8(sp)
    sd    x22, 22*8(sp)
    sd    x23, 23*8(sp)
    sd    x24, 24*8(sp)
    sd    x25, 25*8(sp)
    sd    x26, 26*8(sp)
    sd    x27, 27*8(sp)
    sd    x28, 28*8(sp)
    sd    x29, 29*8(sp)
    sd    x30, 30*8(sp)
    sd    x31, 31*8(sp)
    // The interrupted stack pointer, and sscratch back to zero: the kernel's.
    csrrw t0, sscratch, zero
    sd    t0, 2*8(sp)
    csrr  t0, sepc
    sd    t0, 32*8(sp)
    csrr  t0, sstatus
    sd    t0, 33*8(sp)
    csrr  t0, scause
    sd    t0, 34*8(sp)
    csrr  t0, stval
    sd    t0, 35*8(sp)
    // A frame record for the backtrace: the interrupted pc as the return.
    mv    a0, sp
    call  ferrix_trap_entry

    .globl ferrix_trap_restore
ferrix_trap_restore:
    ld    t0, 32*8(sp)
    csrw  sepc, t0
    ld    t0, 33*8(sp)
    andi  t1, t0, {spp}
    bnez  t1, 3f
    // Back to a program: no supervisor access to its pages, this hart's
    // record in the slot, and sscratch past it for the next trap.
    li    t1, {sum}
    not   t1, t1
    and   t0, t0, t1
    sd    x4,  {frame}(sp)
    addi  t1, sp, {frame_and_slot}
    csrw  sscratch, t1
    j     5f
3:
    // Back to the kernel: tp stays this hart's record. The frame's is the
    // record of the hart the trap was taken on, and a task switched out
    // under the trap may be resumed on another.
    sd    x4,  4*8(sp)
5:
    csrw  sstatus, t0
    ld    x1,  1*8(sp)
    ld    x3,  3*8(sp)
    ld    x4,  4*8(sp)
    ld    x5,  5*8(sp)
    ld    x6,  6*8(sp)
    ld    x7,  7*8(sp)
    ld    x8,  8*8(sp)
    ld    x9,  9*8(sp)
    ld    x10, 10*8(sp)
    ld    x11, 11*8(sp)
    ld    x12, 12*8(sp)
    ld    x13, 13*8(sp)
    ld    x14, 14*8(sp)
    ld    x15, 15*8(sp)
    ld    x16, 16*8(sp)
    ld    x17, 17*8(sp)
    ld    x18, 18*8(sp)
    ld    x19, 19*8(sp)
    ld    x20, 20*8(sp)
    ld    x21, 21*8(sp)
    ld    x22, 22*8(sp)
    ld    x23, 23*8(sp)
    ld    x24, 24*8(sp)
    ld    x25, 25*8(sp)
    ld    x26, 26*8(sp)
    ld    x27, 27*8(sp)
    ld    x28, 28*8(sp)
    ld    x29, 29*8(sp)
    ld    x30, 30*8(sp)
    ld    x31, 31*8(sp)
    ld    x2,  2*8(sp)
    sret

// void ferrix_resume_user(const TrapFrame *frame): interrupts masked, the
// frame copied below the running stack with room for the slot above it, and
// out through the restore above. Never returns.
    .globl ferrix_resume_user
ferrix_resume_user:
    csrci sstatus, {sie}
    andi  sp, sp, -16
    addi  sp, sp, -{frame_and_slot}
    mv    t0, sp
    addi  t1, a0, {frame}
4:
    ld    t2, 0(a0)
    sd    t2, 0(t0)
    addi  a0, a0, 8
    addi  t0, t0, 8
    bltu  a0, t1, 4b
    j     ferrix_trap_restore
"#,
    frame = const FRAME_SIZE,
    frame_and_slot = const FRAME_SIZE + TP_SLOT,
    spp = const super::cpu::SSTATUS_SPP,
    sum = const super::cpu::SSTATUS_SUM,
    sie = const super::cpu::SSTATUS_SIE,
);

unsafe extern "C" {
    /// The vector above.
    fn ferrix_trap_vector();
}

/// Where the save sequence hands over. Not called from Rust: the `call` in
/// the assembly above is its only caller.
#[unsafe(no_mangle)]
extern "C" fn ferrix_trap_entry(frame: &mut TrapFrame) {
    crate::trap::dispatch(frame);
}

/// Point `stvec` at the vector, in direct mode, with `sscratch` zero: this
/// hart runs the kernel. Programs may read `time` (`scounteren.TM`), as
/// Linux lets them, and no other counter.
///
/// # Safety
///
/// (ENTRY) the vector's code is mapped executable for as long as traps can be
/// taken, which the kernel's text is.
pub(crate) unsafe fn init() {
    let vector = ferrix_trap_vector as *const () as usize as u64;
    // SAFETY: (ENTRY) the caller's contract; direct mode is the low two bits
    // clear, which the vector's alignment gives.
    unsafe {
        core::arch::asm!(
            "csrw sscratch, zero",
            "csrw stvec, {}",
            "csrw scounteren, {}",
            in(reg) vector,
            in(reg) 2_u64,
            options(nostack, preserves_flags),
        );
    }
}
