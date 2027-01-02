//! TCP through the stack: connecting, accepting, carrying bytes, and closing.

use alloc::vec::Vec;

use ferrix_nettcp::State;

use crate::addr::{Endpoint, IpAddress, Ipv4};
use crate::socket::{Error, Family, Socket};
use crate::tests::harness::{Alone, Host, ONE, TWO, TWO_V6, Wire, at, at_v6};

/// A body whose every byte says where it is.
fn body(len: usize) -> Vec<u8> {
    (0..len).map(|index| (index % 251) as u8).collect()
}

/// The state a stream socket's connection is in.
fn state(stack: &crate::stack::Stack, id: crate::socket::SocketId) -> Option<State> {
    match stack.socket(id)? {
        Socket::Stream(stream) => Some(stream.connection.state()),
        _ => None,
    }
}

#[test]
fn a_connection_is_made_and_accepted_over_the_loopback() {
    let mut host = Alone::new();
    let listener = host.stack.open_tcp(Family::V4);
    host.stack
        .bind(listener, at(Ipv4::LOOPBACK, 8_080))
        .expect("bound");
    host.stack.listen(listener, 4).expect("listening");

    let client = host.stack.open_tcp(Family::V4);
    host.stack
        .connect(client, at(Ipv4::LOOPBACK, 8_080), host.now)
        .expect("a connect to a listening port");
    host.settle();

    assert_eq!(state(&host.stack, client), Some(State::Established));
    let server = host
        .stack
        .accept(listener)
        .expect("a connection is waiting");
    assert_eq!(state(&host.stack, server), Some(State::Established));
    assert_eq!(
        host.stack.remote_endpoint(server).map(|e| e.address),
        Some(IpAddress::V4(Ipv4::LOOPBACK))
    );
}

#[test]
fn bytes_cross_a_connection_in_both_directions() {
    let mut host = Alone::new();
    let listener = host.stack.open_tcp(Family::V4);
    host.stack
        .bind(listener, at(Ipv4::LOOPBACK, 8_081))
        .expect("bound");
    host.stack.listen(listener, 4).expect("listening");
    let client = host.stack.open_tcp(Family::V4);
    host.stack
        .connect(client, at(Ipv4::LOOPBACK, 8_081), host.now)
        .expect("connecting");
    host.settle();
    let server = host.stack.accept(listener).expect("accepted");

    let now = host.now;
    let _ = host
        .stack
        .send(client, b"question", None, now)
        .expect("sent");
    host.settle();
    assert_eq!(host.drain(server), b"question");

    let now = host.now;
    let _ = host.stack.send(server, b"answer", None, now).expect("sent");
    host.settle();
    assert_eq!(host.drain(client), b"answer");
}

#[test]
fn one_transmit_pass_keeps_different_stream_lengths_separate() {
    let mut wire = Wire::new();
    let listener = wire.two.open_tcp(Family::V4);
    wire.two.bind(listener, at(TWO, 80)).expect("bound");
    wire.two.listen(listener, 4).expect("listening");
    let mut pair = || {
        let client = wire.one.open_tcp(Family::V4);
        wire.one
            .connect(client, at(TWO, 80), wire.now)
            .expect("connect");
        wire.settle();
        (client, wire.two.accept(listener).expect("accept"))
    };
    let (a, first) = pair();
    let (b, second) = pair();
    let long = body(1400);
    for (x, y) in [
        (long.as_slice(), b"x".as_slice()),
        (b"y".as_slice(), long.as_slice()),
    ] {
        assert_eq!(wire.one.send(a, x, None, wire.now), Ok(x.len()));
        assert_eq!(wire.one.send(b, y, None, wire.now), Ok(y.len()));
        wire.settle();
        assert_eq!(wire.drain(Host::Two, first), x);
        assert_eq!(wire.drain(Host::Two, second), y);
    }
}

#[test]
fn a_connection_crosses_a_link_and_resolves_its_peer_first() {
    let mut wire = Wire::new();
    let listener = wire.two.open_tcp(Family::V4);
    wire.two.bind(listener, at(TWO, 80)).expect("bound");
    wire.two.listen(listener, 4).expect("listening");

    let client = wire.one.open_tcp(Family::V4);
    let now = wire.now;
    wire.one
        .connect(client, at(TWO, 80), now)
        .expect("connecting");
    wire.settle();

    assert_eq!(state(&wire.one, client), Some(State::Established));
    let server = wire.two.accept(listener).expect("accepted");
    assert_eq!(
        wire.two.remote_endpoint(server).map(|e| e.address),
        Some(IpAddress::V4(ONE))
    );
}

