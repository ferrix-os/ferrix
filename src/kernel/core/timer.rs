//! Time: a counter that always runs, and an interrupt that arrives later.
//!
//! Two different things, deliberately kept apart. The *counter* answers "how
//! long since boot" and is read, never waited on — the HPET's main counter on
//! x86-64, `CNTVCT_EL0` on AArch64. The *timer* is an interrupt scheduled for
//! a future instant: the local APIC timer, or `CNTV_CVAL_EL0`. A kernel that
//! conflates them ends up measuring elapsed time by counting its own ticks,
//! which measures the interrupt rate rather than the passage of time and
//! cannot notice when the two disagree.
//!
//! Stage 3's exit criterion depends on that separation: it counts ticks with
//! one and measures how long they took with the other.

use core::sync::atomic::{AtomicI64, AtomicU64, Ordering};

use ferrix_sync::IrqControl;

use crate::arch;
use crate::irq::{self, IrqError};

/// Timer interrupts taken since boot.
static TICKS: AtomicU64 = AtomicU64::new(0);

/// The period to re-arm with on each tick, or zero for a one-shot.
static INTERVAL: AtomicU64 = AtomicU64::new(0);

/// When the next periodic tick is due, on [`now_nanos`]'s timescale.
///
/// A periodic timer is a *schedule*, not a delay repeated: tick `n` is due at
/// `start + n * interval`, and the instant it actually arrived has no say in
/// when tick `n + 1` is due. Keeping the deadline here rather than re-deriving
/// it from the clock inside the handler is what makes that true.
static DEADLINE: AtomicU64 = AtomicU64::new(0);

/// How far behind the schedule may fall before it is abandoned rather than
/// caught up.
///
/// Catching up matters: a tick delivered late must not push the next one late
/// as well, or a periodic timer on a busy machine drifts without bound. But
/// catching up without a limit is its own failure — a kernel held off for a
/// second with a millisecond period owes a thousand interrupts, and delivering
/// them back to back is a storm that arrives exactly when the machine is least
/// able to absorb it. Past this many intervals the debt is written off and the
/// schedule restarts from now.
const MAX_CATCH_UP: u64 = 16;

/// Register the tick handler on whichever interrupt this machine's timer uses.
///
/// # Errors
///
/// Whatever [`irq::register`] reports, which at this point can only mean two
/// subsystems claimed the same line.
pub fn init() -> Result<(), IrqError> {
    irq::register(arch::timer_irq(), on_tick)
}

/// What a timer interrupt does.
///
/// Re-arming here rather than in hardware's periodic mode is a deliberate
/// choice: AArch64's generic timer has no periodic mode at all — it compares
/// against an absolute instant — so a kernel that relied on the local APIC's
/// would need two different notions of "periodic". One-shot is the primitive
/// both machines have, and stage 5's tickless scheduler wants exactly that.
fn on_tick(_irq: u32) {
    let _ = TICKS.fetch_add(1, Ordering::Relaxed);
    let interval = INTERVAL.load(Ordering::Relaxed);
    if interval != 0 {
        // **From the deadline that just passed, not from now.** Arming for
        // `interval` here would make the period `interval` plus however long
        // this interrupt took to arrive and be handled, every single time —
        // so the error would not average out, it would accumulate, and a
        // timer asked for a thousand ticks a second would deliver however
        // many the machine's interrupt latency allowed. Under an emulator
        // that is a factor of two.
        let next = DEADLINE.load(Ordering::Relaxed).saturating_add(interval);
        arm_periodic(next, interval);
    } else {
        // **Not optional, and not symmetry for its own sake.** AArch64's timer
        // interrupt is level triggered: the line stays asserted for as long as
        // the comparator is in the past. A one-shot that returned without
        // disarming would be acknowledged, re-asserted before the handler had
        // returned, and the machine would take that interrupt forever.
        // Nothing is armed from here on, whichever deadline this was.
        if let Some(slot) = armed_slot() {
            slot.store(0, Ordering::Relaxed);
        }
        arch::timer_disarm_fired();
    }
    // The scheduler arms this timer for the moment its processor next has a
    // decision to make, so every expiry is one. It only sets a flag: the
    // decision itself is made at interrupt exit, once the controller has been
    // acknowledged. Nothing happens here before the scheduler is up.
    crate::sched::timer_expired();
}

