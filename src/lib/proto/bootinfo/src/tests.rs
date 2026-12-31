//! Host tests of the crate.

use super::*;

#[test]
fn a_size_reads_as_memparse_reads_it() {
    assert_eq!(size_in("4096"), Some(4096));
    assert_eq!(size_in("1M"), Some(1 << 20));
    assert_eq!(size_in("256k"), Some(256 << 10));
    assert_eq!(size_in("2G"), Some(2 << 30));
    assert_eq!(size_in("0x10000"), Some(0x10000));
    for bad in ["", "M", "1T", "x", "-1", "0xzz", "99999999999999999999"] {
        assert_eq!(size_in(bad), None, "{bad}");
    }
    assert_eq!(size_in("18446744073709551615K"), None);
}

fn regions() -> [MemRegion; 4] {
    [
        MemRegion {
            base: 0,
            len: 0x1000,
            kind: MemKind::Reserved,
            reserved: 0,
        },
        MemRegion {
            base: 0x1000,
            len: 0x9F000,
            kind: MemKind::Usable,
            reserved: 0,
        },
        MemRegion {
            base: 0x10_0000,
            len: 0x3F00_0000,
            kind: MemKind::Usable,
            reserved: 0,
        },
        MemRegion {
            base: 0xFEC0_0000,
            len: 0x1000,
            kind: MemKind::Mmio,
            reserved: 0,
        },
    ]
}

fn boot_info(map: &[MemRegion], cmdline: &str) -> BootInfo {
    BootInfo {
        magic: BOOTINFO_MAGIC,
        version: BOOTINFO_VERSION,
        arch: Arch::X86_64,
        regions: map.as_ptr().expose_provenance() as u64,
        regions_len: map.len() as u64,
        physmap_base: PHYSMAP_BASE,
        physmap_phys: 0,
        physmap_len: 0x1_0000_0000,
        kernel_phys: 0x20_0000,
        kernel_virt: KERNEL_VIRT_BASE,
        kernel_len: 0x10_0000,
        root_table_phys: 0x1000,
        ttbr0_phys: 0,
        loader_alias_phys: 0,
        loader_alias_len: 0,
        boot_stack_top: KERNEL_VIRT_BASE,
        boot_stack_size: BOOT_STACK_SIZE,
        framebuffer: Framebuffer::NONE,
        initrd_phys: 0,
        initrd_len: 0,
        rsdp: 0,
        dtb: 0,
        dtb_len: 0,
        uefi_system_table: 0,
        cmdline: cmdline.as_ptr().expose_provenance() as u64,
        cmdline_len: cmdline.len() as u64,
        firmware_time: 0,
        firmware_seed: [0; 32],
        firmware_flags: 0,
        firmware_seed_len: 0,
        kaslr: Kaslr::fixed(&LAYOUT, KASLR_DECLINED),
        pstore_phys: 0,
        pstore_len: 0,
        smbios: 0,
        smbios_len: 0,
    }
}

#[test]
fn firmware_calendar_times_become_unix_nanoseconds() {
    const NANOS: i64 = 1_000_000_000;
    assert_eq!(unix_nanos(1970, 1, 1, 0, 0, 0, 0, 0), Some(0));
    assert_eq!(unix_nanos(1970, 1, 1, 0, 0, 1, 5, 0), Some(NANOS + 5));
    // `date -u -d 2026-09-16T21:50:45 +%s`.
    assert_eq!(
        unix_nanos(2026, 9, 16, 21, 50, 45, 0, 0),
        Some(1_789_595_445 * NANOS)
    );
    // The last day of a leap February, and the next morning.
    assert_eq!(
        unix_nanos(2024, 2, 29, 12, 0, 0, 0, 0),
        Some(1_709_208_000 * NANOS)
    );
    assert_eq!(
        unix_nanos(2024, 3, 1, 0, 0, 0, 0, 0),
        Some(1_709_251_200 * NANOS)
    );
    // An hour east of UTC is an hour earlier in UTC.
    assert_eq!(
        unix_nanos(2026, 9, 16, 22, 50, 45, 0, 60),
        Some(1_789_595_445 * NANOS)
    );
    // Before the epoch, and at the far end of the range.
    assert_eq!(unix_nanos(1969, 12, 31, 23, 59, 59, 0, 0), Some(-NANOS));
    assert_eq!(
        unix_nanos(2262, 1, 1, 0, 0, 0, 0, 0),
        Some(9_214_646_400 * NANOS)
    );
    assert_eq!(unix_nanos(2263, 1, 1, 0, 0, 0, 0, 0), None);
    for (year, month, day) in [
        (2023, 2, 29),
        (1900, 2, 29),
        (2026, 13, 1),
        (2026, 4, 31),
        (2026, 1, 0),
    ] {
        assert_eq!(
            unix_nanos(year, month, day, 0, 0, 0, 0, 0),
            None,
            "{year}-{month}-{day}"
        );
    }
    assert_eq!(unix_nanos(2026, 1, 1, 24, 0, 0, 0, 0), None);
    assert_eq!(unix_nanos(2026, 1, 1, 0, 0, 0, 1_000_000_000, 0), None);
    assert_eq!(
        unix_nanos(2000, 2, 29, 0, 0, 0, 0, 0),
        Some(951_782_400 * NANOS)
    );
}

