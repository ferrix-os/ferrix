//! The images, and what a program's registers are called, per architecture.

#[cfg(target_arch = "x86_64")]
mod x86_64;
#[cfg(target_arch = "x86_64")]
pub(crate) use x86_64::*;
#[cfg(target_arch = "aarch64")]
mod aarch64;
#[cfg(target_arch = "aarch64")]
pub(crate) use aarch64::*;

/// ARMv7-A has no restricted mode (`docs/microkernel/K1.md` §8), and RV64's
/// kernel has none yet (docs/riscv64.md): the check starts this program there,
/// and it has nothing to run.
#[cfg(any(target_arch = "arm", target_arch = "riscv64"))]
pub(crate) fn run(_bootstrap: ferrix_rt::Bootstrap) -> i32 {
    0
}
#[cfg(any(target_arch = "arm", target_arch = "riscv64"))]
use {ferrix_linux_abi as _, ferrix_native_abi as _};
#[cfg(not(any(target_arch = "arm", target_arch = "riscv64")))]
#[path = "../cases.rs"]
mod cases;
#[cfg(not(any(target_arch = "arm", target_arch = "riscv64")))]
pub(crate) use cases::run;
