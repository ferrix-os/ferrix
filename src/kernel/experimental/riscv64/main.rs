//! Experimental dual-hart Ferrix kernel entry for the Nano fixed map.
#![no_std]
#![no_main]
use ferrix_bootinfo::v10::{Arch, BOOTINFO_VERSION, BootInfo, BootView, KernelEntry};
use ferrix_bootinfo::{BOOTINFO_MAGIC, KERNEL_VIRT_BASE, MemKind, PAGE_SIZE, PHYSMAP_BASE};
extern crate alloc;
mod memory;
#[path = "../../src/arch/riscv64/mod.rs"]
mod riscv64;
mod platform {
    include!(concat!(env!("BOARD_DIR"), "/handoff.rs"));
}
unsafe extern "C" {
    fn smp() -> u64;
    fn init_traps();
    fn checks() -> u64;
}

fn reg(addr: usize) -> u64 {
    // SAFETY: single hart, aligned 64-bit status and map ports on this board.
    unsafe { core::ptr::read_volatile((addr | PHYSMAP_BASE as usize) as *const u64) }
}
fn write(addr: usize, value: u64) {
    // SAFETY: only aligned UART, LED and translation query ports are used.
    unsafe { core::ptr::write_volatile((addr | PHYSMAP_BASE as usize) as *mut u64, value) }
}
fn serial(s: &str) {
    for b in s.bytes() {
        while reg(0x2000) != 0 {}
        write(0x2000, b as u64);
    }
}
mod arch {
    pub fn kernel_write_protected() -> bool {
        super::reg(0x2020) == 1
    }
}
mod vmap {
    pub const DEMAND_WINDOW: u64 = ferrix_bootinfo::LAYOUT.vmap_base;
    pub const FRAMEBUFFER_WINDOW: u64 = DEMAND_WINDOW + 0x1000;
}
mod early {
    pub enum EarlyError {
        KernelImage(u64),
        FixedMap,
    }
}
struct EarlyMemory;
impl EarlyMemory {
    fn translate(&self, addr: u64) -> Option<u64> {
        write(0x2028, addr);
        let phys = reg(0x2028);
        (phys != u64::MAX).then_some(phys)
    }
    fn map_device(&mut self, _virt: u64, phys: u64, len: u64) -> Result<(), early::EarlyError> {
        if phys < 0x1000000 && phys.saturating_add(len) > 0xfe0000 {
            return Err(early::EarlyError::KernelImage(phys.max(0xfe0000)));
        }
        Err(early::EarlyError::FixedMap)
    }
}
include!(concat!(env!("BOARD_BUILD"), "/checks.rs"));

