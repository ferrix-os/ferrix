//! The hand-off ABI between the UEFI loader and the kernel.
//!
//! These are two separate programs, linked for different targets, that meet at
//! exactly one struct. Both compile it from this one definition, every type is
//! `repr(C)`, and the kernel refuses to start if the magic or version disagree
//! — because the failure mode of a silent layout mismatch is a triple fault
//! with nothing on the serial port to say why.
//!
//! # One layout per word width, and MIPS
//!
//! Where things live in the virtual address space is a [`Layout`], and there
//! are four. [`LAYOUT_64`] is x86-64's, AArch64's and RV64's, constant for
//! constant, and [`LAYOUT_32`] ARMv7-A's, which cannot hold a single one of
//! them. MIPS divides the address space in the processor and not in tables, so
//! its two ports have [`LAYOUT_MIPS32`] and [`LAYOUT_MIPS64`]. `arch` picks the
//! one for the target -- by architecture on MIPS, by pointer width elsewhere --
//! and the crate root exports it under the names the rest of the tree uses, so
//! generic code says [`PHYSMAP_BASE`] and never a width. All four are checked
//! at compile time on every build, and the host tests read all four — which is
//! how the others are tested by a machine that uses one.
//!
//! [`BootInfo`] itself has *one* layout on every width. Its addresses are
//! `u64` even where a pointer would be four bytes, so the structure the host
//! tests build is the structure a 32-bit kernel reads.
//!
//! # Reading it safely
//!
//! [`BootInfo`] is a raw structure full of addresses the kernel did not
//! create. Rather than sprinkle `unsafe` over every reader, the kernel
//! validates it once through [`BootInfo::validate`] and works with the
//! resulting [`BootView`], whose accessors are safe.
//!
//! ```
//! # use ferrix_bootinfo::{BootInfo, BootInfoError};
//! # fn example(raw: *const BootInfo) -> Result<(), BootInfoError> {
//! // SAFETY: in the kernel this pointer is the one argument the loader passed.
//! let view = unsafe { (*raw).validate() }?;
//! for region in view.regions() {
//!     let _ = region.kind;
//! }
//! # Ok(())
//! # }
//! ```

#![no_std]

use core::fmt;

mod arch;
mod kaslr;
pub mod pstore;
pub use kaslr::{
    KASLR_DECLINED, KASLR_FIXED_IMAGE, KASLR_MOVED, KASLR_NO_ENTROPY, KASLR_NOT_OFFERED,
    KERNEL_TOP_GUARD, Kaslr, SOURCE_COUNTER, SOURCE_CPU_RNG, SOURCE_FIRMWARE_RNG, SOURCE_NONE,
    SOURCE_RDSEED, SOURCE_SMCCC_TRNG, Slots,
};

/// Magic number identifying a [`BootInfo`], ASCII `FERRIXBI`.
///
/// Checked by the kernel before it touches anything else in the structure.
pub const BOOTINFO_MAGIC: u64 = 0x4645_5252_4958_4249;

/// Layout version of [`BootInfo`], bumped on any change to this file.
///
/// Version 2 added the physical origin of the direct map and the length of the
/// device tree, and turned the two pointers into addresses so the structure
/// has the same layout on every word width. Version 3 added the loader's
/// identity mapping of its own image inside the kernel's tree, which a board
/// whose RAM is above the split needs and which the kernel has to take down.
/// Version 4 added [`Framebuffer::reclaimable`], because firmware can leave a
/// framebuffer in boot-services memory the kernel hands out again. Version 5
/// added what firmware knows that the kernel cannot find out for itself: the
/// time of day, and random bytes. HTTPS needs both, and so does anything else
/// that checks a certificate or makes a key. Version 6 added
/// [`BootInfo::firmware_seed_len`], because a phone's bootloader gives fewer
/// random bytes than the seed holds, and the kernel credits what it was
/// given, not what the field can hold. Version 7 added [`BootInfo::kaslr`],
/// and let the direct map begin anywhere in its region rather than at its
/// base: the loader moves the kernel image, the direct map and the top of the
/// vmap arena at random each boot, and says how, and how well. Version 8
/// added [`BootInfo::pstore_phys`] and [`BootInfo::pstore_len`], the region
/// the kernel keeps its log in across a reset ([`pstore`]), and
/// [`MemKind::Pstore`]. Version 9 added [`BootInfo::smbios`] and
/// [`BootInfo::smbios_len`]: the loader's copy of firmware's SMBIOS entry
/// point and table (`docs/DMI.md`), and [`MemKind::Smbios`]. Version 10 added
/// [`Arch::Riscv64`]: the layout is version 9's, and a version 9 kernel would
/// read machine number 3 as no [`Arch`] at all, so the number moved.
/// [`Arch::Mips32`] and [`Arch::Mips64`] moved it no further: their loaders carry
/// their own kernel, so no kernel ever meets a number it does not know.
pub const BOOTINFO_VERSION: u32 = 10;

/// Bytes at the start of the loader's SMBIOS copy that hold the entry point,
/// zero-padded past its own length; the structure table follows them.
pub const SMBIOS_ENTRY_BYTES: u64 = 32;

/// [`BootInfo::firmware_flags`]: [`BootInfo::firmware_time`] holds the time
/// firmware's `GetTime` gave.
pub const FIRMWARE_TIME: u64 = 1 << 0;

/// [`BootInfo::firmware_flags`]: [`BootInfo::firmware_seed`] holds random bytes
/// from firmware, [`BootInfo::firmware_seed_len`] of them: `EFI_RNG_PROTOCOL`'s,
/// or what a phone's bootloader left in the device tree's `/chosen`.
pub const FIRMWARE_SEED: u64 = 1 << 1;

/// A calendar time as firmware's clock reports it, `offset_minutes` east of
/// UTC, as nanoseconds since the Unix epoch; `None` for a date that does not
/// exist or does not fit.
///
/// Days are counted with the proleptic Gregorian calendar, by Howard
/// Hinnant's `days_from_civil`, which is exact for every year an `i64` of
/// nanoseconds spans.
#[must_use]
#[expect(
    clippy::too_many_arguments,
    reason = "the fields of EFI_TIME, one argument each, as firmware gives them"
)]
pub fn unix_nanos(
    year: u16,
    month: u8,
    day: u8,
    hour: u8,
    minute: u8,
    second: u8,
    nanosecond: u32,
    offset_minutes: i16,
) -> Option<i64> {
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let month_days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    if day == 0 || day > month_days || hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    if nanosecond >= 1_000_000_000 {
        return None;
    }
    let y = i64::from(year) - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let year_of_era = y.rem_euclid(400);
    let shifted_month = (i64::from(month) + 9) % 12;
    let day_of_year = (153 * shifted_month + 2) / 5 + i64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    let seconds =
        days * 86_400 + i64::from(hour) * 3_600 + i64::from(minute) * 60 + i64::from(second)
            - i64::from(offset_minutes) * 60;
    seconds
        .checked_mul(1_000_000_000)?
        .checked_add(i64::from(nanosecond))
}

// ---------------------------------------------------------------------------
// Virtual memory layout
// ---------------------------------------------------------------------------

/// Where everything lives in the virtual address space, for one word width.
///
/// A user half at the bottom, and three kernel regions above it: the direct map
/// of physical RAM, the dynamic mapping area, and the kernel image. The 64-bit
/// layout puts them in that order; the 32-bit one puts the vmap area first,
/// because 4 GiB is small enough that which region gets the address space left
/// over from the others is a decision rather than a detail — and it is the
/// direct map, which is what decides how much RAM a 32-bit kernel can use.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Layout {
    /// Width of a virtual address.
    pub address_bits: u32,
    /// Highest user virtual address, exclusive.
    pub user_end: u64,
    /// Lowest address belonging to the kernel.
    pub kernel_half: u64,
    /// Base of the direct map of physical RAM.
    pub physmap_base: u64,
    /// End of the direct map, exclusive.
    pub physmap_end: u64,
    /// Base of the dynamic mapping area: `MMIO` windows, guard-paged kernel
    /// stacks, anything whose virtual address is chosen at runtime.
    pub vmap_base: u64,
    /// Size of the dynamic mapping area, in bytes.
    pub vmap_size: u64,
    /// Bytes at the bottom of the dynamic mapping area kept out of the
    /// allocator for the fixed windows early boot places there before there is
    /// an allocator: the console, a framebuffer, stage 3's on-demand window.
    pub vmap_reserved: u64,
    /// Where the kernel image is linked. Everything from here to the top of
    /// the address space is the image's.
    pub kernel_base: u64,
}

