//! `dma_queues=kernel`: a function's configuration space is mapped,
//! or behind the port pair.

use ferrix_pci::Address;

use crate::arch::ConfigPorts as Ports;
use crate::device::Location;
use crate::mmio::Mmio;
use crate::vmap;

/// One function's configuration registers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Registers {
    /// Mapped, from the function's first byte.
    Mapped(Mmio),
    /// Behind the port pair.
    Ports(Ports),
}

impl Registers {
    /// The registers mapped at `base`.
    #[must_use]
    pub const fn at(base: u64) -> Self {
        Registers::Mapped(Mmio::at(base))
    }

    /// Read 8 bits at `offset`.
    pub fn read8(self, offset: u64) -> u8 {
        match self {
            Registers::Mapped(at) => at.read8(offset),
            Registers::Ports(at) => at.read8(offset),
        }
    }

    /// Read 16 bits at `offset`.
    pub fn read16(self, offset: u64) -> u16 {
        match self {
            Registers::Mapped(at) => at.read16(offset),
            Registers::Ports(at) => at.read16(offset),
        }
    }

    /// Read 32 bits at `offset`.
    pub fn read32(self, offset: u64) -> u32 {
        match self {
            Registers::Mapped(at) => at.read32(offset),
            Registers::Ports(at) => at.read32(offset),
        }
    }

    /// Write 8 bits at `offset`.
    pub fn write8(self, offset: u64, value: u8) {
        match self {
            Registers::Mapped(at) => at.write8(offset, value),
            Registers::Ports(at) => at.write8(offset, value),
        }
    }

    /// Write 16 bits at `offset`.
    pub fn write16(self, offset: u64, value: u16) {
        match self {
            Registers::Mapped(at) => at.write16(offset, value),
            Registers::Ports(at) => at.write16(offset, value),
        }
    }

    /// Write 32 bits at `offset`.
    pub fn write32(self, offset: u64, value: u32) {
        match self {
            Registers::Mapped(at) => at.write32(offset, value),
            Registers::Ports(at) => at.write32(offset, value),
        }
    }
}

/// A function's registers behind the port pair, where its host has no window.
pub fn behind(phys: Option<u64>, function: Address) -> Option<Registers> {
    match phys {
        Some(_) => None,
        None => Ports::of(function).map(Registers::Ports),
    }
}

/// Reach the `bytes` of configuration space of the function at `at`: mapped at
/// `phys`, or behind the port pair where no window places it.
///
/// # Errors
///
/// What could not be done, in words.
pub fn open(phys: Option<u64>, at: Location, bytes: u16) -> Result<Registers, &'static str> {
    if let Location::Pci(function) = at
        && let Some(registers) = behind(phys, function)
    {
        return Ok(registers);
    }
    let phys = phys.ok_or("the device has no configuration space")?;
    vmap::map_device(phys, u64::from(bytes))
        .map(Registers::at)
        .map_err(|_| "the function's configuration space could not be mapped")
}