/// The most processors whose one-shot this module remembers.
const PROCESSORS: usize = 256;

/// When each processor's one-shot is armed to fire, on [`now_nanos`]'s
/// timescale, or zero for none armed (or not known).
///
/// # Why a decision is not a reprogramming
///
/// The scheduler asks for its next decision at every switch and every wake
/// that wants one, which is several times a round trip between two programs.
/// Under a hypervisor each reprogramming is an exit -- on x86-64 the local
/// APIC's registers are memory the hypervisor emulates -- and a channel round
/// trip took four of them. So a one-shot already armed no later than the
/// deadline asked for is left as it is: it fires early, the scheduler finds
/// nothing yet due and asks again, and the asking is what was going to happen
/// anyway. Only a deadline earlier than the one armed is written. An early
/// interrupt costs one decision; a late one would cost a task its turn.
///
/// # Why a skip is never late
///
/// What is kept is an upper bound on when the interrupt fires: the clock is
/// read *after* the architecture has armed the hardware, plus the delay
/// asked for. The hardware's count starts at or before that read -- the
/// local APIC's at the write of its initial count, the generic timer's from
/// the counter value its comparator was computed from -- and is the delay
/// rounded down to whole timer ticks, so it fires no later than the bound.
/// A request is skipped when that bound is no later than its own deadline,
/// and then it is never served late: the one exception is the hardware's
/// own, a delay shorter than one timer tick, which every arm rounds up to
/// one tick whether or not anything is skipped. Read before the write, the
/// bound could be early by the time the write took -- an exit under a
/// hypervisor -- and a skip late by as much.
///
/// A request is also skipped when the deadline the armed one-shot was
/// written for ([`REQUESTED`]) is no later than its own. Such a request may
/// be served late by up to the time from the clock reading that deadline
/// came from to the end of its write (for `after_from`, the decision's): as
/// late as the request that wrote it already is, and no later.
static ARMED: [AtomicU64; PROCESSORS] = [const { AtomicU64::new(0) }; PROCESSORS];

/// The deadline each processor's armed one-shot was asked for, on
/// [`now_nanos`]'s timescale: what [`ARMED`]'s bound was written for, a
/// little earlier than it by the write's own time. Meaningful only while
/// [`ARMED`] is not zero.
///
/// **Why it is kept.** A sleeper's deadline is asked for again at every
/// decision, as the same instant. Its arm's bound is read after the write,
/// so it is later than the deadline by the write's time, and the second
/// request, for the same instant, found the bound later than it and wrote
/// the hardware again: an exit at every switch of a round trip while any
/// task slept on the processor. A request no earlier than the one the
/// armed one-shot was written for is served by that one-shot exactly as
/// well as the first request was -- late by what the first is late by (see
/// [`ARMED`]) -- so it is skipped too.
static REQUESTED: [AtomicU64; PROCESSORS] = [const { AtomicU64::new(0) }; PROCESSORS];

/// How many times this module has written each processor's timer for a
/// one-shot or stopped it: [`after_from`]'s arms and [`stop`]'s disarms,
/// the writes its skips exist to save. Counted by a load and a store, with
/// interrupts masked on that processor, which alone writes its own count.
static WRITES: [AtomicU64; PROCESSORS] = [const { AtomicU64::new(0) }; PROCESSORS];

/// Count one write of this processor's timer in [`WRITES`].
#[inline]
fn count_write() {
    if let Some(writes) = crate::smp::this_cpu().and_then(|cpu| WRITES.get(cpu.logical)) {
        writes.store(
            writes.load(Ordering::Relaxed).wrapping_add(1),
            Ordering::Relaxed,
        );
    }
}

/// This processor's count in [`WRITES`], for the skipped-arm check.
pub fn writes_here() -> u64 {
    crate::smp::this_cpu()
        .and_then(|cpu| WRITES.get(cpu.logical))
        .map_or(0, |writes| writes.load(Ordering::Relaxed))
}

