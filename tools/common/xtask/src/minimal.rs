//! `build --minimal` and `test-minimal`: the least system that starts, and
//! the row that boots it in 16 MiB (`docs/SMALL-MEMORY.md`).
//!
//! `--minimal` stands for `--release --small --strip-kernel` and
//! `ferrix.root=tmpfs`, and [`archive`] cuts what the image carries to the
//! programs that bring `multi-user.target` up. There is no shell in it: it is
//! the system alone, to measure what the system alone needs and to add to.
//!
//! OVMF does not start in much under 40 MiB, so on x86-64 the image is also
//! written as an ISO for a BIOS machine, through GRUB and the loader in
//! `src/boot/common/bios`. That needs GRUB's `i386-pc` modules, which
//! `GRUB_PC_DIR` names where they are not installed, and `xorriso`.
//!
//! `test-minimal` boots that ISO twice on one processor: at [`LEAST`] MiB,
//! where it has to reach `multi-user.target` with no program ended for want of
//! memory, and at [`REFUSED`], where the kernel has to refuse the machine by
//! name rather than fail part of the way.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::args::Args;
use crate::paths::{self, Arch};
use crate::qemu::{self, PANIC_MARKER};
use crate::task::Task;
use crate::{Error, Result, disk_root, fat, initramfs, native};

/// This module's `cargo xtask` commands (`crate::task`).
pub(crate) const TASKS: &[Task] = &[Task {
    name: "test-minimal",
    help_at: 503,
    help: &[
        "test-minimal  Build --minimal and boot it through a BIOS loader: multi-user.target in 16 MiB, a",
        "              refusal by name in 12; wants --kernel-profile max --set checks=off (docs/SMALL-MEMORY.md)",
    ],
    run: |_, args| test_minimal(args),
}];

/// The programs of `/sbin` a minimal image carries: pid 1 and what it starts
/// on the way to `multi-user.target`, and what the kernel itself starts.
const PROGRAMS: [&str; 8] = [
    "btrfsd", "devmgr", "getty", "init", "linuxd", "memkeep", "memscrub", "partmgr",
];
/// The drivers it carries.
const DRIVERS: [&str; 3] = ["blk", "devmgr-events", "power"];

/// The memory `test-minimal` requires the image to start in, in MiB.
const LEAST: u32 = 16;
/// The memory it requires the kernel to refuse, in MiB.
const REFUSED: u32 = 12;
/// What pid 1 prints once the system is up.
const UP: &str = "multi-user.target: active";
/// How the kernel's refusal of a machine starts.
const TOO_SMALL: &str = "the machine is too small for kernel_memory=retyped";
/// How the line of a program ended for want of memory starts.
const ENDED: &str = "  oom      pid ";
/// Where Ubuntu's `grub-pc-bin` puts GRUB's modules for a BIOS.
const GRUB_MODULES: &str = "/usr/lib/grub/i386-pc";

/// Set the switches `--minimal` stands for.
pub(crate) fn imply(args: &mut Args) {
    args.minimal = true;
    args.release = true;
    args.small = true;
    args.strip_kernel = true;
    // Whoever names a root has it.
    if !args
        .kernel_options
        .iter()
        .any(|option| option.starts_with("ferrix.root="))
    {
        args.kernel_options.push("ferrix.root=tmpfs".to_owned());
    }
}

