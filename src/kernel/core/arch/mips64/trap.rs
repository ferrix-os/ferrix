//! Exceptions: the vector page, the frame an entry saves, and what each
//! exception means.
//!
//! # Why the entry is in two halves
//!
//! A kernel stack is translated memory, and the processor has no walker. A
//! store to a stack page the translation buffer does not hold is itself an
//! exception, and while `Status.EXL` is set a second exception does not record
//! where the first one was. So the entry touches nothing translated while
//! `EXL` is set: it saves the registers in the vector page, which `ckseg0`
//! reaches without translation, clears `EXL` with interrupts still masked,
//! and only then copies them to the stack, where a miss is refilled like any
//! other. The return does the same backwards. All of that code runs from the
//! vector page too, since an instruction fetch can miss as well.
//!
//! One save area is enough: between the first store to it and the last load
//! from it only a translation miss can happen, and the refill code uses `k0`
//! and `k1` alone. A fault that is not a plain miss there is a kernel stack
//! that is not mapped, an overflow, and goes to a stack of its own.

use core::arch::global_asm;
use core::mem::offset_of;

use ferrix_paging::mips64::{KERNEL_ROOT, MISS, REFILL, REFILL_AT, USER_ROOT, VECTORS};

use super::cpu;

/// The interrupted program's registers, as the entry stores them.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct TrapFrame {
    /// `$0` to `$31`; `$0`, `$26` and `$27` are not saved.
    pub r: [u64; 32],
    /// The multiplier's upper word.
    pub(crate) hi: u64,
    /// The multiplier's lower word.
    pub(crate) lo: u64,
    /// Where it was, or the branch before it if `CAUSE_BD` is set.
    pub(crate) epc: u64,
    /// `Status` as the exception found it, `EXL` set.
    pub(crate) status: u64,
    /// `Cause`.
    pub(crate) cause: u64,
    /// The address that faulted, for those that have one.
    pub(crate) bad: u64,
    /// One if this is a fault of the entry's own, on the kernel stack.
    pub(crate) overflow: u64,
    /// Keeps the frame a multiple of sixteen.
    pub(crate) reserved: u64,
}

/// Bytes in a [`TrapFrame`].
const FRAME: usize = 40 * 8;
/// Offset in the vector page of the save area.
const SAVE: usize = 0xE00;

const _: () = assert!(
    size_of::<TrapFrame>() == FRAME
        && offset_of!(TrapFrame, hi) == 32 * 8
        && offset_of!(TrapFrame, epc) == 34 * 8
        && offset_of!(TrapFrame, overflow) == 38 * 8
        && SAVE + FRAME <= 0x1000,
    "the trap frame and the save sequence must agree, inside the vector page"
);

/// `Cause.BD`: the instruction was in a branch's delay slot.
const CAUSE_BD: u64 = 1 << 31;

/// `Status` for a program: user mode, interrupts in, no floating point.
pub(super) const USER_STATUS: u64 =
    (cpu::STATUS_IE | cpu::STATUS_EXL | cpu::STATUS_UM | cpu::STATUS_WIDE) as u64;

impl TrapFrame {
    /// Where the program was.
    pub(crate) const fn instruction_pointer(&self) -> u64 {
        self.epc
    }

    /// Whether the exception came from user mode.
    pub(crate) const fn came_from_user(&self) -> bool {
        self.status & cpu::STATUS_UM as u64 != 0
    }

