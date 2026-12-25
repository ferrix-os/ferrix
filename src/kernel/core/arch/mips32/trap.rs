//! Exceptions: the vector page, the frame an entry saves, and what each
//! exception means.
//!
//! # Why the entry is in two halves
//!
//! A kernel stack is translated memory, and the processor has no walker. A
//! store to a stack page the translation buffer does not hold is itself an
//! exception, and while `Status.EXL` is set a second exception does not record
//! where the first one was. So the entry touches nothing translated while
//! `EXL` is set: it saves what tells of the exception, and the registers it
//! needs itself, in the vector page, which `kseg0` reaches without
//! translation, clears `EXL` with interrupts still masked, and only then
//! stores everything to the stack, where a miss is refilled like any other.
//! The return does the same backwards. All of that code runs from the
//! vector page too, since an instruction fetch can miss as well.
//!
//! One save area is enough: between the first store to it and the last load
//! from it only a translation miss can happen, and the refill code uses `k0`
//! and `k1` alone. A fault that is not a plain miss there is a kernel stack
//! that is not mapped, an overflow, and goes to a stack of its own.

use core::arch::global_asm;
use core::mem::offset_of;

use ferrix_paging::mips32::{KERNEL_ROOT, MISS, REFILL, USER_ROOT, VECTORS};

use super::cpu;

/// The interrupted program's registers, as the entry stores them.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct TrapFrame {
    /// `$0` to `$31`; `$0`, `$26` and `$27` are not saved.
    pub r: [u32; 32],
    /// The multiplier's upper word.
    pub(crate) hi: u32,
    /// The multiplier's lower word.
    pub(crate) lo: u32,
    /// Where it was, or the branch before it if `CAUSE_BD` is set.
    pub(crate) epc: u32,
    /// `Status` as the exception found it, `EXL` set.
    pub(crate) status: u32,
    /// `Cause`.
    pub(crate) cause: u32,
    /// The address that faulted, for those that have one.
    pub(crate) bad: u32,
    /// One if this is a fault of the entry's own, on the kernel stack.
    pub(crate) overflow: u32,
    /// Keeps the frame a multiple of eight.
    pub(crate) reserved: u32,
}

/// Bytes in a [`TrapFrame`].
const FRAME: usize = 40 * 4;
/// A frame and the four words the calling convention gives a callee above it.
const FRAME_AND_HOME: usize = FRAME + 16;
/// Offset in the vector page of the save area.
const SAVE: usize = 0xF00;

const _: () = assert!(
    size_of::<TrapFrame>() == FRAME
        && offset_of!(TrapFrame, hi) == 32 * 4
        && offset_of!(TrapFrame, epc) == 34 * 4
        && offset_of!(TrapFrame, overflow) == 38 * 4
        && SAVE + FRAME <= 0x1000,
    "the trap frame and the save sequence must agree, inside the vector page"
);

/// `Cause.BD`: the instruction was in a branch's delay slot.
const CAUSE_BD: u32 = 1 << 31;

/// `Status` for a program: user mode, interrupts in, no floating point.
pub(super) const USER_STATUS: u32 = cpu::STATUS_IE | cpu::STATUS_EXL | cpu::STATUS_UM;

impl TrapFrame {
    /// Where the program was.
    pub(crate) const fn instruction_pointer(&self) -> u64 {
        self.epc as u64
    }

    /// Whether the exception came from user mode.
    pub(crate) const fn came_from_user(&self) -> bool {
        self.status & cpu::STATUS_UM != 0
    }

    /// `Cause.ExcCode`.
    const fn code(&self) -> u32 {
        (self.cause >> 2) & 0x1F
    }
}

const INTERRUPT: u32 = 0;
const MODIFIED: u32 = 1;
const MISS_LOAD: u32 = 2;
const MISS_STORE: u32 = 3;
const ADDRESS_LOAD: u32 = 4;
const ADDRESS_STORE: u32 = 5;
const SYSCALL: u32 = 8;
const BREAK: u32 = 9;
const RESERVED_INSTRUCTION: u32 = 10;

