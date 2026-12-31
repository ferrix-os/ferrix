//! The Linux call numbers in a kernel nobody asks a Linux call of
//! (`ferrix_shape = "micro"`): no number is one, so the Linux table is not in
//! ring 0, and every such number answers `ENOSYS`: no process here is a Linux one, and
//! `linuxd` answers its own programs from its own table.
//!
//! Until 2026-12-31 this kernel decoded the number first, with the same answer to every
//! process it has, since none is a personality's (`sched::running_bare`), but for two
//! numbers by x86-64's `int $0x80`: a signal's return, 119 and 173, came back with its
//! registers as they were, and answers `ENOSYS` now.

use ferrix_linux_abi::nr::Syscall;

/// No number is a Linux call here.
pub const fn decode_syscall(_number: usize) -> Option<Syscall> {
    None
}

/// As [`decode_syscall`], for a second ABI's numbers.
pub const fn decode_compat_syscall(_number: usize) -> Option<Syscall> {
    None
}