    /// `Cause.ExcCode`.
    const fn code(&self) -> u32 {
        (self.cause >> 2) as u32 & 0x1F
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
    .set mips64
    .balign 4096
    .globl ferrix_vectors
ferrix_vectors:
    # 0x000: the refill vector for 32-bit addresses, which nothing uses.
    b     ferrix_save
    nop
    # 0x080: the refill code, copied from ferrix_paging::mips64::REFILL.
    .org  0x180
    # A translation the buffer holds as invalid may be a neighbour's leftover
    # rather than a hole. Drop it, and look at the tables themselves.
    mfc0  $27, $13
    srl   $26, $27, 2
    andi  $26, $26, 31
    addiu $26, $26, -2
    sltiu $26, $26, 2
    beqz  $26, ferrix_save
    nop
    tlbp
    ehb
    nop
    nop
    nop
    mfc0  $26, $0
    bltz  $26, ferrix_save
    sll   $26, $26, 13
    lui   $27, 0x8000
    daddu $26, $26, $27
    dmtc0 $26, $10
    mtc0  $0, $2
    mtc0  $0, $3
    ehb
    nop
    nop
    nop
    tlbwi
    ehb
    nop
    nop
    nop
    lui   $27, 0x8000
    ld    $27, {asid}($27)
    dmtc0 $27, $10
    b     ferrix_look
    dmfc0 $27, $8
    .org  {miss}
    b     ferrix_save
    nop
ferrix_look:
    lui   $26, 0x8000
    bltz  $27, 1f
    nop
    b     2f
    ld    $26, {user_root}($26)
1:  ld    $26, {kernel_root}($26)
2:  dsrl  $27, $27, 27
    andi  $27, $27, 0xff8
    daddu $26, $26, $27
    ld    $26, 0($26)
    dmfc0 $27, $8
    beqz  $26, ferrix_save
    dsrl  $27, $27, 18
    andi  $27, $27, 0xff8
    daddu $26, $26, $27
    ld    $26, 0($26)
    dmfc0 $27, $8
    beqz  $26, ferrix_save
    dsrl  $27, $27, 9
    andi  $27, $27, 0xff8
    daddu $26, $26, $27
    ld    $26, 0($26)
    andi  $26, $26, 2
    beqz  $26, ferrix_save
    nop
    eret
    nop

ferrix_save:
    lui   $26, 0x8000
    sd    $0, {save}($26)
    sd    $1, {save}+1*8($26)
    sd    $2, {save}+2*8($26)
    sd    $3, {save}+3*8($26)
    sd    $4, {save}+4*8($26)
    sd    $5, {save}+5*8($26)
    sd    $6, {save}+6*8($26)
    sd    $7, {save}+7*8($26)
    sd    $8, {save}+8*8($26)
    sd    $9, {save}+9*8($26)
    sd    $10, {save}+10*8($26)
    sd    $11, {save}+11*8($26)
    sd    $12, {save}+12*8($26)
    sd    $13, {save}+13*8($26)
    sd    $14, {save}+14*8($26)
    sd    $15, {save}+15*8($26)
    sd    $16, {save}+16*8($26)
    sd    $17, {save}+17*8($26)
    sd    $18, {save}+18*8($26)
    sd    $19, {save}+19*8($26)
    sd    $20, {save}+20*8($26)
    sd    $21, {save}+21*8($26)
    sd    $22, {save}+22*8($26)
    sd    $23, {save}+23*8($26)
    sd    $24, {save}+24*8($26)
    sd    $25, {save}+25*8($26)
    sd    $28, {save}+28*8($26)
    sd    $29, {save}+29*8($26)
    sd    $30, {save}+30*8($26)
    sd    $31, {save}+31*8($26)
    mfhi  $8
    sd    $8, {save}+32*8($26)
    mflo  $8
    sd    $8, {save}+33*8($26)
    dmfc0 $9, $14
    sd    $9, {save}+34*8($26)
    mfc0  $10, $12
    sd    $10, {save}+35*8($26)
    mfc0  $8, $13
    sd    $8, {save}+36*8($26)
    dmfc0 $8, $8
    sd    $8, {save}+37*8($26)
    sd    $0, {save}+39*8($26)
    # A fault in this page is the entry's or the return's own.
    lui   $8, 0x8000
    dsubu $9, $9, $8
    dsrl  $9, $9, 12
    beqz  $9, 3f
    li    $11, 1
    andi  $8, $10, {um}
    beqz  $8, 4f
    li    $11, 0
    b     4f
    ld    $29, {kernel_stack}($26)
3:  ld    $29, {emergency}($26)
4:  sd    $11, {save}+38*8($26)
    daddiu $29, $29, -{frame}
    # Out of the exception, interrupts masked, in kernel mode.
    srl   $10, $10, 5
    sll   $10, $10, 5
    mtc0  $10, $12
    ehb
    nop
    nop
    nop
    daddiu $8, $26, {save}
    move  $9, $29
    daddiu $10, $8, {frame}
5:  ld    $11, 0($8)
    daddiu $8, $8, 8
    sd    $11, 0($9)
    bne   $8, $10, 5b
    daddiu $9, $9, 8
    # The image is in the last two gibibytes, which a signed 32 bits reach.
    lui   $25, %hi(ferrix_trap_entry)
    daddiu $25, $25, %lo(ferrix_trap_entry)
    move  $30, $0
    jalr  $25
    move  $4, $29

    # sp is at the frame to return through.
    .globl ferrix_restore
ferrix_restore:
    mfc0  $8, $12
    ori   $8, $8, 1
    xori  $8, $8, 1
    mtc0  $8, $12
    ehb
    nop
    nop
    nop
    lui   $26, 0x8000
    move  $8, $29
    daddiu $9, $26, {save}
    daddiu $10, $8, {frame}
6:  ld    $11, 0($8)
    daddiu $8, $8, 8
    sd    $11, 0($9)
    bne   $8, $10, 6b
    daddiu $9, $9, 8
    lui   $26, 0x8000
    ld    $8, {save}+35*8($26)
    andi  $9, $8, {um}
    beqz  $9, 7f
    daddiu $10, $29, {frame}
    sd    $10, {kernel_stack}($26)
    # Status.IM is the kernel's now, not the frame's then.
7:  li    $9, ~{im}
    and   $8, $8, $9
    ld    $9, {lines}($26)
    or    $8, $8, $9
    ori   $8, $8, {exl}
    mtc0  $8, $12
    ehb
    nop
    nop
    nop
    lui   $26, 0x8000
    ld    $8, {save}+34*8($26)
    dmtc0 $8, $14
    ld    $8, {save}+32*8($26)
    mthi  $8
    ld    $8, {save}+33*8($26)
    mtlo  $8
    ld    $1, {save}+1*8($26)
    ld    $2, {save}+2*8($26)
    ld    $3, {save}+3*8($26)
    ld    $4, {save}+4*8($26)
    ld    $5, {save}+5*8($26)
    ld    $6, {save}+6*8($26)
    ld    $7, {save}+7*8($26)
    ld    $8, {save}+8*8($26)
    ld    $9, {save}+9*8($26)
    ld    $10, {save}+10*8($26)
    ld    $11, {save}+11*8($26)
    ld    $12, {save}+12*8($26)
    ld    $13, {save}+13*8($26)
    ld    $14, {save}+14*8($26)
    ld    $15, {save}+15*8($26)
    ld    $16, {save}+16*8($26)
    ld    $17, {save}+17*8($26)
    ld    $18, {save}+18*8($26)
    ld    $19, {save}+19*8($26)
    ld    $20, {save}+20*8($26)
    ld    $21, {save}+21*8($26)
    ld    $22, {save}+22*8($26)
    ld    $23, {save}+23*8($26)
    ld    $24, {save}+24*8($26)
    ld    $25, {save}+25*8($26)
    ld    $28, {save}+28*8($26)
    ld    $29, {save}+29*8($26)
    ld    $30, {save}+30*8($26)
    ld    $31, {save}+31*8($26)
    ehb
    nop
    nop
    nop
    eret
    nop

    # flush_all(pairs), flush_pair(address): nothing here is translated.
    .globl ferrix_flush_all
ferrix_flush_all:
    lui   $8, 0x8000
    mtc0  $0, $2
    mtc0  $0, $3
8:  addiu $4, $4, -1
    sll   $9, $4, 13
    daddu $9, $9, $8
    dmtc0 $9, $10
    mtc0  $4, $0
    ehb
    nop
    nop
    nop
    tlbwi
    ehb
    nop
    nop
    nop
    bnez  $4, 8b
    nop
    ld    $9, {asid}($8)
    dmtc0 $9, $10
    ehb
    nop
    nop
    nop
    jr    $31
    nop
    .globl ferrix_flush_pair
ferrix_flush_pair:
    # Every entry is read, not one probed for: a pair may be held under
    # several tags, and a probe finds the current one's.
    lui   $8, 0x8000
    bnez  $6, 7f
    move  $10, $6
8:  addiu $5, $5, -1
    move  $10, $5
7:  mtc0  $10, $0
    ehb
    nop
    nop
    nop
    tlbr
    ehb
    nop
    nop
    nop
    dmfc0 $9, $10
    xor   $9, $9, $4
    dsll  $9, $9, 24
    dsrl32 $9, $9, 5
    bnez  $9, 9f
    sll   $9, $10, 13
    daddu $9, $9, $8
    dmtc0 $9, $10
    mtc0  $0, $2
    mtc0  $0, $3
    ehb
    nop
    nop
    nop
    tlbwi
    ehb
    nop
    nop
    nop
9:  bnez  $5, 8b
    nop
    ld    $9, {asid}($8)
    dmtc0 $9, $10
    ehb
    nop
    nop
    nop
    jr    $31
    nop
    .globl ferrix_vectors_end
ferrix_vectors_end:
    .org  {slots}
    .set pop
"#,
    miss = const MISS,
    user_root = const USER_ROOT,
    kernel_root = const KERNEL_ROOT,
    save = const SAVE,
    frame = const FRAME,
    slots = const USER_ROOT,
    kernel_stack = const cpu::KERNEL_STACK,
    emergency = const cpu::EMERGENCY,
    lines = const cpu::LINES,
    asid = const cpu::ASID,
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

/// Drop the pair translating `address`, a pair's first, whatever its tag, from
/// the first `pairs` entries and, if it is not zero, entry `hashed`. With
/// interrupts masked.
pub(super) fn flush_pair(address: u64, pairs: u32, hashed: u32) {
    let at = installed(&raw const ferrix_flush_pair);
    // SAFETY: (TRANSLATE) as `flush_all`.
    let flush = unsafe { core::mem::transmute::<usize, extern "C" fn(u64, u32, u32)>(at) };
    flush(address, pairs, hashed);
}

global_asm!(
    r#"
    .section .text
    .set push
    .set noreorder
    .set mips64
    .balign 8
    .globl ferrix_idle
ferrix_idle:
    mfc0  $8, $12
    ori   $8, $8, 1
    mtc0  $8, $12
    ehb
1:  wait
    b     1b
    nop
    .globl ferrix_idle_end
ferrix_idle_end:
    jr    $31
    nop
    .set pop
"#
);

unsafe extern "C" {
    fn ferrix_idle();
    static ferrix_idle_end: [u8; 0];
}

/// Let interrupts in and sleep until one has been taken.
///
/// The loop ends only by an interrupt: [`leave_idle`] moves its return past
/// the loop. So one that arrives between the unmasking and the `wait` is not
/// slept through, and a processor whose `wait` does nothing, as BERI's, stays
/// in three instructions of its instruction cache instead of looking for work.
pub(super) fn idle() {
    // SAFETY: (SYSREG) it changes `Status.IE` and a scratch register alone, and
    // returns after an interrupt.
    unsafe { ferrix_idle() };
}

/// Make an interrupt taken in [`idle`] return to its end.
fn leave_idle(frame: &mut TrapFrame) {
    let (start, end) = (
        (ferrix_idle as *const ()).addr() as u64,
        (&raw const ferrix_idle_end).addr() as u64,
    );
    if frame.code() == INTERRUPT && (start..end).contains(&frame.epc) {
        frame.epc = end;
    }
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
        let refill = index
            .checked_sub(REFILL_AT / 4)
            .and_then(|index| REFILL.get(index));
        let word = match refill {
            Some(&word) => word,
            // SAFETY: (ENTRY) `index` is inside the linked page.
            None => unsafe { code.add(index).read() },
        };
        // SAFETY: (ENTRY) the page is the kernel's, and the code ends below
        // its data words.
        unsafe { page.add(index).write_volatile(word) };
    }
    cpu::sync_instructions(VECTORS, 0x1000);
    let emergency = EMERGENCY_STACK.0.get().addr() + size_of::<Emergency>();
    // SAFETY: (ENTRY) each word is what the entry code expects there.
    unsafe {
        cpu::write_slot(cpu::EMERGENCY, emergency as u64);
        cpu::write_slot(cpu::KERNEL_STACK, emergency as u64);
        cpu::write_slot(cpu::LINES, 0);
        cpu::write_slot(cpu::ASID, 0);
        cpu::write_cpu_local(0);
        cpu::use_hashed_pairs();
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
    leave_idle(frame);
    crate::trap::dispatch(frame);
}

/// What the exception was.
pub(crate) fn classify(frame: &TrapFrame) -> crate::trap::Trap {
    use crate::trap::{PageFault, Trap};
    let page_fault = |write: bool, present: bool| {
        Trap::PageFault(PageFault {
            address: frame.bad,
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
    const fn fetched(&self) -> u64 {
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

    let pc = frame.fetched();
    match trap {
        Trap::PageFault(fault) if fault.present => (SIGSEGV, SEGV_ACCERR, fault.address),
        Trap::PageFault(fault) => (SIGSEGV, SEGV_MAPERR, fault.address),
        Trap::Breakpoint => (SIGTRAP, TRAP_BRKPT, pc),
        _ if matches!(frame.code(), ADDRESS_LOAD | ADDRESS_STORE) => {
            (SIGBUS, BUS_ADRALN, frame.bad)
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
    Err("not written for MIPS64")
}

/// Answer a system call: the number in `v0`, six arguments in `a0` to `a5`,
/// and the answer in `v0`, `v1`, `a0` and `a1`. The native ABI's own
/// convention for this architecture: Linux returns the error in `a3`, and is
/// not served.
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
        args: [4, 5, 6, 7, 8, 9].map(|at: usize| frame.r.get(at).copied().unwrap_or(0)),
        ip: frame.epc,
    };
    let outcome = crate::trap::filter_system_call(&args).unwrap_or_else(|| {
        let regs = UserRegs(*frame);
        super::enable_interrupts();
        let outcome = crate::trap::system_call(&args, Some(&regs));
        super::disable_interrupts();
        outcome
    });
    match outcome {
        Outcome::Return(value) => frame.r[2] = value as u64,
        Outcome::ReturnWords { value, words } => {
            frame.r[2] = value as u64;
            for (register, word) in [3, 4, 5].into_iter().zip(words) {
                if let Some(slot) = frame.r.get_mut::<usize>(register) {
                    *slot = word as u64;
                }
            }
        }
        Outcome::Enter { entry, stack, .. } => {
            frame.r = [0; 32];
            (frame.hi, frame.lo) = (0, 0);
            frame.r[29] = stack;
            frame.r[25] = entry;
            frame.epc = entry;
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
        self.0.r[29] = stack;
    }

    /// Its stack pointer.
    pub const fn stack_pointer(&self) -> u64 {
        self.0.r[29]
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
        epc: entry,
        status: USER_STATUS,
        ..TrapFrame::default()
    };
    frame.r[4] = argument;
    frame.r[25] = entry;
    frame.r[29] = stack;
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
    #[repr(C, align(16))]
    struct Return(TrapFrame);
    let through = Return(*frame);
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
