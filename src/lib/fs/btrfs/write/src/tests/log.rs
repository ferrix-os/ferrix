//! The log tree, and the crash it exists for.
//!
//! Each test writes a file, logs it, and then throws the volume away without
//! committing — which is what a power cut does — and opens the bytes again.
//! What the log promised must be there, the trees must be consistent, and
//! nothing the log left behind may still be lying about.

use alloc::vec;
use alloc::vec::Vec;

use ferrix_btrfs::items::{
    EXTENT_CSUM_KEY, EXTENT_DATA_KEY, ExtentData, FS_TREE_OBJECTID, S_IFREG, Timespec,
};
use ferrix_btrfs::tree::BtrfsKey;

use super::{BLANK, MemDevice, Op, check, items, std};
use crate::log::TREE_LOG_OBJECTID;
use crate::{NewInode, WriteVolume};

const ROOT: u64 = 256;
const NOW: Timespec = Timespec {
    sec: 1_790_000_000,
    nsec: 5,
};

/// `len` bytes that are this file's and no other's.
fn pattern(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|at| (at as u8).wrapping_mul(31) ^ seed)
        .collect()
}

/// A volume with one file in it, committed, and the file's inode number.
fn with_a_file(data: &[u8]) -> (WriteVolume<MemDevice>, u64) {
    let mut volume = WriteVolume::open(MemDevice::new(BLANK)).unwrap();
    let new = NewInode {
        mode: S_IFREG | 0o644,
        uid: 0,
        gid: 0,
        rdev: 0,
        now: NOW,
    };
    let ino = volume.create(ROOT, b"file", &new).unwrap();
    volume.write_file(ino, 0, data, data.len() as u64).unwrap();
    volume.commit().unwrap();
    (volume, ino)
}

/// Read a whole file back.
fn read_all(volume: &mut WriteVolume<MemDevice>, ino: u64) -> Vec<u8> {
    let size = volume.inode(ino).unwrap().unwrap().size as usize;
    let mut out = vec![0u8; size];
    let read = volume.read_file(ino, 0, &mut out).unwrap();
    out.truncate(read);
    out
}

/// Verifies: L.btrfs.15
#[test]
fn what_a_log_promised_survives_a_crash() {
    let first = pattern(40_000, 1);
    let (mut volume, ino) = with_a_file(&first);
    // A second write, logged but never committed: the transaction holding it
    // is lost, and only the log says where its bytes are.
    let second = pattern(60_000, 2);
    volume
        .write_file(ino, 0, &second, second.len() as u64)
        .unwrap();
    volume.log_inode(ino).unwrap();
    volume.commit_log().unwrap();
    let crashed = volume.into_device();

    // The mount after the crash: the log is replayed, and what it said is
    // what the file holds.
    let mut after = WriteVolume::open(crashed).unwrap();
    assert!(!after.has_log(), "the replay cleared the log");
    assert_eq!(
        read_all(&mut after, ino),
        second,
        "the logged write is there"
    );
    check(&after.device);
}

/// Verifies: L.btrfs.87
#[test]
fn a_commit_after_a_log_leaves_no_log_behind() {
    let (mut volume, ino) = with_a_file(&pattern(9000, 3));
    let data = pattern(12_000, 4);
    volume.write_file(ino, 0, &data, data.len() as u64).unwrap();
    volume.log_inode(ino).unwrap();
    volume.commit_log().unwrap();
    assert!(volume.has_log());
    volume.commit().unwrap();
    assert!(!volume.has_log(), "the commit dropped the log");
    // The superblock the commit wrote names no log, so a mount replays
    // nothing and the file is simply there.
    let mut after = WriteVolume::open(volume.into_device()).unwrap();
    assert_eq!(read_all(&mut after, ino), data);
    check(&after.device);
}

