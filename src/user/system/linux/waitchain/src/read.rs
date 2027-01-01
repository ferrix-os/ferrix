//! A look, taken: every process and thread under `/proc`.
//!
//! Nothing read here asks anything of the program looked at, takes a lock it
//! holds or reads a disk: each file is the kernel's own record of the
//! thread. So a look at a stuck program does not get stuck in turn.

use std::cell::OnceCell;
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use crate::look::{Doing, Look, Outside, Pid, Process, Thread};
use crate::parse::{self, Surroundings, Syscall};

/// How many looks [`observe`] takes. Three are what `judge` needs to have
/// one between two others; a fourth costs little and makes a thread that is
/// only slow less likely to look still.
const LOOKS: u32 = 4;

/// A `/proc` to look at.
#[derive(Debug)]
pub struct Proc {
    /// Where it is mounted.
    root: PathBuf,
    /// Whether the kernel is Ferrix, whose `wchan` names the call.
    names_calls: bool,
    /// The clock's zero.
    began: Instant,
}

impl Proc {
    /// The `/proc` mounted at `root`.
    ///
    /// # Errors
    ///
    /// The error of reading `version`, when nothing is mounted there.
    pub fn open(root: &Path) -> io::Result<Self> {
        let version = fs::read_to_string(root.join("version"))?;
        Ok(Self {
            root: root.to_owned(),
            names_calls: version.contains("(ferrix@ferrix)"),
            began: Instant::now(),
        })
    }

    /// Several looks, spread over `span`.
    ///
    /// # Errors
    ///
    /// As [`Proc::look`].
    pub fn observe(&self, span: Duration) -> io::Result<Vec<Look>> {
        let pause = span / (LOOKS - 1);
        let mut looks = Vec::new();
        for taken in 0..LOOKS {
            if taken != 0 {
                thread::sleep(pause);
            }
            looks.push(self.look()?);
        }
        Ok(looks)
    }

    /// One look. A process that ends while it is read is left out.
    ///
    /// # Errors
    ///
    /// The error of listing `/proc`.
    pub fn look(&self) -> io::Result<Look> {
        let mut look = Look {
            at: self.began.elapsed(),
            ..Look::default()
        };
        for pid in numbered(&self.root)? {
            self.process(pid, &mut look);
        }
        self.holders(&mut look);
        Ok(look)
    }

    /// Add process `pid` and its threads to `look`.
    fn process(&self, pid: Pid, look: &mut Look) {
        let base = self.root.join(pid.to_string());
        let Some(stat) = text(&base.join("stat")).and_then(|text| parse::stat(&text)) else {
            return;
        };
        let _ = look.processes.insert(
            pid,
            Process {
                parent: stat.parent,
                name: stat.name,
            },
        );
        let maps = OnceCell::new();
        for tid in numbered(&base.join("task")).unwrap_or_default() {
            if let Some(thread) = self.thread(pid, &base, tid, &maps) {
                let _ = look.threads.insert(tid, thread);
            }
        }
    }

    /// Thread `tid` of process `pid`; `None` once it has ended. What it is
    /// doing is read before its counts: a thread that moves between the two
    /// shows a count the next look does not match, never the reverse.
    fn thread(
        &self,
        pid: Pid,
        base: &Path,
        tid: u32,
        maps: &OnceCell<Option<String>>,
    ) -> Option<Thread> {
        let task = base.join("task").join(tid.to_string());
        let syscall = text(&task.join("syscall")).and_then(|text| parse::syscall(&text));
        let wchan = text(&task.join("wchan")).unwrap_or_default();
        let stat = parse::stat(&text(&task.join("stat"))?)?;
        let status = text(&task.join("status")).and_then(|text| parse::status(&text));
        if matches!(stat.state, 'Z' | 'X' | 'x') {
            return None;
        }
        let doing = match (stat.state, syscall, status) {
            ('T' | 't', ..) => Doing::Outside(Outside::Stopped),
            (_, None, _) | (_, _, None) => Doing::Outside(Outside::Unseen),
            (_, Some(Syscall::Running), _) => Doing::Running,
            (_, Some(Syscall::Fault), _) => Doing::Outside(Outside::Fault),
            (_, Some(Syscall::Blocked { number, args }), Some(status)) => {
                let around = Around {
                    base,
                    maps,
                    nested: status.nested,
                };
                match self.call_name(number, &wchan) {
                    Some(name) => parse::waits_for(&name, &args, &around),
                    None => Doing::Outside(Outside::Call(format!("system call {number}"))),
                }
            }
        };
        Some(Thread {
            pid,
            name: stat.name,
            doing,
            ticks: stat.ticks,
            switches: status.map_or(0, |status| status.switches),
        })
    }

