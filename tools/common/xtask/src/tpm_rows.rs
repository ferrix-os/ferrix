//! The TPM rows (`docs/microkernel/TPM-SEALED-KEYS.md` §9): x86-64 boots under a
//! `personality=user` profile with QEMU's `tpm-crb` backed by an `swtpm` of the row's own,
//! its state made fresh for the row, so that a seal of one row is never another's.
//!
//! `test-tpm-node` (ledger 11680 R1) is the first: the kernel's finder makes the TPM's node
//! from the ACPI `TPM2` table, `devmgr` is not given it, the partition manager starts the
//! description's TPM row with it, and the TPM service maps it and reads `TPMA_PERMANENT`.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::args::Args;
use crate::paths::{self, Arch};
use crate::task::Task;
use crate::{Error, Result, cargo, fat, first_processes, initramfs, native, qemu};

/// The tasks.
pub(crate) const TASKS: &[Task] = &[
    Task {
        name: "test-tpm-node",
        help_at: 1227,
        help: &[
            "test-tpm-node  x86-64 under --kernel-profile max with tpm-crb and swtpm: the TPM2 table's node, kept from devmgr,",
            "              handed by the manager to the TPM row, whose service maps it (docs/microkernel/TPM-SEALED-KEYS.md §9)",
        ],
        run: |_, args| test_tpm_node(args),
    },
    Task {
        name: "test-tpm-holder",
        help_at: 1228,
        help: &[
            "test-tpm-holder  x86-64 under --kernel-profile max with tpm-crb and swtpm: an app's [[service.tpm]] unit seals and",
            "              unseals its slot, its child in another job is refused, another app's unit holds no tpm end (§9)",
        ],
        run: |_, args| test_tpm_holder(args),
    },
];

/// The one-holder row's two apps (`tools/common/data/tpm-fixture`): `holder`, whose unit
/// holds slot 0, and `other`, whose unit holds none.
const FIXTURE: &str = "tools/common/data/tpm-fixture";

/// The TPM row, and the file server's before it under `fs=server`.
const TPM_ROW: &str = "[[partition]]\nname = \"tpmd\"\nimage = \"sbin/tpmd\"\nrole = \"tpm\"\nrestarts = 0\n\
[[partition.devices]]\nkind = \"tpm\"\n";

/// The control area QEMU's `tpm-crb` names in its `TPM2` table: locality 0's `CTRL_REQ`.
const CONTROL_AREA: &str = "0xfed40040";

/// An `swtpm` for one row: its process and its directory, both gone when it drops.
pub(crate) struct Swtpm {
    child: Child,
    dir: PathBuf,
}

impl Swtpm {
    /// Start one with a fresh state under the target directory, its control socket at
    /// [`Swtpm::ctrl`], ended when QEMU disconnects.
    pub(crate) fn start(name: &str) -> Result<Swtpm> {
        let dir = paths::target_dir().join("tpm-rows").join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("state")).map_err(|e| Error::new(e.to_string()))?;
        let child = Command::new("swtpm")
            .args(["socket", "--tpm2", "--tpmstate"])
            .arg(format!("dir={}", dir.join("state").display()))
            .arg("--ctrl")
            .arg(format!(
                "type=unixio,path={}",
                dir.join("ctrl.sock").display()
            ))
            .arg("--log")
            .arg(format!("file={},level=1", dir.join("swtpm.log").display()))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| {
                Error::new(format!(
                    "swtpm could not be started (is it installed?): {e}"
                ))
            })?;
        let swtpm = Swtpm { child, dir };
        let deadline = Instant::now() + Duration::from_secs(10);
        while !swtpm.ctrl_path().exists() {
            if Instant::now() > deadline {
                return Err(Error::new("swtpm's control socket never appeared"));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Ok(swtpm)
    }

    fn ctrl_path(&self) -> PathBuf {
        self.dir.join("ctrl.sock")
    }

    /// The control socket's path, as QEMU's `-chardev` takes it.
    pub(crate) fn ctrl(&self) -> String {
        self.ctrl_path().display().to_string()
    }
}