#[test]
fn a_log_costs_less_than_a_commit() {
    let (mut volume, ino) = with_a_file(&pattern(5000, 5));
    let data = pattern(5000, 6);
    volume.write_file(ino, 0, &data, data.len() as u64).unwrap();
    volume.device.log.clear();
    volume.log_inode(ino).unwrap();
    volume.commit_log().unwrap();
    let logged = volume.device.log.len();

    let (mut volume, ino) = with_a_file(&pattern(5000, 5));
    let data = pattern(5000, 6);
    volume.write_file(ino, 0, &data, data.len() as u64).unwrap();
    volume.device.log.clear();
    volume.commit().unwrap();
    let committed = volume.device.log.len();
    assert!(
        logged < committed,
        "a log commit wrote {logged} things and a commit {committed}"
    );
}

/// Verifies: L.btrfs.88
#[test]
fn a_log_commit_flushes_before_its_superblock() {
    let (mut volume, ino) = with_a_file(&pattern(5000, 7));
    let data = pattern(7000, 8);
    volume.write_file(ino, 0, &data, data.len() as u64).unwrap();
    volume.device.log.clear();
    volume.log_inode(ino).unwrap();
    volume.commit_log().unwrap();
    let log = &volume.device.log;
    let superblock = log
        .iter()
        .position(
            |op| matches!(op, Op::Write(at, _) if *at == ferrix_btrfs::superblock::PRIMARY_OFFSET),
        )
        .expect("a log commit writes the primary superblock");
    assert!(
        matches!(log.get(superblock.wrapping_sub(1)), Some(Op::Flush)),
        "the blocks the log names are durable before the superblock names them"
    );
}

/// Verifies: L.btrfs.149
#[test]
fn a_log_commit_writes_the_log_and_the_superblock_alone() {
    let (mut volume, ino) = with_a_file(&pattern(5000, 7));
    // Work of others in the transaction: dirty blocks of the fs tree and
    // the checksum tree, which no replay reads.
    let data = pattern(200_000, 8);
    volume.write_file(ino, 0, &data, data.len() as u64).unwrap();
    for round in 0..3 {
        volume.device.log.clear();
        volume.log_inode(ino).unwrap();
        volume.commit_log().unwrap();
        let mut blocks = std::collections::BTreeMap::new();
        super::walk_tree(&mut volume, TREE_LOG_OBJECTID, &mut blocks);
        let homes: Vec<u64> = blocks
            .keys()
            .flat_map(|&at| volume.chunks.copies(at, 16_384).unwrap())
            .chain([ferrix_btrfs::superblock::PRIMARY_OFFSET])
            .collect();
        for op in &volume.device.log {
            if let Op::Write(at, _) = op {
                assert!(homes.contains(at), "round {round}: wrote {at}");
            }
        }
        // And a crash here still finds the file.
        let mut after = WriteVolume::open(volume.device.clone()).unwrap();
        assert!(read_all(&mut after, ino) == data, "round {round}");
        volume.write_file(ino, 0, &data, data.len() as u64).unwrap();
    }
}

/// Verifies: L.btrfs.89
#[test]
fn a_crash_between_the_log_and_its_superblock_leaves_the_last_commit() {
    let first = pattern(20_000, 9);
    let (mut volume, ino) = with_a_file(&first);
    let base = volume.device.clone();
    let second = pattern(30_000, 10);
    volume
        .write_file(ino, 0, &second, second.len() as u64)
        .unwrap();
    volume.log_inode(ino).unwrap();
    volume.commit_log().unwrap();
    // Replay every write except the superblock: the log is on the disk, but
    // nothing points at it.
    let mut crashed = base;
    for op in &volume.device.log {
        if let Op::Write(at, data) = op
            && *at != ferrix_btrfs::superblock::PRIMARY_OFFSET
        {
            crashed.store(*at, data);
        }
    }
    let mut after = WriteVolume::open(crashed).unwrap();
    assert_eq!(read_all(&mut after, ino), first, "the last commit, whole");
    check(&after.device);
}

/// Verifies: L.btrfs.90
#[test]
fn logging_the_same_inode_twice_keeps_the_later_of_the_two() {
    let (mut volume, ino) = with_a_file(&pattern(4000, 11));
    let middle = pattern(8000, 12);
    volume
        .write_file(ino, 0, &middle, middle.len() as u64)
        .unwrap();
    volume.log_inode(ino).unwrap();
    let last = pattern(3000, 13);
    volume.truncate(ino, 0).unwrap();
    volume.write_file(ino, 0, &last, last.len() as u64).unwrap();
    volume.log_inode(ino).unwrap();
    volume.commit_log().unwrap();
    let mut after = WriteVolume::open(volume.into_device()).unwrap();
    assert_eq!(read_all(&mut after, ino), last);
    check(&after.device);
}

