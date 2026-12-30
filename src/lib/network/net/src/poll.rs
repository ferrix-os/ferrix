//! Driving the stack: what it wants to send, and what the clock owes it.
//!
//! Three calls, and a kernel that makes them in a loop is a working host:
//! [`Stack::poll_transmit`] until it answers nothing, [`Stack::on_timer`] when
//! [`Stack::poll_at`] has passed, and [`Stack::receive`] when a frame arrives.
//!
//! Nothing here blocks and nothing allocates a thread. A packet looped back to
//! this host is delivered inside `poll_transmit`, bounded so that a route that
//! points at itself is a dropped packet rather than a wedged processor.

use alloc::vec::Vec;

use ferrix_netwire::tcp;

use crate::input::pseudo_of;
use crate::socket::{Socket, SocketId};
use crate::stack::{Millis, Outgoing, Stack};

/// How many times one call will loop a packet back to this host.
const LOOPBACK_TURNS: usize = 64;

/// The largest segment payload copied out of a connection in one go.
const SEGMENT_BUFFER: usize = 2048;

impl crate::stack::Pending {
    fn len(&self) -> usize {
        let n = self.packet.frame.len();
        self.header
            .as_ref()
            .map_or(n, |h| (n + h.len()).max(crate::output::MIN_FRAME))
    }
    fn emit(&self, dst: &mut [u8]) {
        let data = if let Some(h) = &self.header {
            let (prefix, data) = dst.split_at_mut(h.len());
            prefix.copy_from_slice(h);
            data
        } else {
            dst
        };
        let (body, padding) = data.split_at_mut(self.packet.frame.len());
        body.copy_from_slice(&self.packet.frame);
        padding.fill(0);
    }
}
impl Stack {
    /// The next frame to put on an interface, if there is one.
    pub fn poll_transmit(&mut self, now: Millis) -> Option<Outgoing> {
        let pending = self.next_pending(now)?;
        if pending.header.is_none() {
            return Some(pending.packet);
        }
        let mut frame = alloc::vec![0;pending.len()];
        pending.emit(&mut frame);
        Some(Outgoing {
            interface: pending.packet.interface,
            frame,
        })
    }