/// `system` cut to what a minimal image carries.
///
/// # Errors
///
/// An archive that does not parse, or one without a program this keeps: a
/// renamed one would otherwise leave the image unable to start.
pub(crate) fn archive(system: &[u8]) -> Result<Vec<u8>> {
    let below = |name: &str, directory: &str| {
        name.strip_prefix(directory)
            .and_then(|rest| rest.strip_prefix('/'))
            .map(str::to_owned)
    };
    let small = initramfs::with_entries_kept(&disk_root::boot_archive(system)?, |name| {
        if let Some(program) = below(name, native::DIRECTORY) {
            PROGRAMS.contains(&program.as_str())
        } else if let Some(driver) = below(name, native::DRIVERS) {
            driver == native::MANIFEST || DRIVERS.contains(&driver.as_str())
        } else {
            true
        }
    })?;
    let manifest = format!("{}/{}", native::DRIVERS, native::MANIFEST);
    let small = initramfs::with_files_changed(&small, |name, bytes| {
        Ok((name == manifest).then(|| {
            String::from_utf8_lossy(bytes)
                .lines()
                .filter(|line| DRIVERS.contains(line))
                .flat_map(|line| [line, "\n"])
                .collect::<String>()
                .into_bytes()
        }))
    })?;
    let entries = initramfs::entries(&small)
        .ok_or_else(|| Error::new("--minimal: the archive cut does not read back"))?;
    let wanted = PROGRAMS
        .iter()
        .map(|program| format!("{}/{program}", native::DIRECTORY))
        .chain(
            DRIVERS
                .iter()
                .map(|driver| format!("{}/{driver}", native::DRIVERS)),
        );
    for path in wanted {
        if !entries.iter().any(|entry| entry.name == path) {
            return Err(Error::new(format!(
                "--minimal: the system has no {path}, which a minimal image starts from"
            )));
        }
    }
    Ok(small)
}

/// Write the image of `system` cut by [`archive`] with `write_image`, and on
/// x86-64 the ISO for a BIOS machine beside it, whose loader hands the kernel
/// `cmdline`.
pub(crate) fn write(
    arch: Arch,
    system: &[u8],
    cmdline: &str,
    write_image: impl Fn(&[u8]) -> Result<PathBuf>,
) -> Result<PathBuf> {
    let small = archive(system)?;
    fat::keep_parts(true);
    let image = write_image(&small);
    fat::keep_parts(false);
    let image = image?;
    let carried = std::fs::metadata(fat::parts_dir(arch).join("INITRD.IMG"))?.len();
    println!(
        "  minimal: an initramfs of {} KiB, not {} KiB",
        carried.div_ceil(1024),
        fat::carried_programs(arch, system)?.len().div_ceil(1024)
    );
    if arch == Arch::X86_64 {
        match write_iso(cmdline) {
            Ok(iso) => println!("  minimal: {} starts on a BIOS machine", iso.display()),
            Err(why) => println!("  minimal: no ISO for a BIOS machine: {why}"),
        }
    }
    Ok(image)
}

/// Where the ISO goes.
fn iso_path() -> PathBuf {
    paths::build_dir(Arch::X86_64).join("ferrix-minimal.iso")
}

