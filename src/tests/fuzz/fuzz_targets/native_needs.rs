//! Fuzz what the partition manager asks the kernel for before it is ready, which ring 0 reads
//! once at every `personality=user` boot with a description (`docs/microkernel/FIRST-PROCESS.md`
//! §9.4, L.object.448).
//!
//! The first two bytes say what a good request asks for, and each three after them change one
//! of its bytes; last, the bytes as they are. Beyond not panicking: a request that parses has
//! what it says it has, within the bounds of the one answer; and it is, byte for byte, what
//! the manager's side writes for what was read, so nothing in it goes unread.

#![no_main]

use ferrix_native_abi::declared::{Declared, NETD_FURTHER_ENDS, PORTS_BYTES, encode};
use ferrix_native_abi::needs::compose::{Writer, given};
use ferrix_native_abi::needs::{FILE_BYTES, FILE_DATA, HEADER, NET_BYTES, parse};
use libfuzzer_sys::fuzz_target;

/// Hold what `bytes` parse as to what the writer makes of it.
fn hold(bytes: &[u8]) {
    let Some(needs) = parse(bytes) else {
        return;
    };
    let files = needs.files().count();
    assert!(files + 2 * usize::from(needs.server) + needs.nets.len() <= 64);
    assert!(needs.further <= 3 && needs.further + needs.nets.len() <= NETD_FURTHER_ENDS);
    assert_eq!(
        bytes.len(),
        HEADER + files * FILE_BYTES + needs.nets.len() * NET_BYTES
    );
    let mut again = vec![0xff; bytes.len()];
    let mut writer = Writer::new(&mut again);
    for (path, kind) in needs.files() {
        assert!(!path.is_empty() && path.iter().all(u8::is_ascii_graphic) && kind <= FILE_DATA);
        writer.file(path, kind).expect("what was read fits");
    }
    for net in needs.nets {
        assert!(Declared::parse(net).is_some());
        writer.net(net).expect("what was read fits");
    }
    let written = writer.finish((needs.scaled, needs.fixed), needs.server, needs.further);
    assert!(
        written == Some(bytes),
        "a byte of a good request is read by nobody"
    );
}

fuzz_target!(|bytes: &[u8]| {
    let _ = given(bytes);
    hold(bytes);
    let [what, how, edits @ ..] = bytes else {
        return;
    };
    let (files, nets) = (usize::from(what % 62), usize::from(how % 4));
    let mut room = vec![0; HEADER + files * FILE_BYTES + nets * NET_BYTES];
    let mut writer = Writer::new(&mut room);
    for index in 0..files {
        let name = format!("sbin/part-{index}");
        writer
            .file(name.as_bytes(), index as u32 % 3)
            .expect("there is room");
    }
    let mut ports = [0; PORTS_BYTES];
    (ports[0], ports[4]) = (1, 80);
    for row in 0..nets {
        writer
            .net(&encode(row as u16, &ports))
            .expect("there is room");
    }
    let (server, further) = (how & 4 != 0, usize::from(how >> 3 & 3));
    let length = writer
        .finish((u64::from(*how) << 20, 4096), server, further)
        .expect("there is room")
        .len();
    let mut good = room;
    good.truncate(length);
    assert_eq!(
        parse(&good).is_some(),
        files + 2 * usize::from(server) + nets <= 64
    );
    for edit in edits.chunks_exact(3) {
        let at = usize::from(u16::from_le_bytes([edit[0], edit[1]])) % good.len();
        good[at] = edit[2];
    }
    hold(&good);
});
