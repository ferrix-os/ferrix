//! The Ferrix UEFI loader.
//!
//! Firmware calls [`efi_main`] with a stack set up and the MMU on — in 64-bit
//! mode on the 64-bit pair, in SVC mode on ARMv7-A — which is why this project
//! has no bootstrap assembly on any architecture. From there the job is:
//!
//! 1. read the kernel off the volume the loader came from,
//! 2. choose where it, the direct map and the vmap arena go (`kaslr`), copy
//!    it, and patch it to run there,
//! 3. build the address space `docs/ARCHITECTURE.md` §4 describes,
//! 4. take firmware's memory map and leave boot services,
//! 5. install the new tables and jump.
//!
//! Only step 5 is assembly, and only because the return address of a Rust
//! function call would be in the address space we just replaced.

#![no_std]
#![no_main]

mod arch;
mod badframes;
mod bootlog;
mod console;
mod events;
mod kaslr;
mod load;
mod netreport;
mod policy;
mod pstore;
mod report_url;
mod services;
mod slots;
mod smbios;
mod splash;
mod stripes;
mod uefi;

use core::convert::Infallible;
use core::panic::PanicInfo;
use core::ptr;

use ferrix_bootinfo::{
    BOOT_STACK_SIZE, BOOTINFO_MAGIC, BOOTINFO_VERSION, BootInfo, FIRMWARE_SEED, FIRMWARE_TIME,
    Framebuffer, MemRegion, PAGE_SIZE,
};

use console::println;
use load::{AddressSpace, DirectMap, KernelImage, LoaderMemory};
use services::{Allocation, BootError, MemoryMap, Result, Services};
use uefi::tables::{ACPI_10_GUID, ACPI_20_GUID, DEVICE_TREE_GUID, MemoryType, SystemTable};
use uefi::{Handle, Status};

/// Where the kernel lives on the EFI system partition.
const KERNEL_PATH: &str = "/FERRIX/KERNEL.ELF";

/// Where the initramfs is, when the image carries one.
const INITRD_PATH: &str = "/FERRIX/INITRD.IMG";

/// Where the loader looks for a kernel command line: a text file beside the
/// kernel, so an option such as `ferrix.onexit=reset` survives a reset that
/// clears what firmware was told.
const CMDLINE_PATH: &str = "/FERRIX/CMDLINE.TXT";

/// Where the image keeps options of its own: `cargo xtask flash --compositor`
/// writes `ferrix.checks=skip` here, and every `flash` rewrites or removes it.
/// A file of its own rather than lines in `CMDLINE.TXT`, which is the card
/// owner's and which `flash` never touches; appended after it, so that an
/// option given in both is the owner's, the kernel taking the first of a key.
const DEFAULTS_PATH: &str = "/FERRIX/DEFAULTS.TXT";

/// Bytes set aside for the boot info structure and the memory map behind it.
/// At 24 bytes a region this holds around 2700 of them; firmware typically
/// reports fewer than a hundred.
const BOOT_INFO_BYTES: u64 = 64 * 1024;

/// Offset of the memory region array within that allocation.
const REGIONS_OFFSET: u64 = PAGE_SIZE;

/// Offset of the command line within that allocation: straight after the
/// `BootInfo`, before the region array, which bounds how long it may be.
const CMDLINE_OFFSET: u64 = size_of::<BootInfo>() as u64;

/// What every flattened device tree begins with, big-endian.
const FDT_MAGIC: u32 = 0xD00D_FEED;

/// The largest device tree the loader will copy. QEMU's is a few kilobytes and
/// a board's a few tens; the bound is there so that a corrupt size field
/// cannot make the loader try to allocate the machine.
const MAX_DEVICE_TREE: u64 = 2 * 1024 * 1024;

/// Firmware's entry point.
///
/// The name is what the UEFI targets look for; it is not called from Rust.
#[unsafe(no_mangle)]
extern "efiapi" fn efi_main(image: Handle, system_table: *mut SystemTable) -> Status {
    if !system_table.is_null() {
        // SAFETY: firmware passed this table and guarantees it is live for the
        // whole of boot services.
        let table = unsafe { &*system_table };
        // SAFETY: `con_out` is firmware's own text output protocol, and
        // `console::shutdown` is called before boot services end.
        unsafe { console::init(table.con_out) };
    }

    println!(
        "Ferrix loader {} ({})",
        env!("CARGO_PKG_VERSION"),
        arch::ARCH.name()
    );

    match boot(image, system_table) {
        // `boot` returns `Infallible` on success, so this arm cannot be reached
        // and the compiler knows it.
        Ok(never) => match never {},
        Err(error) => {
            println!("FERRIX-PANIC loader: {error}");
            // Netbooted, the boot log says why on the server too -- unless
            // the loader was already leaving firmware, when nothing of it
            // may be called again.
            if !netreport::has_left_firmware() {
                // SAFETY: these are the arguments firmware passed, and boot
                // services have not been exited: the flag is set before the
                // loader starts to leave them.
                if let Ok(services) = unsafe { Services::new(image, system_table) } {
                    netreport::send_boot_log(&services);
                }
            }
            Status::LOAD_ERROR
        }
    }
}

