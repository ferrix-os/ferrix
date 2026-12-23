//! Host tests: L.object.330's refusals, one volume per channel, and a grant's
//! channel: rooted at its directory and, when read-only, refusing every change
//! (`docs/microkernel/BTRFSD-GRANTS.md` G.6, G.7; L.btrfs.131, 132, written in
//! `docs/microkernel/BTRFSD.md`).

extern crate std;

use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;

use ferrix_linux_abi::errno::Errno;
use ferrix_vfs::{FileSystem, FileType};

use crate::client::write_whole;
use crate::server::{Access, Slot, Volume};
use crate::wire::{
    ANSWER_BYTES, Answer, DiskUp, FIRST_NODE, FORGET_MOST, MAX_NODES, Malformed, Op,
    REQUEST_HEADER, REQUEST_MAX, Request, SET_ATTR_BYTES, SLOT_BYTES, decode_dirent,
    encode_set_attr,
};

struct Memory(Vec<u8>);

impl Slot for Memory {
    fn read(&self, offset: usize, out: &mut [u8]) -> bool {
        match offset
            .checked_add(out.len())
            .and_then(|end| self.0.get(offset..end))
        {
            Some(bytes) => {
                out.copy_from_slice(bytes);
                true
            }
            None => false,
        }
    }

    fn write(&mut self, offset: usize, bytes: &[u8]) -> bool {
        match offset
            .checked_add(bytes.len())
            .and_then(|end| self.0.get_mut(offset..end))
        {
            Some(place) => {
                place.copy_from_slice(bytes);
                true
            }
            None => false,
        }
    }
}

#[derive(Debug)]
struct Still;

impl ferrix_vfs::Clock for Still {
    fn now(&self) -> ferrix_vfs::Timespec {
        ferrix_vfs::Timespec::default()
    }
}

fn tmpfs() -> Arc<dyn FileSystem> {
    ferrix_vfs::tmpfs::Tmpfs::new(
        1,
        Arc::new(Still),
        Arc::new(ferrix_vfs::tmpfs::HeapStorage::new(1 << 30)),
        0o755,
    )
    .expect("a tmpfs")
}

fn slot() -> Memory {
    Memory(vec![0; SLOT_BYTES])
}

fn ask(volume: &mut Volume, request: Request<'_>, slot: &mut Memory) -> Answer {
    let mut bytes = [0; REQUEST_MAX];
    let length = request.encode(&mut bytes).expect("it fits");
    volume.serve(&bytes[..length], slot)
}

fn made(volume: &mut Volume, name: &'static [u8], mode: u32, slot: &mut Memory) -> u32 {
    let answer = ask(
        volume,
        Request {
            a: 0o644,
            c: mode,
            name,
            ..Request::new(Op::Create, FIRST_NODE)
        },
        slot,
    );
    assert_eq!(answer.status, 0, "{name:?}");
    answer.node
}

const REGULAR: u32 = FileType::Regular.mode_bits();
const DIRECTORY: u32 = FileType::Directory.mode_bits();

#[test]
fn a_file_is_made_written_read_and_listed() {
    let mut volume = Volume::new(tmpfs());
    let mut slot = slot();
    let file = made(&mut volume, b"hello", REGULAR, &mut slot);
    assert!(slot.write(0, b"bytes"));
    let wrote = ask(
        &mut volume,
        Request {
            b: 5,
            ..Request::new(Op::Write, file)
        },
        &mut slot,
    );
    assert_eq!((wrote.status, wrote.value), (0, 5));
    assert_eq!(wrote.attr.map(|attr| attr.size), Some(5));
    slot.0.fill(0);
    let read = ask(
        &mut volume,
        Request {
            b: 64,
            ..Request::new(Op::Read, file)
        },
        &mut slot,
    );
    assert_eq!(read.value, 5);
    assert_eq!(&slot.0[..5], b"bytes");
    let list = ask(
        &mut volume,
        Request {
            a: ferrix_vfs::FIRST_CURSOR,
            ..Request::new(Op::ReadDir, FIRST_NODE)
        },
        &mut slot,
    );
    let (_, _, kind, name, took) = decode_dirent(&slot.0[..list.value as usize]).expect("an entry");
    assert_eq!((kind, name, took), (FileType::Regular, &b"hello"[..], 25));
}

