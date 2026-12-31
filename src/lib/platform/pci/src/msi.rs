//! MSI: the older message-signalled interrupt, programmed in configuration
//! space rather than in a table in a BAR.
//!
//! A function with MSI and no MSI-X -- NVIDIA's consumer GPUs among them
//! (`docs/NVIDIA.md` §2.3), and QEMU's `edu` and AHCI -- raises its
//! interrupts by writing one data word to one address, both of which the
//! kernel puts in the capability. The capability's layout depends on two
//! bits of its message control word: whether the address is 64 bits wide,
//! and whether the function can mask its vectors one by one. This module is
//! that layout, so the kernel never computes an offset itself.
//!
//! Only one message is ever enabled: the Multiple Message Enable field is
//! left at zero. More than one would need a block of consecutive vectors,
//! aligned to its size, from an allocator that hands them out one by one,
//! and nothing driven today asks for a second.

use crate::capability::Capability;
use crate::{Address, ConfigSpace};

/// Offset of the message control word, from the capability.
pub const CONTROL: u16 = 0x2;
/// Message control: MSI is enabled.
pub const CONTROL_ENABLE: u16 = 1 << 0;
/// Message control: Multiple Message Capable, bits 3:1.
pub const CONTROL_MULTIPLE_CAPABLE: u16 = 0x7 << 1;
/// Message control: Multiple Message Enable, bits 6:4.
pub const CONTROL_MULTIPLE_ENABLE: u16 = 0x7 << 4;
/// Message control: the address register is 64 bits wide.
pub const CONTROL_64_BIT: u16 = 1 << 7;
/// Message control: the function masks each vector by its bit in the mask
/// register.
pub const CONTROL_PER_VECTOR_MASK: u16 = 1 << 8;
/// Offset of the message address's low half, from the capability.
pub const ADDRESS_LOW: u16 = 0x4;
/// Offset of the message address's high half, with a 64-bit address.
pub const ADDRESS_HIGH: u16 = 0x8;

/// A function's MSI capability, decoded.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Msi {
    /// Where the capability starts.
    pub capability: u16,
    /// Whether the address may be above 4 GiB.
    pub wide: bool,
    /// Whether each vector can be masked on its own.
    pub maskable: bool,
    /// How many messages the function could use, a power of two from 1 to
    /// 32. Only the first is ever enabled.
    pub capable: u8,
}

impl Msi {
    /// Decode the MSI capability `capability` of `function`.
    pub fn read<C: ConfigSpace + ?Sized>(
        space: &C,
        function: Address,
        capability: Capability,
    ) -> Self {
        let control = space.read16(function, capability.offset + CONTROL);
        let log2 = ((control & CONTROL_MULTIPLE_CAPABLE) >> 1).min(5);
        Msi {
            capability: capability.offset,
            wide: control & CONTROL_64_BIT != 0,
            maskable: control & CONTROL_PER_VECTOR_MASK != 0,
            capable: 1 << log2,
        }
    }

    /// Offset of the message data word, from the start of configuration
    /// space.
    #[must_use]
    pub const fn data(&self) -> u16 {
        self.capability + if self.wide { 0xC } else { 0x8 }
    }

    /// Offset of the mask register, if each vector can be masked.
    #[must_use]
    pub const fn mask(&self) -> Option<u16> {
        if !self.maskable {
            return None;
        }
        Some(self.capability + if self.wide { 0x10 } else { 0xC })
    }

    /// Whether a message at `address` can be programmed at all: a 32-bit
    /// capability cannot reach above 4 GiB.
    #[must_use]
    pub const fn reaches(&self, address: u64) -> bool {
        self.wide || address >> 32 == 0
    }

    /// The message control word that enables one message, from `control`:
    /// MSI on and Multiple Message Enable at one message, every other bit
    /// as it was.
    #[must_use]
    pub const fn enabled(control: u16) -> u16 {
        (control & !CONTROL_MULTIPLE_ENABLE) | CONTROL_ENABLE
    }

    /// Program the one message, `data` written to `address`, and leave it
    /// masked. MSI is off while the registers are written, so no half-written
    /// message is ever sent. A function that can mask its vector gets its
    /// mask bit set and MSI enabled; one that cannot is masked by MSI staying
    /// off, until [`Msi::set_masked`] unmasks it.
    ///
    /// The caller has checked [`Msi::reaches`] for `address`: a 32-bit
    /// capability is written only its low half.
    pub fn program<C: ConfigSpace + ?Sized>(
        &self,
        space: &mut C,
        function: Address,
        address: u64,
        data: u16,
    ) {
        let control_at = self.capability + CONTROL;
        let control = space.read16(function, control_at);
        space.write16(function, control_at, control & !CONTROL_ENABLE);
        space.write32(function, self.capability + ADDRESS_LOW, address as u32);
        if self.wide {
            space.write32(
                function,
                self.capability + ADDRESS_HIGH,
                (address >> 32) as u32,
            );
        }
        space.write16(function, self.data(), data);
        if let Some(at) = self.mask() {
            let bits = space.read32(function, at);
            space.write32(function, at, bits | 1);
            space.write16(function, control_at, Self::enabled(control));
        }
    }

    /// Mask or unmask the message: by its mask bit where the function has
    /// one, by MSI Enable where it has not. The other mask bits are vectors
    /// never enabled, and are kept as they are.
    pub fn set_masked<C: ConfigSpace + ?Sized>(
        &self,
        space: &mut C,
        function: Address,
        masked: bool,
    ) {
        match self.mask() {
            Some(at) => {
                let bits = space.read32(function, at);
                space.write32(function, at, if masked { bits | 1 } else { bits & !1 });
            }
            None => {
                let at = self.capability + CONTROL;
                let control = space.read16(function, at);
                let control = if masked {
                    control & !CONTROL_ENABLE
                } else {
                    Self::enabled(control)
                };
                space.write16(function, at, control);
            }
        }
    }

    /// Whether the message reads back masked, by the same bit
    /// [`Msi::set_masked`] writes.
    pub fn is_masked<C: ConfigSpace + ?Sized>(&self, space: &C, function: Address) -> bool {
        match self.mask() {
            Some(at) => space.read32(function, at) & 1 != 0,
            None => space.read16(function, self.capability + CONTROL) & CONTROL_ENABLE == 0,
        }
    }
}

#[cfg(test)]
mod tests;
