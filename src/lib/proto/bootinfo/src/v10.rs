//! Version 10 preserves the v9 byte layout and adds machine number 3.
//! Select this revision explicitly on both ends of a handoff.
/// Wire version for the extended machine field.
pub const BOOTINFO_VERSION: u32 = 10;

/// Machine identifiers accepted in a version 10 record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Arch {
    /// 64-bit x86.
    X86_64 = 0,
    /// 64-bit Arm.
    AArch64 = 1,
    /// 32-bit Arm.
    Armv7a = 2,
    /// 64-bit RISC-V.
    Riscv64 = 3,
}

impl super::sealed::Machine for Arch {
    const VERSION: u32 = BOOTINFO_VERSION;
}

/// Extended boot record.
pub type BootInfo = super::BootInfo<Arch>;
/// Validated extended boot record.
pub type BootView<'a> = super::BootView<'a, Arch>;
/// Kernel entry ABI after the loader has finished.
pub type KernelEntry = extern "C" fn(*const BootInfo) -> !;

const _: () = assert!(size_of::<BootInfo>() == 360 && align_of::<BootInfo>() == 8);