impl Layout {
    /// One past the last address of the dynamic mapping area.
    #[must_use]
    pub const fn vmap_end(&self) -> u64 {
        self.vmap_base + self.vmap_size
    }

    /// Bytes of physical memory the direct map can cover.
    #[must_use]
    pub const fn physmap_size(&self) -> u64 {
        self.physmap_end - self.physmap_base
    }

    /// The first rule this layout breaks, or `None` if it is consistent.
    ///
    /// A description rather than a boolean, so the test that runs this on both
    /// layouts can say which rule failed.
    #[must_use]
    pub const fn violation(&self) -> Option<&'static str> {
        let mask = PAGE_SIZE - 1;
        if (self.user_end | self.kernel_half | self.physmap_base | self.physmap_end) & mask != 0
            || (self.vmap_base | self.vmap_size | self.vmap_reserved | self.kernel_base) & mask != 0
        {
            return Some("every boundary must be page aligned");
        }
        if self.user_end > self.kernel_half {
            return Some("the user half must end before the kernel half begins");
        }
        if self.physmap_base >= self.physmap_end {
            return Some("the direct map must span a positive range");
        }
        if self.physmap_base < self.kernel_half || self.vmap_base < self.kernel_half {
            return Some("the direct map and the vmap area are the kernel's");
        }
        if self.vmap_reserved >= self.vmap_size {
            return Some("the vmap area must have room beyond its reserved windows");
        }
        if !(self.physmap_end <= self.vmap_base || self.vmap_end() <= self.physmap_base) {
            return Some("the direct map must not overlap the vmap area");
        }
        if self.physmap_end > self.kernel_base || self.vmap_end() > self.kernel_base {
            return Some("the kernel image must be above everything else");
        }
        if self.address_bits < 64 && self.kernel_base >= 1 << self.address_bits {
            return Some("the kernel image must be inside the address space");
        }
        // The arena's top may move down by up to this much, and the arena
        // left has to stay most of what it was.
        if (self.vmap_slots() - 1) * self.vmap_granule() > (self.vmap_size - self.vmap_reserved) / 8
        {
            return Some("the vmap arena's top may move by at most an eighth of the arena");
        }
        if self.kernel_ceiling() <= self.kernel_base {
            return Some("the kernel image's region must be above the guard at the top");
        }
        None
    }
}

/// The layout x86-64 and AArch64 share.
///
/// The image is in the top -2 GiB, which is what the x86-64 "kernel" code
/// model addresses. AArch64 does not require that and uses it anyway, because
/// one layout across both is one set of bugs instead of two.
pub const LAYOUT_64: Layout = Layout {
    address_bits: 64,
    user_end: 0x0000_8000_0000_0000,
    kernel_half: 0xFFFF_8000_0000_0000,
    physmap_base: 0xFFFF_8000_0000_0000,
    physmap_end: 0xFFFF_FF00_0000_0000,
    vmap_base: 0xFFFF_FF00_0000_0000,
    vmap_size: 0x0000_00EF_0000_0000,
    vmap_reserved: 0x1_0000_0000,
    kernel_base: 0xFFFF_FFFF_8000_0000,
};

/// The layout of ARMv7-A: a 2/2 split of 4 GiB.
///
/// Two gibibytes of user space, because a 32-bit process wants the larger
/// half; then 512 MiB of vmap, 1.25 GiB of direct map — the ceiling on RAM
/// this kernel can use, and more than the boards it targets carry — and
/// 256 MiB for the image at the top.
pub const LAYOUT_32: Layout = Layout {
    address_bits: 32,
    user_end: 0x8000_0000,
    kernel_half: 0x8000_0000,
    vmap_base: 0x8000_0000,
    vmap_size: 0x2000_0000,
    vmap_reserved: 0x0400_0000,
    physmap_base: 0xA000_0000,
    physmap_end: 0xF000_0000,
    kernel_base: 0xF000_0000,
};

/// The layout of MIPS32, whose upper half the architecture has already divided.
///
/// `0x8000_0000` to `0xA000_0000` is `kseg0`, a cached window onto the first
/// 512 MiB of physical memory that no translation can change, so the direct
/// map is that. The next 512 MiB are the same memory uncached. Only the last
/// gibibyte is translated: the vmap area, and the image where [`LAYOUT_32`]
/// has it.
pub const LAYOUT_MIPS32: Layout = Layout {
    address_bits: 32,
    user_end: 0x8000_0000,
    kernel_half: 0x8000_0000,
    physmap_base: 0x8000_0000,
    physmap_end: 0xA000_0000,
    vmap_base: 0xC000_0000,
    vmap_size: 0x2000_0000,
    vmap_reserved: 0x0400_0000,
    kernel_base: 0xF000_0000,
};

/// The layout of MIPS64, whose segments the architecture has already placed.
///
/// `0x9800_0000_0000_0000` is `xkphys`, cached: all physical memory, with no
/// translation, so the direct map is the first 64 GiB of that. The vmap area
/// is in `xkseg`, which is translated, and the image is in `ckseg2` and
/// `ckseg3`, the last gibibyte, which is translated too and which a 32-bit
/// signed constant reaches.
pub const LAYOUT_MIPS64: Layout = Layout {
    address_bits: 64,
    user_end: 0x0000_0040_0000_0000,
    kernel_half: 0x9800_0000_0000_0000,
    physmap_base: 0x9800_0000_0000_0000,
    physmap_end: 0x9800_0010_0000_0000,
    vmap_base: 0xC000_0050_0000_0000,
    vmap_size: 0x0000_0020_0000_0000,
    vmap_reserved: 0x1_0000_0000,
    kernel_base: 0xFFFF_FFFF_C000_0000,
};

// Compile-time rather than tests on purpose: an overlap between the direct map
// and the vmap area is not something to discover from a failing test run, and
// a `const` assertion fails in the build that introduced it. All layouts are
// checked on every build, whichever one the build uses.
const _: () = assert!(
    LAYOUT_64.violation().is_none(),
    "LAYOUT_64 is inconsistent; the layout tests name the rule"
);
const _: () = assert!(
    LAYOUT_32.violation().is_none(),
    "LAYOUT_32 is inconsistent; the layout tests name the rule"
);
const _: () = assert!(
    LAYOUT_MIPS32.violation().is_none(),
    "LAYOUT_MIPS32 is inconsistent; the layout tests name the rule"
);
const _: () = assert!(
    LAYOUT_MIPS64.violation().is_none(),
    "LAYOUT_MIPS64 is inconsistent; the layout tests name the rule"
);

pub use arch::LAYOUT;

/// Base of the direct map of all physical RAM.
///
/// Physical address `p` is readable at `PHYSMAP_BASE + (p - physmap_phys)`
/// once the loader's page tables are live, and stays that way for the life of
/// the kernel. See [`BootInfo::physmap_phys`].
pub const PHYSMAP_BASE: u64 = LAYOUT.physmap_base;

/// End of the direct map, exclusive.
pub const PHYSMAP_END: u64 = LAYOUT.physmap_end;

/// Base of the kernel's dynamic virtual allocation area.
pub const KERNEL_VMAP_BASE: u64 = LAYOUT.vmap_base;

/// Size of the kernel's dynamic virtual allocation area, in bytes.
pub const KERNEL_VMAP_SIZE: u64 = LAYOUT.vmap_size;

