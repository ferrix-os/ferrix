//! The verdict: who can still go on, and who waits for whom.
//!
//! # How a deadlock is told from a wait
//!
//! Start with every thread that can go on by itself: one that runs, that
//! moved between two looks, or that waits for something outside
//! ([`crate::look::Outside`]). Then a
//! thread blocked on a pipe, a child or a lock can go on if **any** thread
//! that could wake it can; add those until nothing changes. What is left
//! over waits only for threads that wait only for each other: nothing but a
//! signal wakes them.
//!
//! # Why several looks
//!
//! A look is not taken in one instant. Two programs passing a turn to and
//! fro can each be read while it is the other's, and seem to wait for one
//! another. So a thread counts as still only if every look found it in the
//! same wait, and the count of times it slept did not move:
//!
//! * on a pipe, not at all;
//! * on a lock, by no more than the once a second Ferrix looks again by
//!   itself (`user/address_wait.rs`, `TRUSTED_RECHECK_NANOS`);
//! * for a child, by any number, since that wait looks again every 5 ms
//!   (`sched/wait.rs`, `RECHECK_NANOS`). It needs no count: it ends only when
//!   a child changes, and the children are themselves among the still.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::Duration;

use crate::look::{Doing, Look, Pid, Thread, Tid};

/// `USER_HZ`: what a clock tick is to every program, whatever the kernel's.
const TICKS_A_SECOND: u128 = 100;

/// From how many per cent of one processor a process counts as working,
/// rather than waking now and then.
const WORKING: u32 = 5;

/// What is the matter with a process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// It uses the processor.
    Working {
        /// Per cent of one processor.
        percent: u32,
    },
    /// It waits, and what it waits for can still come.
    Waiting {
        /// From its own thread to the one everything hangs on, each waiting
        /// for the next.
        chain: Vec<Tid>,
    },
    /// Some or all of its threads can be woken by nothing but a signal.
    Stuck {
        /// Those threads.
        threads: Vec<Tid>,
        /// Whether that is all of them.
        entirely: bool,
        /// The processes that wait for each other at the bottom of it. Ending
        /// one that is not among them frees nobody.
        knot: Vec<Pid>,
    },
}

/// Who could end a thread's wait.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Wakers {
    /// Any thread of these processes, other than itself.
    pids: Vec<Pid>,
    /// Those of them it waits for, to tell a person: a wait for a child can
    /// end through a grandchild, but is not for one.
    meant: Vec<Pid>,
    /// Or something that is not seen.
    or_unseen: bool,
}

/// Every process judged, from several looks.
#[derive(Debug)]
pub struct Judgement<'a> {
    /// The last look, which everything is told of.
    last: &'a Look,
    /// Who could wake each thread whose wait is for another.
    wakers: BTreeMap<Tid, Wakers>,
    /// The threads that can still go on.
    able: BTreeSet<Tid>,
    /// Each process's threads.
    threads: BTreeMap<Pid, Vec<Tid>>,
    /// Each thread's use of a processor, in per cent of one.
    percent: BTreeMap<Tid, u32>,
}

impl<'a> Judgement<'a> {
    /// Judge what `looks` found, oldest first; `None` of fewer than three,
    /// which cannot show that a thread is still.
    #[must_use]
    pub fn new(looks: &'a [Look]) -> Option<Self> {
        let [first, _, .., last] = looks else {
            return None;
        };
        let mut threads: BTreeMap<Pid, Vec<Tid>> = BTreeMap::new();
        for (&tid, thread) in &last.threads {
            threads.entry(thread.pid).or_default().push(tid);
        }
        let wakers: BTreeMap<Tid, Wakers> = last
            .threads
            .iter()
            .filter_map(|(&tid, thread)| Some((tid, wakers_of(thread, looks, last)?)))
            .collect();
        let span = last.at.saturating_sub(first.at);
        let percent = last
            .threads
            .iter()
            .map(|(&tid, thread)| {
                // A thread made since the first look has no time to compare.
                let before = first.threads.get(&tid).map_or(thread.ticks, |t| t.ticks);
                (tid, percent(thread.ticks.saturating_sub(before), span))
            })
            .collect();
        let mut judgement = Self {
            last,
            wakers,
            able: BTreeSet::new(),
            threads,
            percent,
        };
        judgement.able = judgement.find_able(looks);
        Some(judgement)
    }

