//! `cargo xtask test-ninit` (`docs/microkernel/NINIT.md`): the native init in `linuxd`'s place,
//! which starts Linux and ends with what Linux ends with.
//!
//! Four boots. Linux runs and its init ends, with the archive whole and with a root kept in
//! memory, whose part of the archive is another (§3.7). Linux is given too little memory and
//! is the one that is killed for it, `ninit` living to say so (N6 of ledger 12935). And the
//! archive's Linux is no program: a start that fails is said and is the partition's end.

use std::path::Path;

use crate::first_processes::described;
use crate::paths::{self, Arch};
use crate::{Args, Error, Result, cargo, fat, initramfs, native, qemu};

/// What the busybox that is Linux's init says and does.
const SCRIPT: &str = r#"read up rest < /proc/uptime
echo "ninit-row: Linux runs, up $up s"
[ -e /sbin/linuxd ] && echo "ninit-row: linuxd is a file of the root" || echo "ninit-row: linuxd is no file of the root"
exit 7
"#;
/// The line of Linux's init.
const RUNS: &str = "ninit-row: Linux runs";
/// The kernel's line at the end of the machine's own partition.
const ENDED: &str = "  ninit    ended with";
/// Less than Linux comes up in, in MiB.
const STARVED: &str = "40";

/// One boot: what it is for, the kernel option it has, and the lines it has to say, in order.
struct Case {
    what: &'static str,
    option: Option<&'static str>,
    lines: &'static [&'static str],
    /// A line more it has to say, whatever its place.
    says: Option<&'static str>,
    never: &'static str,
}

/// An ordinary life, whatever the archive's shape.
const LIVES: &[&str] = &[
    "  ninit    started at",
    "ninit    linuxd started, ",
    // linuxd's two handles are its alone by then (L.object.324).
    "lift-calls 21 refusals held",
    "  linuxd   booted",
    RUNS,
    "  linuxd   init returned",
    "ninit    linuxd ended: ProcessStatus { state: 1, value: 0 }",
    "  ninit    ended with Some(0)",
];

/// Verifies: L.object.450
pub(crate) fn test_ninit(args: &Args) -> Result<()> {
    if crate::flags::this_run()?.value("personality") != Some("user") {
        return Err(Error::new("test-ninit is for --kernel-profile fast or max"));
    }
    let args = &Args {
        memory: if args.memory_given { args.memory } else { 1024 },
        ..args.clone()
    };
    let init = args
        .init
        .as_deref()
        .ok_or_else(|| Error::new("test-ninit runs busybox: --init"))?;
    for arch in args.arches()? {
        let loader = cargo::build_loader(arch, args.release)?;
        let busybox = crate::program_for(init, arch)?;
        let kernel = cargo::build_kernel_with_init(arch, args.release, &busybox, SCRIPT)?;
        let natives = native::build(arch, args.release)?;
        let boot = |natives: &[native::Built], ninit: &native::Built, case: &Case| {
            boot(
                arch,
                args,
                (&loader, &kernel, &busybox),
                natives,
                ninit,
                case,
            )
        };
        let ninit = native::build_one(arch, args.release, &paths::target_dir(), &native::NINIT)?;
        // What `ninit` reads from the archive is a file of the root made of all of it, and
        // none of a root in memory, whose unpack passes over it.
        const FILE: &str = "ninit-row: linuxd is a file of the root";
        const NO_FILE: &str = "ninit-row: linuxd is no file of the root";
        for (what, option, says, never) in [
            ("the archive whole", None, FILE, NO_FILE),
            ("a root in memory", Some("ferrix.root=tmpfs"), NO_FILE, FILE),
        ] {
            let case = Case {
                what,
                option,
                lines: LIVES,
                says: Some(says),
                never,
            };
            boot(&natives, &ninit, &case)?;
        }
        boot(
            &natives,
            &starving(arch, args)?,
            &Case {
                what: "Linux starved",
                option: None,
                lines: &[
                    "ninit    linuxd started, ",
                    "ninit    linuxd ended: ProcessStatus { state: 1, value: 137 }",
                    "  ninit    ended with Some(137)",
                ],
                says: None,
                never: RUNS,
            },
        )?;
        let mut none = natives.clone();
        none.iter_mut()
            .find(|built| built.name == "linuxd")
            .ok_or_else(|| Error::new("linuxd was not built"))?
            .bytes = b"this is no program".to_vec();
        boot(
            &none,
            &ninit,
            &Case {
                what: "no Linux to start",
                option: None,
                lines: &[
                    "ninit    linuxd was not started: it is no program",
                    "  ninit    ended with Some(3)",
                ],
                says: None,
                never: RUNS,
            },
        )?;
        println!(
            "{arch}: test-ninit: Linux runs under ninit, which ends with it, outlives its starving, and says what it could not start"
        );
    }
    Ok(())
}