#[test]
fn a_body_larger_than_the_windows_arrives_in_order_over_a_link() {
    let mut wire = Wire::new();
    let listener = wire.two.open_tcp(Family::V4);
    wire.two.bind(listener, at(TWO, 81)).expect("bound");
    wire.two.listen(listener, 4).expect("listening");
    let client = wire.one.open_tcp(Family::V4);
    let now = wire.now;
    wire.one
        .connect(client, at(TWO, 81), now)
        .expect("connecting");
    wire.settle();
    let server = wire.two.accept(listener).expect("accepted");

    let sent = body(200_000);
    let mut offset = 0;
    let mut received = Vec::new();
    for _ in 0..4_000 {
        if offset < sent.len() {
            let now = wire.now;
            let rest = sent.get(offset..).unwrap_or_default();
            if let Ok(taken) = wire.one.send(client, rest, None, now) {
                offset += taken;
            }
        }
        wire.settle();
        received.extend(wire.drain(Host::Two, server));
        if offset == sent.len() && received.len() >= sent.len() {
            break;
        }
    }
    assert_eq!(received.len(), sent.len());
    assert_eq!(received, sent);
}

#[test]
fn a_connection_to_a_port_nobody_listens_on_is_refused() {
    let mut wire = Wire::new();
    let client = wire.one.open_tcp(Family::V4);
    let now = wire.now;
    wire.one
        .connect(client, at(TWO, 9_999), now)
        .expect("the address is routable");
    wire.settle();
    assert_eq!(state(&wire.one, client), Some(State::Closed));
    assert_eq!(wire.one.take_error(client), Some(Error::Refused));
    assert!(wire.two.counters().resets_sent >= 1);
}

#[test]
fn closing_one_end_is_seen_as_the_end_of_the_stream_at_the_other() {
    let mut host = Alone::new();
    let listener = host.stack.open_tcp(Family::V4);
    host.stack
        .bind(listener, at(Ipv4::LOOPBACK, 8_082))
        .expect("bound");
    host.stack.listen(listener, 4).expect("listening");
    let client = host.stack.open_tcp(Family::V4);
    host.stack
        .connect(client, at(Ipv4::LOOPBACK, 8_082), host.now)
        .expect("connecting");
    host.settle();
    let server = host.stack.accept(listener).expect("accepted");

    let now = host.now;
    let _ = host
        .stack
        .send(client, b"last words", None, now)
        .expect("sent");
    host.stack
        .shutdown(client, crate::socket::Shutdown::Write)
        .expect("a stream may be shut down");
    host.settle();

    assert_eq!(host.drain(server), b"last words");
    let mut out = [0_u8; 16];
    let end = host
        .stack
        .recv(server, &mut out, false)
        .expect("a clean end");
    assert_eq!(end.bytes, 0, "the end of a stream is a read of nothing");
}

#[test]
fn a_listener_takes_several_connections_and_hands_them_out_in_order() {
    let mut wire = Wire::new();
    let listener = wire.two.open_tcp(Family::V4);
    wire.two.bind(listener, at(TWO, 82)).expect("bound");
    wire.two.listen(listener, 8).expect("listening");

    let mut clients = Vec::new();
    for _ in 0..4 {
        let client = wire.one.open_tcp(Family::V4);
        let now = wire.now;
        wire.one
            .connect(client, at(TWO, 82), now)
            .expect("connecting");
        clients.push(client);
        wire.settle();
    }
    wire.settle();

    let mut accepted = Vec::new();
    while let Ok(server) = wire.two.accept(listener) {
        accepted.push(server);
    }
    assert_eq!(accepted.len(), 4);
    for server in &accepted {
        assert_eq!(state(&wire.two, *server), Some(State::Established));
    }
}

#[test]
fn an_accept_with_nobody_waiting_says_so_rather_than_failing() {
    let mut host = Alone::new();
    let listener = host.stack.open_tcp(Family::V4);
    host.stack
        .bind(listener, at(Ipv4::LOOPBACK, 8_083))
        .expect("bound");
    host.stack.listen(listener, 4).expect("listening");
    assert_eq!(host.stack.accept(listener), Err(Error::WouldBlock));
}

#[test]
fn a_connection_to_an_unroutable_address_fails_at_once() {
    let mut host = Alone::new();
    let client = host.stack.open_tcp(Family::V4);
    let answer = host
        .stack
        .connect(client, at(Ipv4::new([203, 0, 113, 1]), 80), host.now);
    assert_eq!(answer, Err(Error::Unreachable));
}

