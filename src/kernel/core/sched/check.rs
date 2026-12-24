//! Stage 5's exit criterion.
//!
//! Four checks, and the last is the stage's own. The first shows a task can
//! be created, run, and cleaned up after. The second shows a sleep is a
//! sleep: the task is off the run queue and the processor is free, and it
//! comes back when it said it would. The third runs a thousand of them at
//! once and requires every stack back afterwards. The fourth measures
//! fairness against the bound EEVDF actually promises, rather than against
//! the eye.
//!
//! # Why the fairness check measures real service
//!
//! The scheduler's own virtual time is the thing under test, so a check
//! written in terms of it could only prove it is self-consistent. What is
//! measured instead is nanoseconds of CPU, counted by the same clock stage 3
//! calibrated, against each task's weighted share of what the group received.
//! The difference is the task's lag, and EEVDF's guarantee is that it stays
//! inside one request.
//!
//! A request is the slice, plus however late the timer cut it — under an
//! emulator whose host can deschedule a whole virtual processor, that lateness
//! is not a rounding error. So the bound is not a constant: each processor
//! adds up every overrun it served while the window was open, and the check
//! requires that processor's worst lag to be inside a slice plus that sum. The
//! sum rather than the worst one, because each overrun is time one task was
//! charged without being chosen for it, and nothing stops them all landing on
//! the same task. And the lags are levelled when the window opens, because
//! what a processor was charged *before* the window is not the window's to
//! repay: a host stall while the first spinner ran alone left its siblings
//! owed sixteen milliseconds, EEVDF paid them inside the window, and the
//! check read the payment as a violation. Both numbers go in the boot log,
//! because a bound that moves is only honest if it is printed.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use ferrix_sched::{CpuSet, LOAD_SCALE, NICE_0_WEIGHT, weight_of_nice};
use ferrix_sync::IrqControl;

use super::task::{BLOCKED, Task};
use super::{MIN_SLICE_NS, SLICE_NS, WaitQueue};
use crate::smp::Topology;

/// Threads the many-task check runs.
const THREADS: u64 = 1000;

/// Rounds of arithmetic each one does: bounded work, and enough of it that a
/// processor which took a share of the thousand is busy for long enough to be
/// worth stealing from.
const WORK_ROUNDS: u64 = 20_000;

/// Spinners per processor in the fairness check.
const SPINNERS_PER_CPU: usize = 3;

/// How long the fairness window stays open.
const WINDOW_NANOS: u64 = 150_000_000;

/// How long the sleep check sleeps.
const SLEEP_NANOS: u64 = 20_000_000;

/// How many times [`a_running_processor_is_not_idle`] sleeps and looks.
const IDLE_LOOKS: u32 = 20;

/// How long each of those sleeps is: long enough that the processor halts.
const IDLE_LOOK_SLEEP_NANOS: u64 = 1_000_000;

/// How long to watch confined tasks for a processor they should never reach.
const AFFINITY_WATCH_NANOS: u64 = 60_000_000;

/// How long to let a load average settle before reading it.
///
/// Three of `ferrix_sched`'s 33-millisecond half-lives, which takes a
/// permanently busy processor to about seven eighths of full — comfortably
/// past the half the check asks for, and not the near-perfect convergence it
/// used to wait for.
///
/// **Guest milliseconds are expensive.** Every one of them is emulated, and
/// this file's sleeps are what took the armv7a boot test from 23 seconds to
/// 64 against a 120-second timeout. A check that is three times more precise
/// than its own threshold needs is not three times better, it is three times
/// closer to a boot test that fails on a busy machine.
const LOAD_SETTLE_NANOS: u64 = 100_000_000;

/// How long to give periodic balancing to notice an imbalance.
///
/// Balancing runs at most once every 16 milliseconds per processor and moves
/// one task each time, so this is still several chances per processor rather
/// than one — enough to level a queue that is a few tasks too long, which is
/// what the check builds.
const BALANCE_SETTLE_NANOS: u64 = 120_000_000;

/// How long a wait loop gives the machine before calling it wedged.
///
/// Wall-clock rather than a spin count, because the wait blocks rather than
/// spins: what is being waited for is a thousand tasks getting through their
/// work, and how many times *this* task is woken meanwhile says nothing about
/// how long that took. Generous, because under an emulator it genuinely is;
/// finite, because a scheduler that has lost a task should be a sentence in
/// the boot log rather than the boot test's timeout.
const PATIENCE_NANOS: u64 = 20_000_000_000;

/// What the checks found, for the boot log.
#[derive(Clone, Copy, Debug, Default)]
pub struct Report {
    /// Threads that ran to completion.
    pub threads: u64,
    /// Context switches made along the way.
    pub switches: u64,
    /// Tasks moved between processors by work stealing.
    pub steals: u64,
    /// Shootdowns taken while the thousand ran and were reaped.
    ///
    /// A thread's kernel stack is given back by invalidating its address on
    /// every processor and waiting for each to answer, so this is the number
    /// that says what one program's threads cost every other program on the
    /// machine. The reaper frees a batch of them under one shootdown
    /// (`crate::sched::REAP_BATCH`), which is why this is far below the
    /// thread count; a boot where it approaches that count is a regression.
    pub shootdowns: u64,
    /// How many processors ran some of the thousand.
    pub processors: u32,
    /// Which ones, as a bit per processor. Printed beside the count because
    /// the count on its own invites being read as a capability: stealing is
    /// opportunistic, and a processor that lost every race for a task is not
    /// a processor that could not have run one. The fairness check below is
    /// the one that requires *every* processor to run something.
    pub processor_mask: u64,
    /// Spinners the fairness check ran.
    pub spinners: usize,
    /// The worst any task's service strayed from its share.
    pub worst_lag: u64,
    /// What that had to stay inside: a slice, plus the worst overrun served.
    pub bound: u64,
    /// How long the sleep check actually slept.
    pub slept: u64,
    /// Guest milliseconds each of the nine checks took, in order.
    pub spent_ms: [u64; 9],
    /// Spawns the placer sent to a processor other than the caller's.
    pub placed_elsewhere: u64,
    /// How many distinct processors new tasks were *placed* on, before any
    /// stealing or balancing could move them.
    pub placed_on: u32,
    /// The busiest and least busy load averages seen while every processor
    /// was running a spinner.
    pub load_high: u64,
    /// The load average of an idle processor, after it has decayed.
    pub load_low: u64,
    /// Tasks periodic balancing moved between processors that were all busy.
    pub balanced: u64,
    /// The slice handed out with one runnable task, and with many.
    pub slice_one: u64,
    /// As above, with the queue full.
    pub slice_many: u64,
}

/// Tasks that have finished a phase.
static DONE: AtomicU64 = AtomicU64::new(0);

/// Tasks in the local wake-up check that have run.
static RAN: AtomicU64 = AtomicU64::new(0);

/// What the workers computed, so their work cannot be optimised away.
static SUM: AtomicU64 = AtomicU64::new(0);

/// Spinners that have started spinning.
static SPINNING: AtomicU64 = AtomicU64::new(0);

/// Tells the spinners to stop.
static STOP: AtomicBool = AtomicBool::new(false);

/// Where the checking task waits for a phase to end.
static FINISHED: WaitQueue = WaitQueue::new();

/// The cases of [`run`] that judge the fair class (shares, weights, slices, lag), left out under
/// `schedule=windows`, where no task is on a fair run queue (ledger 7460 WN.8). Each is named in
/// the boot's `windows` line; `docs/microkernel/K9.md` §4.1 gives each one's reason.
#[cfg(ferrix_schedule = "windows")]
pub(crate) const FAIR_ONLY: &[&str] = &["slice_check", "fairness", "slice_scaling"];

/// Run them.
///
/// # Errors
///
/// The first check that fails, as a sentence.
pub fn run(topology: &Topology) -> Result<Report, &'static str> {
    poison_record()?;
    check_a_last_drop_where_sleeping_is_forbidden()?;
    check_an_early_expiry_does_not_lose_the_next()?;
    let mut report = Report::default();
    // Taken before anything is started, so that what is counted is what these
    // checks' own thousand threads cost: see `Report::shootdowns`.
    let shootdowns_before = crate::smp::shootdowns();
    // Guest milliseconds per phase, collected and printed once at the end
    // rather than as each finishes: these checks cost the armv7a boot test
    // more than every other stage put together, and an attribution nobody can
    // see is one nobody will act on.
    let mut spent = [0u64; 9];
    let mut at = crate::timer::now_nanos();
    // A macro rather than a closure: a closure would borrow `spent` for the
    // whole of the phases below, and releasing that borrow to read it again
    // means either a scope around everything or a `drop` that lints.
    macro_rules! mark {
        ($index:expr) => {{
            let now = crate::timer::now_nanos();
            if let Some(slot) = spent.get_mut($index) {
                *slot = now.saturating_sub(at) / 1_000_000;
            }
            at = now;
        }};
    }

    super::borrow_check::installed(topology)?;
    one_task()?;
    describes_itself()?;
    a_reaper_without_memory_frees_one_at_a_time(topology)?;
    the_dead_are_freed_with_no_processor_idle(topology)?;
    a_dead_task_is_not_filed_as_a_sleeper()?;
    made_runnable_here_runs_without_another_interrupt()?;
    super::preempt_check::run(topology)?;
    a_running_processor_is_not_idle_across_switches(topology)?;
    a_drained_waiter_survives_its_last_look()?;
    a_waiter_drained_as_it_is_listed_is_woken(topology)?;
    super::mark_check::run(topology)?;
    super::deadline_check::run()?;
    #[cfg(not(ferrix_schedule = "windows"))]
    super::slice_check::run(topology)?;
    super::affinity_check::run(topology)?;
    mark!(0);
    sleeping(&mut report)?;
    a_running_processor_is_not_idle()?;
    mark!(1);
    many_tasks(topology, &mut report)?;
    mark!(2);
    #[cfg(not(ferrix_schedule = "windows"))]
    fairness(topology, &mut report)?;
    mark!(3);
    placement(topology, &mut report)?;
    mark!(4);
    affinity_is_obeyed(topology)?;
    mark!(5);
    load_tracking(topology, &mut report)?;
    mark!(6);
    a_pulled_task_runs(topology)?;
    balancing(topology, &mut report)?;
    mark!(7);
    #[cfg(not(ferrix_schedule = "windows"))]
    slice_scaling(&mut report)?;
    a_woken_task_is_placed_on_an_idle_processor(topology)?;
    a_wakee_is_pulled_onto_its_wakers_processor(topology)?;
    super::borrow_check::run(topology)?;
    mark!(8);
    // The last `mark!` advances `at` for a phase that never comes; reading it
    // here is what says so, rather than an allow.
    let _ = at;
    report.spent_ms = spent;

    let summary = super::summary();
    report.switches = summary.switches;
    report.steals = summary.steals;
    report.shootdowns = crate::smp::shootdowns().saturating_sub(shootdowns_before);
    super::check_invariants()?;
    Ok(report)
}

/// A new task is *placed*, not merely created where its parent happened to be.
///
/// The check is deliberately made before anything can run: it reads where each
/// task was put, not where it ended up. Stealing and balancing would spread
/// these out eventually, and that is exactly what this must not be allowed to
/// pass on — the question is whether the decision was made at all.
fn placement(topology: &Topology, report: &mut Report) -> Result<(), &'static str> {
    let allocations = crate::vmap::usage().allocations;
    let online = topology.online();
    STOP.store(false, Ordering::Release);
    SPINNING.store(0, Ordering::Release);
    DONE.store(0, Ordering::Release);

    let placed_before = super::placed_elsewhere();
    let mut tasks = Vec::with_capacity(online);
    let mut landed = 0u64;

    for _ in 0..online {
        let task = super::spawn("placed", spinner, 0, NICE_0_WEIGHT)?;
        let cpu = task.cpu();
        if cpu < 64 {
            landed |= 1u64 << cpu;
        }
        tasks.push(task);
    }
    report.placed_on = landed.count_ones();

    STOP.store(true, Ordering::Release);
    wait_for(
        || DONE.load(Ordering::Acquire) >= online as u64,
        "a placed task never finished",
    )?;

    // **The decision, not the outcome.** Placement can only be observed where
    // it happens: an idle processor steals a new task within microseconds, so
    // a check that reads `task.cpu()` afterwards is measuring stealing. Tested
    // by removing placement entirely — a check on where the tasks ended up
    // passed regardless, on two processors and on four.
    //
    // This check used to require the tasks to spread over two processors or
    // more, on the premise that every processor was idle. On two processors
    // that premise is false: the task doing the spawning is running on one of
    // them. The first spawn goes to the idle processor, the second finds one
    // task on each and a tie the load average settles in favour of the
    // processor idle longer — both land together, the placer having done
    // exactly the right thing, and the check failed. Deterministically, on
    // hardware, where it was found.
    let placed = super::placed_elsewhere().saturating_sub(placed_before);
    report.placed_elsewhere = placed;
    if online > 1 && placed == 0 {
        crate::console::println!(
            "  place    none of {} spawns chose a processor other than the caller's",
            tasks.len(),
        );
        return Err("placement never sent a new task off the processor that created it");
    }

    reap_to(allocations, "placement")?;
    drop(tasks);
    Ok(())
}

