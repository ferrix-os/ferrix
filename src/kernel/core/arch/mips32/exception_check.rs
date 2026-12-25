//! `exception_state`'s boot check, MIPS32's half. The programs are not written
//! yet, so nothing raises an exception for it.

use alloc::vec::Vec;

use ferrix_native_abi::exception::Mips32Registers as Registers;

// CHECKS-ONLY: object/exception_check.rs
#[doc(hidden)]
pub const BREAKPOINT_PROGRAM: &[u8] = &[];
// CHECKS-ONLY: object/exception_check.rs
#[doc(hidden)]
pub const BREAKPOINT_KIND: u32 = ferrix_native_abi::exception::KIND_BREAKPOINT;
// CHECKS-ONLY: object/exception_check.rs
#[doc(hidden)]
pub const BREAKPOINT_CODE: Option<u64> = None;
// CHECKS-ONLY: object/exception_check.rs
#[doc(hidden)]
pub const BREAKPOINT_SKIP: u64 = 4;
// CHECKS-ONLY: object/exception_check.rs
#[doc(hidden)]
pub const BREAKPOINT_PC_AT_TRAP: bool = true;
// CHECKS-ONLY: object/exception_check.rs
#[doc(hidden)]
pub const FAULT_AT: u64 = 4;
// CHECKS-ONLY: object/exception_check.rs
#[doc(hidden)]
pub const FAULT_EXIT_AT: u64 = 16;

// CHECKS-ONLY: object/exception_check.rs
/// Make the thread exit with `status` from `pc`.
#[doc(hidden)]
pub fn exit_with(registers: &mut Registers, pc: u64, status: u64) {
    registers.pc = pc as u32;
    registers.r[2] = 248;
    registers.r[4] = status as u32;
}

// CHECKS-ONLY: object/exception_check.rs
/// The program counter.
pub fn pc(registers: &Registers) -> u64 {
    u64::from(registers.pc)
}

// CHECKS-ONLY: object/exception_check.rs
/// Move the program counter.
#[doc(hidden)]
pub fn set_pc(registers: &mut Registers, pc: u64) {
    registers.pc = pc as u32;
}

// CHECKS-ONLY: object/exception_check.rs
/// Register sets a program must not be given.
#[doc(hidden)]
pub fn forgeries(base: &Registers) -> Vec<(Registers, &'static str)> {
    let with = |change: &dyn Fn(&mut Registers)| {
        let mut registers = *base;
        change(&mut registers);
        registers
    };
    Vec::from([
        (with(&|r| r.pc |= 1), "a misaligned pc"),
        (with(&|r| r.pc = 0x8000_0000), "a kernel pc"),
        (with(&|r| r.r[29] = 0x8000_0000), "a kernel sp"),
        (with(&|r| r.r[0] = 1), "a register that reads as zero"),
        (with(&|r| r.reserved = 1), "a reserved word"),
    ])
}

// CHECKS-ONLY: object/exception_check.rs
/// Register sets a program may be given.
pub fn accepted(base: &Registers) -> Vec<(Registers, &'static str)> {
    let mut general = *base;
    general.r[8] ^= 0x5a5a;
    Vec::from([(general, "one general register changed")])
}
