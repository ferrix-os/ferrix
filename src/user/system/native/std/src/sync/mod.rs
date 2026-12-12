//! Synchronization: std's locks and one-time cells, with std's shapes.
//!
//! **A native process has one thread today.** The locks here are spin
//! locks that yield the processor while they wait: correct with any number of
//! threads, and with one never contended, because a guard is always dropped
//! before anyone else can ask. What a single thread cannot do is wait for
//! another to release a lock it holds itself: taking a [`Mutex`] twice on one
//! thread waits for ever, as std's may.
//!
//! Poisoning keeps std's types and is never reported: a panic ends the
//! process (`panic = "abort"`), so no lock outlives a panic for anyone to
//! find poisoned. `is_poisoned` is always `false`, and every `LockResult` is
//! `Ok`. `Condvar`, `Barrier` and `mpsc` wait on other threads and are absent
//! until a native process has more than one.

mod lazy;
mod mutex;
mod once;
mod once_lock;
mod rwlock;

use core::fmt;

pub use alloc_crate::sync::{Arc, Weak};
pub use core::sync::atomic;

pub use lazy::LazyLock;
pub use mutex::{Mutex, MutexGuard};
pub use once::{Once, OnceState};
pub use once_lock::OnceLock;
pub use rwlock::{RwLock, RwLockReadGuard, RwLockWriteGuard};

/// A lock whose holder panicked: std's type, which nothing here makes.
pub struct PoisonError<T> {
    guard: T,
}

impl<T> PoisonError<T> {
    /// Wraps a guard.
    pub const fn new(guard: T) -> PoisonError<T> {
        PoisonError { guard }
    }

    /// The guard.
    pub fn into_inner(self) -> T {
        self.guard
    }

    /// The guard, borrowed.
    pub const fn get_ref(&self) -> &T {
        &self.guard
    }

    /// The guard, borrowed mutably.
    pub const fn get_mut(&mut self) -> &mut T {
        &mut self.guard
    }
}

impl<T> fmt::Debug for PoisonError<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PoisonError").finish_non_exhaustive()
    }
}

impl<T> fmt::Display for PoisonError<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        "poisoned lock: another task failed inside".fmt(f)
    }
}

impl<T> core::error::Error for PoisonError<T> {}

/// Why a `try_lock` failed.
pub enum TryLockError<T> {
    /// The lock was poisoned: never, here.
    Poisoned(PoisonError<T>),
    /// The lock is held.
    WouldBlock,
}

impl<T> From<PoisonError<T>> for TryLockError<T> {
    fn from(error: PoisonError<T>) -> TryLockError<T> {
        TryLockError::Poisoned(error)
    }
}

impl<T> fmt::Debug for TryLockError<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TryLockError::Poisoned(..) => "Poisoned(..)".fmt(f),
            TryLockError::WouldBlock => "WouldBlock".fmt(f),
        }
    }
}

impl<T> fmt::Display for TryLockError<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TryLockError::Poisoned(..) => "poisoned lock: another task failed inside",
            TryLockError::WouldBlock => "try_lock failed because the operation would block",
        }
        .fmt(f)
    }
}

impl<T> core::error::Error for TryLockError<T> {}

/// What `lock` returns.
pub type LockResult<T> = Result<T, PoisonError<T>>;

/// What `try_lock` returns.
pub type TryLockResult<T> = Result<T, TryLockError<T>>;

/// Spin on `try`, yielding the processor between tries, until it succeeds.
fn spin(mut attempt: impl FnMut() -> bool) {
    let mut tries = 0_u32;
    while !attempt() {
        if tries < 64 {
            core::hint::spin_loop();
            tries += 1;
        } else {
            crate::sys::yield_now();
        }
    }
}