#[test]
fn a_listener_and_a_connection_may_share_a_port() {
    let mut wire = Wire::new();
    let listener = wire.two.open_tcp(Family::V4);
    wire.two.bind(listener, at(TWO, 83)).expect("bound");
    wire.two.listen(listener, 4).expect("listening");
    let first = wire.one.open_tcp(Family::V4);
    let second = wire.one.open_tcp(Family::V4);
    let now = wire.now;
    wire.one
        .connect(first, at(TWO, 83), now)
        .expect("connecting");
    wire.settle();
    let now = wire.now;
    wire.one
        .connect(second, at(TWO, 83), now)
        .expect("connecting");
    wire.settle();

    assert_eq!(state(&wire.one, first), Some(State::Established));
    assert_eq!(state(&wire.one, second), Some(State::Established));
    let one = wire.two.accept(listener).expect("the first");
    let two = wire.two.accept(listener).expect("the second");
    assert_ne!(one, two);
}

#[test]
fn a_send_on_a_socket_that_is_still_connecting_says_so() {
    let mut wire = Wire::new();
    let client = wire.one.open_tcp(Family::V4);
    let now = wire.now;
    wire.one
        .connect(client, at(TWO, 84), now)
        .expect("connecting");
    let answer = wire.one.send(client, b"too early", None, now);
    assert_eq!(answer, Err(Error::InProgress));
}

#[test]
fn a_wildcard_listener_answers_a_connection_to_any_of_this_hosts_addresses() {
    let mut wire = Wire::new();
    let listener = wire.two.open_tcp(Family::V4);
    wire.two
        .bind(
            listener,
            Endpoint::new(IpAddress::V4(Ipv4::UNSPECIFIED), 85),
        )
        .expect("the unspecified address may be bound");
    wire.two.listen(listener, 4).expect("listening");
    let client = wire.one.open_tcp(Family::V4);
    let now = wire.now;
    wire.one
        .connect(client, at(TWO, 85), now)
        .expect("connecting");
    wire.settle();
    assert_eq!(state(&wire.one, client), Some(State::Established));
    assert!(wire.two.accept(listener).is_ok());
}

#[test]
fn a_connection_that_both_ends_closed_is_forgotten_after_time_wait() {
    let mut wire = Wire::new();
    let listener = wire.two.open_tcp(Family::V4);
    wire.two.bind(listener, at(TWO, 86)).expect("bound");
    wire.two.listen(listener, 4).expect("listening");
    let client = wire.one.open_tcp(Family::V4);
    let now = wire.now;
    wire.one
        .connect(client, at(TWO, 86), now)
        .expect("connecting");
    wire.settle();
    let server = wire.two.accept(listener).expect("accepted");

    // Closing is exchanged without letting the clock move, so the wait that
    // follows is still ahead rather than already over.
    wire.one.close(client);
    wire.exchange();
    wire.two.close(server);
    wire.exchange();

    // One end waits out the segments that may still be in the network; the
    // other is done at once.
    assert_eq!(state(&wire.one, client), Some(State::TimeWait));
    wire.advance(ferrix_nettcp::conn::TIME_WAIT + 1);
    wire.exchange();
    assert!(
        wire.one.socket(client).is_none(),
        "a connection that finished should not still be in the table"
    );
}

#[test]
fn a_connection_carries_bytes_over_ipv6() {
    let mut wire = Wire::new();
    let listener = wire.two.open_tcp(Family::V6);
    wire.two
        .bind(listener, at_v6(TWO_V6, 90))
        .expect("the host owns that address");
    wire.two.listen(listener, 4).expect("listening");

    let client = wire.one.open_tcp(Family::V6);
    let now = wire.now;
    wire.one
        .connect(client, at_v6(TWO_V6, 90), now)
        .expect("connecting");
    wire.settle();
    assert_eq!(state(&wire.one, client), Some(State::Established));
    let server = wire.two.accept(listener).expect("accepted");

    let now = wire.now;
    let _ = wire.one.send(client, b"over six", None, now).expect("sent");
    wire.settle();
    assert_eq!(wire.drain(Host::Two, server), b"over six");
}

#[test]
fn the_host_that_started_the_connection_can_also_be_the_one_that_reads() {
    let mut wire = Wire::new();
    let listener = wire.two.open_tcp(Family::V4);
    wire.two.bind(listener, at(TWO, 87)).expect("bound");
    wire.two.listen(listener, 4).expect("listening");
    let client = wire.one.open_tcp(Family::V4);
    let now = wire.now;
    wire.one
        .connect(client, at(TWO, 87), now)
        .expect("connecting");
    wire.settle();
    let server = wire.two.accept(listener).expect("accepted");

    let now = wire.now;
    let _ = wire
        .two
        .send(server, b"greetings", None, now)
        .expect("sent");
    wire.settle();
    assert_eq!(wire.drain(Host::One, client), b"greetings");
}

