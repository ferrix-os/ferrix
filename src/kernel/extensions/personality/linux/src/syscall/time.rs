//! Clocks, sleeping, and the bytes a libc asks for before `main`.
//!
//! Two groups of call that look unrelated and are here for the same reason:
//! a static binary reaches for both during startup, before it has printed
//! anything, and a missing answer to either does not fail loudly. The first
//! real program to run on Ferrix -- busybox's `sh` -- span forever on
//! `clock_gettime(CLOCK_MONOTONIC)` returning `ENOSYS`, waiting for time to
//! pass on a clock that could not say it had.

use ferrix_linux_abi::errno::Errno;
use ferrix_linux_abi::nr::Syscall;
use ferrix_linux_abi::types::{
    CLOCK_BOOTTIME, CLOCK_MONOTONIC, CLOCK_MONOTONIC_COARSE, CLOCK_MONOTONIC_RAW,
    CLOCK_PROCESS_CPUTIME_ID, CLOCK_REALTIME, CLOCK_REALTIME_COARSE, CLOCK_THREAD_CPUTIME_ID,
};

use crate::sched;
use crate::sched::WaitQueue;
use crate::syscall::attributes::int;
use crate::syscall::process::Process;
use crate::syscall::signal::RestartBlock;
use crate::syscall::thread::Thread;
use crate::syscall::timens::{self, Shift};
use crate::syscall::uaccess::{self, WORD};
use crate::trap::Abi;

/// Nanoseconds in a second.
const NANOS: u64 = 1_000_000_000;

/// Timer slack: how late a thread's sleeping calls may be woken, Linux's
/// `timer_slack_ns` (`docs/TIMER-SLACK.md`). Each call adds what [`Slack`]
/// gives it to the deadline it computed and waits to that later instant; the
/// waits themselves are unchanged.
///
/// [`Slack`]: slack::Slack
pub(crate) mod slack {
    use ferrix_linux_abi::errno::Errno;

    use crate::object::process::Host;
    use crate::syscall::thread::Thread;

    /// A thread's slack until something sets it: Linux's `init_task`'s.
    pub(crate) const DEFAULT_NS: u64 = 50_000;

    /// The most a select-type call's estimate comes to: Linux's
    /// `MAX_SLACK`, 100 ms (`fs/select.c`).
    pub(crate) const MAX_ESTIMATE_NS: u64 = 100_000_000;

    /// `prctl`'s `PR_SET_TIMERSLACK`.
    pub(crate) const PR_SET_TIMERSLACK: i32 = 29;
    /// `prctl`'s `PR_GET_TIMERSLACK`.
    pub(crate) const PR_GET_TIMERSLACK: i32 = 30;

    /// A calling thread's slack and nice value, which is all the rule reads.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) struct Slack {
        /// Its timer slack, in nanoseconds.
        pub(crate) nanos: u64,
        /// Its nice value: a nice thread's select-type calls scale by more.
        pub(crate) nice: i32,
    }

    impl Slack {
        /// `thread`'s.
        pub(crate) fn of(thread: &Thread) -> Slack {
            Slack {
                nanos: thread.timer_slack(),
                nice: thread.nice(),
            }
        }

        /// The running task's thread's, when it is one of `process`'s: the
        /// caller of a call that is handed only its process. Otherwise -- a
        /// kernel task making the call for a check -- the default, at nice 0.
        pub(crate) fn of_caller(process: &crate::object::process::Process) -> Slack {
            crate::syscall::thread::with_current(|thread| Slack::of_running(Some(thread), process))
                .unwrap_or_else(|| Slack::of_running(None, process))
        }

        /// [`Slack::of_caller`]'s choice, given the running task's thread:
        /// that thread's when it is one of `process`'s, else the default at
        /// nice 0.
        pub(crate) fn of_running(
            running: Option<&Thread>,
            process: &crate::object::process::Process,
        ) -> Slack {
            running
                .filter(|thread| core::ptr::eq(thread.process().core(), process))
                .map_or(
                    Slack {
                        nanos: DEFAULT_NS,
                        nice: 0,
                    },
                    Slack::of,
                )
        }

        /// What a sleep-type call adds: `nanosleep`, `clock_nanosleep`
        /// (relative and absolute), a timed futex wait, `rt_sigtimedwait`
        /// with a nonzero timeout and `semtimedop`. The slack itself.
        pub(crate) fn sleep(self) -> u64 {
            self.nanos
        }

        /// What a select-type call with `left` nanoseconds to wait adds:
        /// Linux's `select_estimate_accuracy`. Nothing for a thread with no
        /// slack; otherwise a thousandth of the wait, a two-hundredth for a
        /// nice thread, at most [`MAX_ESTIMATE_NS`], and never less than the
        /// slack. A zero timeout does not sleep, and its caller asks nothing.
        pub(crate) fn select(self, left: u64) -> u64 {
            if self.nanos == 0 {
                return 0;
            }
            let divisor = if self.nice > 0 { 200 } else { 1000 };
            (left / divisor).min(MAX_ESTIMATE_NS).max(self.nanos)
        }
    }

    /// `deadline`, `slack` later: saturating, as Linux's `ktime_add_safe`.
    pub(crate) fn late(deadline: u64, slack: u64) -> u64 {
        deadline.saturating_add(slack)
    }

    /// `PR_SET_TIMERSLACK` (`set`) and `PR_GET_TIMERSLACK` on `thread`, as
    /// Linux's `kernel/sys.c` answers them: a set of zero goes back to the
    /// thread's default, and a get is the slack, at most `ULONG_MAX`.
    ///
    /// # Errors
    ///
    /// None; the result type is `prctl`'s.
    pub(crate) fn prctl(thread: &Thread, set: bool, arg2: u64) -> Result<usize, Errno> {
        if set {
            thread.set_timer_slack(arg2);
            return Ok(0);
        }
        Ok(usize::try_from(thread.timer_slack()).unwrap_or(usize::MAX))
    }
}

