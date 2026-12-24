//! `cargo xtask test-pci-acs`: what the kernel reads of the PCIe ports above a
//! device, on three machines: every root port with access control services, one
//! without, and a drive below a switch that has none.
//!
//! QEMU keeps the registers and routes as before whatever they say, so this
//! shows what the kernel turns on, reads back and answers, never that a request
//! was stopped.

use crate::args::Args;
use crate::paths::{self, Arch};
use crate::task::Task;
use crate::{Error, Result, iommu_canary, qemu};

/// This module's `cargo xtask` command (`crate::task`).
pub(crate) const TASKS: &[Task] = &[Task {
    name: "test-pci-acs",
    help_at: 1239,
    help: &[
        "test-pci-acs  x86-64: a drive below a root port with PCIe access control services reads confined, and one",
        "              below a port or a switch without them does not (--kernel-profile fast or max)",
    ],
    run: |_, args| test_pci_acs(args),
}];

/// The machines.
#[derive(Clone, Copy, Debug)]
enum Row {
    /// Every device below a root port of its own that has the services.
    Ports,
    /// The drive's root port has none.
    PortWithout,
    /// The drive is below a switch whose downstream port has none.
    Switch,
}

/// What a line of the kernel's about a function that is not held says.
const OPEN: &str = " is not confined:";

/// Verifies: L.iommu.119, L.iommu.120
fn test_pci_acs(args: &Args) -> Result<()> {
    let arch = Arch::X86_64;
    let (image, kernel, machine) = iommu_canary::machine(arch, args)?;
    for row in [Row::Ports, Row::PortWithout, Row::Switch] {
        let mut booted = machine.clone();
        match row {
            Row::Ports => {}
            Row::PortWithout => booted.port_without_acs = Some(qemu::NVME_PORT),
            Row::Switch => booted.nvme_scratch_below_switch = true,
        }
        let lines = qemu::watch_lines(arch, &image, &kernel, &booted, "FERRIX-POWER-OFF")?;
        judge(row, &lines).map_err(|why| {
            Error::new(format!(
                "{arch}: test-pci-acs {row:?}: {why}.\n  Serial output is in {}",
                paths::build_dir(arch).join("serial.log").display()
            ))
        })?;
        println!("  {arch}: test-pci-acs {row:?} passed");
    }
    Ok(())
}

/// Whether `lines` are what `row` must say: the drive the canary names is the
/// one function not confined, or none is.
fn judge(row: Row, lines: &[String]) -> std::result::Result<(), String> {
    let drive = lines
        .iter()
        .find_map(|line| line.split_once(iommu_canary::CANARY))
        .and_then(|(_, rest)| rest.split_once(": "))
        .map(|(drive, _)| drive)
        .ok_or("no drive was asked for its unit")?;
    let open: Vec<&str> = lines
        .iter()
        .filter_map(|line| line.split_once(OPEN))
        .filter_map(|(before, _)| before.split_whitespace().last())
        .collect();
    let wanted: &[&str] = match row {
        Row::Ports => &[],
        Row::PortWithout | Row::Switch => &[drive],
    };
    if open != wanted {
        return Err(format!("not confined: {open:?}, where it is {wanted:?}"));
    }
    let count = format!(
        " functions confined by the ports above them, {} not,",
        open.len()
    );
    if !lines
        .iter()
        .any(|line| line.contains(&count) && !line.contains(" 0 functions confined"))
    {
        return Err(format!("no line counts{count}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Row, judge};

    #[test]
    fn the_drive_alone_is_open_or_nothing_is() {
        let boot = |open: &[&str]| -> Vec<String> {
            let mut lines = vec![format!(
                "  8.5 |   pci      4 functions confined by the ports above them, {} not, 13 in",
                open.len()
            )];
            lines.extend(
                open.iter()
                    .map(|at| format!("  8.5 |   pci      {at} is not confined: a port")),
            );
            lines.push("  9.0 |   iommu    canary pci 0000:04:00.0: shown: its unit".to_owned());
            lines
        };
        let drive = "0000:04:00.0";
        assert_eq!(judge(Row::Ports, &boot(&[])), Ok(()));
        assert!(judge(Row::Ports, &boot(&[drive])).is_err());
        for row in [Row::PortWithout, Row::Switch] {
            assert_eq!(judge(row, &boot(&[drive])), Ok(()));
            assert!(judge(row, &boot(&[])).is_err());
            assert!(judge(row, &boot(&["0000:03:00.0"])).is_err());
            assert!(judge(row, &boot(&[drive, "0000:03:00.0"])).is_err());
        }
        assert!(judge(Row::Ports, &[]).is_err());
    }
}
