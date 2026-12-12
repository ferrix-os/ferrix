//! Scheduling the current thread. There is no native thread creation here.
use crate::{sys, time::Duration};

/// Yield the processor.
pub fn yield_now() {
    sys::yield_now();
}

/// Wait for at least this long.
pub fn sleep(duration: Duration) {
    let nanos = u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX);
    sys::sleep_until(sys::monotonic_nanos().saturating_add(nanos));
}

#[cfg(target_os = "none")]
use core::sync::atomic::{AtomicBool, Ordering};
#[cfg(target_os = "none")]
static TOKEN: AtomicBool = AtomicBool::new(false);

#[cfg(not(target_os = "none"))]
pub use host::thread::{Thread, current, park};

/// The only native thread. Each process has one parking token.
#[cfg(target_os = "none")]
#[derive(Debug, Clone)]
pub struct Thread(());

#[cfg(target_os = "none")]
impl Thread {
    /// Release a token. Multiple releases before a park coalesce.
    pub fn unpark(&self) {
        TOKEN.store(true, Ordering::Release);
    }
}

/// A handle to this program's sole thread.
#[cfg(target_os = "none")]
#[must_use]
pub fn current() -> Thread {
    Thread(())
}

/// Wait for a token. With only one native thread a prior unpark is
/// necessary for progress.
#[cfg(target_os = "none")]
pub fn park() {
    while !TOKEN.swap(false, Ordering::Acquire) {
        yield_now();
    }
}