/// Bytes at the bottom of the vmap area reserved for early boot's fixed
/// windows. See [`Layout::vmap_reserved`].
pub const KERNEL_VMAP_RESERVED: u64 = LAYOUT.vmap_reserved;

/// Where the kernel image is linked. `src/kernel/build.rs` tells the linker the
/// same number, and the loader refuses a kernel linked anywhere else. It is
/// also where the image runs when it does not move; when it does (KASLR), it
/// runs at one of [`Layout::kernel_slots`] above this.
pub const KERNEL_VIRT_BASE: u64 = LAYOUT.kernel_base;

/// The lowest kernel address.
pub const KERNEL_HALF_BASE: u64 = LAYOUT.kernel_half;

/// Highest user virtual address, exclusive.
pub const USER_VIRT_END: u64 = LAYOUT.user_end;

/// The page size every architecture is configured for.
pub const PAGE_SIZE: u64 = 4096;

/// The alignment of the direct map's physical origin.
///
/// Two mebibytes, so the loader can map it with blocks rather than pages on
/// every architecture: a direct map whose first byte is halfway through a
/// block is 512 page descriptors where there should have been one.
pub const PHYSMAP_ALIGN: u64 = 2 * 1024 * 1024;

/// The stack the loader hands the kernel, in bytes. Replaced by a guard-paged
/// per-CPU stack as soon as the kernel can allocate one.
pub const BOOT_STACK_SIZE: u64 = 64 * 1024;

/// True if `addr` is in the part of the address space reserved for the kernel.
#[must_use]
pub const fn is_kernel_address(addr: u64) -> bool {
    addr >= KERNEL_HALF_BASE
}

/// True if `addr` is a valid user virtual address.
#[must_use]
pub const fn is_user_address(addr: u64) -> bool {
    addr < USER_VIRT_END
}

/// The physical origin a direct map should have, given the lowest physical
/// address of RAM: that address, rounded down to [`PHYSMAP_ALIGN`].
///
/// Zero on x86-64, where RAM starts at zero. A gibibyte on QEMU's Arm `virt`
/// machines, whose first gibibyte is flash and device registers — which a
/// direct map from zero would have covered, as cacheable memory, at the cost
/// of a quarter of a 32-bit kernel's half.
#[must_use]
pub const fn physmap_origin(lowest_ram: u64) -> u64 {
    lowest_ram & !(PHYSMAP_ALIGN - 1)
}

/// The direct-map address of `phys`, for a direct map whose physical origin
/// is `physmap_phys`.
///
/// `phys` must not be below the origin; nothing below it is mapped, and the
/// subtraction says so by overflowing rather than by wrapping into an address
/// that happens to be mapped.
#[must_use]
pub const fn direct_map_address(physmap_phys: u64, phys: u64) -> u64 {
    PHYSMAP_BASE + (phys - physmap_phys)
}

/// The runs of physical memory a direct map spanning `len` bytes from
/// `origin` actually translates: everything the memory map describes, other
/// than device registers, merged where regions touch, in ascending order.
///
/// The span runs from the lowest RAM to the highest, and between RAM banks it
/// can hold device registers, or nothing at all. A mapping over those is
/// normal, cacheable memory to the processor, which on the Arm pair licenses
/// it to read ahead and speculate into registers that have side effects. So
/// what the memory map does not describe as memory stays unmapped.
///
/// Reserved regions are memory, and kept: firmware tables live in them on
/// some machines, and the kernel reads ACPI through the direct map.
///
/// `regions` may be in any order — firmware's map is not sorted until the
/// loader copies it — which is why it is cloned and rescanned rather than
/// walked once. A map is a few hundred regions at most.
pub fn direct_map_runs<I>(regions: I, origin: u64, len: u64) -> DirectMapRuns<I>
where
    I: Iterator<Item = MemRegion> + Clone,
{
    DirectMapRuns {
        regions,
        cursor: origin,
        end: origin.saturating_add(len),
    }
}

/// Bytes of an ACPI 2.0 root system description pointer, the longer of its
/// two forms; the 1.0 form is the first 20 of them.
pub const RSDP_LEN: u64 = 36;

/// The whole pages holding an RSDP at `rsdp`, as a region the direct map has
/// to translate whatever the memory map says, or `None` when there is none.
///
/// The RSDP is the one firmware table the kernel is handed a pointer to
/// rather than finds inside another table, and on a PC it is often in the
/// legacy BIOS area between `0xE0000` and `0xFFFFF`, which a UEFI memory map
/// is free not to describe. The tables it leads to are required to live in
/// described ACPI or reserved memory; it is not. Chained onto the regions
/// given to [`direct_map_runs`], it is mapped whether or not firmware
/// described it, and merged with the region around it when firmware did.
#[must_use]
pub fn rsdp_region(rsdp: u64) -> Option<MemRegion> {
    if rsdp == 0 {
        return None;
    }
    let base = rsdp & !(PAGE_SIZE - 1);
    let end = rsdp
        .checked_add(RSDP_LEN)?
        .checked_next_multiple_of(PAGE_SIZE)?;
    Some(MemRegion {
        base,
        len: end - base,
        kind: MemKind::Reserved,
        reserved: 0,
    })
}

/// The iterator [`direct_map_runs`] returns, yielding `(base, len)` pairs.
#[derive(Clone, Debug)]
pub struct DirectMapRuns<I> {
    regions: I,
    /// Everything below this has been yielded or skipped.
    cursor: u64,
    /// One past the last address the direct map spans.
    end: u64,
}

impl<I> Iterator for DirectMapRuns<I>
where
    I: Iterator<Item = MemRegion> + Clone,
{
    type Item = (u64, u64);

    fn next(&mut self) -> Option<(u64, u64)> {
        let cursor = self.cursor;
        let mapped = |region: &MemRegion| region.kind != MemKind::Mmio && region.len != 0;

        // The lowest described address at or above the cursor. A region that
        // straddles the cursor starts the run at the cursor itself.
        let start = self
            .regions
            .clone()
            .filter(|region| mapped(region) && region.end() > cursor)
            .map(|region| region.base.max(cursor))
            .min()?;
        if start >= self.end {
            self.cursor = self.end;
            return None;
        }

        // Grow the run while some region begins inside it, or exactly at its
        // end, and reaches further.
        let mut run_end = start;
        while let Some(further) = self
            .regions
            .clone()
            .filter(|region| mapped(region) && region.base <= run_end && region.end() > run_end)
            .map(|region| region.end())
            .max()
        {
            run_end = further;
        }

        let run_end = run_end.min(self.end);
        self.cursor = run_end;
        Some((start, run_end - start))
    }
}

/// The physical span of a kernel image's text and read-only data, from its
/// loadable segments as `(first byte, one past the last, writable)`: the
/// smallest span holding every segment that is not writable, or `None` if
/// there is none.
///
/// The direct map aliases every byte of RAM, the image's own included. An
/// alias of the text that can be written is a way to change the kernel's code
/// that never touches the image mapping, whose W^X then protects nothing; so
/// both loaders map this span of the direct map read only. The image's data
/// and `.bss` stay writable there: they are writable in the image mapping
/// anyway, and the kernel's early page tables are in `.bss` and are written
/// through the direct map.
///
/// # Errors
///
/// A writable segment inside the span. The span would have to be cut around
/// it, and the link script's order — text, read-only data, then data — says
/// that cannot happen; a script that broke the order would otherwise get a
/// read-only direct map over data the kernel writes through it.
pub fn read_only_span<I>(segments: I) -> Result<Option<(u64, u64)>, &'static str>
where
    I: Iterator<Item = (u64, u64, bool)> + Clone,
{
    let sealed = segments.clone().filter(|&(_, _, writable)| !writable);
    let base = sealed.clone().map(|(base, _, _)| base).min();
    let end = sealed.map(|(_, end, _)| end).max();
    let (Some(base), Some(end)) = (base, end) else {
        return Ok(None);
    };
    if segments
        .filter(|&(_, _, writable)| writable)
        .any(|(from, to, _)| from < end && to > base)
    {
        return Err("a writable kernel segment lies between the read-only ones");
    }
    Ok(Some((base, end)))
}