#[test]
fn every_length_is_compared() {
    let mut bytes = [0; REQUEST_MAX];
    let length = Request {
        name: b"name",
        ..Request::new(Op::Lookup, 1)
    }
    .encode(&mut bytes)
    .expect("it fits");
    assert!(Request::decode(&bytes[..length]).is_ok());
    assert_eq!(
        Request::decode(&bytes[..length - 1]),
        Err(Malformed::Length)
    );
    assert_eq!(
        Request::decode(&bytes[..length + 1]),
        Err(Malformed::Length)
    );
    assert_eq!(
        Request::decode(&bytes[..REQUEST_HEADER - 1]),
        Err(Malformed::Length)
    );
    bytes[0] = 99;
    assert_eq!(Request::decode(&bytes[..length]), Err(Malformed::Op));
    bytes[0] = Op::Lookup as u8;
    bytes[32] = 0xFF;
    bytes[33] = 0xFF;
    assert_eq!(Request::decode(&bytes[..length]), Err(Malformed::Name));
}

#[test]
fn a_bad_name_is_refused() {
    let mut bytes = [0; REQUEST_MAX];
    for name in [&b"a/b"[..], b"a\0b", b".", b".."] {
        let length = Request {
            name,
            ..Request::new(Op::Lookup, 1)
        }
        .encode(&mut bytes)
        .expect("it fits");
        assert_eq!(
            Request::decode(&bytes[..length]),
            Err(if matches!(name, b"." | b"..") {
                Malformed::DotLookup
            } else {
                Malformed::Name
            }),
            "{name:?}"
        );
    }
    let mut volume = Volume::new(tmpfs());
    let mut memory = slot();
    let no_name = ask(
        &mut volume,
        Request::new(Op::Lookup, FIRST_NODE),
        &mut memory,
    );
    assert_eq!(no_name.status, u32::from(Errno::EINVAL.0));
}

#[test]
fn a_bad_node_a_length_past_the_slot_and_an_offset_overflow_are_refused() {
    let mut volume = Volume::new(tmpfs());
    let mut memory = slot();
    let file = made(&mut volume, b"f", REGULAR, &mut memory);
    let bad = u32::from(Errno::EBADF.0);
    for node in [0, 77, u32::MAX] {
        assert_eq!(
            ask(&mut volume, Request::new(Op::GetAttr, node), &mut memory).status,
            bad
        );
    }
    let past = ask(
        &mut volume,
        Request {
            b: SLOT_BYTES as u64 + 1,
            ..Request::new(Op::Read, file)
        },
        &mut memory,
    );
    assert_eq!(past.status, u32::from(Errno::EINVAL.0));
    // Whatever the filesystem says, and never a panic.
    let far = ask(
        &mut volume,
        Request {
            a: u64::MAX,
            b: 16,
            ..Request::new(Op::Write, file)
        },
        &mut memory,
    );
    assert_ne!(far.status, 0);
    let forgot = ask(
        &mut volume,
        Request::new(Op::Forget, FIRST_NODE),
        &mut memory,
    );
    assert_ne!(forgot.status, 0, "the root is the channel's");
    assert_eq!(
        ask(&mut volume, Request::new(Op::Forget, file), &mut memory).status,
        0
    );
    assert_eq!(
        ask(&mut volume, Request::new(Op::GetAttr, file), &mut memory).status,
        bad
    );
}

#[test]
fn one_channels_node_means_nothing_on_another() {
    let mut one = Volume::new(tmpfs());
    let mut other = Volume::new(tmpfs());
    let mut memory = slot();
    let file = made(&mut one, b"mine", REGULAR, &mut memory);
    let answer = ask(&mut other, Request::new(Op::GetAttr, file), &mut memory);
    assert_eq!(answer.status, u32::from(Errno::EBADF.0));
}

#[test]
fn the_table_has_a_bound_and_a_forgotten_slot_comes_back() {
    let mut volume = Volume::new(tmpfs());
    let mut memory = slot();
    let dir = made(&mut volume, b"d", DIRECTORY, &mut memory);
    let mut last = 0;
    for _ in 0..MAX_NODES {
        let looked = ask(
            &mut volume,
            Request {
                name: b"d",
                ..Request::new(Op::Lookup, FIRST_NODE)
            },
            &mut memory,
        );
        if looked.status != 0 {
            assert_eq!(looked.status, u32::from(Errno::ENFILE.0));
            assert_eq!(
                ask(&mut volume, Request::new(Op::Forget, last), &mut memory).status,
                0
            );
            let again = ask(
                &mut volume,
                Request {
                    name: b"d",
                    ..Request::new(Op::Lookup, FIRST_NODE)
                },
                &mut memory,
            );
            assert_eq!((again.status, again.node), (0, last));
            let _ = dir;
            return;
        }
        last = looked.node;
    }
    panic!("no bound");
}

