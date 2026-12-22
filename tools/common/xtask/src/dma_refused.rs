//! `cargo xtask test-dma-refused`: a disk the DMA gate refuses gets no driver
//! from anybody (`docs/DMA-GATE.md`).
//!
//! The machine translates DMA and does not remap interrupts, and the boot
//! carries no opt-out, so devmgr refuses every bus master. The kernel starts
//! block drivers itself where devmgr started none, and must refuse them too:
//! until 2026-12-22 it handed them the devices unasked.
//!
//! `cargo xtask test-iommu-bypass`: a virtio disk that does not send its DMA
//! through the IOMMU covering it is counted as bypassing and refused (F-156).
//! Until then the kernel took firmware's word, and a compromised driver of
//! such a disk reached all of memory with the disk called confined.

use crate::args::Args;
use crate::paths::Arch;
use crate::task::Task;
use crate::{Error, Result, cargo, fat, initramfs, native, qemu};

/// This module's `cargo xtask` command (`crate::task`).
pub(crate) const TASKS: &[Task] = &[
    Task {
        name: "test-dma-refused",
        help_at: 1234,
        help: &[
            "test-dma-refused  With VT-d's interrupt remapping off and no opt-out, neither devmgr nor the kernel's own",
            "              boot check starts a driver on the x86_64 machine's disks",
        ],
        run: |_, args| test_dma_refused(args),
    },
    Task {
        name: "test-iommu-bypass",
        help_at: 1235,
        help: &[
            "test-iommu-bypass  A virtio disk without iommu_platform=on is counted as bypassing the IOMMU and gets no driver;",
            "              under ferrix.unisolated (personality=kernel, x86_64) it is served, its interrupt too",
        ],
        run: |_, args| test_iommu_bypass(args),
    },
];

/// What the driver check says either way, and the boot ends at.
const DRIVER: &str = "  driver   ";

/// What it says when it leaves the disks alone.
const LEFT_ALONE: &str = "  driver   not checked: the DMA gate refuses a virtio-blk function";

/// Verifies: L.device.95
fn test_dma_refused(args: &Args) -> Result<()> {
    let arch = Arch::X86_64;
    if !args.arches()?.contains(&arch) {
        println!("  test-dma-refused: x86_64 only; skipped");
        return Ok(());
    }
    let loader = cargo::build_loader(arch, args.release)?;
    let kernel = cargo::build_kernel(arch, args.release)?;
    let natives = native::build(arch, args.release)?;
    let archive = initramfs::build(None, &natives, None, &[])?;
    let image = fat::write_image_with(arch, &loader, &kernel, &archive, None)?;
    let mut qemu_args = args.clone();
    qemu_args.unisolated_interrupts = true;
    let lines = qemu::watch_lines(arch, &image, &kernel, &qemu_args, DRIVER)?;
    judge(&lines).map_err(|why| {
        Error::new(format!(
            "{arch}: test-dma-refused: {why}.\n  Serial output is in {}",
            crate::paths::build_dir(arch).join("serial.log").display()
        ))
    })?;
    println!("  {arch}: test-dma-refused: devmgr and the kernel each started no driver");
    Ok(())
}

/// Verifies: L.iommu.112
fn test_iommu_bypass(args: &Args) -> Result<()> {
    let user_kernel = crate::flags::this_run()?.value("personality") == Some("user");
    // There devmgr's last line has nothing of its own to wait for, and the image powers off.
    let until = if user_kernel {
        "FERRIX-POWER-OFF"
    } else {
        DEVMGR_REPORT
    };
    for arch in args.arches()? {
        if arch == Arch::Armv7a {
            println!("  test-iommu-bypass: no IOMMU is driven on armv7a; skipped");
            continue;
        }
        let loader = cargo::build_loader(arch, args.release)?;
        let kernel = cargo::build_kernel(arch, args.release)?;
        let natives = native::build(arch, args.release)?;
        let archive = initramfs::build(None, &natives, None, &[])?;
        let mut qemu_args = args.clone();
        qemu_args.disk_round_iommu = true;
        if user_kernel {
            // `max`'s kernel_memory=retyped stops a debug image in less.
            qemu_args.memory = qemu_args.memory.max(768);
        }
        let judged = |result: std::result::Result<(), String>| {
            result.map_err(|why| {
                Error::new(format!(
                    "{arch}: test-iommu-bypass: {why}.\n  Serial output is in {}",
                    crate::paths::build_dir(arch).join("serial.log").display()
                ))
            })
        };
        let image = fat::write_image_with(arch, &loader, &kernel, &archive, None)?;
        let lines = qemu::watch_lines(arch, &image, &kernel, &qemu_args, until)?;
        judged(judge_bypass(arch, &lines))?;
        println!("  {arch}: test-iommu-bypass: the disk is counted and refused");
        if user_kernel || arch != Arch::X86_64 {
            continue;
        }
        let options = Some("ferrix.unisolated\n");
        let image = fat::write_image_with(arch, &loader, &kernel, &archive, options)?;
        let lines = qemu::watch_lines(arch, &image, &kernel, &qemu_args, DRIVER)?;
        judged(judge_opted_out(&lines))?;
        println!("  {arch}: test-iommu-bypass: under ferrix.unisolated it is served");
    }
    Ok(())
}

/// The one line devmgr ends its start with, where the kernel prints it.
const DEVMGR_REPORT: &str = " drivers, ";

/// What the kernel says of a function that ignores its unit.
const GOES_ROUND: &str = " goes round the unit at ";

