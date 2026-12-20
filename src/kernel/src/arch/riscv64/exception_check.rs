//! What K4's boot check needs to know about RISC-V
//! (`docs/microkernel/K4.md` §5): a program that takes a breakpoint, where a
//! resumed program's exit is, and the forged register sets case b offers a
//! supervisor's write.
//!
//! Verification, not product code: the generic check
//! (`object::exception_check`) names no architecture.

use alloc::vec::Vec;

use ferrix_native_abi::exception::Riscv64Registers as Registers;

/// `x1` to `x31` are kept from index 0: register `n` is at `n - 1`.
const fn at(register: usize) -> usize {
    register - 1
}

// CHECKS-ONLY: object/exception_check.rs
/// `ebreak`, then `exit_group(97)`, which only a program resumed past its
/// breakpoint reaches.
///
/// ```text
///   ebreak
///   li a7, 94 ; li a0, 97 ; ecall
/// ```
#[doc(hidden)]
pub const BREAKPOINT_PROGRAM: &[u8] = &[
    0x73, 0x00, 0x10, 0x00, // ebreak
    0x93, 0x08, 0xe0, 0x05, // li   a7, 94
    0x13, 0x05, 0x10, 0x06, // li   a0, 97
    0x73, 0x00, 0x00, 0x00, // ecall
];

// CHECKS-ONLY: object/exception_check.rs
/// How a program's breakpoint instruction is reported.
#[doc(hidden)]
pub const BREAKPOINT_KIND: u32 = ferrix_native_abi::exception::KIND_BREAKPOINT;

// CHECKS-ONLY: object/exception_check.rs
/// The architecture's code a breakpoint's report carries: `scause` 3.
#[doc(hidden)]
pub const BREAKPOINT_CODE: Option<u64> = Some(3);

// CHECKS-ONLY: object/exception_check.rs
/// How far past a breakpoint's own address a supervisor resumes: the full
/// `ebreak` is four bytes, and leaves the pc at itself.
#[doc(hidden)]
pub const BREAKPOINT_SKIP: u64 = 4;

// CHECKS-ONLY: object/exception_check.rs
/// Whether a breakpoint's report says its pc is the trapping instruction's.
#[doc(hidden)]
pub const BREAKPOINT_PC_AT_TRAP: bool = true;

// CHECKS-ONLY: object/exception_check.rs
/// In `USER_FAULT_PROGRAM`: the faulting store's offset, and its `ecall`'s.
#[doc(hidden)]
pub const FAULT_AT: u64 = 4;
// CHECKS-ONLY: object/exception_check.rs
/// See [`FAULT_AT`].
#[doc(hidden)]
pub const FAULT_EXIT_AT: u64 = 16;

// CHECKS-ONLY: object/exception_check.rs
/// Point `registers` at an `exit_group(status)` instruction at `pc`.
#[doc(hidden)]
pub fn exit_with(registers: &mut Registers, pc: u64, status: u64) {
    registers.pc = pc;
    registers.x[at(17)] = 94;
    registers.x[at(10)] = status;
}

// CHECKS-ONLY: object/exception_check.rs
/// The program counter.
pub fn pc(registers: &Registers) -> u64 {
    registers.pc
}

// CHECKS-ONLY: object/exception_check.rs
/// Set the program counter.
#[doc(hidden)]
pub fn set_pc(registers: &mut Registers, pc: u64) {
    registers.pc = pc;
}

// CHECKS-ONLY: object/exception_check.rs
/// Register sets a supervisor's write must be refused, each named, made
/// from the thread's own `base`: what `UserContext::with_supervisors`
/// refuses. A register set here holds no mode, so a pc or a stack pointer in
/// the kernel's half and an odd pc are all there is to forge.
#[doc(hidden)]
pub fn forgeries(base: &Registers) -> Vec<(Registers, &'static str)> {
    let mut forged = Vec::new();
    let with = |change: &dyn Fn(&mut Registers)| {
        let mut registers = *base;
        change(&mut registers);
        registers
    };
    forged.push((with(&|r| r.pc = 0xffff_ffc0_0000_1000), "a kernel pc"));
    forged.push((with(&|r| r.pc |= 1), "a misaligned pc"));
    forged.push((with(&|r| r.x[at(2)] = 0xffff_ffc0_0000_1000), "a kernel sp"));
    forged
}

// CHECKS-ONLY: object/exception_check.rs
/// Register sets a supervisor's write must be accepted.
pub fn accepted(base: &Registers) -> Vec<(Registers, &'static str)> {
    let mut accepted = Vec::new();
    let mut general = *base;
    general.x[at(3)] ^= 0x5a5a;
    accepted.push((general, "one general register changed"));
    let mut halfword = *base;
    halfword.pc += 2;
    accepted.push((halfword, "a pc on a halfword, which the C extension allows"));
    accepted
}
