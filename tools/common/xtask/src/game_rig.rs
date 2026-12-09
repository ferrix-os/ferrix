//! `test-game-rig`: stage 24's R3 on Ferrix, the half that needs no card
//! (`docs/GAME-PATH.md` §2.4 and §8.1).
//!
//! The rig's load, its sleep and wake-up program and its clock are judged
//! on the machine Ferrix runs on under KVM: the same `tools/common/game/`
//! files the Linux guest runs (`linux-guest.sh`), here carried in the
//! initramfs, with the rustc volume `test-rustc` attaches for the compiler
//! the load runs. The kernel's `clock` line must name the invariant TSC,
//! which `qemu::x86_cpu` asks for with `+invtsc` under KVM; and while the load
//! runs, `rig busy` must find every processor at least [`BUSY`] percent
//! busy; and the launch timer must see a stand-in's first swap its 100 ms
//! after its constructor. The overshoot of a timed sleep, idle and under the load, is
//! printed and not judged: its bound is G2's (§8.3), not the rig's.
//!
//! The launch timer keeps its stand-in (`rig fake-game`) here, because this
//! boot is the console's: there is no X server to swap to, and the rustc
//! volume holds no Mesa. M6 on the real recorder and the paced client,
//! `framegl` under `libframerec.so`, is timed where both run, on
//! `test-frames`' desktop (`crate::compositor::frames`); `measure.sh` runs
//! it on any guest that names it in `RIG_GAME`.
//!
//! The controls (`docs/GAME-PATH.md` §12 records both runs):
//! [`qemu::x86_cpu`] without `+invtsc` makes the clock the TSC as KVM's
//! paravirtual clock vouches for it, and fails the clock check; and `load.sh` edited
//! to start no compile loop leaves the processors idle and fails the busy
//! check.

use crate::args::Args;
use crate::paths::Arch;
use crate::task::Task;
use crate::{Error, Result, cargo, fat, initramfs, native, ports, qemu, rustc, shell, zinc};
use std::process::Command;

/// This module's own `cargo xtask` command (`crate::task`); `test-game-rig`'s is
/// `crate::rustc`'s, since it boots the rustc volume.
pub(crate) const TASKS: &[Task] = &[Task {
    name: "test-game-memory",
    help_at: 655,
    help: &[
        "test-game-memory  A game's working set: first `rig spawn` starts 1000 processes of 8 threads each that",
        "              end with their threads asleep (8000 threads, a launcher's churn), then `rig take` maps 8960 MiB",
        "              (Endfield's on the N150 under present) 16 MiB at a time, writes and reads back every page, on a",
        "              16 GiB machine (x86_64; --memory, FERRIX_GAME_MIB to change them)",
    ],
    run: |_, args| test_game_memory(args),
}];

/// What `test-game-memory` takes unless `FERRIX_GAME_MIB` says otherwise:
/// Endfield's working set on the N150 under `present`, about 8.75 GiB of a
/// 16 GiB box, as the Endfield effort's brief gives it (2026-12-09).
const GAME_MIB: u64 = 8960;

/// `test-game-memory`'s machine unless `--memory` says otherwise: the N150's
/// 16 GiB.
const GAME_MEMORY: u32 = 16384;

/// How long `test-game-memory` waits unless `--timeout` says otherwise.
const GAME_TIMEOUT: u64 = 600;

/// The churn before the take: processes, how many at once, and each one's threads,
/// which it ends with asleep. 8000 threads in all, past linuxd's 4096 handles: a
/// thread's handle that is never given back fills them, and from then on every start
/// under a user kernel is refused, `EAGAIN`, as Steam's client did on the N150
/// (2026-12-09).
const CHURN: (u32, u32, u32) = (1000, 10, 8);

/// The status the script exits with when `rig take` succeeded, and when it
/// did not.
const TAKEN: &str = "16";
const NOT_TAKEN: &str = "17";

/// The script the shell runs: `measure.sh`, as the Linux guest runs it,
/// with the compiler on the volume and the writer's file on its disk.
const SCRIPT: &str = r#"export PATH=/data/rust/bin:/bin
export RIG=/bin/rig
export RIG_RUSTC=/data/rust/bin/rustc
export RIG_HERE=/usr/share/game
export RIG_CRATE=/usr/share/game/load-crate.rs
export RIG_WORK=/tmp/rig-load
export RIG_DISK=/data
export RIG_WRITE_MIB=256
sh /usr/share/game/measure.sh 30 || exit $?
exit 16
"#;

