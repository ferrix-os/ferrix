//! QEMU development bridge, booted as a single Multiboot2 ELF.
#![no_std]
#![no_main]

mod multiboot;

use core::{arch::asm, ptr, slice};
use ferrix_bootinfo::{
    Arch, BOOT_STACK_SIZE, BOOTINFO_MAGIC, BOOTINFO_VERSION, BootInfo, Framebuffer, KASLR_MOVED,
    KERNEL_VIRT_BASE as LINK, Kaslr, LAYOUT, MemKind, MemRegion, PAGE_SIZE, PHYSMAP_ALIGN,
    PixelFormat, SOURCE_CPU_RNG, SOURCE_RDSEED, direct_map_runs, read_only_span, split_run,
};
use ferrix_elf::{Class, EM_X86_64, Elf, PF_W, PF_X};
use ferrix_paging::{MapFlags, Mapper, PhysAddr, PhysMem, VirtAddr, x86_64::X86_64};
use multiboot::{LIMIT, MIB};

/// The kernel's command line, fixed when this is built; none for an image that
/// asks for nothing.
const BUILT_WITH: &str = match option_env!("FERRIX_BIOS_CMDLINE") {
    Some(line) => line,
    None => "",
};

type Result<T> = core::result::Result<T, &'static str>;

unsafe extern "C" {
    static text_end: u8;
    static loader_end: u8;
    static kernel_start: u8;
    static kernel_end: u8;
    static mut initrd_start: u8;
    static initrd_end: u8;
}

/// # Safety
/// The boot CPU must own the port and the device must permit a byte read.
unsafe fn read_byte(port: u16) -> u8 {
    let value;
    // SAFETY: the caller owns this readable byte port.
    unsafe { asm!("in al, dx", in("dx") port, out("al") value, options(nostack, preserves_flags)) }
    value
}

/// # Safety
/// The boot CPU must own the port and the device must accept this byte.
unsafe fn write_byte(port: u16, value: u8) {
    // SAFETY: the caller owns this writable byte port.
    unsafe { asm!("out dx, al", in("dx") port, in("al") value, options(nostack, preserves_flags)) }
}