#[test]
fn a_connection_waiting_out_its_time_rests_apart_and_still_answers() {
    let mut wire = Wire::new();
    let (client, server) = connected(&mut wire, 90);
    wire.one.close(client);
    wire.exchange();
    // The peer's close crosses; the answer to it is lost.
    wire.lose = alloc::vec![wire.frames + 1];
    wire.two.close(server);
    wire.exchange();

    assert!(
        !wire.one.sockets.contains_key(&client.0),
        "not among those every frame asks"
    );
    assert!(wire.one.resting.contains_key(&client.0));
    assert_eq!(wire.one.sockets().count(), 1, "still shown to /proc/net");
    assert_eq!(state(&wire.one, client), Some(State::TimeWait));
    let first_end = wire.one.rest_until.expect("its wait ends");

    // The peer sends its close again, is answered this time, and is done; the
    // wait has started over, as RFC 9293 section 3.10.7.4 asks.
    while wire.two.socket(server).is_some() && wire.now < first_end {
        let at = wire.two.poll_at().expect("a retransmission is due");
        wire.advance(at.saturating_sub(wire.now));
        wire.exchange();
    }
    assert!(
        wire.two.socket(server).is_none(),
        "the lost answer was repeated"
    );
    assert!(wire.now < first_end);
    assert!(wire.one.resting.contains_key(&client.0), "resting again");
    assert!(wire.one.rest_until > Some(first_end));

    wire.advance(ferrix_nettcp::conn::TIME_WAIT + 1);
    wire.exchange();
    assert!(wire.one.socket(client).is_none());
    assert!(wire.one.resting.is_empty());
    assert_eq!(wire.one.rest_until, None);
}

#[test]
fn each_resting_connection_ends_at_its_own_time() {
    let mut wire = Wire::new();
    let pairs = [91, 92, 93].map(|port| connected(&mut wire, port));
    let mut ends = Vec::new();
    for (client, server) in pairs {
        wire.one.close(client);
        wire.exchange();
        wire.two.close(server);
        wire.exchange();
        ends.push((client, wire.now + ferrix_nettcp::conn::TIME_WAIT));
        wire.advance(1_000);
        wire.exchange();
    }
    for (client, end) in ends {
        assert_eq!(wire.one.rest_until, Some(end));
        wire.advance(end - 1 - wire.now);
        assert!(wire.one.socket(client).is_some(), "not before its time");
        wire.advance(1);
        wire.exchange();
        assert!(wire.one.socket(client).is_none(), "and not after it");
    }
    assert!(wire.one.resting.is_empty());
}

/// A connection from host one to a listener on host two's `port`, accepted.
fn connected(wire: &mut Wire, port: u16) -> (crate::socket::SocketId, crate::socket::SocketId) {
    let listener = wire.two.open_tcp(Family::V4);
    wire.two.bind(listener, at(TWO, port)).expect("bound");
    wire.two.listen(listener, 4).expect("listening");
    let client = wire.one.open_tcp(Family::V4);
    let now = wire.now;
    wire.one
        .connect(client, at(TWO, port), now)
        .expect("connecting");
    wire.settle();
    let server = wire.two.accept(listener).expect("accepted");
    (client, server)
}

#[test]
fn a_connection_closed_with_bytes_unread_is_reset_at_its_peer() {
    let mut wire = Wire::new();
    let (client, server) = connected(&mut wire, 88);
    let now = wire.now;
    let _ = wire
        .one
        .send(client, b"never read", None, now)
        .expect("sent");
    wire.settle();

    wire.two.close(server);
    wire.settle();

    assert_eq!(state(&wire.one, client), Some(State::Closed));
    assert_eq!(
        wire.one.take_error(client),
        Some(Error::Reset),
        "bytes were lost, and the sender is told so"
    );
}

#[test]
fn bytes_that_arrive_after_a_close_are_answered_with_a_reset() {
    let mut wire = Wire::new();
    let (client, server) = connected(&mut wire, 89);

    // Nothing is unread, so this is the orderly close: the peer is told the
    // stream has ended and may still write.
    wire.two.close(server);
    wire.exchange();
    assert_eq!(state(&wire.one, client), Some(State::CloseWait));

    let now = wire.now;
    let _ = wire
        .one
        .send(client, b"to nobody", None, now)
        .expect("an end that was only told of the other's close may still write");
    wire.settle();

    assert_eq!(
        state(&wire.one, client),
        Some(State::Closed),
        "no program is left to read them: kept, they shut the window on a writer for good"
    );
    assert_eq!(wire.one.take_error(client), Some(Error::Reset));
}