global_asm!(
    r#"
    .section .text.vectors, "ax"
    .set push
    .set noreorder
    .set noat
    .balign 4096
    .globl ferrix_vectors
ferrix_vectors:
    # 0x000: the refill code, copied from ferrix_paging::mips32::REFILL.
    .org  0x180
    # A translation the buffer holds as invalid may be a neighbour's leftover
    # rather than a hole. Drop it, and look at the tables themselves.
    mfc0  $27, $13
    ext   $26, $27, 2, 5
    addiu $26, $26, -2
    sltiu $26, $26, 2
    beqz  $26, ferrix_save
    nop
    tlbp
    ehb
    mfc0  $26, $0
    bltz  $26, ferrix_save
    sll   $26, $26, 13
    lui   $27, 0x8000
    addu  $26, $26, $27
    mtc0  $26, $10
    mtc0  $0, $2
    mtc0  $0, $3
    ehb
    tlbwi
    ehb
    mtc0  $0, $10
    b     ferrix_look
    mfc0  $27, $8
    .org  {miss}
    b     ferrix_save
    nop
ferrix_look:
    lui   $26, 0x8000
    bltz  $27, 1f
    nop
    b     2f
    lw    $26, {user_root}($26)
1:  lw    $26, {kernel_root}($26)
2:  ext   $27, $27, 30, 2
    sll   $27, $27, 3
    addu  $26, $26, $27
    lw    $26, 0($26)
    mfc0  $27, $8
    beqz  $26, ferrix_save
    ext   $27, $27, 21, 9
    sll   $27, $27, 3
    addu  $26, $26, $27
    lw    $26, 0($26)
    mfc0  $27, $8
    beqz  $26, ferrix_save
    ext   $27, $27, 12, 9
    sll   $27, $27, 3
    addu  $26, $26, $27
    lw    $26, 0($26)
    andi  $26, $26, 2
    beqz  $26, ferrix_save
    nop
    eret

ferrix_save:
    # Only what the next steps need goes through the save area.
    lui   $26, 0x8000
    sw    $8, {save}+8*4($26)
    sw    $9, {save}+9*4($26)
    sw    $10, {save}+10*4($26)
    sw    $11, {save}+11*4($26)
    sw    $29, {save}+29*4($26)
    mfc0  $9, $14
    mfc0  $10, $12
    mfc0  $8, $13
    mfc0  $11, $8
    sw    $9, {save}+34*4($26)
    sw    $10, {save}+35*4($26)
    sw    $8, {save}+36*4($26)
    sw    $11, {save}+37*4($26)
    # A fault in this page is the entry's or the return's own.
    srl   $9, $9, 12
    li    $8, 0x80000
    beq   $9, $8, 3f
    li    $11, 1
    andi  $8, $10, {um}
    beqz  $8, 4f
    li    $11, 0
    b     4f
    lw    $29, {kernel_stack}($26)
3:  lw    $29, {emergency}($26)
4:  sw    $11, {save}+38*4($26)
    addiu $29, $29, -{frame_and_home}
    addiu $8, $26, {save}
    # Out of the exception, interrupts masked, in kernel mode. From here a
    # store to the stack may miss, and the refill takes $26 and $27.
    srl   $10, $10, 5
    sll   $10, $10, 5
    mtc0  $10, $12
    ehb
    sw    $0, 16+0*4($29)
    sw    $1, 16+1*4($29)
    sw    $2, 16+2*4($29)
    sw    $3, 16+3*4($29)
    sw    $4, 16+4*4($29)
    sw    $5, 16+5*4($29)
    sw    $6, 16+6*4($29)
    sw    $7, 16+7*4($29)
    sw    $12, 16+12*4($29)
    sw    $13, 16+13*4($29)
    sw    $14, 16+14*4($29)
    sw    $15, 16+15*4($29)
    sw    $16, 16+16*4($29)
    sw    $17, 16+17*4($29)
    sw    $18, 16+18*4($29)
    sw    $19, 16+19*4($29)
    sw    $20, 16+20*4($29)
    sw    $21, 16+21*4($29)
    sw    $22, 16+22*4($29)
    sw    $23, 16+23*4($29)
    sw    $24, 16+24*4($29)
    sw    $25, 16+25*4($29)
    sw    $0, 16+26*4($29)
    sw    $0, 16+27*4($29)
    sw    $28, 16+28*4($29)
    sw    $30, 16+30*4($29)
    sw    $31, 16+31*4($29)
    mfhi  $9
    mflo  $10
    sw    $9, 16+32*4($29)
    sw    $10, 16+33*4($29)
    lw    $9, 8*4($8)
    lw    $10, 9*4($8)
    lw    $11, 10*4($8)
    lw    $12, 11*4($8)
    lw    $13, 29*4($8)
    sw    $9, 16+8*4($29)
    sw    $10, 16+9*4($29)
    sw    $11, 16+10*4($29)
    sw    $12, 16+11*4($29)
    sw    $13, 16+29*4($29)
    lw    $9, 34*4($8)
    lw    $10, 35*4($8)
    lw    $11, 36*4($8)
    lw    $12, 37*4($8)
    lw    $13, 38*4($8)
    sw    $9, 16+34*4($29)
    sw    $10, 16+35*4($29)
    sw    $11, 16+36*4($29)
    sw    $12, 16+37*4($29)
    sw    $13, 16+38*4($29)
    sw    $0, 16+39*4($29)
    lui   $25, %hi(ferrix_trap_entry)
    addiu $25, $25, %lo(ferrix_trap_entry)
    move  $30, $0
    jalr  $25
    addiu $4, $29, 16

    # sp is sixteen below the frame to return through.
    .globl ferrix_restore
ferrix_restore:
    di
    ehb
    # While a load from the stack may still miss, all but the five registers
    # used here go back directly, and those five through the save area.
    lui   $8, 0x8000
    lw    $9, 16+8*4($29)
    lw    $10, 16+9*4($29)
    lw    $11, 16+10*4($29)
    sw    $9, {save}+8*4($8)
    sw    $10, {save}+9*4($8)
    sw    $11, {save}+10*4($8)
    lw    $9, 16+11*4($29)
    lw    $10, 16+29*4($29)
    lw    $11, 16+34*4($29)
    sw    $9, {save}+11*4($8)
    sw    $10, {save}+29*4($8)
    sw    $11, {save}+34*4($8)
    lw    $9, 16+32*4($29)
    lw    $10, 16+33*4($29)
    lw    $11, 16+35*4($29)
    mthi  $9
    mtlo  $10
    lw    $1, 16+1*4($29)
    lw    $2, 16+2*4($29)
    lw    $3, 16+3*4($29)
    lw    $4, 16+4*4($29)
    lw    $5, 16+5*4($29)
    lw    $6, 16+6*4($29)
    lw    $7, 16+7*4($29)
    lw    $12, 16+12*4($29)
    lw    $13, 16+13*4($29)
    lw    $14, 16+14*4($29)
    lw    $15, 16+15*4($29)
    lw    $16, 16+16*4($29)
    lw    $17, 16+17*4($29)
    lw    $18, 16+18*4($29)
    lw    $19, 16+19*4($29)
    lw    $20, 16+20*4($29)
    lw    $21, 16+21*4($29)
    lw    $22, 16+22*4($29)
    lw    $23, 16+23*4($29)
    lw    $24, 16+24*4($29)
    lw    $25, 16+25*4($29)
    lw    $28, 16+28*4($29)
    lw    $30, 16+30*4($29)
    lw    $31, 16+31*4($29)
    andi  $9, $11, {um}
    beqz  $9, 7f
    addiu $10, $29, {frame_and_home}
    sw    $10, {kernel_stack}($8)
    # Status.IM is the kernel's now, not the frame's then.
7:  li    $9, ~{im}
    and   $11, $11, $9
    lw    $9, {lines}($8)
    or    $11, $11, $9
    ori   $11, $11, {exl}
    mtc0  $11, $12
    ehb
    lui   $26, 0x8000
    lw    $8, {save}+34*4($26)
    lw    $9, {save}+9*4($26)
    lw    $10, {save}+10*4($26)
    lw    $11, {save}+11*4($26)
    lw    $29, {save}+29*4($26)
    mtc0  $8, $14
    lw    $8, {save}+8*4($26)
    ehb
    eret

    # flush_all(pairs), flush_pair(address): nothing here is translated.
    .globl ferrix_flush_all
ferrix_flush_all:
    lui   $8, 0x8000
    mtc0  $0, $2
    mtc0  $0, $3
8:  addiu $4, $4, -1
    sll   $9, $4, 13
    addu  $9, $9, $8
    mtc0  $9, $10
    mtc0  $4, $0
    ehb
    bnez  $4, 8b
    tlbwi
    ehb
    mtc0  $0, $10
    jr    $31
    ehb
    .globl ferrix_flush_pair
ferrix_flush_pair:
    mtc0  $4, $10
    ehb
    tlbp
    ehb
    mfc0  $9, $0
    bltz  $9, 9f
    lui   $8, 0x8000
    sll   $9, $9, 13
    addu  $9, $9, $8
    mtc0  $9, $10
    mtc0  $0, $2
    mtc0  $0, $3
    ehb
    tlbwi
    ehb
9:  mtc0  $0, $10
    jr    $31
    ehb
    .globl ferrix_vectors_end
ferrix_vectors_end:
    .org  0xE00
    .set pop
"#,
    miss = const MISS,
    user_root = const USER_ROOT,
    kernel_root = const KERNEL_ROOT,
    save = const SAVE,
    frame_and_home = const FRAME_AND_HOME,
    kernel_stack = const cpu::KERNEL_STACK,
    emergency = const cpu::EMERGENCY,
    lines = const cpu::LINES,
    um = const cpu::STATUS_UM,
    exl = const cpu::STATUS_EXL,
    im = const cpu::STATUS_IM,
);