/// How the kernel's `clock` line starts when the processor itself reports
/// an invariant TSC (`arch/x86_64/clock.rs`, row 1). Without invtsc under
/// KVM the counter is still the TSC, "vouched for and rated by KVM's
/// paravirtual clock", which is not what the rig's guests are defined with.
const INVARIANT: &str = "TSC, calibrated against the HPET";

/// The status the script exits with when `measure.sh` got to its end.
const STATUS: &str = "16";

/// The lowest busy share any processor may show under the load, in
/// percent. Short of 100 by the time a compile loop spends between two
/// compiler runs, the next one's exec and load: in a ten-second window a
/// processor whose loop restarts once shows 98 to 99.9 (on Ferrix
/// 2026-10-14, 97.9 to 99.9; on the Linux guest 99.5 to 100). Without the
/// compile loops it is about 22.
const BUSY: f64 = 97.0;

/// The files `tools/common/game/` gives the guest, and where.
const CARRIED: &[(&str, &str)] = &[
    ("usr/share/game/load.sh", "load.sh"),
    ("usr/share/game/measure.sh", "measure.sh"),
    ("usr/share/game/load-crate.rs", "load-crate.rs"),
];

/// Guest memory unless `--memory` says otherwise: four compilers at about
/// 300 MiB each, with room above the holder's 80 percent.
const MEMORY: u32 = 8192;

/// Processors unless `--smp` says otherwise.
const SMP: u32 = 4;

/// Seconds to wait unless `--timeout` says otherwise.
const TIMEOUT: u64 = 900;

/// `tools/common/game/rig.c`, built static with the host's compiler: the
/// binary the Linux guest runs too, and `test-frames`' launch timer.
pub(crate) fn build_rig() -> Result<Vec<u8>> {
    let source = crate::paths::workspace_root().join("tools/common/game/rig.c");
    let dir = crate::paths::build_dir(Arch::X86_64);
    std::fs::create_dir_all(&dir)
        .map_err(|error| Error::new(format!("making {}: {error}", dir.display())))?;
    let out = dir.join("rig");
    let built = Command::new("cc")
        .args(["-O2", "-Wall", "-Wextra", "-Werror", "-static", "-o"])
        .arg(&out)
        .arg(&source)
        .status()
        .map_err(|error| Error::new(format!("running cc: {error}")))?;
    if !built.success() {
        return Err(Error::new(format!(
            "building {} failed ({built}); it needs the host's static libc",
            source.display()
        )));
    }
    std::fs::read(&out).map_err(|error| Error::new(format!("reading {}: {error}", out.display())))
}

/// The script of `test-game-memory`: the churn, the take, then the shell's own status.
fn game_script(mib: u64) -> String {
    let (count, live, threads) = CHURN;
    format!(
        "if /bin/rig spawn {count} {live} 0 {threads} && /bin/rig take {mib}; then exit {TAKEN}; \
         else exit {NOT_TAKEN}; fi\n"
    )
}

/// The line `rig spawn` ends with when every one of the churn's processes started
/// and ended as it should.
fn churned() -> String {
    format!(
        "spawn: {} started, 0 exec refused, 0 ended otherwise",
        CHURN.0
    )
}

/// `test-game-memory`: boot a shell whose script runs `rig take`, under whatever
/// profile the arguments name, and require every page taken, written and read
/// back, and the shell to say so.
///
/// # Errors
///
/// When the image cannot be built, the boot fails, or the take does not end
/// with every page read back.
pub(crate) fn test_game_memory(args: &Args) -> Result<()> {
    let arch = Arch::X86_64;
    if args.arches()?.iter().any(|&asked| asked != arch) {
        return Err(Error::new(
            "test-game-memory runs on x86-64 only: rig is built with the host's compiler",
        ));
    }
    let mib = match std::env::var("FERRIX_GAME_MIB") {
        Ok(given) => given
            .parse::<u64>()
            .ok()
            .filter(|&mib| mib > 0)
            .ok_or_else(|| Error::new(format!("FERRIX_GAME_MIB={given}: not a size in MiB")))?,
        Err(_) => GAME_MIB,
    };
    let mut args = args.clone();
    if !args.memory_given {
        args.memory = GAME_MEMORY;
    }
    if !args.timeout_given {
        args.timeout = GAME_TIMEOUT;
    }
    let shell =
        zinc::built(arch)?.ok_or_else(|| Error::new("zinc could not be built for x86-64"))?;
    let loader = cargo::build_loader(arch, args.release)?;
    let kernel = cargo::build_kernel_with_init(arch, args.release, &shell, &game_script(mib))?;
    let natives = native::build(arch, args.release)?;
    let rig = ports::File {
        path: "bin/rig".to_owned(),
        mode: 0o755,
        content: ports::Content::Bytes(build_rig()?),
    };
    let archive = initramfs::build(None, &natives, None, &[rig])?;
    let image = fat::write_image_with(arch, &loader, &kernel, &archive, None)?;
    println!(
        "  {arch}: a game's working set, {mib} MiB, on {} MiB (timeout {}s)",
        args.memory, args.timeout
    );
    let lines = qemu::watch_then(arch, &image, &kernel, &args, shell::EXITED, |_| Ok(()))?;
    judge_take(arch, mib, &lines)
}

