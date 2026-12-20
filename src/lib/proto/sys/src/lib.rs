//! What a native program asks of the system, as traits.
//!
//! A native program is written once against these, and the system it runs on
//! is chosen when `ferrix-rt` is compiled: `ferrix_rt::System` is one
//! backend, over the native ABI or over Linux's, and a program names it or is
//! generic over `S: System` where its tests want a mock
//! (`docs/microkernel/NATIVE-MAX.md` section 5). Dispatch is static, so the
//! other backend's calls are not in the program.
//!
//! This crate holds traits and types only: no call, no `cfg`, no backend.
//! The backends are `ferrix-rt`'s, the one crate that traps into the kernel.
//!
//! Each trait is one concern, so a backend that cannot yet answer one (the
//! native ABI has no restart for a program today) leaves that trait
//! unimplemented and a program asking for it does not build against that
//! backend, rather than failing at its first call.
//!
//! # Errors
//!
//! Every fallible method answers [`Errno`], the one error type the kernel's
//! core, its item and the native ABI name (`ferrix-errno`).

#![no_std]

pub use ferrix_errno::Errno;

/// The monotonic clock native deadlines are measured on.
pub trait Clock: Copy {
    /// Nanoseconds since boot on the monotonic clock: what a native
    /// `Deadline::At` names, so a relative wait is this plus the interval.
    ///
    /// # Errors
    ///
    /// The backend's answer when the clock cannot be read.
    fn monotonic_nanos(self) -> Result<u64, Errno>;
}

/// Ending the program.
pub trait Exit: Copy {
    /// End the whole process with `status`. Never returns: a backend whose
    /// call is refused ends the process another way it holds, or spins.
    fn exit(self, status: i32) -> !;
}

/// The kernel's random bytes.
pub trait Random: Copy {
    /// Fill all of `out` with random bytes, or fail: never a part of it.
    ///
    /// # Errors
    ///
    /// The backend's answer when the generator cannot fill `out`, among them
    /// one that is not ready yet. A caller fails closed on any.
    fn fill(self, out: &mut [u8]) -> Result<(), Errno>;
}

/// This process's own address space.
pub trait Memory: Copy {
    /// Remove `length` bytes at `address` from this process's address space.
    ///
    /// # Safety
    ///
    /// Nothing in the program may reference the range after the call.
    ///
    /// # Errors
    ///
    /// The backend's answer, the range left mapped.
    unsafe fn unmap(self, address: usize, length: usize) -> Result<(), Errno>;
}

/// The machine's power.
pub trait Power: Copy {
    /// Restart the machine. Returns only when refused.
    ///
    /// # Errors
    ///
    /// Why the restart was refused.
    fn restart(self) -> Result<(), Errno>;
}

/// The concerns every backend answers: what a program may ask of
/// `ferrix_rt::System` whichever backend it is built with.
///
/// [`Memory`] and [`Power`] are not in it until the native ABI answers them
/// (NATIVE-MAX step N2d): a program that needs them names them beside it.
pub trait System: Clock + Exit + Random {}

impl<S: Clock + Exit + Random> System for S {}