/// Two sockets that both set `SO_REUSEADDR`, as tokio's listeners and a
/// service manager's do.
fn reusing(host: &mut Alone) -> [crate::socket::SocketId; 2] {
    [0, 1].map(|_| {
        let socket = host.stack.open_tcp(Family::V4);
        host.stack
            .socket_mut(socket)
            .expect("made")
            .options_mut()
            .reuse_address = true;
        socket
    })
}

#[test]
fn a_port_a_socket_listens_on_is_its_own_whatever_so_reuseaddr_says() {
    let mut host = Alone::new();
    let [first, second] = reusing(&mut host);
    host.stack
        .bind(first, at(Ipv4::UNSPECIFIED, 2_200))
        .expect("bound");
    host.stack.listen(first, 4).expect("listening");
    assert_eq!(
        host.stack.bind(second, at(Ipv4::UNSPECIFIED, 2_200)),
        Err(Error::AddressInUse),
        "the same wildcard"
    );
    assert_eq!(
        host.stack.bind(second, at(Ipv4::LOOPBACK, 2_200)),
        Err(Error::AddressInUse),
        "an address the wildcard covers"
    );
    host.stack
        .bind(second, at(Ipv4::LOOPBACK, 2_201))
        .expect("another port");
}

#[test]
fn of_two_sockets_bound_side_by_side_only_the_first_may_listen() {
    let mut host = Alone::new();
    let [first, second] = reusing(&mut host);
    host.stack
        .bind(first, at(Ipv4::UNSPECIFIED, 2_202))
        .expect("bound");
    host.stack
        .bind(second, at(Ipv4::UNSPECIFIED, 2_202))
        .expect("SO_REUSEADDR lets two sockets bind a port nobody listens on");
    host.stack.listen(first, 4).expect("listening");
    assert_eq!(host.stack.listen(second, 4), Err(Error::AddressInUse));
}

#[test]
fn a_port_is_free_again_once_its_listener_has_gone() {
    let mut host = Alone::new();
    let [first, second] = reusing(&mut host);
    host.stack
        .bind(first, at(Ipv4::UNSPECIFIED, 2_203))
        .expect("bound");
    host.stack.listen(first, 4).expect("listening");
    host.stack.close(first);
    host.stack
        .bind(second, at(Ipv4::UNSPECIFIED, 2_203))
        .expect("free again");
    host.stack
        .listen(second, 4)
        .expect("listening in its place");
}

#[test]
fn a_connection_to_the_unspecified_address_is_refused_by_the_loopback_at_once() {
    // A hosts file's `0.0.0.0 blocked.example` must fail the connect at
    // once, as on Linux, not after the SYN's retransmits out of the default
    // route: the clock does not move here.
    let mut wire = Wire::new();
    let client = wire.one.open_tcp(Family::V4);
    let now = wire.now;
    wire.one
        .connect(client, at(Ipv4::UNSPECIFIED, 443), now)
        .expect("the unspecified address means this host");
    wire.exchange();
    assert_eq!(state(&wire.one, client), Some(State::Closed));
    assert_eq!(wire.one.take_error(client), Some(Error::Refused));
    assert_eq!(
        wire.one.remote_endpoint(client),
        Some(at(Ipv4::LOOPBACK, 443))
    );
}

#[test]
fn a_connection_to_the_unspecified_address_reaches_a_loopback_listener() {
    let mut host = Alone::new();
    let listener = host.stack.open_tcp(Family::V4);
    host.stack
        .bind(listener, at(Ipv4::LOOPBACK, 8_090))
        .expect("bound");
    host.stack.listen(listener, 4).expect("listening");
    let client = host.stack.open_tcp(Family::V4);
    host.stack
        .connect(client, at(Ipv4::UNSPECIFIED, 8_090), host.now)
        .expect("a connect to 0.0.0.0");
    host.settle();
    assert_eq!(state(&host.stack, client), Some(State::Established));
    assert!(host.stack.accept(listener).is_ok());
}

#[test]
fn a_connection_to_the_ipv6_unspecified_address_is_refused_by_the_loopback_at_once() {
    let mut wire = Wire::new();
    let client = wire.one.open_tcp(Family::V6);
    let now = wire.now;
    wire.one
        .connect(client, at_v6(crate::addr::Ipv6::UNSPECIFIED, 443), now)
        .expect("`::` means this host");
    wire.exchange();
    assert_eq!(state(&wire.one, client), Some(State::Closed));
    assert_eq!(wire.one.take_error(client), Some(Error::Refused));
    assert_eq!(
        wire.one.remote_endpoint(client),
        Some(at_v6(crate::addr::Ipv6::LOOPBACK, 443))
    );
}