/// Where the direct map will end, measured before anything the kernel is
/// handed is allocated, so that all of it can be placed below that.
///
/// Only a 32-bit machine with more RAM than the direct map holds is changed by
/// the ceiling this sets; everywhere else it is the top of RAM.
fn measure_direct_map(services: &Services) -> Result<DirectMap> {
    let probe = services.allocate(
        "allocating a buffer to measure RAM",
        services.memory_map_size()?,
        MemoryType::LOADER_DATA,
    )?;
    let direct = DirectMap::of(&services.memory_map(probe)?)?;
    services.free("freeing the RAM measuring buffer", probe)?;
    Ok(direct)
}

/// Say what the kernel's address space came to.
fn report_address_space(memory: &LoaderMemory, space: &AddressSpace, switch: load::Switch) {
    println!(
        "  {} page tables, roots {:#x}/{:#x}",
        memory.tables_used(),
        space.kernel_root.0,
        space.identity_root.0
    );
    // Only on a machine that needed either, so that the log of a machine that
    // did not is the log it always was.
    if let Some((base, len)) = space.loader_alias {
        println!("  loader mapped at {base:#x} inside the kernel tree, {len} bytes");
    }
    if let Some(page) = switch.trampoline {
        println!("  switch copied to a trampoline at {:#x}", page.address);
    }
}

/// Everything between firmware and the kernel.
fn boot(image: Handle, system_table: *mut SystemTable) -> Result<Infallible> {
    // SAFETY: these are the arguments firmware passed to `efi_main`, and boot
    // services have not been exited.
    let services = unsafe { Services::new(image, system_table)? };
    arch::prepare_cpu().map_err(BootError::plain)?;

    let direct = measure_direct_map(&services)?;
    services.allocate_below(direct.end());

    // Before the kernel is placed: the command line can say `nokaslr`.
    let (area, pstore) = boot_info_and_pstore(&services, direct)?;
    let loader = services.image_range()?;
    let (kernel, choice) = stage_kernel(&services, (direct, loader), &area)?;
    let (info_area, cmdline_len, source) = area;
    let direct = direct.at(choice.physmap_base);
    let mut memory = LoaderMemory::new(&services)?;

    let stack = services.allocate(
        "allocating the boot stack",
        BOOT_STACK_SIZE,
        MemoryType::FERRIX_BOOT_STACK,
    )?;
    let device_tree = copy_device_tree(&services)?;
    let smbios = smbios::copy(&services);
    let initrd = initrd_of(&services, &source)?;
    let switch = load::place_switch(
        &services,
        direct,
        loader,
        (kernel.image.virt_base, kernel.image.memory.len),
    )?;
    // Room for the map as it will be when the loader leaves firmware, not as
    // it is now: everything allocated from here on -- the kernel's tables,
    // the graphics query, files read -- can split a region and add entries,
    // and a real machine's map is far longer than QEMU's. A buffer that
    // comes up short then fails `exit_boot_services` with nothing on screen.
    let map_buffer = services.allocate(
        "allocating the memory map buffer",
        services.memory_map_size()?.saturating_mul(2).max(64 * 1024),
        MemoryType::LOADER_DATA,
    )?;

    // A first look at the memory map, only to learn where RAM is. The map
    // fetched here is stale the moment anything else is allocated, which is
    // why the one handed to the kernel is fetched again below.
    let first_look = services.memory_map(map_buffer)?;
    direct.confirm(&first_look)?;
    println!(
        "  direct map of {:#x}..{:#x}, kernel at {:#x}",
        direct.origin,
        direct.end(),
        kernel.image.memory.address
    );

    // Everything the kernel is handed has to be reachable through the direct
    // map. The ceiling set above is meant to guarantee it; this is the check
    // that it did, since firmware is the one choosing the addresses.
    let handed_over = [kernel.image.memory, memory.pool(), stack, info_area];
    let copied = [device_tree, smbios, initrd].into_iter().flatten();
    if !handed_over
        .into_iter()
        .chain(copied.map(|(copy, _)| copy))
        .all(|allocation| direct.covers(allocation))
    {
        return Err(BootError::plain(
            "firmware placed a loader allocation above the direct map",
        ));
    }

    let space = load::build_address_space(
        &mut memory,
        &kernel.elf()?,
        &kernel.image,
        // Still the map `direct` was measured from: nothing has been
        // allocated since, and the buffer is not fetched into again until
        // the final map is taken below.
        (direct, &first_look),
        switch.identity,
        firmware_rsdp(&services),
    )?;
    report_address_space(&memory, &space, switch);

    // After the address space is built from `first_look`: asking firmware
    // for its graphics outputs allocates, which changes the map.
    let framebuffer = report_framebuffer(services.framebuffer(&first_look));
    stripes::record(framebuffer.as_ref());
    splash::read(cmdline_in(info_area, cmdline_len));

    write_boot_info(
        &services,
        (&kernel.image, choice),
        &space,
        stack,
        (info_area, cmdline_len, pstore),
        direct,
        Carried {
            device_tree,
            initrd,
            framebuffer,
            smbios,
        },
    );

    // The last line the boot log holds; a netbooted loader sends it now,
    // while firmware (and iPXE) can still be called. What iPXE allocates for
    // that is in the final map, which is fetched below.
    measure_handed_over(&services, &kernel, (info_area, cmdline_len), initrd)?;
    println!("  handing over to the kernel");
    netreport::send_boot_log(&services);

    // Past this line firmware is gone: no allocation, no console, no protocols.
    netreport::firmware_left();
    leave_and_record(&services, map_buffer, info_area, direct);

    // The Arm architectures turn the MMU off in the middle of the switch, so
    // anything still dirty in a cache would vanish. No-op on x86-64.
    arch::clean_dcache(memory.pool().address, memory.pool().len);
    // The loader's own image, because the switch turns the caches off and then
    // fetches the rest of itself from RAM — and firmware wrote this image, and
    // its relocations, as data.
    arch::clean_dcache(loader.0, loader.1);
    arch::clean_dcache(kernel.image.memory.address, kernel.image.memory.len);
    arch::clean_dcache(info_area.address, info_area.len);
    arch::clean_dcache(stack.address, stack.len);
    switch.clean();
    for (copy, _) in [device_tree, smbios, initrd].into_iter().flatten() {
        arch::clean_dcache(copy.address, copy.len);
    }
    stripes::reached(stripes::Step::Cleaned);
    stripes::reached(stripes::Step::Entering);

    // SAFETY: boot services are gone, `prepare_cpu` ran above, and the tables
    // in `space` identity map the page the switch runs from — the loader's own
    // code, or the trampoline — which is what makes the instruction after the
    // switch fetchable.
    unsafe {
        arch::enter_kernel(arch::Handoff {
            root_table: space.kernel_root.0,
            identity_table: space.identity_root.0,
            entry: kernel.image.entry,
            // Both the stack and the boot info are in RAM, so the direct map
            // already covers them and neither needs a mapping of its own.
            stack_top: direct.address(stack.address + stack.len),
            boot_info: direct.address(info_area.address),
            switch: switch.trampoline.map(|page| page.address),
        })
    }
}

