//! `cargo xtask test-btrfs-stress`: a disk benchmark whose every read is checked, on a disk
//! that fails, over power cuts.
//!
//! One seed is one volume and [`CUTS`]` + 1` boots of it. The guest (`src/tests/btrfs-stress`)
//! writes sequential and random files on `/data`, twice the machine's memory in all, so that
//! reads reach the disk, and makes, renames, cuts and deletes small ones. It reports the rate
//! of each kind of access, and judges every block it reads.
//!
//! * **Boot 0** runs on a sound disk: the figures to compare with.
//! * **Boots 1 to [`CUTS`]` - 1`** run on one whose reads fail (`crate::faulty_disk`). On the
//!   last of them, once the benchmark is through, writes fail too. A refused write of file data
//!   fails that file's `fsync`; one of a tree block makes the volume read-only at its last
//!   commit, after which there is nothing left to measure, only what was promised to be found
//!   again.
//! * Each of them ends in a power cut at a random moment, which loses some of what was not
//!   flushed. `btrfs check` must then find nothing, and the next boot must find, in every
//!   block, at least the version the last `fsync` before the cut promised.
//! * **The last boot** only verifies.
//!
//! A read may be refused: an error is a right answer about a block the disk has spoiled. A
//! wrong block given as a right one never is, and one fails the test.
//!
//! The seed picks the content, the faults' order and the moment of the cut. The guest's timing
//! is its own, so a seed run again is a like run and not the same one; each fault is in
//! `build/<arch>/btrfs-stress-faults-<boot>.log`, and a failed volume is kept.
//!
//! `FERRIX_STRESS_FAULTS` names the faults to have, of `read-error`, `write-error`, `flip`,
//! `rot` and `slow`, separated by commas (`none` for power cuts alone); all of them, unless
//! given. Two more are controls, on which this test must fail: `lying-flush`, a disk that
//! forgets what it flushed, for `btrfs check`'s half; and `false-promise`, one write more
//! promised of each file than there was, for the guest's.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::args::Args;
use crate::btrfs_check::Checker;
use crate::faulty_disk::{Did, Disk, Rates};
use crate::paths::{self, Arch};
use crate::task::Task;
use crate::{Error, Result, qemu};

/// This module's `cargo xtask` commands (`crate::task`).
pub(crate) const TASKS: &[Task] = &[Task {
    name: "test-btrfs-stress",
    help_at: 182,
    help: &[
        "test-btrfs-stress  Benchmark btrfs on a disk that fails, check every block read, cut the power, --seeds times",
    ],
    run: |_, args| test(args),
}];

/// The guest program, `src/tests/btrfs-stress`.
const PROGRAM: &str = "btrfs-stress";

/// Power cuts a seed; one more boot verifies the last.
const CUTS: u64 = 4;

/// Seconds each phase of the benchmark runs.
const PHASE_SECS: u64 = 4;

/// The volume's size. What is written is a quarter of it.
const VOLUME: u64 = 4 << 30;

/// What the guest's lines begin with.
const SAYS: &str = "stress: ";

/// The faults of a disk that fails, one request in so many.
const RATES: Rates = Rates {
    read_error: 400,
    write_error: 200,
    flip: 400,
    rot: 1500,
    slow: 300,
    lying_flush: 0,
};

/// The rates `FERRIX_STRESS_FAULTS` asks for.
fn rates(asked: Option<&str>) -> Result<Rates> {
    let Some(asked) = asked else {
        return Ok(RATES);
    };
    let mut rates = Rates::default();
    for name in asked.split(',').filter(|name| *name != "none") {
        match name {
            "read-error" => rates.read_error = RATES.read_error,
            "write-error" => rates.write_error = RATES.write_error,
            "flip" => rates.flip = RATES.flip,
            "rot" => rates.rot = RATES.rot,
            "slow" => rates.slow = RATES.slow,
            "lying-flush" => rates.lying_flush = 1,
            other => {
                return Err(Error::new(format!(
                    "FERRIX_STRESS_FAULTS: no fault is called {other:?}"
                )));
            }
        }
    }
    Ok(rates)
}

/// What the guest was told is on the disk.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Promises {
    /// Each file's promised writes, one range a boot.
    files: BTreeMap<String, Vec<(u64, u64)>>,
    /// Each small file's generation.
    slots: BTreeMap<u64, u64>,
}

