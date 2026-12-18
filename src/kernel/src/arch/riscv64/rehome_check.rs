//! The rehome checks' architecture case for RISC-V: the token and rollback a
//! system call's audit and restart read.

use crate::arch;
use crate::trap::Abi;

/// The audit token is `AUDIT_ARCH_RISCV64`, and a rolled-back call reads its
/// first argument back from `a0`.
pub(crate) fn run() -> Result<u64, &'static str> {
    let args = [0x1111, 2, 3, 4, 5, 6];
    if arch::syscall_rollback_value(Abi::Native, 0x2222, &args) != 0x1111 {
        return Err("a rolled-back frame would not read the first argument in a0");
    }
    if arch::audit_arch(Abi::Native) != 0xC000_00F3 {
        return Err("the ecall's token is not AUDIT_ARCH_RISCV64");
    }
    Ok(1)
}
