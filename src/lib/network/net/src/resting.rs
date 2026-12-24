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
//! always was; [`Stack::reap`] brings it here again.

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
    /// Lay the connections to rest that nobody holds and that have nothing
    /// left to do.
    pub(crate) fn rest(&mut self) {
        while let Some(id) = self.sockets.iter().find_map(|(id, socket)| match socket {
            Socket::Stream(stream)
                if stream.closing
                    && stream.listener.is_none()
                    && stream.connection.is_waiting_out() =>
            {
                Some(*id)
            }
            _ => None,
        }) {
            let Some(socket) = self.sockets.remove(&id) else {
                return;
            };
            self.rest_until = [self.rest_until, due_at(&socket)]
                .into_iter()
                .flatten()
                .min();
            let _ = self.resting.insert(id, socket);
        }
    }

    /// Put the connection `id` back among the sockets, if it rests.
    pub(crate) fn wake(&mut self, id: u32) {
        if let Some(socket) = self.resting.remove(&id) {
            let _ = self.sockets.insert(id, socket);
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
