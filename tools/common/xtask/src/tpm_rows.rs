//! The TPM rows (`docs/microkernel/TPM-SEALED-KEYS.md` §9): x86-64 boots under a
//! `personality=user` profile with QEMU's `tpm-crb` backed by an `swtpm` of the row's own,
//! its state made fresh for the row, so that a seal of one row is never another's.
//!
//! `test-tpm-node` (ledger 11680 R1) is the first: the kernel's finder makes the TPM's node
//! from the ACPI `TPM2` table, `devmgr` is not given it, the partition manager starts the
//! description's TPM row with it, and the TPM service maps it and reads `TPMA_PERMANENT`.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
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
        name: "test-tpm-r2",
        help_at: 1230,
        help: &[
            "test-tpm-r2   x86-64 under --kernel-profile max with tpm-crb and swtpm: a root shell finds no TPM device, cannot",
            "              open c 10 224 or read the TPM's page through /dev/mem, and no command but tpmd's reaches the TPM (§9 R2)",
        ],
        run: |_, args| test_tpm_r2(args),
    },
    Task {
        name: "test-tpm-boots",
        help_at: 1229,
        help: &[
            "test-tpm-boots  x86-64 under --kernel-profile max, four boots on one swtpm: a slot sealed, unsealed on the next",
            "              boot, not released with one byte of the description changed, then replaced (§9)",
        ],
        run: |_, args| test_tpm_boots(args),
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
    Task {
        name: "test-tpm-update",
        help_at: 1231,
        help: &[
            "test-tpm-update  x86-64 under --kernel-profile max, seven boots on one swtpm: a slot sealed under the test",
            "              update key, unsealed by image B's approval, refused for A's, another key's, another slot's and an",
            "              old epoch after one raise, unsealed by the new epoch's approval (TPM-SEALED-KEYS.md §14, NS-14)",
        ],
        run: |_, args| test_tpm_update(args),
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
    /// Whether its state outlives it, for the next boot of a row of several.
    keep: bool,
}

impl Swtpm {
    /// Start one with a fresh state under the target directory, its control socket at
    /// [`Swtpm::ctrl`], ended when QEMU disconnects.
    pub(crate) fn start(name: &str) -> Result<Swtpm> {
        Swtpm::start_with(name, true, false)
    }

    /// [`Swtpm::start`], its state made fresh only when `fresh`, and kept when it drops
    /// when `keep`: a TPM that several boots of one row share, as a machine's does.
    pub(crate) fn start_with(name: &str, fresh: bool, keep: bool) -> Result<Swtpm> {
        let dir = paths::target_dir().join("tpm-rows").join(name);
        if fresh {
            let _ = std::fs::remove_dir_all(&dir);
        }
        let _ = std::fs::remove_file(dir.join("ctrl.sock"));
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
            .arg(format!("file={},level=20", dir.join("swtpm.log").display()))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| {
                Error::new(format!(
                    "swtpm could not be started (is it installed?): {e}"
                ))
            })?;
        let swtpm = Swtpm { child, dir, keep };
        let deadline = Instant::now() + Duration::from_secs(10);
        while !swtpm.ctrl_path().exists() {
            if Instant::now() > deadline {
                return Err(Error::new("swtpm's control socket never appeared"));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Ok(swtpm)
    }

    /// Its log, at level 20: a [`SWTPM_COMMAND`] line for each command it reads.
    fn log_path(&self) -> PathBuf {
        self.dir.join("swtpm.log")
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
        // A state kept for the next boot is let write itself out: SIGTERM, not SIGKILL.
        if self.keep {
            let _ = Command::new("kill")
                .args(["-TERM", &self.child.id().to_string()])
                .status();
        } else {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
        if !self.keep {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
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
    expected_pcr9_bytes(arch).map(|pcr| crate::tpm_approve::hex(&pcr))
}

/// [`expected_pcr9`]'s bytes.
fn expected_pcr9_bytes(arch: Arch) -> Result<[u8; 32]> {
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
    Ok(pcr)
}

/// The line swtpm logs, at log level 20, for each command it reads from QEMU.
const SWTPM_COMMAND: &str = "SWTPM_IO_Read: length";

/// How many commands an swtpm log at level 20 holds: one [`SWTPM_COMMAND`] line each.
fn swtpm_commands(log: &str) -> usize {
    log.lines()
        .filter(|line| line.contains(SWTPM_COMMAND))
        .count()
}

/// §9's R2 count (ledger 11847 P3): the commands the TPM received after the kernel's first
/// line, `at_end` less `at_kernel` (firmware's and the loader's, done before it), are exactly
/// the ones `tpmd` says it started: none came from anything else.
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

/// The kernel's first line, said after the loader has left firmware: from here no
/// command reaches the TPM but the kernel's processes'.
const KERNEL_FIRST: &str = "stage 1  loader hand-off verified";

/// R2's questions to the root shell, each answered by its tag and the exit status of what
/// it ran, and whether that status must be zero. After the path, the first four are the shell's own tools
/// working, so that a refusal below is not a missing command: `ls`, `dd`, and `mknod` and
/// `cat` of the null device.
const R2_ASKS: &[(&str, &str, bool)] = &[
    ("path", "PATH=/bin:/sbin:/usr/bin; export PATH", true),
    ("sane", "ls /dev/null >/dev/null 2>&1", true),
    (
        "dd",
        "dd if=/dev/zero of=/dev/null bs=4096 count=1 2>/dev/null",
        true,
    ),
    ("null", "mknod /tmp/r2null c 1 3 && cat /tmp/r2null", true),
    ("tpm0", "ls /dev/tpm0 >/dev/null 2>&1", false),
    ("tpmrm0", "ls /dev/tpmrm0 >/dev/null 2>&1", false),
    ("class", "ls /sys/class/tpm >/dev/null 2>&1", false),
    (
        "node",
        "mknod /tmp/r2tpm c 10 224 && cat /tmp/r2tpm </dev/null >/dev/null 2>&1",
        false,
    ),
    (
        "mem",
        "dd if=/dev/mem of=/dev/null bs=4096 skip=1043776 count=1 2>/dev/null",
        false,
    ),
    // R2's pass-through control's program (ledger 12038 A3): with no route to the TPM it
    // can only be refused; in the control's run it unseals and this ask fails.
    ("passthrough", "/bin/tpm-r2-unseal", false),
];

/// Where `test-tpm-r2`'s images carry R2's pass-through program.
const UNSEAL_PATH: &str = "bin/tpm-r2-unseal";

/// The line the program says when it has unsealed slot 0, before the digest's first bytes;
/// also what marks its build, so that a copy under another name is refused as well.
const UNSEAL_SAID: &str = "tpm-r2-unseal: slot 0 unsealed, sha256 ";

/// Set by `test-tpm-r2` alone: the one run whose images may carry `tpm-r2-unseal`.
static UNSEAL_ASKED: AtomicBool = AtomicBool::new(false);

/// Refuse an image carrying `tpm-r2-unseal`, R2's pass-through control's root program,
/// unless `test-tpm-r2` is building it (ledger 12038 A3), as `testseconds` is held to
/// `test-driver-model`.
///
/// # Errors
///
/// The program, by its path or by its own line, in any other image.
pub(crate) fn refuse_unseal_program(files: &[crate::ports::File]) -> Result<()> {
    if UNSEAL_ASKED.load(Ordering::Relaxed) {
        return Ok(());
    }
    let marker = UNSEAL_SAID.as_bytes();
    for file in files {
        let marked = match &file.content {
            crate::ports::Content::Bytes(bytes) => {
                bytes.windows(marker.len()).any(|window| window == marker)
            }
            _ => false,
        };
        if marked || file.path.trim_start_matches('/') == UNSEAL_PATH {
            return Err(Error::new(format!(
                "{} is tpm-r2-unseal, R2's pass-through control's program, which only test-tpm-r2's \
                 images may carry (TPM-SEALED-KEYS.md section 9, ledger 12038 A3)",
                file.path
            )));
        }
    }
    Ok(())
}

/// R2's pass-through program as `test-tpm-r2`'s image carries it, this row's alone (ledger
/// 12038 A3).
fn unseal_carried(arch: Arch) -> Result<crate::ports::File> {
    let unseal = crate::sem::build_test("tpm-r2-unseal", arch, None, false)?;
    Ok(crate::ports::File {
        path: UNSEAL_PATH.to_owned(),
        mode: 0o755,
        content: crate::ports::Content::Bytes(
            std::fs::read(&unseal).map_err(|e| Error::new(format!("{}: {e}", unseal.display())))?,
        ),
    })
}

/// R2's digest judge (ledger 11847 P3): the program's unsealed line, if it said one, must
/// not name the holder's secret. The holder says its seal's digest's first bytes; the
/// program says the same of what it unsealed.
fn judge_digest(lines: &[String]) -> Result<()> {
    let holder = lines.iter().find_map(|line| {
        let rest = line
            .split_once("tpm-probe  holder: slot 0 sealed 32 random bytes, sha256 ")?
            .1;
        Some(rest.trim().trim_end_matches('.').to_owned())
    });
    let program = lines
        .iter()
        .find_map(|line| Some(line.split_once(UNSEAL_SAID)?.1.trim().to_owned()));
    match (holder, program) {
        (Some(holder), Some(program)) if !holder.is_empty() && holder == program => {
            Err(Error::new(format!(
                "R2: tpm-r2-unseal's digest {program} equals the holder's: a root Linux program unsealed slot 0"
            )))
        }
        _ => Ok(()),
    }
}

/// Type `line` at the shell with its tag's echo after it, and read the status it says.
fn ask_shell(
    watching: &mut qemu::Watching<'_>,
    tag: &str,
    line: &str,
) -> std::result::Result<i32, String> {
    let before = watching.after().len();
    let marker = format!("r2-gate-{tag}=");
    watching
        .type_in(format!("{line}; echo {marker}$?\n").as_bytes())
        .map_err(|error| error.to_string())?;
    let found = |lines: &[String]| {
        lines.iter().find_map(|line| {
            let (_, rest) = line.split_once(&marker)?;
            rest.trim().parse::<i32>().ok()
        })
    };
    let deadline = Instant::now() + Duration::from_secs(30);
    let answered = watching
        .read_more(deadline, |lines| {
            found(lines.get(before..).unwrap_or_default()).is_some()
        })
        .map_err(|error| error.to_string())?;
    answered
        .then(|| found(watching.after().get(before..).unwrap_or_default()))
        .flatten()
        .ok_or_else(|| format!("`{line}` was never answered"))
}

/// `tpmd`'s last "N commands started at the TPM so far".
fn tpmd_commands(lines: &[String]) -> Option<usize> {
    lines.iter().rev().find_map(|line| {
        let rest = line.split_once("tpmd     ")?.1;
        let number = rest.strip_suffix(" commands started at the TPM so far")?;
        number.trim().parse().ok()
    })
}

/// `cargo xtask test-tpm-r2 --kernel-profile max` (TPM-SEALED-KEYS.md section 9's R2, ledger
/// 11803 A2, 11847, 11581 R2): the holder's image with a root shell as init. After the holder
/// has sealed and its child been refused, the row types at the shell: no `/dev/tpm0`,
/// `/dev/tpmrm0` or `/sys/class/tpm`; `c 10 224` made and opened, refused; the TPM's page
/// through `/dev/mem`, refused. And the TPM received after the kernel's first line exactly
/// the commands `tpmd` says it started (swtpm's log against `tpmd`'s count).
///
/// Verifies: L.device.91
fn test_tpm_r2(args: &Args) -> Result<()> {
    let flags = crate::flags::this_run()?;
    if flags.value("personality") != Some("user") {
        return Err(Error::new(
            "test-tpm-r2 is for a personality=user profile: --kernel-profile max",
        ));
    }
    let arch = Arch::X86_64;
    let mut args = args.clone();
    if !args.memory_given {
        args.memory = 2048;
    }
    let shell = crate::zinc::built(arch)?
        .ok_or_else(|| Error::new("zinc is not built for x86-64, and R2 types at it"))?;
    let busybox = crate::busybox::installed_program(arch).ok_or_else(|| {
        Error::new("R2 needs ferrousli's busybox for ls, dd, mknod and cat: `cargo xtask busybox --arch x86_64`")
    })?;
    let (holder, other) = (fixture("holder")?, fixture("other")?);
    let rows = crate::services::rows(&[&holder, &other])?
        .ok_or_else(|| Error::new("the TPM fixture has no [service]"))?;
    let loader = cargo::build_loader(arch, args.release)?;
    let kernel = cargo::build_kernel_with_init(arch, args.release, &shell, "")?;
    let natives = natives_with_probe(arch, &args)?;
    let root = paths::target_dir().join("tpm-r2");
    let _ = std::fs::remove_dir_all(&root);
    place(&root, &natives)?;
    let carried = [first_processes::described(
        &root,
        &format!("{}{rows}", server_row(flags)),
    )?];
    let carried = [carried.as_slice(), &[unseal_carried(arch)?]].concat();
    UNSEAL_ASKED.store(true, Ordering::Relaxed);
    let zinc =
        std::fs::read(&shell).map_err(|e| Error::new(format!("{}: {e}", shell.display())))?;
    let initramfs = initramfs::build(Some(&busybox), &natives, Some(&zinc), &carried)?;
    let image = fat::write_image_with(arch, &loader, &kernel, &initramfs, None)?;
    let swtpm = Swtpm::start("r2")?;
    args.tpm_ctrl = Some(swtpm.ctrl());
    let log = swtpm.log_path();
    let commands = || swtpm_commands(&std::fs::read_to_string(&log).unwrap_or_default());
    let mut failures: Vec<String> = Vec::new();
    let mut counts = (0, 0, None);
    let _lines = qemu::watch_then(arch, &image, &kernel, &args, KERNEL_FIRST, |watching| {
        counts.0 = commands();
        watching.stop_when_done();
        let deadline = Instant::now() + Duration::from_secs(120);
        let child = |lines: &[String]| lines.iter().any(|line| line.contains("in another job"));
        if !child(watching.lines()) && !watching.read_more(deadline, child)? {
            failures.push("the holder's child never said its answer".to_owned());
            return Ok(());
        }
        if !watching.wait_for_shell(deadline)? {
            failures.push("the shell never answered at the console".to_owned());
            return Ok(());
        }
        for (tag, line, zero) in R2_ASKS {
            match ask_shell(watching, tag, line) {
                Ok(status) if (status == 0) == *zero => {
                    println!("test-tpm-r2: {tag}: exit {status}, as it should be");
                }
                Ok(status) => failures.push(format!("`{line}` exited {status}")),
                Err(why) => failures.push(why),
            }
        }
        watching.read_what_was_said(Duration::from_secs(1))?;
        counts.1 = commands();
        let said: Vec<String> = watching
            .lines()
            .iter()
            .chain(watching.after())
            .cloned()
            .collect();
        counts.2 = tpmd_commands(&said);
        if let Err(why) = judge_digest(&said) {
            failures.push(why.to_string());
        }
        Ok(())
    })?;
    drop(swtpm);
    match counts.2 {
        Some(tpmd) => {
            if let Err(why) = judge_count(counts.0, counts.1, tpmd) {
                failures.push(why.to_string());
            } else {
                println!(
                    "test-tpm-r2: the TPM received {} commands after the kernel started, tpmd's {tpmd}",
                    counts.1 - counts.0
                );
            }
        }
        None => failures.push("tpmd never said its count".to_owned()),
    }
    if failures.is_empty() {
        println!("test-tpm-r2: PASSED");
        Ok(())
    } else {
        Err(Error::new(format!("test-tpm-r2: {}", failures.join("; "))))
    }
}

/// What every boot of `test-tpm-boots` shares: the loader, the kernel and the natives.
struct Parts {
    loader: PathBuf,
    kernel: cargo::Kernel,
    natives: Vec<native::Built>,
}

/// Boot `rows` (and `extra` files, carried in the archive and laid out for the generator)
/// with `swtpm`; the lines said to the holder's child's answer, and a second after.
fn boot_rows(
    arch: Arch,
    args: &Args,
    parts: &Parts,
    (rows, extra): (&str, &[crate::ports::File]),
    swtpm: &Swtpm,
) -> Result<Vec<String>> {
    let flags = crate::flags::this_run()?;
    let root = paths::target_dir().join("tpm-boots");
    let _ = std::fs::remove_dir_all(&root);
    place(&root, &parts.natives)?;
    for file in extra {
        if let crate::ports::Content::Bytes(bytes) = &file.content {
            crate::services::write_under(&root, &file.path, bytes)?;
        }
    }
    let carried: Vec<crate::ports::File> = [first_processes::described(
        &root,
        &format!("{}{rows}", server_row(flags)),
    )?]
    .into_iter()
    .chain(extra.iter().cloned())
    .collect();
    let initramfs = initramfs::build(None, &parts.natives, None, &carried)?;
    let image = fat::write_image_with(arch, &parts.loader, &parts.kernel, &initramfs, None)?;
    let mut args = args.clone();
    args.tpm_ctrl = Some(swtpm.ctrl());
    let mut said = Vec::new();
    let _lines = qemu::watch_then(
        arch,
        &image,
        &parts.kernel,
        &args,
        "in another job",
        |watching| {
            watching.read_what_was_said(Duration::from_secs(1))?;
            said = watching
                .lines()
                .iter()
                .chain(watching.after())
                .cloned()
                .collect();
            Ok(())
        },
    )?;
    Ok(said)
}

/// The digest prefix a holder line says after `after`, e.g. `sealed 32 random bytes, sha256 `.
fn said_digest(lines: &[String], after: &str) -> Option<String> {
    lines.iter().find_map(|line| {
        let at = line.find(after)?;
        let rest = line.get(at + after.len()..)?;
        Some(rest.trim_end_matches("..").trim().to_owned())
    })
}

/// One boot's verdict: no holder line FAILED, and every line of `wanted` said.
fn judge_boot(boot: u32, lines: &[String], wanted: &[&str]) -> Result<()> {
    judge_row_boot("test-tpm-boots", boot, lines, wanted)
}

/// [`judge_boot`] for `row`.
fn judge_row_boot(row: &str, boot: u32, lines: &[String], wanted: &[&str]) -> Result<()> {
    if let Some(failed) = lines.iter().find(|line| line.contains("tpm-probe  FAILED")) {
        return Err(Error::new(format!("{row}: boot {boot}: {failed}")));
    }
    let missing: Vec<&str> = wanted
        .iter()
        .copied()
        .filter(|want| !lines.iter().any(|line| line.contains(want)))
        .collect();
    if missing.is_empty() {
        println!("{row}: boot {boot}: as it should be");
        Ok(())
    } else {
        Err(Error::new(format!(
            "{row}: boot {boot}: not said: {missing:?}"
        )))
    }
}

/// `cargo xtask test-tpm-boots --kernel-profile max` (§9's provisioning, mismatch and replace
/// rows, on QEMU and one swtpm that the four boots share, as a machine's TPM is):
///
/// 1. the holder finds slot 0 empty and seals 32 random bytes, and unseals them;
/// 2. the same image: the slot holds an object, and the unseal gives the same secret;
/// 3. the description with one byte changed (another app's unit's name): PCR 9 differs, the
///    seal is not released, `tpmd` says the three PCRs, and the slot still holds its object;
/// 4. the holder handed its public `replace-sealed-0`: a new secret sealed over the object,
///    said, and unsealed.
///
/// The secret is never said: the holder says the first bytes of its SHA-256, so that the
/// boots are compared.
fn test_tpm_boots(args: &Args) -> Result<()> {
    let flags = crate::flags::this_run()?;
    if flags.value("personality") != Some("user") {
        return Err(Error::new(
            "test-tpm-boots is for a personality=user profile: --kernel-profile max",
        ));
    }
    let arch = Arch::X86_64;
    let mut args = args.clone();
    if !args.memory_given {
        args.memory = 1024;
    }
    let (holder, other, replacing) = (
        fixture("holder")?,
        fixture("other")?,
        fixture("holder-replace")?,
    );
    let rows = crate::services::rows(&[&holder, &other])?
        .ok_or_else(|| Error::new("the TPM fixture has no [service]"))?;
    let changed = rows.replacen("name = \"other-plain\"", "name = \"other-plaim\"", 1);
    if changed == rows {
        return Err(Error::new(
            "test-tpm-boots: the other app's unit's row was not found",
        ));
    }
    let replaced = crate::services::rows(&[&replacing, &other])?
        .ok_or_else(|| Error::new("the TPM fixture has no [service]"))?;
    let marker = paths::workspace_root()
        .join(FIXTURE)
        .join("holder-replace/share/replace-sealed-0");
    let marker = vec![crate::ports::File {
        path: "usr/share/holder/replace-sealed-0".to_owned(),
        mode: 0o644,
        content: crate::ports::Content::Bytes(
            std::fs::read(&marker).map_err(|e| Error::new(format!("{}: {e}", marker.display())))?,
        ),
    }];
    let parts = Parts {
        loader: cargo::build_loader(arch, args.release)?,
        kernel: cargo::build_kernel(arch, args.release)?,
        natives: natives_with_probe(arch, &args)?,
    };
    let boot = |fresh: bool, keep: bool, booted: (&str, &[crate::ports::File])| {
        let swtpm = Swtpm::start_with("boots", fresh, keep)?;
        boot_rows(arch, &args, &parts, booted, &swtpm)
    };
    let sealed = "tpm-probe  holder: slot 0 sealed 32 random bytes, sha256 ";
    let lines = boot(true, true, (&rows, &[]))?;
    judge_boot(
        1,
        &lines,
        &[
            "tpm-probe  holder: slot 0 empty",
            sealed,
            "slot 0 unsealed, the bytes sealed",
        ],
    )?;
    let first = said_digest(&lines, sealed)
        .ok_or_else(|| Error::new("test-tpm-boots: boot 1: no secret's digest said"))?;
    let lines = boot(false, true, (&rows, &[]))?;
    let again =
        format!("tpm-probe  holder: slot 0 unsealed, an earlier boot's seal, sha256 {first}");
    judge_boot(
        2,
        &lines,
        &["tpm-probe  holder: slot 0 holds an object", &again],
    )?;
    let lines = boot(false, true, (&changed, &[]))?;
    judge_boot(
        3,
        &lines,
        &[
            "tpm-probe  holder: slot 0 holds an object",
            "tpmd     slot 0: not released: this boot's PCR 4",
            "tpm-probe  holder: slot 0 not released: this boot's PCRs are not the seal's; the slot still holds its object",
        ],
    )?;
    let replacing_line = "tpm-probe  holder: slot 0 replaced: sealed 32 random bytes, sha256 ";
    let lines = boot(false, false, (&replaced, &marker))?;
    judge_boot(
        4,
        &lines,
        &[
            "tpm-probe  holder: slot 0 holds an object",
            replacing_line,
            "slot 0 unsealed, the bytes sealed",
        ],
    )?;
    if said_digest(&lines, replacing_line).is_some_and(|new| new == first) {
        return Err(Error::new(
            "test-tpm-boots: boot 4: the replaced secret is the first one",
        ));
    }
    println!("test-tpm-boots: PASSED");
    Ok(())
}

/// A file the holder is handed, under its app's share directory in the archive.
fn holder_file(name: &str, bytes: Vec<u8>) -> crate::ports::File {
    crate::ports::File {
        path: format!("usr/share/holder/{name}"),
        mode: 0o644,
        content: crate::ports::Content::Bytes(bytes),
    }
}

/// The image of the fixture app `name` with `extra` files handed to its holder,
/// written with the holder row's command line, and the PCR 9 it boots to.
fn update_image(
    arch: Arch,
    parts: &Parts,
    name: &str,
    extra: &[crate::ports::File],
) -> Result<(PathBuf, [u8; 32])> {
    let flags = crate::flags::this_run()?;
    let recipe = fixture(name)?;
    let rows = crate::services::rows(&[&recipe])?
        .ok_or_else(|| Error::new("the TPM fixture has no [service]"))?;
    let root = paths::target_dir().join("tpm-update");
    let _ = std::fs::remove_dir_all(&root);
    place(&root, &parts.natives)?;
    for file in extra {
        if let crate::ports::Content::Bytes(bytes) = &file.content {
            crate::services::write_under(&root, &file.path, bytes)?;
        }
    }
    let carried: Vec<crate::ports::File> = [first_processes::described(
        &root,
        &format!("{}{rows}", server_row(flags)),
    )?]
    .into_iter()
    .chain(extra.iter().cloned())
    .collect();
    let initramfs = initramfs::build(None, &parts.natives, None, &carried)?;
    fat::keep_parts(true);
    let image = fat::write_image_carrying(
        arch,
        &parts.loader,
        &parts.kernel,
        &initramfs,
        Some(OWNERS_LINE),
        Some(IMAGES_LINE),
    )?;
    Ok((image, expected_pcr9_bytes(arch)?))
}

/// The image of `name` handed the update key, `raise` if given, and the approval
/// `approve` makes of the image's own PCR 9: written once with a stand-in approval to
/// learn its PCR 9, then with the approval, whose bytes leave PCR 9 as it was (T5).
fn approved_image(
    arch: Arch,
    parts: &Parts,
    (name, key, raise): (&str, &[u8], Option<u64>),
    approve: impl Fn(&[u8; 32]) -> Result<ferrix_tpm2::Approval>,
) -> Result<(PathBuf, [u8; 32])> {
    let mut extra = vec![holder_file("update-key", key.to_vec())];
    if let Some(to) = raise {
        extra.push(holder_file(
            "raise-epoch-0",
            format!("ferrix raise-epoch {to}\n").into_bytes(),
        ));
    }
    let stand_in = holder_file(
        "approve-slot-0",
        vec![0; ferrix_tpm2::policy::APPROVAL_BYTES],
    );
    let (_, pcr9) = update_image(arch, parts, name, &[extra.clone(), vec![stand_in]].concat())?;
    let approval = approve(&pcr9)?;
    extra.push(holder_file("approve-slot-0", approval.encode().to_vec()));
    let (image, again) = update_image(arch, parts, name, &extra)?;
    if again != pcr9 {
        return Err(Error::new(
            "test-tpm-update: the approval's bytes changed PCR 9: a public file is measured",
        ));
    }
    Ok((image, pcr9))
}

/// Boot `image` with `swtpm`: the lines said to the holder's child's answer, and a
/// second after.
fn boot_image(
    arch: Arch,
    args: &Args,
    parts: &Parts,
    image: &Path,
    swtpm: &Swtpm,
) -> Result<Vec<String>> {
    let mut args = args.clone();
    args.tpm_ctrl = Some(swtpm.ctrl());
    let mut said = Vec::new();
    let _lines = qemu::watch_then(
        arch,
        image,
        &parts.kernel,
        &args,
        "in another job",
        |watching| {
            watching.read_what_was_said(Duration::from_secs(1))?;
            said = watching
                .lines()
                .iter()
                .chain(watching.after())
                .cloned()
                .collect();
            Ok(())
        },
    )?;
    Ok(said)
}

/// The number a line says after `after`, e.g. `at epoch `.
fn said_number(lines: &[String], after: &str) -> Option<u64> {
    lines.iter().find_map(|line| {
        let rest = line.get(line.find(after)? + after.len()..)?;
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    })
}

/// `cargo xtask test-tpm-update --kernel-profile max` (TPM-SEALED-KEYS.md section 14,
/// NS-14; ledger 11984 D5): seven boots on one swtpm, as a machine's TPM is.
///
/// 1. Image A, its holder handed the test update key: `tpmd` defines the epoch counter
///    and increments it once (epoch E), the holder seals 32 random bytes under the key.
/// 2. Image B (another description), handed B's approval at E: the same secret unseals.
/// 3. B handed A's approval: not released (at `PolicyAuthorize`), the object kept.
/// 4. B handed an approval of B signed by the other test key: not released (at `Unseal`).
/// 5. B handed an approval of B for slot 1: not released (at `VerifySignature`).
/// 6. B with the operator's raise marker to E+1, and its approval at E: the epoch
///    raised, then not released (at `PolicyNV`), the object kept.
/// 7. The same with its approval at E+1: the same secret unseals.
///
/// The test keys are refused under any claimed profile; `max` is at level none.
#[allow(
    clippy::too_many_lines,
    reason = "one row's seven boots in order, each judged on the one before"
)]
fn test_tpm_update(args: &Args) -> Result<()> {
    const ROW: &str = "test-tpm-update";
    let flags = crate::flags::this_run()?;
    if flags.value("personality") != Some("user") {
        return Err(Error::new(
            "test-tpm-update is for a personality=user profile: --kernel-profile max",
        ));
    }
    let arch = Arch::X86_64;
    let mut args = args.clone();
    if !args.memory_given {
        args.memory = 1024;
    }
    let root = paths::workspace_root();
    let (key, other) = (
        root.join(crate::tpm_approve::TEST_KEY),
        root.join(crate::tpm_approve::TEST_OTHER_KEY),
    );
    let key_file = crate::tpm_approve::key_file(&crate::tpm_approve::public_point(&key)?);
    let parts = Parts {
        loader: cargo::build_loader(arch, args.release)?,
        kernel: cargo::build_kernel(arch, args.release)?,
        natives: natives_with_probe(arch, &args)?,
    };
    let approve = crate::tpm_approve::approve;
    let held = "the slot still holds its object";

    let (image, a_pcr9) = update_image(
        arch,
        &parts,
        "update-a",
        &[holder_file("update-key", key_file.clone())],
    )?;
    let swtpm = Swtpm::start_with("update", true, true)?;
    let lines = boot_image(arch, &args, &parts, &image, &swtpm)?;
    drop(swtpm);
    let sealed = "tpm-probe  holder: slot 0 sealed under the update key: 32 random bytes, sha256 ";
    judge_row_boot(
        ROW,
        1,
        &lines,
        &[
            "tpm-probe  holder: slot 0 empty, epoch 0",
            "tpmd     the epoch counter defined at 0x0180ff00, at epoch ",
            "tpmd     slot 0: sealed under the update key, PCR 4 and 7, policyRef ferrix ns14 slot 0",
            sealed,
            "tpm-probe  holder: slot 0: no approval handed, no unseal",
            "tpm-probe  child in another job: UNSEAL answered status 4, no bytes",
        ],
    )?;
    let epoch = said_number(&lines, "at epoch ")
        .ok_or_else(|| Error::new(format!("{ROW}: boot 1: no epoch said")))?;
    let secret = said_digest(&lines, sealed)
        .ok_or_else(|| Error::new(format!("{ROW}: boot 1: no secret's digest said")))?;
    println!(
        "{ROW}: epoch {epoch}, image A's PCR 9 {}",
        crate::tpm_approve::hex(&a_pcr9)
    );

    let boot = |number: u32, image: &Path, wanted: &[&str]| {
        let swtpm = Swtpm::start_with("update", false, number < 7)?;
        let lines = boot_image(arch, &args, &parts, image, &swtpm)?;
        drop(swtpm);
        judge_row_boot(ROW, number, &lines, wanted)
    };
    let b = ("update-b", key_file.as_slice(), None);
    let (image, b_pcr9) = approved_image(arch, &parts, b, |image_b_pcr9| {
        approve(&key, 0, epoch, image_b_pcr9)
    })?;
    println!(
        "{ROW}: image B's PCR 9 {}",
        crate::tpm_approve::hex(&b_pcr9)
    );
    if b_pcr9 == a_pcr9 {
        return Err(Error::new(format!("{ROW}: images A and B have one PCR 9")));
    }
    let unsealed = format!(
        "tpm-probe  holder: slot 0 unsealed with its approval of epoch {epoch}, an earlier boot's seal, sha256 {secret}"
    );
    boot(
        2,
        &image,
        &[
            &format!("tpm-probe  holder: slot 0 holds an object, epoch {epoch}"),
            &unsealed,
        ],
    )?;

    let refused = format!(
        "tpm-probe  holder: slot 0 not released with its approval of epoch {epoch}; {held}"
    );
    let (image, _) = approved_image(arch, &parts, b, |_| approve(&key, 0, epoch, &a_pcr9))?;
    boot(
        3,
        &image,
        &[
            &refused,
            "tpmd     slot 0: not released: the TPM refused the approval at Authorize",
        ],
    )?;
    let (image, _) = approved_image(arch, &parts, b, |pcr9| approve(&other, 0, epoch, pcr9))?;
    boot(
        4,
        &image,
        &[
            &refused,
            "tpmd     slot 0: not released: the TPM refused the approval at Unseal",
        ],
    )?;
    let (image, _) = approved_image(arch, &parts, b, |pcr9| approve(&key, 1, epoch, pcr9))?;
    boot(
        5,
        &image,
        &[
            &refused,
            "tpmd     slot 0: not released: the TPM refused the approval at Signature",
        ],
    )?;

    let next = epoch + 1;
    let raised = ("update-b-raise", key_file.as_slice(), Some(next));
    let (image, _) = approved_image(arch, &parts, raised, |pcr9| approve(&key, 0, epoch, pcr9))?;
    boot(
        6,
        &image,
        &[
            &format!("tpm-probe  holder: the epoch raised to {next}"),
            &format!("tpmd     slot 0: the epoch raised from {epoch} to {next}, as asked"),
            &refused,
            "tpmd     slot 0: not released: the TPM refused the approval at Epoch",
        ],
    )?;
    let (image, _) = approved_image(arch, &parts, raised, |pcr9| approve(&key, 0, next, pcr9))?;
    boot(
        7,
        &image,
        &[
            &format!("tpm-probe  holder: slot 0 holds an object, epoch {next}"),
            &format!(
                "tpm-probe  holder: slot 0 unsealed with its approval of epoch {next}, an earlier boot's seal, sha256 {secret}"
            ),
        ],
    )?;
    println!("{ROW}: PASSED");
    Ok(())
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

    /// The digest judge fails only on the program's line naming the holder's digest.
    #[test]
    fn the_digest_judge_fails_on_the_holders_secret_alone() {
        let holder = "tpm-probe  holder: slot 0 sealed 32 random bytes, sha256 0123456789abcdef..";
        let lines = |program: &str| vec![holder.to_owned(), program.to_owned()];
        assert!(
            judge_digest(&lines(
                "tpm-r2-unseal: slot 0 unsealed, sha256 0123456789abcdef"
            ))
            .is_err()
        );
        assert!(
            judge_digest(&lines(
                "tpm-r2-unseal: slot 0 unsealed, sha256 fedcba9876543210"
            ))
            .is_ok()
        );
        assert!(judge_digest(&lines("tpm-r2-unseal: refused: no node")).is_ok());
    }

    /// `tpm-r2-unseal` is refused in an image that is not `test-tpm-r2`'s, by its path or by
    /// its line under another name; a file that is neither passes (ledger 12038 A3).
    #[test]
    fn the_unseal_program_is_refused_outside_its_row() {
        let file = |path: &str, bytes: &[u8]| crate::ports::File {
            path: path.to_owned(),
            mode: 0o755,
            content: crate::ports::Content::Bytes(bytes.to_vec()),
        };
        let mut marked = b"\x7fELF...".to_vec();
        marked.extend_from_slice(UNSEAL_SAID.as_bytes());
        assert!(
            !UNSEAL_ASKED.load(Ordering::Relaxed),
            "no test sets the allowance"
        );
        assert!(refuse_unseal_program(&[file(UNSEAL_PATH, b"x")]).is_err());
        assert!(refuse_unseal_program(&[file("bin/other", &marked)]).is_err());
        assert!(refuse_unseal_program(&[file("bin/other", b"\x7fELF")]).is_ok());
    }

    /// B2 (ledger 12038, 12057 C3): the landed tree's `R2_PASSTHROUGH` is false, so a tree
    /// with the control's plant fails `check` and cannot land.
    #[test]
    fn the_landed_r2_passthrough_is_false() {
        let path = paths::workspace_root()
            .join(crate::workspace::KERNEL_PARTS_PLACE)
            .join("personality/linux/src/fs/tpm_test.rs");
        let text = std::fs::read_to_string(&path).expect("tpm_test.rs reads");
        let set: Vec<&str> = text
            .lines()
            .filter(|line| line.contains("const R2_PASSTHROUGH: bool"))
            .collect();
        assert_eq!(
            set,
            ["pub const R2_PASSTHROUGH: bool = false;"],
            "R2's pass-through control's plant is in this tree: it may never land"
        );
    }
}