/// `CLOCK_REALTIME_ALARM`, `CLOCK_BOOTTIME_ALARM` and `CLOCK_TAI`, from
/// `linux/time.h`: clocks Linux has that no call here sets. Of the three only
/// `CLOCK_TAI` can be read, in [`sys_clock_gettime`].
pub(crate) const CLOCK_REALTIME_ALARM: u32 = 8;
/// See [`CLOCK_REALTIME_ALARM`].
pub(crate) const CLOCK_BOOTTIME_ALARM: u32 = 9;
/// See [`CLOCK_REALTIME_ALARM`].
const CLOCK_TAI: u32 = 11;

/// How wide the two fields of a `timespec` or `timeval` are.
///
/// The reason `clock_gettime` and `clock_gettime64` are separate calls on
/// ARMv7-A: the first writes two `long`s, which are 32 bits there, and the
/// second writes two 64-bit fields whatever the architecture. On the 64-bit
/// pair both come out the same -- except to an i386 program, whose `long` is
/// 32 bits on this 64-bit kernel too: [`TimeWidth::in_abi`] gives the two
/// forms it passes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeWidth {
    /// Two `long`s: this architecture's pointer width.
    Native,
    /// Two 64-bit fields.
    Wide,
    /// An i386 program's two `long`s: Linux's `old_timespec32` and
    /// `old_timeval32`, 32 bits each.
    Compat,
    /// An i386 program's `__kernel_timespec`: two 64-bit fields, of which
    /// `tv_nsec`'s upper half is padding, as for any 32-bit program.
    CompatWide,
}

impl TimeWidth {
    /// This width as a call that came in by `abi` passes it: an i386
    /// program's `long` is 32 bits.
    pub(crate) const fn in_abi(self, abi: Abi) -> TimeWidth {
        match (self, abi) {
            (TimeWidth::Native, Abi::Compat) => TimeWidth::Compat,
            (TimeWidth::Wide, Abi::Compat) => TimeWidth::CompatWide,
            (width, _) => width,
        }
    }

    /// Bytes in each of the two fields.
    pub(crate) const fn field_bytes(self) -> usize {
        match self {
            TimeWidth::Native => WORD,
            TimeWidth::Wide | TimeWidth::CompatWide => 8,
            TimeWidth::Compat => 4,
        }
    }

    /// Whether the caller's `long` is 32 bits, so that a 64-bit `tv_nsec`
    /// keeps only its low half, as `get_timespec64` keeps it for a 32-bit
    /// program: the rest is padding a libc need not write.
    pub(crate) const fn long_is_32(self) -> bool {
        match self {
            TimeWidth::Native | TimeWidth::Wide => WORD == 4,
            TimeWidth::Compat | TimeWidth::CompatWide => true,
        }
    }
}

/// Nanoseconds since the high-resolution counter started: the kernel's own
/// clock, `timer::now_nanos`.
///
/// That is `counter * 10^9 / hz` rounded down, `u64::MAX` past 64 bits and
/// zero before the counter's rate is known, exactly as the 128-bit product
/// this computed until 2026-11-13 gave it. `ferrix_vdso::counter_nanos`'
/// host test `counter_nanos_is_the_wide_formula_exactly` holds it to that
/// formula (`L.sched.6`). It splits the work at whole seconds into two 64-bit
/// divisions the processor makes itself, where the 128-bit division was a
/// library call. The product never fits 64 bits for long: at the x86-64 QEMU
/// machine's 100 MHz, `counter * 10^9` overflows after about three minutes.
pub(crate) fn now_nanos() -> u64 {
    crate::timer::now_nanos()
}

/// What `CLOCK_REALTIME` reads minus what the counter reads, in nanoseconds.
///
/// Zero until something sets the clock, so the wall clock starts at the epoch
/// at boot (see [`sys_clock_gettime`]). An offset rather than a stored time so
/// that the real-time clock goes on advancing with the counter after it is
/// set, which is the whole of what setting a clock means. Kept by the core
/// (`timer::wall_offset`, NATIVE-SERVICES.md §8, NS-11a), which also knows
/// whether anything set it; inside linuxd, linuxd's own copy.
pub(crate) fn realtime_offset() -> i64 {
    crate::timer::wall_offset().unwrap_or(0)
}

/// `CLOCK_REALTIME`, in nanoseconds since the epoch.
pub(crate) fn realtime_nanos() -> u64 {
    let real = i128::from(now_nanos()) + i128::from(realtime_offset());
    u64::try_from(real.max(0)).unwrap_or(u64::MAX)
}

/// The wall clock as a check saves it before setting it: its offset, `None` while
/// nothing set it, so that [`restore_realtime_offset`] puts back an unset clock unset
/// (NATIVE-SERVICES.md §8, NS-11a; ledger 12271 V1).
pub(crate) fn saved_realtime() -> Option<i64> {
    crate::timer::wall_offset()
}

/// Put back what [`saved_realtime`] saved, or set the offset a check wants.
pub(crate) fn restore_realtime_offset(offset: Option<i64>) {
    super::vdso::publish_realtime_offset(|| crate::timer::restore_wall_offset(offset));
}

