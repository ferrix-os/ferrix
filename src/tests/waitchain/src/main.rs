//! `waitchain-test`: programs that are deadlocked beside ones that only look
//! it, and what `waitchain`'s library says of each, from `/proc` as it is
//! (`docs/WAIT-CHAIN.md`).
//!
//! It starts them all, looks once, as `waitchain` does, and then goes through
//! the steps:
//!
//! * **locks**: two threads that each hold the lock the other wants, and the
//!   first thread joining one: stuck, all three.
//! * **pipes**: two processes that each read what the other is to write:
//!   stuck, each naming both.
//! * **parent**: a process waiting for the one with the locks: stuck, naming
//!   that one and not itself, since ending itself would free nobody.
//! * **idle**: a thread parked on a condition, beside one that sleeps and
//!   could notify it: waiting.
//! * **turns**: two processes that pass a byte to and fro, each nearly always
//!   blocked on the other: never stuck.
//! * **chain**: a process reading from one that waits for a child that
//!   computes: waiting, and the child named as what it hangs on.
//!
//! It prints a line a step and `waitchain: all ok`, and exits 0, or the step
//! that failed and 1. It runs on Linux as it does on Ferrix, as the first
//! process of a pid namespace or as root, who may see who holds a pipe.

use std::path::Path;
use std::process::ExitCode;
use std::sync::{Arc, Barrier, Condvar, Mutex};
use std::thread;
use std::time::Duration;

use waitchain::judge::{Judgement, Verdict};
use waitchain::read::Proc;
use waitchain::show;

/// What a step finds wrong.
type Step = Result<(), String>;

/// How long the programs are given to get where they wait.
const SETTLE: Duration = Duration::from_millis(500);

/// How long the look takes, as `waitchain`'s own.
const SPAN: Duration = Duration::from_secs(1);

/// A pipe: the end to read, and the end to write.
#[derive(Debug, Clone, Copy)]
struct Pipe {
    read: i32,
    write: i32,
}

impl Pipe {
    fn new() -> Result<Self, String> {
        let mut ends = [0_i32; 2];
        // SAFETY: `ends` is two writable descriptors' worth.
        if unsafe { libc::pipe(ends.as_mut_ptr()) } != 0 {
            return Err(format!("pipe: {}", std::io::Error::last_os_error()));
        }
        let [read, write] = ends;
        Ok(Self { read, write })
    }

    fn close(self) {
        close(self.read);
        close(self.write);
    }
}

/// Close `fd`, which the caller uses no more.
fn close(fd: i32) {
    // SAFETY: closing a descriptor touches no memory.
    let _ = unsafe { libc::close(fd) };
}

/// Read a byte of `fd`; false at its end.
fn take(fd: i32) -> bool {
    let mut byte = [0_u8; 1];
    // SAFETY: `byte` is writable for its length.
    unsafe { libc::read(fd, byte.as_mut_ptr().cast(), 1) == 1 }
}

/// Write a byte to `fd`.
fn give(fd: i32) -> bool {
    // SAFETY: the byte is readable.
    unsafe { libc::write(fd, [0_u8].as_ptr().cast(), 1) == 1 }
}

/// Wait for process `pid` to end.
fn wait(pid: i32) {
    // SAFETY: no status is asked for.
    let _ = unsafe { libc::waitpid(pid, std::ptr::null_mut(), 0) };
}

/// A process that does `work` and ends.
fn start(work: impl FnOnce()) -> Result<i32, String> {
    // SAFETY: this program has one thread whenever it calls this, so the child
    // finds every lock free.
    match unsafe { libc::fork() } {
        0 => {
            work();
            // SAFETY: ends the child, whose work is done.
            unsafe { libc::_exit(0) }
        }
        pid if pid > 0 => Ok(pid),
        _ => Err(format!("fork: {}", std::io::Error::last_os_error())),
    }
}

