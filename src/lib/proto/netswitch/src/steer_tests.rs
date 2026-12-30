//! The steering table's rules (`docs/microkernel/NATIVE-SERVICES-NET.md` §3, NET.1-NET.3):
//! one MAC, the lease's one address, a unit's ports and nothing else.

extern crate std;

use std::vec::Vec;

use ferrix_netwire::{ethernet, ipv4, tcp};

use crate::Mac;
use crate::dhcp::Address;
use crate::steer::{Declared, Dropped, FromWire, MAX_UNIT_PORTS, Protocol, Refused, Steering};

const WIRE: Mac = [0x52, 0x54, 0, 0x12, 0x34, 0x56];
const PEER_MAC: Mac = [0x52, 0x55, 10, 0, 2, 2];
const LEASE: Address = [10, 0, 2, 15];
const PEER: Address = [10, 0, 2, 2];

/// Unit 0 holds TCP 7 and UDP 7 and TCP 61,000-61,099; unit 1 holds TCP 443.
fn steering() -> Steering {
    let mut table = Steering::new(WIRE);
    let mut zero = Declared::default();
    zero.tcp[0] = 7;
    zero.tcp_count = 1;
    zero.udp[0] = 7;
    zero.udp_count = 1;
    zero.ranges[0] = Some((Protocol::Tcp, 61_000, 61_099));
    zero.range_count = 1;
    table.declare(0, zero).expect("unit 0");
    let mut one = Declared::default();
    one.tcp[0] = 443;
    one.tcp_count = 1;
    table.declare(1, one).expect("unit 1");
    table
}

/// An IPv4 packet of `protocol` with a transport header whose ports are given, in Ethernet.
fn ip_frame(
    from_mac: Mac,
    to_mac: Mac,
    source: Address,
    destination: Address,
    protocol: u8,
    ports: (u16, u16),
) -> Vec<u8> {
    let mut transport = std::vec![0_u8; 20];
    transport[..2].copy_from_slice(&ports.0.to_be_bytes());
    transport[2..4].copy_from_slice(&ports.1.to_be_bytes());
    transport[12] = 5 << 4;
    wrap(from_mac, to_mac, source, destination, protocol, &transport)
}

fn wrap(
    from_mac: Mac,
    to_mac: Mac,
    source: Address,
    destination: Address,
    protocol: u8,
    payload: &[u8],
) -> Vec<u8> {
    let mut packet = std::vec![0_u8; ipv4::MIN_HEADER_LEN];
    let header = ipv4::Header {
        dscp: 0,
        ecn: 0,
        identification: 1,
        dont_fragment: true,
        more_fragments: false,
        fragment_offset: 0,
        ttl: 64,
        protocol,
        source,
        destination,
    };
    let _ = header
        .emit(&[], payload.len(), &mut packet)
        .expect("a header");
    packet.extend_from_slice(payload);
    let mut out = std::vec![0_u8; 14];
    let _ = ethernet::Header {
        destination: to_mac,
        source: from_mac,
        vlan: None,
        ethertype: ethernet::ethertype::IPV4,
    }
    .emit(&mut out)
    .expect("a link header");
    out.extend_from_slice(&packet);
    out
}

fn arp(from_mac: Mac, operation: u16, sender_mac: Mac, sender_ip: Address) -> Vec<u8> {
    let mut out = std::vec![0_u8; 14];
    let _ = ethernet::Header {
        destination: [0xFF; 6],
        source: from_mac,
        vlan: None,
        ethertype: ethernet::ethertype::ARP,
    }
    .emit(&mut out)
    .expect("a link header");
    out.extend_from_slice(&[0, 1, 8, 0, 6, 4]);
    out.extend_from_slice(&operation.to_be_bytes());
    out.extend_from_slice(&sender_mac);
    out.extend_from_slice(&sender_ip);
    out.extend_from_slice(&[0; 6]);
    out.extend_from_slice(&PEER);
    out
}