#[test]
fn the_slot_is_read_once_into_this_sides_memory() {
    // A set of attributes whose bits are none of the form's: refused, not guessed.
    let mut volume = Volume::new(tmpfs());
    let mut memory = slot();
    memory.0[..4].copy_from_slice(&u32::MAX.to_le_bytes());
    let answer = ask(
        &mut volume,
        Request::new(Op::SetAttr, FIRST_NODE),
        &mut memory,
    );
    assert_eq!(answer.status, u32::from(Errno::EINVAL.0));
    let good = encode_set_attr(&ferrix_vfs::SetAttributes {
        permissions: Some(0o700),
        ..Default::default()
    });
    assert_eq!(good.len(), SET_ATTR_BYTES);
    memory.0[..SET_ATTR_BYTES].copy_from_slice(&good);
    let answer = ask(
        &mut volume,
        Request::new(Op::SetAttr, FIRST_NODE),
        &mut memory,
    );
    assert_eq!(answer.attr.map(|attr| attr.permissions), Some(0o700));
}

#[test]
fn answers_and_events_go_through_their_forms() {
    let mut volume = Volume::new(tmpfs());
    let root = volume.root_answer();
    let bytes = root.encode();
    assert_eq!(bytes.len(), ANSWER_BYTES);
    assert_eq!(Answer::decode(&bytes), Some(root));
    assert_eq!(Answer::decode(&bytes[1..]), None);
    let up = DiskUp {
        name: *b"vda\0\0\0\0\0",
        sectors: 7,
        sector_size: 512,
        flags: 3,
        location: 0x18,
        max_sectors: 256,
    };
    assert_eq!(DiskUp::decode(&up.encode()), Some(up));
    assert_eq!(DiskUp::decode(&[0; 3]), None);
    let mut memory = slot();
    // Hostile bytes never panic.
    for seed in 0..512_u32 {
        let noise: Vec<u8> = (0..seed % 80)
            .map(|at| (seed.wrapping_mul(at + 31) >> 3) as u8)
            .collect();
        let _ = volume.serve(&noise, &mut memory);
    }
}

/// A volume with `/site/www` and, beside the granted directory, a file that no
/// grant of `site/www` may reach: `/outside`, holding `MARKER`, and
/// `/site/secret`.
fn granted_tree() -> Arc<dyn FileSystem> {
    let filesystem = tmpfs();
    let mut whole = Volume::new(Arc::clone(&filesystem));
    let mut memory = slot();
    let outside = made(&mut whole, b"outside", REGULAR, &mut memory);
    assert!(memory.write(0, b"MARKER"));
    let wrote = ask(
        &mut whole,
        Request {
            b: 6,
            ..Request::new(Op::Write, outside)
        },
        &mut memory,
    );
    assert_eq!(wrote.status, 0);
    let site = made(&mut whole, b"site", DIRECTORY, &mut memory);
    for (name, kind) in [(&b"www"[..], DIRECTORY), (b"secret", REGULAR)] {
        let inner = ask(
            &mut whole,
            Request {
                a: 0o755,
                c: kind,
                name,
                ..Request::new(Op::Create, site)
            },
            &mut memory,
        );
        assert_eq!(inner.status, 0);
    }
    filesystem
}

fn status(errno: Errno) -> u32 {
    u32::from(errno.0)
}

/// What `request`, encoded with `.` or `..` in the name the wire would carry,
/// decodes to: the encoder writes any name, and the decoder refuses it.
fn served_raw(volume: &mut Volume, request: Request<'_>, memory: &mut Memory) -> Answer {
    let mut bytes = [0; REQUEST_MAX];
    let length = request.encode(&mut bytes).expect("it fits");
    volume.serve(&bytes[..length], memory)
}

