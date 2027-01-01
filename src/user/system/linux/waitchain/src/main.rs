//! `waitchain`: what a program waits for, and whether anything can still wake
//! it (the library's documentation, `src/lib.rs`, says how it knows).
//!
//! With process ids, each one's verdict, threads and the reason. Without, the
//! processes that are stuck. Like `grep`, the status says what was found: 0
//! for nothing stuck, 1 for something stuck, 2 for a failure, which is one
//! line on standard error.

use std::io::{self, Write as _};
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use waitchain::judge::{Judgement, Verdict};
use waitchain::look::Pid;
use waitchain::read::Proc;
use waitchain::show;

const USAGE: &str = "\
usage: waitchain [-t MILLISECONDS] [PID...]
What each process waits for, and whether anything can still wake it; without a
PID, every process that nothing but a signal can. It looks several times over
MILLISECONDS, 1000 unless given. Status: 0 nothing is stuck, 1 something is,
2 it could not tell.
";

/// How long it looks unless told.
const SPAN: Duration = Duration::from_secs(1);

/// The longest it may be told to: a minute.
const MOST: u64 = 60_000;

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
enum Asked {
    /// The usage.
    Help,
    /// A look.
    Look { span: Duration, pids: Vec<Pid> },
}

fn main() -> ExitCode {
    let done = parse(std::env::args().skip(1)).and_then(|asked| match asked {
        Asked::Help => say(USAGE).map(|()| false),
        Asked::Look { span, pids } => run(span, &pids),
    });
    match done {
        Ok(stuck) => ExitCode::from(u8::from(stuck)),
        Err(error) => {
            let _ = writeln!(io::stderr(), "waitchain: {error}");
            ExitCode::from(2)
        }
    }
}

/// Read the command line.
fn parse(mut words: impl Iterator<Item = String>) -> Result<Asked, String> {
    let mut span = SPAN;
    let mut pids = Vec::new();
    while let Some(word) = words.next() {
        match word.as_str() {
            "-h" | "--help" => return Ok(Asked::Help),
            "-t" => {
                let given = words.next().ok_or("-t needs a number of milliseconds")?;
                span = given
                    .parse()
                    .ok()
                    .filter(|given| (1..=MOST).contains(given))
                    .map(Duration::from_millis)
                    .ok_or_else(|| format!("-t takes 1 to {MOST} milliseconds, not {given}"))?;
            }
            _ => pids.push(
                word.parse()
                    .map_err(|_| format!("{word} is no process id\n{USAGE}"))?,
            ),
        }
    }
    Ok(Asked::Look { span, pids })
}

/// Look, and say what was found; whether something is stuck.
fn run(span: Duration, pids: &[Pid]) -> Result<bool, String> {
    let looks = Proc::open(Path::new("/proc"))
        .and_then(|proc| proc.observe(span))
        .map_err(|error| format!("/proc could not be read: {error}"))?;
    let judgement = Judgement::new(&looks).ok_or("too few looks were taken")?;
    let is_stuck = |pid: Pid| matches!(judgement.verdict(pid), Some(Verdict::Stuck { .. }));
    let told: Vec<Pid> = if pids.is_empty() {
        judgement.pids().filter(|&pid| is_stuck(pid)).collect()
    } else {
        pids.to_vec()
    };
    let mut text = String::new();
    for &pid in &told {
        let of = show::process(&judgement, pid)
            .ok_or_else(|| format!("there is no process {pid}, or it has ended"))?;
        text.push_str(&of);
    }
    say(&text)?;
    Ok(told.iter().any(|&pid| is_stuck(pid)))
}

/// Write `text` to standard output.
fn say(text: &str) -> Result<(), String> {
    io::stdout()
        .write_all(text.as_bytes())
        .map_err(|error| format!("write failed: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(words: &[&str]) -> Result<Asked, String> {
        parse(words.iter().map(|&word| word.to_owned()))
    }

    #[test]
    fn a_command_line_is_read_and_a_wrong_one_refused() {
        assert_eq!(
            parsed(&["-t", "250", "7", "8"]),
            Ok(Asked::Look {
                span: Duration::from_millis(250),
                pids: vec![7, 8]
            })
        );
        assert_eq!(
            parsed(&[]),
            Ok(Asked::Look {
                span: SPAN,
                pids: Vec::new()
            })
        );
        assert_eq!(parsed(&["7", "--help"]), Ok(Asked::Help));
        for wrong in [&["-t"][..], &["-t", "0"], &["-t", "60001"], &["hyprix"]] {
            assert!(parsed(wrong).is_err(), "{wrong:?}");
        }
    }
}