/// One run of the direct map, as [`direct_map_runs`] yields it, cut around
/// `sealed`, the span [`read_only_span`] found: the part below it, the part
/// inside it and the part above it, each as `(base, len, read_only)` and each
/// `None` where it is empty.
///
/// Three pieces rather than a list, because a run and a span have at most
/// that many; the mapper picks the largest block that fits each piece, so the
/// cost of the cut is a table or two of 4 KiB pages at its two edges.
#[must_use]
pub fn split_run(
    (base, len): (u64, u64),
    sealed: Option<(u64, u64)>,
) -> [Option<(u64, u64, bool)>; 3] {
    let end = base.saturating_add(len);
    let piece =
        |from: u64, to: u64, read_only: bool| (from < to).then_some((from, to - from, read_only));
    let Some((seal_base, seal_end)) = sealed else {
        return [piece(base, end, false), None, None];
    };
    let inside_base = seal_base.clamp(base, end);
    let inside_end = seal_end.clamp(inside_base, end);
    [
        piece(base, inside_base, false),
        piece(inside_base, inside_end, true),
        piece(inside_end, end, false),
    ]
}

// ---------------------------------------------------------------------------
// The loader's identity map
// ---------------------------------------------------------------------------

/// Which tree the loader's transient identity mapping of its own code lives in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IdentityTree {
    /// One of the loader's own, which the kernel drops whole: the low entries
    /// of the single tree on x86-64, the `TTBR0` regime on the two Arm
    /// architectures.
    Separate,
    /// The kernel's own. The addresses to be mapped are in the kernel's half,
    /// which is the only half that tree translates, so there is nowhere else
    /// for the mapping to go — and the kernel has to unmap it rather than
    /// abandon a table.
    Kernel,
    /// Neither. The loader's image is where the kernel's half is already
    /// spoken for, so what gets mapped is not the loader at all but a page
    /// holding a copy of the switch, placed in RAM below the split and mapped
    /// in the separate tree. The plan's `base` and `len` are then the range
    /// that page has to come from, not a mapping; the loader picks the page.
    Trampoline,
}

/// Where the loader may map its own code at its own address.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct IdentityPlan {
    /// The tree the mapping belongs in.
    pub tree: IdentityTree,
    /// Lowest address mapped. Physical and virtual are the same number here,
    /// which is the whole point of the mapping.
    pub base: u64,
    /// Bytes from there.
    pub len: u64,
}

/// Where a loader put the two kernel regions that move.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Placement {
    /// The direct map's base.
    pub physmap_base: u64,
    /// The kernel image's base.
    pub kernel_base: u64,
}

impl Placement {
    /// Both at their fixed addresses.
    #[must_use]
    pub const fn fixed(layout: &Layout) -> Placement {
        Placement {
            physmap_base: layout.physmap_base,
            kernel_base: layout.kernel_base,
        }
    }
}

/// True if `a_start..a_end` and `b_start..b_end` share an address.
const fn overlaps(a_start: u64, a_end: u64, b_start: u64, b_end: u64) -> bool {
    a_start < b_end && b_start < a_end
}

impl Layout {
    /// Decide where the loader's identity map goes on a machine with this
    /// memory.
    ///
    /// The instruction after the one that installs the loader's tables is
    /// fetched from the address it would have been fetched from before them,
    /// so something has to map the loader's own code at its own address for
    /// the length of the switch. Which tree can hold that mapping depends on
    /// where the machine keeps its RAM:
    ///
    /// * **All of it below the split**, which is every machine QEMU boots
    ///   here. The loader maps all of RAM in a tree of its own: a handful of
    ///   tables, and it keeps the identity map a separate thing that is
    ///   dropped whole.
    /// * **RAM above the split**, which is the STM32MP157 with its DDR at
    ///   3 GiB. Those addresses are the kernel's half, so only the kernel's
    ///   tree translates them, and what gets mapped is the loader's image
    ///   alone rather than all of RAM.
    ///
    /// * **The loader's image under a kernel region**, on a machine that also
    ///   has RAM below the split — QEMU's `virt` with 2 GiB, whose direct map
    ///   runs over the addresses firmware loaded the loader at. Nothing can map
    ///   the loader where it is, so a copy of the switch is run from a page
    ///   below the split instead; see [`IdentityTree::Trampoline`].
    ///
    /// `physmap_phys` and `physmap_len` are the direct map, which is also the
    /// RAM the first case maps; `loader_base` and `loader_len` are the loader
    /// image as firmware placed it; `kernel_len` is the kernel image, which is
    /// at [`Layout::kernel_base`] by construction.
    ///
    /// # Errors
    ///
    /// When the loader's image sits where the kernel's address space is
    /// already spoken for *and* the machine has no RAM below the split to put
    /// a trampoline in, naming the region it collided with. Each of those has
    /// a different answer — move the direct map, move the image, move the
    /// arena — and none of them is this function's to choose.
    pub const fn plan_identity_map(
        &self,
        physmap_phys: u64,
        physmap_len: u64,
        loader_base: u64,
        loader_len: u64,
        kernel_len: u64,
    ) -> Result<IdentityPlan, &'static str> {
        self.plan_identity_map_in(
            Placement::fixed(self),
            physmap_phys,
            physmap_len,
            loader_base,
            loader_len,
            kernel_len,
        )
    }

    /// [`Layout::plan_identity_map`], with the direct map and the kernel image
    /// where `placed` says the loader put them this boot rather than at their
    /// fixed addresses.
    ///
    /// # Errors
    ///
    /// As [`Layout::plan_identity_map`].
    pub const fn plan_identity_map_in(
        &self,
        placed: Placement,
        physmap_phys: u64,
        physmap_len: u64,
        loader_base: u64,
        loader_len: u64,
        kernel_len: u64,
    ) -> Result<IdentityPlan, &'static str> {
        // Every byte of RAM is translatable through a tree of the loader's
        // own, so map all of it there, as every machine with RAM below the
        // split has always done.
        if physmap_phys + physmap_len <= self.user_end {
            return Ok(IdentityPlan {
                tree: IdentityTree::Separate,
                base: physmap_phys,
                len: physmap_len,
            });
        }

        // Otherwise only the loader's own image is mapped, by whole pages,
        // because that is all the switch fetches through.
        let base = loader_base & !(PAGE_SIZE - 1);
        let end = (loader_base + loader_len + PAGE_SIZE - 1) & !(PAGE_SIZE - 1);

        if end <= self.user_end {
            return Ok(IdentityPlan {
                tree: IdentityTree::Separate,
                base,
                len: end - base,
            });
        }

        let collision = if base < self.user_end {
            Some("firmware placed the loader's image across the split between the halves")
        } else if overlaps(
            base,
            end,
            placed.physmap_base,
            placed.physmap_base + physmap_len,
        ) {
            Some("the loader's image is where the kernel's direct map already is")
        } else if overlaps(base, end, self.vmap_base, self.vmap_base + self.vmap_size) {
            Some("the loader's image is where the kernel's mapping arena already is")
        } else if overlaps(
            base,
            end,
            placed.kernel_base,
            placed.kernel_base + kernel_len,
        ) {
            Some("the loader's image is where the kernel image itself is")
        } else {
            None
        };
        if let Some(reason) = collision {
            // RAM starts below the split, so there is a page to run the switch
            // from that the separate tree can map at its own address.
            if physmap_phys < self.user_end {
                return Ok(IdentityPlan {
                    tree: IdentityTree::Trampoline,
                    base: physmap_phys,
                    len: self.user_end - physmap_phys,
                });
            }
            return Err(reason);
        }

        Ok(IdentityPlan {
            tree: IdentityTree::Kernel,
            base,
            len: end - base,
        })
    }
}

