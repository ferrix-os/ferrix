//! Pageable memory objects: pages, not mappings.
//!
//! Stage 6 of `docs/ROADMAP.md`, and `docs/ARCHITECTURE.md` §3 calls the VMO
//! unification the load-bearing idea of the object model. One page list serves
//! anonymous memory, the page cache and driver DMA buffers, so that a block
//! driver reading into a cached page is filling the object the cache already
//! holds rather than copying into a buffer and then into the cache.
//!
//! Only the anonymous kind exists here. File-backed VMOs want a page cache and
//! a filesystem, which are stage 8 and stage 11; DMA VMOs want an IOMMU
//! domain, which is stage 10. What matters now is that the *shape* is the one
//! those will extend — a sparse list of frames indexed by page number, with
//! commit-on-demand — rather than a shape they would have to unpick.
//!
//! # Why the list is sparse
//!
//! An anonymous VMO is created at its full size and almost never filled. A
//! process maps eight megabytes of stack and touches three pages of it; a
//! `rustc` invocation reserves far more than it writes. Storing a frame per
//! page up front would allocate the whole reservation at `mmap` time, which is
//! the opposite of what lazy anonymous memory means, so a page with no frame
//! is simply absent and the fault handler commits it on first touch.
//!
//! # Who maps an object, and how a page leaves it
//!
//! An object does not know where it is mapped, but it knows *who* maps it:
//! every address space that has it in its object table, under the id that
//! space knows it by, in [`Vmo::attach`]'s list. A space holding the object
//! under two ids is in the list twice. The regions are not recorded — they
//! split and shrink under `mprotect` and `munmap`, and the space's own map
//! answers which of them name the object at the moment of asking.
//!
//! That list is what makes it safe for an object to take a frame away while
//! somebody maps it. Every such change — [`Vmo::decommit_range`],
//! [`Vmo::decommit_from`], [`Vmo::replace`], [`Vmo::adopt_pages`], and the copy
//! [`Vmo::write_page`] and [`Vmo::hold`] make of a page a `fork` left shared —
//! goes in three phases, and the order is the whole point:
//!
//! 1. **Under the pages lock**, the frames come out of the list into a
//!    [`Retired`]. A held page is skipped here, before anything is taken, so
//!    it is never in what the next phase invalidates. The [`Retired`]'s room
//!    is had before the first frame comes out, so that running out of memory
//!    refuses the change rather than losing a frame (finding F-23).
//! 2. **With no VMO lock held**, every space in the list is asked to
//!    [`AddressSpace::forget_pages`]: it takes its translations of those pages
//!    down under its own lock and says which processors may still have them
//!    cached. One scoped shootdown goes to all of them together, and returns
//!    once every processor has answered.
//! 3. **Only then** are the frames released.
//!
//! A frame released before phase two ends is a frame some processor can
//! still write through, and the allocator hands it to somebody else: two
//! owners of one page, and the symptom turns up in whichever writes second.
//!
//! None of the three needs memory once phase one has its room. Phase two
//! lists the spaces to ask; with no memory for the list it asks them one at a
//! time, each with a shootdown of its own. And [`Vmo::decommit_range`], which
//! cannot refuse, takes [`CHUNK`] pages at a time from the stack when there
//! is no memory for the whole list.
//!
//! # Lock order
//!
//! An address space's lock, then an object's mapper list, then its pages. An
//! address space's lock is **never** taken while an object's lock is held, and
//! no shootdown waits while any of them is: phase two runs with all three
//! free, and a caller already holding a space's lock -- the copy-on-write fault,
//! `mremap`, `munmap`'s give-back -- does phase one under it and hands the rest
//! to [`Vmo::retire`] once it has let go, naming itself so that phase two does
//! not come back for its lock.

use alloc::collections::BTreeMap;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::fmt;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use crate::fallible::AllocError;
use crate::sync::SpinLock;
use ferrix_bootinfo::PAGE_SIZE;
use ferrix_frame::Frame;
use ferrix_sched::CpuSet;

use crate::mm;
use crate::object::pager::PagerLink;
use crate::object::quota::{Charge, Resource};
use crate::smp::{self, TlbPages};
use crate::user::rss::{Frames, Rss, View, ViewKey};
use crate::user::space::AddressSpace;

/// Why a VMO operation was refused.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VmoError {
    /// The page index is past the end of the object.
    OutOfRange {
        /// The index asked for.
        index: u64,
        /// How many pages the object has.
        pages: u64,
    },
    /// No frame was available to commit.
    OutOfMemory,
    /// A read of the page consumed poison: a machine check stopped the copy
    /// at this frame (`docs/MACHINE-CHECK-PAGECACHE.md` §3.2). The caller
    /// must act on it -- `user::cache::drop_poisoned_at` -- never turn it
    /// into a plain error, or the frame is never retired.
    Poisoned(Frame),
    /// The object is sealed (`docs/microkernel/K14.md` §2): its pages and its
    /// length never change again.
    Sealed,
}

/// The frame plus one whose next read [`Vmo::read_present`] answers as
/// poisoned, for stage 12's poison check (QEMU's memory never fails a
/// load); 0 for none. Check builds only.
#[cfg(ferrix_checks = "on")]
static INJECT_READ_POISON: AtomicU64 = AtomicU64::new(0);

// CHECKS-ONLY: fs/btrfs_write_check/poison_check.rs; home: user::vmo
/// Make the next read of `frame` through [`Vmo::read_present`] answer
/// [`VmoError::Poisoned`], once (`docs/MACHINE-CHECK-PAGECACHE.md` §6).
#[cfg(ferrix_checks = "on")]
pub fn inject_read_poison(frame: Frame) {
    INJECT_READ_POISON.store(frame + 1, Ordering::SeqCst);
}

/// Whether the check asked for this read of `frame` to be poisoned; the
/// request is used up.
#[cfg(ferrix_checks = "on")]
fn injected_read_poison(frame: Frame) -> bool {
    INJECT_READ_POISON
        .compare_exchange(frame + 1, 0, Ordering::SeqCst, Ordering::SeqCst)
        .is_ok()
}

/// A product build has no injection: nothing is stored, and no read is ever
/// answered as poisoned by it. The check that asks is not run there.
// CHECKS-ONLY: fs/btrfs_write_check/poison_check.rs; home: user::vmo
#[cfg(not(ferrix_checks = "on"))]
pub const fn inject_read_poison(_frame: Frame) {}

/// A product build has no injection.
#[cfg(not(ferrix_checks = "on"))]
const fn injected_read_poison(_frame: Frame) -> bool {
    false
}

// CHECKS-ONLY: fs/btrfs_write_check/poison_check.rs; home: user::vmo
/// The frame page `index` of `vmo` holds, for the poison check.
pub fn frame_for_check(vmo: &Vmo, index: u64) -> Option<Frame> {
    // SEAL: read
    vmo.pages.lock().frames.get(&index).copied()
}

// CHECKS-ONLY: user/cache_kept_check.rs; home: user::vmo
/// How many of `vmo`'s pages its file has written and not yet written back
/// ([`Filler::dirty_pages`]) and its page states hold; none for an object
/// that is not a disk file's: what the cache's walk counted as an object's
/// dirty pages, before the cap, until the counts were kept.
pub(crate) fn dirty_pages_for_check(vmo: &Vmo) -> u64 {
    // SEAL: read
    let mapped = vmo.pages.lock().states.len() as u64;
    vmo.filler()
        .map_or(0, |filler| filler.dirty_pages().saturating_add(mapped))
}

// CHECKS-ONLY: user/cache_kept_check.rs; home: user::vmo
/// What `vmo`'s share of the cache's counts gives now, as (pages, dirty):
/// `None` for an object the cache does not list.
pub(crate) fn share_for_check(vmo: &Vmo) -> Option<(u64, u64)> {
    // SEAL: read
    vmo.pages
        .lock()
        .share
        .as_ref()
        .map(crate::user::cache::Share::given)
}

// CHECKS-ONLY: user/cache_kept_check.rs; home: user::vmo
/// `vmo`'s share of the cache's counts and the walk's figures for it, each
/// as (pages, dirty), read under one hold of its pages lock with its
/// source's dirty count read under it too, so that no change on another
/// processor can fall between them (ledger 8988 N2): the share is `None`
/// for an object the cache does not list.
pub(crate) fn share_and_walked_for_check(vmo: &Vmo) -> (Option<(u64, u64)>, (u64, u64)) {
    // SEAL: read
    let pages = vmo.pages.lock();
    let committed = pages.frames.len() as u64;
    let dirty = vmo.filler().map_or(0, |filler| {
        filler
            .dirty_pages()
            .saturating_add(pages.states.len() as u64)
            .min(committed)
    });
    let share = pages.share.as_ref().map(crate::user::cache::Share::given);
    (share, (committed, dirty))
}

/// What [`Vmo::take_poisoned`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PoisonTake {
    /// The page left the object and every space mapping it.
    Taken,
    /// The page is not clean, not reclaimable, held, or written through a
    /// shared mapping: it stays.
    Kept,
    /// The index no longer holds the frame.
    Gone,
}

/// What [`Vmo::commit_blocks`] did so far.
#[derive(Clone, Copy, Debug, Default)]
struct Blocks {
    /// The times it asked [`Vmo::commit_run`].
    attempts: u64,
    /// The blocks that went in.
    blocks: u64,
}

/// Why [`Vmo::commit_run`] refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunError {
    /// A file's object: its absent pages are the file's.
    NotAnonymous,
    /// No pages, or more than one buddy block of them.
    TooLong,
    /// Past the object's end.
    OutOfRange,
    /// A page of the range is committed.
    Committed,
    /// The job is at its memory limit, or no block is free.
    OutOfMemory,
}

impl fmt::Display for VmoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VmoError::OutOfRange { index, pages } => {
                write!(f, "page {index} is outside a {pages}-page object")
            }
            VmoError::OutOfMemory => f.write_str("no frame available to commit"),
            VmoError::Poisoned(frame) => {
                write!(f, "a read of frame {frame:#x} consumed poison")
            }
            VmoError::Sealed => f.write_str("the object is sealed"),
        }
    }
}

/// A move refused because a page of the range is held for a device.
///
/// A type of its own rather than a [`VmoError`] variant: only
/// [`Vmo::adopt_pages`] refuses for it, and every other caller matching on a
/// `VmoError` would have to answer a case it can never see.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct HeldPage {
    /// The first held page found.
    pub(crate) index: u64,
}

/// Why [`Vmo::take_page`] left a page as it was.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kept {
    /// The page is held in place for a device.
    Held,
    /// There was no memory to record the change (finding F-23).
    NoMemory,
}

/// Why [`Vmo::adopt_pages`] moved nothing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Unmoved {
    /// A page of the range is held in place.
    Held(HeldPage),
    /// There was no memory to list the pages or name them in the new object
    /// (finding F-23).
    NoMemory,
}

/// Where a file's pages come from before anything has read them: the page
/// cache of a filesystem on a disk.
///
/// A `read` asks the filesystem's store, which fills the object from the
/// file; a fault through a mapping reaches the object directly and would find
/// the page absent and commit zeros in its place. So an object made over a
/// source carries this, and a fault asks it first -- with no lock held, since
/// a fill may wait for the disk.
pub trait Filler: Send + Sync + fmt::Debug {
    /// Fill page `index` of `vmo`, and perhaps a run after it, if the file
    /// has them and `vmo` lacks them. A page present already is left alone.
    ///
    /// # Errors
    ///
    /// The filesystem's: `EIO` for a page it could not read, `ENOMEM` for
    /// frames.
    fn fill(&self, vmo: &Vmo, index: u64) -> Result<(), ferrix_errno::Errno>;

    /// Fill page `index` of `vmo` alone, if the file has it and `vmo` lacks
    /// it: no run after it. For a write the kernel makes itself into one page
    /// it knows is the only one wanted, as the loader's zeroing of a
    /// segment's `.bss` tail, where a read-ahead would read pages of the
    /// program that nothing touches.
    ///
    /// # Errors
    ///
    /// As [`Filler::fill`].
    fn fill_one(&self, vmo: &Vmo, index: u64) -> Result<(), ferrix_errno::Errno>;

    /// Whether pages this object holds may be dropped and filled again from
    /// the source, as they are: every page, for a read-only file; the clean
    /// ones, for a writable file, which [`Filler::reclaim_clean`] names.
    /// False unless a source says so (`user::cache`). The same answer for
    /// the source's whole life: the object's share of `/proc/meminfo`'s
    /// counts takes it once, as the object is made (`user::cache::Share`).
    fn reclaimable(&self) -> bool {
        false
    }

    /// Move to the front of `pages` those the source holds as the object does,
    /// and call `drop` with those alone while the file holds them still: no write copies into
    /// one and no writeback reads one until `drop` returns. What `drop` gave
    /// back. The default, for a source whose every page is clean whenever
    /// [`Filler::reclaimable`] says so, drops them all; never with none.
    /// Nothing on the way to `drop` allocates (L.mm.136).
    ///
    /// Called with no spin lock held, as `drop`, which is
    /// [`Vmo::decommit_range`]'s caller, must be.
    fn reclaim_clean(&self, pages: &mut [u64], drop: &mut dyn FnMut(&[u64]) -> u64) -> u64 {
        if self.reclaimable() && !pages.is_empty() {
            drop(pages)
        } else {
            0
        }
    }

    /// Whether page `index`, if the object lacks it, is the source's to
    /// fill: it is not a hole the file was cut to, which reads as zeros.
    fn is_sourced(&self, _index: u64) -> bool {
        false
    }

    /// How many of the object's pages the file has written and not yet
    /// written back, for `/proc/meminfo`'s `Dirty`. None by default.
    ///
    /// From an atomic load: no lock, no blocking, no allocation, as the core
    /// asks it under the object's pages spin lock. A source whose count
    /// moves tells the object after the change, holding none of its own
    /// spin locks ([`Vmo::dirty_changed`]), so that the object's share of
    /// the counts reads it again (`docs/RSS-COUNTS.md` §9.4).
    fn dirty_pages(&self) -> u64 {
        0
    }
}

/// What [`Vmo::commit_within`] made of a page.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Commit {
    /// The page's frame.
    Frame(Frame),
    /// The page is wholly past the end of the file.
    PastEnd,
    /// The page is absent and the file's source is to fill it, which it did
    /// before the fault took the lock and reclaim has undone: the caller
    /// fills it again, and does not commit zeros in its place.
    Unfilled,
}

/// Committed pages a region's count looks at per hold of an object's pages
/// lock (`user::rss`, [`Vmo::cover`]): what a fault on the object may wait
/// behind while a region of it is mapped or unmapped; and the recount's
/// (`user::rss_check`).
pub(crate) const COUNT_CHUNK: usize = 256;

/// A pageable memory object.
///
/// Reference-counted, because the whole point is that more than one mapping
/// can name the same pages: two processes sharing memory, and from stage 8 a
/// mapped file and a `read` file, are the same object seen twice.
#[derive(Debug)]
pub struct Vmo {
    /// Pages of it are placed in a window space, with no region and no rmap behind
    /// them (ledger 6411, W2): sticky, and no path may take or change a page.
    #[cfg(ferrix_personality = "user")]
    placed: AtomicBool,
    /// Which pages hold a frame, and which of those are held in place.
    pages: PagesLock,
    /// The object's size in pages. Set at creation and only ever raised, by
    /// [`Vmo::grow_to`]: an index that was inside the object stays inside it.
    len: AtomicU64,
    /// How many pages from the start a fault through a file mapping may
    /// commit: those not wholly past the end of the file this object holds, as
    /// its filesystem last said. [`u64::MAX`] for an object that is not a
    /// file's. Stored before a truncation takes pages away and read under the
    /// pages lock by [`Vmo::commit_within`], which is what keeps a fault from
    /// committing a page the truncation has already passed.
    bound: AtomicU64,
    /// The address spaces that name this object, each with the id it names
    /// it by. Taken after a space's lock and before `pages`, never around
    /// either.
    mappers: SpinLock<Vec<Mapper>>,
    /// What rule (b) and (d) of `docs/microkernel/K17.md` remember: a leaf lock,
    /// taken with nothing else needed and nothing taken under it.
    levels: SpinLock<Levels>,
    /// How many shared mappings may write the file this object holds: made
    /// from a file open for writing, and not after a seal refused writes.
    /// What a write seal is refused for, as Linux's `i_mmap_writable`. Raised
    /// under a space's lock before a mapping's id enters its tables, lowered
    /// under it when the id leaves.
    shared_may_write: AtomicU64,
    /// How many regions by handle name this object with a ceiling that holds
    /// `WRITE`, a fork's copies included: what a seal refuses
    /// ([`Vmo::writably_mapped`] counts file mappings alone). Changed only
    /// under `pages`, so a seal and a map cannot pass each other; it falls in
    /// phase three of an unmap, after that unmap's shootdown (K14.2).
    writable_regions: AtomicU64,
    /// The digest [`Vmo::seal`] computed, once it has. Sealed and `None` is a
    /// hash under way, which nothing can run from yet.
    digest: SpinLock<Option<[u8; 32]>>,
    /// Whether a shared mapping that may write has been made since the file's
    /// owner last asked ([`Vmo::take_mapped_writes`]): its writes mark no page
    /// dirty, so the owner writes back every page it holds instead.
    mapped_written: AtomicBool,
    /// What makes an absent page present before a fault commits it: the page
    /// cache's [`Filler`] in ring 0, or a pager in user space
    /// (`docs/microkernel/K3.md` §2.1); `None` for every other object, whose
    /// absent pages are zeros.
    source: Option<Source>,
    /// Shared with a device that does not snoop the caches: every mapping
    /// bypasses them, and the kernel copies nothing in or out through its own
    /// cached view. Set once, by [`Vmo::make_coherent`], and never cleared.
    coherent: AtomicBool,
    /// Mapped write-combining by every user mapping, while the direct map
    /// keeps its frames write-back (K6, `L.user.132`, `L.user.133`). Set
    /// once, by [`Vmo::make_combining`], and never cleared.
    combining: AtomicBool,
    /// Read or written by a kernel core through the direct map for as long
    /// as it lives -- a block or net ring, an audio buffer, a display
    /// card's buffer -- so never write-combining. Set once, by
    /// [`Vmo::take_kernel_view`], and never cleared.
    kernel_view: AtomicBool,
    /// The kernel object it is, charged to the job that made it for as long
    /// as it exists (`object::quota`). Nothing for a file's page cache, which
    /// is the file's; its pages are charged as memory all the same.
    #[cfg_attr(
        not(ferrix_personality = "user"),
        expect(
            dead_code,
            reason = "AUDIT: held for its drop, which uncharges the job"
        )
    )]
    charge: Charge,
}

/// Where an object's absent pages come from (`docs/microkernel/K3.md` §2.1):
/// one field, so that a fault asks one place whichever side serves it.
#[derive(Debug, Clone)]
pub(crate) enum Source {
    /// In ring 0: the page cache's fill, run in the faulting thread, as it
    /// always was.
    Kernel(Arc<dyn Filler>),
    /// A pager in user space, over its port (`object::pager`).
    Pager(Arc<PagerLink>),
}

/// A present page of a pager-backed object, as dirty tracking sees it
/// (K3.md §2.5). A page with no entry in [`Pages::states`] is Clean.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PageState {
    /// Not present.
    Absent,
    /// Present, unwritten since it was supplied or last cleaned: never mapped
    /// writable.
    Clean,
    /// Written since its last write-back began.
    Dirty,
    /// Its write-back has begun and not ended, and nothing wrote it since.
    AwaitingClean,
}

/// Why a supply moved nothing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SupplyError {
    /// A page of the aux range is absent, or held in place.
    BadAux,
    /// The range is past either object's end, or longer than
    /// [`SUPPLY_MAX_PAGES`].
    Range,
    /// No memory to list the pages.
    NoMemory,
}

/// The most pages one supply moves: bounds the list it makes and the pages
/// lock's holds (`MEMORY-AND-TIMING.md`).
pub(crate) const SUPPLY_MAX_PAGES: u64 = 256;

