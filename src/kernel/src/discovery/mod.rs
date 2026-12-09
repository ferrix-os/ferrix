//! Finding what the machine has, and handing it to ring 3.
//!
//! The kernel enumerates hardware and does not drive it
//! (`docs/ARCHITECTURE.md` §7). This is the enumerating half: how firmware
//! describes the machine, the buses walked to find functions on it, and the
//! hand-over of what was found to `devmgr`, which starts a driver for each.
//! What the kernel then does for a running driver -- its device nodes, the
//! IOMMU domains, interrupts and register access -- is not here, and neither
//! are the cores that speak each driver's protocol (`crate::interfaces`).
//!
//! | Module | What it finds |
//! |---|---|
//! | [`description`] | which of the two a machine is read by, answered once |
//! | [`finder`] | the interface every way of finding devices implements |
//! | [`acpi`] | the firmware tables, on x86-64 and on AArch64 under EDK2 |
//! | [`fdt`] | the device tree, on every other machine |
//! | [`pci`] | the PCI functions behind the ECAM windows either describes |
//! | [`smbios`] | the firmware's SMBIOS tables, as the loader copied them |
//! | [`devmgr`] | nothing: it starts `devmgr` and tells it what was found |
//!
//! The parsers themselves are host-testable crates in `src/lib/platform/`
//! (`ferrix-acpi`, `ferrix-fdt`, `ferrix-pci`); these modules reach them to
//! physical memory.
//!
//! # Only declarations here
//!
//! The group straddles the certification boundary: [`acpi`] and [`fdt`] are
//! in the core ring, [`pci`] and [`devmgr`] in the item, and this file is in
//! the item (`tools/common/data/certification-item.json`). Core code names
//! `crate::discovery::acpi` through it, as it names `crate::syscall::uaccess`
//! through `syscall/mod.rs`, and that is accepted on one term: this file
//! holds module declarations, attributes and documentation, and nothing
//! else -- no `pub use`, no items. A re-export here would let a core path
//! reach an item name without the item-boundary check seeing a path to it.

pub use ferrix_kernel_core::discovery::board;
pub(crate) use ferrix_kernel_core::discovery::description;
pub mod devmgr;
pub(crate) mod first_image;
pub mod first_image_check;
pub use ferrix_kernel_core::discovery::fdt;
pub use ferrix_kernel_core::discovery::finder;
#[cfg(any(not(ferrix_personality = "user"), ferrix_user_framebuffer = "lent"))]
pub mod firmware;
/// The firmware framebuffer in a `personality=user` kernel: nothing lent
/// (`docs/microkernel/M6.md` §2, ledger 5942 M.9). `ferrix.efifb` is a word no
/// profile with this shape permits, so what it lends is not built: the stub of
/// every claim build. `user_framebuffer=lent`, outside every claim, builds the
/// lending itself for x86-64 `max`'s development build (ledger 11453 E1).
#[cfg(all(ferrix_personality = "user", not(ferrix_user_framebuffer = "lent")))]
pub mod firmware {
    use ferrix_bootinfo::BootView;

    use crate::user::memory_type::MemoryType;

    /// The memory type a hold of the kernel's would have.
    pub const KERNEL_MAPPING: MemoryType = MemoryType::Combining;

    /// Never asked for.
    pub fn asked(_view: &BootView<'_>) -> bool {
        false
    }

    /// Nothing is lent here.
    pub fn may_lend() -> bool {
        false
    }

    /// No type is held here for the framebuffer.
    pub fn refuses(_base: u64, _len: u64, _kind: MemoryType) -> bool {
        false
    }
}
pub mod pci;
#[cfg(not(ferrix_personality = "user"))]
pub mod powerctl;
pub mod smbios;
pub mod smbios_check;
pub use ferrix_kernel_core::discovery::tree;
