//! The verdicts, in words.

use std::fmt::Write as _;

use crate::judge::{Judgement, Verdict};
use crate::look::{Doing, End, Outside, Pid, Tid};

/// The most threads told of one process.
const MOST_THREADS: usize = 16;

/// The most names in one list.
const MOST_NAMES: usize = 4;

/// Everything about process `pid`: its verdict, its threads and why.
#[must_use]
pub fn process(judgement: &Judgement<'_>, pid: Pid) -> Option<String> {
    let verdict = judgement.verdict(pid)?;
    let mut out = format!("{}: {}\n", named(judgement, pid), headline(&verdict));
    let threads = judgement.threads_of(pid);
    for &tid in threads.iter().take(MOST_THREADS) {
        let _ = writeln!(out, "  {}", thread(judgement, tid));
    }
    if let Some(more) = threads
        .len()
        .checked_sub(MOST_THREADS)
        .filter(|&more| more > 0)
    {
        let _ = writeln!(out, "  and {more} more threads");
    }
    if let Some(why) = why(judgement, &verdict) {
        let _ = writeln!(out, "  => {why}");
    }
    Some(out)
}

/// The verdict in a word or two.
fn headline(verdict: &Verdict) -> String {
    match verdict {
        Verdict::Working { percent } => format!("working, {percent} % of a processor"),
        Verdict::Waiting { .. } => "waiting".to_owned(),
        Verdict::Stuck { entirely: true, .. } => "stuck".to_owned(),
        Verdict::Stuck {
            entirely: false,
            threads,
            ..
        } => format!("partly stuck, {}", count(threads.len(), "thread")),
    }
}

/// One thread: its name, and what it does.
fn thread(judgement: &Judgement<'_>, tid: Tid) -> String {
    let Some(thread) = judgement.look().threads.get(&tid) else {
        return format!("{tid}: ended");
    };
    format!(
        "{}/{tid}: {}",
        thread.name,
        doing(judgement, tid, &thread.doing)
    )
}

/// What a thread does, in words.
fn doing(judgement: &Judgement<'_>, tid: Tid, doing: &Doing) -> String {
    let others = || one_of(judgement, judgement.waits_for(tid));
    match doing {
        Doing::Running => match judgement.percent(tid) {
            0 => "ready to run, and given no processor".to_owned(),
            percent => format!("runs, {percent} % of a processor"),
        },
        Doing::Lock { address } => {
            format!("waits for a lock or a thread of its own process ({address:#x})")
        }
        Doing::Pipe { ino, end } => {
            let wish = match end {
                End::Read => "waits to read",
                End::Write => "waits for room in",
            };
            format!("{wish} pipe {ino}, held by {}", others())
        }
        Doing::Child { which: Some(child) } => {
            format!("waits for its child {}", named(judgement, *child))
        }
        Doing::Child { which: None } => format!("waits for a child, {}", others()),
        Doing::Outside(outside) => self::outside(outside),
    }
}

/// A wait nobody seen ends, in words.
fn outside(outside: &Outside) -> String {
    match outside {
        Outside::Timer => "sleeps until a time".to_owned(),
        Outside::Events => "waits for events".to_owned(),
        Outside::Signal => "waits for a signal".to_owned(),
        Outside::Fault => "waits for a page of memory".to_owned(),
        Outside::Socket => "waits on a socket, whose other end is not shown".to_owned(),
        Outside::Lock => "waits for a lock that is shared, or has a timeout".to_owned(),
        Outside::File(name) => format!("waits for {name}"),
        Outside::Call(name) => format!("waits in {name}"),
        Outside::Stopped => "is stopped".to_owned(),
        Outside::Unseen => "may not be looked at".to_owned(),
    }
}

/// What it comes down to.
fn why(judgement: &Judgement<'_>, verdict: &Verdict) -> Option<String> {
    match verdict {
        Verdict::Working { .. } => None,
        Verdict::Stuck { knot, .. } => {
            let wait = match knot.as_slice() {
                [one] => format!("{} waits for itself", named(judgement, *one)),
                _ => format!("{} wait for each other", list(judgement, knot, "and")),
            };
            Some(format!("{wait}: only a signal can end it"))
        }
        Verdict::Waiting { chain } => {
            let (&last, before) = chain.split_last()?;
            if before.is_empty() {
                return None;
            }
            let end = judgement.look().threads.get(&last)?;
            let does = match judgement.percent(last) {
                0 => doing(judgement, last, &end.doing),
                percent => format!("works, {percent} % of a processor"),
            };
            Some(format!("it hangs on {}/{last}, which {does}", end.name))
        }
    }
}

/// A process, by name and number.
fn named(judgement: &Judgement<'_>, pid: Pid) -> String {
    match judgement.look().processes.get(&pid) {
        Some(process) => format!("{} ({pid})", process.name),
        None => pid.to_string(),
    }
}

/// The processes that could wake a thread.
fn one_of(judgement: &Judgement<'_>, pids: &[Pid]) -> String {
    if pids.is_empty() {
        return "a process not shown".to_owned();
    }
    list(judgement, pids, "or")
}

/// Some processes, with `word` before the last.
fn list(judgement: &Judgement<'_>, pids: &[Pid], word: &str) -> String {
    let mut names: Vec<String> = pids
        .iter()
        .take(MOST_NAMES)
        .map(|&pid| named(judgement, pid))
        .collect();
    if pids.len() > MOST_NAMES {
        names.push(format!("{} more", pids.len() - MOST_NAMES));
    }
    match names.split_last() {
        Some((last, before)) if !before.is_empty() => {
            format!("{} {word} {last}", before.join(", "))
        }
        _ => names.concat(),
    }
}

/// `1 thread`, `2 threads`.
fn count(number: usize, what: &str) -> String {
    let plural = if number == 1 { "" } else { "s" };
    format!("{number} {what}{plural}")
}