/// How an address space maps an object.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Sharing {
    /// Private: copy-on-write across `fork`, which gives the child an object
    /// of its own. Such an object has exactly one mapper, ever.
    Private,
    /// Shared: every mapper sees every write.
    Shared,
}

/// One address space's name for an object.
#[derive(Debug)]
struct Mapper {
    /// Whether the space maps it privately or shared.
    sharing: Sharing,
    /// The space. Weak, so that an object does not keep alive the spaces that
    /// map it — they keep it alive, through their object tables.
    space: Weak<AddressSpace>,
    /// The id the space's regions name the object by.
    object: u64,
    /// What the name holds of the heap, charged to the job that mapped the
    /// object ([`MAPPER_HEAP`], certification finding F-37).
    _charge: ferrix_kmem::Charge,
}

/// The heap one id a space names an object by holds, at its largest: its
/// entry in this list, whose room [`compact`] keeps within four times what
/// it lists, and its entries in the space's tables of objects and of files,
/// B-tree nodes being at least half full. A shared mapping of a file makes
/// no object for the object limit to count, so this is what bounds one.
const MAPPER_HEAP: usize = 4 * size_of::<Mapper>()
    + 2 * size_of::<View>()
    + 2 * size_of::<(u64, Arc<Vmo>)>()
    + 2 * size_of::<(u64, crate::user::space::FileMapping)>();

/// Give a mapper list back most of its room once it lists under a quarter
/// of it, so that an object mapped a million times and unmapped does not
/// keep the room for a million: the charges went with the mappers. Kept as
/// it is when there is no memory for the smaller list.
fn compact(mappers: &mut Vec<Mapper>) {
    let (len, room) = (mappers.len(), mappers.capacity());
    if room <= 16 || len >= room / 4 {
        return;
    }
    let Ok(mut smaller) = crate::fallible::try_with_capacity(len.saturating_mul(2).max(4)) else {
        return;
    };
    // NOALLOC: the room for every mapper was had just above, so nothing
    // here can fail part-way and drop the mappers not yet moved.
    smaller.append(mappers);
    *mappers = smaller;
}

/// The most pages a seal takes: 64 MiB, so that the call has a stated bound
/// (`docs/microkernel/K14.md` §2, MEMORY-AND-TIMING). An image over it fails
/// its build, not silently here.
pub(crate) const SEAL_MAX_PAGES: u64 = 16_384;

// CHECKS-ONLY: object/sealing_check.rs
/// The preempt count the last seal's hash ran under, for the boot check.
#[doc(hidden)]
pub static SEAL_PREEMPT_COUNT: AtomicU32 = AtomicU32::new(u32::MAX);

/// Why [`Vmo::seal`] refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SealRefusal {
    /// Pager-backed, a file's, physical, coherent, combining or holding a
    /// kernel view: its bytes can change under the kernel.
    Kind,
    /// Past [`SEAL_MAX_PAGES`].
    TooLong,
    /// Sealed already, or being.
    Already,
    /// Writably mapped, or held.
    Busy,
    /// A frame is shared with a fork.
    Shared,
    /// No frame to commit.
    NoMemory,
}

/// A VMO's pages lock: the spin lock, and in check builds the count of
/// pages locks each processor holds, which may be one, or two only when a
/// shadow's change takes its file's ([`Vmo::with_frames_nested`],
/// `docs/RSS-COUNTS.md` §4): a shadow's pages lock, then its file's, never
/// a file's then a shadow's, never two otherwise.
#[derive(Debug)]
struct PagesLock(SpinLock<Pages>);

/// Pages locks each processor holds, check builds only.
#[cfg(ferrix_checks = "on")]
static PAGES_HELD: [AtomicU32; ferrix_sched::MAX_CPUS] =
    [const { AtomicU32::new(0) }; ferrix_sched::MAX_CPUS];

/// This processor's count, once processors are known.
#[cfg(ferrix_checks = "on")]
fn pages_held() -> Option<&'static AtomicU32> {
    smp::this_cpu().and_then(|cpu| PAGES_HELD.get(cpu.logical))
}

impl PagesLock {
    /// Around `pages`.
    const fn new(pages: Pages) -> PagesLock {
        PagesLock(SpinLock::new(pages))
    }

    /// Take it, holding no other pages lock.
    #[track_caller]
    fn lock(&self) -> PagesGuard<impl core::ops::DerefMut<Target = Pages> + '_> {
        self.take(false)
    }

    /// Take it inside a shadow's, as [`Vmo::with_frames_nested`] alone does.
    #[track_caller]
    fn lock_nested(&self) -> PagesGuard<impl core::ops::DerefMut<Target = Pages> + '_> {
        self.take(true)
    }

    /// Take it, and count it held; `nested` says one other may be.
    #[track_caller]
    fn take(&self, _nested: bool) -> PagesGuard<impl core::ops::DerefMut<Target = Pages> + '_> {
        let guard = self.0.lock();
        #[cfg(ferrix_checks = "on")]
        if let Some(held) = pages_held() {
            let before = held.fetch_add(1, Ordering::Relaxed);
            if before != u32::from(_nested) {
                crate::panic::fatal!(
                    crate::panic::catalog::RSS_COUNT_BROKEN,
                    "kept resident counts: a VMO's pages lock was taken with {before} others held (nested: {_nested})"
                );
            }
        }
        PagesGuard { guard }
    }

    /// With nobody else able to reach it.
    fn get_mut(&mut self) -> &mut Pages {
        self.0.get_mut()
    }
}

/// A held [`PagesLock`]: the spin lock's guard, `G`, which lets it go after
/// this is counted out.
struct PagesGuard<G: core::ops::DerefMut<Target = Pages>> {
    /// The spin lock's guard.
    guard: G,
}

impl<G: core::ops::DerefMut<Target = Pages>> core::ops::Deref for PagesGuard<G> {
    type Target = Pages;

    fn deref(&self) -> &Pages {
        &self.guard
    }
}

impl<G: core::ops::DerefMut<Target = Pages>> core::ops::DerefMut for PagesGuard<G> {
    fn deref_mut(&mut self) -> &mut Pages {
        &mut self.guard
    }
}