#[test]
fn a_bound_socket_s_connection_to_the_unspecified_address_goes_to_its_own_address_on_the_wire() {
    // Linux's __ip_route_output_key: daddr 0 becomes the bound saddr, not
    // 127.0.0.1. Linux then delivers it locally; this stack has no local
    // table yet, so the SYN leaves on eth0 (an ARP for its own address
    // first). This pins today's behaviour; the local table's backlog row
    // changes it.
    let mut wire = Wire::new();
    let client = wire.one.open_tcp(Family::V4);
    wire.one
        .bind(client, at(ONE, 0))
        .expect("the host owns that address");
    let now = wire.now;
    wire.one
        .connect(client, at(Ipv4::UNSPECIFIED, 444), now)
        .expect("0.0.0.0 means the bound address");
    assert_eq!(wire.one.remote_endpoint(client), Some(at(ONE, 444)));
    let frame = wire.one.poll_transmit(now).expect("a frame for the wire");
    assert!(!wire.one.is_loopback(frame.interface));
    assert_eq!(state(&wire.one, client), Some(State::SynSent));
}

#[test]
fn a_connection_in_its_handshake_is_neither_readable_nor_at_its_end() {
    // Linux's tcp_poll reports nothing for SYN_SENT and tcp_recvmsg waits:
    // a read of zero bytes there would be taken for the peer's end.
    let mut wire = Wire::new();
    let listener = wire.two.open_tcp(Family::V4);
    wire.two.bind(listener, at(TWO, 82)).expect("bound");
    wire.two.listen(listener, 4).expect("listening");
    let client = wire.one.open_tcp(Family::V4);
    let now = wire.now;
    wire.one
        .connect(client, at(TWO, 82), now)
        .expect("connecting");
    assert_eq!(state(&wire.one, client), Some(State::SynSent));
    let ready = wire.one.readiness(client);
    assert!(!ready.readable, "a connecting socket is not readable");
    assert!(!ready.hangup && !ready.error);
    let mut out = [0_u8; 16];
    assert_eq!(
        wire.one.recv(client, &mut out, false).map(|got| got.bytes),
        Err(Error::WouldBlock),
        "a read while connecting waits, it is not the end"
    );
    wire.settle();
    assert_eq!(state(&wire.one, client), Some(State::Established));
    assert!(!wire.one.readiness(client).readable);
    let server = wire.two.accept(listener).expect("accepted");
    let now = wire.now;
    let sent = wire.two.send(server, b"hello", None, now);
    assert_eq!(sent, Ok(5));
    wire.settle();
    assert!(wire.one.readiness(client).readable);
    assert_eq!(
        wire.one.recv(client, &mut out, false).map(|got| got.bytes),
        Ok(5)
    );
}

#[test]
fn a_refused_connection_is_an_error_not_an_end() {
    let mut wire = Wire::new();
    let client = wire.one.open_tcp(Family::V4);
    let now = wire.now;
    wire.one
        .connect(client, at(TWO, 83), now)
        .expect("connecting");
    wire.settle();
    assert_eq!(state(&wire.one, client), Some(State::Closed));
    assert!(wire.one.readiness(client).error);
    let mut out = [0_u8; 16];
    assert_eq!(
        wire.one.recv(client, &mut out, false).map(|got| got.bytes),
        Err(Error::Refused)
    );
}

#[test]
fn cancelled_handshakes_release_their_sockets() {
    let mut wire = Wire::new();
    let local = at(TWO, 8085);
    let listener = wire.two.open_tcp(Family::V4);
    wire.two.bind(listener, local).expect("bound");
    wire.two.listen(listener, 1).expect("listening");

    // Populate both neighbour caches and keep one accepted stream alive.
    let client = wire.one.open_tcp(Family::V4);
    wire.one.connect(client, local, wire.now).expect("first");
    wire.exchange();
    let served = wire.two.accept(listener).expect("accepted");
    let baseline = wire.two.sockets().count();
    for attempt in 1..=32 {
        // Lose the first reply. The client cancels before the retry arrives.
        let waiting = wire.one.open_tcp(Family::V4);
        wire.lose.push(wire.frames + 1);
        wire.one
            .connect(waiting, local, wire.now)
            .expect("connecting");
        wire.exchange();
        let Some(Socket::Listen(queue)) = wire.two.socket(listener) else {
            panic!("lost listener");
        };
        assert_eq!(queue.pending.len(), 1);
        wire.one.close(waiting);
        // Normally the retry meets a reset. On the last attempt the link
        // goes away altogether, so the server has to time out.
        if attempt == 32 {
            wire.lose.extend(wire.frames..wire.frames + 32);
        }
        wire.settle();
        wire.lose.clear();
        assert_eq!(wire.two.accept(listener), Err(Error::WouldBlock));
    }
    assert_eq!(state(&wire.two, served), Some(State::Established));
    assert_eq!(wire.two.sockets().count(), baseline);
}