#[test]
fn validates_a_well_formed_handoff() {
    let map = regions();
    let info = boot_info(&map, "console=ttyS0 quiet");
    // SAFETY: `map` and the command line outlive the view, and the
    // structure was built by `boot_info` above, so its addresses
    // describe exactly what it says they do.
    let view = unsafe { info.validate() }.unwrap();

    assert_eq!(
        view.regions().len(),
        4,
        "every region should survive validation"
    );
    assert_eq!(view.arch(), Arch::X86_64);
    assert_eq!(view.cmdline(), "console=ttyS0 quiet");
    assert_eq!(view.device_tree(), None);
}

#[test]
fn rejects_a_mismatched_version() {
    let map = regions();
    let mut info = boot_info(&map, "");
    info.version = BOOTINFO_VERSION + 1;
    assert_eq!(
        // SAFETY: `map` and the command line outlive the view, and the
        // structure was built by `boot_info` above, so its addresses
        // describe exactly what it says they do.
        unsafe { info.validate() }.unwrap_err(),
        BootInfoError::VersionMismatch(BOOTINFO_VERSION + 1),
        "a loader from another build must not be trusted"
    );
}

#[test]
fn rejects_the_version_before_the_pstore_fields() {
    let map = regions();
    let mut info = boot_info(&map, "");
    info.version = 7;
    assert_eq!(
        // SAFETY: as in `rejects_a_mismatched_version`.
        unsafe { info.validate() }.unwrap_err(),
        BootInfoError::VersionMismatch(7),
        "a version 7 loader writes no pstore fields, and must not be read as one that did"
    );
}

#[test]
fn rejects_the_version_before_the_smbios_fields() {
    let map = regions();
    let mut info = boot_info(&map, "");
    info.version = 8;
    assert_eq!(
        // SAFETY: as in `rejects_a_mismatched_version`.
        unsafe { info.validate() }.unwrap_err(),
        BootInfoError::VersionMismatch(8),
        "a version 8 loader writes no SMBIOS fields, and must not be read as one that did"
    );
    assert_eq!(
        BOOTINFO_VERSION, 10,
        "version 10 carries the SMBIOS fields, and RISC-V"
    );
}

#[test]
fn an_smbios_copy_needs_both_its_address_and_its_length() {
    let map = regions();
    let mut info = boot_info(&map, "");
    // SAFETY: as in `rejects_a_mismatched_version`.
    let view = unsafe { info.validate() }.unwrap();
    assert_eq!(view.smbios(), None, "zeros, no copy");
    info.smbios = 0x200_0000;
    // SAFETY: as above.
    let view = unsafe { info.validate() }.unwrap();
    assert_eq!(view.smbios(), None, "no length, no copy");
    info.smbios_len = 0x1000;
    // SAFETY: as above.
    let view = unsafe { info.validate() }.unwrap();
    assert_eq!(view.smbios(), Some((0x200_0000, 0x1000)), "both given");
}

#[test]
fn a_pstore_address_with_no_length_is_ignored() {
    let map = regions();
    let mut info = boot_info(&map, "");
    info.pstore_phys = 0x100_0000;
    // SAFETY: as in `rejects_a_mismatched_version`.
    let view = unsafe { info.validate() }.unwrap();
    assert_eq!(view.pstore(), None, "no length, no region");
    info.pstore_len = 0x10_1000;
    // SAFETY: as above.
    let view = unsafe { info.validate() }.unwrap();
    assert_eq!(view.pstore(), Some((0x100_0000, 0x10_1000)), "both given");
}

#[test]
fn only_usable_is_free_and_only_loader_and_acpi_reclaim_are_reclaimed() {
    let every = [
        MemKind::Usable,
        MemKind::Reserved,
        MemKind::AcpiReclaim,
        MemKind::AcpiNvs,
        MemKind::Loader,
        MemKind::Kernel,
        MemKind::Initrd,
        MemKind::PageTables,
        MemKind::BootStack,
        MemKind::BootInfo,
        MemKind::DeviceTree,
        MemKind::Framebuffer,
        MemKind::Mmio,
        MemKind::Defective,
        MemKind::Pstore,
    ];
    for kind in every {
        assert_eq!(
            kind.is_free_at_boot(),
            kind == MemKind::Usable,
            "{kind:?} free at boot"
        );
        assert_eq!(
            kind.is_reclaimable(),
            matches!(kind, MemKind::Loader | MemKind::AcpiReclaim),
            "{kind:?} reclaimable"
        );
    }
}

#[test]
fn pstore_is_ram_never_free_never_reclaimed() {
    assert!(MemKind::Pstore.is_ram(), "direct-mapped");
    assert!(!MemKind::Pstore.is_free_at_boot(), "not free at boot");
    assert!(!MemKind::Pstore.is_reclaimable(), "not reclaimed");
    assert_eq!(
        MemKind::Pstore as u32,
        14,
        "appended, existing values unchanged"
    );
}

#[test]
fn rejects_bad_magic_before_anything_else() {
    let map = regions();
    let mut info = boot_info(&map, "");
    info.magic = 0;
    info.regions = 0;
    assert_eq!(
        // SAFETY: `map` and the command line outlive the view, and the
        // structure was built by `boot_info` above, so its addresses
        // describe exactly what it says they do.
        unsafe { info.validate() }.unwrap_err(),
        BootInfoError::BadMagic,
        "magic is checked first so a wild address is never followed"
    );
}

