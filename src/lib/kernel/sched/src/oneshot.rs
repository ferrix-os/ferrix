//! What a decision asks of a one-shot timer whose every write is cheap.
//!
//! Where writing the comparator is one instruction (RISC-V's `Sstc`), a
//! decision may move the armed interrupt later as well as earlier, and spare
//! the processor an interrupt for a deadline that has gone. Moving it later is
//! right only for a deadline still ahead. One already due is asked for as
//! "the least interval from now", and "now" is later at every decision: a
//! processor deciding faster than that interval would push the interrupt out
//! each time, and whatever only that interrupt does would never be done.

/// How a decision's next deadline is to be armed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OneShot {
    /// At this instant and no sooner, or not at all: what is armed is replaced.
    Exactly(Option<u64>),
    /// No later than this instant: what is armed for sooner stands.
    NoLater(u64),
}

/// How to arm for `first`, the earliest thing this processor must do, after a
/// decision made at `now`, where `least` is the shortest interval worth arming.
#[must_use]
pub const fn after_decision(first: Option<u64>, now: u64, least: u64) -> OneShot {
    let soonest = now.saturating_add(least);
    match first {
        Some(at) if at <= soonest => OneShot::NoLater(soonest),
        ahead => OneShot::Exactly(ahead),
    }
}