/// The initramfs: the slot's, or the ESP's when the kernel comes from there.
fn initrd_of(services: &Services, source: &slots::Choice) -> Result<Option<(Allocation, u64)>> {
    match source {
        slots::Choice::Slot(slot) => Ok(slot.initrd),
        slots::Choice::NoSlots | slots::Choice::Rescue => load_initrd(services),
    }
}

/// Read the initramfs, if the image carries one.
///
/// Absent is not an error: a board card flashed before stage 8, or an image
/// assembled by hand, boots as it always did and the kernel reports that it
/// was handed nothing. Every other failure to read it is one, because a
/// half-read archive would unpack as a filesystem quietly missing files.
///
/// In memory the map reports as `Initrd`, which nothing reclaims: the kernel
/// reads the archive through the direct map after the loader is gone.
fn load_initrd(services: &Services) -> Result<Option<(Allocation, u64)>> {
    match services.read_file(INITRD_PATH, MemoryType::FERRIX_INITRD) {
        Ok((file, len)) => {
            println!("  initramfs {} KiB", len.div_ceil(1024));
            Ok(Some((file, len)))
        }
        Err(error) if error.status == Some(Status::NOT_FOUND) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Copy firmware's device tree into memory the kernel keeps.
///
/// Firmware's own copy lives wherever firmware put it — U-Boot uses
/// `EfiACPIReclaimMemory`, which the kernel hands to the frame allocator once
/// interrupt bring-up has read it — and stage 10 enumerates devices from the
/// tree long after that. So the loader takes a copy, in memory the map reports
/// as `DeviceTree`, which nothing reclaims.
///
/// `None` on a machine that offers no tree, which is the ordinary case on
/// x86-64 and on AArch64 under ACPI.
fn copy_device_tree(services: &Services) -> Result<Option<(Allocation, u64)>> {
    let Some(tree) = services.configuration_table(&DEVICE_TREE_GUID) else {
        return Ok(None);
    };

    // SAFETY: firmware published a device tree at this address, identity
    // mapped under boot services, and every tree begins with a forty-byte
    // header whose first eight bytes are read here.
    let header = unsafe { core::slice::from_raw_parts(tree as *const u8, 8) };
    let word = |at: usize| {
        header
            .get(at..at + 4)
            .and_then(|bytes| <[u8; 4]>::try_from(bytes).ok())
            .map_or(0, u32::from_be_bytes)
    };
    if word(0) != FDT_MAGIC {
        return Err(BootError::plain(
            "firmware's device tree does not begin with the device tree magic",
        ));
    }
    let len = u64::from(word(4));
    if !(40..=MAX_DEVICE_TREE).contains(&len) {
        return Err(BootError::plain(
            "firmware's device tree claims an impossible size",
        ));
    }

    let copy = services.allocate(
        "copying the device tree",
        len,
        MemoryType::FERRIX_DEVICE_TREE,
    )?;
    // SAFETY: firmware's tree is `len` bytes long by its own header, the copy
    // is a fresh allocation of at least that many, and the two cannot overlap.
    unsafe { ptr::copy_nonoverlapping(tree as *const u8, copy.address as *mut u8, len as usize) };
    println!("  device tree copied, {len} bytes");
    Ok(Some((copy, len)))
}

/// The kernel file and the image copied out of it.
///
/// The file allocation is kept because the parsed [`ferrix_elf::Elf`] borrows
/// it, and the address space is built from the same parse that placed it.
#[derive(Clone, Copy, Debug)]
struct StagedKernel {
    file: Allocation,
    file_len: u64,
    image: KernelImage,
}

impl StagedKernel {
    /// Re-borrow the file bytes as a parsed image.
    fn elf(&self) -> Result<ferrix_elf::Elf<'_>> {
        // SAFETY: `file` is our own allocation, firmware filled `file_len` of
        // its bytes, and it is identity mapped and not freed until we exit.
        let bytes = unsafe {
            core::slice::from_raw_parts(self.file.address as *const u8, self.file_len as usize)
        };
        load::parse_kernel(bytes)
    }
}

/// Allocate the boot info area, choose a slot or the ESP (`slots`), and
/// put the command line in the area; say how many bytes it came to, and
/// where the kernel and initramfs come from.
fn boot_info_area(services: &Services) -> Result<(Allocation, u64, slots::Choice)> {
    let info_area = services.allocate(
        "allocating the boot info",
        BOOT_INFO_BYTES,
        MemoryType::FERRIX_BOOT_INFO,
    )?;
    let capacity = (REGIONS_OFFSET - CMDLINE_OFFSET) as usize;
    // SAFETY: these bytes are inside `info_area`, the loader's own zeroed
    // allocation of BOOT_INFO_BYTES, between the `BootInfo` and the region
    // array, which nothing else refers to until the kernel is entered.
    let destination = unsafe {
        core::slice::from_raw_parts_mut((info_area.address + CMDLINE_OFFSET) as *mut u8, capacity)
    };
    let choice = slots::choose(services, destination)?;
    if let slots::Choice::Slot(slot) = &choice {
        if let Some(text) = destination
            .get(..slot.cmdline_len as usize)
            .and_then(|bytes| core::str::from_utf8(bytes).ok())
        {
            println!("  cmdline  {text}  (from the slot)");
        }
        return Ok((info_area, slot.cmdline_len, choice));
    }
    println!("  boot     esp");
    Ok((info_area, load_cmdline(services, info_area), choice))
}

/// The pages the machine-check banks name kept out first, before any of the
/// loader's allocations (`docs/MACHINE-CHECK-RESTART.md` §2.5), then the
/// event log's bad-frame set (§9.3; the GPT scan frees what it read); then the boot
/// info area with its command line, then the pstore region: before the
/// kernel's allocations, since the region goes where the previous boot's
/// was, and after the command line, which can turn it off. `pstore::take`
/// itself refuses a region the direct map does not cover, and keeps out the
/// frames the boot before retired.
fn boot_info_and_pstore(
    services: &Services,
    direct: DirectMap,
) -> Result<((Allocation, u64, slots::Choice), Option<Allocation>)> {
    let mut kept = badframes::from_banks(services);
    let mut opened = events::open(services);
    if let events::Opened::Present(log) = &mut opened {
        events::keep_out(log, services, &mut kept);
    }
    let area = boot_info_area(services)?;
    // The mode once, with the command line; a choice loader releases what
    // it keeps out no longer after the region is taken (§10.3).
    let mode = badframes::mode(cmdline_of(&area));
    let pstore = pstore::take(
        services,
        cmdline_of(&area),
        direct,
        &mut kept,
        &mut opened,
        mode,
    );
    #[cfg(ferrix_bad_frames = "choice")]
    badframes::release(services, &mut kept, mode);
    Ok((area, pstore))
}

/// The command line [`boot_info_area`] put in the boot info area, or nothing
/// if it is not UTF-8 (which the kernel then refuses on its own).
fn cmdline_of((info_area, cmdline_len, _): &(Allocation, u64, slots::Choice)) -> &'static str {
    cmdline_in(*info_area, *cmdline_len)
}