impl Drop for Swtpm {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The natives a TPM row's archive carries: the image's own, the TPM service among them
/// (`native::build` under `personality=user`), and the TPM client's test image.
fn natives_with_probe(arch: Arch, args: &Args) -> Result<Vec<native::Built>> {
    let mut natives = native::build(arch, args.release)?;
    if !natives.iter().any(|built| built.name == "tpmd") {
        return Err(Error::new("a personality=user build without tpmd"));
    }
    natives.push(native::build_one(
        arch,
        args.release,
        &paths::target_dir(),
        &native::TPM_PROBE,
    )?);
    Ok(natives)
}

/// Write `natives`' `tpmd` and `tpm-probe` (and `btrfsd` under `fs=server`) under
/// `root/sbin`, for the description's generator to digest.
fn place(root: &Path, natives: &[native::Built]) -> Result<()> {
    let sbin = root.join("sbin");
    std::fs::create_dir_all(&sbin).map_err(|e| Error::new(e.to_string()))?;
    for name in ["tpmd", "tpm-probe", "btrfsd"] {
        if let Some(built) = natives.iter().find(|built| built.name == name) {
            std::fs::write(sbin.join(name), &built.bytes).map_err(|e| Error::new(e.to_string()))?;
        }
    }
    Ok(())
}

/// `cargo xtask test-tpm-node --kernel-profile max` (ledger 11680 R1): the finder's node at
/// the control area's page, which `tpmd` maps and reads `TPMA_PERMANENT` through.
///
/// Verifies: L.device.90
fn test_tpm_node(args: &Args) -> Result<()> {
    let flags = crate::flags::this_run()?;
    if flags.value("personality") != Some("user") {
        return Err(Error::new(
            "test-tpm-node is for a personality=user profile: --kernel-profile max",
        ));
    }
    let arch = Arch::X86_64;
    let mut args = args.clone();
    if !args.memory_given {
        args.memory = 1024;
    }
    let loader = cargo::build_loader(arch, args.release)?;
    let kernel = cargo::build_kernel(arch, args.release)?;
    let natives = natives_with_probe(arch, &args)?;
    let root = paths::target_dir().join("tpm-node");
    place(&root, &natives)?;
    let carried = [first_processes::described(
        &root,
        &format!("{}{TPM_ROW}", server_row(flags)),
    )?];
    let initramfs = initramfs::build(None, &natives, None, &carried)?;
    let image = fat::write_image_with(arch, &loader, &kernel, &initramfs, None)?;
    let swtpm = Swtpm::start("node")?;
    args.tpm_ctrl = Some(swtpm.ctrl());
    let _lines = qemu::watch_then(arch, &image, &kernel, &args, "devmgr   given", |watching| {
        watching.read_what_was_said(Duration::from_secs(1))?;
        let lines: Vec<String> = watching
            .lines()
            .iter()
            .chain(watching.after())
            .cloned()
            .collect();
        judge_node(&lines)
    })?;
    drop(swtpm);
    println!("test-tpm-node: PASSED");
    Ok(())
}

/// The row's verdict: the finder's node at QEMU's control area, kept from `devmgr`, the
/// TPM row started with it, and the service up and answered by the TPM.
fn judge_node(lines: &[String]) -> Result<()> {
    let wanted = [
        format!(
            "tpm      a CRB TPM, its control area at {CONTROL_AREA}: one node, locality 0's page"
        ),
        "devmgr   given no TPM node: 1 kept from it".to_owned(),
        "partmgr  tpmd started, its image's digest checked".to_owned(),
        "tpmd     up: TPMA_PERMANENT".to_owned(),
    ];
    let missing: Vec<&String> = wanted
        .iter()
        .filter(|want| !lines.iter().any(|line| line.contains(want.as_str())))
        .collect();
    if let Some(refused) = lines.iter().find(|line| {
        (line.contains("TPM nodes") && line.contains("devmgr   given"))
            || line.contains("the TPM2 table's TPM")
            || line.contains("tpmd     up, but the TPM did not answer")
    }) {
        return Err(Error::new(format!("test-tpm-node: {refused}")));
    }
    if missing.is_empty() {
        Ok(())
    } else {
        Err(Error::new(format!("test-tpm-node: not said: {missing:?}")))
    }
}

/// The file server's row under `fs=server`, first as every such image has it.
fn server_row(flags: &crate::flags::Resolved) -> &'static str {
    if flags.value("fs") == Some("server") {
        "[[partition]]\nname = \"btrfsd\"\nimage = \"sbin/btrfsd\"\nrole = \"files\"\nrestarts = 0\n\n"
    } else {
        ""
    }
}