// ---------------------------------------------------------------------------
// Machine description
// ---------------------------------------------------------------------------

/// The CPU architecture the loader booted on.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Arch {
    /// 64-bit x86.
    X86_64 = 0,
    /// 64-bit Arm.
    AArch64 = 1,
    /// 32-bit Arm, ARMv7-A with the Large Physical Address Extension.
    Armv7a = 2,
    /// 64-bit RISC-V, RV64GC in supervisor mode under an SBI, with Sv48
    /// paging so that [`LAYOUT_64`] holds unchanged (`docs/riscv64.md`).
    Riscv64 = 3,
    /// 32-bit little-endian MIPS, release 2, with a software-filled
    /// translation buffer (`docs/mips32.md`).
    Mips32 = 4,
    /// 64-bit little-endian MIPS, release 1, with a software-filled
    /// translation buffer (`docs/mips64.md`).
    Mips64 = 5,
}

impl Arch {
    /// The `e_machine` value an ELF image for this architecture carries.
    #[must_use]
    pub const fn elf_machine(self) -> u16 {
        match self {
            Arch::X86_64 => 62,
            Arch::AArch64 => 183,
            Arch::Armv7a => 40,
            Arch::Riscv64 => 243,
            Arch::Mips32 | Arch::Mips64 => 8,
        }
    }

    /// The short name used in paths, log lines and target triples.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Arch::X86_64 => "x86_64",
            Arch::AArch64 => "aarch64",
            Arch::Armv7a => "armv7a",
            Arch::Riscv64 => "riscv64",
            Arch::Mips32 => "mips32",
            Arch::Mips64 => "mips64",
        }
    }
}

impl fmt::Display for Arch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// What a region of physical address space is being used for.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MemKind {
    /// Free for the kernel's frame allocator.
    Usable = 0,
    /// Firmware or hardware reserved; never hand out.
    Reserved = 1,
    /// ACPI tables, reclaimable once the kernel has parsed them.
    AcpiReclaim = 2,
    /// ACPI non-volatile storage, which must be preserved.
    AcpiNvs = 3,
    /// The loader's own code and data, reclaimable after early boot.
    Loader = 4,
    /// The loaded kernel image.
    Kernel = 5,
    /// The initial ramdisk.
    Initrd = 6,
    /// Page tables built by the loader; still live, so never reuse them.
    PageTables = 7,
    /// The stack the kernel is entered on.
    BootStack = 8,
    /// The boot info structure and the memory map array inside it.
    BootInfo = 12,
    /// The loader's copy of the flattened device tree, kept for the life of
    /// the system: stage 10 enumerates devices from it long after boot.
    DeviceTree = 13,
    /// The loader's copy of firmware's SMBIOS entry point and table, kept
    /// for the life of the system: sysfs shows it (`docs/DMI.md`).
    Smbios = 15,
    /// A linear framebuffer.
    Framebuffer = 9,
    /// A device `MMIO` aperture.
    Mmio = 10,
    /// Memory the firmware reported as bad.
    Defective = 11,
    /// The region the kernel keeps its log in across a reset ([`pstore`]):
    /// RAM, direct-mapped, never free and never reclaimed.
    Pstore = 14,
    /// A page the loader kept out of use because the boot before retired
    /// it or a machine-check bank names it (`docs/MACHINE-CHECK-RESTART.md`
    /// §2.5): never free, never reclaimed, and not RAM to the kernel, so the
    /// direct map does not translate it and no speculative read reaches a
    /// poisoned line. Distinct from [`MemKind::Defective`], which is
    /// firmware's.
    BadFrame = 16,
}

impl MemKind {
    /// Regions the frame allocator may claim immediately at boot.
    #[must_use]
    pub const fn is_free_at_boot(self) -> bool {
        matches!(self, MemKind::Usable)
    }

    /// Regions that become free once early boot has finished with them.
    #[must_use]
    pub const fn is_reclaimable(self) -> bool {
        matches!(self, MemKind::Loader | MemKind::AcpiReclaim)
    }

    /// Regions that are real RAM, whether or not they are free.
    ///
    /// This is what the direct map has to cover and what "total memory"
    /// counts, so it is deliberately conservative. `AcpiReclaim` and `AcpiNvs`
    /// are included — the tables the kernel has to read live there. `Reserved`
    /// is **not**, and that is the important half: UEFI reports firmware- and
    /// hardware-reserved apertures under that type, and on QEMU's q35 one of
    /// them sits at 1 TiB. Counting it as RAM makes the direct map a thousand
    /// times larger than the machine, which is not a subtle failure but is a
    /// confusing one — it appears as the page table pool running out.
    #[must_use]
    pub const fn is_ram(self) -> bool {
        !matches!(
            self,
            MemKind::Reserved | MemKind::Mmio | MemKind::Defective | MemKind::BadFrame
        )
    }
}

/// One entry of the physical memory map.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct MemRegion {
    /// First physical address in the region, page aligned.
    pub base: u64,
    /// Length in bytes, a multiple of [`PAGE_SIZE`].
    pub len: u64,
    /// What the region is for.
    pub kind: MemKind,
    /// Padding, so the struct has the same layout under every ABI. Zero.
    pub reserved: u32,
}

impl MemRegion {
    /// One past the last physical address in the region.
    #[must_use]
    pub const fn end(&self) -> u64 {
        self.base.wrapping_add(self.len)
    }

    /// Number of [`PAGE_SIZE`] frames the region covers.
    #[must_use]
    pub const fn frames(&self) -> u64 {
        self.len / PAGE_SIZE
    }

    /// True if `addr` falls inside the region.
    #[must_use]
    pub const fn contains(&self, addr: u64) -> bool {
        addr >= self.base && addr < self.end()
    }
}

/// Pixel layout of a linear framebuffer.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PixelFormat {
    /// Blue, green, red, unused — the usual UEFI graphics output format.
    Bgrx8888 = 0,
    /// Red, green, blue, unused.
    Rgbx8888 = 1,
    /// Something else, or no framebuffer.
    Unknown = 2,
}

/// A linear framebuffer the firmware left us.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Framebuffer {
    /// Physical address of the first pixel, or 0 if there is no framebuffer.
    pub phys: u64,
    /// Size of the framebuffer in bytes.
    pub size: u64,
    /// Visible width in pixels.
    pub width: u32,
    /// Visible height in pixels.
    pub height: u32,
    /// Pixels — not bytes — from the start of one scanline to the next.
    pub stride: u32,
    /// Pixel layout.
    pub format: PixelFormat,
    /// Nonzero when the framebuffer lies in memory the frame allocator will
    /// own: boot-services data, as UEFI's virtio-gpu driver allocates its
    /// framebuffer, rather than a reserved region or a device's aperture.
    /// Pixels written there land in frames the kernel has handed to someone
    /// else, and once a driver owns the device nobody sees them, so the panic
    /// screen draws only when this is 0, and the display core reads the same
    /// field before it publishes a card. The loader sets it from the final
    /// memory map with [`allocator_owns`].
    pub reclaimable: u32,
    /// Zero.
    pub reserved: u32,
}

impl Framebuffer {
    /// The value used when firmware offered no graphics output.
    pub const NONE: Framebuffer = Framebuffer {
        phys: 0,
        size: 0,
        width: 0,
        height: 0,
        stride: 0,
        format: PixelFormat::Unknown,
        reclaimable: 0,
        reserved: 0,
    };

    /// True if there is a framebuffer to draw on.
    #[must_use]
    pub const fn is_present(&self) -> bool {
        self.phys != 0 && self.width != 0 && self.height != 0
    }

    /// True if the framebuffer lies in memory the frame allocator will own.
    #[must_use]
    pub const fn is_reclaimable(&self) -> bool {
        self.reclaimable != 0
    }
}