#[test]
fn a_grants_first_node_is_its_directory_and_nothing_above_it_is_named() {
    let filesystem = granted_tree();
    let mut volume =
        Volume::rooted(Arc::clone(&filesystem), b"site/www", Access::ReadWrite).expect("rooted");
    let mut memory = slot();
    let www = filesystem
        .root()
        .lookup(b"site")
        .and_then(|site| site.lookup(b"www"))
        .expect("www");
    let root = volume.root_answer();
    assert_eq!(root.node, FIRST_NODE);
    assert_eq!(root.attr.map(|attr| attr.ino), Some(www.metadata().ino));
    // Nothing of the granted directory's parent or the volume's root by name.
    for name in [&b"outside"[..], b"secret", b"www", b"site"] {
        let looked = ask(
            &mut volume,
            Request {
                name,
                ..Request::new(Op::Lookup, FIRST_NODE)
            },
            &mut memory,
        );
        assert_eq!(looked.status, status(Errno::ENOENT), "{name:?}");
    }
    // `.` and `..` as any name of any op, here as on every channel: refused as
    // malformed before an op reads them (wire::name_is_good).
    for name in [&b"."[..], b".."] {
        let looked = served_raw(
            &mut volume,
            Request {
                name,
                ..Request::new(Op::Lookup, FIRST_NODE)
            },
            &mut memory,
        );
        assert_eq!(looked.status, status(Errno::ENOENT), "{name:?}");
        for op in [Op::Create, Op::Link, Op::Unlink, Op::Rmdir, Op::Rename] {
            let first = served_raw(
                &mut volume,
                Request {
                    name,
                    second: b"x",
                    c: REGULAR,
                    a: u64::from(FIRST_NODE),
                    ..Request::new(op, FIRST_NODE)
                },
                &mut memory,
            );
            assert_eq!(first.status, status(Errno::EINVAL), "{op:?} {name:?}");
            let second = served_raw(
                &mut volume,
                Request {
                    name: b"x",
                    second: name,
                    a: u64::from(FIRST_NODE),
                    ..Request::new(op, FIRST_NODE)
                },
                &mut memory,
            );
            assert_eq!(
                second.status,
                status(Errno::EINVAL),
                "{op:?} second {name:?}"
            );
        }
    }
    // A file made through the grant is in the granted directory, nowhere else.
    let file = made(&mut volume, b"page", REGULAR, &mut memory);
    assert!(www.lookup(b"page").is_ok());
    assert!(filesystem.root().lookup(b"page").is_err());
    // The granted directory is the channel's: it is never forgotten.
    assert_ne!(
        ask(
            &mut volume,
            Request::new(Op::Forget, FIRST_NODE),
            &mut memory
        )
        .status,
        0
    );
    let _ = file;
}

#[test]
fn a_grants_node_numbers_name_nothing_on_another_grants_channel() {
    let filesystem = granted_tree();
    let mut one =
        Volume::rooted(Arc::clone(&filesystem), b"site/www", Access::ReadWrite).expect("rooted");
    let mut other =
        Volume::rooted(Arc::clone(&filesystem), b"site/www", Access::ReadOnly).expect("rooted");
    let mut memory = slot();
    let file = made(&mut one, b"mine", REGULAR, &mut memory);
    assert_ne!(file, FIRST_NODE);
    let answer = ask(&mut other, Request::new(Op::GetAttr, file), &mut memory);
    assert_eq!(answer.status, status(Errno::EBADF));
}

#[test]
fn the_walk_to_a_granted_directory_refuses_a_missing_one_a_file_and_a_symlink() {
    let filesystem = granted_tree();
    let mut whole = Volume::new(Arc::clone(&filesystem));
    let mut memory = slot();
    let target = b"site/www";
    assert!(memory.write(0, target));
    let link = ask(
        &mut whole,
        Request {
            a: 0o777,
            c: FileType::Symlink.mode_bits(),
            d: target.len() as u32,
            name: b"short",
            ..Request::new(Op::Create, FIRST_NODE)
        },
        &mut memory,
    );
    assert_eq!(link.status, 0);
    let refused = |path: &[u8]| {
        Volume::rooted(Arc::clone(&filesystem), path, Access::ReadOnly).expect_err("refused")
    };
    assert_eq!(refused(b"site/none"), Errno::ENOENT);
    assert_eq!(refused(b"nowhere/www"), Errno::ENOENT);
    assert_eq!(refused(b"site/secret"), Errno::ENOTDIR);
    assert_eq!(refused(b"outside"), Errno::ENOTDIR);
    // The link names a directory, and is still refused: never followed.
    assert_eq!(refused(b"short"), Errno::ELOOP);
    assert_eq!(refused(b"site/../site/www"), Errno::EINVAL);
    assert_eq!(refused(b"./site"), Errno::EINVAL);
    assert!(Volume::rooted(Arc::clone(&filesystem), b"/site/www/", Access::ReadOnly).is_ok());
    let at_root = Volume::rooted(Arc::clone(&filesystem), b"/", Access::ReadOnly).expect("root");
    assert_eq!(
        at_root.root_answer().attr.map(|attr| attr.ino),
        Some(filesystem.root().metadata().ino)
    );
}

