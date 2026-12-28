//! Finding the connection a segment belongs to, and making one when it starts
//! a connection.
//!
//! A segment names four numbers, and exactly one connection can match all
//! four. If none does, a listener on the local port may take it -- but only if
//! it is a connection request. Anything else with nowhere to go is answered
//! with a reset, which is what tells the other end to stop retransmitting
//! rather than leaving it to time out.

use ferrix_kmem::{Charge, boxed_footprint};
use ferrix_nettcp::{Connection, Request, SeqNumber, State};
use ferrix_netwire::tcp::{self, Flags};
use ferrix_netwire::{ipv4, ipv6};

use crate::addr::{Endpoint, IpAddress};
use crate::input::pseudo_of;
use crate::socket::{Error, Options, Socket, SocketId, StreamSocket};
use crate::stack::{Millis, Stack};

impl Stack {
    /// Take a TCP segment.
    pub(crate) fn tcp_input(
        &mut self,
        interface: u32,
        source: IpAddress,
        destination: IpAddress,
        payload: &[u8],
        now: Millis,
    ) {
        let pseudo = pseudo_of(source, destination);
        let Ok(segment) = tcp::Header::parse(payload, pseudo) else {
            self.counters.malformed += 1;
            return;
        };
        let remote = Endpoint::new(source, segment.header.source_port);
        let local = Endpoint::new(destination, segment.header.destination_port);
        let _ = interface;

        let known = self
            .find_stream_socket(local, remote)
            .or_else(|| self.wake_for(local, remote));
        if let Some(id) = known {
            if let Some(Socket::Stream(stream)) = self.sockets.get_mut(&id) {
                let _ = stream.connection.on_segment(now, &segment);
                discard_if_shut(stream);
                reset_if_let_go(stream);
            }
            self.counters.delivered += 1;
            self.promote(SocketId(id));
            return;
        }

        if segment.header.flags.contains(Flags::SYN)
            && !segment.header.flags.contains(Flags::RST)
            && !segment.header.flags.contains(Flags::ACK)
            && let Some(listener) = self.find_listener(local)
        {
            self.open_from_request(listener, local, remote, &segment, now);
            return;
        }

        if self.cookies_at.is_some()
            && let Some(listener) = self.find_listener(local)
            && let Some(connection) = self.redeem_cookie(local, remote, &segment, now)
        {
            self.open_from_cookie(listener, local, remote, connection, &segment, now);
            return;
        }

        self.counters.no_socket += 1;
        self.counters.tcp_unmatched += 1;
        if !segment.header.flags.contains(Flags::RST) {
            self.send_reset(local, remote, &segment, now);
        }
    }

    /// The connection those four numbers name.
    pub(crate) fn find_stream_socket(&self, local: Endpoint, remote: Endpoint) -> Option<u32> {
        find_stream(&self.sockets, local, remote)
    }

    /// The listener that would take a connection to `local`.
    fn find_listener(&self, local: Endpoint) -> Option<SocketId> {
        let mut best: Option<(u8, u32)> = None;
        for (id, socket) in &self.sockets {
            let Socket::Listen(listener) = socket else {
                continue;
            };
            if listener.backlog == 0 || listener.local.port != local.port {
                continue;
            }
            let bound = listener.local.address;
            let family_ok = match (listener.family, local.address) {
                (crate::socket::Family::V4, IpAddress::V4(_)) => true,
                (crate::socket::Family::V6, IpAddress::V6(_)) => true,
                (crate::socket::Family::V6, IpAddress::V4(_)) => !listener.options.v6_only,
                (crate::socket::Family::V4, IpAddress::V6(_)) => false,
            };
            if !family_ok {
                continue;
            }
            if !bound.is_unspecified() && bound != local.address {
                continue;
            }
            let score = u8::from(!bound.is_unspecified());
            if best.is_none_or(|(held, _)| score > held) {
                best = Some((score, *id));
            }
        }
        best.map(|(_, id)| SocketId(id))
    }