/// Whether the frame allocator will own any page of `len` bytes at `base`,
/// given the memory map `regions`: whether any region of a kind it claims at
/// boot or after early boot overlaps the range. A range no region describes,
/// such as a device's aperture, is not the allocator's.
pub fn allocator_owns(regions: impl IntoIterator<Item = MemRegion>, base: u64, len: u64) -> bool {
    let end = base.saturating_add(len);
    regions.into_iter().any(|region| {
        let region_end = region.base.saturating_add(region.len);
        (region.kind.is_free_at_boot() || region.kind.is_reclaimable())
            && region.base < end
            && base < region_end
    })
}

/// Mark `len` bytes at `base` as `kind` in the first `count` entries of
/// `regions`, sorted by address, splitting the one region that holds the
/// range into up to three; the new count, or `None` when no single region
/// holds the whole range or the slice has no room for the split.
///
/// The loader allocates everything as firmware's loader data, because the
/// N150's AMI firmware hangs in `exit_boot_services` once memory of an
/// OS-defined type exists; the kernel learns which loader data is its image,
/// its tables or its initramfs from this instead.
pub fn retag(
    regions: &mut [MemRegion],
    count: usize,
    base: u64,
    len: u64,
    kind: MemKind,
) -> Option<usize> {
    let end = base.checked_add(len)?;
    let at = regions
        .get(..count)?
        .iter()
        .position(|region| region.base <= base && end <= region.base.saturating_add(region.len))?;
    let holder = *regions.get(at)?;
    let holder_end = holder.base + holder.len;
    let mut pieces = [holder; 3];
    let mut made = 0;
    for (from, to, piece_kind) in [
        (holder.base, base, holder.kind),
        (base, end, kind),
        (end, holder_end, holder.kind),
    ] {
        if from < to {
            let slot = pieces.get_mut(made)?;
            *slot = MemRegion {
                base: from,
                len: to - from,
                kind: piece_kind,
                reserved: 0,
            };
            made += 1;
        }
    }
    let grown = count + made - 1;
    if grown > regions.len() {
        return None;
    }
    // Move what follows the holder up to make room, then put the pieces in.
    regions.copy_within(at + 1..count, at + made);
    regions
        .get_mut(at..at + made)?
        .copy_from_slice(pieces.get(..made)?);
    Some(grown)
}

// ---------------------------------------------------------------------------
// The hand-off structure
// ---------------------------------------------------------------------------

/// Everything the kernel learns from firmware, assembled by the loader.
///
/// Fields named for an address without a `_phys` suffix — `regions`,
/// `cmdline`, the boot stack — are *virtual* addresses valid in the page
/// tables the loader installed before jumping to the kernel, which is to say
/// inside the direct map at [`PHYSMAP_BASE`]. Fields named `_phys` are
/// physical. None of them is a pointer type, so the structure is the same
/// 360 bytes on every word width.
///
/// Read it through [`BootInfo::validate`] rather than field by field.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BootInfo {
    /// Must equal [`BOOTINFO_MAGIC`].
    pub magic: u64,
    /// Must equal [`BOOTINFO_VERSION`].
    pub version: u32,
    /// The architecture the loader ran on.
    pub arch: Arch,

    /// Virtual address of `regions_len` [`MemRegion`]s, sorted by base and
    /// non-overlapping.
    pub regions: u64,
    /// Number of entries `regions` holds.
    pub regions_len: u64,

    /// Base of the direct physical map: one of [`Layout::physmap_slots`], a
    /// different one each boot when the loader randomises, and
    /// [`PHYSMAP_BASE`] when it does not.
    pub physmap_base: u64,
    /// The physical address that appears at `physmap_base`: the lowest RAM
    /// address, rounded down to [`PHYSMAP_ALIGN`]. Nothing below it is in the
    /// direct map.
    pub physmap_phys: u64,
    /// Bytes of physical address space the direct map spans, from
    /// `physmap_phys` up. Inside the span, only what the memory map describes
    /// as memory is mapped: device registers and undescribed holes between RAM
    /// banks are not. See [`direct_map_runs`].
    pub physmap_len: u64,

    /// Physical address the kernel image was loaded at.
    pub kernel_phys: u64,
    /// Virtual address the kernel image is mapped at: its link address
    /// ([`Kaslr::link`]) or one of [`Layout::kernel_slots`].
    pub kernel_virt: u64,
    /// Size of the kernel image in bytes, page rounded.
    pub kernel_len: u64,

    /// Physical address of the root page table for the kernel half: the
    /// x86-64 PML4, the AArch64 `TTBR1_EL1` table, or the ARMv7-A level-1
    /// table whose last two entries `TTBR1` translates through.
    pub root_table_phys: u64,
    /// Physical address of the identity-mapping `TTBR0` table on the two Arm
    /// architectures. Zero on x86-64, where one table covers both halves.
    pub ttbr0_phys: u64,
    /// Physical address of the loader's own image, where the loader had to map
    /// it at that same address inside the *kernel's* tree; 0 when the identity
    /// map was a tree of its own, which is every machine whose RAM is below the
    /// split. [`Layout::plan_identity_map`] decides which, and the kernel
    /// unmaps this where it drops the identity map.
    pub loader_alias_phys: u64,
    /// Length of that mapping in bytes, or 0 when there is none.
    pub loader_alias_len: u64,

    /// Top of the stack the kernel is entered on, 16-byte aligned.
    pub boot_stack_top: u64,
    /// Size of that stack in bytes.
    pub boot_stack_size: u64,

    /// The framebuffer, or [`Framebuffer::NONE`].
    pub framebuffer: Framebuffer,

    /// Physical address of the initial ramdisk, or 0 if there is none.
    pub initrd_phys: u64,
    /// Length of the initial ramdisk in bytes.
    pub initrd_len: u64,

    /// Physical address of the ACPI RSDP, or 0 if firmware offered none.
    pub rsdp: u64,
    /// Physical address of the loader's copy of the flattened device tree, or
    /// 0. A copy, in memory the map reports as [`MemKind::DeviceTree`], because
    /// firmware's own tends to live somewhere the kernel would reclaim.
    pub dtb: u64,
    /// Length of that copy in bytes.
    pub dtb_len: u64,
    /// Physical address of the UEFI system table. Boot services are gone by
    /// the time the kernel sees this; runtime services are still callable.
    pub uefi_system_table: u64,

    /// Virtual address of `cmdline_len` bytes of UTF-8 kernel command line,
    /// or 0.
    pub cmdline: u64,
    /// Length of the command line in bytes.
    pub cmdline_len: u64,

    /// Nanoseconds since the Unix epoch when the loader asked firmware, if
    /// [`FIRMWARE_TIME`] is set. Firmware keeps local time or UTC as the
    /// machine's owner set it; a time zone it does not know is read as UTC.
    pub firmware_time: i64,
    /// Random bytes from firmware, if [`FIRMWARE_SEED`] is set; zeros if not.
    pub firmware_seed: [u8; 32],
    /// Which of the two above firmware provided: [`FIRMWARE_TIME`] and
    /// [`FIRMWARE_SEED`].
    pub firmware_flags: u64,
    /// How many random bytes firmware gave, folded into
    /// [`BootInfo::firmware_seed`] by exclusive or, if [`FIRMWARE_SEED`] is
    /// set: 32 from `EFI_RNG_PROTOCOL`, 8 from the Pixel 7's bootloader. More
    /// than 32 are worth no more than 32, since the seed holds no more.
    pub firmware_seed_len: u64,

    /// What the loader did about layout randomisation, and with what.
    pub kaslr: Kaslr,

    /// Physical address of the region the kernel keeps its log in across a
    /// reset ([`pstore`]), inside a [`MemKind::Pstore`] entry of the map; 0
    /// when there is none.
    pub pstore_phys: u64,
    /// Its length in bytes, header page included; 0 when there is none.
    pub pstore_len: u64,

    /// Physical address of the loader's copy of firmware's SMBIOS entry point
    /// and structure table, or 0 if firmware offered none the loader accepted.
    /// The entry point is in the first [`SMBIOS_ENTRY_BYTES`], the table after
    /// them, in memory the map reports as [`MemKind::Smbios`].
    pub smbios: u64,
    /// Length of that copy in bytes: [`SMBIOS_ENTRY_BYTES`] and the table's.
    pub smbios_len: u64,
}

