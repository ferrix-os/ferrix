//! Connections that only wait out `TIME-WAIT`.
//!
//! A connection its program has closed stays for a minute after its last
//! segment (RFC 9293 section 3.6.1), so that a late segment meets the
//! connection it belongs to. A server that closes ten connections a second
//! then holds six hundred that do nothing, and what is asked of every socket
//! for each frame -- a segment to send, a timer -- was asked of them too.
//!
//! They rest here instead, whole and unchanged. A segment for one, or the end
//! of its wait, puts it back among the others, where it is handled as it
//! always was; [`Stack::reap`] brings it here again. There are at most
//! [`crate::stack::Config::most_resting`] of them.

use crate::addr::Endpoint;
use crate::socket::Socket;
use crate::stack::{Millis, Stack};
use crate::tcpin::find_stream;

/// When `socket` next does something by itself.
fn due_at(socket: &Socket) -> Option<Millis> {
    match socket {
        Socket::Stream(stream) => stream.connection.poll_at(),
        _ => None,
    }
}

impl Stack {
    /// Lay the connection `id` to rest, which nobody holds and which has
    /// nothing left to do.
    pub(crate) fn rest(&mut self, id: u32) {
        let Some(socket) = self.sockets.remove(&id) else {
            return;
        };
        self.rest_until = [self.rest_until, due_at(&socket)]
            .into_iter()
            .flatten()
            .min();
        let _ = self.resting.insert(id, socket);
        if self.resting.len() > self.config.most_resting {
            // The one that has waited longest. Each is over two kilobytes, and
            // one client can leave a thousand a second behind it.
            let first = self.resting.iter().min_by_key(|(_, held)| due_at(held));
            if let Some(first) = first.map(|(id, _)| *id) {
                // By the table, which says that it went.
                self.wake(first);
                let _ = self.sockets.remove(&first);
            }
        }
    }

    /// Put the connection `id` back among the sockets, if it rests.
    pub(crate) fn wake(&mut self, id: u32) {
        if let Some(socket) = self.resting.remove(&id) {
            let _ = self.sockets.put(id, socket);
        }
        if self.resting.is_empty() {
            self.rest_until = None;
        }
    }

    /// Put the resting connection between those endpoints back, and name it.
    pub(crate) fn wake_for(&mut self, local: Endpoint, remote: Endpoint) -> Option<u32> {
        let id = find_stream(&self.resting, local, remote)?;
        self.wake(id);
        Some(id)
    }

    /// Put back every connection whose wait is over at `now`, for
    /// [`Stack::on_timer`] to end.
    pub(crate) fn wake_due(&mut self, now: Millis) {
        if self.rest_until.is_none_or(|at| now < at) {
            return;
        }
        while let Some(id) = self
            .resting
            .iter()
            .find_map(|(id, socket)| due_at(socket).is_none_or(|at| at <= now).then_some(*id))
        {
            self.wake(id);
        }
        self.rest_until = self.resting.values().filter_map(due_at).min();
    }
}
