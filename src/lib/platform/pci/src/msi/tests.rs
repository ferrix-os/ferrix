//! Host tests of `msi.rs`.

extern crate std;

use std::collections::BTreeMap;

use super::{ADDRESS_HIGH, ADDRESS_LOW, CONTROL, CONTROL_ENABLE, CONTROL_MULTIPLE_ENABLE, Msi};
use crate::capability::{Capability, ID_MSI};
use crate::{Address, ConfigSpace};

/// One function's 16-bit registers, enough for a capability.
struct Space(BTreeMap<u16, u16>);

impl ConfigSpace for Space {
    fn read8(&self, _: Address, offset: u16) -> u8 {
        self.read16(Address::new(0, 0, 0, 0).unwrap(), offset & !1) as u8
    }
    fn read16(&self, _: Address, offset: u16) -> u16 {
        self.0.get(&offset).copied().unwrap_or(0)
    }
    fn read32(&self, function: Address, offset: u16) -> u32 {
        u32::from(self.read16(function, offset))
            | u32::from(self.read16(function, offset + 2)) << 16
    }
    fn write16(&mut self, _: Address, offset: u16, value: u16) {
        let _ = self.0.insert(offset, value);
    }
    fn write32(&mut self, function: Address, offset: u16, value: u32) {
        self.write16(function, offset, value as u16);
        self.write16(function, offset + 2, (value >> 16) as u16);
    }
}

const CAPABILITY: u16 = 0x68;

fn function() -> Address {
    Address::new(0, 0, 5, 0).unwrap()
}

fn decode(control: u16) -> Msi {
    decode_in(&Space([(0x6A, control)].into_iter().collect()))
}

fn decode_in(space: &Space) -> Msi {
    let function = function();
    Msi::read(
        space,
        function,
        Capability {
            function,
            id: ID_MSI,
            offset: 0x68,
        },
    )
}

/// Verifies: L.device.23
#[test]
fn a_64_bit_capability_without_masking_is_nvidia_s_layout() {
    // GA106's: 64-bit, one message, not maskable (`docs/NVIDIA.md`).
    let msi = decode(0x0080);
    assert!(msi.wide && !msi.maskable);
    assert_eq!((msi.capable, msi.data(), msi.mask()), (1, 0x74, None));
    assert!(msi.reaches(0xFEE0_0000) && msi.reaches(1 << 40));
}

/// Verifies: L.device.23
#[test]
fn the_data_and_mask_registers_move_with_the_address_width() {
    let narrow = decode(0x0100);
    assert_eq!((narrow.data(), narrow.mask()), (0x70, Some(0x74)));
    assert!(narrow.reaches(0xFEE0_0000) && !narrow.reaches(1 << 32));
    let wide = decode(0x0180);
    assert_eq!((wide.data(), wide.mask()), (0x74, Some(0x78)));
}

/// Verifies: L.device.23
#[test]
fn multiple_message_capable_is_a_power_of_two_never_past_32() {
    assert_eq!(decode(0x3 << 1).capable, 8);
    assert_eq!(decode(0x5 << 1).capable, 32);
    // 6 and 7 are reserved; read as the most there can be.
    assert_eq!(decode(0x7 << 1).capable, 32);
}

/// A 32-bit capability that masks its vector: programmed with its mask
/// bit set and MSI on, the data where a 32-bit layout puts it, nothing
/// written above the address's low half, and masked and unmasked by the
/// mask bit with Enable left on.
///
/// Verifies: L.device.23
#[test]
fn a_maskable_32_bit_message_is_masked_by_its_mask_bit() {
    let mut space = Space([(0x6A, 0x0100 | 0x2 << 1)].into_iter().collect());
    let msi = decode_in(&space);
    msi.program(&mut space, function(), 0xFEE0_1000, 0x41);
    assert_eq!(
        space.read32(function(), CAPABILITY + ADDRESS_LOW),
        0xFEE0_1000
    );
    assert_eq!(space.read16(function(), 0x70), 0x41, "data at +8");
    assert_eq!(space.read32(function(), 0x74) & 1, 1, "masked by the bit");
    let control = space.read16(function(), CAPABILITY + CONTROL);
    assert_eq!(control & CONTROL_ENABLE, CONTROL_ENABLE, "MSI on");
    assert_eq!(control & CONTROL_MULTIPLE_ENABLE, 0, "one message");
    assert!(msi.is_masked(&space, function()));
    msi.set_masked(&mut space, function(), false);
    assert!(!msi.is_masked(&space, function()));
    assert_eq!(space.read32(function(), 0x74) & 1, 0);
    msi.set_masked(&mut space, function(), true);
    assert!(msi.is_masked(&space, function()));
    let control = space.read16(function(), CAPABILITY + CONTROL);
    assert_eq!(control & CONTROL_ENABLE, CONTROL_ENABLE, "Enable untouched");
}

/// A 64-bit capability that cannot mask its vector, NVIDIA's and edu's:
/// programmed with both halves of the address and MSI left off, which is
/// its mask, and masked and unmasked by Enable.
///
/// Verifies: L.device.23
#[test]
fn a_non_maskable_64_bit_message_is_masked_by_enable() {
    let mut space = Space([(0x6A, 0x0080 | CONTROL_ENABLE)].into_iter().collect());
    let msi = decode_in(&space);
    msi.program(&mut space, function(), 0x1_2345_6000, 0x42);
    assert_eq!(
        space.read32(function(), CAPABILITY + ADDRESS_LOW),
        0x2345_6000
    );
    assert_eq!(space.read32(function(), CAPABILITY + ADDRESS_HIGH), 1);
    assert_eq!(space.read16(function(), 0x74), 0x42, "data at +0xC");
    assert!(msi.is_masked(&space, function()), "left off");
    msi.set_masked(&mut space, function(), false);
    assert!(!msi.is_masked(&space, function()));
    assert_eq!(
        space.read16(function(), CAPABILITY + CONTROL) & CONTROL_ENABLE,
        CONTROL_ENABLE
    );
    msi.set_masked(&mut space, function(), true);
    assert!(msi.is_masked(&space, function()));
}

/// Verifies: L.device.23
#[test]
fn enabling_asks_for_one_message_and_keeps_the_other_bits() {
    let control = 0x0180 | 0x3 << 1 | 0x2 << 4;
    let enabled = Msi::enabled(control);
    assert_eq!(enabled & CONTROL_MULTIPLE_ENABLE, 0);
    assert_eq!(enabled & CONTROL_ENABLE, CONTROL_ENABLE);
    assert_eq!(
        enabled & !(CONTROL_MULTIPLE_ENABLE | CONTROL_ENABLE),
        control & !CONTROL_MULTIPLE_ENABLE
    );
}