impl<G: core::ops::DerefMut<Target = Pages>> Drop for PagesGuard<G> {
    /// Settle a cache object's share of `/proc/meminfo`'s counts while the
    /// lock is still held (`L.user.239`): every change of its pages and their
    /// states was made under this guard.
    fn drop(&mut self) {
        let pages = &mut *self.guard;
        if let Some(share) = pages.share.as_mut() {
            share.settle(pages.frames.len() as u64, pages.states.len() as u64);
        }
        // Counted out while still held, on the processor that counted it in.
        #[cfg(ferrix_checks = "on")]
        if let Some(held) = pages_held() {
            let _ = held.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

/// A VMO's pages, under one lock: a shadow's, then its file's, is the only
/// pair of these locks ever held together, never a file's then a shadow's
/// ([`PagesLock`]).
#[derive(Debug, Default)]
struct Pages {
    /// Page index to the frame holding it, and every space's view of the
    /// object (`user::rss`). Absent means not yet committed.
    frames: Frames,
    /// Page index to how many [`Held`] guards hold it. Absent means none.
    held: BTreeMap<u64, u32>,
    /// A pager-backed object's Dirty and awaiting-clean pages; every other
    /// present page is Clean. Empty for any other object.
    states: BTreeMap<u64, PageState>,
    /// Frozen by [`Vmo::seal`]: every path that changes a page or the page
    /// set tests this under this lock (`docs/microkernel/K14.md` §2.1). Each
    // SEAL: read
    /// `pages.lock()` in this file carries a tag saying which path it is, and
    /// `check-vmo-seal-tags.py` fails on one that carries none.
    sealed: bool,
    /// A cache object's share of `/proc/meminfo`'s counts: set by
    /// [`Vmo::new_filled`] alone, so on exactly the objects the cache lists,
    /// and settled as this lock is let go ([`PagesGuard`]'s drop).
    share: Option<crate::user::cache::Share>,
    /// Which pages were ever placed, on the one kind of object whose owner may give
    /// pages back ([`Vmo::record_placed`]); absent on every other.
    #[cfg(all(ferrix_personality = "user", not(ferrix_kernel_memory = "retyped")))]
    ever_placed: Option<EverPlaced>,
}

/// A bit a page: whether a window space was ever given that page of an object. Set in
/// the hold of the pages lock that finds the frame ([`Vmo::commit_placed`]) and never
/// cleared while the frame stays: a window keeps no reverse mapping, so nothing says
/// when its last leaf of a page went.
#[cfg(all(ferrix_personality = "user", not(ferrix_kernel_memory = "retyped")))]
#[derive(Debug)]
struct EverPlaced {
    bits: Vec<u64>,
    /// The bits' heap, charged to the job that asked for them.
    _charge: ferrix_kmem::Charge,
}

#[cfg(all(ferrix_personality = "user", not(ferrix_kernel_memory = "retyped")))]
impl EverPlaced {
    fn note(&mut self, index: u64) {
        let word = usize::try_from(index / 64).ok();
        if let Some(word) = word.and_then(|at| self.bits.get_mut(at)) {
            *word |= 1 << (index % 64);
        }
    }

    /// A page past the bits counts as placed.
    fn has(&self, index: u64) -> bool {
        usize::try_from(index / 64)
            .ok()
            .and_then(|at| self.bits.get(at))
            .is_none_or(|word| word & (1 << (index % 64)) != 0)
    }
}

// A bit a page of [`Vmo::give_back_unplaced`]'s mask, and room for each on its stack.
const _: () = assert!(
    CHUNK >= u32::BITS as usize,
    "a mask names more pages than a chunk holds"
);

/// Frames phase one took out of an object's list, whose translations are still
/// to be invalidated.
///
/// Given to [`Vmo::retire`], by the object that made it, to finish. Dropped
/// without that, its frames are never released: a leak, and deliberately not
/// the other failure, a frame freed under a live translation.
///
/// A list rather than a map, with its room had before the first frame is
/// taken out ([`Retired::with_room`]): a frame out of an object's list and
/// not yet in this one would be lost, so recording one never allocates
/// (finding F-23).
#[derive(Debug)]
#[must_use = "the frames stay out of the allocator, and mapped, until the retirement is finished"]
pub(crate) struct Retired {
    /// Each page index taken, with the frame that held it, lowest index
    /// first.
    frames: Vec<(u64, Frame)>,
    /// Whether the frames are released once invalidated. Not for a move, whose
    /// frames live on in another object.
    release: bool,
}

impl Retired {
    /// Nothing retired yet, with room for `pages` frames.
    fn with_room(pages: usize) -> Result<Retired, AllocError> {
        Ok(Retired {
            frames: crate::fallible::try_with_capacity(pages)?,
            release: true,
        })
    }

    /// Whether another frame can be recorded without allocating.
    fn has_room(&self) -> bool {
        self.frames.len() < self.frames.capacity()
    }

    /// Record page `index`'s frame, taken out of its object, which must be
    /// above every index recorded so far. The caller made sure of the room
    /// with [`Retired::has_room`] before it took the frame out.
    fn record(&mut self, index: u64, frame: Frame) {
        // NOALLOC: every caller checks `has_room` before it takes the frame
        // out of its object's list.
        self.frames.push((index, frame));
    }

    /// Whether nothing was taken out.
    pub(crate) fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// The frame page `index` held, if it was taken out.
    pub(crate) fn frame(&self, index: u64) -> Option<Frame> {
        let at = self
            .frames
            .binary_search_by_key(&index, |&(index, _)| index)
            .ok()?;
        self.frames.get(at).map(|&(_, frame)| frame)
    }
}

/// Runs of pages phase two is told about at most, per retirement: past this,
/// the last run is stretched over the rest.
const RUNS: usize = 32;

/// The pages `frames` names, lowest first, as runs of `(first, count)` in
/// `out`; how many runs were written.
///
/// With more runs than `out` holds, the last one is stretched to cover the
/// rest, gaps and all. That asks phase two to forget pages the retirement did
/// not take, which is safe -- a translation forgotten is faulted back in --
/// and needs no memory.
fn runs_of(frames: &[(u64, Frame)], out: &mut [(u64, u64)]) -> usize {
    let mut used: usize = 0;
    let room = out.len();
    for &(index, _) in frames {
        let full = used == room;
        let last = used.checked_sub(1).and_then(|at| out.get_mut(at));
        match last {
            Some((first, count)) if first.saturating_add(*count) == index || full => {
                *count = index.saturating_add(1).saturating_sub(*first);
            }
            _ => {
                if let Some(slot) = out.get_mut(used) {
                    *slot = (index, 1);
                    used += 1;
                }
            }
        }
    }
    used
}

/// Frames a retirement that could not have its list takes out of an object
/// at a time, from the stack: [`Vmo::decommit_range`] when memory has run
/// out.
const CHUNK: usize = 32;

/// [`CHUNK`] for a reclaim's take, which stands below whatever allocation the
/// heap refused: a fourth of the list, and of the runs, on the stack.
const CLEAN_CHUNK: usize = 8;

/// The address space phase one ran under the lock of, which phase two must
/// therefore not visit.
#[derive(Debug)]
pub(crate) struct Own<'a> {
    /// The space.
    pub(crate) space: &'a AddressSpace,
    /// Its own shootdown, still to run: the processors it read after taking
    /// its translations down, and the pages, which it has counted pending.
    /// `None` when its shootdown has already returned.
    pub(crate) shootdown: Option<(CpuSet, TlbPages)>,
}

/// Which levels have written and mapped a VMO, kept for its life: fail-closed, so a
/// handle closed lifts nothing (`docs/microkernel/K17.md`).
#[derive(Debug)]
struct Levels {
    /// The lowest level that has held a write right, its creator's at first; the
    /// top for an object nothing wrote through a handle.
    lowest_writer: u8,
    /// The highest level that has mapped it.
    highest_mapper: u8,
    /// The level of the job that serves it as its pager, if any.
    pager: Option<u8>,
    /// The one level allowed to map it above a lower writer.
    declared: Option<u8>,
}

impl Levels {
    /// Nothing yet.
    const fn new() -> Levels {
        Levels {
            lowest_writer: ferrix_native_abi::types::JOB_LEVEL_TOP,
            highest_mapper: 0,
            pager: None,
            declared: None,
        }
    }
}

impl Vmo {
    /// Made by a job at `level`, which holds a write right to it from now on.
    pub fn set_creator_level(&self, level: u8) {
        self.levels.lock().lowest_writer = level;
    }

    /// Served by a pager in a job at `level`.
    pub fn set_pager_level(&self, level: u8) {
        self.levels.lock().pager = Some(level);
    }

    /// May a write right land at `level`? Lowers the mark if so (rule b). O(1).
    pub(crate) fn may_write_from(&self, level: u8) -> bool {
        let mut levels = self.levels.lock();
        let above = levels.highest_mapper > level && levels.declared != Some(levels.highest_mapper);
        if above {
            return false;
        }
        levels.lowest_writer = levels.lowest_writer.min(level);
        true
    }

    /// May it be mapped at `level`? Raises the mark if so (rules b and d): never
    /// over a lower pager, whatever is declared, and over a lower writer only for
    /// the level declared.
    pub fn may_map_at(&self, level: u8) -> bool {
        let mut levels = self.levels.lock();
        if levels.pager.is_some_and(|pager| pager < level)
            || (levels.lowest_writer < level && levels.declared != Some(level))
        {
            return false;
        }
        levels.highest_mapper = levels.highest_mapper.max(level);
        true
    }

    /// The highest level that has mapped it.
    pub fn highest_mapper(&self) -> u8 {
        self.levels.lock().highest_mapper
    }

    /// Declare it for `level`: once, with no pager (`job_declare_buffer`). Whether it
    /// was: not one declared before, served by a pager, or already mapped above `level`.
    pub fn declare_for(&self, level: u8) -> bool {
        let mut levels = self.levels.lock();
        if levels.declared.is_some() || levels.pager.is_some() || levels.highest_mapper > level {
            return false;
        }
        levels.declared = Some(level);
        true
    }

    /// An anonymous object of `pages` pages, with nothing committed.
    ///
    /// # Errors
    ///
    /// [`AllocError`] when memory has run out.
    pub fn new_anonymous(pages: u64) -> Result<Arc<Vmo>, AllocError> {
        // An object the running task's program made, which its job's
        // object limit counts.
        let charge = Charge::running(Resource::Objects, 1).map_err(|_| AllocError)?;
        crate::fallible::try_arc(Vmo::unfilled(pages, None, charge))
    }

    /// An object of `pages` pages holding a file's contents, whose absent
    /// pages `filler` fills before a fault commits them.
    ///
    /// # Errors
    ///
    /// [`AllocError`] when memory has run out.
    pub fn new_filled(pages: u64, filler: Option<Arc<dyn Filler>>) -> Result<Arc<Vmo>, AllocError> {
        let vmo = crate::fallible::try_arc(Vmo::unfilled(
            pages,
            filler.map(Source::Kernel),
            Charge::none(Resource::Objects),
        ))?;
        // Before it is listed, holding no page yet: the source's dirty count
        // now, so that one dirty already is counted (ledger 8919 M3a).
        let share =
            vmo.filler()
                .map_or(crate::user::cache::Share::new(false, false, 0), |filler| {
                    crate::user::cache::Share::new(true, filler.reclaimable(), filler.dirty_pages())
                });
        // SEAL: read, an object made here: its share, no page
        vmo.pages.lock().share = Some(share);
        crate::user::cache::register(&vmo)?;
        Ok(vmo)
    }

    /// The source's count of pages written and not written back moved: read
    /// it again into the object's share of `/proc/meminfo`'s counts, which
    /// the release of the lock settles ([`Filler::dirty_pages`]). Called by
    /// the source after the change, holding none of its spin locks; two
    /// that race leave the later reading, so the share is exact once the
    /// changes are done.
    pub fn dirty_changed(&self) {
        let Some(filler) = self.filler() else {
            return;
        };
        // SEAL: read, a count moved, no page
        let mut pages = self.pages.lock();
        if let Some(share) = pages.share.as_mut() {
            share.read_fs(filler.dirty_pages());
        }
    }

    /// A pager-backed object of `pages` pages (`pager_create_vmo`): its
    /// absent pages are `link`'s pager's, never zeros. One object charged to
    /// the running task's job, as any VMO; its pages to whoever pays for each.
    /// Not registered for reclaim: until the page cache's move (K3b) its
    /// pages leave only by the pager's `PAGER_OP_DECOMMIT`.
    ///
    /// # Errors
    ///
    /// [`AllocError`] at the job's object limit or with no memory.
    pub fn new_paged(pages: u64, link: Arc<PagerLink>) -> Result<Arc<Vmo>, AllocError> {
        let charge = Charge::running(Resource::Objects, 1).map_err(|_| AllocError)?;
        crate::fallible::try_arc(Vmo::unfilled(pages, Some(Source::Pager(link)), charge))
    }

    /// The pager its absent pages come from, if it is pager-backed.
    pub fn pager(&self) -> Option<&Arc<PagerLink>> {
        match &self.source {
            Some(Source::Pager(link)) => Some(link),
            _ => None,
        }
    }

    /// Mark it placed, for good: `false`, for an object that cannot be (ledger 6411, W2).
    #[cfg(ferrix_personality = "user")]
    pub(crate) fn mark_placed(&self) -> bool {
        if self.is_pager_backed() {
            return false;
        }
        self.placed.store(true, Ordering::Release);
        true
    }
    /// Whether a page of it may be in a window space.
    #[cfg(ferrix_personality = "user")]
    pub(crate) fn is_placed(&self) -> bool {
        self.placed.load(Ordering::Acquire)
    }

    /// Keep, from here on, which pages are ever placed, so that the others can go back
    /// ([`Vmo::give_back_unplaced`]). `false` with nothing kept: once a page may have been
    /// placed, on an object that is not plain memory, and with no heap for a bit a page.
    #[cfg(all(ferrix_personality = "user", not(ferrix_kernel_memory = "retyped")))]
    pub fn record_placed(&self) -> bool {
        let Ok(words) = usize::try_from(self.len_pages().div_ceil(64)) else {
            return false;
        };
        let Ok(charge) = ferrix_kmem::Charge::bytes(words.saturating_mul(size_of::<u64>())) else {
            return false;
        };
        let Ok(bits) = crate::fallible::try_filled(0_u64, words) else {
            return false;
        };
        let plain = self.source.is_none() && !self.is_coherent() && !self.is_combining();
        // SEAL: read
        let mut pages = self.pages.lock();
        // Under this lock: a place marks the object before it takes the lock for a page.
        if !plain || self.is_placed() || pages.sealed || pages.ever_placed.is_some() {
            return false;
        }
        pages.ever_placed = Some(EverPlaced {
            bits,
            _charge: charge,
        });
        true
    }

    /// Give back the frames of those pages `mask` names from `first` on, bit `n` for page
    /// `first + n`, that were never placed: the answer's first word has a bit for each that
    /// holds no frame now, its second one for each that was placed once and so stays for
    /// good. A page in neither is held for a device or a server, and may go later.
    ///
    /// Nothing at all goes from an object that keeps no such record, or that anything but
    /// `owner` maps: its pages are not `owner`'s alone to empty. The frames go in the three
    /// phases every retirement does, so none is free while a processor can reach it, and
    /// with no heap, for this is asked when memory is short.
    ///
    /// Must not be called holding a spin lock.
    #[cfg(all(ferrix_personality = "user", not(ferrix_kernel_memory = "retyped")))]
    pub fn give_back_unplaced(
        &self,
        owner: &AddressSpace,
        first: u64,
        mask: u32,
    ) -> Option<(u32, u32)> {
        let named = u64::from(u32::BITS - mask.leading_zeros());
        let end = first.checked_add(named)?;
        if end > self.len_pages() {
            return None;
        }
        let plain = !self.is_coherent()
            && !self.is_combining()
            && !self.kernel_view.load(Ordering::Acquire);
        let owners = self
            .mappers
            .lock()
            .iter()
            .filter(|mapper| mapper.space.strong_count() > 0)
            .all(|mapper| core::ptr::eq(mapper.space.as_ptr(), owner));
        if !plain || !owners {
            return None;
        }
        let mut chunk = [(0, 0); CHUNK];
        let mut taken = 0;
        let (mut absent, mut fixed) = (0_u32, 0_u32);
        {
            // SEAL: refused
            let mut pages = self.pages.lock();
            if pages.sealed || pages.ever_placed.is_none() {
                return None;
            }
            for (bit, index) in (first..end).enumerate() {
                if mask & (1 << bit) == 0 {
                    continue;
                }
                if pages
                    .ever_placed
                    .as_ref()
                    .is_none_or(|kept| kept.has(index))
                {
                    fixed |= 1 << bit;
                    continue;
                }
                if pages.held.contains_key(&index) {
                    continue;
                }
                absent |= 1 << bit;
                if let Some(frame) = pages.frames.remove(index)
                    && let Some(slot) = chunk.get_mut(taken)
                {
                    *slot = (index, frame);
                    taken += 1;
                }
            }
        }
        let frames = chunk.get(..taken).unwrap_or(&[]);
        let mut runs = [(0, 0); RUNS];
        let count = runs_of(frames, &mut runs);
        self.retire_runs(frames, true, runs.get(..count).unwrap_or(&[]), None, false);
        Some((absent, fixed))
    }

    /// Whether its absent pages are a pager's.
    pub fn is_pager_backed(&self) -> bool {
        self.pager().is_some()
    }

    /// The page cache's fill, if it is a file's on a disk.
    fn filler(&self) -> Option<&Arc<dyn Filler>> {
        match &self.source {
            Some(Source::Kernel(filler)) => Some(filler),
            _ => None,
        }
    }

    /// Whether this is plain anonymous memory: not a file's object, whose
    /// pages are the file's, on a disk or in memory. What a chardev driver
    /// may hand a program as a dmabuf (`interfaces::chardev::dmabuf`; the
    /// certification consultant's ledger 316, (2)). The same test as
    /// [`Vmo::commit_run`]'s.
    pub fn is_anonymous(&self) -> bool {
        self.source.is_none() && self.bound.load(Ordering::SeqCst) == u64::MAX
    }

    /// Whether this is the object of a file on a disk.
    pub(crate) fn is_disk_file(&self) -> bool {
        self.filler().is_some()
    }

    /// Whether reclaim may drop this object's pages: its source can read them
    /// again. A page a shared mapping wrote is Dirty in the object, and
    /// [`Vmo::take_clean_range`] leaves it (K3b, `docs/microkernel/K3b.md`).
    pub(crate) fn reclaimable(&self) -> bool {
        self.filler().is_some_and(|filler| filler.reclaimable())
    }

    /// Whether this object keeps K3's per-page state: a pager's, and a disk
    /// file's (K3b). A Clean page of one is installed read-only by every mapping,
    /// so a write through one faults and is seen.
    pub fn tracks_dirty(&self) -> bool {
        self.source.is_some()
    }

    /// Give back those of `picked` (page indices, lowest first) the source
    /// still holds clean, as [`Filler::reclaim_clean`] says, each run of them
    /// by [`Vmo::decommit_clean_range`] while the source holds them still.
    /// How many pages went; none for an object that is not
    /// [`Vmo::reclaimable`] now.
    ///
    /// A shared mapping can be made after the source's answer, fault a picked
    /// page in and write it; so the take itself looks at each page, under the
    /// pages lock ([`Vmo::take_clean_range`]), and leaves one that was written.
    ///
    /// Must be called with no spin lock held, as [`Vmo::decommit_range`] must.
    pub(crate) fn reclaim_clean(&self, picked: &mut [u64]) -> u64 {
        if !self.reclaimable() {
            return 0;
        }
        let Some(filler) = self.filler() else {
            return 0;
        };
        filler.reclaim_clean(picked, &mut |clean| {
            // Between the source's answer and the take: where stage 12's
            // check makes and writes a shared mapping (`reclaim_hook`).
            run_reclaim_hook(self);
            let mut stolen = 0_u64;
            let mut runs = clean.iter().copied().peekable();
            while let Some(first) = runs.next() {
                let mut length = 1;
                while runs.next_if_eq(&(first + length)).is_some() {
                    length += 1;
                }
                stolen += self.decommit_clean_range(first, length) as u64;
            }
            stolen
        })
    }

    /// Note, in `out`, the index of each committed page from `from` whose
    /// frame `pick` accepts and that is not held, until `out` is full or
    /// [`CHUNK`]-many pages were looked at; `pick` sees each page looked at.
    /// How many are noted, and the index to go on from, or `None` at the end
    /// of the object.
    pub(crate) fn pick_pages(
        &self,
        from: u64,
        out: &mut [u64],
        pick: &mut dyn FnMut(Frame) -> bool,
    ) -> (usize, Option<u64>) {
        let mut noted = 0;
        // SEAL: read
        let state = self.pages.lock();
        for (looked, (&index, &frame)) in state.frames.range(from..).enumerate() {
            if noted >= out.len() || looked >= CHUNK {
                return (noted, Some(index));
            }
            if !state.held.contains_key(&index)
                && pick(frame)
                && let Some(slot) = out.get_mut(noted)
            {
                *slot = index;
                noted += 1;
            }
        }
        (noted, None)
    }

    /// Call `visit` with the frame of each committed page.
    pub(crate) fn for_each_page(&self, visit: &mut dyn FnMut(Frame)) {
        // SEAL: read
        for &frame in self.pages.lock().frames.values() {
            visit(frame);
        }
    }

    /// The object [`Vmo::new_filled`] allocates.
    fn unfilled(pages: u64, source: Option<Source>, charge: Charge) -> Vmo {
        Vmo {
            #[cfg(ferrix_personality = "user")]
            placed: AtomicBool::new(false),
            pages: PagesLock::new(Pages::default()),
            writable_regions: AtomicU64::new(0),
            digest: SpinLock::new(None),
            len: AtomicU64::new(pages),
            bound: AtomicU64::new(u64::MAX),
            mappers: SpinLock::new(Vec::new()),
            levels: SpinLock::new(Levels::new()),
            shared_may_write: AtomicU64::new(0),
            mapped_written: AtomicBool::new(false),
            source,
            coherent: AtomicBool::new(false),
            combining: AtomicBool::new(false),
            kernel_view: AtomicBool::new(false),
            charge,
        }
    }

    /// Fill page `index` from the file before a fault commits it, if this
    /// object is a file's on a disk. Must be called with no lock held.
    ///
    /// # Errors
    ///
    /// As [`Filler::fill`].
    pub(crate) fn fill_for_fault(&self, index: u64) -> Result<(), ferrix_errno::Errno> {
        match self.filler() {
            Some(filler) => filler.fill(self, index),
            None => Ok(()),
        }
    }

    /// [`Vmo::fill_for_fault`] for page `index` alone, with no read-ahead
    /// ([`Filler::fill_one`]). Must be called with no lock held.
    ///
    /// # Errors
    ///
    /// As [`Filler::fill_one`].
    pub(crate) fn fill_one_page(&self, index: u64) -> Result<(), ferrix_errno::Errno> {
        match self.filler() {
            Some(filler) => filler.fill_one(self, index),
            None => Ok(()),
        }
    }

    /// Whether the object's mappings bypass the caches.
    pub fn is_coherent(&self) -> bool {
        self.coherent.load(Ordering::Acquire)
    }

    /// Make every mapping of this object from now on bypass the caches, for
    /// a device that does not snoop them (`vmo_pin`'s `PIN_COHERENT`).
    ///
    /// Refused, answering `false`, while any address space maps it: its
    /// translations are cached ones, and a page reached both ways is a page
    /// whose dirty lines may land on what the device wrote. Taken under the
    /// mappers' lock, so a mapping attached after this sees the flag, since
    /// every mapping attaches before a fault can reach it.
    pub fn make_coherent(&self) -> bool {
        // Under the lock a seal's freeze also holds: one of the two wins.
        let mappers = self.mappers.lock();
        if !mappers.is_empty() || self.is_sealed() {
            return false;
        }
        self.coherent.store(true, Ordering::Release);
        true
    }

    /// Whether every user mapping of the object is write-combining.
    pub fn is_combining(&self) -> bool {
        self.combining.load(Ordering::Acquire)
    }

    /// Make every user mapping of this object from now on write-combining,
    /// for a chardev driver's answer to a program's mmap (K6; the
    /// consultant's K6 (1)-(2), ledger 2352). Answers whether it is so.
    ///
    /// Refused, answering `false`: on a machine where a user mapping of
    /// memory may not be write-combining (`arch::user_combining`, x86-64 with
    /// `CLFLUSH` alone, every processor's PAT programmed); for an object that
    /// is not plain anonymous memory, or is coherent; and while any address
    /// space maps it, since its translations would be write-back ones and a
    /// page reached both ways is the alias the SDM forbids (Vol. 3A
    /// §11.12.4). The frames stay write-back in the direct map, as i915 keeps
    /// an LLC part's: the flag is set under the mappers' lock, and then every
    /// page committed so far has its lines flushed under the pages' lock,
    /// as every page committed after it is ([`Vmo::commit`],
    /// [`Vmo::commit_run`]). So no write-back line of the object the kernel
    /// wrote is left to be evicted over what a write-combining store put in
    /// memory, and nothing reads the object through the direct map again
    /// (`vmo_read` and `vmo_write` refuse it, as a coherent one).
    #[cfg(not(all(ferrix_personality = "user", ferrix_load_built = "none")))]
    pub fn make_combining(&self) -> bool {
        if !crate::arch::user_combining()
            || !crate::object::io_mapping::combining_ready()
            || !self.is_anonymous()
            || self.is_coherent()
        {
            return false;
        }
        {
            let mappers = self.mappers.lock();
            // Under the lock a seal's freeze also holds: one of the two wins.
            if !mappers.is_empty() || self.kernel_view.load(Ordering::Acquire) || self.is_sealed() {
                return false;
            }
            self.combining.store(true, Ordering::Release);
        }
        // SEAL: read
        let pages = self.pages.lock();
        for &frame in pages.frames.values() {
            flush_frame(frame);
        }
        true
    }

    /// Whether a kernel core reads or writes the object through the direct
    /// map ([`Vmo::take_kernel_view`]).
    pub(crate) fn has_kernel_view(&self) -> bool {
        self.kernel_view.load(Ordering::Acquire)
    }

    /// Mark the object as one a kernel core reads or writes through the direct
    /// map for as long as it lives, so that it is never made write-combining:
    /// what a block or net ring's take-up, an audio buffer and a display
    /// card's buffer ask before they reach its frames (`L.user.133`).
    /// Answers `false`, marking nothing, for an object already
    /// write-combining, which the core then refuses. Under the mappers'
    /// lock, as [`Vmo::make_combining`]'s test, so that one of the two wins.
    pub fn take_kernel_view(&self) -> bool {
        // Under the lock a seal's freeze also holds: one of the two wins.
        let _mappers = self.mappers.lock();
        if self.is_combining() || self.is_sealed() {
            return false;
        }
        self.kernel_view.store(true, Ordering::Release);
        true
    }

    /// Flush the `count` frames from `first` on, just zeroed, if the object
    /// is write-combining: under the pages' lock, which `make_combining`
    /// takes after setting the flag (`L.user.133`).
    fn flush_if_combining(&self, first: Frame, count: u64) {
        if self.is_combining() {
            for frame in first..first + count {
                flush_frame(frame);
            }
        }
    }

    /// The object's size in pages.
    pub fn len_pages(&self) -> u64 {
        self.len.load(Ordering::Relaxed)
    }

    /// The object's size in bytes.
    pub fn len_bytes(&self) -> u64 {
        self.len_pages() * PAGE_SIZE
    }

    /// How many pages currently hold a frame.
    ///
    /// The difference between this and [`Vmo::len_pages`] is the reservation
    /// that has been promised and not yet paid for, which is what overcommit
    /// means and what the exit criterion measures.
    pub fn committed(&self) -> usize {
        // SEAL: read
        self.pages.lock().frames.len()
    }

    /// The frame holding page `index`, if it has been committed.
    pub fn page(&self, index: u64) -> Option<Frame> {
        // SEAL: read
        self.pages.lock().frames.get(&index).copied()
    }

    /// Run `change` on this object's page set under its pages lock, taken
    /// inside a shadow's: the one place two pages locks are held at once, a
    /// shadow's and then its file's (`docs/RSS-COUNTS.md` §4). What a
    /// shadow's page change does to its file's view (`user::rss`); `change`
    /// takes no lock.
    pub(crate) fn with_frames_nested<R>(&self, change: impl FnOnce(&mut Frames) -> R) -> R {
        // SEAL: read, a view's mask, not a page
        let mut pages = self.pages.lock_nested();
        change(&mut pages.frames)
    }

    /// [`Vmo::with_frames_nested`] holding no other pages lock: a shadow's
    /// drop, which reaches its file's view with its own pages unlocked.
    pub(crate) fn with_frames<R>(&self, change: impl FnOnce(&mut Frames) -> R) -> R {
        // SEAL: read, a view's mask, not a page
        let mut pages = self.pages.lock();
        change(&mut pages.frames)
    }

    /// Raise (`raise`) or lower view `key`'s cover over pages `first..end`,
    /// and its count by the committed pages there not masked: at most
    /// [`COUNT_CHUNK`] committed pages a hold of the pages lock, the cover
    /// changed over them in the same hold, so that every hold leaves the
    /// count exact (`user::rss`). Called under the space's lock, which is
    /// what keeps two changes of one view apart.
    ///
    /// # Errors
    ///
    /// [`ferrix_vma::CoverError`] from the first hold, with nothing changed:
    /// no memory for the view or its room, or a lower of what is not
    /// covered. A later hold refuses nothing, its room had in the first.
    pub(crate) fn cover(
        &self,
        key: &ViewKey,
        first: u64,
        end: u64,
        raise: bool,
    ) -> Result<(), ferrix_vma::CoverError> {
        let mut from = first;
        let mut opening = true;
        loop {
            // SEAL: read, a view's cover, not a page
            let step = self
                .pages
                .lock()
                .frames
                .cover_step(key, (from, end), raise, opening);
            match step {
                Ok(Some(next)) => {
                    from = next;
                    opening = false;
                }
                Ok(None) => return Ok(()),
                Err(error) => {
                    #[cfg(ferrix_checks = "on")]
                    if !opening {
                        crate::panic::fatal!(
                            crate::panic::catalog::RSS_COUNT_BROKEN,
                            "kept resident counts: a region's count stopped part-way: {error:?}"
                        );
                    }
                    return Err(error);
                }
            }
        }
    }

    /// Room in view `key` for `changes` lowers of one region's range each,
    /// had before a map change that cannot be refused after it.
    ///
    /// # Errors
    ///
    /// [`AllocError`]; nothing changed.
    pub(crate) fn reserve_lowers(&self, key: &ViewKey, changes: usize) -> Result<(), AllocError> {
        // SEAL: read, a view's room, not a page
        self.pages.lock().frames.reserve_lowers(key, changes)
    }

    /// This object, a file a space maps privately as `key`, viewed with the
    /// pages of `shadow`, that mapping's copies, masked, and `shadow` linked
    /// to that view so that its changes move the mask. Under the space's
    /// lock, under which alone a shadow changes, so the copies cannot move
    /// between the reads.
    ///
    /// # Errors
    ///
    /// [`AllocError`]; nothing the counts read changed.
    pub(crate) fn link_shadow(
        self: &Arc<Self>,
        shadow: &Vmo,
        key: &ViewKey,
    ) -> Result<(), AllocError> {
        // SEAL: read
        let copies: Vec<u64> =
            crate::fallible::try_collect(shadow.pages.lock().frames.keys().copied())?;
        // SEAL: read, a view's mask, not a page
        self.pages.lock().frames.masked_view(key, &copies)?;
        // SEAL: read, the shadow's link, not a page
        shadow.pages.lock().frames.link_to(self, &key.rss, key.id);
        Ok(())
    }

    /// Every view of `rss`'s space gone as the space goes, or with `id` those
    /// of that id, as it leaves the space's tables.
    pub(crate) fn forget_views(&self, rss: &Arc<Rss>, id: Option<u64>) {
        // SEAL: read, the views, not a page
        self.pages.lock().frames.forget(rss, id);
    }

    /// Record that `space` names this object as `object`.
    ///
    /// Called wherever an id goes into an address space's object table, with
    /// that space's lock held — which is the order: a space's lock, then this
    /// list. From here on a page this object takes away is forgotten in that
    /// space before its frame is released. A space that has gone since it was
    /// recorded is pruned whenever the list is next taken.
    ///
    /// # Panics
    ///
    /// If this would give an object backing a private region a second
    /// mapper, or a private mapper to an object already mapped: an invariant
    /// agreed with stage 9's `vmo_map`, and one `mremap`'s move of a private
    /// region's pages relies on to tell nobody else. `fork` gives a child its
    /// own object for every private region, so nothing in the kernel does
    /// this, and a caller that did would be silently wrong about which spaces
    /// see a page. Always on, not a debug assertion, for that reason.
    ///
    /// # Errors
    ///
    /// [`AllocError`] when there is no memory to list the mapper; nothing is
    /// recorded.
    pub(crate) fn attach(
        &self,
        space: Weak<AddressSpace>,
        object: u64,
        sharing: Sharing,
    ) -> Result<(), AllocError> {
        let charge = ferrix_kmem::Charge::bytes(MAPPER_HEAP).map_err(|_| AllocError)?;
        let mut mappers = self.mappers.lock();
        mappers.retain(|mapper| mapper.space.strong_count() > 0);
        compact(&mut mappers);
        let joinable = mappers
            .iter()
            .all(|mapper| mapper.sharing == Sharing::Shared)
            && (sharing == Sharing::Shared || mappers.is_empty());
        if !joinable {
            crate::panic::fatal!(
                crate::panic::catalog::PRIVATE_OBJECT_SHARED,
                "a VMO backing a private region would have more than one mapper"
            );
        }
        crate::fallible::try_push(
            &mut mappers,
            Mapper {
                sharing,
                space,
                object,
                _charge: charge,
            },
        )
    }

    /// Record that the address space at `space` no longer names this object
    /// as `object`.
    ///
    /// Called wherever an id leaves an address space's object table, and for
    /// every object as a space is dropped. Takes the mapper list only, and
    /// compares addresses rather than following one, so a space in the middle
    /// of being dropped can name itself.
    pub(crate) fn detach(&self, space: *const AddressSpace, object: u64) {
        let mut mappers = self.mappers.lock();
        mappers.retain(|mapper| {
            mapper.space.strong_count() > 0
                && !(core::ptr::eq(mapper.space.as_ptr(), space) && mapper.object == object)
        });
        compact(&mut mappers);
    }

    /// How many address spaces name this object, counting a space once per
    /// id it names it by.
    pub fn mapper_count(&self) -> usize {
        self.mappers
            .lock()
            .iter()
            .filter(|mapper| mapper.space.strong_count() > 0)
            .count()
    }

    /// A second object naming every page this one holds, for `fork`.
    ///
    /// The pages are *shared*, not copied: each committed frame gains a
    /// reference and both objects name it. What makes that safe is that the
    /// regions mapping either object are marked copy-on-write at the same
    /// moment, so the first write through either one copies the page and
    /// replaces it in *its own* object, leaving the other's untouched.
    ///
    /// Which is the reason fork clones the object rather than sharing one
    /// `Arc`. Two address spaces holding one `Arc<Vmo>` cannot diverge —
    /// [`Vmo::replace`] would swap the page for *both* of them, and a child's
    /// first write would be visible to its parent, which is precisely what
    /// `MAP_PRIVATE` promises will not happen. Sharing the `Arc` is right for
    /// `MAP_SHARED`, and [`crate::user::space::AddressSpace::fork`] is where
    /// the two cases are told apart.
    ///
    /// A page [`Vmo::hold`] holds is copied into the new object instead:
    /// sharing it would make the next write through either side a
    /// copy-on-write fault, and one that swapped the held frame out of this
    /// object would leave a device writing to a page nobody reads.
    ///
    /// The new object is mapped by nobody yet; the space that takes it
    /// attaches itself.
    ///
    /// # Errors
    ///
    /// [`VmoError::OutOfMemory`] if the allocator refuses a reference on a
    /// page — which means the frame is not allocated or its count would wrap,
    /// both kernel bugs rather than conditions to recover from — or has no
    /// frame to copy a held page into. Nothing is shared when that happens:
    /// the references and copies taken so far are given back, so a failed
    /// fork costs nothing.
    pub fn fork(&self) -> Result<Arc<Vmo>, VmoError> {
        // A second object, the forking program's to pay for, as a page cache
        // object's fork -- a private file mapping's shadow -- is too.
        let charge = Charge::running(Resource::Objects, 1).map_err(|_| VmoError::OutOfMemory)?;
        // SEAL: read
        let pages = self.pages.lock();

        let mut frames = BTreeMap::new();
        // The shared pages' references are taken a batch at a time, in one
        // hold of the allocator's lock each: a resident set of a million pages
        // took a million holds, each masking interrupts (`docs/ROBUSTNESS.md`
        // R5). A held page is copied, alone, as before. The batch is 2 KiB of
        // stack (`mm::SHARE_BATCH`).
        let mut batch = [(0_u64, 0 as Frame); mm::SHARE_BATCH];
        let mut queued = 0;
        let mut complete = true;
        for (&index, &frame) in pages.frames.iter() {
            if pages.held.contains_key(&index) {
                let copied = mm::allocate_user_frame().inspect(|&copy| mm::copy_frame(copy, frame));
                if !copied.is_some_and(|copy| record(&mut frames, index, copy)) {
                    complete = false;
                    break;
                }
                continue;
            }
            let Some(slot) = batch.get_mut(queued) else {
                complete = false;
                break;
            };
            *slot = (index, frame);
            queued += 1;
            if queued == mm::SHARE_BATCH {
                complete = share_into(&mut frames, batch.get(..queued).unwrap_or(&[]));
                queued = 0;
                if !complete {
                    break;
                }
            }
        }
        if complete && queued > 0 {
            complete = share_into(&mut frames, batch.get(..queued).unwrap_or(&[]));
        }
        if !complete {
            // Unwind, or the pages this got through would be held by an
            // object that is never built and never dropped.
            for &taken in frames.values() {
                let _ = mm::release_frame(taken);
            }
            return Err(VmoError::OutOfMemory);
        }

        // An object that cannot be allocated drops its frames as it goes,
        // which gives back every reference and copy taken above.
        crate::fallible::try_arc(Vmo {
            #[cfg(ferrix_personality = "user")]
            placed: AtomicBool::new(false),
            pages: PagesLock::new(Pages {
                frames: Frames::from_map(frames),
                held: BTreeMap::new(),
                states: BTreeMap::new(),
                // A fork of a sealed object is an ordinary one, unmeasured.
                sealed: false,
                // A fork is in no cache list, whatever it was forked from.
                share: None,
                #[cfg(all(ferrix_personality = "user", not(ferrix_kernel_memory = "retyped")))]
                ever_placed: None,
            }),
            writable_regions: AtomicU64::new(0),
            digest: SpinLock::new(None),
            len: AtomicU64::new(self.len_pages()),
            bound: AtomicU64::new(self.bound.load(Ordering::SeqCst)),
            levels: SpinLock::new(Levels::new()),
            mappers: SpinLock::new(Vec::new()),
            shared_may_write: AtomicU64::new(0),
            mapped_written: AtomicBool::new(false),
            // A page neither side has is still the file's.
            source: self.source.clone(),
            // Forked for a private mapping, which a coherent object never
            // has: `vmo_map` maps it shared. The copy is the process's own.
            coherent: AtomicBool::new(false),
            // Nor a write-combining one, which only a chardev driver's own
            // shared mapping makes.
            combining: AtomicBool::new(false),
            kernel_view: AtomicBool::new(false),
            charge,
        })
        .map_err(|_| VmoError::OutOfMemory)
    }

    /// The frame holding page `index`, allocating and zeroing one if this is
    /// the first touch.
    ///
    /// Zeroed rather than merely allocated: a fresh anonymous page that still
    /// held the last owner's data is an information leak, and from here the
    /// last owner is another process. [`crate::mm::zero_frame`] is the single
    /// path every such hand-off goes through.
    ///
    /// # Errors
    ///
    /// [`VmoError::OutOfRange`] past the end of the object, and
    /// [`VmoError::OutOfMemory`] when the allocator has nothing left.
    pub fn commit(&self, index: u64) -> Result<Frame, VmoError> {
        // SEAL: refused
        let mut pages = self.pages.lock();
        // Which tests `sealed` before it puts a page in.
        self.commit_in(&mut pages, index)
    }

    /// [`Vmo::commit`] for a page about to be placed in a window space: noted as placed
    /// in the same hold of the pages lock as its frame is found in, so that no
    /// [`Vmo::give_back_unplaced`] comes between and frees a frame a leaf is about to name.
    ///
    /// # Errors
    ///
    /// As [`Vmo::commit`].
    #[cfg(ferrix_personality = "user")]
    pub(crate) fn commit_placed(&self, index: u64) -> Result<Frame, VmoError> {
        // SEAL: refused
        let mut pages = self.pages.lock();
        // Which tests `sealed` before it puts a page in.
        let frame = self.commit_in(&mut pages, index)?;
        #[cfg(not(ferrix_kernel_memory = "retyped"))]
        if let Some(placed) = pages.ever_placed.as_mut() {
            placed.note(index);
        }
        Ok(frame)
    }

    /// [`Vmo::commit`], under the caller's hold of the pages lock.
    fn commit_in(&self, pages: &mut Pages, index: u64) -> Result<Frame, VmoError> {
        let len = self.len_pages();
        if index >= len {
            return Err(VmoError::OutOfRange { index, pages: len });
        }
        if let Some(&frame) = pages.frames.get(&index) {
            return Ok(frame);
        }
        // Absent in a sealed object only after a machine check took the page.
        if pages.sealed {
            return Err(VmoError::Sealed);
        }

        // Room to record the page before the frame is taken, so a refusal
        // leaves nothing to give back.
        let held = crate::fallible::reserve().map_err(|_| VmoError::OutOfMemory)?;
        let frame = mm::allocate_user_frame().ok_or(VmoError::OutOfMemory)?;
        mm::zero_frame(frame);
        // The zeros out of the caches before a write-combining store can
        // reach the frame (`L.user.133`); the flag is read under this lock,
        // which `make_combining` takes after setting it.
        self.flush_if_combining(frame, 1);
        let _ = pages.frames.insert_held(&held, index, frame);
        Ok(frame)
    }

    /// Put `frame`, filled by the caller, in page `index` if that page is
    /// inside the object and holds nothing yet. Whether it went in.
    ///
    /// What a page cache filled from a disk does once the fill returns: the
    /// fill ran with no lock held, so a write or a racing fill may have put a
    /// page there meanwhile, and that one wins. A frame that did not go in is
    /// still the caller's, to release. Nobody can have mapped a page that was
    /// absent, so nothing is taken down.
    pub fn insert_absent(&self, index: u64, frame: Frame) -> bool {
        if index >= self.len_pages() {
            return false;
        }
        // SEAL: refused
        let mut pages = self.pages.lock();
        if pages.sealed || pages.frames.contains_key(&index) {
            return false;
        }
        // A page refilled starts Clean, whatever a page once here was.
        let _ = pages.states.remove(&index);
        // With no memory to record it, it did not go in, and stays the
        // caller's, as when another fill won.
        pages.frames.try_insert(index, frame).is_ok()
    }

    /// The file this object holds is now `len` bytes long: a fault through a
    /// mapping of it may commit no page wholly past that.
    ///
    /// The filesystem calls it under its inode lock, after a write or grow
    /// extends the file, and *before* it takes a truncated file's pages away,
    /// so a fault racing the truncation sees the new end first.
    pub fn set_file_len(&self, len: u64) {
        self.bound.store(len.div_ceil(PAGE_SIZE), Ordering::SeqCst);
    }

    /// Whether page `index` is wholly past the end of the file this object
    /// holds, as its filesystem last said; never for an object that is not a
    /// file's.
    ///
    /// For a private file mapping, whose fault refuses such a page before it
    /// looks at the file or at the shadow its copies live in. Read without the
    /// pages lock: the fault holds its space's lock from this check through
    /// its mapping, and a truncation stores the new end before it takes the
    /// pages away and then takes the lock of every space that maps them.
    pub fn past_file_end(&self, index: u64) -> bool {
        index >= self.bound.load(Ordering::SeqCst)
    }

    /// One more shared mapping that may write the file. Before the mapping
    /// reads the file's seals, so a seal stored before this is seen there,
    /// and one stored after it sees this.
    pub(crate) fn raise_shared_may_write(&self) {
        let _ = self.shared_may_write.fetch_add(1, Ordering::SeqCst);
        self.mapped_written.store(true, Ordering::SeqCst);
    }

    /// The write-back of what shared mappings wrote, begun (K3b): the Dirty pages
    /// become awaiting-clean, and their translations go, with one shootdown,
    /// before this returns, so a write after it faults and is Dirty again. With
    /// none, nothing is shot down. Answers the pages. Must not be called holding a
    /// spin lock.
    ///
    /// # Errors
    ///
    /// [`AllocError`] with no memory for the list: no page changed state, and
    /// the caller fails its `fsync` rather than answer without them.
    pub fn begin_mapped_writes(&self) -> Result<Vec<u64>, AllocError> {
        debug_assert!(
            !crate::sched::started() || crate::sched::may_block(),
            "a write-back began where nothing may block"
        );
        let dirty = |pages: &Pages| {
            pages
                .states
                .iter()
                .filter(|(index, state)| {
                    **state == PageState::Dirty && pages.frames.contains_key(index)
                })
                .count()
        };
        // SEAL: read
        let wanted = dirty(&self.pages.lock());
        if wanted == 0 {
            return Ok(Vec::new());
        }
        let mut written: Vec<u64> = crate::fallible::try_with_capacity(wanted)?;
        let mut runs: Vec<(u64, u64)> = crate::fallible::try_with_capacity(wanted)?;
        {
            // SEAL: sourced, a disk file's: only its write-back marks pages
            let mut guard = self.pages.lock();
            let pages = &mut *guard;
            for (index, state) in &mut pages.states {
                if *state == PageState::Dirty
                    && pages.frames.contains_key(index)
                    && written.len() < wanted
                {
                    *state = PageState::AwaitingClean;
                    // NOALLOC: room for `wanted`.
                    written.push(*index);
                    match runs.last_mut() {
                        Some((first, count)) if *first + *count == *index => *count += 1,
                        // NOALLOC: room for `wanted`.
                        _ => runs.push((*index, 1)),
                    }
                }
            }
        }
        self.retire_runs(&[], false, &runs, None, false);
        Ok(written)
    }

    /// The write-back [`Vmo::begin_mapped_writes`] began, ended: its pages are
    /// Clean, unless written since, and from `failed_from` on it did not reach
    /// the volume and they are Dirty again, to be reported next time.
    pub fn end_mapped_writes(&self, failed_from: Option<u64>) {
        // SEAL: sourced, a disk file's: only its write-back marks pages
        let mut guard = self.pages.lock();
        let pages = &mut *guard;
        pages.states.retain(|index, state| {
            if *state != PageState::AwaitingClean {
                return true;
            }
            match failed_from {
                Some(first) if *index >= first => {
                    *state = PageState::Dirty;
                    true
                }
                _ => false,
            }
        });
    }

    /// The pages a shared mapping may have written since the last call:
    /// every page this object holds, since such writes mark none, or none if
    /// no mapping that may write has been made. The mark stays while such a
    /// mapping does.
    ///
    /// # Errors
    ///
    /// [`AllocError`] when there is no memory for the list; the mark is left
    /// as it was, so the next call reports the pages instead.
    pub fn take_mapped_writes(&self) -> Result<Vec<u64>, AllocError> {
        let still = self.writably_mapped();
        let was = self.mapped_written.swap(still, Ordering::SeqCst);
        if !was && !still {
            return Ok(Vec::new());
        }
        // SEAL: read
        let written = crate::fallible::try_collect(self.pages.lock().frames.keys().copied());
        if written.is_err() && was {
            self.mapped_written.store(true, Ordering::SeqCst);
        }
        written
    }

    /// One fewer, as such a mapping's id leaves a space's tables.
    pub(crate) fn lower_shared_may_write(&self) {
        let _ = self.shared_may_write.fetch_sub(1, Ordering::SeqCst);
    }

    /// Whether a shared mapping may write the file: what refuses a write seal.
    pub fn writably_mapped(&self) -> bool {
        self.shared_may_write.load(Ordering::SeqCst) > 0
    }

    /// [`Vmo::commit`] for a fault through a file mapping: `None`, committing
    /// nothing, for a page wholly past the end of the file, which is the
    /// fault Linux answers with `SIGBUS`.
    ///
    /// The end is read under the pages lock. A truncation stores its new end
    /// before it takes that lock to take pages away, so either this sees the
    /// new end and refuses, or it commits first and the truncation's
    /// retirement then takes the page back out of every space that maps it,
    /// the faulting one included, once that space's lock is free.
    ///
    /// # Errors
    ///
    /// As [`Vmo::commit`].
    pub(crate) fn commit_within(&self, index: u64) -> Result<Commit, VmoError> {
        let len = self.len_pages();
        if index >= len {
            return Err(VmoError::OutOfRange { index, pages: len });
        }

        // SEAL: refused
        let mut pages = self.pages.lock();
        if index >= self.bound.load(Ordering::SeqCst) {
            return Ok(Commit::PastEnd);
        }
        if let Some(&frame) = pages.frames.get(&index) {
            return Ok(Commit::Frame(frame));
        }
        if pages.sealed {
            return Err(VmoError::Sealed);
        }
        if self.sourced(index) {
            return Ok(Commit::Unfilled);
        }

        let held = crate::fallible::reserve().map_err(|_| VmoError::OutOfMemory)?;
        let frame = mm::allocate_user_frame().ok_or(VmoError::OutOfMemory)?;
        mm::zero_frame(frame);
        let _ = pages.frames.insert_held(&held, index, frame);
        Ok(Commit::Frame(frame))
    }

    /// Whether page `index`, if absent, is its file's source to fill.
    pub fn sourced(&self, index: u64) -> bool {
        match &self.source {
            Some(Source::Kernel(filler)) => filler.is_sourced(index),
            // Every absent page of a pager-backed object is the pager's.
            Some(Source::Pager(_)) => true,
            None => false,
        }
    }

    /// [`Vmo::read_page`], but `false`, reading nothing, for a page the
    /// object lacks: the caller decides whether that is a hole or a page to
    /// fill again.
    ///
    /// # Errors
    ///
    /// As [`Vmo::read_page`].
    pub fn read_present(
        &self,
        index: u64,
        offset: usize,
        out: &mut [u8],
    ) -> Result<bool, VmoError> {
        self.check_span(index, offset, out.len())?;
        // SEAL: read
        let pages = self.pages.lock();
        let Some(&frame) = pages.frames.get(&index) else {
            return Ok(false);
        };
        // Read through the write-back view: a write-combining object's
        // lines out of the caches first (`L.user.133`).
        self.flush_if_combining(frame, 1);
        let at = mm::direct_map(frame * PAGE_SIZE) + offset as u64;
        // Through the copy a machine check can stop (`L.object.260`): poison
        // in a cached page is the cache's to drop and read again, not a
        // halt. No task record: the caller acts on the answer itself.
        // SAFETY: (FRAME) as in `read_page`: the object holds a reference on
        // `frame` while its lock is held, `check_span` kept the range inside
        // the page, and the direct map covers all of RAM.
        let copied = unsafe { crate::arch::copy_mc(out, at) };
        drop(pages);
        if injected_read_poison(frame) {
            return Err(VmoError::Poisoned(frame));
        }
        match copied.poisoned() {
            None => Ok(true),
            Some(page) if page / PAGE_SIZE == frame => Err(VmoError::Poisoned(frame)),
            Some(_) => crate::panic::fatal!(
                crate::panic::catalog::MACHINE_CHECK,
                "a cache read stopped by a machine check at a page it was not reading"
            ),
        }
    }

    /// The index of the page `frame` holds in this object, if it holds it: a
    /// scan of the page map, at most [`CHUNK`] entries a hold of the pages
    /// lock, let go between chunks (`L.object.259`). Run only after a
    /// machine check, never under a spin lock.
    pub(crate) fn index_of(&self, frame: Frame) -> Option<u64> {
        let mut from = 0;
        loop {
            // SEAL: read
            let pages = self.pages.lock();
            let mut looked = 0;
            for (&index, &held) in pages.frames.range(from..) {
                if held == frame {
                    return Some(index);
                }
                looked += 1;
                if looked == CHUNK {
                    from = index.checked_add(1)?;
                    break;
                }
            }
            if looked < CHUNK {
                return None;
            }
        }
    }

    /// Take page `index` because its `frame` holds poison, as reclaim takes
    /// a clean page (`L.object.259`): only while this object is reclaimable
    /// and its source says the page is clean, and in the take's hold of the
    /// pages lock only if `index` still holds `frame`, is not held, and no
    /// shared mapping wrote the object. The frame must be retired first, so
    /// that the release keeps it out. Must be called with no spin lock held.
    pub(crate) fn take_poisoned(&self, index: u64, frame: Frame) -> PoisonTake {
        if !self.reclaimable() {
            return PoisonTake::Kept;
        }
        let Some(filler) = self.filler() else {
            return PoisonTake::Kept;
        };
        let mut picked = Vec::new();
        if crate::fallible::try_push(&mut picked, index).is_err() {
            return PoisonTake::Kept;
        }
        let mut outcome = PoisonTake::Kept;
        let _ = filler.reclaim_clean(&mut picked, &mut |clean| {
            if !clean.contains(&index) {
                return 0;
            }
            // SEAL: sourced, a file's, whose clean copy this drops.
            let mut state = self.pages.lock();
            if state.states.contains_key(&index) {
                return 0;
            }
            match state.frames.get(&index) {
                Some(&now) if now == frame => {}
                _ => {
                    outcome = PoisonTake::Gone;
                    return 0;
                }
            }
            if state.held.contains_key(&index) {
                return 0;
            }
            let Ok(mut frames) = crate::fallible::try_filled((0, 0), 1) else {
                return 0;
            };
            let (taken, _) = state.take_into(index, index.saturating_add(1), &mut frames, false);
            drop(state);
            frames.truncate(taken);
            if taken == 1 {
                outcome = PoisonTake::Taken;
            }
            self.retire(
                Retired {
                    frames,
                    release: true,
                },
                None,
            );
            taken as u64
        });
        outcome
    }

    /// Copy `out.len()` bytes out of page `index`, starting `offset` into it.
    ///
    /// A page never committed reads as zeros and stays uncommitted: reading a
    /// reservation must not pay for it. The copy is made under the object's
    /// lock, which is what keeps the frame from being decommitted and freed
    /// half-way through; the caller copies onwards to user memory after it is
    /// released.
    ///
    /// # Errors
    ///
    /// [`VmoError::OutOfRange`] past the end of the object or of the page.
    pub fn read_page(&self, index: u64, offset: usize, out: &mut [u8]) -> Result<(), VmoError> {
        self.check_span(index, offset, out.len())?;
        // SEAL: read
        let pages = self.pages.lock();
        match pages.frames.get(&index) {
            None => out.fill(0),
            Some(&frame) => {
                // As `read_present` (`L.user.133`).
                self.flush_if_combining(frame, 1);
                let at = mm::direct_map(frame * PAGE_SIZE) as usize + offset;
                // SAFETY: (FRAME) the object holds a reference on `frame` for as long
                // as its lock is held, `check_span` kept `offset + out.len()`
                // inside the page, and the direct map covers all of RAM.
                let source = unsafe { core::slice::from_raw_parts(at as *const u8, out.len()) };
                out.copy_from_slice(source);
            }
        }
        Ok(())
    }

    /// Copy `data` into page `index`, starting `offset` into it, committing
    /// the page first if this is its first touch.
    ///
    /// A page this object shares with another — one `fork` left in both — is
    /// copied before it is written, so that a write through this object is
    /// never visible through the other. A held page never is: it is written
    /// where the device reads it. The shared frame the copy displaced leaves
    /// in three phases, as a decommitted one does, so that a mapping of this
    /// object faults the copy in rather than keeping the original.
    ///
    /// Must not be called holding a spin lock: the displacement may wait for
    /// a shootdown.
    ///
    /// # Errors
    ///
    /// [`VmoError::OutOfRange`], or [`VmoError::OutOfMemory`].
    pub fn write_page(&self, index: u64, offset: usize, data: &[u8]) -> Result<(), VmoError> {
        self.check_span(index, offset, data.len())?;
        // A page some other holder shares is copied, and its original
        // displaced into a list that must have room before the original
        // leaves this one (finding F-23). The room is had only when a copy
        // is due, which is rare: the lock is let go for it and the page
        // looked at again.
        let mut room = None;
        let retired = loop {
            // SEAL: refused
            let mut pages = self.pages.lock();
            if pages.sealed {
                return Err(VmoError::Sealed);
            }
            let (frame, retired) = match pages.frames.get(&index).copied() {
                Some(frame)
                    if mm::frame_references(frame) <= 1 || pages.held.contains_key(&index) =>
                {
                    (frame, None)
                }
                Some(_) => {
                    let Some(mut retired) = room.take() else {
                        drop(pages);
                        room = Some(Retired::with_room(1).map_err(|_| VmoError::OutOfMemory)?);
                        continue;
                    };
                    let (frame, shared) = pages.exclusive(index)?;
                    if let Some(shared) = shared {
                        retired.record(index, shared);
                    }
                    (frame, Some(retired))
                }
                None => (pages.exclusive(index)?.0, None),
            };
            let at = mm::direct_map(frame * PAGE_SIZE) as usize + offset;
            // SAFETY: (FRAME) the frame is this object's alone (copied above if it was
            // not) and held under its lock; `check_span` kept the write inside
            // the page; the direct map is writable for all of RAM.
            unsafe { core::ptr::copy_nonoverlapping(data.as_ptr(), at as *mut u8, data.len()) };
            // Written through the write-back view: a write-combining
            // object's lines out of the caches after (`L.user.133`).
            self.flush_if_combining(frame, 1);
            break retired;
        };
        if let Some(retired) = retired.filter(|retired| !retired.is_empty()) {
            self.retire(retired, None);
        }
        Ok(())
    }

    /// Copy `data` into page `index`, starting `offset` into it, committing
    /// the page (zeroed) first if the object lacks it: commit and copy under
    /// one hold of the object's lock, as [`Vmo::read_present`] reads. What a
    /// file's write does.
    ///
    /// Under the lock because reclaim may take a writable file's clean pages:
    /// a frame committed and then written with the lock let go could be given
    /// back in between and handed to another job, and the write would land
    /// in it. The lock is what keeps the frame this object's for the copy,
    /// whatever the filesystem holds still (`docs/certification/ITEM.md`: it
    /// holds pages still for the file's integrity, not for the frame's).
    ///
    /// Unlike [`Vmo::write_page`], a frame another holder shares is written
    /// in place, not copied: a file's page is shared with the mappings of the
    /// file, which must see the write.
    ///
    /// # Errors
    ///
    /// [`VmoError::OutOfRange`] past the end of the object or of the page,
    /// and [`VmoError::OutOfMemory`] when there is no frame for an absent
    /// page, or no room to record it.
    pub fn commit_and_write(&self, index: u64, offset: usize, data: &[u8]) -> Result<(), VmoError> {
        self.check_span(index, offset, data.len())?;
        // SEAL: refused
        let mut pages = self.pages.lock();
        if pages.sealed {
            return Err(VmoError::Sealed);
        }
        let frame = match pages.frames.get(&index) {
            Some(&frame) => frame,
            None => {
                let held = crate::fallible::reserve().map_err(|_| VmoError::OutOfMemory)?;
                let frame = mm::allocate_user_frame().ok_or(VmoError::OutOfMemory)?;
                mm::zero_frame(frame);
                let _ = pages.frames.insert_held(&held, index, frame);
                frame
            }
        };
        let at = mm::direct_map(frame * PAGE_SIZE) as usize + offset;
        // SAFETY: (FRAME) the object holds a reference on `frame` while its
        // lock is held, and the lock is held across the copy; `check_span`
        // kept the write inside the page; the direct map is writable for all
        // of RAM, and `data` is kernel memory the page cannot overlap.
        unsafe { core::ptr::copy_nonoverlapping(data.as_ptr(), at as *mut u8, data.len()) };
        // As `write_page` (`L.user.133`).
        self.flush_if_combining(frame, 1);
        Ok(())
    }

    /// Zero page `index` from byte `from` to its end, if the object holds
    /// it, under the object's lock: what a truncation does to the page its
    /// cut falls in. A page the object lacks is left absent.
    pub fn zero_from(&self, index: u64, from: usize) -> Result<(), VmoError> {
        let len = (PAGE_SIZE as usize).saturating_sub(from);
        self.check_span(index, from, len)?;
        // SEAL: refused
        let pages = self.pages.lock();
        if pages.sealed {
            return Err(VmoError::Sealed);
        }
        if let Some(&frame) = pages.frames.get(&index) {
            let at = mm::direct_map(frame * PAGE_SIZE) as usize + from;
            // SAFETY: (FRAME) as in `commit_and_write`: the frame is the
            // object's while its lock is held, and `check_span` kept the
            // range inside the page.
            unsafe { core::ptr::write_bytes(at as *mut u8, 0, len) };
            // As `write_page` (`L.user.133`).
            self.flush_if_combining(frame, 1);
        }
        Ok(())
    }

    /// Refuse a byte range that leaves page `index` or the object.
    fn check_span(&self, index: u64, offset: usize, len: usize) -> Result<(), VmoError> {
        let end = offset.checked_add(len);
        let pages = self.len_pages();
        if index >= pages || end.is_none_or(|end| end as u64 > PAGE_SIZE) {
            return Err(VmoError::OutOfRange { index, pages });
        }
        Ok(())
    }

    /// Replace the frame holding page `index`, giving back the reference the
    /// object held on the old one.
    ///
    /// What a copy-on-write fault does once it has copied: the object now
    /// names the private copy, and the shared original is one holder lighter.
    /// Returns the frame that was displaced, once every mapping of it is gone
    /// and its reference given back.
    ///
    /// A held page is not replaced, and `None` comes back with `frame` still
    /// the caller's; so it does when memory has run out. No fault reaches here for one — [`Vmo::hold`] leaves each
    /// page it holds unshared, and [`Vmo::fork`] copies rather than shares it
    /// — so this is the refusal that keeps a device's page from being freed
    /// under it if that ever stops being true.
    ///
    /// Must not be called holding a spin lock; a caller holding an address
    /// space's lock uses [`Vmo::take_page`] and [`Vmo::retire`] instead.
    pub fn replace(&self, index: u64, frame: Frame) -> Option<Frame> {
        #[cfg(ferrix_personality = "user")]
        if self.is_placed() {
            return None;
        }
        let retired = self.take_page(index, frame).ok()?;
        let old = retired.frame(index);
        self.retire(retired, None);
        old
    }

    /// Phase one of [`Vmo::replace`]: put `frame` in page `index`, and take
    /// out the frame that was there.
    ///
    /// May be called holding an address space's lock, and nothing else.
    ///
    /// # Errors
    ///
    /// [`Kept`], with `frame` still the caller's and the page unchanged: the
    /// page is held, or there is no memory to record the change in.
    pub(crate) fn take_page(&self, index: u64, frame: Frame) -> Result<Retired, Kept> {
        let mut retired = Retired::with_room(1).map_err(|_| Kept::NoMemory)?;
        // SEAL: refused
        let mut pages = self.pages.lock();
        #[cfg(ferrix_personality = "user")]
        if self.is_placed() {
            return Err(Kept::Held);
        }
        if pages.sealed || pages.held.contains_key(&index) {
            return Err(Kept::Held);
        }
        match pages.frames.replace(index, frame) {
            Some(old) => retired.record(index, old),
            None => {
                let _ = pages
                    .frames
                    .try_insert(index, frame)
                    .map_err(|_| Kept::NoMemory)?;
            }
        }
        Ok(retired)
    }

    /// Give back `pages` pages from `first`, and report how many held a frame.
    ///
    /// What `munmap` of part of a mapping does to the object behind it. The
    /// pages are gone rather than merely unmapped: a process that unmaps half
    /// its heap expects the memory back, and an object that kept them until
    /// the rest of the mapping went would hold them for as long as the
    /// process lived.
    ///
    /// Only the caller knows whether that is right — a page of a *shared*
    /// object is not one unmapper's to take away — so this does as it is told
    /// and [`crate::user::space::AddressSpace`] decides. A held page stays,
    /// mapped wherever it was, and is not counted. Every other page is
    /// forgotten by every space that maps it before its frame goes back.
    ///
    /// Must not be called holding a spin lock.
    pub fn decommit_range(&self, first: u64, pages: u64) -> usize {
        match self.take_range(first, pages) {
            Ok(retired) => {
                let given = retired.frames.len();
                self.retire(retired, None);
                given
            }
            Err(AllocError) => self.decommit_in_chunks(first, first.saturating_add(pages)),
        }
    }

    /// [`Vmo::decommit_range`] for reclaim: the pages are taken only if no
    /// shared mapping that may write has been made, looked at under the same
    /// hold of the pages lock as the take ([`Vmo::take_clean_range`]). How
    /// many pages went.
    ///
    /// Must not be called holding a spin lock.
    pub(crate) fn decommit_clean_range(&self, first: u64, pages: u64) -> usize {
        match self.take_clean_range(first, pages) {
            Ok(retired) => {
                let given = retired.frames.len();
                self.retire(retired, None);
                given
            }
            Err(AllocError) => self.decommit_clean_in_chunks(first, first.saturating_add(pages)),
        }
    }

    /// [`Vmo::decommit_range`] over `first..end` with no memory for the list
    /// of what it takes: [`CHUNK`] pages at a time, each chunk through all
    /// three phases before the next is taken. Slower -- a shootdown a chunk
    /// -- and the same in the end. Never inlined: its arrays would stand below
    /// the take that has its list, too (F-107).
    #[inline(never)]
    fn decommit_in_chunks(&self, first: u64, end: u64) -> usize {
        #[cfg(ferrix_personality = "user")]
        if self.is_placed() {
            return 0;
        }
        let mut given = 0;
        let mut from = Some(first);
        while let Some(start) = from {
            let mut chunk = [(0, 0); CHUNK];
            let (taken, next) = {
                // SEAL: refused
                let mut state = self.pages.lock();
                if state.sealed {
                    break;
                }
                state.take_into(start, end, &mut chunk, false)
            };
            let frames = chunk.get(..taken).unwrap_or(&[]);
            given += frames.len();
            let mut runs = [(0, 0); RUNS];
            let count = runs_of(frames, &mut runs);
            self.retire_runs(frames, true, runs.get(..count).unwrap_or(&[]), None, false);
            from = next;
        }
        given
    }

    /// [`Vmo::decommit_in_chunks`] for reclaim: [`CLEAN_CHUNK`] pages at a
    /// time, and a chunk leaves every page a mapping wrote
    /// ([`Pages::take_clean_into`]). Never inlined: its arrays would stand
    /// below the take that has its list, too (F-107).
    #[inline(never)]
    fn decommit_clean_in_chunks(&self, first: u64, end: u64) -> usize {
        #[cfg(ferrix_personality = "user")]
        if self.is_placed() {
            return 0;
        }
        let mut given = 0;
        let mut from = Some(first);
        while let Some(start) = from {
            let mut chunk = [(0, 0); CLEAN_CHUNK];
            let (taken, next) = {
                // SEAL: refused
                let mut state = self.pages.lock();
                if state.sealed {
                    break;
                }
                state.take_clean_into(start, end, &mut chunk)
            };
            let frames = chunk.get(..taken).unwrap_or(&[]);
            given += frames.len();
            // No more runs than frames.
            let mut runs = [(0, 0); CLEAN_CHUNK];
            let count = runs_of(frames, &mut runs);
            self.retire_runs(frames, true, runs.get(..count).unwrap_or(&[]), None, false);
            from = next;
        }
        given
    }

    /// Commit `pages` pages from `first` with one run of fresh, zeroed
    /// frames, each charged to the running task's job: what a contiguous pin
    /// (`PIN_CONTIGUOUS`, `docs/NVIDIA.md` §4.3) holds. Every page of the
    /// range must be absent, and they all go in under the pages lock at
    /// once, or none does, so nobody can map one of them before the run is
    /// whole. The run's first frame; [`Vmo::give_back_run`] undoes it.
    ///
    /// Must not be called holding a spin lock.
    ///
    /// # Errors
    ///
    /// [`RunError::NotAnonymous`] for a file's object, whose absent pages are
    /// the file's and not zeros; [`RunError::TooLong`] for none or more than
    /// one buddy block (`1 << MAX_ORDER` pages); [`RunError::OutOfRange`] past
    /// the object's end; [`RunError::Committed`] when a page of the range is
    /// committed, before or while the run is made; and
    /// [`RunError::OutOfMemory`] when the job is at its limit or there is no
    /// free block. Nothing is committed or charged then.
    pub fn commit_run(&self, first: u64, pages: u64) -> Result<Frame, RunError> {
        if self.source.is_some() || self.bound.load(Ordering::SeqCst) != u64::MAX {
            return Err(RunError::NotAnonymous);
        }
        if pages == 0 || pages > 1 << ferrix_frame::MAX_ORDER {
            return Err(RunError::TooLong);
        }
        let end = first
            .checked_add(pages)
            .filter(|&end| end <= self.len_pages())
            .ok_or(RunError::OutOfRange)?;
        // SEAL: read
        if self.pages.lock().frames.range(first..end).next().is_some() {
            return Err(RunError::Committed);
        }
        let order = (0..=ferrix_frame::MAX_ORDER)
            .find(|&order| 1u64 << order >= pages)
            .ok_or(RunError::TooLong)?;
        let block = mm::allocate_user_run(order).ok_or(RunError::OutOfMemory)?;
        // The block's frames past the range go back at once.
        for frame in block + pages..block + (1u64 << order) {
            let _ = mm::release_frame(frame);
        }
        for frame in block..block + pages {
            mm::zero_frame(frame);
        }
        // SEAL: refused
        let mut held = self.pages.lock();
        if held.sealed {
            drop(held);
            for frame in block..block + pages {
                let _ = mm::release_frame(frame);
            }
            return Err(RunError::Committed);
        }
        // As `commit` does, under the same lock (`L.user.133`).
        self.flush_if_combining(block, pages);
        let inserted = held.insert_run(first, block, pages);
        drop(held);
        if inserted.is_err() {
            for frame in block..block + pages {
                let _ = mm::release_frame(frame);
            }
        }
        inserted
    }

    /// Commit the absent pages of `first..first + pages` with naturally
    /// aligned blocks of fresh, zeroed, charged frames, best effort, for
    /// `PIN_BLOCKS` (`docs/INTEL-GPU.md` §14.3, `L.object.255`-`257`).
    ///
    /// At each page the order tried is the largest at most `order` with the
    /// page a multiple of the block, the block inside the range and, by a
    /// probe under the pages lock, wholly absent; that block goes in through
    /// [`Vmo::commit_run`], whose own check of the same range under the
    /// same lock means a page committed between the two can only shrink the
    /// order, never grow it. No order above one the allocator refused is
    /// tried again; the allocator refusing a single frame ends it, as does a
    /// file's or bound object, whose absent pages are not zeros, which it
    /// commits nothing of. A committed page is skipped, its frame unchanged.
    /// Whatever it committed stays committed, charged as any page is: the
    /// hold after it reports what it could not commit.
    ///
    /// Says how many times it asked [`Vmo::commit_run`] and how many blocks
    /// went in, in that order. The asks are at most `pages` plus one more than `order`: each
    /// block commits at least one page and each race costs another program
    /// at least one page of the range, while each refusal lowers the order
    /// for good.
    ///
    /// Must not be called holding a spin lock.
    pub fn commit_blocks(&self, first: u64, pages: u64, order: u8) -> (u64, u64) {
        let mut done = Blocks::default();
        if self.source.is_some() || self.bound.load(Ordering::SeqCst) != u64::MAX {
            return (0, 0);
        }
        let end = first.saturating_add(pages).min(self.len_pages());
        let mut cap = order.min(ferrix_frame::MAX_ORDER);
        let mut index = first;
        while index < end {
            let mut o = cap;
            while o > 0 && (!index.is_multiple_of(1 << o) || index + (1 << o) > end) {
                o -= 1;
            }
            let Some((next, lowered)) = self.block_at(index, o, &mut done) else {
                break;
            };
            if let Some(lowered) = lowered {
                cap = lowered;
            }
            index = next;
        }
        (done.attempts, done.blocks)
    }

    /// One block of [`Vmo::commit_blocks`] at page `index`, from order `o`
    /// down: the page to go on from, and the order the allocator's refusals
    /// lowered the call's to, if they did; `None` to end the call.
    fn block_at(&self, index: u64, mut o: u8, done: &mut Blocks) -> Option<(u64, Option<u8>)> {
        let mut lowered = None;
        loop {
            let len = 1_u64 << o;
            // SEAL: read
            let absent = self
                .pages
                .lock()
                .frames
                .range(index..index + len)
                .next()
                .is_none();
            if !absent {
                if o == 0 {
                    return Some((index + 1, lowered));
                }
                o -= 1;
                continue;
            }
            run_block_hook(self, index, len);
            done.attempts += 1;
            match self.commit_run(index, len) {
                Ok(_) => {
                    done.blocks += 1;
                    return Some((index + len, lowered));
                }
                Err(RunError::Committed) if o > 0 => o -= 1,
                Err(RunError::Committed) => return Some((index + 1, lowered)),
                Err(RunError::OutOfMemory) if o > 0 => {
                    o -= 1;
                    lowered = Some(o);
                }
                Err(_) => return None,
            }
        }
    }

    /// Undo [`Vmo::commit_run`] of `pages` frames from `block` at `first`:
    /// take out each page that still holds the frame the run put there, and
    /// is not held, forget it in every space that maps it, and release it,
    /// which takes its charge back. A page anything else filled since stays.
    /// Needs no memory: [`CHUNK`] pages at a time on the stack.
    ///
    /// Must not be called holding a spin lock.
    pub fn give_back_run(&self, first: u64, block: Frame, pages: u64) {
        let mut page = 0;
        while page < pages {
            let mut chunk = [(0, 0); CHUNK];
            let (taken, next) = {
                // SEAL: refused
                let mut state = self.pages.lock();
                // A sealed object's frames stay: a late give-back takes none.
                if state.sealed {
                    return;
                }
                state.take_ours(first, block, (page, pages), &mut chunk)
            };
            page = next;
            let frames = chunk.get(..taken).unwrap_or(&[]);
            let mut runs = [(0, 0); RUNS];
            let count = runs_of(frames, &mut runs);
            self.retire_runs(frames, true, runs.get(..count).unwrap_or(&[]), None, false);
        }
    }

    /// Whether any page of `first..first + pages` is held in place for a
    /// device: what [`Vmo::decommit_range`] skipped, and a range that must not
    /// be handed to anyone else.
    pub fn holds_any(&self, first: u64, pages: u64) -> bool {
        let end = first.saturating_add(pages);
        // SEAL: read
        self.pages.lock().held.range(first..end).next().is_some()
    }

    /// Phase one of [`Vmo::decommit_range`]: take every committed page in
    /// `first..first + pages` that is not held out of the list.
    ///
    /// May be called holding an address space's lock, and nothing else.
    ///
    /// # Errors
    ///
    /// [`AllocError`] when there is no memory to list what would be taken;
    /// nothing is. The list's room is had first, so that a frame once out of
    /// the object is never lost (finding F-23).
    pub(crate) fn take_range(&self, first: u64, pages: u64) -> Result<Retired, AllocError> {
        self.take_range_if(first, pages, false)
    }

    /// [`Vmo::take_range`] for reclaim: no page a shared mapping wrote, looked at
    /// under the same hold of the pages lock as the take.
    ///
    /// Why under that lock is enough: a write through a mapping marks its page
    /// Dirty under this lock before the page can be mapped writable (K3b). So a
    /// page marked before the look stays; a page taken first has no translation
    /// left after the take's three phases, and a later fault finds it gone and
    /// fills it again from the file, as it holds it -- clean, which is why it was
    /// handed over.
    ///
    /// # Errors
    ///
    /// As [`Vmo::take_range`].
    pub(crate) fn take_clean_range(&self, first: u64, pages: u64) -> Result<Retired, AllocError> {
        self.take_range_if(first, pages, true)
    }

    /// Make pages `first..first + pages` of this object ready for a private
    /// anonymous mapping made beside one of its regions (`L.user.242`,
    /// `docs/ANON-MERGE.md` §5.3 step 3), all in one hold of the pages
    /// lock: the object plain (not sealed, pager-backed, coherent or
    /// combining, and no kernel view), no page of the window held, every
    /// other page there taken out, and the object grown to cover the
    /// window. The pages taken come back for the caller to retire once its
    /// space lock is let go (`L.user.243`: the window then reads zero).
    ///
    /// `None`, with nothing changed, when the object is not plain, a page of
    /// the window is held, or there is no room to list the pages taken. The
    /// caller has found the object named by its space alone
    /// (`mapper_count() == 1`) under that space's lock, which no other
    /// space can change for an object no handle names.
    pub(crate) fn join_window(&self, first: u64, pages: u64) -> Option<Retired> {
        let end = first.checked_add(pages)?;
        // SEAL: refused
        let mut state = self.pages.lock();
        let plain = !state.sealed
            && !self.is_pager_backed()
            && !self.is_coherent()
            && !self.is_combining()
            && !self.kernel_view.load(Ordering::Acquire);
        if !plain || state.held.range(first..end).next().is_some() {
            return None;
        }
        let count = state.frames.range(first..end).count();
        let mut frames = crate::fallible::try_filled((0, 0), count).ok()?;
        let (taken, _) = state.take_into(first, end, &mut frames, false);
        frames.truncate(taken);
        let _ = self.len.fetch_max(end, Ordering::Relaxed);
        Some(Retired {
            frames,
            release: true,
        })
    }

    /// [`Vmo::take_range`], taking nothing when `clean` and a shared mapping
    /// that may write has been made.
    fn take_range_if(&self, first: u64, pages: u64, clean: bool) -> Result<Retired, AllocError> {
        let end = first.saturating_add(pages);
        // SEAL: refused
        let mut state = self.pages.lock();
        if state.sealed {
            return Ok(Retired {
                frames: Vec::new(),
                release: true,
            });
        }
        // Held pages are skipped before anything is taken: a held page is
        // never among what the invalidation is told about.
        let count = state
            .frames
            .range(first..end)
            .filter(|&(index, _)| !state.held.contains_key(index))
            .count();
        let mut frames = crate::fallible::try_filled((0, 0), count)?;
        let (taken, _) = if clean {
            state.take_clean_into(first, end, &mut frames)
        } else {
            state.take_into(first, end, &mut frames, false)
        };
        frames.truncate(taken);
        Ok(Retired {
            frames,
            release: true,
        })
    }

    /// Give back every page from `first` to the end, and report how many held
    /// a frame.
    ///
    /// What truncating a file does. Not [`Vmo::decommit_range`] over the rest
    /// of the object, because a file's object is sized for the largest file
    /// the filesystem allows -- hundreds of millions of pages -- and a loop
    /// over indices would visit every one of them to find the handful that are
    /// committed. A walk of the sparse list from `first` visits only those. A
    /// held page stays, and is not counted.
    ///
    /// Must not be called holding a spin lock. An object nobody maps — every
    /// file's today — costs no more than the split: phase two has nobody to
    /// ask.
    pub fn decommit_from(&self, first: u64) -> usize {
        self.decommit_range(first, u64::MAX - first)
    }

    /// Phases two and three: have every address space that maps this object
    /// forget the pages `retired` took, shoot down once on every processor
    /// any of them names, wait for every answer, and only then release the
    /// frames.
    ///
    /// `own` is the space a caller already did phase one under the lock of:
    /// it is not visited, its own shootdown (if it has one still to run) is
    /// folded into this one, and its pending count is dropped once that has
    /// returned.
    ///
    /// Must be called holding no spin lock at all — no space's, no object's.
    /// Phase two takes every mapping space's lock in turn, and the shootdown
    /// waits for other processors.
    pub(crate) fn retire(&self, retired: Retired, own: Option<Own<'_>>) {
        let mut runs = [(0, 0); RUNS];
        let count = runs_of(&retired.frames, &mut runs);
        let Retired { frames, release } = retired;
        self.retire_runs(
            &frames,
            release,
            runs.get(..count).unwrap_or(&[]),
            own,
            false,
        );
    }

    /// Take down every mapping of this object's pages from page `first` on,
    /// whether or not the object holds them, and give back what a private file
    /// mapping copied of them, once no processor can reach it.
    ///
    /// What truncating a file does besides giving back the file's own pages
    /// ([`Vmo::decommit_from`]). A private mapping of the file keeps the pages
    /// it wrote in a shadow object; on Linux a truncation drops those copies
    /// too, and a file grown back shows zeros through the mapping, not the old
    /// copy. And a copy the mapping made of a hole names an index no page of
    /// the file's own does, so no run of the file's pages would reach it. So
    /// the forget runs over everything from `first`, and each space hands back
    /// its shadow's pages there, released after this call's own shootdown:
    /// their translations are among the addresses it takes down, and nothing
    /// else maps a shadow.
    ///
    /// Only a truncation takes copies. A retirement of the file's own pages for
    /// any other reason leaves a private mapping's copies alone, as reclaim
    /// would on Linux.
    ///
    /// The run from `first` to the end is walked through each object's sparse
    /// page map, never page by page, so its length costs nothing.
    ///
    /// Must not be called holding a spin lock.
    pub fn cut_mappings(&self, first: u64) {
        let runs = [(first, u64::MAX - first)];
        self.retire_runs(&[], false, &runs, None, true);
    }

    /// [`Vmo::retire`] of `frames` over `runs`, which cover at least the
    /// pages `frames` names; the frames are released after if `release`. With
    /// `cut`, as [`Vmo::cut_mappings`].
    fn retire_runs(
        &self,
        frames: &[(u64, Frame)],
        release: bool,
        runs: &[(u64, u64)],
        own: Option<Own<'_>>,
        cut: bool,
    ) {
        let except = own.as_ref().map(|own| own.space);
        let from = cut.then_some(self);
        if runs.is_empty() {
            own_shootdown(own);
        } else {
            match self.mapped_by(except) {
                Ok(visits) => forget_together(visits, runs, own, from),
                // No memory for the list of spaces to ask: ask them one at a
                // time instead, each with a shootdown of its own.
                Err(AllocError) => {
                    own_shootdown(own);
                    self.forget_one_at_a_time(except, runs, from);
                }
            }
        }
        if release {
            for &(_, frame) in frames {
                let _ = mm::release_frame(frame);
            }
        }
    }

    /// Every live address space that maps this object, but `except`, with the
    /// id it maps it by. Spaces that have gone are pruned on the way.
    ///
    /// The list is copied and its lock let go before any space is visited, and
    /// the references come back to be dropped by the caller with no lock held.
    ///
    /// # Errors
    ///
    /// [`AllocError`] when there is no memory for the list.
    fn mapped_by(&self, except: Option<&AddressSpace>) -> Result<Vec<Visit>, AllocError> {
        let mut mappers = self.mappers.lock();
        mappers.retain(|mapper| mapper.space.strong_count() > 0);
        let mut visits = crate::fallible::try_with_capacity(mappers.len())?;
        let found = mappers
            .iter()
            .filter(|mapper| {
                except.is_none_or(|space| !core::ptr::eq(mapper.space.as_ptr(), space))
            })
            .filter_map(|mapper| Some((mapper.space.upgrade()?, mapper.object)));
        for (space, object) in found {
            // NOALLOC: room for every mapper was had above.
            visits.push(Visit {
                space,
                object,
                forgotten: false,
                copies: None,
            });
        }
        Ok(visits)
    }

    /// Phase two without a list: visit each space that maps this object, but
    /// `except`, one at a time, and run each one's shootdown before the next.
    ///
    /// The mapper list may change between visits, since its lock is let go
    /// for each, so the walk goes in order of a key that does not move -- the
    /// space's address and the id -- and each step takes the least key past
    /// the last one visited. A mapper there all along is visited exactly once;
    /// one attached meanwhile cannot reach the frames, which were out of the
    /// object before it came. Never inlined, as [`forget_together`] is not.
    #[inline(never)]
    fn forget_one_at_a_time(
        &self,
        except: Option<&AddressSpace>,
        runs: &[(u64, u64)],
        from: Option<&Vmo>,
    ) {
        let mut after = None;
        while let Some((space, object)) = self.next_mapper(except, after) {
            after = Some((Arc::as_ptr(&space).addr(), object));
            let mut pages = TlbPages::new();
            if let Some((cpus, copies)) = space.forget_runs(object, runs, &mut pages, from) {
                smp::flush_tlb_pages(&cpus, &mut pages);
                space.flushed();
                if let Some(copies) = copies {
                    copies.finish();
                }
            }
        }
    }

    /// The live mapper, but `except`, with the least key past `after`: see
    /// [`Vmo::forget_one_at_a_time`].
    fn next_mapper(
        &self,
        except: Option<&AddressSpace>,
        after: Option<(usize, u64)>,
    ) -> Option<(Arc<AddressSpace>, u64)> {
        let mappers = self.mappers.lock();
        mappers
            .iter()
            .filter(|mapper| {
                except.is_none_or(|space| !core::ptr::eq(mapper.space.as_ptr(), space))
            })
            .map(|mapper| ((mapper.space.as_ptr().addr(), mapper.object), mapper))
            .filter(|&(key, _)| after.is_none_or(|after| key > after))
            .filter(|(_, mapper)| mapper.space.strong_count() > 0)
            .min_by_key(|&(key, _)| key)
            .and_then(|(_, mapper)| Some((mapper.space.upgrade()?, mapper.object)))
    }
}

/// One address space phase two asks, and what came of asking.
struct Visit {
    /// The space.
    space: Arc<AddressSpace>,
    /// The id it maps the object by.
    object: u64,
    /// Whether it took translations down, so that its shootdown is counted
    /// pending until [`AddressSpace::flushed`].
    forgotten: bool,
    /// What a cut took out of its shadow, to be released after the
    /// shootdown.
    copies: Option<ShadowCopies>,
}

/// Phase two with the list: ask every space in `visits`, then one shootdown
/// for all of them and `own`'s, then release what cuts took. Never inlined: its
/// set of pages would stand below [`Vmo::mapped_by`]'s allocation, which is the
/// deepest thing a retirement asks (F-107).
#[inline(never)]
fn forget_together(
    mut visits: Vec<Visit>,
    runs: &[(u64, u64)],
    mut own: Option<Own<'_>>,
    from: Option<&Vmo>,
) {
    let mut cpus = CpuSet::empty();
    let mut pages = TlbPages::new();
    if let Some((own_cpus, own_pages)) = own.as_mut().and_then(|own| own.shootdown.as_mut()) {
        smp::add_cpus(&mut cpus, own_cpus);
        pages.add_all(own_pages);
    }
    for visit in &mut visits {
        if let Some((theirs, copies)) =
            visit
                .space
                .forget_runs(visit.object, runs, &mut pages, from)
        {
            smp::add_cpus(&mut cpus, &theirs);
            visit.forgotten = true;
            visit.copies = copies;
        }
    }

    smp::flush_tlb_pages(&cpus, &mut pages);

    for visit in &visits {
        if visit.forgotten {
            visit.space.flushed();
        }
    }
    if let Some(own) = own
        && own.shootdown.is_some()
    {
        own.space.flushed();
    }
    // What a cut took out of private mappings' shadows. Their translations
    // were among the addresses the shootdown above reached, so after it
    // nothing reaches them. The spaces are dropped here with no lock held:
    // the last reference to a space that exited meanwhile may be one of
    // these, and dropping it detaches it from this object's list.
    for visit in visits {
        if let Some(copies) = visit.copies {
            copies.finish();
        }
    }
}

/// Run `own`'s shootdown, if it still has one to run, on its own.
fn own_shootdown(own: Option<Own<'_>>) {
    if let Some(mut own) = own
        && let Some((cpus, pages)) = own.shootdown.as_mut()
    {
        smp::flush_tlb_pages(cpus, pages);
        own.space.flushed();
    }
}

/// What a cut took out of a private mapping's shadow, for
/// [`AddressSpace::forget_runs`]'s caller to give back after its shootdown.
#[derive(Debug)]
pub(crate) struct ShadowCopies {
    /// The shadow.
    pub(crate) shadow: Arc<Vmo>,
    /// Its pages from `first` on, taken out -- or `None` if there was no
    /// memory to list them, and they are decommitted after instead.
    pub(crate) taken: Option<Retired>,
    /// The first page the cut takes.
    pub(crate) first: u64,
}

impl ShadowCopies {
    /// Give the copies back, once no processor can reach them.
    fn finish(self) {
        match self.taken {
            Some(taken) => {
                for (_, frame) in taken.frames {
                    let _ = mm::release_frame(frame);
                }
            }
            // Through all three phases of the shadow's own: its one mapper
            // took its translations down already, so this only releases.
            None => {
                let _ = self.shadow.decommit_from(self.first);
            }
        }
    }
}

impl Vmo {
    /// Make the object at least `pages` pages long.
    ///
    /// What `mremap` growing a shared mapping does to the object behind it,
    /// as Linux grows the shmem file behind `MAP_SHARED | MAP_ANONYMOUS`. The
    /// new pages are uncommitted, so they read as zeros and cost nothing until
    /// touched. Never shrinks: another mapping of the object may still reach
    /// the pages a shorter length would put out of range.
    pub fn grow_to(&self, pages: u64) {
        // A pager-backed object keeps the size its pager made it at: pages
        // past it are nobody's to supply.
        if self.is_pager_backed() {
            return;
        }
        // SEAL: refused
        let state = self.pages.lock();
        // A sealed object's length is in its digest (H.MEM.29).
        if state.sealed {
            return;
        }
        let _ = self.len.fetch_max(pages, Ordering::Relaxed);
    }

    /// Move `count` pages of `from`, starting at page `first`, into this
    /// object at pages `0..count`, and hand back what `from` must still have
    /// forgotten.
    ///
    /// Moved, not copied or shared: each frame leaves `from`'s list and joins
    /// this one with the reference it already had, so no page is allocated,
    /// copied or released. What `mremap` does with a private mapping it
    /// resizes, so that the region can be given an object of its own length
    /// without the cost of its contents. A frame a `fork` child still shares
    /// keeps its count above one, and the moved region keeps its
    /// copy-on-write marking, so the next write copies it as it would have.
    ///
    /// The [`Retired`] names the pages that left `from`, which every other
    /// space mapping `from` must forget — not for this object's sake but for
    /// its own: when this object later releases one of them, it asks only the
    /// spaces that map *it*. It releases nothing; give it to `from`'s
    /// [`Vmo::retire`] once the caller's lock is gone.
    ///
    /// Pages past this object's end stay in `from`. `from` must not be this
    /// object: the two locks are taken one after the other, never together.
    ///
    /// # Errors
    ///
    /// [`Unmoved::Held`], moving nothing, if any page of the range is held. A
    /// device reaches a held page at its frame, and a mapping moved to a new
    /// object would fault in a different frame at the same place: the program
    /// and the device would silently stop sharing the page. Leaving the held
    /// page behind in `from` is exactly that split, so the whole move is
    /// refused rather than part of it, as a held page's `replace` is.
    pub(crate) fn adopt_pages(
        &self,
        from: &Vmo,
        first: u64,
        count: u64,
    ) -> Result<Retired, Unmoved> {
        let count = count.min(self.len_pages());
        let end = first.saturating_add(count);
        let moved = {
            // SEAL: read
            let source = from.pages.lock();
            if source.sealed {
                return Err(Unmoved::Held(HeldPage { index: first }));
            }
            if let Some((&index, _)) = source.held.range(first..end).next() {
                return Err(Unmoved::Held(HeldPage { index }));
            }
            let listed = source.frames.range(first..end).count();
            let mut moved =
                crate::fallible::try_filled((0, 0), listed).map_err(|_| Unmoved::NoMemory)?;
            for (slot, (&index, &frame)) in moved.iter_mut().zip(source.frames.range(first..end)) {
                *slot = (index, frame);
            }
            moved
        };
        // Named here as well as in `from` until `release_moved`: nothing but
        // the caller, under its space's lock, can reach either object's list
        // meanwhile, and this one is emptied again if the move goes no
        // further.
        // SEAL: sourced, the object just made here that nothing has sealed.
        let mut pages = self.pages.lock();
        for &(index, frame) in &moved {
            if pages.frames.try_insert(index - first, frame).is_err() {
                drop(pages.frames.take_all());
                return Err(Unmoved::NoMemory);
            }
        }
        Ok(Retired {
            frames: moved,
            release: false,
        })
    }

    /// Finish [`Vmo::adopt_pages`] on the object the pages came from: take
    /// them out of its list, now that the new object names them. Allocates
    /// nothing.
    pub(crate) fn release_moved(&self, moved: &Retired) {
        // SEAL: sourced, after `adopt_pages` refused a sealed `from`.
        let mut pages = self.pages.lock();
        for &(index, _) in &moved.frames {
            let _ = pages.frames.remove(index);
        }
    }

    /// Undo [`Vmo::adopt_pages`] on the object the pages went to, for an
    /// `mremap` that fails after it: forget them, without releasing them,
    /// since the object they came from still names every one.
    pub(crate) fn disown_pages(&self) {
        // SEAL: sourced, the object `adopt_pages` made.
        let named = self.pages.lock().frames.take_all();
        drop(named);
    }

    /// [`Vmo::raise_writable_region`]'s refusal, for the boot check.
    #[doc(hidden)]
    pub fn raise_writable_for_check(&self) -> Result<(), VmoError> {
        self.raise_writable_region()
    }

    /// Freeze with no hash, as a seal stands between its two steps, for the
    /// boot check alone.
    #[cfg(not(ferrix_load_built = "lift"))]
    #[doc(hidden)]
    #[cfg(not(ferrix_load_built = "lift"))]
    pub fn freeze_for_check(&self) -> Result<(), &'static str> {
        if !crate::boot_checks::run() {
            return Err("an object is frozen so only while boot checks run");
        }
        // SEAL: read
        self.pages.lock().sealed = true;
        Ok(())
    }

    /// Whether [`Vmo::seal`] has frozen this object.
    pub fn is_sealed(&self) -> bool {
        // SEAL: read
        self.pages.lock().sealed
    }

    /// The object's digest, once sealed and hashed.
    pub fn digest(&self) -> Option<[u8; 32]> {
        *self.digest.lock()
    }

    /// One more region by handle whose ceiling holds `WRITE`.
    ///
    /// # Errors
    ///
    /// [`VmoError::Sealed`], with nothing counted.
    pub(crate) fn raise_writable_region(&self) -> Result<(), VmoError> {
        // SEAL: refused
        let pages = self.pages.lock();
        if pages.sealed {
            return Err(VmoError::Sealed);
        }
        let _ = self.writable_regions.fetch_add(1, Ordering::AcqRel);
        Ok(())
    }

    /// One fewer. Called once the region's translations are gone everywhere
    /// (phase three of an unmap, or the space's end).
    pub(crate) fn lower_writable_region(&self) {
        // SEAL: read
        let _pages = self.pages.lock();
        let _ = self.writable_regions.fetch_sub(1, Ordering::AcqRel);
    }

    /// Seal the object: commit every page, freeze it, and compute its digest
    /// over its length and its frames (`docs/microkernel/K14.md` §2). The
    /// order is commit, freeze, hash, store; the caller replaces its handle
    /// after. No path after the freeze can fail or wait: the hash takes no
    /// lock and no memory, and a kill takes effect only on return to user, so
    /// a sealed object never stays unhashed.
    ///
    /// # Errors
    ///
    /// [`SealRefusal`], with the object unfrozen. Pages committed for a
    /// refused seal stay committed, as a write would have left them.
    pub fn seal(&self) -> Result<[u8; 32], SealRefusal> {
        if self.source.is_some()
            || self.coherent.load(Ordering::Acquire)
            || self.combining.load(Ordering::Acquire)
            || self.kernel_view.load(Ordering::Acquire)
            || !self.is_anonymous()
        {
            return Err(SealRefusal::Kind);
        }
        let len = self.len_pages();
        if len > SEAL_MAX_PAGES {
            return Err(SealRefusal::TooLong);
        }
        for index in 0..len {
            let _ = self.commit(index).map_err(|why| match why {
                VmoError::Sealed => SealRefusal::Already,
                _ => SealRefusal::NoMemory,
            })?;
        }
        // Room first: nothing fails once `sealed` is set (MEMORY-AND-TIMING 2.2ah).
        let mut frames = Vec::new();
        frames
            .try_reserve_exact(usize::try_from(len).map_err(|_| SealRefusal::TooLong)?)
            .map_err(|_| SealRefusal::NoMemory)?;
        {
            // The kinds again, under the lock that sets them: read above with no
            // lock, each could have changed since.
            let _mappers = self.mappers.lock();
            if self.coherent.load(Ordering::Acquire)
                || self.combining.load(Ordering::Acquire)
                || self.kernel_view.load(Ordering::Acquire)
            {
                return Err(SealRefusal::Kind);
            }
            // SEAL: read
            let mut state = self.pages.lock();
            if state.sealed {
                return Err(SealRefusal::Already);
            }
            if self.len_pages() != len || state.frames.len() as u64 != len {
                return Err(SealRefusal::Busy);
            }
            if !state.held.is_empty()
                || self.writable_regions.load(Ordering::Acquire) != 0
                || self.shared_may_write.load(Ordering::Acquire) != 0
            {
                return Err(SealRefusal::Busy);
            }
            if state
                .frames
                .values()
                .any(|&frame| mm::frame_references(frame) > 1)
            {
                return Err(SealRefusal::Shared);
            }
            state.sealed = true;
            // The frames' order is the page order; the list cannot change now.
            // NOALLOC: room for `len` was had before the locks, and it is `len` long.
            frames.extend(state.frames.values().copied());
        }
        // No lock from here on, and none of a caller's: the hash runs long,
        // and is preemptible (K14.10). What the boot check reads.
        SEAL_PREEMPT_COUNT.store(
            crate::sched::locks_here().map_or(u32::MAX, |(_, held, _)| held),
            Ordering::Relaxed,
        );
        let mut hash = ferrix_sha256::Sha256::new();
        hash.update(&self.len_bytes().to_le_bytes());
        for frame in frames {
            // SAFETY: (FRAME) the frame is this object's and, frozen, stays
            // so and unchanged for as long as the object lives; the direct map
            // covers every frame; the slice is one page.
            let page = unsafe {
                core::slice::from_raw_parts(
                    mm::direct_map(frame * PAGE_SIZE) as *const u8,
                    PAGE_SIZE as usize,
                )
            };
            hash.update(page);
        }
        let digest = hash.finish();
        *self.digest.lock() = Some(digest);
        Ok(digest)
    }

    /// Validate the page span and reserve its frame list before locking pages.
    fn prepare_hold(&self, first: u64, pages: u64) -> Result<(u64, usize, Vec<Frame>), VmoError> {
        let len = self.len_pages();
        let end = first
            .checked_add(pages)
            .filter(|&end| pages > 0 && end <= len)
            .ok_or(VmoError::OutOfRange {
                index: first,
                pages: len,
            })?;
        let count = usize::try_from(pages).map_err(|_| VmoError::OutOfMemory)?;
        let mut frames = Vec::new();
        frames
            .try_reserve_exact(count)
            .map_err(|_| VmoError::OutOfMemory)?;
        Ok((end, count, frames))
    }

    /// [`Vmo::hold`] for a device that only reads: a sealed object's pages
    /// may be held so, since nothing changes (`L.mm.113`). They are held as
    /// they are: a sealed frame is never written, so a sharer's copy on write
    /// reaches nothing of it.
    ///
    /// # Errors
    ///
    /// As [`Vmo::hold`].
    pub fn hold_read(self: &Arc<Self>, first: u64, pages: u64) -> Result<Held, VmoError> {
        if !self.is_sealed() {
            return self.hold(first, pages);
        }
        let (end, _, mut frames) = self.prepare_hold(first, pages)?;
        // SEAL: read
        let mut state = self.pages.lock();
        if (first..end).any(|index| state.held.get(&index) == Some(&u32::MAX)) {
            return Err(VmoError::OutOfMemory);
        }
        for index in first..end {
            // Absent only after a machine check took the page: nothing to hold.
            let frame = *state.frames.get(&index).ok_or(VmoError::Sealed)?;
            // NOALLOC: `frames` was given room for every page above.
            frames.push(frame);
        }
        state.count_held(first, end)?;
        drop(state);
        Ok(Held {
            vmo: Arc::clone(self),
            first,
            frames,
            #[cfg(ferrix_personality = "user")]
            counted: AtomicBool::new(false),
        })
    }

    /// Hold `pages` pages from `first` in place, for a device to be given
    /// their addresses.
    ///
    /// Each page is committed, and copied first if a `fork` left it shared,
    /// so that the frame a device reads and writes is the one this object
    /// names and no one else's. While a [`Held`] for a page lives, the page
    /// keeps that frame: decommitting skips it, a copy-on-write replace is
    /// refused, a `fork` copies it rather than sharing it, and `mremap`
    /// refuses to move it. Holds nest; a page goes back to ordinary when the
    /// last one is dropped.
    ///
    /// A copied page's shared original leaves in three phases, so a mapping
    /// that still reached the original faults the held copy in: the program
    /// and the device see one page.
    ///
    /// The guard keeps the object alive, and with it every frame it holds, so
    /// forgetting a guard — what a caller does when a device may still hold
    /// the addresses — keeps the frames out of the allocator for good.
    ///
    /// Must not be called holding a spin lock.
    ///
    /// # Errors
    ///
    /// [`VmoError::OutOfRange`] for no pages or a range past the end, and
    /// [`VmoError::OutOfMemory`] when a frame cannot be had. Pages committed
    /// before a failure stay committed, as [`Vmo::commit`] would leave them,
    /// and none is held.
    #[cfg(ferrix_personality = "user")]
    pub fn hold_whole_on_payer(self: &Arc<Self>) -> Result<Held, VmoError> {
        let pages = self.len_pages();
        let payer = self.charge.owner();
        crate::object::quota::charging_own(|| {
            crate::object::quota::charging_to(payer, || {
                for index in 0..pages {
                    let _ = self.commit(index)?;
                }
                self.hold(0, pages)
            })
        })
        .inspect(|held| {
            let _ = SERVER_HELD_PAGES.fetch_add(held.frames.len() as u64, Ordering::Relaxed);
            held.counted.store(true, Ordering::Relaxed);
        })
    }

    /// Every page in `first..first + pages` held: the frame of each, exclusive.
    ///
    /// # Errors
    ///
    /// As it says: a range past the object, a sealed one, or no memory.
    pub fn hold(self: &Arc<Self>, first: u64, pages: u64) -> Result<Held, VmoError> {
        let (end, count, mut frames) = self.prepare_hold(first, pages)?;

        // Room for every original a copy could displace, before any is.
        let mut displaced = Retired::with_room(count).map_err(|_| VmoError::OutOfMemory)?;
        let outcome = {
            // SEAL: refused
            let mut state = self.pages.lock();
            if state.sealed {
                return Err(VmoError::Sealed);
            }
            if (first..end).any(|index| state.held.get(&index) == Some(&u32::MAX)) {
                return Err(VmoError::OutOfMemory);
            }
            let outcome = (first..end).try_for_each(|index| {
                // NOALLOC: `frames` was given room for every page above.
                frames.push(state.unshared(index, &mut displaced)?);
                Ok(())
            });
            outcome.and_then(|()| state.count_held(first, end))
        };
        // Whatever was copied before a failure is copied all the same, and
        // its original has to leave properly either way.
        if !displaced.is_empty() {
            self.retire(displaced, None);
        }
        outcome?;

        Ok(Held {
            vmo: Arc::clone(self),
            first,
            frames,
            #[cfg(ferrix_personality = "user")]
            counted: AtomicBool::new(false),
        })
    }
}

impl Pages {
    /// The frame page `index` can be held at: its own if nobody else holds a
    /// reference to it, or an exclusive copy otherwise, with the shared
    /// original put in `displaced` to be retired.
    fn unshared(&mut self, index: u64, displaced: &mut Retired) -> Result<Frame, VmoError> {
        if let Some(frame) = self
            .frames
            .get(&index)
            .copied()
            .filter(|&frame| mm::frame_references(frame) <= 1)
        {
            return Ok(frame);
        }
        // The displaced original needs room in the list before it leaves this
        // one (finding F-23); `hold` made room for every page.
        if !displaced.has_room() {
            return Err(VmoError::OutOfMemory);
        }
        let (frame, shared) = self.exclusive(index)?;
        if let Some(shared) = shared {
            displaced.record(index, shared);
        }
        Ok(frame)
    }

