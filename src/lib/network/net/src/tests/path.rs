//! Packets that must arrive whole: what goes out marked so, and what happens
//! when a router says one did not fit.

use alloc::vec::Vec;

use ferrix_netwire::checksum::Pseudo;
use ferrix_netwire::ethernet::{self, ethertype};
use ferrix_netwire::{icmpv4, icmpv6, ipv4, ipv6, tcp};

use crate::addr::{Endpoint, IpAddress, Ipv4};
use crate::socket::{Family, SocketId};
use crate::stack::{Outgoing, Stack};
use crate::tests::harness::{Host, ONE, ONE_V6, TWO, TWO_V6, Wire, at, at_v6};

/// A connection from the first host to the second, open, and both its ends.
fn connected(v6: bool) -> (Wire, SocketId, SocketId) {
    let mut wire = Wire::new();
    let (family, listen, to) = if v6 {
        (Family::V6, at_v6(TWO_V6, 80), at_v6(TWO_V6, 80))
    } else {
        (Family::V4, at(TWO, 80), at(TWO, 80))
    };
    let server = wire.two.open_tcp(family);
    wire.two.bind(server, listen).unwrap();
    wire.two.listen(server, 4).unwrap();
    let client = wire.one.open_tcp(family);
    let _ = wire.one.connect(client, to, wire.now);
    wire.settle();
    let accepted = wire.two.accept(server).unwrap();
    (wire, client, accepted)
}

/// Everything a host wants to send now.
fn sent(stack: &mut Stack, now: u64) -> Vec<Outgoing> {
    core::iter::from_fn(|| stack.poll_transmit(now)).collect()
}

/// The largest TCP segment, header and all, in `frames`.
fn largest(frames: &[Outgoing], headers: usize) -> usize {
    frames
        .iter()
        .map(|out| out.frame.len() - ethernet::HEADER_LEN - headers)
        .max()
        .unwrap()
}

/// The wire's interface, which is not the loopback one, and its address.
fn link_of(stack: &Stack) -> (u32, ethernet::Mac) {
    let link = stack
        .interfaces()
        .iter()
        .find(|link| link.hardware != [0; 6])
        .unwrap();
    (link.index, link.hardware)
}

/// `body` in an IP packet and a frame, taken in by `stack`.
fn arrive(stack: &mut Stack, kind: u16, header: &[u8], body: &[u8], now: u64) {
    let mut frame = Vec::from([0; ethernet::HEADER_LEN]);
    let (index, hardware) = link_of(stack);
    let _ = ethernet::Header {
        destination: hardware,
        source: [2, 9, 9, 9, 9, 9],
        vlan: None,
        ethertype: kind,
    }
    .emit(&mut frame)
    .unwrap();
    frame.extend_from_slice(header);
    frame.extend_from_slice(body);
    stack.receive(index, &frame, now);
}

#[test]
fn every_tcp_segment_is_to_arrive_whole_and_is_not_counted() {
    let (mut wire, client, _) = connected(false);
    let _ = wire.one.send(client, &[7; 9_000], None, wire.now).unwrap();
    let frames = sent(&mut wire.one, wire.now);
    assert!(frames.len() > 5);
    for out in &frames {
        let packet = ipv4::Header::parse(&out.frame[ethernet::HEADER_LEN..]).unwrap();
        assert!(packet.header.dont_fragment);
        assert_eq!(packet.header.identification, 0);
    }
    assert_eq!(largest(&frames, 20), 1_480);
}

