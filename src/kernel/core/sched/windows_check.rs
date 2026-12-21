//! The boot check of `schedule=windows` (`docs/microkernel/K9.md` §4, ledger 7460): the frame's
//! refusals through the bodies the boot authority calls, a job's partition, and on one held
//! processor a check's own frame, whose threads' stamps show each runs only in its own window,
//! the processor idles in a gap, a higher level runs first, equals take turns, and a wake into
//! another partition's window kicks nothing. After the boot's seal, [`after_seal`] reads every
//! refusal a sealed frame owes.

use alloc::sync::Arc;
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use ferrix_sched::CpuSet;
use ferrix_sched_windows::frame::{Refusal, Window};
use ferrix_sched_windows::stall::{Attempt, Pick, late_run};

use super::windows::{self, Plan, Refused};
use super::{Task, queue_of, spawn_on, wait_until_gone};
use crate::object::job;

const MS: u64 = 1_000_000;
const US: u64 = 1_000;
/// The check's major frame.
const MAJOR: u64 = 10 * MS;
/// The worst overrun x86-64 allows: from a window's end to the pick that ended it, judged where
/// the timer is honest (KVM and TCG alike, ledger 7540 WX.4, 7549 WY.12). Never the samples'
/// test: those are judged against the pick itself (WX.3). On AArch64 the overrun is printed and
/// not judged: every AArch64 gate today is TCG, whose window-end interrupt arrives up to tens of
/// milliseconds late at gate load, and `-icount` is no instrument for it (a single-threaded
/// round robin skews the arm by 18-21 ms, WX.5). BACKLOG owes the judged form on an honest Arm
/// timer, and the cfg goes then (WY.11).
const SLACK: u64 = 500 * US;
/// What a boot that measured a stall prints, its time not judged (ledger 10800 W4, 10823 D5):
/// under KVM xtask reads it as no passed row.
const TIME_NOT_JUDGED: &str = "windows  time NOT JUDGED";
/// How long each spinner runs, in wall time.
const RUN: u64 = 60 * MS;
/// How far ahead of its install the check's frame begins: the threads are woken before it, in
/// the frame's lead, where no partition's window is open and the held processor idles, so each
/// wake is one into another partition's window that would have kicked (L.sched.164), every run.
/// 100 ms is ten frames of idle.
const LEAD: u64 = 100 * MS;

/// The check's own frame, never the boot's, and its scratch frame for the refusals: statics,
/// since a frame is too large for a kernel stack.
static CHECK: Plan = Plan::new();
static SCRATCH: Plan = Plan::new();

/// The threads: A and C in partition 2, A above C; D and E equals in 3; F sleeps in 3.
const THREADS: usize = 5;
const NAMES: [&str; THREADS] = ["win-a", "win-c", "win-d", "win-e", "win-f"];
const PARTITION: [u8; THREADS] = [2, 2, 3, 3, 3];
const NICE: [i32; THREADS] = [-10, 10, 0, 0, 0];
/// Each one's window, offset and end in the major frame.
const fn window_of(partition: u8) -> (u64, u64) {
    if partition == 2 {
        (MS, 3 * MS)
    } else {
        (3 * MS, 6 * MS)
    }
}
/// The ends of the held processor's rows in the major frame: 0 to 1 ms, 2 to 3, 3 to 6, and the
/// gap to the frame's end (`frame_on`).
const ENDS: [u64; 4] = [MS, 3 * MS, 6 * MS, MAJOR];

/// The frames a thread's samples are kept for: a spinner runs [`RUN`] of wall time from its first
/// pick, in the frame's first window of its partition, so it samples in at most `RUN / MAJOR + 1`
/// frames (7) and the sleeper's 40 sleeps of 0.7 ms one per window in as many; 64 is room for a
/// late end. A sample past it fails by name (WY.8).
const FRAMES: usize = 64;
/// The window ends the held processor logs with the pick that ended each: at most three a frame
/// (partitions 0, 2 and 3; nothing runs in the gap) over the spinners' at most `3 * RUN` (18
/// frames), the kick case's 20 tries of up to two frames (40) and the waits between: 3 * 64. A
/// full log fails by name, and never passes (WY.8).
const LOG: usize = 3 * FRAMES;

static EPOCH: AtomicU64 = AtomicU64::new(0);
static INSIDE: [AtomicU64; THREADS] = [const { AtomicU64::new(0) }; THREADS];
static FIRST: [AtomicU64; THREADS] = [const { AtomicU64::new(u64::MAX) }; THREADS];
static LAST: [AtomicU64; THREADS] = [const { AtomicU64::new(0) }; THREADS];
/// Per thread and frame, the first and last sample outside its window, by time: each lies after
/// the end of its window in that frame (WX.3).
static OUT_FIRST: [[AtomicU64; FRAMES]; THREADS] =
    [const { [const { AtomicU64::new(u64::MAX) }; FRAMES] }; THREADS];
static OUT_LAST: [[AtomicU64; FRAMES]; THREADS] =
    [const { [const { AtomicU64::new(0) }; FRAMES] }; THREADS];
/// Samples outside a window with no end of it before them (before its first window), or past
/// [`FRAMES`]: each a failure.
static UNPLACED: AtomicU64 = AtomicU64::new(0);

/// The held processor while the check's frame is installed on it; `usize::MAX` otherwise.
static HELD: AtomicUsize = AtomicUsize::new(usize::MAX);
/// The arms judged on it (WX.1) and those that broke the rule, with the first broken pair.
static ARMS: AtomicU64 = AtomicU64::new(0);
static WRONG_ARMS: AtomicU64 = AtomicU64::new(0);
static WRONG_ASK: AtomicU64 = AtomicU64::new(0);
static WRONG_WANT: AtomicU64 = AtomicU64::new(0);
/// What reached the timer judged apart (WZ.2): the arms whose ask was nearer than the arm's
/// floor, so the floor decided them (K9 §4: their lateness may carry up to `MIN_ARM_NS`), and
/// those asked later than the ask or the floor, with the first such pair.
static FLOORED: AtomicU64 = AtomicU64::new(0);
static WRONG_REQUESTED: AtomicU64 = AtomicU64::new(0);
static WRONG_REQUESTED_AT: AtomicU64 = AtomicU64::new(0);
static WRONG_REQUESTED_BOUND: AtomicU64 = AtomicU64::new(0);
/// The log of window ends a task ran past on the held processor: (end, pick, requested).
static LOG_END: [AtomicU64; LOG] = [const { AtomicU64::new(0) }; LOG];
static LOG_PICK: [AtomicU64; LOG] = [const { AtomicU64::new(0) }; LOG];
static LOG_REQUESTED: [AtomicU64; LOG] = [const { AtomicU64::new(0) }; LOG];
static LOGGED: AtomicUsize = AtomicUsize::new(0);
static LOG_FULL: AtomicBool = AtomicBool::new(false);

/// The end of the window open at `at` in the check's own frame on the held processor, from the
/// check's constants alone, never the class's: the frame's epoch before it begins.
#[inline]
fn frame_end(at: u64) -> u64 {
    let epoch = EPOCH.load(Ordering::Acquire);
    if at < epoch {
        return epoch;
    }
    let phase = (at - epoch) % MAJOR;
    let start = at - phase;
    start + ENDS.into_iter().find(|&end| phase < end).unwrap_or(MAJOR)
}

#[inline]
fn on_held() -> bool {
    crate::smp::this_cpu().is_some_and(|cpu| cpu.logical == HELD.load(Ordering::Acquire))
}

/// The held processor's picks through one WN.4 attempt, from the wake to the stamp (F-148): what
/// tells a host's stall of the held processor from a run outside the window (`late_run`). A fixed
/// ring, check code only, on the held processor only; a pick past it is counted, and an attempt
/// whose picks to its stamp were not all kept fails, never passes.
const TRACED: usize = 128;
static TRACING: AtomicBool = AtomicBool::new(false);
static TRACE_AT: [AtomicU64; TRACED] = [const { AtomicU64::new(0) }; TRACED];
static TRACE_ASKED: [AtomicU64; TRACED] = [const { AtomicU64::new(0) }; TRACED];
static TRACE_CHOSE: [AtomicBool; TRACED] = [const { AtomicBool::new(false) }; TRACED];
static TRACE_TAKEN: AtomicUsize = AtomicUsize::new(0);
/// The WN.4 thread's task id, `u64::MAX` before it is known.
static TRACE_TASK: AtomicU64 = AtomicU64::new(u64::MAX);

/// One pick into the WN.4 trace, while an attempt waits for its stamp.
fn trace_pick(class: &super::queue::Tier<Arc<Task>>) {
    if !TRACING.load(Ordering::Acquire) {
        return;
    }
    let n = TRACE_TAKEN.fetch_add(1, Ordering::Relaxed);
    let (Some(at), Some(asked), Some(chose)) =
        (TRACE_AT.get(n), TRACE_ASKED.get(n), TRACE_CHOSE.get(n))
    else {
        return;
    };
    at.store(class.now(), Ordering::Relaxed);
    asked.store(crate::timer::requested_here(), Ordering::Relaxed);
    chose.store(
        class
            .current()
            .is_some_and(|task| task.id == TRACE_TASK.load(Ordering::Relaxed)),
        Ordering::Relaxed,
    );
}

/// The traced picks, in order, and whether every pick up to `ran` was kept.
fn traced(ran: u64) -> (alloc::vec::Vec<Pick>, bool) {
    let taken = TRACE_TAKEN.load(Ordering::Acquire);
    let picks: alloc::vec::Vec<Pick> = (0..taken.min(TRACED))
        .map(|n| Pick {
            at: TRACE_AT.get(n).map_or(0, |at| at.load(Ordering::Relaxed)),
            asked: TRACE_ASKED
                .get(n)
                .map_or(0, |asked| asked.load(Ordering::Relaxed)),
            chose: TRACE_CHOSE
                .get(n)
                .is_some_and(|chose| chose.load(Ordering::Relaxed)),
        })
        .collect();
    let kept = taken <= TRACED || picks.last().is_some_and(|last| last.at > ran);
    (picks, kept)
}

/// The traced picks, relative to the epoch: `pick/asked`, `+` where it chose the WN.4 thread.
fn print_traced(epoch: u64, picks: &[Pick]) {
    let mut line = alloc::string::String::new();
    for pick in picks {
        use core::fmt::Write;
        let _ = write!(
            line,
            " {}/{}{}",
            pick.at.saturating_sub(epoch),
            pick.asked.saturating_sub(epoch),
            if pick.chose { "+" } else { "" }
        );
        if line.len() > 150 {
            crate::println!("  windows  WN.4 picks{line}");
            line.clear();
        }
    }
    crate::println!(
        "  windows  WN.4 picks{line} ({} picks, ns from the epoch: pick/asked, + the woken thread)",
        TRACE_TAKEN.load(Ordering::Acquire)
    );
}

fn wrong_arm(ask: u64, want: u64) {
    if WRONG_ARMS.fetch_add(1, Ordering::Relaxed) == 0 {
        WRONG_ASK.store(ask, Ordering::Relaxed);
        WRONG_WANT.store(want, Ordering::Relaxed);
    }
}