impl Promises {
    /// Take in one boot's lines. A line another cut in two repeats no number, and is left out.
    fn read(&mut self, lines: &[String]) {
        let mut boot: BTreeMap<String, (u64, u64)> = BTreeMap::new();
        for line in lines {
            let Some(said) = line.trim().strip_prefix(SAYS) else {
                continue;
            };
            let words: Vec<&str> = said.split(' ').collect();
            let number = |text: &str| text.parse::<u64>().ok();
            match words.as_slice() {
                ["P", file, first, last, again] if last == again => {
                    if let (Some(first), Some(last)) = (number(first), number(last)) {
                        let _ = boot.insert((*file).to_owned(), (first, last));
                    }
                }
                ["N", slot, generation, again] if generation == again => {
                    if let (Some(slot), Some(generation)) = (number(slot), number(generation)) {
                        let _ = self.slots.insert(slot, generation);
                    }
                }
                ["D", slot, ..] => {
                    if let Some(slot) = number(slot) {
                        let _ = self.slots.remove(&slot);
                    }
                }
                _ => {}
            }
        }
        for (file, range) in boot {
            self.files.entry(file).or_default().push(range);
        }
    }

    /// Promise one write more of each file than there was.
    fn falsify(&mut self) {
        for (_, last) in self
            .files
            .values_mut()
            .filter_map(|ranges| ranges.last_mut())
        {
            *last += 1;
        }
    }

    /// The guest's argument.
    fn argument(&self, seed: u64, verify: bool) -> String {
        let mode = if verify { "verify" } else { "run" };
        let mut text = format!("seed={seed} secs={PHASE_SECS} mode={mode}");
        for (file, ranges) in &self.files {
            let ranges: Vec<String> = ranges.iter().map(|(a, b)| format!("{a}-{b}")).collect();
            let _ = write!(text, " {file}={}", ranges.join(","));
        }
        for (slot, generation) in &self.slots {
            let _ = write!(text, " n{slot}={generation}");
        }
        text
    }
}

/// What does not change between boots.
struct Rig<'a> {
    arch: Arch,
    args: &'a Args,
    loader: PathBuf,
    program: PathBuf,
    archive: Vec<u8>,
    volume: PathBuf,
    checker: &'a Checker,
    rates: Rates,
    /// The control: promise a write that was never made.
    false_promise: bool,
}

fn test(args: &Args) -> Result<()> {
    let checker = Checker::required()?;
    let asked = std::env::var("FERRIX_STRESS_FAULTS").ok();
    let false_promise = asked.as_deref() == Some("false-promise");
    let rates = rates(asked.as_deref().filter(|_| !false_promise))?;
    for arch in args.arches()? {
        let natives = crate::native::build(arch, args.release)?;
        let rig = Rig {
            arch,
            args,
            loader: crate::cargo::build_loader(arch, args.release)?,
            program: crate::sem::build_test(PROGRAM, arch, None, false)?,
            archive: crate::initramfs::build(None, &natives, None, &[])?,
            volume: paths::build_dir(arch).join("btrfs-stress.img"),
            checker: &checker,
            rates,
            false_promise,
        };
        for seed in 1..=args.seeds {
            println!("  {arch}: stress seed {seed} of {}", args.seeds);
            if let Err(error) = rig.seed(seed) {
                let kept = rig
                    .volume
                    .with_file_name(format!("btrfs-stress-seed{seed}-failed.img"));
                let _ = std::fs::rename(&rig.volume, &kept);
                return Err(Error::new(format!(
                    "{error}\n  Seed {seed}'s volume is kept at {}, and its faults are in \
                     btrfs-stress-faults-*.log beside it",
                    kept.display()
                )));
            }
        }
        let _ = std::fs::remove_file(&rig.volume);
        println!(
            "  {arch}: test-btrfs-stress: {} seeds, {} power cuts, no wrong block",
            args.seeds,
            args.seeds * CUTS
        );
    }
    Ok(())
}

/// A fresh volume.
fn make(volume: &Path) -> Result<()> {
    let _ = std::fs::remove_file(volume);
    if let Some(directory) = volume.parent() {
        std::fs::create_dir_all(directory)?;
    }
    std::fs::File::create(volume)?.set_len(VOLUME)?;
    let made = Command::new("mkfs.btrfs")
        .args(["-q", "-f"])
        .arg(volume)
        .status()
        .map_err(|error| Error::new(format!("mkfs.btrfs did not run: {error}")))?;
    if made.success() {
        Ok(())
    } else {
        Err(Error::new(format!(
            "mkfs.btrfs {} failed",
            volume.display()
        )))
    }
}

