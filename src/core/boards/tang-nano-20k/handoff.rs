// Compiled to the FPGA's read-only BootInfo and region table.
use ferrix_bootinfo::v10::{Arch, BOOTINFO_VERSION, BootInfo};
use ferrix_bootinfo::{
    BOOTINFO_MAGIC, Framebuffer, KASLR_DECLINED, KERNEL_VIRT_BASE, Kaslr, LAYOUT, MemKind,
    MemRegion, PHYSMAP_BASE,
};
core::arch::global_asm!(include_str!("reset.S"), options(raw));
const fn region(base: u64, len: u64, kind: MemKind) -> MemRegion {
    MemRegion {
        base,
        len,
        kind,
        reserved: 0,
    }
}

// These two sections become read-only loader ROM, separate from SDRAM.
#[used]
#[unsafe(link_section = ".regions")]
static MAP: [MemRegion; 7] = [
    region(0x4000, 0x1000, MemKind::Loader),
    region(0x5000, 0x1000, MemKind::Reserved),
    region(0x6000, 0x2000, MemKind::BootStack),
    region(0x18000, 0x1000, MemKind::Reserved),
    region(0x800000, 0x7a0000, MemKind::Usable),
    region(0xfa0000, 0x40000, MemKind::Initrd),
    region(0xfe0000, 0x20000, MemKind::Kernel),
];

#[used]
#[unsafe(link_section = ".handoff")]
static INFO: BootInfo = BootInfo {
    magic: BOOTINFO_MAGIC,
    version: BOOTINFO_VERSION,
    arch: Arch::Riscv64,
    regions: PHYSMAP_BASE + 0x18400,
    regions_len: 7,
    physmap_base: PHYSMAP_BASE,
    physmap_phys: 0,
    physmap_len: 0x1000000,
    kernel_phys: 0xfe0000,
    kernel_virt: KERNEL_VIRT_BASE,
    kernel_len: 0x20000,
    root_table_phys: 0,
    ttbr0_phys: 0,
    loader_alias_phys: 0,
    loader_alias_len: 0,
    boot_stack_top: PHYSMAP_BASE + 0x8000,
    boot_stack_size: 0x2000,
    framebuffer: Framebuffer::NONE,
    initrd_phys: 0xfa0000,
    initrd_len: include!(concat!(env!("BOARD_BUILD"), "/initrd.len")),
    rsdp: 0,
    dtb: 0,
    dtb_len: 0,
    uefi_system_table: 0,
    cmdline: 0,
    cmdline_len: 0,
    firmware_time: 0,
    firmware_seed: [0; 32],
    firmware_flags: 0,
    firmware_seed_len: 0,
    kaslr: Kaslr::fixed(&LAYOUT, KASLR_DECLINED),
    pstore_phys: 0,
    pstore_len: 0,
    smbios: 0,
    smbios_len: 0,
};