#[test]
fn rejects_a_direct_map_the_kernel_cannot_use() {
    let map = regions();

    let mut info = boot_info(&map, "");
    info.physmap_phys = 0x4000_1000;
    assert_eq!(
        // SAFETY: as in the tests above.
        unsafe { info.validate() }.unwrap_err(),
        BootInfoError::PhysmapMisaligned,
        "an origin inside a block would make the direct map pages, not blocks"
    );

    let mut info = boot_info(&map, "");
    info.physmap_len = PHYSMAP_END - PHYSMAP_BASE + PHYSMAP_ALIGN;
    assert_eq!(
        // SAFETY: as in the tests above.
        unsafe { info.validate() }.unwrap_err(),
        BootInfoError::PhysmapTooLarge,
        "a direct map larger than its region would run into the next one"
    );

    let mut info = boot_info(&map, "");
    info.physmap_base = KERNEL_VMAP_BASE;
    assert_eq!(
        // SAFETY: as in the tests above.
        unsafe { info.validate() }.unwrap_err(),
        BootInfoError::PhysmapMismatch
    );

    let mut info = boot_info(&map, "");
    info.physmap_base = PHYSMAP_BASE + LAYOUT.physmap_granule() / 2;
    assert_eq!(
        // SAFETY: as in the tests above.
        unsafe { info.validate() }.unwrap_err(),
        BootInfoError::PhysmapMismatch,
        "a direct map between two slots is one no loader chose"
    );

    let mut info = boot_info(&map, "");
    info.physmap_base = PHYSMAP_BASE + 5 * LAYOUT.physmap_granule();
    // SAFETY: as in the tests above.
    let valid = unsafe { info.validate() }.is_ok();
    assert!(
        valid,
        "a direct map moved by whole slots is one a loader chose"
    );
}

#[test]
fn rejects_a_kernel_or_arena_a_loader_could_not_have_placed() {
    let map = regions();

    let mut info = boot_info(&map, "");
    info.kernel_virt = KERNEL_VIRT_BASE + 0x2_0000;
    // SAFETY: as in the tests above.
    assert!(unsafe { info.validate() }.is_ok());

    for (virt, link) in [
        (KERNEL_VIRT_BASE - PAGE_SIZE, KERNEL_VIRT_BASE),
        (KERNEL_VIRT_BASE + 1, KERNEL_VIRT_BASE),
        (LAYOUT.kernel_ceiling(), KERNEL_VIRT_BASE),
        (KERNEL_VIRT_BASE, KERNEL_VIRT_BASE + PAGE_SIZE),
    ] {
        let mut info = boot_info(&map, "");
        info.kernel_virt = virt;
        info.kaslr.link = link;
        assert_eq!(
            // SAFETY: as in the tests above.
            unsafe { info.validate() }.unwrap_err(),
            BootInfoError::KernelOutsideRegion,
            "{virt:#x} linked at {link:#x}"
        );
    }

    let mut info = boot_info(&map, "");
    info.kaslr.vmap_end = LAYOUT.vmap_end() - LAYOUT.vmap_granule();
    // SAFETY: as in the tests above.
    assert!(unsafe { info.validate() }.is_ok());
    for end in [
        LAYOUT.vmap_end() - PAGE_SIZE,
        LAYOUT.vmap_end() + LAYOUT.vmap_granule(),
        0,
    ] {
        let mut info = boot_info(&map, "");
        info.kaslr.vmap_end = end;
        assert_eq!(
            // SAFETY: as in the tests above.
            unsafe { info.validate() }.unwrap_err(),
            BootInfoError::VmapOutsideRegion,
            "{end:#x}"
        );
    }
}

#[test]
fn a_framebuffer_in_memory_the_allocator_claims_is_reclaimable() {
    let region = |base: u64, len: u64, kind| MemRegion {
        base,
        len,
        kind,
        reserved: 0,
    };
    let map = [
        region(0x4000_0000, 0x1000_0000, MemKind::Usable),
        region(0x5000_0000, 0x0100_0000, MemKind::Reserved),
        region(0x5100_0000, 0x0010_0000, MemKind::Loader),
        region(0x5200_0000, 0x0010_0000, MemKind::Kernel),
    ];
    // Boot-services data became Usable: VirtioGpuDxe's framebuffer.
    assert!(allocator_owns(map, 0x4800_0000, 0x30_0000));
    // A reserved region: ramfb's.
    assert!(!allocator_owns(map, 0x5000_0000, 0x30_0000));
    // No region at all: a BAR, as q35's VGA.
    assert!(!allocator_owns(map, 0x8000_0000, 0x100_0000));
    // Loader data is reclaimed after early boot; the kernel image is not.
    assert!(allocator_owns(map, 0x5100_0000, 0x1000));
    assert!(!allocator_owns(map, 0x5200_0000, 0x1000));
    // A range that only touches a Usable region's end is not inside it,
    // and one that straddles into it is.
    assert!(!allocator_owns(map, 0x5000_0000, 0));
    assert!(allocator_owns(map, 0x4FFF_F000, 0x2000));
    assert!(!allocator_owns([], 0x4800_0000, 0x1000));

    assert!(!Framebuffer::NONE.is_reclaimable());
}

#[test]
fn sums_only_real_ram() {
    let map = regions();
    let info = boot_info(&map, "");
    // SAFETY: `map` and the command line outlive the view, and the
    // structure was built by `boot_info` above, so its addresses
    // describe exactly what it says they do.
    let view = unsafe { info.validate() }.unwrap();

    // Neither reserved memory nor MMIO counts: a reserved aperture can be
    // anywhere in the address space, and sizing the direct map from one
    // makes it enormous.
    assert_eq!(view.total_ram(), 0x9F000 + 0x3F00_0000);
    assert_eq!(view.usable_ram(), 0x9F000 + 0x3F00_0000);
    assert_eq!(view.max_ram_address(), 0x10_0000 + 0x3F00_0000);
    assert!(
        !MemKind::Reserved.is_ram(),
        "a reserved aperture at 1 TiB must not size the direct map"
    );
    assert!(
        MemKind::DeviceTree.is_ram() && !MemKind::DeviceTree.is_reclaimable(),
        "the device tree copy is RAM the kernel keeps"
    );
    assert!(
        MemKind::Smbios.is_ram() && !MemKind::Smbios.is_reclaimable(),
        "the SMBIOS copy is RAM the kernel keeps"
    );
}

