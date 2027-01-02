//! The IPv6 address `netd` follows and the steering of IPv6
//! (`docs/microkernel/NATIVE-SERVICES-NET.md` §3, §5.4: NET.1-NET.3, NET.7), over the
//! messages Oracle's cloud and systemd-networkd exchanged on 2026-12-25, their addresses
//! replaced.

extern crate std;

use std::vec::Vec;

use ferrix_netwire::checksum::Pseudo;
use ferrix_netwire::{ethernet, icmpv6, ipv6, udp};

use crate::Mac;
use crate::dhcp;
use crate::six::{Address, Follower, Known};
use crate::steer::{Declared, Dropped, FromWire, Held, Refused, Steering};

pub(crate) const WIRE: Mac = [0x02, 0, 0x17, 1, 2, 3];
const ROUTER_MAC: Mac = [0, 0, 0x17, 4, 5, 6];
const OURS: Address = [0x20, 1, 0xD, 0xB8, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0x91];
const PEER: Address = [0x20, 1, 0xD, 0xB8, 0, 9, 0, 0, 0, 0, 0, 0, 0, 0, 0, 7];
const ROUTER: Address = [
    0xFE, 0x80, 0, 0, 0, 0, 0, 0, 2, 0, 0x17, 0xFF, 0xFE, 4, 5, 6,
];
const LINK: Address = [
    0xFE, 0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0x17, 0xFF, 0xFE, 1, 2, 3,
];
const SERVERS: Address = [0xFF, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 2];

/// A SOLICIT with Rapid Commit, as it was sent, but for a name.
pub(crate) const SOLICIT: &str = "019ecde0000e00000003000cb55e67ff00000000000000000019000cb55e67ff0000000000000000\
                       0006000a0017001f0038005200670001000e00020000ab110102030405060708000800020000";
/// The REPLY: identities, Rapid Commit, the address for 90,000 seconds, and no prefix.
pub(crate) const REPLY: &str = "079ecde00002000a000300010000170405060001000e00020000ab110102030405060708000e0000\
                       00030028b55e67ff0000a8c00000fd200005001820010db800000001000000000000009100015180\
                       00015f9000000021000000000000000000000000000d001100064e6f507265666978417661696c00\
                       00";
/// The advertisement: managed, for 9,000 seconds, one prefix.
const ADVERTISED: &str = "40802328000000000000000003044080ffffffffffffffff0000000020010db80000000100000000\
                       00000000";

pub(crate) fn hex(text: &str) -> Vec<u8> {
    let digits: Vec<u8> = text
        .chars()
        .filter_map(|digit| digit.to_digit(16))
        .map(|digit| digit as u8)
        .collect();
    digits
        .as_chunks::<2>()
        .0
        .iter()
        .map(|[high, low]| high << 4 | low)
        .collect()
}

/// `payload` as next header `next` from `source` to `destination`.
fn packet(
    macs: (Mac, Mac),
    addresses: (Address, Address),
    (next, hops): (u8, u8),
    payload: &[u8],
) -> Vec<u8> {
    let mut out = std::vec![0_u8; ethernet::HEADER_LEN + ipv6::HEADER_LEN];
    let link = ethernet::Header {
        source: macs.0,
        destination: macs.1,
        vlan: None,
        ethertype: ethernet::ethertype::IPV6,
    };
    let at = link.emit(&mut out).expect("a link header");
    let header = ipv6::Header {
        traffic_class: 0,
        flow_label: 0,
        next_header: next,
        hop_limit: hops,
        source: addresses.0,
        destination: addresses.1,
    };
    let _ = header
        .emit(payload.len(), &mut out[at..])
        .expect("a header");
    out.extend_from_slice(payload);
    out
}

fn datagram(
    macs: (Mac, Mac),
    addresses: (Address, Address),
    ports: (u16, u16),
    payload: &[u8],
) -> Vec<u8> {
    let mut out = std::vec![0_u8; udp::HEADER_LEN + payload.len()];
    let header = udp::Header {
        source_port: ports.0,
        destination_port: ports.1,
    };
    let pseudo = Pseudo::V6 {
        source: addresses.0,
        destination: addresses.1,
    };
    let _ = header.emit(payload, pseudo, &mut out).expect("a datagram");
    packet(macs, addresses, (17, 64), &out)
}

