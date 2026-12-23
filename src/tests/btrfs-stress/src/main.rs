//! The guest half of `cargo xtask test-btrfs-stress`, run as init on every boot of one volume.
//!
//! Every 4 KiB block it writes is a function of the seed, the file, the block's place in it and
//! a version, so a block read back is judged by itself: right, stale, from another place, zeros,
//! or bytes nobody wrote. Each file has one writer, whose writes are numbered; which blocks
//! write `v` touches is a function of `v` ([`Shape::unit`]). `stress: P <file> <first> <v> <v>`
//! is printed when an `fsync` returns, and promises every write from `first` to `v`. The host
//! hands those promises to the next boot, which works out from them the oldest version each
//! block may hold.
//!
//! The argument is the last of the command line: `seed=S secs=T mode=M` and, for each file with
//! promises, `<file>=<first>-<last>,...`; `mode` is `run` or `verify`.

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Write as _};
use std::os::unix::fs::FileExt as _;
use std::process::ExitCode;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};

/// A block.
const BLOCK: usize = 4096;
/// The sequential files' unit: 1 MiB.
const SEQ_BLOCKS: u64 = 256;
/// Threads, each with a sequential and a random file of its own.
const WORKERS: u64 = 4;
/// A sequential file's units: 160 MiB.
const SEQ_UNITS: u64 = 160;
/// A random file's units: 96 MiB.
const RND_UNITS: u64 = 96 * 256;
/// Small files made, renamed, cut and deleted beside the big ones.
const SLOTS: u64 = 32;
/// Where the volume is.
const ROOT: &str = "/data/stress";
/// The first word of every block.
const MAGIC: u64 = 0x4652_5853_5452_4553;
/// A block whose content is not known: a write that failed, or one the disk refused to give.
const UNKNOWN: u64 = u64::MAX;
/// The number of a small file's slot 0, past every big file's.
const SLOT_FILE: u64 = 1000;

/// One line, in one write, so that two threads' lines do not mix.
fn say(line: &str) {
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(format!("stress: {line}\n").as_bytes());
    let _ = out.flush();
}

/// Whether the volume has gone read-only, which an aborted transaction makes it: what was
/// written since the last commit may be gone from then on, and what was promised may not.
/// Asked when something is not as it was left, so the abort that explains it came before.
fn rolled_back() -> bool {
    const EROFS: i32 = 30;
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(format!("{ROOT}/probe"))
        .is_err_and(|error| error.raw_os_error() == Some(EROFS))
}