/// At every arm on the held processor while the check's frame is on it (WX.1, L.sched.201): the
/// instant the class asks for is its window's end from the check's frame, or a quantum's end
/// before it while an equal of the running task waits, exactly, in nanoseconds on
/// `now_nanos`'s timescale (WY.5); none asked fails. What reaches the timer, the instant handed to
/// `after_from`, is no later than the ask, or than `MIN_ARM_NS` from now where the ask is nearer
/// (WY.1): the arm's own floor. What is left unjudged is the counter write's own skew, which the
/// samples' judge measures as lateness (WX.3). Whether it judged.
pub(crate) fn judge_ask(
    class: &super::queue::Tier<Arc<Task>>,
    ask: Option<u64>,
    handed: Option<u64>,
    now: u64,
) -> bool {
    if !on_held() || class.part().is_none() {
        return false;
    }
    let _ = ARMS.fetch_add(1, Ordering::Relaxed);
    let at = class.now();
    let end = frame_end(at);
    let quantum = class
        .current()
        .filter(|_| class.runnable_now())
        .and_then(|_| class.remaining_ns())
        .map(|left| at.saturating_add(left));
    let want = quantum.map_or(end, |quantum| quantum.min(end));
    let floor = now.saturating_add(super::queue::MIN_ARM_NS);
    if ask != Some(want) || !handed.is_some_and(|handed| handed <= want.max(floor)) {
        wrong_arm(ask.unwrap_or(0), want);
    }
    true
}

/// After a judged arm: the deadline the one-shot was asked for is no later than the ask, or the
/// arm's floor (WY.1), counted apart from the ask's own judge (WZ.2), and the arms the floor
/// decided counted.
pub(crate) fn judge_requested(ask: Option<u64>, now: u64) {
    let requested = crate::timer::requested_here();
    let floor = now.saturating_add(super::queue::MIN_ARM_NS);
    let bound = ask.unwrap_or(0).max(floor);
    if ask.is_some_and(|ask| ask < floor) {
        let _ = FLOORED.fetch_add(1, Ordering::Relaxed);
    }
    if requested > bound && WRONG_REQUESTED.fetch_add(1, Ordering::Relaxed) == 0 {
        WRONG_REQUESTED_AT.store(requested, Ordering::Relaxed);
        WRONG_REQUESTED_BOUND.store(bound, Ordering::Relaxed);
    }
}

/// The held processor's picks in the main case (ledger 10241 T3, 10823 D2), which the decision
/// judges read: per pick (a) the instant the class decided with, (b) the deadline the timer was
/// last asked for, (c) the picked thread's first stamp after it, who was picked, which of the
/// check's threads and which partitions had a task waiting, and the quantum left to the one
/// picked. A fixed ring, no allocation, check code only, on the held processor only; a pick past
/// it is counted, and a full ring fails the order cases (T3), never passes them unjudged. The
/// main case takes 140 to 170 picks in the traced boots (K9 §4).
const PICKS: usize = 512;
static PICK_AT: [AtomicU64; PICKS] = [const { AtomicU64::new(0) }; PICKS];
static PICK_ASKED: [AtomicU64; PICKS] = [const { AtomicU64::new(0) }; PICKS];
static PICK_RAN: [AtomicU64; PICKS] = [const { AtomicU64::new(0) }; PICKS];
/// 0 idle, a check thread's index plus one, or [`OTHER`].
static PICK_WHO: [AtomicU64; PICKS] = [const { AtomicU64::new(0) }; PICKS];
/// Bit `i`: check thread `i` waiting; bit [`WAITING_PARTITION`] + `p`: a task of partition `p`.
static PICK_WAITING: [AtomicU64; PICKS] = [const { AtomicU64::new(0) }; PICKS];
static PICK_LEFT: [AtomicU64; PICKS] = [const { AtomicU64::new(0) }; PICKS];
/// The picked task's partition: what judges a pick of a task not the check's (ledger 10878 J1).
static PICK_PART: [AtomicU64; PICKS] = [const { AtomicU64::new(0) }; PICKS];
static PICKS_TAKEN: AtomicUsize = AtomicUsize::new(0);
/// Set while the main case runs: the ring takes its picks alone.
static PICKING: AtomicBool = AtomicBool::new(false);
/// Each check thread's task id plus one, 0 until stored.
static THREAD_IDS: [AtomicU64; THREADS] = [const { AtomicU64::new(0) }; THREADS];
/// Per check thread, the index plus one of its last pick still owed its first stamp (c).
static PENDING: [AtomicUsize; THREADS] = [const { AtomicUsize::new(0) }; THREADS];
/// A pick of a task not the check's.
const OTHER: u64 = u64::MAX;
const WAITING_PARTITION: u64 = 8;

/// The check thread whose task id is `id`.
fn thread_of(id: u64) -> Option<usize> {
    (0..THREADS).find(|&index| {
        THREAD_IDS
            .get(index)
            .is_some_and(|stored| stored.load(Ordering::Relaxed) == id + 1)
    })
}

/// One pick into the ring (10241 T3), after the class picked.
fn record_pick(class: &super::queue::Tier<Arc<Task>>) {
    if !PICKING.load(Ordering::Acquire) {
        return;
    }
    let n = PICKS_TAKEN.fetch_add(1, Ordering::Relaxed);
    let (Some(at), Some(asked), Some(who), Some(waiting), Some(left), Some(part)) = (
        PICK_AT.get(n),
        PICK_ASKED.get(n),
        PICK_WHO.get(n),
        PICK_WAITING.get(n),
        PICK_LEFT.get(n),
        PICK_PART.get(n),
    ) else {
        return;
    };
    let mut mask = 0_u64;
    class.for_each(|view| {
        if !view.running {
            if let Some(index) = thread_of(view.payload.id) {
                mask |= 1 << index;
            }
            let partition = u64::from(view.payload.partition.load(Ordering::Relaxed)).min(55);
            mask |= 1 << (WAITING_PARTITION + partition);
        }
    });
    let picked = class.current().map(|task| thread_of(task.id));
    let partition = class
        .current()
        .map(|task| task.partition.load(Ordering::Relaxed));
    part.store(u64::from(partition.unwrap_or(0)), Ordering::Relaxed);
    at.store(class.now(), Ordering::Relaxed);
    asked.store(crate::timer::requested_here(), Ordering::Relaxed);
    waiting.store(mask, Ordering::Relaxed);
    left.store(class.remaining_ns().unwrap_or(0), Ordering::Relaxed);
    who.store(
        match picked {
            None => 0,
            Some(None) => OTHER,
            Some(Some(index)) => index as u64 + 1,
        },
        Ordering::Relaxed,
    );
    if let Some(Some(index)) = picked
        && let Some(pending) = PENDING.get(index)
    {
        pending.store(n + 1, Ordering::Relaxed);
    }
}

/// After every pick on the held processor while the check's frame is on it: the pick into the
/// ring, then a window's end a task still ran at, the pick that ended it (the class's own stamp,
/// the samples' timescale), and the deadline the timer was asked for, logged once each (WX.3,
/// WY.9).
pub(crate) fn note_pick(class: &super::queue::Tier<Arc<Task>>) {
    if !on_held() || class.part().is_none() {
        return;
    }
    record_pick(class);
    trace_pick(class);
    // WR.3 (ledger 7648): which frames had a pick inside partition 2's window.
    let epoch = EPOCH.load(Ordering::Acquire);
    if let Some(since) = class.now().checked_sub(epoch)
        && partition_at(since % MAJOR) == Some(2)
    {
        let frame = since / MAJOR;
        if let Some(at) = usize::try_from(frame % 64)
            .ok()
            .and_then(|at| PICKED_IN_TWO.get(at))
        {
            at.store(frame + 1, Ordering::Relaxed);
        }
    }
    let Some((end, pick)) = class.last_overrun() else {
        return;
    };
    let logged = LOGGED.load(Ordering::Relaxed);
    if let Some(last) = logged.checked_sub(1)
        && LOG_END
            .get(last)
            .is_some_and(|at| at.load(Ordering::Relaxed) == end)
        && LOG_PICK
            .get(last)
            .is_some_and(|at| at.load(Ordering::Relaxed) == pick)
    {
        return;
    }
    let (Some(at_end), Some(at_pick), Some(at_requested)) = (
        LOG_END.get(logged),
        LOG_PICK.get(logged),
        LOG_REQUESTED.get(logged),
    ) else {
        LOG_FULL.store(true, Ordering::Relaxed);
        return;
    };
    at_end.store(end, Ordering::Relaxed);
    at_pick.store(pick, Ordering::Relaxed);
    at_requested.store(crate::timer::requested_here(), Ordering::Relaxed);
    LOGGED.store(logged + 1, Ordering::Release);
}