/// A 32-bit board: 1.25 GiB of direct map from 1 GiB, and more RAM than
/// that, with the longest usable region above the limit.
fn beyond_the_direct_map() -> [MemRegion; 3] {
    [
        MemRegion {
            base: 0x4000_0000,
            len: 0x1000_0000,
            kind: MemKind::Usable,
            reserved: 0,
        },
        // Straddles the limit at 0x9000_0000: only the part below counts.
        MemRegion {
            base: 0x6000_0000,
            len: 0x4000_0000,
            kind: MemKind::Usable,
            reserved: 0,
        },
        // The longest region of all, and wholly out of reach.
        MemRegion {
            base: 0xC000_0000,
            len: 0x3000_0000,
            kind: MemKind::Usable,
            reserved: 0,
        },
    ]
}

#[test]
fn the_page_array_is_placed_where_the_direct_map_reaches() {
    let map = beyond_the_direct_map();
    let mut info = boot_info(&map, "");
    info.physmap_phys = 0x4000_0000;
    info.physmap_len = 0x5000_0000;
    // SAFETY: as in the tests above.
    let view = unsafe { info.validate() }.unwrap();
    assert_eq!(view.physmap_limit(), 0x9000_0000);

    let host = view.page_array_host(0x10_0000).unwrap();
    assert!(
        host.end() <= view.physmap_limit(),
        "the array host {:#x}..{:#x} runs past the direct map",
        host.base,
        host.end()
    );
    // The straddling region, clipped, is longer than the first one.
    assert_eq!((host.base, host.len), (0x6000_0000, 0x3000_0000));
}

#[test]
fn no_region_inside_the_direct_map_is_reported_rather_than_guessed() {
    let map = beyond_the_direct_map();
    let mut info = boot_info(&map, "");
    info.physmap_phys = 0x4000_0000;
    info.physmap_len = 0x5000_0000;
    // SAFETY: as in the tests above.
    let view = unsafe { info.validate() }.unwrap();

    // Only the unreachable region is this large.
    assert!(view.page_array_host(0x3000_0000 + PAGE_SIZE).is_none());
    // A request the shorter reachable region can hold still falls to the
    // longest one that holds it.
    assert_eq!(
        view.page_array_host(0x3000_0000).map(|host| host.base),
        Some(0x6000_0000)
    );
}

#[test]
fn a_direct_map_covering_everything_changes_nothing() {
    let map = regions();
    let info = boot_info(&map, "");
    // SAFETY: as in the tests above.
    let view = unsafe { info.validate() }.unwrap();

    let host = view.page_array_host(0x1000).unwrap();
    assert_eq!((host.base, host.len), (0x10_0000, 0x3F00_0000));
    assert!(view.page_array_host(0x3F00_0000 + PAGE_SIZE).is_none());
}

#[test]
fn finds_the_region_holding_an_address() {
    let map = regions();
    let info = boot_info(&map, "");
    // SAFETY: `map` and the command line outlive the view, and the
    // structure was built by `boot_info` above, so its addresses
    // describe exactly what it says they do.
    let view = unsafe { info.validate() }.unwrap();

    assert_eq!(
        view.region_of(0x2000).map(|r| r.kind),
        Some(MemKind::Usable)
    );
    assert_eq!(
        view.region_of(0xFEC0_0000).map(|r| r.kind),
        Some(MemKind::Mmio)
    );
    assert!(
        view.region_of(0xFFFF_FFFF_0000).is_none(),
        "gaps are not regions"
    );
}

#[test]
fn parses_command_line_options() {
    let map = regions();
    let info = boot_info(&map, "console=ttyS0 root=/dev/vda1 quiet sched=rt");
    // SAFETY: `map` and the command line outlive the view, and the
    // structure was built by `boot_info` above, so its addresses
    // describe exactly what it says they do.
    let view = unsafe { info.validate() }.unwrap();

    assert_eq!(view.option("console"), Some("ttyS0"));
    assert_eq!(view.option("root"), Some("/dev/vda1"));
    assert_eq!(view.option("sched"), Some("rt"));
    assert_eq!(view.option("missing"), None);
    assert!(view.flag("quiet"));
    assert!(!view.flag("verbose"));
    assert!(
        !view.flag("console"),
        "a key=value option is not a bare flag"
    );
}

#[test]
fn the_free_functions_parse_what_the_view_does() {
    // The device tree path: a string the kernel got from `/chosen`, with
    // no `BootInfo` anywhere near it.
    let line = "console=stm32 nosmp root=/dev/mmcblk0p4";

    assert_eq!(option_in(line, "console"), Some("stm32"));
    assert_eq!(option_in(line, "root"), Some("/dev/mmcblk0p4"));
    assert_eq!(option_in(line, "nosmp"), None, "a bare flag has no value");
    assert_eq!(option_in(line, "absent"), None);

    assert!(flag_in(line, "nosmp"));
    assert!(!flag_in(line, "console"));
    assert!(!flag_in(line, "absent"));
}