fn icmp(
    macs: (Mac, Mac),
    addresses: (Address, Address),
    hops: u8,
    kind: u8,
    body: &[u8],
) -> Vec<u8> {
    let mut out = std::vec![0_u8; icmpv6::HEADER_LEN + body.len()];
    let message = icmpv6::Message {
        kind,
        code: 0,
        body,
    };
    let _ = message
        .emit(addresses.0, addresses.1, &mut out)
        .expect("a message");
    packet(macs, addresses, (58, hops), &out)
}

pub(crate) fn asked(message: &[u8]) -> Vec<u8> {
    datagram((WIRE, [0x33; 6]), (LINK, SERVERS), (546, 547), message)
}

pub(crate) fn answered(message: &[u8]) -> Vec<u8> {
    datagram((ROUTER_MAC, WIRE), (ROUTER, LINK), (547, 546), message)
}

fn advertised(body: &[u8]) -> Vec<u8> {
    icmp((ROUTER_MAC, WIRE), (ROUTER, LINK), 255, 134, body)
}

/// A follower that saw the whole exchange, at time 100.
pub(crate) fn holding() -> Follower {
    let mut follower = Follower::new(WIRE);
    follower.from_wire(&advertised(&hex(ADVERTISED)), 100);
    follower.from_client(&asked(&hex(SOLICIT)));
    follower.from_wire(&answered(&hex(REPLY)), 100);
    follower
}

pub(crate) const KNOWN: Known = Known {
    address: OURS,
    router: Some(ROUTER),
};

#[test]
fn the_recorded_exchange_gives_the_address_and_the_router() {
    let follower = holding();
    assert_eq!(follower.known(), Some(KNOWN));
    let mut unadvertised = Follower::new(WIRE);
    unadvertised.from_client(&asked(&hex(SOLICIT)));
    unadvertised.from_wire(&answered(&hex(REPLY)), 0);
    let alone = Known {
        router: None,
        ..KNOWN
    };
    assert_eq!(unadvertised.known(), Some(alone));
}

#[test]
fn a_reply_nobody_asked_for_gives_nothing() {
    let reply = hex(REPLY);
    let solicit = hex(SOLICIT);
    let after = |question: &[u8], answer: &[u8]| {
        let mut follower = Follower::new(WIRE);
        follower.from_client(question);
        follower.from_wire(answer, 0);
        follower.known()
    };
    assert_eq!(after(&[], &answered(&reply)), None, "no question");
    let mut other = reply.clone();
    other[3] ^= 1;
    assert_eq!(after(&asked(&solicit), &answered(&other)), None, "its id");
    let mut slow = solicit.clone();
    slow[5] = 15;
    assert_eq!(
        after(&asked(&slow), &answered(&reply)),
        None,
        "no rapid commit"
    );
    let stranger = datagram(([9; 6], [0x33; 6]), (LINK, SERVERS), (546, 547), &solicit);
    assert_eq!(after(&stranger, &answered(&reply)), None, "not the client");
    let elsewhere = datagram((ROUTER_MAC, [9; 6]), (ROUTER, LINK), (547, 546), &reply);
    assert_eq!(after(&asked(&solicit), &elsewhere), None, "not to us");
    let mut broken = answered(&reply);
    broken[100] ^= 1;
    assert_eq!(after(&asked(&solicit), &broken), None, "its checksum");
    for cut in 0..reply.len() {
        assert_eq!(
            after(&asked(&solicit), &answered(&reply[..cut])).filter(|_| cut < 84),
            None,
            "{cut}"
        );
    }
}

