//! What one look at the machine found: its threads, what each is doing, and
//! who holds the pipes they wait on.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

/// A process's id, as the reader's `/proc` numbers it.
pub type Pid = u32;

/// A thread's id, likewise; the first thread's is its process's.
pub type Tid = u32;

/// Which end of a pipe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum End {
    /// The end that is read.
    Read,
    /// The end that is written.
    Write,
}

impl End {
    /// The end whose holder can wake a thread blocked on this one.
    #[must_use]
    pub fn other(self) -> Self {
        match self {
            Self::Read => Self::Write,
            Self::Write => Self::Read,
        }
    }
}

/// A wait for something no thread seen here is known to give: it may always
/// still come.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outside {
    /// A time.
    Timer,
    /// Any of several descriptors (`poll`, `epoll_wait`, `select`).
    Events,
    /// A signal, on purpose (`pause`, `sigwait`).
    Signal,
    /// A page fault: memory, or the disk behind a mapping.
    Fault,
    /// A socket, whose other end `/proc` does not name.
    Socket,
    /// A lock in memory another process may share, or one with a timeout.
    Lock,
    /// A descriptor: a terminal, a device, a file, by its `/proc` name.
    File(String),
    /// Any other call, by its name.
    Call(String),
    /// Stopped or frozen, until it is continued.
    Stopped,
    /// The kernel or the thread's owner does not let the reader see.
    Unseen,
}

/// What a thread is doing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Doing {
    /// It runs, or is ready to.
    Running,
    /// It waits, with no timeout, on a word of memory only its own process
    /// can reach: a lock, a condition, or the end of a thread.
    Lock {
        /// The word's address.
        address: u64,
    },
    /// It waits on a pipe.
    Pipe {
        /// The pipe's inode number.
        ino: u64,
        /// The end it is blocked on.
        end: End,
    },
    /// It waits for a child.
    Child {
        /// The one child, or `None` for any of them.
        which: Option<Pid>,
    },
    /// It waits for something else.
    Outside(Outside),
}

/// One thread, as one look found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thread {
    /// Its process.
    pub pid: Pid,
    /// Its name.
    pub name: String,
    /// What it is doing.
    pub doing: Doing,
    /// Processor time it has used, in clock ticks.
    pub ticks: u64,
    /// How often it was switched away from.
    pub switches: u64,
}

/// One process, as one look found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Process {
    /// Its parent.
    pub parent: Pid,
    /// Its first thread's name.
    pub name: String,
}

/// One look at everything.
#[derive(Debug, Clone, Default)]
pub struct Look {
    /// When, on the monotonic clock.
    pub at: Duration,
    /// The processes, those with no thread left (zombies) included.
    pub processes: BTreeMap<Pid, Process>,
    /// The threads that have not ended.
    pub threads: BTreeMap<Tid, Thread>,
    /// Who holds which end of each pipe somebody waits on.
    pub holders: BTreeMap<(u64, End), BTreeSet<Pid>>,
    /// Whether some process's descriptors could not be read: then a pipe may
    /// have a holder that is not listed.
    pub hidden: bool,
}
