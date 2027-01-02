//! What a stranger on another network can do with packets nobody asked for.

use alloc::vec;

use ferrix_netwire::checksum::Pseudo;
use ferrix_netwire::ethernet::{self, ethertype};
use ferrix_netwire::{icmpv4, icmpv6, ipv4, ipv6, ndp, tcp, udp};

use crate::addr::{IpAddress, Ipv4, Ipv6};
use crate::rand::Random;
use crate::tests::flood::{arrive, header, link_of};
use crate::tests::harness::{Host, ONE_V6, TWO, TWO_V6, Wire, at_v6};

/// The stranger's hardware address, which is the router's.
const ROUTER: ethernet::Mac = [2, 9, 9, 9, 9, 9];

/// Put `packet` in front of the second host.
fn deliver(wire: &mut Wire, kind: u16, packet: &[u8]) {
    let (index, hardware) = link_of(&wire.two);
    let mut frame = vec![0; ethernet::HEADER_LEN + packet.len()];
    let _ = ethernet::Header {
        destination: hardware,
        source: ROUTER,
        vlan: None,
        ethertype: kind,
    }
    .emit(&mut frame)
    .unwrap();
    frame[ethernet::HEADER_LEN..].copy_from_slice(packet);
    wire.two.receive(index, &frame, wire.now);
}

/// A Neighbor Discovery message of `kind` to the second host.
fn discovery(wire: &mut Wire, kind: u8, target: Ipv6, option: u8, hops: u8) {
    let mut body = vec![0xE0, 0, 0, 0];
    body.extend_from_slice(&target.octets());
    body.extend_from_slice(&[option, 1]);
    body.extend_from_slice(&ROUTER);
    let mut message = vec![0; icmpv6::HEADER_LEN + body.len()];
    let _ = icmpv6::Message {
        kind,
        code: 0,
        body: &body,
    }
    .emit(ONE_V6.octets(), TWO_V6.octets(), &mut message)
    .unwrap();
    let mut packet = vec![0; ipv6::HEADER_LEN + message.len()];
    let _ = ipv6::Header {
        traffic_class: 0,
        flow_label: 0,
        next_header: icmpv6::PROTOCOL,
        hop_limit: hops,
        source: ONE_V6.octets(),
        destination: TWO_V6.octets(),
    }
    .emit(message.len(), &mut packet)
    .unwrap();
    packet[ipv6::HEADER_LEN..].copy_from_slice(&message);
    deliver(wire, ethertype::IPV6, &packet);
}

/// An IPv4 packet of `protocol` from `source` to the second host.
fn packet_v4(wire: &mut Wire, source: [u8; 4], protocol: u8, payload: &[u8]) {
    let mut packet = vec![0; 20 + payload.len()];
    let _ = ipv4::Header {
        dscp: 0,
        ecn: 0,
        identification: 0,
        dont_fragment: true,
        more_fragments: false,
        fragment_offset: 0,
        ttl: 60,
        protocol,
        source,
        destination: TWO.octets(),
    }
    .emit(&[], payload.len(), &mut packet)
    .unwrap();
    packet[20..].copy_from_slice(payload);
    deliver(wire, ethertype::IPV4, &packet);
}

/// A datagram for a port nobody has.
fn unwanted(wire: &mut Wire, source: [u8; 4]) {
    let pseudo = Pseudo::V4 {
        source,
        destination: TWO.octets(),
    };
    let mut datagram = [0; 12];
    let _ = udp::Header {
        source_port: 53,
        destination_port: 9_999,
    }
    .emit(b"evil", pseudo, &mut datagram)
    .unwrap();
    packet_v4(wire, source, udp::PROTOCOL, &datagram);
}

/// An echo request.
fn ping(wire: &mut Wire, source: [u8; 4]) {
    let mut message = [0; icmpv4::HEADER_LEN + 4];
    let _ = icmpv4::Header {
        kind: icmpv4::kind::ECHO_REQUEST,
        code: 0,
        rest: [0; 4],
    }
    .emit(b"ping", &mut message)
    .unwrap();
    packet_v4(wire, source, ipv4::protocol::ICMP, &message);
}

/// How many frames the second host has to send.
fn answers(wire: &mut Wire) -> usize {
    core::iter::from_fn(|| wire.two.poll_transmit(wire.now)).count()
}

/// Where the second host believes the first is.
fn believed(wire: &Wire) -> Option<ethernet::Mac> {
    wire.two
        .neighbors
        .entries()
        .iter()
        .find(|entry| entry.address == IpAddress::V6(ONE_V6))
        .and_then(|entry| entry.mac)
}