#[test]
fn a_refusal_and_an_address_no_machine_has_are_not_taken() {
    let ask = |reply: &[u8]| {
        let mut follower = Follower::new(WIRE);
        follower.from_client(&asked(&hex(SOLICIT)));
        follower.from_wire(&answered(reply), 0);
        follower.known()
    };
    let mut refused = hex(REPLY);
    refused.extend_from_slice(&[0, 13, 0, 2, 0, 2]);
    assert_eq!(ask(&refused), None, "a status");
    let reply = hex(REPLY);
    let at = reply
        .windows(16)
        .position(|bytes| bytes == OURS)
        .expect("the address");
    for first in [0x00, 0xFE, 0xFF] {
        let mut odd = reply.clone();
        odd[at] = first;
        assert_eq!(ask(&odd), None, "{first:#x}");
    }
}

#[test]
fn what_is_held_ends_with_its_time_or_the_clients_word() {
    let mut follower = holding();
    follower.tick(100 + 8_999);
    assert_eq!(follower.known(), Some(KNOWN));
    follower.tick(100 + 9_000);
    let unrouted = Known {
        router: None,
        ..KNOWN
    };
    assert_eq!(follower.known(), Some(unrouted));
    follower.tick(100 + 90_000);
    assert_eq!(follower.known(), None);
    for kind in [8, 9] {
        let mut follower = holding();
        let mut word = hex(SOLICIT);
        word[0] = kind;
        follower.from_client(&asked(&word));
        assert_eq!(follower.known(), None, "{kind}");
        follower.from_wire(&answered(&hex(REPLY)), 101);
        assert_eq!(follower.known(), None, "the answer to it gives nothing");
    }
    // A renewal answered with a lifetime of zero takes it away.
    let mut follower = holding();
    let mut renew = hex(SOLICIT);
    renew[0] = 5;
    follower.from_client(&asked(&renew));
    let mut gone = hex(REPLY);
    let at = gone
        .windows(4)
        .position(|bytes| bytes == 90_000_u32.to_be_bytes())
        .expect("the lifetime");
    gone[at..at + 4].fill(0);
    follower.from_wire(&answered(&gone), 101);
    assert_eq!(follower.known(), None);
}

#[test]
fn only_a_router_of_this_link_is_one_and_the_first_stays() {
    let body = hex(ADVERTISED);
    let other: Address = [0xFE, 0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 9];
    let macs = (ROUTER_MAC, WIRE);
    let router = |frames: &[Vec<u8>]| {
        let mut follower = holding();
        follower.tick(100 + 9_000);
        for frame in frames {
            follower.from_wire(frame, 10_000);
        }
        follower.known().and_then(|known| known.router)
    };
    assert_eq!(router(&[icmp(macs, (ROUTER, LINK), 254, 134, &body)]), None);
    assert_eq!(router(&[icmp(macs, (PEER, LINK), 255, 134, &body)]), None);
    assert_eq!(
        router(&[icmp(macs, (ROUTER, LINK), 255, 134, &body[..11])]),
        None
    );
    let late = icmp(macs, (other, LINK), 255, 134, &body);
    assert_eq!(router(&[advertised(&body), late.clone()]), Some(ROUTER));
    let mut leaves = body.clone();
    leaves[2..4].fill(0);
    let leaves = advertised(&leaves);
    assert_eq!(router(&[advertised(&body), leaves.clone()]), None);
    assert_eq!(router(&[advertised(&body), leaves, late]), Some(other));
}

/// Unit 1 holds TCP and UDP 443.
fn steering() -> Steering {
    let mut table = Steering::new(WIRE);
    let mut unit = Declared::default();
    unit.tcp[0] = 443;
    unit.tcp_count = 1;
    unit.udp[0] = 443;
    unit.udp_count = 1;
    table.declare(1, unit).expect("unit 1");
    table
}

fn segment(from: u16, to: u16) -> Vec<u8> {
    let mut out = std::vec![0_u8; 20];
    out[..2].copy_from_slice(&from.to_be_bytes());
    out[2..4].copy_from_slice(&to.to_be_bytes());
    out[12] = 5 << 4;
    out
}

