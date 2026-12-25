//! The page tables of the MIPS64 port, a format of our own: the processor has
//! no walker, only a translation buffer the kernel fills (`docs/mips64.md`).
//!
//! Three levels of 512 eight-byte descriptors translate 39 bits. A leaf's low
//! word is the `EntryLo` the refill code loads as it is, and a table's
//! descriptor is that table's address in `xkphys`, the cached window onto
//! physical memory that is not translated. So a refill is three loads and no
//! arithmetic on what it loaded.
//!
//! # One table for three segments
//!
//! MIPS64 tells its segments apart by the top bits of an address, which no
//! level indexes. The kernel's root holds the direct map, `xkseg`'s part and
//! the last gibibyte, and [`Encoding::position`] says where: the last two
//! where their own low 39 bits put them, which is where the refill code
//! looks, and the direct map, which is never refilled, in a part of the table
//! the other two leave free. A user root holds the first 256 GiB, so bit 38
//! of a position says whose it is.
//!
//! The tables are read a word at a time by the refill code, so the format is
//! for a little-endian processor.

use crate::{Encoding, Level, MapFlags, PhysAddr, VirtAddr};

/// `EntryLo.G`.
const GLOBAL: u64 = 1 << 0;
/// `EntryLo.V`.
const VALID: u64 = 1 << 1;
/// `EntryLo.D`: a store does not trap.
const DIRTY: u64 = 1 << 2;
/// `EntryLo.C`, uncached.
const UNCACHED: u64 = 2 << 3;
/// `EntryLo.C`, cached.
const CACHED: u64 = 3 << 3;
/// Where `EntryLo` has the frame number.
const FRAME_SHIFT: u32 = 6;

/// The descriptor means something. It is also bit 63 of [`XKPHYS`].
const PRESENT: u64 = 1 << 63;
/// A page, rather than the next table.
const LEAF: u64 = 1 << 40;
/// For user mode.
const USER: u64 = 1 << 41;
/// Meant to be executed. Recorded only.
const EXECUTE: u64 = 1 << 42;
/// Device registers.
const DEVICE: u64 = 1 << 43;
/// Uncached memory that is no device's.
const SOFT_UNCACHED: u64 = 1 << 44;

/// The base of `xkphys` with the cached attribute, through which tables are
/// read.
pub const XKPHYS: u64 = 0x9800_0000_0000_0000;
/// Physical memory a descriptor can name: `EntryLo` is loaded as a signed
/// word, so its frame number has 25 bits here.
const PHYSICAL: u64 = (1 << 36) - 1;
/// Physical memory a table or a page may be in.
pub const TABLE_LIMIT: u64 = PHYSICAL + 1;

/// The first position of the kernel's.
const KERNEL_POSITIONS: u64 = 1 << 38;
/// The first position after the direct map's.
const DIRECT_END: u64 = KERNEL_POSITIONS + PHYSICAL + 1;
/// The bits the levels index, and the page offset.
const INDEXED: u64 = (1 << 39) - 1;
/// The first position of the last gibibyte.
const LAST_GIGABYTE: u64 = 511 << 30;

/// The MIPS64 descriptor encoding.
#[derive(Clone, Copy, Debug)]
pub struct Mips64;

impl Encoding for Mips64 {
    const NAME: &'static str = "MIPS64 software-walked";
    const ROOT_LEVEL: Level = Level::GIGABYTE;
    const VIRT_BITS: u32 = 39;
    const PHYS_BITS: u32 = 36;

    fn is_canonical(virt: VirtAddr) -> bool {
        Self::canonical(Self::position(virt).0) == virt.0
    }

    fn canonical(address: u64) -> u64 {
        if address < KERNEL_POSITIONS {
            address
        } else if address < DIRECT_END {
            XKPHYS + (address - KERNEL_POSITIONS)
        } else if address < LAST_GIGABYTE {
            0xC000_0000_0000_0000 | address
        } else {
            0xFFFF_FF80_0000_0000 | address
        }
    }

    fn position(virt: VirtAddr) -> VirtAddr {
        if virt.0 & !PHYSICAL == XKPHYS {
            VirtAddr(KERNEL_POSITIONS + (virt.0 & PHYSICAL))
        } else {
            VirtAddr(virt.0 & INDEXED)
        }
    }

    fn table_descriptor(table: PhysAddr, _flags: MapFlags) -> u64 {
        XKPHYS | (table.0 & PHYSICAL)
    }