/// Set `CLOCK_REALTIME` to `target` nanoseconds since the epoch.
/// Start `CLOCK_REALTIME` at the time firmware's clock gave the loader, and
/// return it in whole seconds; `None`, leaving the clock at the epoch, when
/// firmware had no clock.
pub fn set_boot_time(info: &ferrix_bootinfo::BootInfo) -> Option<u64> {
    if info.firmware_flags & ferrix_bootinfo::FIRMWARE_TIME == 0 {
        return None;
    }
    let nanos = u64::try_from(info.firmware_time).ok()?;
    set_realtime(nanos);
    Some(nanos / NANOS)
}

/// Set the wall clock to `target` nanoseconds since the epoch: the boot's
/// reading of the real-time clock, and `clock_settime`'s and
/// `settimeofday`'s (`crate::setters`).
pub fn set_realtime(target: u64) {
    // With the vDSO's copy, which programs read the clock through.
    super::vdso::publish_realtime_offset(|| crate::timer::set_wall_clock(target));
}

/// Answer the sleeps and `restart_syscall`, or `None` for any other call.
///
/// Apart from [`dispatch`] because an interrupted sleep leaves its restart in
/// the calling thread, so these take the thread rather than its process; they
/// are reached through `super::signal::dispatch`.
pub(crate) fn sleep_dispatch(
    call: Syscall,
    a: &[u64; 6],
    thread: &Thread,
    abi: Abi,
) -> Option<Result<usize, Errno>> {
    let native = TimeWidth::Native.in_abi(abi);
    let wide = TimeWidth::Wide.in_abi(abi);
    let answer = match call {
        Syscall::RestartSyscall => sys_restart_syscall(thread),
        Syscall::Nanosleep => sys_nanosleep_at_width(thread, a[0], a[1], native),
        Syscall::ClockNanosleep => {
            sys_clock_nanosleep(thread, int(a[0]), a[1], [a[2], a[3]], native)
        }
        Syscall::ClockNanosleepTime64 => {
            sys_clock_nanosleep(thread, int(a[0]), a[1], [a[2], a[3]], wide)
        }
        _ => return None,
    };
    Some(answer)
}

/// Answer `call` if it is one of the calls this module added to the table in
/// `mod.rs`. (`clock_gettime`, `gettimeofday` and `getrandom` are dispatched
/// there, where they were first.)
pub(crate) fn dispatch(
    call: Syscall,
    a: &[u64; 6],
    process: &Process,
    abi: Abi,
) -> Option<Result<usize, Errno>> {
    let native = TimeWidth::Native.in_abi(abi);
    let wide = TimeWidth::Wide.in_abi(abi);
    let answer = match call {
        Syscall::ClockSettime => crate::setters::clock_settime(process, int(a[0]), a[1], native),
        Syscall::ClockSettime64 => crate::setters::clock_settime(process, int(a[0]), a[1], wide),
        Syscall::Settimeofday => crate::setters::settimeofday(process, a[0], a[1], native),
        Syscall::Adjtimex => sys_adjtimex(process, a[0], native),
        Syscall::ClockAdjtime => sys_clock_adjtime(process, int(a[0]), a[1], native),
        Syscall::ClockAdjtime64 => sys_clock_adjtime(process, int(a[0]), a[1], wide),
        _ => return None,
    };
    Some(answer)
}

/// `clock_gettime` and `clock_gettime64`.
///
/// # Every clock is the counter, for now
///
/// The monotonic clocks are honestly the counter: they start at boot and never
/// go backwards, which is all they promise. The real-time clocks are the same
/// counter plus whatever offset `clock_settime` or `settimeofday` last set,
/// and so, until something sets them, read as a few seconds past the start of
/// 1970, because nothing yet reads a real-time clock chip. That is a wrong
/// answer rather than a missing one, and it is chosen deliberately: a program
/// that gets `EINVAL` for `CLOCK_REALTIME` usually aborts, while one that gets
/// 1970 usually prints a strange date and carries on. `CLOCK_TAI` is real time
/// plus the TAI offset, which is zero until something sets it, so it reads as
/// the real-time clock does. The CPU-time clocks are refused, because there is
/// no accounting of CPU time per process to report.
///
/// So are `CLOCK_REALTIME_ALARM` and `CLOCK_BOOTTIME_ALARM`, and that is
/// Linux's answer rather than a gap: they read `EINVAL` there too on a machine
/// with no wake-capable real-time clock registered, and this kernel has none.
pub(crate) fn sys_clock_gettime(
    process: &Process,
    clock: u64,
    at: u64,
    width: TimeWidth,
) -> Result<usize, Errno> {
    let clock = u32::try_from(clock).map_err(|_| Errno::EINVAL)?;
    let nanos = match clock {
        CLOCK_REALTIME | CLOCK_REALTIME_COARSE | CLOCK_TAI => realtime_nanos(),
        CLOCK_MONOTONIC | CLOCK_MONOTONIC_RAW | CLOCK_MONOTONIC_COARSE | CLOCK_BOOTTIME => {
            shown_to(process, clock, now_nanos())
        }
        CLOCK_THREAD_CPUTIME_ID => sched::current_runtime(),
        CLOCK_PROCESS_CPUTIME_ID => process_runtime(process),
        _ => return Err(Errno::EINVAL),
    };
    write_pair(process, at, nanos / NANOS, nanos % NANOS, width)?;
    Ok(0)
}

/// `host` nanoseconds on the counter as `process` reads `clock`: shifted by
/// its time namespace's offset for the monotonic and boot-time clocks
/// (`docs/NAMESPACES.md` §12.1), as they are for every other clock.
pub(crate) fn shown_to(process: &Process, clock: u32, host: u64) -> u64 {
    match timens::shift_of(clock) {
        Some(which) => process.time_namespace().shown(which, host),
        None => host,
    }
}