/// `segment` behind a destination options header of eight bytes.
fn extended(segment: &[u8]) -> Vec<u8> {
    [&[6, 0, 1, 4, 0, 0, 0, 0], segment].concat()
}

#[test]
fn the_wires_ipv6_goes_to_the_port_s_unit() {
    let table = steering();
    let (macs, flow) = ((ROUTER_MAC, WIRE), (PEER, OURS));
    let tcp = |to| packet(macs, flow, (6, 60), &segment(5_000, to));
    assert_eq!(table.from_wire(&tcp(443)), FromWire::Unit(1));
    assert_eq!(table.from_wire(&tcp(22)), FromWire::Eth0);
    let udp = datagram(macs, flow, (5_000, 443), b"hello");
    assert_eq!(table.from_wire(&udp), FromWire::Unit(1));
    let behind = packet(macs, flow, (60, 60), &extended(&segment(5_000, 443)));
    assert_eq!(table.from_wire(&behind), FromWire::Unit(1));
    let elsewhere = packet((ROUTER_MAC, [0x33; 6]), flow, (6, 60), &segment(5_000, 443));
    assert_eq!(table.from_wire(&elsewhere), FromWire::Eth0);
    // The second fragment of anything has no port.
    let mut fragment = std::vec![6, 0, 0, 8, 0, 0, 0, 1];
    fragment.extend_from_slice(&segment(5_000, 443));
    assert_eq!(
        table.from_wire(&packet(macs, flow, (44, 60), &fragment)),
        FromWire::Eth0
    );
}

#[test]
fn errors_go_to_the_flow_s_unit_and_answers_to_all() {
    let table = steering();
    let macs = (ROUTER_MAC, WIRE);
    let error = |kind, port: u16| {
        let sent = packet(macs, (OURS, PEER), (6, 64), &segment(port, 5_000));
        let body = [&[0, 0, 5, 0], &sent[ethernet::HEADER_LEN..]].concat();
        table.from_wire(&icmp(macs, (PEER, OURS), 60, kind, &body))
    };
    for kind in 1..=4 {
        assert_eq!(error(kind, 443), FromWire::Unit(1), "{kind}");
        assert_eq!(error(kind, 22), FromWire::Eth0, "{kind}");
    }
    assert_eq!(
        error(128, 443),
        FromWire::Eth0,
        "a ping is the Linux side's"
    );
    let answer = [&[0xE0, 0, 0, 0], &ROUTER[..]].concat();
    assert_eq!(
        table.from_wire(&icmp(macs, (ROUTER, OURS), 255, 136, &answer)),
        FromWire::Eth0AndEveryUnit
    );
    let question = [&[0; 4], &OURS[..]].concat();
    assert_eq!(
        table.from_wire(&icmp(macs, (ROUTER, OURS), 255, 135, &question)),
        FromWire::Eth0,
        "answered once, by the Linux side"
    );
}

#[test]
fn a_unit_speaks_ipv6_from_the_machines_address_and_its_own_port_alone() {
    let table = steering();
    let held = Held {
        four: None,
        six: Some(OURS),
    };
    let macs = (WIRE, ROUTER_MAC);
    let say = |frame: &[u8]| table.from_unit(1, frame, held);
    let flow = (OURS, PEER);
    let good = packet(macs, flow, (6, 64), &segment(443, 5_000));
    assert_eq!(say(&good), Ok(()));
    assert_eq!(say(&datagram(macs, flow, (443, 5_000), b"x")), Ok(()));
    assert_eq!(table.from_unit(0, &good, held), Err(Dropped::NoLease));
    let four = Held::from(Some([10, 0, 2, 15]));
    assert_eq!(table.from_unit(1, &good, four), Err(Dropped::NoLease));
    assert_eq!(
        table.from_unit(1, &good, None::<dhcp::Address>),
        Err(Dropped::NoLease)
    );
    for (why, frame) in [
        (
            Dropped::SourceMac,
            packet((ROUTER_MAC, WIRE), flow, (6, 64), &segment(443, 1)),
        ),
        (
            Dropped::SourceAddress,
            packet(macs, (PEER, OURS), (6, 64), &segment(443, 1)),
        ),
        (
            Dropped::SourceAddress,
            packet(macs, (LINK, PEER), (6, 64), &segment(443, 1)),
        ),
        (
            Dropped::Port,
            packet(macs, flow, (6, 64), &segment(22, 5_000)),
        ),
        (Dropped::Port, datagram(macs, flow, (443, 547), b"x")),
        (
            Dropped::Kind,
            packet(macs, flow, (60, 64), &extended(&segment(443, 1))),
        ),
        (Dropped::Kind, icmp(macs, flow, 64, 128, &[0; 8])),
        (
            Dropped::Kind,
            icmp(macs, flow, 255, 136, &[&[0; 4], &OURS[..]].concat()),
        ),
        (Dropped::Kind, icmp(macs, flow, 255, 134, &hex(ADVERTISED))),
    ] {
        assert_eq!(say(&frame), Err(why));
    }
}

