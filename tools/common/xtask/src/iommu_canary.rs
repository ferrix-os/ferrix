//! `cargo xtask test-iommu-canary`: an NVMe controller is made to reach for a
//! page outside its domain before a driver has it, its IOMMU is seen to refuse
//! that, and its driver then starts (`src/kernel/core/device/canary.rs`).
//!
//! For a kernel whose `devmgr` binds domains (`personality=user`): no other
//! asks. A drive that is not shown to be behind its unit fails the row, which
//! says what became of its driver; the controls make each such drive.

use std::path::PathBuf;

use crate::args::Args;
use crate::paths::{self, Arch};
use crate::task::Task;
use crate::{Error, Result, cargo, fat, initramfs, native, qemu};

/// This module's `cargo xtask` command (`crate::task`).
pub(crate) const TASKS: &[Task] = &[Task {
    name: "test-iommu-canary",
    help_at: 1237,
    help: &[
        "test-iommu-canary  An NVMe drive is refused a page outside its domain by its IOMMU before its driver starts",
        "              (a personality=user kernel: --kernel-profile fast or max)",
    ],
    run: |_, args| test_iommu_canary(args),
}];

/// What the kernel's one line of a controller it asked holds.
pub(crate) const CANARY: &str = "  iommu    canary pci ";
/// In it, that the unit was in the way.
const SHOWN: &str = ": shown: ";
/// What the kernel says when a disk's driver has its channel to the server, and
/// after it which device it is of.
const SERVED: &str = "a next driver accepted";
/// What devmgr says of a drive it starts no driver for, after its name.
pub(crate) const REFUSED: &str = " not started: its DMA is not translated";
/// The scratch drive: 24 MiB of zeros, 4096-byte blocks.
const SCRATCH_BYTES: usize = 6144 * 4096;

/// Verifies: L.iommu.113, L.iommu.114
fn test_iommu_canary(args: &Args) -> Result<()> {
    if crate::flags::this_run()?.value("personality") != Some("user") {
        return Err(Error::new(
            "test-iommu-canary: only a personality=user kernel asks; give --kernel-profile fast \
             or max",
        ));
    }
    for arch in args.arches()? {
        if arch == Arch::Armv7a {
            println!("  test-iommu-canary: no IOMMU is driven on armv7a; skipped");
            continue;
        }
        let (image, kernel, booted) = machine(arch, args)?;
        let lines = qemu::watch_lines(arch, &image, &kernel, &booted, "FERRIX-POWER-OFF")?;
        let said = judge(&lines).map_err(|why| {
            Error::new(format!(
                "{arch}: test-iommu-canary: {why}.\n  Serial output is in {}",
                paths::build_dir(arch).join("serial.log").display()
            ))
        })?;
        println!("  {arch}: test-iommu-canary: {said}, and its driver was started");
    }
    Ok(())
}

/// An image with the native drivers, its kernel, and a machine with one NVMe
/// drive for them.
pub(crate) fn machine(arch: Arch, args: &Args) -> Result<(PathBuf, cargo::Kernel, Args)> {
    let loader = cargo::build_loader(arch, args.release)?;
    let kernel = cargo::build_kernel(arch, args.release)?;
    let natives = native::build(arch, args.release)?;
    let archive = initramfs::build(None, &natives, None, &[])?;
    let image = fat::write_image_with(arch, &loader, &kernel, &archive, None)?;
    let scratch = paths::build_dir(arch).join("canary-scratch.img");
    std::fs::write(&scratch, vec![0; SCRATCH_BYTES])
        .map_err(|error| Error::new(format!("writing {}: {error}", scratch.display())))?;
    let mut booted = args.clone();
    booted.nvme_scratch = Some(scratch);
    // `max`'s kernel_memory=retyped stops a debug image in less.
    booted.memory = booted.memory.max(768);
    Ok((image, kernel, booted))
}

/// The kernel's line of the one drive, if its unit was in its way and its
/// driver was started after that.
pub(crate) fn judge(lines: &[String]) -> std::result::Result<&str, String> {
    let mut asked = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.contains(CANARY));
    let (Some((at, line)), None) = (asked.next(), asked.next()) else {
        return Err(format!(
            "not exactly one controller was asked, and {}",
            driver(lines)
        ));
    };
    let line = line.split_once("canary ").map_or("", |(_, said)| said);
    let after = lines.get(at..).unwrap_or_default();
    let drive = line.split_once(": ").map_or("", |(drive, _)| drive);
    let served = served(after, drive);
    match (line.contains(SHOWN), served) {
        (true, true) => Ok(line.trim()),
        (true, false) => Err(format!("{}, and its driver was not started", line.trim())),
        (false, _) => Err(format!("{}, and {}", line.trim(), driver(lines))),
    }
}

/// Whether the driver of `drive`, as the kernel names it, came to the server.
pub(crate) fn served(lines: &[String], drive: &str) -> bool {
    let end = format!(", {drive}");
    lines
        .iter()
        .any(|line| line.contains(SERVED) && line.trim_end().ends_with(&end))
}

/// Whether devmgr refused the drive that was not shown a driver. The machine's
/// other disks are served all the same, so a served disk says nothing of it.
fn driver(lines: &[String]) -> &'static str {
    if lines.iter().any(|line| line.contains(REFUSED)) {
        "it was refused a driver"
    } else {
        "nothing says it was refused a driver"
    }
}

#[cfg(test)]
mod tests {
    use super::judge;

    fn boot(said: &[&str]) -> Vec<String> {
        said.iter().map(|&line| line.to_owned()).collect()
    }

    const SHOWN: &str = "    7.34 |   iommu    canary pci 0000:04:00.0: shown: its unit refused it a page outside its domain; 2 ms";
    const ROUND: &str = "    7.34 |   iommu    canary pci 0000:04:00.0: GOES ROUND ITS UNIT: it answered from a page outside its domain; 2 ms";
    const SERVED: &str = "    7.44 |   served   a next driver accepted; 709 pages held for servers, pci 0000:04:00.0";
    const OTHER: &str = "    7.44 |   served   a next driver accepted; 580 pages held for servers, pci 0000:00:05.0";

    const REFUSED: &str = "    8.00 |   [35] devmgr   disk 04:00.0 not started: its DMA is not translated (device_isolation 0x2)";

    #[test]
    fn a_drive_shown_and_then_served_passes_and_nothing_else_does() {
        assert!(judge(&boot(&[SHOWN, SERVED])).is_ok());
        assert!(judge(&boot(&[SHOWN])).is_err());
        // Another disk's driver does not stand for the drive's.
        assert!(judge(&boot(&[SHOWN, OTHER])).is_err());
        assert!(judge(&boot(&[SHOWN, OTHER, SERVED])).is_ok());
        // Nor does an older line that names no device.
        assert!(
            judge(&boot(&[
                SHOWN,
                "  served   a next driver accepted; 9 pages held for servers"
            ]))
            .is_err()
        );
        assert!(judge(&boot(&[SERVED, SHOWN])).is_err());
        assert!(judge(&boot(&[SERVED])).is_err());
        assert!(judge(&boot(&[SHOWN, SHOWN, SERVED])).is_err());
        let lines = boot(&[SERVED, ROUND, REFUSED]);
        let round = judge(&lines);
        assert!(
            round.is_err_and(
                |why| why.ends_with("it was refused a driver") && !why.contains("nothing")
            )
        );
        let lines = boot(&[ROUND, SERVED]);
        let started = judge(&lines);
        assert!(started.is_err_and(|why| why.contains("nothing says it was refused")));
    }
}