/// An absolute time `process` gave on `clock`, as the counter reads it: the
/// other way from [`shown_to`].
pub(crate) fn host_from(process: &Process, clock: u32, given: u64) -> u64 {
    match timens::shift_of(clock) {
        Some(which) => process.time_namespace().host(which, given),
        None => given,
    }
}

/// `clock_getres` and `clock_getres_time64`: the resolution of a clock
/// `clock_gettime` reads, written through a non-null `at`.
///
/// A nanosecond for every one of them. Linux answers a tick for the
/// `_COARSE` clocks because it reads them from the last tick; here they read
/// the same counter as the others, so a nanosecond is what they have. The
/// clocks `clock_gettime` refuses are refused here too, with `EINVAL`, before
/// the buffer is touched. Chrome's headless shell asks before it draws.
pub(crate) fn sys_clock_getres(
    process: &Process,
    clock: u64,
    at: u64,
    width: TimeWidth,
) -> Result<usize, Errno> {
    let clock = u32::try_from(clock).map_err(|_| Errno::EINVAL)?;
    match clock {
        CLOCK_REALTIME
        | CLOCK_REALTIME_COARSE
        | CLOCK_TAI
        | CLOCK_MONOTONIC
        | CLOCK_MONOTONIC_RAW
        | CLOCK_MONOTONIC_COARSE
        | CLOCK_BOOTTIME
        | CLOCK_THREAD_CPUTIME_ID
        | CLOCK_PROCESS_CPUTIME_ID => {}
        _ => return Err(Errno::EINVAL),
    }
    if at != 0 {
        write_pair(process, at, 0, 1, width)?;
    }
    Ok(0)
}

/// `CLOCK_PROCESS_CPUTIME_ID`: what the process's threads have run for.
///
/// The calling thread is charged up to now first, and every processor's
/// running task with it (`sched::charge_running`): a thread alone on its
/// processor gets no tick, so its last charge can be any age. Not as
/// Linux: a thread that has ended takes its time with it, where Linux keeps
/// it in the process's sum, so the clock can step back when one ends.
/// Chrome's `ThreadTicks` reads the thread clock, which is exact.
pub(crate) fn process_runtime(process: &Process) -> u64 {
    let _ = sched::current_runtime();
    sched::charge_running(); // and every other processor's running task
    process
        .tasks()
        .iter()
        .map(|task| task.runtime())
        .fold(0, u64::saturating_add)
}

/// `gettimeofday`: the real-time clock, in microseconds.
///
/// A null `tv` or `tz` is legal and asks for nothing. The timezone is obsolete,
/// but not ignored: Linux copies out its `struct timezone`, two `int`s that are
/// zero until `settimeofday` sets them, and a program that passes one reads it.
pub(crate) fn sys_gettimeofday(process: &Process, tv: u64, tz: u64) -> Result<usize, Errno> {
    sys_gettimeofday_at_width(process, tv, tz, TimeWidth::Native)
}

/// [`sys_gettimeofday`] into a `timeval` of `width`.
pub(crate) fn sys_gettimeofday_at_width(
    process: &Process,
    tv: u64,
    tz: u64,
    width: TimeWidth,
) -> Result<usize, Errno> {
    if tv != 0 {
        let nanos = realtime_nanos();
        write_pair(process, tv, nanos / NANOS, (nanos % NANOS) / 1_000, width)?;
    }
    if tz != 0 {
        uaccess::copy_to_user(process.space(), tz, &[0_u8; 8]).map_err(|_| Errno::EFAULT)?;
    }
    Ok(0)
}

/// `time`: the real-time clock in whole seconds, as `gettimeofday` reads it.
///
/// The seconds are the return value and, through a non-null `tloc`, also
/// written as a native-word `time_t`; a write that faults is `EFAULT` rather
/// than the seconds, which is `kernel/time/time.c`'s order. Reachable only on
/// x86-64, the one table with a number for it.
pub(crate) fn sys_time(process: &Process, tloc: u64) -> Result<usize, Errno> {
    sys_time_at_width(process, tloc, WORD)
}

/// [`sys_time`] into a `time_t` of `word` bytes: an i386 program's is 32
/// bits, `old_time32_t`, which the answer is too.
pub(crate) fn sys_time_at_width(process: &Process, tloc: u64, word: usize) -> Result<usize, Errno> {
    let seconds = realtime_nanos() / NANOS;
    let seconds = if word == 4 {
        u64::from(u32::try_from(seconds).map_err(|_| Errno::EOVERFLOW)?)
    } else {
        seconds
    };
    let answer = usize::try_from(seconds).map_err(|_| Errno::EOVERFLOW)?;
    if tloc != 0 {
        let bytes = seconds.to_le_bytes();
        let slot = bytes.get(..word).ok_or(Errno::EINVAL)?;
        uaccess::copy_to_user(process.space(), tloc, slot).map_err(|_| Errno::EFAULT)?;
    }
    Ok(answer)
}

/// Write two fields, at the width the call's structure has.
pub(crate) fn write_pair(
    process: &Process,
    at: u64,
    first: u64,
    second: u64,
    width: TimeWidth,
) -> Result<(), Errno> {
    if width.field_bytes() == 8 {
        let mut bytes = [0_u8; 16];
        let fields = first.to_le_bytes().into_iter().chain(second.to_le_bytes());
        for (slot, byte) in bytes.iter_mut().zip(fields) {
            *slot = byte;
        }
        return uaccess::copy_to_user(process.space(), at, &bytes).map_err(|_| Errno::EFAULT);
    }
    // A 32-bit `time_t`. Seconds since boot fit for 136 years; the day they do
    // not is reported rather than wrapped.
    let first = u32::try_from(first).map_err(|_| Errno::EOVERFLOW)?;
    let second = u32::try_from(second).map_err(|_| Errno::EOVERFLOW)?;
    let mut bytes = [0_u8; 8];
    let fields = first.to_le_bytes().into_iter().chain(second.to_le_bytes());
    for (slot, byte) in bytes.iter_mut().zip(fields) {
        *slot = byte;
    }
    uaccess::copy_to_user(process.space(), at, &bytes).map_err(|_| Errno::EFAULT)
}

