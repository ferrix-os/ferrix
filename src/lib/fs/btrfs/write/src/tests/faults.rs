//! Failing disks: what the volume does when the device lies, rots, tears a
//! write, refuses one, or loses power while recovering from losing power.
//!
//! [`super::powerfail`] cuts the power between whole writes. This asks the
//! rest. The rule throughout: damage may cost an error, never wrong bytes, a
//! panic, or a promise that was kept being taken back; and one bad copy of
//! two costs nothing.

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::cell::Cell;

use ferrix_btrfs::BtrfsError;
use ferrix_btrfs::items::{EXTENT_DATA_KEY, ExtentData, FS_TREE_OBJECTID, S_IFREG, Timespec};
use ferrix_btrfs::superblock::{PRIMARY_OFFSET, SUPERBLOCK_OFFSETS};
use ferrix_btrfs::tree::{BtrfsKey, NodeHeader};
use ferrix_btrfs::volume::{Device, ReadKind};

use super::std;
use super::std::panic::{AssertUnwindSafe, catch_unwind};
use super::{BLANK, MemDevice, Op, Rng, check, walk_tree};
use crate::space::Kind;
use crate::{Error, NewInode, Result, TreeId, WriteDevice, WriteVolume};

const ROOT: u64 = 256;
const NOW: Timespec = Timespec {
    sec: 1_790_000_000,
    nsec: 5,
};
const NEW: NewInode = NewInode {
    mode: S_IFREG | 0o644,
    uid: 0,
    gid: 0,
    rdev: 0,
    now: NOW,
};

type Files = BTreeMap<Vec<u8>, Vec<u8>>;

fn pattern(len: usize, seed: u64) -> Vec<u8> {
    let mut rng = Rng::new(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    (0..len).map(|_| rng.next() as u8).collect()
}

fn read_ino<D: WriteDevice>(volume: &mut WriteVolume<D>, ino: u64) -> Result<Vec<u8>> {
    let size = volume.inode(ino)?.ok_or(Error::NotFound)?.size as usize;
    let mut out = vec![0u8; size];
    let read = volume.read_file(ino, 0, &mut out)?;
    out.truncate(read);
    Ok(out)
}

/// Every file in the root directory and what it holds.
fn files<D: WriteDevice>(volume: &mut WriteVolume<D>) -> Result<Files> {
    let mut out = Files::new();
    for (_, ino, _, name) in volume.read_dir(ROOT, 0)? {
        let _ = out.insert(name, read_ino(volume, ino)?);
    }
    Ok(out)
}

/// A committed volume with `count` files, some inline and some not.
fn filled(count: u64) -> (MemDevice, Files) {
    let mut volume = WriteVolume::open(MemDevice::new(BLANK)).unwrap();
    let mut want = Files::new();
    for i in 0..count {
        let name = std::format!("file{i}").into_bytes();
        let data = pattern(
            if i % 3 == 0 {
                700
            } else {
                9000 + i as usize * 531
            },
            i,
        );
        let ino = volume.create(ROOT, &name, &NEW).unwrap();
        volume.write_file(ino, 0, &data, data.len() as u64).unwrap();
        let _ = want.insert(name, data);
    }
    volume.commit().unwrap();
    let mut device = volume.into_device();
    device.log.clear();
    (device, want)
}

/// The physical place of the first byte of `ino`'s first regular extent.
fn data_at(volume: &mut WriteVolume<MemDevice>, ino: u64) -> u64 {
    let from = BtrfsKey::new(ino, EXTENT_DATA_KEY, 0);
    let to = BtrfsKey::new(ino, EXTENT_DATA_KEY, u64::MAX);
    let (_, data) = volume
        .range(FS_TREE_OBJECTID, &from, &to)
        .unwrap()
        .remove(0);
    let file = ExtentData::parse(&data).unwrap().file_extent().unwrap();
    volume.chunks.copies(file.disk_bytenr, 4096).unwrap()[0]
}

fn flip(device: &mut MemDevice, at: u64) {
    let mut byte = [0u8];
    device.read_at(at, &mut byte, ReadKind::Data).unwrap();
    device.store(at, &[byte[0] ^ 0x10]);
}

/// Run `body`, turning a panic into a message, so a sweep can count.
fn outcome<T>(body: impl FnOnce() -> T) -> core::result::Result<T, String> {
    catch_unwind(AssertUnwindSafe(body)).map_err(|panic| {
        panic
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| panic.downcast_ref::<&str>().map(|s| String::from(*s)))
            .unwrap_or_else(|| String::from("panic"))
    })
}

/// Fail if anything in a sweep did, saying what, by kind.
fn report(what: &str, runs: usize, failures: &[String]) {
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    for failure in failures {
        let kind: String = failure
            .chars()
            .filter(|c| !c.is_ascii_digit())
            .take(150)
            .collect();
        *kinds.entry(kind).or_default() += 1;
    }
    assert!(runs > 0, "{what}: nothing was run");
    assert!(
        failures.is_empty(),
        "{what}: {} of {runs} failed; first: {:?}; kinds: {kinds:#?}",
        failures.len(),
        failures.first()
    );
}

// ---------------------------------------------------------------------------
// Rot in file data
// ---------------------------------------------------------------------------

/// A volume holding `file1` (9531 bytes) whose data has one bit flipped at
/// `rot` bytes from its start, and `file1`'s inode.
fn rotten(rot: u64) -> (WriteVolume<MemDevice>, u64, Vec<u8>) {
    let (mut device, mut want) = filled(3);
    let mut volume = WriteVolume::open(device.clone()).unwrap();
    let (ino, _) = volume.lookup(ROOT, b"file1").unwrap().unwrap();
    let at = data_at(&mut volume, ino);
    flip(&mut device, at + rot);
    let volume = WriteVolume::open(device).unwrap();
    (volume, ino, want.remove(&b"file1"[..]).unwrap())
}

fn is_checksum<T>(result: &Result<T>) -> bool {
    matches!(result, Err(Error::Volume(BtrfsError::DataChecksum { .. })))
}