/// Make the ISO of the parts the last image left, with GRUB and
/// `src/boot/common/bios`.
fn write_iso(cmdline: &str) -> Result<PathBuf> {
    let iso = iso_path();
    // A build that fails below must not leave the last one's to be booted.
    if iso.exists() {
        std::fs::remove_file(&iso)?;
    }
    let modules = grub_modules()?;
    let source = paths::workspace_root().join("src/boot/common/bios");
    let work = paths::build_dir(Arch::X86_64).join("minimal");
    let tree = work.join("iso");
    if work.exists() {
        std::fs::remove_dir_all(&work)?;
    }
    std::fs::create_dir_all(tree.join("boot/grub"))?;
    for part in ["KERNEL.ELF", "INITRD.IMG"] {
        let _ = std::fs::copy(fat::parts_dir(Arch::X86_64).join(part), work.join(part))?;
    }
    let entry = work.join("entry.o");
    finish(
        Command::new("as")
            .args(["--64", "-I"])
            .arg(&work)
            .arg(source.join("entry.S"))
            .arg("-o")
            .arg(&entry),
    )?;
    let loader = tree.join("boot/ferrix");
    let mut link = rustc();
    for library in ["kernel/paging", "platform/elf", "proto/bootinfo"] {
        let name = format!("ferrix_{}", library.rsplit('/').next().unwrap_or_default());
        finish(
            rustc()
                .args(["--crate-type", "rlib", "--crate-name", &name])
                .arg(format!("src/lib/{library}/src/lib.rs"))
                .arg("--out-dir")
                .arg(&work),
        )?;
        let built = work.join(format!("lib{name}.rlib"));
        let _ = link
            .arg("--extern")
            .arg(format!("{name}={}", built.display()));
    }
    finish(
        link.env("FERRIX_BIOS_CMDLINE", cmdline.trim())
            .arg(source.join("main.rs"))
            .arg(format!("-Clink-arg={}", entry.display()))
            .arg(format!("-Clink-arg=-T{}", source.join("bios.ld").display()))
            .args(["-C", "strip=debuginfo", "-o"])
            .arg(&loader),
    )?;
    std::fs::write(
        tree.join("boot/grub/grub.cfg"),
        "serial --unit=0 --speed=115200\nterminal_output serial\nmultiboot2 /boot/ferrix\nboot\n",
    )?;
    // The core image alone, with its modules in it: GRUB's own disc maker
    // carries every module and a second loader, 5 MiB more.
    finish(
        Command::new("grub-mkimage")
            .args(["-O", "i386-pc-eltorito", "-p", "/boot/grub", "-d"])
            .arg(&modules)
            .arg("-o")
            .arg(tree.join("boot/grub/core.img"))
            .args(["biosdisk", "iso9660", "serial", "multiboot2", "normal"]),
    )?;
    finish(
        Command::new("xorriso")
            .args(["-as", "mkisofs", "-quiet", "-R", "-b", "boot/grub/core.img"])
            .args(["-no-emul-boot", "-boot-load-size", "4", "-boot-info-table"])
            .arg("-o")
            .arg(&iso)
            .arg(&tree),
    )?;
    Ok(iso)
}

/// GRUB's modules for a BIOS: `GRUB_PC_DIR`'s, or the installed ones.
fn grub_modules() -> Result<PathBuf> {
    let modules =
        std::env::var_os("GRUB_PC_DIR").map_or_else(|| PathBuf::from(GRUB_MODULES), PathBuf::from);
    if modules.join("multiboot2.mod").is_file() {
        return Ok(modules);
    }
    Err(Error::new(format!(
        "{} has no GRUB modules for a BIOS: install grub-pc-bin, or name their directory with \
         GRUB_PC_DIR",
        modules.display()
    )))
}

/// The pinned compiler, as `tools/common/test/bios.sh` runs it for the loader.
fn rustc() -> Command {
    let mut rustc = Command::new("rustc");
    let _ = rustc
        .args(["--edition", "2024", "--target", "x86_64-unknown-none"])
        .args(["-C", "panic=abort", "-C", "opt-level=s"])
        .args(["-C", "relocation-model=static"]);
    rustc
}

