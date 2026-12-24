//! `cargo xtask test-pci-acs`: what the kernel reads of the PCIe ports above a
//! device, on three machines: every root port with access control services, one
//! without, and a drive below a switch that has none.
//!
//! QEMU keeps the registers and routes as before whatever they say, so this
//! shows what the kernel turns on, reads back and answers, never that a request
//! was stopped. A `max` kernel gives the drive below the switch no driver; on
//! every other machine here, and under any other profile, the drive has one.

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
        "              below a port or a switch without them does not (--kernel-profile fast or max); max starts no",
        "              driver for the one below the switch",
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

/// What the kernel says of a drive a switch stands above, under `max`.
const TURNED: &str = ": NOT SHOWN: a switch above it may turn its requests";

/// Verifies: L.iommu.119, L.iommu.120, L.iommu.122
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
        let refused = matches!(row, Row::Switch) && crate::flags::asked_profile() == "max";
        judge(row, &lines)
            .and_then(|()| driven(refused, &lines))
            .map_err(|why| {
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

/// Whether the drive was given a driver, or, where it is to be `refused` one,
/// was not, for the switch above it, and `devmgr` said so of that drive.
fn driven(refused: bool, lines: &[String]) -> std::result::Result<(), String> {
    if !refused {
        return iommu_canary::judge(lines).map(|_| ());
    }
    let location = lines
        .iter()
        .find(|line| line.contains(TURNED))
        .and_then(|line| line.split_once(iommu_canary::CANARY))
        .and_then(|(_, rest)| rest.split_once(": "))
        .map(|(drive, _)| drive)
        .ok_or("no drive was held back for the switch above it")?;
    if iommu_canary::served(lines, &format!("pci {location}")) {
        return Err(format!("{location} was held back, and has a driver"));
    }
    // devmgr names a function without its segment.
    let short = location.split_once(':').map_or(location, |(_, rest)| rest);
    let drive = format!("{short}{}", iommu_canary::REFUSED);
    if !lines.iter().any(|line| line.contains(&drive)) {
        return Err(format!("devmgr did not say {drive:?}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Row, driven, judge};

    #[test]
    fn a_drive_below_a_switch_is_refused_by_name_or_served() {
        let boot =
            |said: &[&str]| -> Vec<String> { said.iter().map(|&line| line.to_owned()).collect() };
        let shown = "  9.0 |   iommu    canary pci 0000:06:00.0: shown: its unit refused it; 2 ms";
        let served = "  9.1 |   served   a next driver accepted; 7 pages held, pci 0000:06:00.0";
        let turned = "  9.0 |   iommu    canary pci 0000:06:00.0: NOT SHOWN: a switch above it may turn its requests to another device before its unit; 0 ms";
        let other = "  9.0 |   iommu    canary pci 0000:06:00.0: NOT SHOWN: it has no domain; 0 ms";
        let refused = "  9.2 |   devmgr   disk 06:00.0 not started: its DMA is not translated (device_isolation 0x2)";
        let elsewhere = "  9.2 |   devmgr   disk 05:00.0 not started: its DMA is not translated (device_isolation 0x2)";
        assert_eq!(driven(false, &boot(&[shown, served])), Ok(()));
        assert!(driven(false, &boot(&[turned, refused])).is_err());
        assert_eq!(driven(true, &boot(&[turned, refused])), Ok(()));
        assert!(driven(true, &boot(&[shown, served])).is_err());
        assert!(driven(true, &boot(&[turned])).is_err());
        assert!(driven(true, &boot(&[turned, refused, served])).is_err());
        assert!(driven(true, &boot(&[turned, elsewhere])).is_err());
        assert!(driven(true, &boot(&[other, refused])).is_err());
    }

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