/// The `cmdline_len` bytes of command line in `info_area`.
fn cmdline_in(info_area: Allocation, cmdline_len: u64) -> &'static str {
    core::str::from_utf8(cmdline_bytes(info_area, cmdline_len)).unwrap_or("")
}

/// The command line's bytes in the boot information area, exactly as the
/// kernel is handed them.
fn cmdline_bytes(info_area: Allocation, cmdline_len: u64) -> &'static [u8] {
    // SAFETY: `load_cmdline` or the slot wrote `cmdline_len` bytes there,
    // inside the loader's own allocation, which lives until the kernel is
    // entered, and nothing writes them again.
    unsafe {
        core::slice::from_raw_parts(
            (info_area.address + CMDLINE_OFFSET) as *const u8,
            cmdline_len as usize,
        )
    }
}

/// Measure into PCR 9 what the kernel is handed (TPM-SEALED-KEYS.md section 3,
/// H.SIGN.8): `ferrix-boot-policy`'s four events over the kernel file as read,
/// the command line as handed over, and the archive's description and manager.
/// Called after the last write to the command line. Without a TCG2 protocol it
/// says so and the kernel starts: PCR 9 is then not what any seal names. With
/// one, an event that fails is followed by the cap event (ledger 11803 M1), and
/// when no extend at all succeeded the boot stops here: PCR 9 would be at its
/// reset value, from which a later program could replay the four digests.
fn measure_handed_over(
    services: &Services,
    kernel: &StagedKernel,
    (info_area, cmdline_len): (Allocation, u64),
    initrd: Option<(Allocation, u64)>,
) -> Result<()> {
    let began = arch::counter();
    let mut failure: Option<uefi::Status> = None;
    // The four digests are computed only once firmware's protocol is found: a
    // machine without a TPM pays for no hash pass.
    let events = || {
        // SAFETY: `file` is the loader's own allocation, firmware filled
        // `file_len` of its bytes, and it is not freed until the kernel runs.
        let file = unsafe {
            core::slice::from_raw_parts(kernel.file.address as *const u8, kernel.file_len as usize)
        };
        // SAFETY: as for `file`: the initramfs copy handed to the kernel.
        let archive = initrd.map(|(copy, len)| unsafe {
            core::slice::from_raw_parts(copy.address as *const u8, len as usize)
        });
        ferrix_boot_policy::measurements(file, cmdline_bytes(info_area, cmdline_len), archive)
    };
    let outcome = ferrix_boot_policy::measure_with(services.tcg2(), events, |tcg2, event| {
        let status = services::extend_pcr9(*tcg2, event);
        if status == uefi::Status::VOLUME_FULL {
            ferrix_boot_policy::Extended::LogFull
        } else if status.is_error() {
            if failure.is_none() {
                failure = Some(status);
            }
            ferrix_boot_policy::Extended::Failed
        } else {
            ferrix_boot_policy::Extended::Done
        }
    });
    match outcome.map(|outcome| (outcome, failure)) {
        None => println!(
            "  tpm      PCR 9 not measured: no TCG2 protocol; the kernel starts, and no seal is released"
        ),
        Some((ferrix_boot_policy::Outcome::Whole, _)) => println!(
            "  tpm      PCR 9: {} events measured (kernel, command line, description, manager) in {} counter ticks",
            ferrix_boot_policy::EVENTS,
            arch::counter().wrapping_sub(began)
        ),
        Some((ferrix_boot_policy::Outcome::Partial { failed, capped }, status)) => println!(
            "  tpm      PCR 9 not measured whole: event {failed} failed ({status:?}), {}; the kernel starts, and no seal is released",
            if capped {
                "capped"
            } else {
                "the cap failed too"
            }
        ),
        Some((ferrix_boot_policy::Outcome::Unmeasured, status)) => {
            println!("  tpm      no extend of PCR 9 succeeded ({status:?}), the cap's included");
            return Err(BootError::plain(
                "no extend of PCR 9 succeeded: PCR 9 is at its reset value, so the boot stops",
            ));
        }
    }
    Ok(())
}

