//! btrfs mounted read-write, over `ferrix-btrfs-write`.
//!
//! The read-only mount beside this one ([`crate::Btrfs`]) reads a volume that
//! cannot change, which is what lets it read with no lock held. A writable
//! mount cannot: every read must see the transaction the writes are going
//! into — a file created a moment ago is not on the disk yet — and two edits
//! to one tree cannot run at once. So this mount keeps the whole volume
//! behind one lock, `ferrix_sync::SleepLock`, whose waiters sleep rather than
//! spin, because an operation under it does I/O.
//!
//! # What holds what
//!
//! The lock order is: the volume, then an inode's own locks. It is never the
//! other way round, and one rule keeps it honest: **nothing calls into the
//! page cache while holding the volume lock, except to read a page that is
//! certainly present.** A page cache miss is filled from the volume, which
//! takes the lock; a writeback reads only pages something wrote, which are
//! present by construction, so it cannot miss.
//!
//! # Writes become extents at the commit, not at the write
//!
//! A `write` goes into the page cache and is remembered as a dirty page. The
//! commit — `fsync`, `sync`, unmount, or enough dirty bytes — turns each run
//! of dirty pages into extents with their checksums. That is what makes an
//! append of a byte at a time cost one extent rather than one per byte, and
//! it is why a program that does not `fsync` can lose its last writes, as on
//! any filesystem.
//!
//! A write through a shared mapping reaches no method here: the program writes
//! the page directly. The store knows which, since a Clean page is mapped
//! read-only and its first write faults (`docs/microkernel/K3b.md`): a writeback
//! asks it (`Pages::mapped_writes`), before the dirty set's spin lock and under the
//! volume's sleeping lock, and tells it how that went (`Pages::mapped_writes_done`)
//! before the lock goes, so one inode's write-backs never overlap. This is the one
//! call into the page cache made holding the volume lock on purpose: it reads no
//! file and waits for nothing but a shootdown, and it takes nothing that waits for
//! the volume. "Done" means in extents of the open transaction, not committed.
//!
//! # What is written stays
//!
//! The dirty pages and the length a write gave are in the inode object, and
//! nothing else keeps that object: the VFS holds a bounded number of names,
//! and a file closed and not looked up again loses its last reference. So
//! the mount holds every object with dirty pages itself, from the write that
//! dirtied the first until the writeback, as Linux's list of dirty inodes
//! does. Without that, a build that closes an object file and opens it
//! again to archive it read back whatever the last commit had written. A
//! file handed out for mapping is held too, since the mapping may write
//! without a word to the mount, until a writeback finds no mapping left that
//! may: a linker writes its output through one.
//!
//! # Clean pages may be reclaimed
//!
//! A page written back, and not written since, holds what the volume holds,
//! and the kernel's reclaim may drop it and fill it again from here as it
//! does a read-only mount's (`PageSource::reclaim_clean`). A dirty page is
//! never handed over; nor is one a write is copying into, a truncation is
//! cutting or a writeback is reading, each of which names its pages in the
//! inode's `still` list for as long as it touches them. While reclaim drops
//! the pages it was handed it sets `reclaiming`, and a write that would
//! start then waits for it, so a write never copies into a frame that is
//! being given back, and a writeback never reads a page that went between
//! taking the dirty set and reading it -- which would fill it through the
//! volume lock the writeback holds. Reclaim never waits for a write: it
//! leaves what is held.
//!
//! # A cut file is the volume's again
//!
//! A truncation writes back what it keeps, cuts the volume, which zeroes the
//! rest of the sector the cut falls in, and only then cuts the cache, all
//! under one hold of the volume. So a cut the volume refuses -- no room for
//! that sector, no memory, a disk that will not take it -- leaves cache and
//! volume as they were. When the cache was cut first, a refused one left it
//! reading zeros where the volume still had the file, and a write there and
//! an `fsync` put those zeros on the disk. The cache asks nothing past a cut
//! of the volume (`Pages::discard_from`) until it is told that the volume
//! holds it too (`Pages::source_cut`): what is written past the cut is then
//! the volume's to fill like any other clean page. Until that word existed
//! the cache forgot the volume from the cut on for the life of the inode's
//! object, and a page written there, written back and reclaimed read as
//! zeros, though the disk held it: Steam's pid file, made by `O_TRUNC` and
//! five bytes, read five zero bytes once a game's load had reclaimed the
//! cache, and a write into part of such a page wrote zeros back over the
//! bytes around it (N150 box, 2026-11-13).
//!
//! # A writeback lets the lock go between slices
//!
//! Every read of a page the cache does not hold takes the volume lock, and a
//! commit holds it while it writes every dirty page back. A program writing
//! steadily commits every `COMMIT_THRESHOLD` bytes, and so held the lock
//! most of the time: four compilers started cold beside a writer on the
//! same mount waited for it for nearly all of a minute and built nothing
//! (`docs/GAME-PATH.md` §12, R3, 2026-10-14). So a commit first writes the
//! dirty pages back a slice of `WRITEBACK_PAGES` at a time, each slice
//! under a hold of its own, and between slices lets in whoever was waiting
//! for the lock then (`Shared::give_way`), since the lock lets a newcomer
//! take it ahead of a woken waiter. Only the last slice and the commit
//! itself are done under one hold, as before.
//!
//! # A file renamed over another takes its bytes along
//!
//! Writing a file under a new name and renaming it over the old one is how
//! programs replace a file whole, and most of them never `fsync` it. A
//! commit that carried the rename without the new file's bytes would leave
//! the name on an empty file after a crash: neither the old content nor the
//! new. Any commit can do that, not only the next periodic one: an `fsync`
//! of any file after the rename commits the tree's shape, and writes back
//! only that file. So `rename` writes back the moved file's dirty pages into
//! the running transaction, under the same hold of the lock, before it moves
//! the name, whenever the name it takes was a regular file's: whatever
//! commit carries the rename carries those bytes, and a crash finds the old
//! file or the new one whole. Linux's btrfs starts the same writeback in
//! `btrfs_rename` (`filemap_flush` when the rename replaces a file), as
//! ext4's `auto_da_alloc` does; here it is in the transaction itself rather
//! than only started. A writeback the volume has no room for keeps its pages
//! dirty and the rename goes ahead, as before (N150 box, 2026-10-25: Wine's
//! `ntdll.so`, replaced by `mv -f`, was 0 bytes after a power cycle).
//!
//! # Room is taken at the write
//!
//! Since a write's extents are made at the commit, a volume that has run
//! out would only find out there, after `write` had said yes. So a write
//! takes its room when it dirties a page: the mount keeps the bytes its dirty
//! pages will need (`reserved`) against what the volume can still take
//! (`room`), and a write past that answers `ENOSPC` -- or the part that fits
//! -- as on Linux, whose btrfs reserves data space in `write` the same way.
//! The writeback then measures each run before it changes anything, so a
//! volume that is full after all answers `ENOSPC` with the pages kept dirty,
//! rather than half-writing a file into the transaction.
//!
//! Room a deletion frees comes back only once the commit is down. So a sync
//! whose writeback ran out goes once more when its commit made room, and a
//! write that finds too little after an unlink, a rename or a truncation
//! commits and measures again before it answers `ENOSPC`.
//!
//! The trees are measured the same way, by the write path: an operation is
//! refused with `ENOSPC` before its first edit unless the trees have room
//! for its worst case and for the commit (`WriteVolume::admit`).
//!
//! # A refused write of file data
//!
//! File data is written before any tree is changed for it, so a write of it
//! the device refuses aborts nothing (L.btrfs.148): the pages stay dirty, the
//! `fsync` or `sync` that wanted them answers `EIO`, everything else goes on,
//! and the next writeback puts them somewhere else. Linux too fails the one
//! file and leaves the mount writable, but forgets the pages. Only a refused
//! tree block or superblock aborts, below.
//!
//! # After an aborted transaction
//!
//! An edit that fails half-way -- a disk error under a tree, a volume that
//! contradicts itself -- aborts the transaction, which nothing may commit. The
//! operation that aborted it reloads the volume from its last commit as it
//! lets the lock go (`Using`), which makes the mount read-only, says so through the `notice` the mount was given, and goes on
//! answering reads; Linux turns a btrfs mount read-only on an abort too.
//! What the aborted transaction held is lost, as on Linux. A change of names
//! is answered `EROFS` before the name is looked for, and the VFS asks again
//! for every name it remembers (`Inode::names_went_back`), so that one made
//! or moved by the lost transaction is neither opened nor deleted.
//!
//! The reload reads the last commit's chunks, roots and free space again,
//! and that takes memory. A reload that ran out of it is tried again at
//! the next use but a page-in, answering `ENOMEM` until one works -- so while memory is
//! short every use reads the chunk tree and the roots again, and fails --
//! and only one that could not read the disk leaves the mount answering
//! `EIO` for good. `ENOMEM`, not `EIO`, because a page-in answered `EIO`
//! is a `SIGBUS`, while one answered `ENOMEM` goes to the fault's reclaim
//! and OOM kill and is tried again. Reading what
//! is committed never waits on the writer's state for longer than memory
//! is short: on the N150 box a transaction aborted out of memory, its
//! reload ran out too, and every page-in from the root answered `EIO`
//! from then on, which ended every program it held (2026-11-08,
//! `docs/BTRFS-PRESSURE.md`).
//!
//! # A page-in does nothing but read
//!
//! A page of a file is filled on the stack of whoever touched it: a fault's,
//! which may stand under a signal's frame or a system call's copy already.
//! So a page-in (`Source`) takes the volume by `Shared::lock_to_read`,
//! which neither deletes the files whose last user has gone nor reads an
//! aborted volume again; both go deeper than the read (F-168). Every other
//! operation does the first, the next `sync` at the latest. For the second,
//! a page-in only ever meets a volume whose reload ran out of memory, since
//! whoever aborts a transaction reloads the volume before it lets go. It
//! answers `ENOMEM`, and the reload goes again at the next other use, a
//! `read` or a `write` of a file included; a host whose programs may do
//! nothing but fault is told as a reload runs out
//! ([`RwBtrfs::tell_when_short`]) and calls [`RwBtrfs::read_again`] from a
//! task of its own until it answers that none is owed.
//!
//! # Clean tree nodes are given back between operations
//!
//! The volume keeps the tree nodes it read and did not change, a cache of
//! the disk, and never drops one inside an operation: a walk down a tree
//! goes back to the nodes it loaded (finding F-99). So the cache is brought
//! back to its size each time the lock is taken (`Shared::lock_to_read`), before
//! the operation that took it runs, and a reclaim of the whole machine asks
//! for clean nodes the same way, between operations: `RwBtrfs::drop_clean`
//! takes the lock only if it is free, so a reclaim never waits for an
//! operation -- one that is itself allocating would wait for it in turn --
//! and drops a bounded batch, oldest first. What the cache holds is counted
//! as the lock is let go (`clean_bytes`), for `MemAvailable`.
//!
//! # Deleting what is still open
//!
//! Unlinking a file that something still holds, or renaming another over it,
//! leaves the inode with an orphan item, as btrfs does. When the last reference to the inode object
//! goes, its number joins a list the next operation but a page-in drains,
//! which deletes it for good. A crash before that leaves the orphan item, and the next mount
//! cleans it up.