/// How a boot ended, as the guest and the disk have it.
struct Ran {
    lines: Vec<String>,
    did: Did,
    /// The last line this boot had to say before its power cut.
    until: &'static str,
}

impl Rig<'_> {
    /// One volume, from `mkfs.btrfs` to the last verification.
    fn seed(&self, seed: u64) -> Result<()> {
        make(&self.volume)?;
        let mut promises = Promises::default();
        let mut struck = 0;
        for boot in 0..=CUTS {
            let verify = boot == CUTS;
            let ran = self.boot(seed, boot, &promises)?;
            self.report(boot, &ran);
            judge(
                &ran,
                boot > 0,
                verify,
                boot == 0 || self.rates == Rates::default(),
            )
            .map_err(|why| Error::new(format!("{}: seed {seed} boot {boot}: {why}", self.arch)))?;
            struck += faults(&ran.did);
            promises.read(&ran.lines);
            if self.false_promise {
                promises.falsify();
            }
            self.checker.run(&self.volume, self.arch)?;
        }
        if struck == 0 && counted(self.rates) {
            return Err(Error::new(format!(
                "{}: seed {seed}: not one fault struck, so none was tested",
                self.arch
            )));
        }
        Ok(())
    }

    /// One boot, to its power cut or, for the one that verifies, its verdict.
    fn boot(&self, seed: u64, boot: u64, promises: &Promises) -> Result<Ran> {
        let arch = self.arch;
        let verify = boot == CUTS;
        // The first boot's figures are wanted whole, and the last failing one's writes fail
        // only after its benchmark.
        let refuses = boot == CUTS - 1;
        let whole = boot == 0 || refuses;
        let until = if verify {
            "stress: verified"
        } else if whole {
            "stress: phases done"
        } else {
            "stress: run"
        };
        let reads_fail = Rates {
            write_error: 0,
            ..self.rates
        };
        let argument = promises.argument(seed, verify);
        let kernel = crate::cargo::build_kernel_with_init(
            arch,
            self.args.release,
            &self.program,
            &argument,
        )?;
        let image = crate::fat::write_image_with(arch, &self.loader, &kernel, &self.archive, None)?;
        let log = paths::build_dir(arch).join(format!("btrfs-stress-faults-{boot}.log"));
        let number = seed.wrapping_mul(1000).wrapping_add(boot);
        let disk = Disk::serve(&self.volume, &log, number)?;
        let mut args = self.args.clone();
        args.data_disk = Some(disk.address());
        let limit = Duration::from_secs(self.args.timeout.max(300));
        let phases = if whole { 0 } else { 5 * PHASE_SECS * 1000 };
        // Anywhere from the first phase to a while past the last, or, of a whole benchmark,
        // a while past it.
        let cut = Duration::from_millis(1000 + scatter(number) % (phases + 6000));
        let lines = qemu::watch_then(
            arch,
            &image,
            &kernel,
            &args,
            "stress: started",
            |watching| {
                let deadline = Instant::now() + limit;
                let first = if verify { until } else { "stress: run" };
                let reached = watching.read_more(deadline, |lines| ended(lines, first))?;
                if reached && !verify && !failed(watching.after()) {
                    if boot > 0 {
                        disk.arm(reads_fail);
                    }
                    if whole {
                        // `judge` asks for the line itself.
                        let _ = watching.read_more(deadline, |lines| ended(lines, until))?;
                    }
                    if refuses {
                        disk.arm(self.rates);
                    }
                    let at = Instant::now() + cut;
                    let _ = watching.read_more(at, failed)?;
                }
                // The disk first: whatever the guest says after this was promised before it.
                disk.cut_power()?;
                watching.read_what_was_said(Duration::from_secs(2))?;
                watching.cut_power();
                Ok(())
            },
        )?;
        Ok(Ran {
            lines,
            did: disk.did(),
            until,
        })
    }

    /// The boot's figures.
    fn report(&self, boot: u64, ran: &Ran) {
        let arch = self.arch;
        for line in &ran.lines {
            let Some(said) = line.trim().strip_prefix(SAYS) else {
                continue;
            };
            if let Some(rate) = said.strip_prefix("R ").and_then(rate) {
                println!("  {arch}: boot {boot}: {rate}");
            }
        }
        if let Some(errors) = last(&ran.lines, "E ") {
            println!("  {arch}: boot {boot}: the guest saw {errors}");
        }
        println!("  {arch}: boot {boot}: the disk {:?}", ran.did);
    }
}

/// How many of a disk's requests had a fault.
fn faults(did: &Did) -> u64 {
    did.read_errors + did.write_errors + did.flips + did.rots + did.slows
}