unsafe extern "C" {
    static ferrix_vectors: [u8; 0];
    static ferrix_vectors_end: [u8; 0];
    static ferrix_restore: [u8; 0];
    static ferrix_flush_all: [u8; 0];
    static ferrix_flush_pair: [u8; 0];
}

/// Where in the installed page the code linked at `symbol` is.
fn installed(symbol: *const [u8; 0]) -> usize {
    symbol.addr() - (&raw const ferrix_vectors).addr() + VECTORS as usize
}

/// Drop all `pairs` pairs of the translation buffer. With interrupts masked.
pub(super) fn flush_all(pairs: u32) {
    let at = installed(&raw const ferrix_flush_all);
    // SAFETY: (TRANSLATE) `init` put the routine there; it takes one word, keeps
    // the calling convention, and touches no memory.
    let flush = unsafe { core::mem::transmute::<usize, extern "C" fn(u32)>(at) };
    flush(pairs);
}

/// Drop the pair translating `address`, a pair's first. With interrupts masked.
pub(super) fn flush_pair(address: u32) {
    let at = installed(&raw const ferrix_flush_pair);
    // SAFETY: (TRANSLATE) as `flush_all`.
    let flush = unsafe { core::mem::transmute::<usize, extern "C" fn(u32)>(at) };
    flush(address);
}