#[test]
fn a_frame_to_a_units_port_goes_to_that_unit_alone() {
    let table = steering();
    let to = |port| ip_frame(PEER_MAC, WIRE, PEER, LEASE, tcp::PROTOCOL, (40_000, port));
    assert_eq!(table.from_wire(&to(7)), FromWire::Unit(0));
    assert_eq!(table.from_wire(&to(61_050)), FromWire::Unit(0));
    assert_eq!(table.from_wire(&to(443)), FromWire::Unit(1));
    assert_eq!(table.from_wire(&to(22)), FromWire::Eth0);
    let udp = ip_frame(PEER_MAC, WIRE, PEER, LEASE, ipv4::protocol::UDP, (5_000, 7));
    assert_eq!(table.from_wire(&udp), FromWire::Unit(0));
    let to_another_mac = ip_frame(PEER_MAC, [0xFF; 6], PEER, LEASE, tcp::PROTOCOL, (40_000, 7));
    assert_eq!(table.from_wire(&to_another_mac), FromWire::Eth0);
}

#[test]
fn arp_goes_to_eth0_and_a_copy_to_every_unit() {
    let table = steering();
    assert_eq!(
        table.from_wire(&arp(PEER_MAC, 2, PEER_MAC, PEER)),
        FromWire::Eth0AndEveryUnit
    );
}

#[test]
fn an_icmp_error_about_a_units_flow_goes_to_that_unit() {
    let table = steering();
    let quoted = ip_frame(WIRE, PEER_MAC, LEASE, PEER, tcp::PROTOCOL, (61_010, 80));
    let mut body = std::vec![3_u8, 4, 0, 0, 0, 0, 0x05, 0xDC];
    body.extend_from_slice(&quoted[14..14 + 28]);
    let sum = ferrix_netwire::checksum::checksum(&body);
    body[2..4].copy_from_slice(&sum.to_be_bytes());
    let error = wrap(PEER_MAC, WIRE, PEER, LEASE, ipv4::protocol::ICMP, &body);
    assert_eq!(table.from_wire(&error), FromWire::Unit(0));
}

#[test]
fn a_unit_speaks_only_as_the_machine_from_its_own_ports_while_a_lease_stands() {
    let table = steering();
    let out = |mac, source, ports| ip_frame(mac, PEER_MAC, source, PEER, tcp::PROTOCOL, ports);
    assert_eq!(
        table.from_unit(0, &out(WIRE, LEASE, (7, 40_000)), Some(LEASE)),
        Ok(())
    );
    assert_eq!(
        table.from_unit(0, &out(WIRE, LEASE, (61_099, 80)), Some(LEASE)),
        Ok(())
    );
    assert_eq!(
        table.from_unit(0, &out(WIRE, LEASE, (7, 40_000)), None),
        Err(Dropped::NoLease)
    );
    assert_eq!(
        table.from_unit(0, &out([2; 6], LEASE, (7, 40_000)), Some(LEASE)),
        Err(Dropped::SourceMac)
    );
    assert_eq!(
        table.from_unit(0, &out(WIRE, [10, 0, 2, 99], (7, 40_000)), Some(LEASE)),
        Err(Dropped::SourceAddress)
    );
    assert_eq!(
        table.from_unit(0, &out(WIRE, LEASE, (443, 40_000)), Some(LEASE)),
        Err(Dropped::Port)
    );
    assert_eq!(
        table.from_unit(5, &out(WIRE, LEASE, (7, 40_000)), Some(LEASE)),
        Err(Dropped::NoLease)
    );
}

#[test]
fn a_unit_sends_no_dhcp_no_arp_reply_and_no_icmp() {
    let table = steering();
    let dhcp = ip_frame(
        WIRE,
        [0xFF; 6],
        LEASE,
        [255; 4],
        ipv4::protocol::UDP,
        (7, 67),
    );
    assert_eq!(table.from_unit(0, &dhcp, Some(LEASE)), Err(Dropped::Port));
    assert_eq!(
        table.from_unit(0, &arp(WIRE, 2, WIRE, LEASE), Some(LEASE)),
        Err(Dropped::Arp)
    );
    assert_eq!(
        table.from_unit(0, &arp(WIRE, 1, WIRE, [10, 0, 2, 99]), Some(LEASE)),
        Err(Dropped::Arp)
    );
    assert_eq!(
        table.from_unit(0, &arp(WIRE, 1, WIRE, LEASE), Some(LEASE)),
        Ok(())
    );
    let ping = wrap(
        WIRE,
        PEER_MAC,
        LEASE,
        PEER,
        ipv4::protocol::ICMP,
        &[8, 0, 0xF7, 0xFF, 0, 0, 0, 0],
    );
    assert_eq!(table.from_unit(0, &ping, Some(LEASE)), Err(Dropped::Kind));
}

