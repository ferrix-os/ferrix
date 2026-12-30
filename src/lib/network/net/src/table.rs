//! The socket table, which remembers which sockets moved, and finds what a
//! packet asks for without walking the table.
//!
//! What waits for a socket wants to hear of that socket and of no other. So
//! the table can be read like the map it is, but changed only through the
//! methods here, each of which puts the socket's number in [`Moved`]: a change
//! that forgets to say so does not compile. The kernel takes the list after
//! every call into the stack ([`Stack::take_moved`]) and wakes those sockets'
//! waiters. The library still knows of no waiter.
//!
//! A socket is listed when it *may* have changed. Two passes ask connections
//! something -- what has it to send, and what does the clock ask of it -- and
//! those list one only when what it can do changed ([`Table::visit`]): being
//! asked is no change.
//!
//! A program with many connections must not pay for all of them at each
//! packet of one. Every packet and every receive once walked the table five
//! times; on the N150 a download at 986 Mbit/s fell to 337 beside 80
//! connections with nothing to say, about what Steam keeps (2026-12-30). So a
//! connection is asked for something to send only after a change to it or a
//! timer of it ([`Table::take_unasked`]), found by its endpoints
//! ([`Table::stream`]), and raw sockets are looked for only where there are
//! any.

use alloc::collections::{BTreeMap, BTreeSet};
use core::ops::Deref;

use ferrix_nettcp::State;

use crate::addr::{Endpoint, IpAddress, Ipv4, Ipv6};
use crate::socket::{Readiness, Socket, SocketId};
use crate::stack::Stack;

/// How many sockets are named before the list says "all of them" instead.
const NAMED: usize = 16;

/// Which sockets may have changed since this was last taken.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Moved {
    /// The first `len` are sockets' numbers, each once.
    ids: [u32; NAMED],
    /// How many are named.
    len: usize,
    /// Whether there were more than there is room to name.
    all: bool,
}

impl Moved {
    /// Name the socket `id`.
    pub(crate) fn note(&mut self, id: u32) {
        if self.all || self.named().contains(&id) {
            return;
        }
        match self.ids.get_mut(self.len) {
            Some(room) => {
                *room = id;
                self.len += 1;
            }
            None => self.all = true,
        }
    }

    /// Any socket at all.
    fn note_all(&mut self) {
        self.all = true;
    }

    /// The numbers named.
    fn named(&self) -> &[u32] {
        self.ids.get(..self.len).unwrap_or_default()
    }

    /// The sockets that may have changed, or `None` for any of them.
    #[must_use]
    pub fn sockets(&self) -> Option<impl Iterator<Item = SocketId> + '_> {
        (!self.all).then(|| self.named().iter().copied().map(SocketId))
    }

    /// Whether no socket changed.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0 && !self.all
    }
}

/// What a waiter can see of a socket.
fn standing(socket: &Socket) -> (Readiness, Option<State>) {
    let state = match socket {
        Socket::Stream(stream) => Some(stream.connection.state()),
        _ => None,
    };
    (socket.readiness(), state)
}

/// A connection as a packet names it: the far end, the near end, and its
/// number, which puts the oldest of two alike first.
type StreamKey = (IpAddress, u16, IpAddress, u16, u32);

/// The key of `socket`, numbered `id`, if it is a connection. Its endpoints
/// are its own for life: nothing may write them once it is in the table.
fn key_of(id: u32, socket: &Socket) -> Option<StreamKey> {
    let Socket::Stream(stream) = socket else {
        return None;
    };
    let (far, near) = (stream.remote, stream.local);
    Some((far.address, far.port, near.address, near.port, id))
}

/// The heap a connection's entry in the index takes, B-tree nodes being at
/// least half full.
pub(crate) const STREAM_ENTRY: usize = 2 * size_of::<StreamKey>();

/// Every socket with an IP address, by its number.
#[derive(Debug, Default)]
pub(crate) struct Table {
    /// The sockets.
    sockets: BTreeMap<u32, Socket>,
    /// Which moved.
    pub(crate) moved: Moved,
    /// Which may have something to send and were not asked since.
    unasked: Moved,
    /// The connections, by their endpoints.
    streams: BTreeSet<StreamKey>,
    /// How many are raw sockets.
    raws: usize,
}

impl Deref for Table {
    type Target = BTreeMap<u32, Socket>;

