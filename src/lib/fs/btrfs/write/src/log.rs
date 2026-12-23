//! The log tree: making one file durable without committing everything.
//!
//! A commit writes every tree the transaction touched. That is the right
//! thing when a transaction has a lot in it and the wrong thing when a
//! program calls `fsync` on one file: the file's bytes are already on the
//! disk, and all that is missing is a durable record of where they are.
//!
//! btrfs keeps that record in a *log tree*, a tree outside the root tree
//! whose address the superblock names in `log_root`. A log commit writes the
//! log's blocks, flushes, and writes a superblock that is the last committed
//! one **plus** that address — so it names the old, whole trees, and the log
//! beside them. Nothing else moves. If the machine survives, the next real
//! commit drops the log (`drop_log`); if it does not, the
//! next mount finds `log_root` set and replays it
//! (`replay_log`), which puts the logged items into the fs
//! tree, commits, and clears the log.
//!
//! # What may be logged
//!
//! One inode's stat data, its file extents and their checksums. Not names:
//! a log that carried half a rename would have to carry the whole of it and
//! the directories either side, which is where Linux's tree-log gets its
//! size and its bugs. A caller that changed the shape of the tree commits
//! instead — [`WriteVolume::log_inode`] says it cannot log, and Linux takes
//! the same way out with `BTRFS_LOG_FORCE_COMMIT`.
//!
//! # Why replay may allocate
//!
//! The data a log names was written in a transaction that never committed,
//! so the committed extent tree does not know those extents and the
//! committed free-space tree calls them free. Replay therefore allocates
//! each logged extent at exactly its address before anything else can — it
//! runs at mount, before the volume is handed to anyone — as Linux's
//! `btrfs_alloc_logged_file_extent` does.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use ferrix_btrfs::items::{
    CSUM_TREE_OBJECTID, EXTENT_CSUM_KEY, EXTENT_CSUM_OBJECTID, EXTENT_DATA_KEY, ExtentData,
    ExtentDataBody, INODE_ITEM_KEY, ROOT_ITEM_KEY,
};
use ferrix_btrfs::tree::BtrfsKey;

use crate::bytes::{put_u8, put_u64};
use crate::extent::Backref;
use crate::fs::FS_TREE;
use crate::ranges::RangeSet;
use crate::space::Kind;
use crate::volume::Root;
use crate::{Error, Result, Unsupported, WriteDevice, WriteVolume, fallible};

/// The object id every log tree has: Linux's `BTRFS_TREE_LOG_OBJECTID`.
pub const TREE_LOG_OBJECTID: u64 = 0u64.wrapping_sub(6);

/// Superblock field offsets a log commit writes.
const SB_LOG_ROOT: usize = 96;
const SB_LOG_ROOT_TRANSID: usize = 104;
const SB_LOG_ROOT_LEVEL: usize = 200;

impl<D: WriteDevice> WriteVolume<D> {
    /// Whether a log is open, holding items not yet in the fs tree.
    #[must_use]
    pub fn has_log(&self) -> bool {
        self.roots.contains_key(&TREE_LOG_OBJECTID)
    }

    /// Bring the log's copy of inode `ino` up to date: its stat data, its
    /// file extents, and the checksums of the extents they name.
    ///
    /// The caller must have written the file's data first; the log records
    /// where it is, not what it is.
    ///
    /// The log always holds the whole of an inode, which is what a replay
    /// takes it for. An inode the log does not have yet is copied whole;
    /// after that only the extents changed since are, so that an `fsync`
    /// costs what was written and not what the file has. A file of thousands
    /// of extents, copied again at each one, had made each `fsync` write
    /// megabytes for 128 KiB of data.
    pub fn log_inode(&mut self, ino: u64) -> Result<()> {
        self.operation(|volume| {
            volume.open_log()?;
            if volume
                .get(FS_TREE, &BtrfsKey::new(ino, INODE_ITEM_KEY, 0))?
                .is_none()
            {
                return Err(Error::NotFound);
            }
            let first = BtrfsKey::new(ino, 0, 0);
            let last = BtrfsKey::new(ino, u8::MAX, u64::MAX);
            if let Some(changed) = volume.relog.remove(&ino) {
                let before = BtrfsKey::new(ino, EXTENT_DATA_KEY - 1, u64::MAX);
                let after = BtrfsKey::new(ino, EXTENT_DATA_KEY + 1, 0);
                volume.relog_items(&first, &before)?;
                for (start, len) in changed.iter() {
                    let end = start.saturating_add(len).saturating_sub(1);
                    volume.relog_items(
                        &BtrfsKey::new(ino, EXTENT_DATA_KEY, start),
                        &BtrfsKey::new(ino, EXTENT_DATA_KEY, end),
                    )?;
                }
                volume.relog_items(&after, &last)?;
            } else {
                volume.relog_items(&first, &last)?;
            }
            // With no room to remember it, the next logging copies it whole.
            // FALLIBLE: the map's own insert.
            let _ = fallible::insert(&mut volume.relog, ino, RangeSet::new());
            Ok(())
        })
    }