#[test]
fn eth0_cannot_speak_from_a_units_port() {
    let table = steering();
    let from = |port| ip_frame(WIRE, PEER_MAC, LEASE, PEER, tcp::PROTOCOL, (port, 80));
    assert_eq!(table.from_eth0(&from(7)), Err(Dropped::UnitsPort));
    assert_eq!(table.from_eth0(&from(61_000)), Err(Dropped::UnitsPort));
    assert_eq!(table.from_eth0(&from(40_000)), Ok(()));
}

#[test]
fn eth0_asks_a_clouds_metadata_service_for_names_alone() {
    let table = steering();
    let metadata = [169, 254, 169, 254];
    let to = |address, protocol, port| {
        ip_frame(WIRE, PEER_MAC, LEASE, address, protocol, (40_000, port))
    };
    let refused = Err(Dropped::Metadata);
    assert_eq!(table.from_eth0(&to(metadata, tcp::PROTOCOL, 80)), refused);
    assert_eq!(table.from_eth0(&to(metadata, tcp::PROTOCOL, 443)), refused);
    assert_eq!(
        table.from_eth0(&to(metadata, ipv4::protocol::UDP, 80)),
        refused
    );
    assert_eq!(
        table.from_eth0(&to(metadata, ipv4::protocol::UDP, 53)),
        Ok(())
    );
    assert_eq!(table.from_eth0(&to(metadata, tcp::PROTOCOL, 53)), Ok(()));
    assert_eq!(table.from_eth0(&to(PEER, tcp::PROTOCOL, 80)), Ok(()));
    // A later fragment, a header that does not parse, and what is neither TCP nor UDP.
    let mut fragment = to(metadata, tcp::PROTOCOL, 53);
    fragment[21] = 1;
    assert_eq!(table.from_eth0(&fragment), refused);
    let mut broken = to(metadata, tcp::PROTOCOL, 53);
    broken[14] = 0x41;
    assert_eq!(table.from_eth0(&broken), refused);
    let ping = wrap(
        WIRE,
        PEER_MAC,
        LEASE,
        metadata,
        ipv4::protocol::ICMP,
        &[8; 8],
    );
    assert_eq!(table.from_eth0(&ping), refused);
    // A unit still may: it is whose credentials they are.
    let asks = ip_frame(WIRE, PEER_MAC, LEASE, metadata, tcp::PROTOCOL, (61_000, 80));
    assert_eq!(table.from_unit(0, &asks, Some(LEASE)), Ok(()));
}

#[test]
fn declarations_are_bounded_and_disjoint() {
    let mut table = steering();
    let mut taken = Declared::default();
    taken.tcp[0] = 443;
    taken.tcp_count = 1;
    assert_eq!(table.declare(2, taken), Err(Refused::Overlap));
    let mut dhcp = Declared::default();
    dhcp.udp[0] = 68;
    dhcp.udp_count = 1;
    assert_eq!(table.declare(2, dhcp), Err(Refused::Overlap));
    let too_many = Declared {
        tcp_count: MAX_UNIT_PORTS + 1,
        ..Declared::default()
    };
    assert_eq!(table.declare(2, too_many), Err(Refused::Bounds));
    let mut backwards = Declared::default();
    backwards.ranges[0] = Some((Protocol::Tcp, 9, 8));
    backwards.range_count = 1;
    assert_eq!(table.declare(2, backwards), Err(Refused::Bounds));
    let mut fine = Declared::default();
    fine.tcp[0] = 8;
    fine.tcp_count = 1;
    assert_eq!(table.declare(0, fine), Err(Refused::Slot));
    assert_eq!(table.declare(99, fine), Err(Refused::Slot));
    assert_eq!(table.declare(2, fine), Ok(()));
}

#[test]
fn nothing_steers_without_a_declaration() {
    let table = Steering::new(WIRE);
    let frame = ip_frame(PEER_MAC, WIRE, PEER, LEASE, tcp::PROTOCOL, (40_000, 7));
    assert_eq!(table.from_wire(&frame), FromWire::Eth0);
}
