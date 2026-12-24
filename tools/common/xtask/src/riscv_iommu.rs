//! `cargo xtask test-riscv-iommu`: the RISC-V IOMMU QEMU's `virt` has built
//! in (`iommu-sys=on`, `riscv,iommu` in its tree), which is no PCI function.
//!
//! Three boots of one image. With QEMU's own tree the unit is in an NVMe
//! drive's way and the drive's driver starts. With the drive's entry in the PCI
//! host's map naming a phandle that is no unit's, and with a unit whose node
//! does not name an input by one cell, the drive's driver is not started, and
//! the unit's registers are kept from every driver all the same.

use std::path::Path;

use crate::args::Args;
use crate::paths::{self, Arch};
use crate::task::Task;
use crate::{Error, Result, driver_model, iommu_canary, qemu};

/// This module's `cargo xtask` command (`crate::task`).
pub(crate) const TASKS: &[Task] = &[Task {
    name: "test-riscv-iommu",
    help_at: 1238,
    help: &[
        "test-riscv-iommu  A drive behind the RISC-V IOMMU built into the machine, and behind two the tree describes wrongly",
        "              (riscv64, a personality=user kernel; QEMU 10 or later, which FERRIX_QEMU can name)",
    ],
    run: |_, args| test_riscv_iommu(args),
}];

/// What one boot's tree says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Row {
    /// What QEMU wrote.
    AsWritten,
    /// The drive's entry in the PCI host's map names no unit.
    NoSuchUnit,
    /// The unit's inputs are named by two cells.
    TwoCells,
}

/// The unit's node in QEMU's tree.
const NODE: &str = "iommu@3010000 {";
/// The drive's requester ID, 00:06.0: the last function of the machine.
const DRIVE: &str = "0x30";
/// A phandle no node has.
const NO_SUCH_PHANDLE: &str = "0xdead0001";
/// What the kernel says when no published aperture is over a unit's registers.
const KEPT: &str = "1 units reserved, none of";
/// What it says when a function's writes may go round every unit.
const LOOSE: &str = "may write an interrupt file no unit guards";

/// Verifies: L.iommu.117, L.iommu.118
fn test_riscv_iommu(args: &Args) -> Result<()> {
    if crate::flags::this_run()?.value("personality") != Some("user") {
        return Err(Error::new(
            "test-riscv-iommu: only a personality=user kernel's devmgr starts drivers; give \
             --kernel-profile max",
        ));
    }
    let arch = Arch::Riscv64;
    let mut args = args.clone();
    args.riscv_platform_iommu = true;
    let (image, kernel, machine) = iommu_canary::machine(arch, &args)?;
    let directory = paths::build_dir(arch).join("riscv-iommu");
    std::fs::create_dir_all(&directory)?;
    let dumped = directory.join("qemu.dtb");
    let _ = std::fs::remove_file(&dumped);
    let mut dump = machine.clone();
    dump.dump_device_tree = Some(dumped.clone());
    qemu::dump_device_tree(arch, &image, &kernel, &dump)?;
    for row in [Row::AsWritten, Row::NoSuchUnit, Row::TwoCells] {
        let tree = directory.join(format!("{row:?}.dtb"));
        driver_model::rewritten(&dumped, &tree, |text| edit(text, row))?;
        let mut booted = machine.clone();
        booted.device_tree = Some(tree);
        let lines = qemu::watch_lines(arch, &image, &kernel, &booted, "FERRIX-POWER-OFF")?;
        judge(row, &lines).map_err(|why| {
            Error::new(format!(
                "{arch}: test-riscv-iommu {row:?}: {why}.\n  Serial output is in {}",
                display(&paths::build_dir(arch).join("serial.log"))
            ))
        })?;
        println!("  {arch}: test-riscv-iommu {row:?} passed");
    }
    Ok(())
}

fn display(path: &Path) -> String {
    path.display().to_string()
}