/// Read a `timespec` or `timeval`: two signed fields at the call's width.
///
/// The second field of a 64-bit `__kernel_timespec` read on a 32-bit build
/// keeps only its low 32 bits, because that is what `get_timespec64` does
/// there: the upper half is padding for a 32-bit program, and a libc may leave
/// anything in it.
pub fn read_pair(
    process: &crate::object::process::Process,
    at: u64,
    width: TimeWidth,
) -> Result<(i64, i64), Errno> {
    if width.field_bytes() == 8 {
        let mut bytes = [0_u8; 16];
        uaccess::copy_from_user(process.own_space(), at, &mut bytes).map_err(|_| Errno::EFAULT)?;
        let (first, second) = bytes.split_at(8);
        let first = i64::from_le_bytes(first.try_into().map_err(|_| Errno::EFAULT)?);
        let second = i64::from_le_bytes(second.try_into().map_err(|_| Errno::EFAULT)?);
        let second = if width.long_is_32() {
            i64::from(second as i32)
        } else {
            second
        };
        return Ok((first, second));
    }
    let mut bytes = [0_u8; 8];
    uaccess::copy_from_user(process.own_space(), at, &mut bytes).map_err(|_| Errno::EFAULT)?;
    let (first, second) = bytes.split_at(4);
    let first = i32::from_le_bytes(first.try_into().map_err(|_| Errno::EFAULT)?);
    let second = i32::from_le_bytes(second.try_into().map_err(|_| Errno::EFAULT)?);
    Ok((i64::from(first), i64::from(second)))
}

/// A `timespec` as nanoseconds, if it is valid: `timespec64_valid`, which
/// refuses a negative second and a nanosecond field outside 0..10^9.
pub fn nanos_of(seconds: i64, nanos: i64) -> Result<u64, Errno> {
    let seconds = u64::try_from(seconds).map_err(|_| Errno::EINVAL)?;
    let nanos = u64::try_from(nanos)
        .ok()
        .filter(|&nanos| nanos < NANOS)
        .ok_or(Errno::EINVAL)?;
    Ok(seconds.saturating_mul(NANOS).saturating_add(nanos))
}

/// Block until the counter reaches `deadline`, the process is ended, or a
/// signal is deliverable.
///
/// A kill wakes the task (see `process::kill`) and ends the sleep with `EINTR`,
/// its time left written to `rem` if the caller gave one, as `nanosleep`
/// promises. A catchable signal ends it too, but through the `restart_block`
/// codes rather than `EINTR`: `nanosleep` and `clock_nanosleep` are meant to
/// resume with the time left when no handler runs (`restart_syscall`, driven
/// from `deliver::return_to_user`), or to return `EINTR` when one does. The
/// absolute deadline is what a resume waits to, so the time left is exact
/// however many times it is interrupted.
///
/// The sleep is a wait on no queue, not `sched::sleep_until`: a wait marks
/// the task blocked before its last look at the kill and the signals, so a
/// kill or signal that lands between the look above and the block finds the
/// task blocked and wakes it. `sched::sleep_until` only blocked, and a wake
/// of a task not yet blocked does nothing, so a kill landing there was lost
/// and the sleep ran to its deadline: a `sleep 30` that `cgroup.kill` had
/// ended would keep its cgroup populated for the rest of the thirty seconds.
fn sleep_until(thread: &Thread, deadline: u64, rem: u64, width: TimeWidth) -> Result<usize, Errno> {
    let process = thread.process();
    loop {
        let now = crate::timer::now_nanos();
        if now >= deadline {
            return Ok(0);
        }
        if process.is_terminated() {
            if rem != 0 {
                let left = deadline.saturating_sub(now);
                write_pair(process, rem, left / NANOS, left % NANOS, width)?;
            }
            return Err(Errno::EINTR);
        }
        if thread.signal_pending() {
            // A catchable signal: report the time left and leave a
            // `restart_block`, so a no-handler resume waits out only that.
            if rem != 0 {
                let left = deadline.saturating_sub(now);
                write_pair(process, rem, left / NANOS, left % NANOS, width)?;
            }
            thread.with_own_signals(|signals| {
                signals.set_restart_block(RestartBlock::Sleep {
                    deadline,
                    rem,
                    width,
                });
            });
            return Err(Errno::ERESTART_RESTARTBLOCK);
        }
        let _ = WaitQueue::wait_on_any(
            &[],
            || process.is_terminated() || thread.signal_pending(),
            deadline,
            u64::MAX,
        );
    }
}

/// `restart_syscall`: resume the sleep or timed futex wait a
/// `restart_block` left behind, waiting out the time that was left rather
/// than a fresh duration. The kernel points an interrupted `nanosleep`,
/// `clock_nanosleep` or timed `FUTEX_WAIT` at this call when no handler ran;
/// no program issues it. With nothing to resume it is `EINTR`, as Linux's
/// `do_no_restart_syscall` answers.
pub(crate) fn sys_restart_syscall(thread: &Thread) -> Result<usize, Errno> {
    match thread.with_own_signals(super::signal::ThreadSignals::take_restart_block) {
        None => Err(Errno::EINTR),
        Some(RestartBlock::Sleep {
            deadline,
            rem,
            width,
        }) => sleep_until(thread, deadline, rem, width),
        Some(RestartBlock::Futex {
            address,
            shared,
            expected,
            bitset,
            deadline,
        }) => super::futex::resume_wait(thread, address, shared, expected, bitset, deadline),
    }
}