fn sample(index: usize) {
    let now = crate::timer::now_nanos();
    // (c): the picked thread's first stamp after its pick.
    if let Some(pending) = PENDING.get(index) {
        let n = pending.swap(0, Ordering::Relaxed);
        if let Some(ran) = n.checked_sub(1).and_then(|n| PICK_RAN.get(n)) {
            ran.store(now, Ordering::Relaxed);
        }
    }
    let epoch = EPOCH.load(Ordering::Acquire);
    let (start, end) = window_of(PARTITION.get(index).copied().unwrap_or(0));
    let phase = now.saturating_sub(epoch) % MAJOR;
    if now >= epoch && phase >= start && phase < end {
        if let Some(count) = INSIDE.get(index) {
            let _ = count.fetch_add(1, Ordering::Relaxed);
        }
    } else {
        // Outside: kept against the latest end of its window before it (WX.3).
        let frame = now
            .checked_sub(epoch + end)
            .map(|since| since / MAJOR)
            .and_then(|frame| usize::try_from(frame).ok());
        match frame.and_then(|frame| {
            Some((
                OUT_FIRST.get(index)?.get(frame)?,
                OUT_LAST.get(index)?.get(frame)?,
            ))
        }) {
            Some((first, last)) => {
                let _ = first.fetch_min(now, Ordering::Relaxed);
                let _ = last.fetch_max(now, Ordering::Relaxed);
            }
            None => {
                let _ = UNPLACED.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
    if let Some(first) = FIRST.get(index) {
        let _ = first.fetch_min(now, Ordering::Relaxed);
    }
    if let Some(last) = LAST.get(index) {
        let _ = last.fetch_max(now, Ordering::Relaxed);
    }
}

/// The log's entry for the window end `end`: its pick and requested deadline.
/// The log entry of the window end `end`, by its index.
fn logged_index(end: u64) -> Option<usize> {
    (0..LOGGED.load(Ordering::Acquire)).find(|&at| {
        LOG_END
            .get(at)
            .is_some_and(|logged| logged.load(Ordering::Relaxed) == end)
    })
}

fn logged_at(end: u64) -> Option<(u64, u64)> {
    (0..LOGGED.load(Ordering::Acquire)).find_map(|at| {
        (LOG_END.get(at)?.load(Ordering::Relaxed) == end).then(|| {
            (
                LOG_PICK
                    .get(at)
                    .map_or(0, |pick| pick.load(Ordering::Relaxed)),
                LOG_REQUESTED
                    .get(at)
                    .map_or(0, |requested| requested.load(Ordering::Relaxed)),
            )
        })
    })
}

/// One window's outside samples, judged: what was found.
struct Judged {
    windows: u64,
    outside: u64,
    /// Over the windows that had a task running past their end (a sample outside, WJ.1), the
    /// worst time run past it, the last sample outside less the end (WH.1, ledger 7732): the
    /// overrun judged, with that window's end, first and last outside sample, relative to the
    /// epoch, its lateness and its pick's distance past the end.
    worst: (u64, u64, u64, u64, u64, u64),
    /// Windows whose pick came past the bound while their last sample lay within it: a stall
    /// after the window's end (the host's, under a hypervisor), counted, with the worst pick
    /// past and its end (WH.2).
    stalls: u64,
    stall_worst: (u64, u64),
    /// The worst pick past the end of a window that ended with nothing of it running: the next
    /// window's start delay, with that end, counted and not judged (ledger 7714 WJ.2).
    start_delay: (u64, u64),
    late_worst: u64,
    /// Picks that came more than a frame after their window's end (WU.1), and the worst.
    frame_late: u64,
    frame_late_worst: u64,
}

/// Every sample outside its window lies between that window's end and the pick that ended it;
/// none after that pick, none before the window's first start (WX.3, H.SCHED.26 as built).
/// The logged end of a thread's window (offset `end` in the frame) at or before `first`
/// whose pick came after `last`: one overrun spanning the frames between.
fn spanning(first: u64, last: u64, end: u64) -> Option<usize> {
    let epoch = EPOCH.load(Ordering::Acquire);
    (0..LOGGED.load(Ordering::Acquire)).find(|&at| {
        let logged = LOG_END.get(at).map_or(0, |end| end.load(Ordering::Relaxed));
        let pick = LOG_PICK
            .get(at)
            .map_or(0, |pick| pick.load(Ordering::Relaxed));
        let own = logged >= epoch && (logged - epoch) % MAJOR == end;
        own && logged <= first && pick > last
    })
}

/// The samples judged: `Err` for what fails in every boot (an arm past the window's end, a full
/// log), and beside the figures the first broken rule of the stamps, which only a boot that
/// measured itself clean judges (10241 T5, 10800 W4).
#[expect(
    clippy::too_many_lines,
    reason = "the samples' rules in the order the stamps are read, each with its failure line"
)]
fn judge_samples() -> Result<(Judged, Option<&'static str>), &'static str> {
    let epoch = EPOCH.load(Ordering::Acquire);
    let mut found = Judged {
        windows: 0,
        outside: 0,
        worst: (0, 0, 0, 0, 0, 0),
        start_delay: (0, 0),
        stalls: 0,
        stall_worst: (0, 0),
        late_worst: 0,
        frame_late: 0,
        frame_late_worst: 0,
    };
    for at in 0..LOGGED.load(Ordering::Acquire) {
        let end = LOG_END.get(at).map_or(0, |end| end.load(Ordering::Relaxed));
        let pick = LOG_PICK
            .get(at)
            .map_or(0, |pick| pick.load(Ordering::Relaxed));
        let requested = LOG_REQUESTED
            .get(at)
            .map_or(0, |requested| requested.load(Ordering::Relaxed));
        found.windows += 1;
        found.late_worst = found.late_worst.max(pick.saturating_sub(requested));
        // WU.1: a pick more than a frame late is counted; the timer asked for later than the
        // window's end there is a wrong arm on every architecture, not the host's lateness (an
        // earlier ask is a quantum's end or the floor, which the arm's own judge reads).
        if pick.saturating_sub(end) > MAJOR {
            found.frame_late += 1;
            found.frame_late_worst = found.frame_late_worst.max(pick - end);
            if requested > end {
                print_window(
                    0,
                    end - epoch.min(end),
                    0,
                    0,
                    Some((pick - epoch.min(pick), requested)),
                );
                return Err(
                    "windows: a pick came more than a frame late and the timer was asked past the window's end",
                );
            }
        }
    }
    // Which logged ends had a task running past them (WJ.1): only those are overruns.
    let mut ran_past = [false; LOG];
    let mut broken = None;
    for index in 0..THREADS {
        let (_, end) = window_of(PARTITION.get(index).copied().unwrap_or(0));
        for frame in 0..FRAMES {
            let first = OUT_FIRST
                .get(index)
                .and_then(|row| row.get(frame))
                .map_or(u64::MAX, |at| at.load(Ordering::Acquire));
            if first == u64::MAX {
                continue;
            }
            let last = OUT_LAST
                .get(index)
                .and_then(|row| row.get(frame))
                .map_or(0, |at| at.load(Ordering::Acquire));
            found.outside += 1;
            let window_end = epoch + frame as u64 * MAJOR + end;
            // Where one end's pick came frames late (TCG, WX.4), the samples of the frames between
            // lie past that earlier end of the thread's own window, before its pick: judge them
            // against it (the rule is the same: past an end only until the pick that ended it).
            let logged = logged_index(window_end).or_else(|| spanning(first, last, end));
            let Some(at) = logged else {
                let _ = broken.get_or_insert("windows: a task ran outside its window and no pick after the window's end was logged");
                print_window(index, window_end - epoch, first - epoch, last - epoch, None);
                continue;
            };
            let entry =
                |log: &[AtomicU64; LOG]| log.get(at).map_or(0, |v| v.load(Ordering::Relaxed));
            let (logged_end, pick, requested) =
                (entry(&LOG_END), entry(&LOG_PICK), entry(&LOG_REQUESTED));
            if let Some(mark) = ran_past.get_mut(at) {
                *mark = true;
            }
            let ran = last.saturating_sub(logged_end);
            let pick_past = pick.saturating_sub(logged_end);
            if ran > found.worst.0 {
                found.worst = (
                    ran,
                    logged_end - epoch.min(logged_end),
                    first - epoch,
                    last - epoch,
                    pick.saturating_sub(requested),
                    pick_past,
                );
            }
            if pick_past > SLACK && ran <= SLACK {
                found.stalls += 1;
                if pick_past > found.stall_worst.0 {
                    found.stall_worst = (pick_past, logged_end - epoch.min(logged_end));
                }
            }
            if last >= pick || first < window_end {
                let _ = broken.get_or_insert(
                    "windows: a task ran outside its window past the pick that ended it",
                );
                print_window(
                    index,
                    window_end - epoch,
                    first - epoch,
                    last - epoch,
                    Some((pick - epoch.min(pick), requested)),
                );
            }
        }
    }
    // WJ.2: an end with nothing of its window running past it: the next window's start delay.
    for (at, ran) in ran_past
        .iter()
        .enumerate()
        .take(LOGGED.load(Ordering::Acquire))
    {
        let end = LOG_END.get(at).map_or(0, |end| end.load(Ordering::Relaxed));
        let pick = LOG_PICK
            .get(at)
            .map_or(0, |pick| pick.load(Ordering::Relaxed));
        if !ran && pick.saturating_sub(end) > found.start_delay.0 {
            found.start_delay = (pick - end, end - epoch.min(end));
        }
    }
    if LOG_FULL.load(Ordering::Acquire) {
        return Err("windows: the check's log of window ends was full");
    }
    if UNPLACED.load(Ordering::Acquire) != 0 {
        let _ = broken.get_or_insert(
            "windows: a task ran outside its window before its first one, or past the frames kept",
        );
    }
    if broken.is_some() {
        print_log(epoch);
    }
    Ok((found, broken))
}

/// Above it a pick's (a)-(b), the interrupt late, or (c)-(a), the processor stalled after
/// deciding, is a stall the boot measured (10241 T5): the unloaded traces show at most about
/// 0.3 ms on AArch64 TCG and 47 us on x86-64 KVM (K9 §4).
const CLEAN: u64 = 2 * MS;

/// What the boot measured of itself over the ring's picks (10241 T5, 10800 W4).
struct Measured {
    late: u64,
    late_worst: u64,
    slow: u64,
    slow_worst: u64,
}

impl Measured {
    fn clean(&self) -> bool {
        self.late == 0 && self.slow == 0
    }
}

fn ring_len() -> usize {
    PICKS_TAKEN.load(Ordering::Acquire).min(PICKS)
}

fn entry(ring: &[AtomicU64; PICKS], n: usize) -> u64 {
    ring.get(n).map_or(0, |at| at.load(Ordering::Relaxed))
}

fn measure() -> Measured {
    let mut measured = Measured {
        late: 0,
        late_worst: 0,
        slow: 0,
        slow_worst: 0,
    };
    for n in 0..ring_len() {
        let (at, asked, ran) = (
            entry(&PICK_AT, n),
            entry(&PICK_ASKED, n),
            entry(&PICK_RAN, n),
        );
        let late = if asked == 0 {
            0
        } else {
            at.saturating_sub(asked)
        };
        if late > CLEAN {
            measured.late += 1;
        }
        measured.late_worst = measured.late_worst.max(late);
        let slow = if ran == 0 { 0 } else { ran.saturating_sub(at) };
        if slow > CLEAN {
            measured.slow += 1;
        }
        measured.slow_worst = measured.slow_worst.max(slow);
    }
    measured
}

/// The judges that failed, by sentence, with how often each did, the first kept for the panic:
/// two judges, the decisions' and the stamps', may fail on one fault (10241 T7).
struct Failed([(&'static str, u64); 8]);

impl Failed {
    const fn new() -> Failed {
        Failed([("", 0); 8])
    }

    fn fail(&mut self, why: &'static str) {
        if let Some(slot) = self
            .0
            .iter_mut()
            .find(|(said, count)| *count == 0 || *said == why)
        {
            *slot = (why, slot.1 + 1);
        }
    }

    /// Each judge that failed, printed once; the first's sentence.
    fn first(&self) -> Option<&'static str> {
        for &(why, count) in self.0.iter().filter(|(_, count)| *count != 0) {
            crate::println!("  windows  judge failed: {why} ({count} times)");
        }
        self.0
            .first()
            .filter(|(_, count)| *count != 0)
            .map(|&(why, _)| why)
    }
}

/// The check threads `index` takes turns with: same partition and level (L.sched.156).
fn equals_of(index: usize) -> u64 {
    let (Some(&partition), Some(&nice)) = (PARTITION.get(index), NICE.get(index)) else {
        return 0;
    };
    (0..THREADS)
        .filter(|&other| {
            other != index
                && PARTITION.get(other) == Some(&partition)
                && NICE.get(other) == Some(&nice)
        })
        .fold(0, |mask, other| mask | 1 << other)
}

/// The decision judges, over the ring, in every boot (10241 T4, 10823 D2): every pick of a check
/// thread has (a) inside that thread's own window and each is picked at least once, and every
/// pick of another task (a) inside a window of its own partition (L.sched.153, ledger 10878 J1); no idle pick inside a window while a task of that window's partition waits
/// (L.sched.154); no pick of win-c while win-a waits, nor from win-a's first pick until its last
/// stamp (L.sched.155); at a pick after the running thread spent its quantum, with an equal of it
/// waiting, the pick is not that thread (L.sched.156, K9 §4's rule).
fn judge_picks(failed: &mut Failed) {
    let epoch = EPOCH.load(Ordering::Acquire);
    if PICKS_TAKEN.load(Ordering::Acquire) > PICKS {
        failed.fail("windows: by the class's picks, the check's log of picks was full");
        return;
    }
    let window = |at: u64| {
        at.checked_sub(epoch)
            .map(|since| (since / MAJOR, partition_at(since % MAJOR)))
    };
    let a_last = load(&LAST, 0);
    let mut a_first = None;
    let mut picked = [false; THREADS];
    for n in 0..ring_len() {
        let (at, who, waiting) = (
            entry(&PICK_AT, n),
            entry(&PICK_WHO, n),
            entry(&PICK_WAITING, n),
        );
        if who == 0 {
            if let Some((_, Some(partition))) = window(at)
                && waiting & 1 << (WAITING_PARTITION + u64::from(partition)) != 0
            {
                failed.fail("windows: by the class's picks, a processor idled in a window with a task of its partition waiting");
            }
            continue;
        }
        // A task not the check's (ledger 10878 J1): judged by its own partition's window on the
        // held processor, 153's sentence; a partition with no window here fails the same.
        if who == OTHER {
            let part = entry(&PICK_PART, n);
            if !matches!(window(at), Some((_, Some(open))) if u64::from(open) == part) {
                failed.fail("windows: by the class's picks, a task was picked outside its window");
            }
            continue;
        }
        let index = (who - 1) as usize;
        if let Some(mark) = picked.get_mut(index) {
            *mark = true;
        }
        let (start, end) = window_of(PARTITION.get(index).copied().unwrap_or(0));
        let inside = at >= epoch && (start..end).contains(&((at - epoch) % MAJOR));
        if !inside {
            failed.fail("windows: by the class's picks, a task was picked outside its window");
        }
        if index == 0 && a_first.is_none() {
            a_first = Some(at);
        }
        if index == 1
            && (waiting & 1 != 0 || a_first.is_some_and(|first| first <= at && at <= a_last))
        {
            failed.fail(
                "windows: by the class's picks, a lower level ran while a higher one was runnable",
            );
        }
        // L.sched.156: the same thread picked again in the same window, its quantum spent since
        // its last pick (the time between at least what was left: it ran throughout), a fresh
        // quantum given, with an equal waiting.
        if let Some(before) = n.checked_sub(1)
            && entry(&PICK_WHO, before) == who
        {
            let since = entry(&PICK_AT, before);
            let spent = at.saturating_sub(since) >= entry(&PICK_LEFT, before);
            let fresh = entry(&PICK_LEFT, n) == ferrix_sched_windows::QUANTUM_NS;
            if spent && fresh && window(since) == window(at) && waiting & equals_of(index) != 0 {
                failed.fail("windows: by the class's picks, equals did not take turns");
            }
        }
    }
    if picked.iter().any(|&was| !was) {
        failed.fail("windows: by the class's picks, a task was never picked");
    }
}

/// The ring, printed when a judge failed: `a/b/c:who~waiting`, us from the epoch.
fn print_picks() {
    let epoch = EPOCH.load(Ordering::Acquire) as i64;
    let us = |time: u64| {
        if time == 0 {
            -1
        } else {
            (time as i64 - epoch) / 1000
        }
    };
    let mut line = alloc::string::String::new();
    for n in 0..ring_len() {
        use core::fmt::Write;
        let who = entry(&PICK_WHO, n);
        let name = match who {
            0 => "idle",
            OTHER => "other",
            _ => NAMES.get((who - 1) as usize).copied().unwrap_or("?"),
        };
        let _ = write!(
            line,
            " {}/{}/{}:{name}~{:x}",
            us(entry(&PICK_AT, n)),
            us(entry(&PICK_ASKED, n)),
            us(entry(&PICK_RAN, n)),
            entry(&PICK_WAITING, n)
        );
        if line.len() > 150 {
            crate::println!("  windows  picks{line}");
            line.clear();
        }
    }
    crate::println!("  windows  picks{line} ({} picks)", ring_len());
}

static PRINTED: AtomicUsize = AtomicUsize::new(0);
/// The most per-window lines a failure prints (WY.7).
const PRINT_CAP: usize = 40;

fn print_window(index: usize, end: u64, first: u64, last: u64, pick: Option<(u64, u64)>) {
    if PRINTED.fetch_add(1, Ordering::Relaxed) >= PRINT_CAP {
        return;
    }
    let name = NAMES.get(index).copied().unwrap_or("?");
    match pick {
        Some((pick, requested)) => crate::println!(
            "  windows  {name} window ending {end} ns: outside {first}..{last}, picked at {pick}, requested {requested}"
        ),
        None => crate::println!(
            "  windows  {name} window ending {end} ns: outside {first}..{last}, no pick logged"
        ),
    }
}

/// On failure, every logged window: its end, its pick and the deadline asked, relative to the
/// epoch, capped (WY.7, WY.9).
fn print_log(epoch: u64) {
    let logged = LOGGED.load(Ordering::Acquire);
    for at in 0..logged {
        if PRINTED.fetch_add(1, Ordering::Relaxed) >= PRINT_CAP {
            crate::println!("  windows  and {} more", logged - at);
            return;
        }
        let end = LOG_END.get(at).map_or(0, |end| end.load(Ordering::Relaxed));
        let pick = LOG_PICK
            .get(at)
            .map_or(0, |pick| pick.load(Ordering::Relaxed));
        let requested = LOG_REQUESTED
            .get(at)
            .map_or(0, |requested| requested.load(Ordering::Relaxed));
        crate::println!(
            "  windows  window ending {} ns: picked +{} ns, requested {} ns, lateness {} ns",
            end.saturating_sub(epoch),
            pick.saturating_sub(end),
            requested.saturating_sub(epoch),
            pick.saturating_sub(requested)
        );
    }
}

/// A spinner: waits to be put in its partition and woken, then samples for [`RUN`].
fn spinner(index: usize) {
    super::sleep_for(10_000 * MS);
    let until = crate::timer::now_nanos() + RUN;
    while crate::timer::now_nanos() < until {
        sample(index);
        core::hint::spin_loop();
    }
}

/// Set to end [`woken_in`].
static STOP_K: AtomicBool = AtomicBool::new(false);

/// The kick case's thread, in partition 2: sleeps until woken, until told to stop (WX.6).
fn woken_in(_index: usize) {
    while !STOP_K.load(Ordering::Acquire) {
        super::sleep_for(10_000 * MS);
        WOKEN_AT.store(crate::timer::now_nanos(), Ordering::Release);
    }
}

/// WX.1's judgement of the held processor's arms so far (L.sched.201): run after the main case,
/// before the kick cases whose timing a planted fault would break first, and again at the end.
fn judge_arms(arms: u64) -> Result<(), &'static str> {
    if WRONG_ARMS.load(Ordering::Acquire) != 0 {
        let epoch = EPOCH.load(Ordering::Acquire);
        crate::println!(
            "  windows  {} of {arms} arms wrong, the first asked {} ns for {} ns (from the epoch)",
            WRONG_ARMS.load(Ordering::Acquire),
            WRONG_ASK.load(Ordering::Acquire).wrapping_sub(epoch) as i64,
            WRONG_WANT.load(Ordering::Acquire).wrapping_sub(epoch) as i64
        );
        return Err("windows: the deadline asked at a window's end is not the window's end");
    }
    if WRONG_REQUESTED.load(Ordering::Acquire) != 0 {
        let epoch = EPOCH.load(Ordering::Acquire);
        crate::println!(
            "  windows  {} of {arms} arms reached the timer late, the first at {} ns for at most {} ns (from the epoch)",
            WRONG_REQUESTED.load(Ordering::Acquire),
            WRONG_REQUESTED_AT
                .load(Ordering::Acquire)
                .wrapping_sub(epoch) as i64,
            WRONG_REQUESTED_BOUND
                .load(Ordering::Acquire)
                .wrapping_sub(epoch) as i64
        );
        return Err("windows: the timer was asked later than the class's ask or the arm's floor");
    }
    Ok(())
}

/// The WN.4 case's attempts, one a frame.
const TRIES: usize = 50;
/// How far before its aim WN.4's sleep ends, the rest spun (ledger 10823 D5).
const AIM_SPIN: u64 = 2 * MS;
/// The latest phase in the frame at which WN.4's look is used: 0.2 ms before partition 2's window.
const LOOK_BY: u64 = MS - 200 * US;

/// Per frame modulo 64, the latest frame (plus one) in which the held processor picked inside
/// partition 2's window (WR.3).
static PICKED_IN_TWO: [AtomicU64; 64] = [const { AtomicU64::new(0) }; 64];

/// Whether the held processor picked inside partition 2's window of `frame` (since the epoch).
fn picked_in_two(frame: u64) -> bool {
    usize::try_from(frame % 64)
        .ok()
        .and_then(|at| PICKED_IN_TWO.get(at))
        .is_some_and(|at| at.load(Ordering::Relaxed) == frame + 1)
}

/// The partition whose window on the held processor holds `phase` in the check's frame
/// (`frame_on`); `None` in the gap.
const fn partition_at(phase: u64) -> Option<u8> {
    if phase < MS {
        Some(0)
    } else if phase < 3 * MS {
        Some(2)
    } else if phase < 6 * MS {
        Some(3)
    } else {
        None
    }
}

/// WS.1 (ledger 7645): a failed WN.4 attempt's figures, relative to the epoch: the stamp, the
/// window's start and end, the logged pick at that end with the deadline asked, the stamp's
/// phase in its frame and whose window holds it, and the log's fill.
fn print_attempt(ran: u64, window_start: u64, end: u64, epoch: u64, looked: (u64, u64, u64)) {
    let (woke, looks, quiet) = looked;
    let at = |time: u64| time.saturating_sub(epoch);
    let phase = at(ran) % MAJOR;
    let holder = match partition_at(phase) {
        Some(partition) => partition_name(partition),
        None => "the gap",
    };
    let logged = LOGGED.load(Ordering::Acquire);
    let full = LOG_FULL.load(Ordering::Acquire);
    crate::println!(
        "  windows  WN.4 attempt: woken at {} ns, {looks} looks, {quiet} read a gap",
        at(woke)
    );
    match logged_at(end) {
        Some((pick, requested)) => crate::println!(
            "  windows  WN.4 attempt: ran {} ns, window {}..{} ns, picked at {} requested {}, phase {phase} ns in {holder}, log {logged} of {LOG}{}",
            at(ran),
            at(window_start),
            at(end),
            at(pick),
            at(requested),
            if full { ", full" } else { "" }
        ),
        None => crate::println!(
            "  windows  WN.4 attempt: ran {} ns, window {}..{} ns, no pick logged at its end, phase {phase} ns in {holder}, log {logged} of {LOG}{}",
            at(ran),
            at(window_start),
            at(end),
            if full { ", full" } else { "" }
        ),
    }
}

const fn partition_name(partition: u8) -> &'static str {
    match partition {
        0 => "partition 0",
        2 => "partition 2",
        _ => "partition 3",
    }
}

/// WS.2 (ledger 7645) and WR.3 (7648), AArch64 alone: a stamp past its window's end passes when
/// it lies inside partition 2's window of a later frame k and, in every frame between, either the
/// held processor made no pick inside partition 2's window (it stalled across it) or that
/// window's end has a logged pick (the task was picked and stalled before its stamp); past frame
/// k's window's end only before its logged pick (WU.3). A pick inside such a window with no
/// logged end means the task was runnable there and not run. Each frame missed is counted.
fn late_stamp(ran: u64, window_start: u64, epoch: u64) -> Result<(), &'static str> {
    let no_pick = || {
        if LOG_FULL.load(Ordering::Acquire) {
            "windows: a task woken in partition 0's window ran late and the log of window ends was full"
        } else {
            "windows: a task woken in partition 0's window ran late past an end with no logged pick"
        }
    };
    let frames = (ran - window_start) / MAJOR;
    let start = window_start + frames * MAJOR;
    let end = start + 2 * MS;
    let first = window_start.saturating_sub(epoch) / MAJOR;
    let mut missed = 0_u64;
    for frame in 0..frames {
        let ends = window_start + frame * MAJOR + 2 * MS;
        if logged_at(ends).is_some() {
            continue;
        }
        if picked_in_two(first + frame) {
            return Err("windows: a task was runnable in its window and not run");
        }
        missed += 1;
    }
    let _ = MISSED.fetch_add(missed, Ordering::Relaxed);
    if missed != 0 {
        crate::println!(
            "  windows  WN.4: the held processor made no pick in {missed} of partition 2's windows before its stamp, {} ns late (a stalled vCPU, WR.3)",
            ran - window_start
        );
    }
    if ran < end {
        return Ok(());
    }
    match logged_at(end) {
        Some((pick, _)) if ran < pick => Ok(()),
        Some(_) => Err("windows: a task woken in partition 0's window ran outside its own"),
        None => Err(no_pick()),
    }
}

/// Partition 2's windows WN.4's task missed whole while the held processor stalled (WR.3).
static MISSED: AtomicU64 = AtomicU64::new(0);

/// When [`woken_in`] last ran after a wake.
static WOKEN_AT: AtomicU64 = AtomicU64::new(0);

/// The sleeper: twenty short sleeps, a sample at each wake.
fn sleeper(index: usize) {
    super::sleep_for(10_000 * MS);
    for _ in 0..40 {
        super::sleep_for(700 * US);
        sample(index);
    }
}

fn expect(got: Result<(), Refused>, want: Refused, what: &'static str) -> Result<(), &'static str> {
    if got == Err(want) { Ok(()) } else { Err(what) }
}

/// Verifies: L.sched.157, L.sched.158, L.sched.159
fn refusals(cpus: usize) -> Result<(), &'static str> {
    let w = |partition, offset_ns, length_ns| Window {
        partition,
        offset_ns,
        length_ns,
    };
    let plan = &SCRATCH;
    plan.clear();
    windows::set_window(plan, 0, w(0, 0, MS)).map_err(|_| "windows: a first window was refused")?;
    expect(
        windows::set_window(plan, 0, w(1, MS / 2, MS)),
        Refused::Frame(Refusal::Overlap),
        "windows: an overlapping window was accepted",
    )?;
    expect(
        windows::set_window(plan, 0, w(8, 2 * MS, MS)),
        Refused::Frame(Refusal::Partition),
        "windows: a window of no partition was accepted",
    )?;
    windows::set_window(plan, 0, w(1, MS, 9 * MS))
        .map_err(|_| "windows: a second window was refused")?;
    expect(
        windows::check_seal(plan, 9 * MS),
        Refused::Frame(Refusal::PastMajor),
        "windows: a window past the major frame was sealed",
    )?;
    if cpus >= 2 {
        // Processor 1 is in service and has no partition-0 window.
        expect(
            windows::check_seal(plan, MAJOR),
            Refused::Frame(Refusal::NoPartitionZero),
            "windows: a processor with no partition-0 window was sealed",
        )?;
    }
    if cpus < 64 {
        let stray = &SCRATCH;
        stray.clear();
        for cpu in 0..cpus {
            windows::set_window(stray, cpu, w(0, 0, MS))
                .map_err(|_| "windows: a window was refused")?;
        }
        windows::set_window(stray, cpus, w(0, 0, MS))
            .map_err(|_| "windows: a window was refused")?;
        expect(
            windows::check_seal(stray, MAJOR),
            Refused::Frame(Refusal::OutOfService),
            "windows: a window on a processor out of service was sealed",
        )?;
    }
    Ok(())
}

/// Verifies: L.sched.162
fn jobs() -> Result<(), &'static str> {
    let parent = job::root().new_child().map_err(|_| "windows: no job")?;
    let child = parent.new_child().map_err(|_| "windows: no job")?;
    expect(
        windows::assign(&parent, 2),
        Refused::Job,
        "windows: a job with a child took a partition",
    )?;
    expect(
        windows::assign(&child, 2),
        Refused::Job,
        "windows: a job not the root's child took a partition",
    )?;
    let free = job::root().new_child().map_err(|_| "windows: no job")?;
    expect(
        windows::assign(&free, 0),
        Refused::Frame(Refusal::Partition),
        "windows: a job took partition 0",
    )?;
    windows::assign(&free, 2)
        .map_err(|_| "windows: an empty child of the root took no partition")?;
    let grandchild = free.new_child().map_err(|_| "windows: no job")?;
    if grandchild.partition() != 2 {
        return Err("windows: a job's child is not in its partition");
    }
    Ok(())
}