/// `source`, QEMU's tree, as `row` has it.
fn edit(source: &str, row: Row) -> std::result::Result<String, String> {
    let at = source.find(NODE).ok_or("QEMU's tree has no such unit")?;
    let node = source
        .get(at..)
        .and_then(|rest| rest.split_once("};"))
        .map_or("", |(node, _)| node);
    match row {
        Row::AsWritten => Ok(source.to_owned()),
        Row::TwoCells => {
            let one = "#iommu-cells = <0x01>;";
            if !node.contains(one) {
                return Err("the unit's node has not one cell".to_owned());
            }
            Ok(source.replace(node, &node.replace(one, "#iommu-cells = <0x02>;")))
        }
        Row::NoSuchUnit => {
            let phandle = node
                .split_once("phandle = <")
                .and_then(|(_, rest)| rest.split_once('>'))
                .ok_or("the unit's node has no phandle")?
                .0;
            let start = source.find("iommu-map = <").ok_or("no host has a map")?;
            let map = source
                .get(start..)
                .and_then(|rest| rest.split_once('>'))
                .map_or("", |(map, _)| map);
            if !map.contains(phandle) {
                return Err("the host's map does not name the unit".to_owned());
            }
            let without = format!(
                "iommu-map = <0x00 {phandle} 0x00 {DRIVE} {DRIVE} {NO_SUCH_PHANDLE} {DRIVE} 0x01"
            );
            Ok(source.replace(map, &without))
        }
    }
}

/// Whether `lines` are what `row` must say.
fn judge(row: Row, lines: &[String]) -> std::result::Result<(), String> {
    let said = |what: &str| lines.iter().any(|line| line.contains(what));
    if !said(KEPT) {
        return Err("the unit's registers are not said to be kept from drivers".to_owned());
    }
    if row == Row::AsWritten {
        if !said("1 RISC-V IOMMUs translating, 0 left alone") {
            return Err("the unit did not come up".to_owned());
        }
        if said(LOOSE) {
            return Err("a function is said not to be behind the unit".to_owned());
        }
        return iommu_canary::judge(lines).map(|_| ());
    }
    let units = match row {
        Row::TwoCells => "SMMUv3s translating, 0 remapping only, 1 left alone",
        _ => "1 RISC-V IOMMUs translating, 0 left alone",
    };
    if !said(units) {
        return Err(format!("no line says `{units}`"));
    }
    if row == Row::NoSuchUnit && !said("0 bypassing, 1 unresolved") {
        return Err("the drive was not left unresolved, alone".to_owned());
    }
    if !said(LOOSE) {
        return Err("interrupts are still taken for isolated".to_owned());
    }
    if said(iommu_canary::CANARY) {
        return Err("a drive no unit translates was asked for its unit".to_owned());
    }
    if !said(iommu_canary::REFUSED) {
        return Err("nothing says the drive was refused a driver".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{NO_SUCH_PHANDLE, Row, edit};

    const TREE: &str = "/ { iommu@3010000 { phandle = <0x8000>; #iommu-cells = <0x01>; }; \
        pci@30000000 { iommu-map = <0x00 0x8000 0x00 0xffff>; }; };";

    #[test]
    fn each_row_changes_its_one_word_and_a_tree_without_the_unit_is_refused() {
        assert_eq!(edit(TREE, Row::AsWritten).as_deref(), Ok(TREE));
        let two = TREE.replace("cells = <0x01>", "cells = <0x02>");
        assert_eq!(edit(TREE, Row::TwoCells), Ok(two));
        let none = TREE.replace(
            "0x00 0x8000 0x00 0xffff",
            &format!("0x00 0x8000 0x00 0x30 0x30 {NO_SUCH_PHANDLE} 0x30 0x01"),
        );
        assert_eq!(edit(TREE, Row::NoSuchUnit), Ok(none));
        assert!(edit("/ { };", Row::AsWritten).is_err());
    }
}
