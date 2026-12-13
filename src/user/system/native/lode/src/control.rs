//! lode's control socket, `/run/lode/control` (`docs/LOGGING.md` §9.6):
//! what journalctl's `--sync`, `--flush` and `--rotate` ask journald.
//!
//! Made by lode while it is still root and left root's, mode 0600, so only
//! root asks; lode also refuses a peer whose uid is not 0. A request is one
//! line, `SYNC`, `FLUSH`, `ROTATE`, `RELOAD` or `WEDGE`; lode answers `OK` or `ERR <why>` once
//! it is done, and closes. A request that does not come within a few
//! seconds of the connection is dropped, so a client cannot hold lode.

use alloc::string::String;
use alloc::vec::Vec;

use crate::sys;
use ferrix_rt::interest::{self, Change, SOURCES};

/// The socket.
pub(crate) const SOCKET: &[u8] = b"/run/lode/control";

/// How long a connection may take to ask, in microseconds.
const DEADLINE_US: u64 = 5_000_000;

/// What a client asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Request {
    /// Write everything held to the disk, and wait for it.
    Sync,
    /// Set one bounded source override.
    Level(Change),
    /// Authenticated read-only subscriber.
    Interest(usize),
    /// Move the RAM tier to the disk, and keep writing there.
    Flush,
    /// Seal every segment and begin new ones.
    Rotate,
    /// Read the rules, alerts and events again.
    Reload,
    /// Stop the service's loop for ever, as a loop stuck in a call would:
    /// test-watchdog's lode case (`docs/WATCHDOG-STAGES.md` §8). A debug
    /// build alone carries it out; a release build refuses it.
    Wedge,
}

impl Request {
    /// The line a client sends.
    pub(crate) fn line(self) -> Vec<u8> {
        if let Request::Level(change) = self {
            let level = match change.level {
                _ if change.seconds == 0 => "reset",
                4 => "warning",
                5 => "notice",
                6 => "info",
                7 => "debug",
                _ => return Vec::new(),
            };
            let Some(name) = SOURCES.get(change.source) else {
                return Vec::new();
            };
            return alloc::format!("LEVEL {name} {level} {}s\n", change.seconds).into_bytes();
        }
        let line: &[u8] = match self {
            Request::Sync => b"SYNC\n",
            Request::Flush => b"FLUSH\n",
            Request::Rotate => b"ROTATE\n",
            Request::Reload => b"RELOAD\n",
            Request::Wedge => b"WEDGE\n",
            Request::Level(_) | Request::Interest(_) => return Vec::new(),
        };
        line.to_vec()
    }

    /// A line read, without its newline.
    fn read(line: &[u8]) -> Option<Request> {
        if let Some(raw) = line.strip_prefix(b"LEVEL ") {
            let mut fields = core::str::from_utf8(raw).ok()?.split(' ');
            let change = Change::parse(fields.next()?, fields.next()?, fields.next()?)?;
            return fields.next().is_none().then_some(Request::Level(change));
        }
        if let Some([id]) = line.strip_prefix(b"INTEREST ") {
            let slot = usize::from(id.checked_sub(b'0')?);
            return (slot < SOURCES.len()).then_some(Request::Interest(slot));
        }
        Some(match line {
            b"SYNC" => Request::Sync,
            b"FLUSH" => Request::Flush,
            b"ROTATE" => Request::Rotate,
            b"RELOAD" => Request::Reload,
            b"WEDGE" => Request::Wedge,
            _ => return None,
        })
    }
}

/// The socket and the connections that have not asked yet.
pub(crate) struct Control {
    /// The listening socket, if it could be made.
    listener: Option<usize>,
    leases: [u32; SOURCES.len()],
    remote: [u32; SOURCES.len()],
    pub(crate) live: crate::live::Tap,
    watchers: Vec<(usize, usize)>,
    /// Each connection, when it was accepted, and what it sent so far.
    waiting: Vec<(usize, u64, Vec<u8>)>,
}

impl Control {
    /// Make the socket (as root).
    pub(crate) fn open() -> Control {
        let listener = sys::listen_at(SOCKET).ok();
        if listener.is_some() {
            let _ = sys::chmod(SOCKET, 0o600);
        }
        Control {
            listener,
            leases: [0; SOURCES.len()],
            remote: [0; SOURCES.len()],
            live: crate::live::Tap::open(),
            watchers: Vec::new(),
            waiting: Vec::new(),
        }
    }

    /// Only accepted uid-zero peers reach this point. A slow reader
    /// reconnects for the latest snapshot instead of queuing updates.
    pub(crate) fn subscribe(&mut self, fd: usize, source: usize, now: u64) {
        if let Some(&word) = self.leases.get(source) {
            let word = if interest::active(word, now).is_some() {
                word
            } else {
                self.remote
                    .get(source)
                    .copied()
                    .filter(|w| interest::active(*w, now).is_some())
                    .unwrap_or(0)
            };
            if self.watchers.len() < 32 && sys::send_some(fd, &interest::frame(word)) == Ok(8) {
                self.watchers.push((fd, source));
                return;
            }
        }
        sys::close(fd);
    }

