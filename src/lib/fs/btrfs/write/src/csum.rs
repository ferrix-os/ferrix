//! The checksum tree: one CRC-32C per data sector, in runs.
//!
//! An `EXTENT_CSUM` item is keyed by the logical address its first sector is
//! at and holds four bytes per sector, with no header. Runs may be split and
//! joined freely — btrfs only requires that no two overlap — so this writer
//! keeps it simple: new data gets items of its own, and freeing an extent
//! cuts every item it overlaps down to the parts outside it.
//!
//! `btrfs check` compares the two directions: a checksum with no data extent
//! under it is an error, and so is a checksummed file's extent with a sector
//! the tree has no checksum for. So the sums of an extent must go exactly
//! when its last reference does.

use alloc::vec::Vec;

use ferrix_btrfs::items::{CSUM_TREE_OBJECTID, CsumItem, EXTENT_CSUM_KEY, EXTENT_CSUM_OBJECTID};
use ferrix_btrfs::tree::{BtrfsKey, HEADER_SIZE, ITEM_SIZE};
use ferrix_btrfs::volume::ReadKind;
use ferrix_btrfs::{BtrfsError, crc32c};

use crate::node::LeafItem;
use crate::{Error, Result, WriteDevice, WriteVolume, fallible};

/// Bytes per checksum.
const CSUM_SIZE: u64 = 4;

/// The key of the checksum item starting at `logical`.
const fn csum_key(logical: u64) -> BtrfsKey {
    BtrfsKey::new(EXTENT_CSUM_OBJECTID, EXTENT_CSUM_KEY, logical)
}

/// The sums of the `count` sectors from the sector-aligned `start`, as this
/// transaction's checksum tree has them. A sector the tree has none for gets
/// zero, which is what Linux compares it with, and so does `ferrix-btrfs`.
fn stored_sums<D: WriteDevice>(
    volume: &mut WriteVolume<D>,
    start: u64,
    count: usize,
) -> Result<Vec<u32>> {
    let sectorsize = volume.sectorsize();
    let sector = u64::from(sectorsize);
    let end = start.saturating_add((count as u64).saturating_mul(sector));
    let mut sums = fallible::filled(0u32, count)?;
    // The item holding `start`'s sum begins at or before it.
    let is_sum = |item: &LeafItem| {
        item.key.objectid == EXTENT_CSUM_OBJECTID && item.key.item_type == EXTENT_CSUM_KEY
    };
    let mut at = volume
        .prev_ref(CSUM_TREE_OBJECTID, &csum_key(start))?
        .filter(|item| is_sum(item))
        .map_or(start, |item| item.key.offset);
    while let Some(item) = volume.next_ref(CSUM_TREE_OBJECTID, &csum_key(at))? {
        if !is_sum(item) || item.key.offset >= end {
            break;
        }
        let bad = Error::Volume(BtrfsError::BadItem {
            item_type: EXTENT_CSUM_KEY,
        });
        let from = item.key.offset;
        let whole = from.is_multiple_of(sector) && item.data.len().is_multiple_of(4);
        if !whole {
            return Err(bad);
        }
        let run = CsumItem::new(from, sectorsize, &item.data)?;
        for (sum, logical) in sums
            .iter_mut()
            .zip((start..end).step_by(sectorsize as usize))
        {
            if let Some(stored) = run.checksum_for(logical) {
                *sum = stored;
            }
        }
        at = from.checked_add(1).ok_or(bad)?;
    }
    Ok(sums)
}

/// Read the whole sectors of data at logical `at` into `dest`, from the first
/// copy whose every sector agrees with its checksum. [`BtrfsError::DataChecksum`]
/// when none does, and then `dest` holds nothing to be used.
pub(crate) fn read_checked<D: WriteDevice>(
    volume: &mut WriteVolume<D>,
    at: u64,
    dest: &mut [u8],
) -> Result<()> {
    let step = volume.sectorsize() as usize;
    let sums = stored_sums(volume, at, dest.len().div_ceil(step))?;
    read_copies(volume, at, dest, |data| {
        for (index, (bytes, &stored)) in data.chunks(step).zip(&sums).enumerate() {
            let computed = crc32c(bytes);
            if computed != stored {
                let logical = at.saturating_add((index as u64).saturating_mul(step as u64));
                return Err(BtrfsError::DataChecksum {
                    logical,
                    stored,
                    computed,
                });
            }
        }
        Ok(())
    })
}