use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::collections::btree_set::Range;
use alloc::sync::{Arc, Weak};
use alloc::vec;
use alloc::vec::Vec;
use core::any::Any;
use core::fmt;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use ferrix_btrfs::BtrfsError;
use ferrix_btrfs::items::Timespec as BtrfsTime;
use ferrix_btrfs_write::fs::NewInode;
use ferrix_btrfs_write::{Error as WriteError, Reserve, Unsupported, WriteDevice, WriteVolume};
use ferrix_sync::{Parker, Parking, SleepLock, SleepLockGuard};
use ferrix_vfs::tmpfs::{PAGE_SIZE, PageSource, Pages, Storage, keep_where};
use ferrix_vfs::{
    Clock, DirEntry, Errno, FIRST_CURSOR, FileSystem, FileType, Inode, Metadata, NewNode, Result,
    SetAttributes, StatFs, Timespec,
};

use crate::{BTRFS_SUPER_MAGIC, NAME_MAX, SpinLock};

mod dirty;
use dirty::DirtySet;

/// Pages a writeback turns into extents at a time: 256, a mebibyte, which
/// bounds the buffer it copies them through. More would be fewer, larger
/// extents; a kernel heap of a few megabytes is what says no.
const WRITEBACK_PAGES: usize = 256;

/// Dirty bytes after which a write commits of its own accord, so that a
/// program writing forever does not hold an unbounded transaction. The same
/// holds the tree nodes a transaction has changed: a program making and
/// removing names in a loop dirties them without writing a page, and held
/// them all in memory until the commit interval ran out.
const COMMIT_THRESHOLD: u64 = 32 * 1024 * 1024;

/// What a writable mount needs of its device.
pub trait WriteHandle: WriteDevice + Send + Sync + 'static {}

impl<T: WriteDevice + Send + Sync + 'static> WriteHandle for T {}

/// The least time between two reloads of an aborted volume that ran out of
/// memory: a quarter of a second, no shorter than the machine-wide OOM
/// kill's grace (`object::oom::KILL_GRACE_NANOS`, 250 ms). Every use of a
/// short volume would otherwise reload it again under its lock, each
/// reload's allocations reclaiming and killing, and a fault retried up to
/// a thousand times would reload as often. Between two reloads every
/// answer is `ENOMEM` at once (L.btrfs.123). The pause is measured on the
/// mount's clock, which is the realtime clock: each step back of it by a
/// privileged caller lets one more reload through, no worse than before
/// the pause was kept (ledger 8268 M1).
const RELOAD_PAUSE_NANOS: u64 = 250_000_000;

/// How long after a reload that ran out of memory the next may be tried:
/// what a caller of [`RwBtrfs::read_again`] waits between two calls.
pub const RELOAD_PAUSE: core::time::Duration = core::time::Duration::from_nanos(RELOAD_PAUSE_NANOS);

/// What every inode of one writable mount shares.
///
/// # After an aborted transaction: four flags
///
/// | Flag | Set when | Cleared when |
/// |---|---|---|
/// | `read_only` | a reload of the last commit worked | never |
/// | `short` | a reload ran out of memory | a reload works, or one cannot read the disk |
/// | `reload_short` | a reload first ran out of memory (said once) | never |
/// | `unreadable` | a reload could not read the disk | never |
///
/// While `short` is set (and so `unreadable` is not) the volume is still
/// aborted, a reload is tried at most once per [`RELOAD_PAUSE_NANOS`], and
/// what an operation answers about itself is `ENOMEM` ([`Shared::errno`]);
/// what answers whether earlier writes reached the disk -- `fsync`, `sync`,
/// a writeback -- stays `EIO`, since those writes are lost.
struct Shared<D> {
    /// The volume, and with it the running transaction.
    volume: SleepLock<WriteVolume<D>>,
    dev_no: u64,
    storage: Arc<dyn Storage>,
    clock: Arc<dyn Clock>,
    /// Every live inode object, by inode number.
    nodes: SpinLock<BTreeMap<u64, Weak<Node<D>>>>,
    /// Every inode object with pages not yet written back, held so that
    /// they outlive every other reference: see "What is written stays". An
    /// object's entry is made and taken away under its own `dirty` lock.
    held: SpinLock<BTreeMap<u64, Arc<Node<D>>>>,
    /// Inodes with no names left whose last reference has gone.
    evictable: SpinLock<Vec<u64>>,
    /// Bytes written into the page cache since the last commit.
    pending: SpinLock<u64>,
    /// Whether anything has changed the shape of the tree — a name made,
    /// moved or removed — since the last commit. A log carries one inode's
    /// items and no names, so an `fsync` with this set commits instead.
    structural: SpinLock<bool>,
    /// Bytes the dirty pages of every inode will take when written back: a
    /// page each. See "Room is taken at the write".
    reserved: SpinLock<u64>,
    /// What the volume could still take the last time it was looked at:
    /// `WriteVolume::data_room`, kept here so a write need not wait for the
    /// volume's lock to measure itself against it.
    room: SpinLock<u64>,
    /// Set once the volume was reloaded read-only after an aborted
    /// transaction.
    read_only: SpinLock<bool>,
    /// Set when something may have freed data since the last commit -- an
    /// unlink, a rename over a file, a truncation, an eviction -- whose room
    /// comes back only at the commit.
    freed: SpinLock<bool>,
    /// Set once reloading an aborted volume failed for want of the disk: it
    /// stays aborted, every answer `EIO`, and is not reread at every use.
    /// One that ran out of memory is tried again (`reload_short`).
    unreadable: SpinLock<bool>,
    /// Set once reloading an aborted volume ran out of memory, which is
    /// tried again at the next use: so that it is said once.
    reload_short: SpinLock<bool>,
    /// Set while the last reload of an aborted volume ran out of memory and
    /// none has worked since: an operation's answer about itself is then
    /// `ENOMEM`, not `EIO` (L.btrfs.123, [`Shared::errno`]). Cleared by a
    /// reload that works and by one that could not read the disk.
    short: AtomicBool,
    /// When the last reload of an aborted volume was tried, in nanoseconds
    /// of the mount's clock: the next is tried no sooner than
    /// [`RELOAD_PAUSE_NANOS`] after it while `short` is set.
    reloaded_at: AtomicU64,
    /// Where the mount says that it went read-only, and why.
    notice: fn(fmt::Arguments<'_>),
    /// Told each time a reload ran out of memory, if the host asked to be:
    /// see "A page-in does nothing but read".
    tell_short: SpinLock<Option<fn()>>,
    /// Where a writeback waits for the lock's waiters to have had their turn
    /// (`give_way`), and a write for reclaim to be done with a file's pages
    /// (`Node::hold_still`); `None` with no memory for one, when both spin.
    turn: Option<Box<dyn Parking>>,
    /// Callers that have asked for the volume lock, and of those, the ones
    /// that have had it: their difference is how many wait for it now.
    arrived: AtomicU64,
    admitted: AtomicU64,
    /// What the volume's clean nodes held of the heap when the lock was
    /// last let go: see "Clean tree nodes are given back between
    /// operations".
    clean: AtomicU64,
}

impl<D> fmt::Debug for Shared<D> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Shared")
            .field("dev_no", &self.dev_no)
            .finish_non_exhaustive()
    }
}

/// A btrfs volume mounted read-write.
pub struct RwBtrfs<D> {
    shared: Arc<Shared<D>>,
    root: Arc<Node<D>>,
}

impl<D> fmt::Debug for RwBtrfs<D> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RwBtrfs")
            .field("shared", &self.shared)
            .finish_non_exhaustive()
    }
}

impl<D: WriteHandle> RwBtrfs<D> {
    /// Mount the volume on `device` for writing.
    ///
    /// `EROFS` when the volume is one this writer will not change — a
    /// snapshot, quotas, an unreplayed log — with the reason in the error the
    /// write path gives; `EINVAL` when it is not a volume at all, and `EIO`
    /// when it cannot be read.
    ///
    /// `notice` is told, once, if an aborted transaction turns the mount
    /// read-only: see "After an aborted transaction".
    pub fn mount(
        device: D,
        dev_no: u64,
        storage: Arc<dyn Storage>,
        clock: Arc<dyn Clock>,
        parker: &dyn Parker,
        notice: fn(fmt::Arguments<'_>),
    ) -> Result<Arc<RwBtrfs<D>>> {
        Self::mount_reserved(device, dev_no, storage, clock, parker, notice, None)
    }

    /// [`RwBtrfs::mount`], handing the volume `reserve`, the memory its
    /// operations are admitted against (`ferrix_btrfs_write::Reserve`, W1):
    /// the volume keeps it until it is dropped, after its last operation.
    /// With none it runs as before.
    pub fn mount_reserved(
        device: D,
        dev_no: u64,
        storage: Arc<dyn Storage>,
        clock: Arc<dyn Clock>,
        parker: &dyn Parker,
        notice: fn(fmt::Arguments<'_>),
        reserve: Option<Box<dyn Reserve>>,
    ) -> Result<Arc<RwBtrfs<D>>> {
        let mut volume = WriteVolume::open(device).map_err(mount_errno)?;
        if let Some(reserve) = reserve {
            volume.set_reserve(reserve);
        }
        let room = volume.data_room();
        let shared = Arc::new(Shared {
            volume: SleepLock::new(volume, parker),
            dev_no,
            storage,
            clock,
            nodes: SpinLock::new(BTreeMap::new()),
            held: SpinLock::new(BTreeMap::new()),
            evictable: SpinLock::new(Vec::new()),
            pending: SpinLock::new(0),
            structural: SpinLock::new(false),
            reserved: SpinLock::new(0),
            room: SpinLock::new(room),
            read_only: SpinLock::new(false),
            freed: SpinLock::new(false),
            unreadable: SpinLock::new(false),
            reload_short: SpinLock::new(false),
            short: AtomicBool::new(false),
            reloaded_at: AtomicU64::new(0),
            notice,
            tell_short: SpinLock::new(None),
            turn: parker.new_parking(),
            arrived: AtomicU64::new(0),
            admitted: AtomicU64::new(0),
            clean: AtomicU64::new(0),
        });
        // The open may have evicted orphans left by a crash; commit that
        // before anything else changes, so a second crash has less to redo.
        shared.with(WriteVolume::commit)?;
        let root = Node::get(&shared, ferrix_btrfs::items::FIRST_FREE_OBJECTID)?;
        if root.kind != FileType::Directory {
            return Err(Errno::EIO);
        }
        Ok(Arc::new(RwBtrfs { shared, root }))
    }

    /// Write everything back and commit: what `sync` and unmounting do.
    pub fn sync(&self) -> Result<()> {
        self.shared.sync_all()
    }

    /// Give up the volume's clean tree nodes, the oldest first, until
    /// `want` bytes of heap are given or a batch of them is; answers the
    /// bytes given. Never a dirty node, and nothing while an operation
    /// holds the volume: the lock is taken only if it is free. See "Clean
    /// tree nodes are given back between operations".
    pub fn drop_clean(&self, want: u64) -> u64 {
        match self.shared.volume.try_lock() {
            Some(volume) => Held::new(&self.shared, volume).drop_clean(want),
            None => 0,
        }
    }

    /// Have `tell` called each time a reload of the aborted volume ran out of
    /// memory. It is called with the volume's lock held, so it may not use
    /// this mount nor wait: it wakes the task that calls
    /// [`RwBtrfs::read_again`]. Without it a program that does nothing but
    /// fault on this mount's files waits for another use of the mount.
    pub fn tell_when_short(&self, tell: fn()) {
        *self.shared.tell_short.lock() = Some(tell);
    }

    /// Read an aborted volume's last commit again if its last reload ran out
    /// of memory and the pause after it is over. Whether one is still owed:
    /// to be called again after [`RELOAD_PAUSE`].
    pub fn read_again(&self) -> bool {
        self.shared.read_again_if_short();
        self.reload_owed()
    }

    /// Whether the last reload ran out of memory and none has worked since.
    pub fn reload_owed(&self) -> bool {
        self.shared.short.load(Ordering::Relaxed)
    }

    /// What the volume's clean tree nodes held of the heap when its lock was
    /// last let go: the volume's own exact count, as of then.
    pub fn clean_bytes(&self) -> u64 {
        self.shared.clean.load(Ordering::Relaxed)
    }
}

/// The volume under its lock. Letting it go notes what the clean nodes
/// hold ([`RwBtrfs::clean_bytes`]) before the lock goes.
struct Held<'a, D: WriteHandle> {
    shared: &'a Shared<D>,
    volume: SleepLockGuard<'a, WriteVolume<D>>,
}

impl<'a, D: WriteHandle> Held<'a, D> {
    const fn new(shared: &'a Shared<D>, volume: SleepLockGuard<'a, WriteVolume<D>>) -> Self {
        Held { shared, volume }
    }
}

impl<D: WriteHandle> core::ops::Deref for Held<'_, D> {
    type Target = WriteVolume<D>;