/// Verifies: L.btrfs.91
#[test]
fn an_extent_cut_in_two_replays_as_one_extent_twice_referred_to() {
    let whole = pattern(60_000, 15);
    let (mut volume, ino) = with_a_file(&whole);
    // An overwrite in the middle cuts the extent into three pieces, two of
    // which name the original extent at different offsets into it.
    let patch = pattern(8192, 16);
    let mut expected = whole;
    expected
        .get_mut(16_384..24_576)
        .unwrap()
        .copy_from_slice(&patch);
    volume
        .write_file(ino, 16_384, &patch, expected.len() as u64)
        .unwrap();
    volume.log_inode(ino).unwrap();
    volume.commit_log().unwrap();
    let mut after = WriteVolume::open(volume.into_device()).unwrap();
    assert_eq!(read_all(&mut after, ino), expected);
    check(&after.device);
}

#[test]
fn the_log_tree_is_a_tree_of_its_own() {
    let (mut volume, ino) = with_a_file(&pattern(6000, 14));
    volume.log_inode(ino).unwrap();
    // Everything logged is about the one inode, and it is not in the fs tree
    // under the log's id.
    let logged = items(&mut volume, TREE_LOG_OBJECTID);
    assert!(!logged.is_empty(), "the log holds the inode's items");
    assert!(
        logged.iter().all(|(key, _)| key.objectid == ino
            || key.objectid == ferrix_btrfs::items::EXTENT_CSUM_OBJECTID),
        "the log holds nothing but that inode and its checksums"
    );
    assert!(
        items(&mut volume, FS_TREE_OBJECTID)
            .iter()
            .all(|(key, _)| key.objectid != TREE_LOG_OBJECTID),
        "the log is not in the fs tree"
    );
}

/// What fsyncs of one file cost: `rounds` of 32 random 4 KiB writes into a
/// file of `pages` pages each its own extent, each round logged. Answers the
/// bytes each round's logging wrote.
fn logged_rounds(pages: u64, rounds: usize) -> (WriteVolume<MemDevice>, u64, Vec<u8>, Vec<u64>) {
    const PAGE: usize = 4096;
    let (mut volume, ino) = with_a_file(&pattern(PAGE, 1));
    let size = pages * PAGE as u64;
    let mut want = vec![0u8; size as usize];
    // Written backwards, so that no two pages lie next to each other on the
    // disk in the file's order.
    for page in (0..pages).rev() {
        let data = pattern(PAGE, page as u8);
        volume
            .write_file(ino, page * PAGE as u64, &data, size)
            .unwrap();
        want[page as usize * PAGE..][..PAGE].copy_from_slice(&data);
    }
    volume.commit().unwrap();
    let mut rng = super::Rng::new(7);
    let mut costs = Vec::new();
    for round in 0..rounds {
        for _ in 0..32 {
            let page = rng.next() % pages;
            let data = pattern(PAGE, (round as u8).wrapping_add(page as u8) | 1);
            volume
                .write_file(ino, page * PAGE as u64, &data, size)
                .unwrap();
            want[page as usize * PAGE..][..PAGE].copy_from_slice(&data);
        }
        volume.device.log.clear();
        volume.log_inode(ino).unwrap();
        volume.commit_log().unwrap();
        let cost = volume
            .device
            .log
            .iter()
            .map(|op| match op {
                Op::Write(_, data) => data.len() as u64,
                Op::Flush => 0,
            })
            .sum();
        costs.push(cost);
    }
    (volume, ino, want, costs)
}

