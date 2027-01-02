//! Booting the image under QEMU.
//!
//! `run` attaches the guest's serial port to this terminal. `test-boot` does
//! the same thing headless, watches for the kernel's report, and turns it into
//! an exit status — which makes it the only check in this repository that can
//! tell us the operating system runs, as opposed to compiling.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant};

use crate::args::Args;
use crate::btrfs_disk;
use crate::console::{self, Console};
use crate::dma_faults;
use crate::paths::{self, Arch, Firmware};
use crate::symbolize::Symbolizer;
use crate::test_disk;
use crate::{Error, Result};

/// What the kernel prints when it has finished its self-checks.
pub(crate) const SUCCESS_MARKER: &str = "FERRIX-BOOT-OK";
/// What the panic handler prints. Seeing this ends the test immediately: the
/// kernel will not recover, and waiting out the timeout only hides the reason.
pub(crate) const PANIC_MARKER: &str = "FERRIX-PANIC";

/// What `schedule=windows`' boot check prints when the boot measured a stall and did not judge
/// time (the kernel's `windows_check::TIME_NOT_JUDGED`). Under KVM a boot is expected clean: such
/// a boot is no passed row, and is run again on a quieter host, both runs named (ledger 10800 W4,
/// 10823 D5).
pub(crate) const TIME_NOT_JUDGED: &str = "windows  time NOT JUDGED";
/// What the kernel prints instead of [`SUCCESS_MARKER`] when
/// `ferrix.checks=skip` had it bring every stage up without checking it. Never
/// a pass: a boot waiting for the success marker that sees this one fails at
/// once, and says why, rather than waiting out its timeout.
pub(crate) const UNCHECKED_MARKER: &str = "FERRIX-BOOT-UNCHECKED";

/// What the kernel prints last before it powers the machine off
/// (`src/kernel/core/console.rs`, `announce_power_off`), matched as a whole
/// line. A QEMU that exits by itself without it was not powered off: a triple
/// fault under `-no-reboot`, or a reset there, ends it as quietly (F-46).
const POWER_OFF_MARKER: &str = "FERRIX-POWER-OFF";
/// What the kernel prints when its power-off write returned instead.
const POWER_OFF_FAILED: &str = "FERRIX-POWER-OFF-FAILED";

/// The option `--reset` puts in the image's `CMDLINE.TXT`.
pub(crate) const RESET_OPTION: &str = "ferrix.onexit=reset";

/// The option that has the kernel start pid 1 from the file at `path` in the
/// image, rather than from the program built into it (`src/kernel/core/init.rs`):
/// what `--init-path` puts in `CMDLINE.TXT`, and what a test that boots a
/// program from a file puts there itself.
pub(crate) fn init_option(path: &str) -> String {
    format!("ferrix.init={path}")
}

/// What the kernel says once it has read that option.
const RESET_ARMED: &str = "power    ferrix.onexit=reset: the machine resets when boot ends";

/// What it says as it acts on it.
const RESETTING: &str = "power    resetting, as ferrix.onexit=reset asks";

/// The loader's first line, which only a machine that really reset prints twice.
const LOADER_BANNER: &str = "Ferrix loader ";
/// How long to keep reading after the panic marker. The marker line names the
/// failure; the lines after it say where and on which processor, and a log
/// that stops at the marker loses them.
const PANIC_REPORT_GRACE: Duration = Duration::from_secs(2);

/// The exit status QEMU reports when the x86-64 kernel writes 0x10 to the
/// `isa-debug-exit` port: `(value << 1) | 1`.
const DEBUG_EXIT_SUCCESS: i32 = 33;

/// Boot the image with the serial port attached to this terminal.
///
/// Which terminal that is depends on the host: QEMU's own on a POSIX one,
/// and a socket this program carries by hand on Windows, where
/// [`crate::console`] says what the difference is for.
pub(crate) fn run(arch: Arch, image: &Path, args: &Args) -> Result<()> {
    // The host's clipboard, bridged by xtask for as long as the boot runs:
    // `crate::clipboard::host` says why QEMU's own peer is not enough.
    #[cfg(unix)]
    let bridge = crate::clipboard::host::start(arch, args);
    #[cfg(unix)]
    let bridged;
    #[cfg(unix)]
    let args = match &bridge {
        Some(bridge) => {
            bridged = Args {
                clipboard_socket: Some(bridge.socket().to_path_buf()),
                ..args.clone()
            };
            &bridged
        }
        None => args,
    };
    let console = console::open()?;
    crate::builds::refuse_boot(arch)?;
    let (mut command, network) = qemu_command(arch, image, None, args, &console)?;
    if args.gdb {
        let _ = command.args(["-s", "-S"]);
        println!("  waiting for a debugger on localhost:1234");
    }
    above_normal_when_watched(&mut command, args);
    println!("  {arch}: booting (quit with Ctrl-A x)\n");
    let booted = console.attach(command);
    report_network(&network);
    booted
}

/// On Windows, start the QEMU of a screen somebody watches above normal
/// priority.
///
/// Under `gl=on` the guest's next GPU submission waits until QEMU's main
/// thread has shown the last frame, so a frame is late by however long that
/// thread waits for a processor. On a busy Windows PC that was the whole of
/// the stutter: a 1920x1080 desktop with a terminal scrolling flat out drew
/// its slowest frame each second in 29 ms at the 90th percentile, 52 at
/// worst, and never fewer than 56 frames a second above normal priority,
/// against 38-49 ms, up to a second, and 38 a second at the priority it
/// inherited (2026-10-08, four processors under WHPX, other builds running).
/// The guest's processors idle in the hypervisor, so a quiet guest takes
/// nothing from the host's own programs. Linux schedules a window's
/// process by its own measure, and is left to it.
#[cfg(windows)]
fn above_normal_when_watched(command: &mut Command, args: &Args) {
    use std::os::windows::process::CommandExt as _;
    /// `ABOVE_NORMAL_PRIORITY_CLASS`.
    const ABOVE_NORMAL: u32 = 0x0000_8000;
    if args.display {
        let _ = command.creation_flags(ABOVE_NORMAL);
    }
}

#[cfg(not(windows))]
fn above_normal_when_watched(_command: &mut Command, _args: &Args) {}

/// Boot the image headless and require the kernel to report success.
pub(crate) fn test_boot(arch: Arch, image: &Path, kernel: &Path, args: &Args) -> Result<()> {
    test_boot_lines(arch, image, kernel, args).map(|_| ())
}

thread_local! {
    /// Seconds from QEMU's start to the line [`watch_hooked`] waited for, by
    /// the host's clock, on this thread's last boot.
    static REACHED_AFTER: core::cell::Cell<Option<f64>> = const { core::cell::Cell::new(None) };
    /// Whether this thread's last boot ran under KVM, and on how many processors.
    static BOOT_FORM: core::cell::Cell<Option<(bool, u32)>> = const { core::cell::Cell::new(None) };
}

/// The customer's limit on a boot, seconds (`docs/TEST-TIME.md`, boot time). The
/// word is kept for this figure, which is never scaled.
const BOOT_LIMIT_SECONDS: f64 = 10.0;

/// The 1-minute load above which a boot's time says more of the host than of
/// the boot, and is not judged.
const BOOT_MOST_LOAD: f64 = 8.0;

/// The ratchet on a plain `test-boot` of `arch`, under KVM or not, on `cpus`
/// processors, while the limit is not met: the worst judged figure of 2026-11-05
/// and 15% (ledger 7096). It holds what has been won and falls as a boot does;
/// `None` for a form no row boots.
fn boot_ratchet(arch: Arch, kvm: bool, cpus: u32) -> Option<f64> {
    match (arch, kvm, cpus) {
        (Arch::X86_64, true, 4) => Some(28.0),
        (Arch::X86_64, false, 4) => Some(52.0),
        (Arch::AArch64, false, 4) => Some(44.0),
        (Arch::Armv7a, false, 4) => Some(44.0),
        (Arch::Armv7a, false, 2) => Some(46.0),
        _ => None,
    }
}

/// What a boot's time says.
#[derive(Debug, PartialEq, Eq)]
enum BootTime {
    /// Within the limit.
    Limit,
    /// Over the limit, within the ratchet.
    LimitNotMet,
    /// Past the ratchet on a host quiet enough for that to mean something.
    PastRatchet,
    /// Past the ratchet on a loaded host: neither passed nor failed, and said so.
    NotJudged,
}

/// [`BootTime`] of `seconds` against `ratchet` at `load`. A load only decides
/// whether a reading past the ratchet is judged; it scales nothing.
fn boot_time(seconds: f64, ratchet: f64, load: f64) -> BootTime {
    if seconds <= BOOT_LIMIT_SECONDS {
        BootTime::Limit
    } else if seconds <= ratchet {
        BootTime::LimitNotMet
    } else if load > BOOT_MOST_LOAD {
        BootTime::NotJudged
    } else {
        BootTime::PastRatchet
    }
}

/// Say how long the boot took by the host's clock from QEMU's start, and hold a
/// plain `test-boot` to its ratchet (ledger 7021 T1 to T3, 7096).
fn judge_boot_time(arch: Arch, args: &Args) -> Result<()> {
    let Some(seconds) = REACHED_AFTER.with(core::cell::Cell::get) else {
        return Ok(());
    };
    let load = std::fs::read_to_string("/proc/loadavg")
        .ok()
        .and_then(|text| text.split_whitespace().next()?.parse().ok())
        .unwrap_or(0.0);
    let plain = !args.release
        && args.kernel_options.is_empty()
        && args.kernel_profile.is_none()
        && args.sets.is_empty()
        && args.init.is_none()
        && std::env::var_os("FERRIX_QEMU_PLUGIN").is_none();
    let ratchet = BOOT_FORM
        .with(core::cell::Cell::get)
        .filter(|_| plain)
        .and_then(|(kvm, cpus)| boot_ratchet(arch, kvm, cpus));
    let Some(ratchet) = ratchet else {
        println!("  {arch}: boot time {seconds:.2} s, load {load:.1}");
        return Ok(());
    };
    match boot_time(seconds, ratchet, load) {
        BootTime::Limit => {
            println!("  {arch}: boot time {seconds:.2} s, limit {BOOT_LIMIT_SECONDS} s met");
            Ok(())
        }
        BootTime::LimitNotMet => {
            println!(
                "  {arch}: limit {BOOT_LIMIT_SECONDS} s NOT MET: {seconds:.2} s at load \
                 {load:.1}, within the ratchet of {ratchet} s"
            );
            Ok(())
        }
        BootTime::NotJudged => {
            println!(
                "  {arch}: limit {BOOT_LIMIT_SECONDS} s NOT MET: {seconds:.2} s, past the ratchet \
                 of {ratchet} s at load {load:.1}: NOT JUDGED: the boot's time is not passed; \
                 its checks are"
            );
            Ok(())
        }
        BootTime::PastRatchet => Err(Error::new(format!(
            "{arch}: the boot took {seconds:.2} s, past the ratchet of {ratchet} s, at load \
             {load:.1}"
        ))),
    }
}

/// [`test_boot`], returning what the guest printed.
/// Verifies: `L.x86_64.97`
pub(crate) fn test_boot_lines(
    arch: Arch,
    image: &Path,
    kernel: &Path,
    args: &Args,
) -> Result<Vec<String>> {
    println!("  {arch}: booting under QEMU (timeout {}s)", args.timeout);
    let watched = watch(arch, image, kernel, args, SUCCESS_MARKER)?;
    match watched.verdict {
        Verdict::Reached => {
            // Judged only when QEMU ended by itself. One stopped from here
            // after the grace exits as it was stopped: by SIGTERM, which it
            // takes as a host shutdown and answers 0, on a POSIX host, and by
            // TerminateProcess, which sets the code to 1, on Windows, where
            // every `--net` boot that powered off a moment after the grace
            // failed this way (docs/BACKLOG.md).
            let code = watched.ended.status.code().unwrap_or(0);
            if watched.ended.powered_off && code != 0 && code != DEBUG_EXIT_SUCCESS {
                return Err(Error::new(format!(
                    "the {arch} kernel reported success but QEMU exited {code}"
                )));
            }
            judge(
                arch,
                &watched.lines,
                &watched.log,
                kernel,
                args,
                Machine::QemuVirt,
            )?;
            if args.reset {
                if let Some(problem) = reset_problem(arch, &watched) {
                    return Err(Error::new(format!(
                        "{arch}: {problem}.\n  Serial output is in {}",
                        watched.log.display()
                    )));
                }
                println!("  {arch}: the machine reset, as ferrix.onexit=reset asked");
            }
            println!("  {arch}: boot ok");
            judge_boot_time(arch, args)?;
            Ok(watched.lines)
        }
        Verdict::Panicked => Err(panicked(arch, &watched.log)),
        Verdict::Silent => Err(Error::new(format!(
            "the {arch} kernel never printed `{SUCCESS_MARKER}` within {}s.\n  \
             Serial output is in {}",
            args.timeout,
            watched.log.display()
        ))),
    }
}

/// The machine a boot ran on, for [`judge`]: the checks of devices only one
/// of them gives are held only there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Machine {
    /// QEMU, as `qemu_command` builds it.
    QemuVirt,
    /// A phone's own crosvm on its KVM (`crate::phone`): PCI from the device
    /// tree with `INTx` lines only, no IOMMU, no firmware tables, and no
    /// TRNG for the loader to place the kernel with.
    Crosvm,
}

/// A row may boot several images on one path. The first boot's serial would go as the
/// next opens it, and a failure in that one had nothing to read (fl-094): each boot after
/// this run's first moves the one before aside, `serial-boot<N>.log`, which `gate.sh` keeps.
fn keep_earlier_serial(path: &Path) {
    static BOOTS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let boot = BOOTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if boot > 0 {
        let _ = std::fs::rename(path, path.with_file_name(format!("serial-boot{boot}.log")));
    }
}

/// Judge a boot that printed [`SUCCESS_MARKER`]: the build line, KASLR, and
/// every line a stage must have printed on `machine`.
///
/// # Errors
///
/// The first of those that does not hold, naming the serial log.
#[expect(
    clippy::too_many_lines,
    reason = "one list of the boot's problems, in the order each is reported"
)]
pub(crate) fn judge(
    arch: Arch,
    lines: &[String],
    log: &Path,
    kernel: &Path,
    args: &Args,
    machine: Machine,
) -> Result<()> {
    let failed = |problem: String| {
        Error::new(format!(
            "{arch}: {problem}.\n  Serial output is in {}",
            log.display()
        ))
    };
    boot_line(arch, log, kernel, args)?;
    // K8.6: `edu` is an idle PCI function on this machine, so the bind's check has
    // a real bus master to show. Finding none would pass it silently.
    if arch == Arch::X86_64
        && machine == Machine::QemuVirt
        && lines.iter().any(|line| line.contains("  bind     "))
        && !lines
            .iter()
            .any(|line| line.contains("became a bus master only after its bind"))
    {
        return Err(failed(
            "the bind check found no function to show the bus master's half on".to_owned(),
        ));
    }
    // K8b is dark in every profile that boots today (ledger 5896 C.3): a kernel of
    // personality=kernel publishes no node by compatible.
    if crate::flags::this_run()?.value("personality") != Some("user")
        && lines
            .iter()
            .any(|line| line.contains("published by compatible"))
    {
        return Err(failed(
            "a hybrid kernel published a node by compatible".to_owned(),
        ));
    }
    let off = crate::cargo::mitigations_off();
    let declined = crate::kaslr::declined(args);
    if machine == Machine::Crosvm && !off && !declined {
        // The Pixel loader places the kernel only from SMCCC's TRNG, and
        // KVM's guest on the phone offers none: what is required is that
        // the loader said so, rather than a layout it cannot make.
        if !lines.iter().any(|line| line.contains(NO_RANDOMNESS)) {
            return Err(failed(format!("the loader never said `{NO_RANDOMNESS}`")));
        }
    } else if let Some(problem) = crate::kaslr::problem(lines, off, declined) {
        return Err(failed(problem));
    }
    let own_model = std::env::var_os("FERRIX_X86_CPU").is_none();
    let qemu = machine == Machine::QemuVirt;
    let user_kernel = crate::flags::this_run()?.value("personality") == Some("user");
    let built = if user_kernel {
        std::fs::read(kernel).map_err(|why| {
            failed(format!(
                "could not read {} for its texts: {why}",
                kernel.display()
            ))
        })?
    } else {
        Vec::new()
    };
    let gate = |name: &str, problem: Option<String>| {
        if user_kernel {
            user_gate(arch, lines, &built, name, problem)
        } else {
            problem
        }
    };
    let not_built: Vec<&str> = if user_kernel {
        USER_NOT_BUILT
            .iter()
            .filter(|entry| entry.0.starts_with(REMAP_CHECK))
            .filter(|entry| gate(entry.0, Some(String::new())).is_none())
            .filter_map(|entry| {
                REMAP_LINES
                    .iter()
                    .map(|(line, _)| *line)
                    .find(|line| line.contains(entry.2))
            })
            .collect()
    } else {
        Vec::new()
    };
    // In the order each is reported: the first that fails is said.
    let problems = [
        fallback_problem(lines),
        user_kernel
            .then(|| user_boot_problem(lines, crate::flags::this_run().ok(), args.smp))
            .flatten(),
        entropy_problem(lines, qemu, user_kernel),
        devmgr_problem(lines),
        unisolated_problem(arch, lines),
        msi_problem(arch, lines),
        riscv_window_problem(arch, lines),
        held_off_problem(arch, lines),
        (!args.amd_vi)
            .then(|| gate("cleaning", cleaning_problem(arch, lines)))
            .flatten(),
        (!args.amd_vi)
            .then(|| remap_problem(arch, own_model, lines, &not_built))
            .flatten(),
        (!args.amd_vi)
            .then(|| gate("queue", queue_problem(arch, lines)))
            .flatten(),
        args.amd_vi.then(|| amdvi_problem(lines)).flatten(),
        gate("config", config_problem(arch, lines)),
        qemu.then(|| iommu_problem(arch, lines)).flatten(),
        walk_problem(arch, args, lines),
        (qemu && !args.amd_vi)
            .then(|| gate("runs", runs_problem(arch, lines)))
            .flatten(),
        gate("namespace", namespace_problem(lines)),
        gate("xstate", xstate_problem(arch, own_model, lines)),
        fault_problem(arch, lines, user_kernel),
        qemu.then(|| crate::smbios::problem(arch, lines)).flatten(),
    ];
    if let Some(problem) = problems.into_iter().flatten().next() {
        return Err(failed(problem));
    }
    if !qemu {
        println!(
            "  {arch}: not held on crosvm, which has none of them: KASLR's layout, completions by \
             MSI-X, an IOMMU, SMBIOS"
        );
    }
    Ok(())
}

/// What the Pixel loader says when it has no randomness to place the kernel
/// with (`src/boot/vendor/google/pixel7/src/kaslr.rs`).
const NO_RANDOMNESS: &str = "NOT randomised: the loader found no source of randomness";

/// Why a `--reset` boot did not show a reset, if it did not.
///
/// The kernel has to have read the option from the image's `CMDLINE.TXT` and
/// said it was resetting, and the loader then has to have started again. A
/// power-off cannot do that: under `-action shutdown=pause` it only pauses
/// QEMU, the debug-exit write on x86-64 included.
/// Verifies: `L.x86_64.99`, H.BOOT.7, `L.console.44`
fn reset_problem(arch: Arch, watched: &Watched) -> Option<String> {
    let first = |text: &str| watched.lines.iter().position(|line| line.contains(text));
    if first(RESET_ARMED).is_none() {
        return Some(format!(
            "--reset: the kernel never said `{RESET_ARMED}`, so the image's CMDLINE.TXT did not reach it"
        ));
    }
    let Some(at) = first(RESETTING) else {
        return Some(format!("--reset: the kernel never said `{RESETTING}`"));
    };
    let Some(again) = watched
        .lines
        .iter()
        .skip(at)
        .position(|line| line.contains(LOADER_BANNER))
    else {
        return Some(format!(
            "--reset: the loader did not start again after `{RESETTING}`, so the machine did not reset"
        ));
    };
    // The guest's own reset keeps RAM, so the loader that comes back finds
    // the log the kernel kept there, and quotes its last line: the one saying
    // it was resetting (`docs/POSTMORTEM.md` §3, the consultant's Q8). Not
    // on ARMv7-A, whose board firmware's RAM across a reset is not claimed.
    if arch == Arch::Armv7a {
        return None;
    }
    let second = watched
        .lines
        .get(at.saturating_add(again)..)
        .unwrap_or_default();
    let has = |text: &str| second.iter().any(|line| line.contains(text));
    if !has(PSTORE_FOUND) {
        return Some(format!(
            "--reset: the loader that came back did not find the kernel's log (`{PSTORE_FOUND}`)"
        ));
    }
    if !second
        .iter()
        .any(|line| line.contains(PSTORE_LAST_LINE) && line.contains(RESETTING))
    {
        return Some(format!(
            "--reset: the loader that came back did not quote `{RESETTING}` as the log's last line"
        ));
    }
    None
}

/// The loader's line for a previous kernel's log it found.
const PSTORE_FOUND: &str = "pstore   at ";
/// The loader's quotation of a log that ended in no panic.
const PSTORE_LAST_LINE: &str = "'s last report: did not panic; its last line: ";

/// Whether `line` is the loader's last line about the pstore region: it was
/// handed on, or there is none this boot.
fn pstore_settled(line: &str) -> bool {
    line.contains("pstore   ")
        && (line.contains("'s kernel log goes to ") || line.contains("no region this boot"))
}

/// What stage 10's PCI check prints after the number of bytes a virtio-rng
/// device wrote into memory the kernel gave it.
const ENTROPY_READ: &str = " entropy bytes read by DMA";

/// What it prints after the number of those requests that completed by MSI-X.
const BY_MSIX: &str = " completions by MSI-X";

/// The number written just before `suffix` in `line`.
fn count_before(line: &str, suffix: &str) -> Option<u32> {
    let before = line.split(suffix).next()?;
    before
        .rsplit(' ')
        .next()
        .and_then(|count| count.parse::<u32>().ok())
}

/// What the console's transmit check prints when it falls back to polling.
const OUTPUT_WARNING: &str = "  output   WARNING:";
/// What the x86-64 clock prints for a fallback it took.
const CLOCK_WARNING: &str = "  clock    WARNING:";
/// The one clock warning a reference boot prints by design: TCG offers no
/// invariant TSC, so the HPET is its clock (`docs/CLOCK.md` §5).
const HPET_IS_THE_CLOCK: &str = "the HPET is the clock";

/// Why a boot that reached the marker took a fallback meant only for
/// hardware that misbehaves, if it did: the console's polling when the
/// transmit interrupt never came (FX-0504's one exception), or one of the
/// x86-64 clock's -- an HPET that would not open, a PIT that did not count.
/// Every machine this tool boots has a working transmit interrupt, HPET and
/// PIT, so on any of them a fallback is a regression the kernel would
/// otherwise survive in silence.
/// Verifies: `L.console.12`, `L.x86_64.38`
fn fallback_problem(lines: &[String]) -> Option<String> {
    let line = lines.iter().find(|line| {
        line.contains(OUTPUT_WARNING)
            || (line.contains(CLOCK_WARNING) && !line.contains(HPET_IS_THE_CLOCK))
    })?;
    Some(format!(
        "the kernel took a fallback no machine this tool boots should need: `{}`",
        line.trim()
    ))
}

/// Why a boot that reached the marker still failed the DMA check, if it did.
///
/// The kernel skips a virtio-rng device that refuses or stalls rather than
/// halting, because on a hypervisor somebody else configured — libvirt adds
/// one to every guest — that is not the kernel's fault. Every machine this
/// tool boots has one it configured itself, so here a boot that read no
/// entropy has lost DMA. A device may legitimately write fewer bytes than it
/// was asked for, so any positive count passes.
///
/// A user kernel carries no virtio-rng probe (`docs/microkernel/M6.md`'s cut, ledger 6956 SH.2):
/// its line must read zero, so that the probe coming back is a change someone sees. Its DMA
/// is the disk's, in a driver in user space, which the rows that read a disk hold, and a device's
/// write outside its domain on that shape is BACKLOG's SH.2 row.
/// Verifies: `L.x86_64.113`
fn entropy_problem(lines: &[String], by_msix: bool, user_kernel: bool) -> Option<String> {
    let Some(line) = lines.iter().find(|line| line.contains(ENTROPY_READ)) else {
        return Some("the kernel never reported reading entropy by DMA".to_owned());
    };
    if user_kernel {
        return (!count_before(line, ENTROPY_READ).is_some_and(|count| count == 0)).then(|| {
            format!(
                "a user kernel read entropy by DMA, a probe M6 took out of it: `{}`",
                line.trim()
            )
        });
    }
    if !count_before(line, ENTROPY_READ).is_some_and(|count| count > 0) {
        return Some(format!(
            "the kernel read no entropy by DMA: `{}`",
            line.trim()
        ));
    }
    // Every machine this tool boots has an interrupt controller that takes
    // messages, so a completion that had to be polled is a lost interrupt.
    if by_msix && !count_before(line, BY_MSIX).is_some_and(|count| count > 0) {
        return Some(format!(
            "no entropy request completed by MSI-X: `{}`",
            line.trim()
        ));
    }
    None
}

/// What stage 10's devices line says when the MSI check minted `edu`'s one
/// vector and saw both of its unmasked deliveries.
const MSI_DELIVERED: &str = "MSI capabilities (1 vectors minted, 2 deliveries)";

/// Why an x86-64 or RV64 boot did not run stage 10's MSI check whole, if it
/// did not.
///
/// `device::check::check_msi` passes on a machine without QEMU's `edu`, and
/// does nothing when `edu`'s vector cannot be minted; every x86-64 and RV64
/// machine this tool boots has `edu` (`attach_rng`), so here the check must
/// have minted its vector and seen both deliveries: on RV64 through the
/// interrupt file its RISC-V IOMMU routes its messages to.
///
/// Verifies: L.device.22
fn msi_problem(arch: Arch, lines: &[String]) -> Option<String> {
    if !matches!(arch, Arch::X86_64 | Arch::Riscv64) {
        return None;
    }
    let Some(line) = lines.iter().find(|line| line.contains("  devices  ")) else {
        return Some("the kernel never printed its devices line".to_owned());
    };
    if !line.contains(MSI_DELIVERED) {
        return Some(format!(
            "the MSI check did not mint edu's vector and see both deliveries: `{}`",
            line.trim()
        ));
    }
    None
}

/// What check M1 prints when it passed (`device::check::check_unrouted_riscv`).
const RISCV_WINDOW_PASSED: &str = "edu's message before its routing, naming";

/// What check M1's routed half prints when it passed.
const RISCV_ROUTED_PASSED: &str = "edu's message after its routing, naming";

/// Why an RV64 boot did not run check M1, if it did not: every RV64 machine
/// this tool boots puts `edu` behind its RISC-V IOMMU (`attach_rng`), which
/// isolates messages, so both halves must have run and passed. Without the
/// first a device's message in the window between its domain and its
/// routing could reach the IMSIC file unseen; without the second, one after
/// its routing, written through as the device wrote it.
///
/// Verifies: L.iommu.111
fn riscv_window_problem(arch: Arch, lines: &[String]) -> Option<String> {
    if arch != Arch::Riscv64 {
        return None;
    }
    if !lines.iter().any(|line| line.contains(RISCV_WINDOW_PASSED)) {
        return Some(
            "check M1 never said edu's message before its routing was refused \
             (device::check::check_unrouted_riscv)"
                .to_owned(),
        );
    }
    if !lines.iter().any(|line| line.contains(RISCV_ROUTED_PASSED)) {
        return Some(
            "check M1 never said edu's routed message naming another function's vector \
             stayed in its own file (device::check::check_routed_riscv)"
                .to_owned(),
        );
    }
    None
}

/// What stage 10's held-off check prints when it passed.
const HELD_OFF_PASSED: &str = "held off: Enable 0, table and pending bits granted";

/// Why an x86-64 boot did not run stage 10's held-off check, if it did
/// not.
///
/// `device::check::check_held_off` runs only on QEMU's `e1000e` with QEMU's
/// subsystem, and every x86-64 machine this tool boots has one behind a
/// root port (`attach_rng`), so here it must have run and passed: the
/// kernel's path for a function whose MSI-X it holds off (the YT6801's) is
/// otherwise reached only on the hardware.
///
/// Verifies: L.device.35, L.device.36, L.device.37
fn held_off_problem(arch: Arch, lines: &[String]) -> Option<String> {
    if arch != Arch::X86_64 {
        return None;
    }
    if lines
        .iter()
        .any(|line| line.contains("  msix-off ") && line.contains(HELD_OFF_PASSED))
    {
        return None;
    }
    Some("stage 10's held-off check never ran on QEMU's e1000e".to_owned())
}

/// What stage 10's IOMMU check prints when a VT-d unit whose walk does not
/// snoop had its table writes cleaned to memory before each was published.
const CLEANED: &str = "fresh tables noted and cleaned to memory on ";

/// Why an x86-64 boot did not show its VT-d table writes cleaned, if it did
/// not.
///
/// QEMU's `intel-iommu` reports `ECAP.C` clear, so on every x86-64 machine
/// this tool boots the kernel takes the cleaning path (finding F-58), and
/// stage 10's check must have printed what it cleaned; a boot without the
/// line ran the path unchecked, or not at all.
///
/// Verifies: L.iommu.56
fn cleaning_problem(arch: Arch, lines: &[String]) -> Option<String> {
    if arch != Arch::X86_64 {
        return None;
    }
    if lines.iter().any(|line| line.contains(CLEANED)) {
        return None;
    }
    Some("the kernel never said it cleaned its VT-d table writes to memory".to_owned())
}

/// How the checks [`REMAP_LINES`] holds are named in [`USER_NOT_BUILT`].
const REMAP_CHECK: &str = "remap: ";

/// The checks a `personality=user` kernel does not build, closed, per architecture: name,
/// the text only that check prints, and why (ledger 7166 J.1). A check is NOT RUN only while its
/// text is absent from the kernel's ELF: a text in the ELF and not on the serial is a check that
/// stopped printing, and fails. A line that is there is judged as ever, so M7 building one needs
/// no edit here.
const USER_NOT_BUILT: &[(&str, &[Arch], &str, &str)] = &[
    (
        "cleaning",
        &[Arch::X86_64],
        CLEANED,
        "iommu::domain_check needs the load's object::check::Side; M7",
    ),
    (
        "remap: no route",
        &[Arch::X86_64],
        "is given no message route, so no vector",
        "iommu::domain_check, as above",
    ),
    (
        "remap: R10's mark",
        &[Arch::X86_64],
        "the isolated-interrupts mark set on",
        "iommu::domain_check, as above",
    ),
    (
        "remap: R5's byte",
        &[Arch::X86_64],
        "delivered a looped-back byte on vector",
        "iommu::domain_check, as above",
    ),
    (
        "remap: stray vectors",
        &[Arch::X86_64],
        " outside its window, ",
        "iommu::domain_check, as above",
    ),
    (
        "remap: the masked byte",
        &[Arch::X86_64],
        "byte received while it was masked read by the service after its conversion",
        "iommu::domain_check, as above",
    ),
    (
        "remap: device_isolation",
        &[Arch::X86_64],
        "device_isolation asked of ",
        "iommu::domain_check, as above",
    ),
    (
        "queue",
        &[Arch::X86_64],
        QUEUED,
        "iommu::domain_check, as above",
    ),
    (
        "runs",
        &[Arch::X86_64],
        RUNS,
        "iommu::blocks_check, in the load",
    ),
    (
        "config",
        &[Arch::X86_64, Arch::AArch64, Arch::Riscv64],
        "reported whole by device_aperture",
        "device::config_check, in the load",
    ),
    (
        "namespace",
        &[Arch::X86_64, Arch::AArch64, Arch::Riscv64],
        "  mntns   ",
        "stages_check runs a Linux program in the kernel",
    ),
    (
        "xstate",
        &[Arch::X86_64],
        "  xstate   ",
        "syscall::check, a signal frame of a Linux program in the kernel",
    ),
];

/// Whether `haystack` holds `needle`.
fn holds_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

/// Whether check `name`, of a user kernel, is NOT RUN, and otherwise what `problem` says.
fn user_gate(
    arch: Arch,
    lines: &[String],
    built: &[u8],
    name: &str,
    problem: Option<String>,
) -> Option<String> {
    let problem = problem?;
    let Some((_, arches, text, why)) = USER_NOT_BUILT.iter().find(|entry| entry.0 == name) else {
        return Some(problem);
    };
    if !arches.contains(&arch) || lines.iter().any(|line| line.contains(text)) {
        return Some(problem);
    }
    if holds_bytes(built, text.as_bytes()) {
        return Some(format!(
            "the {name} check is built in this kernel and printed nothing: `{text}`"
        ));
    }
    println!("  {arch}: test-boot: NOT RUN under personality=user: {name}: not built: {why}");
    None
}

/// What a user kernel's boot must print (5714 (20)): the third text, its checks that are built,
/// and its first processes. A flag names the value the line needs, or none for every boot.
const USER_BOOT_LINES: &[(Option<(&str, &str)>, &str)] = &[
    (None, "FERRIX-BOOT-UNCHECKED"),
    (None, "  build    profile="),
    (None, "  stage 5  "),
    (None, "  window   an unmap's "),
    (
        Some(("schedule", "edf")),
        "  edf      a budget's rules held",
    ),
    (Some(("schedule", "windows")), "  windows  sealed: 10 ms"),
    (
        Some(("frame", "staggered")),
        "  windows  staggered: L.sched.159 held for its rows; a partition-0 task pulled",
    ),
    (None, "  generic  "),
    (None, "  devices  "),
    (None, "  reserved "),
    (None, "  sealed   "),
    (None, "  iommu    "),
    (Some(("fs", "server")), "its image's digest checked"),
    (None, "  regions  restricted-check held every case"),
    (None, "  lift-calls 21 refusals held"),
    (None, LIFTED_BOOTED),
];

/// `partition_speculation`'s rule on the regions line (ledger 7011 B.4, 7184 B4.2): under
/// `exit`, one barrier on each exit; under `partition`, none at an exit, of a count above zero.
fn regions_problem(lines: &[String], value: Option<&str>) -> Option<String> {
    const LINE: &str = "  regions  restricted-check held every case";
    let line = lines.iter().find(|line| line.contains(LINE))?;
    let barriers = count_before(line, " barriers on ");
    let exits = count_before(line, " exits under ");
    if let Some(value) = value
        && !line.contains(&format!("under `{value}`"))
    {
        return Some(format!(
            "the regions line does not say this build's value: `{}`",
            line.trim()
        ));
    }
    let held = match value {
        Some("exit") => barriers.is_some() && barriers == exits && exits > Some(0),
        Some("partition") => {
            barriers == Some(0)
                && exits > Some(0)
                && line.contains("(none at an exit, by `partition`)")
        }
        _ => true,
    };
    (!held).then(|| {
        format!(
            "the regions line breaks `{}`'s rule: `{}`",
            value.unwrap_or("?"),
            line.trim()
        )
    })
}

/// The seal's line under `schedule=windows`, and the boot authority's lines that a first
/// process has been started or asked for: the manager's, devmgr's, linuxd's.
const SEAL_LINE: &str = "  windows  sealed: ";
const FIRST_PROCESS_LINES: [&str; 3] = ["  partmgr  ", "  devmgr   ", "  linuxd   "];