/// The check's frame on processor `held`: partition 0 everywhere else, and on `held` 0, 2, 3
/// and a gap.
fn frame_on(held: usize, cpus: usize) -> Result<(), &'static str> {
    let w = |partition, offset_ns, length_ns| Window {
        partition,
        offset_ns,
        length_ns,
    };
    for cpu in (0..cpus).filter(|&cpu| super::in_service(cpu)) {
        let rows: &[Window] = if cpu == held {
            &[w(0, 0, MS), w(2, MS, 2 * MS), w(3, 3 * MS, 3 * MS)]
        } else {
            &[w(0, 0, MAJOR)]
        };
        for window in rows {
            windows::set_window(&CHECK, cpu, *window).map_err(Refused::says)?;
        }
    }
    let epoch = crate::timer::now_nanos() + LEAD;
    EPOCH.store(epoch, Ordering::Release);
    windows::install_check(&CHECK, held, MAJOR, epoch).map_err(Refused::says)
}

fn asleep(held: usize) -> Result<[Arc<Task>; THREADS], &'static str> {
    let made: [Option<Arc<Task>>; THREADS] = core::array::from_fn(|index| {
        let entry: fn(usize) = if index == THREADS - 1 {
            sleeper
        } else {
            spinner
        };
        let weight = ferrix_sched::weight_of_nice(NICE.get(index).copied().unwrap_or(0))?;
        spawn_on(
            NAMES.get(index).copied().unwrap_or("win"),
            entry,
            index,
            weight,
            held,
            CpuSet::of(held),
        )
        .ok()
    });
    let mut tasks: [Option<Arc<Task>>; THREADS] = made;
    let deadline = crate::timer::now_nanos() + 2_000 * MS;
    for (index, task) in tasks.iter().enumerate() {
        let task = task.as_ref().ok_or("windows: no thread")?;
        let partition = PARTITION.get(index).copied().unwrap_or(0);
        while windows::rehome_for_check(task, partition).is_err() {
            if crate::timer::now_nanos() > deadline {
                return Err("windows: a check thread never slept");
            }
            super::sleep_for(MS);
        }
    }
    let mut out: [Option<Arc<Task>>; THREADS] = [const { None }; THREADS];
    for (slot, task) in out.iter_mut().zip(tasks.iter_mut()) {
        *slot = task.take();
    }
    let [Some(a), Some(c), Some(d), Some(e), Some(f)] = out else {
        return Err("windows: no thread");
    };
    Ok([a, c, d, e, f])
}

