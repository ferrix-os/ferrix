//! Optional persistent console for a Linux-free BIOS diagnostic.

/// Counts of PCI functions, VirtIO disks and VirtIO NICs, or why the
/// read-only inventory was skipped or interrupted.
#[derive(Debug)]
pub struct BiosInventory(Result<(u32, u32, u32), &'static str>);

impl BiosInventory {
    /// Keep a completed diagnostic visible without spinning the boot task.
    pub fn wait(self) -> ! {
        let mut wakes = 0u64;
        loop {
            crate::println!("FERRIX-DIAGNOSTIC-READY   Linux ABI off, no services or login");
            match self.0 {
                Ok((count, disks, nics)) => crate::println!(
                    "  i440FX PCI: {count} functions, {disks} VirtIO disks, {nics} VirtIO NICs (read-only)"
                ),
                Err(reason) => crate::println!("  {reason}"),
            }
            crate::println!("  Waiting for external reset or power-off. Timer wakes: {wakes}");
            crate::sched::sleep_for(30_000_000_000);
            wakes = wakes.saturating_add(1);
        }
    }
}

/// Return the end-of-boot status only for an explicitly selected
/// BIOS diagnostic. Called while the firmware tables are still mapped.
pub fn bios_diagnostic(view: &ferrix_bootinfo::BootView<'_>) -> Option<BiosInventory> {
    #[cfg(all(
        target_arch = "x86_64",
        ferrix_level = "none",
        ferrix_personality = "none",
        ferrix_fs = "none",
        ferrix_checks = "on"
    ))]
    if crate::boot_checks::run()
        && view.raw().uefi_system_table == 0
        && view.flag("ferrix.diagnostic")
    {
        return Some(BiosInventory(super::x86_64::diagnostic::inventory(view)));
    }
    let _ = view;
    None
}

/// Present only on the opt-in i440FX web boot. The operations are private
/// to the kernel. No PCI configuration handle goes to either program.
#[derive(Debug)]
pub(crate) struct Nic {
    pub(crate) change: fn(bool),
    pub(crate) enable_msix: fn() -> bool,
    pub(crate) verify: fn(bool) -> Option<crate::device::Breach>,
}

/// Whether the appliance's network device is a PCI function, and not a
/// device tree's.
pub const NIC_ON_PCI: bool = cfg!(target_arch = "x86_64");

/// What brings that device's wake: its message, or a board's line.
pub const NIC_WAKE: &str = if NIC_ON_PCI { "MSI-X" } else { "interrupt" };

/// Whether the driver asks for the shortest slice: on a board of one slow
/// processor, which it shares with the web server.
pub const HASTEN_DRIVER: bool = cfg!(target_arch = "riscv64");

/// How often the supervisor looks at its services unasked. Each look is two
/// switches and the samples: nothing on a server, but ten a second are a
/// hundredth of a 50 MHz processor, so a device tree's board gets two.
pub const CHECK_NS: u64 = if HASTEN_DRIVER {
    500_000_000
} else {
    100_000_000
};

/// Which appliance this boot was admitted as.
#[cfg(all(
    target_arch = "x86_64",
    ferrix_level = "none",
    ferrix_personality = "none",
    ferrix_fs = "none",
    ferrix_checks = "on"
))]
mod admission {
    use ferrix_bootinfo::BootView;

    /// Judged once, by the first to ask, which PCI discovery is, so that discovery and the
    /// supervisor never act on two answers.
    static ADMITTED: ferrix_sync::Once<Option<Appliance>> = ferrix_sync::Once::new();

    /// An admitted appliance.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) enum Appliance {
        /// `ferrix.web` from the BIOS loader.
        Bios,
        /// `ferrix.web ferrix.oracle` from UEFI (`docs/ORACLE.md`).
        Oracle,
    }

    pub(super) fn judged() -> Option<Appliance> {
        ADMITTED.get().copied().flatten()
    }

    pub(super) fn judge(view: &BootView<'_>) -> Option<Appliance> {
        *ADMITTED.call_once(|| admit(view))
    }

    fn admit(view: &BootView<'_>) -> Option<Appliance> {
        if !crate::boot_checks::run()
            || !view.flag("ferrix.web")
            || !view.flag("ferrix.unisolated")
            || view.flag("ferrix.diagnostic")
            || view.flag("ferrix.efifb")
        {
            return None;
        }
        let firmware = crate::discovery::acpi::Firmware::open(view).ok()?;
        let acpi = firmware.acpi();
        // Each loader has its own option, so neither starts the other's appliance.
        match (view.raw().uefi_system_table, view.flag("ferrix.oracle")) {
            (0, false) => acpi.confirmed_no_mcfg().then_some(Appliance::Bios),
            (0, true) | (_, false) => None,
            // Nobody is at that machine: a panic has to reset it too.
            (_, true) => (acpi.confirmed_no_mcfg_or_iommu()
                && view.option("ferrix.panic") == Some("reset"))
            .then_some(Appliance::Oracle),
        }
    }
}