/// Verifies: L.btrfs.137, H.STORE.2
#[test]
fn a_rotten_data_sector_is_an_error_not_wrong_bytes() {
    let (mut volume, ino, want) = rotten(4096 + 100);
    assert!(is_checksum(&read_ino(&mut volume, ino)));
    // The sectors beside it read, and so does no part of the bad one.
    let mut out = vec![0u8; 4096];
    assert_eq!(volume.read_file(ino, 0, &mut out).unwrap(), 4096);
    assert!(out == want[..4096]);
    let mut few = [0u8; 10];
    assert!(is_checksum(&volume.read_file(ino, 4096 + 2000, &mut few)));
    assert_eq!(volume.read_file(ino, 8192, &mut out).unwrap(), 9531 - 8192);
    assert!(out[..9531 - 8192] == want[8192..]);
    assert!(volume.aborted().is_none());
}

/// What lies past the end of the file in its last sector is summed too.
///
/// Verifies: L.btrfs.137
#[test]
fn a_file_whose_last_sector_is_rotten_past_its_end_is_refused() {
    let (mut volume, ino, _) = rotten(9531 + 100);
    let mut few = [0u8; 10];
    assert!(is_checksum(&volume.read_file(ino, 9000, &mut few)));
}

/// A file that asks for no checksums has none to fail.
///
/// Verifies: L.btrfs.140
#[test]
fn a_file_without_checksums_is_read_as_it_is() {
    let (mut volume, ino, mut want) = rotten(100);
    let mut item = volume.inode(ino).unwrap().unwrap();
    item.flags |= ferrix_btrfs::items::INODE_NODATASUM;
    volume.write_inode(ino, &item).unwrap();
    want[100] ^= 0x10;
    assert!(read_ino(&mut volume, ino).unwrap() == want);
}

/// Data with two copies is read from the one that passes. The fixture's data
/// has one, so this sums a free place in its metadata, which has two.
///
/// Verifies: L.btrfs.138, H.STORE.2
#[test]
fn a_bad_copy_of_data_is_read_from_the_other() {
    let (device, _) = filled(3);
    let mut volume = WriteVolume::open(device).unwrap();
    let root = volume.root(FS_TREE_OBJECTID).unwrap().bytenr;
    let at = volume.space.group_of(root).unwrap().end() - 8192;
    let copies = volume.chunks.copies(at, 8192).unwrap();
    assert_eq!(copies.len(), 2);
    let data = pattern(8192, 5);
    for &physical in &copies {
        volume.device.store(physical, &data);
    }
    let sums: Vec<u32> = data.chunks(4096).map(ferrix_btrfs::crc32c).collect();
    // Two items, so the lookup has to walk on from the first.
    crate::csum::insert_sums(&mut volume, at, &sums[..1]).unwrap();
    crate::csum::insert_sums(&mut volume, at + 4096, &sums[1..]).unwrap();
    let mut out = vec![0u8; 8192];
    for &bad in &copies {
        flip(&mut volume.device, bad + 5000);
        crate::csum::read_checked(&mut volume, at, &mut out).unwrap();
        assert!(out == data, "the copy at {bad:#x} bad");
        flip(&mut volume.device, bad + 5000);
    }
    for &physical in &copies {
        flip(&mut volume.device, physical + 5000);
    }
    let both = crate::csum::read_checked(&mut volume, at, &mut out);
    assert!(is_checksum(&both));
}

/// A copy that cannot be read is no worse than one that reads wrong.
///
/// Verifies: L.btrfs.138
#[test]
fn an_unreadable_copy_of_data_is_read_from_the_other() {
    let (device, _) = filled(3);
    let device = Failing::new(device, Refuse::Read, None, false);
    let mut volume = WriteVolume::open(device).unwrap();
    let root = volume.root(FS_TREE_OBJECTID).unwrap().bytenr;
    let at = volume.space.group_of(root).unwrap().end() - 4096;
    let data = pattern(4096, 6);
    for physical in volume.chunks.copies(at, 4096).unwrap() {
        volume.device.inner.store(physical, &data);
    }
    crate::csum::insert_sums(&mut volume, at, &[ferrix_btrfs::crc32c(&data)]).unwrap();
    let mut out = vec![0u8; 4096];
    // The sums are in memory now, so the next read is the first copy's.
    crate::csum::read_checked(&mut volume, at, &mut out).unwrap();
    out.fill(0);
    let seen = volume.device.seen.get();
    volume.device.at = Some(seen + 1);
    crate::csum::read_checked(&mut volume, at, &mut out).unwrap();
    assert!(out == data);
    assert_eq!(volume.device.seen.get(), seen + 2, "both copies were asked");
    volume.device.at = Some(seen + 3);
    volume.device.forever = true;
    assert!(matches!(
        crate::csum::read_checked(&mut volume, at, &mut out),
        Err(Error::Volume(BtrfsError::DeviceRead { .. }))
    ));
}

/// A compressed extent is checked before it is expanded.
///
/// Verifies: L.btrfs.139
#[test]
fn a_rotten_compressed_extent_fails_its_checksum() {
    let mut volume = WriteVolume::open(MemDevice::new(super::fsops::ZSTD)).unwrap();
    let (ino, _) = volume.lookup(ROOT, b"big.txt").unwrap().unwrap();
    let _ = read_ino(&mut volume, ino).unwrap();
    let at = data_at(&mut volume, ino);
    flip(&mut volume.device, at + 100);
    assert!(is_checksum(&read_ino(&mut volume, ino)));
}

/// Cutting a file rewrites the sector the cut falls in: reading it unchecked
/// and summing what was read would make the rot look sound for good. The cut
/// is refused and changes nothing; one that keeps none of the sector is not.
///
/// Verifies: L.btrfs.141
#[test]
fn a_truncation_does_not_give_a_rotten_sector_a_good_checksum() {
    let (mut volume, ino, want) = rotten(100);
    let before = volume.inode(ino).unwrap().unwrap();
    assert!(is_checksum(&volume.check_cut(ino, 2000)));
    assert!(is_checksum(&volume.truncate(ino, 2000)));
    assert!(volume.aborted().is_none(), "a refused cut aborts nothing");
    assert_eq!(volume.inode(ino).unwrap().unwrap(), before);
    let mut out = vec![0u8; 4096];
    let _ = volume.read_file(ino, 4096, &mut out).unwrap();
    assert!(out == want[4096..8192]);
    volume.commit().unwrap();
    // The independent, verifying reader still sees the damage.
    let device = volume.into_device();
    assert!(super::fsops::read_with_reader(device.clone(), b"file1").is_err());
    let mut volume = WriteVolume::open(device).unwrap();
    volume.truncate(ino, 0).unwrap();
    volume.commit().unwrap();
    assert!(read_ino(&mut volume, ino).unwrap().is_empty());
    check(&volume.device);
}