    fn deref(&self) -> &BTreeMap<u32, Socket> {
        &self.sockets
    }
}

impl Table {
    /// The socket `id`, to change.
    pub(crate) fn get_mut(&mut self, id: &u32) -> Option<&mut Socket> {
        let socket = self.sockets.get_mut(id)?;
        self.moved.note(*id);
        // Only a connection ever has something to be asked for.
        if matches!(socket, Socket::Stream(_)) {
            self.unasked.note(*id);
        }
        Some(socket)
    }

    /// Put `socket` in the table as `id`.
    pub(crate) fn put(&mut self, id: u32, socket: Socket) -> Option<Socket> {
        self.moved.note(id);
        let key = key_of(id, &socket);
        let raw = matches!(socket, Socket::Raw(_));
        let was = self.sockets.insert(id, socket);
        // The one replaced first: it may have had the same key.
        if let Some(was) = &was {
            self.forget(id, was);
        }
        if let Some(key) = key {
            self.unasked.note(id);
            let _ = self.streams.insert(key);
        }
        self.raws += usize::from(raw);
        was
    }

    /// Take the socket `id` out.
    pub(crate) fn remove(&mut self, id: &u32) -> Option<Socket> {
        let socket = self.sockets.remove(id)?;
        self.moved.note(*id);
        self.forget(*id, &socket);
        Some(socket)
    }

    /// Take what is known of `socket`, which left the table, out of the index
    /// and the count.
    fn forget(&mut self, id: u32, socket: &Socket) {
        if let Some(key) = key_of(id, socket) {
            let _ = self.streams.remove(&key);
        }
        self.raws -= usize::from(matches!(socket, Socket::Raw(_)));
    }

    /// The connection between `local` and `remote`, one bound to no address
    /// of this host's among them; the oldest of several.
    pub(crate) fn stream(&self, local: Endpoint, remote: Endpoint) -> Option<u32> {
        let near = |address: IpAddress| {
            let key = |id| (remote.address, remote.port, address, local.port, id);
            let mut alike = self.streams.range(key(0)..=key(u32::MAX));
            alike.next().map(|found| found.4)
        };
        [
            local.address,
            IpAddress::V4(Ipv4::UNSPECIFIED),
            IpAddress::V6(Ipv6::UNSPECIFIED),
        ]
        .into_iter()
        .filter_map(near)
        .min()
    }

    /// How many connections the index holds, for the tests.
    #[cfg(test)]
    pub(crate) fn indexed(&self) -> usize {
        self.streams.len()
    }

    /// Whether any socket is a raw one.
    pub(crate) const fn has_raw(&self) -> bool {
        self.raws > 0
    }

    /// Ask the connection `id` for something to send at the next poll, though
    /// it did not move: a timer of its came due.
    pub(crate) fn ask(&mut self, id: u32) {
        self.unasked.note(id);
    }

    /// Ask every connection at the next poll.
    pub(crate) fn ask_all(&mut self) {
        self.unasked.note_all();
    }

    /// The sockets to ask for something to send: a connection asked until it
    /// had nothing has nothing until it changes or a timer of its comes due.
    pub(crate) fn take_unasked(&mut self) -> Moved {
        core::mem::take(&mut self.unasked)
    }

    /// Run `body` on the socket `id`, which moved only if what it can do is
    /// not what it was.
    pub(crate) fn visit<T>(&mut self, id: &u32, body: impl FnOnce(&mut Socket) -> T) -> Option<T> {
        let socket = self.sockets.get_mut(id)?;
        let before = standing(socket);
        let answer = body(socket);
        if standing(socket) != before {
            self.moved.note(*id);
            self.unasked.note(*id);
        }
        Some(answer)
    }

    /// Run `body` on every socket; one it answers `true` for moved.
    pub(crate) fn each(&mut self, mut body: impl FnMut(&mut Socket) -> bool) {
        for (id, socket) in &mut self.sockets {
            if body(socket) {
                self.moved.note(*id);
            }
        }
    }
}

impl Stack {
    /// Which sockets may have changed since this was last asked, packet
    /// sockets among them.
    ///
    /// Asked before the stack is unlocked, so that the changes are the
    /// caller's own.
    pub fn take_moved(&mut self) -> Moved {
        core::mem::take(&mut self.sockets.moved)
    }
}
