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
pub(crate) const TASKS: &[Task] = &[Task {
    name: "test-tpm-node",
    help_at: 1224,
    help: &[
        "test-tpm-node  x86-64 under --kernel-profile max with tpm-crb and swtpm: the TPM2 table's node, kept from devmgr,",
        "              handed by the manager to the TPM row, whose service maps it (docs/microkernel/TPM-SEALED-KEYS.md §9)",
    ],
    run: |_, args| test_tpm_node(args),
}];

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

/// The natives a TPM row's archive carries: the image's own, and the TPM service.
fn natives_with_tpmd(arch: Arch, args: &Args) -> Result<Vec<native::Built>> {
    let mut natives = native::build(arch, args.release)?;
    natives.push(native::build_one(
        arch,
        args.release,
        &paths::target_dir(),
        &native::TPMD,
    )?);
    Ok(natives)
}

/// Write `natives`' `tpmd` (and `btrfsd` under `fs=server`) under `root/sbin`, for the
/// description's generator to digest.
fn place(root: &Path, natives: &[native::Built]) -> Result<()> {
    let sbin = root.join("sbin");
    std::fs::create_dir_all(&sbin).map_err(|e| Error::new(e.to_string()))?;
    for name in ["tpmd", "btrfsd"] {
        if let Some(built) = natives.iter().find(|built| built.name == name) {
            std::fs::write(sbin.join(name), &built.bytes).map_err(|e| Error::new(e.to_string()))?;
        }
    }
    Ok(())
}

/// `cargo xtask test-tpm-node --kernel-profile max` (ledger 11680 R1).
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
    let natives = natives_with_tpmd(arch, &args)?;
    let root = paths::target_dir().join("tpm-node");
    place(&root, &natives)?;
    let server = if flags.value("fs") == Some("server") {
        "[[partition]]\nname = \"btrfsd\"\nimage = \"sbin/btrfsd\"\nrole = \"files\"\nrestarts = 0\n\n"
    } else {
        ""
    };
    let carried = [first_processes::described(
        &root,
        &format!("{server}{TPM_ROW}"),
    )?];
    let initramfs = initramfs::build(None, &natives, None, &carried)?;
    let image = fat::write_image_with(arch, &loader, &kernel, &initramfs, None)?;
    let swtpm = Swtpm::start("node")?;
    args.tpm_ctrl = Some(swtpm.ctrl());
    let _lines = qemu::watch_then(
        arch,
        &image,
        &kernel,
        &args,
        "devmgr   given no TPM node",
        |watching| {
            watching.read_what_was_said(Duration::from_secs(1))?;
            let lines: Vec<String> = watching
                .lines()
                .iter()
                .chain(watching.after())
                .cloned()
                .collect();
            judge_node(&lines)
        },
    )?;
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
        line.contains("the TPM2 table's TPM")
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