/// Read the kernel, decide where it and the other moving regions go, and copy
/// it there.
///
/// `info_area` holds the `cmdline_len` bytes of command line
/// [`load_cmdline`] put there, which may say `nokaslr`.
fn stage_kernel(
    services: &Services,
    (direct, loader): (DirectMap, (u64, u64)),
    (info_area, cmdline_len, source): &(Allocation, u64, slots::Choice),
) -> Result<(StagedKernel, kaslr::Choice)> {
    let (info_area, cmdline_len) = (*info_area, *cmdline_len);
    let (file, file_len) = match source {
        slots::Choice::Slot(slot) => slot.kernel,
        slots::Choice::NoSlots => load::read_kernel_file(services, KERNEL_PATH)?,
        slots::Choice::Rescue => match load::read_kernel_file(services, KERNEL_PATH) {
            Err(error) if error.status == Some(Status::NOT_FOUND) => {
                return Err(BootError::plain(
                    "no slot verifies and the ESP holds no kernel",
                ));
            }
            other => other?,
        },
    };
    let staged = StagedKernel {
        file,
        file_len,
        image: KernelImage::EMPTY,
    };
    let elf = staged.elf()?;
    let declined = kaslr::declined(cmdline_in(info_area, cmdline_len));
    let choice = kaslr::choose(
        services,
        &elf,
        load::kernel_span(&elf)?,
        direct,
        loader,
        declined,
    )?;
    let image = load::place_kernel(services, &elf, choice.kernel_virt)?;
    Ok((StagedKernel { image, ..staged }, choice))
}

