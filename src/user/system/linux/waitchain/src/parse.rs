//! `/proc`'s text, read: `syscall`, `wchan`, `stat`, `status`, `maps` and
//! `fdinfo`, each as much as a look needs. Pure, so that the tests give it
//! the text.

use crate::look::{Doing, End, Outside};

/// `/proc/<pid>/task/<tid>/syscall`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Syscall {
    /// The thread runs, or is ready to.
    Running,
    /// It is blocked outside any call: a page fault.
    Fault,
    /// It is blocked in a call.
    Blocked {
        /// The call's number.
        number: u64,
        /// Its arguments.
        args: [u64; 6],
    },
}

/// Read `syscall`'s one line; `None` for text that is none of its forms.
#[must_use]
pub fn syscall(text: &str) -> Option<Syscall> {
    let mut words = text.split_whitespace();
    let first = words.next()?;
    if first == "running" {
        return Some(Syscall::Running);
    }
    if first == "-1" {
        return Some(Syscall::Fault);
    }
    let number = first.parse().ok()?;
    let mut args = [0_u64; 6];
    for arg in &mut args {
        *arg = u64::from_str_radix(words.next()?.strip_prefix("0x")?, 16).ok()?;
    }
    Some(Syscall::Blocked { number, args })
}

/// The call's name in Ferrix's `wchan`, which names it in the table of the
/// program's own ABI; `None` while it names no call.
#[must_use]
pub fn wchan_call(text: &str) -> Option<&str> {
    let name = text.trim().split(':').next()?;
    (!matches!(name, "" | "0" | "fault")).then_some(name)
}

/// What a look takes from a `stat` line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stat {
    /// The command name.
    pub name: String,
    /// The state's letter.
    pub state: char,
    /// The parent.
    pub parent: u32,
    /// `utime` and `stime` together, in clock ticks.
    pub ticks: u64,
}

/// Read a `stat` line. The name may hold spaces and parentheses, so it ends
/// at the last `)`.
#[must_use]
pub fn stat(text: &str) -> Option<Stat> {
    let (before, after) = text.rsplit_once(')')?;
    let (_, name) = before.split_once('(')?;
    let mut fields = after.split_whitespace();
    let state = fields.next()?.chars().next()?;
    let parent = fields.next()?.parse().ok()?;
    // Fields 5 to 13 lie between `ppid` (4) and `utime` (14).
    let user: u64 = fields.nth(9)?.parse().ok()?;
    let system: u64 = fields.next()?.parse().ok()?;
    Some(Stat {
        name: name.to_owned(),
        state,
        parent,
        ticks: user.saturating_add(system),
    })
}

/// What a look takes from a `status` file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Status {
    /// Both switch counts together.
    pub switches: u64,
    /// Whether the thread has an id of its own in a pid namespace below the
    /// reader's: then a pid it passes to a call is not one of `/proc`'s.
    pub nested: bool,
}

/// Read a `status` file; `None` without both switch counts.
#[must_use]
pub fn status(text: &str) -> Option<Status> {
    let field = |name: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))
    };
    let count = |name: &str| field(name)?.trim().parse::<u64>().ok();
    Some(Status {
        switches: count("voluntary_ctxt_switches")?
            .saturating_add(count("nonvoluntary_ctxt_switches")?),
        nested: field("NSpid").is_some_and(|ids| ids.split_whitespace().count() > 1),
    })
}

/// Whether `address` is in a private mapping of a `maps` file; `None` if it
/// is in none.
#[must_use]
pub fn is_private(maps: &str, address: u64) -> Option<bool> {
    maps.lines().find_map(|line| {
        let mut words = line.split_whitespace();
        let (start, end) = words.next()?.split_once('-')?;
        let start = u64::from_str_radix(start, 16).ok()?;
        let end = u64::from_str_radix(end, 16).ok()?;
        (start..end)
            .contains(&address)
            .then(|| words.next().is_some_and(|flags| flags.ends_with('p')))
    })
}

/// The inode number in a descriptor's `pipe:[42]`.
#[must_use]
pub fn pipe(target: &str) -> Option<u64> {
    target
        .strip_prefix("pipe:[")?
        .strip_suffix(']')?
        .parse()
        .ok()
}

/// The ends a descriptor open as its `fdinfo` says holds: both for one open
/// to read and write; none for text with no `flags` line.
#[must_use]
pub fn ends(fdinfo: &str) -> &'static [End] {
    let access = fdinfo
        .lines()
        .find_map(|line| line.strip_prefix("flags:"))
        .and_then(|flags| u64::from_str_radix(flags.trim(), 8).ok())
        .map(|flags| flags & 3);
    match access {
        Some(0) => &[End::Read],
        Some(1) => &[End::Write],
        Some(_) => &[End::Read, End::Write],
        None => &[],
    }
}

/// `futex`'s operations that wait, without their flags: `WAIT`, `LOCK_PI`,
/// `WAIT_BITSET`, `WAIT_REQUEUE_PI` and `LOCK_PI2`. All take the timeout as
/// the fourth argument.
const FUTEX_WAITS: [u64; 5] = [0, 6, 9, 11, 13];

/// `FUTEX_PRIVATE_FLAG`.
const FUTEX_PRIVATE: u64 = 128;

/// `FUTEX_CLOCK_REALTIME`.
const FUTEX_CLOCK_REALTIME: u64 = 256;