// ---------------------------------------------------------------------------
// One bad copy of a DUP tree block
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
enum Damage {
    Flip,
    Zeroed,
    /// The device dropped the write: an older, well-formed block is there.
    Lost,
    /// Another block's bytes landed here.
    Misdirected,
    /// Another filesystem's block, sound in itself: an empty one.
    Foreign,
}

/// Open `device`, read everything, write a file and commit, holding every
/// tree block written to the volume's chunk tree UUID.
fn used_as_new(device: MemDevice, want: &Files, uuid: [u8; 16]) -> Result<()> {
    let mut used = WriteVolume::open(device)?;
    let found = files(&mut used)?;
    let ino = used.create(ROOT, b"after", &NEW)?;
    used.write_file(ino, 0, &[7; 5000], 5000)?;
    used.commit()?;
    let size = used.nodesize() as usize;
    let fsid = used.geometry.fsid;
    let foreign = used.device.log.iter().any(|op| match op {
        Op::Write(place, data) if data.len() == size && !SUPERBLOCK_OFFSETS.contains(place) => {
            NodeHeader::parse(data).is_ok_and(|h| h.fsid == fsid && h.chunk_tree_uuid != uuid)
        }
        _ => false,
    });
    if found != *want {
        return Err(Error::Inconsistent("read back wrong bytes"));
    }
    if foreign {
        return Err(Error::Inconsistent("a block with a wrong chunk tree uuid"));
    }
    Ok(())
}

/// Damage each copy of each tree block in turn, every way, and use the
/// volume: open it, read everything, write a file, commit, check.
fn one_bad_copy(bad_copy: usize) -> (usize, Vec<String>) {
    let (device, want) = filled(12);
    let mut volume = WriteVolume::open_committed(device.clone()).unwrap();
    let mut blocks = BTreeMap::new();
    let trees: Vec<TreeId> = volume.roots.keys().copied().collect();
    for tree in &trees {
        walk_tree(&mut volume, *tree, &mut blocks);
    }
    let size = volume.nodesize() as usize;
    // From a block Linux's mkfs wrote: the volume's own idea of it is what
    // is asked about.
    let mut header = vec![0u8; size];
    let mut pristine = MemDevice::new(BLANK);
    let blank = WriteVolume::open_committed(pristine.clone()).unwrap();
    let was = blank.root(FS_TREE_OBJECTID).unwrap().bytenr;
    let was = blank.chunks.copies(was, size as u64).unwrap()[0];
    pristine
        .read_at(was, &mut header, ReadKind::Metadata)
        .unwrap();
    let uuid = NodeHeader::parse(&header).unwrap().chunk_tree_uuid;
    let addresses: Vec<u64> = blocks.keys().copied().collect();
    let mut runs = 0;
    let mut failures = Vec::new();
    for (index, &at) in addresses.iter().enumerate() {
        let copies = volume.chunks.copies(at, size as u64).unwrap();
        let Some(&physical) = copies.get(bad_copy) else {
            continue;
        };
        for damage in [
            Damage::Flip,
            Damage::Zeroed,
            Damage::Lost,
            Damage::Misdirected,
            Damage::Foreign,
        ] {
            let mut hurt = device.clone();
            let mut buf = vec![0u8; size];
            hurt.read_at(physical, &mut buf, ReadKind::Metadata)
                .unwrap();
            match damage {
                Damage::Flip => {
                    // The chunk tree UUID, in the header, is the byte range
                    // a careless reader takes unchecked.
                    flip(&mut hurt, physical + 66);
                }
                Damage::Zeroed => hurt.store(physical, &vec![0; size]),
                Damage::Lost => {
                    let generation = u64::from_le_bytes(buf[80..88].try_into().unwrap());
                    buf[80..88].copy_from_slice(&(generation - 1).to_le_bytes());
                    let sum = ferrix_btrfs::crc32c(&buf[32..]);
                    buf[..4].copy_from_slice(&sum.to_le_bytes());
                    hurt.store(physical, &buf);
                }
                Damage::Foreign => {
                    buf[32] ^= 1;
                    // And with nothing in it, so taking it shows.
                    buf[96..100].fill(0);
                    let sum = ferrix_btrfs::crc32c(&buf[32..]);
                    buf[..4].copy_from_slice(&sum.to_le_bytes());
                    hurt.store(physical, &buf);
                }
                Damage::Misdirected => {
                    let other = addresses[(index + 1) % addresses.len()];
                    let from = volume.chunks.copies(other, size as u64).unwrap()[0];
                    hurt.read_at(from, &mut buf, ReadKind::Metadata).unwrap();
                    hurt.store(physical, &buf);
                }
            }
            runs += 1;
            let owner = blocks[&at].owner;
            let result = outcome(|| used_as_new(hurt, &want, uuid));
            match result {
                Ok(Ok(())) => {}
                Ok(Err(error)) => {
                    failures.push(std::format!("{damage:?} in a tree {owner} block: {error}"));
                }
                Err(panic) => {
                    failures.push(std::format!("{damage:?} in a tree {owner} block: {panic}"));
                }
            }
        }
    }
    (runs, failures)
}

/// Verifies: L.btrfs.142
#[test]
fn a_bad_first_copy_of_a_tree_block_costs_nothing() {
    let (runs, failures) = one_bad_copy(0);
    report("bad first copy", runs, &failures);
}

/// Verifies: L.btrfs.142
#[test]
fn a_bad_second_copy_of_a_tree_block_costs_nothing() {
    let (runs, failures) = one_bad_copy(1);
    report("bad second copy", runs, &failures);
}

// ---------------------------------------------------------------------------
// Rot anywhere: an error or right bytes, never a panic
// ---------------------------------------------------------------------------