/// A task with an affinity runs only inside it.
///
/// The one property that has to hold even when it costs throughput: a task
/// allowed on two processors of four must never be seen on the other two,
/// however idle they are and however loaded its own are.
fn affinity_is_obeyed(topology: &Topology) -> Result<(), &'static str> {
    let online = topology.online();
    if online < 2 {
        return Ok(());
    }
    let allocations = crate::vmap::usage().allocations;
    STOP.store(false, Ordering::Release);
    SPINNING.store(0, Ordering::Release);
    DONE.store(0, Ordering::Release);

    // Processors 0 and 1 only, and more tasks than that can comfortably hold,
    // so an unconstrained balancer would have every reason to spill them.
    let mut allowed = CpuSet::empty();
    allowed.insert(0).map_err(|_| "no processor 0")?;
    allowed.insert(1).map_err(|_| "no processor 1")?;

    let count = online * 2;
    let mut tasks = Vec::with_capacity(count);
    for index in 0..count {
        tasks.push(super::spawn_on(
            "confined",
            spinner,
            index,
            NICE_0_WEIGHT,
            index % 2,
            allowed,
        )?);
    }

    wait_for(
        || SPINNING.load(Ordering::Acquire) >= count as u64,
        "a confined task never started",
    )?;
    // Long enough for a balancer to have moved them if it were going to:
    // it looks every 16 milliseconds per processor, so this is several looks.
    super::sleep_for(AFFINITY_WATCH_NANOS);
    STOP.store(true, Ordering::Release);
    wait_for(
        || DONE.load(Ordering::Acquire) >= count as u64,
        "a confined task never stopped",
    )?;

    for task in &tasks {
        let ran_on = task.cpus_run_on();
        if ran_on & !0b11 != 0 {
            crate::console::println!("  affinity a task allowed on 0b11 ran on {ran_on:#b}",);
            return Err("a task ran on a processor its affinity excluded");
        }
    }

    reap_to(allocations, "affinity")?;
    drop(tasks);
    Ok(())
}

/// A processor running something reads as loaded; one running nothing decays.
fn load_tracking(topology: &Topology, report: &mut Report) -> Result<(), &'static str> {
    let allocations = crate::vmap::usage().allocations;
    let online = topology.online();
    STOP.store(false, Ordering::Release);
    SPINNING.store(0, Ordering::Release);
    DONE.store(0, Ordering::Release);

    // One spinner pinned to every processor but the last, so the last is the
    // control: the same machine, the same moment, nothing to run.
    let busy_cpus = online.saturating_sub(1).max(1);
    let mut tasks = Vec::with_capacity(busy_cpus);
    for cpu in 0..busy_cpus {
        tasks.push(super::spawn_on(
            "loaded",
            spinner,
            cpu,
            NICE_0_WEIGHT,
            cpu,
            CpuSet::of(cpu),
        )?);
    }
    wait_for(
        || SPINNING.load(Ordering::Acquire) >= busy_cpus as u64,
        "a load-test task never started",
    )?;

    // Several half-lives, so the average is near its steady state rather than
    // still climbing.
    super::sleep_for(LOAD_SETTLE_NANOS);

    let mut lowest_busy = u64::MAX;
    for cpu in 0..busy_cpus {
        let load = super::cpu_report(cpu)
            .ok_or("a processor has no queue")?
            .load;
        lowest_busy = lowest_busy.min(load);
    }
    report.load_high = lowest_busy;
    if online > 1 {
        let idle = super::cpu_report(online - 1).ok_or("a processor has no queue")?;
        report.load_low = idle.load;
    }

    STOP.store(true, Ordering::Release);
    wait_for(
        || DONE.load(Ordering::Acquire) >= busy_cpus as u64,
        "a load-test task never stopped",
    )?;

    // Half full is a generous floor for a processor that has had a task
    // spinning on it for several half-lives; the point is to catch an average
    // that never moves, not to pin down its exact value.
    if report.load_high < LOAD_SCALE / 2 {
        return Err("a processor running a spinner did not read as loaded");
    }
    if online > 1 && report.load_low >= report.load_high {
        return Err("an idle processor read as loaded as a busy one");
    }

    reap_to(allocations, "load tracking")?;
    drop(tasks);
    Ok(())
}

/// Work moves between processors that are all busy.
///
/// The case work stealing cannot reach, and the reason periodic balancing
/// exists: stealing happens when a processor runs out of work, so a machine
/// where no processor ever does is a machine stealing never touches. Every
/// processor here has a spinner pinned to it, so none of them ever idles, and
/// the movable tasks all start on one.
fn balancing(topology: &Topology, report: &mut Report) -> Result<(), &'static str> {
    let online = topology.online();
    if online < 2 {
        return Ok(());
    }
    let allocations = crate::vmap::usage().allocations;
    let before = super::balanced_count();
    STOP.store(false, Ordering::Release);
    SPINNING.store(0, Ordering::Release);
    DONE.store(0, Ordering::Release);

    let everywhere = CpuSet::first(online).map_err(|_| "too many processors for a set")?;
    let movable = online * 2;
    let total = online + movable;

    let mut tasks = Vec::with_capacity(total);
    // The floor: one per processor, pinned, so nothing ever goes idle.
    for cpu in 0..online {
        tasks.push(super::spawn_on(
            "anchor",
            spinner,
            cpu,
            NICE_0_WEIGHT,
            cpu,
            CpuSet::of(cpu),
        )?);
    }

    // **Every anchor must be *running* before the imbalance is created.**
    // Until then the other processors are still idle, and an idle processor
    // steals — so the movable tasks would be spread by the mechanism this
    // check is meant to exclude, and it would pass without periodic balancing
    // existing at all. That is how this check first failed: not because
    // balancing was broken, but because stealing beat it to the work.
    if let Err(problem) = wait_for(
        || SPINNING.load(Ordering::Acquire) >= online as u64,
        "an anchor task never started",
    ) {
        describe_unstarted(&tasks, SPINNING.load(Ordering::Acquire), |index| index);
        return Err(problem);
    }

    // The imbalance: all of them on processor 0, free to move. No processor
    // will go idle from here until STOP, so nothing but `balance` can move
    // them.
    for index in 0..movable {
        tasks.push(super::spawn_on(
            "movable",
            spinner,
            index,
            NICE_0_WEIGHT,
            0,
            everywhere,
        )?);
    }

    if let Err(problem) = wait_for(
        || SPINNING.load(Ordering::Acquire) >= total as u64,
        "a balancing task never started",
    ) {
        // Anchors wanted their own processor; the movable ones were all put
        // on processor 0 and may since have been moved anywhere.
        describe_unstarted(&tasks, SPINNING.load(Ordering::Acquire), |index| {
            if index < online { index } else { 0 }
        });
        return Err(problem);
    }
    super::sleep_for(BALANCE_SETTLE_NANOS);

    let moved = super::balanced_count().saturating_sub(before);
    report.balanced = moved;

    // Sampled while the tasks are still running: after STOP every queue is
    // empty and every load average is on its way to zero, which says nothing
    // about the state the balancer was looking at.
    let mut spread = Vec::with_capacity(online);
    for cpu in 0..online {
        spread.push(super::cpu_report(cpu).map(|report| (report.load, report.queued)));
    }

    STOP.store(true, Ordering::Release);
    wait_for(
        || DONE.load(Ordering::Acquire) >= total as u64,
        "a balancing task never stopped",
    )?;

    if moved == 0 {
        for (cpu, sample) in spread.iter().enumerate() {
            if let Some((load, queued)) = sample {
                crate::console::println!("  balance  cpu {cpu} load {load} queued {queued}");
            }
        }
        crate::console::println!(
            "  balance  {movable} movable tasks stayed on one processor of {online}",
        );
        return Err("no task was balanced away from an overloaded processor");
    }

    reap_to(allocations, "balancing")?;
    drop(tasks);
    Ok(())
}

/// The slice shrinks as more becomes runnable, and stops at the floor.
/// A task's poison record (`docs/MACHINE-CHECK-COPY.md` §3.3): it holds one
/// copy, refuses a second, and is taken empty, with and without the page to
/// signal at; and a copy that consumed poison is recorded only inside a
/// program's system call, signalling the caller only for its own memory,
/// and stops anywhere else (ledger 5283 (1)).
///
/// Verifies: `L.syscall.25`
/// Verifies: `L.syscall.26`
fn poison_record() -> Result<(), &'static str> {
    use crate::syscall::uaccess::{PoisonAction, poison_action};
    let actions = [
        (true, true, PoisonAction::Record { signal: true }),
        (true, false, PoisonAction::Record { signal: false }),
        (false, true, PoisonAction::Stop),
        (false, false, PoisonAction::Stop),
    ];
    if !actions
        .iter()
        .all(|&(in_call, own, action)| poison_action(in_call, own) == action)
    {
        return Err("a copy that consumed poison was not acted on as its context says");
    }
    let record = super::task::PoisonRecord::new();
    let first = record.record(0x9000, Some(0x40_0000));
    let second = record.record(0xa000, None);
    let taken = record.take();
    let empty = record.take();
    let quiet = record.record(0xb000, None) && record.take() == Some((0xb000, None));
    if first && !second && taken == Some((0x9000, Some(0x40_0000))) && empty.is_none() && quiet {
        Ok(())
    } else {
        Err("a task's poison record did not hold one, refuse a second and empty")
    }
}

fn slice_scaling(report: &mut Report) -> Result<(), &'static str> {
    let allocations = crate::vmap::usage().allocations;
    let here = super::current()
        .ok_or("the checking task is not running")?
        .cpu();

    report.slice_one = super::cpu_report(here).ok_or("no queue here")?.slice_ns;

    STOP.store(false, Ordering::Release);
    SPINNING.store(0, Ordering::Release);
    DONE.store(0, Ordering::Release);

    // Enough on this one processor to take the slice to its floor, which the
    // target latency reaches at eight runnable. More would only cost guest
    // milliseconds to demonstrate the same floor.
    let crowd = 8;
    let mut tasks = Vec::with_capacity(crowd);
    for index in 0..crowd {
        tasks.push(super::spawn_on(
            "crowd",
            spinner,
            index,
            NICE_0_WEIGHT,
            here,
            CpuSet::of(here),
        )?);
    }
    wait_for(
        || SPINNING.load(Ordering::Acquire) >= crowd as u64,
        "a crowding task never started",
    )?;
    report.slice_many = super::cpu_report(here).ok_or("no queue here")?.slice_ns;

    STOP.store(true, Ordering::Release);
    wait_for(
        || DONE.load(Ordering::Acquire) >= crowd as u64,
        "a crowding task never stopped",
    )?;

    if report.slice_many >= report.slice_one {
        return Err("the slice did not shrink as the run queue filled");
    }
    if report.slice_many < MIN_SLICE_NS {
        return Err("the slice fell below the floor");
    }

    reap_to(allocations, "slice scaling")?;
    drop(tasks);
    Ok(())
}

/// Tell anything waiting that a counter it might be watching has moved.
///
/// **Every store to a counter a `wait_for` predicate reads must be followed by
/// one of these.** The wait queue is the only thing that can end a wait early;
/// without a notify the waiter sleeps its entire deadline and *then* finds the
/// condition true, so the check passes and costs exactly `PATIENCE_NANOS`.
///
/// That is not hypothetical, and it is why this file needed a comment rather
/// than a convention. `SPINNING` was incremented without one, and all seven
/// waits for "a spinner never started" paid twenty seconds each — around forty
/// seconds of the armv7a boot test, on a run that reported success. It took
/// per-phase timings to see it at all, because a silent tax looks exactly like
/// a slow machine.
fn notify() {
    FINISHED.wake_all();
}

/// Count this task as finished, and wake whoever is waiting for the phase.
fn finish() {
    let _ = DONE.fetch_add(1, Ordering::AcqRel);
    notify();
}

/// Bounded work, and a number at the end that nothing can fold away.
fn worker(argument: usize) {
    let mut value = argument as u64 | 1;
    for _ in 0..WORK_ROUNDS {
        value = value.wrapping_mul(2_654_435_761).rotate_left(7) ^ 0x9E37_79B9;
    }
    let _ = SUM.fetch_add(value & 0xFF, Ordering::Relaxed);
    finish();
}

