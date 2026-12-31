//! Host tests of `certified.rs`.

extern crate std;
use std::vec::Vec;

use super::*;

fn file(count: u32) -> Vec<u8> {
    let mut bytes = Vec::from(MAGIC);
    bytes.extend_from_slice(&1_u32.to_le_bytes());
    bytes.extend_from_slice(&count.to_le_bytes());
    for index in 0..count {
        bytes.extend_from_slice(&[index as u8; 32]);
        bytes.extend_from_slice(&[0; 32]);
    }
    bytes
}

#[test]
fn reads_what_was_written() {
    let bytes = file(2);
    let list = parse(&bytes).expect("parses");
    assert_eq!(list.count(), 2);
    assert_eq!(list.digests().nth(1), Some([1; 32]));
}

#[test]
fn refuses_what_is_wrong_and_never_reads_past_the_end() {
    let good = file(2);
    for length in 0..good.len() {
        assert!(parse(&good[..length]).is_none(), "{length}");
    }
    let mut bad = good.clone();
    bad[0] = 0;
    assert!(parse(&bad).is_none());
    let mut bad = good.clone();
    bad[8] = 200;
    assert!(parse(&bad).is_none());
    let mut bad = good;
    bad[4] = 2;
    assert!(parse(&bad).is_none());
    assert!(parse(&file(MOST as u32 + 1)).is_none());
}
