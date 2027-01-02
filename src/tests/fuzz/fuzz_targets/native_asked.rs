//! Fuzz the partition manager's request for partitions, which ring 0 reads once at every
//! `personality=user` boot (`docs/microkernel/FIRST-PROCESS.md` §3.1, L.object.439).
//!
//! A request is over 4 KiB and its length is fixed by its count, so bytes alone would never be
//! one: the first says how many partitions a good request names and how it says so, and each
//! three after it change one of its bytes. Last, the bytes as they are.
//!
//! Beyond not panicking: a request that parses names one to four, each with a path, the first
//! alone asking for the rest; and it is, byte for byte, what the manager's side writes for
//! what was read, so nothing in it goes unread.

#![no_main]

use ferrix_native_abi::asked::compose::{header, opened, record};
use ferrix_native_abi::asked::{ASK_HEADER, ASKED_BYTES, Asked, MOST, PAGE_BYTES, parse};
use libfuzzer_sys::fuzz_target;

/// Hold what `bytes` parse as to what the writer makes of it.
fn hold(bytes: &[u8]) {
    let Some(ask) = parse(bytes) else {
        return;
    };
    let count = ask.count();
    assert!((1..=MOST).contains(&count));
    assert!(!ask.lets_go || count == 1);
    let mut again = vec![0; bytes.len()];
    let paths = (ask.behind, ask.devmgr);
    assert_eq!(header(&mut again, count, paths, ask.lets_go), Some(bytes.len()));
    for (index, asked) in ask.partitions().enumerate() {
        assert!(!asked.image.is_empty());
        assert!(index == 0 || asked.frames != 0);
        record(&mut again, index, &asked).expect("what was read fits where it was");
    }
    assert!(again == bytes, "a byte of a good request is read by nobody");
}

fuzz_target!(|bytes: &[u8]| {
    let _ = opened(bytes);
    hold(bytes);
    let [how, edits @ ..] = bytes else {
        return;
    };
    let count = usize::from(how % 4) + 1;
    let behind: &[u8] = if how & 4 == 0 { b"" } else { b"sbin/.native-end" };
    let mut good = vec![0; ASK_HEADER + count * ASKED_BYTES];
    let devmgr: &[u8] = if how & 16 == 0 { b"sbin/devmgr" } else { b"" };
    let _ = header(&mut good, count, (behind, devmgr), count == 1 && how & 8 != 0);
    for index in 0..count {
        let asked = Asked {
            image: b"sbin/linuxd",
            frames: if index == 0 { 0 } else { 4096 },
            page: &[*how; PAGE_BYTES],
        };
        let _ = record(&mut good, index, &asked);
    }
    assert!(parse(&good).is_some());
    for edit in edits.chunks_exact(3) {
        let at = usize::from(u16::from_le_bytes([edit[0], edit[1]])) % good.len();
        good[at] = edit[2];
    }
    hold(&good);
});