    fn leaf_descriptor(frame: PhysAddr, _level: Level, flags: MapFlags) -> u64 {
        let mut entry = PRESENT | LEAF | VALID | ((frame.0 & PHYSICAL) >> 12 << FRAME_SHIFT);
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
            PhysAddr(entry & PHYSICAL & !0xFFF)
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
/// `ckseg0`, which is where release 1 has them.
pub const VECTORS: u64 = 0xFFFF_FFFF_8000_0000;
/// Offset in that page of the refill vector for 64-bit addresses, the only
/// refill vector used: `Status` has `KX`, `SX` and `UX` set throughout.
pub const REFILL_AT: usize = 0x080;
/// Offset in that page of the user root's `xkphys` address.
pub const USER_ROOT: usize = 0xD00;
/// Offset in that page of the kernel root's `xkphys` address.
pub const KERNEL_ROOT: usize = 0xD08;
/// Offset the refill code branches to when no descriptor translates the
/// address, with the exception's registers as the hardware set them.
pub const MISS: usize = 0x280;

/// The refill code, at [`REFILL_AT`]. The loader and the kernel both run on
/// it, so there is one copy, here. Only `k0` and `k1` are used, and nothing it
/// touches is translated. Release 1 has no `ehb`, which it runs as a no-op,
/// so each change of coprocessor 0 has no-ops after it.
///
/// ```text
/// 080  dmfc0 k1,BadVAddr
/// 084  lui k0,0x8000
/// 088  bltz k1,a0
/// 08c  dsrl k1,k1,0x26
/// 090  bnez k1,MISS
/// 094  dmfc0 k1,BadVAddr
/// 098  b a8
/// 09c  ld k0,USER_ROOT(k0)
/// 0a0  dmfc0 k1,BadVAddr
/// 0a4  ld k0,KERNEL_ROOT(k0)
/// 0a8  dsrl k1,k1,0x1b
/// 0ac  andi k1,k1,0xff8
/// 0b0  daddu k0,k0,k1
/// 0b4  ld k0,0(k0)
/// 0b8  dmfc0 k1,BadVAddr
/// 0bc  beqz k0,MISS
/// 0c0  dsrl k1,k1,0x12
/// 0c4  andi k1,k1,0xff8
/// 0c8  daddu k0,k0,k1
/// 0cc  ld k0,0(k0)
/// 0d0  dmfc0 k1,BadVAddr
/// 0d4  beqz k0,MISS
/// 0d8  dsrl k1,k1,0x9
/// 0dc  andi k1,k1,0xff0
/// 0e0  daddu k0,k0,k1
/// 0e4  lw k1,0(k0)
/// 0e8  lw k0,8(k0)
/// 0ec  mtc0 k1,EntryLo0
/// 0f0  mtc0 k0,EntryLo1
/// 0f4  ehb
/// 0f8  nop
/// 0fc  nop
/// 100  tlbwr
/// 104  ehb
/// 108  nop
/// 10c  nop
/// 110  eret
/// 114  nop
/// ```
///
/// A user address past the first 256 GiB has no position and is a miss. A
/// root entry of zero is a hole; so is a level-2 one. A level-3 hole loads
/// `EntryLo` zero, an invalid pair half, which faults through the general
/// vector: that code drops the pair and tells a stale one from a real hole.
pub const REFILL: [u32; 38] = [
    0x403b_4000,
    0x3c1a_8000,
    0x0760_0005,
    0x001b_d9be,
    0x1760_007b,
    0x403b_4000,
    0x1000_0003,
    0xdf5a_0000 | USER_ROOT as u32,
    0x403b_4000,
    0xdf5a_0000 | KERNEL_ROOT as u32,
    0x001b_defa,
    0x337b_0ff8,
    0x035b_d02d,
    0xdf5a_0000,
    0x403b_4000,
    0x1340_0070,
    0x001b_dcba,
    0x337b_0ff8,
    0x035b_d02d,
    0xdf5a_0000,
    0x403b_4000,
    0x1340_006a,
    0x001b_da7a,
    0x337b_0ff0,
    0x035b_d02d,
    0x8f5b_0000,
    0x8f5a_0008,
    0x409b_1000,
    0x409a_1800,
    0x0000_00c0,
    0x0000_0000,
    0x0000_0000,
    0x4200_0006,
    0x0000_00c0,
    0x0000_0000,
    0x0000_0000,
    0x4200_0018,
    0x0000_0000,
];
const _: () = assert!(
    REFILL_AT + REFILL.len() * 4 <= 0x100 + 0x80 && MISS - REFILL_AT == 0x200,
    "the refill code must fit its vector, and its branches reach MISS"
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_segment_has_a_position_of_its_own() {
        for (address, position) in [
            (0x1000, 0x1000),
            (0x3F_FFFF_F000, 0x3F_FFFF_F000),
            (XKPHYS, 0x40_0000_0000),
            (XKPHYS + PHYSICAL, 0x4F_FFFF_FFFF),
            (0xC000_0050_0000_0000, 0x50_0000_0000),
            (0xFFFF_FFFF_C000_0000, 0x7F_C000_0000),
            (u64::MAX, INDEXED),
        ] {
            assert_eq!(Mips64::position(VirtAddr(address)).0, position);
            assert_eq!(Mips64::canonical(position), address);
            assert!(Mips64::is_canonical(VirtAddr(address)));
        }
        for hole in [
            0x40_0000_0000,
            0x8000_0000_0000,
            XKPHYS + PHYSICAL + 1,
            0xC000_0000_0000_0000,
            0xC000_0040_0000_0000,
            0xC000_007F_C000_0000,
            0xFFFF_FFFF_8000_0000,
        ] {
            assert!(!Mips64::is_canonical(VirtAddr(hole)), "{hole:#x}");
        }
    }

    #[test]
    fn a_leaf_is_an_entry_lo() {
        let entry =
            Mips64::leaf_descriptor(PhysAddr(0x1234_5000), Level::PAGE, MapFlags::KERNEL_DATA);
        assert_eq!(entry & 0xFFFF_FFFF, 0x1234_5000 >> 12 << 6 | 0x1F);
        assert_eq!(Mips64::address(entry), PhysAddr(0x1234_5000));
        let table = Mips64::table_descriptor(PhysAddr(0xF_1234_5000), MapFlags::KERNEL_DATA);
        assert!(Mips64::is_present(table) && !Mips64::is_leaf(table, Level::GIGABYTE));
        assert_eq!(Mips64::address(table), PhysAddr(0xF_1234_5000));
    }
}
