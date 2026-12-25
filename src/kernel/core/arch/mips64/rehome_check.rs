//! What a call rolled back into another personality is answered as.

use crate::arch;
use crate::trap::Abi;

/// Check the facade's two answers.
pub(crate) fn run() -> Result<u64, &'static str> {
    let args = [0x1111, 2, 3, 4, 5, 6];
    if arch::syscall_rollback_value(Abi::Native, 0x2222, &args) != 0x2222 {
        return Err("a rolled-back frame would not read the call's number in v0");
    }
    if arch::audit_arch(Abi::Native) != 0xC000_0008 {
        return Err("the token is not AUDIT_ARCH_MIPSEL64");
    }
    Ok(1)
}
