//! NEEDS and GIVEN, each side against the other, and every byte that matters spoiled.

extern crate std;

use std::vec;
use std::vec::Vec;

use super::compose::{Writer, given};
use super::*;

/// A declaration of no port.
fn net() -> [u8; NET_BYTES] {
    declared::encode(3, &[0; declared::PORTS_BYTES])
}

fn needs(files: &[(&[u8], u32)], nets: usize, server: bool, further: usize) -> Vec<u8> {
    let mut out = vec![0xff; HEADER + 80 * FILE_BYTES + 8 * NET_BYTES];
    let mut writer = Writer::new(&mut out);
    for &(path, kind) in files {
        writer.file(path, kind).expect("there is room");
    }
    for _ in 0..nets {
        writer.net(&net()).expect("there is room");
    }
    writer
        .finish((128 << 20, 12 << 12), server, further)
        .expect("it is whole")
        .to_vec()
}

/// Verifies: L.object.448
#[test]
fn what_is_needed_reads_back_as_it_was_written() {
    let files: [(&[u8], u32); 3] = [
        (b"sbin/btrfsd", FILE_IMAGE),
        (b"lib/work", FILE_HANDED),
        (b"share/table", FILE_DATA),
    ];
    let bytes = needs(&files, 2, true, 3);
    let read = parse(&bytes).expect("it is one");
    assert_eq!(read.files().collect::<Vec<_>>(), files);
    assert_eq!((read.scaled, read.fixed), (128 << 20, 12 << 12));
    assert_eq!((read.server, read.further), (true, 3));
    assert_eq!(read.nets, [net(); 2]);
    // And nothing at all.
    let bytes = needs(&[], 0, false, 0);
    let read = parse(&bytes).expect("it is one");
    assert_eq!((read.files().count(), read.nets.len()), (0, 0));
    assert!(!read.server && read.further == 0);
}

/// Verifies: L.object.448
#[test]
fn a_need_that_is_not_whole_or_past_a_bound_is_none() {
    let files: [(&[u8], u32); 2] = [(b"a", FILE_IMAGE), (b"b", FILE_DATA)];
    let good = needs(&files, 1, true, 1);
    assert!(parse(&good).is_some());
    for length in 0..good.len() {
        assert_eq!(parse(&good[..length]), None, "cut at {length}");
    }
    let mut long = good.clone();
    long.push(0);
    assert_eq!(parse(&long), None);
    let second = HEADER + FILE_BYTES;
    for (at, byte, what) in [
        (0, b'x', "the magic"),
        (4, 2, "the version"),
        (24, 1, "fewer files than there are"),
        (24, 3, "more"),
        (27, 1, "a count past all memory"),
        (28, 0, "fewer nets"),
        (28, 2, "more"),
        (32, 2, "a server that is neither"),
        (36, 4, "more partitions than one request names"),
        (39, 1, "far more"),
        (HEADER, 0, "no path"),
        (HEADER + 1, b'\n', "a line's end in a path"),
        (HEADER + 30, b'x', "a byte behind a path's end"),
        (second + PATH_BYTES, 3, "an unknown kind"),
        (second + PATH_BYTES + 4, 1, "a word that is zero"),
    ] {
        let mut bad = good.clone();
        bad[at] = byte;
        assert_eq!(parse(&bad), None, "{what}");
    }
    // Nor one whose unit's declaration is none.
    let mut odd = good;
    *odd.last_mut().expect("there is one") = 1;
    assert_eq!(parse(&odd), None);
}

/// Verifies: L.object.448
#[test]
fn what_one_answer_cannot_hold_is_none() {
    let most = CHANNEL_MAX_HANDLES;
    let one: (&[u8], u32) = (b"a", FILE_IMAGE);
    assert!(parse(&needs(&vec![one; most], 0, false, 3)).is_some());
    assert!(parse(&needs(&vec![one; most + 1], 0, false, 0)).is_none());
    assert!(parse(&needs(&vec![one; most - 2], 0, true, 0)).is_some());
    assert!(parse(&needs(&vec![one; most - 1], 0, true, 0)).is_none());
    assert!(parse(&needs(&vec![one; most - 3], 1, true, 0)).is_some());
    assert!(parse(&needs(&vec![one; most - 2], 1, true, 0)).is_none());
    // And no more ends than devmgr keeps for netd.
    let ends = declared::NETD_FURTHER_ENDS;
    assert!(parse(&needs(&[], ends - 1, false, 1)).is_some());
    assert!(parse(&needs(&[], ends, false, 1)).is_none());
}

/// Verifies: L.object.448
#[test]
fn the_answers_share_reads_back() {
    let said = answer((96 << 20) + 5);
    assert_eq!(given(&said), Some(96 << 20));
    assert_eq!(given(&said[..7]), None);
    let mut bad = said;
    bad[0] = 0;
    assert_eq!(given(&bad), None);
}

#[test]
fn a_file_behind_a_net_is_not_written() {
    let mut out = [0; HEADER + FILE_BYTES + NET_BYTES];
    let mut writer = Writer::new(&mut out);
    writer.net(&net()).expect("there is room");
    assert_eq!(writer.file(b"a", FILE_IMAGE), None);
}
