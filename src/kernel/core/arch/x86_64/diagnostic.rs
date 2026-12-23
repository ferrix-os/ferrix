//! Read-only configuration mechanism 1 inventory for the i440FX BIOS test.
//! The separate web submodule admits a single NIC only on the web boot.

pub(in crate::arch) mod web;

use super::config_ports::{DATA, Selector};
use crate::discovery::acpi::Firmware;
use ferrix_bootinfo::BootView;
use ferrix_pci::{Address, ConfigSpace, header::Endpoint, virtio, walk::Walk};

struct Ports;

impl Ports {
    // Inventory reads one dword. Only web readback uses a fixed list
    // of seven or ten, at most 22 port operations under the IRQ lock.
    fn read_words<const N: usize>(address: Address, offsets: [u16; N]) -> [u32; N] {
        const { assert!(matches!(N, 1 | 7 | 10), "bounded PCI readback") };
        if address.segment() != 0 || offsets.iter().any(|o| o & 3 != 0 || *o > 252) {
            return [u32::MAX; N];
        }
        let selector = 0x8000_0000 | (u32::from(address.requester_id()) << 8);
        let mut words = [0; N];
        let pair = Selector::take();
        for (offset, word) in offsets.into_iter().zip(&mut words) {
            pair.select(selector | u32::from(offset));
            *word = pair.read(DATA);
        }
        words
    }
}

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
        let [word] = Self::read_words(address, [offset]);
        word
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
