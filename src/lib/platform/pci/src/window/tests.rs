//! Host tests of `window.rs`.

extern crate std;

use std::format;
use std::vec;
use std::vec::Vec;

use super::{Writable, writable};
use crate::header::{STATUS, STATUS_CAPABILITIES_LIST};
use crate::{Address, ConfigSpace};

/// One function's 4 KiB, as bytes.
struct Space(Vec<u8>);

impl Space {
    fn new() -> Self {
        Space(vec![0; 4096])
    }
    fn put8(&mut self, at: u16, value: u8) {
        self.0[usize::from(at)] = value;
    }
    fn put16(&mut self, at: u16, value: u16) {
        let at = usize::from(at);
        self.0[at..at + 2].copy_from_slice(&value.to_le_bytes());
    }
    fn put32(&mut self, at: u16, value: u32) {
        let at = usize::from(at);
        self.0[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    /// Point the standard list at `first`.
    fn list(&mut self, first: u8) {
        self.put16(STATUS, STATUS_CAPABILITIES_LIST);
        self.put8(0x34, first);
    }
    /// A standard capability.
    fn cap(&mut self, at: u16, id: u8, next: u8) {
        self.put8(at, id);
        self.put8(at + 1, next);
    }
    /// A standard vendor capability `len` bytes long.
    fn vendor(&mut self, at: u16, next: u8, len: u8) {
        self.cap(at, 0x09, next);
        self.put8(at + 2, len);
    }
    /// An extended capability.
    fn ext(&mut self, at: u16, id: u16, next: u16) {
        self.put32(at, u32::from(id) | 1 << 16 | u32::from(next) << 20);
    }
    /// A VSEC `len` bytes long.
    fn vsec(&mut self, at: u16, next: u16, len: u16) {
        self.ext(at, 0x000B, next);
        self.put32(at + 4, u32::from(len) << 20 | 0x1234);
    }
}

impl ConfigSpace for Space {
    fn read8(&self, _: Address, offset: u16) -> u8 {
        self.0.get(usize::from(offset)).copied().unwrap_or(0xFF)
    }
    fn read16(&self, f: Address, offset: u16) -> u16 {
        u16::from_le_bytes([self.read8(f, offset), self.read8(f, offset + 1)])
    }
    fn read32(&self, f: Address, offset: u16) -> u32 {
        u32::from(self.read16(f, offset)) | u32::from(self.read16(f, offset + 2)) << 16
    }
    fn write16(&mut self, _: Address, _: u16, _: u16) {}
    fn write32(&mut self, _: Address, _: u16, _: u32) {}
}

fn function() -> Address {
    Address::new(0, 1, 0, 0).unwrap()
}

/// Every byte of `start..end` writable or not, as `on` says.
fn all(writable: &Writable, start: u16, end: u16, on: bool) -> bool {
    (start..end).all(|at| writable.allows_byte(at) == on)
}

/// A function shaped like the table's rows: MSI at 0x40, power
/// management at 0x50, PCI Express at 0x60, MSI-X at 0x9C, a vendor
/// capability of 0x14 bytes at 0xA8; extended ATS at 0x100, a VSEC of
/// 0x20 bytes at 0x140, AER at 0x180.
fn shaped() -> Space {
    let mut s = Space::new();
    s.list(0x40);
    s.cap(0x40, 0x05, 0x50);
    s.cap(0x50, 0x01, 0x60);
    s.cap(0x60, 0x10, 0x9C);
    s.cap(0x9C, 0x11, 0xA8);
    s.vendor(0xA8, 0, 0x14);
    s.ext(0x100, 0x000F, 0x140);
    s.vsec(0x140, 0x180, 0x20);
    s.ext(0x180, 0x0001, 0);
    s
}

/// The header, MSI, power management, PCI Express and MSI-X are the
/// kernel's, whole; a vendor capability's body past its three-byte header
/// is the driver's; device-dependent space no capability covers is not.
///
/// Verifies: L.device.26
#[test]
fn only_vendor_capability_bodies_are_writable_in_legacy_space() {
    let w = writable(&shaped(), function(), 0x10DE);
    assert!(all(&w, 0x00, 0x40, false), "the header");
    assert!(all(&w, 0x40, 0x50, false), "MSI");
    assert!(all(&w, 0x50, 0x60, false), "power management");
    assert!(all(&w, 0x60, 0x9C, false), "PCI Express");
    assert!(all(&w, 0x9C, 0xA8, false), "MSI-X");
    assert!(all(&w, 0xA8, 0xAB, false), "the vendor header");
    assert!(all(&w, 0xAB, 0xBC, true), "the vendor body");
    assert!(all(&w, 0xBC, 0x100, false), "device-dependent space");
    assert!(w.allows(0xAC, 4) && !w.allows(0xB8, 8));
}

/// In extended space only a VSEC's body past its eight-byte header is
/// writable; ATS, AER and the bytes after them are not.
///
/// Verifies: L.device.26
#[test]
fn the_ats_capability_is_refused_and_a_vsec_body_is_writable() {
    let w = writable(&shaped(), function(), 0x10DE);
    assert!(all(&w, 0x100, 0x140, false), "ATS");
    assert!(all(&w, 0x140, 0x148, false), "the VSEC header");
    assert!(all(&w, 0x148, 0x160, true), "the VSEC body");
    assert!(all(&w, 0x160, 0x1000, false), "AER and the rest");
    assert_eq!(w.len(), 0x11 + 0x18);
}

/// A function's access control services are the kernel's, whole: a driver
/// that could turn them off would let its device's requests across.
///
/// Verifies: L.device.26, L.iommu.120
#[test]
fn the_acs_capability_is_refused() {
    let mut s = Space::new();
    s.list(0);
    s.ext(0x100, crate::capability::EXTENDED_ID_ACS, 0x140);
    s.vsec(0x140, 0, 0x20);
    let w = writable(&s, function(), 0x10DE);
    assert!(all(&w, 0x100, 0x140, false), "ACS");
    assert!(all(&w, 0x148, 0x160, true), "the body after it");
}

/// virtio's `VIRTIO_PCI_CAP_PCI_CFG`: its `bar`, `offset` and `length`
/// stay writable and its `pci_cfg_data` is refused; the same layout from
/// another vendor keeps its data window writable.
///
/// Verifies: L.device.26
#[test]
fn virtio_s_pci_cfg_data_is_refused_and_its_fields_are_not() {
    let mut s = Space::new();
    s.list(0x84);
    s.vendor(0x84, 0, 20);
    s.put8(0x87, 5);
    let w = writable(&s, function(), 0x1AF4);
    assert!(all(&w, 0x87, 0x94, true), "cfg_type, bar, offset, length");
    assert!(all(&w, 0x94, 0x98, false), "pci_cfg_data");
    assert!(!w.allows(0x94, 4) && w.allows(0x8C, 4) && w.allows(0x90, 4));
    let other = writable(&s, function(), 0x8086);
    assert!(all(&other, 0x94, 0x98, true), "another vendor's bytes");
}

/// A vendor capability whose length runs past the legacy space is cut
/// at 0xFF; a VSEC's past 4 KiB at the end of the space.
///
/// Verifies: L.device.26
#[test]
fn a_vendor_capability_running_past_its_space_is_cut() {
    let mut s = Space::new();
    s.list(0xF0);
    s.vendor(0xF0, 0, 0xFF);
    s.ext(0x100, 0x000B, 0);
    s.put32(0x104, 0xFFF << 20);
    let w = writable(&s, function(), 0x10DE);
    assert!(all(&w, 0xF3, 0x100, true));
    assert!(all(&w, 0x100, 0x108, false), "the next space's header");
    assert!(all(&w, 0x108, 0x1000, true), "cut at 4 KiB");
    assert!(!w.allows(0xFE, 4), "a range past the space");
}

/// A capability header inside another vendor capability's body is never
/// writable, and a list where one starts inside a body refuses the whole
/// function.
///
/// Verifies: L.device.26
#[test]
fn overlapping_capabilities_leave_nothing_writable() {
    let mut s = Space::new();
    s.list(0x40);
    s.vendor(0x40, 0x48, 0x20);
    s.cap(0x48, 0x05, 0);
    let w = writable(&s, function(), 0x10DE);
    assert!(w.is_empty(), "MSI inside a vendor body");

    let mut s = Space::new();
    s.list(0x40);
    s.vendor(0x40, 0x60, 0x10);
    s.vendor(0x60, 0, 0x10);
    let w = writable(&s, function(), 0x10DE);
    assert!(all(&w, 0x43, 0x50, true) && all(&w, 0x63, 0x70, true));
    assert!(all(&w, 0x60, 0x63, false), "a header is never writable");
}

/// A looping list, standard or extended, leaves nothing writable.
///
/// Verifies: L.device.26
#[test]
fn a_looping_list_leaves_nothing_writable() {
    let mut s = Space::new();
    s.list(0x40);
    s.vendor(0x40, 0x40, 0x10);
    assert!(writable(&s, function(), 0x10DE).is_empty(), "standard");

    let mut s = shaped();
    s.ext(0x180, 0x0001, 0x100);
    assert!(writable(&s, function(), 0x10DE).is_empty(), "extended");
}

/// More vendor capabilities than the walk records -- 65 VSECs -- leave
/// nothing writable, rather than the first 64's bodies checked and the
/// rest not.
///
/// Verifies: L.device.26
#[test]
fn more_vendor_bodies_than_recorded_leave_nothing_writable() {
    let mut s = Space::new();
    let count = super::BODIES as u16 + 1;
    for i in 0..count {
        let at = 0x100 + i * 0x38;
        let next = if i + 1 == count { 0 } else { at + 0x38 };
        s.vsec(at, next, 0x10);
    }
    assert!(writable(&s, function(), 0x10DE).is_empty());

    let mut s = Space::new();
    for i in 0..super::BODIES as u16 {
        let at = 0x100 + i * 0x38;
        let next = if i + 1 == super::BODIES as u16 {
            0
        } else {
            at + 0x38
        };
        s.vsec(at, next, 0x10);
    }
    assert!(!writable(&s, function(), 0x10DE).is_empty(), "64 still fit");
}

/// An extended list longer than the walk records leaves nothing
/// writable, a VSEC at its head included.
///
/// Verifies: L.device.26
#[test]
fn an_extended_list_past_what_is_recorded_leaves_nothing_writable() {
    let mut s = Space::new();
    s.vsec(0x100, 0x110, 0x10);
    let count = super::STARTS as u16;
    for i in 0..count {
        let at = 0x110 + i * 8;
        let next = if i + 1 == count { 0 } else { at + 8 };
        s.ext(at, 0x0001, next);
    }
    assert!(writable(&s, function(), 0x10DE).is_empty());
}

/// A refused byte is named by its header field, or by the capability it
/// is in or after.
#[test]
fn a_refused_byte_is_named() {
    let w = writable(&shaped(), function(), 0x10DE);
    assert_eq!(format!("{}", w.name(0x10)), "BAR 0");
    assert_eq!(format!("{}", w.name(0x04)), "COMMAND");
    assert_eq!(
        format!("{}", w.name(0x42)),
        "in or after the MSI capability at 0x40"
    );
    assert_eq!(
        format!("{}", w.name(0x106)),
        "in or after the ATS extended capability at 0x100"
    );
    let none = Writable::NONE;
    assert_eq!(format!("{}", none.name(0x80)), "device-dependent space");
}