#[test]
fn a_symlink_inside_a_grant_is_answered_as_itself_never_followed() {
    let filesystem = granted_tree();
    let mut volume =
        Volume::rooted(Arc::clone(&filesystem), b"site/www", Access::ReadWrite).expect("rooted");
    let mut memory = slot();
    let target = b"../../outside";
    assert!(memory.write(0, target));
    let link = ask(
        &mut volume,
        Request {
            a: 0o777,
            c: FileType::Symlink.mode_bits(),
            d: target.len() as u32,
            name: b"escape",
            ..Request::new(Op::Create, FIRST_NODE)
        },
        &mut memory,
    );
    assert_eq!(link.status, 0);
    let looked = ask(
        &mut volume,
        Request {
            name: b"escape",
            ..Request::new(Op::Lookup, FIRST_NODE)
        },
        &mut memory,
    );
    assert_eq!(looked.status, 0);
    assert_eq!(
        looked.attr.map(|attr| attr.kind),
        Some(FileType::Symlink),
        "the link's node, not what it names"
    );
    memory.0.fill(0);
    let text = ask(
        &mut volume,
        Request::new(Op::ReadLink, looked.node),
        &mut memory,
    );
    assert_eq!(text.value, target.len() as u64);
    assert_eq!(&memory.0[..target.len()], target);
    // A read of the link reads no byte of what it names.
    memory.0.fill(0);
    let read = ask(
        &mut volume,
        Request {
            b: 64,
            ..Request::new(Op::Read, looked.node)
        },
        &mut memory,
    );
    assert!(read.status != 0 || read.value == 0, "{read:?}");
    assert!(!memory.0.windows(6).any(|bytes| bytes == b"MARKER"));
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one request per mutating op of the protocol, listed in one place"
)]
fn a_read_only_channel_refuses_every_change_and_reads() {
    let filesystem = granted_tree();
    let mut writer =
        Volume::rooted(Arc::clone(&filesystem), b"site", Access::ReadWrite).expect("rooted");
    let mut memory = slot();
    let kept = made(&mut writer, b"kept", REGULAR, &mut memory);
    assert!(memory.write(0, b"kept bytes"));
    assert_eq!(
        ask(
            &mut writer,
            Request {
                b: 10,
                ..Request::new(Op::Write, kept)
            },
            &mut memory
        )
        .status,
        0
    );
    let mut volume =
        Volume::rooted(Arc::clone(&filesystem), b"site", Access::ReadOnly).expect("rooted");
    let file = ask(
        &mut volume,
        Request {
            name: b"kept",
            ..Request::new(Op::Lookup, FIRST_NODE)
        },
        &mut memory,
    );
    assert_eq!(file.status, 0);
    let dir = ask(
        &mut volume,
        Request {
            name: b"www",
            ..Request::new(Op::Lookup, FIRST_NODE)
        },
        &mut memory,
    );
    assert_eq!(dir.status, 0);
    let good = encode_set_attr(&ferrix_vfs::SetAttributes {
        permissions: Some(0o700),
        ..Default::default()
    });
    let erofs = status(Errno::EROFS);
    let changes: [(Request<'_>, &str); 14] = [
        (
            Request {
                b: 4,
                ..Request::new(Op::Write, file.node)
            },
            "WRITE",
        ),
        (Request::new(Op::SetAttr, file.node), "SETATTR"),
        (Request::new(Op::SetLen, file.node), "SETLEN"),
        (
            Request {
                a: 1 << 20,
                ..Request::new(Op::GrowTo, file.node)
            },
            "GROWTO",
        ),
        (
            Request {
                a: 0o644,
                c: REGULAR,
                name: b"new",
                ..Request::new(Op::Create, FIRST_NODE)
            },
            "CREATE",
        ),
        (
            Request {
                a: 0o755,
                c: DIRECTORY,
                name: b"newdir",
                ..Request::new(Op::Create, FIRST_NODE)
            },
            "MKDIR",
        ),
        (
            Request {
                a: 0o777,
                c: FileType::Symlink.mode_bits(),
                d: 4,
                name: b"newlink",
                ..Request::new(Op::Create, FIRST_NODE)
            },
            "SYMLINK",
        ),
        (
            Request {
                a: 0o644,
                c: FileType::Fifo.mode_bits(),
                name: b"newfifo",
                ..Request::new(Op::Create, FIRST_NODE)
            },
            "MKNOD",
        ),
        (
            Request {
                a: u64::from(file.node),
                name: b"again",
                ..Request::new(Op::Link, FIRST_NODE)
            },
            "LINK",
        ),
        (
            Request {
                name: b"kept",
                ..Request::new(Op::Unlink, FIRST_NODE)
            },
            "UNLINK",
        ),
        (
            Request {
                name: b"www",
                ..Request::new(Op::Rmdir, FIRST_NODE)
            },
            "RMDIR",
        ),
        (
            Request {
                a: u64::from(FIRST_NODE),
                name: b"kept",
                second: b"moved",
                ..Request::new(Op::Rename, FIRST_NODE)
            },
            "RENAME",
        ),
        (Request::new(Op::Fsync, file.node), "FSYNC"),
        (Request::new(Op::Sync, FIRST_NODE), "SYNC"),
    ];
    for (request, what) in changes {
        memory.0.fill(0);
        memory.0[..SET_ATTR_BYTES].copy_from_slice(&good);
        let answer = ask(&mut volume, request, &mut memory);
        assert_eq!(answer.status, erofs, "{what}");
    }
    // Nothing changed, and every read still answers.
    let after = filesystem.root().lookup(b"site").expect("site");
    assert!(after.lookup(b"kept").is_ok());
    assert!(after.lookup(b"www").is_ok());
    for gone in [
        &b"new"[..],
        b"newdir",
        b"newlink",
        b"newfifo",
        b"again",
        b"moved",
    ] {
        assert!(after.lookup(gone).is_err(), "{gone:?}");
    }
    let kept_node = after.lookup(b"kept").expect("kept");
    assert_eq!(kept_node.metadata().size, 10);
    assert_eq!(kept_node.metadata().permissions, 0o644);
    memory.0.fill(0);
    let read = ask(
        &mut volume,
        Request {
            b: 64,
            ..Request::new(Op::Read, file.node)
        },
        &mut memory,
    );
    assert_eq!((read.status, read.value), (0, 10));
    assert_eq!(&memory.0[..10], b"kept bytes");
    for op in [Op::GetAttr, Op::StatFs] {
        assert_eq!(
            ask(&mut volume, Request::new(op, file.node), &mut memory).status,
            0
        );
    }
    let listed = ask(
        &mut volume,
        Request {
            a: ferrix_vfs::FIRST_CURSOR,
            ..Request::new(Op::ReadDir, FIRST_NODE)
        },
        &mut memory,
    );
    assert_eq!(listed.status, 0);
    // The writer's channel beside it is unchanged by any of this.
    assert_eq!(
        ask(&mut writer, Request::new(Op::SetLen, kept), &mut memory).status,
        0
    );
}

#[test]
fn the_attach_reply_is_only_a_directory_root_or_a_refusal() {
    let volume = Volume::new(tmpfs());
    let root = volume.root_answer();
    let bytes = root.encode();
    assert_eq!(Answer::attach_reply(&bytes, 0), Some(root));
    assert_eq!(Answer::attach_reply(&bytes, 1), None);
    for length in 0..ANSWER_BYTES {
        assert_eq!(Answer::attach_reply(&bytes[..length], 0), None);
    }
    let mut long = [0; ANSWER_BYTES + 1];
    long[..ANSWER_BYTES].copy_from_slice(&bytes);
    assert_eq!(Answer::attach_reply(&long, 0), None);
    let refused = Answer::refused(Errno::EACCES);
    assert_eq!(Answer::attach_reply(&refused.encode(), 0), Some(refused));
    let mut file = root.attr.expect("root attributes");
    file.kind = FileType::Regular;
    for answer in [
        Answer::OK,
        Answer {
            node: FIRST_NODE + 1,
            ..root
        },
        Answer { attr: None, ..root },
        Answer {
            attr: Some(file),
            ..root
        },
        Answer {
            status: refused.status,
            ..root
        },
        Answer { value: 1, ..root },
        Answer { end: 1, ..root },
        Answer {
            status: 4096,
            ..refused
        },
    ] {
        assert_eq!(Answer::attach_reply(&answer.encode(), 0), None);
    }
    for mut bytes in [bytes, refused.encode()] {
        bytes[ANSWER_BYTES - 1] = 1;
        assert_eq!(Answer::attach_reply(&bytes, 0), None);
    }
}

#[test]
fn a_files_link_attaches_at_its_directory_and_reads_a_marker_without_mutating_it() {
    use ferrix_fileslink::{ATTACH, Grant, Mode};
    use ferrix_vfs::NewNode;

    // In-memory service fixture. The holder is given only the channel.
    let filesystem = granted_tree();
    let www = filesystem
        .root()
        .lookup(b"site")
        .and_then(|site| site.lookup(b"www"))
        .expect("www");
    let file = www
        .create(b"index", NewNode::Regular, 0o644)
        .expect("index");
    let marker = b"site marker";
    assert_eq!(
        file.write_at(0, marker, false).expect("fill").0,
        marker.len()
    );
    let manager = 91;
    let holder = 92;
    let end = 93;
    let bytes = Grant {
        link: 3,
        job: holder,
        label: b"ferrix-svc-site",
        dir: b"site/www",
        mode: Mode::ReadOnly,
        max_bytes: 2 << 30,
    }
    .encode()
    .expect("manager");
    let (grant, mut session) =
        Grant::receive(manager, manager, &bytes, 1, || Some(end)).expect("grant");
    assert_eq!(grant.label, b"ferrix-svc-site");
    let access = match grant.mode {
        Mode::ReadOnly => Access::ReadOnly,
        Mode::ReadWrite => Access::ReadWrite,
    };
    let mut volume = Volume::rooted(filesystem, grant.dir, access).expect("rooted");
    let mut memory = session
        .attach(end, holder, &ATTACH, 1, |bytes| {
            (bytes == SLOT_BYTES).then(slot)
        })
        .expect("slot");
    let root = Answer::attach_reply(&volume.root_answer().encode(), 0).expect("holder");
    assert_eq!(root.attr, Some(www.metadata()));
    let mut request = |request: Request<'_>, memory: &mut Memory| {
        session.request(end, holder, 0).expect("holder");
        ask(&mut volume, request, memory)
    };
    let index = request(
        Request {
            name: b"index",
            ..Request::new(Op::Lookup, root.node)
        },
        &mut memory,
    );
    assert_eq!(index.status, 0);
    let bytes = marker.len() as u64;
    let read = Request {
        b: bytes,
        ..Request::new(Op::Read, index.node)
    };
    assert_eq!(request(read, &mut memory), Answer::value(bytes));
    assert_eq!(&memory.0[..marker.len()], marker);
    memory.0.fill(0);
    assert_eq!(
        request(
            Request {
                op: Op::Write,
                ..read
            },
            &mut memory
        ),
        Answer::refused(Errno::EROFS)
    );
    assert_eq!(request(read, &mut memory), Answer::value(bytes));
    assert_eq!(&memory.0[..marker.len()], marker);
}

