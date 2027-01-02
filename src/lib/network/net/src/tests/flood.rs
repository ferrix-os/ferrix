//! More connection requests than there is room for, most of which nobody
//! means to complete.

use alloc::vec::Vec;

use ferrix_netwire::checksum::Pseudo;
use ferrix_netwire::ethernet::{self, ethertype};
use ferrix_netwire::{ipv4, tcp};

use crate::addr::{Endpoint, IpAddress, Ipv4};
use crate::socket::{Family, Socket, SocketId};
use crate::stack::Stack;
use crate::tests::harness::{Host, TWO, Wire, at};

/// The wire's interface on `stack`.
pub(crate) fn link_of(stack: &Stack) -> (u32, ethernet::Mac) {
    let link = stack
        .interfaces()
        .iter()
        .find(|link| link.hardware != [0; 6])
        .unwrap();
    (link.index, link.hardware)
}

/// Put a segment from `source` on the wire to the second host.
pub(crate) fn arrive(wire: &mut Wire, source: [u8; 4], header: &tcp::Header, payload: &[u8]) {
    let (index, hardware) = link_of(&wire.two);
    let pseudo = Pseudo::V4 {
        source,
        destination: TWO.octets(),
    };
    let mut segment = [0; 1_500];
    let len = header.emit(payload, pseudo, &mut segment).unwrap();
    let mut frame = [0; 1_600];
    let _ = ethernet::Header {
        destination: hardware,
        source: [2, 9, 9, 9, 9, 9],
        vlan: None,
        ethertype: ethertype::IPV4,
    }
    .emit(&mut frame)
    .unwrap();
    let packet = &mut frame[ethernet::HEADER_LEN..];
    let _ = ipv4::Header {
        dscp: 0,
        ecn: 0,
        identification: 0,
        dont_fragment: true,
        more_fragments: false,
        fragment_offset: 0,
        ttl: 60,
        protocol: tcp::PROTOCOL,
        source,
        destination: TWO.octets(),
    }
    .emit(&[], len, packet)
    .unwrap();
    packet[20..20 + len].copy_from_slice(&segment[..len]);
    let end = ethernet::HEADER_LEN + 20 + len;
    wire.two.receive(index, &frame[..end], wire.now);
}

pub(crate) fn header(
    port: u16,
    sequence: u32,
    acknowledgment: u32,
    flags: tcp::Flags,
) -> tcp::Header {
    tcp::Header {
        source_port: port,
        destination_port: 80,
        sequence,
        acknowledgment,
        flags,
        window: 5_000,
        urgent_pointer: 0,
        options: tcp::Options::default(),
    }
}

/// A listener on the second host with room for `backlog`, and `requests`
/// requests from addresses that will never answer.
fn flooded(backlog: usize, requests: u16) -> (Wire, SocketId) {
    let mut wire = Wire::new();
    wire.two.seed_secret(&core::array::from_fn(|n| n as u8 * 7));
    wire.now = 1_000_000;
    let server = wire.two.open_tcp(Family::V4);
    wire.two.bind(server, at(TWO, 80)).unwrap();
    wire.two.listen(server, backlog).unwrap();
    for n in 0..requests {
        let [high, low] = n.to_be_bytes();
        let request = header(1_024 + n, u32::from(n), 0, tcp::Flags::SYN);
        arrive(&mut wire, [10, 0, 1 + high, low], &request, &[]);
    }
    (wire, server)
}

/// The answer to `request` from `source`, whose address the second host knows.
fn ask(wire: &mut Wire, source: [u8; 4], request: &tcp::Header) -> tcp::Header {
    arrive(wire, source, request, &[]);
    let frames: Vec<_> = core::iter::from_fn(|| wire.two.poll_transmit(wire.now)).collect();
    frames
        .iter()
        .rev()
        .find_map(|out| {
            let packet = ipv4::Header::parse(out.frame.get(ethernet::HEADER_LEN..)?).ok()?;
            let pseudo = Pseudo::V4 {
                source: packet.header.source,
                destination: packet.header.destination,
            };
            let segment = tcp::Header::parse(packet.payload, pseudo).ok()?;
            (segment.header.destination_port == request.source_port).then_some(segment.header)
        })
        .unwrap()
}

/// A visitor on the first host connects and both ends carry data.
fn visit(wire: &mut Wire, server: SocketId) -> SocketId {
    let client = wire.one.open_tcp(Family::V4);
    let _ = wire.one.connect(client, at(TWO, 80), wire.now);
    wire.exchange();
    let accepted = wire.two.accept(server).unwrap();
    let body: Vec<u8> = (0..40_000).map(|n| (n % 251) as u8).collect();
    let _ = wire.two.send(accepted, &body, None, wire.now).unwrap();
    let mut got = Vec::new();
    for _ in 0..20 {
        wire.exchange();
        got.extend(wire.drain(Host::One, client));
        wire.advance(40);
    }
    assert_eq!(got, body);
    accepted
}

#[test]
fn a_visitor_gets_in_through_a_flood_and_the_flood_takes_no_room() {
    let (mut wire, server) = flooded(8, 3_000);
    // The listener, and as many requests as it has room for.
    assert_eq!(wire.two.sockets.len(), 9);
    let counters = wire.two.counters();
    assert_eq!((counters.cookies_sent, counters.tcp_backlog), (2_992, 0));
    let accepted = visit(&mut wire, server);
    assert_eq!(wire.two.counters().cookies_taken, 1);
    let Some(Socket::Stream(stream)) = wire.two.socket(accepted) else {
        panic!("the visitor has no connection");
    };
    // Nothing was lost by it: the full segment, and both windows scaled.
    assert_eq!(stream.connection.segment_size(), 1_448);
}