fn boot(view: &BootView<'_>) -> Result<(), &'static str> {
    let info = view.raw();
    if info.arch != Arch::Riscv64
        || info.regions != PHYSMAP_BASE + 0x18400
        || info.regions_len != 7
        || info.cmdline_len != 0
        || info.boot_stack_top != PHYSMAP_BASE + 0x8000
        || info.uefi_system_table != 0
    {
        return Err("handoff fields");
    }
    let (addr, len) = view.initrd().ok_or("no initrd")?;
    if addr != 0xfa0000 || len == 0 || len > 0x40000 {
        return Err("initrd bounds");
    }
    let r = view.region_of(addr).ok_or("initrd map")?;
    if r.kind != MemKind::Initrd
        || r.base != addr
        || r.len != 0x40000
        || view
            .region_of(0xfe0000)
            .is_none_or(|k| k.kind != MemKind::Kernel || k.len != 0x20000)
    {
        return Err("reservation");
    }
    // SAFETY: immutable loader-owned extent, checked above and excluded from allocation.
    let archive =
        unsafe { core::slice::from_raw_parts((PHYSMAP_BASE + addr) as *const u8, 0x40000) };
    if archive[len as usize..].iter().any(|b| *b != 0) {
        return Err("initrd padding");
    }
    let archive = &archive[..len as usize];
    let mut memory = EarlyMemory;
    self_check(&view, &mut memory)?;
    if memory.translate(PHYSMAP_BASE + 0xfe0000) != Some(0xfe0000)
        || reg(KERNEL_VIRT_BASE as usize) != reg((PHYSMAP_BASE + 0xfe0000) as usize)
    {
        return Err("direct map");
    }
    // SAFETY: fixed dedicated frame. Interrupts remain masked until checks.
    unsafe { init_traps() }
    serial("Ferrix RV64 JTAG stage 1: handoff verified\r\n");
    serial("KernelEntry BootInfo v10, initrd at 0xfa0000\r\n");
    process::verify(archive)?;
    serial("Kernel executing from verified SDRAM at 0xfe0000\r\n");
    memory::start(&view)?;
    serial("Ferrix RV64 stage 2: SDRAM, frames and heap ready\r\n");
    memory::demand_frames(true)?;
    // SAFETY: frames reserved, traps initialized, no live manager borrow.
    let elapsed = unsafe { checks() };

    if !(6750000..6752700).contains(&elapsed) {
        return Err("interrupt timing");
    }
    serial("M/U, 31 registers, 3 demand mappings, 2 software IRQs, one-shot passed\r\n");
    serial("250 timer IRQs in ");
    let mut left = elapsed;
    for place in [1000000, 100000, 10000, 1000, 100, 10, 1] {
        let mut digit = 48;
        while left >= place {
            digit += 1;
            left -= place
        }
        while reg(0x2000) != 0 {}
        write(0x2000, digit);
    }
    serial(" cycles at 27 MHz\r\nFerrix RV64 stage 3 passed\r\n");
    // SAFETY: all shared RAM belongs to the test until hart 1 parks.
    // On failure never return potentially live frames to the allocator.
    if unsafe { smp() } != 1 {
        return Err("SMP");
    }
    memory::demand_frames(false)?;
    serial("2 harts, 100 work IPIs, 20 window shootdowns, 100 grace periods\r\n");
    serial("Ticket lock: 25000 + 25000 = 50000, overlap and contention passed\r\n");
    tasks::run()?;
    user::run()?;
    process::run(archive)
}
mod process;
mod tasks;
mod user;
mod vfs;
#[unsafe(no_mangle)]
extern "C" fn _start(ptr: *const BootInfo) -> ! {
    // The FPGA manufactures both tables from typed constants in ROM.
    // Reject a wrong ABI before forming a reference containing an Arch enum.
    if ptr as u64 != PHYSMAP_BASE + 0x18000
        || reg(0x18000) != BOOTINFO_MAGIC
        || reg(0x18008) != (3u64 << 32) | BOOTINFO_VERSION as u64
    {
        halt()
    }
    // SAFETY: only the fixed, aligned, immutable ROM can reach this point.
    let info = unsafe { &*ptr };
    if info.regions != PHYSMAP_BASE + 0x18400 || info.regions_len != 7 || info.cmdline_len != 0 {
        halt()
    }
    // SAFETY: the seven descriptors lie inside the same read-only ROM page.
    let Ok(view) = (unsafe { info.validate() }) else {
        halt()
    };
    let result = boot(&view);
    loop {
        match result {
            Ok(()) => {
                write(0x2008, 31);
                serial("Ferrix RV64 stage 8: FERRIX-BOOT-OK stages 1-8\r\n");
            }
            Err(reason) => {
                write(0x2008, 14);
                serial("boot failed ");
                serial(reason);
                serial("\r\n");
            }
        }
        for _ in 0..3_000_000 {
            core::hint::spin_loop();
        }
    }
}
const _: KernelEntry = _start;
fn halt() -> ! {
    loop {
        core::hint::spin_loop()
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    serial("panic\r\n");
    loop {
        core::hint::spin_loop()
    }
}
