//! Fuzz the file server itself (`docs/microkernel/BTRFSD.md` §3, CO.2, L.object.330): a run of
//! requests from a hostile `linuxd`, over a tmpfs, with hostile bytes in the shared slot. Beyond
//! not panicking: each answer encodes and decodes, whatever came before it.
//!
//! The first byte's low bit chooses the channel: the volume's whole root, as `linuxd`'s, or a
//! grant's (`docs/microkernel/BTRFSD-GRANTS.md` G.6, G.7), rooted at `/site/www` with a file
//! beside it holding a marker, read-only when its second bit is set. On a grant's channel no
//! answer's slot ever holds the marker, the file above the grant is never changed, and on a
//! read-only one every op that would change the volume answers `EROFS`.

#![no_main]

use std::sync::Arc;

use ferrix_fsproto::server::{Access, Slot, Volume};
use ferrix_fsproto::wire::{Answer, Op, Request, SLOT_BYTES};
use ferrix_vfs::{Clock, FileSystem, NewNode};
use ferrix_vfs::tmpfs::{HeapStorage, Tmpfs};
use libfuzzer_sys::fuzz_target;

#[derive(Debug)]
struct Still;

impl Clock for Still {
    fn now(&self) -> ferrix_vfs::Timespec {
        ferrix_vfs::Timespec::default()
    }
}

struct Memory(Vec<u8>);

impl Slot for Memory {
    fn read(&self, offset: usize, out: &mut [u8]) -> bool {
        let Some(from) = offset.checked_add(out.len()).and_then(|end| self.0.get(offset..end)) else {
            return false;
        };
        out.copy_from_slice(from);
        true
    }

    fn write(&mut self, offset: usize, bytes: &[u8]) -> bool {
        let Some(to) = offset.checked_add(bytes.len()).and_then(|end| self.0.get_mut(offset..end)) else {
            return false;
        };
        to.copy_from_slice(bytes);
        true
    }
}

/// What the file beside the grant holds.
const MARKER: &[u8] = b"FUZZ-OUTSIDE-MARKER";

/// The volume of a grant's channel: `/outside` with [`MARKER`], and `/site/www`.
fn granted(filesystem: &Arc<dyn FileSystem>) -> Option<()> {
    let root = filesystem.root();
    let outside = root.create(b"outside", NewNode::Regular, 0o644).ok()?;
    outside.write_at(0, MARKER, false).ok()?;
    let site = root.create(b"site", NewNode::Directory, 0o755).ok()?;
    let www = site.create(b"www", NewNode::Directory, 0o755).ok()?;
    www.create(b"index", NewNode::Regular, 0o644).ok()?;
    Some(())
}

/// Whether `op` changes a volume: refused on a read-only channel (G.7). `FSYNC` and `SYNC`
/// too, since a tmpfs is writable.
fn changes(op: Op) -> bool {
    matches!(
        op,
        Op::Write
            | Op::SetAttr
            | Op::SetLen
            | Op::GrowTo
            | Op::Create
            | Op::Link
            | Op::Unlink
            | Op::Rmdir
            | Op::Rename
            | Op::Fsync
            | Op::Sync
    )
}

fuzz_target!(|bytes: &[u8]| {
    let Ok(filesystem) = Tmpfs::new(1, Arc::new(Still), Arc::new(HeapStorage::new(1 << 24)), 0o755) else {
        return;
    };
    let filesystem: Arc<dyn FileSystem> = filesystem;
    let Some((&choice, bytes)) = bytes.split_first() else {
        return;
    };
    let rooted = choice & 1 == 1;
    let read_only = rooted && choice & 2 == 2;
    let mut volume = if rooted {
        if granted(&filesystem).is_none() {
            return;
        }
        let access = if read_only { Access::ReadOnly } else { Access::ReadWrite };
        Volume::rooted(Arc::clone(&filesystem), b"site/www", access).expect("the granted directory")
    } else {
        Volume::new(Arc::clone(&filesystem))
    };
    let mut slot = Memory(vec![0; SLOT_BYTES.min(1 << 16)]);
    let mut rest = bytes;
    // Whether the marker was ever in the slot by the fuzzer's own bytes: from then on a
    // file in the grant may hold it too, written there from the slot.
    let mut given = false;
    // A byte's length, a request of that length, then as many bytes for the slot.
    while let Some((&length, tail)) = rest.split_first() {
        let length = usize::from(length).min(tail.len());
        let (request, tail) = tail.split_at(length);
        let (into_slot, tail) = tail.split_at(length.min(tail.len()));
        let at = slot.0.len().min(into_slot.len());
        slot.0[..at].copy_from_slice(&into_slot[..at]);
        let holds = |slot: &Memory| slot.0.windows(MARKER.len()).any(|window| window == MARKER);
        given |= holds(&slot);
        let answer = volume.serve(request, &mut slot);
        assert!(Answer::decode(&answer.encode()).is_some());
        if rooted {
            // Never given: a slot that holds it now was written from the file above the grant.
            assert!(given || !holds(&slot), "a grant's answer carried the file above it");
            if read_only
                && let Ok(asked) = Request::decode(request)
                && changes(asked.op)
            {
                assert_eq!(answer.status, 30, "{:?} on a read-only channel", asked.op);
            }
        }
        rest = tail;
    }
    if rooted {
        let root = filesystem.root();
        let outside = root.lookup(b"outside").expect("the file above the grant");
        let mut held = [0_u8; 64];
        let got = outside.read_at(0, &mut held).expect("read");
        assert_eq!(&held[..got], MARKER, "the file above the grant changed");
        assert!(root.lookup(b"site").and_then(|site| site.lookup(b"www")).is_ok());
    }
});
