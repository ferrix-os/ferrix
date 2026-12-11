//! The DHCP reader and the lease state over exchanges of every state the Linux client can be
//! in (`docs/microkernel/NATIVE-SERVICES-NET.md` §5.2, §5.3).
//!
//! The frames are built here, field by field, as RFC 2131 §4.3.2 and §4.4 lay them out and
//! as `dhcpc` writes them (`src/user/system/linux/dhcp/src/{client,message,frame}.rs`:
//! SELECTING's REQUEST broadcast from 0.0.0.0 with options 50 and 54, RENEWING's unicast
//! from the lease's address with `ciaddr` set and neither, REBINDING's broadcast the same),
//! with the stack's own `ferrix-netwire` writing the IPv4 and UDP headers and their
//! checksums. Beside them, `recorded_tests.rs` holds SELECTING, RENEWING and REBINDING
//! recorded from a real run; INIT-REBOOT, DECLINE and RELEASE, which `dhcpc` never sends,
//! stay built here, each as RFC 2131's Table 5 lays it out.

extern crate std;

use std::vec::Vec;

use ferrix_netwire::checksum::Pseudo;
use ferrix_netwire::{ethernet, ipv4, udp};

use crate::Mac;
use crate::dhcp::{self, Address, CLIENT_PORT, SERVER_PORT, kind};
use crate::lease::{DEFAULT_PREFIX, DEFAULT_SECONDS, Event, Follower, Lease};

const WIRE: Mac = [0x52, 0x54, 0, 0x12, 0x34, 0x56];
const SERVER: Address = [10, 0, 2, 2];
const OTHER_SERVER: Address = [10, 0, 2, 3];
const SERVER_MAC: Mac = [0x52, 0x55, 10, 0, 2, 2];
const ADDRESS: Address = [10, 0, 2, 15];
const BROADCAST: Address = [255; 4];
const ZERO: Address = [0; 4];
const XID: u32 = 0x1234_5678;

/// A DHCP message: the fixed fields, then `options` (code, value) and END.
fn message(
    op: u8,
    xid: u32,
    ciaddr: Address,
    yiaddr: Address,
    chaddr: Mac,
    options: &[(u8, &[u8])],
) -> Vec<u8> {
    let mut out = std::vec![0_u8; 240];
    out[0] = op;
    out[1] = 1;
    out[2] = 6;
    out[4..8].copy_from_slice(&xid.to_be_bytes());
    out[12..16].copy_from_slice(&ciaddr);
    out[16..20].copy_from_slice(&yiaddr);
    out[28..34].copy_from_slice(&chaddr);
    out[236..240].copy_from_slice(&[0x63, 0x82, 0x53, 0x63]);
    for (code, value) in options {
        out.push(*code);
        out.push(u8::try_from(value.len()).expect("a short option"));
        out.extend_from_slice(value);
    }
    out.push(255);
    while out.len() < 300 {
        out.push(0);
    }
    out
}

/// `payload` in UDP in IPv4 in Ethernet, checksums by `ferrix-netwire`.
fn frame(
    from_mac: Mac,
    to_mac: Mac,
    source: Address,
    destination: Address,
    ports: (u16, u16),
    payload: &[u8],
) -> Vec<u8> {
    let datagram_len = udp::HEADER_LEN + payload.len();
    let mut packet = std::vec![0_u8; ipv4::MIN_HEADER_LEN + datagram_len];
    let header = ipv4::Header {
        dscp: 0,
        ecn: 0,
        identification: 0,
        dont_fragment: false,
        more_fragments: false,
        fragment_offset: 0,
        ttl: 64,
        protocol: ipv4::protocol::UDP,
        source,
        destination,
    };
    let at = header
        .emit(&[], datagram_len, &mut packet)
        .expect("an IPv4 header");
    let pseudo = Pseudo::V4 {
        source,
        destination,
    };
    let written = udp::Header {
        source_port: ports.0,
        destination_port: ports.1,
    }
    .emit(payload, pseudo, &mut packet[at..])
    .expect("a UDP header");
    packet.truncate(at + written);
    let mut out = std::vec![0_u8; 14];
    let _ = ethernet::Header {
        destination: to_mac,
        source: from_mac,
        vlan: None,
        ethertype: 0x0800,
    }
    .emit(&mut out)
    .expect("an Ethernet header");
    out.extend_from_slice(&packet);
    out
}

fn from_client(source: Address, destination: Address, message: &[u8]) -> Vec<u8> {
    let to = if destination == BROADCAST {
        [0xFF; 6]
    } else {
        SERVER_MAC
    };
    frame(
        WIRE,
        to,
        source,
        destination,
        (CLIENT_PORT, SERVER_PORT),
        message,
    )
}

