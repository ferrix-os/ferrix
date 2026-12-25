//! MIPS32 page tables. The processor has no table walker, only a translation
//! buffer that software fills, so the format is this crate's own: the refill
//! code in [`REFILL`] is what reads it.
//!
//! Reference: MIPS32 Architecture For Programmers, Volume III, revision 2.
//!
//! The walk is ARMv7-A's: three levels of eight-byte descriptors over a
//! 4 KiB granule, the root a level-1 table of four entries. A descriptor is
//! two words:
//!
//! * **low** is what the refill code uses as it stands: a leaf's is the
//!   `EntryLo` value the translation buffer takes, a table's is the address of
//!   the next table in the unmapped cached segment (`kseg0`), so that a walk
//!   never misses itself;
//! * **high** holds what `EntryLo` has no bits for: whether the entry is
//!   present, and who may use it how.
//!
//! # What the hardware cannot enforce
//!
//! Revision 2 without the `SmartMIPS` bits has no execute permission and no
//! privilege bit in a translation. Privilege follows from the address alone:
//! user mode reaches nothing at or above `0x8000_0000`. Execute permission is
//! recorded here and enforced by nothing, so write-xor-execute holds on this
//! architecture only as far as a page being read only.

use crate::{Encoding, Level, MapFlags, PhysAddr, VirtAddr};

/// `EntryLo`: the pair is global, when both halves say so.
const GLOBAL: u64 = 1 << 0;
/// `EntryLo`: the translation is valid.
const VALID: u64 = 1 << 1;
/// `EntryLo`: stores are allowed.
const DIRTY: u64 = 1 << 2;
/// `EntryLo` cache attribute 2, uncached.
const UNCACHED: u64 = 2 << 3;
/// `EntryLo` cache attribute 3, cached and not kept coherent.
const CACHED: u64 = 3 << 3;
/// Where `EntryLo` holds the frame number.
const FRAME_SHIFT: u32 = 6;

/// The descriptor means something.
const PRESENT: u64 = 1 << 32;
/// A page, rather than the next table.
const LEAF: u64 = 1 << 33;
/// For user mode.
const USER: u64 = 1 << 34;
/// Meant to be executed. Recorded only.
const EXECUTE: u64 = 1 << 35;
/// Device registers.
const DEVICE: u64 = 1 << 36;
/// Uncached memory that is no device's.
const SOFT_UNCACHED: u64 = 1 << 37;

/// The base of `kseg0`, through which tables are read.
const KSEG0: u64 = 0x8000_0000;

/// Physical memory `kseg0` reaches, and so where a table may be.
pub const TABLE_LIMIT: u64 = 0x2000_0000;

/// The MIPS32 descriptor encoding.
#[derive(Clone, Copy, Debug)]
pub struct Mips32;

impl Encoding for Mips32 {
    const NAME: &'static str = "MIPS32 software-walked";
    const ROOT_LEVEL: Level = Level::GIGABYTE;
    const VIRT_BITS: u32 = 32;
    const PHYS_BITS: u32 = 32;

    fn is_canonical(virt: VirtAddr) -> bool {
        virt.0 >> 32 == 0
    }

    fn canonical(address: u64) -> u64 {
        address
    }

    fn table_descriptor(table: PhysAddr, _flags: MapFlags) -> u64 {
        PRESENT | KSEG0 | (table.0 & 0x1FFF_F000)
    }

    fn leaf_descriptor(frame: PhysAddr, _level: Level, flags: MapFlags) -> u64 {
        let mut entry = PRESENT | LEAF | VALID | ((frame.0 >> 12 << FRAME_SHIFT) & 0xFFFF_FFFF);
        entry |= if flags.device || flags.uncached || flags.write_combining {
            UNCACHED
        } else {
            CACHED
        };
        for (set, bit) in [
            (flags.write, DIRTY),
            (flags.global, GLOBAL),
            (flags.user, USER),
            (flags.execute, EXECUTE),
            (flags.device, DEVICE),
            (
                !flags.device && (flags.uncached || flags.write_combining),
                SOFT_UNCACHED,
            ),
        ] {
            if set {
                entry |= bit;
            }
        }
        entry
    }

    fn is_present(entry: u64) -> bool {
        entry & PRESENT != 0
    }