/// Whether `rig take` held all of `mib` (rounded up to its 16 MiB chunks) with
/// every page read back, and the shell exited with [`TAKEN`].
fn judge_take(arch: Arch, mib: u64, lines: &[String]) -> Result<()> {
    for line in lines.iter().map(|line| line.trim()) {
        let progress = line.ends_with(" MiB written") || line.contains(" live, MemAvailable ");
        if (line.starts_with("take: ") || line.starts_with("spawn: ")) && !progress {
            println!("  {arch}: {line}");
        }
    }
    let churn = churned();
    if !lines.iter().any(|line| line.trim() == churn) {
        let last = lines
            .iter()
            .rev()
            .find(|line| line.trim().starts_with("spawn: "))
            .map_or("no line of rig spawn's", |line| line.trim());
        return Err(Error::new(format!(
            "{arch}: the churn's {} processes did not all start and end; last: {last}",
            CHURN.0
        )));
    }
    let held = mib.div_ceil(16) * 16;
    let whole = format!("take: {held} MiB held, every page written and read back, 0 wrong");
    let exited = lines
        .iter()
        .find_map(|line| line.trim().strip_prefix(shell::EXITED))
        .map(str::trim);
    if !lines.iter().any(|line| line.trim() == whole) {
        let last = lines
            .iter()
            .rev()
            .find(|line| line.trim().starts_with("take: "))
            .map_or("no line of rig's", |line| line.trim());
        return Err(Error::new(format!(
            "{arch}: the game's {held} MiB were not all held and read back; last: {last}"
        )));
    }
    if exited != Some(TAKEN) {
        return Err(Error::new(format!(
            "{arch}: the shell did not exit with {TAKEN} after the take (exited with {})",
            exited.unwrap_or("nothing")
        )));
    }
    println!(
        "  {arch}: test-game-memory passed: {} processes of {} threads started and ended, {held} MiB held, written and read back",
        CHURN.0, CHURN.2
    );
    Ok(())
}

/// The rig's binary and scripts, and the links the compiler needs.
fn files() -> Result<Vec<ports::File>> {
    let dir = crate::paths::workspace_root().join("tools/common/game");
    let mut files = rustc::files(rustc::LINKS);
    files.push(ports::File {
        path: "bin/rig".to_owned(),
        mode: 0o755,
        content: ports::Content::Bytes(build_rig()?),
    });
    for (path, name) in CARRIED {
        let from = dir.join(name);
        let bytes = std::fs::read(&from)
            .map_err(|error| Error::new(format!("reading {}: {error}", from.display())))?;
        files.push(ports::File {
            path: (*path).to_owned(),
            mode: 0o755,
            content: ports::Content::Bytes(bytes),
        });
    }
    Ok(files)
}

/// Boot the rig's load on Ferrix and judge the clock and every processor.
///
/// # Errors
///
/// When `--init` (a static busybox) or the volume is missing, the image
/// cannot be built, the boot fails, or either check fails.
pub(crate) fn test_game_rig(args: &Args) -> Result<()> {
    let arch = Arch::X86_64;
    if args.arches()?.iter().any(|&asked| asked != arch) {
        return Err(Error::new(
            "test-game-rig runs on x86-64 only: the volume holds x86-64 binaries",
        ));
    }
    let init = args.init.as_deref().ok_or_else(|| {
        Error::new("test-game-rig needs --init PATH, a static busybox: the scripts run its applets")
    })?;
    let mut args = args.clone();
    args.data_image = Some(rustc::volume()?);
    if !args.memory_given {
        args.memory = MEMORY;
    }
    if !args.smp_given {
        args.smp = SMP;
    }
    if !args.timeout_given {
        args.timeout = TIMEOUT;
    }
    let busybox = crate::program_for(init, arch)?;
    let shell =
        zinc::built(arch)?.ok_or_else(|| Error::new("zinc could not be built for x86-64"))?;
    let loader = cargo::build_loader(arch, args.release)?;
    let kernel = cargo::build_kernel_with_init(arch, args.release, &shell, SCRIPT)?;
    let natives = native::build(arch, args.release)?;
    let bytes = std::fs::read(&shell)
        .map_err(|error| Error::new(format!("reading {}: {error}", shell.display())))?;
    let archive = initramfs::build(Some(&busybox), &natives, Some(&bytes), &files()?)?;
    let image = fat::write_image_with(arch, &loader, &kernel, &archive, None)?;
    println!(
        "  {arch}: the rig's load on {} processors and {} MiB (timeout {}s)",
        args.smp, args.memory, args.timeout
    );
    let lines = qemu::watch_then(arch, &image, &kernel, &args, shell::EXITED, |_| Ok(()))?;
    judge(arch, args.smp, &lines)
}