/// The stack an overflow is reported on.
#[repr(C, align(16))]
struct Emergency(core::cell::UnsafeCell<[u8; 16 * 1024]>);

// SAFETY: (ENTRY) only the entry code reaches it, once: the report never returns.
unsafe impl Sync for Emergency {}

static EMERGENCY_STACK: Emergency = Emergency(core::cell::UnsafeCell::new([0; 16 * 1024]));

/// Put the entry code into the vector page and let exceptions through it.
///
/// # Safety
///
/// (ENTRY) Once, on the boot processor, with interrupts masked, before
/// anything faults deliberately. The loader left the kernel's root in the
/// page, and its own refill code, which is the same code.
pub(crate) unsafe fn init() {
    let code = (&raw const ferrix_vectors).cast::<u32>();
    let words = ((&raw const ferrix_vectors_end).addr() - code.addr()) / 4;
    let page = VECTORS as usize as *mut u32;
    for index in 0..words {
        let word = match REFILL.get(index) {
            Some(&word) => word,
            // SAFETY: (ENTRY) `index` is inside the linked page.
            None => unsafe { code.add(index).read() },
        };
        // SAFETY: (ENTRY) the page is the kernel's, and the code ends below
        // its data words.
        unsafe { page.add(index).write_volatile(word) };
    }
    cpu::sync_instructions(u64::from(VECTORS), 0x1000);
    let emergency = EMERGENCY_STACK.0.get().addr() + size_of::<Emergency>();
    // SAFETY: (ENTRY) each word is what the entry code expects there.
    unsafe {
        cpu::write_slot(cpu::EMERGENCY, emergency as u32);
        cpu::write_slot(cpu::KERNEL_STACK, emergency as u32);
        cpu::write_slot(cpu::LINES, 0);
        cpu::write_cpu_local(0);
    }
}