fn random_rot(seeds: u64) {
    let (device, want) = filled(12);
    let places: Vec<u64> = device
        .blocks
        .iter()
        .filter(|(_, block)| block.iter().any(|&b| b != 0))
        .map(|(&at, _)| at)
        .collect();
    let mut failures = Vec::new();
    let mut refused = 0;
    for seed in 0..seeds {
        let mut rng = Rng::new(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) + 1);
        let mut hurt = device.clone();
        for _ in 0..1 + rng.below(40) {
            let at = places[rng.below(places.len() as u64) as usize];
            if rng.below(3) == 0 {
                let garbage = pattern(4096, rng.next());
                hurt.store(at, &garbage);
            } else {
                let within = rng.below(4096);
                flip(&mut hurt, at + within);
            }
        }
        let result = outcome(|| -> Result<()> {
            let mut volume = WriteVolume::open(hurt)?;
            let mut refusal = None;
            for (name, data) in &want {
                let found = volume
                    .lookup(ROOT, name)
                    .and_then(|found| found.ok_or(Error::NotFound))
                    .and_then(|(ino, _)| read_ino(&mut volume, ino));
                match found {
                    Ok(found) => assert!(found == *data, "read back wrong bytes"),
                    Err(error) => refusal = Some(error),
                }
            }
            let ino = volume.create(ROOT, b"after", &NEW)?;
            volume.write_file(ino, 0, &[7; 5000], 5000)?;
            volume.commit()?;
            refusal.map_or(Ok(()), Err)
        });
        match result {
            Ok(Ok(())) => {}
            Ok(Err(_)) => refused += 1,
            Err(panic) => failures.push(std::format!("seed {seed}: {panic}")),
        }
    }
    assert!(refused > 0, "no rot was noticed");
    report("random rot", seeds as usize, &failures);
}

#[test]
fn rot_anywhere_is_an_error_or_harmless() {
    random_rot(200);
}

#[test]
#[ignore = "thousands of seeds, run by hand"]
fn rot_anywhere_is_an_error_or_harmless_at_length() {
    random_rot(10_000);
}

// ---------------------------------------------------------------------------
// Torn writes, and power lost while recovering
// ---------------------------------------------------------------------------

/// The disk after a cut at `crash`: all before the last flush, and of what
/// came after, each `unit`-byte piece of each write landed or not.
fn torn(base: &MemDevice, log: &[Op], crash: usize, unit: usize, rng: &mut Rng) -> MemDevice {
    let mut device = base.clone();
    device.log.clear();
    let flushed = log[..crash]
        .iter()
        .rposition(|op| matches!(op, Op::Flush))
        .map_or(0, |at| at + 1);
    for (index, op) in log[..crash].iter().enumerate() {
        let Op::Write(at, data) = op else { continue };
        // The superblock is taken as one: see the test of it torn.
        let unit = if SUPERBLOCK_OFFSETS.contains(at) {
            data.len()
        } else {
            unit
        };
        for (piece, bytes) in data.chunks(unit).enumerate() {
            if index < flushed || rng.below(2) == 0 {
                device.store(at + (piece * unit) as u64, bytes);
            }
        }
    }
    device
}

/// A run of names and contents made durable by commits and logs, and the
/// whole state after each promise.
struct Run {
    base: MemDevice,
    log: Vec<Op>,
    promises: Vec<(usize, Files)>,
}

fn scenario(seed: u64, steps: usize) -> Run {
    let (device, mut now) = filled(4);
    let mut volume = WriteVolume::open(device).unwrap();
    let base = volume.device.clone();
    let mut committed = now.clone();
    let mut promises = vec![(0, now.clone())];
    let mut rng = Rng::new(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) + 1);
    // Whether names changed since the last commit: a log may not carry them.
    let mut shaped = false;
    for step in 0..steps {
        let names: Vec<Vec<u8>> = now.keys().cloned().collect();
        let name = names[rng.below(names.len() as u64) as usize].clone();
        let (ino, _) = volume.lookup(ROOT, &name).unwrap().unwrap();
        let mut touched = None;
        match rng.below(6) {
            0 => {
                let fresh = std::format!("new{step}").into_bytes();
                let _ = volume.create(ROOT, &fresh, &NEW).unwrap();
                let _ = now.insert(fresh, Vec::new());
                shaped = true;
            }
            1 if names.len() > 3 => {
                let gone = volume.unlink(ROOT, &name, NOW).unwrap();
                volume.evict(gone).unwrap();
                let _ = now.remove(&name);
                shaped = true;
            }
            // Over another file: the way everything saves.
            2 if names.len() > 3 => {
                let other = names[rng.below(names.len() as u64) as usize].clone();
                if other != name {
                    let (old, _) = volume.lookup(ROOT, &other).unwrap().unwrap();
                    volume.rename(ROOT, &name, ROOT, &other, NOW).unwrap();
                    volume.evict(old).unwrap();
                    let data = now.remove(&name).unwrap();
                    let _ = now.insert(other, data);
                    shaped = true;
                }
            }
            _ => {
                let len = rng.below(90_000) as usize + 1;
                let data = pattern(len, seed * 1000 + step as u64);
                volume.truncate(ino, 0).unwrap();
                volume.write_file(ino, 0, &data, len as u64).unwrap();
                let _ = now.insert(name.clone(), data.clone());
                touched = Some((ino, name, data));
            }
        }
        if let (Some((ino, name, data)), false) = (touched, shaped) {
            volume.log_inode(ino).unwrap();
            volume.commit_log().unwrap();
            let _ = committed.insert(name, data);
            promises.push((volume.device.log.len(), committed.clone()));
        } else if rng.below(3) == 0 {
            volume.commit().unwrap();
            shaped = false;
            committed = now.clone();
            promises.push((volume.device.log.len(), now.clone()));
        }
    }
    Run {
        base,
        log: volume.into_device().log,
        promises,
    }
}

/// Recover from a cut and hold the volume to its promises, whole: the state
/// after the last one completed, or after the one being made.
fn recovers(run: &Run, crash: usize, device: MemDevice) -> MemDevice {
    let mut volume = WriteVolume::open(device).unwrap_or_else(|e| panic!("will not open: {e}"));
    let found = files(&mut volume).unwrap_or_else(|e| panic!("will not read: {e}"));
    let last = run
        .promises
        .iter()
        .rposition(|(at, _)| *at <= crash)
        .unwrap();
    let kept = run.promises[last..]
        .iter()
        .take(2)
        .any(|(_, state)| *state == found);
    assert!(kept, "the state is neither the last promise nor the next");
    volume.commit().unwrap();
    let device = volume.into_device();
    check(&device);
    device
}

fn cuts(seeds: u64, each: u64, unit: usize) {
    let mut failures = Vec::new();
    for seed in 1..=seeds {
        let run = scenario(seed, 30);
        let mut rng = Rng::new(seed ^ 0x7042);
        for _ in 0..each {
            let crash = rng.below(run.log.len() as u64 + 1) as usize;
            let device = torn(&run.base, &run.log, crash, unit, &mut rng);
            if let Err(panic) = outcome(|| recovers(&run, crash, device)) {
                failures.push(std::format!("seed {seed} cut {crash}: {panic}"));
            }
        }
    }
    report(
        &std::format!("cuts tearing writes at {unit}"),
        (seeds * each) as usize,
        &failures,
    );
}