    /// The threads that can still go on, as the module says.
    fn find_able(&self, looks: &[Look]) -> BTreeSet<Tid> {
        // Whom each process's going on lets go on.
        let mut waiting_on: BTreeMap<Pid, Vec<Tid>> = BTreeMap::new();
        let mut able = BTreeSet::new();
        let mut fresh = VecDeque::new();
        for &tid in self.last.threads.keys() {
            let held = self.wakers.get(&tid).filter(|_| is_still(tid, looks));
            match held {
                Some(wakers) if !wakers.or_unseen => {
                    for &pid in &wakers.pids {
                        waiting_on.entry(pid).or_default().push(tid);
                    }
                }
                _ => fresh.push_back(tid),
            }
        }
        // A process with no thread left has ended, and its parent's wait
        // with it.
        let ended = self
            .last
            .processes
            .keys()
            .filter(|pid| !self.threads.contains_key(pid));
        let mut going: VecDeque<Pid> = ended.copied().collect();
        let mut gone: BTreeSet<Pid> = BTreeSet::new();
        loop {
            while let Some(tid) = fresh.pop_front() {
                if able.insert(tid)
                    && let Some(thread) = self.last.threads.get(&tid)
                {
                    going.push_back(thread.pid);
                }
            }
            let Some(pid) = going.pop_front() else {
                break;
            };
            if gone.insert(pid) {
                fresh.extend(waiting_on.get(&pid).into_iter().flatten());
            }
        }
        able
    }

    /// The last look.
    #[must_use]
    pub fn look(&self) -> &'a Look {
        self.last
    }

    /// Each process that has a thread, in order.
    pub fn pids(&self) -> impl Iterator<Item = Pid> + '_ {
        self.threads.keys().copied()
    }

    /// The threads of process `pid`, in order.
    #[must_use]
    pub fn threads_of(&self, pid: Pid) -> &[Tid] {
        self.threads.get(&pid).map_or(&[], Vec::as_slice)
    }

    /// How much of one processor thread `tid` used, in per cent.
    #[must_use]
    pub fn percent(&self, tid: Tid) -> u32 {
        self.percent.get(&tid).copied().unwrap_or(0)
    }

    /// The processes thread `tid` waits for, where it waits for any.
    #[must_use]
    pub fn waits_for(&self, tid: Tid) -> &[Pid] {
        self.wakers
            .get(&tid)
            .map_or(&[], |wakers| wakers.meant.as_slice())
    }

    /// The processes one of whose threads could wake thread `tid`.
    fn could_wake(&self, tid: Tid) -> &[Pid] {
        self.wakers
            .get(&tid)
            .map_or(&[], |wakers| wakers.pids.as_slice())
    }

    /// What is the matter with process `pid`; `None` for one with no thread.
    #[must_use]
    pub fn verdict(&self, pid: Pid) -> Option<Verdict> {
        let threads = self.threads.get(&pid)?;
        let stuck: Vec<Tid> = threads
            .iter()
            .copied()
            .filter(|tid| !self.able.contains(tid))
            .collect();
        if let Some(&first) = stuck.first() {
            return Some(Verdict::Stuck {
                entirely: stuck.len() == threads.len(),
                threads: stuck,
                knot: self.knot(first),
            });
        }
        let percent = threads.iter().map(|&tid| self.percent(tid)).sum();
        if percent >= WORKING {
            return Some(Verdict::Working { percent });
        }
        // The first thread is the one a program is known by, and in most the
        // one a person waits for.
        let first = threads
            .iter()
            .copied()
            .find(|&tid| tid == pid)
            .or_else(|| threads.first().copied())?;
        Some(Verdict::Waiting {
            chain: self.chain(first),
        })
    }

    /// From thread `tid`, who waits for whom, to the one that waits for no
    /// other: the shortest way to a thread that works, or if none does, to
    /// one that waits for something outside.
    fn chain(&self, tid: Tid) -> Vec<Tid> {
        let mut from: BTreeMap<Tid, Option<Tid>> = BTreeMap::from([(tid, None)]);
        let mut queue = VecDeque::from([tid]);
        let mut works = None;
        let mut leaf = None;
        while let Some(at) = queue.pop_front() {
            if self.percent(at) >= WORKING {
                works = Some(at);
                break;
            }
            if !self.wakers.contains_key(&at) {
                leaf = leaf.or(Some(at));
            }
            let next = self
                .waits_for(at)
                .iter()
                .flat_map(|&pid| self.threads_of(pid));
            for &other in next {
                if self.able.contains(&other) && !from.contains_key(&other) {
                    let _ = from.insert(other, Some(at));
                    queue.push_back(other);
                }
            }
        }
        let mut chain = Vec::new();
        let mut at = works.or(leaf).or(Some(tid));
        while let Some(tid) = at {
            chain.push(tid);
            at = from.get(&tid).copied().flatten();
        }
        chain.reverse();
        chain
    }

    /// The processes reached from stuck thread `tid` by asking who could wake
    /// whom, without itself unless it is reached again.
    fn beneath(&self, tid: Tid) -> BTreeSet<Pid> {
        let mut found = BTreeSet::new();
        let mut queue = VecDeque::from([tid]);
        let mut asked = BTreeSet::from([tid]);
        while let Some(at) = queue.pop_front() {
            for &pid in self.could_wake(at) {
                if !found.insert(pid) {
                    continue;
                }
                let more = self.threads_of(pid).iter().copied();
                queue.extend(more.filter(|&tid| asked.insert(tid)));
            }
        }
        found
    }

    /// The bottom of the deadlock stuck thread `tid` is in: of the processes
    /// beneath it, those beneath which the fewest lie, which are the ones
    /// that all wait for each other.
    fn knot(&self, tid: Tid) -> Vec<Pid> {
        let beneath = self.beneath(tid);
        beneath
            .iter()
            .flat_map(|&pid| self.threads_of(pid))
            .map(|&tid| self.beneath(tid))
            .filter(|below| !below.is_empty())
            .min_by_key(BTreeSet::len)
            .unwrap_or(beneath)
            .into_iter()
            .collect()
    }
}

