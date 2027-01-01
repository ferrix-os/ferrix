//! `waitchain` (`docs/WAIT-CHAIN.md`): `/bin/waitchain`, built for an
//! architecture and carried by the images a person logs in to, and
//! `test-waitchain`.
//!
//! The test's program is `src/tests/waitchain/`, booted as init. It starts
//! programs that are deadlocked beside ones that only look it, and requires
//! the library `waitchain` is made of to tell them apart from `/proc`: two
//! threads that want each other's lock, two processes that read from each
//! other and a parent waiting for a deadlocked child are stuck, by the
//! processes that are in the knot; a worker with nothing to do, two processes
//! that pass a byte to and fro and a reader whose writer waits for a child
//! that computes are not.
//!
//! Then two negative controls: a deadlock somebody outside could still end --
//! the parent keeps the pipes, or a third thread only sleeps -- must not be
//! called one, so each must fail its step.

use std::path::PathBuf;

use crate::args::Args;
use crate::paths::{self, Arch};
use crate::ports::{Content, File};
use crate::sem::{boot, build_test, says, status};
use crate::{Error, Result, zinc};

/// The workspace.
const DIR: &str = "src/user/system/linux/waitchain";

/// Where the program goes.
const PROGRAM: &str = "bin/waitchain";

/// Build `waitchain` for `arch`, or `None` where there is no musl target.
fn build(arch: Arch) -> Result<Option<PathBuf>> {
    let Some(target) = zinc::target(arch) else {
        println!("  waitchain is not built for {arch} yet");
        return Ok(None);
    };
    let target_dir = paths::target_dir().join("waitchain");
    let program = target_dir.join(target).join("release").join("waitchain");
    crate::builds::Build::guest(
        arch,
        format!("cargo build (waitchain) --target {target}"),
        paths::workspace_root().join(DIR),
    )
    .args(["build", "--release", "--target", target])
    .env("CARGO_TARGET_DIR", &target_dir)
    // As dmesg's: RUSTFLAGS replaces the flags every config file up the tree
    // would merge, and rust-lld is the whole toolchain with the musl targets'
    // own C runtime.
    .env("RUSTFLAGS", zinc::RUSTFLAGS)
    .env(&crate::apps::linker_variable(target), "rust-lld")
    .output(&program)
    .run()?;
    Ok(Some(program))
}

/// What an image carries to ask what a program waits for: `/bin/waitchain`.
///
/// # Errors
///
/// A build that fails.
pub(crate) fn carried(arch: Arch) -> Result<Vec<File>> {
    let Some(program) = build(arch)? else {
        return Ok(Vec::new());
    };
    let bytes = std::fs::read(&program)
        .map_err(|error| Error::new(format!("reading {}: {error}", program.display())))?;
    Ok(vec![File {
        path: PROGRAM.to_owned(),
        mode: 0o755,
        content: Content::Bytes(bytes),
    }])
}

/// The lines a working run prints, in order.
const STEPS: &[&str] = &[
    "waitchain: locks ok",
    "waitchain: pipes ok",
    "waitchain: parent ok",
    "waitchain: idle ok",
    "waitchain: turns ok",
    "waitchain: chain ok",
    "waitchain: all ok",
];

/// Each negative control: the feature it is built with, and the start of the
/// line it must fail with.
const NEGATIVE: &[(&str, &str)] = &[
    ("negative-held", "waitchain: FAILED pipes: not stuck"),
    ("negative-free", "waitchain: FAILED locks: not stuck"),
];

/// Whether the kernel this run boots shows what call a thread is blocked in:
/// ring 0's does on x86-64 alone, a user kernel's `linuxd` everywhere
/// (`docs/DEBUG.md` §1.1).
fn calls_are_shown(arch: Arch) -> Result<bool> {
    let user = crate::flags::this_run()?.value("personality") == Some("user");
    Ok(user || arch == Arch::X86_64)
}

/// The test on every architecture asked for; a failure if it could run on
/// none of them, which is no pass.
pub(crate) fn test_waitchain(args: &Args) -> Result<()> {
    let mut ran = false;
    for arch in args.arches()? {
        if !calls_are_shown(arch)? {
            println!(
                "  {arch}: NOT RUN: this kernel does not show a blocked thread's call there \
                 (docs/DEBUG.md §1.1); --kernel-profile fast does"
            );
            continue;
        }
        ran = true;
        let log = paths::build_dir(arch).join("serial.log");
        // Every build before the first boot, as `test-procfs`.
        let program = build_test("waitchain", arch, None, args.i686)?;
        let negatives = NEGATIVE
            .iter()
            .map(|&(feature, failure)| {
                let program = build_test("waitchain", arch, Some(feature), args.i686)?;
                Ok((feature, failure, program))
            })
            .collect::<Result<Vec<_>>>()?;

        let lines = boot(arch, &program, args)?;
        let mut remaining = lines.iter();
        for want in STEPS {
            if !remaining.any(|line| says(line, want)) {
                let failed = lines
                    .iter()
                    .find(|line| line.contains("waitchain: FAILED"))
                    .map_or(String::new(), |line| format!("; it said `{}`", line.trim()));
                return Err(Error::new(format!(
                    "{arch}: the wait-chain test did not print `{want}` in order{failed}.\n  \
                     Serial output is in {}",
                    log.display()
                )));
            }
        }
        if status(&lines) != Some(0) {
            return Err(Error::new(format!(
                "{arch}: the wait-chain test did not exit with 0.\n  Serial output is in {}",
                log.display()
            )));
        }
        println!(
            "  {arch}: deadlocks by lock, by pipe and through a child are told from an idle \
             worker, a turn passed to and fro and a wait for work"
        );

        for (feature, failure, negative) in &negatives {
            let lines = boot(arch, negative, args)?;
            let failed_there = lines.iter().any(|line| line.contains(failure));
            if !failed_there || status(&lines) != Some(1) {
                return Err(Error::new(format!(
                    "{arch}: the {feature} control should fail with `{failure}` and exit 1, \
                     and did not.\n  Serial output is in {}",
                    log.display()
                )));
            }
            println!("  {arch}: the {feature} control failed where it must");
        }
    }
    if !ran {
        return Err(Error::new(
            "test-waitchain ran on no architecture asked for: this kernel shows no blocked \
             thread's call there (docs/DEBUG.md §1.1); --kernel-profile fast does",
        ));
    }
    Ok(())
}
