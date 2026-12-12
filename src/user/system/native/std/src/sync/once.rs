//! [`Once`]: run something exactly once.

use core::fmt;
use core::sync::atomic::{AtomicU8, Ordering};

use super::spin;

const INCOMPLETE: u8 = 0;
const RUNNING: u8 = 1;
const COMPLETE: u8 = 2;

/// Runs one initialization once, however many ask (see the module's note on
/// threads: a `call_once` from inside its own closure waits for ever, as
/// std's deadlocks).
pub struct Once {
    state: AtomicU8,
}

/// What [`Once::call_once_force`] tells its closure.
#[derive(Debug)]
pub struct OnceState {
    _private: (),
}

impl OnceState {
    /// Always `false`: a panic ends the process, so no `Once` is poisoned.
    pub fn is_poisoned(&self) -> bool {
        false
    }
}

impl Once {
    /// A `Once` that has not run.
    #[expect(
        clippy::new_without_default,
        reason = "std's Once has no Default either"
    )]
    pub const fn new() -> Once {
        Once {
            state: AtomicU8::new(INCOMPLETE),
        }
    }

    /// Runs `f` if no call has, and returns once one has finished.
    pub fn call_once<F: FnOnce()>(&self, f: F) {
        self.call_once_force(|_| f());
    }

    /// As [`call_once`](Self::call_once); the closure is told the state.
    pub fn call_once_force<F: FnOnce(&OnceState)>(&self, f: F) {
        if self.is_completed() {
            return;
        }
        if self
            .state
            .compare_exchange(INCOMPLETE, RUNNING, Ordering::Acquire, Ordering::Acquire)
            .is_ok()
        {
            f(&OnceState { _private: () });
            self.state.store(COMPLETE, Ordering::Release);
            return;
        }
        spin(|| self.is_completed());
    }

    /// Whether a call has finished.
    pub fn is_completed(&self) -> bool {
        self.state.load(Ordering::Acquire) == COMPLETE
    }

    /// Waits until a call has finished.
    pub fn wait(&self) {
        spin(|| self.is_completed());
    }
}

impl fmt::Debug for Once {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Once").finish_non_exhaustive()
    }
}