/// Every exception that is not a plain translation miss.
#[unsafe(no_mangle)]
extern "C" fn ferrix_trap_entry(frame: &mut TrapFrame) {
    if frame.overflow != 0 {
        crate::trap::fatal(
            frame,
            "kernel stack overflow: the entry could not store to the stack",
            &crate::panic::catalog::KERNEL_STACK_OVERFLOW,
        );
    }
    super::idle::step_over_wait(frame);
    crate::trap::dispatch(frame);
}

/// What the exception was.
pub(crate) fn classify(frame: &TrapFrame) -> crate::trap::Trap {
    use crate::trap::{PageFault, Trap};
    let page_fault = |write: bool, present: bool| {
        Trap::PageFault(PageFault {
            address: u64::from(frame.bad),
            write,
            execute: !write && !present && frame.bad == frame.fetched(),
            user: frame.came_from_user(),
            present,
        })
    };
    match frame.code() {
        INTERRUPT => Trap::Interrupt(0),
        MODIFIED => page_fault(true, true),
        MISS_LOAD => page_fault(false, false),
        MISS_STORE => page_fault(true, false),
        SYSCALL => Trap::SystemCall,
        BREAK => Trap::Breakpoint,
        RESERVED_INSTRUCTION => Trap::IllegalInstruction,
        code => Trap::Fault {
            name: name(code),
            code: u64::from(code),
        },
    }
}

impl TrapFrame {
    /// The address of the instruction that raised the exception.
    const fn fetched(&self) -> u32 {
        if self.cause & CAUSE_BD != 0 {
            self.epc.wrapping_add(4)
        } else {
            self.epc
        }
    }
}

/// The architecture's names for exception codes 0 to 13.
const NAMES: [&str; 14] = [
    "interrupt",
    "store to a read-only page",
    "no translation for a load or a fetch",
    "no translation for a store",
    "address error on a load or a fetch",
    "address error on a store",
    "bus error on a fetch",
    "bus error on a load or a store",
    "system call",
    "breakpoint",
    "reserved instruction",
    "coprocessor unusable",
    "arithmetic overflow",
    "trap instruction",
];

