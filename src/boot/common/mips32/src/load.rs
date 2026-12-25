//! Placing Ferrix and building the address space it starts in: the same job
//! as `src/boot/common/uefi/src/load.rs`, on the same libraries.
//!
//! The direct map is `kseg0`, which the processor translates by itself. It is
//! entered into the page tables all the same, because the kernel's checks of
//! its own address space read it from there.

use core::convert::Infallible;
use core::ptr;

use ferrix_bootinfo::{
    Arch, BOOT_STACK_SIZE, BOOTINFO_MAGIC, BOOTINFO_VERSION, BootInfo, Framebuffer,
    KASLR_NOT_OFFERED, KERNEL_VIRT_BASE, Kaslr, LAYOUT, MemKind, MemRegion, PAGE_SIZE,
    PHYSMAP_ALIGN, PHYSMAP_BASE, direct_map_runs,
};
use ferrix_elf::{Class, Elf, PF_W, PF_X, Segment};
use ferrix_paging::mips32::{Mips32, TABLE_LIMIT};
use ferrix_paging::{MapFlags, Mapper, PhysAddr, PhysMem, VirtAddr};

use crate::entry::{self, Handoff};
use crate::log::say;
use crate::memory::{MAX_REGIONS, Memory, NO_REGION};

/// Frames for page tables: the direct map in 4 KiB pages takes two bytes in a
/// thousand, a mebibyte for all `kseg0` reaches.
const TABLE_POOL_BYTES: u64 = 2 * 1024 * 1024;
/// The boot info, the command line behind it, and the memory map after that.
const BOOT_INFO_BYTES: u64 = 64 * 1024;
/// Offset of the memory map in the boot info area.
const REGIONS_OFFSET: u64 = PAGE_SIZE;
/// Offset of the command line in the boot info area.
const CMDLINE_OFFSET: u64 = size_of::<BootInfo>() as u64;

/// The `kseg0` address of `phys`, which is also its direct-map address.
const fn window(phys: u64) -> u64 {
    PHYSMAP_BASE + phys
}

/// A range of physical memory the loader took.
#[derive(Clone, Copy, Debug)]
struct Taken {
    base: u64,
    len: u64,
}

impl Taken {
    /// A pointer to `offset` in it.
    const fn at(self, offset: u64) -> *mut u8 {
        window(self.base + offset) as usize as *mut u8
    }
}

/// The page table pool.
#[derive(Debug)]
struct Tables {
    pool: Taken,
    used: u64,
}

// SAFETY: the frames come from a pool this type owns, which `kseg0` reaches,
// are handed out at most once, are page aligned because the pool is, and were
// zeroed when it was taken.
unsafe impl PhysMem for Tables {
    fn read(&self, at: PhysAddr) -> u64 {
        // SAFETY: `at` is a descriptor in a table from the pool.
        unsafe { ptr::read_volatile(window(at.0) as usize as *const u64) }
    }

    fn write(&mut self, at: PhysAddr, value: u64) {
        // SAFETY: as above, and nothing else refers to the pool.
        unsafe { ptr::write_volatile(window(at.0) as usize as *mut u64, value) };
    }

    fn allocate_table(&mut self) -> Option<PhysAddr> {
        let next = self.used.checked_add(PAGE_SIZE)?;
        if next > self.pool.len {
            return None;
        }
        let frame = PhysAddr(self.pool.base + self.used);
        self.used = next;
        Some(frame)
    }
}

/// Take `len` bytes of `kind` and zero them.
fn take(memory: &mut Memory, len: u64, kind: MemKind) -> Result<Taken, &'static str> {
    let len = len.next_multiple_of(PAGE_SIZE);
    let base = memory.allocate(len, kind)?;
    let taken = Taken { base, len };
    if base + len > TABLE_LIMIT {
        return Err("the device tree describes RAM above the 512 MiB this port reaches");
    }
    // SAFETY: the range was just allocated to the loader, is RAM, and nothing
    // else refers to it.
    unsafe { ptr::write_bytes(taken.at(0), 0, len as usize) };
    Ok(taken)
}

