//! The socket table, which remembers which sockets moved.
//!
//! What waits for a socket wants to hear of that socket and of no other. So
//! the table can be read like the map it is, but changed only through the
//! methods here, each of which puts the socket's number in [`Moved`]: a change
//! that forgets to say so does not compile. The kernel takes the list after
//! every call into the stack ([`Stack::take_moved`]) and wakes those sockets'
//! waiters. The library still knows of no waiter.
//!
//! A socket is listed when it *may* have changed. Two passes look at every
//! connection each time -- what has it to send, and what does the clock ask of
//! it -- and those list one only when what it can do changed
//! ([`Table::visit`]): listing all they look at would wake everyone for
//! everything.

use alloc::collections::BTreeMap;
use core::ops::Deref;

use ferrix_nettcp::State;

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

/// Every socket with an IP address, by its number.
#[derive(Debug, Default)]
pub(crate) struct Table {
    /// The sockets.
    sockets: BTreeMap<u32, Socket>,
    /// Which moved.
    pub(crate) moved: Moved,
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
        Some(socket)
    }

    /// Put `socket` in the table as `id`.
    pub(crate) fn put(&mut self, id: u32, socket: Socket) -> Option<Socket> {
        self.moved.note(id);
        self.sockets.insert(id, socket)
    }

    /// Take the socket `id` out.
    pub(crate) fn remove(&mut self, id: &u32) -> Option<Socket> {
        let socket = self.sockets.remove(id)?;
        self.moved.note(*id);
        Some(socket)
    }

    /// Run `body` on the socket `id`, which moved only if what it can do is
    /// not what it was.
    pub(crate) fn visit<T>(&mut self, id: &u32, body: impl FnOnce(&mut Socket) -> T) -> Option<T> {
        let socket = self.sockets.get_mut(id)?;
        let before = standing(socket);
        let answer = body(socket);
        if standing(socket) != before {
            self.moved.note(*id);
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