    fn deref(&self) -> &WriteVolume<D> {
        &self.volume
    }
}

impl<D: WriteHandle> core::ops::DerefMut for Held<'_, D> {
    fn deref_mut(&mut self) -> &mut WriteVolume<D> {
        &mut self.volume
    }
}

impl<D: WriteHandle> Drop for Held<'_, D> {
    fn drop(&mut self) {
        self.shared
            .clean
            .store(self.volume.clean_bytes(), Ordering::Relaxed);
    }
}

/// The volume under its lock, for an operation that may change it. If the
/// operation aborted the transaction, letting the volume go reloads it first:
/// here, on the stack of what aborted it, and not at the next use, which may
/// be a page-in. A reload that ran out of memory is not tried a second time
/// here; [`Shared::lock`] does, once its pause is over.
struct Using<'a, D: WriteHandle>(Held<'a, D>);

impl<D: WriteHandle> core::ops::Deref for Using<'_, D> {
    type Target = WriteVolume<D>;

    fn deref(&self) -> &WriteVolume<D> {
        &self.0
    }
}

impl<D: WriteHandle> core::ops::DerefMut for Using<'_, D> {
    fn deref_mut(&mut self) -> &mut WriteVolume<D> {
        &mut self.0
    }
}

impl<D: WriteHandle> Drop for Using<'_, D> {
    fn drop(&mut self) {
        let shared = self.0.shared;
        if !shared.short.load(Ordering::Relaxed) {
            shared.reload_if_aborted(&mut self.0);
        }
    }
}