#[test]
fn neighbor_discovery_from_past_a_router_is_not_believed() {
    let cases = [
        (
            icmpv6::kind::NEIGHBOR_ADVERTISEMENT,
            ONE_V6,
            ndp::option_kind::TARGET_LINK_LAYER,
        ),
        (
            icmpv6::kind::NEIGHBOR_SOLICITATION,
            TWO_V6,
            ndp::option_kind::SOURCE_LINK_LAYER,
        ),
    ];
    for (kind, target, option) in cases {
        let mut wire = Wire::new();
        let socket = wire.one.open_udp(crate::Family::V6);
        let _ = wire
            .one
            .send(socket, b"hello", Some(at_v6(TWO_V6, 7)), wire.now);
        wire.exchange();
        let known = believed(&wire);
        assert!(known.is_some_and(|mac| mac != ROUTER));
        for hops in [0, 1, 64, 254] {
            discovery(&mut wire, kind, target, option, hops);
            assert_eq!(believed(&wire), known, "{kind} with {hops} hops left");
        }
        assert_eq!(answers(&mut wire), 0);
        // From the link itself, as both are sent.
        discovery(&mut wire, kind, target, option, 255);
        assert_eq!(believed(&wire), Some(ROUTER));
    }
}

/// A host the second one has met, so that an answer to it is a frame at once.
fn met(wire: &mut Wire, source: [u8; 4]) {
    let (index, _) = link_of(&wire.two);
    wire.two
        .neighbors
        .set_permanent(index, IpAddress::V4(Ipv4::new(source)), ROUTER);
}

#[test]
fn a_host_is_sent_only_so_many_answers_it_may_not_have_asked_for() {
    let (victim, other) = ([10, 0, 0, 77], [10, 0, 0, 78]);
    let stray = |wire: &mut Wire, source| {
        arrive(wire, source, &header(5_000, 9, 9, tcp::Flags::ACK), &[]);
    };
    // How each answer is asked for, and the most of them in a second.
    type Ask = dyn Fn(&mut Wire, [u8; 4]);
    let kinds: [(&Ask, usize); 3] = [(&stray, 201), (&unwanted, 101), (&ping, 1_001)];
    for (ask, most) in kinds {
        let mut wire = Wire::new();
        wire.two.seed_secret(&[5; 32]);
        wire.now = 1_000_000;
        met(&mut wire, victim);
        met(&mut wire, other);
        for _ in 0..5_000 {
            ask(&mut wire, victim);
        }
        let sent = answers(&mut wire);
        assert!(sent <= most, "{sent} at once, {most} at most");
        assert!(sent >= most / 5, "{sent} at once is hardly an answer");
        // Nobody else pays for it, and it does not last.
        ask(&mut wire, other);
        assert_eq!(answers(&mut wire), 1);
        wire.now += 1_000;
        ask(&mut wire, victim);
        assert_eq!(answers(&mut wire), 1);
    }
}

#[test]
fn a_host_may_ask_itself_as_often_as_it_likes() {
    let mut wire = Wire::new();
    let server = at_v6(Ipv6::LOOPBACK, 9);
    let mut refused = 0;
    for _ in 0..1_000 {
        let client = wire.host(Host::Two).open_tcp(crate::Family::V6);
        let _ = wire.two.connect(client, server, wire.now);
        while wire.two.poll_transmit(wire.now).is_some() {}
        refused += usize::from(wire.two.readiness(client).error);
        wire.two.close(client);
    }
    assert_eq!(refused, 1_000);
}

#[test]
fn what_the_generator_put_out_does_not_give_what_comes_next() {
    /// The state `SplitMix64` had after it put out `z`, worked back from it.
    fn state_after(mut z: u64) -> u64 {
        let unshift = |mut z: u64, by: u32| {
            let whole = z;
            for _ in 0..64 / by {
                z = whole ^ (z >> by);
            }
            z
        };
        z = unshift(z, 31).wrapping_mul(0x3196_42B2_D24D_8EC3);
        z = unshift(z, 27).wrapping_mul(0x96DE_1B17_3F11_9089);
        unshift(z, 30)
    }
    /// What `SplitMix64` puts out from `state`.
    fn put_out(state: u64) -> u64 {
        let mut z = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    assert_eq!(
        put_out(state_after(put_out(7))),
        put_out(7_u64.wrapping_add(0x9E37_79B9_7F4A_7C15)),
        "the way back is right"
    );
    let mut random = Random::new(7);
    for _ in 0..100 {
        let seen = random.next_u64();
        assert_ne!(random.next_u64(), put_out(state_after(seen)));
    }
}
