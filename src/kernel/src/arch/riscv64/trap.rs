//! Traps on RISC-V: one vector, `stvec` in direct mode, for every exception
//! and interrupt supervisor mode takes, saving a [`TrapFrame`] on the
//! interrupted kernel stack and handing it to `crate::trap::dispatch`.
//!
//! `sscratch` tells the entry where it came from: zero while the hart runs the
//! kernel, the kernel stack's top while it runs a program. The entry swaps it
//! with `sp`; a zero means the trap interrupted the kernel, whose stack it
//! keeps. Programs do not run on this port yet (`docs/riscv64.md`), so every
//! user path below says so and stops.

use core::arch::global_asm;
use core::mem::offset_of;

/// The registers a trap saves, and the four CSRs that describe it.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct TrapFrame {
    /// `x0` to `x31`, by number: `x[0]` is never written, `x[2]` is the
    /// interrupted stack pointer.
    pub x: [u64; 32],
    /// Where to return to: the trapping instruction, or for a system call the
    /// one after it once the call has been served.
    pub sepc: u64,
    /// The interrupted mode's status: `SPP` and `SPIE` are what `sret` reads.
    pub sstatus: u64,
    /// Why: bit 63 set for an interrupt, the code below it.
    pub scause: u64,
    /// The faulting address or instruction, for the causes that have one.
    pub stval: u64,
}

/// Bytes of a [`TrapFrame`], as the entry sequence counts them.
const FRAME_SIZE: usize = 36 * 8;

const _: () = assert!(
    size_of::<TrapFrame>() == FRAME_SIZE && FRAME_SIZE % 16 == 0,
    "the trap frame and the save sequence in the assembly must agree, on a 16-byte stack"
);
const _: () = assert!(offset_of!(TrapFrame, sepc) == 32 * 8);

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
const LOAD_PAGE_FAULT: u64 = 13;
/// A store through one.
const STORE_PAGE_FAULT: u64 = 15;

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

/// The signal a user fault becomes: not reached until programs run here.
pub(crate) fn fault_signal(_frame: &TrapFrame, _trap: &crate::trap::Trap) -> (u32, i32, u64) {
    super::not_yet("a user fault's signal")
}

/// Step `sepc` past the `ebreak` a breakpoint trapped on: two bytes for the
/// compressed form, four for the full one.
pub(crate) const fn advance_past_breakpoint(frame: &mut TrapFrame) {
    // `stval` holds the instruction where the hart reports it; a compressed
    // `c.ebreak` is 0x9002.
    frame.sepc += if frame.stval & 0xFFFF == 0x9002 { 2 } else { 4 };
}

/// Trap into the kernel's own breakpoint handler.
pub fn breakpoint() {
    // SAFETY: (TRAP) `ebreak` takes the breakpoint exception, which the
    // handler steps past and returns from.
    unsafe { core::arch::asm!("ebreak", options(nomem, nostack)) };
}

/// Serve a system call: not reached until programs run here.
pub fn system_call(_frame: &mut TrapFrame) -> Result<(), &'static str> {
    Err("system calls are not served on RISC-V yet")
}

/// A thread's registers, as the kernel keeps them for a program.
#[derive(Debug, Clone, Copy, Default)]
pub struct UserRegs(pub(super) TrapFrame);

impl UserRegs {
    /// The registers a child starts with: its parent's, returning zero.
    pub const fn for_child(&self) -> UserRegs {
        let mut child = self.0;
        child.x[10] = 0;
        UserRegs(child)
    }

    /// Start the thread on `stack`.
    pub fn set_stack(&mut self, _state: &mut super::UserState, stack: u64) {
        self.0.x[2] = stack;
    }

    /// The thread's stack pointer.
    pub const fn stack_pointer(&self) -> u64 {
        self.0.x[2]
    }
}

/// Enter user mode: not on this port yet.
///
/// # Safety
///
/// (USER) as the other architectures'.
pub unsafe fn enter_user(_entry: u64, _stack: u64, _argument: u64, _abi: crate::trap::Abi) -> ! {
    super::not_yet("entering user mode")
}

/// Return to user mode with `regs`: not on this port yet.
///
/// # Safety
///
/// (USER) as the other architectures'.
pub unsafe fn resume_user(_regs: &UserRegs) -> ! {
    super::not_yet("returning to user mode")
}

global_asm!(
    r#"
    .section .text.trap, "ax"
    .balign 4
    .globl ferrix_trap_vector
ferrix_trap_vector:
    // sscratch is zero in the kernel and the kernel stack's top in a program.
    csrrw sp, sscratch, sp
    bnez  sp, 1f
    // From the kernel: the stack was the kernel's, now in sscratch.
    csrr  sp, sscratch
1:
    addi  sp, sp, -{frame}
    sd    x1,  1*8(sp)
    sd    x3,  3*8(sp)
    sd    x4,  4*8(sp)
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

    ld    t0, 32*8(sp)
    csrw  sepc, t0
    ld    t0, 33*8(sp)
    csrw  sstatus, t0
    // Back to a program: sscratch is this stack's top for its next trap.
    andi  t0, t0, {spp}
    bnez  t0, 2f
    addi  t0, sp, {frame}
    csrw  sscratch, t0
2:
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
"#,
    frame = const FRAME_SIZE,
    spp = const super::cpu::SSTATUS_SPP,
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
/// hart runs the kernel.
///
/// # Safety
///
/// (TRAP) the vector's code is mapped executable for as long as traps can be
/// taken, which the kernel's text is.
pub(crate) unsafe fn init() {
    let vector = ferrix_trap_vector as *const () as usize as u64;
    // SAFETY: (TRAP) the caller's contract; direct mode is the low two bits
    // clear, which the vector's alignment gives.
    unsafe {
        core::arch::asm!(
            "csrw sscratch, zero",
            "csrw stvec, {}",
            in(reg) vector,
            options(nostack, preserves_flags),
        );
    }
}