/// Run until told to stop, never blocking: the only way one of these gets off
/// its processor is by being preempted, which is what the fairness check is
/// about.
fn spinner(_argument: usize) {
    let _ = SPINNING.fetch_add(1, Ordering::AcqRel);
    // The counter every "a spinner never started" wait watches. Without this
    // the waiter has nothing to wake it and sleeps its whole budget.
    notify();
    while !STOP.load(Ordering::Acquire) {
        core::hint::spin_loop();
    }
    finish();
}

/// Wait for `ready`, giving the processor up meanwhile, and give up rather
/// than hang if it never becomes true.
fn wait_for(ready: impl FnMut() -> bool, what: &'static str) -> Result<(), &'static str> {
    let deadline = crate::timer::now_nanos().saturating_add(PATIENCE_NANOS);
    if FINISHED.wait_until_deadline(ready, deadline) {
        Ok(())
    } else {
        Err(what)
    }
}

/// Free every exited task's stack, and require the arena to come back to
/// where it started.
fn reap_to(allocations: usize, what: &str) -> Result<(), &'static str> {
    // Still a yielding loop, and deliberately: reaping is work *this* task
    // does, so it has to keep being given the processor to do it. Blocking
    // here would wait for something nobody is going to do.
    let deadline = crate::timer::now_nanos().saturating_add(PATIENCE_NANOS);
    loop {
        let _ = super::reap();
        if crate::vmap::usage().allocations <= allocations {
            return Ok(());
        }
        if crate::timer::now_nanos() >= deadline {
            let usage = crate::vmap::usage();
            crate::console::println!(
                "  tasks    after {what}: arena holds {} allocations, expected {allocations}",
                usage.allocations,
            );
            return Err("a task's stack was never given back");
        }
        super::give_way();
    }
}

/// One task runs, computes what it was given, exits, and is cleaned up after.
fn one_task() -> Result<(), &'static str> {
    let allocations = crate::vmap::usage().allocations;
    DONE.store(0, Ordering::Release);
    SUM.store(0, Ordering::Release);

    let task = super::spawn("check-one", worker, 1, NICE_0_WEIGHT)?;
    wait_for(
        || DONE.load(Ordering::Acquire) >= 1,
        "a single task never finished",
    )?;
    if SUM.load(Ordering::Acquire) == 0 {
        return Err("a task finished without doing its work");
    }
    if task.switches() == 0 {
        return Err("a task finished without ever being switched to");
    }

    reap_to(allocations, "one task")?;
    drop(task);
    Ok(())
}

/// How far out the woken task's abandoned deadline is: far enough that, if it
/// is filed, the timer does not make the dead task runnable before this check
/// has looked, which would be a crash rather than a sentence.
const ABANDONED_SLEEP_NANOS: u64 = 3_600_000_000_000;

/// A task woken between marking itself blocked and blocking, which then
/// exits, is not filed as a sleeper under the deadline it never slept on.
///
/// The window every wait has: the task is blocked with a deadline set and has
/// not reached `block` yet, and a waker on another processor gets there first.
/// The task makes itself its own waker here, with interrupts masked, so the
/// window is hit every time rather than once in a long while.
fn a_dead_task_is_not_filed_as_a_sleeper() -> Result<(), &'static str> {
    let allocations = crate::vmap::usage().allocations;
    let here = super::current()
        .ok_or("the checking task is not running")?
        .cpu();
    DONE.store(0, Ordering::Release);

    // On this processor, so that once the task is seen dead the switch away
    // from it, which is what files a sleeper, has already been made.
    let task = super::spawn_on(
        "check-woken",
        woken_before_blocking,
        0,
        NICE_0_WEIGHT,
        here,
        CpuSet::of(here),
    )?;
    wait_for(
        || DONE.load(Ordering::Acquire) >= 1 && task.is_dead(),
        "a task woken before it blocked never exited",
    )?;

    // Unfiled before anything is reported, so a failure is a sentence and not
    // a dead task the timer wakes an hour from now.
    if super::unfile_sleeper(&task) {
        return Err("a dead task was filed as a sleeper under a deadline it abandoned");
    }

    reap_to(allocations, "a woken task")?;
    drop(task);
    Ok(())
}

/// Set a deadline and block, and be woken before blocking: what a waiter looks
/// like when its waker wins the race to `block`. Then exit.
fn woken_before_blocking(_argument: usize) {
    if let Some(me) = super::current() {
        let saved = <crate::arch::Irq as IrqControl>::disable();
        me.set_sleep_deadline(crate::timer::now_nanos().saturating_add(ABANDONED_SLEEP_NANOS));
        me.set_state(BLOCKED);
        super::wake(&me);
        <crate::arch::Irq as IrqControl>::restore(saved);
    }
    finish();
}

/// How long the checking task spins, never yielding, for a task it made
/// runnable on its own processor to get a turn.
const LOCAL_WAKE_PATIENCE_NANOS: u64 = 200_000_000;

/// A task spawned or woken onto the processor that did it runs without any
/// other interrupt arriving there.
///
/// The spawner and the waker are this task, which spins while it waits. That
/// is a task in a system call or a kernel thread, which is where a spawn or a
/// wake-up onto its own processor comes from. It leaves through no interrupt
/// exit, the one place a reschedule request was read. A processor running
/// one task has its timer stopped, and a spin lets nothing else in, so only
/// the scheduler's own arrangements can get the new task a turn. Each half
/// begins with a yield, which re-arms this processor's timer for what is on
/// it now. A timer still armed for an earlier sleep would rescue the task for
/// the wrong reason.
///
/// Verifies: L.sched.52
fn made_runnable_here_runs_without_another_interrupt() -> Result<(), &'static str> {
    let allocations = crate::vmap::usage().allocations;
    let here = super::current()
        .ok_or("the checking task is not running")?
        .cpu();
    RAN.store(0, Ordering::Release);
    DONE.store(0, Ordering::Release);

    super::yield_now();
    let spawned = super::spawn_on(
        "check-spawned",
        count_a_run,
        0,
        NICE_0_WEIGHT,
        here,
        CpuSet::of(here),
    )?;
    if !spin_until(|| RAN.load(Ordering::Acquire) >= 1) {
        return Err(
            "a task spawned onto its creator's processor waited for an unrelated interrupt",
        );
    }
    // **Its stack given back before the second half, not after.** Freeing a
    // stack invalidates every processor's translations, and on x86-64 that is
    // an interrupt sent to each of them. An idle processor that reaps the
    // first task during the second half's spin sends one here, and its exit
    // makes the decision the second half is asking the scheduler to arrange,
    // passing with the fix reverted. That is what this check first did.
    wait_for(
        || DONE.load(Ordering::Acquire) >= 1,
        "a locally spawned task never finished",
    )?;
    reap_to(allocations, "a locally spawned task")?;

    let parked = super::spawn_on(
        "check-parked",
        park_then_count_a_run,
        0,
        NICE_0_WEIGHT,
        here,
        CpuSet::of(here),
    )?;
    // Off the queue, not only marked: this task runs again only once the
    // parked one has been switched away from, so both are true by then.
    wait_for(
        || parked.state() == BLOCKED && !parked.is_queued(),
        "a task that blocked itself never left its run queue",
    )?;
    super::yield_now();
    super::wake(&parked);
    if !spin_until(|| RAN.load(Ordering::Acquire) >= 2) {
        return Err("a task woken onto its waker's processor waited for an unrelated interrupt");
    }

    wait_for(
        || DONE.load(Ordering::Acquire) >= 2,
        "a locally woken task never finished",
    )?;
    reap_to(allocations, "local wake-ups")?;
    drop((spawned, parked));
    Ok(())
}

/// Spin, with interrupts on and without yielding, until `ready` or
/// [`LOCAL_WAKE_PATIENCE_NANOS`] passes. Answers whether `ready` was the
/// reason.
fn spin_until(mut ready: impl FnMut() -> bool) -> bool {
    let deadline = crate::timer::now_nanos().saturating_add(LOCAL_WAKE_PATIENCE_NANOS);
    while !ready() {
        if crate::timer::now_nanos() >= deadline {
            return false;
        }
        core::hint::spin_loop();
    }
    true
}

/// The longest a deaf spinner keeps interrupts masked, whether or not it is
/// told to stop. A bound, so that anything that turns out to need that
/// processor's answer, such as a shootdown, is late rather than wedged.
const DEAF_LIMIT_NANOS: u64 = 2_000_000_000;

/// A task pulled onto this processor by balancing gets a turn without any
/// other interrupt arriving here.
///
/// The pull is the same one `balance` makes, made from here. The task pulled
/// waits behind a spinner on another processor that runs with interrupts
/// masked, so that processor can neither run the task first nor be told to.
/// This task then spins without yielding, as a processor's lone task does
/// with its timer stopped, and requires the pulled task to run.
fn a_pulled_task_runs(topology: &Topology) -> Result<(), &'static str> {
    let online = topology.online();
    if online < 2 {
        return Ok(());
    }
    let allocations = crate::vmap::usage().allocations;
    let here = super::current()
        .ok_or("the checking task is not running")?
        .cpu();
    let there = (here + 1) % online;
    STOP.store(false, Ordering::Release);
    SPINNING.store(0, Ordering::Release);
    DONE.store(0, Ordering::Release);
    RAN.store(0, Ordering::Release);

    let deaf = super::spawn_on(
        "check-deaf",
        deaf_spinner,
        0,
        NICE_0_WEIGHT,
        there,
        CpuSet::of(there),
    )?;
    wait_for(
        || SPINNING.load(Ordering::Acquire) >= 1,
        "a spinner with interrupts masked never started",
    )?;
    let mut both = CpuSet::of(here);
    both.insert(there)
        .map_err(|_| "a processor outside the set's range")?;
    let pulled = super::spawn_on("check-pulled", count_a_run, 0, NICE_0_WEIGHT, there, both)?;

    super::yield_now();
    let saved = <crate::arch::Irq as IrqControl>::disable();
    let moved = super::pull(here, there);
    <crate::arch::Irq as IrqControl>::restore(saved);
    let ran = moved && spin_until(|| RAN.load(Ordering::Acquire) >= 1);

    STOP.store(true, Ordering::Release);
    wait_for(
        || DONE.load(Ordering::Acquire) >= 2,
        "a pulled task or its deaf neighbour never finished",
    )?;
    if !moved {
        return Err("a task queued behind a busy processor could not be pulled");
    }
    if !ran {
        return Err("a task pulled by balancing waited for an unrelated interrupt");
    }

    reap_to(allocations, "a pulled task")?;
    drop((deaf, pulled));
    Ok(())
}

/// Spin with interrupts masked until told to stop, or until
/// [`DEAF_LIMIT_NANOS`] has passed.
fn deaf_spinner(_argument: usize) {
    let saved = <crate::arch::Irq as IrqControl>::disable();
    let _ = SPINNING.fetch_add(1, Ordering::AcqRel);
    notify();
    let until = crate::timer::now_nanos().saturating_add(DEAF_LIMIT_NANOS);
    while !STOP.load(Ordering::Acquire) && crate::timer::now_nanos() < until {
        core::hint::spin_loop();
    }
    <crate::arch::Irq as IrqControl>::restore(saved);
    finish();
}

/// Count a run, and finish.
fn count_a_run(_argument: usize) {
    let _ = RAN.fetch_add(1, Ordering::AcqRel);
    finish();
}

/// Block with no deadline and on no wait queue, so that only a direct wake-up
/// brings this back, then count a run.
fn park_then_count_a_run(_argument: usize) {
    if let Some(me) = super::current() {
        me.set_state(BLOCKED);
        super::block();
    }
    count_a_run(0);
}

/// A sleep gives the processor up and comes back on time.
/// Verifies: `L.x86_64.91`
fn sleeping(report: &mut Report) -> Result<(), &'static str> {
    let started = crate::timer::now_nanos();
    super::sleep_for(SLEEP_NANOS);
    let elapsed = crate::timer::now_nanos().saturating_sub(started);
    report.slept = elapsed;

    if elapsed < SLEEP_NANOS {
        return Err("a sleep came back before its deadline");
    }
    if elapsed > SLEEP_NANOS * 20 {
        return Err("a sleep came back an order of magnitude late");
    }
    Ok(())
}

/// A processor running a task does not read as idle, however the task got
/// there. The common way is the one that used to miss: the processor halts in
/// its idle loop, a timer interrupt wakes a sleeper, and the interrupt's exit
/// switches straight to it -- so the idle task, preempted on its way out of
/// the halt, never cleared its mark. Other processors then took the machine
/// for quiet and reaped early, which made a reaper check flaky. Each of these
/// sleeps ends that way whenever nothing else is runnable here.
fn a_running_processor_is_not_idle() -> Result<(), &'static str> {
    for _ in 0..IDLE_LOOKS {
        super::sleep_for(IDLE_LOOK_SLEEP_NANOS);
        if super::this_cpu_reads_as_idle() {
            return Err("a processor running a task read as idle to the rest of the machine");
        }
    }
    Ok(())
}