/// `nanosleep`: a relative sleep, in a native-width `timespec` (ARMv7-A has no
/// `time64` form of this call; its libc uses `clock_nanosleep_time64`).
pub(crate) fn sys_nanosleep(thread: &Thread, req: u64, rem: u64) -> Result<usize, Errno> {
    sys_nanosleep_at_width(thread, req, rem, TimeWidth::Native)
}

/// [`sys_nanosleep`] with both `timespec`s of `width`: an i386 program's
/// `nanosleep` takes two 32-bit fields, and musl calls it, not
/// `clock_nanosleep_time64`, for any request whose seconds fit.
pub(crate) fn sys_nanosleep_at_width(
    thread: &Thread,
    req: u64,
    rem: u64,
    width: TimeWidth,
) -> Result<usize, Errno> {
    let (seconds, nanos) = read_pair(thread.process(), req, width)?;
    let length = nanos_of(seconds, nanos)?;
    // Late by the thread's slack, and `rem` and a restart count from there,
    // as Linux's `hrtimer_nanosleep` counts them (`docs/TIMER-SLACK.md`).
    let deadline = slack::late(
        crate::timer::now_nanos().saturating_add(length),
        slack::Slack::of(thread).sleep(),
    );
    sleep_until(thread, deadline, rem, width)
}

/// `TIMER_ABSTIME`: the request is a time on the clock, not a duration.
const TIMER_ABSTIME: u64 = 1;

/// `clock_nanosleep` and `clock_nanosleep_time64`.
///
/// Against the three clocks there are: the monotonic ones, which are the
/// counter, and `CLOCK_REALTIME`, which is the counter plus its offset -- so
/// an absolute real-time deadline is turned into a counter deadline with the
/// offset as it is now. (A clock set during the sleep does not move the
/// wake-up, which on Linux it would; nothing sets the clock often enough for
/// that to matter yet.)
///
/// Linux's refusals, in its order: an unknown clock is `EINVAL`, a known one
/// that cannot be slept on is `EOPNOTSUPP` (`kernel/time/posix-timers.c` has
/// no `nsleep` for the raw and coarse clocks), and the request is read and
/// validated after that. The CPU-time clocks are `EINVAL`, as
/// `clock_gettime` answers them. An absolute sleep never writes `rem`.
pub(crate) fn sys_clock_nanosleep(
    thread: &Thread,
    clock: i32,
    flags: u64,
    [req, rem]: [u64; 2],
    width: TimeWidth,
) -> Result<usize, Errno> {
    let clock = u32::try_from(clock).map_err(|_| Errno::EINVAL)?;
    match clock {
        CLOCK_REALTIME | CLOCK_MONOTONIC | CLOCK_BOOTTIME => {}
        CLOCK_MONOTONIC_RAW
        | CLOCK_REALTIME_COARSE
        | CLOCK_MONOTONIC_COARSE
        | CLOCK_REALTIME_ALARM
        | CLOCK_BOOTTIME_ALARM
        | CLOCK_TAI => {
            return Err(Errno::EOPNOTSUPP);
        }
        _ => return Err(Errno::EINVAL),
    }
    let (seconds, nanos) = read_pair(thread.process(), req, width)?;
    let requested = nanos_of(seconds, nanos)?;
    // Relative or absolute, late by the thread's slack, as `nanosleep`.
    let late = slack::Slack::of(thread).sleep();
    if flags & TIMER_ABSTIME == 0 {
        let deadline = crate::timer::now_nanos().saturating_add(requested);
        return sleep_until(thread, slack::late(deadline, late), rem, width);
    }
    let deadline = if clock == CLOCK_REALTIME {
        let counter = i128::from(requested) - i128::from(realtime_offset());
        u64::try_from(counter.max(0)).unwrap_or(u64::MAX)
    } else {
        host_from(thread.process(), clock, requested)
    };
    sleep_until(thread, slack::late(deadline, late), 0, width)
}

/// `USER_HZ`: the clock ticks per second `times` counts in, 100 on all three.
const USER_HZ: u64 = 100;

/// `times`: the process's processor time, user and kernel, in clock ticks,
/// and the clock ticks since boot as the return value.
///
/// `struct tms` is four `clock_t`s, which are `long`s: 32 bytes on the 64-bit
/// pair and 16 on ARMv7-A, by `sizeof` against `linux/times.h` compiled for
/// x86-64 and `arm-linux-gnueabihf`. A null buffer is legal and asks only for
/// the ticks. The ticks are what a shell's `time` subtracts, so they are real.
/// The children's two are zero: nothing keeps the time of a child once it has
/// been waited for.
pub(crate) fn sys_times(process: &Process, at: u64, word: usize) -> Result<usize, Errno> {
    if at != 0 {
        let usage = Usage::of_process(process);
        let tick = NANOS / USER_HZ;
        let mut tms = [0_u8; 32];
        put_words(
            &mut tms,
            word,
            &[usage.user() / tick, usage.kernel / tick, 0, 0],
        );
        let tms = tms.get(..word * 4).ok_or(Errno::EFAULT)?;
        uaccess::copy_to_user(process.space(), at, tms).map_err(|_| Errno::EFAULT)?;
    }
    let boot = process.time_namespace().shown(Shift::Boottime, now_nanos());
    Ok((boot / (NANOS / USER_HZ)) as usize)
}

