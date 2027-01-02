//! What a `netd` keeps for the next one ([`crate::kept`]), over the recorded exchanges.

use crate::kept::{BYTES, Known, put, read};
use crate::lease::{self, Event};
use crate::{Mac, recorded_tests as four, six, six_tests};

/// A `netd`'s page, and its end after so many writes.
struct Page {
    bytes: [u8; BYTES],
    writes: usize,
}

impl Page {
    fn new() -> Page {
        Page {
            bytes: [0; BYTES],
            writes: usize::MAX,
        }
    }

    fn put(&mut self, number: u64, wire: Mac, known: &Known) -> bool {
        put(number, wire, known, |at, bytes| {
            let Some(left) = self.writes.checked_sub(1) else {
                return false;
            };
            self.writes = left;
            self.bytes[at..at + bytes.len()].copy_from_slice(bytes);
            true
        })
    }
}

/// The recorded DHCPv4 lease, its end at second 4.
fn leased() -> Known {
    let mut follower = lease::Follower::new(four::WIRE);
    four::selected(&mut follower);
    Known {
        four: follower,
        six: six::Follower::new(four::WIRE),
    }
}

/// The recorded DHCPv6 address and its router.
fn addressed() -> Known {
    Known {
        four: lease::Follower::new(six_tests::WIRE),
        six: six_tests::holding(),
    }
}

#[test]
fn what_is_kept_reads_back_whole() {
    for (wire, known) in [(four::WIRE, leased()), (six_tests::WIRE, addressed())] {
        let mut page = Page::new();
        assert_eq!(read(&page.bytes, wire), None, "a page nobody wrote");
        assert!(page.put(1, wire, &known));
        assert_eq!(read(&page.bytes, wire), Some((1, known)));
        assert_eq!(read(&page.bytes, [9; 6]), None, "another card's");
    }
}

#[test]
fn an_answer_to_a_question_the_last_netd_carried_is_taken() {
    let mut known = leased();
    assert_eq!(known.four.from_client(four::RENEW), Event::Nothing);
    let mut page = Page::new();
    assert!(page.put(1, four::WIRE, &known));
    let (_, mut next) = read(&page.bytes, four::WIRE).expect("what was kept");
    assert!(
        matches!(
            next.four.from_wire(four::RENEW_ACK, 2),
            Event::Renewed { .. }
        ),
        "the renewal the last one saw asked for"
    );

    let mut follower = six::Follower::new(six_tests::WIRE);
    follower.from_client(&six_tests::asked(&six_tests::hex(six_tests::SOLICIT)));
    let asked = Known {
        six: follower,
        ..addressed()
    };
    assert!(page.put(2, six_tests::WIRE, &asked));
    let (_, mut next) = read(&page.bytes, six_tests::WIRE).expect("what was kept");
    assert_eq!(next.six.known(), None);
    next.six
        .from_wire(&six_tests::answered(&six_tests::hex(six_tests::REPLY)), 0);
    assert_eq!(
        next.six.known().map(|known| known.address),
        Some(six_tests::KNOWN.address)
    );
}

#[test]
fn what_ended_meanwhile_is_no_address() {
    let mut page = Page::new();
    assert!(page.put(1, four::WIRE, &leased()));
    let (_, mut next) = read(&page.bytes, four::WIRE).expect("what was kept");
    assert_eq!(next.four.tick(3), Event::Nothing);
    assert!(matches!(next.four.tick(4), Event::Gone(_)));
    assert_eq!(next.four.lease(), None);
}

/// A `netd` that ends after any of a record's writes leaves the one before it.
#[test]
fn a_netd_that_ends_while_it_keeps_leaves_the_last_record() {
    let (first, mut second) = (leased(), leased());
    assert_eq!(second.four.from_client(four::RENEW), Event::Nothing);
    for number in [2, 3] {
        for writes in 0..3 {
            let mut page = Page::new();
            for before in 1..number {
                assert!(page.put(before, four::WIRE, &first));
            }
            page.writes = writes;
            assert!(!page.put(number, four::WIRE, &second));
            assert_eq!(
                read(&page.bytes, four::WIRE),
                Some((number - 1, first)),
                "record {number} cut after {writes} writes"
            );
        }
    }
}

/// Whatever one byte becomes, reading says one of the two records or none, and no panic.
#[test]
fn a_record_with_anything_else_in_it_is_none() {
    let mut page = Page::new();
    assert!(page.put(1, four::WIRE, &leased()));
    // The record's magic, its wire, what says a lease is there, its prefix, its last byte.
    for (at, byte) in [(520, b'Z'), (524, 1), (530, 2), (535, 33), (BYTES - 1, 1)] {
        let mut broken = page.bytes;
        broken[at] = byte;
        assert_eq!(read(&broken, four::WIRE), None, "byte {at}");
    }
    for at in 0..BYTES {
        let mut broken = page.bytes;
        broken[at] = !broken[at];
        let _ = read(&broken, four::WIRE);
    }
}