/// A thousand threads, started from one processor, run to completion — and
/// every stack comes back.
/// Verifies: `L.x86_64.17`
fn many_tasks(topology: &Topology, report: &mut Report) -> Result<(), &'static str> {
    let allocations = crate::vmap::usage().allocations;
    DONE.store(0, Ordering::Release);
    SUM.store(0, Ordering::Release);

    // All of them from one processor, so that the only way the others get any
    // is by being given them or taking them.
    let spawner = super::this_cpu();
    let mut tasks = Vec::with_capacity(THREADS as usize);
    for index in 0..THREADS {
        tasks.push(super::spawn(
            "worker",
            worker,
            index as usize,
            NICE_0_WEIGHT,
        )?);
    }

    wait_for(
        || DONE.load(Ordering::Acquire) >= THREADS,
        "not every thread finished",
    )?;

    let mut processors = 0u64;
    for task in &tasks {
        if task.switches() == 0 {
            return Err("a thread finished without ever being switched to");
        }
        processors |= task.cpus_run_on();
    }
    report.threads = DONE.load(Ordering::Acquire);
    report.processors = processors.count_ones();
    report.processor_mask = processors;

    // With two processors, all of them on the other one is work that moved: a
    // thread is given to it as it is made, and is done before the next is, while
    // the one making them is never free to take any (4 to 7 `max` boots of 8,
    // 2026-12-23). All of them on the one that made them is work that did not.
    let only_here = spawner.is_some_and(|cpu| processors == 1 << cpu);
    let alone = report.processors < 2 && (topology.online() > 2 || only_here);
    if topology.online() > 1 && alone {
        return Err("every thread ran on one processor: work stealing moved nothing");
    }

    reap_to(allocations, "a thousand tasks")?;
    drop(tasks);
    Ok(())
}

/// Tasks that never sleep get shares in proportion to their weights, and no
/// task's share strays further from its due than EEVDF allows.
fn fairness(topology: &Topology, report: &mut Report) -> Result<(), &'static str> {
    let allocations = crate::vmap::usage().allocations;
    DONE.store(0, Ordering::Release);
    SPINNING.store(0, Ordering::Release);
    STOP.store(false, Ordering::Release);

    let spinners = start_spinners(topology)?;
    let total = spinners.len() as u64;
    if let Err(problem) = wait_for(
        || SPINNING.load(Ordering::Acquire) >= total,
        "a spinner never started",
    ) {
        describe_unstarted(&spinners, SPINNING.load(Ordering::Acquire), |index| {
            index / SPINNERS_PER_CPU
        });
        return Err(problem);
    }

    // The window opens once every spinner is running, and this task sleeps
    // through it: a processor whose queue holds only the spinners is what
    // makes the measurement a measurement of them.
    super::open_window(&spinners);
    super::sleep_for(WINDOW_NANOS);
    super::close_window(&spinners);

    STOP.store(true, Ordering::Release);
    wait_for(
        || DONE.load(Ordering::Acquire) >= total,
        "a spinner never stopped",
    )?;

    report.spinners = spinners.len();
    // Per processor: the lag a queue measured is bounded by the overruns that
    // queue served, not by another's. The boot log carries the worst lag and
    // the bound it was held to.
    let mut bounds = Vec::with_capacity(topology.online());
    for cpu in 0..topology.online() {
        let measured = super::cpu_report(cpu).ok_or("a processor has no queue")?;
        let bound = SLICE_NS.saturating_add(measured.overrun_total);
        if measured.worst_lag > report.worst_lag {
            report.worst_lag = measured.worst_lag;
            report.bound = bound;
        }
        bounds.push(bound);
    }

    if bounds
        .iter()
        .enumerate()
        .any(|(cpu, bound)| super::cpu_report(cpu).is_some_and(|m| m.worst_lag > *bound))
    {
        describe_shares(topology, &spinners, &bounds);
        return Err("a task's service strayed further from its share than EEVDF allows");
    }
    shares_are_proportional(topology, &spinners, &bounds)?;

    reap_to(allocations, "fairness")?;
    drop(spinners);
    Ok(())
}

/// The weights the spinners on each processor are given: two at nice 0 and
/// one at nice -3, so the check covers equal shares and unequal ones.
fn spinner_weight(index: usize) -> u32 {
    if index == SPINNERS_PER_CPU - 1 {
        weight_of_nice(-3).unwrap_or(NICE_0_WEIGHT)
    } else {
        NICE_0_WEIGHT
    }
}

/// Start the spinners, pinned so that each processor's queue is a fixed set.
fn start_spinners(topology: &Topology) -> Result<Vec<Arc<Task>>, &'static str> {
    let mut spinners = Vec::new();
    for cpu in 0..topology.online() {
        for index in 0..SPINNERS_PER_CPU {
            spinners.push(super::spawn_on(
                "spinner",
                spinner,
                cpu,
                spinner_weight(index),
                cpu,
                CpuSet::of(cpu),
            )?);
        }
    }
    Ok(spinners)
}

/// Check, from outside the scheduler, that each processor's spinners got CPU
/// in proportion to their weights.
///
/// The same claim the scheduler measured for itself while the window was
/// open, recomputed here from the runtime counters — so a scheduler whose
/// own measurement was wrong in the same way as its accounting still has to
/// answer to this one.
fn shares_are_proportional(
    topology: &Topology,
    spinners: &[Arc<Task>],
    bounds: &[u64],
) -> Result<(), &'static str> {
    for cpu in 0..topology.online() {
        let bound = bounds.get(cpu).copied().unwrap_or(SLICE_NS);
        let group: Vec<&Arc<Task>> = spinners
            .iter()
            .skip(cpu * SPINNERS_PER_CPU)
            .take(SPINNERS_PER_CPU)
            .collect();

        let total: u128 = group
            .iter()
            .map(|task| u128::from(task.measured_runtime()))
            .sum();
        let weights: u128 = group
            .iter()
            .map(|task| u128::from(task.entity_state().weight))
            .sum();
        if total == 0 || weights == 0 {
            return Err("a processor's spinners ran for no time at all");
        }

        for task in group {
            let had = u128::from(task.measured_runtime());
            let share = total * u128::from(task.entity_state().weight) / weights;
            if share.abs_diff(had) > u128::from(bound) {
                describe_shares(topology, spinners, bounds);
                return Err("a task's share of its processor was not its weight's share");
            }
        }
    }
    Ok(())
}

/// Print what every spinner had against what it was due, and what each
/// processor measured, for a fairness failure that would otherwise be one
/// sentence about "a task".
///
/// Which task it was says whether the weights or the accounting is at fault,
/// and which processor says whether the host stalled one of them.
fn describe_shares(topology: &Topology, spinners: &[Arc<Task>], bounds: &[u64]) {
    for cpu in 0..topology.online() {
        let bound = bounds.get(cpu).copied().unwrap_or(SLICE_NS);
        if let Some(report) = super::cpu_report(cpu) {
            crate::console::println!(
                "  fair     cpu {cpu} measured worst lag {} us against a bound of {} us; overruns {} us in all, {} us at worst; {} picks, {} against the scan",
                report.worst_lag / 1000,
                bound / 1000,
                report.overrun_total / 1000,
                report.worst_overrun / 1000,
                report.picks,
                report.wrong_picks,
            );
        }
        let group: Vec<&Arc<Task>> = spinners
            .iter()
            .skip(cpu * SPINNERS_PER_CPU)
            .take(SPINNERS_PER_CPU)
            .collect();
        let total: u128 = group
            .iter()
            .map(|task| u128::from(task.measured_runtime()))
            .sum();
        let weights: u128 = group
            .iter()
            .map(|task| u128::from(task.entity_state().weight))
            .sum();
        for task in group {
            let had = u128::from(task.measured_runtime());
            let share = (total * u128::from(task.entity_state().weight))
                .checked_div(weights)
                .unwrap_or(0);
            crate::console::println!(
                "  fair     {} #{} weight {} on cpu {} had {} us of {} us due, bound {} us, {} switches",
                task.name,
                task.id,
                task.entity_state().weight,
                cpu,
                had / 1000,
                share / 1000,
                bound / 1000,
                task.switches(),
            );
        }
        super::print_picks(cpu);
    }
}

/// Print where each task that should have started is, and what every queue
/// holds, for a wait that gave up on them.
fn describe_unstarted(tasks: &[Arc<Task>], started: u64, wanted_cpu: impl Fn(usize) -> usize) {
    crate::console::println!("  tasks    {} of {} started", started, tasks.len());
    for (index, task) in tasks.iter().enumerate() {
        crate::console::println!(
            "  tasks    {} {} wanted cpu {}, is on cpu {}, ran on {:#b}, {} switches, state {}",
            task.name,
            index,
            wanted_cpu(index),
            task.cpu(),
            task.cpus_run_on(),
            task.switches(),
            task.state(),
        );
    }
    super::report_queues();
}

/// Before the scheduler runs: a sleep, a wait on one queue and a wait on
/// several spin until their deadlines, since there is no task to switch away
/// from and nothing to be woken by, and the processors' times read as none,
/// since there is no queue to read them from.
///
/// # Errors
///
/// The first of these that did not hold, as a sentence.
pub fn before_start() -> Result<(), &'static str> {
    if super::started() {
        return Err("the checks for before the scheduler ran after it started");
    }
    match super::cpu_times() {
        Ok(times) if times.is_empty() => {}
        _ => return Err("processor times were read before there were queues to read"),
    }

    let deadline = crate::timer::now_nanos().saturating_add(EARLY_WAIT_NANOS);
    super::sleep_until(deadline);
    if crate::timer::now_nanos() < deadline {
        return Err("a sleep before the scheduler ended before its deadline");
    }

    let queue = WaitQueue::new();
    let other = WaitQueue::new();
    let deadline = crate::timer::now_nanos().saturating_add(EARLY_WAIT_NANOS);
    if queue.wait_until_deadline(|| false, deadline) || crate::timer::now_nanos() < deadline {
        return Err("a wait before the scheduler ended before its deadline, or as satisfied");
    }
    let deadline = crate::timer::now_nanos().saturating_add(EARLY_WAIT_NANOS);
    if WaitQueue::wait_on_any(&[&queue, &other], || false, deadline, EARLY_WAIT_NANOS / 4)
        || crate::timer::now_nanos() < deadline
    {
        return Err("a wait on two queues before the scheduler ended early, or as satisfied");
    }
    if !queue.wait_until_deadline(|| true, 0) {
        return Err("a wait already satisfied before the scheduler was not");
    }
    Ok(())
}

/// How long each of [`before_start`]'s waits lasts.
const EARLY_WAIT_NANOS: u64 = 1_000_000;

/// A task and a wait queue print as what they are: what a failure report
/// that names one shows. The task's print carries its number and name.
fn describes_itself() -> Result<(), &'static str> {
    let me = super::current().ok_or("the checking task is not running")?;
    let printed = alloc::format!("{:?}", *me);
    let named = alloc::format!("name: {:?}", me.name);
    if !printed.starts_with("Task {") || !printed.contains(&named) {
        return Err("a task does not print as itself");
    }
    if !alloc::format!("{:?}", WaitQueue::new()).starts_with("WaitQueue {") {
        return Err("a wait queue does not print as one");
    }
    Ok(())
}

/// With no memory for its lists, the reaper frees dead tasks one at a time,
/// and gives every stack back all the same (finding F-23).
///
/// No idle loop may reap the dead tasks first, and one reaps whenever it
/// believes every processor idle -- which a processor whose idle task was
/// preempted on its way out of a halt used to claim to be, until the switch
/// cleared the mark ([`a_running_processor_is_not_idle`]), and which every
/// processor with nothing to run truly is. So no idle loop runs at all while
/// the tasks die: every other processor holds a spinning
/// task of this check's, and the two tasks that die are pinned here, where
/// this task stays runnable between them. The reap is then made with every
/// allocation of this task failing.
fn a_reaper_without_memory_frees_one_at_a_time(topology: &Topology) -> Result<(), &'static str> {
    let allocations = crate::vmap::usage().allocations;
    let me = super::current().ok_or("the checking task is not running")?;
    let here = me.cpu();
    HOLD.store(true, Ordering::Release);
    HOLDING.store(0, Ordering::Release);
    let mut holders = Vec::new();
    for cpu in (0..topology.online()).filter(|&cpu| cpu != here) {
        holders.push(super::spawn_on(
            "check-hold",
            hold,
            0,
            NICE_0_WEIGHT,
            cpu,
            CpuSet::of(cpu),
        )?);
    }
    let outcome = reap_while_held(&me, here, holders.len() as u64);
    HOLD.store(false, Ordering::Release);
    let deadline = crate::timer::now_nanos().saturating_add(PATIENCE_NANOS);
    while !holders.iter().all(|holder| holder.is_dead()) {
        if crate::timer::now_nanos() >= deadline {
            return Err("a task holding a processor for the reaper check never ended");
        }
        super::give_way();
    }
    drop(holders);
    let (reaped, failed) = outcome?;
    if reaped < 2 || failed == 0 {
        crate::console::println!("  reap     {reaped} reaped with {failed} allocations failed");
        return Err("the reaper without memory did not free the dead tasks one at a time");
    }
    reap_to(allocations, "a reap without memory")
}

