//! A writable mount's file pages in btrfsd: on the heap, as `HeapPages`, and given
//! back once clean when the heap passes its mark (finding F-143,
//! `docs/microkernel/BTRFSD.md` §4).
//!
//! `linuxd` keeps the page cache of a served file (§3), so a page here is a second
//! copy: what a write put here until its writeback, and what a fill read for a
//! partial write or a miss. Before this, a writable mount kept every page it wrote or
//! read until its file was forgotten, so installing a system onto a root volume held
//! the whole system on the server's heap: on the N150's root under `max` its pages
//! drew the partitions' whole promise and the server's next message found no frame,
//! and under `fs=server` the kernel killed it, or its heap's bound aborted it.
//!
//! Each store a mount makes is listed, weakly. After each request the loop looks at
//! what the heap holds ([`look`]); past [`Marks::next`] every store gives back the
//! pages its file's source says it holds as they are (the volume's own test: not
//! dirty, not held still by a write or a writeback), and then each writable volume
//! its clean tree nodes down towards [`floor`]. The next mark is [`step`] above
//! what is left, so a heap that dirty pages or a transaction hold above the floor
//! is not walked again until it has grown by a step.

use alloc::boxed::Box;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::any::Any;
use core::cell::Cell;

use ferrix_btrfs_vfs::rw::RwBtrfs;
use ferrix_linux_abi::errno::Errno;
use ferrix_sync::SpinLock;
use ferrix_vfs::tmpfs::{HeapPages, PageSource, Pages, Storage};

use crate::disks::{Volume, disks};
use crate::heap;

/// The heap in use under which nothing is given back: what a mount's tree
/// nodes and a commit's dirty pages need at once, with room for a request.
const FLOOR: usize = 48 * 1024 * 1024;

/// [`FLOOR`] on a machine whose promise to the partitions is `promise` bytes: a third of
/// it, which is what the whole is of the 144 MiB a file server's machine is promised, and
/// the whole with no promise (`docs/microkernel/K16.md` §4.6).
fn floor_of(promise: u64) -> usize {
    match usize::try_from(promise / 3) {
        Ok(third) if third != 0 => third.min(FLOOR),
        _ => FLOOR,
    }
}

/// The heap in use under which nothing is given back on this machine.
fn floor() -> usize {
    MARKS.floor.get()
}

/// How far the heap grows past what a pass left before the next pass: a third of the
/// floor.
fn step() -> usize {
    floor() / 3
}

/// Keep the cache to a share of `promise`, what the partitions' job was promised in
/// bytes, zero for none: once, before anything is mounted.
pub(crate) fn keep_to(promise: u64) {
    let floor = floor_of(promise);
    MARKS.floor.set(floor);
    // Two thirds of the promise: a pass comes a ninth of it later, the rest is the
    // server's own and what a write back needs.
    MARKS.most_dirty.set(floor * 2);
    ferrix_rt::notice!(
        "btrfsd   promised {} KiB: its cache keeps to {} KiB",
        promise / 1024,
        floor / 1024
    );
    MARKS.next.set(floor);
}

/// Every store a writable mount made, while its file lives.
static STORES: SpinLock<Vec<Weak<HeapPages>>> = SpinLock::new(Vec::new());

/// [`Storage`] for a writable mount: heap pages, each store listed.
#[derive(Debug)]
pub(crate) struct CacheStorage {
    max_file_size: u64,
}

impl CacheStorage {
    pub(crate) const fn new(max_file_size: u64) -> CacheStorage {
        CacheStorage { max_file_size }
    }
}

impl Storage for CacheStorage {
    /// A new file's store with no source: not one a writable mount asks for, and
    /// unlisted, since it has nowhere to fill a page given back from.
    fn allocate(&self) -> Result<Box<dyn Pages>, Errno> {
        Ok(Box::new(HeapPages::default()))
    }

    fn allocate_with(&self, source: Arc<dyn PageSource>) -> Result<Box<dyn Pages>, Errno> {
        let store = Arc::new(HeapPages::with_source(source));
        let mut stores = STORES.lock();
        if stores.len() == stores.capacity() {
            stores.retain(|store| store.strong_count() > 0);
        }
        stores.try_reserve(1).map_err(|_| Errno::ENOMEM)?;
        stores.push(Arc::downgrade(&store));
        Ok(Box::new(Listed(store)))
    }

    fn max_file_size(&self) -> u64 {
        self.max_file_size
    }
}

/// A listed store: the file's, while the list holds it weakly.
#[derive(Debug)]
struct Listed(Arc<HeapPages>);

