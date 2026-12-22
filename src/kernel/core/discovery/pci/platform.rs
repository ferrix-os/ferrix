//! Whether a virtio function's DMA goes through the machine's IOMMU at all.
//!
//! Firmware's tables say what a unit covers. A virtio device in a virtual
//! machine may go round it all the same: unless it offers
//! `VIRTIO_F_ACCESS_PLATFORM` it uses physical addresses (virtio 1.2 §6.1),
//! which is how QEMU and libvirt make one unless told otherwise. So the
//! kernel asks the device itself, at enumeration, before anything is given
//! it or a driver runs, and tells `iommu` of each that was not seen to offer
//! the bit (F-156, `L.iommu.112`).
//!
//! The answer is the host's word. It is trusted with no more than it has: a
//! host reads its guest's memory anyway (`A.HOST`).

use ferrix_pci::bar::{Bar, Region};
use ferrix_pci::header::{COMMAND, COMMAND_MEMORY_SPACE, Identity};
use ferrix_pci::virtio::{
    self as virtio_pci, TRANSITIONAL_DEVICE_FIRST, TRANSITIONAL_DEVICE_LAST, Transport,
};
use ferrix_pci::{Address, ConfigSpace, PciError};
use ferrix_virtio::pci::{
    COMMON_CONFIG_LEN, DEVICE_FEATURE, DEVICE_FEATURE_SELECT, uses_platform_addresses,
};

use super::Space;
use crate::device::Reserved;
use crate::mmio::Mmio;
use crate::vmap;

/// The kind and the transport of the function at `address` if it is a virtio
/// device with a modern transport, having told `iommu` of any virtio device,
/// with one or without, that is not seen to offer the bit.
pub(super) fn virtio(
    space: &mut Space,
    address: Address,
    identity: &Identity,
    subsystem: u16,
    regions: &[Region],
    reserved: &Reserved,
) -> Result<Option<(u16, Transport)>, PciError> {
    let Some(kind) = virtio_pci::device_type(identity, subsystem) else {
        return Ok(None);
    };
    let transport = Transport::find(&*space, address)?;
    if let Some(transport) = &transport {
        transport.verify(regions)?;
    }
    if !offered(
        space,
        address,
        identity.device,
        transport.as_ref(),
        regions,
        reserved,
    ) {
        crate::iommu::note_goes_round(address);
    }
    Ok(transport.map(|transport| (kind, transport)))
}

/// Whether the virtio function at `address`, whose device ID is `device`, is
/// seen to offer the bit. No for whatever cannot be read: a transitional
/// device, whose legacy interface cannot offer it; no modern common
/// configuration; one outside an assigned memory BAR, or over memory the
/// kernel owns.
///
/// The device is not reset: a selector is written and two words are read.
/// The selector is left at 0 and memory decoding as it was found.
fn offered(
    space: &mut Space,
    address: Address,
    device: u16,
    transport: Option<&Transport>,
    regions: &[Region],
    reserved: &Reserved,
) -> bool {
    if (TRANSITIONAL_DEVICE_FIRST..=TRANSITIONAL_DEVICE_LAST).contains(&device) {
        return false;
    }
    let Some((phys, len)) = transport.and_then(|transport| common(transport, regions)) else {
        return false;
    };
    if reserved.overlaps(phys, len) {
        return false;
    }
    let Ok(virt) = vmap::map_device(phys, len) else {
        return false;
    };
    let command = space.read16(address, COMMAND);
    space.write16(address, COMMAND, command | COMMAND_MEMORY_SPACE);
    let registers = Mmio::at(virt);
    let word = |select| {
        registers.write32(u64::from(DEVICE_FEATURE_SELECT), select);
        registers.read32(u64::from(DEVICE_FEATURE))
    };
    let high = word(1);
    let low = word(0);
    space.write16(address, COMMAND, command);
    let _ = vmap::unmap_device(virt);
    uses_platform_addresses(low, high)
}

/// Where the common configuration is, as a physical address and a length.
fn common(transport: &Transport, regions: &[Region]) -> Option<(u64, u64)> {
    let block = transport.common;
    if block.length < COMMON_CONFIG_LEN {
        return None;
    }
    let region = regions.iter().find(|region| region.index == block.bar)?;
    let Bar::Memory { address, .. } = region.bar else {
        return None;
    };
    if address == 0 {
        return None;
    }
    let phys = address.checked_add(u64::from(block.offset))?;
    Some((phys, u64::from(block.length)))
}