impl<D: WriteHandle> Shared<D> {
    /// The volume, under its lock, for an operation. One whose reload ran out
    /// of memory is read again first, once its pause is over: see "After an
    /// aborted transaction".
    fn lock(&self) -> Using<'_, D> {
        let mut volume = self.lock_to_read();
        self.reload_if_aborted(&mut volume);
        Using(volume)
    }

    /// The volume, under its lock, for a page-in: nothing is done on the
    /// caller's stack but the read it came for (see "A page-in does nothing
    /// but read"). The volume's clean nodes are brought back to their number
    /// here, between operations, and nowhere inside one: see "Clean tree
    /// nodes are given back between operations".
    fn lock_to_read(&self) -> Held<'_, D> {
        let _ = self.arrived.fetch_add(1, Ordering::SeqCst);
        let mut volume = Held::new(self, self.volume.lock());
        let _ = self.admitted.fetch_add(1, Ordering::SeqCst);
        volume.trim_clean();
        // A writeback between slices may be waiting for this one's turn.
        self.wake();
        volume
    }

    /// [`Shared::reload_if_aborted`] under the lock, if the last reload ran
    /// out of memory: for a use that would only page in, before it does.
    fn read_again_if_short(&self) {
        if self.short.load(Ordering::Relaxed) {
            drop(self.lock());
        }
    }

    /// Reload the volume read-only from its last commit if its transaction
    /// was aborted, unless the disk could not be read before or the last
    /// reload ran out of memory a moment ago.
    fn reload_if_aborted(&self, volume: &mut WriteVolume<D>) {
        if let Some(cause) = volume.aborted()
            && !*self.unreadable.lock()
            && self.may_reload()
        {
            match volume.reload_read_only() {
                Ok(()) => {
                    *self.read_only.lock() = true;
                    self.short.store(false, Ordering::Relaxed);
                    let late = if *self.reload_short.lock() {
                        ", read again once memory came back"
                    } else {
                        ""
                    };
                    (self.notice)(format_args!(
                        "a transaction was aborted ({cause}); read-only from here, \
                         at the last commit{late}"
                    ));
                }
                // Out of memory says nothing about the disk: the reload goes
                // again at the next use, and every answer until one works
                // is ENOMEM, said once (L.btrfs.123). A mount whose reload
                // ran out was never read again, and every page-in from it
                // answered EIO for good: on the N150 box that ended every
                // program the root held (2026-11-08). Answering EIO while
                // short still made each page-in a SIGBUS; ENOMEM sends it to
                // the fault's reclaim and OOM kill, which retry it
                // (`docs/BTRFS-PRESSURE.md`, "Against Linux's btrfs", W3).
                Err(
                    error @ (WriteError::OutOfMemory | WriteError::Volume(BtrfsError::OutOfMemory)),
                ) => {
                    self.short.store(true, Ordering::Relaxed);
                    if !core::mem::replace(&mut *self.reload_short.lock(), true) {
                        (self.notice)(format_args!(
                            "a transaction was aborted ({cause}), and the last commit \
                             could not be read again yet ({error}); tried again at a \
                             later use, every answer ENOMEM (EIO for writes made before \
                             the abort) until then"
                        ));
                    }
                    let tell = *self.tell_short.lock();
                    if let Some(tell) = tell {
                        tell();
                    }
                }
                // Left aborted: every answer stays EIO, said once.
                Err(error) => {
                    self.short.store(false, Ordering::Relaxed);
                    *self.unreadable.lock() = true;
                    (self.notice)(format_args!(
                        "a transaction was aborted ({cause}), and the last commit \
                         cannot be read again ({error}); every answer is EIO"
                    ));
                }
            }
            self.note_room(volume);
        }
    }

    /// The answer to `error` from the volume: [`errno`]'s, except that a
    /// volume left aborted by a reload that ran out of memory answers
    /// `ENOMEM`, not `EIO`, until a reload works (L.btrfs.123). Memory says
    /// nothing about the disk, and a page-in answered `ENOMEM` is retried
    /// by the fault's reclaim and OOM kill, where `EIO` is a `SIGBUS`. One
    /// whose reload could not read the disk, and every other abort, still
    /// answers `EIO`.
    ///
    /// Only for an operation's answer about itself: a lookup, a read, a
    /// page-in, a listing, a new edit. What answers for writes made before
    /// the abort -- `fsync`, `sync`, a writeback -- keeps [`errno`]'s `EIO`:
    /// those writes are lost, and `ENOMEM` would say to try again.
    fn errno(&self, error: WriteError) -> Errno {
        if matches!(error, WriteError::Aborted)
            && self.short.load(Ordering::Relaxed)
            && !*self.unreadable.lock()
        {
            Errno::ENOMEM
        } else {
            errno(error)
        }
    }

    /// Whether an aborted volume's reload may be tried now: always, but
    /// while the last one ran out of memory, only once
    /// [`RELOAD_PAUSE_NANOS`] have passed since it was tried; and if so,
    /// note the time. A clock that went back lets it be tried.
    fn may_reload(&self) -> bool {
        let now = self.clock.now();
        let now = u64::try_from(now.tv_sec)
            .unwrap_or(0)
            .saturating_mul(1_000_000_000)
            .saturating_add(u64::try_from(now.tv_nsec).unwrap_or(0));
        if self.short.load(Ordering::Relaxed) {
            let last = self.reloaded_at.load(Ordering::Relaxed);
            if now >= last && now - last < RELOAD_PAUSE_NANOS {
                return false;
            }
        }
        self.reloaded_at.store(now, Ordering::Relaxed);
        true
    }

    /// Remember what the volume can still take, after something used or
    /// freed room.
    fn note_room(&self, volume: &WriteVolume<D>) {
        *self.room.lock() = if volume.is_read_only() {
            0
        } else {
            volume.data_room()
        };
    }

    /// Take room for `pages` more dirty pages, or for as many of them as
    /// fit. Returns how many it took.
    fn reserve(&self, pages: u64) -> u64 {
        let room = *self.room.lock();
        let mut reserved = self.reserved.lock();
        let fit = room.saturating_sub(*reserved) / PAGE_SIZE;
        let took = pages.min(fit);
        *reserved = reserved.saturating_add(took.saturating_mul(PAGE_SIZE));
        took
    }

    /// Take room for `pages` dirty pages whether it is there or not: pages
    /// that are dirty already, as a writeback that failed puts back.
    fn reserve_anyway(&self, pages: u64) {
        let mut reserved = self.reserved.lock();
        *reserved = reserved.saturating_add(pages.saturating_mul(PAGE_SIZE));
    }

    /// Give back the room of `pages` dirty pages that are no longer dirty.
    fn release(&self, pages: u64) {
        let mut reserved = self.reserved.lock();
        *reserved = reserved.saturating_sub(pages.saturating_mul(PAGE_SIZE));
    }

    /// Wake whatever waits on [`Shared::turn`] to look again.
    fn wake(&self) {
        if let Some(turn) = &self.turn {
            turn.unpark_all();
        }
    }

    /// Wait, with no lock held, until `ready` says so: parked on
    /// [`Shared::turn`], or spinning without one.
    fn wait_until(&self, ready: &mut dyn FnMut() -> bool) {
        while !ready() {
            match &self.turn {
                Some(turn) => turn.park_until(ready),
                None => core::hint::spin_loop(),
            }
        }
    }

    /// Let everyone waiting for the volume lock now have it before going on:
    /// called by a writeback between two slices, holding no lock, so that a
    /// read that needs a page is not kept out until the whole commit is done
    /// (see "A writeback lets the lock go between slices"). Only those
    /// waiting already: one that comes later waits for the next slice, so a
    /// stream of readers cannot hold the writeback off for good.
    fn give_way(&self) {
        let waiting = self.arrived.load(Ordering::SeqCst);
        self.wait_until(&mut || self.admitted.load(Ordering::SeqCst) >= waiting);
    }

    /// Write every live inode's dirty pages back a slice at a time, each
    /// under a hold of the lock of its own, letting waiters in between; the
    /// last slice of each is left to the writeback that commits. Failures
    /// are left to it too: it meets them again and answers for them.
    fn write_back_in_slices(&self) {
        let live: Vec<Arc<Node<D>>> = self
            .nodes
            .lock()
            .values()
            .filter_map(Weak::upgrade)
            .collect();
        for node in &live {
            if !node.write_back_in_slices() {
                return;
            }
        }
    }

    /// Run `op`, which only reads, with the volume, translating its error, and
    /// do nothing else: for a page-in, see "A page-in does nothing but read".
    fn read<T>(
        &self,
        op: impl FnOnce(&mut WriteVolume<D>) -> core::result::Result<T, WriteError>,
    ) -> Result<T> {
        op(&mut self.lock_to_read()).map_err(|error| self.errno(error))
    }

    /// Run `op` with the volume, translating its error. Evictions queued by
    /// dropped inodes are done first, so they never pile up.
    fn with<T>(
        &self,
        op: impl FnOnce(&mut WriteVolume<D>) -> core::result::Result<T, WriteError>,
    ) -> Result<T> {
        let mut volume = self.lock();
        self.evict_queued(&mut volume)?;
        op(&mut volume).map_err(|error| self.errno(error))
    }

    /// [`Shared::with`], for an operation that makes, moves or removes a name:
    /// the change is noted under the lock the operation runs under. Noted
    /// before it, a commit in between would clear the note without holding
    /// the name, and an `fsync` after would log an inode no name leads to.
    fn reshape<T>(
        &self,
        op: impl FnOnce(&mut WriteVolume<D>) -> core::result::Result<T, WriteError>,
    ) -> Result<T> {
        self.with(|volume| {
            // Before `op` looks the name up: the caller may have found it in
            // a transaction since lost, and what is wrong is not the name.
            if volume.is_read_only() {
                return Err(WriteError::ReadOnly);
            }
            self.shape_changed();
            op(volume)
        })
    }

    /// A name of inode `gone` was just removed, by an unlink or by a rename
    /// over it. Something may still hold the file: its object learns that it
    /// has no name left, and its drop then queues it, its orphan item kept
    /// until then. With no object nobody would, so it is deleted here, and
    /// queued if that is refused.
    ///
    /// The name is gone whatever becomes of the file, so a refusal is not the
    /// caller's to hear: only an aborted transaction is, which took the
    /// removal with it.
    fn name_gone(&self, volume: &mut WriteVolume<D>, gone: u64) -> Result<()> {
        let live = self.nodes.lock().get(&gone).and_then(Weak::upgrade);
        if let Some(node) = live {
            if node.refresh(volume).is_err() {
                if let Some(cause) = volume.aborted() {
                    return Err(self.errno(cause));
                }
                // Not read for want of memory: what is known of it is enough.
                let mut meta = node.meta.lock();
                meta.nlink = meta.nlink.saturating_sub(1);
            }
            return Ok(());
        }
        if !self.delete_nameless(volume, gone)? {
            // With no memory for the list either, it goes at the next
            // writable mount, as a crash's do.
            let _ = ferrix_fallible::try_push(&mut self.evictable.lock(), gone);
        }
        Ok(())
    }

    /// What `node` is known of, read again after a change of the tree that
    /// has happened. That it cannot be read, for want of memory, makes
    /// nothing of the change undone, so it is not the caller's to hear, and
    /// what was known before stays until the next change; only an aborted
    /// transaction is, which took the change with it.
    fn known_again(&self, volume: &mut WriteVolume<D>, node: &Node<D>) -> Result<()> {
        match (node.refresh(volume), volume.aborted()) {
            (Err(_), Some(cause)) => Err(self.errno(cause)),
            _ => Ok(()),
        }
    }

    /// Delete inode `ino` if it has no name left. Whether nothing is left to
    /// do for it: not, if the deletion was refused before it changed anything,
    /// for memory or for room, and may be tried again. One refused for what
    /// is damaged would be refused again at every operation: its orphan item
    /// stays, for the next writable mount.
    fn delete_nameless(&self, volume: &mut WriteVolume<D>, ino: u64) -> Result<bool> {
        let deleted = match volume.inode(ino) {
            Ok(Some(item)) if item.nlink == 0 => volume.evict(ino),
            // Gone already, or it gained a name again and is no orphan.
            Ok(_) => Ok(()),
            Err(error) => Err(error),
        };
        match (deleted, volume.aborted()) {
            (Ok(()), _) => Ok(true),
            (Err(error), Some(_)) => Err(self.errno(error)),
            (Err(error), None) => Ok(!matches!(errno(error), Errno::ENOMEM | Errno::ENOSPC)),
        }
    }

    /// Delete the inodes queued by dropped objects with no names left.
    ///
    /// One whose deletion is refused stays queued, behind the others, and
    /// ends this round: the operation that came by goes on, and the next
    /// tries again. Whoever takes one out holds the volume, so the first is
    /// still the one looked at; a drop meanwhile only adds behind it.
    fn evict_queued(&self, volume: &mut WriteVolume<D>) -> Result<()> {
        // A read-only volume deletes nothing, nor an aborted one waiting
        // for its reload; their orphans go at the next writable mount, as a
        // crash's do.
        if volume.is_read_only() || volume.aborted().is_some() {
            return Ok(());
        }
        loop {
            let Some(ino) = self.evictable.lock().first().copied() else {
                return Ok(());
            };
            *self.freed.lock() = true;
            let done = self.delete_nameless(volume, ino)?;
            let mut queued = self.evictable.lock();
            if !done {
                let last = queued.len().saturating_sub(1);
                queued.swap(0, last);
                return Ok(());
            }
            let _ = queued.swap_remove(0);
        }
    }

    fn now(&self) -> BtrfsTime {
        let now = self.clock.now();
        BtrfsTime {
            sec: now.tv_sec.cast_unsigned(),
            nsec: u32::try_from(now.tv_nsec).unwrap_or(0),
        }
    }

    /// Write back every dirty page of every live inode, then commit.
    ///
    /// An inode the volume has no room for keeps its pages dirty and the
    /// rest are written back and committed all the same, so what fit is
    /// kept; the answer is then `ENOSPC`. So is one whose writeback failed
    /// otherwise -- memory refused while its pages were copied, say -- and
    /// the answer is then that first error: before 2026-10-25 the first such
    /// file ended the sync before the commit, so one file that failed every
    /// time stopped every periodic commit for good, while an `fsync` of any
    /// other still committed (F-96's residual; on the N150 a file replaced
    /// seven minutes before a power cut was empty). Once the transaction is
    /// aborted nothing more is written back, and the answer is still the
    /// first failure.
    fn sync_all(&self) -> Result<()> {
        self.write_back_in_slices();
        let live: Vec<Arc<Node<D>>> = self
            .nodes
            .lock()
            .values()
            .filter_map(Weak::upgrade)
            .collect();
        let mut volume = self.lock();
        // Nothing can be written back or committed any more; the pages stay
        // in the cache, and saying so at every sync would tell no more than
        // the notice did.
        if volume.is_read_only() {
            return Ok(());
        }
        // Files deleted since go first, so the commit frees their room.
        self.evict_queued(&mut volume)?;
        // What a deletion freed is free only once the commit is down, after
        // the writeback that wanted it; so a writeback that ran out, when
        // that commit made room, goes once more.
        let mut full = false;
        let mut failed: Option<Errno> = None;
        for pass in 0..2 {
            full = false;
            for node in &live {
                if volume.aborted().is_some() {
                    break;
                }
                match node.write_back(&mut volume) {
                    Ok(()) => {}
                    Err(Errno::ENOSPC) => full = true,
                    Err(error) => {
                        let _ = failed.get_or_insert(error);
                    }
                }
            }
            let before = volume.data_room();
            let pending = core::mem::take(&mut *self.pending.lock());
            *self.structural.lock() = false;
            // Durability: whether the writes since the last commit reached
            // the disk, so EIO after an abort, never ENOMEM (W3.1).
            let committed = volume.commit().map_err(durable_errno);
            if committed.is_err() {
                self.commit_refused(pending);
            }
            self.note_room(&volume);
            // A commit refused after a writeback failed -- the failure
            // aborted the transaction -- answers what failed first.
            if let Err(error) = committed {
                return Err(failed.unwrap_or(error));
            }
            *self.freed.lock() = false;
            if !full || pass == 1 || volume.data_room() <= before {
                break;
            }
        }
        match failed {
            Some(error) => Err(error),
            None if full => Err(Errno::ENOSPC),
            None => Ok(()),
        }
    }

    /// Note that the shape of the tree changed; see `structural`. The caller
    /// holds the volume, or a commit could clear it before the change is in.
    fn shape_changed(&self) {
        *self.structural.lock() = true;
    }

    /// A commit that did not happen: refused before its first change for
    /// want of memory (W1-c, `WriteVolume::commit`), the transaction kept
    /// whole. What it was to make durable is still to be committed, so the
    /// next `fsync` commits rather than log one inode and leave the names
    /// made since the last commit out (`structural`). After an aborted
    /// transaction it changes nothing: nothing is committed any more.
    /// `pending`, the bytes written since the last commit that were zeroed
    /// for it, comes back too, so the next write's threshold still counts
    /// them.
    fn commit_refused(&self, pending: u64) {
        self.shape_changed();
        let mut now = self.pending.lock();
        *now = now.saturating_add(pending);
    }

    /// Commit first if the running transaction holds more tree nodes than
    /// [`COMMIT_THRESHOLD`]: before a change to the tree's shape, so what a
    /// loop of them holds in memory stays within the threshold and one more.
    /// Or if its commit would need more memory than the volume's
    /// reservation may promise (`WriteVolume::commit_due`, W1-c): past it,
    /// the commit would run partly unreserved.
    fn commit_if_heavy(&self) -> Result<()> {
        let heavy = {
            let volume = self.lock();
            volume.dirty_bytes() >= COMMIT_THRESHOLD || volume.commit_due()
        };
        if heavy { self.sync_all() } else { Ok(()) }
    }
}