/// Whether `rates` has a fault [`faults`] counts: a lying flush is not one.
fn counted(rates: Rates) -> bool {
    let lying_flush = 0;
    Rates {
        lying_flush,
        ..rates
    } != Rates::default()
}

/// A number `seed` picks.
fn scatter(seed: u64) -> u64 {
    let x = seed.wrapping_add(1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    (x ^ (x >> 29)).wrapping_mul(0xBF58_476D_1CE4_E5B9) >> 20
}

/// Whether the guest or its kernel has given up.
fn failed(lines: &[String]) -> bool {
    lines
        .last()
        .is_some_and(|line| line.contains(qemu::PANIC_MARKER) || line.contains("stress: FAILED"))
}

/// Whether the guest has got as far as `until`, or never will.
fn ended(lines: &[String], until: &str) -> bool {
    failed(lines) || lines.last().is_some_and(|line| line.contains(until))
}

/// The rest of the last line that begins with `what`.
fn last<'a>(lines: &'a [String], what: &str) -> Option<&'a str> {
    lines
        .iter()
        .rev()
        .find_map(|line| line.trim().strip_prefix(SAYS)?.strip_prefix(what))
}

/// A phase's line in the units people compare: MB/s and calls a second.
fn rate(said: &str) -> Option<String> {
    let words: Vec<&str> = said.split(' ').collect();
    let [
        name,
        "us",
        us,
        "read",
        read,
        reads,
        "written",
        written,
        writes,
    ] = words.as_slice()
    else {
        return None;
    };
    let seconds = us.parse::<f64>().ok()? / 1e6;
    let mut text = format!("{name:<12}");
    for (what, bytes, calls) in [("read", read, reads), ("write", written, writes)] {
        let (bytes, calls) = (bytes.parse::<f64>().ok()?, calls.parse::<f64>().ok()?);
        if calls > 0.0 {
            let _ = write!(
                text,
                " {what} {:.1} MB/s, {:.0} IOPS;",
                bytes / 1e6 / seconds,
                calls / seconds
            );
        }
    }
    Some(text.trim_end_matches(';').to_owned())
}

/// The number after `name` in the guest's line of errors.
fn count(line: &str, name: &str) -> Option<u64> {
    let mut words = line.split([' ', ',']);
    let _ = words.find(|word| *word == name)?;
    words.next()?.parse().ok()
}

