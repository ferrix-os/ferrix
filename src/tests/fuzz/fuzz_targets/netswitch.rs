//! Fuzz `netd`'s switch (`docs/microkernel/M8.md` §2, N.4): every frame a partition or the
//! wire can send. Beyond not panicking: no frame goes back to its sender, only the uplink's
//! frame reaches the wire, under its own address, and the wire reaches only the uplink.
//!
//! And the steering table beside it (`docs/microkernel/NATIVE-SERVICES-NET.md` §3, NET.1 to
//! NET.3): a unit's frame that may go has the wire's MAC, an address the machine has and,
//! for TCP or UDP right behind the header, one of its own ports; the wire's go to a unit
//! that is there.

#![no_main]

use ferrix_netswitch::Switch;
use ferrix_netswitch::steer::{Declared, FromWire, Held, Steering};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let Some((&count, frame)) = bytes.split_first() else {
        return;
    };
    let count = usize::from(count % 8) + 1;
    let switch = Switch::new([2, 0, 0, 0, 0, 1], count);
    assert_eq!(switch.from_wire(frame).ports & !1, 0, "the wire reached the internal link");
    for from in 0..count {
        let route = switch.from_partition(from, frame);
        assert_eq!(route.ports & (1 << from), 0, "a frame went back to its sender");
        if route.wire {
            assert_eq!(from, 0, "the internal link reached the wire");
            assert_eq!(frame.get(6..12), switch.mac(from).as_ref().map(|mac| &mac[..]));
        }
    }

    const WIRE: [u8; 6] = [2, 0, 0, 0, 0, 1];
    let held = Held {
        four: Some([10, 0, 2, 15]),
        six: Some([0x20; 16]),
    };
    let mut unit = Declared::default();
    unit.tcp[0] = 443;
    unit.udp[0] = 443;
    (unit.tcp_count, unit.udp_count) = (1, 1);
    let mut steering = Steering::new(WIRE);
    assert!(steering.declare(3, unit).is_ok());
    assert!(matches!(
        steering.from_wire(frame),
        FromWire::Eth0 | FromWire::Unit(3) | FromWire::Eth0AndEveryUnit
    ));
    let _ = steering.from_eth0(frame);
    if steering.from_unit(3, frame, held).is_ok() {
        assert_eq!(frame.get(6..12), Some(&WIRE[..]));
        match frame.get(12..14) {
            Some([0x86, 0xDD]) => {
                assert_eq!(frame.get(22..38), Some(&[0x20; 16][..]));
                match frame.get(20) {
                    Some(6 | 17) => assert_eq!(frame.get(54..56), Some(&443_u16.to_be_bytes()[..])),
                    next => assert_eq!(next, Some(&58)),
                }
            }
            Some([8, 0]) => assert_eq!(frame.get(26..30), Some(&[10, 0, 2, 15][..])),
            kind => assert_eq!(kind, Some(&[8, 6][..])),
        }
        for other in 0..3 {
            assert!(steering.from_unit(other, frame, held).is_err());
        }
    }
});