fn from_server(server: Address, message: &[u8]) -> Vec<u8> {
    frame(
        SERVER_MAC,
        WIRE,
        server,
        ADDRESS,
        (SERVER_PORT, CLIENT_PORT),
        message,
    )
}

/// SELECTING's REQUEST, as `dhcpc` sends it after an OFFER.
fn selecting_request(xid: u32) -> Vec<u8> {
    let body = message(
        1,
        xid,
        ZERO,
        ZERO,
        WIRE,
        &[(53, &[kind::REQUEST]), (50, &ADDRESS), (54, &SERVER)],
    );
    from_client(ZERO, BROADCAST, &body)
}

/// An ACK from `server` with the usual options of QEMU's user network.
fn ack(server: Address, xid: u32, yiaddr: Address, seconds: u32) -> Vec<u8> {
    let body = message(
        2,
        xid,
        ZERO,
        yiaddr,
        WIRE,
        &[
            (53, &[kind::ACK]),
            (54, &server),
            (51, &seconds.to_be_bytes()),
            (1, &[255, 255, 255, 0]),
            (3, &SERVER),
            (6, &[10, 0, 2, 3]),
        ],
    );
    from_server(server, &body)
}

fn bound(follower: &mut Follower, now: u64) -> Lease {
    assert_eq!(
        follower.from_client(&selecting_request(XID)),
        Event::Nothing
    );
    match follower.from_wire(&ack(SERVER, XID, ADDRESS, 86_400), now) {
        Event::Bound(lease) => lease,
        other => panic!("not bound: {other:?}"),
    }
}

#[test]
fn selecting_an_ack_for_the_clients_request_binds_the_lease() {
    let mut follower = Follower::new(WIRE);
    let lease = bound(&mut follower, 100);
    assert_eq!(lease.address, ADDRESS);
    assert_eq!(lease.prefix, 24);
    assert_eq!(lease.router, Some(SERVER));
    assert_eq!((lease.dns_count, lease.dns[0]), (1, [10, 0, 2, 3]));
    assert_eq!(lease.server, SERVER);
    assert_eq!(lease.ends, Some(100 + 86_400));
    assert_eq!(follower.lease(), Some(lease));
}

#[test]
fn an_ack_no_request_asked_for_is_not_adopted() {
    let mut follower = Follower::new(WIRE);
    assert_eq!(
        follower.from_wire(&ack(SERVER, XID, ADDRESS, 600), 0),
        Event::Ignored
    );
    assert_eq!(follower.lease(), None);
}

#[test]
fn an_ack_with_another_xid_is_not_adopted() {
    let mut follower = Follower::new(WIRE);
    let _ = follower.from_client(&selecting_request(XID));
    assert_eq!(
        follower.from_wire(&ack(SERVER, XID ^ 1, ADDRESS, 600), 0),
        Event::Ignored
    );
    assert_eq!(follower.lease(), None);
}

#[test]
fn an_ack_for_another_hardware_address_is_someone_elses() {
    let mut follower = Follower::new(WIRE);
    let _ = follower.from_client(&selecting_request(XID));
    let body = message(
        2,
        XID,
        ZERO,
        ADDRESS,
        [9; 6],
        &[(53, &[kind::ACK]), (54, &SERVER)],
    );
    assert_eq!(
        follower.from_wire(&from_server(SERVER, &body), 0),
        Event::Nothing
    );
    assert_eq!(follower.lease(), None);
}

#[test]
fn selecting_an_ack_from_another_server_or_for_another_address_is_not_adopted() {
    let mut follower = Follower::new(WIRE);
    let _ = follower.from_client(&selecting_request(XID));
    assert_eq!(
        follower.from_wire(&ack(OTHER_SERVER, XID, ADDRESS, 600), 0),
        Event::Ignored
    );
    assert_eq!(
        follower.from_wire(&ack(SERVER, XID, [10, 0, 2, 99], 600), 0),
        Event::Ignored
    );
    assert_eq!(follower.lease(), None);
}

#[test]
fn renewing_an_ack_from_the_server_asked_extends_the_lease() {
    let mut follower = Follower::new(WIRE);
    let _ = bound(&mut follower, 0);
    let renew = message(1, XID, ADDRESS, ZERO, WIRE, &[(53, &[kind::REQUEST])]);
    assert_eq!(
        follower.from_client(&from_client(ADDRESS, SERVER, &renew)),
        Event::Nothing
    );
    match follower.from_wire(&ack(SERVER, XID, ADDRESS, 86_400), 43_200) {
        Event::Renewed { lease, news } => {
            assert!(!news, "only the end moved");
            assert_eq!(lease.ends, Some(43_200 + 86_400));
        }
        other => panic!("not renewed: {other:?}"),
    }
}