    /// Count one more hold on every page of `first..end`. On running out of
    /// memory part-way, the counts already raised go back down, and nothing
    /// is held.
    fn count_held(&mut self, first: u64, end: u64) -> Result<(), VmoError> {
        for index in first..end {
            if let Some(count) = self.held.get_mut(&index) {
                *count += 1;
            } else if crate::fallible::insert(&mut self.held, index, 1).is_err() {
                self.uncount_held(first, index);
                return Err(VmoError::OutOfMemory);
            }
        }
        Ok(())
    }

    /// Undo [`Pages::count_held`] for `first..end`.
    fn uncount_held(&mut self, first: u64, end: u64) {
        for index in first..end {
            match self.held.get_mut(&index) {
                Some(1) => {
                    let _ = self.held.remove(&index);
                }
                Some(count) => *count -= 1,
                None => {}
            }
        }
    }

    /// The frame page `index` can be written through without anyone else
    /// seeing it: a zeroed one if the page has none, or a copy of the one a
    /// `fork` left it sharing — which is taken out and handed back second,
    /// still referenced, for the caller to retire.
    fn exclusive(&mut self, index: u64) -> Result<(Frame, Option<Frame>), VmoError> {
        // The section first, so that the frame is not had and then lost.
        let held = crate::fallible::reserve().map_err(|_| VmoError::OutOfMemory)?;
        let fresh = mm::allocate_user_frame().ok_or(VmoError::OutOfMemory)?;
        match self.frames.insert_held(&held, index, fresh) {
            Some(shared) => {
                mm::copy_frame(fresh, shared);
                Ok((fresh, Some(shared)))
            }
            None => {
                mm::zero_frame(fresh);
                Ok((fresh, None))
            }
        }
    }