impl Pages for Listed {
    fn read(&self, offset: u64, buf: &mut [u8]) -> Result<(), Errno> {
        self.0.read(offset, buf)
    }

    fn write(&self, offset: u64, data: &[u8]) -> Result<(), Errno> {
        self.0.write(offset, data)
    }

    fn discard_from(&self, offset: u64) {
        self.0.discard_from(offset);
    }

    fn source_cut(&self) {
        self.0.source_cut();
    }

    fn committed_bytes(&self) -> u64 {
        self.0.committed_bytes()
    }

    fn resize(&self, len: u64) {
        self.0.resize(len);
    }

    fn object(&self) -> Option<Arc<dyn Any + Send + Sync>> {
        self.0.object()
    }

    fn mapped_writes(&self) -> Result<(Vec<u64>, bool), Errno> {
        self.0.mapped_writes()
    }

    fn mapped_writes_done(&self, failed_from: Option<u64>) {
        self.0.mapped_writes_done(failed_from);
    }

    fn dirty_changed(&self) {
        self.0.dirty_changed();
    }
}

/// Where the next pass is, and how many passes there were.
struct Marks {
    floor: Cell<usize>,
    /// The heap a pass may leave held by dirty pages before they are written back.
    most_dirty: Cell<usize>,
    next: Cell<usize>,
    passes: Cell<u64>,
}

// SAFETY: btrfsd runs one thread; nothing reaches the marks from two at once.
unsafe impl Sync for Marks {}

static MARKS: Marks = Marks {
    floor: Cell::new(FLOOR),
    most_dirty: Cell::new(FLOOR * 2),
    next: Cell::new(FLOOR),
    passes: Cell::new(0),
};

/// Between requests: past the mark, give back every listed store's clean pages,
/// then the writable volumes' clean tree nodes down towards [`floor`]; the next
/// mark is a [`step`] above what is left. Under the mark, the mark follows the heap
/// down, so a heap that shrank is not let grow a long way before the next pass.
pub(crate) fn look() {
    let used = heap::in_use();
    if used < MARKS.next.get() {
        MARKS.next.set(
            MARKS
                .next
                .get()
                .min(used.saturating_add(step()))
                .max(floor()),
        );
        return;
    }
    let (mut pages, mut nodes) = give_back();
    // What is left is dirty. A writer that never asks for a sync would fill the promise
    // with it, and past the promise on a machine with nothing free the server is what the
    // kernel ends: written back here, its pages are clean and go in the same pass.
    if heap::in_use() >= MARKS.most_dirty.get() {
        let mut failed = 0_u32;
        for volume in writable_volumes() {
            // A refusal is the volume's to report at the writer's own sync; its pages stay.
            failed += u32::from(volume.sync().is_err());
        }
        let (more_pages, more_nodes) = give_back();
        pages = pages.saturating_add(more_pages);
        nodes = nodes.saturating_add(more_nodes);
        if failed != 0 {
            ferrix_rt::notice!("btrfsd   {failed} volumes would not write back early");
        }
    }
    let left = heap::in_use();
    MARKS.next.set(left.saturating_add(step()).max(floor()));
    MARKS.passes.set(MARKS.passes.get().saturating_add(1));
    ferrix_rt::notice!(
        "btrfsd   heap at {} KiB: gave back {pages} clean pages and {} KiB of clean nodes, {} KiB left (pass {})",
        used / 1024,
        nodes / 1024,
        left / 1024,
        MARKS.passes.get()
    );
}

/// Every listed store's clean pages, then the writable volumes' clean nodes down towards
/// [`floor`]: how many pages, and how many bytes of nodes.
fn give_back() -> (u64, u64) {
    let mut pages = 0_u64;
    {
        // A store's source takes only its own file's spin locks, and nothing it
        // does makes or lists a store.
        let mut stores = STORES.lock();
        stores.retain(|store| store.strong_count() > 0);
        for store in stores.iter().filter_map(Weak::upgrade) {
            pages = pages.saturating_add(store.drop_clean());
        }
    }
    let mut nodes = 0_u64;
    for volume in writable_volumes() {
        let over = heap::in_use().saturating_sub(floor());
        if over > 0 {
            nodes = nodes.saturating_add(volume.drop_clean(over as u64));
        }
    }
    (pages, nodes)
}

/// Every writable volume mounted now.
fn writable_volumes() -> impl Iterator<Item = &'static Arc<RwBtrfs<Volume>>> {
    let all: &'static crate::disks::Disks = disks();
    all.entries
        .iter()
        .flat_map(|entry| entry.mounts.iter())
        .filter_map(|mounted| mounted.writer.as_ref())
}