/// Keep one real conversation open while a one-place listener is at
/// capacity. Only the two in-memory stacks and their virtual clock run.
fn listener_pressure(pending: bool) {
    let mut wire = Wire::new();
    let local = at(TWO, 8085);
    let listener = wire.two.open_tcp(Family::V4);
    wire.two.bind(listener, local).expect("bound");
    wire.two.listen(listener, 1).expect("listening");

    let existing = wire.one.open_tcp(Family::V4);
    wire.one.connect(existing, local, wire.now).expect("first");
    wire.exchange();
    let served = wire.two.accept(listener).expect("first accepted");

    let waiting = wire.one.open_tcp(Family::V4);
    if pending {
        // Simulate one lost reply on the test wire. The first client
        // has already populated both neighbour caches.
        wire.lose.push(wire.frames + 1);
    }
    wire.one.connect(waiting, local, wire.now).expect("second");
    wire.exchange();
    let Some(Socket::Listen(queue)) = wire.two.socket(listener) else {
        panic!("lost listener");
    };
    assert_eq!(queue.pending.len(), usize::from(pending));
    assert_eq!(queue.ready.len(), usize::from(!pending));

    let sockets = wire.two.sockets.len();
    let drops = wire.two.counters().no_socket;
    let newcomer = wire.one.open_tcp(Family::V4);
    wire.one.connect(newcomer, local, wire.now).expect("third");
    wire.exchange();
    if pending {
        // Requests that wait take up the room, so this one is answered with a
        // cookie, and is a connection once that comes back.
        assert_eq!(wire.two.counters().no_socket, drops);
        assert_eq!(wire.two.counters().cookies_taken, 1);
        assert_eq!(wire.two.sockets.len(), sockets + 1);
        assert_eq!(state(&wire.one, newcomer), Some(State::Established));
    } else {
        // The program has not taken the connection it has: come back later.
        assert_eq!(wire.two.counters().no_socket, drops + 1);
        assert_eq!(wire.two.sockets.len(), sockets);
    }

    // Bytes on the established connection still cross before the clock moves.
    assert_eq!(
        wire.one.send(existing, b"still served", None, wire.now),
        Ok(12)
    );
    wire.exchange();
    assert_eq!(wire.drain(Host::Two, served), b"still served");

    // Return to normal delivery. Check the existing queue and fresh admissions.
    let mut admitted = 0;
    for _ in 0..200 {
        if let Ok(id) = wire.two.accept(listener) {
            assert_eq!(state(&wire.two, id), Some(State::Established));
            admitted += 1;
            if admitted == 2 {
                break;
            }
        }
        wire.advance(100);
        wire.exchange();
    }
    assert_eq!(admitted, 2, "both clients finish after capacity returns");
    assert_eq!(state(&wire.one, waiting), Some(State::Established));
    assert_eq!(state(&wire.one, newcomer), Some(State::Established));
    let fresh = wire.one.open_tcp(Family::V4);
    wire.one.connect(fresh, local, wire.now).expect("fresh");
    wire.exchange();
    let recovered = wire.two.accept(listener).expect("listener recovered");
    assert_eq!(state(&wire.two, recovered), Some(State::Established));
    assert_eq!(state(&wire.one, fresh), Some(State::Established));
}

#[test]
fn pending_queue_pressure_preserves_established_service_and_recovers() {
    listener_pressure(true);
}

#[test]
fn ready_queue_pressure_preserves_established_service_and_recovers() {
    listener_pressure(false);
}

/// A connection from `port` of host one, which host two closed first and so
/// waits out: that one, on host two.
fn waited_out(wire: &mut Wire, listener: crate::socket::SocketId, port: u16, bytes: usize) -> u32 {
    let server = opened_from(wire, listener, port).expect("accepted");
    let (mut left, mut came) = (bytes, 0);
    while came < bytes {
        let now = wire.now;
        let taken = wire
            .two
            .send(server.1, &alloc::vec![7; left], None, now)
            .unwrap_or(0);
        left -= taken;
        wire.exchange();
        came += wire.drain(Host::One, server.0).len();
    }
    wire.exchange();
    wire.two.close(server.1);
    wire.exchange();
    wire.one.close(server.0);
    wire.exchange();
    assert!(wire.one.socket(server.0).is_none(), "the client is done");
    assert!(
        wire.two.resting.contains_key(&server.1.0),
        "the server waits"
    );
    server.1.0
}

