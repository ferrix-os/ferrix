//! RISC-V page table descriptor encoding: Sv48, four levels of 4 KiB tables.
//!
//! Reference: The RISC-V Instruction Set Manual, Volume II: Privileged
//! Architecture, section 10.5, "Sv48: Page-Based 48-bit Virtual-Memory System".
//!
//! Sv48 rather than Sv39 so that the 64-bit layout the other 64-bit
//! architectures share (`ferrix_bootinfo::LAYOUT_64`) holds unchanged: its
//! direct map and vmap are above the reach of Sv39's upper half
//! (`docs/riscv64.md`). The walk has the same shape as x86-64's and AArch64's
//! -- 9 bits an index, 512 entries a table, 2 MiB and 1 GiB leaves -- so the
//! mapper above needs nothing of its own.
//!
//! A descriptor says what it is by its permission bits alone: valid with R, W
//! and X all clear points at a table, valid with any of them set is a leaf, at
//! any level. There is no memory-type field without Svpbmt, which this
//! encoding does not ask for: device and uncached memory are what the
//! platform's physical memory attributes say they are, as on QEMU's `virt`
//! and the simple cores Ferrix targets. The two bits the specification leaves
//! to software keep the kind the mapping was made as, so that
//! [`Riscv64::leaf_flags`] reads back what [`Riscv64::leaf_descriptor`] was
//! asked for.

use crate::{Encoding, Level, MapFlags, PhysAddr};

/// Descriptor is valid.
const VALID: u64 = 1 << 0;
/// Readable.
const READ: u64 = 1 << 1;
/// Writable. Write without read is reserved, and never written here.
const WRITE: u64 = 1 << 2;
/// Executable.
const EXECUTE: u64 = 1 << 3;
/// Reachable from user mode, and only from it: supervisor mode never runs
/// such a page and touches one only with `sstatus.SUM` set, which is what
/// x86-64 spells SMEP and SMAP.
const USER: u64 = 1 << 4;
/// Present in every address space.
const GLOBAL: u64 = 1 << 5;
/// Accessed. Set on every leaf: a core without hardware updating of A and D
/// (Svadu) faults on a leaf that has it clear, and Ferrix does not age pages
/// by access faults.
const ACCESSED: u64 = 1 << 6;
/// Dirty. Set on every writable leaf, for the same reason.
const DIRTY: u64 = 1 << 7;
/// The first bit the specification reserves for software: the mapping was made
/// as device memory.
const SOFT_DEVICE: u64 = 1 << 8;
/// The second: the mapping was made as uncached or write-combining memory.
const SOFT_UNCACHED: u64 = 1 << 9;

/// Where the physical page number starts in a descriptor.
const PPN_SHIFT: u32 = 10;
/// Bits of physical page number a descriptor holds: 44, bits 10..53.
const PPN_BITS: u32 = 44;
/// The physical page number's bits in a descriptor.
const PPN_MASK: u64 = ((1 << PPN_BITS) - 1) << PPN_SHIFT;

/// The `satp` mode field's value for Sv48, which the loader and kernel write
/// with a root table's page number.
pub const SATP_MODE_SV48: u64 = 9 << 60;

/// The `satp` value that installs the root table at `root`, with `asid`.
#[must_use]
pub fn satp(root: PhysAddr, asid: u16) -> u64 {
    SATP_MODE_SV48 | (u64::from(asid) << 44) | (root.0 >> 12)
}

/// The descriptor bits that hold `frame`'s page number.
const fn ppn(frame: PhysAddr) -> u64 {
    (frame.0 >> 12 << PPN_SHIFT) & PPN_MASK
}

/// RISC-V Sv48 paging.
#[derive(Clone, Copy, Debug)]
pub struct Riscv64;

impl Encoding for Riscv64 {
    const NAME: &'static str = "RISC-V Sv48";

    // 44 bits of page number above a 12-bit offset.
    const PHYS_BITS: u32 = 56;

    fn table_descriptor(table: PhysAddr, _flags: MapFlags) -> u64 {
        // A table pointer carries no permissions and no A, D, U or G: the
        // specification reserves them in a non-leaf entry, and the leaf below
        // decides every access.
        ppn(table) | VALID
    }

    fn leaf_descriptor(frame: PhysAddr, _level: Level, flags: MapFlags) -> u64 {
        // A leaf at any level is a leaf by its R, W and X bits, so a 2 MiB or
        // 1 GiB block is written exactly as a page is; the frame's alignment
        // is the mapper's to keep.
        let mut entry = ppn(frame) | VALID | READ | ACCESSED;
        if flags.write {
            entry |= WRITE | DIRTY;
        }
        if flags.execute {
            entry |= EXECUTE;
        }
        if flags.user {
            entry |= USER;
        }
        if flags.global {
            entry |= GLOBAL;
        }
        if flags.device {
            entry |= SOFT_DEVICE;
        } else if flags.uncached || flags.write_combining {
            entry |= SOFT_UNCACHED;
        }
        entry
    }

    fn is_present(entry: u64) -> bool {
        entry & VALID != 0
    }

    fn is_leaf(entry: u64, level: Level) -> bool {
        // A valid entry at the last level that points at a table is a page
        // fault, never a table: read it as the leaf it would have to be.
        level == Level::PAGE || entry & (READ | WRITE | EXECUTE) != 0
    }

    fn address(entry: u64) -> PhysAddr {
        PhysAddr((entry & PPN_MASK) >> PPN_SHIFT << 12)
    }

    fn supports_block(level: Level) -> bool {
        // 2 MiB and 1 GiB leaves, as on the other 64-bit architectures. Sv48
        // also allows a 512 GiB leaf at the root, which nothing here asks for.
        level == Level::GIGABYTE || level == Level::MEGABYTE
    }

    fn write_protected(entry: u64, _level: Level) -> u64 {
        // D stays as it was: it says the page was written, which it was.
        entry & !WRITE
    }

    fn write_allowed(entry: u64, _level: Level) -> u64 {
        entry | WRITE | DIRTY
    }

    fn leaf_flags(entry: u64) -> MapFlags {
        let device = entry & SOFT_DEVICE != 0;
        MapFlags {
            read: entry & READ != 0,
            write: entry & WRITE != 0,
            execute: entry & EXECUTE != 0,
            user: entry & USER != 0,
            global: entry & GLOBAL != 0,
            device,
            uncached: !device && entry & SOFT_UNCACHED != 0,
            write_combining: false,
        }
    }
}