#[test]
fn a_peer_without_timestamps_gets_in_with_what_a_cookie_can_carry() {
    let (mut wire, server) = flooded(1, 40);
    let source = [10, 0, 0, 1];
    let mut request = header(5_000, 77, 0, tcp::Flags::SYN);
    request.options.mss = Some(1_430);
    request.options.sack_permitted = true;
    request.options.window_scale = Some(9);
    // So that the second host knows where the first is.
    let _ = visit(&mut wire, server);
    let answer = ask(&mut wire, source, &request);
    assert_eq!(answer.acknowledgment, 78);
    assert!(!answer.options.sack_permitted);
    assert_eq!(
        (answer.options.window_scale, answer.options.timestamp),
        (None, None)
    );
    let reply = header(5_000, 78, answer.sequence.wrapping_add(1), tcp::Flags::ACK);
    // The acknowledgment and the first data in one: the bare one was lost.
    arrive(&mut wire, source, &reply, b"GET /");
    let accepted = wire.two.accept(server).unwrap();
    assert_eq!(wire.drain(Host::Two, accepted), b"GET /");
    let Some(Socket::Stream(stream)) = wire.two.socket(accepted) else {
        panic!("no connection");
    };
    assert_eq!(stream.connection.segment_size(), 1_400);
    assert_eq!(
        wire.two.remote_endpoint(accepted),
        Some(Endpoint::new(IpAddress::V4(Ipv4::new(source)), 5_000))
    );
}

#[test]
fn a_cookie_is_good_for_its_own_ends_and_for_a_while() {
    let (mut wire, server) = flooded(1, 40);
    let _ = visit(&mut wire, server);
    let source = [10, 0, 0, 1];
    let request = header(5_000, 77, 0, tcp::Flags::SYN);
    let answer = ask(&mut wire, source, &request);
    let good = answer.sequence.wrapping_add(1);
    let taken = |wire: &mut Wire, source, port, sequence, acknowledgment| {
        let reply = header(port, sequence, acknowledgment, tcp::Flags::ACK);
        arrive(wire, source, &reply, &[]);
        wire.two.accept(server).is_ok()
    };
    for bit in 0..32 {
        assert!(
            !taken(&mut wire, source, 5_000, 78, good ^ (1 << bit)),
            "bit {bit}"
        );
    }
    assert!(!taken(&mut wire, source, 5_001, 78, good), "another port");
    assert!(
        !taken(&mut wire, [10, 0, 0, 3], 5_000, 78, good),
        "another host"
    );
    assert!(
        !taken(&mut wire, source, 5_000, 79, good),
        "another request"
    );
    assert_eq!(wire.two.counters().cookies_refused, 35);
    // Still good at the end of the next tick, and not after it.
    let made = wire.now / 64_000;
    wire.now = (made + 2) * 64_000 - 1;
    wire.two.on_timer(wire.now);
    assert!(taken(&mut wire, source, 5_000, 78, good));
    let _ = ask(&mut wire, source, &header(6_000, 1, 0, tcp::Flags::SYN));
    let old = ask(&mut wire, source, &header(6_001, 1, 0, tcp::Flags::SYN));
    wire.now += 2 * 64_000;
    wire.two.on_timer(wire.now);
    for n in 0..4 {
        let _ = ask(&mut wire, source, &header(7_000 + n, 1, 0, tcp::Flags::SYN));
    }
    assert!(!taken(
        &mut wire,
        source,
        6_001,
        2,
        old.sequence.wrapping_add(1)
    ));
}

#[test]
fn without_a_flood_no_cookie_is_made_or_believed() {
    let (mut wire, server) = flooded(8, 0);
    let _ = visit(&mut wire, server);
    let counters = wire.two.counters();
    assert_eq!((counters.cookies_sent, counters.cookies_taken), (0, 0));
    let resets = counters.resets_sent;
    arrive(
        &mut wire,
        [10, 0, 0, 1],
        &header(5_000, 78, 9_999, tcp::Flags::ACK),
        &[],
    );
    let counters = wire.two.counters();
    assert_eq!(
        (counters.cookies_refused, counters.resets_sent),
        (0, resets + 1)
    );
}

#[test]
fn first_numbers_differ_between_ends_and_run_on_between_the_same() {
    let mut stack = Stack::new(crate::stack::Config::default());
    stack.seed_secret(&[9; 32]);
    let (here, there) = (at(TWO, 80), |port| at(Ipv4::new([10, 0, 0, 1]), port));
    let first = stack.first_sequence(here, there(1), 1_000);
    assert_eq!(
        stack.first_sequence(here, there(1), 1_004),
        first.advance(1_000)
    );
    let gap = stack
        .first_sequence(here, there(2), 1_000)
        .distance_from(first);
    assert!(gap > 1_000 && gap < u32::MAX - 1_000);
    let mut other = Stack::new(crate::stack::Config::default());
    other.seed_secret(&[10; 32]);
    assert_ne!(other.first_sequence(here, there(1), 1_000), first);
}