    /// [`Vmo::commit_run`]'s insert, under the lock: every page of
    /// `first..first + pages` absent, then each given its frame of the run
    /// from `block`, or none of them if one cannot be recorded.
    fn insert_run(&mut self, first: u64, block: Frame, pages: u64) -> Result<Frame, RunError> {
        let end = first.saturating_add(pages);
        if self.frames.range(first..end).next().is_some() {
            return Err(RunError::Committed);
        }
        let done = (0..pages)
            .take_while(|&page| self.frames.try_insert(first + page, block + page).is_ok())
            .count() as u64;
        if done == pages {
            return Ok(block);
        }
        // Under the same lock nobody has seen them: out again.
        for page in 0..done {
            let _ = self.frames.remove(first + page);
        }
        Err(RunError::OutOfMemory)
    }

    /// [`Vmo::give_back_run`]'s take, under the lock: from page `from` of the
    /// run's `pages`, each page that still holds the run's frame and is not
    /// held, into `out` until it is full. How many were taken, and the page
    /// to go on from.
    #[inline(always)]
    fn take_ours(
        &mut self,
        first: u64,
        block: Frame,
        (from, pages): (u64, u64),
        out: &mut [(u64, Frame)],
    ) -> (usize, u64) {
        let mut taken = 0;
        let mut page = from;
        while page < pages && taken < out.len() {
            let index = first + page;
            let ours =
                self.frames.get(&index) == Some(&(block + page)) && !self.held.contains_key(&index);
            let frame = if ours {
                self.frames.remove(index)
            } else {
                None
            };
            if let (Some(frame), Some(slot)) = (frame, out.get_mut(taken)) {
                *slot = (index, frame);
                taken += 1;
            }
            page += 1;
        }
        (taken, page)
    }