/// Processor time and switches of one thread or of a process's threads
/// together, as `getrusage` and `times` report them.
#[derive(Clone, Copy, Default)]
struct Usage {
    /// Nanoseconds run.
    runtime: u64,
    /// Nanoseconds of `runtime` spent in the kernel (`sched::vtime`).
    kernel: u64,
    /// Switches away while blocked, asleep or dead.
    voluntary: u64,
    /// Switches away while still runnable.
    involuntary: u64,
}

impl Usage {
    /// The calling thread's, charged up to now.
    fn of_caller() -> Usage {
        let _ = sched::current_runtime();
        sched::current().map_or_else(Usage::default, |task| Usage::of_task(&task))
    }

    /// `process`'s threads', the caller's charged up to now: as
    /// [`process_runtime`] counts, so a thread that has ended takes its time
    /// with it.
    fn of_process(process: &Process) -> Usage {
        let _ = sched::current_runtime();
        sched::charge_running();
        process
            .tasks()
            .iter()
            .map(|task| Usage::of_task(task))
            .fold(Usage::default(), |sum, one| Usage {
                runtime: sum.runtime.saturating_add(one.runtime),
                kernel: sum.kernel.saturating_add(one.kernel),
                voluntary: sum.voluntary.saturating_add(one.voluntary),
                involuntary: sum.involuntary.saturating_add(one.involuntary),
            })
    }

    /// One task's.
    fn of_task(task: &sched::Task) -> Usage {
        Usage {
            runtime: task.runtime(),
            kernel: task.kernel_time(),
            voluntary: task.voluntary_switches(),
            involuntary: task.involuntary_switches(),
        }
    }

    /// The user part: the runtime less its kernel time.
    fn user(&self) -> u64 {
        self.runtime.saturating_sub(self.kernel)
    }
}

/// Write `values` into `out` as consecutive `word`-byte little-endian
/// `long`s, each cut to the word as a 32-bit program's `long` is.
fn put_words(out: &mut [u8], word: usize, values: &[u64]) {
    for (slot, value) in out.chunks_exact_mut(word).zip(values) {
        let bytes = value.to_le_bytes();
        if let Some(low) = bytes.get(..word) {
            slot.copy_from_slice(low);
        }
    }
}

/// `getrusage`: the processor time and the switches of the calling thread
/// (`RUSAGE_THREAD`, 1) or of its process's threads (`RUSAGE_SELF`, 0).
///
/// `struct rusage` is two `timeval`s and fourteen `long`s, eighteen native
/// words: 144 bytes on the 64-bit pair and 72 on ARMv7-A, by `sizeof` against
/// `linux/resource.h` for x86-64 and `arm-linux-gnueabihf`, and 72 for an
/// i386 program, whose words are `word` bytes. `ru_utime` and `ru_stime` are
/// the user and kernel time, `ru_nvcsw` and `ru_nivcsw` (words 16 and 17) the
/// voluntary and involuntary switches; every other field is zero, as nothing
/// counts it. `RUSAGE_CHILDREN` (-1) is zero throughout: nothing keeps the
/// usage of a child once it has been waited for. Anything else is `EINVAL`
/// before the buffer is touched.
///
/// Wine reads a thread's times through it (`GetThreadTimes`), and a program
/// that waits for its own processor time to move saw it stand still for ever
/// while it was all zeros: GRYPHLINK's launcher spun in `sched_yield` and
/// `getrusage`, two and a half million calls a second, on an idle page.
pub(crate) fn sys_getrusage(
    process: &Process,
    who: i32,
    at: u64,
    word: usize,
) -> Result<usize, Errno> {
    let usage = match who {
        1 => Usage::of_caller(),
        0 => Usage::of_process(process),
        -1 => Usage::default(),
        _ => return Err(Errno::EINVAL),
    };
    let (user, kernel) = (usage.user(), usage.kernel);
    let micros = 1_000;
    let mut fields = [0_u64; 18];
    fields[0] = user / NANOS;
    fields[1] = (user % NANOS) / micros;
    fields[2] = kernel / NANOS;
    fields[3] = (kernel % NANOS) / micros;
    fields[16] = usage.voluntary;
    fields[17] = usage.involuntary;
    let mut bytes = [0_u8; 144];
    put_words(&mut bytes, word, &fields);
    let usage = bytes.get(..word * 18).ok_or(Errno::EFAULT)?;
    uaccess::copy_to_user(process.space(), at, usage).map_err(|_| Errno::EFAULT)?;
    Ok(0)
}

/// Bytes in the `struct timex` a call reads and writes.
///
/// 208 for the 64-bit `struct __kernel_timex`, which is what every call uses
/// on the 64-bit pair and what `clock_adjtime64` uses on ARMv7-A; 128 for the
/// 32-bit `struct old_timex32` that ARMv7-A's `adjtimex` and `clock_adjtime`
/// use. By `sizeof` against `linux/timex.h` compiled for x86-64 and
/// `arm-linux-gnueabihf`, where `struct timex` is 208 and 128 and
/// `struct __kernel_timex` 208 on both.
fn timex_size(width: TimeWidth) -> usize {
    if width.field_bytes() == 8 { 208 } else { 128 }
}

/// `ADJ_ADJTIME`: the old `adjtime` interface, riding on `adjtimex`.
const ADJ_ADJTIME: u32 = 0x8000;
/// `ADJ_OFFSET_SINGLESHOT`'s low bit, which `ADJ_ADJTIME` requires.
const ADJ_OFFSET_SINGLESHOT: u32 = 0x0001;
/// `ADJ_OFFSET_READONLY`: `adjtime` asking for the offset without setting it.
const ADJ_OFFSET_READONLY: u32 = 0x2000;
/// `TIME_OK`: the clock is synchronised, with no leap second pending.
const TIME_OK: usize = 0;