    /// Answer a connection request with a connection of its own.
    fn open_from_request(
        &mut self,
        listener: SocketId,
        local: Endpoint,
        remote: Endpoint,
        segment: &tcp::Segment<'_>,
        now: Millis,
    ) {
        let Some(Socket::Listen(waiting)) = self.sockets.get(&listener.0) else {
            return;
        };
        if waiting.ready.len() >= waiting.backlog {
            // The program has not taken the connections it has. The peer asks
            // again, and by then it may have.
            self.counters.no_socket += 1;
            self.counters.tcp_backlog += 1;
            return;
        }
        let crowded = waiting.pending.len() >= waiting.backlog;
        let request = Request {
            sequence: SeqNumber(segment.header.sequence),
            window: segment.header.window,
            mss: segment.header.options.mss,
            window_scale: segment.header.options.window_scale,
            selective_ack: segment.header.options.sack_permitted,
            timestamp: segment.header.options.timestamp.map(|(value, _)| value),
        };
        if crowded {
            // As many requests wait as may: this one is answered and forgotten.
            if let Some(header) = self.cookie_answer(local, remote, request, now) {
                self.send_segment(local, remote, &header, now);
            }
            return;
        }
        let iss = self.first_sequence(local, remote, now);
        let config = self.tcp_config(remote.address);
        let mut connection = Connection::accept(config, local.port, remote.port, iss, &request);
        connection.set_timestamp_offset(self.stamp_offset(local, remote));
        let _ = self.keep_connection(listener, local, remote, connection);
    }

    /// Open the connection a SYN cookie stood for with the segment that brought
    /// it back.
    fn open_from_cookie(
        &mut self,
        listener: SocketId,
        local: Endpoint,
        remote: Endpoint,
        mut connection: Connection,
        segment: &tcp::Segment<'_>,
        now: Millis,
    ) {
        let full = match self.sockets.get(&listener.0) {
            Some(Socket::Listen(waiting)) => waiting.ready.len() >= waiting.backlog,
            _ => true,
        };
        if full {
            // The peer sends its data again, and the cookie with it.
            self.counters.no_socket += 1;
            self.counters.tcp_backlog += 1;
            return;
        }
        let _ = connection.on_segment(now, segment);
        if !connection.state().is_synchronised() {
            return;
        }
        if let Some(id) = self.keep_connection(listener, local, remote, connection) {
            self.counters.delivered += 1;
            self.promote(id);
        }
    }

    /// Put a connection of `listener`'s in the table, charged to its job, which
    /// may be at its limit: then it is dropped, as with a full backlog.
    fn keep_connection(
        &mut self,
        listener: SocketId,
        local: Endpoint,
        remote: Endpoint,
        mut connection: Connection,
    ) -> Option<SocketId> {
        let Some(Socket::Listen(waiting)) = self.sockets.get(&listener.0) else {
            return None;
        };
        let (family, options, owner) = (waiting.family, waiting.options, waiting.owner);
        let heap = Charge::to(owner, boxed_footprint::<StreamSocket>()).ok();
        let Some(heap) = heap.filter(|_| connection.charge_to(owner).is_ok()) else {
            self.counters.no_socket += 1;
            self.counters.tcp_charge += 1;
            return None;
        };
        let id = self.install_stream(StreamSocket {
            family,
            local,
            remote,
            connection,
            options,
            error: None,
            read_shut: false,
            listener: Some(listener),
            closing: false,
            heap,
        });
        if let Some(Socket::Listen(waiting)) = self.sockets.get_mut(&listener.0) {
            waiting.pending.push(id);
        }
        self.counters.accepted += 1;
        Some(id)
    }

    /// Move a connection that finished its handshake onto its listener's
    /// queue, and take a failed one off.
    pub(crate) fn promote(&mut self, id: SocketId) {
        let Some(Socket::Stream(stream)) = self.sockets.get(&id.0) else {
            return;
        };
        let Some(listener) = stream.listener else {
            return;
        };
        let state = stream.connection.state();
        let ready = state.is_synchronised();
        let dead = state == State::Closed;
        if !ready && !dead {
            return;
        }
        if let Some(Socket::Listen(waiting)) = self.sockets.get_mut(&listener.0) {
            waiting.pending.retain(|held| *held != id);
            if ready && !dead {
                waiting.ready.push_back(id);
            }
        }
        if let Some(Socket::Stream(stream)) = self.sockets.get_mut(&id.0) {
            stream.listener = None;
            // A failed handshake never reaches accept, so no caller will
            // close it. Let reap release the socket and its memory charge.
            if dead {
                stream.closing = true;
            }
        }
    }

    /// Put a stream socket in the table.
    fn install_stream(&mut self, stream: StreamSocket) -> SocketId {
        self.install_socket(Socket::Stream(alloc::boxed::Box::new(stream)))
    }