/// Tasks the busy-reaper check makes and lets end.
const ENDING_TASKS: usize = 4 * super::REAP_AHEAD;

/// The busy-reaper check's tasks that have run.
static ENDED: AtomicU64 = AtomicU64::new(0);

/// End at once.
fn end_at_once(_argument: usize) {
    let _ = ENDED.fetch_add(1, Ordering::AcqRel);
}

/// The dead are freed while no processor is idle (finding F-95, L.sched.95):
/// with every other processor held by a spinner and this one kept busy by
/// this task, [`ENDING_TASKS`] tasks made here one after another end, and the
/// dead waiting for the reaper never number more than `REAP_AHEAD` plus one
/// for each processor -- each ending task frees a batch first when too many
/// wait. Without that, only an idle task frees them, and none is idle here.
/// The holders spin with their counts at zero and interrupts on, so the
/// reaps' shootdowns are answered; the check takes about 70 ms of a KVM boot.
///
/// Verifies: L.sched.95
fn the_dead_are_freed_with_no_processor_idle(topology: &Topology) -> Result<(), &'static str> {
    let me = super::current().ok_or("the checking task is not running")?;
    let here = me.cpu();
    HOLD.store(true, Ordering::Release);
    HOLDING.store(0, Ordering::Release);
    ENDED.store(0, Ordering::Release);
    let mut holders = Vec::new();
    for cpu in (0..topology.online()).filter(|&cpu| cpu != here) {
        holders.push(super::spawn_on(
            "check-hold",
            hold,
            0,
            NICE_0_WEIGHT,
            cpu,
            CpuSet::of(cpu),
        )?);
    }
    let outcome = end_while_held(here, holders.len() as u64);
    HOLD.store(false, Ordering::Release);
    let deadline = crate::timer::now_nanos().saturating_add(PATIENCE_NANOS);
    while !holders.iter().all(|holder| holder.is_dead()) {
        if crate::timer::now_nanos() >= deadline {
            return Err("a task holding a processor for the busy-reaper check never ended");
        }
        super::give_way();
    }
    drop(holders);
    let most = outcome?;
    let bound = super::REAP_AHEAD + topology.online();
    crate::console::println!(
        "  reap     {ENDING_TASKS} tasks ended with no processor idle, at most {most} dead waiting \
         (bound {bound})"
    );
    if most > bound {
        return Err(
            "the dead piled up while no processor was idle: nothing but the idle task freed them",
        );
    }
    Ok(())
}

/// [`the_dead_are_freed_with_no_processor_idle`] once the other processors are
/// held: make the ending tasks here, one after another, and answer the most
/// dead seen waiting.
fn end_while_held(here: usize, holders: u64) -> Result<usize, &'static str> {
    let deadline = crate::timer::now_nanos().saturating_add(PATIENCE_NANOS);
    while HOLDING.load(Ordering::Acquire) < holders {
        if crate::timer::now_nanos() >= deadline {
            return Err("a task holding a processor for the busy-reaper check never started");
        }
        super::give_way();
    }
    let mut most = 0;
    for made in 1..=ENDING_TASKS {
        drop(super::spawn_on(
            "check-end",
            end_at_once,
            0,
            NICE_0_WEIGHT,
            here,
            CpuSet::of(here),
        )?);
        // Let it run and end before the next is made.
        while ENDED.load(Ordering::Acquire) < made as u64 {
            if crate::timer::now_nanos() >= deadline {
                return Err("a task of the busy-reaper check never ran");
            }
            // Keep this equal-weight caller runnable. Sleeping here lets
            // the sole CPU go idle and reap, invalidating the busy check.
            super::yield_now();
        }
        most = most.max(super::zombies_waiting());
    }
    Ok(most)
}

/// Whether the reaper check's holders keep spinning.
static HOLD: AtomicBool = AtomicBool::new(false);
/// How many of them have started.
static HOLDING: AtomicU64 = AtomicU64::new(0);

/// Keep a processor from running its idle loop until [`HOLD`] is cleared.
fn hold(_argument: usize) {
    let _ = HOLDING.fetch_add(1, Ordering::AcqRel);
    while HOLD.load(Ordering::Acquire) {
        core::hint::spin_loop();
    }
}

/// [`a_reaper_without_memory_frees_one_at_a_time`] once the other processors
/// are held: two tasks die here, and are reaped with no memory. Answers how
/// many were reaped and how many allocations failed.
fn reap_while_held(me: &Task, here: usize, holders: u64) -> Result<(usize, u64), &'static str> {
    let deadline = crate::timer::now_nanos().saturating_add(PATIENCE_NANOS);
    while HOLDING.load(Ordering::Acquire) < holders {
        if crate::timer::now_nanos() >= deadline {
            return Err("a task holding a processor for the reaper check never started");
        }
        super::give_way();
    }
    DONE.store(0, Ordering::Release);
    let first = super::spawn_on(
        "check-reap-a",
        worker,
        1,
        NICE_0_WEIGHT,
        here,
        CpuSet::of(here),
    )?;
    let second = super::spawn_on(
        "check-reap-b",
        worker,
        2,
        NICE_0_WEIGHT,
        here,
        CpuSet::of(here),
    )?;
    while DONE.load(Ordering::Acquire) < 2
        || !first.is_dead()
        || !second.is_dead()
        || super::ZOMBIES.lock().len() < 2
    {
        if crate::timer::now_nanos() >= deadline {
            return Err("two tasks for the reaper never reached it");
        }
        // The two pinned workers have our weight. Yield to them without
        // sleeping. On one CPU an idle loop could otherwise reap both
        // before this check can exercise allocation failure.
        super::yield_now();
    }
    drop((first, second));
    crate::fallible::inject(me.id, 1);
    let reaped = super::reap();
    Ok((reaped, crate::fallible::stop_injecting()))
}

/// Resumptions after a switch [`a_running_processor_is_not_idle_across_switches`]'s
/// tasks make between them.
const IDLE_SWITCHES: u64 = 10_000;

/// Every how many turns each of its tasks sleeps instead of yielding.
const IDLE_SLEEP_EVERY: u64 = 16;

/// How long each of those sleeps is: long enough that a processor whose tasks
/// both sleep halts, and no longer, since the case is about the way out of the
/// halt and its count of them rather than how long the halt lasted.
const IDLE_SWITCH_SLEEP_NANOS: u64 = 200_000;

/// The fewest of [`IDLE_SWITCHES`] resumptions that may have followed a sleep:
/// fewer, and the case did not ask what it is about. At 200 us, 1,721 was the
/// least of 40 boots on the plain forms and 909 under the coverage plugin,
/// whose slow processors make more of the resumptions a yield's, 2026-11-05.
const IDLE_SLEPT_LEAST: u64 = 100;

/// Its resumptions so far.
static IDLE_RESUMED: AtomicU64 = AtomicU64::new(0);

/// Its resumptions that followed a sleep.
static IDLE_SLEPT: AtomicU64 = AtomicU64::new(0);

/// Set by one of its tasks that found its processor reading as idle.
static READ_AS_IDLE: AtomicBool = AtomicBool::new(false);

/// A processor running a task never reads as idle, after a switch between
/// two tasks or one from the idle task (`docs/OPAQUE-KERNEL.md` §9.8, 2f,
/// where a switch writes `IDLE` only when the bit changes). Two tasks a
/// processor yield to each other until they have resumed after a switch
/// [`IDLE_SWITCHES`] times between them, and every [`IDLE_SLEEP_EVERY`]th
/// turn each sleeps instead, so that a processor whose tasks both sleep
/// halts in its idle loop and a timer interrupt's exit switches from the
/// idle task straight to the sleeper. Each looks at its processor's bit
/// after every resumption.
///
/// Verifies: L.sched.50
fn a_running_processor_is_not_idle_across_switches(
    topology: &Topology,
) -> Result<(), &'static str> {
    IDLE_RESUMED.store(0, Ordering::Release);
    IDLE_SLEPT.store(0, Ordering::Release);
    READ_AS_IDLE.store(false, Ordering::Release);
    DONE.store(0, Ordering::Release);
    let tasks = topology.online().saturating_mul(2);
    let mut running: Vec<Arc<Task>> = Vec::with_capacity(tasks);
    for index in 0..tasks {
        running.push(super::spawn(
            "check-idle",
            switch_and_look,
            index,
            NICE_0_WEIGHT,
        )?);
    }
    wait_for(
        || DONE.load(Ordering::Acquire) >= tasks as u64,
        "a task of the idle-bit check never finished",
    )?;
    for task in &running {
        super::wait_until_gone(task, super::REAPER_PATIENCE_NANOS)?;
    }
    drop(running);
    crate::console::println!(
        "  idle     {} resumptions, {} after a sleep; read as idle: {}",
        IDLE_RESUMED.load(Ordering::Relaxed),
        IDLE_SLEPT.load(Ordering::Relaxed),
        READ_AS_IDLE.load(Ordering::Relaxed),
    );
    if READ_AS_IDLE.load(Ordering::Acquire) {
        return Err("a processor running a task read as idle after a switch");
    }
    if IDLE_SLEPT.load(Ordering::Relaxed) < IDLE_SLEPT_LEAST {
        return Err("too few of the idle-bit check's resumptions followed a sleep");
    }
    Ok(())
}

/// One task of [`a_running_processor_is_not_idle_across_switches`].
fn switch_and_look(_index: usize) {
    let Some(me) = super::current() else {
        finish();
        return;
    };
    let mut turn = 0u64;
    while IDLE_RESUMED.load(Ordering::Relaxed) < IDLE_SWITCHES {
        turn = turn.wrapping_add(1);
        let before = me.switches();
        let sleeps = turn.is_multiple_of(IDLE_SLEEP_EVERY);
        if sleeps {
            super::sleep_for(IDLE_SWITCH_SLEEP_NANOS);
        } else {
            super::yield_now();
        }
        if me.switches() == before {
            continue;
        }
        let _ = IDLE_RESUMED.fetch_add(1, Ordering::Relaxed);
        if sleeps {
            let _ = IDLE_SLEPT.fetch_add(1, Ordering::Relaxed);
        }
        if super::this_cpu_reads_as_idle() {
            READ_AS_IDLE.store(true, Ordering::Release);
        }
    }
    drop(me);
    finish();
}

/// How long the checker waits for a waiter in [`a_drained_waiter_survives_its_last_look`]
/// before it calls the waiter lost.
const LAST_LOOK_PATIENCE_NANOS: u64 = 2_000_000_000;

/// How long the interrupt case spins inside the last look, with interrupts
/// on, after arming this processor's timer [`LAST_LOOK_ARM_NANOS`] out.
const LAST_LOOK_SPIN_NANOS: u64 = 20_000_000;

/// How far out the interrupt case arms this processor's timer.
const LAST_LOOK_ARM_NANOS: u64 = 1_000_000;

/// The queue the last look's waiter waits on, and nothing else does.
static LAST_LOOK_QUEUE: WaitQueue = WaitQueue::new();

/// The waiter's condition.
static LAST_LOOK_READY: AtomicBool = AtomicBool::new(false);

/// How many times the waiter's `ready` has been called.
static LAST_LOOK_LOOKS: AtomicU64 = AtomicU64::new(0);

/// Whether the waiter, at the end of its last look, was still on its run
/// queue, not switched out, and still blocked: what the hold promises.
static LAST_LOOK_HELD: AtomicBool = AtomicBool::new(false);

/// Whether a timer interrupt was taken during the interrupt case's spin.
static LAST_LOOK_TICKED: AtomicBool = AtomicBool::new(false);

/// Whether the decision asked for inside the look was made once it was over.
static LAST_LOOK_DECIDED: AtomicBool = AtomicBool::new(false);

/// The case's switch: a lock let go inside the look, which is the decision
/// `preempt_enable` defers to.
const LAST_LOOK_BY_LOCK: usize = 0;

/// The case's switch: a timer interrupt's exit inside the look.
const LAST_LOOK_BY_INTERRUPT: usize = 1;

