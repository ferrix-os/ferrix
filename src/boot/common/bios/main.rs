//! QEMU q35 development bridge, booted as a single Multiboot2 ELF.
#![no_std]
#![no_main]

mod multiboot;

use core::{arch::asm, ptr, slice};
use ferrix_bootinfo::{
    Arch, BOOT_STACK_SIZE, BOOTINFO_MAGIC, BOOTINFO_VERSION, BootInfo, Framebuffer, KASLR_MOVED,
    KERNEL_VIRT_BASE as LINK, Kaslr, LAYOUT, MemKind, MemRegion, PAGE_SIZE, PHYSMAP_ALIGN,
    SOURCE_CPU_RNG, direct_map_runs, read_only_span, split_run,
};
use ferrix_elf::{Class, EM_X86_64, Elf, PF_W, PF_X};
use ferrix_paging::{MapFlags, Mapper, PhysAddr, PhysMem, VirtAddr, x86_64::X86_64};
use multiboot::{LIMIT, MIB};

type Result<T> = core::result::Result<T, &'static str>;

unsafe extern "C" {
    static text_end: u8;
    static loader_end: u8;
    static kernel_start: u8;
    static kernel_end: u8;
    static initrd_start: u8;
    static initrd_end: u8;
}

fn serial(text: &str) {
    for byte in text.bytes() {
        // SAFETY: GRUB configured q35 COM1 at 115200 baud. Only this CPU is running.
        unsafe {
            loop {
                let ready: u8;
                asm!("in al, dx", in("dx") 0x3fdu16, out("al") ready);
                if ready & 32 != 0 {
                    break;
                }
            }
            asm!("out dx, al", in("dx") 0x3f8u16, in("al") byte);
        }
    }
}