    /// Take the committed pages of `first..end` that are not held out of
    /// this list, lowest first, into `out` until it is full: how many were
    /// taken, and the page to go on from if any are left. With `clean_only`,
    /// skip dirty and awaiting-clean pages under the same lock. Allocates nothing:
    /// a map's `remove` never does. Inlined, as it was before the counts
    /// were kept: it sits on a task's deepest path (`check-stack-depth`).
    #[inline(always)]
    fn take_into(
        &mut self,
        first: u64,
        end: u64,
        out: &mut [(u64, Frame)],
        clean_only: bool,
    ) -> (usize, Option<u64>) {
        let mut taken = 0;
        let mut from = first;
        while from < end {
            let Some(index) = self
                .frames
                .range(from..end)
                .map(|(&index, _)| index)
                .find(|index| {
                    !self.held.contains_key(index)
                        && (!clean_only || !self.states.contains_key(index))
                })
            else {
                return (taken, None);
            };
            let Some(slot) = out.get_mut(taken) else {
                return (taken, Some(index));
            };
            if let Some(frame) = self.frames.remove(index) {
                if !clean_only {
                    let _ = self.states.remove(&index);
                }
                *slot = (index, frame);
                taken += 1;
            }
            from = index.saturating_add(1);
        }
        (taken, None)
    }