// The claim the module documentation makes, asserted where it can fail: a
// field whose size follows the pointer width would break it, and the loader
// and the host tests would then disagree about a layout neither of them sees.
const _: () = assert!(
    size_of::<BootInfo>() == 360,
    "BootInfo must be laid out identically on every word width"
);
const _: () = assert!(
    align_of::<BootInfo>() == 8,
    "BootInfo must be eight-byte aligned on every ABI"
);
const _: () = assert!(
    size_of::<MemRegion>() == 24,
    "MemRegion must be laid out identically on every word width"
);

/// Why a [`BootInfo`] was rejected.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BootInfoError {
    /// The magic number was wrong: this is not a `BootInfo` at all.
    BadMagic,
    /// The loader and the kernel were built from different versions of this
    /// file. Carries the version the loader wrote.
    VersionMismatch(u32),
    /// The memory map address was zero, or its length zero.
    NoMemoryMap,
    /// The direct map does not start on one of [`Layout::physmap_slots`], or
    /// runs out of its region.
    PhysmapMismatch,
    /// The direct map's physical origin is not a multiple of
    /// [`PHYSMAP_ALIGN`].
    PhysmapMisaligned,
    /// The direct map claims to cover more than its region of the address
    /// space can hold.
    PhysmapTooLarge,
    /// The command line was not valid UTF-8.
    CmdlineNotUtf8,
    /// The kernel image is not inside its region, not page aligned, or the
    /// link address the loader reports is not the one the kernel was built
    /// with.
    KernelOutsideRegion,
    /// The top of the vmap arena is not one of [`Layout::vmap_ends`].
    VmapOutsideRegion,
}

impl fmt::Display for BootInfoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BootInfoError::BadMagic => f.write_str("boot info magic is wrong"),
            BootInfoError::VersionMismatch(found) => {
                write!(
                    f,
                    "boot info version {found}, kernel wants {BOOTINFO_VERSION}"
                )
            }
            BootInfoError::NoMemoryMap => f.write_str("boot info carries no memory map"),
            BootInfoError::PhysmapMismatch => {
                f.write_str("direct map is not on a slot of its region")
            }
            BootInfoError::PhysmapMisaligned => {
                f.write_str("direct map's physical origin is not 2 MiB aligned")
            }
            BootInfoError::PhysmapTooLarge => {
                f.write_str("direct map is larger than its region of the address space")
            }
            BootInfoError::CmdlineNotUtf8 => f.write_str("kernel command line is not UTF-8"),
            BootInfoError::KernelOutsideRegion => {
                f.write_str("kernel image is not where its region and link address allow")
            }
            BootInfoError::VmapOutsideRegion => {
                f.write_str("vmap arena's top is not one the layout allows")
            }
        }
    }
}

impl BootInfo {
    /// Check the hand-off and produce a view whose accessors are safe.
    ///
    /// This is the only place the addresses in it are dereferenced, so it is
    /// the only place that has to be reasoned about.
    ///
    /// # Safety
    ///
    /// `self.regions` must be the address of `self.regions_len` initialised
    /// [`MemRegion`]s, and `self.cmdline` of `self.cmdline_len` initialised
    /// bytes, both mapped and immutable for as long as the returned
    /// [`BootView`] lives. The loader guarantees this by construction; nothing
    /// else should call it.
    pub unsafe fn validate(&self) -> Result<BootView<'_>, BootInfoError> {
        if self.magic != BOOTINFO_MAGIC {
            return Err(BootInfoError::BadMagic);
        }
        if self.version != BOOTINFO_VERSION {
            return Err(BootInfoError::VersionMismatch(self.version));
        }
        if self.regions == 0 || self.regions_len == 0 {
            return Err(BootInfoError::NoMemoryMap);
        }
        if !self.physmap_phys.is_multiple_of(PHYSMAP_ALIGN) {
            return Err(BootInfoError::PhysmapMisaligned);
        }
        if self.physmap_len > PHYSMAP_END - PHYSMAP_BASE {
            return Err(BootInfoError::PhysmapTooLarge);
        }
        if self.physmap_base < PHYSMAP_BASE
            || !(self.physmap_base - PHYSMAP_BASE).is_multiple_of(LAYOUT.physmap_granule())
            || self.physmap_base > PHYSMAP_END - self.physmap_len
        {
            return Err(BootInfoError::PhysmapMismatch);
        }
        if self.kaslr.link != KERNEL_VIRT_BASE
            || self.kernel_virt < KERNEL_VIRT_BASE
            || !self.kernel_virt.is_multiple_of(PAGE_SIZE)
            || LAYOUT
                .kernel_ceiling()
                .checked_sub(self.kernel_virt)
                .is_none_or(|room| self.kernel_len > room)
        {
            return Err(BootInfoError::KernelOutsideRegion);
        }
        if !LAYOUT.is_vmap_end(self.kaslr.vmap_end) {
            return Err(BootInfoError::VmapOutsideRegion);
        }

        // The addresses were exposed by whoever wrote them — the loader, or a
        // test — and are taken back with the provenance that exposure left.
        let regions = core::ptr::with_exposed_provenance::<MemRegion>(self.regions as usize);
        // SAFETY: the caller's contract is exactly that this address and length
        // describe an initialised, immutable array.
        let regions = unsafe { core::slice::from_raw_parts(regions, self.regions_len as usize) };

        let cmdline = if self.cmdline == 0 || self.cmdline_len == 0 {
            ""
        } else {
            let bytes = core::ptr::with_exposed_provenance::<u8>(self.cmdline as usize);
            // SAFETY: as above, for the command line bytes.
            let bytes = unsafe { core::slice::from_raw_parts(bytes, self.cmdline_len as usize) };
            core::str::from_utf8(bytes).map_err(|_| BootInfoError::CmdlineNotUtf8)?
        };

        Ok(BootView {
            info: self,
            regions,
            cmdline,
        })
    }
}

/// A validated [`BootInfo`]: same data, safe to read.
#[derive(Clone, Copy, Debug)]
pub struct BootView<'a> {
    info: &'a BootInfo,
    regions: &'a [MemRegion],
    cmdline: &'a str,
}

impl<'a> BootView<'a> {
    /// The time of day firmware gave the loader, in nanoseconds since the epoch, or 0
    /// when it had no clock: what linuxd's boot page carries.
    #[must_use]
    pub const fn wall_clock(&self) -> u64 {
        if self.info.firmware_flags & FIRMWARE_TIME == 0 || self.info.firmware_time < 0 {
            0
        } else {
            self.info.firmware_time as u64
        }
    }