/// The deadline this processor's one-shot was last asked for ([`REQUESTED`]), zero with none:
/// read by `schedule=windows`'s boot check alone (ledger 7549 WY.1, WY.9).
#[cfg(all(ferrix_schedule = "windows", ferrix_checks = "on"))]
#[inline]
pub(crate) fn requested_here() -> u64 {
    crate::smp::this_cpu()
        .and_then(|cpu| REQUESTED.get(cpu.logical))
        .map_or(0, |requested| requested.load(Ordering::Relaxed))
}

/// This processor's slot in [`ARMED`], once processors have records.
fn armed_slot() -> Option<&'static AtomicU64> {
    crate::smp::this_cpu().and_then(|cpu| ARMED.get(cpu.logical))
}

/// Fire the timer interrupt once, `nanos` from now: or sooner, when it is
/// armed already for sooner (see [`ARMED`]).
///
/// Called with interrupts masked on the processor whose timer it arms, as the
/// scheduler calls it.
pub fn after(nanos: u64) {
    // Masked from the clock's read to the record: a caller out of `after_from`'s contract, with
    // a one-shot this short firing between the arm and the record, leaves a deadline on record
    // with nothing armed, and every later ask goes without (`L.sched.174`).
    let saved = <arch::Irq as IrqControl>::disable();
    after_from(nanos, now_nanos());
    <arch::Irq as IrqControl>::restore(saved);
}

/// [`after`], for a caller that read the clock at `now` a moment ago: the
/// scheduler, which reads it once a decision. The deadline asked for is
/// taken from `now`, so it is no later than [`after`]'s would be, and a skip
/// it allows is no later than [`after`]'s would be (see [`ARMED`] for how
/// late that is); the bound kept after an arm is still read after the
/// write.
pub fn after_from(nanos: u64, now: u64) {
    arm_from(nanos, now, None);
}

/// For a window's absolute deadline, discount time spent selecting
/// the task before programming a relative countdown. A retained arm
/// still takes no reading. Keep the original request for the next
/// comparison and the actual delay for the post-write upper bound.
#[inline]
pub(crate) fn arm_from(nanos: u64, now: u64, floor: Option<u64>) {
    debug_assert!(
        !arch::interrupts_enabled(),
        "timer::after_from with interrupts open: an expiry before its record loses the next one"
    );
    // A load first, and the swap only for a periodic timer: a one-shot asked
    // for at every switch makes no read-modify-write here.
    let periodic =
        INTERVAL.load(Ordering::Relaxed) != 0 && INTERVAL.swap(0, Ordering::Relaxed) != 0;
    let Some(cpu) = crate::smp::this_cpu().map(|cpu| cpu.logical) else {
        arch::timer_arm(nanos);
        return;
    };
    let (Some(slot), Some(requested)) = (ARMED.get(cpu), REQUESTED.get(cpu)) else {
        arch::timer_arm(nanos);
        return;
    };
    let wanted = now.saturating_add(nanos).max(1);
    let armed = slot.load(Ordering::Relaxed);
    if !periodic && armed != 0 && (armed <= wanted || requested.load(Ordering::Relaxed) <= wanted) {
        return;
    }
    let nanos = match floor {
        Some(minimum) if nanos > minimum => {
            wanted.saturating_sub(now_nanos()).clamp(minimum, nanos)
        }
        _ => nanos,
    };
    arch::timer_arm(nanos);
    count_write();
    // After the arm, so that what is kept bounds the interrupt from above.
    slot.store(now_nanos().saturating_add(nanos).max(1), Ordering::Relaxed);
    requested.store(wanted, Ordering::Relaxed);
}