fn stop(reason: &str) -> ! {
    serial("BIOS refused: ");
    serial(reason);
    serial("\r\n");
    loop {
        // SAFETY: interrupts have been masked since entry.
        unsafe { asm!("hlt") }
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    stop("loader panic")
}

#[unsafe(no_mangle)]
extern "C" fn bios_main(mbi: u64) -> ! {
    serial("Ferrix BIOS: Multiboot2 long mode\r\n");
    match boot(mbi) {
        Err(why) => stop(why),
        Ok(()) => stop("unexpected return"),
    }
}

fn random() -> Result<u64> {
    if core::arch::x86_64::__cpuid(1).ecx & (1 << 30) != 0 {
        let mut word = 0;
        for _ in 0..10 {
            // SAFETY: CPUID advertises RDRAND.
            if unsafe { core::arch::x86_64::_rdrand64_step(&mut word) } == 1 {
                return Ok(word);
            }
        }
    }
    Err("RDRAND unavailable")
}

struct Tables {
    next: u64,
    end: u64,
}

// SAFETY: boot reserves this exclusive, zeroed page-aligned pool below LIMIT.
// The mapper addresses only its own allocated tables in the identity map.
unsafe impl PhysMem for Tables {
    fn allocate_table(&mut self) -> Option<PhysAddr> {
        if self.next >= self.end {
            return None;
        }
        let frame = self.next;
        self.next += PAGE_SIZE;
        Some(PhysAddr(frame))
    }
    fn read(&self, at: PhysAddr) -> u64 {
        // SAFETY: a descriptor in the pool, as above.
        unsafe { ptr::read_volatile(at.0 as *const u64) }
    }
    fn write(&mut self, at: PhysAddr, value: u64) {
        // SAFETY: as above, and no concurrent writers.
        unsafe { ptr::write_volatile(at.0 as *mut u64, value) }
    }
}

fn relocate(elf: &Elf<'_>, image: &mut [u8], bias: u64) -> Result<()> {
    for seg in elf.loadable() {
        if !seg.vaddr.is_multiple_of(PAGE_SIZE) || seg.flags & (PF_X | PF_W) == (PF_X | PF_W) {
            return Err("unaligned or writable executable segment");
        }
        let offset = (seg.vaddr - LINK) as usize;
        let file = seg.data(elf.image()).map_err(|_| "segment data")?;
        image
            .get_mut(offset..offset + file.len())
            .ok_or("segment range")?
            .copy_from_slice(file);
    }
    let mut patched = false;
    for item in elf.fixups() {
        let fix = item.map_err(|_| "fixup format")?;
        let offset = fix.at.checked_sub(LINK).ok_or("fixup before image")? as usize;
        if fix.width(elf.class()) != 8 {
            return Err("fixup width");
        }
        let target = image
            .get_mut(offset..offset + 8)
            .ok_or("fixup outside image")?;
        let stored = u64::from_le_bytes((&*target).try_into().map_err(|_| "fixup size")?);
        target.copy_from_slice(&fix.apply(bias, stored).ok_or("fixup bias")?.to_le_bytes());
        patched = true;
    }
    if !patched {
        return Err("missing PIE fixups");
    }
    Ok(())
}

fn region(base: u64, end: u64, kind: MemKind) -> MemRegion {
    MemRegion {
        base,
        len: end - base,
        kind,
        reserved: 0,
    }
}

fn boot(mbi: u64) -> Result<()> {
    if !(PAGE_SIZE..=LIMIT - 8).contains(&mbi) || !mbi.is_multiple_of(8) {
        return Err("MBI address");
    }
    // SAFETY: GRUB supplies a readable Multiboot2 header in the bootstrap identity map.
    let bytes = u64::from(unsafe { ptr::read(mbi as *const u32) });
    if bytes > LIMIT - mbi || bytes > MIB {
        return Err("MBI length");
    }
    // SAFETY: GRUB owns the immutable block until parsing ends, within the mapping.
    let fw = multiboot::parse(unsafe { slice::from_raw_parts(mbi as *const u8, bytes as usize) })?;
    let kernel = &raw const kernel_start as u64;
    let initrd = &raw const initrd_start as u64;
    let initrd_len = &raw const initrd_end as u64 - initrd;
    // SAFETY: the two assembler labels enclose the exact embedded kernel file.
    let file = unsafe {
        slice::from_raw_parts(
            kernel as *const u8,
            (&raw const kernel_end as u64 - kernel) as usize,
        )
    };
    let elf = Elf::parse(file).map_err(|_| "kernel ELF")?;
    elf.check_machine(EM_X86_64).map_err(|_| "machine")?;
    elf.validate_segments().map_err(|_| "segments")?;
    let (low, high) = elf.load_span(PAGE_SIZE).ok_or("kernel span")?;
    if low != LINK
        || elf.class() != Class::Elf64
        || !elf.is_relocatable()
        || !elf
            .loadable()
            .any(|s| s.flags & PF_X != 0 && (s.vaddr..s.vaddr + s.filesz).contains(&elf.entry()))
    {
        return Err("expected Ferrix x86_64 PIE");
    }

    let len = high - low;
    let direct_len = fw.reserved_end.next_multiple_of(PHYSMAP_ALIGN);
    let images = LAYOUT.kernel_slots(
        len,
        elf.fixup_granule().map_err(|_| "granule")?.max(PAGE_SIZE),
    );
    let maps = LAYOUT.physmap_slots(direct_len, None);
    let ends = LAYOUT.vmap_ends();
    let virt = images.pick(random()?).ok_or("image slot")?;
    let direct = maps.pick(random()?).ok_or("direct slot")?;
    let kaslr = Kaslr {
        link: LINK,
        vmap_end: ends.pick(random()?).ok_or("vmap slot")?,
        state: KASLR_MOVED,
        source: SOURCE_CPU_RNG,
        image_bits: images.bits(),
        physmap_bits: maps.bits(),
        vmap_bits: ends.bits(),
        reserved: 0,
    };
    // Place everything after the loader and GRUB's information block.
    let info = (&raw const loader_end as u64)
        .max(mbi + bytes)
        .next_multiple_of(PAGE_SIZE);
    let stack = info + PAGE_SIZE;
    let tables = stack + BOOT_STACK_SIZE;
    let phys = tables + 2 * MIB;
    if phys + len >= fw.ram_end {
        return Err("insufficient contiguous RAM");
    }
    let regions = [
        region(PAGE_SIZE, fw.conventional_end, MemKind::Usable),
        region(MIB, initrd, MemKind::Loader),
        region(initrd, info, MemKind::Initrd),
        region(info, stack, MemKind::BootInfo),
        region(stack, tables, MemKind::BootStack),
        region(tables, phys, MemKind::PageTables),
        region(phys, phys + len, MemKind::Kernel),
        region(phys + len, fw.ram_end, MemKind::Usable),
        region(fw.ram_end, fw.reserved_end, MemKind::Reserved),
    ];
    // SAFETY: the checked RAM bank covers this range, disjoint from all inputs
    // and the live bootstrap stack. Zero kernel BSS and page tables together.
    unsafe { ptr::write_bytes(info as *mut u8, 0, (phys + len - info) as usize) };
    // SAFETY: the image subrange is exclusively ours until the handoff.
    let image = unsafe { slice::from_raw_parts_mut(phys as *mut u8, len as usize) };
    relocate(&elf, image, virt - LINK)?;

    let mut pool = Tables {
        next: tables,
        end: phys,
    };
    let root = pool.allocate_table().ok_or("root table")?;
    let mapper = Mapper::<X86_64>::new(root);
    let mut map = |va, pa, size, flags| {
        mapper
            .map_range(&mut pool, VirtAddr(va), PhysAddr(pa), size, flags)
            .map_err(|_| "page mapping")
    };
    // Match the kernel's W^X self-test: a transient non-global identity
    // mapping of the switch code must be visible and then disappear.
    map(
        MIB,
        MIB,
        &raw const text_end as u64 - MIB,
        MapFlags {
            write: true,
            global: false,
            ..MapFlags::KERNEL_CODE
        },
    )?;
    let sealed = read_only_span(elf.loadable().map(|s| {
        let start = phys + (s.vaddr - LINK);
        (
            start,
            start + s.memsz.next_multiple_of(PAGE_SIZE),
            s.flags & PF_W != 0,
        )
    }))?;
    for run in direct_map_runs(regions.iter().copied(), 0, direct_len) {
        for (start, size, ro) in split_run(run, sealed).into_iter().flatten() {
            map(
                direct + start,
                start,
                size,
                if ro {
                    MapFlags::KERNEL_RODATA
                } else {
                    MapFlags::KERNEL_DATA
                },
            )?;
        }
    }
    for s in elf.loadable() {
        let off = s.vaddr - LINK;
        map(
            virt + off,
            phys + off,
            s.memsz.next_multiple_of(PAGE_SIZE),
            MapFlags {
                write: s.flags & PF_W != 0,
                execute: s.flags & PF_X != 0,
                ..MapFlags::KERNEL_RODATA
            },
        )?;
    }
    let array = info + 1024;
    let rsdp = info + 2048;
    const _: () = assert!(size_of::<BootInfo>() <= 1024 && size_of::<[MemRegion; 9]>() <= 1024);
    let handoff = BootInfo {
        magic: BOOTINFO_MAGIC,
        version: BOOTINFO_VERSION,
        arch: Arch::X86_64,
        regions: direct + array,
        regions_len: regions.len() as u64,
        physmap_base: direct,
        physmap_phys: 0,
        physmap_len: direct_len,
        kernel_phys: phys,
        kernel_virt: virt,
        kernel_len: len,
        root_table_phys: root.0,
        ttbr0_phys: 0,
        loader_alias_phys: 0,
        loader_alias_len: 0,
        boot_stack_top: direct + tables,
        boot_stack_size: BOOT_STACK_SIZE,
        framebuffer: Framebuffer::NONE,
        initrd_phys: initrd,
        initrd_len,
        rsdp,
        dtb: 0,
        dtb_len: 0,
        uefi_system_table: 0,
        cmdline: 0,
        cmdline_len: 0,
        firmware_time: 0,
        firmware_seed: [0; 32],
        firmware_flags: 0,
        firmware_seed_len: 0,
        kaslr,
        pstore_phys: 0,
        pstore_len: 0,
        smbios: 0,
        smbios_len: 0,
    };
    // SAFETY: disjoint aligned slots in the reserved, direct-mapped BootInfo page.
    unsafe {
        ptr::write(info as *mut BootInfo, handoff);
        ptr::write(array as *mut _, regions);
        ptr::write(rsdp as *mut _, fw.rsdp);
    }
    serial("Ferrix BIOS: entering kernel\r\n");
    // SAFETY: the switch lives in the transient identity map. The stack and
    // handoff are mapped via the direct map, and entry is in an RX segment.
    unsafe {
        asm!("mov cr3, rcx", "mov rsp, rdx", "xor rbp, rbp", "jmp rsi",
            in("rcx") root.0, in("rdx") direct+tables, in("rdi") direct+info,
            in("rsi") virt+(elf.entry()-LINK), options(noreturn))
    }
}