    /// A view for a program above the kernel: linuxd's load asks it the command
    /// line and little else (`docs/microkernel/M5-LIFT.md` §6).
    #[must_use]
    pub const fn from_parts(
        info: &'a BootInfo,
        regions: &'a [MemRegion],
        cmdline: &'a str,
    ) -> BootView<'a> {
        BootView {
            info,
            regions,
            cmdline,
        }
    }

    /// The raw hand-off structure, for the fields without an accessor.
    #[must_use]
    pub const fn raw(&self) -> &'a BootInfo {
        self.info
    }

    /// The physical memory map, sorted by base address.
    #[must_use]
    pub const fn regions(&self) -> &'a [MemRegion] {
        self.regions
    }

    /// The kernel command line, possibly empty.
    #[must_use]
    pub const fn cmdline(&self) -> &'a str {
        self.cmdline
    }

    /// The architecture the loader ran on.
    #[must_use]
    pub const fn arch(&self) -> Arch {
        self.info.arch
    }

    /// Total bytes of RAM the firmware reported, free or not.
    #[must_use]
    pub fn total_ram(&self) -> u64 {
        self.regions
            .iter()
            .filter(|region| region.kind.is_ram())
            .map(|region| region.len)
            .sum()
    }

    /// Bytes the frame allocator can claim at boot.
    #[must_use]
    pub fn usable_ram(&self) -> u64 {
        self.regions
            .iter()
            .filter(|region| region.kind.is_free_at_boot())
            .map(|region| region.len)
            .sum()
    }

    /// One past the highest physical address of real RAM.
    ///
    /// The direct map has to cover at least this much.
    #[must_use]
    pub fn max_ram_address(&self) -> u64 {
        self.regions
            .iter()
            .filter(|region| region.kind.is_ram())
            .map(MemRegion::end)
            .max()
            .unwrap_or(0)
    }

    /// One past the highest physical address the direct map covers.
    ///
    /// Below [`BootView::max_ram_address`] only on a 32-bit machine with more
    /// RAM than its direct map can hold, where the difference is memory the
    /// kernel cannot reach and does not pretend to.
    #[must_use]
    pub const fn physmap_limit(&self) -> u64 {
        self.info.physmap_phys + self.info.physmap_len
    }

    /// Where the frame allocator's `bytes`-long per-frame array can go: the
    /// largest usable run of RAM *inside the direct map* that holds it.
    ///
    /// The kernel zeroes the array through the direct map before there is any
    /// other way to reach physical memory, so a host region the direct map
    /// does not cover is not a smaller mistake than no region at all. On a
    /// 32-bit machine with more RAM than its direct map, the longest usable
    /// region can lie wholly above the limit, and zeroing "its" direct-map
    /// address lands on whatever is mapped past the end — the kernel image.
    ///
    /// Each usable region is clipped to the direct map first, page-rounded
    /// inwards, and only then compared. `None` if no clipped region is long
    /// enough.
    #[must_use]
    pub fn page_array_host(&self, bytes: u64) -> Option<MemRegion> {
        let floor = self.info.physmap_phys.next_multiple_of(PAGE_SIZE);
        let limit = self.physmap_limit() & !(PAGE_SIZE - 1);
        self.regions
            .iter()
            .filter(|region| region.kind.is_free_at_boot())
            .filter_map(|region| {
                let base = region.base.max(floor).next_multiple_of(PAGE_SIZE);
                let end = region.end().min(limit) & !(PAGE_SIZE - 1);
                // `then`, not `then_some`: the length is only a number once
                // the clipped region is known not to be empty.
                (end > base).then(|| MemRegion {
                    base,
                    len: end - base,
                    ..*region
                })
            })
            .filter(|region| region.len >= bytes)
            .max_by_key(|region| region.len)
    }

    /// The region containing `phys`, if the map describes one.
    #[must_use]
    pub fn region_of(&self, phys: u64) -> Option<&'a MemRegion> {
        self.regions.iter().find(|region| region.contains(phys))
    }

    /// The initial ramdisk as a physical address and length, if present.
    #[must_use]
    pub const fn initrd(&self) -> Option<(u64, u64)> {
        if self.info.initrd_phys == 0 || self.info.initrd_len == 0 {
            None
        } else {
            Some((self.info.initrd_phys, self.info.initrd_len))
        }
    }

    /// The loader's SMBIOS copy as a physical address and length, if present.
    #[must_use]
    pub const fn smbios(&self) -> Option<(u64, u64)> {
        if self.info.smbios == 0 || self.info.smbios_len == 0 {
            None
        } else {
            Some((self.info.smbios, self.info.smbios_len))
        }
    }

    /// The device tree as a physical address and length, if present.
    #[must_use]
    pub const fn device_tree(&self) -> Option<(u64, u64)> {
        if self.info.dtb == 0 || self.info.dtb_len == 0 {
            None
        } else {
            Some((self.info.dtb, self.info.dtb_len))
        }
    }

    /// The loader's identity mapping of its own image inside the kernel's own
    /// tree, if the machine needed one: an address that is both the virtual and
    /// the physical one, and a length.
    ///
    /// Present only where RAM is above the split between the two halves of the
    /// address space; see [`Layout::plan_identity_map`].
    #[must_use]
    pub const fn loader_alias(&self) -> Option<(u64, u64)> {
        if self.info.loader_alias_phys == 0 || self.info.loader_alias_len == 0 {
            None
        } else {
            Some((self.info.loader_alias_phys, self.info.loader_alias_len))
        }
    }

    /// Look up a `key=value` option on the kernel command line.
    ///
    /// Options are whitespace separated; the first match wins.
    #[must_use]
    pub fn option(&self, key: &str) -> Option<&'a str> {
        option_in(self.cmdline, key)
    }

    /// The region the kernel keeps its log in across a reset, as
    /// `(physical address, length)`, or `None` when the length is 0: an
    /// address with no length is no region, and is ignored. What the region
    /// is, the kernel checks for itself before it writes there.
    #[must_use]
    pub const fn pstore(&self) -> Option<(u64, u64)> {
        if self.info.pstore_len == 0 {
            None
        } else {
            Some((self.info.pstore_phys, self.info.pstore_len))
        }
    }

    /// True if the command line carries `flag` as a bare word.
    #[must_use]
    pub fn flag(&self, name: &str) -> bool {
        flag_in(self.cmdline, name)
    }
}

/// The kernel command line a loader read from a file, as the kernel will be
/// handed it: surrounding whitespace dropped, so the newline an editor adds is
/// not part of the last option.
///
/// # Errors
///
/// A file that is not UTF-8, which [`BootInfo::validate`] would refuse, or
/// whose text is longer than `capacity` bytes, the room the loader has for it.
pub fn command_line_from_file(bytes: &[u8], capacity: usize) -> Result<&str, &'static str> {
    let text = core::str::from_utf8(bytes).map_err(|_| "it is not UTF-8")?;
    let text = text.trim();
    if text.len() > capacity {
        return Err("it is longer than the room the boot info has for it");
    }
    Ok(text)
}

/// Look up a `key=value` option in a command line the caller already has.
///
/// The same grammar as [`BootView::option`], against a string from anywhere.
/// It exists because the loader does not fill the command line in on every
/// machine, while the Arm boards carry one regardless: U-Boot writes what it
/// was told to pass into the device tree's `/chosen/bootargs`, and a kernel
/// that already parsed the tree can read it from there. One grammar for both
/// sources means an option means the same thing whichever way it arrived.
#[must_use]
pub fn option_in<'a>(cmdline: &'a str, key: &str) -> Option<&'a str> {
    cmdline.split_whitespace().find_map(|word| {
        let (name, value) = word.split_once('=')?;
        (name == key).then_some(value)
    })
}

/// A size as Linux's `memparse` reads one from the command line: a decimal
/// number, or hexadecimal after `0x`, with an optional `K`, `M` or `G`
/// suffix in either case, each a power of 1024. `None` for anything else or
/// a size that does not fit.
#[must_use]
pub fn size_in(value: &str) -> Option<u64> {
    let (digits, shift) = match value.as_bytes().last()? {
        b'k' | b'K' => (value.get(..value.len() - 1)?, 10),
        b'm' | b'M' => (value.get(..value.len() - 1)?, 20),
        b'g' | b'G' => (value.get(..value.len() - 1)?, 30),
        _ => (value, 0),
    };
    let number = match digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
    {
        Some(hex) => u64::from_str_radix(hex, 16).ok()?,
        None => digits.parse::<u64>().ok()?,
    };
    number.checked_mul(1u64 << shift)
}

/// True if `cmdline` carries `name` as a bare word.
///
/// The companion to [`option_in`], and [`BootView::flag`]'s grammar.
#[must_use]
pub fn flag_in(cmdline: &str, name: &str) -> bool {
    cmdline.split_whitespace().any(|word| word == name)
}

/// The signature the loader calls.
///
/// Declared here so that a mismatch between the two programs is a type error on
/// both sides rather than a triple fault with nothing on the serial port.
pub type KernelEntry = extern "C" fn(bootinfo: *const BootInfo) -> !;

#[cfg(test)]
mod tests;