/// What the loader copied into memory the kernel keeps, besides the kernel.
///
/// All optional, and each described to the kernel the same way: where the
/// copy is, and how many of its bytes are real.
#[derive(Clone, Copy, Debug)]
struct Carried {
    /// The device tree, on a machine that has one.
    device_tree: Option<(Allocation, u64)>,
    /// The initramfs, on an image that carries one.
    initrd: Option<(Allocation, u64)>,
    /// The framebuffer [`Services::framebuffer`] chose, if any.
    framebuffer: Option<Framebuffer>,
    /// Firmware's SMBIOS entry point and table, copied (`smbios::copy`).
    smbios: Option<(Allocation, u64)>,
}

/// Where firmware's ACPI root system description pointer is, or zero.
///
/// Asked twice, by the direct map and by the boot info, and answered the same
/// both times: the configuration table does not change under boot services.
fn firmware_rsdp(services: &Services) -> u64 {
    services
        .configuration_table(&ACPI_20_GUID)
        .or_else(|| services.configuration_table(&ACPI_10_GUID))
        .unwrap_or(0)
}

/// Fill in everything about the boot info that firmware can still be asked.
fn write_boot_info(
    services: &Services,
    (kernel, choice): (&KernelImage, kaslr::Choice),
    space: &AddressSpace,
    stack: Allocation,
    (info_area, cmdline_len, pstore): (Allocation, u64, Option<Allocation>),
    direct: DirectMap,
    carried: Carried,
) {
    let Carried {
        device_tree,
        initrd,
        framebuffer,
        smbios,
    } = carried;
    let time = services.firmware_time();
    let seed = services.firmware_seed();
    // What the kernel's clock and random generator start from, said here
    // because firmware is the only one who can say which it lacked.
    println!(
        "  firmware clock {}, random number protocol {}",
        if time.is_some() { "read" } else { "absent" },
        if seed.is_some() { "read" } else { "absent" }
    );
    let info = BootInfo {
        magic: BOOTINFO_MAGIC,
        version: BOOTINFO_VERSION,
        arch: arch::ARCH,
        // Filled in by `finish_boot_info` once the final map has been taken.
        regions: 0,
        regions_len: 0,
        physmap_base: direct.base,
        physmap_phys: direct.origin,
        physmap_len: direct.len,
        kernel_phys: kernel.memory.address,
        kernel_virt: kernel.virt_base,
        kernel_len: kernel.memory.len,
        root_table_phys: space.kernel_root.0,
        ttbr0_phys: if arch::SEPARATE_IDENTITY_TABLE {
            space.identity_root.0
        } else {
            0
        },
        loader_alias_phys: space.loader_alias.map_or(0, |(base, _)| base),
        loader_alias_len: space.loader_alias.map_or(0, |(_, len)| len),
        boot_stack_top: direct.address(stack.address + stack.len),
        boot_stack_size: stack.len,
        framebuffer: framebuffer.unwrap_or(Framebuffer::NONE),
        initrd_phys: initrd.map_or(0, |(file, _)| file.address),
        initrd_len: initrd.map_or(0, |(_, len)| len),
        rsdp: firmware_rsdp(services),
        dtb: device_tree.map_or(0, |(copy, _)| copy.address),
        dtb_len: device_tree.map_or(0, |(_, len)| len),
        uefi_system_table: services.system_table() as u64,
        cmdline: if cmdline_len == 0 {
            0
        } else {
            direct.address(info_area.address + CMDLINE_OFFSET)
        },
        cmdline_len,
        firmware_time: time.unwrap_or(0),
        firmware_seed: seed.unwrap_or([0; 32]),
        firmware_flags: time.map_or(0, |_| FIRMWARE_TIME) | seed.map_or(0, |_| FIRMWARE_SEED),
        firmware_seed_len: seed.map_or(0, |bytes| bytes.len() as u64),
        kaslr: choice.kaslr,
        pstore_phys: pstore.map_or(0, |region| region.address),
        pstore_len: pstore.map_or(0, |region| region.len),
        smbios: smbios.map_or(0, |(copy, _)| copy.address),
        smbios_len: smbios.map_or(0, |(_, len)| len),
    };

    // SAFETY: `info_area` is our own allocation of BOOT_INFO_BYTES, identity
    // mapped, and larger than one BootInfo.
    unsafe { ptr::write_volatile(info_area.address as *mut BootInfo, info) };
}