/// A change's answer carries its directory as `GETATTR` right after it says it is, so
/// that `linuxd` asks nothing more (`fs/served.rs`'s `take_parent`).
#[test]
fn a_changes_answer_carries_its_directory() {
    let mut volume = Volume::new(tmpfs());
    let mut slot = slot();
    let file = made(&mut volume, b"one", REGULAR, &mut slot);
    let changes = [
        Request {
            a: 0o755,
            c: DIRECTORY,
            name: b"sub",
            ..Request::new(Op::Create, FIRST_NODE)
        },
        Request {
            a: u64::from(file),
            name: b"two",
            ..Request::new(Op::Link, FIRST_NODE)
        },
        Request {
            a: u64::from(FIRST_NODE),
            name: b"two",
            second: b"three",
            ..Request::new(Op::Rename, FIRST_NODE)
        },
        Request {
            name: b"three",
            ..Request::new(Op::Unlink, FIRST_NODE)
        },
        Request {
            name: b"sub",
            ..Request::new(Op::Rmdir, FIRST_NODE)
        },
    ];
    for change in changes {
        let answer = ask(&mut volume, change, &mut slot);
        assert_eq!(answer.status, 0, "{:?}", change.op);
        let asked = ask(
            &mut volume,
            Request::new(Op::GetAttr, FIRST_NODE),
            &mut slot,
        );
        assert!(answer.parent.is_some(), "{:?}", change.op);
        assert_eq!(answer.parent, asked.attr, "{:?}", change.op);
        assert_eq!(Answer::decode(&answer.encode()), Some(answer));
    }
}