/// `ticks` over `span`, in per cent of one processor.
fn percent(ticks: u64, span: Duration) -> u32 {
    let span = span.as_millis();
    if span == 0 {
        return 0;
    }
    let share = u128::from(ticks) * 100 * 1000 / (TICKS_A_SECOND * span);
    u32::try_from(share).unwrap_or(u32::MAX)
}

/// Who could wake `thread`, when that is what it waits for.
fn wakers_of(thread: &Thread, looks: &[Look], last: &Look) -> Option<Wakers> {
    match &thread.doing {
        Doing::Running | Doing::Outside(_) => None,
        Doing::Lock { .. } => Some(Wakers {
            pids: vec![thread.pid],
            meant: vec![thread.pid],
            or_unseen: false,
        }),
        Doing::Pipe { ino, end } => {
            // The holders of every look: a descriptor handed on while one
            // look reads the tables is in the next's.
            let holders: BTreeSet<Pid> = looks
                .iter()
                .filter_map(|look| look.holders.get(&(*ino, end.other())))
                .flatten()
                .copied()
                .filter(|pid| last.processes.contains_key(pid))
                .collect();
            let pids: Vec<Pid> = holders.into_iter().collect();
            Some(Wakers {
                // A pipe nobody holds the other end of does not block, so a
                // holder was missed.
                or_unseen: pids.is_empty() || looks.iter().any(|look| look.hidden),
                meant: pids.clone(),
                pids,
            })
        }
        Doing::Child { which } => {
            let pids = match which {
                Some(child) => last
                    .processes
                    .get(child)
                    .filter(|process| process.parent == thread.pid)
                    .map(|_| vec![*child])
                    .unwrap_or_default(),
                None => descendants(thread.pid, last),
            };
            let is_child = |pid: &Pid| {
                last.processes
                    .get(pid)
                    .is_some_and(|process| process.parent == thread.pid)
            };
            Some(Wakers {
                // Whoever is orphaned becomes the first process's child.
                or_unseen: pids.is_empty() || thread.pid == 1,
                meant: pids.iter().copied().filter(is_child).collect(),
                pids,
            })
        }
    }
}

/// The children of `pid` and theirs, all the way down: an end further down
/// hands its children to one further up that asked for them
/// (`PR_SET_CHILD_SUBREAPER`).
fn descendants(pid: Pid, look: &Look) -> Vec<Pid> {
    let mut children: BTreeMap<Pid, Vec<Pid>> = BTreeMap::new();
    for (&child, process) in &look.processes {
        children.entry(process.parent).or_default().push(child);
    }
    let mut found = Vec::new();
    let mut queue = VecDeque::from([pid]);
    while let Some(at) = queue.pop_front() {
        for &child in children.get(&at).into_iter().flatten() {
            if child != pid && !found.contains(&child) {
                found.push(child);
                queue.push_back(child);
            }
        }
    }
    found
}

/// Whether every one of `looks` found thread `tid` in the same wait, and it
/// did not wake in between, as the module says.
fn is_still(tid: Tid, looks: &[Look]) -> bool {
    let mut seen = looks.iter().map(|look| look.threads.get(&tid));
    let (Some(Some(first)), Some(Some(last))) = (seen.next(), seen.next_back()) else {
        return false;
    };
    let same = |other: Option<&Thread>| {
        other.is_some_and(|other| other.doing == first.doing && other.pid == first.pid)
    };
    if !same(Some(last)) || !seen.all(same) {
        return false;
    }
    let slept = last.switches.saturating_sub(first.switches);
    let span = match looks {
        [oldest, .., newest] => newest.at.saturating_sub(oldest.at),
        _ => Duration::ZERO,
    };
    match first.doing {
        Doing::Pipe { .. } => slept == 0,
        Doing::Lock { .. } => slept <= span.as_secs().saturating_add(1),
        Doing::Child { .. } => true,
        Doing::Running | Doing::Outside(_) => false,
    }
}