#[test]
fn renewing_an_ack_from_another_server_is_not_adopted() {
    let mut follower = Follower::new(WIRE);
    let _ = bound(&mut follower, 0);
    let renew = message(1, XID, ADDRESS, ZERO, WIRE, &[(53, &[kind::REQUEST])]);
    let _ = follower.from_client(&from_client(ADDRESS, SERVER, &renew));
    assert_eq!(
        follower.from_wire(&ack(OTHER_SERVER, XID, ADDRESS, 600), 1),
        Event::Ignored
    );
}

#[test]
fn rebinding_any_server_may_answer_and_becomes_the_leases_server() {
    let mut follower = Follower::new(WIRE);
    let _ = bound(&mut follower, 0);
    let rebind = message(1, XID, ADDRESS, ZERO, WIRE, &[(53, &[kind::REQUEST])]);
    let _ = follower.from_client(&from_client(ADDRESS, BROADCAST, &rebind));
    match follower.from_wire(&ack(OTHER_SERVER, XID, ADDRESS, 600), 70_000) {
        Event::Renewed { lease, .. } => assert_eq!(lease.server, OTHER_SERVER),
        other => panic!("not renewed: {other:?}"),
    }
}

#[test]
fn a_renewal_to_another_address_changes_the_lease() {
    let mut follower = Follower::new(WIRE);
    let old = bound(&mut follower, 0);
    let renew = message(1, XID, ADDRESS, ZERO, WIRE, &[(53, &[kind::REQUEST])]);
    let _ = follower.from_client(&from_client(ADDRESS, SERVER, &renew));
    match follower.from_wire(&ack(SERVER, XID, [10, 0, 2, 16], 600), 5) {
        Event::Changed { gone, now } => {
            assert_eq!(gone, old);
            assert_eq!(now.address, [10, 0, 2, 16]);
        }
        other => panic!("not changed: {other:?}"),
    }
}

/// INIT-REBOOT's REQUEST as RFC 2131 §4.3.2 and Table 5 lay it out (`dhcpc` sends none,
/// §5.1): broadcast from 0.0.0.0, `ciaddr` zero, option 50 the address it held, no option 54.
fn init_reboot_request(xid: u32) -> Vec<u8> {
    let body = message(
        1,
        xid,
        ZERO,
        ZERO,
        WIRE,
        &[(53, &[kind::REQUEST]), (50, &ADDRESS)],
    );
    from_client(ZERO, BROADCAST, &body)
}

/// DHCPRELEASE as RFC 2131 §4.4.6 and Table 5 lay it out: unicast to the lease's server
/// from the lease's address, `ciaddr` the address, option 54 the server, no option 50.
fn release(xid: u32, address: Address) -> Vec<u8> {
    let body = message(
        1,
        xid,
        address,
        ZERO,
        WIRE,
        &[(53, &[kind::RELEASE]), (54, &SERVER)],
    );
    from_client(address, SERVER, &body)
}

/// DHCPDECLINE as RFC 2131 §4.4.4 and Table 5 lay it out: broadcast from 0.0.0.0,
/// `ciaddr` zero, option 50 the address declined, option 54 the server that offered it.
fn decline(xid: u32) -> Vec<u8> {
    let body = message(
        1,
        xid,
        ZERO,
        ZERO,
        WIRE,
        &[(53, &[kind::DECLINE]), (50, &ADDRESS), (54, &SERVER)],
    );
    from_client(ZERO, BROADCAST, &body)
}

#[test]
fn init_reboot_an_ack_for_the_address_asked_binds_and_another_does_not() {
    let mut follower = Follower::new(WIRE);
    assert_eq!(
        follower.from_client(&init_reboot_request(XID)),
        Event::Nothing
    );
    assert_eq!(
        follower.from_wire(&ack(SERVER, XID, [10, 0, 2, 99], 600), 0),
        Event::Ignored
    );
    assert!(matches!(
        follower.from_wire(&ack(SERVER, XID, ADDRESS, 600), 0),
        Event::Bound(_)
    ));
}

#[test]
fn a_nak_while_renewing_ends_the_lease_and_while_selecting_ends_nothing() {
    let nak = |xid| {
        from_server(
            SERVER,
            &message(
                2,
                xid,
                ZERO,
                ZERO,
                WIRE,
                &[(53, &[kind::NAK]), (54, &SERVER)],
            ),
        )
    };
    let mut follower = Follower::new(WIRE);
    let _ = follower.from_client(&selecting_request(XID));
    assert_eq!(follower.from_wire(&nak(XID), 0), Event::Nothing);
    let lease = bound(&mut follower, 0);
    let renew = message(1, XID, ADDRESS, ZERO, WIRE, &[(53, &[kind::REQUEST])]);
    let _ = follower.from_client(&from_client(ADDRESS, SERVER, &renew));
    assert_eq!(follower.from_wire(&nak(XID), 9), Event::Gone(lease));
    assert_eq!(follower.lease(), None);
}