/// One file, directory or link of a writable mount.
struct Node<D> {
    shared: Arc<Shared<D>>,
    /// This object, for the mount to hold while it has dirty pages.
    me: Weak<Node<D>>,
    ino: u64,
    kind: FileType,
    /// What `stat` answers, kept in step with every change made through this
    /// object.
    meta: SpinLock<Metadata>,
    /// The page cache, made at first use.
    pages: SpinLock<Option<Arc<dyn Pages>>>,
    /// Pages written and not yet turned into extents. Shared with the page
    /// cache's source, which answers reclaim from it.
    dirty: Arc<DirtySet>,
    /// The pages being written into, cut or written back, which reclaim
    /// leaves; see "Clean pages may be reclaimed". Taken after `dirty`, never
    /// around it.
    still: Arc<SpinLock<Still>>,
    /// Who writes it and who runs it: `ferrix_vfs::writers`. One per file
    /// while anyone holds it, because [`Node::get`] hands out the node alive
    /// already before it builds another.
    writers: core::sync::atomic::AtomicIsize,
}

/// Tells the store how a write-back went, on every way out of it: until the runs
/// are written, every page counts as failed.
struct MappedDone<'a> {
    pages: Option<&'a Arc<dyn Pages>>,
    failed_from: Option<u64>,
}

impl Drop for MappedDone<'_> {
    fn drop(&mut self) {
        if let Some(pages) = self.pages {
            pages.mapped_writes_done(self.failed_from);
        }
    }
}

/// What a writable file holds still against reclaim.
#[derive(Debug, Default)]
struct Still {
    /// The pages, first and last, each write, truncation and writeback is
    /// touching now.
    busy: Vec<(u64, u64)>,
    /// Set while reclaim gives back pages of this file: a write waits for it
    /// to go before it touches one.
    reclaiming: bool,
}

impl Still {
    /// Whether a write, truncation or writeback touches page `index` now.
    fn holds(&self, index: u64) -> bool {
        self.busy
            .iter()
            .any(|&(first, last)| first <= index && index <= last)
    }
}

/// Pages `first` to `last` of one file held still, until this is dropped.
struct StillGuard<'a> {
    still: &'a SpinLock<Still>,
    range: (u64, u64),
}

impl StillGuard<'_> {
    /// Note `first` to `last` in `still`, which the caller holds locked and
    /// has seen no reclaim in.
    ///
    /// # Errors
    ///
    /// `ENOMEM` with no room to note them; nothing is noted.
    fn note<'a>(
        still: &'a SpinLock<Still>,
        held: &mut Still,
        first: u64,
        last: u64,
    ) -> Result<StillGuard<'a>> {
        held.busy.try_reserve(1).map_err(|_| Errno::ENOMEM)?;
        held.busy.push((first, last));
        Ok(StillGuard {
            still,
            range: (first, last),
        })
    }
}

impl Drop for StillGuard<'_> {
    fn drop(&mut self) {
        let mut still = self.still.lock();
        if let Some(at) = still.busy.iter().position(|&range| range == self.range) {
            let _ = still.busy.swap_remove(at);
        }
    }
}

impl<D> fmt::Debug for Node<D> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Node")
            .field("ino", &self.ino)
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

impl<D: WriteHandle> Node<D> {
    /// The inode object for `ino`: the one alive already, or one built from
    /// its `INODE_ITEM`.
    fn get(shared: &Arc<Shared<D>>, ino: u64) -> Result<Arc<Node<D>>> {
        if let Some(alive) = shared.nodes.lock().get(&ino).and_then(Weak::upgrade) {
            return Ok(alive);
        }
        let item = shared.with(|volume| volume.inode(ino))?.ok_or(Errno::EIO)?;
        let sector = shared.with(|volume| Ok(volume.sectorsize()))?;
        let meta = crate::metadata(ino, &item, sector)?;
        let built = Arc::new_cyclic(|me| Node {
            shared: Arc::clone(shared),
            me: Weak::clone(me),
            ino,
            kind: meta.kind,
            meta: SpinLock::new(meta),
            pages: SpinLock::new(None),
            dirty: Arc::new(DirtySet::new()),
            still: Arc::new(SpinLock::new(Still::default())),
            writers: ferrix_vfs::writers::new_count(),
        });
        let mut nodes = shared.nodes.lock();
        if let Some(alive) = nodes.get(&ino).and_then(Weak::upgrade) {
            return Ok(alive);
        }
        let _ = nodes.insert(ino, Arc::downgrade(&built));
        Ok(built)
    }

    /// This file's page cache, made over the volume at the first call.
    fn pages(&self) -> Result<Arc<dyn Pages>> {
        if let Some(pages) = self.pages.lock().as_ref() {
            return Ok(Arc::clone(pages));
        }
        let source: Arc<dyn PageSource> = Arc::new(Source {
            shared: Arc::clone(&self.shared),
            ino: self.ino,
            dirty: Arc::clone(&self.dirty),
            still: Arc::clone(&self.still),
        });
        let made: Arc<dyn Pages> = Arc::from(self.shared.storage.allocate_with(source)?);
        made.resize(self.meta.lock().size);
        let mut slot = self.pages.lock();
        let pages = Arc::clone(slot.get_or_insert_with(|| Arc::clone(&made)));
        // Told of from here, before any write can reach the set: a write
        // takes the store from this slot first.
        self.dirty.tell(&pages);
        drop(slot);
        // A loser's store goes after the lock, which keeps its holder on its
        // processor and so runs no filesystem's or page cache's `Drop`.
        drop(made);
        Ok(pages)
    }

    fn require_dir(&self) -> Result<()> {
        if self.kind == FileType::Directory {
            Ok(())
        } else {
            Err(Errno::ENOTDIR)
        }
    }

    /// Have the mount hold this object until its next writeback. Called under
    /// this object's `dirty` lock, as the writeback that lets go takes it.
    fn hold(&self) {
        if let Some(me) = self.me.upgrade() {
            // Whatever this replaces is this object, and not its last
            // reference; dropped after the map's lock is let go.
            let replaced = self.shared.held.lock().insert(self.ino, me);
            drop(replaced);
        }
    }