/// A fixture app's recipe.
fn fixture(name: &str) -> Result<ferrix_pkg::manifest::Recipe> {
    let path = paths::workspace_root()
        .join(FIXTURE)
        .join(name)
        .join("app.toml");
    let text = std::fs::read_to_string(&path)
        .map_err(|error| Error::new(format!("{}: {error}", path.display())))?;
    ferrix_pkg::manifest::recipe(&text)
        .map_err(|error| Error::new(format!("{}: {error}", path.display())))
}

/// `cargo xtask test-tpm-holder --kernel-profile max` (§9's one-holder row): two apps'
/// rows made by `services::rows` from their manifests, so the TPM row and the `tpm` link
/// are the generator's, as an app's are. The loader's measurement row is folded in: the
/// PCR 9 `tpmd` reads is the one `tpm_pcr` works out from the image's files.
///
/// Verifies: H.SIGN.8
fn test_tpm_holder(args: &Args) -> Result<()> {
    let flags = crate::flags::this_run()?;
    if flags.value("personality") != Some("user") {
        return Err(Error::new(
            "test-tpm-holder is for a personality=user profile: --kernel-profile max",
        ));
    }
    let arch = Arch::X86_64;
    let mut args = args.clone();
    if !args.memory_given {
        args.memory = 1024;
    }
    let (holder, other) = (fixture("holder")?, fixture("other")?);
    let rows = crate::services::rows(&[&holder, &other])?
        .ok_or_else(|| Error::new("the TPM fixture has no [service]"))?;
    let loader = cargo::build_loader(arch, args.release)?;
    let kernel = cargo::build_kernel(arch, args.release)?;
    let natives = natives_with_probe(arch, &args)?;
    let root = paths::target_dir().join("tpm-holder");
    let _ = std::fs::remove_dir_all(&root);
    place(&root, &natives)?;
    let carried = [first_processes::described(
        &root,
        &format!("{}{rows}", server_row(flags)),
    )?];
    let initramfs = initramfs::build(None, &natives, None, &carried)?;
    fat::keep_parts(true);
    let image = fat::write_image_carrying(
        arch,
        &loader,
        &kernel,
        &initramfs,
        Some(OWNERS_LINE),
        Some(IMAGES_LINE),
    )?;
    let pcr9 = expected_pcr9(arch)?;
    let swtpm = Swtpm::start("holder")?;
    args.tpm_ctrl = Some(swtpm.ctrl());
    let _lines = qemu::watch_then(arch, &image, &kernel, &args, "in another job", |watching| {
        watching.read_what_was_said(Duration::from_secs(1))?;
        let lines: Vec<String> = watching
            .lines()
            .iter()
            .chain(watching.after())
            .cloned()
            .collect();
        judge_holder(&lines, &pcr9)
    })?;
    drop(swtpm);
    println!("test-tpm-holder: PASSED");
    Ok(())
}

/// The one-holder row's verdict: the holder's slot sealed and unsealed through its link, its
/// child in a job of its own refused by `tpmd` (K6), and the other app's unit given no
/// `tpm` end (L.object.382, 383).
fn judge_holder(lines: &[String], pcr9: &str) -> Result<()> {
    let measured = format!("tpm-probe  holder: PCR 9 {pcr9}");
    let wanted = [
        "tpm      PCR 9: 4 events measured (kernel, command line, description, manager)",
        measured.as_str(),
        "tpm-probe  holder: slot 0 empty",
        "tpm-probe  holder: slot 0 sealed 32 random bytes",
        "tpm-probe  holder: slot 0 unsealed, the bytes sealed",
        "tpmd     slot 0: a request from job",
        "tpm-probe  child in another job: UNSEAL answered status 4, no bytes",
        "tpm-probe  other: holds 0 channel ends, and no tpm end among them",
    ];
    if let Some(failed) = lines.iter().find(|line| line.contains("tpm-probe  FAILED")) {
        return Err(Error::new(format!("test-tpm-holder: {failed}")));
    }
    let missing: Vec<&str> = wanted
        .iter()
        .copied()
        .filter(|want| !lines.iter().any(|line| line.contains(want)))
        .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(Error::new(format!(
            "test-tpm-holder: not said: {missing:?}"
        )))
    }
}