    /// Answer a segment that belongs to no connection.
    ///
    /// RFC 9293 section 3.10.7.1: a segment carrying an acknowledgment is
    /// answered with a reset at that acknowledgment; one that does not is
    /// answered at sequence zero, acknowledging everything it carried.
    fn send_reset(
        &mut self,
        local: Endpoint,
        remote: Endpoint,
        segment: &tcp::Segment<'_>,
        now: Millis,
    ) {
        let carried = segment.header.sequence_len(segment.payload.len()) as u32;
        let (sequence, acknowledgment, flags) = if segment.header.flags.contains(Flags::ACK) {
            (segment.header.acknowledgment, 0, Flags::RST)
        } else {
            (
                0,
                segment.header.sequence.wrapping_add(carried),
                Flags::RST.union(Flags::ACK),
            )
        };
        let header = tcp::Header {
            source_port: local.port,
            destination_port: remote.port,
            sequence,
            acknowledgment,
            flags,
            window: 0,
            urgent_pointer: 0,
            options: tcp::Options::default(),
        };
        self.counters.resets_sent += 1;
        self.send_segment(local, remote, &header, now);
    }

    /// Send a segment that belongs to no connection and carries nothing.
    fn send_segment(
        &mut self,
        local: Endpoint,
        remote: Endpoint,
        header: &tcp::Header,
        now: Millis,
    ) {
        let pseudo = pseudo_of(local.address, remote.address);
        let mut packet = [0_u8; tcp::MAX_HEADER_LEN];
        let Ok(length) = header.emit(&[], pseudo, &mut packet) else {
            return;
        };
        let _ = self.send_ip_with_options(
            local.address,
            remote.address,
            tcp::PROTOCOL,
            packet.get(..length).unwrap_or_default(),
            Options {
                hop_limit: self.config.hop_limit,
                udp_dont_fragment: true,
                ..Options::default()
            },
            now,
        );
    }

    /// What a connection to `remote` is built with: segments its link carries
    /// whole.
    pub(crate) fn tcp_config(&self, remote: IpAddress) -> ferrix_nettcp::Config {
        let mut config = self.config.tcp;
        let headers = tcp::MIN_HEADER_LEN
            + match remote {
                IpAddress::V4(_) => ipv4::MIN_HEADER_LEN,
                IpAddress::V6(_) => ipv6::HEADER_LEN,
            };
        if let Some(link) = self
            .routes
            .lookup(remote)
            .and_then(|hop| self.interface(hop.interface))
        {
            let room = (link.mtu as usize).saturating_sub(headers);
            config.segment_size = config
                .segment_size
                .min(u16::try_from(room).unwrap_or(u16::MAX));
        }
        config
    }

    /// The error a failed connection reports.
    pub(crate) fn stream_error(connection: &Connection) -> Option<Error> {
        connection.failure().map(|failure| match failure {
            ferrix_nettcp::Failure::Refused => Error::Refused,
            ferrix_nettcp::Failure::TimedOut => Error::TimedOut,
            ferrix_nettcp::Failure::Reset | ferrix_nettcp::Failure::Protocol => Error::Reset,
        })
    }
}

/// Throw away what arrives on a connection whose reader has gone.
///
/// The bytes have to be taken out rather than left: leaving them shuts the
/// receive window, and a peer with a shut window stops sending and waits for a
/// program that is never going to read.
fn discard_if_shut(stream: &mut StreamSocket) {
    if !stream.read_shut {
        return;
    }
    let mut sink = [0_u8; 1024];
    while stream.connection.read(&mut sink) > 0 {}
}

/// Reset a connection its program has closed when bytes still arrive on it.
///
/// Nobody is left to read them. Kept, they shut the receive window, and the
/// peer's writes wait for a reader that has gone until they time out; taken
/// and thrown away, the peer believes a program saw them. A host that has
/// closed says the bytes were lost, with a reset (RFC 9293 section 3.6.1), as
/// [`Stack::close`] already does for the bytes that were unread at the close.
fn reset_if_let_go(stream: &mut StreamSocket) {
    if stream.closing && stream.connection.receive_queued() > 0 {
        stream.connection.abort();
    }
}

/// The connection of `table` between those two endpoints.
pub(crate) fn find_stream(
    table: &alloc::collections::BTreeMap<u32, Socket>,
    local: Endpoint,
    remote: Endpoint,
) -> Option<u32> {
    table.iter().find_map(|(id, socket)| {
        let Socket::Stream(stream) = socket else {
            return None;
        };
        let matches = stream.local.port == local.port
            && stream.remote.port == remote.port
            && stream.remote.address == remote.address
            && (stream.local.address == local.address || stream.local.address.is_unspecified());
        matches.then_some(*id)
    })
}