/// What a `timex` whose first field is `modes` asks for: a query, which is
/// answered, or an adjustment, which is `EPERM`.
///
/// `timekeeping_validate_timex`'s rules: `ADJ_ADJTIME` needs the single-shot
/// bit or is `EINVAL`, and is a query only with the read-only bit (that is,
/// `ADJ_OFFSET_SS_READ`); otherwise any mode at all is an adjustment. Linux
/// lets root adjust. Here there is no clock discipline to adjust, so an
/// adjustment is refused as it would be for a process without
/// `CAP_SYS_TIME`, rather than accepted and ignored.
fn adjustment(modes: u32) -> Result<usize, Errno> {
    if modes & ADJ_ADJTIME != 0 {
        if modes & ADJ_OFFSET_SINGLESHOT == 0 {
            return Err(Errno::EINVAL);
        }
        if modes & ADJ_OFFSET_READONLY == 0 {
            return Err(Errno::EPERM);
        }
        return Ok(TIME_OK);
    }
    if modes != 0 {
        return Err(Errno::EPERM);
    }
    Ok(TIME_OK)
}

/// Read a `timex`, decide, and write the answer back: `modes` as given and
/// every other field zero for a query.
///
/// `copy_back_on_error` is `adjtimex`'s habit of writing the structure back
/// even when refusing; `clock_adjtime` writes only on success.
fn adjust(
    process: &Process,
    at: u64,
    width: TimeWidth,
    clock: Result<(), Errno>,
    copy_back_on_error: bool,
) -> Result<usize, Errno> {
    let mut bytes = [0_u8; 208];
    let timex = bytes.get_mut(..timex_size(width)).ok_or(Errno::EFAULT)?;
    uaccess::copy_from_user(process.space(), at, timex).map_err(|_| Errno::EFAULT)?;
    clock?;
    let (modes, rest) = timex.split_at_mut(4);
    let modes = u32::from_le_bytes((&*modes).try_into().map_err(|_| Errno::EFAULT)?);
    let answer = adjustment(modes);
    if answer.is_ok() {
        rest.fill(0);
    }
    if answer.is_ok() || copy_back_on_error {
        uaccess::copy_to_user(process.space(), at, timex).map_err(|_| Errno::EFAULT)?;
    }
    answer
}

/// `adjtimex`: the clock discipline's state, which is none.
///
/// A query returns `TIME_OK` with every field but `modes` zeroed: no offset,
/// no frequency correction, no error estimate. That is a description of a
/// clock nobody is disciplining, and it is what `adjtimex -p` has to print.
/// `width` picks the structure: an i386 program's is the 128-byte
/// `old_timex32`.
pub(crate) fn sys_adjtimex(process: &Process, at: u64, width: TimeWidth) -> Result<usize, Errno> {
    adjust(process, at, width, Ok(()), true)
}

/// `clock_adjtime` and `clock_adjtime64`: `adjtimex` for a named clock.
///
/// Only `CLOCK_REALTIME` has a discipline to ask about; the other clocks
/// Linux has are `EOPNOTSUPP` and an unknown clock is `EINVAL`. The structure
/// is read first, which is Linux's order.
pub(crate) fn sys_clock_adjtime(
    process: &Process,
    clock: i32,
    at: u64,
    width: TimeWidth,
) -> Result<usize, Errno> {
    let clock = match u32::try_from(clock) {
        Ok(CLOCK_REALTIME) => Ok(()),
        Ok(
            CLOCK_MONOTONIC
            | CLOCK_PROCESS_CPUTIME_ID
            | CLOCK_THREAD_CPUTIME_ID
            | CLOCK_MONOTONIC_RAW
            | CLOCK_REALTIME_COARSE
            | CLOCK_MONOTONIC_COARSE
            | CLOCK_BOOTTIME
            | CLOCK_REALTIME_ALARM
            | CLOCK_BOOTTIME_ALARM
            | CLOCK_TAI,
        ) => Err(Errno::EOPNOTSUPP),
        _ => Err(Errno::EINVAL),
    };
    adjust(process, at, width, clock, false)
}

/// The most `getrandom` hands out in one call.
///
/// A short count is legal and every caller loops on it, so this bounds a
/// kernel stack buffer rather than the program's request.
const CHUNK: usize = 256;

/// `getrandom`.
///
/// The bytes are [`fill_random`]'s. No flag changes that: `GRND_RANDOM` is
/// accepted and means nothing different, and nothing blocks, even on a
/// machine whose generator `crate::random` reports as not seeded.
pub(crate) fn sys_getrandom(
    process: &Process,
    buf: u64,
    len: u64,
    flags: u64,
) -> Result<usize, Errno> {
    const GRND_NONBLOCK: u64 = 1;
    const GRND_RANDOM: u64 = 2;
    const GRND_INSECURE: u64 = 4;
    if flags & !(GRND_NONBLOCK | GRND_RANDOM | GRND_INSECURE) != 0 {
        return Err(Errno::EINVAL);
    }
    let count = usize::try_from(len).unwrap_or(usize::MAX).min(CHUNK);
    if count == 0 {
        return Ok(0);
    }

    let mut bytes = [0_u8; CHUNK];
    let chunk = bytes.get_mut(..count).ok_or(Errno::EINVAL)?;
    fill_random(chunk);
    uaccess::copy_to_user(process.space(), buf, chunk).map_err(|_| Errno::EFAULT)?;
    Ok(count)
}

/// Fill `bytes` from the kernel's one generator, `crate::random`, which
/// `getrandom`, `/dev/random` and `/dev/urandom` all read. `/dev/random` is the
/// same stream as `/dev/urandom`, as it has been on Linux since 5.6.
pub(crate) fn fill_random(bytes: &mut [u8]) {
    crate::random::fill(bytes);
}