/// `ninit` built to give Linux [`STARVED`] MiB.
fn starving(arch: Arch, args: &Args) -> Result<native::Built> {
    // SAFETY: xtask is one thread here; the variable is gone again before anything else is
    // built.
    unsafe { std::env::set_var(native::NINIT_LIMIT_HOOK, STARVED) };
    let built = native::build_one(arch, args.release, &paths::target_dir(), &native::NINIT);
    // SAFETY: as above.
    unsafe { std::env::remove_var(native::NINIT_LIMIT_HOOK) };
    built
}

fn boot(
    arch: Arch,
    args: &Args,
    (loader, kernel, busybox): (&Path, &cargo::Kernel, &Path),
    natives: &[native::Built],
    ninit: &native::Built,
    case: &Case,
) -> Result<()> {
    let root = paths::target_dir().join("ninit-image");
    crate::services::write_under(&root, "sbin/ninit", &ninit.bytes)?;
    let row = crate::services::MACHINE_ROW.replace("sbin/linuxd", "sbin/ninit");
    let mut carried = crate::shell::lift_carried(busybox)?;
    carried.push(described(&root, &row)?);
    carried.push(crate::ports::File {
        path: "sbin/ninit".to_owned(),
        mode: 0o755,
        content: crate::ports::Content::Bytes(ninit.bytes.clone()),
    });
    let mut args = args.clone();
    args.kernel_options
        .extend(case.option.map(ToOwned::to_owned));
    let options = crate::arch_cmdline(arch, &args);
    let natives: Vec<native::Built> = natives
        .iter()
        .filter(|built| built.name != "ninit")
        .cloned()
        .collect();
    let initramfs = initramfs::build(None, &natives, None, &carried)?;
    let image = fat::write_image_with(arch, loader, kernel, &initramfs, options.as_deref())?;
    let lines = qemu::watch_lines(arch, &image, kernel, &args, ENDED)?;
    let what = case.what;
    // An option that does not arrive makes this boot the one before it.
    if let Some(option) = case.option
        && !lines
            .iter()
            .any(|line| line.contains("  cmdline  ") && line.contains(option))
    {
        return Err(Error::new(format!(
            "{arch}: test-ninit, {what}: the kernel was not given {option}"
        )));
    }
    let mut said = lines.iter();
    for want in case.lines {
        if !said.any(|line| line.contains(want)) {
            return Err(Error::new(format!(
                "{arch}: test-ninit, {what}: `{want}` is missing or out of its order"
            )));
        }
    }
    if let Some(says) = case.says
        && !lines.iter().any(|line| line.contains(says))
    {
        return Err(Error::new(format!(
            "{arch}: test-ninit, {what}: `{says}` is missing"
        )));
    }
    if let Some(line) = lines.iter().find(|line| line.contains(case.never)) {
        return Err(Error::new(format!(
            "{arch}: test-ninit, {what}: {}",
            line.trim()
        )));
    }
    println!("  {arch}: {what}: as it should be");
    Ok(())
}