#[test]
fn a_router_that_carries_less_is_believed_about_what_was_sent() {
    let (mut wire, client, accepted) = connected(false);
    let body: Vec<u8> = (0..9_000).map(|n| n as u8).collect();
    let _ = wire.one.send(client, &body, None, wire.now).unwrap();
    let frames = sent(&mut wire.one, wire.now);
    let quoted = &frames[0].frame[ethernet::HEADER_LEN..ethernet::HEADER_LEN + 28];
    let report = |stack: &mut Stack, quoted: &[u8], mtu: u16, now| {
        let [high, low] = mtu.to_be_bytes();
        let message = icmpv4::Header {
            kind: icmpv4::kind::DESTINATION_UNREACHABLE,
            code: icmpv4::FRAGMENTATION_NEEDED,
            rest: [0, 0, high, low],
        };
        let mut body = [0; 36];
        let len = message.emit(quoted, &mut body).unwrap();
        let mut header = [0; 20];
        // From a router on the way, which is neither end.
        let _ = ipv4::Header {
            dscp: 0,
            ecn: 0,
            identification: 9,
            dont_fragment: false,
            more_fragments: false,
            fragment_offset: 0,
            ttl: 60,
            protocol: ipv4::protocol::ICMP,
            source: [192, 0, 2, 1],
            destination: ONE.octets(),
        }
        .emit(&[], len, &mut header)
        .unwrap();
        arrive(stack, ethertype::IPV4, &header, &body[..len], now);
    };
    // One that quotes a number never sent changes nothing.
    let mut forged = quoted.to_vec();
    forged[24] ^= 0x40;
    report(&mut wire.one, &forged, 1_300, wire.now);
    assert!(sent(&mut wire.one, wire.now).is_empty());

    report(&mut wire.one, quoted, 1_300, wire.now);
    let again = sent(&mut wire.one, wire.now);
    assert_eq!(largest(&again, 20), 1_280);
    let (link, _) = link_of(&wire.two);
    for out in again {
        wire.two.receive(link, &out.frame, wire.now);
    }
    wire.settle();
    assert_eq!(wire.drain(Host::Two, accepted), body);
}

#[test]
fn the_same_over_ipv6() {
    let (mut wire, client, _) = connected(true);
    let _ = wire.one.send(client, &[7; 9_000], None, wire.now).unwrap();
    let frames = sent(&mut wire.one, wire.now);
    // Forty bytes of header, not twenty: the segment is smaller, and fits.
    assert_eq!(largest(&frames, 40), 1_460);
    let quoted = &frames[0].frame[ethernet::HEADER_LEN..];
    for (mtu, segment) in [(1_400_u32, 1_360), (600, 1_240)] {
        let mut body = mtu.to_be_bytes().to_vec();
        body.extend_from_slice(&quoted[..500]);
        let router = [0xFD, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 9, 9];
        let mut packet = [0; 520];
        let len = icmpv6::Message {
            kind: icmpv6::kind::PACKET_TOO_BIG,
            code: 0,
            body: &body,
        }
        .emit(router, ONE_V6.octets(), &mut packet)
        .unwrap();
        let mut header = [0; ipv6::HEADER_LEN];
        let _ = ipv6::Header {
            traffic_class: 0,
            flow_label: 0,
            next_header: icmpv6::PROTOCOL,
            hop_limit: 60,
            source: router,
            destination: ONE_V6.octets(),
        }
        .emit(len, &mut header)
        .unwrap();
        arrive(
            &mut wire.one,
            ethertype::IPV6,
            &header,
            &packet[..len],
            wire.now,
        );
        assert_eq!(largest(&sent(&mut wire.one, wire.now), 40), segment);
    }
}

#[test]
fn a_refused_connection_is_told_whole_and_uncounted() {
    let mut wire = Wire::new();
    let (link, _) = link_of(&wire.one);
    let client = wire.one.open_tcp(Family::V4);
    let _ = wire.one.connect(client, at(TWO, 81), wire.now);
    let mut resets = 0;
    for _ in 0..8 {
        for out in sent(&mut wire.one, wire.now) {
            wire.two.receive(link, &out.frame, wire.now);
        }
        for out in sent(&mut wire.two, wire.now) {
            if let Ok(packet) = ipv4::Header::parse(&out.frame[ethernet::HEADER_LEN..]) {
                let pseudo = Pseudo::V4 {
                    source: packet.header.source,
                    destination: packet.header.destination,
                };
                let segment = tcp::Header::parse(packet.payload, pseudo).unwrap();
                assert!(segment.header.flags.contains(tcp::Flags::RST));
                assert!(packet.header.dont_fragment && packet.header.identification == 0);
                resets += 1;
            }
            wire.one.receive(link, &out.frame, wire.now);
        }
    }
    assert_eq!(resets, 1);
}

#[test]
fn hosts_cannot_count_each_other_s_datagrams() {
    let mut stack = Stack::new(crate::stack::Config::default());
    // One under which the two do not share a counter.
    stack.seed(6);
    let (one, two) = (Ipv4::new([10, 0, 0, 1]), Ipv4::new([10, 0, 0, 7]));
    let first = stack.next_identification(one);
    for _ in 0..100 {
        let _ = stack.next_identification(two);
    }
    assert_eq!(stack.next_identification(one), first.wrapping_add(1));
    let _ = Endpoint::new(IpAddress::V4(one), 0);
}
