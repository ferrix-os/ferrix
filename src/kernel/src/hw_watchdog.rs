//! The hardware watchdogs a board's firmware leaves running: what the core
//! asks of them, and nothing of any one board's.
//!
//! Some firmware hands over with a watchdog counting down -- the Pixel 7's
//! ABL leaves two -- and a kernel that does not feed it is reset half a
//! minute later whatever it was doing. Which watchdog a machine has, where
//! its registers are and how it is fed is board support, so it is not here:
//! a board crate under `src/kernel/extensions/board/` describes its watchdog
//! as a [`Watchdog`], and the composition root registers it, before
//! [`init`] runs, when the profile builds that crate in (`board_watchdog`,
//! `docs/BUILD-FLAGS.md`). A kernel built with `board_watchdog=none`
//! registers none, and every call here does nothing.
//!
//! The list is a [`Hooks`]: read without a lock, so [`reset_now`] can be
//! called on the way to a halt with interrupts masked.

use ferrix_fdt::Fdt;

use crate::hooks::{Full, Hooks};

/// One kind of hardware watchdog, as board support describes it.
///
/// Each entry is a no-op on a machine whose tree lists no such watchdog, so
/// a kernel may carry one for a board it is not running on.
#[derive(Debug)]
pub struct Watchdog {
    /// What the board's support calls it, for the boot log.
    pub name: &'static str,
    /// Find the watchdogs `tree` lists, map them and feed them once. Before
    /// the scheduler exists.
    pub init: fn(&Fdt<'_>),
    /// Start whatever keeps feeding them, once the scheduler can run a task.
    pub start: fn(),
    /// Reset the machine through one of them now, if [`init`](Self::init)
    /// found any; return if not.
    pub reset_now: fn(),
}

/// Every registered [`Watchdog`]. Two is one more than any profile builds in.
static WATCHDOGS: Hooks<Watchdog, 2> = Hooks::new();

/// Add `watchdog` to the ones [`init`], [`start`] and [`reset_now`] serve.
///
/// # Errors
///
/// [`Full`] when the list is.
pub fn register(watchdog: &'static Watchdog) -> Result<(), Full> {
    WATCHDOGS.register(watchdog)
}

/// Find and feed every registered kind's watchdogs that `tree` lists.
pub fn init(tree: &Fdt<'_>) {
    for watchdog in WATCHDOGS.iter() {
        (watchdog.init)(tree);
    }
}

/// Start feeding them, once the scheduler can run a task.
pub fn start() {
    for watchdog in WATCHDOGS.iter() {
        (watchdog.start)();
    }
}

/// Reset the machine through a watchdog, if any registered kind found one;
/// return if none did.
#[cfg_attr(
    not(target_arch = "aarch64"),
    expect(dead_code, reason = "only AArch64 resets through a watchdog")
)]
pub(crate) fn reset_now() {
    for watchdog in WATCHDOGS.iter() {
        (watchdog.reset_now)();
    }
}