/// Two threads that each hold what the other wants.
fn locks() {
    let held = Arc::new((Mutex::new(()), Mutex::new(())));
    let both = Arc::new(Barrier::new(2));
    let threads: Vec<_> = [false, true]
        .into_iter()
        .map(|swap| {
            let (held, both) = (Arc::clone(&held), Arc::clone(&both));
            thread::spawn(move || {
                let (one, other) = if swap {
                    (&held.1, &held.0)
                } else {
                    (&held.0, &held.1)
                };
                let first = one.lock();
                let _ = both.wait();
                let second = other.lock();
                drop((first, second));
            })
        })
        .collect();
    if cfg!(feature = "negative-free") {
        let _ = thread::spawn(sleep_for_ever);
    }
    for thread in threads {
        let _ = thread.join();
    }
}

fn sleep_for_ever() {
    loop {
        thread::sleep(Duration::from_secs(60));
    }
}

/// A worker with nothing to do, beside a thread that could give it some.
fn idle() {
    let ready = Arc::new((Mutex::new(false), Condvar::new()));
    let of_worker = Arc::clone(&ready);
    let _ = thread::spawn(move || {
        let (ready, told) = &*of_worker;
        if let Ok(guard) = ready.lock() {
            drop(told.wait_while(guard, |ready| !*ready));
        }
    });
    sleep_for_ever();
}

/// Compute, until ended.
fn compute() {
    let mut sum = 0_u64;
    loop {
        sum = std::hint::black_box(sum.wrapping_mul(31).wrapping_add(1));
    }
}

/// The programs looked at, by process id.
#[derive(Debug)]
struct Cast {
    locks: i32,
    parent: i32,
    pipes: [i32; 2],
    idle: i32,
    turns: [i32; 2],
    reader: i32,
}

/// Two processes, each reading `pipes`' one and then writing its other; with
/// `first`, the first writes before it reads, and they never wait for long.
fn pair(first: bool, keep: bool) -> Result<[i32; 2], String> {
    let (there, back) = (Pipe::new()?, Pipe::new()?);
    let one = start(|| {
        close(there.write);
        close(back.read);
        if first {
            let _ = give(back.write);
        }
        while take(there.read) && give(back.write) {}
    })?;
    let other = start(|| {
        close(back.write);
        close(there.read);
        while take(back.read) && give(there.write) {}
    })?;
    if !keep {
        there.close();
        back.close();
    }
    Ok([one, other])
}

/// Start every program.
fn cast() -> Result<Cast, String> {
    let told = Pipe::new()?;
    let parent = start(|| {
        close(told.read);
        if let Ok(child) = start(|| {
            close(told.write);
            locks();
        }) {
            let _ = child
                .to_ne_bytes()
                .iter()
                .all(|byte| write_byte(told.write, *byte));
            close(told.write);
            wait(child);
        }
    })?;
    close(told.write);
    let mut number = [0_u8; 4];
    for byte in &mut number {
        *byte = read_byte(told.read).ok_or("the parent named no child")?;
    }
    close(told.read);

    let pipes = pair(false, cfg!(feature = "negative-held"))?;
    let turns = pair(true, false)?;
    let idle = start(idle)?;
    let data = Pipe::new()?;
    let writer = start(|| {
        close(data.read);
        if let Ok(child) = start(|| {
            close(data.write);
            compute();
        }) {
            wait(child);
        }
    })?;
    let _ = writer;
    let reader = start(|| {
        close(data.write);
        let _ = take(data.read);
    })?;
    data.close();
    Ok(Cast {
        locks: i32::from_ne_bytes(number),
        parent,
        pipes,
        idle,
        turns,
        reader,
    })
}

/// Write `byte` to `fd`.
fn write_byte(fd: i32, byte: u8) -> bool {
    // SAFETY: the byte is readable.
    unsafe { libc::write(fd, [byte].as_ptr().cast(), 1) == 1 }
}

/// Read a byte of `fd`.
fn read_byte(fd: i32) -> Option<u8> {
    let mut byte = [0_u8; 1];
    // SAFETY: `byte` is writable for its length.
    let read = unsafe { libc::read(fd, byte.as_mut_ptr().cast(), 1) };
    let [byte] = byte;
    (read == 1).then_some(byte)
}