#[test]
fn an_empty_command_line_yields_nothing_rather_than_panicking() {
    // A tree with no `bootargs` hands the kernel this, and it is the
    // common case on a board that was told to pass no arguments.
    for line in ["", "   ", "\t\n"] {
        assert_eq!(option_in(line, "console"), None);
        assert!(!flag_in(line, "nosmp"));
    }
}

#[test]
fn address_space_predicates_agree_with_the_layout() {
    assert!(is_user_address(0));
    assert!(is_user_address(USER_VIRT_END - 1));
    assert!(!is_user_address(USER_VIRT_END));
    assert!(is_kernel_address(KERNEL_HALF_BASE));
    assert!(is_kernel_address(PHYSMAP_BASE));
    assert!(is_kernel_address(KERNEL_VMAP_BASE));
    assert!(is_kernel_address(KERNEL_VIRT_BASE));
    assert!(!is_kernel_address(USER_VIRT_END - 1));
    // The layout constants themselves are checked at compile time, next
    // to where they are defined.
}

#[test]
fn both_layouts_are_consistent() {
    assert_eq!(LAYOUT_64.violation(), None, "LAYOUT_64");
    assert_eq!(LAYOUT_32.violation(), None, "LAYOUT_32");
    assert_eq!(LAYOUT_MIPS32.violation(), None, "LAYOUT_MIPS32");
    assert_eq!(LAYOUT_MIPS64.violation(), None, "LAYOUT_MIPS64");
}

#[test]
fn the_mips_layouts_lie_in_the_processors_segments() {
    // MIPS32: kuseg to 0x8000_0000, kseg0 (cached, not translated) for the
    // direct map, kseg1 (the same uncached) left out, the rest translated.
    let layout = LAYOUT_MIPS32;
    assert_eq!(layout.user_end, 0x8000_0000);
    assert_eq!(
        (layout.physmap_base, layout.physmap_end),
        (0x8000_0000, 0xA000_0000)
    );
    assert!(layout.vmap_base >= 0xC000_0000, "vmap is translated");
    assert!(layout.kernel_base >= layout.vmap_end(), "so is the image");
    assert!(layout.kernel_base < 1 << 32);
    // MIPS64: the direct map in xkphys with the cached attribute, the vmap
    // area in xkseg, the image in ckseg2 and up, all but the first translated.
    let layout = LAYOUT_MIPS64;
    assert!(layout.user_end <= 1 << 40, "inside xuseg");
    assert_eq!(layout.physmap_base, 0x9800_0000_0000_0000);
    assert!(
        layout.physmap_end < 0xA000_0000_0000_0000,
        "the next attribute's window"
    );
    assert!(layout.vmap_base >= 0xC000_0000_0000_0000);
    assert!(layout.vmap_end() < 0xFFFF_FFFF_8000_0000, "below ckseg0");
    assert_eq!(layout.kernel_base, 0xFFFF_FFFF_C000_0000);
}

#[test]
fn the_32_bit_layout_fits_four_gibibytes() {
    let layout = LAYOUT_32;
    assert_eq!(layout.user_end, 0x8000_0000, "a 2/2 split");
    assert_eq!(
        layout.kernel_half, layout.vmap_base,
        "the vmap area is the bottom of the kernel half"
    );
    assert_eq!(
        layout.physmap_size(),
        0x5000_0000,
        "1.25 GiB of direct map is the RAM a 32-bit kernel can reach"
    );
    assert!(layout.kernel_base < 1 << 32);
    // `TTBR1` translates the top 2 GiB with `TTBCR.T1SZ = 1`, so the whole
    // kernel half has to start exactly there.
    assert_eq!(layout.kernel_half, 1 << 31);
}

#[test]
fn a_layout_that_overlaps_is_named_as_such() {
    let overlapping = Layout {
        physmap_end: LAYOUT_32.kernel_base + PAGE_SIZE,
        ..LAYOUT_32
    };
    assert_eq!(
        overlapping.violation(),
        Some("the kernel image must be above everything else")
    );

    let inverted = Layout {
        vmap_base: LAYOUT_32.physmap_base,
        ..LAYOUT_32
    };
    assert_eq!(
        inverted.violation(),
        Some("the direct map must not overlap the vmap area")
    );
}

#[test]
fn the_direct_map_starts_at_the_lowest_ram_rounded_down() {
    assert_eq!(physmap_origin(0), 0, "RAM at zero, as on x86-64");
    assert_eq!(physmap_origin(0x4000_0000), 0x4000_0000);
    assert_eq!(physmap_origin(0x4012_3000), 0x4000_0000);
    assert_eq!(
        direct_map_address(0x4000_0000, 0x4000_2000),
        PHYSMAP_BASE + 0x2000
    );
    assert_eq!(direct_map_address(0, 0x2000), PHYSMAP_BASE + 0x2000);
}

#[test]
fn region_arithmetic_is_in_frames() {
    let region = MemRegion {
        base: 0x1000,
        len: 0x3000,
        kind: MemKind::Usable,
        reserved: 0,
    };
    assert_eq!(region.end(), 0x4000);
    assert_eq!(region.frames(), 3);
    assert!(region.contains(0x1000));
    assert!(region.contains(0x3FFF));
    assert!(!region.contains(0x4000), "end is exclusive");
    assert!(!region.contains(0xFFF));
}

extern crate std;
use std::vec::Vec;

fn region(base: u64, len: u64, kind: MemKind) -> MemRegion {
    MemRegion {
        base,
        len,
        kind,
        reserved: 0,
    }
}

