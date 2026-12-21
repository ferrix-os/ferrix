//! The Ferrix kernel's gs201 watchdog support (the Pixel 7's Tensor G2): the
//! two watchdogs ABL leaves running, found in the device tree at boot and a
//! no-op on a machine without them.
//!
//! Board support the core does not name: it describes the watchdogs as a
//! `hw_watchdog::Watchdog`, and the composition root registers [`WATCHDOG`]
//! through [`install`] when the profile builds this crate in
//! (`board_watchdog=gs201`, `docs/BUILD-FLAGS.md`). Its file keeps the module
//! path it had in `src/kernel/core` (`platform::google::gs201::watchdog`), and
//! the core's modules it names are re-exported beneath it, so every
//! `crate::` path in it names what it named before. Not built into linuxd.
#![no_std]

// The core's modules its driver names, beneath this crate's root, so every
// `crate::` path in it names what it named in src/kernel/core. Not the core's
// whole tree, and no flag word of its own as the load ring's parts keep: a
// core-ring crate names nothing at the tree's root (check-item-boundary.py),
// and this one is built with the core's flags by the same build script.
pub use ferrix_kernel_core::{console, hooks, hw_watchdog, mmio, sched, vmap};

/// What belongs to one system on chip rather than to an architecture: the kernel's part in a board's devices.
pub mod platform {
    /// Google's systems on chip.
    pub mod google {
        /// The Pixel 7's Tensor G2: its watchdogs.
        pub mod gs201 {
            pub(crate) mod watchdog;
        }
    }
}

use platform::google::gs201::watchdog;

/// The gs201's two watchdogs, as the core's list serves them.
pub(crate) static WATCHDOG: hw_watchdog::Watchdog = hw_watchdog::Watchdog {
    name: "gs201",
    init: watchdog::init,
    start: watchdog::start,
    reset_now: watchdog::reset_now,
};

/// Register [`WATCHDOG`] with the core, before the core looks for watchdogs.
///
/// # Errors
///
/// [`hooks::Full`] when the core's list is.
pub fn install() -> Result<(), hooks::Full> {
    hw_watchdog::register(&WATCHDOG)
}