/// What one look at the held processor's queue found: whether it was in a gap with work of a
/// partition queued, and whether it then said it had work (WN.4).
fn look(held: usize) -> (bool, bool) {
    let Some(lock) = queue_of(held) else {
        return (false, false);
    };
    let saved = <crate::arch::Irq as ferrix_sync::IrqControl>::disable();
    let queue = lock.lock();
    // At this look's instant, as every reader outside a pick (WT.1): the held processor's class
    // time is its last pick's.
    let now = crate::timer::now_nanos();
    let gap = !queue.fair.runnable_at(now) && queue.fair.queued() > 0;
    // `has_work` reads the clock again, later: it counts as busy only where the gap still holds
    // after it, so that a window opening between the two reads is not taken for work in a gap.
    let busy = gap
        && queue.has_work()
        && !queue.fair.runnable_at(crate::timer::now_nanos())
        && queue.fair.current().is_none();
    // L.sched.166: what steal, balance and push may take (`latest_where`, the body
    // `steal_candidate` asks) is only a task of the partition whose window is open.
    if queue.fair.latest_where_at(now, |_| true).is_some() {
        let _ = OFFERED.fetch_add(1, Ordering::Relaxed);
    }
    if queue
        .fair
        .latest_where_at(now, |task| {
            !queue
                .fair
                .admits_at(task.partition.load(Ordering::Relaxed), now)
        })
        .is_some()
    {
        let _ = OFFERED_ACROSS.fetch_add(1, Ordering::Relaxed);
    }
    drop(queue);
    <crate::arch::Irq as ferrix_sync::IrqControl>::restore(saved);
    (gap, busy)
}

/// Whether the WN.4 thread is off the held processor and asleep (finding F-150): blocked, on no
/// run queue and not the class's running task there, read under the held processor's lock. Only
/// such a thread can be the subject of a wake that must decide a kick: a wake of one still
/// runnable from the last wake, its run held back by a stall of the held processor, finds it not
/// blocked and decides nothing, rightly.
fn settled(held: usize, task: &Task) -> bool {
    let Some(lock) = queue_of(held) else {
        return false;
    };
    let saved = <crate::arch::Irq as ferrix_sync::IrqControl>::disable();
    let queue = lock.lock();
    let running = queue
        .fair
        .current()
        .is_some_and(|current| current.id == task.id);
    let asleep = task.is_blocked() && !task.is_queued() && !running;
    drop(queue);
    <crate::arch::Irq as ferrix_sync::IrqControl>::restore(saved);
    asleep
}

/// Looks at the held processor that found a task steal could take, and one of a partition
/// whose window was not open (L.sched.166: never).
static OFFERED: AtomicU64 = AtomicU64::new(0);
static OFFERED_ACROSS: AtomicU64 = AtomicU64::new(0);

