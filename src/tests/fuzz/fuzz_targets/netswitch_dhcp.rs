//! Fuzz `netd`'s reading of the Linux side's DHCP lease
//! (`docs/microkernel/NATIVE-SERVICES-NET.md` §5): any frames, from the client's side and
//! the wire's in any order. Beyond not panicking: no lease is held without a REQUEST from the
//! client before it (the lease is the server's answer to the one client, NET.7), a lease's
//! address is never 0.0.0.0, and a lease ends no earlier than the time it was given. The
//! IPv6 address the same frames give (§5.4) is held to the same: none without a word from
//! the client, and never one of the link alone.

#![no_main]

use ferrix_netswitch::lease::{Event, Follower};
use libfuzzer_sys::fuzz_target;

const WIRE: [u8; 6] = [0x52, 0x54, 0, 0x12, 0x34, 0x56];

fuzz_target!(|bytes: &[u8]| {
    let mut follower = Follower::new(WIRE);
    let mut six = ferrix_netswitch::six::Follower::new(WIRE);
    let mut sent = false;
    let mut asked = false;
    let mut now = 0_u64;
    // Each record: a side byte, a little-endian u16 length, that many bytes of frame (a
    // DHCP frame is longer than 255 bytes; the seeds are recorded ones, ledger 11750 S3).
    let mut rest = bytes;
    while let [side, low, high, tail @ ..] = rest {
        let length = usize::from(u16::from_le_bytes([*low, *high])).min(tail.len());
        let (frame, after) = tail.split_at(length);
        rest = after;
        now = now.saturating_add(u64::from(*side >> 2));
        match side & 3 {
            0 => {
                six.from_client(frame);
                sent = true;
            }
            1 => six.from_wire(frame, now),
            _ => six.tick(now),
        }
        if let Some(known) = six.known() {
            assert!(sent, "an address with nothing from the client before it");
            assert!(!ferrix_netswitch::six::is_link_local(&known.address));
            assert!(
                known
                    .router
                    .is_none_or(|router| ferrix_netswitch::six::is_link_local(&router))
            );
        }
        let event = match side & 3 {
            0 => {
                let event = follower.from_client(frame);
                asked |=
                    event == Event::Nothing && ferrix_netswitch::dhcp::read_frame(frame).is_some();
                event
            }
            1 => follower.from_wire(frame, now),
            _ => follower.tick(now),
        };
        if let Event::Bound(lease) | Event::Changed { now: lease, .. } = event {
            assert!(
                asked,
                "a lease was taken with no request from the client before it"
            );
            assert_ne!(lease.address, [0; 4], "a lease of no address");
            assert!(
                lease.ends.is_none_or(|ends| ends >= now),
                "a lease that had ended when given"
            );
        }
    }
});