/// L.sched.161 by order, not presence (ledger 7562 WZ.12): the seal's line comes before the first
/// line of any first process. A boot with no seal line is left to [`USER_BOOT_LINES`].
fn seal_order_problem(lines: &[String]) -> Option<String> {
    let seal = lines.iter().position(|line| line.contains(SEAL_LINE))?;
    let (first, line) = lines
        .iter()
        .enumerate()
        .find(|(_, line)| FIRST_PROCESS_LINES.iter().any(|text| line.contains(text)))?;
    (first < seal).then(|| {
        format!(
            "under schedule=windows a first process's line came before the seal's: `{}`",
            line.trim()
        )
    })
}

/// What the seal's line says of each frame (ledger 11394 K3): the kernel reads it from the
/// sealed plan, so a frame the run did not select reads otherwise.
const DEFAULT_FRAME_SAID: &str =
    "sealed: 10 ms, partition 0 for 1 ms and 1 for 9 on each processor;";
const STAGGERED_FRAME_SAID: &str = "sealed: 10 ms, by processor: ";

/// The seal's line under `schedule=windows` names the frame `frame` selected; a boot with no
/// seal line is left to [`USER_BOOT_LINES`].
fn frame_problem(lines: &[String], frame: Option<&str>) -> Option<String> {
    let line = lines.iter().find(|line| line.contains(SEAL_LINE))?;
    let (named, want) = match frame {
        Some("staggered") => ("staggered", STAGGERED_FRAME_SAID),
        _ => ("default", DEFAULT_FRAME_SAID),
    };
    (!line.contains(want)).then(|| {
        format!(
            "the seal's line does not name frame={named}'s frame (`{want}`): `{}`",
            line.trim()
        )
    })
}

/// A single processor checks the refusal cases but cannot run the two-processor
/// exercise. Require both the requested topology and the kernel's online count.
fn windows_run_problem(lines: &[String], smp: u32) -> Option<String> {
    let text = if smp == 1
        && lines
            .iter()
            .any(|line| line.contains("  stage 4  1 processors online,"))
    {
        "cases of the frame's refusals and a job's partition held; one processor: no window run"
    } else {
        "  windows  two partitions' windows of 2 and 3 ms"
    };
    (!lines.iter().any(|line| line.contains(text)))
        .then(|| format!("a user kernel's boot never printed `{text}`"))
}

/// The first of [`USER_BOOT_LINES`] a boot lacks, or the reference's marker it printed.
fn user_boot_problem(
    lines: &[String],
    flags: Option<&crate::flags::Resolved>,
    smp: u32,
) -> Option<String> {
    if lines.iter().any(|line| line.contains(SUCCESS_MARKER)) {
        return Some("a personality=user boot printed the reference's marker".to_owned());
    }
    let value = flags.and_then(|flags| flags.value("partition_speculation"));
    if let Some(problem) = regions_problem(lines, value) {
        return Some(problem);
    }
    let held = flags.is_some_and(|flags| {
        matches!(flags.profile.as_str(), "fast" | "max")
            || matches!(flags.level.as_str(), "sc2" | "sc4")
    });
    if let Some(problem) = k14_problem(lines, held) {
        return Some(problem);
    }
    if flags.is_some_and(|flags| flags.value("schedule") == Some("windows"))
        && let Some(problem) = windows_run_problem(lines, smp).or_else(|| seal_order_problem(lines))
    {
        return Some(problem);
    }
    if flags.is_some_and(|flags| flags.value("schedule") == Some("windows"))
        && let Some(problem) = frame_problem(lines, flags.and_then(|flags| flags.value("frame")))
    {
        return Some(problem);
    }
    USER_BOOT_LINES.iter().find_map(|(flag, text)| {
        let wanted = flag.is_none_or(|(name, value)| {
            flags.is_some_and(|flags| flags.value(name) == Some(value))
        });
        (wanted && !lines.iter().any(|line| line.contains(text)))
            .then(|| format!("a user kernel's boot never printed `{text}`"))
    })
}

/// K14 at no memory (L.iommu.110, ledger 10291 K7): a kernel held to K14's grant
/// must print that its refused attachment gave no domain; its "nothing refused"
/// line, or none, is a boot that showed nothing.
fn k14_problem(lines: &[String], held: bool) -> Option<String> {
    const SAID: &str = "  iommu    K14 at no memory: ";
    const NO_DOMAIN: &str = "refused attachment gave no domain";
    (held
        && !lines
            .iter()
            .any(|line| line.contains(SAID) && line.contains(NO_DOMAIN)))
    .then(|| format!("a boot held to K14's grant never printed `{SAID}... {NO_DOMAIN}`"))
}

/// What stage 10's IOMMU check prints when every VT-d invalidation of the
/// boot went through a unit's queue (`docs/NVIDIA.md` §12.3, check R6).
const QUEUED: &str = "invalidations queued and each waited for, none by register";

/// What it prints after the number of invalidations check R7 made fail.
const R7_FAILED: &str = " failed as check R7 made it";

/// Why an x86-64 boot did not show its VT-d invalidations queued, if it did
/// not.
///
/// Every x86-64 machine this tool boots has a VT-d unit, and the kernel
/// refuses one without an invalidation queue, so stage 10's check must have
/// said every invalidation went through the queue and none by register, and
/// that the one invalidation check R7 makes fail did fail.
///
/// Verifies: L.iommu.47, L.iommu.48
fn queue_problem(arch: Arch, lines: &[String]) -> Option<String> {
    if arch != Arch::X86_64 {
        return None;
    }
    let Some(line) = lines.iter().find(|line| line.contains(QUEUED)) else {
        return Some("the kernel never said its VT-d invalidations were queued".to_owned());
    };
    if count_before(line, R7_FAILED) != Some(1) {
        return Some(format!(
            "check R7 did not make exactly one invalidation fail: `{}`",
            line.trim()
        ));
    }
    None
}

/// What every x86-64 boot must print of interrupt remapping
/// (`docs/NVIDIA.md` §12.3, N0g): the unit's bring-up with `CFIS` read back
/// clear, check R9, R1 to R3, `L.device.28`, R10, R5, the stray deliveries,
/// R8, and `L.device.55`'s `device_isolation` before any pin, each by the
/// words that say it held.
const REMAP_LINES: [(&str, &str); 9] = [
    (
        "remapping on (256 entries, xAPIC format), CFIS=0 read back",
        "the VT-d unit never said it remaps with compatibility format blocked",
    ),
    (
        "all the console's; 1 I/O APIC inputs converted",
        "check R9 never said no vector was minted in compatibility format before remapping",
    ),
    (
        "edu's forged messages refused",
        "checks R1 to R3 never refused edu's forged messages",
    ),
    (
        "is given no message route, so no vector",
        "a requester no unit places was not shown to get no route",
    ),
    (
        "the isolated-interrupts mark set on",
        "check R10 never showed the isolated-interrupts mark",
    ),
    (
        "delivered a looped-back byte on vector",
        "check R5 never saw the console's line delivered through its entry",
    ),
    (
        " outside its window, ",
        "the check vector or the console's retired vector was delivered, or never counted",
    ),
    (
        "byte received while it was masked read by the service after its conversion",
        "the console's line was never serviced once after its conversion",
    ),
    (
        "device_isolation asked of pci ",
        "L.device.55's check never asked device_isolation of a node before any pin",
    ),
];

/// Check R8's line: how many processors looked at their local APIC's mode,
/// and how many of them the check put in x2APIC mode first.
const R8_LINE: &str = " processors looked at their local APIC's mode before using its window; ";

/// Why check R8's line does not show the check run, if it does not.
///
/// The kernel puts the first application processor in x2APIC mode where the
/// processor offers it. A boot with one processor has no application
/// processor, and a boot whose CPU model is replaced (`FERRIX_X86_CPU`, as
/// `boot-legacy` does with a model that offers no x2APIC) has none to put,
/// so on those the line says 0 put and the check had nothing to do; every
/// other boot must say 1 (2026-10-16: the line was demanded as "1 put" on
/// all of them).
fn r8_problem(own_model: bool, lines: &[String]) -> Option<String> {
    const NEVER: &str = "check R8 never put a processor in x2APIC mode and saw it switched back";
    let read = lines.iter().find_map(|line| {
        let (before, after) = line.split_once(R8_LINE)?;
        let processors: u64 = before.split_whitespace().last()?.parse().ok()?;
        let put: u64 = after.split_whitespace().next()?.parse().ok()?;
        after
            .contains("put in x2APIC mode by the check and switched to xAPIC")
            .then_some((processors, put))
    });
    match read {
        Some((_, 1)) => None,
        Some((processors, 0)) if processors == 1 || !own_model => None,
        _ => Some(NEVER.to_owned()),
    }
}

/// What check R8's processors line says instead in x2APIC mode
/// (`ferrix.apic=x2apic`), where every processor is put there and none is
/// switched back.
const X2APIC_ALL: &str =
    "processors looked at their local APIC's mode before using it; all run in x2APIC mode";

/// What the kernel prints for each interrupt request a check makes its unit
/// refuse, before the reason.
const PROVOKED_INTERRUPT: &str = " is made to send an interrupt its unit refuses with reason ";

/// Why an x86-64 boot did not show interrupt remapping whole, if it did not.
///
/// Every x86-64 machine this tool boots has a VT-d unit that remaps
/// (`INTEL_IOMMU`) on the patched QEMU, an `edu` and a console on the I/O
/// APIC, so every check of `docs/NVIDIA.md` §12.3 must have run and said it
/// held, and the interrupt requests the checks made the unit refuse must be
/// exactly R1's and R2's 0x25 and R3's 0x26: any other reason fails by name.
///
/// Verifies: L.iommu.50, L.iommu.54, `L.x86_64.129`, `L.x86_64.130`, `L.x86_64.131`
fn remap_problem(
    arch: Arch,
    own_model: bool,
    lines: &[String],
    not_built: &[&str],
) -> Option<String> {
    if arch != Arch::X86_64 {
        return None;
    }
    if let Some(line) = lines
        .iter()
        .find(|line| line.contains("remapping not enabled"))
    {
        return Some(format!(
            "interrupt remapping was not enabled: `{}`",
            line.trim()
        ));
    }
    // Check R8 switches a processor back to xAPIC mode, which a boot in
    // x2APIC mode (`ferrix.apic=x2apic`) has no use for: there every
    // processor must say it runs in x2APIC mode instead.
    let x2apic = lines.iter().any(|line| line.contains(X2APIC_ALL));
    for (text, problem) in REMAP_LINES {
        if not_built.contains(&text) {
            continue;
        }
        if !lines.iter().any(|line| line.contains(text)) {
            return Some(problem.to_owned());
        }
    }
    if !x2apic && let Some(problem) = r8_problem(own_model, lines) {
        return Some(problem);
    }
    let mut reasons: Vec<&str> = lines
        .iter()
        .filter_map(|line| line.split(PROVOKED_INTERRUPT).nth(1))
        .filter_map(|rest| rest.split_whitespace().next())
        .collect();
    reasons.sort_unstable();
    if reasons != ["0x25", "0x25", "0x26"] {
        return Some(format!(
            "the checks provoked interrupt faults with reasons {reasons:?}, where R1, R2 and R3 \
             provoke 0x25, 0x25 and 0x26"
        ));
    }
    None
}

/// What stage 10's `config` line says when `device_aperture` reported
/// `pci-testdev`'s 8 GiB BAR whole (`docs/NVIDIA.md` §12.1, check W1).
const ABOVE_4_GIB: &str = " 1 above 4 GiB and longer than it";

/// What the last `config` line says when the breach check (W7) found the
/// command register it rewrote.
const BREACH_FOUND: &str = "a COMMAND rewritten behind the kernel was found and its node refused";

/// Why a boot did not run stage 10's configuration window checks whole, if
/// it did not.
///
/// The kernel prints them on every boot that runs its checks. Every x86-64
/// machine this tool boots carries `pci-testdev,membar=8G` (`attach_rng`), so
/// there `device_aperture` must have reported one aperture above 4 GiB and
/// longer than it; and on every machine the breach check must have found
/// the command register it rewrote.
///
/// Verifies: L.device.24, L.device.25
fn config_problem(arch: Arch, lines: &[String]) -> Option<String> {
    let Some(apertures) = lines.iter().find(|line| {
        line.contains("  config   ") && line.contains("reported whole by device_aperture")
    }) else {
        return Some("the kernel never printed its configuration window line".to_owned());
    };
    if arch == Arch::X86_64 && !apertures.contains(ABOVE_4_GIB) {
        return Some(format!(
            "device_aperture did not report pci-testdev's BAR above 4 GiB whole: `{}`",
            apertures.trim()
        ));
    }
    if !lines.iter().any(|line| line.contains(BREACH_FOUND)) {
        return Some("the configuration breach check did not find what it rewrote".to_owned());
    }
    None
}

/// What stage 10's IOMMU discovery prints after the number of PCI functions
/// firmware puts behind a unit.
const BEHIND_IOMMU: &str = " PCI functions behind one";

/// What it prints after the number of functions placed behind a unit that
/// does not translate.
const UNTRANSLATED: &str = " of them untranslated";

/// What it prints after the number of functions whose description it could
/// not follow.
const UNRESOLVED: &str = " unresolved";

/// What it prints after the number of functions firmware puts behind no
/// unit.
const BYPASSING: &str = " bypassing";

/// What a virtio function that ignores the unit covering it is said to do.
const GOES_ROUND: &str = " goes round the unit at ";

/// QEMU's RISC-V `virt` machine as the RV64 port boots it: the device tree
/// alone, since the kernel reads no ACPI on RISC-V yet, and the AIA's APLIC
/// and IMSIC files in place of the PLIC, for PCI functions' MSIs
/// (docs/riscv64.md). The CPU has to have Ssaia and Smaia for them:
/// [`default_arm_cpu`].
pub(crate) const RISCV_VIRT_MACHINE: [&str; 2] = ["-machine", "virt,acpi=off,aia=aplic-imsic"];

/// The `virt` machine the Arm architectures boot, with an `SMMUv3` for stage
/// 10's IOMMU domains, and stage 2 on it, which those domains are made of.
///
/// `virt` turns stage 2 on by default only from QEMU 9.2 ("Default to
/// two-stage SMMU from virt-9.2"); from 8.1, when the device gained it, to 9.1
/// it offers stage 1 alone unless asked. 9.2's machine sets "nested" itself,
/// after the global, so asking changes nothing there. Before 8.1 the property
/// does not exist and QEMU refuses it.
pub(crate) const VIRT_MACHINE: [&str; 4] = [
    "-global",
    "arm-smmuv3.stage=2",
    "-machine",
    "virt,iommu=smmuv3",
];

/// Why a boot that reached the marker still failed IOMMU discovery, if it did.
///
/// Every machine this tool boots has an IOMMU it configured — `intel-iommu` on
/// `q35`, `iommu=smmuv3` on `virt` — and firmware that describes it. A boot that
/// places no PCI function behind one has lost that description, and one that
/// leaves a function unresolved reads it differently from the firmware that
/// wrote it.
///
/// Verifies: L.iommu.2, L.iommu.46
fn iommu_problem(arch: Arch, lines: &[String]) -> Option<String> {
    let Some(line) = lines.iter().find(|line| line.contains(BEHIND_IOMMU)) else {
        return Some("the kernel never reported where its IOMMUs are".to_owned());
    };
    if !count_before(line, BEHIND_IOMMU).is_some_and(|count| count > 0) {
        return Some(format!(
            "no PCI function was placed behind an IOMMU: `{}`",
            line.trim()
        ));
    }
    // A line without the untranslated count is one from before units that
    // only remap; one with it must say 0 on x86-64, whose machine has one
    // unit that translates (an Arm device tree SMMU is left alone).
    if line.contains(UNTRANSLATED)
        && line.contains(" VT-d units")
        && !line.contains(" 0 VT-d units")
        && count_before(line, UNTRANSLATED) != Some(0)
    {
        return Some(format!(
            "a PCI function was placed behind a VT-d unit that does not translate: `{}`",
            line.trim()
        ));
    }
    if count_before(line, UNRESOLVED) != Some(0) {
        return Some(format!(
            "an IOMMU description could not be followed: `{}`",
            line.trim()
        ));
    }
    // Every function on these machines is behind their unit, the ones below
    // a root port included (`docs/NVIDIA.md` §2.3): one counted bypassing
    // is a description the kernel misread as naming nothing. ARMv7-A's
    // virtio devices go round theirs, for U-Boot's sake (`attach_rng`), so
    // there it is exactly those, each said by name with its stream: all but
    // the host bridge.
    let round = if arch == Arch::Armv7a {
        let said = lines
            .iter()
            .filter(|line| line.contains(GOES_ROUND) && line.contains(" as stream 0x"))
            .fold(0_u32, |count, _| count + 1);
        if said == 0 || count_before(line, BEHIND_IOMMU) != Some(1) {
            return Some(format!(
                "not every virtio device was seen to go round the IOMMU: `{}`",
                line.trim()
            ));
        }
        said
    } else {
        0
    };
    if count_before(line, BYPASSING) != Some(round) {
        return Some(format!(
            "a PCI function was placed behind no IOMMU: `{}`",
            line.trim()
        ));
    }
    None
}

/// What every `--amd-vi` boot must print of its AMD-Vi unit and the checks
/// run on it (`docs/AMD-VI.md` §5.1), each by the words that say it held.
const AMDVI_LINES: [(&str, &str); 11] = [
    (
        "translating (three-level), commands and event log on, remapping on (512 entries per \
         function, 32-bit format), exclusion range off; 65536 device table entries blocked by \
         default",
        "the AMD-Vi unit never said it translates and remaps with every entry blocked",
    ),
    (
        " 1 AMD-Vi units; ",
        "the kernel never placed functions behind the AMD-Vi unit",
    ),
    (
        "device_isolation asked of pci ",
        "L.device.55's check never asked device_isolation of a node before any pin",
    ),
    (
        "edu on AMD-Vi: its write with no domain refused and recorded; an IVMD identity domain",
        "the AMD-Vi DMA checks on edu (A1, A8, the unpin) never said they held",
    ),
    (
        "edu's forged messages refused on AMD-Vi",
        "checks R1 to R3 never refused edu's forged messages on AMD-Vi",
    ),
    (
        "sampled device table entries no function holds read blocked",
        "the AMD-Vi tables and commands check never said it held",
    ),
    (
        "the console's I/O APIC line converted: vector",
        "the console's I/O APIC line was never converted on AMD-Vi",
    ),
    (
        " 1 out-of-domain writes faulted",
        "the out-of-domain probe's write was not faulted on AMD-Vi",
    ),
    (
        " 0 DMA faults recorded that no check provoked",
        "the end-of-boot audit read a fault no check provoked on AMD-Vi",
    ),
    (
        "the isolated-interrupts mark set on",
        "check R10 never showed the isolated-interrupts mark on AMD-Vi",
    ),
    (
        ", exempt under D10, was refused a pin and bus mastering",
        "D10's exempt function was never shown refused a pin and bus mastering",
    ),
];

/// Why an `--amd-vi` boot did not show its AMD-Vi unit whole, if it did not.
///
/// Verifies: L.iommu.84
fn amdvi_problem(lines: &[String]) -> Option<String> {
    AMDVI_LINES.iter().find_map(|(text, problem)| {
        (!lines.iter().any(|line| line.contains(text))).then(|| (*problem).to_owned())
    })
}

/// What the kernel prints of a VT-d unit that translates with three-level
/// tables, QEMU's default, and with four, which `--vtd-aw48` offers.
const WALKS: [&str; 2] = ["translating (three-level)", "translating (four-level)"];

/// Why an x86-64 boot's VT-d unit did not walk the tables the machine was
/// given: four-level under `--vtd-aw48` (QEMU's `aw-bits=48` offers both,
/// and the widest is taken), three-level otherwise.
///
/// Verifies: L.iommu.60
fn walk_problem(arch: Arch, args: &Args, lines: &[String]) -> Option<String> {
    if arch != Arch::X86_64 {
        return None;
    }
    let [three, four] = WALKS;
    let (wanted, other) = if args.vtd_aw48 {
        (four, three)
    } else {
        (three, four)
    };
    if lines.iter().any(|line| line.contains(other))
        || !lines.iter().any(|line| line.contains(wanted))
    {
        return Some(format!("the VT-d unit never said `{wanted}`"));
    }
    None
}

/// What stage 10's run check prints once its cases held on a VT-d domain
/// whose unit takes 2 MiB entries (`src/kernel/core/iommu/blocks_check.rs`).
const RUNS: &str = "runs: two aligned runs pinned as 2 MiB entries";

/// Why an x86-64 boot under QEMU's VT-d did not run stage 10's 2 MiB run
/// cases: QEMU's unit always offers `CAP.SLLPS` 2 MiB, so a boot without the
/// line skipped them.
///
/// Verifies: L.iommu.105, L.iommu.106
fn runs_problem(arch: Arch, lines: &[String]) -> Option<String> {
    (arch == Arch::X86_64 && !lines.iter().any(|line| line.contains(RUNS)))
        .then(|| format!("stage 10 never said `{RUNS}`"))
}

/// What stage 10's PCI check prints after the number of writes outside a
/// translated domain that its unit faulted.
const FAULTED: &str = " out-of-domain writes faulted";

/// What the kernel prints when it leaves an `SMMUv3` alone for having no stage 2.
const NO_STAGE_2: &str = "left alone: it has no AArch64 stage 2";

/// What stage 10's PCI check prints when the host bridges came from the device
/// tree rather than ACPI's MCFG.
const DEVICE_TREE_HOSTS: &str = " device-tree hosts";

/// What the stage 12 check prints when it wrote the third disk.
const STAGE12_WROTE: &str = "btrfs-rw vdc written";

/// What the mount namespace line ends with when it saw the detach's
/// write-out reach that disk.
const MNTNS_COMMITTED: &str = "on the disk after the detach";

/// Why a boot whose stage 12 check wrote the third disk did not show the
/// mount namespace check's write-out reaching it, if it did not.
///
/// The `mntns` line (FX-0887) passes on a machine with no third disk and
/// says so; on one with it, the write-out of a btrfs inside a detached
/// subtree is the evidence the N2 review asked N3 for
/// (`docs/NAMESPACES.md` §12), and it must not go missing quietly.
fn namespace_problem(lines: &[String]) -> Option<String> {
    if !lines.iter().any(|line| line.contains(STAGE12_WROTE)) {
        return None;
    }
    match lines.iter().find(|line| line.contains("  mntns   ")) {
        None => Some(
            "the stage 12 disk was written, and the kernel never reported on mount namespaces"
                .to_owned(),
        ),
        Some(line) if line.contains(MNTNS_COMMITTED) => None,
        Some(line) => Some(format!(
            "the stage 12 disk was written, and the mount namespace check did not show a \
             detached subtree's write-out reach it: `{}`",
            line.trim()
        )),
    }
}

/// What the `xstate` line ends with when a signal frame's poisoned `XSAVE`
/// header came back through `rt_sigreturn` without a fault.
const XSTATE_SURVIVED: &str = "without a fault";

/// Why an x86-64 boot on this tool's own model did not show a poisoned
/// `XSAVE` header come back safely, if it did not.
///
/// The `xstate` line has a quiet variant, for a processor with no `XSAVE`
/// area in its frames, which the coverage suite's `qemu64` is meant to be
/// and names with `FERRIX_X86_CPU`. [`x86_cpu`]'s model has AVX, so there
/// the line with the survived return is the evidence for `L.x86_64.122` the
/// certification review asked be kept, and it must not go missing quietly.
fn xstate_problem(arch: Arch, own_model: bool, lines: &[String]) -> Option<String> {
    if arch != Arch::X86_64 || !own_model {
        return None;
    }
    match lines.iter().find(|line| line.contains("  xstate   ")) {
        None => Some("the kernel never reported on its signal frames' XSAVE header".to_owned()),
        Some(line) if line.contains(XSTATE_SURVIVED) => None,
        Some(line) => Some(format!(
            "on a model with AVX, the XSAVE signal-frame check did not show a poisoned header \
             come back without a fault: `{}`",
            line.trim()
        )),
    }
}

/// What stage 10's devmgr line ends with.
const DEVMGR_FAILED: &str = " failed";

/// Why a boot whose image carries `devmgr` failed to start its drivers, if
/// it did: the devmgr line must say at least one started and none failed.
/// Every machine this tool boots has a virtio-blk disk for it. An image
/// without `devmgr` prints that it was not started, which is not a failure.
fn devmgr_problem(lines: &[String]) -> Option<String> {
    // The kernel's report, not its line for `ferrix.unisolated`, which
    // comes first on a boot with the word, nor a user kernel's lines
    // on starting it and checking starter handles, which precede the count.
    let Some(line) = lines.iter().find(|line| {
        line.contains("  devmgr   ")
            && !line.contains("ferrix.unisolated")
            && !line.contains("kept back")
            && !line.contains("started: its channels")
            && !line
                .trim_end()
                .ends_with("devmgr   missing and wrong-type starters refused")
    }) else {
        return Some("the kernel never reported on devmgr".to_owned());
    };
    if line.contains("not started") {
        return None;
    }
    let started = line
        .split(" started")
        .next()
        .and_then(|before| before.rsplit(' ').next())
        .and_then(|count| count.parse::<u32>().ok());
    let failed = count_before(line, DEVMGR_FAILED);
    match (started, failed) {
        (Some(started), Some(0)) if started > 0 => None,
        _ => Some(format!(
            "devmgr started no driver, or one failed: `{}`",
            line.trim()
        )),
    }
}

/// The kernel's line for `ferrix.unisolated` (`discovery/devmgr.rs`).
const UNISOLATED_SAID: &str = "devmgr   ferrix.unisolated: devmgr may start drivers";

/// devmgr's line for each device it starts only under the word
/// (`devmgr-proto::admission`).
const UNISOLATED_STARTED: &str = "devmgr   UNISOLATED: ";

/// devmgr's count of them.
const UNISOLATED_COUNTED: &str = " devices started under ferrix.unisolated";

/// Why a boot's `ferrix.unisolated` lines are wrong, if they are
/// (`docs/DMA-GATE.md`, `L.device.58`, `L.device.59`).
///
/// Every ARMv7-A image carries the word (outside the claim, the customer's
/// G4), so its boot must say it, and devmgr must say each device it starts
/// so and count them. A boot without the word must have no device started
/// so: on x86-64 and AArch64 every bus master is isolated on QEMU's
/// machines, and one that is not is refused, which `devmgr_problem` fails.
///
/// Verifies: L.device.58, L.device.59
fn unisolated_problem(arch: Arch, lines: &[String]) -> Option<String> {
    let said = lines.iter().any(|line| line.contains(UNISOLATED_SAID));
    let started = lines
        .iter()
        .filter(|line| line.contains(UNISOLATED_STARTED))
        .count();
    if !said {
        if arch == Arch::Armv7a {
            return Some(format!(
                "the ARMv7-A image's boot never said `{UNISOLATED_SAID}`"
            ));
        }
        return (started != 0).then(|| {
            format!("devmgr started {started} devices unisolated on a boot without the word")
        });
    }
    let counted = lines
        .iter()
        .find_map(|line| {
            let before = line.split(UNISOLATED_COUNTED).next()?;
            line.contains(UNISOLATED_COUNTED)
                .then(|| before.rsplit(' ').next()?.parse::<usize>().ok())
                .flatten()
        })
        .unwrap_or(0);
    if counted != started || (arch == Arch::Armv7a && started == 0) {
        return Some(format!(
            "under ferrix.unisolated devmgr said {started} devices started unisolated and \
             counted {counted}"
        ));
    }
    None
}

/// Why a boot on a machine whose IOMMU translates still failed the stage 10
/// exit criterion's out-of-domain check, if it did.
///
/// On the machines this tool boots, x86-64, AArch64 and RV64 send the entropy
/// device's DMA through a translated domain (RV64's through its RISC-V IOMMU,
/// found from the device tree, which is RV64's only description). ARMv7-A does not — U-Boot keeps
/// its virtio devices from offering the platform's translation, which the exit
/// criterion states as degraded trusted mode — so it is not asked.
///
/// Nor is an AArch64 boot that found its PCI hosts in the device tree, which
/// `FERRIX_ARM_MACHINE=acpi=off` asks for: the kernel brings an `SMMUv3` up
/// from ACPI's IORT alone (`src/kernel/core/iommu.rs`), so on that path it is
/// ARMv7-A's case, and says so in the same degraded-trusted-mode line. The
/// coverage suite boots it for the Pixel 7's path, which has no ACPI.
///
/// Verifies: L.iommu.7, L.iommu.10, L.iommu.35, L.iommu.36, L.iommu.46, L.iommu.58, H.DMA.2
fn fault_problem(arch: Arch, lines: &[String], user_kernel: bool) -> Option<String> {
    if arch == Arch::Armv7a {
        return None;
    }
    // The planted write of the virtio-rng probe, which M6 took out of a user kernel: its
    // count reads zero, or the probe is back. A stray fault is `iommu_problem`'s, held as ever.
    if user_kernel {
        let line = lines.iter().find(|line| line.contains(FAULTED))?;
        if count_before(line, FAULTED) == Some(0) {
            println!(
                "  {arch}: test-boot: NOT RUN under personality=user: the out-of-domain write: \
                 the probe is M6's cut, BACKLOG's SH.2"
            );
            return None;
        }
        return Some(format!(
            "a user kernel planted an out-of-domain write, a probe M6 took out of it: `{}`",
            line.trim()
        ));
    }
    // RV64's PCI always comes from the device tree, and its RISC-V IOMMU is
    // brought up there, so the write is required of it.
    if let Some(line) = lines
        .iter()
        .find(|line| arch != Arch::Riscv64 && line.contains(DEVICE_TREE_HOSTS))
    {
        println!(
            "  {arch}: the out-of-domain write check was skipped: PCI came from the device \
             tree, where no SMMUv3 is brought up (`{}`)",
            line.trim()
        );
        return None;
    }
    // A QEMU whose SMMUv3 offers no stage 2 leaves the unit alone, and the
    // kernel says so and why: there is no translated domain for a write to
    // fault in. That is the QEMU's, not the kernel's, and the check says what
    // it needs rather than failing.
    if let Some(line) = lines.iter().find(|line| line.contains(NO_STAGE_2)) {
        println!(
            "  {arch}: the out-of-domain write check was skipped: the SMMUv3 offers no stage 2 \
             (`{}`), which needs QEMU 8.1 or later",
            line.trim()
        );
        return None;
    }
    let Some(line) = lines.iter().find(|line| line.contains(FAULTED)) else {
        return Some("the kernel never reported an out-of-domain write".to_owned());
    };
    if count_before(line, FAULTED).is_some_and(|count| count > 0) {
        None
    } else {
        Some(format!(
            "no write outside a translated domain faulted: `{}`",
            line.trim()
        ))
    }
}

/// The lift's milestone 2 (`docs/microkernel/M5-LIFT.md` §7): the kernel's marker names
/// `personality=user`, and after it the built-in program's line and its exit.
pub(crate) fn test_linuxd(arch: Arch, image: &Path, kernel: &Path, args: &Args) -> Result<()> {
    let watched = watch(arch, image, kernel, args, "linuxd   ended")?;
    let log = watched.log.display();
    match watched.verdict {
        Verdict::Reached => {}
        Verdict::Panicked => return Err(panicked(arch, &watched.log)),
        Verdict::Silent => {
            return Err(Error::new(format!(
                "{arch}: linuxd never ended within {}s.\n  Serial output is in {log}",
                args.timeout
            )));
        }
    }
    let saw = |text: &str| watched.lines.iter().any(|line| line.contains(text));
    for want in [
        "personality=user",
        "linuxd   started",
        "lift-calls 21 refusals held",
        "hello from ring 3",
        "exited with 42",
    ] {
        if !saw(want) {
            return Err(Error::new(format!(
                "{arch}: `{want}` is missing.\n  Serial output is in {log}"
            )));
        }
    }
    if saw(SUCCESS_MARKER) {
        return Err(Error::new(format!(
            "{arch}: a personality=user boot printed the reference's marker.\n  Serial output is in {log}"
        )));
    }
    println!("  {arch}: linuxd served a static program's write and exit");
    Ok(())
}

/// `btrfsd`'s first tranche, by [`crate::shell::BTRFSD_SCRIPT`].
pub(crate) fn test_btrfsd(arch: Arch, image: &Path, kernel: &Path, args: &Args) -> Result<()> {
    let watched = watch(arch, image, kernel, args, crate::shell::EXITED)?;
    let log = watched.log.display();
    match watched.verdict {
        Verdict::Reached => {}
        Verdict::Panicked => return Err(panicked(arch, &watched.log)),
        Verdict::Silent => {
            return Err(Error::new(format!(
                "{arch}: the script never ended within {}s.\n  Serial output is in {log}",
                args.timeout
            )));
        }
    }
    let saw = |text: &str| watched.lines.iter().any(|line| line.contains(text));
    for want in [
        "btrfsd   up",
        "btrfsd started, its image's digest checked",
        "btrfsd-row: mount status 0",
        "btrfsd-row: writable mount status 0",
        "btrfsd-row: wrote through-the-server",
        "btrfsd-row: survives its first name through-the-server",
        "btrfsd-row: appended 24",
        // The fixture's own bytes, `gen-btrfs-fixtures.py`'s big.txt, through two
        // compressed extents and one uncompressed.
        "d17580e20349ef31c084eef73acdd0ea1f3c0a664e704b1729c9081bd13c65d0  /mnt/big.txt",
    ] {
        if !saw(want) {
            return Err(Error::new(format!(
                "{arch}: `{want}` is missing.\n  Serial output is in {log}"
            )));
        }
    }
    if saw("btrfsd-row: could not read") || !saw("btrfsd-row: read ") {
        return Err(Error::new(format!(
            "{arch}: the files did not read.\n  Serial output is in {log}"
        )));
    }
    crate::btrfs_check::Checker::required()?.run(&btrfs_disk::blank_path(arch), arch)?;
    println!(
        "  {arch}: a volume served by btrfsd, read and written by a program, and btrfs check passes"
    );
    Ok(())
}