/// A wait's last look is never cut short by a switch (F-69).
///
/// The race needs two things in turn. First, a wake drains the waiter's entry
/// while the waiter is still runnable, and that drain does nothing. Then a
/// switch comes between the waiter's `BLOCKED` and the end of its last look.
/// `choose_next` takes a task that is not runnable off its queue, and nothing
/// is left to wake it. On a trusting wait there is no deadline either, so the
/// task is lost with its condition met.
///
/// The waiter here plays both steps inside its own last look, so the window
/// is hit every time:
/// 1. it sets itself runnable, wakes its queue (draining itself, to no
///    effect) and sets itself blocked again;
/// 2. it makes the condition true;
/// 3. it asks this processor for a decision, and makes the switch possible:
///    - in the first case, by letting go of a lock;
///    - in the second, by spinning with interrupts on through a timer
///      interrupt it armed.
///
/// With the hold, nothing switches. The task stays queued and is not switched
/// out, and the decision is made once the look is over. Without the hold, the
/// task is lost. The checker then wakes it by hand so the boot goes on, and
/// fails with the case's own sentence.
///
/// Verifies: L.sched.71
fn a_drained_waiter_survives_its_last_look() -> Result<(), &'static str> {
    last_look_case(
        LAST_LOOK_BY_LOCK,
        "a wait's last look was cut short at a lock's release: a waiter whose entry a wake drained \
         while it ran was left blocked on no run queue",
    )?;
    last_look_case(
        LAST_LOOK_BY_INTERRUPT,
        "a wait's last look was cut short at an interrupt's exit: a waiter whose entry a wake \
         drained while it ran was left blocked on no run queue",
    )?;
    a_blocking_look_ends_in_its_switch()
}

/// One case of [`a_drained_waiter_survives_its_last_look`], `how` saying which
/// switch the waiter invites, and `lost` the sentence for a waiter lost.
fn last_look_case(how: usize, lost: &'static str) -> Result<(), &'static str> {
    let allocations = crate::vmap::usage().allocations;
    let here = super::current()
        .ok_or("the checking task is not running")?
        .cpu();
    DONE.store(0, Ordering::Release);
    LAST_LOOK_READY.store(false, Ordering::Release);
    LAST_LOOK_LOOKS.store(0, Ordering::Release);
    LAST_LOOK_HELD.store(false, Ordering::Release);
    LAST_LOOK_TICKED.store(false, Ordering::Release);
    LAST_LOOK_DECIDED.store(false, Ordering::Release);
    LAST_LOOK_KICKS.store(usize::MAX, Ordering::Release);

    // On this processor, so that the switch the waiter invites is this
    // processor's, and a lost waiter has no other processor to be found on.
    let waiter = super::spawn_on(
        "check-last-look",
        drained_in_its_last_look,
        how,
        NICE_0_WEIGHT,
        here,
        CpuSet::of(here),
    )?;
    let deadline = crate::timer::now_nanos().saturating_add(LAST_LOOK_PATIENCE_NANOS);
    let finished = FINISHED.wait_until_deadline(|| DONE.load(Ordering::Acquire) >= 1, deadline);
    if !finished {
        // Blocked on no queue: only a direct wake brings it back, and then
        // its wait returns, since its condition was met all along.
        let blocked_off_its_queue = waiter.state() == BLOCKED && !waiter.is_queued();
        super::wake(&waiter);
        wait_for(
            || DONE.load(Ordering::Acquire) >= 1,
            "a waiter lost in its last look did not finish once woken by hand",
        )?;
        reap_to(allocations, "a waiter lost in its last look")?;
        drop(waiter);
        return Err(if blocked_off_its_queue {
            lost
        } else {
            "a waiter never finished its wait, and was not found blocked off its run queue"
        });
    }

    reap_to(allocations, "a waiter's last look")?;
    drop(waiter);
    if LAST_LOOK_LOOKS.load(Ordering::Acquire) < 2 {
        return Err("the last look's waiter never reached its last look");
    }
    if how == LAST_LOOK_BY_INTERRUPT && !LAST_LOOK_TICKED.load(Ordering::Acquire) {
        return Err("no timer interrupt came while the last look's waiter spun in its look");
    }
    if !LAST_LOOK_HELD.load(Ordering::Acquire) {
        return Err("a waiter was taken off its run queue or switched out inside its last look");
    }
    if !LAST_LOOK_DECIDED.load(Ordering::Acquire) {
        return Err("the decision asked for inside a wait's last look was never made");
    }
    Ok(())
}

/// The waiter of [`last_look_case`]: a trusting wait whose last look plays
/// the race, then a look at whether the decision it asked for was made.
fn drained_in_its_last_look(how: usize) {
    let returned = LAST_LOOK_QUEUE.wait_trusting(|| {
        let look = LAST_LOOK_LOOKS
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1);
        if look == 2
            && let Some(me) = super::current()
        {
            last_look_race(&me, how);
        }
        LAST_LOOK_READY.load(Ordering::Acquire)
    });
    // Made by now: the hold's drop, with the request pending and interrupts
    // on, decides it. Another processor can ask again meanwhile, though: see
    // `left_undecided`.
    let decided = super::current().is_some_and(|me| returned && !left_undecided(&me));
    LAST_LOOK_DECIDED.store(decided, Ordering::Release);
    finish();
}

/// [`super::quiet_kicks`] for the last look's processor, read just before
/// the look asks for its decision, or `usize::MAX` for `None`: see
/// [`left_undecided`].
static LAST_LOOK_KICKS: AtomicUsize = AtomicUsize::new(usize::MAX);

/// `switches` of the last look's waiter as its look began: see
/// [`left_undecided`].
static LAST_LOOK_SWITCHES: AtomicU64 = AtomicU64::new(0);

/// Whether the request for a decision `me`'s last look made on its
/// processor is still pending: the flag up, set by no kick, and `me` not
/// switched since its look.
///
/// **Switched means decided.** The decision the drop makes may switch `me`
/// out, and another task on this processor may then raise the flag -- a
/// wake from a kernel thread (`resched_here`), or a timer's interrupt while
/// that task held preemption off -- and block, which switches `me` back in
/// with no interrupt's exit to take the flag. `schedule` leaves the flag
/// alone. That flag is not the look's (seen on armv7a TCG at two
/// processors, 1 in 14 boots with the kick counts below in place, fl-k
/// 2026-10-16), and a switch since the look is the decision made. A switch
/// with no decision at the drop would be an interrupt's exit, which takes
/// the flag in any case.
///
/// **And a kick's flag is not the look's.**
///
/// A `kick` from another processor sets the flag too, at any time. Its
/// interrupt's exit makes that decision, not the look's request left unmade,
/// but a processor stalled between `kick`'s flag and its interrupt --
/// milliseconds on an emulated machine, longer when a host preempts a
/// virtual processor -- leaves the flag up for as long as it likes. Seen on
/// armv7a TCG at four processors (`fx1012-stk-thr`, 2026-10-12), and again
/// under 63d708bef's wait of 1 ms for the kick's mark (`d1-coverage-2`,
/// x86-64 TCG, 2026-10-15; `n150k-a32smp2`, armv7a TCG at two processors,
/// 2026-10-16). So each kick is counted as begun before its flag and done
/// after it, and the flag left up is the look's own only if no kick was
/// part-way when the look read the counts and none has begun since
/// ([`super::quiet_kicks`]): no window and no wait. A kick part-way at that
/// read, or one since, as well as an unmade decision would pass the case;
/// the control removes the decision on every run.
fn left_undecided(me: &Arc<Task>) -> bool {
    let cpu = me.cpu();
    // Masked, so that no interrupt's exit takes an unmade request first.
    let saved = <crate::arch::Irq as IrqControl>::disable();
    let quiet = LAST_LOOK_KICKS.load(Ordering::Acquire);
    let pending = quiet != usize::MAX
        && super::resched_asked_ordered(cpu)
        && super::kicks_begun(cpu) == quiet
        && me.switches() == LAST_LOOK_SWITCHES.load(Ordering::Acquire);
    <crate::arch::Irq as IrqControl>::restore(saved);
    pending
}

/// Inside `me`'s last look, `BLOCKED` and listed: a wake drained while it was
/// runnable, its condition met, and the switch `how` names invited.
fn last_look_race(me: &Arc<Task>, how: usize) {
    let switches = me.switches();
    LAST_LOOK_SWITCHES.store(switches, Ordering::Release);
    let kicks = super::quiet_kicks(me.cpu()).unwrap_or(usize::MAX);
    LAST_LOOK_KICKS.store(kicks, Ordering::Release);
    me.set_state(super::task::RUNNABLE);
    LAST_LOOK_QUEUE.wake_all();
    me.set_state(BLOCKED);
    LAST_LOOK_READY.store(true, Ordering::Release);
    let cpu = me.cpu();
    if how == LAST_LOOK_BY_LOCK {
        super::mark_resched(cpu);
        super::preempt_disable();
        super::preempt_enable();
    } else {
        let ticks = crate::timer::ticks();
        let saved = <crate::arch::Irq as IrqControl>::disable();
        super::mark_resched(cpu);
        crate::timer::after(LAST_LOOK_ARM_NANOS);
        <crate::arch::Irq as IrqControl>::restore(saved);
        let until = crate::timer::now_nanos().saturating_add(LAST_LOOK_SPIN_NANOS);
        while crate::timer::now_nanos() < until {
            core::hint::spin_loop();
        }
        LAST_LOOK_TICKED.store(crate::timer::ticks() != ticks, Ordering::Release);
    }
    let held = me.is_queued() && me.switches() == switches && me.state() == BLOCKED;
    LAST_LOOK_HELD.store(held, Ordering::Release);
}

/// The queue the listed-drain case's waiter waits on, and nothing else does.
static LISTED_QUEUE: WaitQueue = WaitQueue::new();

/// The listed-drain waiter's condition.
static LISTED_READY: AtomicBool = AtomicBool::new(false);

/// Set once the checker has armed the meet for the listed-drain waiter, which
/// waits for it before it waits on [`LISTED_QUEUE`].
static LISTED_ARMED: AtomicBool = AtomicBool::new(false);

/// How long the listed-drain case lets its waiter block after the useless
/// wake before it makes the condition true.
const LISTED_SETTLE_NANOS: u64 = 50_000_000;

/// A waiter whose entry a wake drains just as it is listed, with its
/// condition not yet met, is still woken by the next wake (L.sched.73).
///
/// The wake `wget | head` lost (pipe-epipe, 2026-10-16): a pipe writer of
/// 4 KiB waits on a full pipe, and its reader's 1 KiB read wakes it. If that
/// wake drained the writer's entry after the listing and before the writer
/// marked itself blocked, it found the writer runnable and did nothing; the
/// writer's last look found too little room and it blocked on no list. The
/// next reads woke nobody, the reader waited for bytes, and the two slept for
/// good, since a pipe's waits trust their wakes.
///
/// The waiter is held at that point by the wait's meet
/// (`wait::arm_listed_meet`) on a processor of its own, and the checker, on
/// this one, wakes the queue there with the condition still false: the
/// useless wake. Then it lets the waiter go, gives it time to block, makes
/// the condition true and wakes the queue again. With the waiter marked
/// blocked under the list's lock the first wake makes it runnable and it
/// lists itself again, so the second ends its wait. Marked after the lock,
/// the second wake finds no entry, and the waiter is lost.
///
/// Verifies: L.sched.73
fn a_waiter_drained_as_it_is_listed_is_woken(topology: &Topology) -> Result<(), &'static str> {
    let here = super::current()
        .ok_or("the checking task is not running")?
        .cpu();
    let Some(there) = (0..topology.online()).find(|&cpu| cpu != here) else {
        // One processor: the meet spins where the checker would have to run.
        crate::console::println!(
            "  tasks    a wake that drains a waiter as it is listed: not run, one processor"
        );
        return Ok(());
    };
    let allocations = crate::vmap::usage().allocations;
    DONE.store(0, Ordering::Release);
    LISTED_READY.store(false, Ordering::Release);
    LISTED_ARMED.store(false, Ordering::Release);
    let waiter = super::spawn_on(
        "check-listed-drain",
        drained_as_it_is_listed,
        0,
        NICE_0_WEIGHT,
        there,
        CpuSet::of(there),
    )?;
    super::wait::arm_listed_meet(waiter.id);
    LISTED_ARMED.store(true, Ordering::Release);
    let deadline = crate::timer::now_nanos().saturating_add(LAST_LOOK_PATIENCE_NANOS);
    while !super::wait::listed_meet_arrived() && crate::timer::now_nanos() < deadline {
        core::hint::spin_loop();
    }
    if !super::wait::listed_meet_arrived() {
        super::wait::release_listed_meet();
        LISTED_READY.store(true, Ordering::Release);
        LISTED_QUEUE.wake_all();
        wait_for(
            || DONE.load(Ordering::Acquire) >= 1,
            "the listed-drain waiter never finished",
        )?;
        reap_to(allocations, "the listed-drain waiter")?;
        return Err("the listed-drain waiter never reached the meet after its listing");
    }
    // The useless wake: it drains the entry, and the condition is still false.
    LISTED_QUEUE.wake_all();
    super::wait::release_listed_meet();
    super::sleep_for(LISTED_SETTLE_NANOS);
    LISTED_READY.store(true, Ordering::Release);
    LISTED_QUEUE.wake_all();
    let deadline = crate::timer::now_nanos().saturating_add(LAST_LOOK_PATIENCE_NANOS);
    let finished = FINISHED.wait_until_deadline(|| DONE.load(Ordering::Acquire) >= 1, deadline);
    if !finished {
        let blocked_off_its_list = waiter.state() == BLOCKED && LISTED_QUEUE.listed() == 0;
        // Woken by hand so the boot goes on: its condition is met now.
        super::wake(&waiter);
        wait_for(
            || DONE.load(Ordering::Acquire) >= 1,
            "a listed-drain waiter lost did not finish once woken by hand",
        )?;
        reap_to(allocations, "a lost listed-drain waiter")?;
        drop(waiter);
        return Err(if blocked_off_its_list {
            "a wake that drained a waiter as it was listed left it blocked on no list: the next \
             wake missed it"
        } else {
            "the listed-drain waiter never finished its wait, and was not found blocked off its list"
        });
    }
    reap_to(allocations, "the listed-drain waiter")?;
    drop(waiter);
    crate::console::println!(
        "  tasks    a wake that drains a waiter as it is listed: woken again by the next"
    );
    Ok(())
}