/// Whether the boot was admitted as the UEFI appliance: false until it has been judged.
#[cfg(ferrix_personality = "none")]
pub fn oracle() -> bool {
    #[cfg(all(
        target_arch = "x86_64",
        ferrix_level = "none",
        ferrix_personality = "none",
        ferrix_fs = "none",
        ferrix_checks = "on"
    ))]
    return admission::judged() == Some(admission::Appliance::Oracle);
    #[cfg(not(all(
        target_arch = "x86_64",
        ferrix_level = "none",
        ferrix_personality = "none",
        ferrix_fs = "none",
        ferrix_checks = "on"
    )))]
    false
}

/// A validated host and a separately selected web experiment.
pub fn web_requested(view: &ferrix_bootinfo::BootView<'_>) -> bool {
    #[cfg(all(
        target_arch = "riscv64",
        ferrix_level = "none",
        ferrix_personality = "none",
        ferrix_fs = "none"
    ))]
    if tree_nic::requested(view) {
        return true;
    }
    #[cfg(all(
        target_arch = "x86_64",
        ferrix_level = "none",
        ferrix_personality = "none",
        ferrix_fs = "none",
        ferrix_checks = "on"
    ))]
    return admission::judge(view).is_some();
    #[cfg(not(all(
        target_arch = "x86_64",
        ferrix_level = "none",
        ferrix_personality = "none",
        ferrix_fs = "none",
        ferrix_checks = "on"
    )))]
    {
        let _ = view;
        false
    }
}

/// The appliance on a RISC-V board whose device tree has a `LiteEth` MAC, which never reaches
/// memory itself: the CPU copies every frame.
#[cfg(all(
    target_arch = "riscv64",
    ferrix_level = "none",
    ferrix_personality = "none",
    ferrix_fs = "none"
))]
pub mod tree_nic {
    use crate::device::{DeviceNode, Location, Reserved};
    use crate::discovery::description::{self, Description};
    use alloc::collections::BTreeSet;
    use ferrix_bootinfo::BootView;
    use ferrix_fdt::Fdt;

    /// The binding, and the only registers and buffers it is taken at: what the driver maps.
    const COMPATIBLE: &str = "litex,liteeth";
    const WINDOWS: [(u64, u64); 2] = [(0xf000_2000, 0x1000), (0x8000_0000, 0x2000)];

    /// Whether the command line asks for the web and the tree has the MAC.
    pub(crate) fn requested(view: &BootView<'_>) -> bool {
        view.flag("ferrix.web") && view.flag("ferrix.unisolated") && described(view)
    }

    fn described(view: &BootView<'_>) -> bool {
        let Description::Tree(tree) = description::of(view) else {
            return false;
        };
        mac(&tree).is_some()
    }

    fn mac<'a>(tree: &Fdt<'a>) -> Option<ferrix_fdt::Node<'a>> {
        tree.enabled_at(COMPATIBLE, &WINDOWS)
    }

    /// Its node, with those two windows and its line if nothing else holds that. `None` where the
    /// kernel uses either window.
    pub(crate) fn node(
        tree: &Fdt<'_>,
        reserved: &Reserved,
        held: &mut BTreeSet<u32>,
    ) -> Option<DeviceNode> {
        let found = mac(tree)?;
        let mut node = DeviceNode::generic(WINDOWS[0].0);
        if !WINDOWS
            .iter()
            .all(|&(phys, len)| node.mint_generic(phys, len, reserved))
        {
            return None;
        }
        if let Some((_, cells)) = tree.line_controller()
            && let Some(line) = found.line_interrupts(cells).next()
            && crate::device::claim_line(line.id, crate::device::FIRST_SHARED_INTERRUPT, held)
        {
            node.add_line(&line);
        }
        Some(node)
    }

    /// Whether `node` is the one [`node`] made.
    pub fn is(node: &DeviceNode) -> bool {
        matches!(node.location(), Location::Tree(at) if at == WINDOWS[0].0)
    }
}

/// Prepare one NIC for the admitted guest. Only PCI discovery calls this.
pub fn web_nic(reserved: &crate::device::Reserved) -> Option<crate::device::DeviceNode> {
    #[cfg(all(
        target_arch = "x86_64",
        ferrix_level = "none",
        ferrix_personality = "none",
        ferrix_fs = "none",
        ferrix_checks = "on"
    ))]
    {
        super::x86_64::diagnostic::web::discover(reserved)
    }
    #[cfg(not(all(
        target_arch = "x86_64",
        ferrix_level = "none",
        ferrix_personality = "none",
        ferrix_fs = "none",
        ferrix_checks = "on"
    )))]
    {
        let _ = reserved;
        None
    }
}

/// Prepare the UEFI appliance's one disk function, after its NIC. Only PCI discovery calls
/// this. `None` for any other boot, and for a function that is not the one admitted, which
/// is left with its decoding and bus mastering off.
pub fn web_disk(reserved: &crate::device::Reserved) -> Option<crate::device::DeviceNode> {
    #[cfg(all(
        target_arch = "x86_64",
        ferrix_level = "none",
        ferrix_personality = "none",
        ferrix_fs = "none",
        ferrix_checks = "on"
    ))]
    if oracle() {
        return super::x86_64::diagnostic::web::disk(reserved);
    }
    let _ = reserved;
    None
}