/// `btrfsd` under `blk-victim`, by [`crate::shell::BTRFSD_RESTART_SCRIPT`].
/// Verifies: `L.device.81`, `L.device.82`, `L.device.83`
#[expect(
    clippy::too_many_lines,
    reason = "one row, each of its judgements in the order the serial line gives them"
)]
pub(crate) fn test_btrfsd_restart(
    arch: Arch,
    image: &Path,
    kernel: &Path,
    args: &Args,
) -> Result<()> {
    let watched = watch(arch, image, kernel, args, crate::shell::EXITED)?;
    let log = watched.log.display();
    match watched.verdict {
        Verdict::Reached => {}
        Verdict::Panicked => return Err(panicked(arch, &watched.log)),
        Verdict::Silent => {
            return Err(Error::new(format!(
                "{arch}: a request hung: the script never ended within {}s.\n  Serial output is in {log}",
                args.timeout
            )));
        }
    }
    let saw = |text: &str| watched.lines.iter().any(|line| line.contains(text));
    // The victim driver's refusals, each its own exit status (L.device.82, BA.4).
    for (status, rule) in [
        (70, "vmo_hold took a handle without its rights"),
        (71, "vmo_hold took a VMO past its bound"),
        (72, "vmo_hold took a sealed VMO"),
        (
            73,
            "a driver's job is not measured: a plain VMO became an image",
        ),
    ] {
        if saw(&format!(": exit status {status}")) {
            return Err(Error::new(format!(
                "{arch}: {rule}.\n  Serial output is in {log}"
            )));
        }
    }
    // What every sector reads as, over 32 MiB: its number, in 512 bytes.
    let mut sectors = Vec::with_capacity(32 * 1024 * 1024);
    for sector in 0_u64..65_536 {
        for _ in 0..64 {
            sectors.extend_from_slice(&sector.to_le_bytes());
        }
    }
    let want = crate::sha256::hex(&sectors);
    let prefix = crate::sha256::hex(sectors.get(..900 * 4096).unwrap_or(&sectors));
    for wanted in [
        format!("{prefix}  -"),
        format!("{want}  /dev/vdc"),
        "btrfsd-row: vdc read status 0".to_owned(),
        "vda is back".to_owned(),
    ] {
        if !saw(&wanted) {
            return Err(Error::new(format!(
                "{arch}: `{wanted}` is missing.\n  Serial output is in {log}"
            )));
        }
    }
    // Who paid for a driver's sparse VMOs (H.1): vdb's and vdc's megabytes commit
    // when this server holds them, on their job and not on this server's.
    let holds = |disk: &str| -> Option<u64> {
        let wanted = format!("btrfsd   {disk} is up; this server holds ");
        watched.lines.iter().find_map(|line| {
            let (_, tail) = line.split_once(wanted.as_str())?;
            tail.split(' ').next()?.parse().ok()
        })
    };
    match (holds("vda"), holds("vdc")) {
        (Some(first), Some(last)) if last < first + 1024 => {}
        (first, last) => {
            return Err(Error::new(format!(
                "{arch}: a driver's VMOs were charged to the server: it held {first:?} KiB after vda and {last:?} KiB after vdc.\n  Serial output is in {log}"
            )));
        }
    }
    if saw("btrfsd-row: vdb read status 0") || !saw("btrfsd-row: vdb read status") {
        return Err(Error::new(format!(
            "{arch}: a hung driver's disk did not answer an error.\n  Serial output is in {log}"
        )));
    }
    // A dead driver's pins stay until its device's next driver has been accepted
    // (BD.1): not at its death or quiesce, not at the next driver's pin.
    let line_of = |text: &str| watched.lines.iter().position(|line| line.contains(text));
    let back = line_of("vda is back");
    let released = line_of("pages a dead driver's device could still write went back");
    match (back, released) {
        (Some(back), Some(released)) if released > back => {}
        _ => {
            return Err(Error::new(format!(
                "{arch}: a dead driver's pins went back before its next driver was accepted, or never.\n  Serial output is in {log}"
            )));
        }
    }
    // A dead driver's memory goes with it (H.4): what the drivers' job holds after
    // its last restart is what it held after its first.
    let held: Vec<u64> = watched
        .lines
        .iter()
        .filter_map(|line| {
            let (_, tail) = line.split_once("the drivers hold ")?;
            tail.split(' ').next()?.parse().ok()
        })
        .collect();
    let (Some(first), Some(last)) = (held.first(), held.last()) else {
        return Err(Error::new(format!(
            "{arch}: no restart said what the drivers hold.\n  Serial output is in {log}"
        )));
    };
    if held.len() < 2 || *last > first.saturating_add(512) {
        return Err(Error::new(format!(
            "{arch}: a dead driver's memory stayed: the drivers hold {held:?} KiB after each restart.\n  Serial output is in {log}"
        )));
    }
    // A dead job's charge ends with it, so no job's figure shows a hold left behind: the
    // kernel's own count of what servers hold (H.4, ledger 6803 hb7's successor).
    let pages: Vec<u64> = watched
        .lines
        .iter()
        .filter_map(|line| {
            let (_, tail) = line.split_once("a next driver accepted; ")?;
            tail.split(' ').next()?.parse().ok()
        })
        .collect();
    // Each restart replaces a ring of the same size, and the line is said only when the figure
    // moves: what was said before the first restart is what stands after the last.
    let first_restart = watched
        .lines
        .iter()
        .position(|line| line.contains("the drivers hold "))
        .unwrap_or(watched.lines.len());
    let before: Vec<u64> = watched
        .lines
        .iter()
        .take(first_restart)
        .filter_map(|line| {
            let (_, tail) = line.split_once("a next driver accepted; ")?;
            tail.split(' ').next()?.parse().ok()
        })
        .collect();
    let (Some(baseline), Some(last)) = (before.last(), pages.last()) else {
        return Err(Error::new(format!(
            "{arch}: no driver's acceptance said what servers hold.\n  Serial output is in {log}"
        )));
    };
    if last > baseline {
        return Err(Error::new(format!(
            "{arch}: a dead driver's holds stayed: servers hold {pages:?} pages at each acceptance.\n  Serial output is in {log}"
        )));
    }
    println!(
        "  {arch}: requests went over {} restarts, a hang answered an error, and the drivers hold {held:?} KiB",
        held.len()
    );
    Ok(())
}

/// The lift's milestone 4, by [`crate::shell::LIFT_SCRIPT`].
pub(crate) fn test_lift_script(arch: Arch, image: &Path, kernel: &Path, args: &Args) -> Result<()> {
    let watched = watch(arch, image, kernel, args, crate::shell::EXITED)?;
    let log = watched.log.display();
    match watched.verdict {
        Verdict::Reached => {}
        Verdict::Panicked => return Err(panicked(arch, &watched.log)),
        Verdict::Silent => {
            return Err(Error::new(format!(
                "{arch}: the lift's script never ended within {}s.\n  Serial output is in {log}",
                args.timeout
            )));
        }
    }
    let mut remaining = watched.lines.iter();
    for want in crate::shell::LIFT_EXPECTED {
        if !remaining.any(|line| line.contains(want)) {
            return Err(Error::new(format!(
                "{arch}: the lift's script is missing `{want}`.\n  Serial output is in {log}"
            )));
        }
    }
    println!("  {arch}: fork, exec, pipes and signals through linuxd");
    Ok(())
}

/// F-129's row, by [`crate::shell::REFUSED_FORK_SCRIPT`]: a fork whose ring-0 process is
/// refused reaches the forking program as `EAGAIN`, and leaves nothing.
pub(crate) fn test_refused_fork(
    arch: Arch,
    image: &Path,
    kernel: &Path,
    args: &Args,
) -> Result<()> {
    let watched = watch(arch, image, kernel, args, crate::shell::EXITED)?;
    let log = watched.log.display();
    match watched.verdict {
        Verdict::Reached => {}
        Verdict::Panicked => return Err(panicked(arch, &watched.log)),
        Verdict::Silent => {
            return Err(Error::new(format!(
                "{arch}: the refused fork's script never ended within {}s.\n  Serial output is in {log}",
                args.timeout
            )));
        }
    }
    if let Some(line) = watched
        .lines
        .iter()
        .find(|line| line.contains("refused-fork: F-129: "))
    {
        return Err(Error::new(format!(
            "{arch}: {line}.\n  Serial output is in {log}"
        )));
    }
    let mut remaining = watched.lines.iter();
    for want in crate::shell::REFUSED_FORK_EXPECTED {
        if !remaining.any(|line| line.contains(want)) {
            return Err(Error::new(format!(
                "{arch}: the refused fork's script is missing `{want}`.\n  Serial output is in {log}"
            )));
        }
    }
    println!("  {arch}: a fork refused below reached its program as EAGAIN and left nothing");
    Ok(())
}

pub(crate) fn test_shell(arch: Arch, image: &Path, kernel: &Path, args: &Args) -> Result<()> {
    println!(
        "  {arch}: running the built-in script under QEMU (timeout {}s)",
        args.timeout
    );
    let watched = watch(arch, image, kernel, args, crate::shell::EXITED)?;
    let log = watched.log.display();
    // A `personality=user` boot has no reference marker: its checks that run
    // a Linux program are not built, and the line that says so names it, which
    // no other kernel's does (`docs/microkernel/M5-LIFT.md` §7, ledger 5714 (20)).
    let after_boot = watched
        .lines
        .iter()
        .position(|line| reached(line, SUCCESS_MARKER))
        .and_then(|at| watched.lines.get(at..))
        .unwrap_or_default();

    if let Some(line) = after_boot
        .iter()
        .find(|line| line.contains(crate::shell::NOT_STARTED))
    {
        return Err(Error::new(format!(
            "{arch}: {}\n  Serial output is in {log}",
            line.trim()
        )));
    }
    match watched.verdict {
        Verdict::Reached => {}
        Verdict::Panicked => return Err(panicked(arch, &watched.log)),
        Verdict::Silent => {
            return Err(Error::new(format!(
                "{arch}: the shell never exited within {}s.\n  Serial output is in {log}",
                args.timeout
            )));
        }
    }

    let mut remaining = after_boot.iter();
    for want in crate::shell::EXPECTED {
        if !remaining.any(|line| line.trim_end() == *want) {
            return Err(Error::new(format!(
                "{arch}: the script's output is missing `{want}`, or it came out of order.\n  \
                 Serial output is in {log}"
            )));
        }
    }
    let status = format!("{} {}", crate::shell::EXITED, crate::shell::STATUS);
    if !after_boot.iter().any(|line| line.trim() == status) {
        return Err(Error::new(format!(
            "{arch}: the shell did not exit with {}.\n  Serial output is in {log}",
            crate::shell::STATUS
        )));
    }
    println!(
        "  {arch}: the shell ran the script and exited with {}",
        crate::shell::STATUS
    );
    Ok(())
}

/// What crossed the seam over the whole run, as the kernel counted it: the
/// second "seam measured" row's line (`docs/OPAQUE-KERNEL.md`, S0), from the
/// command that read it rather than the echo of the command.
fn print_seam(arch: Arch, after_boot: &[String]) {
    if let Some(line) = after_boot
        .iter()
        .find(|line| line.contains("seam syscalls ") && !line.contains("cat "))
    {
        let counters = line
            .get(line.find("seam syscalls").unwrap_or(0)..)
            .unwrap_or(line);
        println!("  {arch}: {}", counters.trim_end());
    }
}

/// Boot an image whose kernel runs `vfs::commands(carried)`, and judge each
/// command by its status and its output.
///
/// As with [`test_shell`], only what follows the boot marker counts.
pub(crate) fn test_vfs(
    arch: Arch,
    carried: crate::vfs::Utilities,
    image: &Path,
    kernel: &Path,
    args: &Args,
) -> Result<()> {
    let commands = crate::vfs::COMMANDS;
    let applets = &crate::vfs::applets(carried)[..];
    let shell = crate::vfs::SHELL;
    let utilities = crate::vfs::utilities(carried);
    let seam = crate::vfs::SEAM;
    println!(
        "  {arch}: running {} programs, {} applets, {} shell and {} uutils commands \
         under QEMU (timeout {}s)",
        commands.len(),
        applets.len(),
        shell.len(),
        utilities.len(),
        args.timeout
    );
    let watched = watch(arch, image, kernel, args, crate::vfs::DONE)?;
    let log = watched.log.display();
    let after_boot = watched
        .lines
        .iter()
        .position(|line| reached(line, SUCCESS_MARKER))
        .and_then(|at| watched.lines.get(at..))
        .unwrap_or_default();
    let ending = match watched.verdict {
        Verdict::Reached => None,
        Verdict::Panicked => Some("the kernel panicked".to_owned()),
        Verdict::Silent => Some(format!(
            "the programs did not all finish within {}s",
            args.timeout
        )),
    };

    // The exit criterion and the applets are judged and reported apart, so
    // that the criterion's line means what it did before the applets were
    // added, whatever they do.
    let groups = [
        (
            commands,
            0,
            "programs",
            "stage 8's exit programs all passed",
        ),
        (
            applets,
            commands.len(),
            "applets",
            "stage 8's applets all passed",
        ),
        (
            shell,
            commands.len() + applets.len(),
            "shell commands",
            "/bin/sh is zinc",
        ),
        (
            utilities,
            commands.len() + applets.len() + shell.len(),
            "uutils commands",
            "the uutils family ran on Ferrix",
        ),
        (
            seam,
            commands.len() + applets.len() + shell.len() + utilities.len(),
            "seam counters",
            "the seam's counters were read",
        ),
    ];
    let mut failures = Vec::new();
    for (group, first, what, all_passed) in groups {
        // A group the image does not run, uutils' in an image without it,
        // passes nothing and says nothing.
        if group.is_empty() {
            continue;
        }
        match (crate::vfs::judge(group, first, after_boot), &ending) {
            (Ok(passed), None) => {
                for line in passed {
                    println!("  {arch}: {line}");
                }
                println!("  {arch}: {all_passed}");
            }
            (Ok(_), Some(_)) => {}
            (Err(failed), _) => failures.push(format!(
                "{} of {} {what} failed:\n    {}",
                failed.len(),
                group.len(),
                failed.join("\n    ")
            )),
        }
    }
    print_seam(arch, after_boot);
    if ending.is_none() && failures.is_empty() {
        return Ok(());
    }
    let why = match (ending, failures.is_empty()) {
        (Some(ending), true) => format!("{ending}."),
        (Some(ending), false) => format!("{ending}; {}", failures.join("\n  ")),
        (None, _) => failures.join("\n  "),
    };
    Err(Error::new(format!(
        "{arch}: {why}\n  Serial output is in {log}"
    )))
}

/// Boot with a network device and require the guest's networking programs to
/// pass, one report for the lot.
///
/// The programs come from the caller rather than from a constant, because
/// their arguments hold the ports the host's servers were given a moment ago.
/// `also` judges the guest's lines after boot as a whole, for what no one
/// program's output shows -- the kernel's word that a driver was restarted.
pub(crate) fn test_net(
    arch: Arch,
    image: &Path,
    kernel: &Path,
    programs: &[crate::vfs::Command],
    args: &Args,
    also: fn(&[String]) -> std::result::Result<(), String>,
) -> Result<()> {
    println!(
        "  {arch}: running {} networking programs under QEMU (timeout {}s)",
        programs.len(),
        args.timeout
    );
    let watched = watch(arch, image, kernel, args, crate::vfs::DONE)?;
    let log = watched.log.display();
    let after_boot = watched
        .lines
        .iter()
        .position(|line| reached(line, SUCCESS_MARKER))
        .and_then(|at| watched.lines.get(at..))
        .unwrap_or_default();
    let ending = match watched.verdict {
        Verdict::Reached => None,
        Verdict::Panicked => Some("the kernel panicked".to_owned()),
        Verdict::Silent => Some(format!(
            "the programs did not all finish within {}s",
            args.timeout
        )),
    };
    let judged = crate::vfs::judge(programs, 0, after_boot)
        .and_then(|passed| also(after_boot).map(|()| passed).map_err(|why| vec![why]));
    match (judged, ending) {
        (Ok(passed), None) => {
            for line in passed {
                println!("  {arch}: {line}");
            }
            println!("  {arch}: the networking programs all passed");
            Ok(())
        }
        (Ok(_), Some(ending)) => Err(Error::new(format!(
            "{arch}: {ending}.\n  Serial output is in {log}"
        ))),
        (Err(failed), ending) => {
            let why = failed.join("\n    ");
            let ending = ending.map_or(String::new(), |ending| format!("{ending}; "));
            Err(Error::new(format!(
                "{arch}: {ending}{} of {} networking programs failed:\n    {why}\n  \
                 Serial output is in {log}",
                failed.len(),
                programs.len()
            )))
        }
    }
}

/// How a watched boot ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    /// The line being waited for arrived.
    Reached,
    /// The kernel panicked first.
    Panicked,
    /// Neither, before the timeout or before QEMU closed the port.
    Silent,
}

/// What watching a boot produced.
#[derive(Debug)]
struct Watched {
    /// Every line the guest printed, in order.
    lines: Vec<String>,
    /// How it ended.
    verdict: Verdict,
    /// How QEMU ended.
    ended: Ended,
    /// Where the serial output was saved.
    log: PathBuf,
}

/// The gate's comparison of the kernel's `build` line with its profile file
/// (`docs/BUILD-FLAGS.md`, rule 6): `tools/common/check/check-boot-line.py`
/// reads the profile the command line named with a parser of its own --
/// never this run's resolution of it (BF3 a) -- compares the line word for
/// word, refuses a build `--set` changed unless `--no-claim` says the run is
/// ad hoc (BF3 c), and ties the kernel's sha256 to the run.
fn boot_line(arch: Arch, log: &Path, kernel: &Path, args: &Args) -> Result<()> {
    let profile = args
        .kernel_profile
        .clone()
        .unwrap_or_else(|| crate::flags::DEFAULT_PROFILE.to_owned());
    let mut arguments = vec![
        "--profile".to_owned(),
        profile,
        "--arch".to_owned(),
        arch.name().to_owned(),
        "--log".to_owned(),
        log.display().to_string(),
        "--kernel".to_owned(),
        kernel.display().to_string(),
        "--manifest".to_owned(),
        paths::build_dir(arch)
            .join("image-manifest")
            .display()
            .to_string(),
    ];
    for (flag, value) in &args.sets {
        arguments.extend(["--set".to_owned(), format!("{flag}={value}")]);
    }
    if args.no_claim {
        arguments.push("--no-claim".to_owned());
    }
    let borrowed: Vec<&str> = arguments.iter().map(String::as_str).collect();
    crate::check::python_with("tools/common/check/check-boot-line.py", &borrowed).map_err(|_| {
        Error::new(format!(
            "{arch}: the gate refused the kernel's build line (said above).\n  Serial output is in {}",
            log.display()
        ))
    })
}

/// How QEMU ended: [`finish`]'s answer.
#[derive(Debug, Clone, Copy)]
struct Ended {
    /// QEMU's exit status.
    status: std::process::ExitStatus,
    /// Whether the guest powered the machine off itself, rather than QEMU
    /// being stopped from outside once the verdict was in.
    powered_off: bool,
}

/// Stage 12's exit, the boot half: boot as [`test_boot`] does, and say
/// whether the guest wrote the writable btrfs disk and read it back. The
/// caller then points host `btrfs check` at the same image.
///
/// # Errors
///
/// A boot that panicked, timed out or never reached the marker, exactly as
/// [`test_boot`] judges one, and a boot whose output says nothing about the
/// disk at all.
pub(crate) fn test_btrfs_write(
    arch: Arch,
    image: &Path,
    kernel: &Path,
    args: &Args,
) -> Result<bool> {
    let watched = watch(arch, image, kernel, args, SUCCESS_MARKER)?;
    if watched.verdict != Verdict::Reached {
        return Err(Error::new(format!(
            "{arch}: the boot did not reach the marker.\n  Serial output is in {}",
            watched.log.display()
        )));
    }
    crate::btrfs_check::guest_wrote(&watched.lines)
}

/// Boot headless, echo and save the serial port, and stop at the first line
/// containing `until`, at a panic, or at the timeout.
///
/// `kernel` is the ELF the image was built from, which is what a panic
/// report's backtrace addresses are resolved against.
fn watch(arch: Arch, image: &Path, kernel: &Path, args: &Args, until: &str) -> Result<Watched> {
    watch_hooked(arch, image, kernel, args, until, None)
}

/// Boot, and answer every line up to the first holding `until`. A boot that
/// panicked or never printed it is an error.
pub(crate) fn watch_lines(
    arch: Arch,
    image: &Path,
    kernel: &Path,
    args: &Args,
    until: &str,
) -> Result<Vec<String>> {
    let watched = watch(arch, image, kernel, args, until)?;
    match watched.verdict {
        Verdict::Reached => Ok(watched.lines),
        Verdict::Panicked => Err(panicked(arch, &watched.log)),
        Verdict::Silent => Err(Error::new(format!(
            "{arch}: `{until}` never came.\n  Serial output is in {}",
            watched.log.display()
        ))),
    }
}

/// Boot, and say whether `until` came or the kernel (or the loader)
/// panicked first, with the lines and the serial log's path. For a gate that
/// expects some boots to panic (`test-ab-boot`); neither, within the
/// timeout, is an error.
pub(crate) fn boot_until(
    arch: Arch,
    image: &Path,
    kernel: &Path,
    args: &Args,
    until: &str,
) -> Result<(bool, Vec<String>, PathBuf)> {
    let watched = watch(arch, image, kernel, args, until)?;
    match watched.verdict {
        Verdict::Reached => Ok((false, watched.lines, watched.log)),
        Verdict::Panicked => Ok((true, watched.lines, watched.log)),
        Verdict::Silent => Err(Error::new(format!(
            "{arch}: neither `{until}` nor a panic within {}s.\n  Serial output is in {}",
            args.timeout,
            watched.log.display()
        ))),
    }
}

/// Start QEMU on `image` with no serial port at all (`-serial none`), its
/// output dropped, for `test-no-com1`, which reads the log from the guest's
/// pstore region over QMP instead.
///
/// # Errors
///
/// QEMU's command could not be made or started.
pub(crate) fn spawn_without_serial(
    arch: Arch,
    image: &Path,
    kernel: &Path,
    args: &Args,
) -> Result<std::process::Child> {
    let (mut command, _network) = qemu_command(arch, image, Some(kernel), args, &Console::Absent)?;
    let _ = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
        .spawn()
        .map_err(|error| Error::new(format!("could not start QEMU: {error}")))
}

/// Have QEMU write the device tree an Arm boot of `image` with `args` would
/// give the guest to `args.dump_device_tree`, and exit: the first half of
/// `test-driver-model`'s edited tree (`docs/DRIVER-MODEL.md` §8).
///
/// # Errors
///
/// No path to dump to, QEMU failing to start, or no tree written.
pub(crate) fn dump_device_tree(arch: Arch, image: &Path, kernel: &Path, args: &Args) -> Result<()> {
    let out = args
        .dump_device_tree
        .as_deref()
        .ok_or_else(|| Error::new("no path to dump the device tree to"))?;
    let (mut command, _network) = qemu_command(arch, image, Some(kernel), args, &Console::Owned)?;
    let _ = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let output = command
        .output()
        .map_err(|error| Error::new(format!("could not start QEMU: {error}")))?;
    if !out.is_file() {
        return Err(Error::new(format!(
            "{arch}: QEMU wrote no device tree to {} ({})",
            out.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(())
}

/// [`watch`], calling `at_marker` once `until` has been printed, while QEMU
/// is still running, and returning the lines. The hook sees the lines so far
/// and may read the ones that follow ([`Watching`]). A boot that panicked or
/// never printed `until` is an error, as in `test_boot`.
pub(crate) fn watch_then(
    arch: Arch,
    image: &Path,
    kernel: &Path,
    args: &Args,
    until: &str,
    mut at_marker: impl FnMut(&mut Watching<'_>) -> Result<()>,
) -> Result<Vec<String>> {
    let watched = watch_hooked(arch, image, kernel, args, until, Some(&mut at_marker))?;
    match watched.verdict {
        Verdict::Reached => Ok(watched.lines),
        Verdict::Panicked => Err(panicked(arch, &watched.log)),
        Verdict::Silent => Err(Error::new(format!(
            "{arch}: `{until}` was not printed within {}s.\n  Serial output is in {}",
            args.timeout,
            watched.log.display()
        ))),
    }
}

/// [`watch_then`], and after `until` wait for the guest to power itself off,
/// however long that takes inside the timeout.
///
/// For a test that reads back a disk the guest wrote. The kernel commits
/// `/data` on its way to the power-off (`power::finish`), and the few
/// seconds [`watch_then`] gives a guest before stopping QEMU are not enough
/// to commit a build. A QEMU stopped from outside rather than powered off by
/// its guest is an error, since its last commit may be half written.
///
/// # Errors
///
/// As [`watch_then`], and when QEMU did not exit by itself with the status a
/// clean power-off gives.
pub(crate) fn watch_to_power_off(
    arch: Arch,
    image: &Path,
    kernel: &Path,
    args: &Args,
    until: &str,
) -> Result<Vec<String>> {
    let deadline = Instant::now() + Duration::from_secs(args.timeout);
    // Nothing to wait for but the end: `read_more` returns when the serial
    // port closes, which is QEMU exiting.
    let mut wait =
        |watching: &mut Watching<'_>| watching.read_more(deadline, |_| false).map(|_| ());
    let watched = watch_hooked(arch, image, kernel, args, until, Some(&mut wait))?;
    match watched.verdict {
        Verdict::Reached => {}
        Verdict::Panicked => return Err(panicked(arch, &watched.log)),
        Verdict::Silent => {
            return Err(Error::new(format!(
                "{arch}: `{until}` was not printed within {}s.\n  Serial output is in {}",
                args.timeout,
                watched.log.display()
            )));
        }
    }
    if let Some(problem) = power_off_problem(
        arch,
        &watched.lines,
        until,
        watched.ended.powered_off,
        watched.ended.status.code(),
        power_off_status(arch),
    ) {
        return Err(Error::new(format!(
            "{arch}: {problem}, so what it wrote to /data may not be committed.\n  Serial output \
             is in {}",
            watched.log.display()
        )));
    }
    Ok(watched.lines)
}

/// Why a run that reached `until` did not end in the kernel's own power-off,
/// or nothing when it did.
///
/// Three things together, since each alone passes something that is not one.
/// QEMU exited by itself: one asked to stop exits 0 as well. The kernel's
/// power-off line came after `until` and its failure line did not follow: a
/// triple fault under `-no-reboot`, or a PSCI reset there, also ends QEMU by
/// itself with 0 (F-46). And the status is the one the architecture's
/// power-off gives: 33 from x86-64's debug-exit device, its only way off, and
/// 0 from PSCI's `SYSTEM_OFF` on Arm.
/// Whether `line` is the point `until` names: a lifted kernel's boot line stands
/// for the reference's marker, which it does not print.
pub(crate) fn reached(line: &str, until: &str) -> bool {
    line.contains(until) || (until == SUCCESS_MARKER && line.contains(LIFTED_BOOTED))
}

/// linuxd's line once its disks are up and its checks done, before pid 1: where a
/// `personality=user` boot stands that has no reference marker to print.
pub(crate) const LIFTED_BOOTED: &str = "  linuxd   booted";

fn power_off_problem(
    arch: Arch,
    lines: &[String],
    until: &str,
    exited_by_itself: bool,
    code: Option<i32>,
    expected: i32,
) -> Option<String> {
    let after = lines
        .iter()
        .position(|line| reached(line, until))
        .and_then(|at| lines.get(at + 1..))
        .unwrap_or_default();
    let announced = after
        .iter()
        .position(|line| line.trim() == POWER_OFF_MARKER);
    if let Some(at) = announced
        && after
            .get(at + 1..)
            .is_some_and(|rest| rest.iter().any(|line| line.trim() == POWER_OFF_FAILED))
    {
        return Some(format!(
            "the kernel's power-off returned ({POWER_OFF_FAILED}), and the machine was left running"
        ));
    }
    let status = code.map_or_else(|| "no status".to_owned(), |code| format!("status {code}"));
    if !exited_by_itself {
        return Some(format!(
            "the guest did not power itself off: QEMU had to be stopped ({status})"
        ));
    }
    if announced.is_none() {
        return Some(format!(
            "QEMU exited by itself with {status} after `{until}`, but the kernel never printed \
             {POWER_OFF_MARKER}: a fault or a reset on the way down, not a power-off"
        ));
    }
    (code != Some(expected)).then(|| {
        format!(
            "QEMU exited with {status} after {POWER_OFF_MARKER}, not the {expected} {arch}'s \
             power-off gives: something else ended the run"
        )
    })
}

/// The status QEMU exits with at `arch`'s power-off on the gates' line: 33
/// from x86-64's debug-exit device, 0 from PSCI's `SYSTEM_OFF` on Arm.
pub(crate) fn power_off_status(arch: Arch) -> i32 {
    match arch {
        Arch::X86_64 => DEBUG_EXIT_SUCCESS,
        Arch::AArch64 | Arch::Armv7a | Arch::Riscv64 => 0,
    }
}

/// [`watch_then`], for a hook that asks the guest to power off as a person
/// would: after it, QEMU must have exited by itself, with the kernel's
/// power-off line after `until`, no failure line after that, and status
/// `expected` (`docs/INIT.md` §10.1's gate in `test-iso`).
///
/// # Errors
///
/// As [`watch_then`], and when the guest did not power itself off so.
pub(crate) fn watch_then_powered_off(
    arch: Arch,
    image: &Path,
    kernel: &Path,
    args: &Args,
    until: &str,
    mut at_marker: impl FnMut(&mut Watching<'_>) -> Result<()>,
    expected: i32,
) -> Result<Vec<String>> {
    let watched = watch_hooked(arch, image, kernel, args, until, Some(&mut at_marker))?;
    match watched.verdict {
        Verdict::Reached => {}
        Verdict::Panicked => return Err(panicked(arch, &watched.log)),
        Verdict::Silent => {
            return Err(Error::new(format!(
                "{arch}: `{until}` was not printed within {}s.\n  Serial output is in {}",
                args.timeout,
                watched.log.display()
            )));
        }
    }
    if let Some(problem) = power_off_problem(
        arch,
        &watched.lines,
        until,
        watched.ended.powered_off,
        watched.ended.status.code(),
        expected,
    ) {
        return Err(Error::new(format!(
            "{arch}: {problem}.\n  Serial output is in {}",
            watched.log.display()
        )));
    }
    Ok(watched.lines)
}

/// The hook [`watch_then`] runs at the marker.
type AtMarker<'a> = &'a mut dyn FnMut(&mut Watching<'_>) -> Result<()>;

/// What a hook sees while QEMU is still running.
///
/// A test that has to *do* something at the marker -- take a screendump,
/// send an input event -- usually has to see what the guest said in answer,
/// and the guest says it after the marker. [`Watching::read_more`] reads
/// those lines from the same channel every other line comes from, and prints
/// and logs them the same way, so a transcript read afterwards is whole.
pub(crate) struct Watching<'a> {
    lines: &'a [String],
    receiver: &'a mpsc::Receiver<String>,
    /// What the guest has printed since its last newline
    /// ([`Watching::unfinished_line`]).
    unfinished: &'a Mutex<Vec<u8>>,
    log: &'a mut std::fs::File,
    started: Instant,
    after: Vec<String>,
    /// QEMU's standard input, which `-serial stdio` gives to the guest's
    /// console: what a person at the terminal would type goes here.
    keyboard: Option<&'a mut std::process::ChildStdin>,
    /// How QEMU is ended when the hook returns: given the moment to power
    /// off that a finished boot gets, unless the hook said otherwise.
    ending: Ending,
    /// What no line read from here on may show ([`Watching::redact`]).
    hidden: Vec<String>,
}

/// How [`finish`] ends QEMU once the hook has returned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ending {
    /// Give the guest [`POWER_OFF_GRACE`] to power itself off, then ask QEMU
    /// to stop: a guest on its way down gets to finish.
    Grace,
    /// Ask QEMU to stop at once: the check is done with a guest that will
    /// not power itself off ([`Watching::stop_when_done`]).
    Stop,
    /// Kill QEMU at once, with no chance for anything to finish
    /// ([`Watching::cut_power`]).
    Cut,
}

impl std::fmt::Debug for Watching<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Watching")
            .field("lines", &self.lines.len())
            .field("after", &self.after.len())
            .finish_non_exhaustive()
    }
}

impl Watching<'_> {
    /// Every line up to and including the one the boot waited for.
    pub(crate) fn lines(&self) -> &[String] {
        self.lines
    }

    /// Kill QEMU the moment the hook returns, with no chance for the guest to
    /// finish anything: the power failure `test-powerfail` needs.
    pub(crate) fn cut_power(&mut self) {
        self.ending = Ending::Cut;
    }

    /// Stop QEMU as soon as the hook returns, rather than give the guest
    /// [`POWER_OFF_GRACE`] to power itself off first: for a guest that never
    /// will -- a desktop, a shell left at its prompt -- once the check is done
    /// with it, where the grace is five seconds of waiting for nothing.
    ///
    /// Nothing the gate checks is lost. The grace reads no lines, since the
    /// transcript ends when the hook returns, and a guest that stays up
    /// powers nothing off in it. QEMU is still asked to stop before it is
    /// killed, as after the grace, so a coverage run's trace is written the
    /// same way. A guest that powers off after its hook -- one that was
    /// told `poweroff`, or whose init exits -- must not ask for this, or its
    /// power-off would go unrun.
    pub(crate) fn stop_when_done(&mut self) {
        if self.ending == Ending::Grace {
            self.ending = Ending::Stop;
        }
    }

    /// The lines read since, by [`Watching::read_more`].
    pub(crate) fn after(&self) -> &[String] {
        &self.after
    }

    /// What the guest has printed since its last newline, decoded lossily
    /// and [`redacted`]: a prompt waiting for its answer, which ends no line
    /// and so never reaches [`Watching::read_more`]. Not printed or logged;
    /// the line is, once it ends.
    ///
    /// Read every line sent before looking ([`Watching::read_more`]): the
    /// reader empties this before it sends the line it held, so a line is
    /// never here and in [`Watching::after`] at once, but may for a moment
    /// be in neither.
    pub(crate) fn unfinished_line(&self) -> String {
        let bytes = self
            .unfinished
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let line = String::from_utf8_lossy(&bytes);
        if self.hidden.is_empty() {
            line.into_owned()
        } else {
            redacted(&line, &self.hidden)
        }
    }

    /// Type `keys` at the guest's console, as a person at the terminal
    /// would: the bytes reach the serial port, and the kernel's line
    /// discipline and whatever is reading it do the rest.
    ///
    /// The transcript records what was typed, so a log read afterwards says
    /// what the guest was answering.
    ///
    /// # Errors
    ///
    /// When there is no console to type at -- a run whose QEMU was not given
    /// one -- or when the bytes cannot be written, which is QEMU having gone.
    pub(crate) fn type_in(&mut self, keys: &[u8]) -> Result<()> {
        let at = self.started.elapsed().as_secs_f64();
        let shown = String::from_utf8_lossy(keys)
            .replace('\n', "\\n")
            .replace('\x03', "^C")
            .replace('\x1a', "^Z")
            .replace('\x04', "^D");
        println!("  {at:6.2} > {shown}");
        writeln!(self.log, "{at:6.2} > {shown}")?;
        let Some(keyboard) = self.keyboard.as_mut() else {
            return Err(Error::new(
                "this boot has no console to type at: QEMU was started without one",
            ));
        };
        keyboard.write_all(keys)?;
        keyboard.flush()?;
        Ok(())
    }

    /// Read lines until `enough` is true of them all, or until `deadline`.
    ///
    /// Says whether `enough` was ever true: a caller that waited for an
    /// answer and did not get one reports that itself, since only it knows
    /// what it was waiting for.
    ///
    /// **The stamp on a line read here is when it was read, not when it
    /// arrived.** The reader thread buffers into a channel the whole time,
    /// and a hook that sleeps -- for a screen to settle, say -- comes back to
    /// find everything the guest said in the meantime and stamps it now. Two
    /// lines the guest printed a millisecond apart can therefore show seconds
    /// apart in the transcript, and that is the hook's pause and not the
    /// guest's.
    ///
    /// # Errors
    ///
    /// Only a log that could not be written.
    pub(crate) fn read_more(
        &mut self,
        deadline: Instant,
        mut enough: impl FnMut(&[String]) -> bool,
    ) -> Result<bool> {
        if enough(&self.after) {
            return Ok(true);
        }
        loop {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                return Ok(false);
            };
            let Ok(line) = self.receiver.recv_timeout(remaining) else {
                return Ok(false);
            };
            self.keep(line)?;
            if enough(&self.after) {
                return Ok(true);
            }
        }
    }

    /// Read what the guest has said so far: every line until it has been
    /// quiet for [`QUIET`], or until `most` has passed.
    ///
    /// For a hook that has what it waited for and wants the rest of the
    /// transcript before it is judged, where a fixed wait of `most` used to
    /// stand. A line the guest has printed is in the pipe within
    /// microseconds, so a quiet stretch of this length means it has nothing
    /// more to say for now; a guest that goes on talking is read for `most`,
    /// as before.
    ///
    /// # Errors
    ///
    /// Only a log that could not be written.
    pub(crate) fn read_what_was_said(&mut self, most: Duration) -> Result<()> {
        let deadline = Instant::now() + most;
        loop {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                return Ok(());
            };
            let Ok(line) = self.receiver.recv_timeout(remaining.min(QUIET)) else {
                return Ok(());
            };
            self.keep(line)?;
        }
    }

    /// Wait until a shell reads the console: type a line only a running
    /// shell answers, and type it again every [`RETYPE`] until one is
    /// answered or `deadline` passes. Says whether one was.
    ///
    /// Where a gate used to wait a fixed while before its first keystroke,
    /// for the shell to have started and printed its prompt: a prompt ends
    /// no line, so it never reaches [`Watching::read_more`], and the answer
    /// to a line typed at it is the first thing that does. A line typed
    /// before the shell reads is not lost -- the terminal holds it, and the
    /// shell reads it first -- and one that is lost anyway is typed again.
    /// Every step after this looks only at lines after its own keystrokes,
    /// so an answer to a line typed twice is answered twice and harms none.
    ///
    /// The line has no quote, so a part of it read on its own opens nothing
    /// the next line would be read into, and its answer, `42`, is not in
    /// what the console echoes of it.
    ///
    /// # Errors
    ///
    /// When there is no console to type at, or a log that could not be
    /// written.
    pub(crate) fn wait_for_shell(&mut self, deadline: Instant) -> Result<bool> {
        const ASK: &[u8] = b"echo xtask-shell-$((6 * 7))\n";
        const ANSWER: &str = "xtask-shell-42";
        let before = self.after.len();
        loop {
            self.type_in(ASK)?;
            let retype = (Instant::now() + RETYPE).min(deadline);
            let answered = self.read_more(retype, |lines| {
                lines
                    .get(before..)
                    .unwrap_or_default()
                    .iter()
                    .any(|line| line.contains(ANSWER))
            })?;
            if answered {
                return Ok(true);
            }
            if Instant::now() >= deadline {
                return Ok(false);
            }
        }
    }

    /// Keep `secret` out of every line read from here on: each is
    /// [`redacted`] before it is printed, logged or kept. For a gate that
    /// types a credential into the guest, whose programs may say it back.
    pub(crate) fn redact(&mut self, secret: &str) {
        if !secret.is_empty() {
            self.hidden.push(secret.to_owned());
        }
    }

    /// Print, log and keep one line read after the marker.
    fn keep(&mut self, line: String) -> Result<()> {
        let line = if self.hidden.is_empty() {
            line
        } else {
            redacted(&line, &self.hidden)
        };
        let at = self.started.elapsed().as_secs_f64();
        println!("  {at:6.2} | {line}");
        writeln!(self.log, "{at:6.2} | {line}")?;
        self.after.push(line);
        Ok(())
    }
}