/// The waiter of [`a_waiter_drained_as_it_is_listed_is_woken`]: once the
/// meet is armed, a trusting wait for [`LISTED_READY`].
fn drained_as_it_is_listed(_argument: usize) {
    while !LISTED_ARMED.load(Ordering::Acquire) {
        core::hint::spin_loop();
    }
    let _ = LISTED_QUEUE.wait_trusting(|| LISTED_READY.load(Ordering::Acquire));
    finish();
}

/// Whether the blocking case's waker found its waiter blocked and off its run
/// queue, as a waiter that really blocked is.
static BLOCKING_FOUND_ASLEEP: AtomicBool = AtomicBool::new(false);

/// Whether the blocking case's wait returned true, with the count at zero
/// and interrupts on.
static BLOCKING_RETURNED_CLEAN: AtomicBool = AtomicBool::new(false);

/// The last look of a wait that blocks ends in its own switch (F-69's cheaper
/// hold, `docs/roadmap/stage-05-tasks-scheduler.md`).
///
/// The waiter's last look asks this processor for a decision by a lock's
/// release and does not find its condition, and nothing drains it. With the
/// hold, the look is not cut short: the waiter stays queued, unswitched and
/// blocked to its end. The hold is then let go inside the block's own mask
/// (`block_ending_hold`), and the block is the decision. The checker, on the
/// same processor, must then find the waiter blocked and off its run queue,
/// make its condition true and wake it. The wait must return true, with this
/// processor's count back at zero and interrupts on.
///
/// Without the hold, the lock's release switches the waiter out inside its
/// look, and the case fails with its own sentence. A waiter the wake did not
/// bring back is woken by hand so the boot goes on.
///
/// Verifies: L.sched.71
fn a_blocking_look_ends_in_its_switch() -> Result<(), &'static str> {
    let allocations = crate::vmap::usage().allocations;
    let here = super::current()
        .ok_or("the checking task is not running")?
        .cpu();
    DONE.store(0, Ordering::Release);
    LAST_LOOK_READY.store(false, Ordering::Release);
    LAST_LOOK_LOOKS.store(0, Ordering::Release);
    LAST_LOOK_HELD.store(false, Ordering::Release);
    BLOCKING_FOUND_ASLEEP.store(false, Ordering::Release);
    BLOCKING_RETURNED_CLEAN.store(false, Ordering::Release);

    let waiter = super::spawn_on(
        "check-blocking-look",
        blocks_after_its_last_look,
        0,
        NICE_0_WEIGHT,
        here,
        CpuSet::of(here),
    )?;
    // The waiter runs while this task sleeps: both are on this processor.
    let deadline = crate::timer::now_nanos().saturating_add(LAST_LOOK_PATIENCE_NANOS);
    while !(LAST_LOOK_LOOKS.load(Ordering::Acquire) >= 2
        && waiter.state() == BLOCKED
        && !waiter.is_queued())
        && crate::timer::now_nanos() < deadline
    {
        super::sleep_for(1_000_000);
    }
    let asleep = waiter.state() == BLOCKED && !waiter.is_queued();
    BLOCKING_FOUND_ASLEEP.store(asleep, Ordering::Release);
    LAST_LOOK_READY.store(true, Ordering::Release);
    LAST_LOOK_QUEUE.wake_all();
    let deadline = crate::timer::now_nanos().saturating_add(LAST_LOOK_PATIENCE_NANOS);
    let finished = FINISHED.wait_until_deadline(|| DONE.load(Ordering::Acquire) >= 1, deadline);
    if !finished {
        super::wake(&waiter);
        wait_for(
            || DONE.load(Ordering::Acquire) >= 1,
            "a blocking waiter its wake did not bring back did not finish once woken by hand",
        )?;
        reap_to(allocations, "a blocking waiter lost")?;
        drop(waiter);
        return Err("a waiter that blocked after its last look was not brought back by its wake");
    }
    reap_to(allocations, "a blocking waiter's last look")?;
    drop(waiter);
    if LAST_LOOK_LOOKS.load(Ordering::Acquire) < 2 {
        return Err("the blocking case's waiter never reached its last look");
    }
    if !LAST_LOOK_HELD.load(Ordering::Acquire) {
        return Err(
            "a blocking wait's last look was cut short at a lock's release: the waiter was \
             switched out or taken off its run queue inside its look",
        );
    }
    if !BLOCKING_FOUND_ASLEEP.load(Ordering::Acquire) {
        return Err("a wait whose last look failed was not found blocked off its run queue");
    }
    if !BLOCKING_RETURNED_CLEAN.load(Ordering::Acquire) {
        return Err(
            "a wait that blocked after its last look came back without its condition, with the \
             preemption count raised or with interrupts masked",
        );
    }
    Ok(())
}

/// The waiter of [`a_blocking_look_ends_in_its_switch`]: a trusting wait
/// whose last look invites a decision and fails, then a look at the state it
/// came back in.
fn blocks_after_its_last_look(_: usize) {
    let returned = LAST_LOOK_QUEUE.wait_trusting(|| {
        let look = LAST_LOOK_LOOKS
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1);
        if look == 2
            && let Some(me) = super::current()
        {
            let switches = me.switches();
            super::mark_resched(me.cpu());
            super::preempt_disable();
            super::preempt_enable();
            let held = me.is_queued() && me.switches() == switches && me.state() == BLOCKED;
            LAST_LOOK_HELD.store(held, Ordering::Release);
        }
        LAST_LOOK_READY.load(Ordering::Acquire)
    });
    let count_zero = super::preempt::word_here().is_some_and(|(_, count, _)| count == 0);
    let clean = returned && count_zero && crate::arch::interrupts_enabled();
    BLOCKING_RETURNED_CLEAN.store(clean, Ordering::Release);
    finish();
}

/// Set by [`placed_runner`] to the processor it ran on, plus one.
static PLACED_RAN_ON: AtomicUsize = AtomicUsize::new(0);

/// Block until woken, directly or by a sleep's end (`argument` 1: a sleep of
/// [`PLACED_SLEEP_NANOS`]), then note the processor this runs on and finish.
fn placed_runner(argument: usize) {
    if argument == 2 {
        // Busy first, for the wake-affine case of a busy wakee.
        let until = crate::timer::now_nanos().saturating_add(PULL_BUSY_NANOS);
        while crate::timer::now_nanos() < until {
            core::hint::spin_loop();
        }
    }
    if argument == 1 {
        super::sleep_for(PLACED_SLEEP_NANOS);
    } else if let Some(me) = super::current() {
        me.set_state(BLOCKED);
        super::block();
    }
    let here = super::current().map_or(usize::MAX - 1, |me| me.cpu());
    PLACED_RAN_ON.store(here + 1, Ordering::Release);
    finish();
}

/// How long the sleeper of [`a_woken_task_is_placed_on_an_idle_processor`]
/// sleeps: long enough for the spinner beside it to be running when its time
/// comes.
const PLACED_SLEEP_NANOS: u64 = 30_000_000;

/// A task woken onto a processor that runs a task, while another processor
/// that it may run on is idle, runs there, and the running task keeps its
/// processor (L.sched.85): once for a wake from another processor
/// (`wake_at_home`) and once for a sleep's end on the busy processor itself
/// (`choose_next`'s sleepers). Processor A runs a spinner pinned to it; the
/// woken task, homed on A and allowed on A and B, must run on B within a
/// second, and the spinner must not have been switched away from. Needs
/// three processors (this one, A and B) and a domain that steals work.
/// Verifies: L.sched.85
fn a_woken_task_is_placed_on_an_idle_processor(topology: &Topology) -> Result<(), &'static str> {
    let online = topology.online();
    let steals = super::DOMAIN
        .get()
        .is_some_and(|domain| domain.mode().steals_work());
    if online < 3 || !steals {
        crate::console::println!(
            "  sched    wake placement not checked: {online} processor(s), {} domain",
            if steals {
                "a stealing"
            } else {
                "a partitioned"
            }
        );
        return Ok(());
    }
    let here = super::current()
        .ok_or("the checking task is not running")?
        .cpu();
    // B is not the first processor after A where there are four or more,
    // so that a placement that ignored affinity would take the one between.
    let a = (here + 1) % online;
    let b = if online >= 4 {
        (a + 2) % online
    } else {
        (a + 1) % online
    };
    for (case, argument) in [("a wake from another processor", 0), ("a sleep's end", 1)] {
        let mut last = Ok(());
        for _attempt in 0..3 {
            last = placed_once(case, argument, a, b);
            if last.is_ok() {
                break;
            }
        }
        last?;
    }
    crate::console::println!(
        "  sched    wake placement: a woken task and a sleeper homed on a busy processor ran on an idle one, the running task never switched away from"
    );
    Ok(())
}

/// One run of a case of [`a_woken_task_is_placed_on_an_idle_processor`].
fn placed_once(case: &str, argument: usize, a: usize, b: usize) -> Result<(), &'static str> {
    {
        let allocations = crate::vmap::usage().allocations;
        STOP.store(false, Ordering::Release);
        SPINNING.store(0, Ordering::Release);
        DONE.store(0, Ordering::Release);
        PLACED_RAN_ON.store(0, Ordering::Release);
        let mut both = CpuSet::of(a);
        both.insert(b)
            .map_err(|_| "a processor outside the set's range")?;
        // The task first, so that it blocks on A while A is idle and is
        // homed there.
        let woken = super::spawn_on(
            "check-placed",
            placed_runner,
            argument,
            NICE_0_WEIGHT,
            a,
            both,
        )?;
        if !spin_until(|| woken.state() == BLOCKED) {
            return Err("wake placement: the task to be woken never blocked");
        }
        let spin = super::spawn_on(
            "check-placed-spin",
            spinner,
            0,
            NICE_0_WEIGHT,
            a,
            CpuSet::of(a),
        )?;
        wait_for(
            || SPINNING.load(Ordering::Acquire) >= 1,
            "wake placement: the spinner never started",
        )?;
        let switched = spin.involuntary_switches();
        let kicks = super::kicks_begun(b);
        let placements = super::placements();
        if argument == 0 {
            super::wake(&woken);
        }
        let ran = spin_until(|| PLACED_RAN_ON.load(Ordering::Acquire) != 0);
        let switched_after = spin.involuntary_switches();
        STOP.store(true, Ordering::Release);
        wait_for(
            || DONE.load(Ordering::Acquire) >= 2,
            "wake placement: the woken task or the spinner never finished",
        )?;
        let ran_on = PLACED_RAN_ON.load(Ordering::Acquire).wrapping_sub(1);
        if ran && ran_on != a && ran_on != b {
            crate::console::println!(
                "  sched    wake placement, {case}: ran on processor {ran_on}, allowed only {a} and {b}"
            );
            return Err("a woken task was placed on a processor its affinity does not allow");
        }
        if ran && ran_on != a && super::placements() == placements {
            return Err("a woken task ran on another processor without a placement counted");
        }
        if ran && ran_on == b && super::kicks_begun(b) == kicks {
            return Err(
                "a woken task placed on an idle processor ran there, that processor not told",
            );
        }
        if !ran {
            return Err(
                "a woken task did not run within a second: the processor it was queued on not told, or never deciding",
            );
        }
        if ran_on == a {
            crate::console::println!(
                "  sched    wake placement, {case}: ran {ran}, on processor {ran_on}, home {a}, idle {b}"
            );
            return Err(
                "a task woken onto a busy processor ran there, not on the idle processor it may run on",
            );
        }
        if switched_after != switched {
            crate::console::println!(
                "  sched    wake placement, {case}: the spinner was switched away from {} time(s)",
                switched_after.saturating_sub(switched)
            );
            return Err(
                "a task woken onto a busy processor took it from its running task, with a processor idle",
            );
        }
        reap_to(allocations, "a woken task placed on an idle processor")?;
        drop((woken, spin));
    }
    Ok(())
}