/// What is said of a process, and what was to be.
struct Seen<'a> {
    judgement: &'a Judgement<'a>,
}

impl Seen<'_> {
    fn verdict(&self, pid: i32) -> Result<Verdict, String> {
        self.judgement
            .verdict(pid.cast_unsigned())
            .ok_or_else(|| format!("{pid} has ended"))
    }

    /// The report on `pid`, on one line.
    fn told(&self, pid: i32) -> String {
        show::process(self.judgement, pid.cast_unsigned())
            .unwrap_or_default()
            .replace('\n', " |")
    }

    /// `pid` is stuck in all its `threads`, by exactly `knot`.
    fn stuck(&self, pid: i32, threads: usize, knot: &[i32]) -> Step {
        let mut knot: Vec<u32> = knot.iter().map(|pid| pid.cast_unsigned()).collect();
        knot.sort_unstable();
        match self.verdict(pid)? {
            Verdict::Stuck {
                threads: found,
                entirely: true,
                knot: of,
            } if found.len() == threads && of == knot => Ok(()),
            _ => Err(format!(
                "not stuck in {threads} threads by {knot:?}: {}",
                self.told(pid)
            )),
        }
    }

    /// `pid` is not stuck.
    fn free(&self, pid: i32) -> Step {
        match self.verdict(pid)? {
            Verdict::Stuck { .. } => Err(format!("taken for stuck: {}", self.told(pid))),
            _ => Ok(()),
        }
    }

    /// `pid` waits, and hangs on a thread that works, `length` waits away.
    fn hangs_on_work(&self, pid: i32, length: usize) -> Step {
        let Verdict::Waiting { chain } = self.verdict(pid)? else {
            return Err(format!("not waiting: {}", self.told(pid)));
        };
        let works = chain.last().map_or(0, |&tid| self.judgement.percent(tid));
        if chain.len() == length + 1 && works > 0 {
            return Ok(());
        }
        Err(format!(
            "its chain {chain:?} ends at {works} %: {}",
            self.told(pid)
        ))
    }
}

/// The steps, in order, over what one look found.
fn steps(cast: &Cast, seen: &Seen<'_>) -> Result<(), (&'static str, String)> {
    let [left, right] = cast.pipes;
    let [here, there] = cast.turns;
    let steps = [
        ("locks", seen.stuck(cast.locks, 3, &[cast.locks])),
        (
            "pipes",
            seen.stuck(left, 1, &[left, right])
                .and_then(|()| seen.stuck(right, 1, &[left, right])),
        ),
        ("parent", seen.stuck(cast.parent, 1, &[cast.locks])),
        ("idle", seen.free(cast.idle)),
        ("turns", seen.free(here).and_then(|()| seen.free(there))),
        ("chain", seen.hangs_on_work(cast.reader, 2)),
    ];
    for (name, step) in steps {
        step.map_err(|wrong| (name, wrong))?;
        println!("waitchain: {name} ok");
    }
    Ok(())
}

/// Start the programs, look, and go through the steps.
fn run() -> Result<(), (&'static str, String)> {
    let cast = cast().map_err(|wrong| ("start", wrong))?;
    thread::sleep(SETTLE);
    let looks = Proc::open(Path::new("/proc"))
        .and_then(|proc| proc.observe(SPAN))
        .map_err(|error| ("look", format!("/proc: {error}")))?;
    let judgement = Judgement::new(&looks).ok_or(("look", "too few looks".to_owned()))?;
    for pid in judgement.pids() {
        if let Some(text) = show::process(&judgement, pid) {
            print!("{text}");
        }
    }
    let seen = Seen {
        judgement: &judgement,
    };
    steps(&cast, &seen)
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => {
            println!("waitchain: all ok");
            ExitCode::SUCCESS
        }
        Err((step, wrong)) => {
            println!("waitchain: FAILED {step}: {wrong}");
            ExitCode::FAILURE
        }
    }
}