#[test]
fn a_cut_tearing_writes_at_a_sector_keeps_every_promise() {
    cuts(4, 40, 512);
}

#[test]
#[ignore = "thousands of cuts, run by hand"]
fn a_cut_tearing_writes_at_a_sector_keeps_every_promise_at_length() {
    cuts(200, 50, 512);
}

/// Every place on `device` a block of the log its superblock names is at.
fn log_homes(device: &MemDevice) -> Vec<u64> {
    let mut block = vec![0u8; 4096];
    device
        .clone()
        .read_at(PRIMARY_OFFSET, &mut block, ReadKind::Metadata)
        .unwrap();
    let sb = ferrix_btrfs::superblock::Superblock::parse_at(&block, PRIMARY_OFFSET).unwrap();
    let mut volume = WriteVolume::open_committed(device.clone()).unwrap();
    let root = crate::volume::Root {
        bytenr: sb.log_root(),
        level: sb.log_root_level(),
        generation: sb.generation() + 1,
    };
    let _ = volume.roots.insert(crate::log::TREE_LOG_OBJECTID, root);
    let mut blocks = BTreeMap::new();
    walk_tree(&mut volume, crate::log::TREE_LOG_OBJECTID, &mut blocks);
    let mut homes = Vec::new();
    for &at in blocks.keys() {
        homes.extend(volume.chunks.copies(at, 4096).unwrap());
    }
    homes
}

/// The power goes again while the mount is replaying: at every write the
/// recovery makes, and the next mount must still keep the promise.
fn double_cuts(seeds: u64, per: usize) {
    let mut failures = Vec::new();
    let mut runs = 0;
    let mut logs = 0;
    for seed in 1..=seeds {
        let run = scenario(seed, 30);
        let mut rng = Rng::new(seed ^ 0xd0b1);
        for _ in 0..per {
            let crash = rng.below(run.log.len() as u64 + 1) as usize;
            let first = torn(&run.base, &run.log, crash, 512, &mut rng);
            let mut block = [0u8; 4096];
            let mut probe = first.clone();
            probe
                .read_at(PRIMARY_OFFSET, &mut block, ReadKind::Metadata)
                .unwrap();
            if block[96..104] == [0; 8] {
                continue;
            }
            logs += 1;
            let Ok(volume) = WriteVolume::open(first.clone()) else {
                failures.push(std::format!("seed {seed} cut {crash}: first replay"));
                continue;
            };
            let recovery = volume.into_device().log;
            let homes = log_homes(&first);
            let superblock = recovery
                .iter()
                .position(|op| matches!(op, Op::Write(at, _) if *at == PRIMARY_OFFSET))
                .unwrap_or(recovery.len());
            if recovery[..superblock]
                .iter()
                .any(|op| matches!(op, Op::Write(at, _) if homes.contains(at)))
            {
                failures.push(std::format!(
                    "seed {seed} cut {crash}: the replay wrote over the log it was reading"
                ));
            }
            for second in 1..=recovery.len() {
                runs += 1;
                let device = torn(&first, &recovery, second, 512, &mut rng);
                if let Err(panic) = outcome(|| recovers(&run, crash, device)) {
                    failures.push(std::format!(
                        "seed {seed} cut {crash} then {second} of {}: {panic}",
                        recovery.len()
                    ));
                }
            }
        }
    }
    assert!(logs > 0, "no cut left a log");
    report("a second cut during replay", runs, &failures);
}

/// Verifies: L.btrfs.143, H.STORE.4
#[test]
fn a_second_cut_during_the_replay_loses_nothing() {
    double_cuts(3, 10);
}

#[test]
#[ignore = "thousands of cuts, run by hand"]
fn a_second_cut_during_the_replay_loses_nothing_at_length() {
    double_cuts(40, 20);
}

/// A volume whose allocator comes round to where the log lies: a commit drops
/// the log and must not write over it before its superblock is down.
///
/// Verifies: L.btrfs.144, H.STORE.4
#[test]
fn a_commit_does_not_write_over_the_log_the_disk_still_names() {
    let mut failures = Vec::new();
    let mut runs = 0;
    // How many blocks are left before the allocator goes round.
    for left in 0..16u64 {
        let (device, mut promised) = filled(4);
        let mut volume = WriteVolume::open(device).unwrap();
        let (ino, _) = volume.lookup(ROOT, b"file1").unwrap().unwrap();
        let data = pattern(20_000, left);
        volume.write_file(ino, 0, &data, data.len() as u64).unwrap();
        volume.log_inode(ino).unwrap();
        volume.commit_log().unwrap();
        let _ = promised.insert(b"file1".to_vec(), data);
        let base = volume.device.clone();
        volume.device.log.clear();
        let log_at = volume.root(crate::log::TREE_LOG_OBJECTID).unwrap().bytenr;
        let end = volume.space.group_of(log_at).unwrap().end();
        volume.space.rewind_metadata(end - left * 4096);
        volume.commit().unwrap();
        let log = volume.into_device().log;
        let mut rng = Rng::new(left);
        for crash in 1..=log.len() {
            runs += 1;
            let device = torn(&base, &log, crash, 512, &mut rng);
            let result = outcome(|| {
                let mut after =
                    WriteVolume::open(device).unwrap_or_else(|e| panic!("will not open: {e}"));
                assert!(files(&mut after).unwrap() == promised, "lost the fsync");
                check(&after.device);
            });
            if let Err(panic) = result {
                failures.push(std::format!("{left} left, cut {crash}: {panic}"));
            }
        }
    }
    report("a cut during the commit after a log", runs, &failures);
}

/// The log commit names the last commit's chunk tree, so a log written into a
/// chunk this transaction made could not be found after a cut.
///
/// Verifies: L.btrfs.145
#[test]
fn a_log_in_a_new_metadata_chunk_is_a_commit() {
    let (device, mut promised) = filled(4);
    let mut volume = WriteVolume::open(device).unwrap();
    let old = volume.root(FS_TREE_OBJECTID).unwrap().bytenr;
    let old = volume.space.group_of(old).unwrap().end();
    volume.grow(Kind::Metadata).unwrap();
    // The new group follows the old ones, and the next node goes there.
    volume.space.rewind_metadata(old);
    let (ino, _) = volume.lookup(ROOT, b"file1").unwrap().unwrap();
    let data = pattern(20_000, 9);
    volume.write_file(ino, 0, &data, data.len() as u64).unwrap();
    volume.log_inode(ino).unwrap();
    let log = volume.root(crate::log::TREE_LOG_OBJECTID).unwrap().bytenr;
    assert!(log >= old, "the log's block is in the new chunk");
    volume.commit_log().unwrap();
    let _ = promised.insert(b"file1".to_vec(), data);
    // The power goes here.
    let mut after = WriteVolume::open(volume.into_device()).unwrap();
    assert!(files(&mut after).unwrap() == promised);
    check(&after.device);
}