/// Whether a boot did what it had to.
fn judge(ran: &Ran, before: bool, verify: bool, sound: bool) -> std::result::Result<(), String> {
    let lines = &ran.lines;
    if let Some(line) = lines.iter().find(|line| line.contains(qemu::PANIC_MARKER)) {
        return Err(format!("the kernel stopped: {}", line.trim()));
    }
    if let Some(line) = lines.iter().find(|line| line.contains("stress: FAILED")) {
        return Err(line.trim().to_owned());
    }
    let wrong: Vec<&str> = lines
        .iter()
        .map(|line| line.trim())
        .filter(|line| line.contains("stress: WRONG"))
        .collect();
    if let Some(first) = wrong.first() {
        return Err(format!(
            "{} wrong blocks or files, the first: {first}",
            wrong.len()
        ));
    }
    // A guest that hangs says nothing wrong.
    if !lines.iter().any(|line| line.contains(ran.until)) {
        return Err(format!("the guest never got to {:?}", ran.until));
    }
    let verified = last(lines, "V ").ok_or("the guest never said what it found")?;
    // Every verification is on a sound disk: the faults begin after it.
    if count(verified, "refused") != Some(0) {
        return Err(format!("a sound disk's blocks were refused: {verified}"));
    }
    if before {
        // A fresh machine has nothing cached: what it judged, it read.
        let judged = verified
            .split(' ')
            .next()
            .and_then(|kib| kib.parse::<u64>().ok())
            .unwrap_or(0);
        if judged == 0 || ran.did.read_bytes / 1024 < judged {
            return Err(format!(
                "{judged} KiB judged and {} KiB read from the disk",
                ran.did.read_bytes / 1024
            ));
        }
    }
    if verify {
        return Ok(());
    }
    if last(lines, "P ").is_none() {
        return Err("not one fsync returned, so nothing was tested".to_owned());
    }
    let errors = last(lines, "E ");
    if sound && ran.until == "stress: phases done" && errors.is_none() {
        return Err("the guest never said what errors it saw".to_owned());
    }
    if sound && let Some(errors) = errors {
        for kind in ["refused", "read", "write", "fsync", "names"] {
            if count(errors, kind) != Some(0) {
                return Err(format!("errors on a sound disk: {errors}"));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &[&str]) -> Vec<String> {
        text.iter().map(|line| (*line).to_owned()).collect()
    }

    #[test]
    fn promises_are_the_last_of_each_boot_and_a_deletion_takes_one_back() {
        let mut promises = Promises::default();
        promises.read(&lines(&[
            "stress: P seq0 1 8 8",
            "stress: P seq0 1 16 16",
            "stress: P rnd1 1 99 9",
            "stress: N 3 5 5",
            "stress: N 4 6 6",
            "stress: D 3 3",
        ]));
        promises.read(&lines(&["stress: P seq0 20 30 30"]));
        assert_eq!(
            promises.argument(2, false),
            format!("seed=2 secs={PHASE_SECS} mode=run seq0=1-16,20-30 n4=6")
        );
    }

    const VERIFIED: &str =
        "stress: V 4 KiB read in 1 ms, wrong 0 refused 0 errors read 0 write 0 fsync 0 names 0";

    fn ran(text: &[&str], read_bytes: u64) -> Ran {
        let did = Did {
            read_bytes,
            ..Did::default()
        };
        Ran {
            lines: lines(text),
            did,
            until: "stress: run",
        }
    }

    #[test]
    fn a_boot_that_stops_short_of_its_line_fails() {
        let hung = [VERIFIED, "stress: P seq0 1 8 8"];
        assert!(judge(&ran(&hung, 4096), true, false, false).is_err());
        let mut whole = ran(&[VERIFIED, "stress: run", "stress: P seq0 1 8 8"], 4096);
        assert_eq!(judge(&whole, true, false, true), Ok(()));
        whole.until = "stress: phases done";
        assert!(judge(&whole, true, false, false).is_err());
        whole.lines.extend(lines(&["stress: phases done"]));
        assert_eq!(judge(&whole, true, false, false), Ok(()));
        assert!(
            judge(&whole, true, false, true).is_err(),
            "no word of its errors"
        );
    }

    #[test]
    fn a_lying_flush_is_no_fault_that_strikes() {
        assert!(counted(RATES) && !counted(Rates::default()));
        assert!(!counted(rates(Some("lying-flush")).unwrap()));
        let did = Did {
            rots: 2,
            slows: 1,
            ..Did::default()
        };
        assert_eq!(faults(&did), 3);
    }

    #[test]
    fn a_wrong_block_fails_and_so_does_a_boot_that_tested_nothing() {
        let good = [VERIFIED, "stress: run", "stress: P seq0 1 8 8"];
        assert_eq!(judge(&ran(&good, 4096), true, false, false), Ok(()));
        assert!(
            judge(&ran(&good, 0), true, false, false).is_err(),
            "read from memory"
        );
        assert!(
            judge(&ran(&[VERIFIED, "stress: run"], 4096), true, false, false).is_err(),
            "no fsync"
        );
        let verifies = [VERIFIED, "stress: run"];
        assert_eq!(judge(&ran(&verifies, 4096), true, true, true), Ok(()));
        let wrong = [
            VERIFIED,
            "stress: run",
            "stress: P seq0 1 8 8",
            "stress: WRONG seq0 block 1: STALE",
        ];
        assert!(judge(&ran(&wrong, 4096), true, false, false).is_err());
    }

    #[test]
    fn an_error_is_an_answer_only_on_a_disk_that_fails() {
        let errors = "stress: E wrong 0 refused 1 errors read 2 write 0 fsync 0 names 0";
        let said = [VERIFIED, "stress: run", "stress: P seq0 1 8 8", errors];
        assert_eq!(judge(&ran(&said, 4096), true, false, false), Ok(()));
        assert!(judge(&ran(&said, 4096), true, false, true).is_err());
    }

    #[test]
    fn rates_are_all_the_named_or_none() {
        assert_eq!(rates(None).unwrap(), RATES);
        assert_eq!(rates(Some("none")).unwrap(), Rates::default());
        let flips = Rates {
            flip: RATES.flip,
            ..Rates::default()
        };
        assert_eq!(rates(Some("flip")).unwrap(), flips);
        assert!(rates(Some("flop")).is_err());
    }

    #[test]
    fn a_phase_is_said_in_megabytes_and_calls_a_second() {
        let said = rate("mixed us 2000000 read 4000000 10 written 0 0").unwrap();
        assert_eq!(said, "mixed        read 2.0 MB/s, 5 IOPS");
    }
}