#[test]
fn a_unit_may_ask_for_a_neighbor_in_the_machines_name() {
    let table = steering();
    let held = Held {
        four: None,
        six: Some(OURS),
    };
    let group: Address = [0xFF, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0xFF, 4, 5, 6];
    let ask = |to: Address, hops, options: &[u8]| {
        let body = [&[0; 4], &ROUTER[..], options].concat();
        let frame = icmp((WIRE, [0x33; 6]), (OURS, to), hops, 135, &body);
        table.from_unit(1, &frame, held)
    };
    let named = |mac: Mac| [&[1, 1][..], &mac].concat();
    assert_eq!(ask(group, 255, &named(WIRE)), Ok(()));
    assert_eq!(ask(ROUTER, 255, &named(WIRE)), Ok(()));
    assert_eq!(ask(group, 255, &named(ROUTER_MAC)), Err(Dropped::Arp));
    // The first option is the machine's, and a second would name another.
    let two = [named(WIRE), named(ROUTER_MAC)].concat();
    assert_eq!(ask(group, 255, &two), Err(Dropped::Arp));
    let target = [&[2, 1][..], &WIRE].concat();
    assert_eq!(
        ask(group, 255, &target),
        Err(Dropped::Arp),
        "another option"
    );
    let long = [&[1, 2][..], &WIRE, &[0; 8]].concat();
    assert_eq!(
        ask(group, 255, &long),
        Err(Dropped::Arp),
        "a longer address"
    );
    assert_eq!(ask(group, 64, &named(WIRE)), Err(Dropped::Kind));
    assert_eq!(ask(PEER, 255, &named(WIRE)), Err(Dropped::Kind));
    assert_eq!(ask(SERVERS, 255, &named(WIRE)), Err(Dropped::Kind));
}

#[test]
fn eth0_does_not_speak_ipv6_from_a_units_port() {
    let table = steering();
    let macs = (WIRE, ROUTER_MAC);
    let say =
        |next, payload: &[u8]| table.from_eth0(&packet(macs, (OURS, PEER), (next, 64), payload));
    assert_eq!(say(6, &segment(22, 443)), Ok(()));
    assert_eq!(say(6, &segment(443, 5_000)), Err(Dropped::UnitsPort));
    let hidden = extended(&segment(443, 5_000));
    assert_eq!(say(60, &hidden), Err(Dropped::UnitsPort));
}