    /// The absolute deadline is preserved across reconnects.
    pub(crate) fn level(&mut self, change: Change, now: u64) -> Result<String, String> {
        let word = change
            .lease(now)
            .ok_or_else(|| String::from("invalid deadline"))?;
        let lease = self
            .leases
            .get_mut(change.source)
            .ok_or_else(|| String::from("unknown service"))?;
        *lease = word;
        if let Some(slot) = self.remote.get_mut(change.source) {
            *slot = 0;
        }
        Ok(self.publish(change.source, word))
    }

    fn publish(&mut self, slot: usize, word: u32) -> String {
        self.watchers.retain(|&(fd, source)| {
            if source != slot || sys::send_some(fd, &interest::frame(word)) == Ok(8) {
                return true;
            }
            sys::close(fd);
            false
        });
        let count = self
            .watchers
            .iter()
            .filter(|(_, source)| *source == slot)
            .count();
        alloc::format!("{count} subscriber(s) notified")
    }

    /// Every descriptor to wait on.
    pub(crate) fn fds(&self) -> Vec<usize> {
        self.listener
            .filter(|_| self.waiting.len() < 64)
            .iter()
            .copied()
            .chain(self.live.fds())
            .chain(self.watchers.iter().map(|(fd, _)| *fd))
            .chain(self.waiting.iter().map(|(fd, _, _)| *fd))
            .collect()
    }

    /// Accept and read: the requests whole now, each with its connection,
    /// which [`answer`] closes.
    pub(crate) fn poll(&mut self, now_us: u64) -> Vec<(usize, Request)> {
        if let Some((levels, seconds)) = self.live.poll(now_us) {
            let now = now_us.saturating_mul(1000);
            for (source, &level) in levels.iter().take(SOURCES.len()).enumerate() {
                if self
                    .leases
                    .get(source)
                    .and_then(|&lease| interest::active(lease, now))
                    .is_some()
                {
                    continue;
                }
                let word = if level == 7 {
                    Change {
                        source,
                        level,
                        seconds,
                    }
                    .lease(now)
                    .unwrap_or(0)
                } else {
                    0
                };
                if let Some(slot) = self.remote.get_mut(source)
                    && *slot != word
                {
                    *slot = word;
                    let _ = self.publish(source, word);
                }
            }
        }
        self.watchers.retain(|&(fd, _)| {
            if matches!(sys::read(fd, &mut [0; 1]), Err(sys::Errno(11))) {
                return true;
            }
            sys::close(fd);
            false
        });
        if let Some(listener) = self.listener {
            for _ in 0..32 {
                if self.waiting.len() >= 64 {
                    break;
                }
                let Some(fd) = sys::accept(listener) else {
                    break;
                };
                if sys::peer_uid(fd) == Some(0) {
                    self.waiting.push((fd, now_us, Vec::new()));
                } else {
                    let _ = sys::send_some(fd, b"ERR root's\n");
                    sys::close(fd);
                }
            }
        }
        let mut asked = Vec::new();
        let mut keep = Vec::new();
        let mut buf = [0_u8; 64];
        for (fd, since, mut pending) in core::mem::take(&mut self.waiting) {
            match sys::read(fd, &mut buf) {
                Err(sys::Errno(11)) => {}
                Ok(0) | Err(_) => {
                    sys::close(fd);
                    continue;
                }
                Ok(got) => pending.extend_from_slice(buf.get(..got).unwrap_or_default()),
            }
            if pending.len() > 32 {
                sys::close(fd);
                continue;
            }
            if let Some(end) = pending.iter().position(|&byte| byte == b'\n') {
                match Request::read(pending.get(..end).unwrap_or_default()) {
                    Some(request) => asked.push((fd, request)),
                    None => answer(fd, Err(String::from("not a request lode knows"))),
                }
            } else if now_us.saturating_sub(since) > DEADLINE_US {
                sys::close(fd);
            } else {
                keep.push((fd, since, pending));
            }
        }
        self.waiting = keep;
        asked
    }
}

/// Say how a request ended -- `OK`, with what was done when there is
/// something to say, or `ERR` and why -- and close its connection.
pub(crate) fn answer(fd: usize, result: Result<String, String>) {
    let line = match result {
        Ok(said) if said.is_empty() => String::from("OK\n"),
        Ok(said) => alloc::format!("OK {}\n", said.replace('\n', "; ")),
        Err(why) => alloc::format!("ERR {why}\n"),
    };
    let _ = sys::send_some(fd, line.as_bytes());
    sys::close(fd);
}