    /// Note that file `ino`'s extent at `start`, `len` bytes of the file, was
    /// made, cut or removed, for [`WriteVolume::log_inode`]. An inode not in
    /// the log is logged whole and needs no note; with no memory for one, it
    /// is logged whole again.
    pub(crate) fn extent_changed(&mut self, ino: u64, start: u64, len: u64) {
        if let Some(changed) = self.relog.get_mut(&ino)
            && changed.try_add(start, len.max(1)).is_err()
        {
            let _ = self.relog.remove(&ino);
        }
    }

    /// Make the log's items from `from` to `to`, all of one inode, those of
    /// the fs tree: what the log holds and the tree does not goes, and what
    /// differs is put, a file extent with its checksums. An item the log has
    /// already as it is keeps the checksums put with it: no data extent's
    /// checksums change, or its space goes to another, before the commit that
    /// drops the log.
    fn relog_items(&mut self, from: &BtrfsKey, to: &BtrfsKey) -> Result<()> {
        let items = self.range(FS_TREE, from, to)?;
        let logged = self.range(TREE_LOG_OBJECTID, from, to)?;
        for (key, _) in &logged {
            if items.binary_search_by_key(key, |(key, _)| *key).is_err() {
                self.delete(TREE_LOG_OBJECTID, key)?;
            }
        }
        for (key, data) in items {
            let same = logged
                .binary_search_by_key(&key, |(key, _)| *key)
                .is_ok_and(|at| logged.get(at).is_some_and(|(_, old)| *old == data));
            if same {
                continue;
            }
            let sums = if key.item_type == EXTENT_DATA_KEY {
                logged_extent(&key, &data, self.sectorsize())?
            } else {
                None
            };
            self.put(TREE_LOG_OBJECTID, key, data)?;
            if let Some((at, len)) = sums {
                self.log_sums(at, len)?;
            }
        }
        Ok(())
    }

    /// Start a log if none is open: an empty leaf owned by the log's id.
    fn open_log(&mut self) -> Result<()> {
        if self.has_log() {
            return Ok(());
        }
        self.ensure_space(64)?;
        let at = self.new_node(TREE_LOG_OBJECTID, 0, crate::node::Body::Leaf(Vec::new()))?;
        let _ = fallible::insert(
            &mut self.roots,
            TREE_LOG_OBJECTID,
            Root {
                bytenr: at,
                level: 0,
                generation: self.transid,
            },
        )?;
        Ok(())
    }

    /// Copy the checksums of `[at, at + len)` into the log.
    fn log_sums(&mut self, at: u64, len: u64) -> Result<()> {
        let end = at.saturating_add(len);
        let first = BtrfsKey::new(EXTENT_CSUM_OBJECTID, EXTENT_CSUM_KEY, at);
        let before = self
            .prev_item(CSUM_TREE_OBJECTID, &first)?
            .filter(|(key, _)| key.objectid == EXTENT_CSUM_OBJECTID)
            .map_or(first, |(key, _)| key);
        let last = BtrfsKey::new(EXTENT_CSUM_OBJECTID, EXTENT_CSUM_KEY, end.saturating_sub(1));
        for (key, data) in self.range(CSUM_TREE_OBJECTID, &before, &last)? {
            let covered = (data.len() as u64) / 4 * u64::from(self.sectorsize());
            if key.offset.saturating_add(covered) <= at {
                continue;
            }
            self.put(TREE_LOG_OBJECTID, key, data)?;
        }
        Ok(())
    }

