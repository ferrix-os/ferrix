use crate::{
    sync::atomic::{AtomicU32, Ordering},
    time::{Duration, Instant},
};
pub type Futex = AtomicU32;
pub type SmallFutex = AtomicU32;
pub type Primitive = u32;
pub type SmallPrimitive = u32;
// Bounded polling. Each waiter rechecks its atomic after sleeping on a kernel deadline.
pub fn futex_wait(word: &Futex, expected: u32, timeout: Option<Duration>) -> bool {
    let start = Instant::now();
    while word.load(Ordering::Acquire) == expected {
        let interval = Duration::from_micros(250);
        let delay = timeout.map_or(interval, |t| {
            t.saturating_sub(start.elapsed()).min(interval)
        });
        if delay.is_zero() {
            return false;
        }
        crate::sys::thread::sleep(delay);
    }
    true
}
pub fn futex_wake(_: &Futex) -> bool {
    true
}
pub fn futex_wake_all(_: &Futex) {}