/// `FORGETMANY` lets go of each node it names, and one it may not does not keep the
/// rest: the root, or a number that names nothing.
#[test]
fn many_nodes_are_forgotten_at_once() {
    let mut volume = Volume::new(tmpfs());
    let mut slot = slot();
    let one = made(&mut volume, b"one", REGULAR, &mut slot);
    let two = made(&mut volume, b"two", REGULAR, &mut slot);
    let forget = |volume: &mut Volume, nodes: &[u32], slot: &mut Memory| {
        for (place, node) in slot.0.chunks_mut(4).zip(nodes) {
            place.copy_from_slice(&node.to_le_bytes());
        }
        let request = Request {
            b: nodes.len() as u64,
            ..Request::new(Op::ForgetMany, 0)
        };
        ask(volume, request, slot).status
    };
    let nodes = [one, FIRST_NODE, one, 4000, two];
    assert_ne!(forget(&mut volume, &nodes, &mut slot), 0);
    for node in [one, two] {
        let asked = ask(&mut volume, Request::new(Op::GetAttr, node), &mut slot);
        assert_eq!(asked.status, u32::from(Errno::EBADF.0));
    }
    let root = ask(
        &mut volume,
        Request::new(Op::GetAttr, FIRST_NODE),
        &mut slot,
    );
    assert_eq!(root.status, 0);
    // Each number is given again once.
    let again = made(&mut volume, b"three", REGULAR, &mut slot);
    let other = made(&mut volume, b"four", REGULAR, &mut slot);
    assert_ne!(again, other);
    assert_eq!(forget(&mut volume, &[again, other], &mut slot), 0);
    let most = Request {
        b: FORGET_MOST as u64 + 1,
        ..Request::new(Op::ForgetMany, 0)
    };
    let refused = ask(&mut volume, most, &mut slot);
    assert_eq!(refused.status, u32::from(Errno::EINVAL.0));
}