/// The kernel's `clock` line: the counter it chose.
fn clock_line(lines: &[String]) -> Option<&str> {
    lines.iter().find_map(|line| {
        let rest = line.trim_start().strip_prefix("clock    ")?;
        (rest.contains(" at ") && !rest.contains("seconds since")).then_some(rest)
    })
}

/// `rig busy`'s summary: how many processors, and the lowest share.
fn busy(lines: &[String]) -> Option<(u32, f64)> {
    lines.iter().find_map(|line| {
        let rest = line.trim().strip_prefix("busy: ")?;
        let (count, rest) = rest.split_once(" processors over ")?;
        let lowest = rest.split_once(", lowest ")?.1.split_once('%')?.0;
        Some((count.parse().ok()?, lowest.parse().ok()?))
    })
}

/// One `rig launch` line, `launch: constructor +<ms> ms, first swap
/// returned +<ms> ms`: the constructor's and the first swap's time after
/// the exec, in milliseconds.
pub(crate) fn launch_line(line: &str) -> Option<(f64, f64)> {
    let rest = line.trim().strip_prefix("launch: constructor +")?;
    let (constructor, rest) = rest.split_once(" ms, first swap returned +")?;
    let swap = rest.strip_suffix(" ms")?;
    Some((constructor.parse().ok()?, swap.parse().ok()?))
}

/// The launch timer's first line.
fn launch(lines: &[String]) -> Option<(f64, f64)> {
    lines.iter().find_map(|line| launch_line(line))
}

/// Whether the launch timer saw the stand-in's first swap its 100 ms after
/// its constructor, give or take what a loaded machine adds.
fn launch_timed(lines: &[String]) -> bool {
    launch(lines).is_some_and(|(constructor, swap)| (100.0..150.0).contains(&(swap - constructor)))
}