/// A log is of inodes: what the transaction did to the names waits for the
/// commit, which is what a caller who changed one has to ask for.
///
/// Verifies: L.btrfs.147
#[test]
fn a_log_commit_carries_no_names() {
    let (device, _) = filled(4);
    let mut volume = WriteVolume::open(device).unwrap();
    volume.rename(ROOT, b"file2", ROOT, b"moved", NOW).unwrap();
    let (ino, _) = volume.lookup(ROOT, b"file1").unwrap().unwrap();
    let data = pattern(20_000, 11);
    volume.write_file(ino, 0, &data, data.len() as u64).unwrap();
    volume.log_inode(ino).unwrap();
    volume.commit_log().unwrap();
    // The power goes here.
    let mut after = WriteVolume::open(volume.into_device()).unwrap();
    assert!(after.lookup(ROOT, b"file2").unwrap().is_some());
    assert!(after.lookup(ROOT, b"moved").unwrap().is_none());
    assert!(read_ino(&mut after, ino).unwrap() == data);
    check(&after.device);
}

/// Linux's log root holds the roots of its logs. This is one in form only:
/// a root item in a log of ours.
///
/// Verifies: L.btrfs.146
#[test]
fn a_log_of_linuxs_layout_is_refused_unwritten() {
    let (device, _) = filled(4);
    let mut volume = WriteVolume::open(device).unwrap();
    let (ino, _) = volume.lookup(ROOT, b"file1").unwrap().unwrap();
    volume.log_inode(ino).unwrap();
    let key = BtrfsKey::new(
        crate::log::TREE_LOG_OBJECTID,
        ferrix_btrfs::items::ROOT_ITEM_KEY,
        FS_TREE_OBJECTID,
    );
    volume
        .put(crate::log::TREE_LOG_OBJECTID, key, vec![0; 439])
        .unwrap();
    volume.commit_log().unwrap();
    // A device whose first write fails: were one made, that would be the
    // answer.
    let device = Failing::new(volume.into_device(), Refuse::Write, Some(1), true);
    assert!(matches!(
        WriteVolume::open(device),
        Err(Error::Unsupported(crate::Unsupported::Log))
    ));
}

/// A disk with 512-byte sectors may tear the superblock itself. The primary
/// is then refused, as Linux refuses it; what must hold is that nothing is
/// misread and the mirror still names a whole volume.
#[test]
fn a_torn_superblock_is_refused_and_its_mirror_is_whole() {
    let (device, want) = filled(4);
    let mut volume = WriteVolume::open(device.clone()).unwrap();
    let ino = volume.create(ROOT, b"after", &NEW).unwrap();
    volume.write_file(ino, 0, &[7; 5000], 5000).unwrap();
    volume.commit().unwrap();
    let log = volume.into_device().log;
    let at = log
        .iter()
        .position(|op| matches!(op, Op::Write(at, _) if *at == PRIMARY_OFFSET))
        .unwrap();
    let Op::Write(_, block) = &log[at] else {
        panic!("found as a write");
    };
    let (mut refused, mut opened) = (0, 0);
    for mask in 0u32..256 {
        let mut hurt = torn(&device, &log, at, 4096, &mut Rng::new(1));
        for sector in 0..8usize {
            if mask & (1 << sector) != 0 {
                let from = sector * 512;
                hurt.store(PRIMARY_OFFSET + from as u64, &block[from..from + 512]);
            }
        }
        match WriteVolume::open(hurt.clone()) {
            Ok(mut volume) => {
                opened += 1;
                let mut found = files(&mut volume).unwrap();
                let _ = found.remove(&b"after"[..]);
                assert!(found == want);
            }
            Err(Error::Volume(_)) => {
                refused += 1;
                let mut mirror = vec![0u8; 4096];
                hurt.read_at(SUPERBLOCK_OFFSETS[1], &mut mirror, ReadKind::Metadata)
                    .unwrap();
                mirror[48..56].copy_from_slice(&PRIMARY_OFFSET.to_le_bytes());
                let mirror = crate::commit::sealed(mirror).unwrap();
                hurt.store(PRIMARY_OFFSET, &mirror);
                let mut volume = WriteVolume::open(hurt).unwrap();
                assert!(files(&mut volume).unwrap() == want, "mask {mask:#x}");
            }
            Err(error) => panic!("mask {mask:#x}: {error}"),
        }
    }
    assert!(
        opened > 0 && refused > 0,
        "{opened} opened, {refused} refused"
    );
}

// ---------------------------------------------------------------------------
// A device that answers errors
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Refuse {
    Read,
    Write,
    /// The write fails, having written half.
    HalfWrite,
    Flush,
}

/// A device whose `at`th call of one kind fails, and perhaps all after it.
#[derive(Debug)]
struct Failing {
    inner: MemDevice,
    refuse: Refuse,
    at: Option<u64>,
    forever: bool,
    seen: Cell<u64>,
}

impl Failing {
    fn new(inner: MemDevice, refuse: Refuse, at: Option<u64>, forever: bool) -> Failing {
        Failing {
            inner,
            refuse,
            at,
            forever,
            seen: Cell::new(0),
        }
    }

    fn fails(&self) -> bool {
        self.seen.set(self.seen.get() + 1);
        self.at
            .is_some_and(|at| self.seen.get() == at || (self.forever && self.seen.get() > at))
    }
}

impl Device for Failing {
    fn read_at(
        &mut self,
        physical: u64,
        buf: &mut [u8],
        kind: ReadKind,
    ) -> core::result::Result<(), BtrfsError> {
        if self.refuse == Refuse::Read && self.fails() {
            return Err(BtrfsError::DeviceRead { physical });
        }
        self.inner.read_at(physical, buf, kind)
    }
}

