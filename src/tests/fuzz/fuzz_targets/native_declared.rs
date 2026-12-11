//! Fuzz a native service unit's `FXSP` declaration as `netd` takes it
//! (`docs/microkernel/NATIVE-SERVICES-NET.md` §2, NET.4; ledger 11750 S2): the first byte
//! says who wrote the rest, the kernel (0) or a process.
//!
//! Beyond not panicking: nothing a process wrote is a declaration; a declaration that parses
//! is within its bounds and is, byte for byte, what the kernel's encoder writes for its row
//! and ports; and no later message on the pair is a declaration.

#![no_main]

use ferrix_native_abi::declared::{self, MOST_PORTS, MOST_RANGES, PORTS_AT, PORTS_BYTES};
use ferrix_netswitch::unit::{Refused, Writer, first, later};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let [who, message @ ..] = bytes else {
        return;
    };
    let writer = if *who == 0 {
        Writer { process: 0, job: 0 }
    } else {
        Writer {
            process: u64::from(*who),
            job: u64::from(*who >> 4),
        }
    };
    match first(writer, message) {
        Ok(taken) => {
            assert!(writer.is_kernel(), "a process's message taken as a declaration");
            assert!(taken.tcp().count() <= MOST_PORTS);
            assert!(taken.udp().count() <= MOST_PORTS);
            assert!(taken.ranges().count() <= MOST_RANGES);
            for (protocol, first, last) in taken.ranges() {
                assert!(protocol == declared::TCP || protocol == declared::UDP);
                assert!(first != 0 && first <= last);
            }
            assert!(taken.tcp().chain(taken.udp()).all(|port| port != 0));
            let ports: [u8; PORTS_BYTES] = message
                .get(PORTS_AT..PORTS_AT + PORTS_BYTES)
                .and_then(|ports| ports.try_into().ok())
                .expect("a declaration holds its ports");
            assert_eq!(
                declared::encode(taken.row(), &ports)[..],
                message[..],
                "a declaration is what the kernel's encoder writes"
            );
        }
        Err(Refused::NotTheKernels) => assert!(!writer.is_kernel()),
        Err(_) => assert!(writer.is_kernel()),
    }
    if message.starts_with(&declared::MAGIC) {
        assert_eq!(later(message), Err(Refused::DeclaredAgain));
    }
});