/// Whether the clock is the TSC, the script ran to its end, and every
/// processor was busy under the load; the rig's figures printed either way.
fn judge(arch: Arch, smp: u32, lines: &[String]) -> Result<()> {
    for line in lines.iter().map(|line| line.trim()) {
        let shown = [
            "wake: ",
            "busy: ",
            "hold: ",
            "write: ",
            "load: ",
            "compile: ",
            "launch: ",
        ];
        if shown.iter().any(|prefix| line.starts_with(prefix)) {
            println!("  {arch}: {line}");
        }
    }
    let clock = clock_line(lines).unwrap_or("missing");
    println!("  {arch}: the clock line: {clock}");
    let exited = lines
        .iter()
        .find_map(|line| line.trim().strip_prefix(shell::EXITED))
        .map(str::trim);
    if !clock.starts_with(INVARIANT) {
        return Err(Error::new(format!(
            "{arch}: the clock is not the invariant TSC: `{clock}`"
        )));
    }
    if exited != Some(STATUS) {
        return Err(Error::new(format!(
            "{arch}: measure.sh did not get to its end (the shell exited with {})",
            exited.unwrap_or("nothing")
        )));
    }
    if !launch_timed(lines) {
        return Err(Error::new(format!(
            "{arch}: the launch timer did not see the stand-in's swap 100 ms after its constructor"
        )));
    }
    match busy(lines) {
        Some((count, lowest)) if count == smp && lowest >= BUSY => {
            println!(
                "  {arch}: the load held all {count} processors, the least busy at {lowest}% \
                 (at least {BUSY}%), and the clock is the TSC"
            );
            Ok(())
        }
        Some((count, lowest)) => Err(Error::new(format!(
            "{arch}: under the load {count} of {smp} processors were counted and the least \
             busy was at {lowest}%, under {BUSY}%"
        ))),
        None => Err(Error::new(format!("{arch}: `rig busy` printed no summary"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str) -> Vec<String> {
        text.lines().map(str::to_owned).collect()
    }

    #[test]
    fn the_clock_line_is_found_and_the_epoch_line_is_not() {
        let seen = lines(
            "  clock    1789246016 seconds since the epoch, from firmware's clock\n\
             \x20 clock    TSC, calibrated against the HPET at 4400.000 MHz",
        );
        assert_eq!(
            clock_line(&seen),
            Some("TSC, calibrated against the HPET at 4400.000 MHz")
        );
        assert_eq!(
            clock_line(&lines("  clock    HPET at 100.000 MHz")),
            Some("HPET at 100.000 MHz")
        );
    }

    #[test]
    fn a_take_is_judged_by_its_last_line_and_the_shells_status() {
        let whole = lines(
            "spawn: 1000 started, 0 exec refused, 0 ended otherwise\n\
             take: 8960 MiB held, every page written and read back, 0 wrong\n\
             init     the shell exited with 16",
        );
        assert!(judge_take(Arch::X86_64, 8960, &whole).is_ok());
        assert!(
            judge_take(Arch::X86_64, 8950, &whole).is_ok(),
            "rounded to 16 MiB"
        );
        let short = lines(
            "take: 1024 MiB written\n\
             init     the shell exited with 17",
        );
        assert!(judge_take(Arch::X86_64, 8960, &short).is_err());
        let wrong = lines(
            "take: 8960 MiB held, every page written and read back, 3 wrong\n\
             init     the shell exited with 17",
        );
        assert!(judge_take(Arch::X86_64, 8960, &wrong).is_err());
        let killed = lines(
            "spawn: 1000 started, 0 exec refused, 0 ended otherwise\n\
             take: 8960 MiB held, every page written and read back, 0 wrong",
        );
        assert!(judge_take(Arch::X86_64, 8960, &killed).is_err());
        let refused = lines(
            "spawn: fork refused at 503 of 1000 (9 live): Resource temporarily unavailable\n\
             init     the shell exited with 17",
        );
        assert!(judge_take(Arch::X86_64, 8960, &refused).is_err());
    }

    #[test]
    fn the_launch_line_parses() {
        let seen = lines("launch: constructor +2.728 ms, first swap returned +102.795 ms");
        assert_eq!(launch(&seen), Some((2.728, 102.795)));
        assert!(launch_timed(&seen));
        let early = lines("launch: constructor +2.728 ms, first swap returned +3.0 ms");
        assert!(!launch_timed(&early));
        assert!(!launch_timed(&lines("launch: no first swap reported")));
    }

    #[test]
    fn the_busy_summary_parses() {
        let seen = lines("busy: 8 processors over 10 s, lowest 99.5% (cpu2), mean 99.8%");
        assert_eq!(busy(&seen), Some((8, 99.5)));
        assert_eq!(
            busy(&lines("busy: cpu0 99.8% of 1000 ticks, steal 1")),
            None
        );
    }

    #[test]
    fn a_clock_other_than_the_invariant_tsc_fails() {
        let seen = lines(
            "  clock    TSC, vouched for and rated by KVM's paravirtual clock at 4400.017 MHz\n\
             busy: 4 processors over 10 s, lowest 100.0% (cpu0), mean 100.0%\n\
             launch: constructor +2.7 ms, first swap returned +102.8 ms\n\
             init     the shell exited with 16",
        );
        assert!(judge(Arch::X86_64, 4, &seen).is_err());
    }

    #[test]
    fn an_idle_processor_fails() {
        let seen = lines(
            "  clock    TSC, calibrated against the HPET at 4400.000 MHz\n\
             busy: 4 processors over 10 s, lowest 3.0% (cpu3), mean 76.0%\n\
             launch: constructor +2.7 ms, first swap returned +102.8 ms\n\
             init     the shell exited with 16",
        );
        assert!(judge(Arch::X86_64, 4, &seen).is_err());
        let held = lines(
            "  clock    TSC, calibrated against the HPET at 4400.000 MHz\n\
             busy: 4 processors over 10 s, lowest 97.9% (cpu3), mean 99.4%\n\
             launch: constructor +2.7 ms, first swap returned +102.8 ms\n\
             init     the shell exited with 16",
        );
        assert!(judge(Arch::X86_64, 4, &held).is_ok());
    }
}