/// Say which framebuffer the loader chose, of how many graphics outputs, and
/// whether the kernel will draw a panic on it; and pass the choice on.
fn report_framebuffer((framebuffer, outputs): (Option<Framebuffer>, usize)) -> Option<Framebuffer> {
    if let Some(chosen) = framebuffer {
        println!(
            "  framebuffer {}x{} at {:#x}, of {outputs} graphics outputs, {}",
            chosen.width,
            chosen.height,
            chosen.phys,
            if chosen.is_reclaimable() {
                "in memory the kernel reclaims: no panic screen"
            } else {
                "outside the allocator's memory"
            }
        );
    }
    framebuffer
}

/// Leave firmware and put the final memory map in the boot info.
///
/// From here the screen's only report is `stripes`: a bar per step, and a
/// red one where a step failed, after which the loader stops -- firmware's
/// console is gone, and returning an error to it says nothing anyone sees.
fn leave_and_record(
    services: &Services,
    map_buffer: Allocation,
    info_area: Allocation,
    direct: DirectMap,
) {
    stripes::reached(stripes::Step::Printed);
    console::shutdown();
    // Over firmware's text, which nothing writes any more.
    splash::show(services);
    stripes::tick(stripes::Tick::ConsoleGone);
    let Ok(map) = leave_firmware(services, map_buffer) else {
        stripes::failed(stripes::Step::LeftFirmware);
    };
    stripes::reached(stripes::Step::LeftFirmware);
    // A map longer than the boot info holds would lose regions the kernel
    // needs -- its own image among them -- without a word; so would a tag
    // that could not be applied.
    let Some(regions) = record_memory_map(&map, info_area, &services.tags()) else {
        stripes::failed(stripes::Step::MapRecorded);
    };
    finish_boot_info(info_area, regions, direct, &map);
    stripes::reached(stripes::Step::MapRecorded);
}

/// Take the final memory map and leave boot services.
///
/// The specification allows `exit_boot_services` to fail if the map changed
/// between fetching it and the call, and says to fetch it again and retry once.
fn leave_firmware(services: &Services, buffer: Allocation) -> Result<MemoryMap> {
    let map = services.memory_map(buffer)?;
    stripes::tick(stripes::Tick::FirstMap);
    stripes::stop();
    if services.exit_boot_services(map.key).is_ok() {
        stripes::tick(stripes::Tick::FirstExitOk);
        return Ok(map);
    }
    stripes::tick(stripes::Tick::FirstExitFailed);

    let map = services.memory_map(buffer)?;
    stripes::tick(stripes::Tick::SecondMap);
    services.exit_boot_services(map.key)?;
    Ok(map)
}

/// Read `CMDLINE.TXT` and then `DEFAULTS.TXT`, where the volume has them, into
/// the boot info area as one command line, and say how many bytes it came to.
///
/// A missing file is the ordinary case and says nothing. A file that cannot be
/// used is reported and ignored rather than refused: every option the kernel
/// reads has a safe default, and a board that will not boot because of a typo
/// in a text file is worse than one that boots without the option. The two
/// are joined by a space, the owner's first, so the kernel -- which takes the
/// first word with a key -- takes the owner's value over the image's.
fn load_cmdline(services: &Services, info_area: Allocation) -> u64 {
    let capacity = (REGIONS_OFFSET - CMDLINE_OFFSET) as usize;
    // SAFETY: these bytes are inside `info_area`, the loader's own zeroed
    // allocation of BOOT_INFO_BYTES, between the `BootInfo` and the region
    // array, which nothing else refers to until the kernel is entered; the
    // files the text is read into are other allocations.
    let destination = unsafe {
        core::slice::from_raw_parts_mut((info_area.address + CMDLINE_OFFSET) as *mut u8, capacity)
    };
    let mut written = 0usize;
    for (path, whose) in [
        (CMDLINE_PATH, ""),
        (DEFAULTS_PATH, ", the image's defaults"),
    ] {
        let Some(text) = read_command_file(services, path, capacity) else {
            continue;
        };
        if text.is_empty() {
            continue;
        }
        let gap = usize::from(written > 0);
        let Some(slot) = destination.get_mut(written..written + gap + text.len()) else {
            println!("  cmdline  {path} is ignored: the command line has no room left for it");
            continue;
        };
        let (space, rest) = slot.split_at_mut(gap);
        space.fill(b' ');
        rest.copy_from_slice(text.as_bytes());
        written += gap + text.len();
        println!("  cmdline  {text}  (from {path}{whose})");
    }
    written as u64
}