    /// Make the log durable: write the log's own blocks, flush, and write a
    /// superblock that names the last commit's trees and this log. The
    /// transaction's other blocks are left for the commit: a replay reads
    /// none of them.
    ///
    /// Cheaper than a commit because none of the bookkeeping settles: no
    /// delayed refs run, no block group items, no free-space tree, no root
    /// items. What it costs is that the log must be replayed after a crash.
    ///
    /// A transaction that made a chunk is committed instead. The superblock a
    /// log commit writes names the last commit's chunk tree, which does not
    /// have that chunk, so a log in it, or naming data in it, would leave a
    /// crash a volume that does not mount. Any new chunk will do for that:
    /// they are rare, and which of them the log touches is not worth asking.
    pub fn commit_log(&mut self) -> Result<()> {
        if self.chunks_changed && self.has_log() {
            return self.commit();
        }
        self.guarded_with(None, |volume| {
            if !volume.has_log() {
                return Ok(());
            }
            let log = volume.root(TREE_LOG_OBJECTID)?;
            volume.write_log(log)?;
            let mut block = fallible::copy(&volume.superblock)?;
            let bad = Error::Inconsistent("superblock field out of range");
            put_u64(&mut block, SB_LOG_ROOT, log.bytenr).ok_or(bad)?;
            put_u64(&mut block, SB_LOG_ROOT_TRANSID, volume.transid).ok_or(bad)?;
            put_u8(&mut block, SB_LOG_ROOT_LEVEL, log.level).ok_or(bad)?;
            let block = crate::commit::sealed(block)?;
            volume
                .device
                .write_durable(ferrix_btrfs::superblock::PRIMARY_OFFSET, &block)
        })
    }

    /// Make the blocks of the log at `log` durable, and seal them.
    fn write_log(&mut self, log: Root) -> Result<()> {
        let mut blocks = Vec::new();
        self.collect_blocks(log, &mut blocks)?;
        let changed = fallible::collect(
            blocks
                .iter()
                .map(|&(bytenr, _)| bytenr)
                .filter(|bytenr| self.dirty.contains_key(bytenr)),
        )?;
        self.write_nodes(&changed)?;
        self.device.flush()?;
        self.seal_log(&blocks)
    }

    /// Hand the blocks a log commit made durable back to the transaction as
    /// blocks it does not own, so the next edit copies them instead of
    /// writing over them, and have the allocator keep them until a commit
    /// has replaced the superblock that names them.
    ///
    /// Copy-on-write is usually about what the last *commit* can reach; a
    /// log commit puts a second thing out of reach. Its superblock is on the
    /// disk and names these blocks, so an edit that wrote over one would put
    /// the next transaction's items under the promise this log made, and a
    /// crash before the next log commit would replay them. It cost a night
    /// to find: the file came back holding what a later `fsync` wrote, not
    /// the one the log had promised.
    fn seal_log(&mut self, blocks: &[(u64, u8)]) -> Result<()> {
        for &(bytenr, _) in blocks {
            self.space
                .keep_log_block(bytenr, u64::from(self.geometry.nodesize))?;
            if let Some(node) = self.dirty.remove(&bytenr) {
                // The clean nodes are a cache, and this one is on the disk:
                // with no room for it, it is read again when next wanted.
                // FALLIBLE: the clean nodes' own insert.
                let _ = self.clean.insert(bytenr, node);
            }
        }
        Ok(())
    }

    /// Forget the log: its blocks go back to the allocator, and the next
    /// superblock written will not name one. Called by every commit, since a
    /// commit puts everything the log held into the trees themselves.
    pub(crate) fn drop_log(&mut self) -> Result<()> {
        self.relog.clear();
        let Some(root) = self.roots.remove(&TREE_LOG_OBJECTID) else {
            return Ok(());
        };
        let mut blocks = Vec::new();
        self.collect_blocks(root, &mut blocks)?;
        for (bytenr, level) in blocks {
            let _ = self.dirty.remove(&bytenr);
            let _ = self.clean.remove(&bytenr);
            self.refs.add(
                bytenr,
                u64::from(self.nodesize()),
                Some(level),
                Backref::Tree {
                    root: TREE_LOG_OBJECTID,
                },
                -1,
            )?;
        }
        let _ = self.stale_roots.remove(&TREE_LOG_OBJECTID);
        Ok(())
    }