/// Set to end [`parked_peer`], and what it waits on: a wait with no deadline, so the peer holds
/// its sleep slot as a parked task does (`direct::begin`'s T11).
#[cfg(ferrix_fast_ipc)]
static STOP_H: AtomicBool = AtomicBool::new(false);
#[cfg(ferrix_fast_ipc)]
static PEER: super::WaitQueue = super::WaitQueue::new();

/// The hand-over case's peer: blocked on the check's processor, in partition 2 (L.sched.165).
#[cfg(ferrix_fast_ipc)]
fn parked_peer(_index: usize) {
    let _ = PEER.wait_trusting(|| STOP_H.load(Ordering::Acquire));
}

/// L.sched.165: a hand-over from the check's own thread (partition 0) to a peer asleep on the
/// same processor in partition 2 is declined for its partitions, by `direct::begin`'s body.
/// Tried until the partitions' test is reached, since the tests before it (the peer's home,
/// nothing else waiting) may decline first; never accepted. Built only with the hand-over
/// (`ipc_fastpath=on` on x86-64): without it there is no hand-over to decline.
#[cfg(ferrix_fast_ipc)]
fn hand_over_declines() -> Result<&'static str, &'static str> {
    let me = super::current().ok_or("windows: the check has no task")?;
    let cpu = me.cpu();
    let peer = spawn_on(
        "win-h",
        parked_peer,
        0,
        ferrix_sched::NICE_0_WEIGHT,
        cpu,
        CpuSet::of(cpu),
    )
    .map_err(|_| "windows: no thread")?;
    let deadline = crate::timer::now_nanos() + 2_000 * MS;
    while windows::rehome_for_check(&peer, 2).is_err() {
        if crate::timer::now_nanos() > deadline {
            return Err("windows: a check thread never slept");
        }
        super::sleep_for(MS);
    }
    let before = windows::declined();
    let mut outcome =
        Err("windows: hand_over across partitions never reached its partitions' test");
    for _ in 0..200 {
        let saved = <crate::arch::Irq as ferrix_sync::IrqControl>::disable();
        let tried = super::direct::begin(&me, &peer);
        let accepted = tried.is_ok();
        drop(tried);
        <crate::arch::Irq as ferrix_sync::IrqControl>::restore(saved);
        if accepted {
            outcome = Err("windows: hand_over across partitions was accepted");
            break;
        }
        if windows::declined() != before {
            outcome = Ok("a hand-over across partitions declined");
            break;
        }
        super::sleep_for(MS);
    }
    STOP_H.store(true, Ordering::Release);
    PEER.wake_all();
    wait_until_gone(&peer, 2_000 * MS).map_err(|_| "windows: a check thread did not end")?;
    outcome
}

fn load(at: &[AtomicU64; THREADS], index: usize) -> u64 {
    at.get(index)
        .map_or(0, |count| count.load(Ordering::Acquire))
}

/// The figures behind a failure of the order cases (never ran, a lower level first, equals not
/// in turn): each thread's first and last stamp from the epoch and its count inside its window,
/// beside the held processor's picks more than a frame late, so that a held vCPU's stall (the
/// host's, BACKLOG's TCG row) is told from a pick that broke the order (ledger 10087 A6 (c)).
/// It prints; it judges nothing.
fn print_threads(judged: &Judged) {
    let epoch = EPOCH.load(Ordering::Acquire);
    for index in 0..THREADS {
        // An unset first stamp (`u64::MAX`) prints as 0.
        let first = Some(load(&FIRST, index))
            .filter(|&at| at != u64::MAX)
            .map_or(0, |at| at.saturating_sub(epoch));
        let last = load(&LAST, index);
        crate::println!(
            "  windows  {}: first stamp {} ns, last {} ns from the epoch, {} inside its window",
            NAMES.get(index).copied().unwrap_or("?"),
            first,
            last.saturating_sub(epoch),
            load(&INSIDE, index)
        );
    }
    crate::println!(
        "  windows  {} window ends logged, {} picks more than a frame late (worst {} ns), worst lateness {} ns",
        judged.windows,
        judged.frame_late,
        judged.frame_late_worst,
        judged.late_worst
    );
}