/// Read data at logical `at` into `dest` from the first copy that reads and
/// passes `check`; the first copy's error when none does.
pub(crate) fn read_copies<D: WriteDevice>(
    volume: &mut WriteVolume<D>,
    at: u64,
    dest: &mut [u8],
    check: impl Fn(&[u8]) -> core::result::Result<(), BtrfsError>,
) -> Result<()> {
    let mut first = None;
    for physical in volume.chunks.copies(at, dest.len() as u64)? {
        let read = volume
            .device
            .read_at(physical, dest, ReadKind::Data)
            .and_then(|()| check(dest));
        match read {
            Ok(()) => return Ok(()),
            // Not the copy's fault: another copy would meet the same.
            Err(BtrfsError::OutOfMemory) => return Err(Error::OutOfMemory),
            Err(error) => {
                let _ = first.get_or_insert(error);
            }
        }
    }
    Err(first.map_or(
        Error::Inconsistent("data extent has no copy"),
        Error::Volume,
    ))
}

/// Delete the sums of `[start, start + len)`, keeping the parts of any item
/// that lie outside it.
pub(crate) fn delete_range<D: WriteDevice>(
    volume: &mut WriteVolume<D>,
    start: u64,
    len: u64,
) -> Result<()> {
    let sector = u64::from(volume.sectorsize());
    let end = start
        .checked_add(len)
        .ok_or(Error::Inconsistent("checksum range wraps"))?;
    let first = volume
        .prev_item(CSUM_TREE_OBJECTID, &csum_key(start))?
        .filter(|(key, _)| key.objectid == EXTENT_CSUM_OBJECTID && key.item_type == EXTENT_CSUM_KEY)
        .map_or(csum_key(start), |(key, _)| key);
    let last = csum_key(end.saturating_sub(1));
    for (key, data) in volume.range(CSUM_TREE_OBJECTID, &first, &last)? {
        let sums = (data.len() as u64) / CSUM_SIZE;
        let item_end = key.offset.saturating_add(sums.saturating_mul(sector));
        if item_end <= start || key.offset >= end {
            continue;
        }
        // The parts kept are copied before the item goes, so running out
        // of memory for them changes nothing.
        let head = if key.offset < start {
            let keep = ((start - key.offset) / sector).saturating_mul(CSUM_SIZE);
            let head = data
                .get(..usize::try_from(keep).map_err(|_| Error::ItemTooLarge)?)
                .unwrap_or_default();
            Some(fallible::copy(head)?)
        } else {
            None
        };
        let tail = if item_end > end {
            let skip = ((end - key.offset) / sector).saturating_mul(CSUM_SIZE);
            let tail = data
                .get(usize::try_from(skip).map_err(|_| Error::ItemTooLarge)?..)
                .unwrap_or_default();
            Some(fallible::copy(tail)?)
        } else {
            None
        };
        volume.delete(CSUM_TREE_OBJECTID, &key)?;
        if let Some(head) = head {
            // FALLIBLE: the tree's own insert, which reports running out of memory.
            volume.insert(CSUM_TREE_OBJECTID, key, head)?;
        }
        if let Some(tail) = tail {
            // FALLIBLE: the tree's own insert.
            volume.insert(CSUM_TREE_OBJECTID, csum_key(end), tail)?;
        }
    }
    Ok(())
}

/// Insert the sums of the sectors starting at `start`, one per entry of
/// `sums`, in items no larger than a leaf holds comfortably.
///
/// The range must hold no sums already: it is newly allocated data, and the
/// sums of whatever was there before went when that was freed.
pub(crate) fn insert_sums<D: WriteDevice>(
    volume: &mut WriteVolume<D>,
    start: u64,
    sums: &[u32],
) -> Result<()> {
    let sector = u64::from(volume.sectorsize());
    // Linux's `MAX_CSUM_ITEMS`: what fits in a leaf beside two descriptors,
    // less one.
    let per_item = (volume.nodesize() as usize)
        .saturating_sub(HEADER_SIZE)
        .saturating_sub(2 * ITEM_SIZE)
        / CSUM_SIZE as usize;
    let per_item = per_item.saturating_sub(1).max(1);
    let mut at = start;
    for piece in sums.chunks(per_item) {
        let mut data = fallible::with_capacity(piece.len().saturating_mul(CSUM_SIZE as usize))?;
        for sum in piece {
            fallible::extend_from_slice(&mut data, &sum.to_le_bytes())?;
        }
        // FALLIBLE: the tree's own insert.
        volume.insert(CSUM_TREE_OBJECTID, csum_key(at), data)?;
        at = at.saturating_add((piece.len() as u64).saturating_mul(sector));
    }
    Ok(())
}