#[test]
fn the_direct_map_leaves_device_registers_and_holes_unmapped() {
    // Two RAM banks with a device window and a hole between them, a
    // firmware reservation touching the second bank, and the whole map
    // out of order, as firmware is allowed to report it.
    let map = [
        region(0x6010_0000, 0x0FF0_0000, MemKind::Usable),
        region(0x5000_0000, 0x1000, MemKind::Mmio),
        region(0x4000_0000, 0x0800_0000, MemKind::Usable),
        region(0x6000_0000, 0x10_0000, MemKind::Reserved),
        region(0x4800_0000, 0x0800_0000, MemKind::Loader),
    ];
    let runs = |regions: &[MemRegion], origin, len| {
        direct_map_runs(regions.iter().copied(), origin, len).collect::<Vec<_>>()
    };

    assert_eq!(
        runs(&map, 0x4000_0000, 0x3000_0000),
        [(0x4000_0000, 0x1000_0000), (0x6000_0000, 0x1000_0000)],
        "the device window and the hole above it are not memory"
    );

    let mut reversed = map;
    reversed.reverse();
    assert_eq!(
        runs(&reversed, 0x4000_0000, 0x3000_0000),
        runs(&map, 0x4000_0000, 0x3000_0000),
        "the order firmware reports regions in changes nothing"
    );

    assert_eq!(
        runs(&map, 0x4000_0000, 0x2800_0000),
        [(0x4000_0000, 0x1000_0000), (0x6000_0000, 0x0800_0000)],
        "nothing past the end of the span is mapped"
    );
    assert_eq!(
        runs(&map, 0x4400_0000, 0x0C00_0000),
        [(0x4400_0000, 0x0C00_0000)],
        "a region straddling the origin is mapped from the origin"
    );
    assert!(runs(&[region(0x5000_0000, 0x1000, MemKind::Mmio)], 0, u64::MAX).is_empty());
}

#[test]
fn the_image_text_and_rodata_are_one_span_and_data_is_outside_it() {
    // The link script's three segments: text, read-only data, data.
    let segments = [
        (0x20_0000, 0x40_0000, false),
        (0x40_0000, 0x48_0000, false),
        (0x48_0000, 0x50_0000, true),
    ];
    assert_eq!(
        read_only_span(segments.iter().copied()),
        Ok(Some((0x20_0000, 0x48_0000)))
    );
    assert_eq!(
        read_only_span([(0x48_0000, 0x50_0000, true)].iter().copied()),
        Ok(None),
        "an image with nothing read only seals nothing"
    );
    let broken = [
        (0x20_0000, 0x30_0000, false),
        (0x30_0000, 0x31_0000, true),
        (0x31_0000, 0x40_0000, false),
    ];
    assert!(
        read_only_span(broken.iter().copied()).is_err(),
        "data between text and rodata cannot be sealed with them"
    );
}

#[test]
fn a_direct_map_run_is_cut_around_the_sealed_span_and_only_there() {
    let sealed = Some((0x20_3000, 0x48_0000));
    assert_eq!(
        split_run((0, 0x4000_0000), sealed),
        [
            Some((0, 0x20_3000, false)),
            Some((0x20_3000, 0x27_D000, true)),
            Some((0x48_0000, 0x4000_0000 - 0x48_0000, false)),
        ]
    );
    assert_eq!(
        split_run((0, 0x10_0000), sealed),
        [Some((0, 0x10_0000, false)), None, None],
        "a run below the span is untouched"
    );
    assert_eq!(
        split_run((0x100_0000, 0x10_0000), sealed),
        [None, None, Some((0x100_0000, 0x10_0000, false))],
        "a run above the span is untouched"
    );
    assert_eq!(
        split_run((0x30_0000, 0x10_0000), sealed),
        [None, Some((0x30_0000, 0x10_0000, true)), None],
        "a run inside the span is sealed whole"
    );
    assert_eq!(
        split_run((0x40_0000, 0x10_0000), sealed),
        [
            None,
            Some((0x40_0000, 0x8_0000, true)),
            Some((0x48_0000, 0x8_0000, false))
        ],
        "a run straddling the span's end is cut there"
    );
    assert_eq!(
        split_run((0, 0x10_0000), None),
        [Some((0, 0x10_0000, false)), None, None],
        "no span, no cut"
    );
    // Every byte of a run is in exactly one piece.
    for run in [(0, 0x4000_0000), (0x20_0000, 0x1000), (0x47_F000, 0x2000)] {
        let pieces = split_run(run, sealed);
        let total: u64 = pieces.iter().flatten().map(|&(_, len, _)| len).sum();
        assert_eq!(total, run.1);
    }
}

#[test]
fn the_rsdp_is_mapped_even_where_the_memory_map_leaves_a_hole() {
    // A PC whose map describes nothing across the legacy BIOS area, where
    // firmware put the RSDP.
    let map = [
        region(0, 0xA_0000, MemKind::Usable),
        region(0x10_0000, 0x3FF0_0000, MemKind::Usable),
    ];
    let rsdp = rsdp_region(0xF_5B00).unwrap();
    assert_eq!((rsdp.base, rsdp.len), (0xF_5000, 0x1000));
    assert_eq!(
        direct_map_runs(map.iter().copied().chain(Some(rsdp)), 0, 0x4000_0000).collect::<Vec<_>>(),
        [(0, 0xA_0000), (0xF_5000, 0x1000), (0x10_0000, 0x3FF0_0000)],
        "the RSDP's page is mapped and the rest of the hole is not"
    );
    assert_eq!(
        direct_map_runs(map.iter().copied(), 0, 0x4000_0000).collect::<Vec<_>>(),
        [(0, 0xA_0000), (0x10_0000, 0x3FF0_0000)],
        "without it, the hole would take the RSDP with it"
    );

    let straddling = rsdp_region(0xF_5FFC).unwrap();
    assert_eq!(
        (straddling.base, straddling.len),
        (0xF_5000, 0x2000),
        "an RSDP across a page boundary needs both pages"
    );

    let described = [region(0, 0x4000_0000, MemKind::Usable)];
    assert_eq!(
        direct_map_runs(
            described.iter().copied().chain(rsdp_region(0xF_5B00)),
            0,
            0x4000_0000
        )
        .collect::<Vec<_>>(),
        [(0, 0x4000_0000)],
        "an RSDP firmware described is merged, not mapped twice"
    );

    assert!(rsdp_region(0).is_none(), "no RSDP, nothing to map");
}