/// SplitMix64's step.
const fn mix(x: u64) -> u64 {
    let x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// What went wrong, over all threads.
#[derive(Debug, Default)]
struct Tally {
    /// Blocks that held something they must not.
    wrong: AtomicU64,
    /// Blocks the disk refused after every retry.
    refused: AtomicU64,
    /// Calls that failed: reads, writes, fsyncs, and calls on names.
    read_errors: AtomicU64,
    write_errors: AtomicU64,
    sync_errors: AtomicU64,
    name_errors: AtomicU64,
    /// Bytes and calls of the phase under way: read, written.
    read: [AtomicU64; 2],
    written: [AtomicU64; 2],
}

/// Count `by` on `counter`.
fn add(counter: &AtomicU64, by: u64) {
    let _ = counter.fetch_add(by, Ordering::Relaxed);
}

impl Tally {
    /// Say a wrong block; the first forty in full.
    fn wrong(&self, what: &str) {
        if self.wrong.fetch_add(1, Ordering::Relaxed) < 40 {
            say(&format!("WRONG {what}"));
        }
    }

    /// Bytes and a call, on the phase's read or write side.
    fn moved(&self, side: &[AtomicU64; 2], bytes: usize) {
        let [total, calls] = side;
        add(total, bytes as u64);
        add(calls, 1);
    }
}

/// What a block of `file` at `at` holds at `version`.
fn fill(block: &mut [u8], seed: u64, file: u64, at: u64, version: u64) {
    let base = mix(seed ^ mix(file ^ mix(at ^ mix(version))));
    for (index, word) in block.as_chunks_mut::<8>().0.iter_mut().enumerate() {
        let value = match index {
            0 => MAGIC,
            1 => file,
            2 => at,
            3 => version,
            _ => mix(base.wrapping_add(index as u64)),
        };
        word.copy_from_slice(&value.to_le_bytes());
    }
}

/// Word `index` of `block`.
fn word(block: &[u8], index: usize) -> u64 {
    block
        .as_chunks::<8>()
        .0
        .get(index)
        .map_or(0, |bytes| u64::from_le_bytes(*bytes))
}

/// The version `block` holds, or what it is instead.
fn judge(block: &[u8], seed: u64, file: u64, at: u64) -> Result<u64, String> {
    if block.iter().all(|&byte| byte == 0) {
        return Ok(0);
    }
    let version = word(block, 3);
    let mut want = vec![0; block.len()];
    fill(&mut want, seed, file, at, version);
    if want == block {
        return Ok(version);
    }
    let (its_file, its_at) = (word(block, 1), word(block, 2));
    fill(&mut want, seed, its_file, its_at, version);
    if want == block {
        return Err(format!(
            "MISPLACED: it is file {its_file} block {its_at} version {version}"
        ));
    }
    let differ = want.iter().zip(block).filter(|(a, b)| a != b).count();
    Err(format!(
        "CORRUPT: header {:#x} {its_file} {its_at} {version}, {differ} bytes differ from it",
        word(block, 0)
    ))
}

/// How a file is written.
#[derive(Debug, Clone, Copy)]
struct Shape {
    file: u64,
    units: u64,
    unit_blocks: u64,
    seed: u64,
}

impl Shape {
    /// The unit write `version` (from 1) covers: each once in order, then in order again for a
    /// sequential file and anywhere for a random one.
    fn unit(&self, version: u64) -> u64 {
        let turn = version.saturating_sub(1);
        if turn < self.units || self.unit_blocks > 1 {
            turn % self.units
        } else {
            mix(self.seed ^ mix(self.file ^ mix(version))) % self.units
        }
    }

    fn name(&self) -> String {
        let kind = if self.unit_blocks > 1 { "seq" } else { "rnd" };
        format!("{kind}{}", self.file)
    }
}

/// A file with one writer.
struct Written {
    shape: Shape,
    file: File,
    /// The version each block holds.
    holds: Vec<u64>,
    /// The version each held at the last `fsync` that returned, or when the file was opened.
    safe: Vec<u64>,
    /// This boot's first write, and the last made.
    first: u64,
    last: u64,
    buffer: Vec<u8>,
    /// Set when a write failed for good: nothing more is written or promised.
    stopped: bool,
}

impl Written {
    /// Open the file and read all of it: what the last boots promised must be there.
    fn open(shape: Shape, promised: &[(u64, u64)], tally: &Tally) -> std::io::Result<Written> {
        let path = format!("{ROOT}/{}", shape.name());
        if !promised.is_empty() && std::fs::metadata(&path).is_err() {
            tally.wrong(&format!("{path}: LOST: promised, and not there"));
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)?;
        let blocks = shape.units * shape.unit_blocks;
        let mut written = Written {
            shape,
            file,
            holds: vec![0; usize::try_from(blocks).unwrap_or(0)],
            safe: Vec::new(),
            first: 1,
            last: 0,
            buffer: vec![0; SEQ_BLOCKS as usize * BLOCK],
            stopped: false,
        };
        let mut owed = vec![0_u64; usize::try_from(shape.units).unwrap_or(0)];
        for &(first, last) in promised {
            for version in first..=last {
                if let Some(unit) = owed.get_mut(shape.unit(version) as usize) {
                    *unit = (*unit).max(version);
                }
            }
            written.last = written.last.max(last);
        }
        let end = written.file.metadata()?.len() / BLOCK as u64;
        let mut at = 0;
        while at < blocks {
            let count = SEQ_BLOCKS.min(blocks - at);
            // Past the end there is nothing to read, and what was owed there is lost.
            let there = count.min(end.saturating_sub(at));
            written.look(at, there, tally, |at, found| {
                let owed = owed.get((at / shape.unit_blocks) as usize).copied();
                (found < owed.unwrap_or(0)).then(|| {
                    format!(
                        "STALE: version {found}, promised {}",
                        owed.unwrap_or_default()
                    )
                })
            });
            for lost in at + there..at + count {
                let owed = owed.get((lost / shape.unit_blocks) as usize).copied();
                if owed.is_some_and(|owed| owed > 0) {
                    tally.wrong(&format!("{path} block {lost}: LOST: past the file's end"));
                }
            }
            at += count;
        }
        let newest = written.holds.iter().filter(|&&version| version != UNKNOWN);
        written.last = written.last.max(newest.max().copied().unwrap_or(0));
        written.first = written.last + 1;
        written.safe.clone_from(&written.holds);
        Ok(written)
    }

    /// Read `count` blocks at `at`, trying a refused read again a block at a time. Each block's
    /// version is recorded, and `complain` says what is wrong with it, if anything.
    fn look(
        &mut self,
        at: u64,
        count: u64,
        tally: &Tally,
        complain: impl Fn(u64, u64) -> Option<String>,
    ) {
        let length = count as usize * BLOCK;
        let mut buffer = std::mem::take(&mut self.buffer);
        let whole = buffer
            .get_mut(..length)
            .map(|bytes| self.file.read_exact_at(bytes, at * BLOCK as u64));
        let refused = matches!(whole, Some(Err(_)));
        if refused {
            add(&tally.read_errors, 1);
        }
        for (index, block) in buffer
            .as_chunks_mut::<BLOCK>()
            .0
            .iter_mut()
            .take(count as usize)
            .enumerate()
        {
            let at = at + index as u64;
            let mut given = !refused;
            for _ in 0..4 {
                if given {
                    break;
                }
                given = self.file.read_exact_at(block, at * BLOCK as u64).is_ok();
            }
            let Some(holds) = self.holds.get_mut(at as usize) else {
                continue;
            };
            if !given {
                add(&tally.refused, 1);
                *holds = UNKNOWN;
                continue;
            }
            let name = self.shape.name();
            match judge(block, self.shape.seed, self.shape.file, at) {
                Err(what) => {
                    tally.wrong(&format!("{name} block {at}: {what}"));
                    *holds = UNKNOWN;
                }
                Ok(found) => {
                    if let Some(what) = complain(at, found) {
                        tally.wrong(&format!("{name} block {at}: {what}"));
                    }
                    *holds = found;
                }
            }
        }
        tally.moved(&tally.read, length);
        self.buffer = buffer;
    }

    /// Read unit `unit`, which must hold exactly what was last written there.
    fn read(&mut self, unit: u64, tally: &Tally) {
        let at = unit * self.shape.unit_blocks;
        let held: Vec<u64> = self
            .holds
            .iter()
            .skip(at as usize)
            .take(self.shape.unit_blocks as usize)
            .copied()
            .collect();
        let safe = std::mem::take(&mut self.safe);
        self.look(at, self.shape.unit_blocks, tally, |block, found| {
            let want = held.get((block - at) as usize).copied().unwrap_or(UNKNOWN);
            // A version never known asks nothing.
            let safe = safe.get(block as usize).copied().unwrap_or(0) % UNKNOWN;
            let right =
                want == found || want == UNKNOWN || (safe..=want).contains(&found) && rolled_back();
            (!right).then(|| {
                format!("STALE: version {found}, and {want} was written here, {safe} synced")
            })
        });
        self.safe = safe;
    }

    /// The next write.
    fn write(&mut self, tally: &Tally) {
        if self.stopped {
            std::thread::sleep(Duration::from_millis(5));
            return;
        }
        let version = self.last + 1;
        let at = self.shape.unit(version) * self.shape.unit_blocks;
        let length = self.shape.unit_blocks as usize * BLOCK;
        for (index, block) in self
            .buffer
            .as_chunks_mut::<BLOCK>()
            .0
            .iter_mut()
            .take(self.shape.unit_blocks as usize)
            .enumerate()
        {
            let at = at + index as u64;
            fill(block, self.shape.seed, self.shape.file, at, version);
        }
        let bytes = self.buffer.get(..length).unwrap_or_default();
        let mut tries = 0;
        let made = loop {
            match self.file.write_all_at(bytes, at * BLOCK as u64) {
                Ok(()) => break true,
                Err(error) => {
                    if tries == 0 {
                        say(&format!("note: write {} {error}", self.shape.name()));
                    }
                    add(&tally.write_errors, 1);
                    tries += 1;
                    if tries == 100 {
                        break false;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        };
        for holds in self
            .holds
            .iter_mut()
            .skip(at as usize)
            .take(self.shape.unit_blocks as usize)
        {
            *holds = if made { version } else { UNKNOWN };
        }
        if made {
            self.last = version;
            tally.moved(&tally.written, length);
        } else {
            say(&format!("note: {} takes no more writes", self.shape.name()));
            self.stopped = true;
        }
    }

    /// `fsync`, and the promise if it says so.
    fn sync(&mut self, tally: &Tally) {
        if self.stopped || self.last < self.first {
            return;
        }
        match self.file.sync_all() {
            Ok(()) => {
                self.safe.clone_from(&self.holds);
                say(&format!(
                    "P {} {} {} {}",
                    self.shape.name(),
                    self.first,
                    self.last,
                    self.last
                ));
            }
            Err(error) => {
                if tally.sync_errors.fetch_add(1, Ordering::Relaxed) < 10 {
                    say(&format!("note: fsync {} {error}", self.shape.name()));
                }
            }
        }
    }
}

/// The small files: made under another name, cut to length, synced and renamed over the slot's
/// last one, and now and then deleted.
struct Names {
    seed: u64,
    /// The generation each slot's file is, 0 when it has none.
    slots: Vec<u64>,
    /// The generation promised of each, 0 when it may be gone.
    safe: Vec<u64>,
    next: u64,
}

impl Names {
    /// A generation's length: up to 64 KiB, and not whole blocks.
    fn length(&self, slot: u64, generation: u64) -> usize {
        (mix(self.seed ^ mix(slot ^ mix(generation))) % 65_536) as usize + 32
    }

    /// The generation the slot's file holds, 0 when there is none, or what is wrong with it.
    fn look(&self, slot: u64) -> Result<u64, String> {
        let path = format!("{ROOT}/n{slot}");
        let mut last = String::new();
        for _ in 0..5 {
            match std::fs::read(&path) {
                Ok(bytes) => {
                    let generation = word(&bytes, 3);
                    let mut want = vec![0; self.length(slot, generation).next_multiple_of(BLOCK)];
                    for (at, block) in want.as_chunks_mut::<BLOCK>().0.iter_mut().enumerate() {
                        fill(block, self.seed, SLOT_FILE + slot, at as u64, generation);
                    }
                    want.truncate(self.length(slot, generation));
                    if want == bytes {
                        return Ok(generation);
                    }
                    return Err(format!(
                        "n{slot}: CORRUPT: {} bytes, header generation {generation}",
                        bytes.len()
                    ));
                }
                Err(error) if error.kind() == ErrorKind::NotFound => return Ok(0),
                Err(error) => last = error.to_string(),
            }
        }
        Err(format!("refused {last}"))
    }

    /// Read every slot: `promised` holds the generation each must be at least.
    fn open(seed: u64, promised: &BTreeMap<u64, u64>, tally: &Tally) -> Names {
        let mut names = Names {
            seed,
            slots: vec![0; SLOTS as usize],
            safe: (0..SLOTS)
                .map(|slot| promised.get(&slot).copied().unwrap_or(0))
                .collect(),
            next: 1,
        };
        for slot in 0..SLOTS {
            let owed = promised.get(&slot).copied().unwrap_or(0);
            let found = match names.look(slot) {
                Ok(found) if found < owed => {
                    tally.wrong(&format!("n{slot}: generation {found}, promised {owed}"));
                    found
                }
                Ok(found) => found,
                Err(what) if what.starts_with("refused") => {
                    add(&tally.refused, 1);
                    UNKNOWN
                }
                Err(what) => {
                    tally.wrong(&what);
                    UNKNOWN
                }
            };
            if let Some(held) = names.slots.get_mut(slot as usize) {
                *held = found;
            }
            if found != UNKNOWN {
                names.next = names.next.max(found + 1);
            }
            names.next = names.next.max(owed + 1);
        }
        names
    }

    /// One change to a slot, and a look at another.
    fn step(&mut self, tally: &Tally) {
        let generation = self.next;
        self.next += 1;
        let slot = mix(self.seed ^ generation) % SLOTS;
        let made = if generation.is_multiple_of(7) {
            self.delete(slot)
        } else {
            self.replace(slot, generation)
        };
        if let Err(error) = made {
            if tally.name_errors.fetch_add(1, Ordering::Relaxed) < 10 {
                say(&format!("note: n{slot} {error}"));
            }
            // Before or after the rename: either file is right.
            if let Some(held) = self.slots.get_mut(slot as usize) {
                *held = UNKNOWN;
            }
        }
        let other = mix(generation) % SLOTS;
        let held = self.slots.get(other as usize).copied().unwrap_or(UNKNOWN);
        let safe = self.safe.get(other as usize).copied().unwrap_or(0);
        match self.look(other) {
            // Rolled back, a name is the last commit's or, still cached, the one made since.
            Ok(found)
                if held != UNKNOWN
                    && found != held
                    && !((safe..self.next).contains(&found) && rolled_back()) =>
            {
                tally.wrong(&format!(
                    "n{other}: generation {found}, and {held} was made"
                ));
            }
            Err(what) if !what.starts_with("refused") => tally.wrong(&what),
            Err(_) => add(&tally.refused, 1),
            Ok(_) => {}
        }
    }

    fn delete(&mut self, slot: u64) -> std::io::Result<()> {
        // Nothing is promised of the slot from here.
        say(&format!("D {slot} {slot}"));
        if let Some(safe) = self.safe.get_mut(slot as usize) {
            *safe = 0;
        }
        match std::fs::remove_file(format!("{ROOT}/n{slot}")) {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        if let Some(held) = self.slots.get_mut(slot as usize) {
            *held = 0;
        }
        Ok(())
    }

    fn replace(&mut self, slot: u64, generation: u64) -> std::io::Result<()> {
        let made = format!("{ROOT}/new{slot}");
        let length = self.length(slot, generation);
        let mut bytes = vec![0; length.next_multiple_of(BLOCK) + BLOCK];
        for (at, block) in bytes.as_chunks_mut::<BLOCK>().0.iter_mut().enumerate() {
            fill(block, self.seed, SLOT_FILE + slot, at as u64, generation);
        }
        let mut file = File::create(&made)?;
        file.write_all(&bytes)?;
        file.set_len(length as u64)?;
        file.sync_all()?;
        std::fs::rename(&made, format!("{ROOT}/n{slot}"))?;
        if let Some(held) = self.slots.get_mut(slot as usize) {
            *held = generation;
        }
        File::open(ROOT)?.sync_all()?;
        if let Some(safe) = self.safe.get_mut(slot as usize) {
            *safe = generation;
        }
        say(&format!("N {slot} {generation} {generation}"));
        Ok(())
    }
}

/// What a phase does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    SeqWrite,
    SeqRead,
    RndWrite,
    RndRead,
    Mixed,
}

/// The phases in their order, as the report names them.
const PHASES: [(Phase, &str); 5] = [
    (Phase::SeqWrite, "seq1M-write"),
    (Phase::SeqRead, "seq1M-read"),
    (Phase::RndWrite, "rnd4K-write"),
    (Phase::RndRead, "rnd4K-read"),
    (Phase::Mixed, "mixed"),
];

/// Work at `phase` on one thread's files until `until`.
fn work(
    phase: Phase,
    seq: &mut Written,
    rnd: &mut Written,
    until: Instant,
    state: &mut u64,
    tally: &Tally,
) {
    let mut turn = 0_u64;
    while Instant::now() < until {
        turn += 1;
        *state = mix(*state);
        let doing = match phase {
            Phase::Mixed => match *state % 100 {
                0..=34 => Phase::RndRead,
                35..=79 => Phase::RndWrite,
                80..=89 => Phase::SeqRead,
                _ => Phase::SeqWrite,
            },
            one => one,
        };
        let anywhere = *state >> 8;
        match doing {
            Phase::SeqWrite | Phase::Mixed => {
                seq.write(tally);
                if turn.is_multiple_of(8) {
                    seq.sync(tally);
                }
            }
            Phase::SeqRead if phase == Phase::Mixed => seq.read(anywhere % SEQ_UNITS, tally),
            Phase::SeqRead => seq.read(turn % SEQ_UNITS, tally),
            Phase::RndWrite => {
                rnd.write(tally);
                if turn.is_multiple_of(32) {
                    rnd.sync(tally);
                }
            }
            Phase::RndRead => rnd.read(anywhere % RND_UNITS, tally),
        }
    }
    if matches!(phase, Phase::SeqWrite | Phase::Mixed) {
        seq.sync(tally);
    }
    if matches!(phase, Phase::RndWrite | Phase::Mixed) {
        rnd.sync(tally);
    }
}

/// What the host asked for.
#[derive(Debug, Default)]
struct Asked {
    seed: u64,
    secs: u64,
    verify: bool,
    files: BTreeMap<String, Vec<(u64, u64)>>,
    slots: BTreeMap<u64, u64>,
}

/// Read the argument.
fn asked(text: &str) -> Option<Asked> {
    let mut asked = Asked::default();
    for item in text.split_whitespace() {
        let (key, value) = item.split_once('=')?;
        if key == "seed" {
            asked.seed = value.parse().ok()?;
        } else if key == "secs" {
            asked.secs = value.parse().ok()?;
        } else if key == "mode" {
            asked.verify = value == "verify";
        } else if let Some(slot) = key.strip_prefix('n') {
            let _ = asked.slots.insert(slot.parse().ok()?, value.parse().ok()?);
        } else {
            let mut ranges = Vec::new();
            for range in value.split(',') {
                let (first, last) = range.split_once('-')?;
                ranges.push((first.parse().ok()?, last.parse().ok()?));
            }
            let _ = asked.files.insert(key.to_owned(), ranges);
        }
    }
    (asked.secs > 0).then_some(asked)
}

/// Open one of worker `worker`'s files, and check it.
fn open(asked: &Asked, worker: u64, random: bool, tally: &Tally) -> std::io::Result<Written> {
    let shape = Shape {
        file: worker * 2 + u64::from(random),
        units: if random { RND_UNITS } else { SEQ_UNITS },
        unit_blocks: if random { 1 } else { SEQ_BLOCKS },
        seed: asked.seed,
    };
    let promised = asked.files.get(&shape.name());
    Written::open(shape, promised.map_or(&[], Vec::as_slice), tally)
}

/// One worker: check its files, write what was never written, and go through the phases.
fn worker(asked: &Asked, number: u64, meet: &Barrier, tally: &Tally) {
    let opened = open(asked, number, false, tally)
        .and_then(|seq| Ok((seq, open(asked, number, true, tally)?)));
    let (mut seq, mut rnd) = match opened {
        Ok(files) => files,
        Err(error) => {
            tally.wrong(&format!("worker {number} cannot open its files: {error}"));
            // The others wait at every meeting for this one.
            for _ in 0..meetings(asked) {
                let _ = meet.wait();
            }
            return;
        }
    };
    let _ = meet.wait();
    let _ = meet.wait();
    if asked.verify {
        return;
    }
    while seq.last < SEQ_UNITS && !seq.stopped {
        seq.write(tally);
    }
    seq.sync(tally);
    while rnd.last < RND_UNITS && !rnd.stopped {
        rnd.write(tally);
    }
    rnd.sync(tally);
    let _ = meet.wait();
    let mut state = mix(asked.seed ^ mix(number ^ seq.last));
    for (phase, _) in PHASES {
        let _ = meet.wait();
        let until = Instant::now() + Duration::from_secs(asked.secs);
        work(phase, &mut seq, &mut rnd, until, &mut state, tally);
        let _ = meet.wait();
    }
    // Until the power goes.
    loop {
        let until = Instant::now() + Duration::from_secs(asked.secs);
        work(Phase::Mixed, &mut seq, &mut rnd, until, &mut state, tally);
    }
}

/// How often the threads meet.
fn meetings(asked: &Asked) -> usize {
    if asked.verify {
        2
    } else {
        3 + 2 * PHASES.len()
    }
}

/// The errors so far, in one line.
fn errors(tally: &Tally) -> String {
    let count = |counter: &AtomicU64| counter.load(Ordering::Relaxed);
    format!(
        "wrong {} refused {} errors read {} write {} fsync {} names {}",
        count(&tally.wrong),
        count(&tally.refused),
        count(&tally.read_errors),
        count(&tally.write_errors),
        count(&tally.sync_errors),
        count(&tally.name_errors)
    )
}

/// The whole of it.
fn run(asked: Asked) -> std::io::Result<()> {
    std::fs::create_dir_all(ROOT)?;
    let asked = Arc::new(asked);
    let tally = Arc::new(Tally::default());
    let meet = Arc::new(Barrier::new(WORKERS as usize + 1));
    let started = Instant::now();
    for number in 0..WORKERS {
        let (asked, tally, meet) = (asked.clone(), tally.clone(), meet.clone());
        let _ = std::thread::Builder::new()
            .name(format!("stress{number}"))
            .spawn(move || worker(&asked, number, &meet, &tally))?;
    }
    let _ = meet.wait();
    let mut names = Names::open(asked.seed, &asked.slots, &tally);
    let [read, _] = &tally.read;
    say(&format!(
        "V {} KiB read in {} ms, {}",
        read.load(Ordering::Relaxed) / 1024,
        started.elapsed().as_millis(),
        errors(&tally)
    ));
    let _ = meet.wait();
    if asked.verify {
        say("verified");
        return Ok(());
    }
    let _ = meet.wait();
    say("run");
    // The host arms its faults at that line.
    std::thread::sleep(Duration::from_millis(200));
    for (phase, name) in PHASES {
        for counter in tally.read.iter().chain(&tally.written) {
            counter.store(0, Ordering::Relaxed);
        }
        let _ = meet.wait();
        let started = Instant::now();
        while phase == Phase::Mixed && started.elapsed() < Duration::from_secs(asked.secs) {
            names.step(&tally);
        }
        let _ = meet.wait();
        let took = started.elapsed().as_micros();
        let ([read, reads], [written, writes]) = (&tally.read, &tally.written);
        say(&format!(
            "R {name} us {took} read {} {} written {} {}",
            read.load(Ordering::Relaxed),
            reads.load(Ordering::Relaxed),
            written.load(Ordering::Relaxed),
            writes.load(Ordering::Relaxed)
        ));
    }
    say(&format!("E {}", errors(&tally)));
    say("phases done");
    let mut said = Instant::now();
    loop {
        names.step(&tally);
        if said.elapsed() > Duration::from_secs(1) {
            said = Instant::now();
            say(&format!("E {}", errors(&tally)));
        }
    }
}

fn main() -> ExitCode {
    say("started");
    let argument = std::env::args().next_back().unwrap_or_default();
    let done = match asked(&argument) {
        Some(asked) => run(asked).map_err(|error| error.to_string()),
        None => Err(format!("the argument {argument:?} is not understood")),
    };
    if let Err(what) = done {
        say(&format!("FAILED {what}"));
    }
    // Held here: init ending ends the machine, and the host ends it.
    loop {
        std::thread::sleep(Duration::from_secs(60));
    }
}