/// The check, before the boot's seal. Its line.
///
/// # Errors
///
/// The sentence of the first rule broken.
///
/// Verifies: H.SCHED.26, L.sched.153, L.sched.154, L.sched.155, L.sched.156, L.sched.163, L.sched.164, L.sched.165, L.sched.166, L.sched.167, L.sched.201
#[expect(
    clippy::too_many_lines,
    reason = "the check's cases in the order the boot runs them, each id with its failure line"
)]
pub fn run() -> Result<alloc::string::String, &'static str> {
    let cpus = crate::smp::count();
    refusals(cpus)?;
    jobs()?;
    if !core::any::type_name::<super::queue::Tier<Arc<Task>>>().contains("Windows") {
        return Err("windows: the class is not the windows class");
    }
    let Some(held) = (1..cpus).rev().find(|&cpu| super::in_service(cpu)) else {
        return Ok(alloc::format!(
            "{} cases of the frame's refusals and a job's partition held; one processor: no window run",
            9
        ));
    };
    // L.sched.163: a kernel thread, and so a task with no job, is in partition 0: the check's own,
    // and every thread it makes before it rehomes one.
    if super::current().map(|me| me.partition.load(Ordering::Relaxed)) != Some(0) {
        return Err("windows: a kernel thread is not in partition 0");
    }
    #[cfg(ferrix_fast_ipc)]
    let hand_over = hand_over_declines()?;
    #[cfg(not(ferrix_fast_ipc))]
    let hand_over = "no hand-over built (ipc_fastpath off)";
    // Asleep in their partitions before the frame, which then begins in its lead (see `LEAD`).
    let threads = asleep(held)?;
    let woken = spawn_on(
        "win-k",
        woken_in,
        0,
        ferrix_sched::NICE_0_WEIGHT,
        held,
        CpuSet::of(held),
    )
    .map_err(|_| "windows: no thread")?;
    if woken.partition.load(Ordering::Relaxed) != 0 {
        return Err("windows: a kernel thread is not in partition 0");
    }
    let deadline = crate::timer::now_nanos() + 2_000 * MS;
    while windows::rehome_for_check(&woken, 2).is_err() {
        if crate::timer::now_nanos() > deadline {
            return Err("windows: a check thread never slept");
        }
        super::sleep_for(MS);
    }
    frame_on(held, cpus)?;
    HELD.store(held, Ordering::Release);
    let unkicked = windows::unkicked();
    for (index, task) in threads.iter().enumerate() {
        if let Some(id) = THREAD_IDS.get(index) {
            id.store(task.id + 1, Ordering::Relaxed);
        }
    }
    PICKING.store(true, Ordering::Release);
    for task in &threads {
        super::wake(task);
    }
    if crate::timer::now_nanos() >= EPOCH.load(Ordering::Acquire) {
        return Err("windows: the check's threads were woken after its frame began");
    }
    let mut gaps = 0_u64;
    let until = EPOCH.load(Ordering::Acquire) + RUN * 3;
    while threads.iter().any(|task| !task.is_dead()) && crate::timer::now_nanos() < until {
        let (gap, busy) = look(held);
        if busy {
            return Err("windows: a processor in a gap read another partition's task as work");
        }
        gaps += u64::from(gap);
        super::sleep_for(200 * US);
    }
    for task in &threads {
        wait_until_gone(task, 2_000 * MS).map_err(|_| "windows: a check thread did not end")?;
    }
    // The main case judged as it ends (ledger 7663 follow-up): its arms and its samples, before
    // the kick cases, so that a fault planted in the pick or the arm fails by its own sentence
    // rather than by a kick case's that it also breaks.
    PICKING.store(false, Ordering::Release);
    judge_arms(ARMS.load(Ordering::Acquire))?;
    // The order and the windows: the class's decisions judged in every boot (10241 T4); the
    // stamps, wall time, only in a boot that measured itself clean, the same rule on every
    // architecture and accelerator (T5, 10800 W4); a boot that measured a stall prints its counts
    // and that time was not judged, which under KVM is no passed row (xtask).
    let measured = measure();
    let mut failed = Failed::new();
    judge_picks(&mut failed);
    let (judged, stamps_broken) = judge_samples()?;
    if measured.clean() {
        if let Some(why) = stamps_broken {
            failed.fail(why);
        }
        if (0..THREADS).any(|index| load(&INSIDE, index) == 0) {
            failed.fail("windows: a task never ran in its window");
        }
        // A (index 0) above C (1): C's first stamp after A's last.
        if load(&FIRST, 1) < load(&LAST, 0) {
            failed.fail("windows: a lower level ran while a higher one was runnable");
        }
        // D (2) and E (3) equals: each ran before the other ended.
        if load(&FIRST, 2) >= load(&LAST, 3) || load(&FIRST, 3) >= load(&LAST, 2) {
            failed.fail("windows: equals did not take turns");
        }
    } else {
        crate::println!(
            "  {TIME_NOT_JUDGED} in this boot: {} of {} picks more than {CLEAN} ns after the deadline asked (worst {} ns), {} first stamps more than {CLEAN} ns after their pick (worst {} ns); the class's decisions judged",
            measured.late,
            ring_len(),
            measured.late_worst,
            measured.slow,
            measured.slow_worst
        );
    }
    if let Some(why) = failed.first() {
        print_threads(&judged);
        print_picks();
        return Err(why);
    }
    // The other half (WX.6): with the spinners gone and the held processor idle, a wake of a
    // partition-2 thread inside partition 2's window kicks it. Tried in up to 20 frames, since a
    // look at the phase and the wake are not one instant; a wake that missed the window is the
    // unkicked kind and is not counted here.
    // Exercise the held CPU's pick recorder during WX.6 so the first
    // time through it (including translation under TCG) does not fall
    // between WN.4's pick and the thread's first instruction. Each WN.4
    // attempt still resets the count after the thread has settled.
    TRACE_TASK.store(woken.id, Ordering::Relaxed);
    TRACING.store(true, Ordering::Release);
    let kicked = windows::kicked();
    let epoch = EPOCH.load(Ordering::Acquire);
    for _ in 0..20 {
        if windows::kicked() != kicked {
            break;
        }
        let at = crate::timer::now_nanos();
        let phase = at.saturating_sub(epoch) % MAJOR;
        let middle = MS + MS / 2;
        super::sleep_for((middle + MAJOR - phase) % MAJOR);
        super::wake(&woken);
        super::sleep_for(MAJOR);
    }
    TRACING.store(false, Ordering::Release);
    // WN.4: a wake of the partition-2 thread in partition 0's window, on the held processor with
    // nothing of partition 0 to run, sends no kick (the processor stays halted) and the thread
    // first runs at partition 2's window's start in that frame, its delay printed. Tried in up to
    // `TRIES` frames, since a look at the phase and the wake are not one instant.
    // Aimed at 0.3 ms into a frame by a sleep to [`AIM_SPIN`] before it and a spin on the check's
    // own processor, never the held one, bounded by the aim (ledger 10823 D5): a halted vCPU's
    // wake under a starved host came 1 to 4.6 ms late on x86-64 (K9 §4), the spin costs it
    // nothing. A look that still came late is used up to [`LOOK_BY`] into the frame; past it the
    // attempt makes no wake and is counted.
    let mut halted = None;
    let mut missed = (0_u64, 0_u64, 0_u64, 0_u64);
    let mut stalled = 0_u64;
    let mut awake = 0_u64;
    for _ in 0..TRIES {
        // F-150: every attempt wakes the thread asleep. One whose last wake was not waited for
        // (a wake stamped outside partition 0's window) may still be runnable when a stall held
        // the processor; it is waited for, 20 frames at most, and a thread that never sleeps
        // again fails by name.
        let settle_by = crate::timer::now_nanos() + 20 * MAJOR;
        while !settled(held, &woken) {
            if crate::timer::now_nanos() > settle_by {
                return Err("windows: the WN.4 thread did not sleep again within 20 frames");
            }
            super::sleep_for(MS);
        }
        let now = crate::timer::now_nanos();
        let phase = now.saturating_sub(epoch) % MAJOR;
        let mut aim = now + (3 * MS / 10 + MAJOR - phase) % MAJOR;
        if aim < now + AIM_SPIN + MS {
            aim += MAJOR;
        }
        super::sleep_for(aim - AIM_SPIN - now);
        if on_held() {
            missed.3 += 1;
            continue;
        }
        while crate::timer::now_nanos() < aim {
            core::hint::spin_loop();
        }
        let at = crate::timer::now_nanos();
        let phase = at.saturating_sub(epoch) % MAJOR;
        if phase >= LOOK_BY {
            missed.0 += 1;
            missed.1 = missed.1.max(at - aim);
            continue;
        }
        let window_start = at - phase + MS;
        // F-150: at the wake's instant again, the premise of the kick's judgement: the thread
        // asleep. Not so, the attempt is not made and is counted.
        if !settled(held, &woken) {
            awake += 1;
            continue;
        }
        WOKEN_AT.store(0, Ordering::Release);
        let before = windows::unkicked();
        let kicked_before = windows::kicked();
        TRACE_TAKEN.store(0, Ordering::Release);
        TRACING.store(true, Ordering::Release);
        super::wake(&woken);
        // WU.4: the attempt counts only when the wake's own stamp, not the look's, lies inside
        // [0, 1) ms of the frame, partition 0's window.
        let woke = crate::timer::now_nanos();
        if woke >= window_start || woke < window_start - MS {
            missed.2 += 1;
            continue;
        }
        // WZ.7 (b): until partition 2's window opens, the held processor's window-aware
        // `has_work` reads false with the partition-2 task queued. The idle loop halts exactly
        // when `has_work` reads false (`sched::idle`'s look, masked), so these reads are WN.4's
        // "no spin" by that path; one that read true fails by name.
        let mut quiet = 0_u64;
        let mut looks = 0_u64;
        while crate::timer::now_nanos().saturating_add(100 * US) < window_start {
            looks += 1;
            let (gap, busy) = look(held);
            if busy {
                // WS.1: its figures; no stamp yet, so the wake's and the look's.
                crate::println!(
                    "  windows  WN.4 attempt: woken at {} ns, window from {} ns, look {looks} at {} ns",
                    woke.saturating_sub(epoch),
                    window_start.saturating_sub(epoch),
                    crate::timer::now_nanos().saturating_sub(epoch)
                );
                return Err(
                    "windows: in partition 0's window the held processor read the partition-2 task as work",
                );
            }
            quiet += u64::from(gap);
            super::sleep_for(50 * US);
        }
        // It runs at its window's start; under TCG that pick may come tens of ms late (WX.4), so
        // the wait for its stamp is 20 frames, past which it never ran.
        let until = crate::timer::now_nanos() + 20 * MAJOR;
        super::sleep_for(MAJOR);
        while WOKEN_AT.load(Ordering::Acquire) == 0 && crate::timer::now_nanos() < until {
            super::sleep_for(MS);
        }
        let ran = WOKEN_AT.load(Ordering::Acquire);
        TRACING.store(false, Ordering::Release);
        // WR.4 (ledger 7648): a wake in the last 100 us before the window leaves no time to look,
        // so it is not an attempt; its stamp was waited for above, so the next starts clean.
        if looks == 0 {
            missed.2 += 1;
            continue;
        }
        // WS.1 (ledger 7645): every failure of this attempt prints its figures first.
        let end = window_start + 2 * MS;
        let fail = |why: &'static str| {
            print_attempt(ran, window_start, end, epoch, (woke, looks, quiet));
            print_traced(epoch, &traced(ran).0);
            Err(why)
        };
        if ran == 0 {
            return fail("windows: a task woken in partition 0's window never ran");
        }
        // Never before its window: the halt held.
        if ran < window_start {
            return fail("windows: a task woken in partition 0's window ran before its own");
        }
        // Past its window's end: on x86-64, whose timer is honest, never (WU.3); on AArch64 by
        // ledger 7645 WS.2, which corrects 7614 WU.3's "in its frame".
        if ran >= end {
            // F-148: on x86-64, whose timer is honest, a stamp past the window is a run outside
            // it unless the held processor's own picks measured a stall across every window of
            // the task it missed: none inside it, the first after its start more than 2 ms past
            // a deadline asked no later than that start, and the task picked in a later window
            // of its own. Such an attempt is not counted, its figures printed, and the boot's
            // time reads NOT JUDGED (10800 W4); the next is tried.
            if crate::arch::WINDOW_TIMER_HONEST {
                let (picks, kept) = traced(ran);
                let attempt = Attempt {
                    start: window_start,
                    length: 2 * MS,
                    major: MAJOR,
                    stall: CLEAN,
                    guest: crate::arch::window_check_under_hypervisor(),
                };
                let frames = match late_run(attempt, ran, &picks, kept) {
                    Ok(frames) => frames,
                    Err(why) => return fail(why),
                };
                print_attempt(ran, window_start, end, epoch, (woke, looks, quiet));
                print_traced(epoch, &picks);
                crate::println!(
                    "  {TIME_NOT_JUDGED} in this boot: WN.4's attempt woken at {} ns ran {} ns after its window's start, the held processor stalled across {frames} of partition 2's windows by its own picks (a stall of the host, F-148); not counted",
                    woke.saturating_sub(epoch),
                    ran - window_start
                );
                stalled += 1;
                continue;
            }
            if let Err(why) = late_stamp(ran, window_start, epoch) {
                return fail(why);
            }
        }
        // Two sentences (ledger 7639 WT.4): a kick decided and sent, or no kick decided at all,
        // neither the filter's suppression nor a kick (a wake that needed none, or one placed
        // elsewhere with no note).
        if windows::unkicked() == before {
            if windows::kicked() != kicked_before {
                return fail("windows: a wake in partition 0's window kicked the halted processor");
            }
            return fail(
                "windows: a wake in partition 0's window decided no kick, suppressed or sent",
            );
        }
        if quiet == 0 {
            return fail(
                "windows: has_work was never read false in partition 0's window with the partition-2 task queued",
            );
        }
        halted = Some((ran - window_start, quiet));
        break;
    }
    TRACING.store(false, Ordering::Release);
    // WZ.7 (a), as ledger 10823 D5 amends it: an attempt whose wake landed inside [0, 1) ms of
    // the frame is judged; with none in `TRIES` the case neither passes nor fails, it prints the
    // looks' lateness and reads NOT JUDGED for this boot (10800 W4).
    let wn4 = match halted {
        Some((halted, quiet)) => alloc::format!(
            "one in partition 0's window run {halted} ns after its window's start (has_work read false {quiet} times before it, {stalled} attempts before it stalled across their window and not counted)"
        ),
        None => {
            crate::println!(
                "  {TIME_NOT_JUDGED} in this boot: WN.4 made no wake that counted in {TRIES} frames: {} looks past {LOOK_BY} ns into the frame (worst {} ns after the aim), {} wakes stamped outside partition 0's window or with no time to look, {} on the held processor, {stalled} run late across a stall of the held processor, {awake} with the thread not asleep at the wake",
                missed.0,
                missed.1,
                missed.2,
                missed.3
            );
            alloc::format!("WN.4 NOT JUDGED ({} of {TRIES} looks late)", missed.0)
        }
    };
    STOP_K.store(true, Ordering::Release);
    super::wake(&woken);
    wait_until_gone(&woken, 2_000 * MS).map_err(|_| "windows: a check thread did not end")?;
    let kicked = windows::kicked() - kicked;
    if kicked == 0 {
        return Err("windows: no wake into the open window's partition kicked its processor");
    }
    let (worst, _) = windows::overruns();
    HELD.store(usize::MAX, Ordering::Release);
    windows::uninstall_check(held).map_err(Refused::says)?;
    let unkicked = windows::unkicked() - unkicked;
    let arms = ARMS.load(Ordering::Acquire);
    judge_arms(arms)?;
    if arms == 0 {
        return Err("windows: no arm on the held processor was judged");
    }
    let floored = FLOORED.load(Ordering::Acquire);
    if judged.windows == 0 {
        return Err("windows: no window's end was judged");
    }
    if gaps == 0 {
        return Err("windows: no look found the held processor in a gap with work queued");
    }
    if unkicked == 0 {
        return Err("windows: no wake into another partition's window was left unkicked");
    }
    if OFFERED_ACROSS.load(Ordering::Acquire) != 0 {
        return Err("windows: steal could take a task of a partition whose window was not open");
    }
    let offered = OFFERED.load(Ordering::Acquire);
    if offered == 0 {
        return Err("windows: no look found a task steal could take");
    }
    // The judged figure is the time run past the end, the last sample outside less the end
    // (WH.1), with the pick's distance beside it; a pick late past the bound after a last sample
    // within it is a stall, counted (WH.2); the start delay of an end with nothing running is
    // counted, never judged (WJ.2).
    let (over, end, first, last, late, pick_past) = judged.worst;
    let (delay, delay_at) = judged.start_delay;
    let (stalls, (stall, stall_at)) = (judged.stalls, judged.stall_worst);
    let late_worst = judged.late_worst;
    let (frame_late, frame_late_worst) = (judged.frame_late, judged.frame_late_worst);
    // x86-64 judges the worst overrun where its timer is honest (WX.4), over the windows a task
    // ran past (WJ.1: an overrun is time run past the window, H.SCHED.26); AArch64 prints it.
    if crate::arch::WINDOW_TIMER_HONEST && measured.clean() && over > SLACK {
        crate::println!(
            "  windows  worst run {over} ns past the end at {end} ns (outside {first}..{last}, pick {pick_past} ns past, lateness {late} ns), bound {SLACK} ns; {stalls} stalls after the window's end (worst pick {stall} ns past at {stall_at}); worst start delay {delay} ns at {delay_at} (processor idle at the end)"
        );
        return Err("windows: a window's end was overrun past its bound");
    }
    let picks = ring_len();
    let timing = if measured.clean() {
        "time judged by the stamps (no pick more than 2 ms late)"
    } else {
        "time NOT JUDGED in this boot"
    };
    let bound = if !measured.clean() {
        "overrun NOT JUDGED in this boot (a stall measured)"
    } else if crate::arch::WINDOW_TIMER_HONEST {
        "within 500 us"
    } else {
        "overrun not judged on AArch64 (no honest timer under TCG; BACKLOG `schedule=windows`' 500 us overrun bound on AArch64)"
    };
    Ok(alloc::format!(
        "two partitions' windows of 2 and 3 ms on processor {held}: each ran only in its own and \
         past its end only until the pick that ended it ({} windows judged, {} with samples \
         outside), the gap idled ({gaps} looks), a higher level first and equals in turn by the class's {picks} picks, {timing}, \
         {unkicked} wakes across unkicked, {kicked} in kicked, {wn4}, \
         {arms} arms asked the window's end or a quantum's, {floored} of them armed at the 20 us \
         floor, their lateness up to 20 us, {hand_over}, {offered} looks offered steal only the \
         open window's partition; worst run {over} ns past the end at {end} ns (outside {first}..{last}, pick {pick_past} ns past, lateness {late} ns), \
         {stalls} stalls after the window's end (worst pick {stall} ns past at {stall_at}, counted, not judged), \
         worst start delay {delay} ns at {delay_at} (processor idle at the end, counted, not judged), \
         worst lateness {late_worst} ns, {frame_late} picks more than a frame late (worst {frame_late_worst} ns), {bound}; worst overrun {worst} ns over all processors; {} \
         fair-class cases left out",
        judged.windows,
        judged.outside,
        super::check::FAIR_ONLY.len()
    ))
}