/// The architecture's name for an exception code.
fn name(code: u32) -> &'static str {
    NAMES
        .get(code as usize)
        .copied()
        .unwrap_or("an exception this port does not name")
}

/// The code a report prints.
pub(crate) const fn exception_code(frame: &TrapFrame) -> u64 {
    frame.code() as u64
}

/// Print the frame.
pub(crate) fn report_trap(frame: &TrapFrame) {
    use crate::console::println_unlogged;
    println_unlogged!(
        "  cause    {:#010x} ({})  bad address {:#010x}",
        frame.cause,
        name(frame.code()),
        frame.bad
    );
    println_unlogged!(
        "  epc      {:#010x}  status {:#010x}  hi {:#010x}  lo {:#010x}",
        frame.epc,
        frame.status,
        frame.hi,
        frame.lo
    );
    for (row, registers) in frame.r.as_chunks::<4>().0.iter().enumerate() {
        let [a, b, c, d] = registers;
        println_unlogged!(
            "  ${:<2}      {a:#010x} {b:#010x} {c:#010x} {d:#010x}",
            row * 4
        );
    }
    println_unlogged!(
        "  from     {}",
        if frame.came_from_user() {
            "user mode"
        } else {
            "the kernel"
        }
    );
}

/// The signal a program gets for a fault nothing resolves.
pub(crate) fn fault_signal(frame: &TrapFrame, trap: &crate::trap::Trap) -> (u32, i32, u64) {
    use crate::trap::Trap;
    use ferrix_linux_abi::types::{SIGBUS, SIGILL, SIGSEGV, SIGTRAP};

    const SEGV_MAPERR: i32 = 1;
    const SEGV_ACCERR: i32 = 2;
    const BUS_ADRALN: i32 = 1;
    const ILL_ILLOPC: i32 = 1;
    const TRAP_BRKPT: i32 = 1;

    let pc = u64::from(frame.fetched());
    match trap {
        Trap::PageFault(fault) if fault.present => (SIGSEGV, SEGV_ACCERR, fault.address),
        Trap::PageFault(fault) => (SIGSEGV, SEGV_MAPERR, fault.address),
        Trap::Breakpoint => (SIGTRAP, TRAP_BRKPT, pc),
        _ if matches!(frame.code(), ADDRESS_LOAD | ADDRESS_STORE) => {
            (SIGBUS, BUS_ADRALN, u64::from(frame.bad))
        }
        _ => (SIGILL, ILL_ILLOPC, pc),
    }
}

/// Go on after a `break`.
pub(crate) const fn advance_past_breakpoint(frame: &mut TrapFrame) {
    frame.epc = frame.epc.wrapping_add(4);
}

// CHECKS-ONLY: object/exception_check.rs, stages_check.rs; home: in crate
/// Raise a breakpoint.
pub fn breakpoint() {
    // SAFETY: (PROBE) the handler steps over it.
    unsafe { core::arch::asm!("break", options(nomem, nostack)) };
}

// CHECKS-ONLY: stages_check.rs; home: in crate
/// The stage check of exceptions that arrive wherever the processor is: not
/// written for this port.
#[doc(hidden)]
pub const fn check_exception_entry() -> Result<(), &'static str> {
    Err("not written for MIPS32")
}

