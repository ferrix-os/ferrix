//! Read-only configuration mechanism 1 inventory for the i440FX BIOS test.
//! The separate web submodule admits a single NIC only on the web boot.

pub(in crate::arch) mod web;

use super::{Irq, cpu};
use crate::discovery::acpi::Firmware;
use ferrix_bootinfo::BootView;
use ferrix_pci::{Address, ConfigSpace, header::Endpoint, virtio, walk::Walk};
use ferrix_sync::IrqSpinLock;

const ADDRESS: u16 = 0xcf8;
const DATA: u16 = 0xcfc;
static SELECTOR: IrqSpinLock<(), Irq> = IrqSpinLock::new(());

/// # Safety
/// (DEVICE) Caller must own the selector and supply a readable 32-bit port.
unsafe fn inl(port: u16) -> u32 {
    let value;
    // SAFETY: (DEVICE) the caller owns this readable port.
    unsafe {
        core::arch::asm!("in eax, dx", out("eax") value, in("dx") port, options(nomem, nostack, preserves_flags));
    }
    value
}

struct Ports;

impl ConfigSpace for Ports {
    fn read8(&self, address: Address, offset: u16) -> u8 {
        (self.read32(address, offset & !3) >> ((offset & 3) * 8)) as u8
    }

    fn read16(&self, address: Address, offset: u16) -> u16 {
        if offset & 1 != 0 {
            return u16::MAX;
        }
        (self.read32(address, offset & !3) >> ((offset & 2) * 8)) as u16
    }

    fn read32(&self, address: Address, offset: u16) -> u32 {
        if address.segment() != 0 || offset >= 256 || offset & 3 != 0 {
            return u32::MAX;
        }
        let selector = 0x8000_0000 | (u32::from(address.requester_id()) << 8) | u32::from(offset);
        let _guard = SELECTOR.lock();
        // SAFETY: (DEVICE) the IRQ lock gives exclusive access to CF8.
        let saved = unsafe { inl(ADDRESS) };
        // SAFETY: (DEVICE) select the validated aligned config dword under the lock.
        unsafe { cpu::outl(ADDRESS, selector) };
        // SAFETY: (DEVICE) CFC reads the selected dword without writing it.
        let value = unsafe { inl(DATA) };
        // SAFETY: (DEVICE) restore the original selector before releasing the lock.
        unsafe { cpu::outl(ADDRESS, saved) };
        value
    }

    // Only shared borrows are passed to the walker. No writes are supported.
    fn write16(&mut self, _: Address, _: u16, _: u16) {}
    fn write32(&mut self, _: Address, _: u16, _: u32) {}
}

pub(in crate::arch) fn inventory(view: &BootView<'_>) -> Result<(u32, u32, u32), &'static str> {
    if !Firmware::open(view).is_ok_and(|fw| fw.acpi().confirmed_no_mcfg()) {
        return Err("Legacy PCI skipped (MCFG present or firmware unconfirmed)");
    }
    let Some(host) = Address::new(0, 0, 0, 0) else {
        return Err("Invalid host address");
    };
    if Ports.read32(host, 0) != 0x1237_8086 {
        return Err("Legacy PCI skipped (unknown host bridge)");
    }
    let (mut count, mut disks, mut nics) = (0, 0, 0);
    for entry in Walk::new(&Ports, 0, 0..=u8::MAX) {
        let Ok(function) = entry else {
            return Err("Incomplete i440FX PCI inventory");
        };
        let address = function.address;
        let id = function.identity;
        let subsystem = Endpoint::read(&Ports, address).map_or(0, |h| h.subsystem);
        let label = match virtio::device_type(&id, subsystem) {
            Some(virtio::TYPE_NET) => {
                nics += 1;
                "virtio-net"
            }
            Some(virtio::TYPE_BLOCK) => {
                disks += 1;
                "virtio-blk"
            }
            _ => "",
        };
        count += 1;
        crate::println!(
            "  PCI {address} {:04x}:{:04x} {label}",
            id.vendor,
            id.device
        );
    }
    Ok((count, disks, nics))
}
