//! OPEN and ASK, each side against the other, and every byte that matters spoiled.

extern crate std;

use std::vec;
use std::vec::Vec;

use super::compose::{header, opened, record};
use super::*;
use crate::lift::{DeviceFact, RESERVED_AT};

const PAGE: [u8; PAGE_BYTES] = [0x5a; PAGE_BYTES];

fn first<'a>() -> Asked<'a> {
    Asked {
        image: b"sbin/linuxd",
        frames: 0,
        page: &PAGE,
    }
}

fn further<'a>() -> Asked<'a> {
    Asked {
        frames: 4096,
        ..first()
    }
}

fn ask(behind: &[u8], lets_go: bool, all: &[Asked<'_>]) -> Vec<u8> {
    let mut out = vec![0xff; ASK_HEADER + all.len() * ASKED_BYTES];
    assert_eq!(
        header(&mut out, all.len(), (behind, b"sbin/devmgr"), lets_go),
        Some(out.len())
    );
    for (index, asked) in all.iter().enumerate() {
        record(&mut out, index, asked).expect("there is room");
    }
    out
}

/// Verifies: L.object.439
#[test]
fn a_request_reads_back_as_it_was_written() {
    for count in 1..=MOST {
        let mut all = vec![further(); count];
        all[0] = first();
        let bytes = ask(b"sbin/.native-end", count == 1, &all);
        let read = parse(&bytes).expect("it is one");
        assert_eq!(
            (read.behind, read.devmgr, read.lets_go),
            (&b"sbin/.native-end"[..], &b"sbin/devmgr"[..], count == 1)
        );
        assert_eq!(read.partitions().collect::<Vec<_>>(), all);
    }
    // A figure for the machine's own partition, which keeps the whole archive.
    let bytes = ask(b"", false, &[further()]);
    let read = parse(&bytes).expect("it is one");
    assert_eq!((read.behind, read.lets_go), (&b""[..], false));
    assert_eq!(read.partitions().collect::<Vec<_>>(), [further()]);
    // And no `devmgr`.
    let mut bytes = bytes;
    bytes[DEVMGR_AT..DEVMGR_AT + PATH_BYTES].fill(0);
    assert_eq!(parse(&bytes).expect("it is one").devmgr, b"");
}

/// Verifies: L.object.439
#[test]
fn a_request_that_is_not_whole_or_says_what_it_may_not_is_none() {
    let good = ask(b"a", false, &[first(), further()]);
    assert!(parse(&good).is_some());
    for length in 0..good.len() {
        assert_eq!(parse(&good[..length]), None, "cut at {length}");
    }
    let mut long = good.clone();
    long.push(0);
    assert_eq!(parse(&long), None);
    let with = |at: usize, byte: u8| {
        let mut bad = good.clone();
        bad[at] = byte;
        parse(&bad).is_some()
    };
    let second = ASK_HEADER + ASKED_BYTES;
    for (at, byte, what) in [
        (0, b'x', "the magic"),
        (4, 1, "the version"),
        (8, 0, "no partition"),
        (8, 1, "fewer than there are"),
        (8, 5, "too many"),
        (12, LETS_GO as u8, "an archive let go that two hold"),
        (12, 2, "an unknown flag"),
        (BEHIND_AT + 40, b'x', "a byte behind a path's end"),
        (DEVMGR_AT + 40, b'x', "a byte behind devmgr's path's end"),
        (ASK_HEADER, 0, "an empty path with bytes behind it"),
        (BEHIND_AT, b'\n', "a line's end in a path"),
        (DEVMGR_AT + 2, 0x1b, "an escape in devmgr's path"),
        (ASK_HEADER + 2, b' ', "a space in an image's path"),
        (second + 2, 0xc3, "a byte past ASCII in an image's path"),
        (ASK_HEADER + 40, b'x', "a byte behind an image's path's end"),
        (
            second + PATH_BYTES + 1,
            0,
            "a second that asks for the rest",
        ),
    ] {
        assert!(!with(at, byte), "{what}");
    }
    // No NUL in a path's field: its end is not known. Nor is no image one.
    for (at, byte) in [
        (BEHIND_AT, b'x'),
        (DEVMGR_AT, b'x'),
        (ASK_HEADER, b'x'),
        (second, 0),
    ] {
        let mut bad = good.clone();
        bad[at..at + PATH_BYTES].fill(byte);
        assert_eq!(parse(&bad), None);
    }
    // The page is not judged.
    assert!(with(ASK_HEADER + PAGE_AT, 0));
}

/// Verifies: L.object.444
#[test]
fn the_kernels_numbers_lie_in_memory_as_it_writes_them() {
    let said = Numbers {
        region: 1,
        job: 2,
        archive: 3,
        debug_log: 4,
        console: 5,
        devmgr: 6,
        cores: 7,
        files: 8,
        net_cores: 9,
        never: 0,
        archive_bytes: 10,
        frames: 11,
    };
    let bytes = said.to_bytes();
    let words: Vec<u32> = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|four| u32::from_le_bytes(*four))
        .collect();
    assert_eq!(words, [1, 2, 3, 4, 5, 6, 7, 8, 9, 0, 10, 0, 11, 0]);
    assert_eq!(core::mem::offset_of!(Numbers, archive_bytes), 40);
    assert!(
        NUMBERS_AT + bytes.len() <= RESERVED_AT,
        "clear of a boot page's ports"
    );
}

/// Verifies: L.object.438
#[test]
fn what_the_kernel_says_first_reads_back() {
    let line = b"ferrix.root=tmpfs quiet";
    let facts = [DeviceFact {
        location: 0x10,
        vendor: 0x8086,
        ..DeviceFact::default()
    }; 3];
    let mut bytes = open(77, 4, 3, line.len() as u32).to_vec();
    bytes.extend_from_slice(&[9; RESERVED_BYTES]);
    bytes.extend_from_slice(line);
    for fact in facts {
        bytes.extend_from_slice(&fact.to_bytes());
    }
    let said = opened(&bytes).expect("it is one");
    assert_eq!((said.wall_clock, said.processors), (77, 4));
    assert_eq!(
        (said.ports, said.line),
        (&[9; RESERVED_BYTES][..], &line[..])
    );
    assert_eq!(said.facts.len(), 3 * DeviceFact::BYTES);
    for length in 0..bytes.len() {
        assert_eq!(opened(&bytes[..length]), None, "cut at {length}");
    }
    bytes[28] = 1;
    assert_eq!(opened(&bytes), None);
}

#[test]
fn a_path_past_its_field_is_not_written() {
    let mut out = ask(b"", false, &[first()]);
    let long = [b'x'; PATH_BYTES];
    let bad = Asked {
        image: &long,
        ..first()
    };
    assert_eq!(record(&mut out, 0, &bad), None);
    assert_eq!(header(&mut out, 1, (&long, b""), false), None);
    assert_eq!(header(&mut out, 1, (b"", &long), false), None);
    assert_eq!(record(&mut out, 1, &first()), None, "no room for a second");
}