impl WriteDevice for Failing {
    fn write_at(&mut self, physical: u64, data: &[u8]) -> Result<()> {
        if matches!(self.refuse, Refuse::Write | Refuse::HalfWrite) && self.fails() {
            // Half a primary superblock is a disk Linux refuses too, and
            // [`a_torn_superblock_is_refused_and_its_mirror_is_whole`] asks
            // what that one owes; here it lands whole or not at all.
            if self.refuse == Refuse::HalfWrite && physical != PRIMARY_OFFSET {
                self.inner.store(physical, &data[..data.len() / 2]);
            }
            return Err(Error::DeviceWrite { physical });
        }
        self.inner.write_at(physical, data)
    }

    fn flush(&mut self) -> Result<()> {
        if self.refuse == Refuse::Flush && self.fails() {
            return Err(Error::Flush);
        }
        self.inner.flush()
    }
}

/// One fixed script of writes, logs, renames and commits. Pushes the state
/// each completed promise covers, and stops at the first error.
fn script(volume: &mut WriteVolume<Failing>, start: &Files, states: &mut Vec<Files>) -> Result<()> {
    let mut now = start.clone();
    for round in 0..4u64 {
        let (ino, _) = volume.lookup(ROOT, b"file1")?.ok_or(Error::NotFound)?;
        let data = pattern(30_000 + round as usize * 5000, 77 + round);
        volume.truncate(ino, 0)?;
        volume.write_file(ino, 0, &data, data.len() as u64)?;
        let _ = now.insert(b"file1".to_vec(), data);
        volume.log_inode(ino)?;
        volume.commit_log()?;
        states.push(now.clone());
        let temporary = volume.create(ROOT, b"tmp", &NEW)?;
        let data = pattern(12_000, 99 + round);
        volume.write_file(temporary, 0, &data, 12_000)?;
        let (old, _) = volume.lookup(ROOT, b"file2")?.ok_or(Error::NotFound)?;
        volume.rename(ROOT, b"tmp", ROOT, b"file2", NOW)?;
        volume.evict(old)?;
        let _ = now.insert(b"file2".to_vec(), data);
        volume.commit()?;
        states.push(now.clone());
    }
    Ok(())
}

fn refused(refuse: Refuse, forever: bool) {
    let (device, start) = filled(4);
    // How many calls the script makes, and every state it passes through.
    let mut volume = WriteVolume::open(Failing::new(device.clone(), refuse, None, false)).unwrap();
    let mut all = vec![start.clone()];
    script(&mut volume, &start, &mut all).unwrap();
    let calls = volume.device.seen.get();
    let mut failures = Vec::new();
    for at in 1..=calls {
        let result = outcome(|| {
            let failing = Failing::new(device.clone(), refuse, Some(at), forever);
            let mut volume = match WriteVolume::open(failing) {
                Ok(volume) => volume,
                Err(_) if refuse == Refuse::Read => return,
                Err(error) => panic!("open: {error}"),
            };
            let mut states = vec![start.clone()];
            let answer = script(&mut volume, &start, &mut states);
            let kept = states.len() - 1;
            assert!(
                answer.is_err() || refuse == Refuse::Read,
                "the failure was swallowed"
            );
            // In place, as the mount does; the disk may still be refusing.
            volume.device.at = None;
            if volume.aborted().is_some() {
                volume
                    .reload_read_only()
                    .unwrap_or_else(|e| panic!("reload: {e}"));
                let found = files(&mut volume).unwrap();
                assert!(
                    all[kept..].iter().take(2).any(|state| *state == found),
                    "after the reload a promise is gone"
                );
                assert_eq!(volume.create(ROOT, b"no", &NEW), Err(Error::ReadOnly));
            }
            let mut again = WriteVolume::open(volume.into_device().inner)
                .unwrap_or_else(|e| panic!("reopen: {e}"));
            let found = files(&mut again).unwrap();
            assert!(
                all[kept..].iter().take(2).any(|state| *state == found),
                "after a remount a promise is gone"
            );
            again.commit().unwrap();
            check(&again.device);
        });
        if let Err(panic) = result {
            failures.push(std::format!("call {at} of {calls}: {panic}"));
        }
    }
    report(
        &std::format!("{refuse:?} refused, forever {forever}"),
        calls as usize,
        &failures,
    );
}