    /// Every item of the log at `root`, which the superblock on the disk
    /// names.
    ///
    /// Blocks and items are read now, and nothing is read from the log again.
    /// Its blocks are pinned all the same: the committed free space includes
    /// them, since the log was never committed, and the superblock names them
    /// until the replay's commit is down. A node written over one would leave
    /// a crash during the replay with no log, or with another tree's leaf in
    /// its place.
    fn take_log(&mut self, root: Root) -> Result<Vec<(BtrfsKey, Vec<u8>)>> {
        let _ = fallible::insert(&mut self.roots, TREE_LOG_OBJECTID, root)?;
        let mut blocks = Vec::new();
        self.collect_blocks(root, &mut blocks)?;
        let items = self.range(TREE_LOG_OBJECTID, &BtrfsKey::MIN, &BtrfsKey::MAX)?;
        let _ = self.roots.remove(&TREE_LOG_OBJECTID);
        // Linux's log root is a tree of root items, one for each subvolume's
        // log, and what it logs of an inode is not the whole of it. Taken
        // for a log of ours, those root items would go into the fs tree and
        // what Linux promised would be gone without a word.
        if items.iter().any(|(key, _)| key.item_type == ROOT_ITEM_KEY) {
            return Err(Error::Unsupported(Unsupported::Log));
        }
        for (block, _) in blocks {
            self.space
                .pin_log_block(block, u64::from(self.geometry.nodesize))?;
            let _ = self.dirty.remove(&block);
            let _ = self.clean.remove(&block);
        }
        Ok(items)
    }

    /// Every block of the tree at `root`, with its level.
    fn collect_blocks(&mut self, root: Root, out: &mut Vec<(u64, u8)>) -> Result<()> {
        let mut stack = Vec::new();
        fallible::push(&mut stack, (root.bytenr, root.level, root.generation))?;
        while let Some((at, level, generation)) = stack.pop() {
            self.load(at, level, generation)?;
            fallible::push(out, (at, level))?;
            if let crate::node::Body::Internal(ptrs) = &self.node(at)?.body {
                for ptr in ptrs {
                    fallible::push(
                        &mut stack,
                        (ptr.blockptr, level.saturating_sub(1), ptr.generation),
                    )?;
                }
            }
        }
        Ok(())
    }

    /// Put everything a log holds into the fs tree, commit, and clear the
    /// log. Run at mount, before anything else may allocate, because the
    /// extents the log names are free as far as the committed trees know.
    pub(crate) fn replay_log(&mut self, bytenr: u64, level: u8, generation: u64) -> Result<()> {
        // Linux stopped writing `log_root_transid` — it is `__unused` there —
        // so a log it wrote says nothing about its generation. The log of a
        // transaction that never committed carries the one after the last
        // commit, which is what its blocks will say.
        let generation = if generation == 0 {
            self.committed.saturating_add(1)
        } else {
            generation
        };
        let root = Root {
            bytenr,
            level,
            generation,
        };
        let items = self.take_log(root)?;
        // The stat data goes in last. Replaying an extent adjusts the
        // inode's `nbytes` as it drops what the range held before, and the
        // logged item already says what `nbytes` ends up being — it is the
        // one the logging transaction wrote.
        let mut stat = Vec::new();
        // The extents the replay restored. A log may hold checksums for
        // extents an later logging of the same inode replaced — nothing
        // deletes them, because they are filed under the checksum tree's
        // object id and not the inode's — and a checksum for data nothing
        // points at is something `btrfs check` refuses. So only the sums
        // inside these ranges are kept.
        let mut restored = RangeSet::new();
        // A log carries the whole of an inode, so the file is exactly what
        // the log names and the committed tree's extents anywhere else are
        // gone. `logged` remembers what each inode's log covers; the gaps
        // are dropped below, once the extents are in. Leaving them would
        // leave `nbytes` — the logged one, which counts the log's extents
        // and nothing else — short of what the file holds.
        let mut logged: BTreeMap<u64, Vec<(u64, u64)>> = BTreeMap::new();
        for (key, data) in &items {
            match key.item_type {
                INODE_ITEM_KEY => {
                    let _ = fallible::entry(&mut logged, key.objectid, Vec::new)?;
                }
                EXTENT_DATA_KEY => {
                    let extent = ExtentData::parse_item(key, data, self.sectorsize())?;
                    let end = extent
                        .end(key, self.sectorsize())
                        .ok_or(Error::Inconsistent("logged extent ends nowhere"))?;
                    let ranges = fallible::entry(&mut logged, key.objectid, Vec::new)?;
                    fallible::push(ranges, (key.offset, end))?;
                }
                _ => {}
            }
        }
        for (key, data) in items {
            match key.item_type {
                EXTENT_CSUM_KEY => self.replay_sums(&key, &data, &restored)?,
                EXTENT_DATA_KEY => self.replay_extent(&key, data, &mut restored)?,
                INODE_ITEM_KEY => fallible::push(&mut stat, (key, data))?,
                _ => self.put(FS_TREE, key, data)?,
            }
        }
        for (ino, mut ranges) in logged {
            ranges.sort_unstable();
            let mut at = 0;
            for (start, end) in ranges {
                if start > at {
                    self.drop_extents(ino, at, start)?;
                }
                at = at.max(end);
            }
            self.drop_extents(ino, at, u64::MAX)?;
        }
        for (key, data) in stat {
            self.put(FS_TREE, key, data)?;
        }
        self.commit()
    }