/// Parse and vet the kernel.
fn parse_kernel(bytes: &[u8]) -> Result<Elf<'_>, &'static str> {
    if bytes.is_empty() {
        return Err("this loader was built without a kernel: set FERRIX_MIPS32_KERNEL");
    }
    let elf = Elf::parse(bytes).map_err(|_| "the kernel is not a valid ELF image")?;
    if elf.class() != Class::Elf32 {
        return Err("the kernel was built for another word width");
    }
    elf.check_machine(Arch::Mips32.elf_machine())
        .map_err(|_| "the kernel was built for another architecture")?;
    elf.validate_segments()
        .map_err(|_| "the kernel has a malformed segment")?;
    if elf.fixups().next().is_some() {
        return Err("the kernel is relocatable, which this port does not support");
    }
    Ok(elf)
}

/// Copy the kernel's segments into one allocation, laid out as linked.
fn place_kernel(memory: &mut Memory, elf: &Elf<'_>) -> Result<Taken, &'static str> {
    let (low, high) = elf
        .load_span(PAGE_SIZE)
        .ok_or("the kernel loads no segments")?;
    if low != KERNEL_VIRT_BASE {
        return Err("the kernel is not linked at the address the loader maps it to");
    }
    let image = take(memory, high - low, MemKind::Kernel)?;
    for segment in elf.loadable() {
        let data = segment
            .data(elf.image())
            .map_err(|_| "a kernel segment is out of bounds")?;
        // SAFETY: inside the allocation, which was sized from the load span
        // this segment is part of; `.bss` is already zero.
        unsafe {
            ptr::copy_nonoverlapping(data.as_ptr(), image.at(segment.vaddr - low), data.len());
        };
    }
    entry::publish(image.at(0).addr(), image.len as usize);
    Ok(image)
}

/// Map one kernel segment with the permissions the linker gave it.
fn map_segment(
    kernel: &Mapper<Mips32>,
    tables: &mut Tables,
    segment: &Segment,
    image: Taken,
) -> Result<(), &'static str> {
    let flags = MapFlags {
        read: true,
        write: segment.flags & PF_W != 0,
        execute: segment.flags & PF_X != 0,
        user: false,
        global: true,
        device: false,
        uncached: false,
        write_combining: false,
    };
    let base = segment.vaddr & !(PAGE_SIZE - 1);
    let length = (segment.vaddr - base + segment.memsz).next_multiple_of(PAGE_SIZE);
    kernel
        .map_range(
            tables,
            VirtAddr(base),
            PhysAddr(image.base + (base - KERNEL_VIRT_BASE)),
            length,
            flags,
        )
        .map_err(|_| "could not map a kernel segment")
}