/// `CLONE_VFORK`.
const CLONE_VFORK: u64 = 0x4000;

/// What can be asked about the process whose thread makes a call.
pub trait Surroundings {
    /// What its descriptor `fd` is, by its `/proc` name.
    fn target(&self, fd: i32) -> Option<String>;
    /// Whether the memory at `address` is its own alone.
    fn is_private(&self, address: u64) -> Option<bool>;
    /// Whether it has pids of its own, which are not `/proc`'s.
    fn is_nested(&self) -> bool;
}

/// What a thread blocked in the call `name` waits for.
#[must_use]
pub fn waits_for(name: &str, args: &[u64; 6], around: &impl Surroundings) -> Doing {
    let &[first, second, _, fourth, ..] = args;
    let outside = match name {
        "read" | "readv" => return descriptor(first, End::Read, around),
        "write" | "writev" => return descriptor(first, End::Write, around),
        "futex" | "futex_time64" => {
            let untimed = fourth == 0;
            let waits = FUTEX_WAITS.contains(&(second & !(FUTEX_PRIVATE | FUTEX_CLOCK_REALTIME)));
            let own = || second & FUTEX_PRIVATE != 0 || around.is_private(first) == Some(true);
            if untimed && waits && own() {
                return Doing::Lock { address: first };
            }
            Outside::Lock
        }
        "wait4" => return child(first as i32, around),
        "waitid" => {
            // `P_PID` names one child; `P_ALL`, a group and a pidfd are
            // answered for every child, which leaves more ways on, not fewer.
            return match first {
                1 => child(second as i32, around),
                _ => Doing::Child { which: None },
            };
        }
        "vfork" => return Doing::Child { which: None },
        "clone" if first & CLONE_VFORK != 0 => return Doing::Child { which: None },
        "nanosleep" | "clock_nanosleep" | "clock_nanosleep_time64" => Outside::Timer,
        "poll" | "ppoll" | "ppoll_time64" | "select" | "_newselect" | "pselect6"
        | "pselect6_time64" | "epoll_wait" | "epoll_pwait" | "epoll_pwait2" => Outside::Events,
        "pause" | "rt_sigsuspend" | "rt_sigtimedwait" | "rt_sigtimedwait_time64" => Outside::Signal,
        other => Outside::Call(other.to_owned()),
    };
    Doing::Outside(outside)
}

/// A wait on descriptor `fd`'s `end`.
fn descriptor(fd: u64, end: End, around: &impl Surroundings) -> Doing {
    let Some(target) = around.target(fd as i32) else {
        return Doing::Outside(Outside::Unseen);
    };
    if let Some(ino) = pipe(&target) {
        return Doing::Pipe { ino, end };
    }
    Doing::Outside(if target.starts_with("socket:") {
        Outside::Socket
    } else {
        Outside::File(target)
    })
}

/// A wait for the child `pid` names as `wait4` reads it: a positive number
/// is that child, and every other a set of them.
fn child(pid: i32, around: &impl Surroundings) -> Doing {
    match u32::try_from(pid) {
        Ok(pid) if pid > 0 && around.is_nested() => {
            // A number of the thread's own namespace: any child, then.
            Doing::Child { which: None }
        }
        Ok(pid) if pid > 0 => Doing::Child { which: Some(pid) },
        _ => Doing::Child { which: None },
    }
}

/// The name of call `number` in this program's own table, for a kernel whose
/// `wchan` does not name calls (Linux's names a kernel function). Only those
/// [`waits_for`] tells apart; any other is `None`.
#[must_use]
pub fn native_name(number: u64) -> Option<&'static str> {
    let number = libc::c_long::try_from(number).ok()?;
    CALLS
        .iter()
        .find_map(|&(call, name)| (call == number).then_some(name))
}

/// [`native_name`]'s table.
const CALLS: &[(libc::c_long, &str)] = &[
    (libc::SYS_read, "read"),
    (libc::SYS_readv, "readv"),
    (libc::SYS_write, "write"),
    (libc::SYS_writev, "writev"),
    (libc::SYS_futex, "futex"),
    (libc::SYS_wait4, "wait4"),
    (libc::SYS_waitid, "waitid"),
    (libc::SYS_clone, "clone"),
    (libc::SYS_nanosleep, "nanosleep"),
    (libc::SYS_clock_nanosleep, "clock_nanosleep"),
    (libc::SYS_ppoll, "ppoll"),
    (libc::SYS_pselect6, "pselect6"),
    (libc::SYS_epoll_pwait, "epoll_pwait"),
    (libc::SYS_rt_sigsuspend, "rt_sigsuspend"),
    (libc::SYS_rt_sigtimedwait, "rt_sigtimedwait"),
    #[cfg(any(target_arch = "x86_64", target_arch = "x86", target_arch = "arm"))]
    (libc::SYS_vfork, "vfork"),
    #[cfg(any(target_arch = "x86_64", target_arch = "x86", target_arch = "arm"))]
    (libc::SYS_poll, "poll"),
    #[cfg(any(target_arch = "x86_64", target_arch = "x86", target_arch = "arm"))]
    (libc::SYS_epoll_wait, "epoll_wait"),
    #[cfg(any(target_arch = "x86_64", target_arch = "x86", target_arch = "arm"))]
    (libc::SYS_pause, "pause"),
    #[cfg(target_arch = "x86_64")]
    (libc::SYS_select, "select"),
];