/// The ways [`pulled_once`] wakes its task.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pull {
    /// Allowed here and at home, home busy: pulled (L.sched.90).
    Pulled,
    /// Pinned at home: stays (L.sched.90).
    Pinned,
    /// Home idle: stays (L.sched.90).
    HomeIdle,
    /// Woken by its sleep's end, not by a call: stays (L.sched.90).
    Timer,
    /// The waker's flips wide: stays (L.sched.91).
    Wide,
    /// Busy for a large share of its life: stays (L.sched.90).
    Busy,
}

/// How long the busy wakee of [`pulled_once`] runs before it blocks: over a
/// quarter of its life by the time it is woken.
const PULL_BUSY_NANOS: u64 = 40_000_000;

/// A task woken by a call made on this processor, homed on a busy one and
/// allowed on both, with nothing idle that it may run on, runs here, the
/// waker's processor; pinned, with its home idle, or woken by its sleep's
/// end, or busy for over a quarter of its life, it runs at home
/// (L.sched.90); and with the waker's flips wide it runs at home
/// (L.sched.91). Needs three processors and a domain that
/// steals work, as L.sched.85's case.
/// Verifies: L.sched.90, L.sched.91
fn a_wakee_is_pulled_onto_its_wakers_processor(topology: &Topology) -> Result<(), &'static str> {
    let online = topology.online();
    let steals = super::DOMAIN
        .get()
        .is_some_and(|domain| domain.mode().steals_work());
    if online < 3 || !steals {
        crate::console::println!(
            "  sched    wake-affine not checked: {online} processor(s), {} domain",
            if steals {
                "a stealing"
            } else {
                "a partitioned"
            }
        );
        return Ok(());
    }
    let here = super::current()
        .ok_or("the checking task is not running")?
        .cpu();
    let home = (here + 1) % online;
    for (case, how) in [
        ("pulled", Pull::Pulled),
        ("pinned", Pull::Pinned),
        ("home idle", Pull::HomeIdle),
        ("a sleep's end", Pull::Timer),
        ("wide", Pull::Wide),
        ("busy", Pull::Busy),
    ] {
        let mut last = Ok(());
        for _attempt in 0..3 {
            last = pulled_once(case, how, here, home);
            if last.is_ok() {
                break;
            }
        }
        last?;
    }
    crate::console::println!(
        "  sched    wake-affine: a task woken from a call ran on its waker's processor; pinned, home idle, a sleep's end, a wide wake and a busy task stayed home"
    );
    Ok(())
}

/// One run of a case of [`a_wakee_is_pulled_onto_its_wakers_processor`]:
/// the task is homed on `home`, the waker runs on `here`.
fn pulled_once(case: &str, how: Pull, here: usize, home: usize) -> Result<(), &'static str> {
    let allocations = crate::vmap::usage().allocations;
    STOP.store(false, Ordering::Release);
    SPINNING.store(0, Ordering::Release);
    DONE.store(0, Ordering::Release);
    PLACED_RAN_ON.store(0, Ordering::Release);
    let mut affinity = CpuSet::of(home);
    if how != Pull::Pinned {
        affinity
            .insert(here)
            .map_err(|_| "a processor outside the set's range")?;
    }
    // Blocked, or asleep, at home while home is idle.
    let argument = match how {
        Pull::Timer => 1,
        Pull::Busy => 2,
        _ => 0,
    };
    let woken = super::spawn_on(
        "check-pulled",
        placed_runner,
        argument,
        NICE_0_WEIGHT,
        home,
        affinity,
    )?;
    if !spin_until(|| woken.state() == BLOCKED && !woken.is_queued()) {
        return Err("wake-affine: the task to be woken never went to sleep");
    }
    // Home runs a spinner, so that its load average is high; for the
    // home-idle case the spinner stops just before the wake, so that home
    // is idle while its average would still let the load alone pull.
    let spin = super::spawn_on(
        "check-pulled-spin",
        spinner,
        0,
        NICE_0_WEIGHT,
        home,
        CpuSet::of(home),
    )?;
    wait_for(
        || SPINNING.load(Ordering::Acquire) >= 1,
        "wake-affine: the spinner never started",
    )?;
    let pulls = super::pulls();
    if how == Pull::Timer {
        // Busy here throughout, so that no processor it may run on is idle
        // when its time comes and L.sched.85 has nowhere to place it.
    } else {
        settle(how);
        if how == Pull::HomeIdle {
            STOP.store(true, Ordering::Release);
            wait_for(
                || DONE.load(Ordering::Acquire) >= 1 && !spin.is_queued(),
                "wake-affine: the spinner never stopped",
            )?;
        }
        let now = crate::timer::now_nanos();
        if how == Pull::Wide {
            let domain_cpus = super::DOMAIN.get().map_or(1, |domain| domain.cpus().len());
            let factor = u32::try_from(domain_cpus).unwrap_or(u32::MAX);
            woken.set_wakee_flips(factor, now);
            let _ = super::with_current(|me| {
                me.set_wakee_flips(factor.saturating_mul(factor).saturating_add(1), now);
            });
        }
        // A call's wake, as a futex's or a pipe's is.
        super::call_entered();
        super::wake(&woken);
        super::call_left();
        if how == Pull::Wide {
            let _ = super::with_current(|me| me.set_wakee_flips(0, now));
        }
    }
    let ran = spin_until(|| PLACED_RAN_ON.load(Ordering::Acquire) != 0);
    STOP.store(true, Ordering::Release);
    notify();
    let finished = 2;
    wait_for(
        || DONE.load(Ordering::Acquire) >= finished,
        "wake-affine: the woken task or the spinner never finished",
    )?;
    let ran_on = PLACED_RAN_ON.load(Ordering::Acquire).wrapping_sub(1);
    let pulled = super::pulls() != pulls;
    if !ran {
        return Err("wake-affine: a woken task did not run within its patience");
    }
    let expected = if how == Pull::Pulled { here } else { home };
    if ran_on != expected {
        crate::console::println!(
            "  sched    wake-affine, {case}: ran on processor {ran_on}, waker on {here}, home {home}, pulls counted {pulled}"
        );
        return Err(pull_sentence(how));
    }
    if pulled != (how == Pull::Pulled) {
        crate::console::println!("  sched    wake-affine, {case}: pulls counted {pulled}");
        return Err("wake-affine: the pull count does not match where the task ran");
    }
    reap_to(
        allocations,
        "a woken task pulled onto its waker's processor",
    )?;
    drop((woken, spin));
    Ok(())
}

/// Wait [`PULL_SETTLE_NANOS`] before a case of [`pulled_once`] wakes its
/// task, long enough for home's average to show the spinner. Asleep here,
/// so this processor's average falls below it and the load alone would
/// pull; busy here for the busy wakee, so that both come near one task's
/// and the wakee's own load is what keeps it home.
fn settle(how: Pull) {
    if how == Pull::Busy {
        let settled = crate::timer::now_nanos().saturating_add(PULL_SETTLE_NANOS);
        while crate::timer::now_nanos() < settled {
            core::hint::spin_loop();
        }
    } else {
        super::sleep_for(PULL_SETTLE_NANOS);
    }
}

/// The sentence a case of [`pulled_once`] fails with when its task ran on
/// the wrong processor.
fn pull_sentence(how: Pull) -> &'static str {
    match how {
        Pull::Pulled => {
            "a task woken from a call, home busy and nothing idle, was not pulled onto its waker's processor"
        }
        Pull::Pinned => "a pinned task was pulled onto its waker's processor",
        Pull::HomeIdle => "a task whose home was idle was pulled onto its waker's processor",
        Pull::Timer => "a task woken by its sleep's end was pulled onto another processor",
        Pull::Wide => "a wide wake pulled its task onto the waker's processor",
        Pull::Busy => "a busy task was pulled onto its waker's processor",
    }
}

/// How long [`pulled_once`] lets the spinner run before it wakes its task.
const PULL_SETTLE_NANOS: u64 = 100_000_000;

/// A task's last reference dropped with interrupts masked, as under a run queue's lock
/// or in an interrupt: its address space comes back through the reaper, not there, and soon.
///
/// The mask holds this processor alone, so the reaper's list is held too while the case looks:
/// a reaper on another processor would otherwise finish the drop first, which is no fault.
///
/// Verifies: L.sched.171, L.sched.172
fn check_a_last_drop_where_sleeping_is_forbidden() -> Result<(), &'static str> {
    fn ends_at_once(_: usize) {}
    let space = crate::user::space::AddressSpace::new()
        .map_err(|_| "no address space for the last-drop case")?;
    let held = Arc::downgrade(&space);
    let here = super::this_cpu().ok_or("no processor")?;
    let task = super::spawn_on_in(
        "last-drop",
        ends_at_once,
        0,
        NICE_0_WEIGHT,
        here,
        *super::domain_cpus().ok_or("no domain")?,
        Some(space),
    )?;
    // Ended and reaped, so that this is the last reference.
    let deadline = crate::timer::now_nanos().saturating_add(10_000_000_000);
    while !task.is_dead() || Arc::strong_count(&task) > 1 {
        if crate::timer::now_nanos() > deadline {
            return Err("the last-drop case's task was not reaped");
        }
        let _ = super::reap();
        super::give_way();
    }
    let (before, finished_before) = super::leftovers::counts();
    super::leftovers::hold_list();
    let saved = <crate::arch::Irq as IrqControl>::disable();
    drop(task);
    let (after, _) = super::leftovers::counts();
    let stayed = held.strong_count() != 0;
    super::leftovers::let_go_of_list();
    <crate::arch::Irq as IrqControl>::restore(saved);
    if after != before + 1 {
        return Err("a task's last drop with interrupts masked did not go to the reaper");
    }
    if !stayed {
        return Err(
            "a task's last drop with interrupts masked gave back its address space where it ran",
        );
    }
    let deadline = crate::timer::now_nanos().saturating_add(LAST_DROP_BOUND_NANOS);
    while held.strong_count() != 0 || super::leftovers::counts().1 <= finished_before {
        if crate::timer::now_nanos() > deadline {
            return Err("the reaper did not finish a task's last drop in time");
        }
        super::give_way();
    }
    Ok(())
}

/// How long the case above gives the reaper. A nudge is one timer interrupt
/// and a switch; this is the row's bound under a loaded emulator, not a claim of speed.
const LAST_DROP_BOUND_NANOS: u64 = 5_000_000_000;

/// Set by [`sleeps_past_an_early_expiry`] when its sleep is over.
static EARLY_EXPIRY_WOKE: AtomicBool = AtomicBool::new(false);

/// Ask for an expiry almost at once, then sleep past it on a processor with nothing else to run.
fn sleeps_past_an_early_expiry(_: usize) {
    crate::timer::after(1_000);
    super::sleep_for(20_000_000);
    EARLY_EXPIRY_WOKE.store(true, Ordering::Release);
}

/// A processor idle with a sleeper filed, whose one-shot fires ahead of the sleeper's deadline,
/// still wakes it at that deadline: an expiry early or spurious does not lose the next one.
///
/// Verifies: L.sched.174
fn check_an_early_expiry_does_not_lose_the_next() -> Result<(), &'static str> {
    let processors = crate::smp::count();
    let Some(here) = super::this_cpu() else {
        return Err("no processor");
    };
    if processors < 2 {
        return Ok(());
    }
    let other = (here + 1) % processors;
    for round in 0..2 {
        EARLY_EXPIRY_WOKE.store(false, Ordering::Release);
        let _task = super::spawn_on(
            "early-expiry",
            sleeps_past_an_early_expiry,
            0,
            NICE_0_WEIGHT,
            other,
            CpuSet::of(other),
        )?;
        let deadline = crate::timer::now_nanos().saturating_add(5_000_000_000);
        while !EARLY_EXPIRY_WOKE.load(Ordering::Acquire) {
            if crate::timer::now_nanos() > deadline {
                crate::console::println!("  tasks    lost to an early expiry in round {round}");
                return Err("a sleeper on an idle processor was lost to an early expiry");
            }
            super::sleep_for(1_000_000);
        }
    }
    Ok(())
}
