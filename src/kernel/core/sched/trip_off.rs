//! `sched::trip` in a kernel that serves no block ring: nothing is ever traced, so the
//! points the native calls and the interrupts pass are empty.

use super::WaitQueue;

/// What `sched::trip` counts of the paths this kernel has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Count {
    /// A user root written.
    RootInstall,
    /// A user root taken off.
    RootUninstall,
    /// An interprocessor interrupt sent.
    Ipi,
    /// A device interrupt delivered to a driver's line.
    DeviceInterrupt,
}

/// Counts nothing.
pub(crate) const fn count(_what: Count) {}

/// Counts nothing.
pub(crate) const fn slept(_queue: &WaitQueue, _woken: bool) {}

/// Stamps nothing.
pub const fn port_taken(_port: &WaitQueue, _interrupt: bool) {}

/// Stamps nothing.
pub(crate) const fn interrupt_queued(_port: &WaitQueue) {}

/// Stamps nothing.
pub const fn port_rung(_port: &WaitQueue) {}