    /// [`Pages::take_into`] for reclaim: only a page that is neither held nor
    /// Dirty nor awaiting-clean. Looked at under the hold a write fault marks a
    /// page under, so one marked first stays, and one taken first faults in again
    /// from the file, as it holds it (K3b).
    #[inline(always)]
    fn take_clean_into(
        &mut self,
        first: u64,
        end: u64,
        out: &mut [(u64, Frame)],
    ) -> (usize, Option<u64>) {
        self.take_into(first, end, out, true)
    }
}

/// How many pages [`Vmo::hold_whole_on_payer`] holds now, for the row that holds a dead
/// driver's to going back (BTRFSD H.4): a dead job's charge ends with it, so no job's figure
/// shows a hold left behind.
#[cfg(ferrix_personality = "user")]
static SERVER_HELD_PAGES: AtomicU64 = AtomicU64::new(0);

/// See [`SERVER_HELD_PAGES`].
#[cfg(ferrix_personality = "user")]
pub fn server_held_pages() -> u64 {
    SERVER_HELD_PAGES.load(Ordering::Relaxed)
}

/// Pages of a VMO held in place, from [`Vmo::hold`]. Dropping it lets them go.
#[derive(Debug)]
pub struct Held {
    /// The object, kept alive with its frames.
    vmo: Arc<Vmo>,
    /// The first page held.
    first: u64,
    /// The frame holding each page, in page order.
    frames: Vec<Frame>,
    /// Counted in [`SERVER_HELD_PAGES`].
    #[cfg(ferrix_personality = "user")]
    counted: AtomicBool,
}

impl Held {
    /// The frame holding each page, in page order.
    pub fn frames(&self) -> &[Frame] {
        &self.frames
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let end = self.first.saturating_add(self.frames.len() as u64);
        // SEAL: read
        self.vmo.pages.lock().uncount_held(self.first, end);
        #[cfg(ferrix_personality = "user")]
        if self.counted.load(Ordering::Relaxed) {
            let _ = SERVER_HELD_PAGES.fetch_sub(self.frames.len() as u64, Ordering::Relaxed);
        }
    }
}

impl Drop for Vmo {
    /// Give every committed page back.
    ///
    /// Through [`crate::mm::release_frame`] rather than the allocator's
    /// `deallocate`, because a page this object shares with another is not
    /// this object's alone to free — the allocator refuses that, and the
    /// refusal is the point.
    ///
    /// No shootdown: an object is dropped when the last space naming it lets
    /// it go, and every space takes its translations of an object down, and
    /// waits for their shootdown, before it does.
    fn drop(&mut self) {
        #[cfg(ferrix_checks = "on")]
        let reclaimable = self.reclaimable();
        if let Some(share) = self.pages.get_mut().share.as_mut() {
            // Made with its source's answer, which no source changes.
            #[cfg(ferrix_checks = "on")]
            if share.reclaimable() != reclaimable {
                crate::panic::fatal!(
                    crate::panic::catalog::CACHE_COUNT_BROKEN,
                    "kept cache counts: a source's reclaimable answer changed in its object's life"
                );
            }
            share.take_back();
        }
        self.pages.get_mut().frames.dropping();
        for frame in self.pages.get_mut().frames.values() {
            let _ = mm::release_frame(*frame);
        }
    }
}

/// A check's hook inside the item, at a point no program can aim at, as
/// `arch::CheckHook` is for stage 9: [`Vmo::reclaim_clean`] calls it with
/// the object between the source's answer and the take, where stage 12's
/// check makes and writes a shared mapping (`fs::btrfs_write_check`). Only
/// that check arms it, it disarms it before it returns, and the boot stops
/// (FX-0908) if it is still armed after.
#[derive(Debug)]
pub struct ReclaimHook {
    /// The check that armed it, for the boot check's message.
    pub armed_by: &'static str,
    /// What it does there.
    pub run: fn(&Vmo),
}

/// The hook [`Vmo::reclaim_clean`] calls, if a check armed one: a leaf lock,
/// held to copy the `Option` out and never while the hook runs, once a
/// reclaim of one object's chunk.
static RECLAIM_HOOK: SpinLock<Option<&'static ReclaimHook>> = SpinLock::new(None);

/// Arm `hook` in [`Vmo::reclaim_clean`]: stage 12's check only.
pub fn arm_reclaim_hook(hook: &'static ReclaimHook) {
    *RECLAIM_HOOK.lock() = Some(hook);
}

/// Disarm it.
pub fn disarm_reclaim_hook() {
    *RECLAIM_HOOK.lock() = None;
}

/// The check that armed the hook, if one still has: for the boot check
/// before init (`main.rs`'s `require_hooks_disarmed`).
pub fn reclaim_hook_armed_by() -> Option<&'static str> {
    RECLAIM_HOOK.lock().map(|hook| hook.armed_by)
}