/// The holder row's `CMDLINE.TXT`, the owner's: an option the max profile permits, with a
/// space to be trimmed, so that PCR 9 is judged over the line the loader joins and hands over
/// (ledger 11803 A1, 11632 T2).
const OWNERS_LINE: &str = "console=ttyS0 ";
/// The holder row's `DEFAULTS.TXT`, the image's own, which the loader appends after the owner's.
const IMAGES_LINE: &str = "ferrix.panic=halt";

/// The PCR 9 the loader leaves for the image just written, worked out apart from the
/// loader (`tpm_pcr`) from the image's own kernel and archive, kept beside it, and the
/// command line `tpm_pcr` joins from the row's `CMDLINE.TXT` and `DEFAULTS.TXT`.
fn expected_pcr9(arch: Arch) -> Result<String> {
    let parts = fat::parts_dir(arch);
    let read = |name: &str| {
        std::fs::read(parts.join(name)).map_err(|error| Error::new(format!("{name}: {error}")))
    };
    let (kernel, archive) = (read("KERNEL.ELF")?, read("INITRD.IMG")?);
    let file = |name: &str| ferrix_cpio::file_named(&archive, name.as_bytes()).unwrap_or(&[]);
    let pcr = crate::tpm_pcr::pcr9(
        &kernel,
        &crate::tpm_pcr::loader_command_line(
            Some(OWNERS_LINE.as_bytes()),
            Some(IMAGES_LINE.as_bytes()),
        ),
        file(crate::tpm_pcr::DESCRIPTION),
        file(crate::tpm_pcr::MANAGER),
    );
    Ok(pcr.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// The line swtpm logs, at log level 20, for each command it reads from QEMU.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "R2's row, next (ledger 11847 P3)")
)]
const SWTPM_COMMAND: &str = "SWTPM_IO_Read: length";

/// How many commands an swtpm log at level 20 holds: one [`SWTPM_COMMAND`] line each.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "R2's row, next (ledger 11847 P3)")
)]
fn swtpm_commands(log: &str) -> usize {
    log.lines()
        .filter(|line| line.contains(SWTPM_COMMAND))
        .count()
}

/// §9's R2 count (ledger 11847 P3): the commands the TPM received after the kernel's first
/// line, `at_end` less `at_kernel` (firmware's and the loader's, done before it), are exactly
/// the ones `tpmd` says it started: none came from anything else.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "R2's row, next (ledger 11847 P3)")
)]
fn judge_count(at_kernel: usize, at_end: usize, tpmd: usize) -> Result<()> {
    let after = at_end.checked_sub(at_kernel).ok_or_else(|| {
        Error::new(format!(
            "R2: swtpm's count fell, {at_kernel} at the kernel's start and {at_end} at the end"
        ))
    })?;
    if after == tpmd {
        Ok(())
    } else {
        Err(Error::new(format!(
            "R2: the TPM received {after} commands after the kernel started and tpmd says it started {tpmd}"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One command line each, whatever else the log holds.
    #[test]
    fn swtpm_commands_are_its_read_lines() {
        let log = " SWTPM_IO_Read: length 12\n 80 01 00 00 00 0C\n    IsEnEnabled(0x17b = 'GetRandom'): 1\n SWTPM_IO_Read: length 22\n";
        assert_eq!(swtpm_commands(log), 2);
        assert_eq!(swtpm_commands(""), 0);
    }

    /// Equal passes; one command more at the TPM than tpmd started, or one fewer, fails;
    /// a count that fell fails.
    #[test]
    fn the_count_judge_wants_tpmds_commands_alone() {
        assert!(judge_count(40, 52, 12).is_ok());
        assert!(judge_count(40, 53, 12).is_err());
        assert!(judge_count(40, 51, 12).is_err());
        assert!(judge_count(40, 39, 0).is_err());
    }
}