/// Make this processor's one-shot fire at `deadline` and no sooner, or not at
/// all: for the end of a scheduler's decision and a deadline still ahead
/// (`ferrix_sched::after_decision`, `L.sched.202`), on a machine where writing
/// the comparator is one instruction ([`arch::timer_is_register`]). There the
/// skips [`ARMED`] explains cost more than they save: an interrupt for a
/// deadline that has moved is a whole trap and a decision for nothing.
///
/// Returns false, having done nothing, on every other machine. Called with
/// interrupts masked, as [`after_from`] is.
#[cfg(not(ferrix_schedule = "windows"))]
pub(crate) fn exactly(deadline: Option<u64>, now: u64) -> bool {
    debug_assert!(
        !arch::interrupts_enabled(),
        "timer::exactly with interrupts open: an expiry before its record loses the next one"
    );
    if !arch::timer_is_register() || INTERVAL.load(Ordering::Relaxed) != 0 {
        return false;
    }
    let Some(cpu) = crate::smp::this_cpu().map(|cpu| cpu.logical) else {
        return false;
    };
    let (Some(slot), Some(requested)) = (ARMED.get(cpu), REQUESTED.get(cpu)) else {
        return false;
    };
    let armed = slot.load(Ordering::Relaxed) != 0;
    let Some(deadline) = deadline else {
        if armed {
            slot.store(0, Ordering::Relaxed);
            arch::timer_disarm();
            count_write();
        }
        return true;
    };
    let wanted = deadline.max(1);
    if armed && requested.load(Ordering::Relaxed) == wanted {
        return true;
    }
    let nanos = wanted.saturating_sub(now);
    arch::timer_arm(nanos);
    count_write();
    // After the arm, as in `arm_from`: the bound is never early.
    slot.store(now_nanos().saturating_add(nanos).max(1), Ordering::Relaxed);
    requested.store(wanted, Ordering::Relaxed);
    true
}

/// Fire the timer interrupt every `nanos` until [`stop`].
///
/// Every `nanos` from *now*, and thereafter on that schedule: the periods are
/// measured from the deadlines they were due at rather than from the instants
/// the interrupts arrived, so a late tick does not make its successors late.
pub fn every(nanos: u64) {
    if let Some(slot) = armed_slot() {
        slot.store(0, Ordering::Relaxed);
    }
    let next = now_nanos().saturating_add(nanos);
    INTERVAL.store(nanos, Ordering::Relaxed);
    arm_periodic(next, nanos);
}

/// Record `next` as the deadline and arm for it, resynchronising if the
/// schedule has fallen too far behind to be worth catching up.
fn arm_periodic(next: u64, interval: u64) {
    let now = now_nanos();
    let behind = now.saturating_sub(next);
    let next = if behind > interval.saturating_mul(MAX_CATCH_UP) {
        now.saturating_add(interval)
    } else {
        next
    };
    DEADLINE.store(next, Ordering::Relaxed);
    arm_at(next);
}

/// Arm the hardware for an absolute deadline.
///
/// The architecture layer takes a delay because that is what a countdown timer
/// like the local APIC's can be given, so the subtraction happens here — once,
/// against the same counter every deadline is expressed in.
///
/// A one-shot at an absolute deadline is what a sleeping task wants, since it
/// knows when it should wake rather than how long it has left; stage 5 can
/// make this public the moment it has a caller for it.
fn arm_at(deadline: u64) {
    // A deadline in the past becomes a delay of zero, which the architecture
    // layer arms as its smallest possible interval: late, but arriving, which
    // is the only useful reading of "wake me at a time that has passed".
    arch::timer_arm(deadline.saturating_sub(now_nanos()));
}

/// Stop the timer. The counter keeps running; it always does.
///
/// A one-shot is left to fire rather than written off, for the reason
/// [`ARMED`] gives: what it costs is one decision that finds nothing to do,
/// where stopping it is an exit under a hypervisor every time a processor
/// goes quiet. A periodic timer, which would fire for ever, is stopped.
pub fn stop() {
    // A load first, and the swap only for a periodic timer: a one-shot asked
    // for at every switch makes no read-modify-write here.
    let periodic =
        INTERVAL.load(Ordering::Relaxed) != 0 && INTERVAL.swap(0, Ordering::Relaxed) != 0;
    // A one-shot is left alone, armed or not: one that fired leaves the
    // hardware quiet (`timer_disarm_fired`), one never armed was not written,
    // and one armed costs one early decision. Writing it was two exits at
    // every switch to a processor with nothing waiting, which is every switch
    // of a round trip. Without a slot to say so, it is stopped as before.
    if periodic || armed_slot().is_none() {
        if let Some(slot) = armed_slot() {
            slot.store(0, Ordering::Relaxed);
        }
        arch::timer_disarm();
        count_write();
    }
}

