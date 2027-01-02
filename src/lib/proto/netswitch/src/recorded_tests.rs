//! The lease state over an exchange recorded from a real run (ledger 11750 S3;
//! `docs/microkernel/NATIVE-SERVICES-NET.md` §5.3): Ferrix's `dhcpc` on the Linux side of
//! `test-services --kernel-profile max --net --init ferrousli`, and xtask's gateway as the
//! server, its lease cut to 4 s and its first renewal left unanswered
//! (`FERRIX_GATEWAY_RECORD`, `FERRIX_GATEWAY_LEASE_SECONDS=4`,
//! `FERRIX_GATEWAY_UNANSWERED_RENEWALS=1`, `tools/common/xtask/src/gateway/record.rs`). The
//! frames are the wire's, whole, in the order they passed: SELECTING (DISCOVER, OFFER,
//! REQUEST, ACK), RENEWING unanswered, REBINDING and its ACK, RENEWING and its ACK. Every
//! REQUEST is `dhcpc`'s own builder's, every reply the recorded server's.

use crate::Mac;
use crate::lease::{Event, Follower};

/// The guest's MAC in the recording: the wire's.
pub(crate) const WIRE: Mac = [0x52, 0x54, 0, 0x12, 0x34, 0x56];
const SERVER: [u8; 4] = [10, 0, 2, 2];
const ADDRESS: [u8; 4] = [10, 0, 2, 15];

const DISCOVER: &[u8] = include_bytes!("recorded/1-discover.bin");
const OFFER: &[u8] = include_bytes!("recorded/2-offer.bin");
const REQUEST: &[u8] = include_bytes!("recorded/3-request.bin");
const ACK: &[u8] = include_bytes!("recorded/4-ack.bin");
const RENEW_UNANSWERED: &[u8] = include_bytes!("recorded/5-renew-unanswered.bin");
const REBIND: &[u8] = include_bytes!("recorded/6-rebind.bin");
const REBIND_ACK: &[u8] = include_bytes!("recorded/7-rebind-ack.bin");
pub(crate) const RENEW: &[u8] = include_bytes!("recorded/8-renew.bin");
pub(crate) const RENEW_ACK: &[u8] = include_bytes!("recorded/9-renew-ack.bin");

/// The recorded SELECTING, to its ACK, at second 0.
pub(crate) fn selected(follower: &mut Follower) {
    assert_eq!(follower.from_client(DISCOVER), Event::Nothing);
    assert_eq!(
        follower.from_wire(OFFER, 0),
        Event::Ignored,
        "no request yet"
    );
    assert_eq!(follower.from_client(REQUEST), Event::Nothing);
    match follower.from_wire(ACK, 0) {
        Event::Bound(lease) => {
            assert_eq!(lease.address, ADDRESS);
            assert_eq!(lease.server, SERVER);
            assert_eq!(lease.router, Some(SERVER));
            assert_eq!(lease.prefix, 24);
            assert_eq!(lease.ends, Some(4), "the recorded server's 4 s");
        }
        other => panic!("the recorded ACK did not bind: {other:?}"),
    }
}

#[test]
fn a_recorded_selecting_binds_the_lease() {
    let mut follower = Follower::new(WIRE);
    selected(&mut follower);
    assert_eq!(
        follower.from_wire(ACK, 1),
        Event::Ignored,
        "the same ACK again answers no request"
    );
}

#[test]
fn a_recorded_rebinding_after_an_unanswered_renewal_keeps_the_lease() {
    let mut follower = Follower::new(WIRE);
    selected(&mut follower);
    assert_eq!(follower.from_client(RENEW_UNANSWERED), Event::Nothing);
    assert_eq!(follower.from_client(REBIND), Event::Nothing);
    match follower.from_wire(REBIND_ACK, 3) {
        Event::Renewed { lease, news } => {
            assert!(!news, "the same address, router and DNS");
            assert_eq!(lease.ends, Some(3 + 4));
            assert_eq!(lease.server, SERVER);
        }
        other => panic!("the recorded rebinding ACK was not adopted: {other:?}"),
    }
}

#[test]
fn a_recorded_renewal_extends_the_lease() {
    let mut follower = Follower::new(WIRE);
    selected(&mut follower);
    let _ = follower.from_client(RENEW_UNANSWERED);
    let _ = follower.from_client(REBIND);
    let _ = follower.from_wire(REBIND_ACK, 3);
    assert_eq!(follower.from_client(RENEW), Event::Nothing);
    match follower.from_wire(RENEW_ACK, 5) {
        Event::Renewed { lease, .. } => assert_eq!(lease.ends, Some(5 + 4)),
        other => panic!("the recorded renewal ACK was not adopted: {other:?}"),
    }
}

#[test]
fn a_recorded_ack_for_another_request_is_not_adopted() {
    // The renewal's ACK, while the client's pending request is the rebinding's (another xid).
    let mut follower = Follower::new(WIRE);
    selected(&mut follower);
    let _ = follower.from_client(RENEW_UNANSWERED);
    let _ = follower.from_client(REBIND);
    assert_eq!(follower.from_wire(RENEW_ACK, 3), Event::Ignored);
    // With no request at all, the rebinding's ACK teaches nothing either.
    let mut idle = Follower::new(WIRE);
    assert_eq!(idle.from_wire(REBIND_ACK, 0), Event::Ignored);
    assert_eq!(idle.lease(), None);
}

#[test]
fn a_recorded_frame_from_another_hardware_address_teaches_nothing() {
    let mut follower = Follower::new([0x52, 0x54, 0, 0x12, 0x34, 0x57]);
    assert_eq!(follower.from_client(REQUEST), Event::Ignored);
    assert_eq!(follower.from_wire(ACK, 0), Event::Nothing);
    assert_eq!(follower.lease(), None);
}