/// Run the hook, if armed, with no lock held.
fn run_reclaim_hook(vmo: &Vmo) {
    let hook = *RECLAIM_HOOK.lock();
    if let Some(hook) = hook {
        (hook.run)(vmo);
    }
}

// CHECKS-ONLY: object/blocks_check.rs
/// A check's hook in [`Vmo::commit_blocks`], between a block's probe and its
/// [`Vmo::commit_run`], where `object::check`'s `PIN_BLOCKS` check commits a
/// page of the block to make the race deterministic. Armed and disarmed as
/// [`ReclaimHook`] is, and the boot stops (FX-0908) if it is left armed.
#[derive(Debug)]
pub struct BlockHook {
    /// The check that armed it, for the boot check's message.
    pub armed_by: &'static str,
    /// What it does there: the object, the block's first page and its length.
    pub run: fn(&Vmo, u64, u64),
}

/// The hook [`Vmo::commit_blocks`] calls, if a check armed one: a leaf lock,
/// held to copy the `Option` out and never while the hook runs.
static BLOCK_HOOK: SpinLock<Option<&'static BlockHook>> = SpinLock::new(None);

// CHECKS-ONLY: object/blocks_check.rs
/// Arm `hook` in [`Vmo::commit_blocks`]: the `PIN_BLOCKS` check only.
pub fn arm_block_hook(hook: &'static BlockHook) {
    *BLOCK_HOOK.lock() = Some(hook);
}

// CHECKS-ONLY: object/blocks_check.rs
/// Disarm it.
pub fn disarm_block_hook() {
    *BLOCK_HOOK.lock() = None;
}

/// The check that armed the hook, if one still has (`require_hooks_disarmed`).
pub fn block_hook_armed_by() -> Option<&'static str> {
    BLOCK_HOOK.lock().map(|hook| hook.armed_by)
}

/// Run the hook, if armed, with no lock held.
fn run_block_hook(vmo: &Vmo, first: u64, pages: u64) {
    let hook = *BLOCK_HOOK.lock();
    if let Some(hook) = hook {
        (hook.run)(vmo, first, pages);
    }
}

/// Write back and invalidate `frame`'s cache lines through the direct map,
/// for a write-combining object (`L.user.133`).
fn flush_frame(frame: Frame) {
    crate::arch::flush_cache_lines(mm::direct_map(frame * PAGE_SIZE), PAGE_SIZE);
}

/// What [`Vmo::write_paged`] found.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PagedWrite {
    /// Written, and the page is Dirty.
    Done,
    /// The page is absent: the pager is to be asked for it.
    Absent,
    /// The page is Clean or awaiting-clean in a trap-dirty object: the pager
    /// is to be asked to let it be written.
    NeedsDirty,
}

/// The runs [`Vmo::dirty_runs`] lists: first page, length, state.
pub(crate) type DirtyRuns = Vec<(u64, u64, PageState)>;

/// What [`Vmo::dirty_runs`] lists at most in one call.
pub(crate) const DIRTY_RUNS_MAX: usize = 256;

/// A pager-backed object's pages (`docs/microkernel/K3.md` §2.5 to §2.8).
/// Each takes the pages lock alone, and none is called with another VMO's
/// lock held.
impl Vmo {
    /// How many pages from `index` on are absent, at most `max` and never
    /// past the end; 0 when `index` is present.
    pub(crate) fn absent_run(&self, index: u64, max: u64) -> u64 {
        let len = self.len_pages();
        if index >= len {
            return 0;
        }
        let end = index.saturating_add(max).min(len);
        // SEAL: read
        let pages = self.pages.lock();
        match pages.frames.range(index..end).next() {
            Some((&present, _)) => present - index,
            None => end - index,
        }
    }

    /// Page `index`'s state.
    pub fn page_state(&self, index: u64) -> PageState {
        // SEAL: read
        state_of(&self.pages.lock(), index)
    }

    /// Whether a mapping may write page `index` in place: any page of an
    /// object that is not pager-backed, and only a Dirty page of one that is.
    /// A Clean page is never mapped writable, so that its first write faults
    /// and is seen (H.MEM.23).
    pub(crate) fn writable_page(&self, index: u64) -> bool {
        !self.tracks_dirty() || self.page_state(index) == PageState::Dirty
    }

    /// Make present page `index` Dirty, from Clean or awaiting-clean: the
    /// kernel's own mark, for an object that does not trap dirty. `Ok(false)`
    /// for an absent page.
    ///
    /// # Errors
    ///
    /// [`VmoError::OutOfMemory`] with no room to record it.
    pub(crate) fn mark_dirty(&self, index: u64) -> Result<bool, VmoError> {
        // SEAL: sourced, a pager-backed object's, which no seal takes.
        let mut pages = self.pages.lock();
        if !pages.frames.contains_key(&index) {
            return Ok(false);
        }
        let _ = crate::fallible::insert(&mut pages.states, index, PageState::Dirty)
            .map_err(|_| VmoError::OutOfMemory)?;
        Ok(true)
    }

    /// Write `data` into present page `index` at `offset`, marking it Dirty:
    /// `vmo_write` into a pager-backed object, under one hold of the pages
    /// lock, as [`Vmo::commit_and_write`] writes. Nothing is committed here:
    /// an absent page is the pager's. With `traps`, a page that is not Dirty
    /// already is left for the pager to allow first.
    ///
    /// # Errors
    ///
    /// As [`Vmo::write_page`].
    pub fn write_paged(
        &self,
        index: u64,
        offset: usize,
        data: &[u8],
        traps: bool,
    ) -> Result<PagedWrite, VmoError> {
        self.check_span(index, offset, data.len())?;
        // SEAL: refused
        let mut pages = self.pages.lock();
        if pages.sealed {
            return Err(VmoError::Sealed);
        }
        let Some(&frame) = pages.frames.get(&index) else {
            return Ok(PagedWrite::Absent);
        };
        if traps && state_of(&pages, index) != PageState::Dirty {
            return Ok(PagedWrite::NeedsDirty);
        }
        let _ = crate::fallible::insert(&mut pages.states, index, PageState::Dirty)
            .map_err(|_| VmoError::OutOfMemory)?;
        let at = mm::direct_map(frame * PAGE_SIZE) as usize + offset;
        // SAFETY: (FRAME) the frame is this object's and held under its lock:
        // a pager-backed object is mapped shared only, and a supply refuses a
        // frame anyone else holds, so nobody shares it; `check_span` kept the
        // write inside the page; the direct map is writable for all of RAM.
        unsafe { core::ptr::copy_nonoverlapping(data.as_ptr(), at as *mut u8, data.len()) };
        Ok(PagedWrite::Done)
    }

    /// Move pages `[aux_first, aux_first + count)` of `aux` into the pages
    /// `[first, first + count)` this object lacks (`pager_supply`, K3.md
    /// §2.7); how many moved. A page this object holds is skipped and stays
    /// in `aux`.
    ///
    /// Every page of the aux range must be committed, held by no device and
    /// referenced by no other object (a `fork` copy): a frame someone else
    /// reaches would be shared with every mapper of this one. The moved
    /// frames leave `aux`'s list, then every mapper of `aux` forgets them
    /// with one shootdown, and only then do they join this object, so no
    /// translation of `aux` reaches a page a client of this object may write.
    /// A frame whose page another supply filled meanwhile is released.
    ///
    /// Never holds two objects' locks at once. Must not be called holding a
    /// spin lock.
    ///
    /// # Errors
    ///
    /// [`SupplyError`]; nothing moved.
    pub fn supply_from(
        &self,
        aux: &Vmo,
        aux_first: u64,
        first: u64,
        count: u64,
    ) -> Result<u64, SupplyError> {
        let inside = |start: u64, len: u64| start.checked_add(count).is_some_and(|end| end <= len);
        if count == 0
            || count > SUPPLY_MAX_PAGES
            || core::ptr::eq(self, aux)
            || !inside(first, self.len_pages())
            || !inside(aux_first, aux.len_pages())
        {
            return Err(SupplyError::Range);
        }
        let wanted = self.absent_in(first, count)?;
        let moved = aux.take_for_supply(aux_first, count, &wanted)?;
        let mut kept: Vec<bool> =
            crate::fallible::try_filled(false, moved.len()).map_err(|_| SupplyError::NoMemory)?;
        // Every mapper of `aux` forgets the moved pages before they are this
        // object's; nothing is released.
        let mut runs = [(0, 0); RUNS];
        let used = runs_of(&moved, &mut runs);
        aux.retire_runs(&[], false, runs.get(..used).unwrap_or(&[]), None, false);
        let supplied = self.put_supplied(
            &moved,
            aux_first.wrapping_neg().wrapping_add(first),
            &mut kept,
        );
        for (&(_, frame), &keep) in moved.iter().zip(kept.iter()) {
            if !keep {
                // Out of every mapping of `aux` since its shootdown, and in
                // no object: the pager's page, lost to a race it made.
                let _ = mm::release_frame(frame);
            }
        }
        Ok(supplied)
    }

    /// The offsets in `[first, first + count)` of the pages this object
    /// lacks, read under its lock alone.
    fn absent_in(&self, first: u64, count: u64) -> Result<Vec<u64>, SupplyError> {
        let room = usize::try_from(count).map_err(|_| SupplyError::Range)?;
        let mut wanted: Vec<u64> =
            crate::fallible::try_with_capacity(room).map_err(|_| SupplyError::NoMemory)?;
        // SEAL: read
        let pages = self.pages.lock();
        for at in (0..count).filter(|at| !pages.frames.contains_key(&(first + at))) {
            // NOALLOC: room for every page of the range.
            let _ = crate::fallible::push_within(&mut wanted, at);
        }
        Ok(wanted)
    }

    /// Take the pages at `wanted` offsets from `aux_first` out of this
    /// object, an aux VMO, for a supply: refused, taking nothing, unless
    /// every page of `[aux_first, aux_first + count)` is committed, held by
    /// no device and referenced by no other object.
    fn take_for_supply(
        &self,
        aux_first: u64,
        count: u64,
        wanted: &[u64],
    ) -> Result<Vec<(u64, Frame)>, SupplyError> {
        let mut moved: Vec<(u64, Frame)> =
            crate::fallible::try_with_capacity(wanted.len()).map_err(|_| SupplyError::NoMemory)?;
        // SEAL: refused
        let mut source = self.pages.lock();
        if source.sealed {
            return Err(SupplyError::BadAux);
        }
        let end = aux_first + count;
        let unshared = |at: u64| {
            source
                .frames
                .get(&at)
                .is_some_and(|&frame| mm::frame_references(frame) <= 1)
        };
        if source.held.range(aux_first..end).next().is_some() || !(aux_first..end).all(unshared) {
            return Err(SupplyError::BadAux);
        }
        for &at in wanted {
            if let Some(frame) = source.frames.remove(aux_first + at) {
                // NOALLOC: room for every wanted page.
                let _ = crate::fallible::push_within(&mut moved, (aux_first + at, frame));
            }
        }
        Ok(moved)
    }

    /// Put each of `moved`, an aux page and its frame, at its index plus
    /// `shift` (modulo 2^64) where this object still lacks it, marking it
    /// Clean and noting it in `kept`; how many went in.
    fn put_supplied(&self, moved: &[(u64, Frame)], shift: u64, kept: &mut [bool]) -> u64 {
        let mut supplied = 0;
        // SEAL: sourced, the pager-backed object being supplied.
        let mut pages = self.pages.lock();
        for (&(aux_index, frame), keep) in moved.iter().zip(kept.iter_mut()) {
            let index = aux_index.wrapping_add(shift);
            if pages.frames.contains_key(&index) || pages.frames.try_insert(index, frame).is_err() {
                continue;
            }
            // Clean, whatever a page once there was.
            let _ = pages.states.remove(&index);
            *keep = true;
            supplied += 1;
        }
        supplied
    }

    /// `PAGER_OP_DIRTY`: the present pages of `[first, first + count)` become
    /// Dirty. `Ok(false)`, changing nothing, if one is absent.
    ///
    /// # Errors
    ///
    /// [`VmoError::OutOfMemory`] with no room to record a mark (those already
    /// made stay: more dirty is safe).
    pub fn dirty_range(&self, first: u64, count: u64) -> Result<bool, VmoError> {
        // SEAL: sourced, a pager-backed object's.
        let mut pages = self.pages.lock();
        let end = first.saturating_add(count);
        if pages.frames.range(first..end).count() as u64 != count {
            return Ok(false);
        }
        for index in first..end {
            let _ = crate::fallible::insert(&mut pages.states, index, PageState::Dirty)
                .map_err(|_| VmoError::OutOfMemory)?;
        }
        Ok(true)
    }

    /// `PAGER_OP_WRITEBACK_BEGIN`: the Dirty pages of `[first, first +
    /// count)` become awaiting-clean, and every mapping of the range loses its
    /// translations, with one shootdown, before this returns, so that a
    /// write after it faults and makes its page Dirty again (H.MEM.23).
    /// How many began. Must not be called holding a spin lock.
    pub fn writeback_begin(&self, first: u64, count: u64) -> u64 {
        let end = first.saturating_add(count);
        let mut began = 0;
        {
            // SEAL: sourced, a pager-backed object's.
            let mut pages = self.pages.lock();
            for (_, state) in pages.states.range_mut(first..end) {
                if *state == PageState::Dirty {
                    *state = PageState::AwaitingClean;
                    began += 1;
                }
            }
        }
        self.retire_runs(&[], false, &[(first, count)], None, false);
        began
    }

    /// `PAGER_OP_WRITEBACK_END`: the awaiting-clean pages of `[first, first +
    /// count)` become Clean; a page written since its write-back began is
    /// Dirty and stays so. How many were cleaned.
    pub fn writeback_end(&self, first: u64, count: u64) -> u64 {
        let end = first.saturating_add(count);
        // SEAL: sourced, a pager-backed object's.
        let mut pages = self.pages.lock();
        let before = pages.states.len();
        pages.states.retain(|index, state| {
            !((first..end).contains(index) && *state == PageState::AwaitingClean)
        });
        (before - pages.states.len()) as u64
    }

    /// `PAGER_OP_DECOMMIT`: take the Clean, unheld pages of `[first, first +
    /// count)` out, in the three phases; Dirty and awaiting-clean pages stay.
    /// How many went. Must not be called holding a spin lock.
    ///
    /// # Errors
    ///
    /// [`AllocError`] with no room to list them; nothing taken.
    pub fn decommit_clean(&self, first: u64, count: u64) -> Result<u64, AllocError> {
        #[cfg(ferrix_personality = "user")]
        if self.is_placed() {
            return Ok(0);
        }
        let end = first.saturating_add(count);
        let clean = |pages: &Pages, index: u64| {
            !pages.held.contains_key(&index) && !pages.states.contains_key(&index)
        };
        let wanted = {
            // SEAL: read
            let pages = self.pages.lock();
            pages
                .frames
                .range(first..end)
                .filter(|&(&index, _)| clean(&pages, index))
                .count()
        };
        if wanted == 0 {
            return Ok(0);
        }
        let mut retired = Retired::with_room(wanted)?;
        {
            // SEAL: refused
            let mut pages = self.pages.lock();
            if pages.sealed {
                return Ok(0);
            }
            let mut from = first;
            while retired.has_room() {
                let next = pages
                    .frames
                    .range(from..end)
                    .map(|(&index, _)| index)
                    .find(|&index| clean(&pages, index));
                let Some(index) = next else { break };
                if let Some(frame) = pages.frames.remove(index) {
                    retired.record(index, frame);
                }
                from = index + 1;
            }
        }
        let taken = retired.frames.len() as u64;
        self.retire(retired, None);
        Ok(taken)
    }

    /// The Dirty and awaiting-clean runs of `[first, first + count)`, lowest
    /// first, at most `room` (and [`DIRTY_RUNS_MAX`]) of them, each as its
    /// first page, its length and its state; and whether more remain.
    ///
    /// # Errors
    ///
    /// [`AllocError`] with no memory for the list.
    pub fn dirty_runs(
        &self,
        first: u64,
        count: u64,
        room: usize,
    ) -> Result<(DirtyRuns, bool), AllocError> {
        let room = room.min(DIRTY_RUNS_MAX);
        let mut runs: DirtyRuns = crate::fallible::try_with_capacity(room)?;
        let end = first.saturating_add(count);
        // SEAL: read
        let pages = self.pages.lock();
        let mut more = false;
        for (&index, &state) in pages.states.range(first..end) {
            if !pages.frames.contains_key(&index) {
                continue;
            }
            if let Some((start, len, was)) = runs.last_mut()
                && *was == state
                && *start + *len == index
            {
                *len += 1;
                continue;
            }
            if runs.len() == room {
                more = true;
                break;
            }
            // NOALLOC: below its capacity, checked above.
            let _ = crate::fallible::push_within(&mut runs, (index, 1, state));
        }
        Ok((runs, more))
    }
}

/// Page `index`'s state in `pages`.
fn state_of(pages: &Pages, index: u64) -> PageState {
    if !pages.frames.contains_key(&index) {
        return PageState::Absent;
    }
    pages
        .states
        .get(&index)
        .copied()
        .unwrap_or(PageState::Clean)
}

/// Record `frame`, a reference this fork took, at `index` of `frames`; on no
/// memory give the reference back and say so. Recorded before it counts as
/// taken, so that an unwind gives back exactly what the map holds.
fn record(frames: &mut BTreeMap<u64, Frame>, index: u64, frame: Frame) -> bool {
    if crate::fallible::insert(frames, index, frame).is_ok() {
        return true;
    }
    let _ = mm::release_frame(frame);
    false
}

/// Take a reference to each frame of `batch` in one hold of the allocator's
/// lock ([`mm::share_frames`]) and record each at its index in `frames`;
/// whether all were. A reference taken and not recorded is given back, and a
/// refused one is not taken, so `frames` holds exactly the references taken.
fn share_into(frames: &mut BTreeMap<u64, Frame>, batch: &[(u64, Frame)]) -> bool {
    let shared = mm::share_frames(batch, |&(_, frame)| frame);
    for (at, &(index, frame)) in batch.iter().enumerate().take(shared) {
        if !record(frames, index, frame) {
            // The rest were taken too: given back, never recorded.
            for &(_, left) in batch.iter().take(shared).skip(at + 1) {
                let _ = mm::release_frame(left);
            }
            return false;
        }
    }
    shared == batch.len()
}