/// A connection from `port` of host one to `listener`: both ends, if it opens
/// with no wait.
fn opened_from(
    wire: &mut Wire,
    listener: crate::socket::SocketId,
    port: u16,
) -> Option<(crate::socket::SocketId, crate::socket::SocketId)> {
    let client = wire.one.open_tcp(Family::V4);
    wire.one.bind(client, at(ONE, port)).expect("bound");
    let now = wire.now;
    wire.one
        .connect(client, at(TWO, 94), now)
        .expect("connecting");
    wire.exchange();
    wire.two
        .accept(listener)
        .ok()
        .map(|server| (client, server))
}

fn listening(wire: &mut Wire) -> crate::socket::SocketId {
    let listener = wire.two.open_tcp(Family::V4);
    wire.two.bind(listener, at(TWO, 94)).expect("bound");
    wire.two.listen(listener, 4).expect("listening");
    listener
}

#[test]
fn a_client_that_comes_back_from_the_same_port_need_not_wait() {
    let mut wire = Wire::new();
    let listener = listening(&mut wire);
    for _ in 0..3 {
        let old = waited_out(&mut wire, listener, 4_000, 5);
        wire.advance(20);
        let (client, server) =
            opened_from(&mut wire, listener, 4_000).expect("opened at once, with no timeout");
        assert!(
            wire.two.socket(crate::socket::SocketId(old)).is_none(),
            "the old one gave way"
        );
        let now = wire.now;
        let _ = wire.one.send(client, b"again", None, now).expect("sent");
        wire.exchange();
        assert_eq!(wire.drain(Host::Two, server), b"again");
        wire.two.close(server);
        wire.exchange();
        wire.one.close(client);
        wire.exchange();
        wire.advance(20);
    }
}

#[test]
fn a_new_connection_begins_past_one_that_outran_the_clock() {
    const SENT: u32 = 400_000;
    let mut wire = Wire::new();
    let listener = listening(&mut wire);
    let (local, remote) = (at(TWO, 94), at(ONE, 4_001));
    let began = wire.two.first_sequence(local, remote, wire.now);
    let _ = waited_out(&mut wire, listener, 4_001, SENT as usize);
    // Its request, its bytes, its end.
    let end = began.advance(SENT + 2);
    wire.advance(20);
    let clock = wire.two.first_sequence(local, remote, wire.now);
    assert!(clock.precedes(end), "it outran the clock");

    let client = wire.one.open_tcp(Family::V4);
    wire.one.bind(client, remote).expect("bound");
    wire.one
        .connect(client, local, wire.now)
        .expect("connecting");
    let request = wire.one.poll_transmit(wire.now).expect("a request").frame;
    wire.two.receive(2, &request, wire.now);
    let answer = wire.two.poll_transmit(wire.now).expect("an answer").frame;
    // Past an Ethernet and an IPv4 header, and the two ports.
    let sequence = u32::from_be_bytes(answer[38..42].try_into().expect("four bytes"));
    assert_eq!(answer[47] & 0x12, 0x12, "it accepts");
    assert!(
        end.precedes(ferrix_nettcp::SeqNumber(sequence)),
        "no byte of the new one is taken for the old one's"
    );
}

#[test]
fn what_no_program_holds_is_bounded_whatever_the_clients_do() {
    const MOST: usize = 8;
    let mut wire = Wire::new();
    wire.two.config.most_resting = MOST;
    wire.two.config.most_closing = MOST;
    let listener = listening(&mut wire);

    // Clients that close: the longest wait gives way.
    let mut waited = Vec::new();
    for port in 5_000..5_040 {
        waited.push(waited_out(&mut wire, listener, port, 5));
        wire.advance(1);
        assert!(wire.two.resting.len() <= MOST);
    }
    let held: Vec<u32> = wire.two.resting.keys().copied().collect();
    assert_eq!(held, waited[40 - MOST..], "the newest wait on");

    // Clients that never do: the first is reset.
    let mut clients = Vec::new();
    for port in 6_000..6_040 {
        let (client, server) = opened_from(&mut wire, listener, port).expect("accepted");
        wire.two.close(server);
        wire.exchange();
        clients.push(client);
        let streams = |socket: &Socket| matches!(socket, Socket::Stream(_));
        assert!(
            wire.two
                .sockets
                .iter()
                .filter(|(_, held)| streams(held))
                .count()
                <= MOST
        );
    }
    assert_eq!(
        wire.one.take_error(clients[0]),
        Some(Error::Reset),
        "and told so"
    );
    assert_eq!(state(&wire.one, clients[39]), Some(State::CloseWait));
}
