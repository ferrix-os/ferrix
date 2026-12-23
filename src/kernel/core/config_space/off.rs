//! Every build but `dma_queues=kernel`: a function's configuration
//! space is mapped, and nothing else.

use ferrix_pci::Address;

use crate::device::Location;
/// One function's configuration registers.
pub use crate::mmio::Mmio as Registers;
use crate::vmap;

/// A function's registers behind the port pair: none is.
pub const fn behind(_phys: Option<u64>, _function: Address) -> Option<Registers> {
    None
}

/// Map the `bytes` of configuration space at `phys`.
///
/// # Errors
///
/// What could not be done, in words.
pub fn open(phys: Option<u64>, _at: Location, bytes: u16) -> Result<Registers, &'static str> {
    let phys = phys.ok_or("the device has no configuration space")?;
    vmap::map_device(phys, u64::from(bytes))
        .map(Registers::at)
        .map_err(|_| "the function's configuration space could not be mapped")
}
