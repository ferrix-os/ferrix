//! `dma_queues=off`: no node is held (`docs/DMA-MEDIATION.md` §11).
//!
//! Every answer is a constant, so each arm that asks is dead code the
//! compiler drops, and nothing of `on.rs` is read or built.

use ferrix_bootinfo::BootView;
use ferrix_errno::Errno;

use crate::device::DeviceNode;
use crate::object::process::Host;
use crate::trap::SyscallArgs;

/// Nothing to record.
pub const fn init(_view: &BootView<'_>) {}

/// Whether the kernel holds `node`'s queue: never.
pub const fn holds(_node: &DeviceNode) -> bool {
    false
}

/// A number no part of the kernel serves.
///
/// # Errors
///
/// `ENOSYS`, always.
pub const fn call(_args: &SyscallArgs, _caller: Option<&dyn Host>) -> Result<usize, Errno> {
    Err(Errno::ENOSYS)
}

/// Nothing to take back.
///
/// # Errors
///
/// None.
pub(crate) const fn quiesce(_node: &DeviceNode) -> Result<(), Errno> {
    Ok(())
}
