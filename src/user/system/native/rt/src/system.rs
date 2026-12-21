//! The backends of `ferrix-sys`'s traits, and [`System`], the one this
//! program was built with (`docs/microkernel/NATIVE-MAX.md` section 5).
//!
//! * [`Native`]: the native ABI's calls alone, which is what a kernel built
//!   with `personality=user` or `none` answers a native program: it answers
//!   every Linux number `ENOSYS` (`NoLinux`, `src/kernel/core/main.rs`).
//! * [`Linux`]: Linux's calls alone, which a kernel built with
//!   `personality=kernel` answers.
//! * [`Transitional`]: today's run-time choice, named: the native call
//!   first, then Linux's. It is the default while xtask passes no backend, so
//!   that a program moved onto the traits changes no behaviour (its bytes
//!   and digests change); it goes once
//!   every image names one.
//!
//! The choice is the `cfg` `ferrix_program_abi`, `"native"` or `"linux"`,
//! which this crate's build script sets from `FERRIX_PROGRAM_ABI`. No crate
//! but this one reads it.

use ferrix_native::Error;
use ferrix_sys::{Clock, Errno, Exit, Memory, Power, Random};

use crate::{Kernel, arch, linux};

/// The backend this program was built with.
#[cfg(ferrix_program_abi = "native")]
pub type System = Native;
/// The backend this program was built with.
#[cfg(ferrix_program_abi = "linux")]
pub type System = Linux;
/// The backend this program was built with.
#[cfg(not(any(ferrix_program_abi = "native", ferrix_program_abi = "linux")))]
pub type System = Transitional;

/// [`System`]'s name, `"native"`, `"linux"` or `"transitional"`: what a
/// program says it was built with, as a self-test reports it.
#[cfg(ferrix_program_abi = "native")]
pub const BACKEND: &str = "native";
/// [`System`]'s name, `"native"`, `"linux"` or `"transitional"`: what a
/// program says it was built with, as a self-test reports it.
#[cfg(ferrix_program_abi = "linux")]
pub const BACKEND: &str = "linux";
/// [`System`]'s name, `"native"`, `"linux"` or `"transitional"`: what a
/// program says it was built with, as a self-test reports it.
#[cfg(not(any(ferrix_program_abi = "native", ferrix_program_abi = "linux")))]
pub const BACKEND: &str = "transitional";

/// The native ABI's calls, and no Linux call.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Native;

/// Linux's calls, and no native call.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Linux;

/// The native call first, then Linux's: what `ferrix-rt` did before the
/// traits, kept while no backend is chosen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Transitional;

/// The most `RANDOM_FILL` gives in one call (`syscall/native/lift.rs`).
const RANDOM_CHUNK: usize = 4096;

/// A native error as the `errno` it carries; one no `errno` names is `EIO`.
fn errno(error: Error) -> Errno {
    error.errno().unwrap_or(Errno::EIO)
}

impl Clock for Native {
    fn monotonic_nanos(self) -> Result<u64, Errno> {
        ferrix_native::lift_calls::clock_read(Kernel, 0).map_err(errno)
    }
}

impl Exit for Native {
    fn exit(self, status: i32) -> ! {
        loop {
            // The kernel serves THREAD_EXIT to every native process; were it
            // ever refused, asking again is all a program without Linux holds.
            let _ = ferrix_native::region::thread_exit(Kernel, status, true);
            core::hint::spin_loop();
        }
    }
}

impl Random for Native {
    fn fill(self, out: &mut [u8]) -> Result<(), Errno> {
        // At most a chunk a call; a generator not ready yet answers
        // BAD_STATE, which fails the whole fill closed.
        for chunk in out.chunks_mut(RANDOM_CHUNK) {
            ferrix_native::lift_calls::random_fill(Kernel, chunk).map_err(errno)?;
        }
        Ok(())
    }
}

impl Clock for Linux {
    fn monotonic_nanos(self) -> Result<u64, Errno> {
        let mut nanos = 0_u64;
        linux::decode(arch::monotonic_nanos(&mut nanos)).map(|_| nanos)
    }
}

impl Exit for Linux {
    fn exit(self, status: i32) -> ! {
        arch::exit(status)
    }
}

impl Random for Linux {
    fn fill(self, out: &mut [u8]) -> Result<(), Errno> {
        linux_random(out)
    }
}

impl Memory for Linux {
    unsafe fn unmap(self, address: usize, length: usize) -> Result<(), Errno> {
        linux::munmap(address, length).map(|_| ())
    }
}

impl Power for Linux {
    fn restart(self) -> Result<(), Errno> {
        linux::reboot_restart().map(|_| ())
    }
}

impl Clock for Transitional {
    fn monotonic_nanos(self) -> Result<u64, Errno> {
        // Natively first: a kernel with no Linux layer has only this one, and
        // the hybrid answers it ENOSYS, which is what falls through.
        if let Ok(nanos) = Native.monotonic_nanos() {
            return Ok(nanos);
        }
        match Linux.monotonic_nanos() {
            Ok(nanos) => Ok(nanos),
            // A native process in a kernel with no Linux ABI asks the native clock.
            Err(Errno::ENOSYS) => Native.monotonic_nanos().map_err(|_| Errno::ENOSYS),
            Err(why) => Err(why),
        }
    }
}

impl Exit for Transitional {
    fn exit(self, status: i32) -> ! {
        // The native exit, where the process is one no personality holds
        // (`docs/microkernel/K11.md` section 2.2), and otherwise, refused
        // that, Linux's `exit_group`.
        let _ = ferrix_native::region::thread_exit(Kernel, status, true);
        Linux.exit(status)
    }
}

impl Random for Transitional {
    fn fill(self, out: &mut [u8]) -> Result<(), Errno> {
        // `RANDOM_FILL` in one call, or Linux's `getrandom` for a native
        // program the Linux personality started, whose kernel may not answer
        // the native call.
        if ferrix_native::lift_calls::random_fill(Kernel, out).is_ok() {
            return Ok(());
        }
        linux_random(out)
    }
}

impl Memory for Transitional {
    unsafe fn unmap(self, address: usize, length: usize) -> Result<(), Errno> {
        // SAFETY: the caller's promise, forwarded unchanged.
        unsafe { Linux.unmap(address, length) }
    }
}

impl Power for Transitional {
    fn restart(self) -> Result<(), Errno> {
        Linux.restart()
    }
}

/// `getrandom` until `out` is full; a short or failed answer fails it.
fn linux_random(out: &mut [u8]) -> Result<(), Errno> {
    let mut filled = 0;
    while let Some(rest) = out.get_mut(filled..) {
        if rest.is_empty() {
            break;
        }
        // SAFETY: `rest` is borrowed mutably for the call, and the kernel
        // writes at most its length into it.
        let count = unsafe {
            linux::call(
                linux::numbers::GETRANDOM,
                [rest.as_mut_ptr().addr(), rest.len(), 0, 0, 0, 0],
            )
        }?;
        if !(1..=rest.len()).contains(&count) {
            return Err(Errno::EIO);
        }
        filled += count;
    }
    Ok(())
}

/// Nanoseconds on the monotonic clock native deadlines name, from
/// [`System`].
///
/// # Errors
///
/// The backend's answer when the clock cannot be read.
pub fn monotonic_nanos() -> Result<u64, Errno> {
    System::default().monotonic_nanos()
}

/// Fill all of `out` with the kernel's random bytes, from [`System`].
///
/// # Errors
///
/// The backend's answer; `out` is then not to be used.
pub fn random_fill(out: &mut [u8]) -> Result<(), Errno> {
    System::default().fill(out)
}