#[test]
fn ram_below_the_split_maps_all_of_it_in_a_tree_of_its_own() {
    // QEMU's 32-bit `virt`: 512 MiB at 1 GiB, and the loader wherever
    // firmware put it inside that.
    let plan = LAYOUT_32
        .plan_identity_map(0x4000_0000, 0x2000_0000, 0x5D00_0000, 0x2_0000, 0x4_1000)
        .unwrap();

    assert_eq!(plan.tree, IdentityTree::Separate);
    assert_eq!(
        (plan.base, plan.len),
        (0x4000_0000, 0x2000_0000),
        "the machine that works today must keep mapping all of RAM"
    );
}

#[test]
fn the_sixty_four_bit_layout_never_needs_the_kernel_tree() {
    let plan = LAYOUT_64
        .plan_identity_map(0, 0x2_0000_0000, 0x1DF5_A000, 0x4_0000, 0x4_1000)
        .unwrap();
    assert_eq!(
        plan.tree,
        IdentityTree::Separate,
        "no machine has RAM above a 128 TiB split"
    );
}

#[test]
fn ram_above_the_split_maps_the_loader_in_the_kernels_tree() {
    // An STM32MP157 discovery board: 512 MiB of DDR at 3 GiB, with
    // firmware having placed the loader inside it.
    let plan = LAYOUT_32
        .plan_identity_map(0xC000_0000, 0x2000_0000, 0xDC34_5000, 0x3_0000, 0x4_1000)
        .unwrap();

    assert_eq!(plan.tree, IdentityTree::Kernel);
    assert_eq!(
        (plan.base, plan.len),
        (0xDC34_5000, 0x3_0000),
        "only the loader image is mapped, not all of RAM"
    );
}

#[test]
fn a_loader_image_is_mapped_by_whole_pages() {
    let plan = LAYOUT_32
        .plan_identity_map(0xC000_0000, 0x2000_0000, 0xDC34_5678, 0x1234, 0x4_1000)
        .unwrap();

    assert_eq!(plan.base, 0xDC34_5000, "the first page holding it");
    assert_eq!(plan.len, 0x2000, "through the last page holding it");
}

#[test]
fn a_loader_image_under_a_kernel_region_is_refused() {
    // A gibibyte at 3 GiB — an ED1 or an EV1 — puts the direct map's
    // virtual range over physical addresses the loader may land at.
    let over_direct_map =
        LAYOUT_32.plan_identity_map(0xC000_0000, 0x4000_0000, 0xC800_0000, 0x3_0000, 0x4_1000);
    assert_eq!(
        over_direct_map,
        Err("the loader's image is where the kernel's direct map already is")
    );

    let over_kernel_image =
        LAYOUT_32.plan_identity_map(0xC000_0000, 0x4000_0000, 0xF000_0000, 0x3_0000, 0x4_1000);
    assert_eq!(
        over_kernel_image,
        Err("the loader's image is where the kernel image itself is")
    );

    // RAM starting exactly at the split puts it over the arena instead.
    let over_arena =
        LAYOUT_32.plan_identity_map(0x8000_0000, 0x2000_0000, 0x8800_0000, 0x3_0000, 0x4_1000);
    assert_eq!(
        over_arena,
        Err("the loader's image is where the kernel's mapping arena already is")
    );
}

#[test]
fn a_loader_image_under_a_kernel_region_uses_a_trampoline_when_ram_is_below_the_split() {
    // QEMU's 32-bit `virt` with 2 GiB: RAM at 0x4000_0000..0xC000_0000, a
    // direct map of 0x5000_0000 bytes over 0xA000_0000..0xF000_0000, and
    // firmware having loaded the loader near the top of RAM.
    let plan = LAYOUT_32
        .plan_identity_map(0x4000_0000, 0x5000_0000, 0xBE68_7000, 0x3_0000, 0x4_1000)
        .unwrap();

    assert_eq!(plan.tree, IdentityTree::Trampoline);
    assert_eq!(
        (plan.base, plan.len),
        (0x4000_0000, 0x4000_0000),
        "the page must come from RAM below the split"
    );
}

#[test]
fn a_loader_image_across_the_split_uses_a_trampoline_when_ram_is_below_it() {
    let plan = LAYOUT_32
        .plan_identity_map(0x4000_0000, 0x5000_0000, 0x7FFF_0000, 0x3_0000, 0x4_1000)
        .unwrap();
    assert_eq!(plan.tree, IdentityTree::Trampoline);
}

#[test]
fn a_loader_image_the_kernel_tree_can_hold_does_not_use_a_trampoline() {
    // RAM below the split, but the loader landed in the gap between the
    // arena and the direct map's end: the kernel-tree alias still works,
    // and a machine that booted before must not change path.
    let plan = LAYOUT_32
        .plan_identity_map(0x4000_0000, 0x5000_0000, 0xF800_0000, 0x3_0000, 0x4_1000)
        .unwrap();
    assert_eq!(plan.tree, IdentityTree::Kernel);
}