/// Place Ferrix, describe the machine to it, and jump.
pub(crate) fn boot(
    memory: &mut Memory,
    kernel: &[u8],
    device_tree: &[u8],
    cmdline: &str,
) -> Result<Infallible, &'static str> {
    let elf = parse_kernel(kernel)?;
    let image = place_kernel(memory, &elf)?;
    let pool = take(memory, TABLE_POOL_BYTES, MemKind::PageTables)?;
    let stack = take(memory, BOOT_STACK_SIZE, MemKind::BootStack)?;
    let info = take(memory, BOOT_INFO_BYTES, MemKind::BootInfo)?;
    let tree = take(memory, device_tree.len() as u64, MemKind::DeviceTree)?;
    // SAFETY: the allocation is at least as long as the tree.
    unsafe { ptr::copy_nonoverlapping(device_tree.as_ptr(), tree.at(0), device_tree.len()) };

    // Nothing is allocated after this, so this is the map the kernel gets.
    let mut map = [NO_REGION; MAX_REGIONS];
    let count = memory.regions(&mut map);
    let regions = map.get(..count).unwrap_or(&[]);
    let top = regions
        .iter()
        .filter(|region| region.kind.is_ram())
        .map(MemRegion::end)
        .max()
        .ok_or("the device tree describes no RAM")?;
    let physmap_len = top.next_multiple_of(PHYSMAP_ALIGN);
    if physmap_len > TABLE_LIMIT {
        return Err("the device tree describes RAM above the 512 MiB this port reaches");
    }

    let mut tables = Tables { pool, used: 0 };
    let root = tables
        .allocate_table()
        .ok_or("no frame for the kernel root")?;
    let user_root = tables
        .allocate_table()
        .ok_or("no frame for the user root")?;
    let mapper: Mapper<Mips32> = Mapper::new(root);
    for (base, len) in direct_map_runs(regions.iter().copied(), 0, physmap_len) {
        mapper
            .map_range(
                &mut tables,
                VirtAddr(window(base)),
                PhysAddr(base),
                len,
                MapFlags::KERNEL_DATA,
            )
            .map_err(|_| "could not build the direct map")?;
    }
    for segment in elf.loadable() {
        map_segment(&mapper, &mut tables, &segment, image)?;
    }
    say!(
        "  kernel {:#x}+{:#x}, {} page tables at {:#x}, {count} memory regions",
        image.base,
        image.len,
        tables.used / PAGE_SIZE,
        pool.base
    );

    let room = (REGIONS_OFFSET - CMDLINE_OFFSET) as usize;
    let cmdline = cmdline.get(..cmdline.len().min(room)).unwrap_or("");
    let stack_top = window(stack.base + stack.len);
    let boot_info = BootInfo {
        magic: BOOTINFO_MAGIC,
        version: BOOTINFO_VERSION,
        arch: Arch::Mips32,
        regions: window(info.base + REGIONS_OFFSET),
        regions_len: count as u64,
        physmap_base: PHYSMAP_BASE,
        physmap_phys: 0,
        physmap_len,
        kernel_phys: image.base,
        kernel_virt: KERNEL_VIRT_BASE,
        kernel_len: image.len,
        root_table_phys: root.0,
        ttbr0_phys: 0,
        loader_alias_phys: 0,
        loader_alias_len: 0,
        boot_stack_top: stack_top,
        boot_stack_size: stack.len,
        framebuffer: Framebuffer::NONE,
        initrd_phys: 0,
        initrd_len: 0,
        rsdp: 0,
        dtb: tree.base,
        dtb_len: device_tree.len() as u64,
        uefi_system_table: 0,
        cmdline: if cmdline.is_empty() {
            0
        } else {
            window(info.base + CMDLINE_OFFSET)
        },
        cmdline_len: cmdline.len() as u64,
        firmware_time: 0,
        firmware_seed: [0; 32],
        firmware_flags: 0,
        firmware_seed_len: 0,
        kaslr: Kaslr::fixed(&LAYOUT, KASLR_NOT_OFFERED),
        pstore_phys: 0,
        pstore_len: 0,
        smbios: 0,
        smbios_len: 0,
    };
    // SAFETY: the info area is the loader's and holds the three where their
    // offsets put them: `count` is at most `MAX_REGIONS`, which fits.
    unsafe {
        ptr::copy_nonoverlapping(cmdline.as_ptr(), info.at(CMDLINE_OFFSET), cmdline.len());
        ptr::copy_nonoverlapping(regions.as_ptr(), info.at(REGIONS_OFFSET).cast(), count);
        ptr::write_volatile(info.at(0).cast(), boot_info);
    }
    say!("entering Ferrix at {:#x}", elf.entry());
    // SAFETY: everything the kernel is handed is complete, and its image was
    // published when it was placed.
    unsafe {
        entry::enter_kernel(Handoff {
            kernel_root: window(root.0) as u32,
            user_root: window(user_root.0) as u32,
            stack_top: stack_top as u32,
            entry: elf.entry() as u32,
            boot_info: window(info.base) as u32,
        })
    }
}
