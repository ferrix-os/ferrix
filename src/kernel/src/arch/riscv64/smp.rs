//! Harts on RISC-V: the list from the device tree's `/cpus`, each `reg` a hart
//! id, and starting one through the SBI's hart state management.
//!
//! Supervisor mode cannot read its own hart id (`mhartid` is machine mode's).
//! The boot hart's is the first the tree lists that is enabled, which is the
//! hart QEMU's `virt` boots on with OpenSBI's default; a secondary is told its
//! own by the SBI in `a0` when it starts. Secondaries are not started yet:
//! their entry needs a physical-address trampoline that turns translation on,
//! which is the next piece of this port (`docs/riscv64.md`).

use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use ferrix_bootinfo::BootView;

use super::sbi;
use crate::smp::Described;

/// The boot hart's id, once [`describe_cpus`] has read it.
static BOOT_HART: AtomicU64 = AtomicU64::new(0);
/// Whether any other hart has been started.
static OTHERS: AtomicBool = AtomicBool::new(false);

/// This hart's id.
pub(crate) fn hardware_id() -> u64 {
    BOOT_HART.load(Ordering::Relaxed)
}

/// Whether harts other than the boot hart run.
pub(crate) fn others_started() -> bool {
    OTHERS.load(Ordering::Relaxed)
}

/// Interrupt every hart but this one.
pub(crate) fn send_to_others() -> Result<(), &'static str> {
    if !others_started() {
        return Ok(());
    }
    // Every hart, then this one's own interrupt cleared: the SBI has no
    // "all but me".
    sbi::send_ipi(0, u64::MAX)?;
    super::cpu::clear_software_pending();
    Ok(())
}

/// The harts the device tree lists, the boot hart first.
pub(crate) fn describe_cpus(view: &BootView<'_>) -> Result<Described, &'static str> {
    let tree = crate::discovery::fdt::open(view)?;
    let cpus = tree
        .find_node("/cpus")
        .ok_or("the device tree has no /cpus node")?;
    let mut ids = Vec::new();
    for node in tree.nodes() {
        let is_cpu = node
            .property("device_type")
            .and_then(|property| property.as_str())
            == Some("cpu");
        let off = node
            .property("status")
            .and_then(|status| status.as_str())
            .is_some_and(|status| status != "okay" && status != "ok");
        if !is_cpu || off {
            continue;
        }
        if let Some(region) = node.reg().next() {
            ids.push(region.address);
        }
    }
    let _ = cpus;
    let boot = *ids.first().ok_or("the device tree lists no enabled hart")?;
    BOOT_HART.store(boot, Ordering::Relaxed);
    Ok(Described {
        id_name: "hart",
        boot,
        ids,
        parked: Vec::new(),
    })
}

/// Starts secondary harts: not yet.
#[derive(Debug)]
pub(crate) struct CpuStarter;

impl CpuStarter {
    /// The starter, if the SBI can start harts.
    pub(crate) fn new(_view: &BootView<'_>) -> Result<CpuStarter, &'static str> {
        if sbi::can_start_harts() {
            Ok(CpuStarter)
        } else {
            Err("the SBI has no hart state management extension")
        }
    }

    /// Start hart `hardware_id`: not yet written.
    pub(crate) fn start(
        &mut self,
        hardware_id: u64,
        stack_top: u64,
        argument: u64,
    ) -> Result<(), &'static str> {
        let _ = (hardware_id, stack_top, argument);
        Err("starting a secondary hart is not written for RISC-V yet")
    }

    /// Nothing to put away: no hart was started.
    #[expect(
        clippy::unnecessary_wraps,
        reason = "the other architectures' take down an identity map, which can fail"
    )]
    pub(crate) const fn finish(self) -> Result<(), &'static str> {
        Ok(())
    }
}
