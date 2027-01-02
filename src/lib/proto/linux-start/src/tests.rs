//! The hand-over and the archive's reader.

extern crate std;

use std::format;
use std::vec::Vec;

use ferrix_cpio::MAX_HEAD;
use ferrix_native_abi::asked::{NUMBERS_AT, Numbers, PAGE_BYTES};
use ferrix_native_abi::handle::Handle;

use crate::{Found, MOST_HANDLES, find, given, message, named, taken, written};

/// What the kernel gives the machine's partition, but that there is no file server.
const GIVEN: Numbers = Numbers {
    region: 21,
    job: 22,
    archive: 23,
    debug_log: 24,
    console: 25,
    devmgr: 26,
    cores: 27,
    files: 0,
    net_cores: 29,
    never: 0,
    archive_bytes: 1234,
    frames: 5678,
};

fn marked() -> Numbers {
    let one = |number: u32| u32::from(number != 0);
    Numbers {
        region: 1,
        job: 1,
        archive: 1,
        debug_log: 1,
        console: 1,
        devmgr: 1,
        cores: 1,
        files: one(GIVEN.files),
        net_cores: 1,
        ..GIVEN
    }
}

fn handles(count: u32) -> Vec<Handle> {
    (0..count).map(|index| Handle(700 + index)).collect()
}

#[test]
fn each_handle_comes_to_the_place_it_was_named_in() {
    let page = [7; PAGE_BYTES];
    let sent = message(&page, &GIVEN);
    assert_eq!(sent, written(&page, &marked()), "marks and the two figures");
    let size = size_of::<Numbers>();
    assert_eq!(sent[..NUMBERS_AT], page[..NUMBERS_AT]);
    assert_eq!(sent[NUMBERS_AT + size..], page[NUMBERS_AT + size..]);
    let came = taken(&marked(), &handles(8)).expect("eight handles for eight marks");
    assert_eq!(named(&came), [700, 701, 702, 703, 704, 705, 706, 0, 707]);
    assert_eq!((came.archive_bytes, came.frames), (1234, 5678));
}

#[test]
fn the_numbers_written_are_the_numbers_read() {
    let all = Numbers {
        files: 28,
        never: 30,
        archive_bytes: u64::MAX - 1,
        frames: 1 << 40,
        ..GIVEN
    };
    assert_eq!(given(&written(&[7; PAGE_BYTES], &all)), all);
    assert_eq!(given(&message(&[7; PAGE_BYTES], &GIVEN)), marked());
}

#[test]
fn a_mark_without_its_handle_or_a_handle_without_its_mark_is_no_start() {
    for count in 0..=MOST_HANDLES as u32 {
        let came = taken(&marked(), &handles(count));
        assert_eq!(came.is_some(), count == 8, "{count} handles");
    }
    let number = Numbers {
        job: 22,
        ..marked()
    };
    assert_eq!(taken(&number, &handles(8)), None, "a number is no mark");
    let never = Numbers {
        never: 1,
        ..marked()
    };
    assert_eq!(taken(&never, &handles(8)), None, "never");
    let mut none = handles(8);
    none[3] = Handle(0);
    assert_eq!(taken(&marked(), &none), None, "a handle that is none");
}

/// A `newc` entry, its data padded.
fn entry(name: &str, mode: u32, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::from(
        format!(
            "070701{:08x}{mode:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{name}\0",
            1,
            0,
            0,
            1,
            0,
            data.len(),
            0,
            0,
            0,
            0,
            name.len() + 1,
            0
        )
        .as_bytes(),
    );
    out.resize(out.len().next_multiple_of(4), 0);
    out.extend_from_slice(data);
    out.resize(out.len().next_multiple_of(4), 0);
    out
}

fn look(archive: &[u8], name: &str) -> Option<Found> {
    let mut part = [0; MAX_HEAD];
    find(archive.len(), name, &mut part, |offset, into| {
        archive
            .get(offset..offset + into.len())
            .is_some_and(|from| {
                into.copy_from_slice(from);
                true
            })
    })
}

#[test]
fn a_file_is_found_where_it_is_and_only_a_file() {
    const FILE: u32 = 0o100_755;
    let mut archive = entry("sbin", 0o040_755, &[]);
    archive.extend(entry("lib/large", FILE, &[3; 20_000]));
    archive.extend(entry("sbin/linuxd", 0o120_777, b"elsewhere"));
    archive.extend(entry("sbin/linuxd", FILE, b"the image"));
    archive.extend(entry("TRAILER!!!", 0, &[]));
    let found = look(&archive, "sbin/linuxd").expect("the file, past the link");
    assert_eq!(
        archive.get(found.at..found.at + found.length),
        Some(&b"the image"[..])
    );
    assert_eq!(look(&archive, "sbin/ninit"), None);
    assert_eq!(look(&archive, "sbin"), None, "a directory");
    for cut in 0..archive.len() {
        let found = look(&archive[..cut], "sbin/linuxd");
        assert!(
            found.is_none_or(|found| found.at + found.length <= cut),
            "{cut}"
        );
    }
}