/// Run `command` from the workspace's root to its end.
fn finish(command: &mut Command) -> Result<()> {
    let name = command.get_program().to_string_lossy().into_owned();
    let output = command
        .current_dir(paths::workspace_root())
        .stdin(Stdio::null())
        .output()
        .map_err(|error| Error::new(format!("running {name}: {error}")))?;
    if output.status.success() {
        return Ok(());
    }
    Err(Error::new(format!(
        "{name} failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    )))
}

/// `cargo xtask test-minimal`.
fn test_minimal(args: &Args) -> Result<()> {
    if args.single_arch()? != Arch::X86_64 {
        return Err(Error::new(
            "test-minimal boots x86_64: the loader that leaves the memory free is for a BIOS",
        ));
    }
    if args.kernel_profile.as_deref() != Some("max") {
        return Err(Error::new(
            "test-minimal is a row of `max`, whose kernel promises its memory at boot: give \
             --kernel-profile max",
        ));
    }
    let _ = crate::build_init_image(Arch::X86_64, args)?;
    let iso = iso_path();
    if !iso.is_file() {
        return Err(Error::new(
            "test-minimal boots the ISO, and the build above says why there is none",
        ));
    }
    let started = boot(&iso, LEAST, args)?;
    judge_start(&started).map_err(|why| {
        Error::new(format!(
            "in {LEAST} MiB: {why}\n  Serial output is in {}",
            log(LEAST).display()
        ))
    })?;
    println!("  test-minimal: {LEAST} MiB reached multi-user.target");
    let refused = boot(&iso, REFUSED, args)?;
    judge_refusal(&refused).map_err(|why| {
        Error::new(format!(
            "in {REFUSED} MiB: {why}\n  Serial output is in {}",
            log(REFUSED).display()
        ))
    })?;
    println!("  test-minimal: {REFUSED} MiB was refused by name");
    println!("  x86_64: test-minimal passed");
    Ok(())
}

/// Why `said` is not a boot that started everything, if it is not.
fn judge_start(said: &str) -> std::result::Result<(), String> {
    let line_with = |what: &str| said.lines().find(|line| line.contains(what));
    if let Some(line) = line_with(PANIC_MARKER).or_else(|| line_with(ENDED)) {
        return Err(line.trim().to_owned());
    }
    if line_with("kernel_memory=retyped").is_none() {
        return Err("the kernel's build line does not say kernel_memory=retyped".to_owned());
    }
    line_with(UP)
        .map(|_| ())
        .ok_or_else(|| format!("`{UP}` was not printed"))
}

/// Why `said` is not a machine refused by name, if it is not.
fn judge_refusal(said: &str) -> std::result::Result<(), String> {
    let panic = said.lines().find(|line| line.contains(PANIC_MARKER));
    match panic {
        Some(line) if line.contains(TOO_SMALL) => Ok(()),
        Some(line) => Err(format!("stopped, but not for its size: {}", line.trim())),
        None => Err("the kernel did not refuse the machine".to_owned()),
    }
}

/// Where a boot's serial output is kept.
fn log(memory: u32) -> PathBuf {
    paths::build_dir(Arch::X86_64).join(format!("minimal-{memory}.log"))
}

/// QEMU, ended when this goes.
struct Guest(Child);

impl Drop for Guest {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Boot `iso` with `memory` MiB until it is up, panics or the time is over.
/// What it printed.
fn boot(iso: &Path, memory: u32, args: &Args) -> Result<String> {
    let arch = Arch::X86_64;
    let binary = paths::which(arch.qemu_binary())
        .ok_or_else(|| Error::new(format!("{} is not on PATH", arch.qemu_binary())))?;
    let accelerator = qemu::accelerator(arch, &binary, args.accel.as_deref())?;
    println!(
        "  qemu: {arch} under {accelerator}, 1 processor, {memory} MiB, a BIOS (timeout {}s)",
        args.timeout
    );
    let log = log(memory);
    if log.exists() {
        std::fs::remove_file(&log)?;
    }
    let mut guest = Guest(
        Command::new(&binary)
            .args(qemu::accelerator_arguments(&accelerator, None)?)
            .args(["-machine", &qemu::x86_machine(&accelerator)])
            .args(["-cpu", &qemu::x86_cpu_for(&binary, &accelerator)])
            .args(["-m", &memory.to_string(), "-smp", "1"])
            .args(["-display", "none", "-vga", "none", "-monitor", "none"])
            .args(["-nic", "none", "-no-reboot", "-boot", "order=d"])
            .args(["-device", qemu::INTEL_IOMMU])
            .args([
                "-device",
                "virtio-rng-pci,disable-legacy=on,iommu_platform=on",
            ])
            .arg("-serial")
            .arg(format!("file:{}", log.display()))
            .arg("-cdrom")
            .arg(iso)
            .stdin(Stdio::null())
            .spawn()
            .map_err(|error| Error::new(format!("could not start QEMU: {error}")))?,
    );
    let deadline = Instant::now() + Duration::from_secs(args.timeout);
    let read = || {
        std::fs::read(&log)
            .map(|bytes| String::from_utf8_lossy(&bytes).replace('\r', ""))
            .unwrap_or_default()
    };
    loop {
        let ended = guest.0.try_wait()?.is_some();
        let said = read();
        if ended || said.contains(UP) || said.contains(PANIC_MARKER) || Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    // The rest of a report, or what goes wrong just after the start.
    std::thread::sleep(Duration::from_secs(2));
    drop(guest);
    let said = read();
    for line in said.lines().filter(|line| !line.trim().is_empty()) {
        println!("  {memory} MiB | {line}");
    }
    Ok(said)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A system with all this keeps, `more` beside it.
    fn system(more: &[(&str, u32, &[u8])]) -> Vec<u8> {
        let kept: Vec<String> = PROGRAMS
            .iter()
            .map(|name| format!("sbin/{name}"))
            .chain(DRIVERS.iter().map(|name| format!("lib/drivers/{name}")))
            .collect();
        let mut files: Vec<(&str, u32, &[u8])> = kept
            .iter()
            .map(|name| (name.as_str(), 0o755, &b"a program"[..]))
            .collect();
        files.extend_from_slice(more);
        initramfs::plain(
            &[
                ".",
                "dev",
                "etc",
                "etc/ferrix",
                "lib",
                "lib/drivers",
                "sbin",
            ],
            &files,
        )
        .unwrap()
    }

    #[test]
    fn a_minimal_archive_drops_what_does_not_start_the_system() {
        let small = archive(&system(&[
            ("lib/drivers/MANIFEST", 0o644, b"ahci\nblk\npower\n"),
            ("lib/drivers/ahci", 0o755, b"a driver"),
            ("sbin/lode", 0o755, b"a program"),
            ("etc/ferrix/partitions", 0o644, b"rows"),
            ("etc/passwd", 0o644, b"root"),
        ]))
        .unwrap();
        let entries = initramfs::entries(&small).unwrap();
        let find = |name: &str| entries.iter().find(|entry| entry.name == name);
        for gone in ["lib/drivers/ahci", "sbin/lode", "etc/passwd"] {
            assert!(find(gone).is_none(), "{gone} is still there");
        }
        for kept in ["sbin/linuxd", "lib/drivers/blk", "etc/ferrix/partitions"] {
            assert!(find(kept).is_some(), "{kept} is gone");
        }
        let manifest = find("lib/drivers/MANIFEST").unwrap();
        assert_eq!(manifest.data, b"blk\npower\n");
    }

    #[test]
    fn a_system_without_a_program_it_starts_from_is_refused() {
        let whole = system(&[]);
        let without = initramfs::with_entries_kept(&whole, |name| name != "sbin/partmgr").unwrap();
        assert!(archive(&whole).is_ok());
        assert!(archive(&without).is_err());
    }

    #[test]
    fn a_start_is_judged_by_its_whole_log() {
        let good = "  build    kernel_memory=retyped\n  init     multi-user.target: active\n";
        assert!(judge_start(good).is_ok());
        assert!(judge_start("  build    kernel_memory=retyped\n").is_err());
        assert!(judge_start("  init     multi-user.target: active\n").is_err());
        assert!(judge_start(&format!("{good}  oom      pid 7 killed\n")).is_err());
        assert!(judge_start(&format!("{good}{PANIC_MARKER} late\n")).is_err());
    }

    #[test]
    fn a_refusal_names_the_size() {
        assert!(judge_refusal(&format!("{PANIC_MARKER} {TOO_SMALL}: 1 frame\n")).is_ok());
        assert!(judge_refusal(&format!("{PANIC_MARKER} a page fault\n")).is_err());
        assert!(judge_refusal("  init     multi-user.target: active\n").is_err());
    }
}