    /// Hold pages `first` to `last` still against reclaim while a write or a
    /// truncation touches them, waiting first for a reclaim of this file's
    /// pages under way to be done.
    ///
    /// # Errors
    ///
    /// `ENOMEM` with no room to note them.
    fn hold_still(&self, first: u64, last: u64) -> Result<StillGuard<'_>> {
        loop {
            {
                let mut still = self.still.lock();
                if !still.reclaiming {
                    return StillGuard::note(&self.still, &mut still, first, last);
                }
            }
            self.shared
                .wait_until(&mut || !self.still.lock().reclaiming);
        }
    }

    /// Write this inode's dirty pages back a slice at a time, each under its
    /// own hold of the volume lock, letting the lock's waiters in between,
    /// until one slice or less is left for the writeback that commits.
    /// Whether to go on to the next inode: not after a failure, or on a
    /// volume that takes no more writes.
    fn write_back_in_slices(&self) -> bool {
        loop {
            let more = {
                let mut volume = self.shared.lock();
                if volume.is_read_only() {
                    return false;
                }
                match self.write_back_slice(&mut volume, WRITEBACK_PAGES) {
                    Ok(more) => more,
                    Err(_) => return false,
                }
            };
            self.shared.give_way();
            if !more {
                return true;
            }
        }
    }

    /// Write back the lowest `most` dirty pages if more than that many are
    /// dirty, under the lock the caller holds; whether it did. What shared
    /// mappings wrote and the mount's hold of the object are left to
    /// [`Node::write_back`], as is a last slice.
    fn write_back_slice(&self, volume: &mut WriteVolume<D>, most: usize) -> Result<bool> {
        let Some(pages) = self.pages.lock().clone() else {
            return Ok(false);
        };
        let (part, still) = {
            let mut dirty = self.dirty.lock();
            let Some(&rest) = dirty.iter().nth(most) else {
                return Ok(false);
            };
            let first = dirty.first().copied().unwrap_or(rest);
            // Held still from before they leave the dirty set, which reclaim
            // looks at under the same lock.
            let still = {
                let mut held = self.still.lock();
                StillGuard::note(&self.still, &mut held, first, rest)?
            };
            let tail = dirty.split_off(&rest);
            let part = core::mem::replace(&mut *dirty, tail);
            self.shared.release(part.len() as u64);
            (part, still)
        };
        let size = self.meta.lock().size;
        let written = self.write_runs(volume, &pages, part.range(..), size);
        self.shared.note_room(volume);
        if let Err((error, first)) = written {
            let mut again = self.dirty.lock();
            let before = again.len();
            again.extend(part.range(first..));
            self.shared
                .reserve_anyway(again.len().saturating_sub(before) as u64);
            return Err(error);
        }
        drop(still);
        self.refresh(volume)?;
        Ok(true)
    }

    /// Refresh what `stat` answers from the volume.
    ///
    /// What the volume holds is behind what this object does while pages
    /// wait to be written back — the file's length lives in memory until
    /// then, as Linux's `i_size` does — so the length and the times this
    /// object knows win over the ones on the disk until the writeback makes
    /// them agree.
    fn refresh(&self, volume: &mut WriteVolume<D>) -> Result<()> {
        // After a writeback or an edit; the edit answered for itself, and a
        // writeback answers for earlier writes (EIO after an abort).
        let item = volume
            .inode(self.ino)
            .map_err(durable_errno)?
            .ok_or(Errno::EIO)?;
        let sector = volume.sectorsize();
        let mut fresh = crate::metadata(self.ino, &item, sector)?;
        let mut meta = self.meta.lock();
        if !self.dirty.lock().is_empty() {
            fresh.size = fresh.size.max(meta.size);
            fresh.mtime = meta.mtime;
            fresh.ctime = meta.ctime;
        }
        *meta = fresh;
        Ok(())
    }

    /// Turn this inode's dirty pages into extents. The volume's lock is held,
    /// so only pages that are certainly present are read — which every dirty
    /// page is, because something wrote it.
    fn write_back(&self, volume: &mut WriteVolume<D>) -> Result<()> {
        self.write_back_below(volume, u64::MAX)
    }

    /// The times of a truncation the volume has just made.
    fn stamp_cut(&self, volume: &mut WriteVolume<D>) -> Result<()> {
        let now = self.shared.now();
        let stamped = volume.inode(self.ino).and_then(|item| {
            let mut item = item.ok_or(WriteError::NotFound)?;
            item.mtime = now;
            item.ctime = now;
            volume.write_inode(self.ino, &item)
        });
        stamped.map_err(|error| self.shared.errno(error))?;
        self.shared.note_room(volume);
        self.refresh(volume)
    }

    /// [`Node::write_back`] of the pages before page `end`. The others stay
    /// dirty: a truncation is about to drop them, if the volume takes it.
    fn write_back_below(&self, volume: &mut WriteVolume<D>, end: u64) -> Result<()> {
        let store = self.pages.lock().clone();
        // What shared mappings wrote, before the spin lock below: taking their
        // translations down is a shootdown (ledger 5981 (1)). With no memory for
        // the list nothing changed state, and the `fsync` fails closed (5981 (3)).
        let (written, mapped) = store
            .as_ref()
            .map_or(Ok((Vec::new(), false)), |pages| pages.mapped_writes())?;
        let began = written.first().copied();
        // Told how it went on every way out from here (5981 (2)).
        let mut reported = MappedDone {
            pages: store.as_ref(),
            failed_from: began,
        };
        let (dirty, held, _still) = {
            let mut dirty = self.dirty.lock();
            // Held still before they leave the dirty set: every page this
            // writeback may read, which reclaim must not take meanwhile.
            let _still = {
                let mut still = self.still.lock();
                StillGuard::note(&self.still, &mut still, 0, u64::MAX)?
            };
            // Every page dirty now took its room; the ones taken out below
            // give it back, and the ones put back take it again.
            self.shared.release(dirty.len() as u64);
            // What a shared mapping wrote: pages the store holds, so reading them
            // takes no fill.
            dirty.extend(written);
            // Written back from here on, so the mount lets go, unless the
            // file is mapped or about to be; a write after this marks its
            // pages under the same lock and holds it again.
            let held = if mapped {
                None
            } else {
                self.shared.held.lock().remove(&self.ino)
            };
            (core::mem::take(&mut *dirty), held, _still)
        };
        // Never the last reference: whoever called this holds one.
        drop(held);
        if dirty.is_empty() {
            reported.failed_from = None;
            return Ok(());
        }
        let Some(pages) = self.pages.lock().clone() else {
            reported.failed_from = None;
            return Ok(());
        };
        let size = self.meta.lock().size;
        let left = dirty.range(end..).next().copied();
        let written = self.write_runs(volume, &pages, dirty.range(..end), size);
        self.shared.note_room(volume);
        // The first page not written: where it failed, or where it was to
        // stop.
        let stopped = match written {
            Ok(()) => left.map(|first| (Ok(()), first)),
            Err((error, first)) => Some((Err(error), first)),
        };
        if let Some((answer, first)) = stopped {
            reported.failed_from = Some(first);
            // The pages from the run that failed on stay dirty, to be written
            // when there is room, or to go with the file.
            let mut still = self.dirty.lock();
            if still.is_empty() {
                self.hold();
            }
            let before = still.len();
            still.extend(dirty.range(first..));
            self.shared
                .reserve_anyway(still.len().saturating_sub(before) as u64);
            return answer;
        }
        reported.failed_from = None;
        self.refresh(volume)
    }

    /// Write the runs of `dirty` into the volume. A failure answers with the
    /// first page of the run that failed, which nothing of was written.
    fn write_runs(
        &self,
        volume: &mut WriteVolume<D>,
        pages: &Arc<dyn Pages>,
        dirty: Range<'_, u64>,
        size: u64,
    ) -> core::result::Result<(), (Errno, u64)> {
        let page = usize::try_from(PAGE_SIZE).map_err(|_| (Errno::EIO, 0))?;
        for (first, count) in runs(dirty, WRITEBACK_PAGES) {
            let offset = first.checked_mul(PAGE_SIZE).ok_or((Errno::EIO, first))?;
            if offset >= size {
                continue;
            }
            let len = count.saturating_mul(page);
            // A slice is up to WRITEBACK_PAGES, one contiguous block of the
            // heap: with no room for it the run stays dirty and the writeback
            // answers ENOMEM, as with no room for anything else it needs
            // ([`crate::try_zeroed`]).
            let mut buf = crate::try_zeroed(len).ok_or((Errno::ENOMEM, first))?;
            pages
                .read(offset, &mut buf)
                .map_err(|error| (error, first))?;
            // The last page of the file is written up to its size; the bytes
            // after it belong to nothing and the write path zero-fills them.
            let end = offset.saturating_add(len as u64).min(size);
            let keep =
                usize::try_from(end.saturating_sub(offset)).map_err(|_| (Errno::EIO, first))?;
            buf.truncate(keep);
            volume
                .write_file(self.ino, offset, &buf, size)
                .map_err(|error| (durable_errno(error), first))?;
        }
        Ok(())
    }

    /// The part of `data`, to be written at `at`, the volume has room for,
    /// with the room taken: a page for each page of it that is not dirty
    /// already. Returns that part and the pages taken; `ENOSPC` if not a
    /// byte fits.
    fn take_room<'d>(&self, at: u64, data: &'d [u8]) -> Result<(&'d [u8], u64)> {
        if data.is_empty() {
            return Ok((data, 0));
        }
        let end = at.saturating_add(data.len() as u64);
        let first = at / PAGE_SIZE;
        let last = end.saturating_sub(1) / PAGE_SIZE;
        let clean: Vec<u64> = {
            let dirty = self.dirty.lock();
            (first..=last)
                .filter(|page| !dirty.contains(page))
                .collect()
        };
        let mut took = self.shared.reserve(clean.len() as u64);
        // Short of room, with data deleted since the last commit: that room
        // comes back at the commit, so commit and measure again, rather than
        // answer ENOSPC to the write after an `rm`.
        if took < clean.len() as u64 && core::mem::take(&mut *self.shared.freed.lock()) {
            match self.shared.sync_all() {
                Ok(()) | Err(Errno::ENOSPC) => {}
                Err(error) => {
                    self.shared.release(took);
                    return Err(error);
                }
            }
            took = took.saturating_add(self.shared.reserve(clean.len() as u64 - took));
        }
        let Some(&short) = clean.get(usize::try_from(took).unwrap_or(usize::MAX)) else {
            return Ok((data, took));
        };
        // Up to the first clean page there was no room for.
        let fits = short.saturating_mul(PAGE_SIZE).saturating_sub(at);
        let fits = usize::try_from(fits).unwrap_or(0).min(data.len());
        if fits == 0 {
            self.shared.release(took);
            return Err(Errno::ENOSPC);
        }
        Ok((data.get(..fits).unwrap_or(data), took))
    }

    /// Commit if the page cache holds more than a transaction should.
    ///
    /// A volume that turned out full is not this write's failure: its bytes
    /// took their room and are in the cache, and whichever pages did not fit
    /// stay dirty for the next `sync` to report.
    fn maybe_commit(&self, written: usize) -> Result<()> {
        let over = {
            let mut pending = self.shared.pending.lock();
            *pending = pending.saturating_add(written as u64);
            *pending >= COMMIT_THRESHOLD
        };
        match if over { self.shared.sync_all() } else { Ok(()) } {
            Err(Errno::ENOSPC) => Ok(()),
            other => other,
        }
    }
}

impl<D> Drop for Node<D> {
    /// Take this object's entry out of the mount's map, and remember an inode
    /// with no names for the next operation to delete.
    fn drop(&mut self) {
        let orphaned = self.meta.lock().nlink == 0;
        let mut nodes = self.shared.nodes.lock();
        let mine = nodes
            .get(&self.ino)
            .is_some_and(|weak| core::ptr::addr_eq(weak.as_ptr(), self));
        if mine {
            let _ = nodes.remove(&self.ino);
            if orphaned {
                self.shared.evictable.lock().push(self.ino);
            }
        }
    }
}

/// A file's pages, filled from the volume.
struct Source<D> {
    shared: Arc<Shared<D>>,
    ino: u64,
    /// The inode's dirty set and what it holds still, which say which pages
    /// reclaim may have.
    dirty: Arc<DirtySet>,
    still: Arc<SpinLock<Still>>,
}

impl<D> fmt::Debug for Source<D> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Source")
            .field("ino", &self.ino)
            .finish_non_exhaustive()
    }
}

impl<D: WriteHandle> PageSource for Source<D> {
    fn reads_disk(&self) -> bool {
        true
    }

    /// The clean pages are; [`PageSource::reclaim_clean`] says which.
    fn reclaimable(&self) -> bool {
        true
    }

    /// Those of `pages` neither dirty nor held still, handed to `drop` with
    /// `reclaiming` set, so that no write starts on the file until they are
    /// gone. A reclaim of this file already under way is left to finish: its
    /// pages are not handed over twice.
    fn reclaim_clean(&self, pages: &mut [u64], drop: &mut dyn FnMut(&[u64]) -> u64) -> u64 {
        let clean = {
            let dirty = self.dirty.lock();
            let mut still = self.still.lock();
            if still.reclaiming {
                return 0;
            }
            let clean = keep_where(pages, |page| !dirty.contains(&page) && !still.holds(page));
            if clean.is_empty() {
                return 0;
            }
            still.reclaiming = true;
            clean
        };
        let stolen = drop(clean);
        self.still.lock().reclaiming = false;
        self.shared.wake();
        stolen
    }

    /// The set's length as its last holder left it: no lock, as the page
    /// cache asks under its own ([`DirtySet`]).
    fn dirty_pages(&self) -> u64 {
        self.dirty.len()
    }

    fn fill_range(&self, first: u64, pages: &mut [&mut [u8]]) -> Result<usize> {
        if pages.is_empty() {
            return Err(Errno::EINVAL);
        }
        let offset = first.checked_mul(PAGE_SIZE).ok_or(Errno::EIO)?;
        let page = usize::try_from(PAGE_SIZE).map_err(|_| Errno::EIO)?;
        let ino = self.ino;
        // With no room for the run's buffer, a page at a time, straight into
        // the pages, as after a failed read ([`crate::try_zeroed`]).
        let read = match crate::try_zeroed(page.saturating_mul(pages.len())) {
            Some(mut run) => self
                .shared
                .read(|volume| volume.read_file(ino, offset, &mut run))
                .map(|_| Some(run)),
            None => Ok(None),
        };
        match read {
            Ok(Some(run)) => {
                for (target, filled) in pages.iter_mut().zip(run.chunks_exact(page)) {
                    target.copy_from_slice(filled);
                }
                Ok(pages.len())
            }
            // As the read-only mount: a run that fails is retried a page at a
            // time, so the pages before the bad one are kept and the bad one
            // answers for itself.
            Err(error) if pages.len() == 1 => Err(error),
            Ok(None) | Err(_) => {
                let mut filled = 0;
                for (index, target) in pages.iter_mut().enumerate() {
                    let at = offset.saturating_add(PAGE_SIZE.saturating_mul(index as u64));
                    match self.shared.read(|volume| volume.read_file(ino, at, target)) {
                        // Past the volume's own size it writes nothing, and a
                        // file longer in memory reads as zeros there.
                        Ok(got) => {
                            target.get_mut(got..).unwrap_or_default().fill(0);
                            filled += 1;
                        }
                        Err(error) if filled == 0 => return Err(error),
                        Err(_) => break,
                    }
                }
                Ok(filled)
            }
        }
    }
}