    /// The name of the call a thread is in: the kernel's where it gives one,
    /// since a 32-bit program's numbers are another table's.
    fn call_name(&self, number: u64, wchan: &str) -> Option<String> {
        if self.names_calls {
            return parse::wchan_call(wchan).map(str::to_owned);
        }
        parse::native_name(number).map(str::to_owned)
    }

    /// Find who holds the pipes somebody in `look` waits on.
    fn holders(&self, look: &mut Look) {
        let wanted: BTreeSet<u64> = look
            .threads
            .values()
            .filter_map(|thread| match thread.doing {
                Doing::Pipe { ino, .. } => Some(ino),
                _ => None,
            })
            .collect();
        if wanted.is_empty() {
            return;
        }
        let pids: Vec<Pid> = look.processes.keys().copied().collect();
        for pid in pids {
            let base = self.root.join(pid.to_string());
            let fds = match numbered(&base.join("fd")) {
                Ok(fds) => fds,
                Err(error) => {
                    // One that has ended holds nothing any more.
                    look.hidden |= error.kind() != io::ErrorKind::NotFound && !ended(&error);
                    continue;
                }
            };
            for fd in fds {
                let held = link(&base.join("fd").join(fd.to_string()))
                    .and_then(|target| parse::pipe(&target))
                    .filter(|ino| wanted.contains(ino));
                let Some(ino) = held else {
                    continue;
                };
                let info = text(&base.join("fdinfo").join(fd.to_string())).unwrap_or_default();
                for &end in parse::ends(&info) {
                    let _ = look.holders.entry((ino, end)).or_default().insert(pid);
                }
            }
        }
    }
}

/// Whether `error` says the process a file was of has ended (`ESRCH`).
fn ended(error: &io::Error) -> bool {
    error.raw_os_error() == Some(libc::ESRCH)
}

/// A file's text, or `None` for one that is gone or may not be read.
fn text(path: &Path) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Where a link points.
fn link(path: &Path) -> Option<String> {
    let target = fs::read_link(path).ok()?;
    Some(target.to_string_lossy().into_owned())
}

/// The names in a directory that are numbers, in order.
fn numbered(directory: &Path) -> io::Result<Vec<u32>> {
    let mut found: Vec<u32> = fs::read_dir(directory)?
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
        .collect();
    found.sort_unstable();
    Ok(found)
}

/// A process, as [`parse::waits_for`] asks about it. Its `maps` is read at
/// most once a look, and only when a thread waits on a word not marked
/// private.
struct Around<'a> {
    base: &'a Path,
    maps: &'a OnceCell<Option<String>>,
    nested: bool,
}

impl Surroundings for Around<'_> {
    fn target(&self, fd: i32) -> Option<String> {
        link(&self.base.join("fd").join(fd.to_string()))
    }

    fn is_private(&self, address: u64) -> Option<bool> {
        let maps = self.maps.get_or_init(|| text(&self.base.join("maps")));
        parse::is_private(maps.as_deref()?, address)
    }

    fn is_nested(&self) -> bool {
        self.nested
    }
}
