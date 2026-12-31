//! Host tests of `declared.rs`.

extern crate std;
use super::{BYTES, Declared, PORTS_BYTES, TCP, UDP, encode};

fn ports() -> [u8; PORTS_BYTES] {
    let mut ports = [0_u8; PORTS_BYTES];
    ports[0] = 1;
    ports[1] = 1;
    ports[2] = 1;
    ports[4..6].copy_from_slice(&7_u16.to_le_bytes());
    ports[36..38].copy_from_slice(&443_u16.to_le_bytes());
    ports[68] = TCP;
    ports[70..72].copy_from_slice(&61_000_u16.to_le_bytes());
    ports[72..74].copy_from_slice(&61_099_u16.to_le_bytes());
    ports
}

#[test]
fn a_declaration_reads_back_as_written() {
    let message = encode(3, &ports());
    let declared = Declared::parse(&message).expect("parses");
    assert_eq!(declared.row(), 3);
    assert_eq!(declared.tcp().collect::<std::vec::Vec<_>>(), [7]);
    assert_eq!(declared.udp().collect::<std::vec::Vec<_>>(), [443]);
    assert_eq!(
        declared.spans().collect::<std::vec::Vec<_>>(),
        [(TCP, 7, 7), (UDP, 443, 443), (TCP, 61_000, 61_099)]
    );
}

#[test]
fn every_bound_is_a_refusal() {
    let good = encode(3, &ports());
    let refused = |at: usize, value: u8| {
        let mut bad = good;
        bad[at] = value;
        assert!(Declared::parse(&bad).is_none(), "byte {at} = {value}");
    };
    refused(0, b'x');
    refused(4, 2);
    refused(8, 17);
    refused(9, 2);
    refused(10, 5);
    refused(11, 1);
    refused(14, 1);
    refused(76, 1);
    refused(77, 1);
    refused(82, 1);
    refused(100, 1);
    refused(111, 1);
    let mut backwards = good;
    backwards[78..80].copy_from_slice(&62_000_u16.to_le_bytes());
    assert!(Declared::parse(&backwards).is_none());
    assert!(Declared::parse(&good[..BYTES - 1]).is_none());
    let mut longer = std::vec::Vec::from(good);
    longer.push(0);
    assert!(Declared::parse(&longer).is_none());
}