    fn is_leaf(entry: u64, _level: Level) -> bool {
        entry & LEAF != 0
    }

    fn address(entry: u64) -> PhysAddr {
        if entry & LEAF != 0 {
            PhysAddr((entry & 0xFFFF_FFFF) >> FRAME_SHIFT << 12)
        } else {
            PhysAddr(entry & 0x1FFF_F000)
        }
    }

    /// Pages only: the refill code knows no block.
    fn supports_block(_level: Level) -> bool {
        false
    }

    fn leaf_flags(entry: u64) -> MapFlags {
        MapFlags {
            read: entry & VALID != 0,
            write: entry & DIRTY != 0,
            execute: entry & EXECUTE != 0,
            user: entry & USER != 0,
            global: entry & GLOBAL != 0,
            device: entry & DEVICE != 0,
            uncached: entry & SOFT_UNCACHED != 0,
            write_combining: false,
        }
    }
}

/// Where the exception vectors are: the first page of physical memory, in
/// `kseg0`, which is where `EBase` points at reset.
pub const VECTORS: u32 = 0x8000_0000;
/// Offset in that page of the word holding the user root's `kseg0` address.
pub const USER_ROOT: usize = 0xE00;
/// Offset in that page of the word holding the kernel root's `kseg0` address.
pub const KERNEL_ROOT: usize = 0xE04;
/// Offset the refill code branches to when no descriptor translates the
/// address, with the exception's registers as the hardware set them.
pub const MISS: usize = 0x200;

/// The refill code, at offset zero of the vector page. The loader and the
/// kernel both run on it, so there is one copy, here. Only `k0` and `k1` are
/// used, and nothing it touches is translated.
///
/// ```text
/// 00  mfc0  k1, BadVAddr
/// 04  lui   k0, 0x8000
/// 08  bltz  k1, 18
/// 0c   nop
/// 10  b     1c
/// 14   lw   k0, USER_ROOT(k0)
/// 18  lw    k0, KERNEL_ROOT(k0)
/// 1c  ext   k1, k1, 30, 2        level 1
/// 20  sll   k1, k1, 3
/// 24  addu  k0, k0, k1
/// 28  lw    k0, 0(k0)
/// 2c  mfc0  k1, BadVAddr
/// 30  beqz  k0, MISS
/// 34   ext  k1, k1, 21, 9        level 2
/// 38  sll   k1, k1, 3
/// 3c  addu  k0, k0, k1
/// 40  lw    k0, 0(k0)
/// 44  mfc0  k1, BadVAddr
/// 48  beqz  k0, MISS
/// 4c   ext  k1, k1, 13, 8        level 3, the pair of pages
/// 50  sll   k1, k1, 4
/// 54  addu  k0, k0, k1
/// 58  lw    k1, 0(k0)
/// 5c  lw    k0, 8(k0)
/// 60  mtc0  k1, EntryLo0
/// 64  mtc0  k0, EntryLo1
/// 68  ehb
/// 6c  tlbwr
/// 70  eret
/// 74  nop
/// ```
///
/// A root entry of zero is a hole; so is a level-2 one. A level-3 hole loads
/// `EntryLo` zero, an invalid pair half, which faults through the general
/// vector: that code drops the pair and tells a stale one from a real hole.
pub const REFILL: [u32; 30] = [
    0x401b_4000,
    0x3c1a_8000,
    0x0760_0003,
    0x0000_0000,
    0x1000_0002,
    0x8f5a_0000 | USER_ROOT as u32,
    0x8f5a_0000 | KERNEL_ROOT as u32,
    0x7f7b_0f80,
    0x001b_d8c0,
    0x035b_d021,
    0x8f5a_0000,
    0x401b_4000,
    0x1340_0000 | (MISS as u32 / 4 - 13),
    0x7f7b_4540,
    0x001b_d8c0,
    0x035b_d021,
    0x8f5a_0000,
    0x401b_4000,
    0x1340_0000 | (MISS as u32 / 4 - 19),
    0x7f7b_3b40,
    0x001b_d900,
    0x035b_d021,
    0x8f5b_0000,
    0x8f5a_0008,
    0x409b_1000,
    0x409a_1800,
    0x0000_00c0,
    0x4200_0006,
    0x4200_0018,
    0x0000_0000,
];