/// `line` with each of `secrets` in it, in any case, replaced by
/// `<redacted>`: an account name comes back from a program in the case it
/// likes.
pub(crate) fn redacted(line: &str, secrets: &[String]) -> String {
    let mut line = line.to_owned();
    for secret in secrets.iter().filter(|secret| !secret.is_empty()) {
        let wanted = secret.to_ascii_lowercase();
        let mut out = String::with_capacity(line.len());
        let mut rest = line.as_str();
        while let Some(at) = rest.to_ascii_lowercase().find(&wanted) {
            // Lowering ASCII moves no byte, so `at` is a boundary of `rest`.
            out.push_str(rest.get(..at).unwrap_or_default());
            out.push_str("<redacted>");
            rest = rest.get(at + wanted.len()..).unwrap_or_default();
        }
        out.push_str(rest);
        line = out;
    }
    line
}

#[allow(clippy::too_many_lines, reason = "one watch, in order")]
fn watch_hooked(
    arch: Arch,
    image: &Path,
    kernel: &Path,
    args: &Args,
    until: &str,
    at_marker: Option<AtMarker<'_>>,
) -> Result<Watched> {
    let symbols = Symbolizer::open(kernel);
    crate::builds::refuse_boot(arch)?;
    let (mut command, network) = qemu_command(arch, image, Some(kernel), args, &Console::Owned)?;
    // Every DMA fault the machine's IOMMU records, which the run is judged by
    // below; `crate::dma_faults` says why QEMU's own remarks are not enough.
    let _ = command.args(dma_faults::trace_args(arch));
    // Stderr is piped rather than inherited so that one message can be taken
    // out of it; everything else QEMU says there still reaches the terminal,
    // which the error below about a boot that never started depends on.
    // `crate::noise` says which message and why.
    let _ = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = command
        .spawn()
        .map_err(|error| Error::new(format!("could not start QEMU: {error}")))?;

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| Error::new("QEMU produced no stdout to read"))?;
    let noise = child.stderr.take().map(crate::noise::Filter::start_judged);
    // The guest's keyboard. Held for the whole boot rather than dropped,
    // because `-serial stdio` gives it to the guest's console: closing it
    // would be a person walking away from the terminal, and a shell reading
    // it would see end of input. A gate that types uses `Watching::type_in`.
    let mut keyboard = child.stdin.take();

    // A reader thread and a channel, rather than a non-blocking read: the guest
    // may say nothing for seconds at a time, and the timeout has to apply to
    // the boot as a whole rather than to each line.
    let (receiver, unfinished, reader) = read_lines(stdout);

    let log_path = paths::build_dir(arch).join("serial.log");
    keep_earlier_serial(&log_path);
    let mut log = std::fs::File::create(&log_path)?;
    // Every line is stamped with the seconds since QEMU was started, on the
    // screen and in the log. A boot that stops says *where* it stopped either
    // way; only a stamp says whether it was slow getting there or hung, which
    // on a loaded host are two different problems with the same last line.
    let started = Instant::now();
    REACHED_AFTER.with(|reached| reached.set(None));
    let deadline = started + Duration::from_secs(args.timeout);
    let mut lines = Vec::new();
    let mut verdict = Verdict::Silent;

    // Under `--reset` the marker is not the end: the kernel still has to say it
    // is resetting, and the loader to start again because it did.
    let mut resetting = false;
    let mut again = false;
    let mut restarted = false;
    let mut closed = false;
    let mut unchecked = false;
    while verdict == Verdict::Silent || (args.reset && verdict == Verdict::Reached && !restarted) {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        match receiver.recv_timeout(remaining) {
            Ok(line) => {
                let at = started.elapsed().as_secs_f64();
                println!("  {at:6.2} | {line}");
                writeln!(log, "{at:6.2} | {line}")?;
                if verdict == Verdict::Silent && reached(&line, until) {
                    verdict = Verdict::Reached;
                    REACHED_AFTER.with(|reached| reached.set(Some(at)));
                    // A kernel that has not said it will reset by its marker
                    // never will, and a power-off only pauses QEMU: waiting
                    // for the loader again would be waiting for the timeout.
                    if args.reset && !lines.iter().any(|seen: &String| seen.contains(RESET_ARMED)) {
                        restarted = true;
                    }
                } else if line.contains(PANIC_MARKER) {
                    verdict = Verdict::Panicked;
                } else if until == SUCCESS_MARKER
                    && line.contains(UNCHECKED_MARKER)
                    && !line.contains("personality=user")
                {
                    unchecked = true;
                }
                if args.reset && verdict == Verdict::Reached {
                    if line.contains(RESETTING) {
                        resetting = true;
                    } else if resetting && line.contains(LOADER_BANNER) {
                        again = true;
                    } else if again && pstore_settled(&line) {
                        // The loader that came back has said what it found
                        // of the kernel's log (`reset_problem`).
                        restarted = true;
                    }
                }
                lines.push(line);
                if unchecked {
                    break;
                }
            }
            // The guest closed the serial port: QEMU is on its way out, so stop
            // reading and judge on the exit status below.
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                closed = true;
                break;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => break,
        }
    }

    if verdict == Verdict::Panicked {
        take_panic_report(&receiver, &mut log, symbols.as_ref())?;
    }
    // While QEMU still runs, so the hook can ask it things; a hook that fails
    // still lets QEMU be stopped and the log be kept.
    let (hooked, ending) = run_hook(
        at_marker,
        verdict,
        &mut lines,
        (&receiver, &unfinished),
        &mut log,
        started,
        keyboard.as_mut(),
    );
    let ended = finish(&mut child, verdict != Verdict::Silent, ending)?;
    drop(receiver);
    let _ = reader.join();
    // Before the error below says QEMU's own is "above": joining the sieve's
    // thread is what makes that true, since it ends when stderr does.
    let sieved = noise.map(crate::noise::Filter::finish).unwrap_or_default();
    crate::noise::report(sieved.hidden);
    log.flush()?;
    // After QEMU has gone, so that the numbers are final and the gateway's
    // thread is not still being fed while they are read.
    report_network(&network);

    if unchecked {
        return Err(skipped_its_checks(arch, &log_path));
    }
    // QEMU gone before the guest said what it was waited for is not a timeout,
    // and every caller would otherwise report one: an argument QEMU refuses
    // ends it at once, with the reason on the stderr above, and "did not
    // finish within 600s" sends whoever reads it to look at the guest.
    if closed && verdict == Verdict::Silent {
        return Err(exited_early(arch, ended.status, started, until, &log_path));
    }

    hooked?;
    sieved
        .dma
        .judge(arch, verdict == Verdict::Reached, &lines, &log_path)?;
    let kvm = BOOT_FORM
        .with(core::cell::Cell::get)
        .is_some_and(|(kvm, _)| kvm);
    if let Some(line) = unjudged_time(kvm, &lines) {
        return Err(Error::new(format!(
            "{arch}: under KVM the schedule=windows check measured a stall and did not judge \
             time, so this is not a passed row (ledger 10800 W4): run it again on a quieter host \
             and name both runs. It said `{}`.\n  Serial output is in {}",
            line.trim(),
            log_path.display()
        )));
    }
    finish_watching(lines, verdict, ended, log_path)
}

/// The line of a KVM boot whose `schedule=windows` check did not judge time, which makes it no
/// passed row (ledger 10800 W4, 10878 J4); under TCG none, the line being a printed figure there.
fn unjudged_time(kvm: bool, lines: &[String]) -> Option<&String> {
    lines
        .iter()
        .find(|line| line.contains(TIME_NOT_JUDGED))
        .filter(|_| kvm)
}

/// What [`watch_hooked`] saw, once QEMU is gone; and, for a coverage run, the
/// boot's slide written beside its trace, since the trace records the
/// addresses the kernel ran at, which KASLR moved.
fn finish_watching(
    lines: Vec<String>,
    verdict: Verdict,
    ended: Ended,
    log: PathBuf,
) -> Result<Watched> {
    crate::kaslr::record_coverage_slide(&lines)?;
    Ok(Watched {
        lines,
        verdict,
        ended,
        log,
    })
}

/// What the guest has printed since its last newline, as [`send_lines`]
/// keeps it for [`Watching::unfinished_line`].
type Unfinished = Arc<Mutex<Vec<u8>>>;

/// Read `stdout` a line at a time on a thread of its own, into a channel,
/// and keep the line it has not finished yet beside it.
///
/// **Bytes, not UTF-8.** A line is read up to its newline as bytes and
/// decoded lossily, a byte that is not UTF-8 shown as U+FFFD. `lines()`
/// answers such a line with an error, which ended this thread, and the
/// watch took the closed channel for the guest closing its serial port and
/// stopped QEMU through `kill -s TERM`: the "terminating on signal 15 from
/// pid N" that no sender could be found for was xtask's own kill. An x86-64
/// `test-init` boot of main 3c08d5657 ended that way at 7.5 s, its last
/// line the I/O APIC's conversion just before the console's own interrupt
/// line is converted (2026-10-05, `batch-20261005T114127Z-b0-3`), and a
/// stage 10 panic's echoed 0xF5 hid the panic the same way (po5-sig). Only
/// the end of QEMU's output, or a read that fails, ends it now.
fn read_lines(
    stdout: std::process::ChildStdout,
) -> (
    mpsc::Receiver<String>,
    Unfinished,
    std::thread::JoinHandle<()>,
) {
    let (sender, receiver) = mpsc::channel();
    let unfinished = Unfinished::default();
    let kept = Arc::clone(&unfinished);
    let reader = std::thread::spawn(move || {
        send_lines(BufReader::new(stdout), &sender, &kept);
    });
    (receiver, unfinished, reader)
}