/// Answer a system call: the number in `v0`, six arguments in `a0` to `a3`,
/// `t0` and `t1`, and the answer in `v0`, `v1`, `a0` and `a1`. The native
/// ABI's own convention for this architecture: Linux passes the last two on
/// the stack and the error in `a3`, and is not served.
pub fn system_call(frame: &mut TrapFrame) -> Result<(), &'static str> {
    use crate::trap::{Outcome, SyscallArgs};

    if !frame.came_from_user() {
        return Err("a system call from kernel mode");
    }
    if frame.cause & CAUSE_BD != 0 {
        return Err("a system call in a branch's delay slot");
    }
    frame.epc = frame.epc.wrapping_add(4);
    let args = SyscallArgs {
        abi: crate::trap::Abi::Native,
        number: frame.r[2] as usize,
        args: [4, 5, 6, 7, 8, 9].map(|at: usize| frame.r.get(at).copied().unwrap_or(0).into()),
        ip: frame.epc.into(),
    };
    let outcome = crate::trap::filter_system_call(&args).unwrap_or_else(|| {
        let regs = UserRegs(*frame);
        super::enable_interrupts();
        let outcome = crate::trap::system_call(&args, Some(&regs));
        super::disable_interrupts();
        outcome
    });
    match outcome {
        Outcome::Return(value) => frame.r[2] = value as u32,
        Outcome::ReturnWords { value, words } => {
            frame.r[2] = value as u32;
            for (register, word) in [3, 4, 5].into_iter().zip(words) {
                if let Some(slot) = frame.r.get_mut::<usize>(register) {
                    *slot = word as u32;
                }
            }
        }
        Outcome::Enter { entry, stack, .. } => {
            frame.r = [0; 32];
            (frame.hi, frame.lo) = (0, 0);
            frame.r[29] = stack as u32;
            frame.r[25] = entry as u32;
            frame.epc = entry as u32;
            frame.status = USER_STATUS;
        }
    }
    Ok(())
}

/// A program's registers, for a copy of it to start with.
#[derive(Debug, Clone, Copy)]
#[repr(transparent)]
pub struct UserRegs(pub(super) TrapFrame);

impl UserRegs {
    /// A forked child's: the same, its call answered with zero.
    pub const fn for_child(&self) -> UserRegs {
        let mut child = self.0;
        child.r[2] = 0;
        UserRegs(child)
    }

    /// Start on another stack.
    pub const fn set_stack(&mut self, state: &mut super::UserState, stack: u64) {
        let _ = state;
        self.0.r[29] = stack as u32;
    }

    /// Its stack pointer.
    pub const fn stack_pointer(&self) -> u64 {
        self.0.r[29] as u64
    }
}

/// Enter user mode for the first time.
///
/// # Safety
///
/// (ENTRY) On the task's own kernel stack, which nothing returns to, with its
/// address space installed and `entry` and `stack` in it.
pub unsafe fn enter_user(entry: u64, stack: u64, argument: u64, abi: crate::trap::Abi) -> ! {
    let _ = abi;
    let mut frame = TrapFrame {
        epc: entry as u32,
        status: USER_STATUS,
        ..TrapFrame::default()
    };
    frame.r[4] = argument as u32;
    frame.r[25] = entry as u32;
    frame.r[29] = stack as u32;
    // SAFETY: (CONTEXT) the caller's guarantee.
    unsafe { resume(&frame) }
}

/// Go on in user mode with `regs`.
///
/// # Safety
///
/// (ENTRY) As [`enter_user`].
pub unsafe fn resume_user(regs: &UserRegs) -> ! {
    // SAFETY: (CONTEXT) the caller's guarantee.
    unsafe { resume(&regs.0) }
}

/// Return through a copy of `frame` on this stack.
///
/// # Safety
///
/// (ENTRY) As [`enter_user`].
unsafe fn resume(frame: &TrapFrame) -> ! {
    super::disable_interrupts();
    #[repr(C, align(8))]
    struct Return {
        home: [u32; 4],
        frame: TrapFrame,
    }
    let through = Return {
        home: [0; 4],
        frame: *frame,
    };
    let at = installed(&raw const ferrix_restore);
    // SAFETY: (CONTEXT) `through` is laid out as the return path expects, and
    // stays until it is copied out: nothing below runs on this stack.
    unsafe {
        core::arch::asm!(
            "move $29, {through}",
            "jr {at}",
            through = in(reg) &raw const through,
            at = in(reg) at,
            options(noreturn),
        );
    }
}
