//! The Linux call numbers in a kernel nobody asks a Linux call of
//! (`ferrix_shape = "micro"`): no number is one, so the Linux table is not in
//! ring 0. Every such number answers `ENOSYS`, as it did when it was decoded first:
//! no process here is a Linux one, and `linuxd` answers its own programs from its
//! own table.

use ferrix_linux_abi::nr::Syscall;

/// No number is a Linux call here.
pub const fn decode_syscall(_number: usize) -> Option<Syscall> {
    None
}

/// As [`decode_syscall`], for a second ABI's numbers.
pub const fn decode_compat_syscall(_number: usize) -> Option<Syscall> {
    None
}
