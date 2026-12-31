//! The x86-64 vDSO's code: `clock_gettime`, `gettimeofday` and `time`.
//!
//! Assembled into the kernel's read-only data, never run where it is: the
//! Linux personality copies the bytes into the image `src/lib/kernel/vdso` lays out,
//! at `CODE_AT`, and a program runs them wherever that page lands. So
//! nothing in them may name an address. Each function finds the data page by
//! its own address -- `lea` of the code's first byte, less `CODE_AT` and a
//! page -- and every jump and call is to a label in the same bytes, which the
//! assembler resolves to a distance and leaves no relocation for. Each
//! function has a slot of its own at a fixed offset, so that the boot check's
//! program can call each without a symbol lookup; the assembler refuses a
//! function that outgrows its slot.
//!
//! # The arithmetic
//!
//! The kernel's clock is `counter * 1e9 / hz` in 128 bits
//! (`src/kernel/core/timer.rs`), and this is the same number: `mul` leaves the
//! 128-bit product in `rdx:rax` and `div` divides it by the frequency. The
//! quotient fits in 64 bits for five hundred years of uptime, past which
//! `div` would fault; the kernel's own answer saturates there instead. The
//! TSC is read after an `lfence`, so that the read cannot be done early, ahead
//! of whatever the program did before asking.
//!
//! The real-time clock adds the offset and, as the kernel does, answers zero
//! rather than a time before the epoch. `CLOCK_REALTIME`, its coarse form and
//! `CLOCK_TAI` are that; `CLOCK_MONOTONIC`, its raw and coarse forms and
//! `CLOCK_BOOTTIME` are the counter alone -- the kernel answers the same for
//! each, and the coarse ones are no cheaper here. Any other clock, and every
//! call when the data page says `MODE_SYSCALL`, is the system call, whose
//! return value -- zero, or a negated `errno` -- is the function's, as Linux's
//! vDSO answers.
//!
//! Each entry starts with `endbr64`, a no-op on a processor without CET and
//! what one with indirect branch tracking on requires of a function called
//! through a pointer, which is how every C library calls these.

#[cfg(not(ferrix_shape = "micro"))]
mod image;

#[cfg(not(ferrix_shape = "micro"))]
pub use image::{USER_VDSO_PROGRAM, vdso_spec};

/// Whether the vDSO's code can read the kernel's counter itself: when the
/// counter is the TSC, which ring 3 reads with `rdtsc`, and not the HPET.
pub fn vdso_can_read_counter() -> bool {
    super::clock::counter_is_tsc()
}