    /// Replay one file extent: allocate what it names, then record it, and
    /// remember the disk range so its checksums are kept.
    fn replay_extent(
        &mut self,
        key: &BtrfsKey,
        data: Vec<u8>,
        restored: &mut RangeSet,
    ) -> Result<()> {
        let sector = self.sectorsize();
        let extent = ExtentData::parse_item(key, &data, sector)?;
        let end = extent
            .end(key, sector)
            .ok_or(Error::Inconsistent("logged extent ends nowhere"))?;
        self.drop_extents(key.objectid, key.offset, end)?;
        if let ExtentDataBody::Regular(file) | ExtentDataBody::Prealloc(file) = extent.body
            && file.disk_bytenr != 0
        {
            // One extent cut in two is named by two file extents; it is
            // allocated once, and referred to twice.
            if !restored.contains(file.disk_bytenr, file.disk_num_bytes) {
                // An extent the extent tree already names was written by a
                // transaction that committed — an overwrite in the middle of
                // a file leaves the two ends naming it — and it is in use
                // already; only the reference below is new. One the extent
                // tree has never heard of was written by the transaction
                // that logged and never committed, so the free space still
                // holds it and the replay must take it back, exactly where
                // it is, before anything else can have it.
                if self.extent_items(file.disk_bytenr)?.is_empty() {
                    let (at, len) = (file.disk_bytenr, file.disk_num_bytes);
                    // FALLIBLE: the allocator's own `reserve`, which takes
                    // space, and reports running out of memory for it.
                    self.space.reserve(at, len, Kind::Data)?;
                }
                let _ = restored.try_insert(file.disk_bytenr, file.disk_num_bytes)?;
            }
            self.refs.add(
                file.disk_bytenr,
                file.disk_num_bytes,
                None,
                Backref::Data {
                    root: FS_TREE,
                    objectid: key.objectid,
                    offset: key.offset.wrapping_sub(file.offset),
                },
                1,
            )?;
        }
        self.put(FS_TREE, *key, data)
    }

    /// Replay the part of a run of checksums that covers data the replay
    /// restored, a sector at a time, joining what is next to what.
    fn replay_sums(&mut self, key: &BtrfsKey, data: &[u8], restored: &RangeSet) -> Result<()> {
        let sector = u64::from(self.sectorsize());
        let mut run: Vec<u8> = Vec::new();
        let mut start = key.offset;
        for (index, sum) in data.as_chunks::<4>().0.iter().enumerate() {
            let at = key
                .offset
                .saturating_add((index as u64).saturating_mul(sector));
            if restored.contains(at, sector) {
                if run.is_empty() {
                    start = at;
                }
                fallible::extend_from_slice(&mut run, sum)?;
                continue;
            }
            self.put_sums(start, core::mem::take(&mut run))?;
        }
        self.put_sums(start, run)
    }

    /// Put one run of checksums into the checksum tree, over whatever the
    /// tree holds for that range.
    fn put_sums(&mut self, at: u64, sums: Vec<u8>) -> Result<()> {
        if sums.is_empty() {
            return Ok(());
        }
        let covered = (sums.len() as u64) / 4 * u64::from(self.sectorsize());
        crate::csum::delete_range(self, at, covered)?;
        let key = BtrfsKey::new(EXTENT_CSUM_OBJECTID, EXTENT_CSUM_KEY, at);
        self.put(CSUM_TREE_OBJECTID, key, sums)
    }
}

/// The disk range a file extent's checksums cover, if it has any.
fn logged_extent(key: &BtrfsKey, data: &[u8], sectorsize: u32) -> Result<Option<(u64, u64)>> {
    let extent = ExtentData::parse_item(key, data, sectorsize)?;
    let ExtentDataBody::Regular(file) = extent.body else {
        return Ok(None);
    };
    if file.disk_bytenr == 0 {
        return Ok(None);
    }
    let (at, len) = if extent.is_uncompressed() {
        (file.disk_bytenr.saturating_add(file.offset), file.num_bytes)
    } else {
        (file.disk_bytenr, file.disk_num_bytes)
    };
    Ok(Some((at, len)))
}