/// After the boot's seal: every refusal a sealed frame owes (L.sched.160).
///
/// # Errors
///
/// The sentence of the first refusal not made.
///
/// Verifies: H.SCHED.27, L.sched.160, L.sched.170
pub fn after_seal() -> Result<(), &'static str> {
    let w = Window {
        partition: 1,
        offset_ns: 0,
        length_ns: MS,
    };
    if !windows::every_row_installed() {
        return Err("windows: a processor reads the merged set after the seal");
    }
    // A processor coming back takes its sealed row (L.sched.170): each in service holds one, by
    // the body `put_back_in_service` asks.
    for cpu in (0..crate::smp::count()).filter(|&cpu| super::in_service(cpu)) {
        if !windows::may_return(cpu) {
            return Err("windows: a processor with its sealed row may not come back");
        }
    }
    expect(
        windows::set_window_boot(0, w),
        Refused::Sealed,
        "windows: a window after the seal was accepted",
    )?;
    expect(
        windows::seal(MAJOR),
        Refused::Sealed,
        "windows: a second seal was accepted",
    )?;
    expect(
        windows::install_check(&CHECK, 0, MAJOR, 0),
        Refused::Sealed,
        "windows: a check's frame was installed after the seal",
    )?;
    expect(
        windows::uninstall_check(0),
        Refused::Sealed,
        "windows: a frame was taken off after the seal",
    )?;
    let job = job::root().new_child().map_err(|_| "windows: no job")?;
    expect(
        windows::assign(&job, 2),
        Refused::Sealed,
        "windows: a job took a partition the sealed frame does not name",
    )?;
    #[cfg(ferrix_frame = "staggered")]
    staggered::run()?;
    Ok(())
}

/// `frame=staggered`'s cases, after the boot's seal (K9 §5.3, ledger 11394 K2, K3): the seal's
/// refusals of L.sched.159 hold for the staggered frame's own rows, through the body the seal
/// calls; and a partition-0 task waiting on a processor in partition 1's window is pulled by a
/// processor in its partition-0 window, through the steal the idle loop runs.
#[cfg(ferrix_frame = "staggered")]
mod staggered {
    use core::sync::atomic::{AtomicU64, Ordering};

    use ferrix_sched_windows::frame::{FLOOR_NS, Refusal, Window};

    use super::super::windows::{self, Refused};
    use super::super::{domain_cpus, in_service, sleep_for, spawn_on, this_cpu, wait_until_gone};
    use super::{SCRATCH, US, expect};

    /// Attempts at the pull; it passes when one was pulled, and says how many.
    const ATTEMPTS: usize = 20;

    /// The processor each attempt's task ran on, and when, by attempt; `u64::MAX` for not yet.
    static RAN_ON: [AtomicU64; ATTEMPTS] = [const { AtomicU64::new(u64::MAX) }; ATTEMPTS];
    static RAN_AT: [AtomicU64; ATTEMPTS] = [const { AtomicU64::new(0) }; ATTEMPTS];

    /// The pulled task: where and when it first ran.
    fn pulled(attempt: usize) {
        let at = crate::timer::now_nanos();
        let cpu = this_cpu().map_or(u64::MAX - 1, |cpu| {
            u64::try_from(cpu).unwrap_or(u64::MAX - 1)
        });
        if let (Some(on), Some(when)) = (RAN_ON.get(attempt), RAN_AT.get(attempt)) {
            when.store(at, Ordering::Relaxed);
            on.store(cpu, Ordering::Release);
        }
    }

    /// The processors in service, in order, and how many.
    fn cpus() -> ([usize; 64], usize) {
        let mut list = [0; 64];
        let mut n = 0;
        for cpu in (0..crate::smp::count().min(64)).filter(|&cpu| in_service(cpu)) {
            if let Some(slot) = list.get_mut(n) {
                *slot = cpu;
                n += 1;
            }
        }
        (list, n)
    }

    /// L.sched.159 for the staggered frame (K3): its own rows seal; the same rows with one
    /// processor's partition-0 window 100 us short of the floor, or with none, are refused by name.
    fn seal_refusals() -> Result<(), &'static str> {
        SCRATCH.clear();
        windows::fill_staggered(&SCRATCH).map_err(|_| "windows: the staggered rows did not set")?;
        windows::check_seal(&SCRATCH, windows::MAJOR_NS)
            .map_err(|_| "windows: the staggered frame's own rows did not seal")?;
        let (list, n) = cpus();
        let last = *list
            .get(n.saturating_sub(1))
            .ok_or("windows: no processor")?;
        let k = u64::try_from(n.saturating_sub(1)).unwrap_or(0);
        let start = windows::staggered_start(k, u64::try_from(n).unwrap_or(1));
        for zero in [Some(FLOOR_NS - 100 * US), None] {
            SCRATCH.clear();
            // Every other processor its staggered row; the last its partition 1 alone, with a
            // short partition-0 window or none.
            for &cpu in list.iter().take(n.saturating_sub(1)) {
                let row_k = list.iter().position(|&other| other == cpu).unwrap_or(0);
                let s = windows::staggered_start(
                    u64::try_from(row_k).unwrap_or(0),
                    u64::try_from(n).unwrap_or(1),
                );
                set(cpu, 1, 0, s)?;
                set(cpu, 0, s, FLOOR_NS)?;
                set(cpu, 1, s + FLOOR_NS, windows::MAJOR_NS - s - FLOOR_NS)?;
            }
            match zero {
                Some(short) => {
                    set(last, 1, 0, start)?;
                    set(last, 0, start, short)?;
                    set(last, 1, start + short, windows::MAJOR_NS - start - short)?;
                }
                None => set(last, 1, 0, windows::MAJOR_NS)?,
            }
            expect(
                windows::check_seal(&SCRATCH, windows::MAJOR_NS),
                Refused::Frame(Refusal::NoPartitionZero),
                "windows: a staggered frame with a processor short of its partition-0 floor sealed",
            )?;
        }
        SCRATCH.clear();
        Ok(())
    }

    /// One window into the scratch frame; a zero length is no window.
    fn set(cpu: usize, partition: u8, offset_ns: u64, length_ns: u64) -> Result<(), &'static str> {
        if length_ns == 0 {
            return Ok(());
        }
        windows::set_window(
            &SCRATCH,
            cpu,
            Window {
                partition,
                offset_ns,
                length_ns,
            },
        )
        .map_err(|_| "windows: a staggered case's window was refused")
    }

    /// K2: from this partition-0 thread, in its processor's partition-0 window, start a
    /// partition-0 task on the processor whose partition-0 window comes last (the one before
    /// this one's), which is in partition 1's window then; it is pulled when it first runs on
    /// another processor before that processor's next partition-0 window. Returns how many of
    /// [`ATTEMPTS`] were pulled, the worst and the best wait from the start to the first run.
    fn pull() -> Result<(usize, u64, u64), &'static str> {
        let (list, n) = cpus();
        let anywhere = *domain_cpus().ok_or("windows: no domain")?;
        let major = windows::MAJOR_NS;
        let (mut got, mut worst, mut best) = (0, 0, u64::MAX);
        for attempt in 0..ATTEMPTS {
            let here = this_cpu().ok_or("windows: no processor")?;
            let k = list
                .iter()
                .take(n)
                .position(|&cpu| cpu == here)
                .unwrap_or(0);
            let victim_k = (k + n - 1) % n;
            let victim = *list.get(victim_k).ok_or("windows: no processor")?;
            let start = crate::timer::now_nanos();
            let phase = windows::phase_at(start).ok_or("windows: no sealed frame")?;
            let victim_zero = windows::staggered_start(
                u64::try_from(victim_k).unwrap_or(0),
                u64::try_from(n).unwrap_or(1),
            );
            // The victim's next partition-0 window, absolute.
            let victim_next = start + (victim_zero + major - phase) % major;
            let task = spawn_on(
                "win-pull",
                pulled,
                attempt,
                ferrix_sched::NICE_0_WEIGHT,
                victim,
                anywhere,
            )
            .map_err(|_| "windows: no thread for the pull")?;
            wait_until_gone(&task, 20 * major)?;
            let on = RAN_ON
                .get(attempt)
                .map_or(u64::MAX, |on| on.load(Ordering::Acquire));
            let at = RAN_AT
                .get(attempt)
                .map_or(0, |at| at.load(Ordering::Relaxed));
            if Some(on) != u64::try_from(victim).ok() && on < u64::MAX - 1 && at < victim_next {
                got += 1;
                let waited = at.saturating_sub(start);
                worst = worst.max(waited);
                best = best.min(waited);
            }
            // Into a later frame's window, so the attempts do not fall alike.
            sleep_for(major + major / 7);
        }
        Ok((got, worst, best))
    }

    /// Both cases; the pull's line.
    pub(super) fn run() -> Result<(), &'static str> {
        seal_refusals()?;
        let (_, n) = cpus();
        if n < 2 {
            crate::println!("  windows  staggered: the pull NOT RUN: one processor in service");
            return Ok(());
        }
        let (got, worst, best) = pull()?;
        if got == 0 {
            return Err(
                "windows: no partition-0 task was pulled from a processor in partition 1's window",
            );
        }
        crate::println!(
            "  windows  staggered: L.sched.159 held for its rows; a partition-0 task pulled from a processor in partition 1's window by one in its partition-0 window in {got} of {ATTEMPTS} attempts, from its start to its first run {} to {} us",
            best / 1_000,
            worst / 1_000
        );
        Ok(())
    }
}
