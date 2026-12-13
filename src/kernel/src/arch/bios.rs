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

/// A validated host and a separately selected web experiment.
pub fn web_requested(view: &ferrix_bootinfo::BootView<'_>) -> bool {
    #[cfg(all(
        target_arch = "x86_64",
        ferrix_level = "none",
        ferrix_personality = "none",
        ferrix_fs = "none",
        ferrix_checks = "on"
    ))]
    if crate::boot_checks::run()
        && view.raw().uefi_system_table == 0
        && view.flag("ferrix.web")
        && view.flag("ferrix.unisolated")
        && !view.flag("ferrix.diagnostic")
        && !view.flag("ferrix.efifb")
    {
        return crate::discovery::acpi::Firmware::open(view)
            .is_ok_and(|fw| fw.acpi().confirmed_no_mcfg());
    }
    let _ = view;
    false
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