/// The location in the one line that names a function going round its unit.
fn goes_round(lines: &[String]) -> std::result::Result<&str, String> {
    let mut said = lines
        .iter()
        .filter_map(|line| line.split_once(GOES_ROUND)?.0.split_once("pci ")?.1.into());
    match (said.next(), said.next()) {
        (Some(function), None) => Ok(function),
        _ => Err("not exactly one function was said to go round its unit".to_owned()),
    }
}

/// The disk, and nothing else, is counted as bypassing, and devmgr refuses it
/// for that. Where interrupts have to be isolated too, one function round
/// the unit leaves nobody's so, and nothing is started.
fn judge_bypass(arch: Arch, lines: &[String]) -> std::result::Result<(), String> {
    let said = |what: &str| lines.iter().any(|line| line.contains(what));
    let function = goes_round(lines)?;
    if !said(", 1 bypassing, 0 unresolved") {
        return Err("the count is not 1 bypassing, 0 unresolved".to_owned());
    }
    // devmgr names a function without its segment.
    let short = function.split_once(':').map_or(function, |(_, rest)| rest);
    if !lines.iter().any(|line| {
        line.contains(&format!("{short} not started: "))
            && line.contains("its DMA is not translated")
    }) {
        return Err(format!("devmgr did not refuse {short} for its DMA"));
    }
    if arch != Arch::AArch64 && !said(" 0 started, ") {
        return Err("a driver was started though no interrupt is isolated".to_owned());
    }
    Ok(())
}

/// The opt-out starts the disk's driver, which reads through its interrupt.
fn judge_opted_out(lines: &[String]) -> std::result::Result<(), String> {
    let _ = goes_round(lines)?;
    if lines.iter().any(|line| {
        line.contains(DRIVER)
            && line.contains("blk serves vda")
            && line.contains(" sectors read back through the registry as xtask wrote them")
    }) {
        Ok(())
    } else {
        Err("under ferrix.unisolated no driver served the disk".to_owned())
    }
}

/// devmgr refused a device and started nothing, and the kernel left the disks
/// alone.
fn judge(lines: &[String]) -> std::result::Result<(), String> {
    let said = |what: &str| lines.iter().any(|line| line.contains(what));
    if !said("not started: ") || !said(" drivers, 0 started, ") {
        return Err("devmgr did not refuse every device, so nothing was tested".to_owned());
    }
    if !said(LEFT_ALONE) {
        let line = lines
            .iter()
            .find(|line| line.contains(DRIVER))
            .map_or("", |line| line.trim());
        return Err(format!(
            "the kernel started a driver on a disk devmgr refused: `{line}`"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{judge, judge_bypass, judge_opted_out};
    use crate::paths::Arch;

    fn boot(started: u32, driver: &str) -> Vec<String> {
        vec![
            "devmgr   disk 00:01.0 not started: its interrupts are not isolated".to_owned(),
            format!("  devmgr   6 devices, 20 drivers, {started} started, 2 failed"),
            driver.to_owned(),
        ]
    }

    #[test]
    fn a_driver_the_kernel_started_fails() {
        let left = "  driver   not checked: the DMA gate refuses a virtio-blk function";
        assert_eq!(judge(&boot(0, left)), Ok(()));
        assert!(judge(&boot(1, left)).is_err());
        let serves = "  driver   blk serves vda (131072 sectors) through the block ring";
        assert!(judge(&boot(0, serves)).is_err());
    }

    #[test]
    fn the_disk_that_goes_round_its_unit_is_counted_and_refused() {
        let boot = |count: u32, reason: &str, started: u32| {
            vec![
                "  iommu    pci 0000:00:02.0 goes round the unit at 0xfed90000 that has it as stream 0x10: a virtio device".to_owned(),
                format!("  iommu    1 VT-d units, 0 SMMUv3s; 6 PCI functions behind one, 0 of them untranslated, {count} bypassing, 0 unresolved"),
                format!("  devmgr   disk 00:02.0 not started: {reason} (device_isolation 0x0)"),
                format!("  devmgr   6 devices, 20 drivers, {started} started, 2 failed"),
            ]
        };
        let dma = "its DMA is not translated";
        assert_eq!(judge_bypass(Arch::X86_64, &boot(1, dma, 0)), Ok(()));
        assert_eq!(judge_bypass(Arch::AArch64, &boot(1, dma, 3)), Ok(()));
        assert!(judge_bypass(Arch::X86_64, &boot(1, dma, 3)).is_err());
        assert!(judge_bypass(Arch::X86_64, &boot(0, dma, 0)).is_err());
        assert!(judge_bypass(Arch::X86_64, &boot(2, dma, 0)).is_err());
        assert!(
            judge_bypass(Arch::X86_64, &boot(1, "its interrupts are not isolated", 0)).is_err()
        );
        assert!(judge_bypass(Arch::X86_64, &boot(1, dma, 0)[1..]).is_err());

        let mut served = boot(1, dma, 0);
        assert!(judge_opted_out(&served).is_err());
        served.push(
            "  driver   blk serves vda (131072 sectors) through the block ring; nothing read back"
                .to_owned(),
        );
        assert!(judge_opted_out(&served).is_err());
        served.push("  driver   blk serves vda (131072 sectors) through the block ring; 16 sectors read back through the registry as xtask wrote them".to_owned());
        assert_eq!(judge_opted_out(&served), Ok(()));
    }
}