fn serial(text: &str) {
    for byte in text.bytes() {
        // SAFETY: GRUB configured COM1 at 115200 baud. Only this CPU is running.
        unsafe {
            while read_byte(0x3fd) & 32 == 0 {
                core::hint::spin_loop();
            }
            write_byte(0x3f8, byte);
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

/// Discard partial sets on failure. All three KASLR choices use the
/// same reported source. Neither timing nor a disk seed is a fallback.
fn random() -> Result<([u64; 3], u32)> {
    use core::arch::x86_64::{__cpuid, __cpuid_count, _rdrand64_step, _rdseed64_step};
    let mut words = [0; 3];
    let max_leaf = __cpuid(0).eax;
    if max_leaf >= 1
        && __cpuid(1).ecx & (1 << 30) != 0
        && words.iter_mut().all(|word| {
            // SAFETY: CPUID.1:ECX[30] advertises RDRAND. Only accept success.
            (0..10).any(|_| unsafe { _rdrand64_step(word) } == 1)
        })
    {
        return Ok((words, SOURCE_CPU_RNG));
    }
    if max_leaf >= 7
        && __cpuid_count(7, 0).ebx & (1 << 18) != 0
        && words.iter_mut().all(|word| {
            (0..1024).any(|_| {
                // SAFETY: CPUID.7.0:EBX[18] advertises RDSEED.
                if unsafe { _rdseed64_step(word) } == 1 {
                    return true;
                }
                core::hint::spin_loop();
                false
            })
        })
    {
        serial("Ferrix BIOS: RDSEED fallback\r\n");
        return Ok((words, SOURCE_RDSEED));
    }
    Err("RDRAND and RDSEED unavailable")
}

/// SeaBIOS guests use a UTC MC146818 clock in 24-hour mode. Take
/// matching snapshots outside the once-per-second update interval.
fn rtc() -> Option<i64> {
    fn read(index: u8) -> u8 {
        // SAFETY: this is the only executing CPU, with interrupts masked.
        // Select the RTC register, then read the data port. No CMOS writes.
        unsafe {
            write_byte(0x70, index);
            read_byte(0x71)
        }
    }
    let snapshot = || [9, 8, 7, 4, 2, 0, 11].map(read);
    for _ in 0..4096 {
        if read(10) & 128 != 0 {
            core::hint::spin_loop();
            continue;
        }
        let fields = snapshot();
        if read(10) & 128 != 0 || fields != snapshot() || read(10) & 128 != 0 {
            continue;
        }
        let [yy, m, d, h, min, s, mode] = fields;
        if mode & 2 == 0 {
            return None;
        }
        let value = |b: u8| {
            if mode & 4 != 0 {
                Some(b)
            } else if b & 15 < 10 && b >> 4 < 10 {
                Some((b >> 4) * 10 + (b & 15))
            } else {
                None
            }
        };
        return ferrix_bootinfo::unix_nanos(
            2000 + u16::from(value(yy)?),
            value(m)?,
            value(d)?,
            value(h)?,
            value(min)?,
            value(s)?,
            0,
            0,
        );
    }
    None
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
    // The automatic profile puts a 512-byte lode-id file first in newc.
    // Copy before placing the kernel, which can reuse the module pages.
    if let Some(at) = fw.identity {
        if !fw.web
            || at < &raw const loader_end as u64
            || at + 512 > fw.ram_end.min(LIMIT)
            || (at < mbi + bytes && mbi < at + 512)
            || initrd_len < 632
        {
            return Err("bad identity location");
        }
        // SAFETY: the module is disjoint from the loader and MBI, within
        // mapped RAM. The embedded archive is exclusively ours until handoff.
        unsafe {
            let slot = (initrd as *mut u8).add(120);
            if slice::from_raw_parts((initrd + 110) as *const u8, 8) != b"lode-id\0"
                || slice::from_raw_parts(slot, 8) != b"FXEMPTY1"
            {
                return Err("missing identity slot");
            }
            ptr::copy_nonoverlapping(at as *const u8, slot, 512);
            for i in 0..512 {
                ptr::write_volatile((at as *mut u8).add(i), 0);
            }
        }
    }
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
    let ([image_word, map_word, end_word], source) = random()?;
    let virt = images.pick(image_word).ok_or("image slot")?;
    let direct = maps.pick(map_word).ok_or("direct slot")?;
    let kaslr = Kaslr {
        link: LINK,
        vmap_end: ends.pick(end_word).ok_or("vmap slot")?,
        state: KASLR_MOVED,
        source,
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
    // A table for each 2 MiB mapped, were every one split into pages, and the upper levels
    // and the identity map's: never more than the 2 MiB that serves a large machine, whose
    // direct map is of large pages.
    let most = (direct_len / (2 * MIB) + len / (2 * MIB) + 32) * PAGE_SIZE;
    let phys = tables + most.min(2 * MIB);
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
    // Only the explicit GRUB appliance modes may opt into the persistent
    // console. Never pass arbitrary firmware text to the kernel: any other
    // image's words are the ones it was built with (`cargo xtask build --minimal`).
    let command: &[u8] = if fw.web {
        b"ferrix.web ferrix.unisolated ferrix.fbcon ferrix.fbcon.small"
    } else if fw.diagnostic {
        b"ferrix.diagnostic ferrix.fbcon ferrix.fbcon.small"
    } else {
        BUILT_WITH.as_bytes()
    };
    let args = info + 3072;
    let mut framebuffer = Framebuffer::NONE;
    const _: () = assert!(BUILT_WITH.len() <= 1024);
    // SAFETY: a string fixed when this was built, asserted above or shorter than
    // 64 bytes, fits in the unused last KiB of BootInfo's page.
    unsafe { ptr::copy_nonoverlapping(command.as_ptr(), args as *mut u8, command.len()) };
    if fw.diagnostic || fw.web {
        if let Some(s) = fw.screen {
            framebuffer = Framebuffer {
                phys: s.base,
                size: s.bytes,
                width: s.width,
                height: s.height,
                stride: s.stride,
                format: if s.bgr {
                    PixelFormat::Bgrx8888
                } else {
                    PixelFormat::Rgbx8888
                },
                reclaimable: 0,
                reserved: 0,
            };
        } else {
            serial("Ferrix BIOS: no supported linear framebuffer, serial only\r\n");
        }
    }
    let clock = if fw.web { rtc() } else { None };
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
        framebuffer,
        initrd_phys: initrd,
        initrd_len,
        rsdp,
        dtb: 0,
        dtb_len: 0,
        uefi_system_table: 0,
        cmdline: if command.is_empty() {
            0
        } else {
            direct + args
        },
        cmdline_len: command.len() as u64,
        firmware_time: clock.unwrap_or_default(),
        firmware_seed: [0; 32],
        firmware_flags: if clock.is_some() {
            ferrix_bootinfo::FIRMWARE_TIME
        } else {
            0
        },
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