/// [`read_lines`]'s loop: each line of `input`, its newline and a carriage
/// return before it taken off, decoded lossily, sent until the input ends,
/// a read fails or nobody listens; a last line with no newline is sent at
/// the end. Meanwhile `unfinished` holds what has come of the next line.
///
/// `unfinished` is emptied before the line it held is sent, never after:
/// someone who has read every line sent and then looks at it may find a
/// line in neither place for a moment, but never one line in both, so a
/// prompt still waiting is never counted beside its own finished line.
fn send_lines(mut input: impl BufRead, sender: &mpsc::Sender<String>, unfinished: &Mutex<Vec<u8>>) {
    let keep = |bytes: &[u8]| {
        let mut kept = unfinished.lock().unwrap_or_else(PoisonError::into_inner);
        kept.clear();
        kept.extend_from_slice(bytes);
    };
    let mut bytes = Vec::new();
    loop {
        let available = match input.fill_buf() {
            Ok(available) => available,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        if available.is_empty() {
            break;
        }
        let Some(newline) = available.iter().position(|&byte| byte == b'\n') else {
            bytes.extend_from_slice(available);
            let used = available.len();
            input.consume(used);
            keep(&bytes);
            continue;
        };
        let (line, _) = available.split_at(newline + 1);
        bytes.extend_from_slice(line);
        input.consume(newline + 1);
        keep(&[]);
        if !send_line(sender, &bytes) {
            return;
        }
        bytes.clear();
    }
    keep(&[]);
    if !bytes.is_empty() {
        let _ = send_line(sender, &bytes);
    }
}

/// Send one line of `bytes`, its newline and a carriage return before it
/// taken off, decoded lossily. Says whether anybody still listens.
fn send_line(sender: &mpsc::Sender<String>, bytes: &[u8]) -> bool {
    let line = bytes.strip_suffix(b"\n").unwrap_or(bytes);
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    sender
        .send(String::from_utf8_lossy(line).into_owned())
        .is_ok()
}

/// The error for a boot that was waited on for [`SUCCESS_MARKER`] and printed
/// [`UNCHECKED_MARKER`] instead.
fn skipped_its_checks(arch: Arch, log: &Path) -> Error {
    Error::new(format!(
        "{arch}: the kernel skipped its self-checks (`{UNCHECKED_MARKER}`): the command \
         line asked for ferrix.checks=skip, and a boot that was waited on for \
         `{SUCCESS_MARKER}` needs them run.\n  Serial output is in {}",
        log.display()
    ))
}

/// The error for a QEMU that exited before the guest printed `until`.
fn exited_early(
    arch: Arch,
    status: std::process::ExitStatus,
    started: Instant,
    until: &str,
    log: &Path,
) -> Error {
    Error::new(format!(
        "{arch}: QEMU exited ({status}) {:.1}s after it started, before the guest printed \
         `{until}`; QEMU's own error, if it gave one, is above.\n  \
         Serial output is in {}",
        started.elapsed().as_secs_f64(),
        log.display()
    ))
}

/// Run the marker hook, if there is one and the marker was reached, and
/// keep whatever lines it read in the transcript. Answers what the hook
/// answered, and how it asked for QEMU to be ended.
fn run_hook(
    at_marker: Option<AtMarker<'_>>,
    verdict: Verdict,
    lines: &mut Vec<String>,
    (receiver, unfinished): (&mpsc::Receiver<String>, &Mutex<Vec<u8>>),
    log: &mut std::fs::File,
    started: Instant,
    keyboard: Option<&mut std::process::ChildStdin>,
) -> (Result<()>, Ending) {
    let Some(hook) = at_marker else {
        return (Ok(()), Ending::Grace);
    };
    if verdict != Verdict::Reached {
        return (Ok(()), Ending::Grace);
    }
    let mut watching = Watching {
        lines,
        receiver,
        unfinished,
        log,
        started,
        after: Vec::new(),
        keyboard,
        ending: Ending::Grace,
        hidden: Vec::new(),
    };
    let answered = hook(&mut watching);
    let ending = watching.ending;
    let after = watching.after;
    lines.extend(after);
    (answered, ending)
}

/// The error for a boot that panicked.
fn panicked(arch: Arch, log: &Path) -> Error {
    Error::new(format!(
        "the {arch} kernel panicked during boot; see {}",
        log.display()
    ))
}

/// Copy the rest of a panic report to the terminal and the log, naming the
/// function beside each backtrace address when `symbols` can.
///
/// Stops when the guest goes quiet for [`PANIC_REPORT_GRACE`] or closes the
/// port. The verdict is already decided; this is only so that it arrives with
/// its reasons.
pub(crate) fn take_panic_report(
    receiver: &mpsc::Receiver<String>,
    log: &mut impl Write,
    symbols: Option<&Symbolizer>,
) -> Result<()> {
    while let Ok(line) = receiver.recv_timeout(PANIC_REPORT_GRACE) {
        let line = symbols
            .and_then(|symbols| symbols.annotate(&line))
            .unwrap_or(line);
        println!("       | {line}");
        writeln!(log, "       | {line}")?;
        if line.contains(SUCCESS_MARKER) || line.contains(PANIC_MARKER) {
            // Another processor's report, or something worse; either way the
            // first one is what failed the boot, and waiting for more of them
            // could go on for as long as the guest keeps printing.
            break;
        }
    }
    log.flush()?;
    Ok(())
}

/// How long a guest that has reached its verdict is given to power itself off.
const POWER_OFF_GRACE: Duration = Duration::from_secs(5);

/// How long a guest has to have said nothing for
/// [`Watching::read_what_was_said`] to take it that it has said what it had
/// to: many times what a line takes to cross the serial port, even under
/// emulation on a loaded host.
const QUIET: Duration = Duration::from_millis(500);

/// How long [`Watching::wait_for_shell`] waits for an answer before it types
/// its line again.
const RETYPE: Duration = Duration::from_secs(2);

/// How long QEMU is given to exit once it has been asked to.
const STOP_GRACE: Duration = Duration::from_secs(10);

/// Wait for QEMU to exit, and end it if the guest will not.
///
/// Answers QEMU's status and whether the guest powered the machine off
/// itself, which [`watch_to_power_off`] requires and nothing else does.
///
/// A guest that does not power off -- an interactive shell still waiting at
/// its prompt, a kernel halted by the panic a test asked for -- is *asked* to
/// stop before it is killed. QEMU treats SIGTERM as a host shutdown: it stops
/// the machine and exits normally, and a normal exit is the only one that
/// runs the TCG plugins' exit hooks. The coverage plugin writes its whole
/// table from that hook, so a killed QEMU leaves an empty trace, and every
/// gate that ended by killing QEMU used to contribute nothing to the coverage
/// measurement (`docs/certification/VERIFICATION.md` §3). The guest sees no
/// difference: it is stopped either way, after its verdict was read.
///
/// [`Ending::Stop`] skips the grace: the hook said the guest will not power
/// itself off, so QEMU is asked to stop at once. [`Ending::Cut`] is
/// `test-powerfail`'s power failure, which is killed at once and never
/// asked: the point of it is that nothing, QEMU's own block layer included,
/// gets to finish anything.
fn finish(child: &mut std::process::Child, decided: bool, ending: Ending) -> Result<Ended> {
    if ending != Ending::Cut {
        // Give the guest a moment to shut itself down cleanly, so a working
        // power-off path is exercised rather than always being papered over;
        // a guest that will not power off is only looked at, not waited for.
        let grace = match ending {
            Ending::Grace => POWER_OFF_GRACE,
            Ending::Stop | Ending::Cut => Duration::ZERO,
        };
        if decided && let Some(status) = exited_within(child, grace)? {
            return Ok(Ended {
                status,
                powered_off: true,
            });
        }
        if ask_to_stop(child)
            && let Some(status) = exited_within(child, STOP_GRACE)?
        {
            return Ok(Ended {
                status,
                powered_off: false,
            });
        }
    }
    let _ = child.kill();
    Ok(Ended {
        status: child.wait()?,
        powered_off: false,
    })
}

/// QEMU's status if it exits within `grace`; with no grace, if it already
/// has.
fn exited_within(
    child: &mut std::process::Child,
    grace: Duration,
) -> Result<Option<std::process::ExitStatus>> {
    let deadline = Instant::now() + grace;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        if Instant::now() >= deadline {
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Send QEMU SIGTERM, through `kill(1)` since this program links no libc
/// crate. Says whether the signal was sent.
#[cfg(unix)]
fn ask_to_stop(child: &std::process::Child) -> bool {
    Command::new("kill")
        .args(["-s", "TERM", &child.id().to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// Windows has no SIGTERM to send, so QEMU is killed there as it always was.
#[cfg(not(unix))]
fn ask_to_stop(_child: &std::process::Child) -> bool {
    false
}

/// A VNC server on the loopback for a judged boot that needs a viewer's view
/// of the card -- its cursor plane, which a screendump cannot see -- beside
/// the boot's headless display; nothing for every other boot.
fn judged_vnc(args: &Args, card: Option<&str>) -> Vec<String> {
    match (args.judge_vnc, card) {
        (Some(port), Some(card)) => vec![
            "-vnc".to_owned(),
            format!(
                "127.0.0.1:{},display={card},head=0",
                port.saturating_sub(5900)
            ),
        ],
        _ => Vec::new(),
    }
}

/// `-accel`, and the `-plugin` a structural-coverage run adds beside it.
///
/// A TCG plugin counts the basic blocks a boot actually executes, which is the
/// only way to measure the kernel's coverage at all: `docs/sysml/
/// 11-assurance.sysml` records that a fuzzer cannot drive a page-fault handler
/// and Miri cannot interpret a privileged instruction, so QEMU is the only
/// thing that reaches ring 0. `tools/common/gen/coverage-report.py` turns what the
/// plugin writes into statement coverage per certification ring; see
/// `docs/certification/VERIFICATION.md`.
///
/// The two belong in one function because they constrain each other: a plugin
/// observes only blocks TCG translates, so an accelerator that does not
/// translate is refused here rather than producing a boot's worth of coverage
/// that reads as zero. A silent zero is indistinguishable from a kernel that
/// nothing exercised, which is the worst of the available failures.
///
/// `kernel` is the ELF the boot runs, which a coverage run keeps beside its
/// trace: gates build different kernels, and a trace means nothing read
/// against another one's addresses ([`crate::coverage::plugin_for_boot`]).
pub(crate) fn accelerator_arguments(
    accelerator: &str,
    kernel: Option<&Path>,
) -> Result<Vec<String>> {
    let mut arguments = vec!["-accel".to_owned(), accelerator.to_owned()];

    if let Ok(plugin) = std::env::var("FERRIX_QEMU_PLUGIN") {
        if accelerator != "tcg" {
            return Err(Error::new(format!(
                "FERRIX_QEMU_PLUGIN needs `--accel tcg`: a TCG plugin observes \
                 translated blocks, and under {accelerator} the guest never \
                 translates any, so coverage would read as zero rather than as \
                 an error."
            )));
        }
        arguments.push("-plugin".to_owned());
        arguments.push(crate::coverage::plugin_for_boot(&plugin, kernel)?);
    }

    Ok(arguments)
}

/// The CPU model `q35` emulates, under `accelerator`.
///
/// Under a hypervisor the guest's speculation controls are the host
/// processor's, and `qemu64` passes on none of them unless asked: the kernel's
/// side-channel defences would find nothing to turn on, and the code that turns
/// them on would never run. So the hypervisor is asked for them --
/// `IA32_SPEC_CTRL` with IBRS, STIBP and SSBD, `IA32_ARCH_CAPABILITIES`, and
/// AMD's automatic IBRS -- and passes on whichever the host has, warning about
/// the rest. Not under TCG, which emulates no speculation to control and
/// would warn about every one. `docs/certification/SPECULATION.md`.
///
/// And under KVM and WHPX an invariant TSC, which the host's is and `qemu64`
/// does not say: without the bit the kernel's clock is the HPET
/// (`src/kernel/core/arch/x86_64/clock.rs`), and every reading of an emulated HPET
/// is an exit to QEMU. A browser asking the time six thousand times a second,
/// and the scheduler asking at every switch, spent processors on nothing
/// else. Under WHPX, on the one processor it runs with, Chrome on the desktop
/// answered a click half a minute late: `bench-chrome --accel whpx` found the
/// machine 100% busy at 16 to 36 frames a second with the HPET, and 19 to 25%
/// busy at 60 with the TSC (2026-09-29). TCG has no invariant TSC to give
/// and says so.
///
/// UMIP under both, which TCG emulates: without it a program's `SIDT` reads
/// the address of the IDT inside the kernel image, and KASLR is undone by one
/// instruction (`SPECULATION.md` §6).
///
/// And x86-64-v3's instructions under every accelerator -- SSSE3 to SSE4.2,
/// `XSAVE`, AVX and AVX2, BMI, FMA -- which every x86-64 processor sold in the
/// last decade has and `qemu64` lacks. A program built for them with no
/// fallback cannot run without them: Claude Code's Bun runtime, on a
/// `qemu64` without AVX, found no string routine it was allowed and spun
/// forever in its first conversion (`docs/CLAUDE-CODE.md` §3). The kernel
/// saves AVX with `XSAVE` when the processor has it
/// (`src/kernel/core/arch/x86_64/cpu.rs`). TCG emulates all of them since
/// QEMU 7.2. `XSAVEOPT` with them, as every processor with AVX has it:
/// QEMU's TCG takes `CR4.OSXSAVE` for a reserved bit unless the model has
/// one of leaf 0xD's sub-leaf 1 features, and answers the kernel's write of
/// it by running the write again, forever (QEMU 9.2 and 10.2, 2026-09-30).
///
/// `FERRIX_X86_CPU` replaces the model, as `FERRIX_ARM_CPU` does on Arm: the
/// coverage suite boots a processor with `RDRAND` and no `RDSEED` that way,
/// which is the only one that takes `cpu::hardware_random`'s other
/// instruction.
pub(crate) fn x86_cpu(accelerator: &str) -> String {
    if let Ok(model) = std::env::var("FERRIX_X86_CPU") {
        return model;
    }
    let base = "qemu64,+pdpe1gb,+smep,+smap,+umip,+rdrand,+rdseed,+ssse3,+sse4.1,+sse4.2,+popcnt,\
                +cx16,+movbe,+xsave,+xsaveopt,+avx,+avx2,+f16c,+fma,+bmi1,+bmi2,+abm,+pclmulqdq,+aes,\
                +x2apic,+rdtscp,+rdpid";
    if accelerator == "tcg" {
        return base.to_owned();
    }
    let clock = if matches!(accelerator, "kvm" | "whpx") {
        ",+invtsc"
    } else {
        ""
    };
    // ERAPS under KVM, which offers it where the host has it (Zen 5) and
    // otherwise drops it with a warning: a `CR3` write that empties the
    // return address predictor, which the switch inside a speculation domain
    // then needs no software refill for (`docs/OPAQUE-KERNEL.md` §9.10).
    // XGETBV 1 (XINUSE) under KVM too, which the switch's vector reset reads
    // to leave an x87 in its initial state alone (§9.10).
    let kvm = if accelerator == "kvm" {
        ",+eraps,+xgetbv1"
    } else {
        ""
    };
    format!("{base},+spec-ctrl,+stibp,+ssbd,+arch-capabilities,+auto-ibrs{clock}{kvm}")
}

/// The x86-64 `-cpu` model a boot takes: [`Args::x86_cpu`] or
/// [`x86_cpu_for`]'s, with [`Args::x86_cpu_extra`]'s properties appended.
fn x86_model(args: &Args, binary: &Path, accelerator: &str) -> String {
    let model = args
        .x86_cpu
        .clone()
        .unwrap_or_else(|| x86_cpu_for(binary, accelerator));
    match args.x86_cpu_extra.as_deref() {
        Some(extra) if !extra.is_empty() => format!("{model},{extra}"),
        _ => model,
    }
}

/// [`x86_cpu`] for the QEMU at `binary`: under TCG before QEMU 9.1, without
/// SMAP.
///
/// Those QEMUs read the stack of a far return or `iret` from user mode to user
/// mode as ring 0 -- "target/i386/tcg: Allow IRET from user mode to user mode
/// with SMAP" fixed it in 9.1 -- so with SMAP on, the boot check that enters
/// compatibility mode with `lretq` took a supervisor page fault in ring 3 and
/// panicked the kernel. Ubuntu 24.04's QEMU is 8.2, which is what GitHub's
/// runners install, and why CI's boot job failed from 2026-09-24. The
/// kernel runs without SMAP, and says so; KVM uses the processor, which
/// has no such fault, and `FERRIX_X86_CPU` still names any model at all.
pub(crate) fn x86_cpu_for(binary: &Path, accelerator: &str) -> String {
    let model = x86_cpu(accelerator);
    if accelerator != "tcg" || std::env::var_os("FERRIX_X86_CPU").is_some() {
        return model;
    }
    match qemu_version(binary) {
        Some(version) if version < (9, 1) => {
            println!(
                "  x86_64: SMAP left off: QEMU {}.{} reads a user-mode far return's stack as                  ring 0 under TCG, which 9.1 fixed",
                version.0, version.1
            );
            model.replace(",+smap", "")
        }
        _ => model,
    }
}

/// The major and minor version `binary --version` prints: "QEMU emulator
/// version 8.2.2 (Debian ...)".
fn qemu_version(binary: &Path) -> Option<(u32, u32)> {
    let output = Command::new(binary).arg("--version").output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    parse_qemu_version(&text)
}

/// What `tools/common/fetch/fetch-qemu-linux.sh` builds QEMU with
/// (`--with-pkgversion`), and so what its `--version` says in brackets.
const PATCHED_QEMU: &str = "(ferrix-cfi";

/// Refuse an x86-64 boot on a QEMU that does not block compatibility-format
/// interrupts (F-57, `docs/NVIDIA.md` §12.3).
///
/// Released QEMU ignores the VT-d `GCMD.CFI` bit and passes every
/// compatibility-format message through even with interrupt remapping on,
/// so on it the kernel's own check of that block cannot pass, and a
/// `CFIS`=0 read back proves nothing. The patched build says so in its
/// `--version`; anything else is refused before the boot, by name.
///
/// # Errors
///
/// `binary` does not run, or is not the patched build.
fn require_compatibility_block(binary: &Path) -> Result<()> {
    let output = Command::new(binary).arg("--version").output();
    let text = output
        .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
        .unwrap_or_default();
    if blocks_compatibility_format(&text) {
        return Ok(());
    }
    let banner = text.lines().next().unwrap_or("no --version");
    Err(Error::new(format!(
        "x86-64 boots need a QEMU that blocks compatibility-format interrupts (F-57); \
         run tools/common/fetch/fetch-qemu-linux.sh\n  {} says: {banner}",
        binary.display()
    )))
}

/// Whether a QEMU `--version` banner is the patched build's.
fn blocks_compatibility_format(version: &str) -> bool {
    version
        .lines()
        .next()
        .is_some_and(|banner| banner.contains(PATCHED_QEMU))
}

/// [`qemu_version`]'s parse, apart for its tests.
fn parse_qemu_version(text: &str) -> Option<(u32, u32)> {
    let rest = text.split("version ").nth(1)?;
    let mut parts = rest.split(|c: char| !c.is_ascii_digit());
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    Some((major, minor))
}

/// The PC QEMU emulates under `accelerator`: `q35`, with KVM's interrupt
/// controller split so that the I/O APIC is QEMU's (QEMU refuses
/// `intremap=on` beside a whole in-kernel irqchip, `x86-iommu.c`), and with
/// `FERRIX_X86_MACHINE` added as `FERRIX_ARM_MACHINE` is added to `virt` --
/// `hpet=off` for a PC without an HPET, whose clock is then the TSC measured
/// against the PIT.
pub(crate) fn x86_machine(accelerator: &str) -> String {
    let base = if accelerator == "kvm" {
        "q35,kernel-irqchip=split"
    } else {
        "q35"
    };
    match std::env::var("FERRIX_X86_MACHINE") {
        Ok(extra) => format!("{base},{extra}"),
        Err(_) => base.to_owned(),
    }
}

/// The VT-d unit every x86-64 machine this tool boots has: interrupt
/// remapping on, as the kernel drives it (`docs/NVIDIA.md` §12.3, N0g), and
/// extended interrupt mode off, since the kernel runs xAPIC and programs
/// `IRTA.EIME` = 0 -- QEMU's `auto` would offer it under the split irqchip.
/// Its guest address width is 39 bits, so the unit offers three-level tables
/// alone and the kernel walks three: QEMU's default has been 48 since 9.x,
/// which offers four as well, and the kernel takes the widest
/// (`L.iommu.60`); `--vtd-aw48` is the row that walks four.
pub(crate) const INTEL_IOMMU: &str = "intel-iommu,intremap=on,eim=off,aw-bits=39";

/// [`INTEL_IOMMU`] without interrupt remapping: the unit translates DMA and
/// remaps no interrupt, so `device_isolation`'s bit 1 is clear for every
/// device. Only `test-nvrm`'s refused hand-over boots it
/// (`Args::unisolated_interrupts`).
pub(crate) const INTEL_IOMMU_UNISOLATED: &str = "intel-iommu,intremap=off,aw-bits=39";

/// [`INTEL_IOMMU`] with a 48-bit guest address width, so the unit offers
/// four-level tables beside three and the kernel takes four, as the N150's
/// units, which offer four alone, make it (`--vtd-aw48`).
/// The AMD-Vi row's unit (`--amd-vi`, `docs/AMD-VI.md` §5.1): interrupt
/// remapping on, and `dma-remap=on`, without which QEMU 10.2 translates no
/// device's DMA at all (ledger 3867, condition 1).
pub(crate) const AMD_IOMMU: &str = "amd-iommu,intremap=on,dma-remap=on";

pub(crate) const INTEL_IOMMU_AW48: &str = "intel-iommu,intremap=on,eim=off,aw-bits=48";

/// Which CPU model the `virt` machine emulates for an Arm architecture.
///
/// `cortex-a72` is ARMv8.0 and so has no PAN -- the feature the kernel uses to
/// keep EL1 out of user pages -- and QEMU exposes no property to add one to
/// this model the way x86-64's `+smap` adds SMAP to `qemu64`. `FERRIX_ARM_CPU`
/// swaps the model, which is how `docs/certification/FINDINGS.md` F-32
/// demonstrates that path on QEMU's own `max` processor model (QEMU's, not the
/// `max` profile's) without changing what every Arm test runs on: F-32's run sets
/// `FERRIX_ARM_CPU=max` on a profile that names no model of its own, where the
/// variable still holds. ARMv7-A's Cortex-A7 cannot have PAN at all: it is an ARMv8.1 feature.
///
/// A profile may name its own model (`qemu_cpu` in its file): `max`'s AArch64 rows boot
/// on the Neoverse N1, which reads CSV2 (ledger 10312 J3, 10522 (D) 1, 10626). The
/// profile's model wins over `FERRIX_ARM_CPU`, so a row of that profile cannot be moved
/// off it by hand. One named, loud way past it stays, `FERRIX_ARM_CPU_OVERRIDE`, for one
/// lawful use: the stop's own control, a `max` image on a processor without CSV2 stopping
/// by name (10626 C1); the boot's `qemu:` line then says "(override of profile max)". A
/// profile whose file does not load, or a run whose flags do not resolve, boots on the
/// default and the line says why (C2).
pub(crate) fn arm_cpu(arch: Arch) -> String {
    arm_cpu_and_why(arch).0
}

/// [`arm_cpu`], and where the model came from, for the boot's `qemu:` line.
pub(crate) fn arm_cpu_and_why(arch: Arch) -> (String, String) {
    let profile = match profile_cpu(arch) {
        Ok(found) => found,
        Err(why) => return (default_arm_cpu(arch), format!("the default: {why}")),
    };
    if let Some((name, model)) = profile {
        if let Ok(over) = std::env::var("FERRIX_ARM_CPU_OVERRIDE") {
            return (
                over,
                format!("override of profile {name}, which names {model}"),
            );
        }
        return (model, format!("profile {name}"));
    }
    if let Ok(model) = std::env::var("FERRIX_ARM_CPU") {
        return (model, "FERRIX_ARM_CPU".to_owned());
    }
    (default_arm_cpu(arch), "the default".to_owned())
}

/// The model this run's profile names for `arch`, if it names one; why it could not be
/// read, if not.
fn profile_cpu(arch: Arch) -> std::result::Result<Option<(String, String)>, String> {
    let resolved = crate::flags::this_run()
        .map_err(|error| format!("this run's flags did not resolve ({error})"))?;
    let profile = crate::flags::Profile::load(&resolved.base)
        .map_err(|error| format!("profile {}'s file did not load ({error})", resolved.base))?;
    let name = arch.to_string();
    Ok(profile
        .qemu_cpu
        .iter()
        .find(|(model_arch, _)| *model_arch == name)
        .map(|(_, model)| (profile.name.clone(), model.clone())))
}

/// The boot's `qemu:` line: the architecture, the accelerator, the processors, and on Arm
/// the model and where it came from.
fn say_machine(arch: Arch, accelerator: &str, processors: u32) {
    if arch == Arch::X86_64 {
        println!("  qemu: {arch} under {accelerator}, {processors} processors");
    } else {
        let (cpu, why) = arm_cpu_and_why(arch);
        println!("  qemu: {arch} under {accelerator}, {processors} processors, cpu {cpu} ({why})");
    }
}

/// xtask's own model for `arch`.
fn default_arm_cpu(arch: Arch) -> String {
    match arch {
        Arch::AArch64 => "cortex-a72",
        // The AIA's CSRs, at both levels: the firmware drives the machine
        // level's, the kernel the supervisor's.
        Arch::Riscv64 => "rv64,ssaia=on,smaia=on",
        Arch::X86_64 | Arch::Armv7a => "cortex-a7",
    }
    .to_owned()
}

/// Assemble the QEMU command line for `arch`.
/// QEMU's command, on the host processors `pin` names (`--pin`) unless it is
/// `none`: by `taskset`, which then runs QEMU in its own place, so the child
/// is still QEMU's own pid.
/// The least `--cpu-quota` that has booted the image (2 processors at 40 %
/// of two host processors, `docs/BTRFS-PRESSURE.md`).
const LEAST_CPU_QUOTA: u32 = 40;

/// Why a `--cpu-quota` machine would not boot, so it is refused here rather
/// than read later as a kernel defect: stage 4's contention self-check
/// (FX-0407) needs two of the guest's processors to run at the same moment
/// at least once, which no share of one host processor gives, and below
/// [`LEAST_CPU_QUOTA`] it has not been seen to boot. `None` for a machine
/// with no quota, or one that may boot.
fn quota_refusal(quota: Option<u32>, pin: Option<&str>, processors: u32) -> Option<String> {
    let percent = quota?;
    if percent < LEAST_CPU_QUOTA {
        return Some(format!(
            "--cpu-quota {percent} is below {LEAST_CPU_QUOTA}, the least that has booted: \
             stage 4's contention self-check (FX-0407) panics on a machine that slow"
        ));
    }
    let host = pin.filter(|&cpus| cpus != "none").map(host_processors);
    if processors > 1 && host == Some(1) {
        return Some(format!(
            "--cpu-quota with {processors} processors pinned to one host processor cannot \
             boot: stage 4's contention self-check (FX-0407) needs two of them to run at \
             once; pin to two or more, or give --smp 1"
        ));
    }
    None
}

/// How many host processors `taskset -c`'s list names: `22,23`, `0-3`.
fn host_processors(list: &str) -> usize {
    list.split(',')
        .map(|part| match part.split_once('-') {
            Some((from, to)) => match (from.trim().parse::<usize>(), to.trim().parse::<usize>()) {
                (Ok(from), Ok(to)) if to >= from => to - from + 1,
                _ => 1,
            },
            None => 1,
        })
        .sum()
}

fn pinned(
    binary: &Path,
    pin: Option<&str>,
    quota: Option<u32>,
    processors: u32,
) -> Result<Command> {
    if let Some(why) = quota_refusal(quota, pin, processors) {
        return Err(Error::new(why));
    }
    if let Some(percent) = quota {
        // A transient user scope: no root, and the quota goes with QEMU when
        // it exits. `systemd-run --scope` runs the command as itself, so the
        // child stopped later is QEMU's own process.
        let mut scoped = Command::new("systemd-run");
        let _ = scoped.args(["--user", "--scope", "--quiet", "--collect"]);
        let _ = scoped.arg(format!("--property=CPUQuota={percent}%"));
        if let Some(cpus) = pin.filter(|&cpus| cpus != "none") {
            let _ = scoped.args(["taskset", "-c", cpus]);
        }
        let _ = scoped.arg(binary);
        return Ok(scoped);
    }
    match pin.filter(|&cpus| cpus != "none") {
        Some(cpus) => {
            let mut taskset = Command::new("taskset");
            let _ = taskset.args(["-c", cpus]).arg(binary);
            Ok(taskset)
        }
        None => Ok(Command::new(binary)),
    }
}

fn qemu_command(
    arch: Arch,
    image: &Path,
    kernel: Option<&Path>,
    args: &Args,
    console: &Console,
) -> Result<(Command, Network)> {
    // A boot that wants the 3D card runs a QEMU that has it, where this
    // machine has one; `window::qemu_for` says so when that is not the
    // first on `PATH`.
    let binary = crate::window::qemu_for(arch.qemu_binary(), args.gl).ok_or_else(|| {
        Error::new(format!(
            "{} is not on PATH.\n  Install QEMU (Debian/Ubuntu: `qemu-system-x86` and \
             `qemu-system-arm`; Windows: `winget install SoftwareFreedomConservancy.QEMU`).",
            arch.qemu_binary()
        ))
    })?;

    // Linux hosts only for now: the Windows build (fetch-qemu-windows.sh)
    // does not carry the patch yet (docs/BACKLOG.md).
    if arch == Arch::X86_64 && cfg!(target_os = "linux") {
        require_compatibility_block(&binary)?;
    }

    let firmware = paths::find_firmware(arch)?;
    let accelerator = accelerator(arch, &binary, args.accel.as_deref())?;
    let processors = processors(&accelerator, &binary, args);
    // Every boot names its accelerator, so a log read later says whether
    // the guest was emulated without anybody having to guess.
    say_machine(arch, &accelerator, processors);
    BOOT_FORM.with(|form| form.set(Some((accelerator == "kvm", processors))));

    let mut command = pinned(&binary, args.pin.as_deref(), args.cpu_quota, processors)?;
    let _ = command.current_dir(paths::workspace_root());

    let _ = command.args(accelerator_arguments(&accelerator, kernel)?);
    let _ = command.args([
        "-m",
        &args.memory.to_string(),
        "-smp",
        &smp_topology(processors, args.smp_threads)?,
        "-monitor",
        "none",
    ]);
    // Where the screen goes: nowhere for a test, which reads it with a
    // screendump; a window or a VNC server for a boot somebody watches.
    // `window` chooses by asking this QEMU what it was built with, because
    // `-display default` fails outright on a build with no local backend
    // rather than falling back to anything.
    let window = crate::window::choose(&binary, args)?;
    // Which console the person means: the card, on a machine that has one and
    // a boot that asked for it. `attach_display` puts it there.
    let card = args.display.then(|| crate::display::device_id(0));
    // Whether the card on the bus will be the 3D one, which the backend has
    // to know: `attach_display` asks the same question of the same QEMU and
    // gets the same answer.
    let (_, gl) = crate::window::card(&binary, args.gl && card.is_some());
    let _ = command.args(window.arguments_with(card.as_deref(), gl, args.rendernode.as_deref()));
    let _ = command.args(judged_vnc(args, card.as_deref()));
    let _ = command.args(crate::window::keymap_arguments(&window, args)?);
    window.announce(card.as_deref());
    // The serial port, which is this machine's whole console.
    let _ = command.args(console.arguments()?);
    // A guest that reboots on a triple fault turns a crash into an endless
    // loop, which in CI is a timeout with no cause in the log. Not under
    // `--reset`, whose point is that the machine starts again: there a reset
    // restarts firmware and the loader, and a power-off only pauses QEMU, so
    // the loader can appear a second time only if the kernel reset it.
    if args.reset || args.keep_ram {
        let _ = command.args(["-action", "shutdown=pause"]);
    } else {
        let _ = command.arg("-no-reboot");
    }

    match arch {
        Arch::X86_64 => {
            let _ = command.args([
                "-machine",
                &x86_machine(&accelerator),
                // SMEP and SMAP are the two features the kernel relies on to
                // keep ring 0 out of user pages, so emulate a CPU that has them.
                // RDRAND and RDSEED too, which the kernel seeds its random
                // generator from beside firmware's bytes, so that path runs.
                // Under a hypervisor, the speculation controls as well, and
                // under KVM an invariant TSC; see `x86_cpu`.
                "-cpu",
                &x86_model(args, &binary, &accelerator),
                // A VT-d unit for stage 10's IOMMU domains, remapping
                // interrupts (`INTEL_IOMMU`), unless the boot is
                // `test-nvrm`'s without.
                "-device",
                intel_iommu(args),
            ]);
            // A controlled way for the guest to end the test: writing 0x10
            // to port 0xF4 exits QEMU with status 33. Left off for a run
            // that must power off as a PC does, through ACPI's S5.
            if !args.no_debug_exit {
                let _ = command.args(["-device", "isa-debug-exit,iobase=0xf4,iosize=0x04"]);
            }
            attach_intel_gpu_standin(&mut command, args);
            attach_tpm(&mut command, args);
            x86_heads(&mut command, args);
            // The image on the first port of q35's AHCI controller, where a
            // bare `-drive` puts it, spelled out only to give it `bootindex`.
            // Without one OVMF tries the virtio test disk first, because its
            // slot comes before the controller's, and says so:
            //
            //     BdsDxe: failed to load Boot0002 "UEFI Misc Device" from
            //     PciRoot(0x0)/Pci(0x3,0x0): Not Found
            //
            // which is harmless and the kind of noise that trains people to
            // skim the boot log.
            if !attach_live_medium(&mut command, arch, image, args) {
                let _ = command.args([
                    "-drive",
                    &format!("format=raw,file={},if=none,id=disk", display(image)),
                    "-device",
                    "ide-hd,drive=disk,bus=ide.0,bootindex=0",
                ]);
            }
        }
        Arch::Riscv64 => riscv_machine(&mut command, args, image),
        Arch::AArch64 | Arch::Armv7a => {
            // The same `virt` machine for both: a GICv2, a PL011 at the same
            // address, the architected timer, a virtio disk. Only the CPU
            // differs, and with it the width of everything the CPU does.
            let cpu = arm_cpu(arch);
            let _ = command.args(VIRT_MACHINE);
            // QEMU merges a second `-machine` into the first, so this adds to
            // `virt` rather than replacing it: `gic-version=3` for the GICv3
            // driver, `acpi=off` for the device-tree path the Pixel 7 takes.
            if let Ok(extra) = std::env::var("FERRIX_ARM_MACHINE") {
                let _ = command.args(["-machine", &extra]);
            }
            attach_device_tree(&mut command, args);
            let _ = command.args([
                "-cpu",
                &cpu,
                "-drive",
                &format!("format=raw,file={},if=none,id=disk", display(image)),
                "-device",
                "virtio-blk-device,drive=disk",
            ]);
            if arch == Arch::AArch64 && !crate::window::sole_screen(args) {
                // A framebuffer for the panic screen. `virt` has no display
                // device, and firmware offers graphics output only when there
                // is one; ramfb is the simplest one edk2 drives, and it needs
                // no display attached. ARMv7-A boots through U-Boot, which
                // this has not been tried with. Left off a boot that is
                // watched, for the reason `q35`'s VGA is: it would be the
                // console the window opens on.
                let _ = command.args(["-device", "ramfb"]);
            }
        }
    }

    attach_firmware_data(&mut command, arch, args);
    attach_display(&mut command, arch, args, &binary);
    attach_asked_for(&mut command, arch, args, &binary);
    attach_test_disk(&mut command, arch, args)?;
    attach_btrfs_disk(&mut command, arch)?;
    attach_install_disks(&mut command, arch, image, args);
    attach_root_disk(&mut command, arch, args)?;
    attach_nvme_scratch(&mut command, arch, args);
    attach_data_image(&mut command, arch, args)?;
    if let Some(home) = &args.home_image {
        attach_home(&mut command, arch, home, "kept for the next boot");
    }
    let network = attach_network(&mut command, arch, args)?;

    attach_firmware(&mut command, arch, &firmware)?;

    Ok((command, network))
}

/// The firmware's flash or ROM: EDK2's code and a fresh variable store, or
/// U-Boot and its environment.
fn attach_firmware(command: &mut Command, arch: Arch, firmware: &Firmware) -> Result<()> {
    match firmware {
        Firmware::Pflash { code, vars } => {
            let vars = prepare_vars(arch, code, vars.as_deref())?;
            let _ = command.args([
                "-drive",
                &format!("if=pflash,format=raw,readonly=on,file={}", display(code)),
            ]);
            let _ = command.args([
                "-drive",
                &format!("if=pflash,format=raw,file={}", display(&vars)),
            ]);
        }
        // U-Boot runs from RAM and keeps no variables: there is no store to
        // prepare, and so none for a previous run to have poisoned. Its
        // environment is given it, rewritten every boot, with no autoboot
        // delay (`crate::uboot_env`).
        Firmware::Bios(uboot) => {
            let _ = command.args(["-bios", &display(uboot)]);
            match std::fs::read(uboot)
                .ok()
                .and_then(|bytes| crate::uboot_env::bank(&bytes))
            {
                Some(bank) => {
                    let target = paths::build_dir(arch).join("uboot-env.fd");
                    std::fs::create_dir_all(paths::build_dir(arch))?;
                    std::fs::write(&target, bank)?;
                    let _ = command.args([
                        "-drive",
                        &format!(
                            "if=pflash,unit=1,format=raw,readonly=on,file={}",
                            display(&target)
                        ),
                    ]);
                }
                None => println!(
                    "  {arch}: no default environment found in {}; U-Boot counts down to boot",
                    display(uboot)
                ),
            }
        }
    }
    Ok(())
}

/// The x86-64 machine's VT-d unit: remapping interrupts (`INTEL_IOMMU`,
/// three-level tables), with four-level tables for `--vtd-aw48`
/// (`INTEL_IOMMU_AW48`), or without remapping for `test-nvrm`'s unisolated
/// boot (`INTEL_IOMMU_UNISOLATED`).
fn intel_iommu(args: &Args) -> &'static str {
    if args.amd_vi {
        AMD_IOMMU
    } else if args.unisolated_interrupts {
        INTEL_IOMMU_UNISOLATED
    } else if args.vtd_aw48 {
        INTEL_IOMMU_AW48
    } else {
        INTEL_IOMMU
    }
}

/// `test-intel-uapi`'s stand-in for ADL-N's GPU at 00:02.0
/// (`intel_uapi::STANDIN`): named before any device QEMU places on the root
/// bus itself, so the slot is still free.
fn attach_intel_gpu_standin(command: &mut Command, args: &Args) {
    if args.intel_gpu_standin {
        let _ = command.args(["-device", crate::intel_uapi::STANDIN]);
    }
}

/// A CRB TPM 2.0 behind `swtpm`'s control socket, for the TPM rows
/// (`Args::tpm_ctrl`): QEMU's `tpm-crb` at 0xFED40000 and its ACPI `TPM2` table.
fn attach_tpm(command: &mut Command, args: &Args) {
    if let Some(ctrl) = &args.tpm_ctrl {
        let _ = command.args([
            "-chardev",
            &format!("socket,id=chrtpm,path={ctrl}"),
            "-tpmdev",
            "emulator,id=tpm0,chardev=chrtpm",
            "-device",
            "tpm-crb,tpmdev=tpm0",
        ]);
    }
}

/// What firmware hands the guest besides its memory: the SMBIOS identity a
/// test boot holds the kernel to (`smbios::problem`), and a random source.
fn attach_firmware_data(command: &mut Command, arch: Arch, args: &Args) {
    let _ = command.args(crate::smbios::arguments());
    attach_rng(command, arch, args);
}

/// The root port QEMU's `edu` is below on x86-64, a safety partition's device
/// in `test-first-processes`.
pub(crate) const EDU_PORT: &str = "ferrix.port1";
/// The root port the `e1000e` no driver takes is below.
pub(crate) const E1000E_PORT: &str = "ferrix.port2";
/// The root port `test-nvme`'s scratch drive is below.
pub(crate) const NVME_PORT: &str = "ferrix.nvme.port";

/// A PCIe root port, with access control services unless
/// [`Args::port_without_acs`] names it.
fn root_port(args: &Args, id: &str, slot: u32) -> String {
    let without = if args.port_without_acs == Some(id) {
        ",disable-acs=on"
    } else {
        ""
    };
    format!("pcie-root-port,id={id},chassis={slot},slot={slot}{without}")
}

/// A virtio device on PCI, on every machine, for stage 10's enumeration to
/// find: a 64-bit BAR to size, MSI-X and virtio's vendor capabilities to
/// walk. An entropy source because it needs no backend and nothing on the
/// guest side depends on it, so it changes what firmware and the kernel see
/// on the bus and nothing else.
///
/// `disable-legacy=on,iommu_platform=on` sends the device's DMA through the
/// machine's IOMMU, which QEMU otherwise lets virtio bypass, and which the
/// out-of-domain fault stage 10 exits on needs. Not on ARMv7-A: U-Boot
/// 2025.10's virtio-pci driver fails a heap assertion
/// (`do_check_inuse_chunk`) and resets when a device offers
/// `VIRTIO_F_ACCESS_PLATFORM`, with or without an SMMU, while the loader is
/// still running on its boot services.
///
/// On x86-64 it sits behind a PCIe root port, where libvirt puts every
/// device it is given and where a passed-through GPU wants to be
/// (`docs/NVIDIA.md` §2.3): the DMAR names a root port by a sub-hierarchy
/// scope, and stage 10's out-of-domain fault then proves that a function
/// below a bridge gets a translated domain. A second root port holds QEMU's
/// `edu` device, which has MSI and no MSI-X, for stage 10's MSI check
/// (`device::check::check_msi`), and the root bus a `pci-testdev` with an
/// 8 GiB BAR for `device_aperture`'s (`device::config_check`). RV64's root
/// bus, behind its RISC-V IOMMU, holds an `edu` too, for the same MSI check
/// and check M1 before it (`device::check::check_unrouted_riscv`).
fn attach_rng(command: &mut Command, arch: Arch, args: &Args) {
    let rng = match arch {
        Arch::Armv7a => "virtio-rng-pci,disable-legacy=on",
        Arch::X86_64 => "virtio-rng-pci,disable-legacy=on,iommu_platform=on,bus=ferrix.port0",
        Arch::AArch64 | Arch::Riscv64 => "virtio-rng-pci,disable-legacy=on,iommu_platform=on",
    };
    if arch == Arch::Riscv64 {
        // QEMU's `edu`, which has MSI and no MSI-X, behind the RISC-V IOMMU
        // as every function on the root bus: stage 10's MSI check, and check
        // M1 before it (`device::check::check_unrouted_riscv`).
        let _ = command.args(["-device", "edu"]);
    }
    if arch == Arch::X86_64 {
        let _ = command.args([
            "-device",
            &root_port(args, "ferrix.port0", 1),
            "-device",
            &root_port(args, EDU_PORT, 2),
            // Its DMA mask widened to 32 bits from its own 28, so the
            // AMD-Vi row's checks can aim its DMA at any frame of the
            // guest's memory (`iommu/amdvi_check.rs`).
            "-device",
            "edu,bus=ferrix.port1,dma_mask=0xffffffff",
            // QEMU's e1000e, both MSI and MSI-X, with QEMU's subsystem
            // (the properties `hw/net/e1000e.c` declares), which no real
            // 82574L carries: stage 10's held-off check runs on it
            // (`device::check::check_held_off`), and no driver does. Its
            // netdev is a hub port with nothing else on the hub.
            "-device",
            &root_port(args, E1000E_PORT, 9),
            "-netdev",
            "hubport,id=ferrix.nonet,hubid=9",
            "-device",
            "e1000e,bus=ferrix.port2,subsys_ven=0x1af4,subsys=0x1100,netdev=ferrix.nonet",
            // A 64-bit prefetchable BAR of 8 GiB, which firmware can only
            // place above 4 GiB: what `device_aperture` must report whole
            // (`docs/NVIDIA.md` §12.1, check W1).
            "-device",
            "pci-testdev,membar=8G",
        ]);
    }
    let _ = command.args(["-device", rng]);
}

/// The clipboard of `--clipboard` (`docs/CLIPBOARD.md` §3.1): a
/// `virtio-serial` device with the one port SPICE's agent protocol has always
/// used, and QEMU's own half of that protocol behind it.
///
/// `qemu-vdagent` is a character device that speaks the host end of vdagent
/// with no SPICE server anywhere: it is a peer of whatever clipboard QEMU's
/// UI has -- a window's, or a VNC client's through the RFB extended clipboard
/// -- so the guest reaches the clipboard of whoever is watching it, on
/// whichever machine that is. `clipboard=on` is what makes it that peer;
/// without it the chardev exists and carries nothing. A window's clipboard
/// is only a peer in a QEMU built with `gtk_clipboard`, which neither of this
/// host's is; so on a Wayland host a watched boot's port goes to a socket
/// instead, and xtask is the peer (`crate::clipboard::host`).
///
/// `mouse` is left off: the agent announces no mouse capability, QEMU sends
/// no mouse state to an agent that has not asked for it, and the machine
/// already has a virtio tablet for that.
///
/// ARMv7-A is left out for the reason every other PCI virtio device here
/// leaves it out: U-Boot 2025.10's virtio-pci driver fails a heap assertion
/// on the bus this would add a device to.
fn attach_clipboard(command: &mut Command, arch: Arch, args: &Args) {
    if !args.clipboard || arch == Arch::Armv7a {
        return;
    }
    // `test-clipboard`, or on a Wayland host the bridge a watched boot runs
    // (`crate::clipboard::host`), is the host itself, over a socket it
    // listens on.
    let chardev = match &args.clipboard_socket {
        Some(path) => format!("socket,id=vdagent,path={}", path.display()),
        None => "qemu-vdagent,id=vdagent,name=vdagent,clipboard=on,mouse=off".to_owned(),
    };
    let _ = command.args(["-chardev", &chardev]);
    let _ = command.args([
        "-device",
        "virtio-serial-pci,id=vdagent-bus,disable-legacy=on,iommu_platform=on",
    ]);
    // The port's name is how the guest finds it; its number is QEMU's to
    // choose, and the guest matches on the name (`docs/CLIPBOARD.md` §3.3).
    let _ = command.args([
        "-device",
        "virtserialport,bus=vdagent-bus.0,chardev=vdagent,name=com.redhat.spice.0",
    ]);
    println!("  {arch}: clipboard over virtio-serial, port com.redhat.spice.0");
}

/// The devices a flag asks for and nothing else brings: the clipboard's
/// virtio-serial port, the sound card and `test-usb`'s bus, in that order.
fn attach_asked_for(command: &mut Command, arch: Arch, args: &Args, binary: &Path) {
    attach_clipboard(command, arch, args);
    attach_audio(command, arch, args, binary);
    attach_usb(command, arch, args);
    attach_usb_serial(command, arch, args);
    attach_usb_host(command, arch, args);
}

/// `test-driver-model`'s tree: QEMU's own, dumped, then edited and given
/// back, on the device-tree path (`docs/DRIVER-MODEL.md` §8). Both runs see
/// the same machine, so the tree describes it.
/// QEMU's RISC-V `virt`: `OpenSBI` in M-mode, EDK2 after it in S-mode, the
/// AIA's APLIC and IMSIC files, an NS16550A, and virtio-mmio slots, the disk
/// in one of them as on Arm. No ACPI: the kernel reads the device tree on
/// RISC-V (docs/riscv64.md).
///
/// A RISC-V IOMMU at 00:01.0, which QEMU's tree then names, and every other
/// PCI function's requests go through: stage 10's domains, as the SMMU on
/// Arm's `virt`. Before the devices that use it, so it is the function the
/// tree's `iommu-map` leaves out. `off=false` starts it bare rather than
/// off, so firmware's own DMA to the PCI disks passes until the kernel
/// points it at a directory.
///
/// `FERRIX_RISCV_IOMMU=platform` puts the machine's own unit there instead,
/// one that is no PCI function (`riscv,iommu` in the tree). QEMU has it from
/// 10.0 on, so `FERRIX_QEMU` names one where the machine's is older.
fn riscv_machine(command: &mut Command, args: &Args, image: &Path) {
    let cpu = arm_cpu(Arch::Riscv64);
    let _ = command.args(RISCV_VIRT_MACHINE);
    let asked = std::env::var_os("FERRIX_RISCV_IOMMU").is_some_and(|it| it == "platform");
    let unit: &[&str] = if asked || args.riscv_platform_iommu {
        &[
            "-machine",
            "iommu-sys=on",
            "-global",
            "riscv-iommu.off=false",
        ]
    } else {
        &["-device", "riscv-iommu-pci,addr=1.0,off=false"]
    };
    attach_device_tree(command, args);
    let _ = command.args([
        "-cpu",
        &cpu,
        "-drive",
        &format!("format=raw,file={},if=none,id=disk", display(image)),
        "-device",
        "virtio-blk-device,drive=disk",
    ]);
    let _ = command.args(unit);
}

fn attach_device_tree(command: &mut Command, args: &Args) {
    if args.device_tree.is_some() || args.dump_device_tree.is_some() {
        let _ = command.args(["-machine", "acpi=off"]);
    }
    if let Some(dump) = &args.dump_device_tree {
        let _ = command.args(["-machine", &format!("dumpdtb={}", display(dump))]);
    }
    if let Some(tree) = &args.device_tree {
        let _ = command.args(["-dtb", &display(tree)]);
    }
}

/// `test-ft232h`'s device: one of the host's own, by QEMU's `usb-host`
/// properties, on a `qemu-xhci` controller of its own. Only that gate sets
/// it, for the one adapter the customer approved; QEMU detaches the host's
/// driver from that device alone and gives it back when it exits.
fn attach_usb_host(command: &mut Command, arch: Arch, args: &Args) {
    let Some(properties) = &args.usb_host else {
        return;
    };
    println!("  {arch}: the host's USB device {properties}, passed through on qemu-xhci");
    if args.usb.is_none() && args.usb_serial.is_none() {
        let _ = command.args(["-device", &format!("qemu-xhci,id={USB_BUS}")]);
    }
    let _ = command.args([
        "-device",
        &format!("usb-host,bus={USB_BUS}.0,{properties},id=hostusb"),
    ]);
}

/// A virtio-snd card (`docs/AUDIO.md` §4), when `--audio` names a backend,
/// or when `--everything` asks for a desktop with all of it, which gets the
/// host's own sound server as this QEMU knows it
/// ([`crate::window::audio_backend`]).
///
/// `wav:PATH` writes what the guest plays to `PATH` with QEMU's mixing
/// engine off, so the file holds the stream's own frames, neither resampled
/// nor scaled; any other backend is passed to `-audiodev` as named, for a
/// person to hear. Through the IOMMU but on ARMv7-A, as every virtio device.
fn attach_audio(command: &mut Command, arch: Arch, args: &Args, binary: &Path) {
    let chosen = if args.everything && args.audio.is_none() {
        let found = crate::window::audio_backend(binary).map(str::to_owned);
        if found.is_none() {
            println!(
                "  {arch}: no sound: {} has none of pipewire, pa, coreaudio or dsound \
                 (`-audiodev help`); name one with --audio",
                binary.display()
            );
        }
        found
    } else {
        args.audio.clone()
    };
    let Some(backend) = &chosen else {
        return;
    };
    // A sound server's stream at the card's own rate, so QEMU's mixing
    // engine does not resample it, and with 100 ms of the server's buffer
    // rather than 46: a host busy enough to starve QEMU's main loop for
    // longer than that was heard as crackle.
    let audiodev = match backend.strip_prefix("wav:") {
        Some(path) => format!("wav,id=snd0,path={path},out.mixing-engine=off"),
        None if matches!(backend.as_str(), "pipewire" | "pa") => {
            format!("{backend},id=snd0,out.frequency=48000,out.latency=100000")
        }
        None => format!("{backend},id=snd0,out.frequency=48000"),
    };
    let flags = if arch == Arch::Armv7a {
        "disable-legacy=on"
    } else {
        "disable-legacy=on,iommu_platform=on"
    };
    let _ = command.args(["-audiodev", &audiodev]);
    let _ = command.args([
        "-device",
        &format!("virtio-sound-pci,audiodev=snd0,{flags}"),
    ]);
    println!("  {arch}: sound over virtio-snd, backend {backend}");
}

/// The display of iteration 1 (`docs/DISPLAY.md` §3), when `--display` or
/// `test-display` asks for it: a virtio-gpu device beside the firmware's own
/// head, so the panic screen keeps the head it has, through the IOMMU like
/// every other PCI virtio device except on ARMv7-A, where U-Boot resets when
/// a device offers `VIRTIO_F_ACCESS_PLATFORM` (see [`attach_rng`]); and QMP,
/// when a port was picked for it.
fn attach_display(command: &mut Command, arch: Arch, args: &Args, binary: &Path) {
    let flags = if arch == Arch::Armv7a {
        "disable-legacy=on"
    } else {
        "disable-legacy=on,iommu_platform=on"
    };
    if args.display {
        // One device a screen. QEMU gives each its own console, which is
        // what a screendump names and what makes the guest's second card a
        // second monitor; a second *output* of one device stays disabled
        // until a host window manager resizes it, which a headless test has
        // nothing to do.
        // Which card, and whether it turned out to be the 3D one: a display
        // backend without GL will not have it, and the answer decides both.
        let (gl_card, _) = crate::window::card(binary, args.gl);
        for index in 0..args.screens.max(1) {
            // A watched boot pins the cards high on the bus, for the reason
            // `WATCHED_CARD_SLOT` gives. A judged one says nothing and lets
            // QEMU assign, because the bus a test enumerates is the bus it
            // has always enumerated.
            let slot = if crate::window::sole_screen(args) {
                format!(",addr=0x{:x}", WATCHED_CARD_SLOT + index)
            } else {
                String::new()
            };
            // Venus keeps its rings and every host-visible allocation in blob
            // resources, which the host maps into a window of its own:
            // `hostmem` is that window's size, and a gigabyte is room for a
            // Vulkan program's allocations many times over.
            let venus = if args.venus && gl_card == crate::window::GL_CARD {
                ",venus=on,blob=on,hostmem=1G"
            } else {
                ""
            };
            // `ioeventfd=on`, which QEMU's virtio-gpu devices alone default
            // off: without it the driver's doorbell is an exit to QEMU that
            // handles the queue -- and on the 3D card runs the frame's GL --
            // before the guest's processor comes back, which billed a
            // compositor's frames to the driver as a fifth of a processor.
            // With it the doorbell is an eventfd, and QEMU takes the queue up
            // in its own loop.
            //
            // `edid=on`, QEMU's default for these devices, said rather than
            // assumed: the EDID `GET_EDID` answers with is the one place QEMU
            // tells the guest the refresh of the host monitor its window is
            // on (75 Hz where no window says, as under VNC), and the driver
            // reports it for the kernel to list the card's modes at.
            let _ = command.args([
                "-device",
                // 1024x768 is what every judged boot's pictures are of;
                // `run-compositor` says another.
                &format!(
                    "{card},id={id}{slot},{flags}{venus},ioeventfd=on,edid=on,\
                     xres={wide},yres={tall}",
                    card = gl_card,
                    id = crate::display::device_id(index),
                    wide = args.size.map_or(1024, |size| size.0),
                    tall = args.size.map_or(768, |size| size.1),
                ),
            ]);
        }
    }
    // A keyboard and a tablet, which is what QEMU's own HID devices are and
    // what `input-send-event` over QMP drives. The tablet rather than the
    // mouse: it reports absolute positions, so a monitor command names a
    // pixel rather than a movement, which is what a test can check.
    // `--display` brings them too: a screen with no keyboard and no pointer
    // is not a machine anybody drives, and the compositor `run --display`
    // starts wants a seat.
    if args.input || args.display {
        for kind in ["virtio-keyboard-pci", "virtio-tablet-pci"] {
            let _ = command.args(["-device", &format!("{kind},{flags}")]);
        }
    }
    // A mouse, for a boot that moves the pointer by distances as a game's
    // locked pointer is moved (`test-compositor --boot locked`, `--boot lane`).
    if args.mouse {
        let _ = command.args(["-device", &format!("virtio-mouse-pci,{flags}")]);
    }
    // The head firmware draws on, created after the cards so that QEMU's
    // first console is a card and a window opens on the compositor. On
    // `q35` that is a VGA in place of the machine's own, which
    // `qemu_command` took away with `-vga none`; on `virt` it is the `ramfb`
    // the arch arm leaves to this.
    if crate::window::sole_screen(args) {
        match arch {
            Arch::X86_64 => {
                let _ = command.args(["-device", &format!("VGA,addr=0x{FIRMWARE_SLOT:x}")]);
            }
            Arch::AArch64 => {
                let _ = command.args(["-device", "ramfb"]);
            }
            Arch::Armv7a | Arch::Riscv64 => {}
        }
    }
    if let Some(port) = args.qmp_port {
        let _ = command.args(["-qmp", &format!("tcp:127.0.0.1:{port},server=on,wait=off")]);
    }
}

/// Where a watched boot's first card goes on the bus, the next one a slot
/// along.
///
/// Two orders decide two different things, and a window needs them to
/// disagree. QEMU's consoles are in device *creation* order, and it shows the
/// first one; firmware picks its graphics output in PCI *address* order. So a
/// watched boot creates the cards first and puts them high on the bus, and
/// creates the head firmware should use last and puts it low: the window
/// opens on the compositor, and the loader's framebuffer is still not the
/// card the ring-3 driver takes over.
///
/// Both are pinned rather than one, because QEMU fills the low slots as it
/// realizes devices and this machine's count changes with `--net` and the
/// test disks: a slot that is free today is the network's tomorrow.
const WATCHED_CARD_SLOT: u32 = 0x10;

/// Where a watched boot's firmware head goes: below the cards, and clear of
/// the slots QEMU assigns from the bottom.
const FIRMWARE_SLOT: u32 = 0x0a;

/// The x86-64 machine's VGA, as the boot wants it.
fn x86_heads(command: &mut Command, args: &Args) {
    // The machine's own VGA, which `q35` adds unasked, is QEMU's
    // first console and the card is the second, so a window opens on
    // firmware's head and the compositor draws out of sight. A boot
    // that is watched takes the VGA away and leaves the card as the
    // only console; a boot that is judged keeps it, because the
    // loader's framebuffer is then VGA's rather than the card the
    // driver takes over, which is `docs/DISPLAY.md` §2.4's hazard.
    if crate::window::sole_screen(args) {
        let _ = command.args(["-vga", "none"]);
    }
    // The firmware-screen boot's head: a VGA whose EDID prefers
    // 1024x768, the size every judged picture is of. OVMF takes the
    // preferred size for its graphics output, so the firmware chose
    // that mode and nothing in the guest ever sets one.
    if args.firmware_screen && !crate::window::sole_screen(args) {
        let _ = command.args([
            "-vga",
            "none",
            "-device",
            &format!("VGA,id={FIRMWARE_SCREEN_ID},xres=1024,yres=768"),
        ]);
    }
}

/// The QEMU id of the firmware-screen boot's VGA, which its screendumps
/// name (`compositor::firmware_screen`).
pub(crate) const FIRMWARE_SCREEN_ID: &str = "firmware";

/// The MAC address the guest's virtio-net device carries.
///
/// QEMU's own default for the first NIC, kept so that a guest driver, a DHCP
/// lease and a packet capture all name the guest the same way whether the
/// frames went through this gateway or through anything else.
pub(crate) const GUEST_MAC: &str = "52:54:00:12:34:56";

/// What `--net` leaves behind for the caller to hold: the gateway serving the
/// guest's wire.
type Network = Option<crate::gateway::Gateway>;

/// Give the guest a network device, or deliberately no network at all.
///
/// Without `--net` this is the argument it always was, and the comment is the
/// one that was on it, because the reason has not changed: QEMU adds a network
/// device by default, and on AArch64 firmware then finds a PCI option ROM built
/// for x86 and says so —
///
/// ```text
/// Image type X64 can't be loaded on AARCH64 UEFI system.
/// ```
///
/// — which is alarming, unrelated to us, and exactly the kind of noise that
/// trains people to skim the boot log.
///
/// With `--net` the device is a virtio-net on PCI whose backend is a UDP socket
/// on the loopback, with `xtask`'s own gateway on the other end of it;
/// `gateway` says why that rather than `-netdev user`. `-netdev` is enough on
/// its own to stop QEMU adding its default device, so `-net none` is not also
/// passed: QEMU warns about mixing the two families.
///
/// The same virtio flags as every other device this tool attaches, and the same
/// ARMv7-A exception: U-Boot 2025.10's virtio-pci driver fails a heap assertion
/// and resets when a device offers `VIRTIO_F_ACCESS_PLATFORM`.
fn attach_network(command: &mut Command, arch: Arch, args: &Args) -> Result<Network> {
    if !args.net {
        let _ = command.args(["-net", "none"]);
        return Ok(None);
    }
    let gateway = crate::gateway::Gateway::start(args.resolver, &args.forwards)?;
    println!(
        "  {arch}: network through xtask's gateway: guest {}, gateway {}, DNS {}",
        crate::gateway::GUEST_IP,
        crate::gateway::GATEWAY_IP,
        crate::gateway::DNS_IP
    );
    for forward in &args.forwards {
        println!(
            "  {arch}: 127.0.0.1:{} forwards to the guest's port {}",
            forward.host, forward.guest
        );
    }
    let _ = command.args([
        "-netdev",
        &format!(
            concat!(
                "dgram,id=net0,local.type=inet,local.host=127.0.0.1,local.port=0,",
                "remote.type=inet,remote.host={},remote.port={}"
            ),
            gateway.address().ip(),
            gateway.address().port()
        ),
    ]);
    let flags = if arch == Arch::Armv7a {
        "disable-legacy=on"
    } else {
        "disable-legacy=on,iommu_platform=on"
    };
    // `test-netboot` boots through the card, under firmware that drives it
    // only when the boot order names it; one after the image's `bootindex=0`.
    let order = if args.net_boot { ",bootindex=1" } else { "" };
    let _ = command.args([
        "-device",
        &format!("virtio-net-pci,netdev=net0,mac={GUEST_MAC},{flags}{order}"),
    ]);
    Ok(Some(gateway))
}

/// Say what the gateway saw, once the guest has stopped talking to it.
///
/// A network test that fails says the guest never got an address, or never
/// resolved a name. Which of those is a driver that never transmitted and which
/// is a gateway that dropped what it was given is not visible from the guest's
/// side at all, and is exactly what these counters answer.
fn report_network(network: &Network) {
    if let Some(gateway) = network {
        println!("  gateway: {}", gateway.counters().report());
        if gateway.counters().frames_in() == 0 {
            println!("  gateway: the guest never transmitted a frame");
        }
    }
}

/// Attach the test disk as a second virtio device on PCI: a block device, for
/// stage 10's ring-3 driver to read sectors from.
///
/// `test_disk` says what each sector holds, and writes the image on demand, so
/// nothing has to run before QEMU does; the layout goes to this command's
/// output, since the serial log holds only what the guest printed. Read-only,
/// because a driver test that could write would change what the next one reads.
///
/// Added after the entropy device, so that one keeps its slot, and with the
/// same flags for the same reasons: DMA through the IOMMU, except on ARMv7-A,
/// where U-Boot resets when a device offers `VIRTIO_F_ACCESS_PLATFORM`. No
/// `bootindex`: the first sector holds no partition table and no filesystem,
/// so firmware that looks at the disk finds nothing to boot and goes on to the
/// image.
/// `test-usb`'s bus: a `qemu-xhci` controller, a hub on its first port with a
/// keyboard and a tablet behind it, a mouse on its second, and a memory stick
/// on its third. Emulated devices only: nothing of the host's is ever
/// attached.
fn attach_usb(command: &mut Command, arch: Arch, args: &Args) {
    let Some(stick) = &args.usb else {
        return;
    };
    println!(
        "  {arch}: qemu-xhci with a hub, a keyboard and a tablet behind it, a mouse, and {} as a stick",
        display(stick)
    );
    // Each of the controller's four sockets is a USB 3 root port (1 to 4)
    // and a USB 2 one (5 to 8), and a device shows on the one its speed
    // takes: the hub and the mouse at full speed on ports 5 and 6, the stick
    // at SuperSpeed on port 3.
    let _ = command.args(["-device", &format!("qemu-xhci,id={USB_BUS}")]);
    let _ = command.args([
        "-device",
        &format!("usb-hub,bus={USB_BUS}.0,port=1,id=usbhub"),
    ]);
    let _ = command.args(["-device", &usb_keyboard(USB_KEYBOARD_ID)]);
    // An absolute pointer, as a KVM switch's is: X and Y from 0 to 32767.
    let _ = command.args([
        "-device",
        &format!("usb-tablet,bus={USB_BUS}.0,port=1.2,id=usbtablet"),
    ]);
    let _ = command.args([
        "-device",
        &format!("usb-mouse,bus={USB_BUS}.0,port=2,id=usbmouse"),
    ]);
    let _ = command.args([
        "-drive",
        &format!("file={},if=none,format=raw,id=usbstick", display(stick)),
    ]);
    let _ = command.args([
        "-device",
        &format!("usb-storage,bus={USB_BUS}.0,port=3,drive=usbstick,id=usbdisk"),
    ]);
}

/// `test-usb-serial`'s bus: QEMU's `usb-serial`, an emulated FT232BM,
/// behind `test-usb`'s controller or one of its own, its line a Unix socket
/// the gate connects to, and QEMU's trace of the rates it is set to in a
/// file beside it. Emulated only: no host serial adapter is ever attached.
fn attach_usb_serial(command: &mut Command, arch: Arch, args: &Args) {
    let Some(socket) = &args.usb_serial else {
        return;
    };
    println!(
        "  {arch}: QEMU's usb-serial (an FT232BM) on qemu-xhci, its line the socket {}",
        display(socket)
    );
    if args.usb.is_none() {
        // A keyboard beside it, which must keep typing whatever becomes of
        // the serial adapter's driver.
        let _ = command.args(["-device", &format!("qemu-xhci,id={USB_BUS}")]);
        let _ = command.args(["-device", &format!("usb-kbd,bus={USB_BUS}.0,id=serialkbd")]);
    }
    let _ = command.args([
        "-chardev",
        &format!(
            "socket,id=ftdi0,path={},server=on,wait=off",
            display(socket)
        ),
    ]);
    // Plugged in from the start: otherwise QEMU attaches the device only
    // once something has connected to the socket, which is the gate, after
    // the guest is up.
    let _ = command.args([
        "-device",
        &format!("usb-serial,bus={USB_BUS}.0,chardev=ftdi0,id=ftdi,always-plugged=on"),
    ]);
    // The trace's `file=` is the simple backend's; the log backend, which
    // the host's QEMU is built with, writes to `-D`'s file.
    let trace = usb_serial_trace(socket);
    let _ = command.args([
        "-trace",
        &format!("enable=usb_serial_set_*,file={}", display(&trace)),
    ]);
    let _ = command.args(["-D", &display(&trace)]);
}

/// Where QEMU traces the rates the emulated FT232BM is set to.
pub(crate) fn usb_serial_trace(socket: &Path) -> PathBuf {
    socket.with_extension("trace")
}

/// The xHCI controller's id on QEMU's command line.
const USB_BUS: &str = "xhci";
/// The id of the keyboard the boot starts with.
pub(crate) const USB_KEYBOARD_ID: &str = "usbkbd";

/// A `usb-kbd` behind the hub, as `-device` and QMP's `device_add` take it.
pub(crate) fn usb_keyboard(id: &str) -> String {
    format!("usb-kbd,bus={USB_BUS}.0,port=1.1,id={id}")
}

fn attach_test_disk(command: &mut Command, arch: Arch, args: &Args) -> Result<()> {
    let disk = test_disk::ensure()?;
    println!(
        "  {arch}: test disk {} as virtio-blk-pci: {}",
        display(&disk),
        test_disk::describe()
    );
    let _ = command.args([
        "-drive",
        &format!(
            "file={},if=none,format=raw,id=testdisk,readonly=on",
            display(&disk)
        ),
    ]);
    let device = if arch == Arch::Armv7a || args.disk_round_iommu {
        "virtio-blk-pci,drive=testdisk,disable-legacy=on"
    } else {
        "virtio-blk-pci,drive=testdisk,disable-legacy=on,iommu_platform=on"
    };
    let _ = command.args(["-device", device]);
    Ok(())
}

/// Attach the btrfs fixture as a third virtio device on PCI, after the
/// pattern disk so that it is `vdb`: the disk stage 11's exit mounts. The
/// same flags as the pattern disk, for the same reasons, and read-only, since
/// the mount is.
fn attach_btrfs_disk(command: &mut Command, arch: Arch) -> Result<()> {
    let disk = btrfs_disk::ensure()?;
    println!(
        "  {arch}: btrfs disk {} as virtio-blk-pci: {}",
        display(&disk),
        btrfs_disk::describe()
    );
    let _ = command.args([
        "-drive",
        &format!(
            "file={},if=none,format=raw,id=btrfsdisk,readonly=on",
            display(&disk)
        ),
    ]);
    let device = if arch == Arch::Armv7a {
        "virtio-blk-pci,drive=btrfsdisk,disable-legacy=on"
    } else {
        "virtio-blk-pci,drive=btrfsdisk,disable-legacy=on,iommu_platform=on"
    };
    let _ = command.args(["-device", device]);
    attach_btrfs_write_disk(command, arch)
}

/// Attach the btrfs compiler volume for `test-rustc`, `test-selfhost` or a
/// default boot. It carries no root label, so the kernel mounts it at
/// `/data`. Under `snapshot=on` unless [`Args::data_image_kept`]: what the
/// guest writes goes to a file QEMU throws away, so the next run reads the
/// volume as this one did. Under `--persistent`, `run` and `run-compositor`
/// attach the machine's own copy of the volume instead, and keep what is
/// written to it (`crate::persistent`).
fn attach_data_image(command: &mut Command, arch: Arch, args: &Args) -> Result<()> {
    if let Some(disk) = &args.data_disk {
        println!("  {arch}: btrfs volume {disk} at /data, served by this process");
        attach_data_drive(
            command,
            arch,
            &format!("file={disk},if=none,format=raw,id=btrfsdata,cache=writeback"),
        );
        return Ok(());
    }
    let Some(volume) = &args.data_image else {
        return Ok(());
    };
    let persistent =
        args.persistent && matches!(args.command.as_deref(), Some("run" | "run-compositor"));
    let copy;
    let volume = if persistent {
        copy = crate::persistent::data_volume(volume, args.reset_flash)?;
        &copy
    } else {
        volume
    };
    crate::wsl::wake(volume)?;
    let (snapshot, said) = if args.data_image_read_only && !persistent {
        (",readonly=on", "read-only")
    } else if args.data_image_kept || persistent {
        ("", "kept")
    } else {
        (",snapshot=on", "snapshot")
    };
    println!(
        "  {arch}: btrfs volume {} at /data, {said}",
        display(volume)
    );
    attach_data_drive(
        command,
        arch,
        &format!(
            "file={},if=none,format=raw,id=btrfsdata{snapshot}",
            display(volume)
        ),
    );
    Ok(())
}

/// The drive `drive` describes, as the volume at `/data`.
fn attach_data_drive(command: &mut Command, arch: Arch, drive: &str) {
    let _ = command.args(["-drive", drive]);
    let device = if arch == Arch::Armv7a {
        "virtio-blk-pci,drive=btrfsdata,disable-legacy=on"
    } else {
        "virtio-blk-pci,drive=btrfsdata,disable-legacy=on,iommu_platform=on"
    };
    let _ = command.args(["-device", device]);
}

/// The live ISO as `test-iso` boots it, first in the firmware's boot order:
/// a CD on q35's first AHCI port (`boot_cdrom`), or a USB stick on an xHCI
/// controller of its own (`boot_usb`). Whether it attached one, or the
/// image boots some other way (`boot_virtio`, `boot_nvme`, `boot_sata`):
/// false leaves the image to the default AHCI disk.
fn attach_live_medium(command: &mut Command, arch: Arch, image: &Path, args: &Args) -> bool {
    if args.boot_cdrom {
        println!(
            "  {arch}: {} as a CD on the AHCI port, booted from",
            display(image)
        );
        let _ = command.args([
            "-drive",
            &format!(
                "format=raw,file={},if=none,id=disk,media=cdrom,readonly=on",
                display(image)
            ),
            "-device",
            "ide-cd,drive=disk,bus=ide.0,bootindex=0",
        ]);
        true
    } else if args.boot_usb {
        println!("  {arch}: {} as a USB stick, booted from", display(image));
        let _ = command.args([
            "-device",
            "qemu-xhci,id=livexhci",
            "-drive",
            &format!("format=raw,file={},if=none,id=disk", display(image)),
            "-device",
            "usb-storage,bus=livexhci.0,drive=disk,bootindex=0,removable=on",
        ]);
        true
    } else {
        args.boot_virtio || args.boot_nvme || args.boot_sata
    }
}

/// `test-install`'s disks, after the three every boot has: the live disk and
/// the target as `vdd` and `vde`, or the installed disk alone as `vdd`,
/// booted from (`tools/common/xtask/src/installer.rs`).
fn attach_install_disks(command: &mut Command, arch: Arch, image: &Path, args: &Args) {
    let virtio = |id: &str, boot: bool| {
        let boot = if boot { ",bootindex=0" } else { "" };
        format!("virtio-blk-pci,drive={id},disable-legacy=on,iommu_platform=on{boot}")
    };
    if args.boot_nvme && arch == Arch::X86_64 {
        attach_boot_nvme(command, arch, image);
    }
    if args.boot_sata && arch == Arch::X86_64 {
        attach_boot_sata(command, arch, image);
    }
    if args.boot_virtio && arch == Arch::X86_64 {
        println!("  {arch}: {} as a virtio disk, booted from", display(image));
        let _ = command.args([
            "-drive",
            &format!("file={},if=none,format=raw,id=installed", display(image)),
            "-device",
            &virtio("installed", true),
        ]);
    }
    if let Some((live, target)) = &args.install_disks {
        println!(
            "  {arch}: live disk {} and target {} as vdd and vde",
            display(live),
            display(target)
        );
        let _ = command.args([
            "-drive",
            &format!(
                "file={},if=none,format=raw,id=live,readonly=on",
                display(live)
            ),
            "-device",
            &virtio("live", false),
            "-drive",
            &format!("file={},if=none,format=raw,id=target", display(target)),
            "-device",
            &virtio("target", false),
        ]);
    }
    for (index, extra) in args.extra_disks.iter().enumerate() {
        println!("  {arch}: {} as a further disk", display(extra));
        let id = format!("extra{index}");
        let _ = command.args([
            "-drive",
            &format!("file={},if=none,format=raw,id={id}", display(extra)),
            "-device",
            &virtio(&id, false),
        ]);
    }
}

/// Attach the root disk as the fifth virtio device, so it is `vdd` and the
/// kernel puts `/` on it — for the commands someone sits at, `run` and
/// `run-compositor`, unless `--tmpfs-root` says otherwise; and, made fresh
/// each time so the boot depends on nothing an earlier one left, for
/// `test-init`, whose pid 1 the switch moves onto it (`docs/INIT.md` §7.3),
/// `test-clipboard`, whose driver starts before that switch and whose agent
/// after it, and `test-chrome-window`, `test-restart` and
/// `test-rename-crash` and `test-disk-offline` under `--btrfs-root`; the
/// last two keep it between their
/// boots once it asks (`btrfs_disk::keep_test_root`).
fn attach_root_disk(command: &mut Command, arch: Arch, args: &Args) -> Result<()> {
    // A test's root is made fresh for it, so its boot still depends on
    // nothing an earlier one left.
    let test = (args.btrfs_root
        && matches!(
            args.command.as_deref(),
            Some(
                "test-chrome-window"
                    | "test-restart"
                    | "test-nvme"
                    | "test-rename-crash"
                    | "test-disk-offline"
            )
        ))
        || matches!(
            args.command.as_deref(),
            Some("test-init" | "test-clipboard")
        );
    if !test && !matches!(args.command.as_deref(), Some("run" | "run-compositor")) {
        return Ok(());
    }
    if args.tmpfs_root {
        println!("  {arch}: / in memory, as --tmpfs-root asks; the btrfs root is left off");
        return Ok(());
    }
    let (disk, made) = if test && btrfs_disk::test_root_kept() {
        (btrfs_disk::test_root_path(arch), false)
    } else if test {
        (btrfs_disk::ensure_test_root(arch)?, true)
    } else {
        btrfs_disk::ensure_root(args.reset_root || args.reset_flash)?
    };
    println!(
        "  {arch}: btrfs root {}, {}",
        display(&disk),
        if made {
            "made empty; the kernel installs the system on it at this boot"
        } else {
            "kept between boots (--reset-root starts it over, --tmpfs-root leaves it off)"
        }
    );
    let home = if test {
        None
    } else {
        Some(btrfs_disk::ensure_home(args.reset_flash)?)
    };
    let _ = command.args([
        "-drive",
        &format!(
            "file={},if=none,format=raw,id=btrfsroot,cache=writeback",
            display(&disk)
        ),
    ]);
    if args.nvme && arch != Arch::Armv7a {
        attach_nvme_root(command, arch);
    } else {
        let device = if arch == Arch::Armv7a {
            "virtio-blk-pci,drive=btrfsroot,disable-legacy=on"
        } else {
            "virtio-blk-pci,drive=btrfsroot,disable-legacy=on,iommu_platform=on"
        };
        let _ = command.args(["-device", device]);
    }
    // The users' files, beside the root and kept when it starts over: the
    // kernel mounts the disk at `/home` by its label.
    if let Some((home, made)) = home {
        let said = if made {
            "made empty; init makes each account's home on it"
        } else {
            "as the last boot left it (--reset-flash starts it over)"
        };
        attach_home(command, arch, &home, said);
    }
    Ok(())
}

/// The serial number of the N150 box's drive under `test-n150`.
pub(crate) const NVME_BOOT_SERIAL: &str = "ferrix-n150";

/// Attach `image` as the machine's one boot disk: an NVMe drive on a root
/// port of its own, first in the firmware's boot order, as the N150 box's
/// M.2 drive is (`crate::n150`). OVMF boots it through its own NVMe driver
/// and finds the loader at the EFI system partition's fallback path.
/// Chassis and slot numbers continue after [`attach_nvme_scratch`]'s.
fn attach_boot_nvme(command: &mut Command, arch: Arch, image: &Path) {
    println!(
        "  {arch}: {} as an NVMe drive ({NVME_BOOT_SERIAL}) on a root port, booted from",
        display(image)
    );
    let _ = command.args([
        "-drive",
        &format!(
            "file={},if=none,format=raw,id=n150,cache=writeback",
            display(image)
        ),
        "-device",
        "pcie-root-port,id=ferrix.n150.port,chassis=6,slot=6",
        "-device",
        &format!("nvme,drive=n150,serial={NVME_BOOT_SERIAL},bus=ferrix.n150.port,bootindex=0"),
    ]);
}

/// Attach `image` as the machine's one boot disk: a SATA drive on the first
/// port of q35's AHCI controller (ICH9, 00:1f.2), first in the firmware's
/// boot order, as an N150 box with a SATA drive has it (`crate::n150`). The
/// serial is [`NVME_BOOT_SERIAL`], the box's drive's under either bus.
fn attach_boot_sata(command: &mut Command, arch: Arch, image: &Path) {
    println!(
        "  {arch}: {} as a SATA drive ({NVME_BOOT_SERIAL}) on the AHCI controller, booted from",
        display(image)
    );
    let _ = command.args([
        "-drive",
        &format!(
            "file={},if=none,format=raw,id=n150,cache=writeback",
            display(image)
        ),
        "-device",
        &format!("ide-hd,drive=n150,bus=ide.0,bootindex=0,serial={NVME_BOOT_SERIAL}"),
    ]);
}

/// The serial number of the NVMe drive the root is on under `--nvme`.
pub(crate) const NVME_ROOT_SERIAL: &str = "ferrix-nvme-root";
/// The serial number of `test-nvme`'s scratch drive.
pub(crate) const NVME_SCRATCH_SERIAL: &str = "ferrix-nvme-4k";

/// Attach the drive `btrfsroot` as an NVMe drive below a PCIe switch: a
/// root port, the switch's upstream port, one downstream port, and the
/// controller on that.
///
/// That is where a PC's chipset puts an M.2 slot -- the first real drive
/// goes into one (`docs/NVME.md`) -- and it is two bridges more than the
/// root port every other device here sits on, so the function's bus number
/// is one firmware assigned through three levels, and its IOMMU scope is a
/// path through them. Chassis and slot numbers continue from
/// [`attach_rng`]'s two ports.
fn attach_nvme_root(command: &mut Command, arch: Arch) {
    println!(
        "  {arch}: the btrfs root is an NVMe drive ({NVME_ROOT_SERIAL}) below a root port and a \
         PCIe switch"
    );
    let _ = command.args([
        "-device",
        "pcie-root-port,id=ferrix.nvme.root,chassis=3,slot=3",
        "-device",
        "x3130-upstream,id=ferrix.nvme.up,bus=ferrix.nvme.root",
        "-device",
        "xio3130-downstream,id=ferrix.nvme.down,bus=ferrix.nvme.up,chassis=4,slot=4",
        "-device",
        &format!("nvme,drive=btrfsroot,serial={NVME_ROOT_SERIAL},bus=ferrix.nvme.down"),
    ]);
}

/// Attach `test-nvme`'s scratch image as a second NVMe drive, with
/// 4096-byte logical blocks, on a root port of its own (the root bus on
/// AArch64, unless `FERRIX_NVME_BELOW_PORT` is set); through blkdebug
/// when the gate injects a fault, and with QEMU's trace of the NVMe model
/// when it asks for the witness.
fn attach_nvme_scratch(command: &mut Command, arch: Arch, args: &Args) {
    if let Some(trace) = &args.nvme_trace {
        for event in [
            "pci_nvme_flush_ns",
            "pci_nvme_mmio_shutdown_set",
            "pci_nvme_mmio_stopped",
            "pci_nvme_mmio_start_success",
        ] {
            let _ = command.args(["-trace", &format!("enable={event}")]);
        }
        // The trace comes on QEMU's standard error, beside the DMA fault
        // trace this tool judges every run by; the sieve puts these lines
        // in the file.
        crate::noise::keep("pci_nvme_", trace);
    }
    let Some(scratch) = &args.nvme_scratch else {
        return;
    };
    println!(
        "  {arch}: scratch NVMe drive {} ({NVME_SCRATCH_SERIAL}), 4096-byte blocks{}",
        display(scratch),
        if args.nvme_fault.is_some() {
            ", read through blkdebug"
        } else {
            ""
        }
    );
    let file = match &args.nvme_fault {
        Some(rules) => format!(
            "file=blkdebug:{}:{},if=none,format=raw,id=nvmescratch,cache=writeback",
            display(rules),
            display(scratch)
        ),
        None => format!(
            "file={},if=none,format=raw,id=nvmescratch,cache=writeback",
            display(scratch)
        ),
    };
    let _ = command.args(["-drive", &file]);
    // On x86-64, a root port of its own. On AArch64, the root bus: a
    // function below a bridge there has its DMA faulted by the SMMUv3
    // (`docs/BACKLOG.md`, found by this gate on 2026-10-10), and nothing
    // else on that machine sits below one.
    let bus = if std::env::var_os("FERRIX_NVME_BELOW_PORT").is_some() || arch == Arch::X86_64 {
        let _ = command.args(["-device", &root_port(args, NVME_PORT, 5)]);
        if args.nvme_scratch_below_switch {
            let _ = command.args([
                "-device",
                "x3130-upstream,id=ferrix.scratch.up,bus=ferrix.nvme.port",
                "-device",
                "xio3130-downstream,id=ferrix.scratch.down,bus=ferrix.scratch.up,chassis=10,slot=10",
            ]);
            ",bus=ferrix.scratch.down"
        } else {
            ",bus=ferrix.nvme.port"
        }
    } else {
        ""
    };
    let _ = command.args([
        "-device",
        &format!(
            "nvme,drive=nvmescratch,serial={NVME_SCRATCH_SERIAL}{bus},\
             logical_block_size=4096,physical_block_size=4096"
        ),
    ]);
}

/// Attach `home`, a btrfs volume labelled `ferrix-home`, written through:
/// the kernel mounts it at `/home` by its label, wherever it is on the bus.
fn attach_home(command: &mut Command, arch: Arch, home: &Path, said: &str) {
    println!("  {arch}: btrfs home {}, {said}", display(home));
    let _ = command.args([
        "-drive",
        &format!(
            "file={},if=none,format=raw,id=btrfshome,cache=writeback",
            display(home)
        ),
    ]);
    let device = if arch == Arch::Armv7a {
        "virtio-blk-pci,drive=btrfshome,disable-legacy=on"
    } else {
        "virtio-blk-pci,drive=btrfshome,disable-legacy=on,iommu_platform=on"
    };
    let _ = command.args(["-device", device]);
}

/// Attach a fresh blank btrfs volume as a fourth virtio device, so it is
/// `vdc`: the disk stage 12's check writes on and host `btrfs check` reads
/// afterwards.
///
/// Writable, of course, and rewritten from the fixture for every boot, so no
/// run ever starts from what the last one left. `cache=unsafe`: the guest still
/// sees a device with a write cache, negotiates its flush and has it answered
/// in order, which is what the commit rests on and all a guest can observe. It
/// leaves out only the host's `fsync` behind each flush, which protects this
/// image from the host losing power, and nothing outlives this boot but the
/// `btrfs check` that reads the image back through the same page cache. Those
/// `fsync`s took stage 12's check from 0.7 s to 8.6 s on a host writing
/// elsewhere (`docs/TEST-TIME.md`, boot time).
fn attach_btrfs_write_disk(command: &mut Command, arch: Arch) -> Result<()> {
    let disk = btrfs_disk::ensure_blank(arch)?;
    println!(
        "  {arch}: writable btrfs disk {} as virtio-blk-pci: {}",
        display(&disk),
        btrfs_disk::describe_blank()
    );
    let _ = command.args([
        "-drive",
        &format!(
            "file={},if=none,format=raw,id=btrfswrite,cache=unsafe",
            display(&disk)
        ),
    ]);
    let device = if arch == Arch::Armv7a {
        "virtio-blk-pci,drive=btrfswrite,disable-legacy=on"
    } else {
        "virtio-blk-pci,drive=btrfswrite,disable-legacy=on,iommu_platform=on"
    };
    let _ = command.args(["-device", device]);
    Ok(())
}

/// The hardware accelerator this host's QEMU would use, if it has one.
///
/// Named per platform rather than probed, because the name is the only thing
/// that varies: each of these is the one interface its operating system
/// exposes for running guest instructions on the processor directly.
const fn host_accelerator() -> Option<&'static str> {
    if cfg!(target_os = "windows") {
        // The Windows Hypervisor Platform. Present on Windows 10 and 11, but
        // only once the optional feature is turned on, which is why `auto`
        // asks QEMU rather than assuming.
        Some("whpx")
    } else if cfg!(target_os = "linux") {
        Some("kvm")
    } else if cfg!(target_os = "macos") {
        Some("hvf")
    } else {
        None
    }
}

/// Decide which accelerator to boot under.
///
/// # Why this is a choice and not a default
///
/// `tcg` emulates the processor, including its `MMU`, and an emulated `MMU`
/// has no `TLB` to speak of: it resolves every access through the page tables
/// as it finds them. That makes it wonderfully reproducible and it makes it
/// blind to an entire class of bug, because a stale translation cannot be
/// stale in a cache that does not exist. A hardware accelerator runs on the
/// real `MMU`, with the real `TLB`, and sees them.
///
/// **This is not an abstract preference.** `arch::flush_tlb` on x86-64 spared
/// global entries — which is nearly every mapping the kernel makes — and every
/// boot test passed anyway for as long as every boot test ran under `tcg`. The
/// first run under `whpx` failed three different self-checks. So the default
/// stays `tcg`, because reproducibility is what a boot test is for and `CI`
/// has no hypervisor to offer; `auto` is for the machine in front of you,
/// which usually does.
///
/// # Except an x86-64 guest on an x86-64 Linux host
///
/// There, with nothing asked for, the default is KVM ([`default_accelerator`]):
/// the long guests -- the compositor's boots, a browser, a game's store --
/// spend most of their time emulated otherwise, and KVM sees the real `TLB`
/// that `tcg` cannot. `tcg` stays the default in CI, which keeps its emulated
/// boots, and for a coverage run, whose plugin sees only translated blocks
/// (`docs/TEST-TIME.md`, C3).
pub(crate) fn accelerator(arch: Arch, binary: &Path, requested: Option<&str>) -> Result<String> {
    let Some(requested) = requested else {
        return Ok(default_accelerator(arch, binary).to_owned());
    };
    if requested == "tcg" {
        return Ok("tcg".to_owned());
    }

    let available = available_accelerators(binary);
    let supported = |name: &str| available.iter().any(|found| found == name);

    if requested != "auto" {
        // Asked for by name: refuse rather than quietly emulating. Somebody
        // who typed `--accel kvm` wants to know it did not happen.
        if !supported(requested) {
            return Err(Error::new(format!(
                "this QEMU has no `{requested}` accelerator; it offers {}",
                available.join(", ")
            )));
        }
        return Ok(requested.to_owned());
    }

    // `auto`, which never fails: it falls back to emulation, since the whole
    // point is that it works on whatever machine it is run on. A guest of a
    // different architecture than the host has nothing to accelerate — there
    // are no Arm instructions for an x86 processor to run directly.
    if arch != Arch::host() {
        return Ok("tcg".to_owned());
    }
    match host_accelerator() {
        Some(name) if supported(name) && usable(arch, binary, name) => Ok(name.to_owned()),
        _ => Ok("tcg".to_owned()),
    }
}

/// What a boot runs under when `--accel` is not given: `kvm` for an x86-64
/// guest on an x86-64 Linux host whose QEMU has it and whose `/dev/kvm` this
/// user may open, outside CI (`$CI` set) and outside a coverage run
/// (`FERRIX_QEMU_PLUGIN` set); `tcg` everywhere else.
///
/// GitHub's Linux runners have a `/dev/kvm` these days, which is why CI is
/// asked about by name rather than left to the device: its boots stay
/// emulated, so a bug only `tcg` shows still has a gate. The device is opened
/// rather than probed with a halted QEMU, because that probe costs half a
/// second and this is asked once a boot.
fn default_accelerator(arch: Arch, binary: &Path) -> &'static str {
    let kvm = cfg!(all(target_os = "linux", target_arch = "x86_64"))
        && arch == Arch::X86_64
        && std::env::var_os("CI").is_none()
        && std::env::var_os("FERRIX_QEMU_PLUGIN").is_none()
        && std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/kvm")
            .is_ok()
        && available_accelerators(binary)
            .iter()
            .any(|name| name == "kvm");
    if kvm {
        println!(
            "  qemu: kvm, the default for an x86-64 guest on this host; --accel tcg emulates \
             (docs/TEST-TIME.md, C3)"
        );
        "kvm"
    } else {
        "tcg"
    }
}

/// How many processors to give the guest under `accelerator`.
///
/// # One under WHPX
///
/// QEMU 11.1's Windows Hypervisor Platform backend emulates a guest's
/// memory-mapped I/O with QEMU's own x86 emulator, which walks the guest's
/// page tables itself (`target/i386/emulate/x86_mmu.c`). With more than one
/// processor that walk intermittently answers "not mapped" for a mapping that
/// is there, and the fault it raises reaches the guest as error code 12 at
/// address 0: `/sbin/blk` dies reading its virtio registers, and stage 10's
/// driver check panics. Ferrix's own page tables and `CR3` were checked at the
/// fault and are right; `docs/BACKLOG.md` has the analysis.
///
/// A memory-access exit is only taken after the processor's own walk of the
/// same tables succeeded, so `tools/common/data/qemu/0005-*.patch` has the
/// emulator ask Hyper-V for the translation (`WHvTranslateGva`) instead, and
/// `tools/common/fetch/fetch-qemu-windows.sh` builds a QEMU with it that says
/// `whpx-gva` in its `--version`. That QEMU gets the processors any other
/// accelerator does. Any other gets one, where it has not happened; a count
/// given with `--smp` is kept, with a warning.
pub(crate) fn processors(accelerator: &str, binary: &Path, args: &Args) -> u32 {
    if accelerator != "whpx" || translates_with_hyper_v(binary) {
        return args.smp;
    }
    if !args.smp_given {
        println!(
            "  qemu: one processor under whpx: QEMU 11.1's WHPX MMIO emulation faults ring-3 \
             drivers with more than one (docs/BACKLOG.md); tools/common/fetch/fetch-qemu-windows.sh \
             builds one that does not, and --smp N overrides"
        );
        return 1;
    }
    if args.smp > 1 {
        println!(
            "  qemu: warning: --smp {} under whpx: QEMU 11.1's WHPX MMIO emulation faults ring-3 \
             drivers with more than one processor, and /sbin/blk may die (docs/BACKLOG.md)",
            args.smp
        );
    }
    args.smp
}

/// Whether `binary` is a QEMU whose WHPX emulator translates a guest's
/// addresses with Hyper-V's walk: `fetch-qemu-windows.sh`'s, which says so
/// in its `--version` (`QEMU emulator version 11.1.0 (ferrix: whpx-gva)`).
pub(crate) fn translates_with_hyper_v(binary: &Path) -> bool {
    Command::new(binary)
        .arg("--version")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .is_ok_and(|output| version_translates(&String::from_utf8_lossy(&output.stdout)))
}

/// [`translates_with_hyper_v`]'s reading of a `--version`'s first line.
fn version_translates(version: &str) -> bool {
    version
        .lines()
        .next()
        .and_then(|line| line.rsplit_once('('))
        .is_some_and(|(_, build)| {
            build
                .trim_end_matches(')')
                .split_whitespace()
                .any(|word| word == "whpx-gva")
        })
}

/// Whether this QEMU can actually *initialise* `name` on this machine.
///
/// Being built with an accelerator and being allowed to use it are different
/// questions, and only the first is answerable from a list. `/dev/kvm` is
/// `root:kvm` on most distributions, so a developer who has never been added
/// to that group has a QEMU that offers `kvm` and cannot open it; the
/// Windows Hypervisor Platform is an optional feature that may be off. In
/// both cases QEMU exits immediately with an error, which for `auto` — which
/// promises to work on whatever machine it is run on — must mean "fall back to
/// emulation", not "fail the boot test".
///
/// There is no way to ask the question without answering it: QEMU initialises
/// an accelerator only when it starts a machine. So this starts one with no
/// devices and its CPU halted, and watches. Failure is prompt and is an exit;
/// success is QEMU sitting there waiting, which is what the deadline is for.
/// The asymmetry is the signal.
///
/// The machine is the one a boot of `arch` uses, not `-M none`: the Windows
/// QEMU xtask boots with (`docs/GPU.md` §3.12) aborts under WHPX on a
/// machine that is not an x86 one -- "`X86_MACHINE`: Object ... is not an
/// instance of type `x86-machine`" -- well inside the deadline, and `auto` then
/// chose `tcg`: `run-compositor --everything` ran emulated on four processors
/// with the HPET for a clock, and Chrome took half a minute to answer a click.
fn usable(arch: Arch, binary: &Path, name: &str) -> bool {
    let machine = if arch == Arch::X86_64 { "q35" } else { "none" };
    let Ok(mut child) = Command::new(binary)
        .args(["-accel", name])
        .args([
            "-M",
            machine,
            "-display",
            "none",
            "-monitor",
            "none",
            "-serial",
            "none",
            "-nodefaults",
            "-no-user-config",
            // Halted, so a successful probe runs no guest instructions.
            "-S",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };

    let deadline = Instant::now() + Duration::from_millis(500);
    while Instant::now() < deadline {
        match child.try_wait() {
            // Exited on its own inside the window: the accelerator did not
            // come up. QEMU has no other reason to leave this quickly.
            Ok(Some(_)) => return false,
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => break,
        }
    }

    // Still running, so the accelerator initialised. Nothing to wait for.
    let _ = child.kill();
    let _ = child.wait();
    true
}

/// The accelerators this QEMU binary was built with.
///
/// Asked of the binary rather than assumed, because whether one is *usable* is
/// a property of the machine — Hyper-V switched on, `/dev/kvm` readable — and
/// a list QEMU itself prints is the closest thing to an answer that does not
/// involve starting a guest. An empty list on error, which sends `auto` to
/// `tcg` and gives a named request the error it deserves.
fn available_accelerators(binary: &Path) -> Vec<String> {
    let Ok(output) = Command::new(binary).args(["-accel", "help"]).output() else {
        return Vec::new();
    };
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        // The first line is a heading, and every other line is one name.
        .filter(|line| !line.is_empty() && !line.contains(' '))
        .map(str::to_owned)
        .collect()
}

/// A path as QEMU wants it: forward slashes, even on Windows, because a
/// backslash inside a `-drive` argument is taken as an escape.
fn display(path: &Path) -> String {
    path.display().to_string().replace('\\', "/")
}

/// Produce the writable UEFI variable store QEMU needs beside the firmware.
///
/// It has to be writable and it has to survive between runs, so it is copied
/// into `build/` rather than used from the read-only system location. On the
/// Arm `virt` machine both pflash images additionally have to be exactly the
/// same size, which is why this pads.
fn prepare_vars(arch: Arch, code: &Path, template: Option<&Path>) -> Result<PathBuf> {
    let directory = paths::build_dir(arch);
    std::fs::create_dir_all(&directory)?;
    let target = directory.join("uefi-vars.fd");

    // **Always rewritten, never reused.** UEFI variables persist across boots by
    // design -- that is what they are for -- and firmware records its boot
    // options in them. A store carried over from a previous run can therefore
    // hold entries describing an image that is no longer there, and the symptom
    // is firmware skipping our disk entirely and dropping to the EFI shell,
    // with nothing in the log to say why.
    //
    // That is not hypothetical: it happened here, after a run that deliberately
    // booted the wrong architecture's image to isolate a firmware message. A
    // boot test whose result depends on what the previous boot test left behind
    // is not a test, so this starts from a known state every time.

    let mut contents = match template {
        Some(source) => std::fs::read(source)
            .map_err(|error| Error::new(format!("reading {}: {error}", source.display())))?,
        // No template: an all-zero store is not a valid variable store, and
        // EDK2 responds by formatting one, which is what we want anyway.
        None => Vec::new(),
    };

    if arch != Arch::X86_64 {
        let code_size = std::fs::metadata(code)?.len() as usize;
        if contents.is_empty() && arch == Arch::AArch64 {
            contents = crate::uefi_vars::formatted(code_size);
        }
        contents.resize(code_size, 0);
    }
    // Without the boot menu's five seconds (`crate::uefi_vars`).
    if arch == Arch::AArch64 && !crate::uefi_vars::without_boot_menu_wait(&mut contents) {
        println!(
            "  {arch}: the UEFI variable store is not one xtask knows; firmware waits at its menu"
        );
    }

    std::fs::write(&target, contents)?;
    Ok(target)
}

/// QEMU's `-smp` value: `processors`, and with `threads` above one, as cores
/// of that many hardware threads each (`--smp-threads`, for `smt`'s checks).
///
/// # Errors
///
/// A thread count that does not divide the processors.
fn smp_topology(processors: u32, threads: u32) -> Result<String> {
    if threads <= 1 {
        return Ok(processors.to_string());
    }
    if !processors.is_multiple_of(threads) {
        return Err(Error::new(format!(
            "--smp-threads {threads} does not divide --smp {processors}"
        )));
    }
    Ok(format!(
        "{processors},cores={},threads={threads}",
        processors / threads
    ))
}

/// Boot an image with a program and a script built in, and require the
/// script's output, in order, and its exit status.
///
/// The lines are looked for *after* the boot marker, so a kernel that happened
/// to print one of them during its self-checks cannot satisfy the test.
/// The lift's milestone 2 (`docs/microkernel/M5-LIFT.md` §7): the kernel's
/// marker names `personality=user`, and after it the built-in program's line and
/// its exit, which only linuxd could have served.
/// Verifies: `L.object.320`
/// Verifies: `L.object.321`
/// Verifies: `L.object.334`
/// Verifies: `L.device.84`
/// Verifies: `L.device.85`
/// Verifies: `L.object.324`
/// Verifies: `H.DEV.12`
/// Verifies: `H.DEV.18`
pub(crate) fn test_first_processes(
    arch: Arch,
    image: &Path,
    kernel: &Path,
    args: &Args,
) -> Result<()> {
    let watched = watch(arch, image, kernel, args, "linuxd   ended")?;
    let log = watched.log.display();
    if matches!(watched.verdict, Verdict::Panicked) {
        return Err(panicked(arch, &watched.log));
    }
    let saw = |text: &str| watched.lines.iter().any(|line| line.contains(text));
    for want in [
        "partmgr  hello started, its image's digest checked",
        "partition-hello  up in a safety partition",
        "partmgr  ready: 1 partitions, 0 devices held",
        "partmgr  hello started again",
        "partmgr  hello stays down: no restart left",
        "devmgr   started",
        "linuxd   started",
    ] {
        if !saw(want) {
            return Err(Error::new(format!(
                "{arch}: `{want}` is missing.\n  Serial output is in {log}"
            )));
        }
    }
    println!("  {arch}: the manager started its partition, then devmgr and linuxd");
    Ok(())
}

/// An image with no description: the kernel says so to the manager, which has nothing to
/// start and says READY; `devmgr` and `linuxd`, its default, follow it, in that order.
/// Verifies: `L.object.320`
/// For the manager's `L.object.445` (docs/microkernel/BOOT-AUTHORITY.md section 7).
pub(crate) fn test_no_description(
    arch: Arch,
    image: &Path,
    kernel: &Path,
    args: &Args,
) -> Result<()> {
    let watched = watch(arch, image, kernel, args, "linuxd   started")?;
    let mut lines = watched.lines.iter();
    for want in [
        "partmgr  no description in the image: no safety partition",
        "partmgr  no description: no safety partition to start",
        "the drivers' manager: sbin/devmgr",
        "the machine's own partition, by default, no row names one: sbin/linuxd, frames 0",
        "devmgr   its image's digest is ",
        "devmgr   started",
        "linuxd   started",
    ] {
        if !lines.any(|line| line.contains(want)) {
            return Err(Error::new(format!(
                "{arch}: `{want}` is missing or out of its order in a boot with no description.\n  \
                 Serial output is in {}",
                watched.log.display()
            )));
        }
    }
    println!("  {arch}: with no description the manager starts first and starts nothing");
    Ok(())
}

/// A manager that asks for no `devmgr` the kernel can start: `line` is said, and the partition
/// it asked for runs all the same.
/// Verifies: `L.object.446`
pub(crate) fn test_goes_on_without_devmgr(
    arch: Arch,
    image: &Path,
    kernel: &Path,
    args: &Args,
    line: &str,
) -> Result<()> {
    let watched = watch(arch, image, kernel, args, "linuxd   ended")?;
    if matches!(watched.verdict, Verdict::Panicked) {
        return Err(panicked(arch, &watched.log));
    }
    let at = |text: &str| watched.lines.iter().position(|line| line.contains(text));
    let (said, started) = (at(line), at("linuxd   started at"));
    if said.is_none() || started.is_none() || at("devmgr   started").is_some() {
        return Err(Error::new(format!(
            "{arch}: `{line}` was not said with the partition going on: {said:?}, {started:?}.\n  Serial output is in {}",
            watched.log.display()
        )));
    }
    println!("  {arch}: `{line}`, and the partition asked for runs");
    Ok(())
}

/// A description whose row for the machine's own partition names another image and a figure:
/// the manager asks for both, that image runs, and no `linuxd` does.
/// For the manager's `L.object.445` (docs/microkernel/BOOT-AUTHORITY.md section 7).
pub(crate) fn test_machine_by_its_row(
    arch: Arch,
    image: &Path,
    kernel: &Path,
    args: &Args,
    (path, frames): (&str, u64),
) -> Result<()> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let ended = format!("  {name:<8} ended with");
    let watched = watch(arch, image, kernel, args, &ended)?;
    let log = watched.log.display();
    if matches!(watched.verdict, Verdict::Panicked) {
        return Err(panicked(arch, &watched.log));
    }
    let mut lines = watched.lines.iter();
    for want in [
        format!("the machine's own partition, by its row: {path}, frames {frames}"),
        format!("  {name:<8} started at"),
        ended,
    ] {
        if !lines.any(|line| line.contains(&want)) {
            return Err(Error::new(format!(
                "{arch}: `{want}` is missing or out of its order.\n  Serial output is in {log}"
            )));
        }
    }
    if watched
        .lines
        .iter()
        .any(|line| line.contains("  linuxd   started at"))
    {
        return Err(Error::new(format!(
            "{arch}: linuxd started, and the description names {path}.\n  Serial output is in {log}"
        )));
    }
    println!(
        "  {arch}: the machine's own partition was {path}, as its row says, {frames} frames asked for"
    );
    Ok(())
}

/// A description naming a device: the manager holds it, and `devmgr` is not given it.
/// Verifies: `L.object.322`
pub(crate) fn test_first_processes_held(
    arch: Arch,
    image: &Path,
    kernel: &Path,
    args: &Args,
) -> Result<()> {
    let watched = watch(arch, image, kernel, args, "linuxd   started")?;
    if !watched
        .lines
        .iter()
        .any(|line| line.contains("partmgr  ready: 1 partitions, 1 devices held"))
    {
        return Err(Error::new(format!(
            "{arch}: the manager does not hold its device.\n  Serial output is in {}",
            watched.log.display()
        )));
    }
    if !watched
        .lines
        .iter()
        .any(|line| line.contains("1 of a safety partition's kept back"))
    {
        return Err(Error::new(format!(
            "{arch}: devmgr was handed a safety partition's device.\n  Serial output is in {}",
            watched.log.display()
        )));
    }
    // Its device is the manager's and confined, so the partition runs: bound already, by the
    // boot's checks, is no refusal (ledger 12941, G1).
    if !watched
        .lines
        .iter()
        .any(|line| line.contains("partition-hello  up in a safety partition"))
    {
        return Err(Error::new(format!(
            "{arch}: a partition whose device is confined was not started.\n  Serial output is in {}",
            watched.log.display()
        )));
    }
    println!("  {arch}: a safety partition's device went to the manager, and not to devmgr");
    Ok(())
}

/// A description holding a device to K14's grant: the boot goes on with it flagged.
/// Verifies: `L.device.79`
pub(crate) fn test_first_processes_needs(
    arch: Arch,
    image: &Path,
    kernel: &Path,
    args: &Args,
) -> Result<()> {
    let watched = watch(arch, image, kernel, args, "linuxd   started")?;
    if !watched
        .lines
        .iter()
        .any(|line| line.contains("a description holds a device to K14's grant"))
    {
        return Err(Error::new(format!(
            "{arch}: a description's flag did not hold its device to the grant.\n  Serial output is in {}",
            watched.log.display()
        )));
    }
    println!("  {arch}: a description held its device to K14's grant");
    Ok(())
}

/// Boot an image with a program and a script built in, and require the
/// script's output, in order, and its exit status.
///
/// The lines are looked for *after* the boot marker, so a kernel that happened
/// to print one of them during its self-checks cannot satisfy the test.
pub(crate) fn test_netd_restart(
    arch: Arch,
    image: &Path,
    kernel: &Path,
    args: &Args,
) -> Result<()> {
    let watched = watch(arch, image, kernel, args, "netd-row: ping after status")?;
    let log = watched.log.display();
    if !matches!(watched.verdict, Verdict::Reached) {
        return Err(Error::new(format!(
            "{arch}: the row did not end.\n  Serial output is in {log}"
        )));
    }
    let saw = |text: &str| watched.lines.iter().any(|line| line.contains(text));
    for want in [
        "netd     up",
        "netd-row: ping before status 0",
        "devmgr   netd ended: started again",
        "netd-row: ping after status 0",
    ] {
        if !saw(want) {
            return Err(Error::new(format!(
                "{arch}: `{want}` is missing.\n  Serial output is in {log}"
            )));
        }
    }
    println!("  {arch}: netd died and was started again, and pings came back");
    Ok(())
}

pub(crate) fn net_round_trip(
    arch: Arch,
    image: &Path,
    kernel: &Path,
    args: &Args,
) -> Result<String> {
    let watched = watch(arch, image, kernel, args, "netd-row: rtt done")?;
    let log = watched.log.display();
    watched
        .lines
        .iter()
        .find_map(|line| {
            line.split_once("round-trip min/avg/max = ")
                .map(|(_, tail)| tail.trim().to_owned())
        })
        .ok_or_else(|| {
            Error::new(format!(
                "{arch}: no ping summary.\n  Serial output is in {log}"
            ))
        })
}

pub(crate) fn test_netd_two(arch: Arch, image: &Path, kernel: &Path, args: &Args) -> Result<()> {
    let watched = watch(arch, image, kernel, args, "netd-row: the first still runs")?;
    let log = watched.log.display();
    if !matches!(watched.verdict, Verdict::Reached) {
        return Err(Error::new(format!(
            "{arch}: the row did not end.\n  Serial output is in {log}"
        )));
    }
    if !watched
        .lines
        .iter()
        .any(|line| line.contains("netd-row: the second reached the first, status 0"))
    {
        return Err(Error::new(format!(
            "{arch}: the second partition did not reach the first through the switch.\n  Serial output is in {log}"
        )));
    }
    // One machine to the outside (customer, 2026-11-04): a further partition's address is
    // internal, so neither a ping nor a DHCP client of its gets an answer from out there.
    let refused = |text: &str| {
        watched
            .lines
            .iter()
            .any(|line| line.contains(text) && !line.trim_end().ends_with("status 0"))
    };
    if !refused("the second has an interface to the outside, status") {
        return Err(Error::new(format!(
            "{arch}: a further partition has eth0.\n  Serial output is in {log}"
        )));
    }
    if !refused("the second reached the outside, status") {
        return Err(Error::new(format!(
            "{arch}: a further partition reached the outside: the outside sees more than one machine.\n  Serial output is in {log}"
        )));
    }
    if !refused("the second's DHCP client, status") {
        return Err(Error::new(format!(
            "{arch}: a further partition got an address from outside: there is more than one DHCP client.\n  Serial output is in {log}"
        )));
    }
    let others = crate::gateway::frames_from_a_second_machine();
    if others != 0 {
        return Err(Error::new(format!(
            "{arch}: a further partition reached the outside: the gateway saw {others} frames from a second machine.\n  Serial output is in {log}"
        )));
    }
    let at = |text: &str| watched.lines.iter().position(|line| line.contains(text));
    match (
        at("netd ended: started again"),
        at("the second came back after netd's deaths, status 0"),
    ) {
        (Some(died), Some(back)) if died < back => {}
        (died, back) => {
            return Err(Error::new(format!(
                "{arch}: a further partition did not come back after netd's restart: netd's death {died:?}, the ping {back:?}.\n  Serial output is in {log}"
            )));
        }
    }
    println!(
        "  {arch}: two partitions reached each other through netd and again after it died; partial, as test-partitions"
    );
    Ok(())
}

/// Verifies: `L.object.443`
pub(crate) fn test_first_partition_dies(
    arch: Arch,
    image: &Path,
    kernel: &Path,
    args: &Args,
) -> Result<()> {
    let watched = watch(arch, image, kernel, args, "linuxd   its job killed")?;
    let log = watched.log.display();
    let reached = matches!(watched.verdict, Verdict::Reached);
    if !reached
        || !watched
            .lines
            .iter()
            .any(|line| line.contains("second 1 started"))
    {
        return Err(Error::new(format!(
            "{arch}: the first partition's end was not seen with a second running.\n  Serial output is in {log}"
        )));
    }
    println!(
        "  {arch}: the first partition's end ends the machine, the second with it: it holds the cores (§3)"
    );
    Ok(())
}

/// A further partition that asks for more than the machine has is said and left out, and the
/// machine's own starts all the same.
/// Verifies: `L.object.440`
pub(crate) fn test_partition_too_large(
    arch: Arch,
    image: &Path,
    kernel: &Path,
    args: &Args,
) -> Result<()> {
    let watched = watch(arch, image, kernel, args, "linuxd   booted")?;
    let at = |text: &str| watched.lines.iter().position(|line| line.contains(text));
    let left_out = at("linuxd 1 did not start: the machine has no room for it");
    let started = at("linuxd   started at");
    if !matches!(watched.verdict, Verdict::Reached) || left_out.is_none() || left_out > started {
        return Err(Error::new(format!(
            "{arch}: a partition larger than the machine was not left out with the first going on: left out {left_out:?}, the first {started:?}.\n  Serial output is in {}",
            watched.log.display()
        )));
    }
    println!(
        "  {arch}: a second partition larger than the machine was left out, and the first runs"
    );
    Ok(())
}

/// The machine's own partition with a figure of frames where memory is promised: the promise is
/// that, its arena seven eighths of it, and one that would not hold its root stops the boot.
/// Verifies: `L.object.345`
pub(crate) fn test_machines_figure(
    arch: Arch,
    image: &Path,
    kernel: &Path,
    args: &Args,
    (figure, holds): (u64, bool),
) -> Result<()> {
    let arena = figure - figure / 8;
    if !holds {
        let why = format!("an arena of {arena} frames is under the");
        return test_description_stops(arch, image, kernel, args, &why);
    }
    let watched = watch(
        arch,
        image,
        kernel,
        args,
        "partition-row: the first still runs",
    )?;
    let promised = format!("linuxd   promised {figure} frames, its arena {arena}");
    if !matches!(watched.verdict, Verdict::Reached)
        || !watched.lines.iter().any(|line| line.contains(&promised))
    {
        return Err(Error::new(format!(
            "{arch}: the machine's own partition did not run with `{promised}`.\n  Serial output is in {}",
            watched.log.display()
        )));
    }
    println!("  {arch}: the machine's own partition ran in its row's {figure} frames");
    Ok(())
}

/// Verifies: `L.object.440`, `L.object.442`
/// For the manager's `L.object.445` (docs/microkernel/BOOT-AUTHORITY.md section 7).
pub(crate) fn test_partitions(
    arch: Arch,
    image: &Path,
    kernel: &Path,
    args: &Args,
    second_dies: bool,
) -> Result<()> {
    let watched = watch(
        arch,
        image,
        kernel,
        args,
        "partition-row: the first still runs",
    )?;
    let log = watched.log.display();
    if matches!(watched.verdict, Verdict::Panicked) {
        return Err(panicked(arch, &watched.log));
    }
    // The kernel calls a partition by its image's name.
    let second = if second_dies { "dies 1" } else { "linuxd 1" };
    let at = |text: &str| watched.lines.iter().position(|line| line.contains(text));
    if at("the machine's own partition, by its row: sbin/linuxd, frames 0").is_none() {
        return Err(Error::new(format!(
            "{arch}: the manager did not ask for the machine's own partition by its row.\n  Serial output is in {log}"
        )));
    }
    // Each partition its own speculation domain, so that a switch between them is a
    // barrier (ledger 6226 N.10): read from the kernel's record, by its numbers.
    let domain = |text: &str| -> Option<u64> {
        watched.lines.iter().find_map(|line| {
            let (_, tail) = line.split_once(text)?;
            tail.trim().parse().ok()
        })
    };
    match (
        domain("linuxd   speculation domain: "),
        domain(&format!("{second} speculation domain: ")),
    ) {
        (Some(first), Some(second)) if first != 0 && second != 0 && first != second => {}
        (first, second) => {
            return Err(Error::new(format!(
                "{arch}: two partitions are not two speculation domains: {first:?} and {second:?}.\n  Serial output is in {log}"
            )));
        }
    }
    // Nothing asked for runs before the seal, where the kernel has one.
    let (sealed, devmgr, first, further) = (
        at("retyped  sealed"),
        at("devmgr   started: "),
        at("linuxd   started at"),
        at(&format!("{second} started at")),
    );
    if sealed.is_some_and(|sealed| [devmgr, first, further].iter().any(|at| *at < Some(sealed))) {
        return Err(Error::new(format!(
            "{arch}: a partition started before the seal: sealed {sealed:?}, devmgr started {devmgr:?}, they {first:?} and {further:?}.\n  Serial output is in {log}"
        )));
    }
    let ended = at("partition 1 ended with");
    let still = at("partition-row: the first still runs: forked");
    let (Some(ended), Some(still)) = (ended, still) else {
        return Err(Error::new(format!(
            "{arch}: no second partition ended, or the first did not outlive it.\n  Serial output is in {log}"
        )));
    };
    if ended > still {
        return Err(Error::new(format!(
            "{arch}: the second partition outlived the row: it did not show the first going on.\n  Serial output is in {log}"
        )));
    }
    if !second_dies && at("partition-row: the second runs programs: forked").is_none() {
        return Err(Error::new(format!(
            "{arch}: the second partition ran no program.\n  Serial output is in {log}"
        )));
    }
    // Each driver has who serves its device, beside two partitions too.
    let started = |line: &&String| line.contains("devmgr ") && line.ends_with(" started, 0 failed");
    if !watched.lines.iter().any(|line| started(&line)) {
        return Err(Error::new(format!(
            "{arch}: a driver did not start beside two partitions, or none was said.\n  Serial output is in {log}"
        )));
    }
    println!(
        "  {arch}: {} partial: no device, no disk, no memory isolation shown",
        if second_dies {
            "a second partition's linuxd died at once, and the first went on;"
        } else {
            "a second partition ran programs and ended, and the first went on;"
        }
    );
    Ok(())
}

/// A description the boot must not go on with, a manager that is not there or says
/// nothing, or a damaged archive.
/// Verifies: `L.object.323`, `L.object.320`
/// Verifies: `L.object.437`, `L.object.439`
pub(crate) fn test_description_stops(
    arch: Arch,
    image: &Path,
    kernel: &Path,
    args: &Args,
    why: &str,
) -> Result<()> {
    let watched = watch(arch, image, kernel, args, "linuxd   started")?;
    if !matches!(watched.verdict, Verdict::Panicked)
        || !watched.lines.iter().any(|line| line.contains(why))
    {
        return Err(Error::new(format!(
            "{arch}: a description that says `{why}` did not stop the boot.\n  Serial output is in {}",
            watched.log.display()
        )));
    }
    println!("  {arch}: the boot stopped: {why}");
    Ok(())
}

/// A first process that dies at its start: the manager's death is the machine's safe
/// state, and devmgr's a line and its devices quiesced.
/// Verifies: `L.object.326`, `L.object.328`
/// Verifies: `H.DEV.13`
pub(crate) fn test_first_process_dies(
    arch: Arch,
    image: &Path,
    kernel: &Path,
    args: &Args,
    victim: &str,
) -> Result<()> {
    if victim == "partmgr" {
        let watched = watch(arch, image, kernel, args, "linuxd   ended")?;
        if !matches!(watched.verdict, Verdict::Panicked) {
            return Err(Error::new(format!(
                "{arch}: the manager died and the machine ran on.\n  Serial output is in {}",
                watched.log.display()
            )));
        }
        let saw = watched
            .lines
            .iter()
            .any(|line| line.contains("the partition manager ended"));
        if !saw {
            return Err(Error::new(format!(
                "{arch}: a panic, but not FX-0954's.\n  Serial output is in {}",
                watched.log.display()
            )));
        }
        println!("  {arch}: the manager's death stopped the machine (FX-0954)");
        return Ok(());
    }
    let watched = watch(arch, image, kernel, args, "its drivers' job killed")?;
    if !matches!(watched.verdict, Verdict::Reached) {
        return Err(Error::new(format!(
            "{arch}: devmgr died and nothing quiesced its devices.\n  Serial output is in {}",
            watched.log.display()
        )));
    }
    println!("  {arch}: devmgr's death killed its drivers' job and quiesced its devices");
    Ok(())
}

#[cfg(test)]
mod tests {
    /// Ledger 10878 J4: a KVM boot printing either of the windows check's NOT JUDGED lines (the
    /// main case's stall, WN.4's missed aim) is no passed row; a TCG boot is; a boot without the
    /// line is; and the kernel prints the very sentence xtask looks for.
    #[test]
    fn a_kvm_boot_whose_windows_check_did_not_judge_time_is_no_passed_row() {
        use super::{TIME_NOT_JUDGED, unjudged_time};
        let stall = [
            "    3.42 |   windows  time NOT JUDGED in this boot: 2 of 158 picks more than 2000000 ns after the deadline asked (worst 3135376 ns), 0 first stamps more than 2000000 ns after their pick (worst 272096 ns); the class's decisions judged".to_owned(),
        ];
        let wn4 = [
            "    3.99 |   windows  time NOT JUDGED in this boot: WN.4 made no wake that counted in 50 frames: 50 looks past 0 ns into the frame (worst 110 ns after the aim), 0 wakes stamped outside partition 0's window or with no time to look, 0 on the held processor".to_owned(),
        ];
        let clean = [
            "    2.68 |   windows  two partitions' windows of 2 and 3 ms on processor 1: ... time judged by the stamps (no pick more than 2 ms late) ...".to_owned(),
        ];
        assert!(unjudged_time(true, &stall).is_some());
        assert!(unjudged_time(true, &wn4).is_some());
        assert!(unjudged_time(false, &stall).is_none());
        assert!(unjudged_time(false, &wn4).is_none());
        assert!(unjudged_time(true, &clean).is_none());
        assert!(unjudged_time(true, &[]).is_none());
        let kernel = include_str!("../../../../src/kernel/core/sched/windows_check.rs");
        assert!(
            kernel.contains(&format!(
                "const TIME_NOT_JUDGED: &str = \"{TIME_NOT_JUDGED}\";"
            )),
            "the kernel's TIME_NOT_JUDGED is not xtask's"
        );
        assert!(kernel.contains("\"  {TIME_NOT_JUDGED} in this boot: {} of {} picks"));
        assert!(kernel.contains("\"  {TIME_NOT_JUDGED} in this boot: WN.4 made no wake"));
    }

    #[test]
    fn a_boot_past_its_ratchet_is_judged_only_on_a_quiet_host_and_the_limit_never_scaled() {
        use super::{BootTime, boot_time};
        assert_eq!(boot_time(9.9, 28.0, 100.0), BootTime::Limit);
        assert_eq!(boot_time(10.1, 28.0, 100.0), BootTime::LimitNotMet);
        assert_eq!(boot_time(28.1, 28.0, 8.0), BootTime::PastRatchet);
        assert_eq!(boot_time(28.1, 28.0, 8.1), BootTime::NotJudged);
        assert_eq!(boot_time(500.0, 28.0, 0.0), BootTime::PastRatchet);
    }

    #[test]
    fn a_quota_too_small_to_boot_is_refused() {
        use super::quota_refusal;
        assert_eq!(quota_refusal(None, Some("23"), 4), None);
        assert!(quota_refusal(Some(25), Some("22,23"), 2).is_some());
        assert!(quota_refusal(Some(40), Some("23"), 4).is_some());
        assert_eq!(quota_refusal(Some(40), Some("22,23"), 2), None);
        assert_eq!(quota_refusal(Some(40), Some("20-23"), 4), None);
        assert_eq!(quota_refusal(Some(40), Some("23"), 1), None);
        assert_eq!(quota_refusal(Some(50), None, 4), None);
    }

    use super::{
        AMDVI_LINES, Arch, POWER_OFF_FAILED, POWER_OFF_MARKER, R8_LINE, REMAP_LINES,
        SUCCESS_MARKER, UNCHECKED_MARKER, X2APIC_ALL, amdvi_problem, blocks_compatibility_format,
        cleaning_problem, config_problem, devmgr_problem, entropy_problem, fallback_problem,
        fault_problem, held_off_problem, iommu_problem, msi_problem, namespace_problem,
        parse_qemu_version, power_off_problem, queue_problem, remap_problem, riscv_window_problem,
        runs_problem, send_lines, unisolated_problem, user_gate, version_translates, walk_problem,
        xstate_problem,
    };

    /// A reference boot that fell back to polling its console, or took one
    /// of the x86-64 clock's fallbacks, fails; TCG's HPET line does not.
    #[test]
    fn fallbacks_fail_a_reference_boot() {
        let line = |text: &str| format!("    3.20 | {text}");
        let tcg = line(
            "  clock    WARNING: the HPET is the clock, normally two device reads a reading, and no \
             clock in the vDSO (every clock_gettime is a system call): CPUID reports no \
             invariant TSC",
        );
        let polled = line(
            "  output   WARNING: the transmit ring still held a task's write two seconds later; \
             the port is polled from now on, as before its interrupt was installed",
        );
        let silent = line(
            "  output   WARNING: the transmit interrupt sent nothing for 50 ms while a task's \
             write waited in the ring (given up after 50.312 ms); the port is polled from now \
             on, as before its interrupt was installed",
        );
        let hpet = line(
            "  clock    WARNING: the HPET's counter did not move; going on as if there were no HPET",
        );
        let pit = line(
            "  clock    WARNING: PIT channel 2 did not count (gated 8254?); asking \
             CPUID leaf 0x15/0x16 for the TSC's rate",
        );
        assert_eq!(
            fallback_problem(&[tcg.clone(), line("  output   a task's line")]),
            None
        );
        for fallback in [polled, silent, hpet, pit] {
            let problem = fallback_problem(&[tcg.clone(), fallback]);
            assert!(problem.is_some_and(|problem| problem.contains("fallback")));
        }
    }

    /// A byte that is not UTF-8 is shown, not the end of the guest's
    /// output: the lines after it still arrive (`batch-20261005T114127Z-b0-3`).
    #[test]
    fn a_line_that_is_not_utf8_does_not_end_the_watch() {
        let (sender, receiver) = std::sync::mpsc::channel();
        let unfinished = std::sync::Mutex::default();
        send_lines(
            &b"before\r\nbad \xff\xfe here\nafter\nlast, no newline"[..],
            &sender,
            &unfinished,
        );
        drop(sender);
        let lines: Vec<String> = receiver.iter().collect();
        assert_eq!(
            lines,
            [
                "before",
                "bad \u{fffd}\u{fffd} here",
                "after",
                "last, no newline"
            ]
        );
    }

    /// Bytes the guest's serial port gives as they come, one write at a time.
    struct Arriving(std::sync::mpsc::Receiver<Vec<u8>>);

    impl std::io::Read for Arriving {
        fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
            let Ok(bytes) = self.0.recv() else {
                return Ok(0);
            };
            into[..bytes.len()].copy_from_slice(&bytes);
            Ok(bytes.len())
        }
    }

    /// A prompt ends no line, yet is seen while it waits: the unfinished
    /// line holds what has come since the last newline, grows as more comes,
    /// and is empty once its line has ended and been sent, never in both
    /// places at once. `test-init` answers a password prompt only once it is
    /// seen here (`init::answer_prompt`).
    #[test]
    fn a_prompt_with_no_newline_is_the_unfinished_line() {
        let (guest, arriving) = std::sync::mpsc::channel::<Vec<u8>>();
        let (sender, receiver) = std::sync::mpsc::channel();
        let unfinished = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let kept = std::sync::Arc::clone(&unfinished);
        let reader = std::thread::spawn(move || {
            send_lines(std::io::BufReader::new(Arriving(arriving)), &sender, &kept);
        });
        let now = || String::from_utf8_lossy(&unfinished.lock().unwrap()).into_owned();
        let settle = |wanted: &str| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while now() != wanted && std::time::Instant::now() < deadline {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            now()
        };
        let wait = std::time::Duration::from_secs(10);
        guest.send(b"su-starts\r\nPass".to_vec()).unwrap();
        assert_eq!(receiver.recv_timeout(wait).unwrap(), "su-starts");
        assert_eq!(settle("Pass"), "Pass");
        guest.send(b"word: ".to_vec()).unwrap();
        assert_eq!(settle("Password: "), "Password: ");
        guest.send(b"\r\nsu-root\r\n".to_vec()).unwrap();
        assert_eq!(receiver.recv_timeout(wait).unwrap(), "Password: ");
        assert_eq!(now(), "", "a sent line is no longer unfinished");
        assert_eq!(receiver.recv_timeout(wait).unwrap(), "su-root");
        drop(guest);
        reader.join().unwrap();
        assert!(receiver.recv().is_err(), "nothing more");
    }

    /// Only the build `fetch-qemu-linux.sh` makes is taken for x86-64.
    #[test]
    fn only_the_patched_qemu_blocks_compatibility_format() {
        assert!(blocks_compatibility_format(
            "QEMU emulator version 10.2.1 (ferrix-cfi)\nCopyright (c) 2003-2025\n"
        ));
        assert!(!blocks_compatibility_format(
            "QEMU emulator version 10.2.1 (Debian 1:10.2.1+ds-1ubuntu3.2)\n"
        ));
        assert!(!blocks_compatibility_format(
            "QEMU emulator version 9.2.4 (v9.2.4-dirty)\n"
        ));
        assert!(!blocks_compatibility_format(""));
    }

    /// A secret goes in any case and every time, and nothing else does.
    #[test]
    fn a_redacted_line_shows_no_secret() {
        let secrets = vec!["Tester".to_owned(), "p4ss!".to_owned(), String::new()];
        assert_eq!(
            super::redacted("logged in as tester (TESTER), pw p4ss!", &secrets),
            "logged in as <redacted> (<redacted>), pw <redacted>"
        );
        assert_eq!(super::redacted("nothing here", &secrets), "nothing here");
        assert_eq!(super::redacted("", &secrets), "");
    }

    /// What QEMU prints, from the two versions CI and this host have.
    #[test]
    fn the_qemu_version_is_read_from_its_banner() {
        assert_eq!(
            parse_qemu_version("QEMU emulator version 8.2.2 (Debian 1:8.2.2+ds-0ubuntu1.18)\n"),
            Some((8, 2))
        );
        assert_eq!(
            parse_qemu_version("QEMU emulator version 10.2.1 (Debian 1:10.2.1+ds-1ubuntu3.2)\n"),
            Some((10, 2))
        );
        assert!(parse_qemu_version("QEMU emulator version 8.2.2").is_some_and(|v| v < (9, 1)));
        assert_eq!(parse_qemu_version("not qemu"), None);
    }

    fn lines(text: &[&str]) -> Vec<String> {
        text.iter().map(|line| (*line).to_owned()).collect()
    }

    /// F-46: only the kernel's own power-off, with the architecture's status,
    /// passes; a fault or a reset after the marker that ends QEMU by itself
    /// does not, and neither does a power-off write that returned.
    #[test]
    fn only_the_kernels_power_off_is_a_power_off() {
        let off = lines(&[
            "boot",
            SUCCESS_MARKER,
            "reboot: Power down",
            POWER_OFF_MARKER,
        ]);
        let problem = |arch, lines: &[String], by_itself, code| {
            power_off_problem(
                arch,
                lines,
                SUCCESS_MARKER,
                by_itself,
                code,
                super::power_off_status(arch),
            )
        };
        assert_eq!(
            problem(Arch::X86_64, &off, true, Some(33)),
            None,
            "x86-64's debug exit"
        );
        assert_eq!(
            problem(Arch::AArch64, &off, true, Some(0)),
            None,
            "PSCI SYSTEM_OFF"
        );
        assert_eq!(
            problem(Arch::Armv7a, &off, true, Some(0)),
            None,
            "PSCI SYSTEM_OFF"
        );
        let crlf = lines(&[SUCCESS_MARKER, "FERRIX-POWER-OFF\r"]);
        assert_eq!(
            problem(Arch::Armv7a, &crlf, true, Some(0)),
            None,
            "a carriage return"
        );

        let faulted = lines(&["boot", SUCCESS_MARKER, "reboot: Power down"]);
        let why = problem(Arch::X86_64, &faulted, true, Some(0)).unwrap_or_default();
        assert!(
            why.contains("never printed FERRIX-POWER-OFF"),
            "a triple fault: {why}"
        );
        let why = problem(Arch::AArch64, &faulted, true, Some(0)).unwrap_or_default();
        assert!(
            why.contains("never printed FERRIX-POWER-OFF"),
            "a PSCI reset: {why}"
        );
        let before = lines(&[POWER_OFF_MARKER, SUCCESS_MARKER]);
        assert!(
            problem(Arch::Armv7a, &before, true, Some(0)).is_some(),
            "only after the marker"
        );
        let quoted = lines(&[SUCCESS_MARKER, "echo FERRIX-POWER-OFF"]);
        assert!(
            problem(Arch::Armv7a, &quoted, true, Some(0)).is_some(),
            "a whole line only"
        );

        let why = problem(Arch::X86_64, &off, true, Some(0)).unwrap_or_default();
        assert!(
            why.contains("not the 33"),
            "x86-64 exiting 0 after its line: {why}"
        );
        assert!(
            problem(Arch::AArch64, &off, true, Some(33)).is_some(),
            "Arm exiting 33"
        );
        let why = problem(Arch::X86_64, &off, false, Some(0)).unwrap_or_default();
        assert!(
            why.contains("had to be stopped"),
            "a QEMU asked to stop: {why}"
        );

        let returned = lines(&[SUCCESS_MARKER, POWER_OFF_MARKER, POWER_OFF_FAILED]);
        let why = problem(Arch::AArch64, &returned, true, Some(0)).unwrap_or_default();
        assert!(
            why.contains(POWER_OFF_FAILED),
            "a power-off that returned: {why}"
        );
        let why = problem(Arch::X86_64, &returned, false, None).unwrap_or_default();
        assert!(why.contains(POWER_OFF_FAILED), "and was halted: {why}");
    }

    #[test]
    fn a_devmgr_line_must_say_one_started_and_none_failed() {
        let good = lines(&["  devmgr   8 devices, 1 drivers, 2 started, 0 failed"]);
        assert_eq!(devmgr_problem(&good), None, "two started");
        let none = lines(&["  devmgr   8 devices, 1 drivers, 0 started, 0 failed"]);
        assert!(devmgr_problem(&none).is_some(), "nothing started");
        let failed = lines(&["  devmgr   8 devices, 1 drivers, 1 started, 1 failed"]);
        assert!(devmgr_problem(&failed).is_some(), "one failed");
        let absent = lines(&["  devmgr   not started: the image carries no /sbin/devmgr"]);
        assert_eq!(devmgr_problem(&absent), None, "an image without devmgr");
        let starters = lines(&[
            "  1.00 |   devmgr   missing and wrong-type starters refused\r",
            "  1.10 |   devmgr   3 started, 0 failed\r",
        ]);
        assert_eq!(devmgr_problem(&starters), None, "a serial line's own end");
        let silent = lines(&["FERRIX-BOOT-OK stages 1-12"]);
        assert!(devmgr_problem(&silent).is_some(), "no line at all");
    }

    #[test]
    fn an_x86_64_boot_on_the_own_model_must_show_the_xsave_header_survive() {
        let survived = "  xstate   a signal frame's XSAVE header, every bit set, came back through \
                        rt_sigreturn masked to XCR0, without a fault";
        let quiet = "  xstate   no XSAVE area in signal frames on this processor: FXSAVE alone";
        let x86 = Arch::X86_64;
        assert_eq!(xstate_problem(x86, true, &lines(&[survived])), None);
        assert!(
            xstate_problem(x86, true, &lines(&[quiet])).is_some(),
            "the quiet variant"
        );
        assert!(
            xstate_problem(x86, true, &lines(&["FERRIX-BOOT-OK stages 1-12"])).is_some(),
            "no line at all"
        );
        assert_eq!(
            xstate_problem(x86, false, &lines(&[quiet])),
            None,
            "a model FERRIX_X86_CPU named"
        );
        assert_eq!(
            xstate_problem(Arch::AArch64, true, &lines(&["FERRIX-BOOT-OK"])),
            None,
            "another architecture"
        );
    }

    #[test]
    fn a_boot_that_wrote_the_stage_12_disk_must_show_the_detach_reach_it() {
        let wrote = "  btrfs-rw vdc written and remounted: 8 files";
        let seen = "  mntns    55 calls ...; a btrfs write inside a detached subtree on the disk \
                    after the detach";
        let unseen = "  mntns    55 calls ...; no stage 12 disk for the detach's write-out";
        assert_eq!(namespace_problem(&lines(&[wrote, seen])), None);
        assert!(
            namespace_problem(&lines(&[wrote, unseen])).is_some(),
            "the quiet variant"
        );
        assert!(
            namespace_problem(&lines(&[wrote])).is_some(),
            "no line at all"
        );
        let no_disk = "  btrfs-rw not checked: no third disk is served";
        assert_eq!(
            namespace_problem(&lines(&[no_disk, unseen])),
            None,
            "no third disk"
        );
    }

    #[test]
    fn a_boot_that_read_entropy_passes_however_little_it_read() {
        for count in ["64", "1"] {
            let boot = lines(&[
                &format!(
                    "  pci      2 functions, 1 virtio transports, {count} entropy bytes read by DMA, 1 completions by MSI-X"
                ),
                "FERRIX-BOOT-OK stages 1-12",
            ]);
            assert_eq!(entropy_problem(&boot, true, false), None, "{count} bytes");
        }
    }

    /// Every Rust file under `directory`.
    fn sources(directory: &std::path::Path, out: &mut String) {
        let Ok(entries) = std::fs::read_dir(directory) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                sources(&path, out);
            } else if path.extension().is_some_and(|extension| extension == "rs")
                && let Ok(text) = std::fs::read_to_string(&path)
            {
                out.push_str(&text);
            }
        }
    }

    /// Ledger 7184 Q.1: a line reworded in the source leaves a table's literal stale, and a
    /// built check would then read NOT RUN. Each literal is found in a program's source, its
    /// continuations joined; one that is not fails here, named.
    #[test]
    fn a_held_boot_must_say_its_refused_attachment_gave_no_domain() {
        let said = |text: &str| vec![format!("   4.98 |   iommu    K14 at no memory: {text}")];
        let none = said("pci 0000:00:00.0's refused attachment gave no domain and left nothing");
        let open = said("pci 0000:00:00.0's refused attachment gave an untranslated domain");
        let nothing = said("no function a unit would translate, nothing refused");
        assert_eq!(super::k14_problem(&none, true), None);
        assert!(super::k14_problem(&open, true).is_some());
        assert!(super::k14_problem(&nothing, true).is_some());
        assert!(super::k14_problem(&[], true).is_some());
        assert_eq!(super::k14_problem(&[], false), None);
    }

    #[test]
    fn every_literal_of_the_user_tables_is_in_the_source_that_prints_it() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../src");
        let mut text = String::new();
        for under in ["kernel/core", "user/system/native", "lib"] {
            sources(&root.join(under), &mut text);
        }
        // A string's line continuation: `\`, its newline and the next line's indent.
        let mut joined = String::with_capacity(text.len());
        for line in text.lines() {
            match line.strip_suffix('\\') {
                Some(head) => joined.push_str(head),
                None => {
                    joined.push_str(line);
                    joined.push('\n');
                }
            }
        }
        let joined: String = joined
            .split("  ")
            .filter(|piece| !piece.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        for (name, _, literal, _) in super::USER_NOT_BUILT {
            assert!(
                joined.contains(literal.trim()),
                "{name}: `{literal}` is stale"
            );
        }
        for (_, literal) in super::USER_BOOT_LINES {
            // A count in a line is the format's: each piece around it is in the source.
            for piece in literal.split(|c: char| c.is_ascii_digit()) {
                let piece = piece.trim().split("  ").last().unwrap_or(piece);
                assert!(joined.contains(piece), "`{literal}` is stale at `{piece}`");
            }
        }
    }

    #[test]
    fn the_regions_line_is_held_to_nothing_it_has_not_said() {
        let said = |barriers: u32, exits: u32, value: &str| {
            lines(&[&format!(
                "  regions  restricted-check held every case: 1 sweep; {barriers} barriers on {exits} exits under `{value}` (none at an exit, by `partition`); x"
            )])
        };
        let judge = |lines: &[String], value: &str| super::regions_problem(lines, Some(value));
        assert_eq!(judge(&said(200, 200, "exit"), "exit"), None);
        assert!(judge(&said(0, 200, "exit"), "exit").is_some());
        assert!(judge(&said(0, 0, "exit"), "exit").is_some());
        assert_eq!(judge(&said(0, 200, "partition"), "partition"), None);
        assert!(judge(&said(200, 200, "partition"), "partition").is_some());
        assert!(judge(&said(0, 0, "partition"), "partition").is_some());
        assert!(judge(&said(0, 200, "exit"), "partition").is_some());
        assert_eq!(super::regions_problem(&lines(&[]), None), None);
    }

    #[test]
    fn a_user_kernels_devmgr_is_judged_on_its_count_not_its_first_lines() {
        let refusal = "  devmgr   missing and wrong-type starters refused";
        assert!(devmgr_problem(&lines(&[refusal])).is_some());
        let boot = lines(&[
            "  devmgr   given 15 devices, 0 of a safety partition's kept back",
            "  devmgr   started: its channels go to linuxd",
            refusal,
            "  devmgr   4 started, 1 failed",
        ]);
        assert!(devmgr_problem(&boot).is_some());
        let boot = lines(&[
            "  devmgr   given 15 devices, 0 of a safety partition's kept back",
            "  devmgr   started: its channels go to linuxd",
            refusal,
            "  devmgr   4 started, 0 failed",
        ]);
        assert_eq!(devmgr_problem(&boot), None);
    }

    /// Ledger 11394 K3: the seal's line names the frame the run selected, read from the plan.
    #[test]
    fn the_seal_line_names_the_frame_selected() {
        let default = lines(&[
            "  windows  sealed: 10 ms, partition 0 for 1 ms and 1 for 9 on each processor; every refusal after the seal held",
        ]);
        let staggered = lines(&[
            "  windows  sealed: 10 ms, by processor: 0: 0 0-0.5, 1 0.5-10; 1: 1 0-5, 0 5-5.5, 1 5.5-10; every refusal after the seal held",
        ]);
        assert_eq!(super::frame_problem(&default, Some("default")), None);
        assert_eq!(super::frame_problem(&default, None), None);
        assert_eq!(super::frame_problem(&staggered, Some("staggered")), None);
        let why = super::frame_problem(&default, Some("staggered")).unwrap();
        assert!(why.contains("frame=staggered"), "{why}");
        assert!(super::frame_problem(&staggered, Some("default")).is_some());
        assert_eq!(super::frame_problem(&lines(&[]), Some("staggered")), None);
    }

    #[test]
    fn a_user_kernel_reads_no_entropy_and_plants_no_write() {
        let none = lines(&[
            "  pci      0 entropy bytes read by DMA, 0 completions by MSI-X, 0 out-of-domain writes faulted",
        ]);
        assert_eq!(entropy_problem(&none, true, true), None);
        assert_eq!(fault_problem(Arch::X86_64, &none, true), None);
        let back = lines(&[
            "  pci      64 entropy bytes read by DMA, 1 completions by MSI-X, 2 out-of-domain writes faulted",
        ]);
        assert!(entropy_problem(&back, true, true).is_some());
        assert!(fault_problem(Arch::X86_64, &back, true).is_some());
        assert!(entropy_problem(&lines(&[]), true, true).is_some());
    }

    #[test]
    fn a_check_of_a_user_kernel_is_not_run_only_while_its_text_is_not_built() {
        let wrong = || Some("wrong".to_owned());
        let at = Arch::X86_64;
        // Not built, no line: NOT RUN.
        assert_eq!(user_gate(at, &lines(&[]), b"other", "queue", wrong()), None);
        // Built and silent: fails, on its own words.
        let built = format!("x{}y", super::QUEUED);
        let said = user_gate(at, &lines(&[]), built.as_bytes(), "queue", wrong()).unwrap();
        assert!(said.contains("printed nothing"), "{said}");
        // Its line is there: judged as ever.
        assert_eq!(
            user_gate(at, &lines(&[super::QUEUED]), b"", "queue", wrong()),
            wrong()
        );
        // On no list: fails.
        assert_eq!(user_gate(at, &lines(&[]), b"", "another", wrong()), wrong());
        // Another architecture's entry: fails.
        assert_eq!(
            user_gate(Arch::AArch64, &lines(&[]), b"", "queue", wrong()),
            wrong()
        );
        // Nothing to excuse.
        assert_eq!(user_gate(at, &lines(&[]), b"", "queue", None), None);
    }

    #[test]
    fn only_a_single_cpu_boot_can_report_no_window_run() {
        let single = lines(&[
            "  stage 4  1 processors online, a contended counter came to 25000 of 25000",
            "  windows  9 cases of the frame's refusals and a job's partition held; one processor: no window run",
        ]);
        assert_eq!(super::windows_run_problem(&single, 1), None);
        assert!(super::windows_run_problem(&single, 2).is_some());
        assert!(super::windows_run_problem(&single[1..], 1).is_some());
        assert!(super::windows_run_problem(&single[..1], 1).is_some());
        let dual = lines(&["  windows  two partitions' windows of 2 and 3 ms on processor 1"]);
        assert_eq!(super::windows_run_problem(&dual, 2), None);
    }

    #[test]
    fn a_user_kernels_boot_prints_its_lines_and_not_the_references() {
        let all: Vec<&str> = super::USER_BOOT_LINES
            .iter()
            .map(|(_, text)| *text)
            .collect();
        assert_eq!(super::user_boot_problem(&lines(&all), None, 2), None);
        let short = &all[1..];
        assert!(super::user_boot_problem(&lines(short), None, 2).is_some());
        let mut marked = all.clone();
        marked.push(SUCCESS_MARKER);
        assert!(super::user_boot_problem(&lines(&marked), None, 2).is_some());
    }

    #[test]
    fn a_boot_that_read_none_or_never_said_fails() {
        let none = lines(&["  pci      1 virtio transports, 0 entropy bytes read by DMA"]);
        assert!(entropy_problem(&none, true, false).is_some(), "zero bytes");
        let silent = lines(&["FERRIX-BOOT-OK stages 1-12"]);
        assert!(
            entropy_problem(&silent, true, false).is_some(),
            "no line at all"
        );
    }

    #[test]
    fn a_boot_whose_completion_was_polled_fails() {
        let polled = lines(&["  pci      64 entropy bytes read by DMA, 0 completions by MSI-X"]);
        assert!(entropy_problem(&polled, true, false).is_some(), "no MSI-X");
        let old = lines(&["  pci      64 entropy bytes read by DMA"]);
        assert!(
            entropy_problem(&old, true, false).is_some(),
            "a kernel that does not say"
        );
    }

    #[test]
    fn a_polled_completion_passes_on_a_machine_without_msi() {
        let polled = lines(&["  pci      64 entropy bytes read by DMA, 0 completions by MSI-X"]);
        assert_eq!(
            entropy_problem(&polled, false, false),
            None,
            "crosvm's INTx"
        );
        let none = lines(&["  pci      0 entropy bytes read by DMA, 0 completions by MSI-X"]);
        assert!(
            entropy_problem(&none, false, false).is_some(),
            "still no bytes"
        );
    }

    #[test]
    fn an_x86_64_boot_without_its_table_writes_cleaned_fails() {
        let cleaned = lines(&[
            "  iommu    26 entry writes and 10 fresh tables noted and cleaned to memory on 1 VT-d units that do not snoop; 12 changes each found them cleaned before its own publish point",
        ]);
        assert_eq!(cleaning_problem(Arch::X86_64, &cleaned), None);
        let silent = lines(&["FERRIX-BOOT-OK stages 1-12"]);
        assert!(cleaning_problem(Arch::X86_64, &silent).is_some());
        assert_eq!(
            cleaning_problem(Arch::AArch64, &silent),
            None,
            "an SMMU snoops"
        );
    }

    /// Verifies: L.iommu.84
    #[test]
    fn an_amdvi_boot_without_its_lines_fails() {
        let whole: Vec<String> = AMDVI_LINES
            .iter()
            .map(|(text, _)| format!("    6.0 |   iommu    {text}"))
            .collect();
        assert_eq!(amdvi_problem(&whole), None);
        for missing in 0..whole.len() {
            let mut cut = whole.clone();
            let _ = cut.remove(missing);
            assert!(amdvi_problem(&cut).is_some(), "line {missing} missing");
        }
    }

    #[test]
    fn an_x86_64_boot_without_interrupt_remapping_whole_fails() {
        let mut whole: Vec<String> = REMAP_LINES
            .iter()
            .map(|(text, _)| format!("    6.0 |   remap    {text}"))
            .collect();
        whole.push(r8_line(4, 1));
        for reason in [
            "0x25 (compatibility format blocked)",
            "0x25 (compatibility format blocked)",
            "0x26 (source ID check)",
        ] {
            whole.push(format!(
                "  iommu    stream 0x200 is made to send an interrupt its unit refuses with reason {reason}, on purpose"
            ));
        }
        assert_eq!(remap_problem(Arch::X86_64, true, &whole, &[]), None);
        assert_eq!(
            remap_problem(Arch::AArch64, true, &[], &[]),
            None,
            "no VT-d"
        );
        // In x2APIC mode the x2APIC line stands in for R8's, and only then.
        let mut x2apic: Vec<String> = whole
            .iter()
            .filter(|line| !line.contains(R8_LINE))
            .cloned()
            .collect();
        assert!(remap_problem(Arch::X86_64, true, &x2apic, &[]).is_some());
        x2apic.push(format!("    1.1 |   apic     4 {X2APIC_ALL}"));
        assert_eq!(remap_problem(Arch::X86_64, true, &x2apic, &[]), None);
        for missing in 0..whole.len() {
            let mut cut = whole.clone();
            let _ = cut.remove(missing);
            assert!(
                remap_problem(Arch::X86_64, true, &cut, &[]).is_some(),
                "line {missing} missing"
            );
        }
        let mut stray = whole.clone();
        stray.push(
            "  iommu    stream 0xff00 is made to send an interrupt its unit refuses with reason 0x22 (entry not present), on purpose"
                .to_owned(),
        );
        assert!(
            remap_problem(Arch::X86_64, true, &stray, &[]).is_some(),
            "another reason"
        );
        let mut off = whole.clone();
        off.push("  iommu    vt-d unit 0xfed90000: remapping not enabled: x".to_owned());
        assert!(remap_problem(Arch::X86_64, true, &off, &[]).is_some());

        let fresh = |lines: &[String]| {
            lines
                .iter()
                .filter(|l| !l.contains(R8_LINE))
                .cloned()
                .collect::<Vec<_>>()
        };
        // Boot-single and boot-legacy: nothing for R8 to put.
        for (own, processors, put, fails) in [
            (true, 1, 0, false),
            (false, 4, 0, false),
            (true, 4, 0, true),
            (true, 4, 2, true),
            (false, 4, 2, true),
        ] {
            let mut lines = fresh(&whole);
            lines.push(r8_line(processors, put));
            assert_eq!(
                remap_problem(Arch::X86_64, own, &lines, &[]).is_some(),
                fails,
                "{processors} processors, {put} put, own model {own}"
            );
        }
    }

    fn r8_line(processors: u64, put: u64) -> String {
        format!(
            "    6.0 |   apic     {processors}{R8_LINE}{put} put in x2APIC mode by the check and switched to xAPIC; firmware left x2APIC on, on 0 processors; switched to xAPIC"
        )
    }

    #[test]
    fn an_x86_64_boot_without_its_invalidations_queued_fails() {
        let queued = lines(&[
            "  iommu    4 context-cache and 16 IOTLB invalidations queued and each waited for, none by register on 1 VT-d units; 1 failed as check R7 made it, its 2 pages kept; a queue left on as firmware leaves it turned off on 1",
        ]);
        assert_eq!(queue_problem(Arch::X86_64, &queued), None);
        let none_failed = lines(&[
            "  iommu    4 context-cache and 16 IOTLB invalidations queued and each waited for, none by register on 1 VT-d units; 0 failed as check R7 made it, its 0 pages kept; a queue left on as firmware leaves it turned off on 1",
        ]);
        assert!(queue_problem(Arch::X86_64, &none_failed).is_some());
        let silent = lines(&["FERRIX-BOOT-OK stages 1-12"]);
        assert!(queue_problem(Arch::X86_64, &silent).is_some());
        assert_eq!(queue_problem(Arch::AArch64, &silent), None, "no VT-d");
    }

    #[test]
    fn an_x86_64_boot_without_the_held_off_check_fails() {
        let passed = lines(&[
            "  msix-off 0000:03:00.0 held off: Enable 0, table and pending bits granted, one MSI vector minted, MSI-X turned on refused",
        ]);
        assert_eq!(held_off_problem(Arch::X86_64, &passed), None);
        assert!(held_off_problem(Arch::X86_64, &lines(&["FERRIX-BOOT-OK"])).is_some());
        assert_eq!(
            held_off_problem(Arch::AArch64, &lines(&["FERRIX-BOOT-OK"])),
            None,
            "no e1000e on Arm"
        );
    }

    #[test]
    fn an_x86_64_boot_without_both_msi_deliveries_fails() {
        let devices = |msi: &str| {
            lines(&[&format!(
                "  devices  12 nodes (0 from the device tree), 6 MSI-X tables (1 vectors minted), {msi}, 59 refusals as specified; 12 published"
            )])
        };
        let whole = devices("2 MSI capabilities (1 vectors minted, 2 deliveries)");
        assert_eq!(msi_problem(Arch::X86_64, &whole), None);
        for unexercised in [
            "1 MSI capabilities (0 vectors minted, 0 deliveries)",
            "2 MSI capabilities (1 vectors minted, 1 deliveries)",
        ] {
            assert!(
                msi_problem(Arch::X86_64, &devices(unexercised)).is_some(),
                "{unexercised}"
            );
        }
        assert!(msi_problem(Arch::X86_64, &lines(&["FERRIX-BOOT-OK"])).is_some());
        let arm = devices("0 MSI capabilities (0 vectors minted, 0 deliveries)");
        assert_eq!(msi_problem(Arch::AArch64, &arm), None, "no edu on Arm");
    }

    #[test]
    fn an_rv64_boot_needs_both_halves_of_check_m1() {
        let window = "  iommu    edu's message before its routing, naming pci 0000:00:03.0's vector 99 through the doorbell its domain maps, refused as MSI PTE not valid and never arriving";
        let routed = "  iommu    edu's message after its routing, naming pci 0000:00:03.0's vector 99 as its data, kept to its own interrupt file: never arriving, and no fault";
        assert_eq!(
            riscv_window_problem(Arch::Riscv64, &lines(&[window, routed])),
            None
        );
        assert!(riscv_window_problem(Arch::Riscv64, &lines(&[window])).is_some());
        assert!(riscv_window_problem(Arch::Riscv64, &lines(&[routed])).is_some());
        assert_eq!(
            riscv_window_problem(Arch::AArch64, &lines(&[])),
            None,
            "no RISC-V IOMMU"
        );
    }

    #[test]
    fn a_boot_without_its_configuration_window_checks_fails() {
        let config = |above: &str| {
            lines(&[
                &format!(
                    "  config   23 apertures reported whole by device_aperture, {above} above 4 GiB and longer than it; 120 reads of 14 functions answered as enumerated"
                ),
                "  config   a COMMAND rewritten behind the kernel was found and its node refused, then restored",
            ])
        };
        assert_eq!(config_problem(Arch::X86_64, &config("1")), None);
        assert!(
            config_problem(Arch::X86_64, &config("0")).is_some(),
            "W1 unexercised"
        );
        assert_eq!(
            config_problem(Arch::AArch64, &config("0")),
            None,
            "no testdev on Arm"
        );
        assert!(config_problem(Arch::AArch64, &lines(&["FERRIX-BOOT-OK"])).is_some());
        let unbreached = lines(&[
            "  config   4 apertures reported whole by device_aperture, 0 above 4 GiB and longer than it; 9 reads of 2 functions answered as enumerated",
        ]);
        assert!(
            config_problem(Arch::Armv7a, &unbreached).is_some(),
            "W7 not run"
        );
    }

    #[test]
    fn a_boot_that_placed_functions_behind_an_iommu_passes() {
        let boot = lines(&[
            "  iommu    1 VT-d units, 0 SMMUv3s; 6 PCI functions behind one, 0 of them untranslated, 0 bypassing, 0 unresolved",
            "  iommu    pci 0000:00:02.0 behind the VtD unit at 0xfed90000 as stream 0x10",
        ]);
        assert_eq!(iommu_problem(Arch::X86_64, &boot), None);
    }

    #[test]
    fn a_boot_with_nothing_behind_an_iommu_or_anything_unresolved_fails() {
        let nothing = lines(&[
            "  iommu    0 VT-d units, 0 SMMUv3s; 0 PCI functions behind one, 2 bypassing, 0 unresolved",
        ]);
        assert!(
            iommu_problem(Arch::X86_64, &nothing).is_some(),
            "nothing placed"
        );
        let unresolved = lines(&[
            "  iommu    0 VT-d units, 1 SMMUv3s; 1 PCI functions behind one, 0 bypassing, 1 unresolved",
        ]);
        assert!(
            iommu_problem(Arch::X86_64, &unresolved).is_some(),
            "one unresolved"
        );
        let bypassing = lines(&[
            "  iommu    1 VT-d units, 0 SMMUv3s; 10 PCI functions behind one, 2 bypassing, 0 unresolved",
        ]);
        assert!(
            iommu_problem(Arch::X86_64, &bypassing).is_some(),
            "two bypassing"
        );
        let silent = lines(&["FERRIX-BOOT-OK stages 1-12"]);
        assert!(
            iommu_problem(Arch::X86_64, &silent).is_some(),
            "no line at all"
        );
        let held = lines(&[
            "  iommu    2 VT-d units, 0 SMMUv3s; 6 PCI functions behind one, 1 of them untranslated, 0 bypassing, 0 unresolved",
        ]);
        assert!(
            iommu_problem(Arch::X86_64, &held).is_some(),
            "one behind a unit that only remaps"
        );
    }

    #[test]
    fn only_armv7as_virtio_devices_may_go_round_the_iommu() {
        let boot = |behind: usize, bypassing: usize| {
            lines(&[
                &format!(
                    "  iommu    0 VT-d units, 1 SMMUv3s; {behind} PCI functions behind one, {behind} of them untranslated, {bypassing} bypassing, 0 unresolved"
                ),
                "  iommu    pci 0000:00:01.0 goes round the unit at 0x9050000 that has it as stream 0x8: a virtio device that",
            ])
        };
        assert_eq!(iommu_problem(Arch::Armv7a, &boot(1, 1)), None);
        assert!(iommu_problem(Arch::Armv7a, &boot(1, 2)).is_some());
        assert!(iommu_problem(Arch::Armv7a, &boot(1, 0)).is_some());
        assert!(iommu_problem(Arch::Armv7a, &boot(2, 1)).is_some());
        assert!(iommu_problem(Arch::AArch64, &boot(1, 1)).is_some());
        assert!(iommu_problem(Arch::X86_64, &boot(1, 1)).is_some());
    }

    #[test]
    fn an_x86_boot_runs_the_2_mib_cases() {
        let said = lines(&["  iommu    runs: two aligned runs pinned as 2 MiB entries and more"]);
        assert_eq!(runs_problem(Arch::X86_64, &said), None);
        assert!(runs_problem(Arch::X86_64, &lines(&[])).is_some(), "skipped");
        assert_eq!(
            runs_problem(Arch::AArch64, &lines(&[])),
            None,
            "an SMMUv3 has none"
        );
    }

    #[test]
    fn the_walk_is_the_one_the_machine_offers() {
        let mut args = crate::args::Args::default();
        let three =
            lines(&["  iommu    vt-d unit 0xfed90000: translating (three-level), queue on"]);
        let four = lines(&["  iommu    vt-d unit 0xfed90000: translating (four-level), queue on"]);
        assert_eq!(walk_problem(Arch::X86_64, &args, &three), None);
        assert!(
            walk_problem(Arch::X86_64, &args, &four).is_some(),
            "four without aw-bits=48"
        );
        args.vtd_aw48 = true;
        assert_eq!(walk_problem(Arch::X86_64, &args, &four), None);
        assert!(
            walk_problem(Arch::X86_64, &args, &three).is_some(),
            "three under aw-bits=48"
        );
        assert_eq!(
            walk_problem(Arch::AArch64, &args, &three),
            None,
            "x86-64 only"
        );
    }

    #[test]
    fn a_translating_machine_must_show_its_out_of_domain_fault() {
        let faulted = lines(&[
            "  pci      2 functions, 64 entropy bytes read by DMA, 1 completions by MSI-X, 1 out-of-domain writes faulted",
        ]);
        assert_eq!(fault_problem(Arch::X86_64, &faulted, false), None);
        let none = lines(&[
            "  pci      2 functions, 64 entropy bytes read by DMA, 1 completions by MSI-X, 0 out-of-domain writes faulted",
        ]);
        assert!(
            fault_problem(Arch::AArch64, &none, false).is_some(),
            "nothing faulted"
        );
        let silent = lines(&["FERRIX-BOOT-OK stages 1-12"]);
        assert!(
            fault_problem(Arch::X86_64, &silent, false).is_some(),
            "no line at all"
        );
        assert_eq!(
            fault_problem(Arch::Armv7a, &none, false),
            None,
            "ARMv7-A is not asked"
        );
        let tree = lines(&[
            "  pci      5 functions from 1 device-tree hosts (0 descriptions refused), 1 completions by MSI-X, 0 out-of-domain writes faulted",
        ]);
        assert_eq!(
            fault_problem(Arch::AArch64, &tree, false),
            None,
            "nor is AArch64's device-tree path"
        );
    }

    #[test]
    fn the_markers_are_the_ones_the_kernel_prints() {
        let path = crate::paths::workspace_root().join("src/kernel/core/main.rs");
        let kernel = std::fs::read_to_string(&path).expect("reading the kernel's main.rs");
        for marker in [SUCCESS_MARKER, UNCHECKED_MARKER] {
            assert!(
                kernel.contains(&format!("\"{marker}\"")),
                "{} does not print `{marker}`",
                path.display()
            );
        }
        // Every reader of the success marker matches a substring: a skipped
        // boot's marker must not contain it, or it would pass for one.
        assert!(!UNCHECKED_MARKER.contains(SUCCESS_MARKER));
    }

    /// Only the build that says `whpx-gva` gets more than one processor
    /// under WHPX: the released one, and ours from before 0005, keep one.
    #[test]
    fn only_a_qemu_that_says_whpx_gva_translates_with_hyper_v() {
        let ours = "QEMU emulator version 11.1.0 (ferrix: whpx-gva)\nCopyright (c) 2003-2026";
        assert!(version_translates(ours));
        assert!(!version_translates(
            "QEMU emulator version 11.1.0 (v11.1.0-dirty)\n"
        ));
        assert!(!version_translates(
            "QEMU emulator version 11.1.0 (v11.1.0-11950-g1234)\n"
        ));
        assert!(!version_translates("QEMU emulator version 11.1.0\n"));
        assert!(!version_translates(
            "QEMU emulator version 11.1.0 (whpx-gvax)\n"
        ));
        assert!(!version_translates(""));
    }
    /// Verifies: L.device.58, L.device.59
    #[test]
    fn unisolated_lines_are_required_on_armv7a_and_refused_elsewhere() {
        let lines = |text: &[&str]| {
            text.iter()
                .map(|line| (*line).to_owned())
                .collect::<Vec<_>>()
        };
        let said = "  devmgr   ferrix.unisolated: devmgr may start drivers of devices whose DMA";
        let one = "devmgr   UNISOLATED: net 00:01.0 started under ferrix.unisolated: its DMA";
        let count = "devmgr   1 devices started under ferrix.unisolated: their drivers are";
        assert_eq!(
            unisolated_problem(Arch::Armv7a, &lines(&[said, one, count])),
            None
        );
        assert!(unisolated_problem(Arch::Armv7a, &lines(&[one, count])).is_some());
        assert!(unisolated_problem(Arch::Armv7a, &lines(&[said])).is_some());
        assert!(unisolated_problem(Arch::Armv7a, &lines(&[said, one])).is_some());
        assert_eq!(unisolated_problem(Arch::X86_64, &lines(&[])), None);
        assert_eq!(unisolated_problem(Arch::X86_64, &lines(&[said])), None);
        assert!(unisolated_problem(Arch::X86_64, &lines(&[one, count])).is_some());
    }
}