impl<D: WriteHandle> FileSystem for RwBtrfs<D> {
    fn root(&self) -> Arc<dyn Inode> {
        Arc::clone(&self.root) as Arc<dyn Inode>
    }

    fn name(&self) -> &'static str {
        "btrfs"
    }

    fn device(&self) -> u64 {
        self.shared.dev_no
    }

    fn sync(&self) -> Result<()> {
        self.shared.sync_all()
    }

    fn statfs(&self) -> StatFs {
        let volume = self.shared.lock();
        let block_size = u64::from(volume.sectorsize());
        let (total, _) = volume.capacity();
        // What a write can still take: the volume's room less what dirty
        // pages have taken of it. Not the device less what is used, which
        // counted every DUP tree block once and the device space no chunk
        // can be made of.
        drop(volume);
        let room = self
            .shared
            .room
            .lock()
            .saturating_sub(*self.shared.reserved.lock());
        let free = room / block_size.max(1);
        StatFs {
            magic: BTRFS_SUPER_MAGIC,
            block_size,
            blocks: total / block_size.max(1),
            blocks_free: free,
            blocks_available: free,
            files: 0,
            files_free: 0,
            name_max: NAME_MAX,
        }
    }
}

impl<D: WriteHandle> Inode for Node<D> {
    fn writers(&self) -> Option<&core::sync::atomic::AtomicIsize> {
        (self.kind == FileType::Regular).then_some(&self.writers)
    }

    /// A regular file with a name whose page cache holds pages: the dentry
    /// cache keeps its dentry until reclaim has taken them (`ferrix_vfs`'s
    /// `DEFAULT_CACHE`). A file with no name left is never kept, so that its
    /// last reference goes, and it is deleted, when its last user lets go.
    fn holds_cached_pages(&self) -> bool {
        if self.meta.lock().nlink == 0 {
            return false;
        }
        let pages = self.pages.lock().as_ref().map(Arc::clone);
        pages.is_some_and(|pages| pages.committed_bytes() > 0)
    }

    fn metadata(&self) -> Metadata {
        *self.meta.lock()
    }

    fn into_any(self: Arc<Self>) -> Arc<dyn Any + Send + Sync> {
        self
    }