#[test]
fn eth0_cannot_hide_the_port_it_speaks_from() {
    let table = steering();
    let macs = (WIRE, ROUTER_MAC);
    let say =
        |next, payload: &[u8]| table.from_eth0(&packet(macs, (OURS, PEER), (next, 64), payload));
    let tcp = segment(443, 5_000);
    // Behind more headers than are walked, each of eight bytes.
    let mut deep = Vec::new();
    for _ in 0..9 {
        deep.extend_from_slice(&[60, 0, 1, 4, 0, 0, 0, 0]);
    }
    deep[64] = 6;
    deep.extend_from_slice(&tcp);
    assert_eq!(say(60, &deep), Err(Dropped::Kind));
    // Two fragment headers.
    let twice = [
        &[44, 0, 0, 1, 0, 0, 0, 1],
        &[6, 0, 0, 1, 0, 0, 0, 1],
        &tcp[..],
    ]
    .concat();
    assert_eq!(say(44, &twice), Err(Dropped::Kind));
    // A first fragment that ends before the ports: in its headers, and right after them.
    let first = [6, 0, 0, 1, 0, 0, 0, 1];
    assert_eq!(say(44, &first), Err(Dropped::Kind));
    let ends = [60, 0, 0, 1, 0, 0, 0, 1];
    assert_eq!(say(44, &ends), Err(Dropped::Kind));
    let short = [&first[..], &tcp[..3]].concat();
    assert_eq!(say(44, &short), Err(Dropped::Kind));
    // One that shows them is held to them, and a later one has none to show.
    let shown = [&first[..], &tcp].concat();
    assert_eq!(say(44, &shown), Err(Dropped::UnitsPort));
    let later = [&[6, 0, 0, 0x29, 0, 0, 0, 1], &tcp[..]].concat();
    assert_eq!(say(44, &later), Ok(()));
    assert_eq!(say(58, &[128, 0, 0, 0]), Ok(()), "no port at all");
}

#[test]
fn dhcps_ports_of_both_families_are_nobodys() {
    for port in [67, 68, 546, 547] {
        let mut table = Steering::new(WIRE);
        let mut unit = Declared::default();
        unit.udp[0] = port;
        unit.udp_count = 1;
        assert_eq!(table.declare(0, unit), Err(Refused::Overlap), "{port}");
    }
}

/// `REPLY` with the option `code` renamed to one nobody reads.
fn without(message: &str, code: u16) -> Vec<u8> {
    let mut bytes = hex(message);
    let mut at = 4;
    while let Some(&[a, b, c, d]) = bytes.get(at..at + 4) {
        if u16::from_be_bytes([a, b]) == code {
            bytes[at] = 0x7F;
        }
        at += 4 + usize::from(u16::from_be_bytes([c, d]));
    }
    bytes
}

#[test]
fn only_what_the_client_would_take_is_taken() {
    let after = |question: &[u8], answer: &[u8]| {
        let mut follower = Follower::new(WIRE);
        follower.from_client(&asked(question));
        follower.from_wire(&answered(answer), 0);
        follower.known()
    };
    let solicit = hex(SOLICIT);
    assert!(after(&solicit, &hex(REPLY)).is_some());
    for code in [1, 2, 3, 14] {
        assert_eq!(after(&solicit, &without(REPLY, code)), None, "{code}");
    }
    // To a REQUEST a REPLY needs no Rapid Commit.
    let mut request = solicit.clone();
    request[0] = 3;
    assert!(after(&request, &without(REPLY, 14)).is_some());
    let reply = hex(REPLY);
    for name in [&[0xAB, 0x11, 1][..], &[0xB5, 0x5E, 0x67]] {
        let mut other = reply.clone();
        let at = other
            .windows(name.len())
            .position(|bytes| bytes == name)
            .expect("the name");
        other[at] ^= 1;
        assert_eq!(after(&solicit, &other), None, "{name:x?}");
    }
    // A newer question makes the last one's answer nobody's.
    let mut follower = Follower::new(WIRE);
    follower.from_client(&asked(&solicit));
    follower.from_client(&asked(&without(SOLICIT, 14)));
    follower.from_wire(&answered(&reply), 0);
    assert_eq!(follower.known(), None);
}

#[test]
fn a_renewal_refused_ends_the_address_as_it_does_the_clients() {
    let mut renew = hex(SOLICIT);
    renew[0] = 5;
    let mut refused = hex(REPLY);
    refused.extend_from_slice(&[0, 13, 0, 2, 0, 3]);
    for answer in [refused, without(REPLY, 3)] {
        let mut follower = holding();
        follower.from_client(&asked(&renew));
        follower.from_wire(&answered(&answer), 101);
        assert_eq!(follower.known(), None);
    }
}