/// A server with room for `room` bytes more, which takes what fits and says so
/// by the count, as btrfs does, and refuses once nothing does.
fn nearly_full(room: &mut usize, sent: &[u8]) -> Result<usize, Errno> {
    if *room == 0 {
        return Err(Errno::ENOSPC);
    }
    let taken = sent.len().min(*room);
    *room -= taken;
    Ok(taken)
}

#[test]
fn a_short_write_is_not_taken_for_a_whole_one() {
    let bytes = vec![7_u8; 32 * 4096];
    // Room for five of the run's pages: five are taken, and the sixth is why
    // the caller must keep the rest.
    let mut room = 5 * 4096;
    let mut asked = Vec::new();
    let sent = write_whole(1 << 20, &bytes, |at, rest| {
        asked.push((at, rest.len()));
        nearly_full(&mut room, rest)
    });
    assert_eq!(sent, Err((5 * 4096, Errno::ENOSPC)));
    assert_eq!(
        asked,
        [
            (1 << 20, bytes.len()),
            ((1 << 20) + 5 * 4096, bytes.len() - 5 * 4096)
        ]
    );
    // Room that comes back between the two is used.
    let mut first = true;
    let sent = write_whole(0, &bytes, |_, rest| {
        Ok(if core::mem::take(&mut first) {
            4096
        } else {
            rest.len()
        })
    });
    assert_eq!(sent, Ok(()));
    // A count no write can have, and none at all.
    assert_eq!(
        write_whole(0, &bytes, |_, rest| Ok(rest.len() + 1)),
        Err((0, Errno::EIO))
    );
    assert_eq!(
        write_whole(0, &bytes, |_, _| Ok(0)),
        Err((0, Errno::ENOSPC))
    );
    assert_eq!(write_whole(0, &[], |_, _| Err(Errno::EIO)), Ok(()));
}