/// Timer interrupts taken since boot.
pub fn ticks() -> u64 {
    TICKS.load(Ordering::Relaxed)
}

/// Nanoseconds since the counter started, which is some point inside firmware.
///
/// Only differences between two of these mean anything. The arithmetic is done
/// in 128 bits because the obvious 64-bit form overflows after about eighteen
/// seconds at a 1 `GHz` counter, which is exactly long enough to pass every
/// test and fail on a real machine.
pub fn now_nanos() -> u64 {
    let hz = arch::counter_hz();
    if hz == 0 {
        return 0;
    }
    ticks_to_nanos(arch::counter_now(), hz)
}

/// [`now_nanos`], and the counter reading it was made from while kernel time
/// is counted (`sched::vtime::counting`, whose counter is then the clock's):
/// one reading for a decision's charge, in nanoseconds, and its settle of
/// kernel time, in ticks.
#[inline]
pub(crate) fn now_with_ticks() -> (u64, Option<u64>) {
    if !crate::sched::vtime::counting() {
        return (now_nanos(), None);
    }
    let ticks = arch::cheap_counter();
    (ticks_to_nanos(ticks, arch::counter_hz()), Some(ticks))
}

/// `ticks` of the free-running counter in nanoseconds, for a count kept in
/// ticks (a task's kernel time, `sched::vtime`). Zero before the counter's
/// rate is known.
pub(crate) fn counter_ticks_to_nanos(ticks: u64) -> u64 {
    ticks_to_nanos(ticks, arch::counter_hz())
}

/// `ticks` of a `hz` counter in nanoseconds: `ferrix_vdso::counter_nanos`,
/// whose host tests hold it to the 128-bit formula.
#[inline]
fn ticks_to_nanos(ticks: u64, hz: u64) -> u64 {
    ferrix_vdso::counter_nanos(ticks, hz)
}

/// How fast the free-running counter counts.
pub fn counter_hz() -> u64 {
    arch::counter_hz()
}

/// The wall clock's offset from [`now_nanos`], or `ferrix_vdso::WALL_UNSET`
/// while nothing has set it (NATIVE-SERVICES.md §8, NS-11a): the core's, in
/// every kernel whatever its personality. One word, so the offset and whether
/// it was set are read together.
static WALL_OFFSET: AtomicI64 = AtomicI64::new(ferrix_vdso::WALL_UNSET);

/// Set the wall clock to `target` nanoseconds since the epoch: the boot's
/// reading of firmware's clock, and under `personality=kernel` the Linux
/// setters' (`syscall::time::set_realtime`).
pub fn set_wall_clock(target: u64) {
    WALL_OFFSET.store(
        ferrix_vdso::wall_offset(target, now_nanos()),
        Ordering::Relaxed,
    );
}

/// The wall clock's offset from [`now_nanos`], `None` while it is unset.
pub fn wall_offset() -> Option<i64> {
    let offset = WALL_OFFSET.load(Ordering::Relaxed);
    (offset != ferrix_vdso::WALL_UNSET).then_some(offset)
}

/// Put back an offset [`wall_offset`] answered, for a check that set the
/// clock.
pub fn restore_wall_offset(offset: Option<i64>) {
    WALL_OFFSET.store(offset.unwrap_or(ferrix_vdso::WALL_UNSET), Ordering::Relaxed);
}

/// The wall clock in whole seconds since the epoch, `None` while it is unset
/// or reads before the epoch: `CLOCK_READ` 1's answer.
pub fn wall_seconds() -> Option<u64> {
    ferrix_vdso::wall_seconds(WALL_OFFSET.load(Ordering::Relaxed), now_nanos())
}