/// Verifies: L.btrfs.150
#[test]
fn an_fsync_costs_what_changed_and_not_what_the_file_has() {
    // Rounds 1 to 20: the first after a commit copies the inode whole.
    let most = |pages| {
        let (_, _, _, costs) = logged_rounds(pages, 20);
        costs.into_iter().skip(1).max().unwrap()
    };
    let (small, large) = (most(1024), most(4096));
    // 32 changed extents lie in at most 32 leaves, each written twice, beside
    // the checksums' and the nodes above.
    let node = 16 * 1024;
    assert!(
        large <= 2 * (32 + 8) * node,
        "logging 32 changed extents of 4,096 wrote {large} bytes"
    );
    assert!(
        large < 2 * small,
        "four times the extents: {small} bytes became {large}"
    );
}

/// Verifies: L.btrfs.150
#[test]
fn a_file_logged_piece_by_piece_replays_whole() {
    for rounds in [1, 2, 7, 40] {
        let (volume, ino, want, _) = logged_rounds(512, rounds);
        let mut after = WriteVolume::open(volume.into_device()).unwrap();
        assert!(read_all(&mut after, ino) == want, "after {rounds} rounds");
        check(&after.device);
    }
}

/// The log holds of inode `ino` what the fs tree does, item for item, and a
/// checksum for every sector its extents name.
fn assert_log_is_whole(volume: &mut WriteVolume<MemDevice>, ino: u64, step: usize) {
    let of = |items: Vec<(BtrfsKey, Vec<u8>)>| -> Vec<(BtrfsKey, Vec<u8>)> {
        items
            .into_iter()
            .filter(|(key, _)| key.objectid == ino)
            .collect()
    };
    let tree = of(items(volume, FS_TREE_OBJECTID));
    let log = items(volume, TREE_LOG_OBJECTID);
    let sums: Vec<(u64, u64)> = log
        .iter()
        .filter(|(key, _)| key.item_type == EXTENT_CSUM_KEY)
        .map(|(key, data)| (key.offset, key.offset + data.len() as u64 / 4 * 4096))
        .collect();
    for (key, data) in &tree {
        if key.item_type == EXTENT_DATA_KEY
            && let Some(file) = ExtentData::parse(data).unwrap().file_extent()
            && file.disk_bytenr != 0
        {
            let at = file.disk_bytenr + file.offset;
            for sector in (at..at + file.num_bytes).step_by(4096) {
                assert!(
                    sums.iter().any(|&(from, to)| from <= sector && sector < to),
                    "step {step}: no checksum logged for {sector}"
                );
            }
        }
    }
    assert!(tree == of(log), "step {step}: the log is not the inode");
}

/// Verifies: L.btrfs.150
#[test]
fn the_log_holds_the_whole_inode_after_every_kind_of_change() {
    for seed in 1..=12 {
        let mut rng = super::Rng::new(seed);
        let (mut volume, ino) = with_a_file(&pattern(2000, 1));
        let mut want = pattern(2000, 1);
        for step in 0..60 {
            match rng.next() % 8 {
                0 => {
                    let size = rng.next() as usize % (want.len() + 1);
                    volume.truncate(ino, size as u64).unwrap();
                    want.truncate(size);
                }
                1 => volume.commit().unwrap(),
                2 => {
                    // Small enough to be held inline when the file is.
                    let data = pattern(1 + rng.next() as usize % 2000, step as u8);
                    volume.truncate(ino, 0).unwrap();
                    volume.write_file(ino, 0, &data, 0).unwrap();
                    want = data;
                }
                _ => {
                    let at = rng.next() as usize % 40 * 4096;
                    let len = (1 + rng.next() as usize % 6) * 4096;
                    let data = pattern(len, step as u8 | 1);
                    volume.write_file(ino, at as u64, &data, 0).unwrap();
                    if want.len() < at + len {
                        want.resize(at + len, 0);
                    }
                    want[at..at + len].copy_from_slice(&data);
                }
            }
            if rng.next().is_multiple_of(3) {
                volume.log_inode(ino).unwrap();
                assert_log_is_whole(&mut volume, ino, step);
                volume.commit_log().unwrap();
                let mut after = WriteVolume::open(volume.device.clone()).unwrap();
                assert!(
                    read_all(&mut after, ino) == want,
                    "seed {seed} step {step}: replayed wrong"
                );
                check(&after.device);
            }
        }
    }
}