/// Verifies: L.btrfs.148
#[test]
fn a_refused_write_of_file_data_changes_nothing_and_aborts_nothing() {
    let (device, mut want) = filled(4);
    let failing = Failing::new(device, Refuse::HalfWrite, None, false);
    let mut volume = WriteVolume::open(failing).unwrap();
    // Someone else's work in the same transaction, which must live.
    let other = volume.create(ROOT, b"other", &NEW).unwrap();
    let data = pattern(20_000, 5);
    volume.write_file(other, 0, &data, 20_000).unwrap();
    let _ = want.insert(b"other".to_vec(), data);
    let (inline, _) = volume.lookup(ROOT, b"file0").unwrap().unwrap();
    let (regular, _) = volume.lookup(ROOT, b"file1").unwrap().unwrap();
    let body = pattern(30_000, 6);
    type Edit<'a> = &'a dyn Fn(&mut WriteVolume<Failing>) -> Result<()>;
    // A write over a file, one that turns an inline file regular (its old
    // bytes and its new ones each a write), and a cut inside a sector.
    let edits: [(&str, u64, Edit<'_>); 4] = [
        ("overwrite", 1, &|v| v.write_file(regular, 0, &body, 30_000)),
        ("unline", 1, &|v| v.write_file(inline, 4096, &body, 34_096)),
        ("unline", 2, &|v| v.write_file(inline, 4096, &body, 34_096)),
        ("cut", 1, &|v| v.truncate(regular, 5000)),
    ];
    for (what, at, edit) in edits {
        let room = volume.data_room();
        let before = volume.inode(regular).unwrap();
        volume.device.seen.set(0);
        volume.device.at = Some(at);
        assert!(
            matches!(edit(&mut volume), Err(Error::DeviceWrite { .. })),
            "{what} {at}"
        );
        volume.device.at = None;
        assert_eq!(volume.aborted(), None, "{what} {at}: aborted");
        assert_eq!(volume.data_room(), room, "{what} {at}: space kept");
        assert_eq!(volume.inode(regular).unwrap(), before, "{what} {at}");
        assert!(files(&mut volume).unwrap() == want, "{what} {at}: changed");
    }
    // The same writes again go through, and elsewhere.
    volume.write_file(regular, 0, &body, 30_000).unwrap();
    let _ = want.insert(b"file1".to_vec(), body.clone());
    volume.commit().unwrap();
    let mut again = WriteVolume::open(volume.into_device().inner).unwrap();
    assert!(files(&mut again).unwrap() == want, "after a remount");
    check(&again.device);
}

/// Verifies: L.btrfs.148
#[test]
fn a_refused_data_write_keeps_the_chunk_made_for_it_whole() {
    let (device, mut want) = filled(2);
    // More than the data chunks have room for, so the last piece written is
    // in a chunk made for it.
    let ready = |device: MemDevice| {
        let failing = Failing::new(device, Refuse::HalfWrite, None, false);
        let mut volume = WriteVolume::open(failing).unwrap();
        let big = volume.create(ROOT, b"big", &NEW).unwrap();
        volume.device.seen.set(0);
        (volume, big)
    };
    let (mut whole, big) = ready(device.clone());
    let size = whole.space.free_bytes(Kind::Data) + (1 << 20);
    let data = pattern(size as usize, 3);
    whole.write_file(big, 0, &data, size).unwrap();
    let writes = whole.device.seen.get();
    let (mut volume, big) = ready(device);
    let chunks = volume.chunks.iter().count();
    volume.device.at = Some(writes);
    assert!(matches!(
        volume.write_file(big, 0, &data, size),
        Err(Error::DeviceWrite { .. })
    ));
    volume.device.at = None;
    assert!(volume.chunks.iter().count() > chunks, "no chunk was made");
    assert_eq!(volume.aborted(), None);
    let _ = want.insert(b"big".to_vec(), Vec::new());
    assert!(files(&mut volume).unwrap() == want);
    volume.commit().unwrap();
    let mut again = WriteVolume::open(volume.into_device().inner).unwrap();
    assert!(files(&mut again).unwrap() == want);
    check(&again.device);
}

/// Verifies: L.btrfs.151
#[test]
fn a_cut_with_no_room_for_its_sector_changes_nothing() {
    let (device, mut want) = filled(4);
    let mut volume = WriteVolume::open(device).unwrap();
    let big = volume.create(ROOT, b"big", &NEW).unwrap();
    while volume.data_room() > 0 {
        let data = pattern(volume.data_room().min(1 << 20) as usize, 9);
        let at = volume.inode(big).unwrap().unwrap().size;
        volume.write_file(big, at, &data, 0).unwrap();
    }
    let _ = want.insert(b"big".to_vec(), read_ino(&mut volume, big).unwrap());
    let (ino, _) = volume.lookup(ROOT, b"file1").unwrap().unwrap();
    assert_eq!(volume.truncate(ino, 5000), Err(Error::NoSpace));
    assert_eq!(volume.aborted(), None, "a refused cut aborts nothing");
    assert!(files(&mut volume).unwrap() == want, "a refused cut cut");
    volume.commit().unwrap();
    let mut again = WriteVolume::open(volume.into_device()).unwrap();
    assert!(files(&mut again).unwrap() == want);
    check(&again.device);
}

/// Verifies: L.btrfs.148
#[test]
fn a_write_the_device_refused_goes_elsewhere_the_next_time() {
    /// Refuses every write of one place, as a bad sector does.
    #[derive(Debug)]
    struct BadSector(MemDevice, Option<u64>);
    impl Device for BadSector {
        fn read_at(
            &mut self,
            at: u64,
            buf: &mut [u8],
            kind: ReadKind,
        ) -> core::result::Result<(), BtrfsError> {
            self.0.read_at(at, buf, kind)
        }
    }
    impl WriteDevice for BadSector {
        fn write_at(&mut self, at: u64, data: &[u8]) -> Result<()> {
            let bad = *self.1.get_or_insert(at);
            if (at..at + data.len() as u64).contains(&bad) {
                return Err(Error::DeviceWrite { physical: at });
            }
            self.0.write_at(at, data)
        }
        fn flush(&mut self) -> Result<()> {
            self.0.flush()
        }
    }
    let (device, mut want) = filled(2);
    let mut volume = WriteVolume::open(BadSector(device, None)).unwrap();
    let (ino, _) = volume.lookup(ROOT, b"file1").unwrap().unwrap();
    let data = pattern(8192, 8);
    assert!(volume.write_file(ino, 0, &data, 8192).is_err());
    volume.write_file(ino, 0, &data, 8192).unwrap();
    let _ = want.insert(b"file1".to_vec(), {
        let mut whole = want.get(b"file1".as_slice()).unwrap().clone();
        whole[..8192].copy_from_slice(&data);
        whole
    });
    volume.commit().unwrap();
    let mut again = WriteVolume::open(volume.into_device().0).unwrap();
    assert!(files(&mut again).unwrap() == want);
    check(&again.device);
}

#[test]
fn every_write_refused_once_or_for_good_keeps_every_promise() {
    refused(Refuse::Write, false);
    refused(Refuse::Write, true);
}

#[test]
fn every_write_half_done_keeps_every_promise() {
    refused(Refuse::HalfWrite, false);
    refused(Refuse::HalfWrite, true);
}

#[test]
fn every_flush_refused_keeps_every_promise() {
    refused(Refuse::Flush, false);
    refused(Refuse::Flush, true);
}

#[test]
fn every_read_refused_keeps_every_promise() {
    refused(Refuse::Read, false);
    refused(Refuse::Read, true);
}

/// One unreadable copy of two is no failure: only file data has one copy.
#[test]
fn one_failed_metadata_read_does_not_fail_the_mount() {
    let (device, _) = filled(4);
    let volume =
        WriteVolume::open(Failing::new(device.clone(), Refuse::Read, None, false)).unwrap();
    let calls = volume.device.seen.get();
    let mut failures = Vec::new();
    // The first read is the superblock, of which the mount reads one copy.
    for at in 2..=calls {
        let failing = Failing::new(device.clone(), Refuse::Read, Some(at), false);
        if let Err(error) = WriteVolume::open(failing) {
            failures.push(std::format!("read {at}: {error}"));
        }
    }
    report("one failed read at mount", calls as usize - 1, &failures);
}

/// The scenario itself ends where the model says, uncut.
#[test]
fn the_scenario_matches_its_model() {
    for seed in 1..=4 {
        let run = scenario(seed, 30);
        let whole = torn(&run.base, &run.log, run.log.len(), 4096, &mut Rng::new(1));
        let _ = recovers(&run, run.log.len(), whole);
    }
}
