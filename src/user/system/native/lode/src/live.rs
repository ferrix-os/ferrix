//! Opt-in read-only live projection, with advisory bounded driver demand.
use crate::sys;
use alloc::{collections::VecDeque, vec::Vec};
use ferrix_lode_core::{
    live::{Demand, Frame, accepts, project},
    record::Record,
};
const SOCKET: &[u8] = b"/run/lode-live/events";
const OFF: Demand = [0; 7];
pub(crate) struct Tap {
    listener: Option<usize>,
    peer: Option<usize>,
    ceiling: u8,
    demand: Demand,
    until: u64,
    buf: [u8; 8],
    used: usize,
    reset: bool,
    history: VecDeque<(u64, Frame)>,
    budget: u8,
    window: u64,
    lost: [u16; 7],
}
// Parent /run is root-controlled. Restrict traversal before binding.
fn listener() -> Option<usize> {
    let dir = b"/run/lode-live";
    let _ = sys::mkdirat(sys::AT_FDCWD, dir, 0o700);
    let fd = sys::open(dir, sys::O_RDONLY).ok()?;
    let secured = sys::fchown(fd, 0, 493).and_then(|()| sys::fchmod(fd, 0o710));
    sys::close(fd);
    secured.ok()?;
    let fd = sys::listen_at(SOCKET).ok()?;
    if sys::chmod(SOCKET, 0o666).is_err() {
        sys::close(fd);
        return None;
    }
    Some(fd)
}
impl Tap {
    pub(crate) fn open() -> Self {
        let ceiling = match sys::read_small(b"/etc/ferrix/lode-live.conf").as_deref() {
            Some(b"debug\n") => 7,
            Some(b"info\n") => 6,
            _ => 0,
        };
        let listener = if ceiling != 0 { listener() } else { None };

        Self {
            listener,
            ceiling,
            peer: None,
            demand: OFF,
            until: 0,
            buf: [0; 8],
            used: 0,
            reset: false,
            history: VecDeque::new(),
            window: 0,
            budget: 64,
            lost: [0; 7],
        }
    }
    pub(crate) fn fds(&self) -> impl Iterator<Item = usize> {
        self.listener.into_iter().chain(self.peer)
    }
    fn close(&mut self) {
        if let Some(fd) = self.peer.take() {
            sys::close(fd);
        }
        self.used = 0;
        self.demand = OFF;
        self.until = 0;
    }
    pub(crate) fn poll(&mut self, now: u64) -> Option<(Demand, u32)> {
        if core::mem::take(&mut self.reset) {
            return Some((OFF, 0));
        }
        let listener = self.listener?;
        for _ in 0..4 {
            let Some(fd) = sys::accept(listener) else {
                break;
            };
            if self.peer.is_none()
                && sys::peer_uid(fd) == Some(493)
                && sys::send_some(fd, &[self.ceiling]) == Ok(1)
            {
                self.peer = Some(fd);
            } else {
                sys::close(fd);
            }
        }
        let fd = self.peer?;
        if self.until != 0 && now >= self.until {
            self.close();
            return Some((OFF, 0));
        }
        let rest = self.buf.get_mut(self.used..)?;
        match sys::read(fd, rest) {
            Err(sys::Errno(11)) => return None,
            Ok(0) | Err(_) => {
                self.close();
                return Some((OFF, 0));
            }
            Ok(n) => self.used += n,
        }
        if self.used != 8 {
            return None;
        }
        self.used = 0;
        let ttl = self.buf[7];
        if self.buf[3] == 7
            || !(1..=60).contains(&ttl)
            || self.buf[..7]
                .iter()
                .any(|&v| !matches!(v, 0 | 6 | 7) || v > self.ceiling)
        {
            self.close();
            return Some((OFF, 0));
        }
        let old = self.demand;
        self.demand.copy_from_slice(&self.buf[..7]);
        self.until = if self.demand == OFF {
            0
        } else {
            now.saturating_add(u64::from(ttl) * 1_000_000)
        };
        // Only replay newly visible records, oldest first among the newest 32.
        let mut recent: Vec<_> = self
            .history
            .iter()
            .rev()
            .take_while(|(t, _)| now.saturating_sub(*t) <= 30_000_000)
            .filter(|(_, f)| accepts(&self.demand, f) && !accepts(&old, f))
            .take(32)
            .map(|p| p.1)
            .collect();
        while let Some(f) = recent.pop() {
            self.send(f, now);
        }
        Some((self.demand, u32::from(ttl)))
    }
    fn send(&mut self, mut f: Frame, now: u64) {
        let Some(fd) = self.peer else {
            return;
        };
        if now >= self.until || !accepts(&self.demand, &f) {
            return;
        }
        if now.saturating_sub(self.window) >= 1_000_000 {
            self.window = now;
            self.budget = 64;
        }
        let Some(lost) = self.lost.get_mut(usize::from(f[1])) else {
            return;
        };
        if self.budget == 0 {
            *lost = lost.saturating_add(1);
            return;
        }
        self.budget -= 1;
        f[6..8].copy_from_slice(&lost.to_be_bytes());
        match sys::send_some(fd, &f) {
            Ok(24) => *lost = 0,
            Ok(0) => *lost = lost.saturating_add(1),
            _ => {
                self.close();
                self.reset = true;
            }
        }
    }
    pub(crate) fn prepare(&self, batch: &[Record]) -> Vec<(usize, Frame)> {
        if self.listener.is_none() {
            return Vec::new();
        }
        batch
            .iter()
            .enumerate()
            .filter(|(_, r)| r.priority <= self.ceiling)
            .filter_map(|(i, r)| Some((i, project(r)?)))
            .collect()
    }
    pub(crate) fn commit(&mut self, items: Vec<(usize, Frame)>, seqs: &[u64], now: u64) {
        for (i, mut f) in items {
            let Some(seq) = seqs.get(i) else {
                continue;
            };
            f[8..16].copy_from_slice(&seq.to_be_bytes());
            if self.history.len() >= 2048 {
                let _ = self.history.pop_front();
            }
            self.history.push_back((now, f));
            self.send(f, now);
        }
    }
}