    /// Emit directly into a private destination of the requested length.
    /// Returns zero if idle. A refused or incorrectly sized destination
    /// consumes the frame and returns None.
    pub fn poll_transmit_into<'a>(
        &mut self,
        now: Millis,
        reserve: impl FnOnce(usize) -> Option<&'a mut [u8]>,
    ) -> Option<usize> {
        let Some(pending) = self.next_pending(now) else {
            return Some(0);
        };
        let n = pending.len();
        let dst = reserve(n)?;
        if dst.len() != n {
            return None;
        }
        pending.emit(dst);
        Some(n)
    }

    fn next_pending(&mut self, now: Millis) -> Option<crate::stack::Pending> {
        for _ in 0..LOOPBACK_TURNS {
            if self.egress.is_empty() {
                self.pump(now);
            }
            let pending = self.egress.pop_front()?;
            let outgoing = &pending.packet;
            if self.is_loopback(outgoing.interface) {
                self.receive(outgoing.interface, &outgoing.frame, now);
                continue;
            }
            return Some(pending);
        }
        None
    }

    /// Ask every connection that changed, or that a timer came due for, for
    /// its segments, and fill the egress queue.
    fn pump(&mut self, now: Millis) {
        let unasked = self.sockets.take_unasked();
        if unasked.is_empty() {
            return;
        }
        // One scratch buffer for the whole pass. Only the initialized
        // prefix reported by TCP is ever copied to an outgoing segment.
        // On the heap, as the segment below is: an array here was 2 KiB of a
        // kernel stack under every frame `poll_transmit` reaches, a packet
        // looped back into `receive` and a new connection's insert among them
        // (F-107).
        // With no room, nothing is sent this time; the connection's segment
        // waits for the next poll.
        let mut payload = Vec::new();
        if payload.try_reserve_exact(SEGMENT_BUFFER).is_err() {
            self.sockets.ask_all();
            return;
        }
        // NOALLOC: room for all of it was had above.
        payload.resize(SEGMENT_BUFFER, 0_u8);
        let Some(ids) = unasked.sockets() else {
            for id in self.streams() {
                self.pump_stream(id, now, &mut payload);
            }
            self.reap();
            return;
        };
        for SocketId(id) in ids {
            self.pump_stream(id, now, &mut payload);
            self.let_go(id);
        }
    }

    /// Every connection's number.
    fn streams(&self) -> Vec<u32> {
        self.sockets
            .iter()
            .filter(|(_, socket)| matches!(socket, Socket::Stream(_)))
            .map(|(id, _)| *id)
            .collect()
    }

    /// Take every segment one connection wants to send.
    fn pump_stream(&mut self, id: u32, now: Millis, payload: &mut [u8]) {
        loop {
            // The transmit description owns its header. The borrow ends
            // before send_ip needs the rest of the stack.
            let asked = self.sockets.visit(&id, |socket| {
                let Socket::Stream(stream) = socket else {
                    return None;
                };
                let transmit = stream.connection.poll_transmit(now, payload)?;
                // Never in pieces: what a path refuses it says, and the
                // connection then sends less (RFC 1191).
                let options = crate::socket::Options {
                    udp_dont_fragment: true,
                    ..stream.options
                };
                Some((transmit, stream.local, stream.remote, options))
            });
            let Some((transmit, local, remote, options)) = asked.flatten() else {
                return;
            };
            let body = payload.get(..transmit.payload_len).unwrap_or_default();
            let pseudo = pseudo_of(local.address, remote.address);
            let length = tcp::MIN_HEADER_LEN + transmit.header.options.len() + body.len();
            let mut segment = alloc::vec![0_u8; length];
            let Ok(written) = transmit.header.emit(body, pseudo, &mut segment) else {
                return;
            };
            segment.truncate(written);
            let sent = self.send_ip_with_options(
                local.address,
                remote.address,
                tcp::PROTOCOL,
                &segment,
                options,
                now,
            );
            if sent.is_err() {
                if let Some(Socket::Stream(stream)) = self.sockets.get_mut(&id) {
                    stream.error = sent.err();
                }
                return;
            }
        }
    }

    /// Let the clock reach `now`.
    pub fn on_timer(&mut self, now: Millis) {
        for (interface, address) in self.neighbors.expire(now) {
            self.solicit(interface, address, now);
        }
        self.reassembly.expire(now);
        self.wake_due(now);
        // The others have nothing for the clock to do, and so nothing new to
        // send either.
        let ids: Vec<u32> = self
            .sockets
            .iter()
            .filter(|(_, socket)| match socket {
                Socket::Stream(stream) => stream.connection.poll_at().is_some_and(|at| at <= now),
                _ => false,
            })
            .map(|(id, _)| *id)
            .collect();
        for id in &ids {
            self.sockets.ask(*id);
            let _ = self.sockets.visit(id, |socket| {
                if let Socket::Stream(stream) = socket {
                    let _ = stream.connection.on_timer(now);
                }
            });
        }
        for id in ids {
            self.promote(SocketId(id));
        }
        self.reap();
    }

    /// When [`Stack::on_timer`] next has something to do.
    #[must_use]
    pub fn poll_at(&self) -> Option<Millis> {
        let connections = self.sockets.values().filter_map(|socket| match socket {
            Socket::Stream(stream) => stream.connection.poll_at(),
            _ => None,
        });
        connections
            .chain(self.neighbors.poll_at())
            .chain(self.reassembly.poll_at())
            .chain(self.rest_until)
            .min()
    }

    /// Forget connections that have finished and that no program still holds.
    ///
    /// A connection the program has closed stays in the table until its own
    /// close has been acknowledged, so the peer sees a close rather than
    /// silence. This is where it finally goes.
    pub(crate) fn reap(&mut self) {
        for id in self.streams() {
            self.let_go(id);
        }
    }

    /// [`Stack::reap`] for the one connection `id`: forgotten if it has
    /// finished, laid to rest if it only waits out `TIME-WAIT`.
    fn let_go(&mut self, id: u32) {
        let Some(Socket::Stream(stream)) = self.sockets.get(&id) else {
            return;
        };
        if !stream.closing || stream.listener.is_some() {
            return;
        }
        if stream.connection.is_finished() {
            let _ = self.sockets.remove(&id);
        } else if stream.connection.is_waiting_out() {
            self.rest(id);
        }
    }
}
