//! `cargo xtask test-dma-refused`: a disk the DMA gate refuses gets no driver
//! from anybody (`docs/DMA-GATE.md`).
//!
//! The machine translates DMA and does not remap interrupts, and the boot
//! carries no opt-out, so devmgr refuses every bus master. The kernel starts
//! block drivers itself where devmgr started none, and must refuse them too:
//! until 2026-12-22 it handed them the devices unasked.

use crate::args::Args;
use crate::paths::Arch;
use crate::task::Task;
use crate::{Error, Result, cargo, fat, initramfs, native, qemu};

/// This module's `cargo xtask` command (`crate::task`).
pub(crate) const TASKS: &[Task] = &[Task {
    name: "test-dma-refused",
    help_at: 1234,
    help: &[
        "test-dma-refused  With VT-d's interrupt remapping off and no opt-out, neither devmgr nor the kernel's own",
        "              boot check starts a driver on the x86_64 machine's disks",
    ],
    run: |_, args| test_dma_refused(args),
}];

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
    use super::judge;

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
}