#[test]
fn the_loader_alias_is_reported_only_when_there_is_one() {
    let map = regions();
    let mut info = boot_info(&map, "");
    // SAFETY: `map` and the command line outlive the view, and the
    // structure was built by `boot_info` above, so its addresses describe
    // exactly what it says they do.
    assert_eq!(unsafe { info.validate() }.unwrap().loader_alias(), None);

    info.loader_alias_phys = 0xDC34_5000;
    info.loader_alias_len = 0x3_0000;
    // SAFETY: as above.
    let view = unsafe { info.validate() }.unwrap();
    assert_eq!(view.loader_alias(), Some((0xDC34_5000, 0x3_0000)));
}

#[test]
fn every_architecture_names_its_elf_machine() {
    assert_eq!(Arch::X86_64.elf_machine(), 62);
    assert_eq!(Arch::AArch64.elf_machine(), 183);
    assert_eq!(Arch::Armv7a.elf_machine(), 40);
    assert_eq!(Arch::Armv7a.name(), "armv7a");
    assert_eq!(Arch::Riscv64.elf_machine(), 243);
    assert_eq!(Arch::Riscv64.name(), "riscv64");
    // One machine number for both: the ELF class tells them apart.
    assert_eq!(Arch::Mips32.elf_machine(), 8);
    assert_eq!(Arch::Mips32.name(), "mips32");
    assert_eq!(Arch::Mips64.elf_machine(), 8);
    assert_eq!(Arch::Mips64.name(), "mips64");
}

#[test]
fn a_command_line_file_loses_its_surrounding_whitespace() {
    assert_eq!(
        command_line_from_file(b"ferrix.onexit=reset\r\n", 64),
        Ok("ferrix.onexit=reset"),
        "an editor's CRLF is not part of the option"
    );
    assert_eq!(command_line_from_file(b"  a=1 b=2 \n\n", 64), Ok("a=1 b=2"));
    assert_eq!(
        command_line_from_file(b" \r\n\t", 64),
        Ok(""),
        "blank is empty"
    );
    assert_eq!(
        option_in(
            command_line_from_file(b"x ferrix.onexit=reset\n", 64).unwrap(),
            "ferrix.onexit"
        ),
        Some("reset")
    );
}

#[test]
fn a_command_line_file_that_is_not_utf8_or_too_long_is_refused() {
    assert!(command_line_from_file(b"ferrix.onexit=\xff\n", 64).is_err());
    assert_eq!(
        command_line_from_file(b"abcd\n", 4),
        Ok("abcd"),
        "exactly the room fits"
    );
    assert!(command_line_from_file(b"abcde", 4).is_err());
}

fn loader_region(base: u64, len: u64, kind: MemKind) -> MemRegion {
    MemRegion {
        base,
        len,
        kind,
        reserved: 0,
    }
}

fn shape(regions: &[MemRegion]) -> Vec<(u64, u64, MemKind)> {
    regions.iter().map(|r| (r.base, r.len, r.kind)).collect()
}

#[test]
fn retag_splits_the_holder_in_three_and_keeps_order() {
    let mut map = [loader_region(0, 0x1000, MemKind::Usable); 6];
    map[1] = loader_region(0x1000, 0x9000, MemKind::Loader);
    map[2] = loader_region(0xA000, 0x1000, MemKind::Reserved);
    let count = retag(&mut map, 3, 0x3000, 0x2000, MemKind::Kernel).unwrap();
    assert_eq!(count, 5);
    assert_eq!(
        shape(&map[..count]),
        [
            (0, 0x1000, MemKind::Usable),
            (0x1000, 0x2000, MemKind::Loader),
            (0x3000, 0x2000, MemKind::Kernel),
            (0x5000, 0x5000, MemKind::Loader),
            (0xA000, 0x1000, MemKind::Reserved),
        ]
    );
}

#[test]
fn retag_at_an_edge_or_whole_makes_fewer_pieces() {
    let mut map = [loader_region(0x1000, 0x4000, MemKind::Loader); 4];
    let count = retag(&mut map, 1, 0x1000, 0x1000, MemKind::PageTables).unwrap();
    assert_eq!(
        shape(&map[..count]),
        [
            (0x1000, 0x1000, MemKind::PageTables),
            (0x2000, 0x3000, MemKind::Loader)
        ]
    );
    let count = retag(&mut map, count, 0x4000, 0x1000, MemKind::BootStack).unwrap();
    assert_eq!(count, 3);
    assert_eq!(map[2].kind, MemKind::BootStack);
    let count = retag(&mut map, count, 0x2000, 0x2000, MemKind::Initrd).unwrap();
    assert_eq!(count, 3, "a whole region changes kind without a split");
    assert_eq!(map[1].kind, MemKind::Initrd);
}

#[test]
fn retag_refuses_a_range_no_one_region_holds_or_no_room() {
    let mut map = [loader_region(0x1000, 0x1000, MemKind::Loader); 2];
    map[1] = loader_region(0x2000, 0x1000, MemKind::Loader);
    assert_eq!(
        retag(&mut map, 2, 0x1800, 0x1000, MemKind::Kernel),
        None,
        "spans two"
    );
    assert_eq!(
        retag(&mut map, 2, 0x8000, 0x1000, MemKind::Kernel),
        None,
        "in none"
    );
    assert_eq!(
        retag(&mut map, 2, 0x1400, 0x400, MemKind::Kernel),
        None,
        "no room"
    );
}
