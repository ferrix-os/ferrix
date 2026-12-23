//! PCI's port pair on an architecture that has no ports: read by a build with
//! `dma_queues=kernel` alone (`crate::config_space`).

use ferrix_pci::Address;

/// A function behind the port pair: a type with no value.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ports {}

impl Ports {
    /// None is.
    #[must_use]
    pub const fn of(_function: Address) -> Option<Self> {
        None
    }

    /// It is not there.
    #[must_use]
    pub const fn present() -> bool {
        false
    }

    /// Never called: there is nothing to call it on.
    #[must_use]
    pub const fn read8(self, _offset: u64) -> u8 {
        match self {}
    }

    /// Never called.
    #[must_use]
    pub const fn read16(self, _offset: u64) -> u16 {
        match self {}
    }

    /// Never called.
    #[must_use]
    pub const fn read32(self, _offset: u64) -> u32 {
        match self {}
    }

    /// Never called.
    pub const fn write8(self, _offset: u64, _value: u8) {
        match self {}
    }

    /// Never called.
    pub const fn write16(self, _offset: u64, _value: u16) {
        match self {}
    }

    /// Never called.
    pub const fn write32(self, _offset: u64, _value: u32) {
        match self {}
    }
}