#[test]
fn a_release_or_a_decline_of_the_address_ends_the_lease() {
    for gives_back in [release(7, ADDRESS), decline(8)] {
        let mut follower = Follower::new(WIRE);
        let lease = bound(&mut follower, 0);
        assert_eq!(follower.from_client(&gives_back), Event::Gone(lease));
    }
    let mut follower = Follower::new(WIRE);
    let _ = bound(&mut follower, 0);
    assert_eq!(
        follower.from_client(&release(7, [10, 0, 2, 99])),
        Event::Ignored
    );
    assert!(follower.lease().is_some());
}

#[test]
fn a_lease_runs_out_at_its_end_and_for_ever_never_does() {
    let mut follower = Follower::new(WIRE);
    let lease = bound(&mut follower, 0);
    assert_eq!(follower.tick(86_399), Event::Nothing);
    assert_eq!(follower.tick(86_400), Event::Gone(lease));
    let mut ever = Follower::new(WIRE);
    let _ = ever.from_client(&selecting_request(XID));
    let _ = ever.from_wire(&ack(SERVER, XID, ADDRESS, u32::MAX), 0);
    assert_eq!(ever.tick(u64::MAX), Event::Nothing);
}

#[test]
fn the_linux_clients_defaults_are_kept() {
    let mut follower = Follower::new(WIRE);
    let _ = follower.from_client(&selecting_request(XID));
    let body = message(
        2,
        XID,
        ZERO,
        ADDRESS,
        WIRE,
        &[(53, &[kind::ACK]), (54, &SERVER), (1, &[255, 0, 255, 0])],
    );
    let Event::Bound(lease) = follower.from_wire(&from_server(SERVER, &body), 10) else {
        panic!("not bound");
    };
    assert_eq!(lease.ends, Some(10 + u64::from(DEFAULT_SECONDS)));
    assert_eq!(lease.prefix, DEFAULT_PREFIX);
    assert_eq!(dhcp::prefix_of([255, 255, 0, 0]), Some(16));
}

#[test]
fn a_frame_the_client_did_not_send_teaches_nothing() {
    let mut follower = Follower::new(WIRE);
    let body = message(
        1,
        XID,
        ZERO,
        ZERO,
        WIRE,
        &[(53, &[kind::REQUEST]), (50, &ADDRESS), (54, &SERVER)],
    );
    let spoofed = frame(
        [2; 6],
        [0xFF; 6],
        ZERO,
        BROADCAST,
        (CLIENT_PORT, SERVER_PORT),
        &body,
    );
    assert_eq!(follower.from_client(&spoofed), Event::Ignored);
    assert_eq!(
        follower.from_wire(&ack(SERVER, XID, ADDRESS, 600), 0),
        Event::Ignored
    );
}

#[test]
fn split_options_are_joined_and_overloaded_messages_refused() {
    let split = message(
        2,
        XID,
        ZERO,
        ADDRESS,
        WIRE,
        &[(6, &[1, 1, 1, 1, 2, 2]), (6, &[2, 2])],
    );
    let read = dhcp::read_message(&split).expect("a message");
    assert_eq!(read.dns_count, 2);
    assert_eq!(read.dns[1], [2, 2, 2, 2]);
    let overloaded = message(
        2,
        XID,
        ZERO,
        ADDRESS,
        WIRE,
        &[(53, &[kind::ACK]), (52, &[3])],
    );
    assert_eq!(dhcp::read_message(&overloaded), None);
}

#[test]
fn bounds_hold() {
    let many: Vec<(u8, &[u8])> = (0..65).map(|_| (12_u8, &b"x"[..])).collect();
    assert_eq!(
        dhcp::read_message(&message(2, XID, ZERO, ADDRESS, WIRE, &many)),
        None
    );
    let mut past_end = message(2, XID, ZERO, ADDRESS, WIRE, &[]);
    past_end.truncate(240);
    past_end.extend_from_slice(&[6, 200, 1, 2]);
    assert_eq!(dhcp::read_message(&past_end), None);
    assert_eq!(dhcp::read_message(&[0; 100]), None);
    let mut bad_sum = ack(SERVER, XID, ADDRESS, 600);
    let last = bad_sum.len() - 1;
    bad_sum[last] ^= 0xFF;
    assert_eq!(dhcp::read_frame(&bad_sum), None);
}