/// One command-line file's text, trimmed, or nothing when it is missing or
/// cannot be used -- which [`load_cmdline`] explains.
fn read_command_file<'a>(services: &Services, path: &str, capacity: usize) -> Option<&'a str> {
    let (file, len) = match services.read_file(path, MemoryType::LOADER_DATA) {
        Ok(read) => read,
        Err(error) if error.status == Some(Status::NOT_FOUND) => return None,
        Err(error) => {
            println!("  cmdline  {path} could not be read, so it is ignored: {error}");
            return None;
        }
    };
    // SAFETY: `read_file` filled `len` bytes of its own allocation, which is
    // identity mapped under boot services, never freed and not written again.
    let bytes = unsafe { core::slice::from_raw_parts(file.address as *const u8, len as usize) };
    match ferrix_bootinfo::command_line_from_file(bytes, capacity) {
        Ok(text) => Some(text),
        Err(why) => {
            println!("  cmdline  {path} is ignored: {why}");
            None
        }
    }
}

/// Copy the firmware memory map into the boot info, sorted by address.
///
/// Runs after `exit_boot_services`, so it touches nothing but memory the loader
/// allocated for itself.
fn record_memory_map(map: &MemoryMap, info_area: Allocation, tags: &services::Tags) -> Option<u64> {
    let array = (info_area.address + REGIONS_OFFSET) as *mut MemRegion;
    let capacity = (info_area.len - REGIONS_OFFSET) / size_of::<MemRegion>() as u64;

    // SAFETY: the array sits inside the loader's own allocation, `capacity` was
    // computed from that allocation's length, and `Services::allocate` zeroed
    // it. An all-zero `MemRegion` is a valid one -- base 0, length 0, kind
    // `Usable` -- so the slice is initialised even before anything is written.
    let slots = unsafe { core::slice::from_raw_parts_mut(array, capacity as usize) };

    let mut count = 0usize;
    for (slot, descriptor) in slots.iter_mut().zip(map.entries()) {
        *slot = load::describe(&descriptor);
        count += 1;
    }

    // Firmware usually reports the map in address order but is not required
    // to, and the kernel's frame allocator walks it assuming it is. Sorting a
    // slice needs no allocator, which is just as well: there is none, and
    // firmware is gone.
    if count != map.entries().count() {
        return None;
    }
    let written = slots.get_mut(..count)?;
    written.sort_unstable_by_key(|region| region.base);

    // Firmware was asked for loader data wherever the loader wanted a type
    // of its own (`Services::firmware_kind`); say which here.
    for tag in tags.iter() {
        count = ferrix_bootinfo::retag(slots, count, tag.base, tag.len, load::kind_of(tag.kind.0))?;
    }

    Some(count as u64)
}

/// Point the boot info at the memory map now that it exists.
fn finish_boot_info(info_area: Allocation, regions: u64, direct: DirectMap, map: &MemoryMap) {
    let info = info_area.address as *mut BootInfo;
    // SAFETY: `write_boot_info` put a BootInfo here, and nothing else refers to
    // it.
    let mut value = unsafe { ptr::read_volatile(info) };
    // The kernel reads this through the direct map, so the pointer it is given
    // has to be the virtual one.
    value.regions = direct.address(info_area.address + REGIONS_OFFSET);
    value.regions_len = regions;
    // Again from the final map, which is the one the frame allocator walks,
    // so what the kernel reads is what the allocator will do.
    if value.framebuffer.is_present() {
        let owned = ferrix_bootinfo::allocator_owns(
            map.entries().map(|descriptor| load::describe(&descriptor)),
            value.framebuffer.phys,
            value.framebuffer.size,
        );
        value.framebuffer.reclaimable = u32::from(owned);
    }
    // SAFETY: as above.
    unsafe { ptr::write_volatile(info, value) };
}

/// Where a loader panic ends up.
///
/// There is nothing to unwind to and, after `exit_boot_services`, nothing left
/// to print with — so this says what it can and stops the machine rather than
/// letting it wander.
#[panic_handler]
fn panic(info: &PanicInfo<'_>) -> ! {
    println!("FERRIX-PANIC loader: {info}");
    loop {
        core::hint::spin_loop();
    }
}