    fn set_attributes(&self, change: &SetAttributes) -> Result<()> {
        let now = self.shared.now();
        let ino = self.ino;
        let changed = *change;
        self.shared.with(|volume| {
            let mut item = volume.inode(ino)?.ok_or(WriteError::NotFound)?;
            if let Some(permissions) = changed.permissions {
                item.mode = (item.mode & !0o7777) | (permissions & 0o7777);
            }
            if let Some(uid) = changed.uid {
                item.uid = uid;
            }
            if let Some(gid) = changed.gid {
                item.gid = gid;
            }
            if let Some(atime) = changed.atime {
                item.atime = time_in(atime);
            }
            if let Some(mtime) = changed.mtime {
                item.mtime = time_in(mtime);
            }
            item.ctime = now;
            volume.write_inode(ino, &item)
        })?;
        let mut volume = self.shared.lock();
        self.refresh(&mut volume)
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize> {
        if self.kind != FileType::Regular {
            return Err(Errno::EINVAL);
        }
        let size = self.meta.lock().size;
        if offset >= size || buf.is_empty() {
            return Ok(0);
        }
        let len = usize::try_from(size - offset).map_or(buf.len(), |rest| rest.min(buf.len()));
        let out = buf.get_mut(..len).unwrap_or_default();
        self.shared.read_again_if_short();
        self.pages()?.read(offset, out)?;
        Ok(len)
    }

    /// Into the page cache, with the volume's lock not held: filling a page
    /// the write covers only part of takes it.
    fn write_at(&self, offset: u64, data: &[u8], append: bool) -> Result<(usize, u64)> {
        if self.kind != FileType::Regular {
            return Err(Errno::EINVAL);
        }
        self.shared.read_again_if_short();
        let pages = self.pages()?;
        let at = if append {
            self.meta.lock().size
        } else {
            offset
        };
        if *self.shared.read_only.lock() {
            return Err(Errno::EROFS);
        }
        let end = at.checked_add(data.len() as u64).ok_or(Errno::EFBIG)?;
        if end > self.shared.storage.max_file_size() {
            return Err(Errno::EFBIG);
        }
        let (data, took) = self.take_room(at, data)?;
        let end = at.saturating_add(data.len() as u64);
        // From the copy to the dirty mark, which reclaim must not come
        // between: see "Clean pages may be reclaimed".
        // The room `take_room` took goes back on either failure, as on its
        // own: no page was marked dirty for it.
        let still = match self.hold_still(at / PAGE_SIZE, end.saturating_sub(1) / PAGE_SIZE) {
            Ok(still) => still,
            Err(error) => {
                self.shared.release(took);
                return Err(error);
            }
        };
        if let Err(error) = pages.write(at, data) {
            drop(still);
            self.shared.release(took);
            return Err(error);
        }
        {
            // The clock and the store's length are words the kernel reads
            // and stores; neither may block or cut a mapping under this lock.
            let mut meta = self.meta.lock();
            meta.size = meta.size.max(end);
            meta.mtime = self.shared.clock.now();
            meta.ctime = meta.mtime;
            pages.resize(meta.size);
        }
        if !data.is_empty() {
            let first = at / PAGE_SIZE;
            let last = end.saturating_sub(1) / PAGE_SIZE;
            let mut dirty = self.dirty.lock();
            if dirty.is_empty() {
                self.hold();
            }
            let before = dirty.len();
            for page in first..=last {
                let _ = dirty.insert(page);
            }
            // The room taken was for the pages that were clean when it was
            // measured; what changed since -- another write dirtied one, a
            // writeback cleaned one -- is settled here, under the lock that
            // makes the pages dirty.
            let added = (dirty.len() - before) as u64;
            if added > took {
                self.shared.reserve_anyway(added - took);
            } else {
                self.shared.release(took - added);
            }
        }
        // Before a commit, whose writeback holds what it writes still itself.
        drop(still);
        self.maybe_commit(data.len())?;
        // The offset just past the write, which a `write` moves the file's
        // position to: the kernel copies a large write in pieces, and a start
        // offset here wrote every piece over the first.
        Ok((data.len(), end))
    }

    fn set_len(&self, len: u64) -> Result<()> {
        if self.kind != FileType::Regular {
            return Err(Errno::EINVAL);
        }
        if *self.shared.read_only.lock() {
            return Err(Errno::EROFS);
        }
        let ino = self.ino;
        *self.shared.freed.lock() = true;
        let pages = self.pages()?;
        // The page the cut falls in is zeroed past it in place, so reclaim
        // must not give its frame back meanwhile; and the pages after it stay
        // held until the cache is told that the volume holds the cut: a
        // reclaim that chose its pages before would otherwise drop one
        // written past it while the cache still reads zeros there (ledger
        // 9881 C6). The writeback below holds what it writes itself.
        let still = self.hold_still(len / PAGE_SIZE, u64::MAX)?;
        let mut volume = self.shared.lock();
        // What the cut keeps, so that the volume cuts what the file holds.
        self.write_back_below(&mut volume, len.div_ceil(PAGE_SIZE))?;
        // The volume first: see "A cut file is the volume's again".
        volume
            .truncate(ino, len)
            .map_err(|error| self.shared.errno(error))?;
        // Under the same hold of the volume, so no writeback comes between
        // and puts a page past the cut back. None of this can be refused.
        {
            let mut meta = self.meta.lock();
            meta.size = len;
            pages.resize(len);
        }
        pages.discard_from(len);
        {
            let mut dirty = self.dirty.lock();
            let before = dirty.len();
            dirty.retain(|&page| page * PAGE_SIZE < len);
            self.shared.release((before - dirty.len()) as u64);
        }
        let stamped = self.stamp_cut(&mut volume);
        // Not under the volume's lock: a store may read its source at this
        // word. The pages held still cover the time between, and the cut is
        // made whatever became of its times.
        drop(volume);
        pages.source_cut();
        drop(still);
        stamped
    }

    /// Once an aborted transaction is gone and the volume is back at its last
    /// commit: names the VFS remembers may be the lost transaction's.
    fn names_went_back(&self) -> bool {
        *self.shared.read_only.lock()
    }

    fn lookup(&self, name: &[u8]) -> Result<Arc<dyn Inode>> {
        self.require_dir()?;
        let dir = self.ino;
        let found = self.shared.with(|volume| volume.lookup(dir, name))?;
        let (ino, _) = found.ok_or(Errno::ENOENT)?;
        Ok(Node::get(&self.shared, ino)? as Arc<dyn Inode>)
    }

    fn create(&self, name: &[u8], node: NewNode<'_>, permissions: u32) -> Result<Arc<dyn Inode>> {
        self.require_dir()?;
        self.shared.commit_if_heavy()?;
        let dir = self.ino;
        let now = self.shared.now();
        let (kind, rdev, target) = match node {
            NewNode::Directory => (FileType::Directory, 0, None),
            NewNode::Regular => (FileType::Regular, 0, None),
            NewNode::Symlink(target) => (FileType::Symlink, 0, Some(target.to_vec())),
            NewNode::Fifo => (FileType::Fifo, 0, None),
            NewNode::Socket => (FileType::Socket, 0, None),
            NewNode::Device { kind, rdev } => (kind, rdev, None),
        };
        let mode = kind.mode_bits() | (permissions & 0o7777);
        let ino = self.shared.reshape(|volume| {
            let new = NewInode {
                mode,
                uid: 0,
                gid: 0,
                rdev,
                now,
            };
            let ino = volume.create(dir, name, &new)?;
            if let Some(target) = &target {
                volume.set_symlink(ino, target)?;
            }
            Ok(ino)
        })?;
        let mut volume = self.shared.lock();
        self.refresh(&mut volume)?;
        drop(volume);
        Ok(Node::get(&self.shared, ino)? as Arc<dyn Inode>)
    }

    fn link(&self, name: &[u8], target: &Arc<dyn Inode>) -> Result<()> {
        self.require_dir()?;
        self.shared.commit_if_heavy()?;
        let target = target
            .clone()
            .into_any()
            .downcast::<Node<D>>()
            .map_err(|_| Errno::EXDEV)?;
        if target.kind == FileType::Directory {
            return Err(Errno::EPERM);
        }
        let (dir, ino, now) = (self.ino, target.ino, self.shared.now());
        self.shared
            .reshape(|volume| volume.link(dir, name, ino, now))?;
        let mut volume = self.shared.lock();
        self.refresh(&mut volume)?;
        target.refresh(&mut volume)
    }

    fn unlink(&self, name: &[u8]) -> Result<()> {
        self.remove(name, false)
    }

    fn rmdir(&self, name: &[u8]) -> Result<()> {
        self.remove(name, true)
    }

    fn rename(
        &self,
        old: &[u8],
        new_parent: &Arc<dyn Inode>,
        new: &[u8],
        replace: bool,
    ) -> Result<()> {
        self.require_dir()?;
        self.shared.commit_if_heavy()?;
        // A file the rename replaces may be freed.
        *self.shared.freed.lock() = true;
        let parent = new_parent
            .clone()
            .into_any()
            .downcast::<Node<D>>()
            .map_err(|_| Errno::EXDEV)?;
        let (from, to, now) = (self.ino, parent.ino, self.shared.now());
        let mut volume = self.shared.lock();
        // Both as [`Shared::reshape`] says.
        if volume.is_read_only() {
            return Err(Errno::EROFS);
        }
        self.shared.shape_changed();
        self.shared.evict_queued(&mut volume)?;
        let (moved, replaced, replaces_file) = (|| {
            let (moved, kind) = volume.lookup(from, old)?.ok_or(WriteError::NotFound)?;
            let (mut replaced, mut replaces_file) = (None, false);
            if let Some((victim, victim_kind)) = volume.lookup(to, new)? {
                if !replace {
                    return Err(WriteError::Exists);
                }
                check_replaceable(&mut volume, kind, victim, victim_kind)?;
                replaced = (victim != moved).then_some(victim);
                replaces_file = kind == ferrix_btrfs::items::FT_REG_FILE
                    && victim_kind == ferrix_btrfs::items::FT_REG_FILE
                    && victim != moved;
            }
            Ok((moved, replaced, replaces_file))
        })()
        .map_err(|error| self.shared.errno(error))?;
        // A file renamed over another goes into the transaction with its
        // bytes: see "A file renamed over another takes its bytes along".
        if replaces_file {
            let live = self.shared.nodes.lock().get(&moved).and_then(Weak::upgrade);
            if let Some(node) = live {
                match node.write_back(&mut volume) {
                    // The pages stay dirty for the next commit, as before;
                    // a rename is not refused for want of room for them.
                    Ok(()) | Err(Errno::ENOSPC) => {}
                    Err(error) => return Err(error),
                }
            }
        }
        volume
            .rename(from, old, to, new, now)
            .map_err(|error| self.shared.errno(error))?;
        // First what was replaced, which nobody else would hear of; it, and
        // whatever moved, may be open somewhere.
        if let Some(gone) = replaced {
            self.shared.name_gone(&mut volume, gone)?;
        }
        self.shared.known_again(&mut volume, self)?;
        self.shared.known_again(&mut volume, &parent)?;
        let live = self.shared.nodes.lock().get(&moved).and_then(Weak::upgrade);
        if let Some(node) = live {
            self.shared.known_again(&mut volume, &node)?;
        }
        Ok(())
    }

    fn read_dir(&self, cursor: u64, emit: &mut dyn FnMut(DirEntry<'_>) -> bool) -> Result<()> {
        self.require_dir()?;
        let dir = self.ino;
        let from = cursor.max(FIRST_CURSOR);
        let entries = self.shared.with(|volume| volume.read_dir(dir, from))?;
        for (index, ino, kind, name) in entries {
            let Some(kind) = crate::entry_kind(kind) else {
                return Err(Errno::EIO);
            };
            let listed = DirEntry {
                ino,
                kind,
                name: &name,
                next: index.saturating_add(1),
            };
            if !emit(listed) {
                break;
            }
        }
        Ok(())
    }

    fn read_link(&self) -> Result<Vec<u8>> {
        if self.kind != FileType::Symlink {
            return Err(Errno::EINVAL);
        }
        let size = self.meta.lock().size;
        if size == 0 || size > crate::MAX_LINK {
            return Err(Errno::EIO);
        }
        let len = usize::try_from(size).map_err(|_| Errno::EIO)?;
        let mut target = vec![0u8; len];
        let ino = self.ino;
        let read = self
            .shared
            .with(|volume| volume.read_file(ino, 0, &mut target))?;
        if read == len {
            Ok(target)
        } else {
            Err(Errno::EIO)
        }
    }

    /// Write this file back, and make where its bytes are durable.
    ///
    /// The bytes themselves reached the disk as they were written back; what
    /// `fsync` must add is a durable record of where they are. While nothing
    /// has changed the shape of the tree since the last commit, that record
    /// is one log entry for this inode and a superblock, which is far less
    /// than a commit. Otherwise the shape must be committed, because a log
    /// carries no names; Linux falls back the same way.
    fn fsync(&self, data_only: bool) -> Result<()> {
        let _ = data_only;
        // Slices first, as a commit's writeback goes; what fails is met again
        // below.
        let _ = self.write_back_in_slices();
        let mut volume = self.shared.lock();
        self.write_back(&mut volume)?;
        if *self.shared.structural.lock() {
            let pending = core::mem::take(&mut *self.shared.pending.lock());
            *self.shared.structural.lock() = false;
            // Durability: EIO after an abort, never ENOMEM (W3.1).
            let committed = volume.commit().map_err(durable_errno);
            if committed.is_err() {
                self.shared.commit_refused(pending);
            }
            return committed;
        }
        volume.log_inode(self.ino).map_err(durable_errno)?;
        volume.commit_log().map_err(durable_errno)
    }

    /// Held from here, since a mapping may write without a word to the mount;
    /// the writeback that finds the object mapped by no one lets go. The
    /// object is taken before the hold, so a writeback that comes between
    /// sees it out and keeps the file.
    fn mapping(&self) -> Option<Arc<dyn Any + Send + Sync>> {
        let object = self.pages().ok().and_then(|pages| pages.object());
        if object.is_some() {
            let _dirty = self.dirty.lock();
            self.hold();
        }
        object
    }
}

impl<D: WriteHandle> Node<D> {
    /// `unlink` and `rmdir`, which differ only in what they accept.
    fn remove(&self, name: &[u8], directory: bool) -> Result<()> {
        self.require_dir()?;
        self.shared.commit_if_heavy()?;
        *self.shared.freed.lock() = true;
        let (dir, now) = (self.ino, self.shared.now());
        let gone = self.shared.reshape(|volume| {
            let (ino, kind) = volume.lookup(dir, name)?.ok_or(WriteError::NotFound)?;
            let is_dir = kind == ferrix_btrfs::items::FT_DIR;
            if is_dir != directory {
                return Err(if directory {
                    WriteError::NotDir
                } else {
                    WriteError::IsDir
                });
            }
            if is_dir && !volume.dir_is_empty(ino)? {
                return Err(WriteError::NotEmpty);
            }
            let _ = volume.unlink(dir, name, now)?;
            Ok(ino)
        })?;
        let mut volume = self.shared.lock();
        self.shared.name_gone(&mut volume, gone)?;
        self.shared.known_again(&mut volume, self)
    }
}

/// Whether `victim` may be replaced by a rename of something of `kind`.
fn check_replaceable<D: WriteDevice>(
    volume: &mut WriteVolume<D>,
    kind: u8,
    victim: u64,
    victim_kind: u8,
) -> core::result::Result<(), WriteError> {
    let moving_dir = kind == ferrix_btrfs::items::FT_DIR;
    let victim_dir = victim_kind == ferrix_btrfs::items::FT_DIR;
    if moving_dir && !victim_dir {
        return Err(WriteError::NotDir);
    }
    if !moving_dir && victim_dir {
        return Err(WriteError::IsDir);
    }
    if victim_dir && !volume.dir_is_empty(victim)? {
        return Err(WriteError::NotEmpty);
    }
    Ok(())
}

/// The runs of consecutive pages in `dirty`, as `(first, count)`, none longer
/// than `most` pages.
///
/// The cap is what keeps a writeback's buffer bounded: a file written whole
/// is one run of every page it has, and a kernel with a few megabytes of heap
/// cannot hold a copy of it.
fn runs(dirty: Range<'_, u64>, most: usize) -> Vec<(u64, usize)> {
    let mut out: Vec<(u64, usize)> = Vec::new();
    for &page in dirty {
        match out.last_mut() {
            Some((first, count))
                if first.saturating_add(*count as u64) == page && *count < most.max(1) =>
            {
                *count += 1;
            }
            _ => out.push((page, 1)),
        }
    }
    out
}

/// A VFS timestamp as btrfs stores it.
fn time_in(time: Timespec) -> BtrfsTime {
    BtrfsTime {
        sec: time.tv_sec.cast_unsigned(),
        nsec: u32::try_from(time.tv_nsec).unwrap_or(0),
    }
}

/// What an operation on a mounted writable volume reports.
fn errno(error: WriteError) -> Errno {
    match error {
        WriteError::Exists => Errno::EEXIST,
        WriteError::NotFound => Errno::ENOENT,
        WriteError::NotEmpty => Errno::ENOTEMPTY,
        WriteError::NotDir => Errno::ENOTDIR,
        WriteError::IsDir => Errno::EISDIR,
        WriteError::NameTooLong => Errno::ENAMETOOLONG,
        WriteError::InvalidName => Errno::EINVAL,
        WriteError::TooManyLinks => Errno::EMLINK,
        WriteError::NoSpace => Errno::ENOSPC,
        WriteError::ItemTooLarge => Errno::ENAMETOOLONG,
        WriteError::Unsupported(_) | WriteError::ReadOnly => Errno::EROFS,
        WriteError::OutOfMemory | WriteError::Volume(BtrfsError::OutOfMemory) => Errno::ENOMEM,
        // Damage, a failed write, or a transaction that gave up: the volume
        // is no longer to be trusted, and every answer is EIO.
        _ => Errno::EIO,
    }
}

/// [`errno`], for an answer about writes made before it -- `fsync`, `sync`,
/// a writeback -- which after an aborted transaction is `EIO` even while the
/// reload is short of memory: those writes are lost, and `ENOMEM` would say
/// to try again (W3.1, ledger 8248). [`Shared::errno`] is for the rest.
/// A commit refused for memory before its first change (W1-c) is no abort:
/// nothing is lost, and its `ENOMEM` rightly says to try again.
fn durable_errno(error: WriteError) -> Errno {
    errno(error) // W3.1: never ENOMEM for an abort
}

/// The error a writable mount reports for a volume it will not take.
fn mount_errno(error: WriteError) -> Errno {
    match error {
        WriteError::Unsupported(
            Unsupported::Subvolumes
            | Unsupported::Quotas
            | Unsupported::Log
            | Unsupported::NoFreeSpaceTree
            | Unsupported::NotSkinny
            | Unsupported::NoHoles
            | Unsupported::MixedGroups
            | Unsupported::CompatRo(_)
            | Unsupported::SharedBlock,
        ) => Errno::EROFS,
        WriteError::Unsupported(_) => Errno::EINVAL,
        WriteError::Volume(error) => crate::mount_errno(error),
        WriteError::OutOfMemory => Errno::ENOMEM,
        _ => Errno::EIO,
    }
}
