//! The 64-bit atomic operations, which MIPS32 has no instruction for.
//!
//! `ll` and `sc` move one 32-bit word, so for an `AtomicU64` the compiler
//! calls the functions below, by the names LLVM gives them. The kernel is
//! built for a target that says 64-bit atomics exist (`docs/mips32.md`).
//!
//! **On one processor only.** Each operation is indivisible because interrupts
//! are masked across it, which is no defence against another processor. A
//! multiprocessor MIPS32 needs a lock here, and `smp::CpuStarter::new` refuses
//! to start one until there is.

use super::cpu;

/// Read, change and write back, with nothing in between.
#[inline(always)]
fn exchange(at: *mut u64, change: impl FnOnce(u64) -> Option<u64>) -> u64 {
    let status = cpu::disable_interrupts();
    // SAFETY: (SHARED) the compiler passes the address of a live `AtomicU64`,
    // aligned to eight, which is only ever reached through this module.
    let old = unsafe { at.read_volatile() };
    if let Some(new) = change(old) {
        // SAFETY: (SHARED) as the read.
        unsafe { at.write_volatile(new) };
    }
    cpu::restore_interrupts(status);
    old
}

/// An atomic load.
#[unsafe(no_mangle)]
extern "C" fn __atomic_load_8(at: *mut u64, _order: i32) -> u64 {
    exchange(at, |_| None)
}

/// An atomic store.
#[unsafe(no_mangle)]
extern "C" fn __atomic_store_8(at: *mut u64, value: u64, _order: i32) {
    let _ = exchange(at, |_| Some(value));
}

/// An atomic compare and exchange: whether it stored, and what was there if not.
#[unsafe(no_mangle)]
extern "C" fn __atomic_compare_exchange_8(
    at: *mut u64,
    expected: *mut u64,
    desired: u64,
    _success: i32,
    _failure: i32,
) -> bool {
    // SAFETY: (SHARED) the compiler passes a live, aligned local.
    let wanted = unsafe { expected.read() };
    let old = exchange(at, |old| (old == wanted).then_some(desired));
    if old != wanted {
        // SAFETY: (SHARED) as the read.
        unsafe { expected.write(old) };
    }
    old == wanted
}

/// The operations that differ only in what they store.
macro_rules! fetch {
    ($($name:ident, $what:literal, |$old:ident, $value:ident| $new:expr;)*) => {$(
        #[doc = $what]
        #[unsafe(no_mangle)]
        extern "C" fn $name(at: *mut u64, $value: u64, _order: i32) -> u64 {
            exchange(at, |$old| Some($new))
        }
    )*};
}

fetch! {
    __atomic_exchange_8, "An atomic swap.", |_old, value| value;
    __atomic_fetch_add_8, "An atomic addition.", |old, value| old.wrapping_add(value);
    __atomic_fetch_sub_8, "An atomic subtraction.", |old, value| old.wrapping_sub(value);
    __atomic_fetch_and_8, "An atomic and.", |old, value| old & value;
    __atomic_fetch_or_8, "An atomic or.", |old, value| old | value;
    __atomic_fetch_xor_8, "An atomic exclusive or.", |old, value| old ^ value;
}
