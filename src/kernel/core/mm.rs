//! Physical memory and the kernel heap.
//!
//! Stage 2 of `docs/ROADMAP.md`. Two things happen here, and the second is what
//! the rest of the kernel is waiting for:
//!
//! 1. the buddy allocator is given every usable frame firmware reported, and
//! 2. `alloc` starts working, so `Box`, `Vec` and `BTreeMap` exist.
//!
//! Both allocators themselves live in `src/lib/` — see `ferrix_frame` and
//! `ferrix_heap` — where they are ordinary Rust that `cargo test`, Miri and a
//! fuzzer can drive. What is here is the part that genuinely needs a machine:
//! deciding where the per-frame array goes, and reaching physical memory
//! through the direct map.
//!
//! # The chicken and the egg
//!
//! The buddy allocator needs one [`PageEntry`] per frame, and that array has to
//! be allocated before there is an allocator. So it is carved out of the front
//! of the largest usable region firmware reported *that the direct map
//! reaches*, and that region is then handed to the allocator with the carved
//! part left out. The qualification matters only on a 32-bit machine with more
//! RAM than its direct map, and there it is the difference between an array
//! and a zeroed kernel image. After that, every
//! allocation goes through the allocator like anything else.
//!
//! # Locks
//!
//! Three globals, each behind an interrupt-masking lock, nesting in one fixed
//! order:
//!
//! * [`TABLES`] serialises every walk and change of the kernel's page tables.
//!   A mapping that needs a new table takes a frame for it, and an unmap
//!   writes down what it released in a `Vec`, so this is taken before both of
//!   the others.
//! * [`HEAP`] is the kernel heap. A slab that runs dry takes a page, so this is
//!   taken before [`FRAMES`] too.
//! * [`FRAMES`] is the buddy allocator, and the innermost lock in the kernel:
//!   nothing is taken while it is held.
//!
//! The large-request area's lock (`mm::large`) is a leaf as well, taken
//! alone, never with any of these three: the large path takes neither
//! `TABLES` nor `HEAP`, and takes `FRAMES` only with its own lock dropped. So
//! a heap allocation or free made while `TABLES` is held may reach it
//! (`docs/ROBUSTNESS.md` §2.6, R6.3).
//!
//! Interrupt-masking rather than plain, because the page fault handler maps
//! pages and so reaches the first and the last: a handler that interrupted a
//! CPU holding either would spin on its own CPU's lock. Masking interrupts does
//! not mask a *fault*, which is why nothing holding these touches the
//! on-demand window.
//!
//! One lock in front of each is the simplest correct shape, and the
//! architecture asks for more: per-CPU caches in front of the frame allocator
//! and the heap, so the common allocation takes no lock at all. Those need a
//! per-CPU area to live in, and come after it.

use alloc::vec::Vec;
use core::alloc::{GlobalAlloc, Layout};
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering};

use ferrix_bootinfo::{BootView, MemKind, MemRegion, PAGE_SIZE, direct_map_runs};
use ferrix_frame::{Frame, Frames, PageEntry};
use ferrix_heap::{Backing, CpuCache, Heap, Request};
use ferrix_paging::coherence::{Clean, Unpublished, Walked};
use ferrix_paging::{Encoding, MapFlags, Mapper, PhysAddr, PhysMem, Released, VirtAddr};
use ferrix_sched::MAX_CPUS;
use ferrix_sync::IrqControl;
use ferrix_sync::IrqSpinLock;

use crate::fallible;

pub mod check;
pub mod large;
pub mod large_check;
mod reservation;
mod reserve;
pub mod scrub;
mod unlinked;

pub(crate) use reservation::drawn_from;
pub use reservation::{Entry as Reservation, Refused};

/// No reservation: what a job that draws from none draws from.
pub const NO_RESERVATION: Reservation = reservation::NONE;

/// The largest buddy block's order, for the calls that name one
/// (`vmo_pin`'s `PIN_BLOCKS`).
pub const MAX_ORDER: u8 = ferrix_frame::MAX_ORDER;

// CHECKS-ONLY: syscall/native_check.rs
/// The kernel heap's size classes: for the check that a reserved heap keeps at
/// most a page a class of what its job freed.
#[doc(hidden)]
pub const HEAP_CLASSES: usize = ferrix_heap::CLASSES;
pub use reserve::fill_reserve;
pub(crate) use reserve::{Reserved, reserve};
pub use reserve::{bypass_heap_in_sections, refuse_reserve_fills, reserve_counts};
pub(crate) use unlinked::{Owner as TableOwner, UnlinkedTables, tables_kept};

/// Why memory could not be brought up.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MemoryError {
    /// Firmware reported no usable memory at all.
    NoUsableMemory,
    /// No single usable region is large enough to hold the per-frame array.
    ///
    /// Carries the bytes needed. On a machine small enough for this, the array
    /// is most of what there is.
    NoRoomForPageArray(u64),
    /// The memory map's RAM falls into more separate runs than
    /// [`MOST_RAM_RUNS`], so the direct map's RAM cannot all be recorded.
    ///
    /// Carries how many runs there were. Refused rather than recorded in part:
    /// a run left out would make every copy through its frames fail.
    TooManyRamRuns(usize),
}

impl core::fmt::Display for MemoryError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            MemoryError::NoUsableMemory => f.write_str("firmware reported no usable memory"),
            MemoryError::NoRoomForPageArray(bytes) => {
                write!(f, "no usable region holds the {bytes}-byte page array")
            }
            MemoryError::TooManyRamRuns(runs) => {
                write!(f, "RAM falls into {runs} runs, more than can be recorded")
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Globals
// ---------------------------------------------------------------------------

/// The buddy allocator, once [`init`] has run.
///
/// The innermost lock in the kernel; the module documentation gives the order.
static FRAMES: IrqSpinLock<Option<Frames<'static>>, crate::arch::Irq> = IrqSpinLock::new(None);

/// Frames a program's memory and page tables may not take: the kernel's
/// watermark (`H.QUOTA.13`). [`allocate_program_frames`] refuses a program
/// any frame that would leave fewer free than this, so a machine out of
/// memory refuses its programs first and its own allocations -- the heap's
/// pages, kernel stacks, tables of its own -- still find frames. Set once, at
/// the end of [`init`], from the frames that allocator was given; the
/// loader's and ACPI's memory reclaimed afterwards is not counted in it.
///
/// It is a count, not a promise of contiguity: a kernel allocation of more
/// than one frame can still fail on a fragmented machine with this many
/// free. And it bounds only what programs take, not what the kernel itself
/// takes on their behalf from the heap (`docs/certification/MEMORY-AND-TIMING.md`).
static WATERMARK: AtomicU64 = AtomicU64::new(0);

/// The watermark is the frames managed divided by this, ...
const WATERMARK_DIVISOR: u64 = 128;

/// ... and never fewer than this many frames (1 MiB) ...
const WATERMARK_LEAST: u64 = 256;

/// ... nor more than this many (32 MiB). An engineering margin, not a
/// derivation: Linux's `min_free_kbytes` is about 11 MB at 8 GiB, and this
/// is larger because the kernel's heap has nothing to give back on demand.
const WATERMARK_MOST: u64 = 8192;

/// The kernel heap.
static HEAP: IrqSpinLock<Heap, crate::arch::Irq> = IrqSpinLock::new(Heap::new());

/// Held for every walk and every change of the kernel's page tables.
///
/// Guards no data of its own: the tables are physical memory reached through
/// the direct map, and what this lock owns is the right to walk them.
/// [`with_tables`] and the boot sweeps' `check::sweep` are the only places that take it.
static TABLES: IrqSpinLock<(), crate::arch::Irq> = IrqSpinLock::new(());

/// Base of the direct map, learned from the hand-off.
///
/// An atomic rather than another `UnsafeCell`: it is written once and read from
/// every allocation, and there is no reason to spend an `unsafe` on a `u64`.
static PHYSMAP: AtomicU64 = AtomicU64::new(0);

/// The physical address that appears at [`PHYSMAP`]: the lowest RAM address,
/// which is zero on x86-64 and a gibibyte on QEMU's Arm machines.
static PHYSMAP_PHYS: AtomicU64 = AtomicU64::new(0);

/// How many separate runs of RAM [`RAM_RUNS`] can hold.
///
/// A memory map's RAM regions mostly touch, and merged they are a handful of
/// runs: one or two on a device-tree board, a few dozen on a PC whose firmware
/// scatters reserved ranges through it. A map with more is refused at
/// bring-up ([`MemoryError::TooManyRamRuns`]), not recorded in part.
pub(crate) const MOST_RAM_RUNS: usize = 128;

/// The runs of RAM the direct map translates, as `(first byte, one past the
/// last)`, lowest first; the first [`RAM_RUN_COUNT`] of them are meaningful.
///
/// Written once by [`record_ram`], on the boot processor before any other
/// starts, and read without a lock by [`direct_map_ram`], which the panic
/// path uses too. Atomics rather than a cell, so that neither side needs an
/// `unsafe`.
static RAM_RUNS: [(AtomicU64, AtomicU64); MOST_RAM_RUNS] =
    [const { (AtomicU64::new(0), AtomicU64::new(0)) }; MOST_RAM_RUNS];

/// How many of [`RAM_RUNS`] [`record_ram`] filled. Stored last, with release,
/// so a reader that sees a count sees the runs it counts.
static RAM_RUN_COUNT: AtomicUsize = AtomicUsize::new(0);

/// The virtual address at which physical address `phys` is readable.
pub(crate) fn physmap(phys: u64) -> u64 {
    PHYSMAP.load(Ordering::Relaxed) + (phys - PHYSMAP_PHYS.load(Ordering::Relaxed))
}

/// The physical address behind a direct-map virtual address.
fn unmap(virt: u64) -> u64 {
    virt - PHYSMAP.load(Ordering::Relaxed) + PHYSMAP_PHYS.load(Ordering::Relaxed)
}

/// Run `body` with the frame allocator, or return `None` before [`init`].
fn with_frames<T>(body: impl FnOnce(&mut Frames<'static>) -> T) -> Option<T> {
    FRAMES.lock().as_mut().map(body)
}

/// Run `body` with the heap.
fn with_heap<T>(body: impl FnOnce(&mut Heap) -> T) -> T {
    body(&mut HEAP.lock())
}

// ---------------------------------------------------------------------------
// Bring-up
// ---------------------------------------------------------------------------

/// What memory looks like once it is up.
#[derive(Clone, Copy, Debug)]
pub struct Stats {
    /// Frames the buddy allocator was given.
    pub managed_frames: u64,
    /// Frames currently free.
    pub free_frames: u64,
    /// Bytes spent on the per-frame array.
    pub page_array_bytes: u64,
    /// Physical address the per-frame array was placed at.
    pub page_array_at: u64,
    /// Frames the loader kept out as bad and the allocator left out,
    /// entered in the retired set (`L.mm.110`).
    pub left_out_as_bad: u64,
}

/// Bring up the frame allocator and the heap.
pub fn init(view: &BootView<'_>) -> Result<Stats, MemoryError> {
    PHYSMAP.store(view.raw().physmap_base, Ordering::Relaxed);
    PHYSMAP_PHYS.store(view.raw().physmap_phys, Ordering::Relaxed);
    ROOT_TABLE.store(view.raw().root_table_phys, Ordering::Relaxed);
    IMAGE_PHYS.store(view.raw().kernel_phys, Ordering::Relaxed);
    IMAGE_LEN.store(view.raw().kernel_len, Ordering::Relaxed);
    record_ram(view)?;

    // No higher than the direct map reaches: a frame the kernel cannot address
    // is not a frame it can hand out. Only a 32-bit machine with more RAM than
    // its direct map holds has any such frames, and `kmain` says how many.
    let highest = view
        .max_ram_address()
        .min(view.physmap_limit())
        .div_ceil(PAGE_SIZE);
    let lowest = lowest_ram_frame(view);
    if highest <= lowest {
        return Err(MemoryError::NoUsableMemory);
    }

    // One entry per frame of RAM -- from the *lowest* RAM frame, not from zero.
    // That distinction is worth an offset on every lookup: QEMU's AArch64
    // `virt` machine starts RAM at 1 GiB, so an array based at zero would spend
    // 4 MiB describing a gigabyte of nothing. It is the same array either way
    // on x86-64, where RAM does start at zero.
    //
    // This is still a flat array, which is the right shape up to a few hundred
    // gibibytes and the wrong one beyond: a machine with RAM in widely
    // separated banks wants the array split per bank. `Frames` takes a base
    // precisely so that change stays inside this function.
    let entries = Frames::entries_needed(lowest, highest);
    let bytes = (entries * size_of::<PageEntry>()) as u64;
    // And one reservation tag a frame behind it (`mm::reservation`, K12).
    let carved = bytes + entries as u64;
    if view.usable_ram() == 0 {
        return Err(MemoryError::NoUsableMemory);
    }
    // Among usable regions clipped to the direct map, not merely the longest
    // one: the array is zeroed through the direct map, and on a 32-bit board
    // with more RAM than that map holds the longest region can lie above it.
    let host = view
        .page_array_host(carved)
        .ok_or(MemoryError::NoRoomForPageArray(carved))?;

    let array = place_page_array(host.base, entries);
    let mut frames = Frames::new(array, lowest);
    reservation::install(place_tags(host.base + bytes, entries), lowest);

    // Everything firmware called usable, minus the part the array and the
    // tags now occupy.
    let array_end = host.base + carved.next_multiple_of(PAGE_SIZE);
    for region in view.regions() {
        if region.kind.is_free_at_boot() {
            insert_region(&mut frames, region, host.base, array_end);
        }
    }

    // The loader's `BadFrame` pages are not RAM, so none reached the free
    // lists above; each goes into the retired set now, before the first
    // allocation, so the set and its listing hold them (`L.mm.110`,
    // `docs/MACHINE-CHECK-RESTART.md` §2.8).
    let mut left_out = 0;
    for region in view
        .regions()
        .iter()
        .filter(|r| r.kind == MemKind::BadFrame)
    {
        for page in 0..region.len / PAGE_SIZE {
            left_out += u64::from(keep_out(region.base / PAGE_SIZE + page));
        }
    }

    let stats = Stats {
        managed_frames: frames.managed_frames(),
        free_frames: frames.free_frames(),
        page_array_bytes: bytes,
        page_array_at: host.base,
        left_out_as_bad: left_out,
    };

    WATERMARK.store(watermark_for(stats.managed_frames), Ordering::Relaxed);
    *FRAMES.lock() = Some(frames);
    Ok(stats)
}

/// The watermark for a machine whose allocator manages `managed` frames
/// (`L.mm.71`).
// CHECKS-ONLY: fs::release_check, besides `init` and `give_back_initrd` here.
pub const fn watermark_for(managed: u64) -> u64 {
    let share = managed / WATERMARK_DIVISOR;
    if share < WATERMARK_LEAST {
        WATERMARK_LEAST
    } else if share > WATERMARK_MOST {
        WATERMARK_MOST
    } else {
        share
    }
}

/// Frames a program's memory and page tables may not take ([`WATERMARK`]).
pub fn watermark() -> u64 {
    WATERMARK.load(Ordering::Relaxed)
}

/// The lowest frame of anything firmware called memory.
///
/// RAM rather than *usable* RAM: the array has to have an entry for the
/// kernel's own pages and for firmware's, because a refcount on a frame is how
/// copy-on-write will work and those frames get shared too.
fn lowest_ram_frame(view: &BootView<'_>) -> u64 {
    view.regions()
        .iter()
        .filter(|region| region.kind.is_ram())
        .map(|region| region.base / PAGE_SIZE)
        .min()
        .unwrap_or(0)
}

/// Zero `entries` records at the front of `base` and take them as a slice.
///
/// The array outlives everything, so `'static` is honest: it is carved out of
/// physical memory that is then excluded from the allocator, and there is no
/// path that gives it back.
fn place_page_array(base: u64, entries: usize) -> &'static mut [PageEntry] {
    let virt = physmap(base) as *mut PageEntry;
    let bytes = entries * size_of::<PageEntry>();

    // Zero first, then take the slice. Forming a `&mut [PageEntry]` over memory
    // holding whatever the last owner left would be undefined behaviour: `State`
    // is an enum, and an undefined discriminant is not merely a strange value.
    // `ferrix_frame` guarantees zero is a state it defines.
    //
    // SAFETY: (KMEM) `base` is the start of a run of RAM firmware called usable, and
    // which is about to be excluded from the allocator, so nothing else refers
    // to it. `BootView::page_array_host` chose that run from inside the direct
    // map, so all `bytes` of it are mapped and writable at `virt` -- which is
    // not the same as "the direct map covers all of RAM": on ARMv7-A it covers
    // 1.25 GiB, and the rest is not mapped anywhere.
    unsafe { core::ptr::write_bytes(virt.cast::<u8>(), 0, bytes) };

    // SAFETY: (KMEM) the range was just zeroed, is inside a usable region large enough
    // for it, is excluded from the allocator below, and is naturally aligned
    // because the region base is page aligned.
    unsafe { core::slice::from_raw_parts_mut(virt, entries) }
}

/// Zero `entries` reservation tags at `base`, just behind the page array,
/// and take them as a slice (`mm::reservation`).
fn place_tags(base: u64, entries: usize) -> &'static [AtomicU8] {
    let virt = physmap(base) as *mut AtomicU8;
    // SAFETY: (KMEM) `base` is inside the run `BootView::page_array_host`
    // chose for the page array and its tags together, which is mapped by the
    // direct map, about to be excluded from the allocator, and referred to by
    // nothing else.
    unsafe { core::ptr::write_bytes(virt.cast::<u8>(), 0, entries) };
    // SAFETY: (KMEM) the range was just zeroed, which is a valid `AtomicU8`
    // each, lies inside that run, is never given back, and is only reached
    // through shared references to atomics; a byte needs no alignment.
    unsafe { core::slice::from_raw_parts(virt, entries) }
}

/// The lowest frame the allocator is ever given.
///
/// Frame 0 stays `Reserved` on every architecture, because physical address 0
/// must never be a frame: it means "none" in places -- a GIC base, the
/// loader's root checks -- and Linux never hands out page 0 either. The rule
/// is the same wherever RAM starts. OVMF reports 0x0-0x9FFFF as conventional
/// memory, so before it frame 0 was a free frame on x86-64 from stage 2 on,
/// handed out whenever the buddy allocator split that low block: under KVM,
/// as the root of an address space (FX-0601).
const FIRST_MANAGED_FRAME: Frame = 1;

/// Hand one usable region to the allocator, skipping the page array and
/// anything below [`FIRST_MANAGED_FRAME`].
fn insert_region(frames: &mut Frames<'static>, region: &MemRegion, hole: u64, hole_end: u64) {
    let start = region.base.max(FIRST_MANAGED_FRAME * PAGE_SIZE);
    let end = region.end();
    if end <= start {
        return;
    }

    // The common case: the region has nothing to do with the array.
    if end <= hole || start >= hole_end {
        frames.insert_free(start / PAGE_SIZE, (end - start) / PAGE_SIZE);
        return;
    }

    // Otherwise add whatever lies either side of it. The array is placed at the
    // front of its host region, so in practice only the tail exists — but a
    // future placement policy should not silently lose the head.
    if start < hole {
        frames.insert_free(start / PAGE_SIZE, (hole - start) / PAGE_SIZE);
    }
    if end > hole_end {
        frames.insert_free(hole_end / PAGE_SIZE, (end - hole_end) / PAGE_SIZE);
    }
}

// ---------------------------------------------------------------------------
// The public allocation interface
// ---------------------------------------------------------------------------

/// Take `2^order` contiguous frames.
///
/// `None` when there are none -- or when the allocation check is failing
/// this task's allocations one at a time and this is the one
/// (`fallible::frame_refused`), which reaches every caller's answer to an
/// empty allocator without emptying it for the rest of the machine.
///
/// The kernel's own, so held above the reservations' outstanding promise
/// (`L.mm.78`, `mm::reservation`): with no reservation that is nothing, and
/// the kernel goes on to the last frame as before.
pub fn allocate_frames(order: u8) -> Option<Frame> {
    take_frames(order, reservation::Floor::Kernel)
}

/// Take `2^order` contiguous frames for `floor`, decided with the free count
/// in the hold that takes them (`mm::reservation::take`), and counted against
/// the reservation they are drawn from, if any, in that same hold.
fn take_frames(order: u8, floor: reservation::Floor) -> Option<Frame> {
    if fallible::frame_refused() || (order > 0 && runs_refused_here()) {
        return None;
    }
    let watermark = WATERMARK.load(Ordering::Relaxed);
    let n = 1u64 << order;
    let frame = with_frames(|frames| {
        let taking = reservation::take(floor, frames.free_frames(), n, watermark)?;
        let frame = frames.allocate(order)?;
        if let reservation::Taking::Drawn(entry) = taking {
            reservation::drawn(entry, frame, n);
        }
        if matches!(floor, reservation::Floor::Kernel) {
            note_headroom(frames.free_frames(), reservation::outstanding());
        }
        Some(frame)
    })??;
    count(Route::Allocated, n);
    Some(frame)
}

/// Take `2^order` contiguous frames for a program's memory or page tables,
/// for the job whose quota slot is `owner`: drawn from its reservation while
/// that has room (`L.mm.79`), and otherwise refused, as an empty allocator
/// refuses, when taking them would leave fewer than [`WATERMARK`] frames
/// free beyond the reservations' outstanding promise (`L.mm.77`). The free
/// count is read in the same hold of the allocator's lock as the frames are
/// taken, so two processors cannot both pass the test on the last frames
/// above it. Charging is the caller's, and stays outside the lock.
fn allocate_program_frames(order: u8, owner: u32) -> Option<Frame> {
    let allocation = try_program_frames(order, owner);
    #[cfg(ferrix_linux_abi = "off")]
    if allocation.is_none() {
        let _ = PROGRAM_REFUSALS.fetch_add(1, Ordering::Relaxed);
    }
    allocation
}
#[cfg(ferrix_linux_abi = "off")]
static PROGRAM_REFUSALS: AtomicU64 = AtomicU64::new(0);
/// Program-frame requests refused since boot.
#[cfg(ferrix_linux_abi = "off")]
pub fn program_refusals() -> u64 {
    PROGRAM_REFUSALS.load(Ordering::Relaxed)
}

fn try_program_frames(order: u8, owner: u32) -> Option<Frame> {
    let entry = reservation_for(owner);
    if entry == reservation::NONE {
        // No reservation to draw from, the path of nearly every frame: the floor
        // alone, read in the same hold, and nothing else of the ledger (ledger 5860,
        // 6402).
        if fallible::frame_refused() {
            return None;
        }
        let frame = with_frames(|frames| {
            let left = frames.free_frames().checked_sub(1 << order)?;
            if left < program_floor() {
                return None;
            }
            frames.allocate(order)
        })??;
        count(Route::Allocated, 1 << order);
        return Some(frame);
    }
    take_frames(order, reservation::Floor::Program(entry))
}

/// The reservation a program's frame for the job whose slot is `owner` is
/// drawn from: that job's, unless this processor is servicing an interrupt,
/// where nothing is ever drawn (`docs/microkernel/K12.md` §2.4, ledger 2550
/// (1)).
#[inline]
fn reservation_for(owner: u32) -> Reservation {
    // A job with no reservation, the common case, pays one load: interrupt
    // context is asked only when there is something to draw from.
    let entry = crate::object::quota::reservation_of(owner);
    if entry == reservation::NONE || crate::irq::in_interrupt() {
        return reservation::NONE;
    }
    entry
}

/// A heap scope (`L.mm.140`): while its guard lives, the current task's
/// kernel-heap allocations in task context are served first by the
/// reservation it names, from frames that reservation promises, and by the
/// shared heap only past its room (counted, [`heap_scope_overruns`]). For a
/// writer that admitted an operation's memory into a reservation before the
/// operation began (`docs/BTRFS-PRESSURE.md`, W1): mechanism only, which
/// reservation is the caller's.
///
/// Dropping the guard puts back what the task had before, on every exit of
/// the scope. Interrupt context never draws from it (as [`reservation_for`]
/// rules for a job), and nothing the task makes or wakes inherits it: the
/// mark is the task's own, and a new task starts with none.
///
/// The caller keeps the reservation bound for the guard's whole life: the
/// entry is checked bound only as the scope is entered, and one unbound
/// and bound again for another owner meanwhile would have the scoped task
/// draw that owner's promise (ledger 8448 A3; a writable mount unbinds only
/// after its last scope). The guard stays with its task, neither `Send` nor
/// `Sync`, since its drop writes the current task's mark; one forgotten
/// (`mem::forget`) leaves the mark set for the task's life.
#[must_use = "the scope lasts as long as its guard"]
#[derive(Debug)]
pub struct HeapScope {
    previous: Reservation,
    _task_bound: core::marker::PhantomData<*const ()>,
}

impl Drop for HeapScope {
    fn drop(&mut self) {
        let _ = crate::sched::with_current(|task| task.swap_heap_scope(self.previous));
    }
}

/// Enter a heap scope drawing from `entry`, a bound reservation: `None`
/// with no task to mark, in interrupt context, for no reservation, for one
/// not bound, and in a `retyped` build, whose heap is routed by the charge
/// (`seal::route`, K16) and has no scope.
pub fn heap_scope(entry: Reservation) -> Option<HeapScope> {
    if cfg!(ferrix_kernel_memory = "retyped")
        || entry == NO_RESERVATION
        || crate::irq::in_interrupt()
        || !reservation::is_bound(usize::from(entry) - 1)
    {
        return None;
    }
    let previous = crate::sched::with_current(|task| task.swap_heap_scope(entry))?;
    Some(HeapScope {
        previous,
        _task_bound: core::marker::PhantomData,
    })
}

/// Suspend the current task's heap scope while the guard lives: what it
/// allocates meanwhile is its job's again, as outside any scope. For what a
/// scoped writer does that is not its own: a device's I/O, the heap's kill.
pub fn heap_scope_suspended() -> Option<HeapScope> {
    let previous = crate::sched::with_current(|task| task.swap_heap_scope(NO_RESERVATION))?;
    Some(HeapScope {
        previous,
        _task_bound: core::marker::PhantomData,
    })
}

/// The reservation the running task's heap scope names, or none; none in
/// interrupt context.
#[inline]
fn scoped_here() -> Reservation {
    if crate::irq::in_interrupt() {
        return NO_RESERVATION;
    }
    crate::sched::with_current(crate::sched::Task::heap_scope).unwrap_or(NO_RESERVATION)
}

/// The reservation whose heap serves an allocation of `request` made here
/// first, and whether a heap scope chose it: a task inside a heap scope
/// draws from the scope's reservation, whatever its job's, for a request of
/// at most a page (`L.mm.140`, [`heap_scope`]); else a job with a
/// reservation, in task context, from its own (`L.mm.81`); interrupt
/// context never draws (`reservation_for`). K16's build routes by whoever
/// the request is charged to, a call's ticket included, and has no scope.
///
/// A larger request is a run of frames, which a reservation's count of
/// frames cannot promise to find whole (ledger 8470, CR.1): in a scope it
/// goes as outside one, and is no overrun.
#[inline]
fn heap_entry(request: Request) -> (Reservation, bool) {
    #[cfg(ferrix_kernel_memory = "retyped")]
    {
        let _ = request;
        (seal::route(seal::charged()), false)
    }
    #[cfg(not(ferrix_kernel_memory = "retyped"))]
    {
        if !reservation::any_bound() {
            return (NO_RESERVATION, false);
        }
        match scoped_here() {
            NO_RESERVATION => (reservation_for(crate::sched::running_group()), false),
            _ if request.effective_size() > PAGE_SIZE as usize => {
                (reservation_for(crate::sched::running_group()), false)
            }
            scoped => {
                debug_assert!(
                    reservation::is_bound(usize::from(scoped) - 1),
                    "a heap scope outlived its reservation's binding"
                );
                (scoped, true)
            }
        }
    }
}

/// The shared heap's answer to `request`, with its drain, reclaims and
/// kill (`L.mm.98`, `L.mm.136`-`L.mm.138`); after K16's seal it serves
/// nobody (K16 §2, H.MEM.32).
fn from_shared_heap(request: Request) -> Option<u64> {
    #[cfg(ferrix_kernel_memory = "retyped")]
    if seal::note_shared(request.size) {
        return None;
    }
    let injected = fallible::injected_failures();
    shared_attempt(request, injected)
        .or_else(|| heap_or_reclaim(request, injected))
        .or_else(|| heap_or_kill(request, injected))
}

/// The shared heap's attempt at `request`: through the caches and the drain
/// (`L.mm.95`), and where the buddy has no run of its order, the large path
/// from the kernel's own frames (`L.mm.141`, `docs/ROBUSTNESS.md` §2.6) --
/// unless the refusal was the failure injection's, which stands
/// ([`injection_refused`]).
fn shared_attempt(request: Request, injected: u64) -> Option<u64> {
    heap_or_drain(|| allocate_through_caches(request)).or_else(|| {
        (!injection_refused(injected))
            .then(|| large::allocate(request, reservation::Floor::Kernel))
            .flatten()
    })
}

/// A reservation's attempt at `request` (`L.mm.81`, `L.mm.141`): its own
/// heap, and where the buddy has no run of the order, the large path from
/// frames drawn from it. On x86-64, where frames a large free keeps hold the
/// reservation drawn until a purge, one purge and both once more, where the
/// caller may block (R6.1).
fn drawn_attempt(entry: Reservation, request: Request) -> Option<u64> {
    let attempt = || {
        reserved_heap(entry)
            .and_then(|heap| {
                heap.lock()
                    .allocate(&mut ReservedPages(entry), request)
                    .ok()
            })
            .or_else(|| large::allocate(request, reservation::Floor::Drawn(entry)))
    };
    attempt().or_else(|| large::purge_held().then(attempt).flatten())
}

/// A scoped allocation past reservation `entry`'s room, on its way to the
/// shared heap: counted (`L.mm.140`), and whether the shared heap may serve
/// it, as it does unless the scope's check has it refuse.
fn scope_overrun(entry: Reservation) -> bool {
    note_scope_overrun(entry);
    !shared_refused_here()
}

/// Scoped allocations that found their reservation's heap without room and
/// went to the shared heap, per reservation (`L.mm.140`).
static SCOPE_OVERRUNS: [AtomicU64; reservation::MOST] =
    [const { AtomicU64::new(0) }; reservation::MOST];

fn note_scope_overrun(entry: Reservation) {
    if let Some(count) = usize::from(entry)
        .checked_sub(1)
        .and_then(|at| SCOPE_OVERRUNS.get(at))
    {
        let _ = count.fetch_add(1, Ordering::Relaxed);
    }
}

/// How many scoped allocations ran past reservation `entry`'s room since
/// boot: what a writer's checks require to stay nought.
pub fn heap_scope_overruns(entry: Reservation) -> u64 {
    usize::from(entry)
        .checked_sub(1)
        .and_then(|at| SCOPE_OVERRUNS.get(at))
        .map_or(0, |count| count.load(Ordering::Relaxed))
}

// CHECKS-ONLY: object/reserve_check.rs
/// The task whose scoped allocations the shared heap refuses, or 0: for
/// the heap scope's check alone, read only on a scoped allocation's way to
/// the shared heap, so that it costs nothing elsewhere.
static REFUSE_SHARED_FOR: AtomicU64 = AtomicU64::new(0);

// CHECKS-ONLY: object/reserve_check.rs
/// Make the shared heap refuse `task`'s scoped allocations, or stop with 0.
pub(crate) fn refuse_shared_heap_for(task: u64) {
    REFUSE_SHARED_FOR.store(task, Ordering::Release);
}

// CHECKS-ONLY: mm/large_check.rs
/// The task whose runs of frames (order above 0) the buddy refuses, or 0:
/// for the large path's check alone, which so meets a buddy with no free
/// run without fragmenting the machine (ledger 8503 R6F.6). Read in
/// [`take_frames`] for a run only, before the allocator's lock: one load.
static REFUSE_RUNS_FOR: AtomicU64 = AtomicU64::new(0);

// CHECKS-ONLY: mm/large_check.rs
/// Make the buddy refuse `task`'s runs of frames, or stop with 0.
pub(crate) fn refuse_runs_for(task: u64) {
    REFUSE_RUNS_FOR.store(task, Ordering::Release);
}

/// Whether the running task's runs are refused ([`refuse_runs_for`]):
/// never in interrupt context, whose current task is the one interrupted.
fn runs_refused_here() -> bool {
    let task = REFUSE_RUNS_FOR.load(Ordering::Relaxed);
    task != 0 && !crate::irq::in_interrupt() && crate::sched::current_id() == Some(task)
}

// CHECKS-ONLY: object/quota_check.rs
/// How many more attempts after a reclaim ([`heap_or_reclaim`]) fail, as if
/// others had taken what it gave: 0 but in that check.
static REFUSE_ATTEMPTS: AtomicU64 = AtomicU64::new(0);

// CHECKS-ONLY: object/quota_check.rs
/// Fail the next `times` attempts after a reclaim.
pub fn refuse_attempts(times: u64) {
    REFUSE_ATTEMPTS.store(times, Ordering::Relaxed);
}

fn attempt_refused() -> bool {
    let next = |left: u64| left.checked_sub(1);
    REFUSE_ATTEMPTS
        .try_update(Ordering::Relaxed, Ordering::Relaxed, next)
        .is_ok()
}

fn shared_refused_here() -> bool {
    let task = REFUSE_SHARED_FOR.load(Ordering::Relaxed);
    task != 0 && crate::sched::current_id() == Some(task)
}

/// Bind a free reservation, promising nothing yet, for a job's slot. `None`
/// when every one is bound or still draining.
pub fn reservation_bind() -> Option<Reservation> {
    // An idle reservation's heap gives back the pages it keeps, before the frame
    // allocator's lock, which is taken inside a heap's and never around one. An
    // unbound entry's heap is reached by no task, so nothing comes back meanwhile
    // (ledger 6260 B1).
    for (at, heap) in HEAPS.iter().enumerate() {
        if !reservation::is_bound(at)
            && let Ok(entry) = Reservation::try_from(at + 1)
        {
            let _ = heap.lock().release_kept(&mut ReservedPages(entry));
        }
    }
    with_frames(|_| reservation::bind()).flatten()
}

// CHECKS-ONLY: mm/check.rs, object/reserve_check.rs
/// The shared heap's give-back counts (`L.mm.147`): the link accesses its
/// emptied pages' unlinks made, and the objects they took off their lists.
pub(crate) fn heap_unlink_counts() -> (u64, u64) {
    with_heap(|heap| heap.unlink_counts())
}

// CHECKS-ONLY: object/reserve_check.rs
/// The same counts of reservation `entry`'s heap, or none.
pub(crate) fn reserved_heap_unlink_counts(entry: Reservation) -> (u64, u64) {
    reserved_heap(entry).map_or((0, 0), |heap| heap.lock().unlink_counts())
}

/// The bytes a reservation's heap has out, for the check that a reserved object
/// freed goes back to its own heap.
pub(crate) fn reserved_heap_bytes(entry: Reservation) -> usize {
    reserved_heap(entry).map_or(0, |heap| heap.lock().allocated_bytes())
}

/// Make `entry`'s size `frames` (`L.mm.76`): refused, with nothing changed
/// and the shortfall answered, when growing it would leave fewer free than
/// the watermark beyond the outstanding promise.
///
/// # Errors
///
/// [`Refused::Short`], with how many frames more were needed;
/// [`Refused::Unbound`] for an entry not bound.
pub fn reservation_resize(entry: Reservation, frames: u64) -> Result<(), Refused> {
    let watermark = WATERMARK.load(Ordering::Relaxed);
    with_frames(|all| reservation::resize(entry, frames, all.free_frames(), watermark))
        .unwrap_or(Err(Refused::Unbound))
}

/// Keep `frames` of `entry` from a program's frames, for the kernel objects
/// its jobs make (`L.mm.79`, `docs/microkernel/K16.md` §4.4). The promise is
/// unchanged; nothing for an entry not bound.
pub(crate) fn reservation_keep(entry: Reservation, frames: u64) {
    let _ = with_frames(|_| reservation::keep(entry, frames));
}

/// Unbind `entry` as its job's slot goes: it promises nothing more, and
/// drains as its frames are freed (`L.object.225`).
pub fn reservation_unbind(entry: Reservation) {
    let _ = with_frames(|_| reservation::unbind(entry));
    // Frames a large free keeps hold it drawn until a purge (R6.1): the
    // reaper's, asked for here. Not made here: a job's last slot goes at a
    // task's last drop, where nothing may sleep (F-104).
    large::ask_purge_held();
}

// CHECKS-ONLY: fs/btrfs_write_check/reserve_check.rs, user/rehome_cache_check.rs
/// The outstanding promise: free frames that belong to a reservation.
pub fn outstanding_promise() -> u64 {
    reservation::outstanding()
}

/// A reservation's size and what is drawn from it, in frames.
pub fn reservation_usage(entry: Reservation) -> (u64, u64) {
    reservation::usage(entry)
}

/// The least free count a program's frame not drawn from a reservation is
/// given at: the watermark beyond the outstanding promise (`L.mm.77`), which
/// is what a reclaim for one has to lift the free count over (`L.mm.82`).
pub fn program_floor() -> u64 {
    WATERMARK
        .load(Ordering::Relaxed)
        .saturating_add(reservation::kept_from_programs())
}

/// The least free count the kernel's heap needs no kill at: the watermark beyond the
/// promise alone. What a growth waits for is kept from programs, not from it.
fn heap_floor() -> u64 {
    watermark().saturating_add(outstanding_promise())
}

/// The bit a page table's frame record carries beside its owner's slot, so
/// that whoever frees the frame takes back a table's charge
/// (`quota::uncharge_table`) and not a page's: every user table is freed
/// through [`deallocate_frames`], by a mapper that does not know whose it
/// was. Slots are numbered below [`quota::SLOT_LIMIT`], far under it.
/// [`frame_owner`] answers the record as it is: its two callers, both in
/// `user::cache` (`take_from` for reclaim, `resident` for `memory.stat`'s
/// `file` and `shmem`), ask only about a cache object's pages, never a
/// table. A marked value reaching `quota::within` or a slot's lookup would
/// find no slot, and so fail closed.
///
/// [`quota::SLOT_LIMIT`]: crate::object::quota::SLOT_LIMIT
pub(crate) const TABLE_OWNER: u32 = 1 << 31;

const _: () = assert!(
    crate::object::quota::SLOT_LIMIT < TABLE_OWNER as u64,
    "a quota slot number must never carry the page-table owner mark"
);

/// Take back the charge of a frame whose record named `owner`: a table's or
/// a page's, by [`TABLE_OWNER`]; nothing for nobody.
fn uncharge_owner(owner: u32) {
    if owner == crate::object::quota::NONE {
        return;
    }
    if owner & TABLE_OWNER != 0 {
        crate::object::quota::uncharge_table(owner & !TABLE_OWNER);
    } else {
        crate::object::quota::uncharge_frame(owner);
    }
}

/// Take one frame of a program's memory, charged to the job the running task
/// is in (`object::quota`, `FRU_RSA.1`): refused, as if memory had run out,
/// when that job or one above it is at its memory limit.
///
/// The charge is the job of whoever caused the frame, as Linux charges the
/// first toucher, and stays there until the frame is freed, by whoever and
/// under whatever lock: the frame record keeps the job's slot, and
/// [`release_frame`] and [`deallocate_frames`] take the charge back from it.
pub fn allocate_user_frame() -> Option<Frame> {
    let owner = crate::object::quota::charge_target();
    crate::object::quota::charge_frame(owner).ok()?;
    let frame = allocate_program_frames(0, owner).and_then(|frame| {
        with_frames(|frames| frames.set_owner(frame, owner))
            .and_then(Result::ok)
            .map(|()| frame)
            .or_else(|| {
                deallocate_frames(frame, 0);
                None
            })
    });
    if frame.is_none() {
        crate::object::quota::uncharge_frame(owner);
    }
    frame
}

/// Take `2^order` frames lying back to back as single frames of a program's
/// memory, each charged to the running task's job as [`allocate_user_frame`]
/// charges one and given back on its own with [`release_frame`]: a pin that
/// must be one run (`PIN_CONTIGUOUS`, `docs/NVIDIA.md` §4.3). The job is
/// charged for the whole run before a frame is taken, so a job at its limit
/// is refused with nothing taken; `None` then, or with no block free, and
/// nothing is charged.
pub(crate) fn allocate_user_run(order: u8) -> Option<Frame> {
    let owner = crate::object::quota::charge_target();
    let count = 1u64 << order;
    let uncharge = |charged: u64| {
        for _ in 0..charged {
            crate::object::quota::uncharge_frame(owner);
        }
    };
    let charged = (0..count)
        .take_while(|_| crate::object::quota::charge_frame(owner).is_ok())
        .count() as u64;
    if charged < count {
        uncharge(charged);
        return None;
    }
    let Some(block) = allocate_program_frames(order, owner) else {
        uncharge(count);
        return None;
    };
    if !split_frames(block, order) {
        deallocate_frames(block, order);
        uncharge(count);
        return None;
    }
    // Each frame owned by the job, so that releasing it takes its charge
    // back. One that cannot be (a fresh single frame always can) goes back
    // with the rest, its charge by hand.
    let owned = (block..block + count)
        .take_while(|&frame| {
            with_frames(|frames| frames.set_owner(frame, owner)).is_some_and(|set| set.is_ok())
        })
        .count() as u64;
    if owned < count {
        for frame in block..block + count {
            let _ = release_frame(frame);
        }
        uncharge(count - owned);
        return None;
    }
    Some(block)
}

/// Take `blocks` blocks of `2^MAX_ORDER` frames lying back to back, for
/// memory that has to be one run longer than a block: the first frame, each
/// block given back or split on its own as one from [`allocate_frames`]
/// would be (`ferrix_frame::Frames::allocate_run`).
///
/// The kernel's own, held above the outstanding promise as
/// [`allocate_frames`] is (`L.mm.78`).
pub fn allocate_frame_run(blocks: u64) -> Option<Frame> {
    if fallible::frame_refused() {
        return None;
    }
    let n = blocks.checked_shl(u32::from(ferrix_frame::MAX_ORDER))?;
    let frame = with_frames(|frames| {
        let _: reservation::Taking =
            reservation::take(reservation::Floor::Kernel, frames.free_frames(), n, 0)?;
        frames.allocate_run(blocks)
    })??;
    count(Route::Allocated, n);
    Some(frame)
}

/// Take `2^order` contiguous frames lying wholly below frame `limit`.
///
/// For the one caller that cares where its memory is: x86-64's trampoline,
/// which real mode can only reach below one mebibyte.
#[allow(
    dead_code,
    reason = "only x86-64 starts processors from low memory; see the doc comment"
)]
pub(crate) fn allocate_frames_below(order: u8, limit: Frame) -> Option<Frame> {
    with_frames(|frames| frames.allocate_below(order, limit))?
}

/// What the allocator records for `frame`, or `None` if its array does not
/// cover the frame or the allocator is not up.
pub(crate) fn frame_state(frame: Frame) -> Option<ferrix_frame::State> {
    with_frames(|frames| frames.state(frame))?
}

/// Take exactly `frame`, if it is free: for a check that must get back the
/// frame it just gave up. `None` if something else has it.
pub fn claim_frame(frame: Frame) -> Option<Frame> {
    with_frames(|frames| frames.claim(frame))?
}

/// Turn a block taken with [`allocate_frames`] into `2^order` single frames,
/// each given back on its own with [`release_frame`]: memory that must be
/// contiguous when it is taken and is owned page by page after. Whether it
/// was split.
pub fn split_frames(frame: Frame, order: u8) -> bool {
    with_frames(|frames| frames.split(frame, order).is_ok()).unwrap_or(false)
}

/// Give back frames taken with [`allocate_frames`].
pub fn deallocate_frames(frame: Frame, order: u8) {
    count(Route::Freed, 1 << order);
    let owner = with_frames(|frames| {
        let owner = frames.owner(frame);
        if holds_retired(frame, order) {
            let kept = keep_retired(frames, frame, order);
            if kept {
                // It leaves what it was drawn from as a freed frame does; only
                // the free count does not get it back.
                reservation::freed(frame, 1 << order);
            }
            return kept.then_some(owner);
        }
        frames.deallocate(frame, order).ok()?;
        // In the hold that frees them: what they were drawn from takes them
        // back into its promise (`L.mm.80`).
        reservation::freed(frame, 1 << order);
        Some(owner)
    });
    // After the allocator's lock: an uncharge is atomics, but nothing needs
    // the two held together.
    if let Some(Some(owner)) = owner {
        uncharge_owner(owner);
    }
}

/// Record another reference to a frame, for a page two address spaces share.
///
/// Returns the new count, or `None` if the allocator refused — which it does
/// for a frame that is not allocated, or one whose count would wrap. Both are
/// kernel bugs rather than conditions a caller can recover from, so the caller
/// that maps the page must treat `None` as "do not map it".
pub fn share_frame(frame: Frame) -> Option<u32> {
    with_frames(|frames| frames.share(frame).ok())?
}

/// Take one more reference to the frame `frame_of` names in each item of
/// `batch`, in one hold of the allocator's lock, in order; how many were taken
/// before the first refusal (which [`share_frame`] says is a kernel bug). For
/// `Vmo::fork`, whose page count is a process's resident set: a lock and an
/// interrupt mask per page cost it more than the references did
/// (`docs/ROBUSTNESS.md` R5). At most [`SHARE_BATCH`] items are taken, so the
/// mask is held for that many shares and no more.
pub(crate) fn share_frames<T>(batch: &[T], frame_of: impl Fn(&T) -> Frame) -> usize {
    debug_assert!(
        batch.len() <= SHARE_BATCH,
        "a batch longer than SHARE_BATCH"
    );
    with_frames(|frames| {
        batch
            .iter()
            .take(SHARE_BATCH)
            .take_while(|&item| frames.share(frame_of(item)).is_ok())
            .count()
    })
    .unwrap_or(0)
}

/// The most frames [`share_frames`] takes in one hold of the allocator's lock:
/// 128, so that `Vmo::fork`'s batch is 2 KiB of its stack.
pub(crate) const SHARE_BATCH: usize = 128;

/// Drop one reference to a frame, freeing it if it was the last.
///
/// Returns true if the frame went back to the allocator. Anonymous memory is
/// freed through here rather than through [`deallocate_frames`], because a
/// copy-on-write page may still be mapped by somebody else and the allocator
/// refuses to free it while it is.
pub fn release_frame(frame: Frame) -> bool {
    // Qualified: `Released` is already `ferrix_paging`'s in this module, and
    // the two mean different things -- a page table given back versus a frame.
    let freed = with_frames(|frames| {
        let owner = frames.owner(frame);
        // The last reference to a retired frame keeps it (`L.mm.91`): it
        // leaves its job's charge as a freed frame would, and goes nowhere.
        // NOALLOC: the frame allocator's per-frame record, looked up.
        if holds_retired(frame, 0) && frames.entry(frame).map_or(0, PageEntry::refcount) == 1 {
            let kept = keep_retired(frames, frame, 0);
            if kept {
                reservation::freed(frame, 1);
            }
            return kept.then_some(owner);
        }
        let freed = matches!(frames.release(frame), Ok(ferrix_frame::Released::Freed));
        if freed {
            // As `deallocate_frames` (`L.mm.80`).
            reservation::freed(frame, 1);
        }
        freed.then_some(owner)
    })
    .flatten();
    if let Some(owner) = freed {
        count(Route::Released, 1);
        // The job the frame was charged to, as it goes back: under whatever
        // lock the caller holds, which is why the charge is atomics only.
        uncharge_owner(owner);
    }
    freed.is_some()
}

// ---------------------------------------------------------------------------
// Retired frames (`docs/MACHINE-CHECK.md` §3.4)
// ---------------------------------------------------------------------------

/// The most frames the kernel retires. A machine with this many bad pages
/// has failing memory its log has already named; later ones are logged and
/// left (`L.mm.92`).
pub const RETIRED_CAPACITY: usize = 256;

/// The retired frames, each stored as its number plus one so that 0 is an
/// empty slot. Written only under [`FRAMES`], in slot order, and never
/// cleared: a retired frame stays retired until the machine restarts.
static RETIRED: [AtomicU64; RETIRED_CAPACITY] = [const { AtomicU64::new(0) }; RETIRED_CAPACITY];
/// How many of [`RETIRED`]'s slots are filled; 0 on a healthy machine, which
/// is the whole cost of the test on the free paths.
static RETIRED_COUNT: AtomicUsize = AtomicUsize::new(0);
/// How many of [`RETIRED`]'s slots may be filled: [`RETIRED_CAPACITY`], but
/// for stage 2's check, which lowers it to reach the full set without
/// retiring 256 frames (`L.mm.92`).
static RETIRED_ROOM: AtomicUsize = AtomicUsize::new(RETIRED_CAPACITY);
/// Whether [`retire_frame`] has said that the set is full.
static RETIRED_FULL_SAID: AtomicBool = AtomicBool::new(false);

/// What [`retire_frame`] did.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Retired {
    /// The frame was free, and is now held for good.
    Claimed,
    /// The frame is in use, and will not be freed when its last user lets go.
    Marked,
    /// It was retired before.
    Already,
    /// The set is full (`L.mm.92`): nothing changed.
    Full,
    /// The allocator does not cover the frame (the kernel image, a hole, a
    /// device): nothing to retire.
    NotCovered,
}

/// Whether a block of `2^order` frames at `frame` holds a retired frame.
/// Called under [`FRAMES`], so the set cannot grow under it.
fn holds_retired(frame: Frame, order: u8) -> bool {
    let filled = RETIRED_COUNT.load(Ordering::Relaxed);
    if filled == 0 {
        return false;
    }
    let end = frame.saturating_add(1 << order);
    RETIRED.iter().take(filled).any(|slot| {
        let stored = slot.load(Ordering::Relaxed);
        stored != 0 && (frame..end).contains(&(stored - 1))
    })
}

// CHECKS-ONLY: fs/btrfs_write_check/poison_check.rs; home: mm
/// The retired set's entries now, for a check that retires frames of its own
/// and forgets them after ([`forget_retired_for_check`]).
pub fn retired_for_check() -> usize {
    RETIRED_COUNT.load(Ordering::Relaxed)
}

// CHECKS-ONLY: fs/btrfs_write_check/poison_check.rs; home: mm
/// Forget the last `count` retirements, which the calling check made itself
/// ([`forget_checked_retirements`]). Each of those frames goes back to the
/// allocator, but one still charged to a job -- a page kept in its object --
/// which goes back when that lets go of it. One the kernel itself still uses
/// has to be dropped first.
pub fn forget_retired_for_check(count: usize) {
    forget_checked_retirements(count);
}

/// Whether `frame` is retired: for the pin quarantine, which leaves a
/// retired frame unread (`L.object.262`).
pub(crate) fn frame_retired(frame: Frame) -> bool {
    with_frames(|_| holds_retired(frame, 0)).unwrap_or(false)
}

// CHECKS-ONLY: fs/btrfs_write_check/poison_check.rs; home: mm
/// [`frame_retired`], for the poison checks above the core.
pub fn is_retired(frame: Frame) -> bool {
    frame_retired(frame)
}

/// Free a block that holds a retired frame, frame by frame, keeping every
/// retired one allocated and charged to nobody. Under [`FRAMES`]. Whether the
/// block was the allocator's to give back.
fn keep_retired(frames: &mut Frames<'static>, frame: Frame, order: u8) -> bool {
    if order > 0 && frames.split(frame, order).is_err() {
        return false;
    }
    for each in frame..frame.saturating_add(1 << order) {
        if holds_retired(each, 0) {
            let _ = frames.set_owner(each, crate::object::quota::NONE);
        } else {
            let _ = frames.deallocate(each, 0);
        }
    }
    true
}

/// Retire `frame`: never hand it out again (`L.mm.91`). A free frame is taken
/// off the free lists now; an allocated one stays with its user and is kept,
/// not freed, when its last reference goes. The insert and the claim are one
/// hold of [`FRAMES`], so no free path can slip between them. Not callable
/// from a machine check's own stack: it takes the allocator's lock.
pub(crate) fn retire_frame(frame: Frame) -> Retired {
    let outcome = with_frames(|frames| {
        // Already before NotCovered: a frame the loader kept out as bad is in
        // the set though the allocator does not manage it, and the poll's
        // later retirement of the same left record says so
        // (`docs/MACHINE-CHECK-RESTART.md` §2.8).
        if holds_retired(frame, 0) {
            return Retired::Already;
        }
        if frames
            .state(frame)
            .is_none_or(|state| state == ferrix_frame::State::Reserved)
        {
            return Retired::NotCovered;
        }
        let filled = RETIRED_COUNT.load(Ordering::Relaxed);
        let room = RETIRED_ROOM.load(Ordering::Relaxed).min(RETIRED_CAPACITY);
        let Some(slot) = RETIRED.get(filled).filter(|_| filled < room) else {
            return Retired::Full;
        };
        slot.store(frame + 1, Ordering::Relaxed);
        RETIRED_COUNT.store(filled + 1, Ordering::Release);
        if frames.claim(frame).is_some() {
            Retired::Claimed
        } else {
            Retired::Marked
        }
    })
    .unwrap_or(Retired::NotCovered);
    // Recorded for the next boot's loader, which keeps it out of that boot
    // (`L.mm.109`): a frame newly retired, not one the set had no room for --
    // this boot could not keep it out either -- and never a check's.
    if matches!(outcome, Retired::Claimed | Retired::Marked)
        && !table_held()
        && crate::console::pstore::record_bad_frame(frame) == crate::console::pstore::Recorded::Full
        && !TABLE_FULL_SAID.swap(true, Ordering::Relaxed)
    {
        crate::console::println!(
            "mce: the bad-frame table is full ({}); frame {:#x} is not kept out after a reset",
            ferrix_bootinfo::pstore::TABLE_ENTRIES,
            frame * PAGE_SIZE
        );
    }
    if outcome == Retired::Full && !RETIRED_FULL_SAID.swap(true, Ordering::Relaxed) {
        crate::console::println!(
            "mce: the set of retired frames is full ({}); later frames are logged and not \
             retired",
            RETIRED_COUNT.load(Ordering::Relaxed)
        );
    }
    outcome
}

/// Enter frame `frame`, which the allocator does not manage -- the loader
/// kept it out as bad (`MemKind::BadFrame`) -- in the retired set, where
/// there is room; whether it is there now. Before the first allocation, on
/// one processor, so the set's plain stores need no allocator lock.
fn keep_out(frame: Frame) -> bool {
    if holds_retired(frame, 0) {
        return true;
    }
    let filled = RETIRED_COUNT.load(Ordering::Relaxed);
    let room = RETIRED_ROOM.load(Ordering::Relaxed).min(RETIRED_CAPACITY);
    let Some(slot) = RETIRED.get(filled).filter(|_| filled < room) else {
        return false;
    };
    slot.store(frame + 1, Ordering::Relaxed);
    RETIRED_COUNT.store(filled + 1, Ordering::Release);
    true
}

/// Whether a boot check holds the bad-frame table, so that its own
/// retirements never reach the live table (`L.mm.109`): set by each check
/// before it retires, cleared by [`forget_checked_retirements`]. Check
/// builds only.
#[cfg(ferrix_checks = "on")]
static TABLE_HELD: AtomicBool = AtomicBool::new(false);

/// Whether a check holds the table. Check builds only.
#[cfg(ferrix_checks = "on")]
fn table_held() -> bool {
    TABLE_HELD.load(Ordering::Relaxed)
}

/// A product build has no check to hold it.
#[cfg(not(ferrix_checks = "on"))]
const fn table_held() -> bool {
    false
}

/// Hold the table for a check's retirements, or let it go.
#[cfg(ferrix_checks = "on")]
fn hold_table(hold: bool) {
    TABLE_HELD.store(hold, Ordering::Relaxed);
}

/// A product build holds nothing.
#[cfg(not(ferrix_checks = "on"))]
const fn hold_table(_hold: bool) {}

// CHECKS-ONLY: fs/btrfs_write_check/poison_check.rs; home: mm
/// Hold the bad-frame table for a check above the core that retires frames
/// it forgets after ([`forget_retired_for_check`] lets it go).
pub fn hold_table_for_check() {
    hold_table(true);
}

/// The bad-frame table's "full" line, said once.
static TABLE_FULL_SAID: AtomicBool = AtomicBool::new(false);

/// Undo stage 2's check: forget the last `count` retired frames, which the
/// check retired itself, and free each; give the set its room back and its
/// "full" line. Nothing else ever un-retires a frame.
fn forget_checked_retirements(count: usize) {
    let freed = with_frames(|frames| {
        let filled = RETIRED_COUNT.load(Ordering::Relaxed);
        let keep = filled.saturating_sub(count);
        for slot in RETIRED.iter().take(filled).skip(keep) {
            let stored = slot.swap(0, Ordering::Relaxed);
            // One charged to a job is its page still, and goes back with it: freed here
            // it would be freed twice, and its job's slot kept for good.
            if stored != 0 && frames.owner(stored - 1) == crate::object::quota::NONE {
                let _ = frames.deallocate(stored - 1, 0);
            }
        }
        RETIRED_COUNT.store(keep, Ordering::Release);
    });
    let _ = freed;
    RETIRED_ROOM.store(RETIRED_CAPACITY, Ordering::Relaxed);
    RETIRED_FULL_SAID.store(false, Ordering::Relaxed);
    hold_table(false);
}

/// The retired frames, in the order they were retired, into `out`; how many.
pub fn retired_frames(out: &mut [Frame]) -> usize {
    let filled = RETIRED_COUNT.load(Ordering::Acquire).min(RETIRED_CAPACITY);
    let mut written = 0;
    for (slot, place) in RETIRED.iter().take(filled).zip(out.iter_mut()) {
        let stored = slot.load(Ordering::Relaxed);
        if stored != 0 {
            *place = stored - 1;
            written += 1;
        }
    }
    written
}

/// Take a frame's charge off the job it was charged to, and charge it to
/// nobody from now on: for a frame the kernel keeps after that job's process
/// has gone (`object::pin`'s quarantine), so the job's counters come back to
/// zero while the frame is still held. Nothing for a frame charged to nobody,
/// or one that is not an allocated single frame.
pub(crate) fn disown_frame(frame: Frame) {
    let owner = with_frames(|frames| {
        let owner = frames.owner(frame);
        frames
            .set_owner(frame, crate::object::quota::NONE)
            .ok()
            .map(|()| owner)
    })
    .flatten();
    // After the allocator's lock, as `release_frame` does.
    if let Some(owner) = owner {
        uncharge_owner(owner);
    }
}

/// The quota slot a frame is charged to, or `quota::NONE`: which job a page
/// reclaim finds belongs to (`user::cache`).
pub(crate) fn frame_owner(frame: Frame) -> u32 {
    // NOALLOC: the frame allocator's per-frame record, looked up.
    with_frames(|frames| frames.owner(frame)).unwrap_or(crate::object::quota::NONE)
}

/// How many references there are to a frame.
///
/// For the fault handler's one real decision: a copy-on-write fault on a page
/// nobody else holds any more does not need to copy anything.
pub fn frame_references(frame: Frame) -> u32 {
    // NOALLOC: the frame allocator's per-frame record, looked up.
    with_frames(|frames| frames.entry(frame).map_or(0, PageEntry::refcount)).unwrap_or(0)
}

/// Frames currently free.
pub fn free_frames() -> u64 {
    with_frames(|frames| frames.free_frames()).unwrap_or(0)
}

/// Print which way a frame-count window moved, for a check about to fail on
/// it. `leaked` is the count expected at the end less the count found there:
/// above zero the check kept frames, below it something outside the window
/// gave frames back while it was open, which is not the check's leak.
pub fn print_frame_delta(check: &str, leaked: i64) {
    if leaked > 0 {
        crate::console::println!("  {check:<8} {leaked} frames not given back");
    } else if leaked < 0 {
        crate::console::println!(
            "  {check:<8} {} frames came back from outside the window",
            leaked.unsigned_abs()
        );
    }
}

/// Frames the allocator was given to manage: what `MemTotal` reports.
pub fn managed_frames() -> u64 {
    with_frames(|frames| frames.managed_frames()).unwrap_or(0)
}

/// Bytes currently out on the kernel heap to its callers: the heap's
/// allocated bytes less what the processors' caches hold (L.mm.96).
pub(crate) fn heap_allocated() -> usize {
    with_heap(|heap| heap.allocated_bytes()).saturating_sub(CACHED.load(Ordering::Relaxed))
}

/// Pages the heap has out as large blocks: those too big for a size class.
pub(crate) fn heap_large_pages() -> usize {
    with_heap(|heap| heap.large_pages())
}

/// Pages the heap is holding for its size classes.
pub fn heap_pages() -> usize {
    with_heap(|heap| heap.slab_pages() + heap.large_pages())
}

// ---------------------------------------------------------------------------
// The heap's page supply
// ---------------------------------------------------------------------------

/// Gives the heap pages out of the buddy allocator, addressed through the
/// direct map.
struct KernelPages;

// The page count's half of the contract is `Backing`'s own since L.mm.147
// (docs/HEAP-SLAB-GIVE-BACK.md): never more than a page's free objects.
// SAFETY: (KMEM) `allocate_pages` returns frames the buddy allocator handed
// out, contiguous, page aligned and nobody else's, through the direct map,
// which covers all of RAM for the life of the system. `read_link` and
// `write_link` are called only on addresses in pages the heap took and has
// not given back, so nothing aliases them. `slab_free` answers what
// `set_slab_free`, the heap alone, last wrote into the page's frame record
// under `FRAMES`, or 0 off the record (the page kept): never more than it has.
unsafe impl Backing for KernelPages {
    // Every certified level builds checks on (`tools/common/data/build-flags.toml`).
    const VERIFY_LINKS: bool = cfg!(ferrix_checks = "on");

    fn allocate_pages(&mut self, order: u8) -> Option<u64> {
        let frame = allocate_frames(order)?;
        count(Route::HeapTaken, 1 << order);
        Some(physmap(frame * PAGE_SIZE))
    }

    fn deallocate_pages(&mut self, address: u64, order: u8) {
        count(Route::HeapReturned, 1 << order);
        deallocate_frames(unmap(address) / PAGE_SIZE, order);
    }

    fn read_link(&self, at: u64) -> u64 {
        // SAFETY: (KMEM) as documented on the impl. Eight-byte aligned because every
        // size class is a multiple of eight and slab pages are page aligned.
        unsafe { core::ptr::read_volatile(at as *const u64) }
    }

    fn write_link(&mut self, at: u64, value: u64) {
        // SAFETY: (KMEM) as `read_link`.
        unsafe { core::ptr::write_volatile(at as *mut u64, value) };
    }

    fn slab_free(&self, page: u64) -> u16 {
        with_frames(|frames| frames.slab_free(unmap(page) / PAGE_SIZE)).unwrap_or(0)
    }

    fn set_slab_free(&mut self, page: u64, objects: u16) {
        let _ = with_frames(|frames| frames.set_slab_free(unmap(page) / PAGE_SIZE, objects));
    }

    fn links_disagree(&mut self, at: u64) -> ! {
        crate::panic::fatal!(
            crate::panic::catalog::HEAP_LINKS_DISAGREE,
            "a heap free list's links disagree at {at:#x}"
        );
    }
}

/// Each reservation's own heap (`L.mm.81`, `docs/microkernel/K12.md` §2.4):
/// the kernel objects a job with a reservation makes, in task context, over
/// pages drawn from that reservation alone. A shared heap could not keep the
/// promise: a page grown for a reserved job's object would have its other
/// slots taken by anyone's.
static HEAPS: [IrqSpinLock<Heap, crate::arch::Irq>; reservation::MOST] =
    [const { IrqSpinLock::new(Heap::new()) }; reservation::MOST];

/// A reservation's heap's page supply: frames drawn from it only
/// (`reservation::Floor::Drawn`), refused once it has no room.
struct ReservedPages(Reservation);

// SAFETY: (KMEM) as `KernelPages`: `allocate_pages` returns frames the buddy
// allocator handed out, drawn from the reservation, addressed through the
// direct map; the link and slab accessors are `KernelPages`' own, on pages
// this heap took and has not given back, so `slab_free` answers no more than
// the page's free objects, as there.
unsafe impl Backing for ReservedPages {
    const VERIFY_LINKS: bool = KernelPages::VERIFY_LINKS;

    fn allocate_pages(&mut self, order: u8) -> Option<u64> {
        let frame = take_frames(order, reservation::Floor::Drawn(self.0))?;
        count(Route::HeapTaken, 1 << order);
        Some(physmap(frame * PAGE_SIZE))
    }

    fn deallocate_pages(&mut self, address: u64, order: u8) {
        // Nothing of this job's stays on a frame that goes back to untyped (K16.8).
        #[cfg(ferrix_kernel_memory = "retyped")]
        // SAFETY: (KMEM) the heap gives these pages back whole: nothing else names them.
        unsafe {
            (address as *mut u8).write_bytes(0, (PAGE_SIZE as usize) << order);
        }
        KernelPages.deallocate_pages(address, order);
    }

    fn read_link(&self, at: u64) -> u64 {
        KernelPages.read_link(at)
    }

    fn write_link(&mut self, at: u64, value: u64) {
        KernelPages.write_link(at, value);
    }

    fn slab_free(&self, page: u64) -> u16 {
        KernelPages.slab_free(page)
    }

    fn set_slab_free(&mut self, page: u64, objects: u16) {
        KernelPages.set_slab_free(page, objects);
    }

    fn links_disagree(&mut self, at: u64) -> ! {
        KernelPages.links_disagree(at)
    }
}

/// The heap of reservation `entry`, if it has one.
fn reserved_heap(entry: Reservation) -> Option<&'static IrqSpinLock<Heap, crate::arch::Irq>> {
    usize::from(entry)
        .checked_sub(1)
        .and_then(|at| HEAPS.get(at))
}

/// The reservation the heap page holding `address` was drawn from, or
/// [`NO_RESERVATION`]: which heap an object there belongs to (`L.mm.81`).
/// No lock: a page's tag is written before the heap is given the page and
/// cleared after it gives the page back, so it cannot change under a live
/// object.
pub(crate) fn heap_drawn_from(address: u64) -> Reservation {
    drawn_from(unmap(address & !(PAGE_SIZE - 1)) / PAGE_SIZE)
}

/// The kernel's `alloc` implementation.
struct KernelAllocator;

#[cfg(ferrix_personality = "user")]
pub mod initrd_cut;
#[cfg(ferrix_kernel_memory = "retyped")]
pub mod seal;
#[cfg(ferrix_kernel_memory = "retyped")]
pub mod seal_check;

// SAFETY: (KMEM) `alloc` returns either null or the address of a block of at least
// `layout.size()` bytes, aligned to `layout.align()`, which no other live
// allocation overlaps — that is `ferrix_heap`'s contract, and its tests are
// where it is checked. `dealloc` is only called with a pointer and layout from
// a matching `alloc`, which is what `GlobalAlloc` requires of its caller.
unsafe impl GlobalAlloc for KernelAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let request = Request::new(layout.size(), layout.align());
        if reserve::bypassing_heap()
            && let Some(address) = reserve::draw(request, || false)
        {
            return address as *mut u8;
        }
        // A job with a reservation, in task context, is served by its own
        // heap while the reservation has room, and by the shared heap after
        // (`L.mm.81`); interrupt context never draws (`reservation_for`).
        let (entry, scoped) = heap_entry(request);
        // The reserve's check makes the heap refuse its own task's
        // allocations, so that the fallback below is what answers them
        // (L.mm.37, L.mm.139; `reserve::refuse_heap_for`).
        let heap_tried = !reserve::heap_refused_here();
        let address = (heap_tried && entry != NO_RESERVATION)
            .then(|| drawn_attempt(entry, request))
            .flatten()
            .or_else(|| {
                // A scoped allocation past its reservation's room is
                // counted, and served by the shared heap as before
                // (`L.mm.140`, [`scope_overrun`]).
                let shared = heap_tried && (!scoped || scope_overrun(entry));
                shared.then(|| from_shared_heap(request)).flatten()
            })
            // Refused even after the drain: inside a reserved section, the
            // reserve serves it instead (`mm/reserve.rs`, finding F-23), and
            // so it does for the task killing for the heap (L.mm.139).
            .or_else(|| reserve::draw(request, crate::object::oom::killing_for_the_heap));
        // A null return is how `GlobalAlloc` reports failure. A fallible
        // caller -- `try_reserve`, `ferrix_fallible` -- turns it into an
        // error; an infallible one calls the allocation error handler, and
        // the count is how the panic that follows is recognised as that.
        // The kernel's own frames, those beyond the promise, below half the
        // watermark: an allocation that may block lifts them again, before
        // one that cannot finds none.
        if HEADROOM_SHORT.load(Ordering::Relaxed) {
            refill_headroom();
        }
        address.map_or_else(
            || {
                let _ = REFUSALS.fetch_add(1, Ordering::Relaxed);
                core::ptr::null_mut()
            },
            |address| address as *mut u8,
        )
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        let request = Request::new(layout.size(), layout.align());
        let address = pointer as u64;
        // No heap memory but the large path's lies outside the direct map
        // (`L.mm.142`): one compare with constants on every free.
        if large::in_dynamic_space(address) {
            large::free(address, layout.size());
            return;
        }
        let entry = heap_drawn_from(address);
        if let Some(heap) = reserved_heap(entry) {
            heap.lock()
                .deallocate(&mut ReservedPages(entry), address, request);
            return;
        }
        let freed = Heap::class_of(request).and_then(|class| {
            with_cache(|cache| {
                if !cache.keep(class, address) {
                    // Full: REFILL of its objects and this one go back under one
                    // hold of the heap (L.mm.94).
                    let before = cache.held_bytes();
                    with_heap(|heap| cache.overflow(heap, &mut KernelPages, class, address));
                    let _ = CACHED
                        .fetch_sub(before.saturating_sub(cache.held_bytes()), Ordering::Relaxed);
                    return;
                }
                let _ = CACHED.fetch_add(class_bytes(class), Ordering::Relaxed);
            })
        });
        if freed.is_none() {
            with_heap(|heap| heap.deallocate(&mut KernelPages, address, request));
        }
    }
}

// ---------------------------------------------------------------------------
// Per-processor heap caches (docs/HEAP-CACHES.md)
// ---------------------------------------------------------------------------

/// Each processor's cache of free heap objects, behind a lock of its own:
/// taken by its processor for every allocation and free of a size class, and
/// by [`drain_caches`] from any.
static CACHES: [IrqSpinLock<CpuCache, crate::arch::Irq>; MAX_CPUS] =
    [const { IrqSpinLock::new(CpuCache::new()) }; MAX_CPUS];

/// Whether each processor holds its cache lock: what [`drain_caches`] stops
/// on, since it takes every cache lock (L.mm.97).
static HOLDING: [AtomicBool; MAX_CPUS] = [const { AtomicBool::new(false) }; MAX_CPUS];

/// Bytes the caches hold: the heap counts them allocated, and no caller holds
/// them. Changed under the lock of the cache it is about.
static CACHED: AtomicUsize = AtomicUsize::new(0);

/// Run `body` on this processor's cache, under its lock, with interrupts
/// masked before the processor's number is read so the task cannot move
/// between the read and the lock. `None` before the processor's own register
/// is installed: the caller goes to the heap.
fn with_cache<T>(body: impl FnOnce(&mut CpuCache) -> T) -> Option<T> {
    let saved = <crate::arch::Irq as IrqControl>::disable();
    let cpu = crate::smp::this_cpu().map(|cpu| cpu.logical);
    let done = cpu
        .and_then(|cpu| Some((cpu, CACHES.get(cpu)?)))
        .map(|(cpu, lock)| {
            let mut cache = lock.lock();
            if let Some(flag) = HOLDING.get(cpu) {
                flag.store(true, Ordering::Relaxed);
            }
            let done = body(&mut cache);
            if let Some(flag) = HOLDING.get(cpu) {
                flag.store(false, Ordering::Relaxed);
            }
            done
        });
    <crate::arch::Irq as IrqControl>::restore(saved);
    done
}

/// An allocation of `request` from this processor's cache, refilled from the
/// heap when empty (L.mm.93); a request no class serves, or one made before
/// the caches are reachable, from the heap.
fn allocate_through_caches(request: Request) -> Option<u64> {
    let class = Heap::class_of(request).filter(|_| request.align.is_power_of_two());
    let cached = class.and_then(|class| {
        with_cache(|cache| {
            if let Some(object) = cache.take(class) {
                let _ = CACHED.fetch_sub(class_bytes(class), Ordering::Relaxed);
                return Some(object);
            }
            let before = cache.held_bytes();
            let object = with_heap(|heap| cache.refill(heap, &mut KernelPages, class).ok());
            let _ = CACHED.fetch_add(cache.held_bytes().saturating_sub(before), Ordering::Relaxed);
            object
        })
    });
    match cached {
        Some(object) => object,
        None => with_heap(|heap| heap.allocate(&mut KernelPages, request).ok()),
    }
}

/// The size of a class's objects; zero for no class, which no caller asks.
fn class_bytes(class: usize) -> usize {
    ferrix_heap::CLASS_SIZES.get(class).copied().unwrap_or(0)
}

/// `attempt`, and if the heap refused it, every cache drained and `attempt`
/// once more (L.mm.95) -- unless the refusal was the failure injection's,
/// which is answered as it stands (L.mm.98). Called with no cache lock and
/// no heap lock held, as the drain must be; `reserve::enter` calls it with
/// interrupts masked as well, so a section's drain runs masked over every
/// cache in turn.
pub(crate) fn heap_or_drain<T>(mut attempt: impl FnMut() -> Option<T>) -> Option<T> {
    let injected = fallible::injected_failures();
    attempt().or_else(|| {
        // The injection's count is global: one armed on another processor
        // in the same window also keeps this refusal from its retry. Only
        // checks arm it, and a refusal not retried fails closed.
        if fallible::injected_failures() != injected {
            return None;
        }
        let _ = drain_caches();
        attempt()
    })
}

/// Reclaims one heap allocation refused after the drain makes before its
/// refusal stands ([`heap_or_reclaim`]): as many as a page of the cache
/// makes (`fs::pages`, `RECLAIMS`).
const HEAP_RECLAIMS: u32 = 8;

/// How long one refused heap allocation reclaims before a kill may be asked
/// for, however much each reclaim gives.
const HEAP_RECLAIM_NANOS: u64 = 1_000_000_000;

/// Rounds in which a refused heap allocation ([`heap_or_reclaim`]) or
/// reservation growth asks for no kill while
/// each reclaim gives back all it was asked for ([`reservation_grow`]): each leaves the
/// growth short only of what programs took meanwhile, so a few settle it.
const GROWTH_RECLAIMS: u32 = 128;

/// Rounds a refused reservation growth waits for a kill's memory, a
/// millisecond each, before it walks the cache again after a reclaim that
/// found nothing: the volume's lock is held meanwhile.
const GROWTH_DRY_ROUNDS: u32 = 8;

/// Pages one reclaim for the kernel's heap asks for at least -- a fill's
/// run, as `object::oom` asks for a fault -- and at most, 64 MiB, as
/// `object::oom::reclaim_for` bounds one round; and what the free count
/// lacks of the programs' floor ([`program_floor`]) besides, in both.
const HEAP_RECLAIM_LEAST: u64 = 32;
const HEAP_RECLAIM_MOST: u64 = 16384;

/// Set while the kernel's own frames have taken the free count below half
/// the watermark beyond the promise ([`note_headroom`]), until a reclaim lifts it again
/// ([`refill_headroom`]). Read on every heap allocation: one load.
static HEADROOM_SHORT: AtomicBool = AtomicBool::new(false);

/// Set while one task refills the headroom, so that two do not walk the
/// cache for it at once.
static REFILLING: AtomicBool = AtomicBool::new(false);

/// When a refill of the headroom last gave nothing back, in
/// `timer::now_nanos`; none is tried again within [`REFILL_PAUSE_NANOS`],
/// so that a machine with no clean cache left does not walk the cache at
/// every allocation.
static REFILL_FOUND_NOTHING: AtomicU64 = AtomicU64::new(0);
const REFILL_PAUSE_NANOS: u64 = 10_000_000;

/// Note what a kernel frame left free, in the allocator's hold: with less than
/// half the watermark beyond the reservations' `promise`, where the kernel is
/// refused (`L.mm.78`), the next heap allocation that may block refills it
/// (L.mm.137). Until 2027-01-01 the promise was left out, and one of half a
/// watermark or more, as btrfsd's of 144 MiB is for good under `max`, hid every shortage.
/// A store only when it changes.
fn note_headroom(left: u64, promise: u64) {
    let short = left < promise + watermark() / 2;
    if HEADROOM_SHORT.load(Ordering::Relaxed) != short {
        HEADROOM_SHORT.store(short, Ordering::Relaxed);
    }
}

/// Whether a kernel-heap allocation made here may answer the machine's
/// shortage with a reclaim (L.mm.136): only where it may block -- no spin
/// lock held, interrupts on, not in interrupt context
/// ([`crate::sched::may_block`]) -- since a reclaim must be begun with no
/// spin lock held; and not inside a reclaim, which is never begun twice
/// (FX-0973). It is what `check-stack-depth` leaves the kill out of a
/// timer's interrupt by (`INTERRUPT_CANNOT`).
// CHECKS-ONLY: user/rehome_cache_check.rs
pub(crate) fn heap_may_reclaim() -> bool {
    crate::sched::may_block()
        && !crate::irq::in_interrupt()
        && crate::sched::with_current(crate::sched::Task::reclaiming) == Some(false)
}

/// Whether a refusal is, or may be, the failure injection's, and so is
/// answered as it stands, as `heap_or_drain` answers it (L.mm.98): the
/// injection's count moved since `injected`, read before the attempt, or
/// this task is the one whose allocations it fails. The count is global:
/// another task's injection in the same window keeps this refusal from its
/// reclaim too, which fails closed.
fn injection_refused(injected: u64) -> bool {
    fallible::injected_failures() != injected || fallible::injecting_here()
}

/// One reclaim of clean cache anywhere and the heap the shrinker gives
/// back ([`crate::user::cache::reclaim`]), for `pages` of the kernel's own
/// and what the free count lacks of [`program_floor`] besides: whether it gave
/// any back. Called only where [`heap_may_reclaim`] said yes.
fn reclaim_for_kernel(pages: u64) -> bool {
    reclaimed_for_kernel(pages).0
}

/// [`reclaim_for_kernel`], and whether it gave back every page it asked for:
/// there was clean cache enough, and may be more.
fn reclaimed_for_kernel(pages: u64) -> (bool, bool) {
    let short = (program_floor() + 1).saturating_sub(free_frames());
    let want = pages
        .clamp(HEAP_RECLAIM_LEAST, HEAP_RECLAIM_MOST)
        .saturating_add(short);
    let done = crate::user::cache::reclaim(crate::object::quota::NONE, want);
    (done.gave(), done.stolen >= want)
}

/// Lift the free count back over the programs' floor after the kernel's own
/// frames took it half the watermark below, where the allocation that saw so
/// may block (L.mm.137): what Linux's reclaim at its low watermark does. The
/// kernel's allocations go on below that floor, programs' do not, and
/// nothing else gave those frames back: at the floor the kernel lived on
/// the watermark's frames alone however much clean cache the machine held,
/// and a burst of them -- a btrfs transaction's tree nodes -- left none for
/// what cannot wait, such as an insert under a spin lock
/// (`docs/BTRFS-PRESSURE.md`, "The transaction aborted out of memory").
fn refill_headroom() {
    if !heap_may_reclaim() || fallible::injecting_here() || REFILLING.swap(true, Ordering::Acquire)
    {
        return;
    }
    let now = crate::timer::now_nanos();
    let quiet = REFILL_FOUND_NOTHING.load(Ordering::Relaxed);
    if quiet == 0 || now.saturating_sub(quiet) >= REFILL_PAUSE_NANOS {
        if reclaim_for_kernel(HEAP_RECLAIM_LEAST) {
            REFILL_FOUND_NOTHING.store(0, Ordering::Relaxed);
        } else {
            REFILL_FOUND_NOTHING.store(now.max(1), Ordering::Relaxed);
        }
    }
    note_headroom(free_frames(), outstanding_promise());
    REFILLING.store(false, Ordering::Release);
}

/// A heap allocation of `request` the heap refused even after every cache
/// was drained, answered as a program's frame at the machine's floor is
/// (L.mm.136): a reclaim ([`reclaim_for_kernel`]) and the heap tried again,
/// while a reclaim gives some back. One that gave all it was asked for has
/// cache left, whoever took what it gave, and goes on for [`GROWTH_RECLAIMS`]
/// rounds; those that gave part, at most [`HEAP_RECLAIMS`] times; and one that
/// gave nothing waits for another task's that is under way
/// ([`crate::user::cache::another_reclaims`]), or tries once more where none is. For no longer than
/// [`HEAP_RECLAIM_NANOS`] in all: past it a kill may be asked for (F-109 (c)).
/// Only where [`heap_may_reclaim`] says so, and never for a refusal the
/// injection made ([`injection_refused`]); anywhere else, and once a
/// reclaim gives nothing back, the refusal stands as before.
fn heap_or_reclaim(request: Request, injected: u64) -> Option<u64> {
    if injection_refused(injected) || !heap_may_reclaim() {
        return None;
    }
    // A reclaim's own allocations are not the scoped task's to draw from
    // its reservation (ledger 8448 A1, W1.3).
    let _suspended = heap_scope_suspended();
    // A size class is refilled a page at a time; a larger request is a
    // block of its order.
    let order = Heap::class_of(request).map_or_else(|| Heap::order_of(request), |_| Ok(0));
    let pages = 1_u64 << order.ok()?;
    let until = crate::timer::now_nanos().saturating_add(HEAP_RECLAIM_NANOS);
    let mut parts = 0;
    for _ in 0..GROWTH_RECLAIMS {
        let (gave, all) = reclaimed_for_kernel(pages);
        // Before the failure counts: frames a large free keeps for its
        // shootdown are room a purge gives back (R6F.7).
        if !gave && !large::purge_held() && !crate::user::cache::another_reclaims() {
            // Once more: another's may have ended since, its frames back.
            return shared_attempt(request, injected);
        }
        match attempt_after_a_reclaim(request, injected, pages, all) {
            Ok(address) => return Some(address),
            Err(part) => parts += u32::from(gave && part),
        }
        if parts == HEAP_RECLAIMS || crate::timer::now_nanos() > until {
            return None;
        }
    }
    None
}

/// The heap tried again after a reclaim for `pages`; or whether that reclaim counts as
/// one that gave part: it did not give `all`, or the heap is refused with frames enough
/// free, for want of a run, which no reclaim makes.
fn attempt_after_a_reclaim(
    request: Request,
    injected: u64,
    pages: u64,
    all: bool,
) -> Result<u64, bool> {
    if attempt_refused() {
        return Err(!all);
    }
    let address = shared_attempt(request, injected)
        .ok_or_else(|| !all || free_frames() > heap_floor().saturating_add(pages))?;
    let _ = HEAP_RECLAIMED.fetch_add(1, Ordering::Relaxed);
    Ok(address)
}

/// Run `kill` -- the machine-wide OOM kill for the kernel's heap -- marked
/// inside a reclaim, so that a heap allocation it makes and the heap
/// refuses fails as it stands rather than reclaim or kill again
/// ([`heap_may_reclaim`]). The mark is put back to false, not to what it
/// was: the only caller has just found it false ([`heap_may_reclaim`]).
fn while_killing<R>(kill: impl FnOnce() -> R) -> R {
    let marked = crate::sched::with_current(|task| task.swap_reclaiming(true)).is_some();
    let answer = kill();
    if marked {
        let _ = crate::sched::with_current(|task| task.swap_reclaiming(false));
    }
    answer
}

/// A heap allocation of `request` that the drain and the reclaims
/// ([`heap_or_reclaim`]) could not serve: no clean cache is left to give
/// back. Where it may block, and never for the failure injection's refusal,
/// the machine-wide OOM kill makes room (L.mm.138,
/// [`crate::object::oom::for_kernel_heap`]) and the heap is tried again
/// while it answers retry, at most
/// [`crate::object::oom::KERNEL_HEAP_ANSWERS`] times; a running process
/// that was chosen, nothing to kill, or the answers spent, and the refusal
/// stands as before. Only while the free count is under the watermark beyond
/// the outstanding promise ([`heap_floor`]): a refusal with frames free
/// above it is the heap's own (no run of the order asked for), which no kill
/// would answer, and nor would one answer a block larger than the heap serves,
/// however few are free. The kernel is refused at the
/// promise, so it counts; until 2027-01-01 it did not, and beside one larger
/// than the watermark no kill was asked (F-109 (c)). Whom it chooses is
/// `object::oom`'s `gives`: of a process in a job with a reservation, only what
/// it holds past that counts.
fn heap_or_kill(request: Request, injected: u64) -> Option<u64> {
    use crate::object::oom::{self, Answer};
    if Heap::order_of(request).is_err() || injection_refused(injected) || !heap_may_reclaim() {
        return None;
    }
    // Nor the kill's: what it allocates and frees goes by the shared heap
    // (ledger 8448 A1, W1.3).
    let _suspended = heap_scope_suspended();
    // No kill for frames a purge would give back (R6F.7).
    if large::purge_held()
        && !attempt_refused()
        && let Some(address) = shared_attempt(request, injected)
    {
        return Some(address);
    }
    for _ in 0..oom::KERNEL_HEAP_ANSWERS {
        if free_frames() >= heap_floor() {
            // Once more: what a kill gave back may have come since the last attempt.
            if attempt_refused() {
                return None;
            }
            return shared_attempt(request, injected);
        }
        if while_killing(oom::for_kernel_heap) != Answer::Retry {
            return None;
        }
        if let Some(address) = shared_attempt(request, injected) {
            return Some(address);
        }
    }
    None
}

/// Whether round `round` of a growth, whose reclaim `gave` nothing, is one of the
/// first and waited for another task's ([`crate::user::cache::another_reclaims`]).
fn another_within(round: u32, gave: bool) -> bool {
    !gave && round < HEAP_RECLAIMS && crate::user::cache::another_reclaims()
}

/// Grow reservation `entry` to `frames` for the kernel heap a scoped writer
/// is about to draw (W1): refused as [`reservation_resize`] refuses, and
/// then, where it may block and for no failure injection's sake, answered in
/// at most `oom::KERNEL_HEAP_ANSWERS` rounds (`L.mm.146`). A round reclaims
/// clean cache and tries the growth again. A reclaim that gave all it was
/// asked for has cache left, whatever became of what it gave -- programs
/// filling pages take frames down to the same count -- so no kill is asked in
/// the first [`GROWTH_RECLAIMS`] rounds of such, nor in the first
/// [`HEAP_RECLAIMS`] of one that gave part. Past them, or once a reclaim
/// gives nothing, a round asks the machine-wide kill as well (`L.mm.138`),
/// and goes on while that answers retry. Meanwhile the frames it adds are kept from
/// programs ([`reservation::Waiting`]), or they take what each round gives back.
///
/// Before 2026-12-31 the reclaims ended at eight and the kills went on alone,
/// one each quarter of a second: a program of four threads turning from
/// reading files to writing them had the disks' five drivers killed
/// (test-btrfs-stress).
///
/// Refused for want of free frames is: fewer than the watermark, the
/// outstanding promise and the growth together. The promise is the heap the
/// operation would otherwise take as it went, so it is made room for before
/// the operation's first change rather than in its middle. The caller holds
/// no spin lock and is in no heap scope's draw: the scope is suspended for
/// the reclaims' and the kill's own allocations.
///
/// # Errors
///
/// What the last resize answered: [`Refused::Short`] when nothing made
/// room, [`Refused::Unbound`] for an entry not bound.
pub fn reservation_grow(entry: Reservation, frames: u64) -> Result<(), Refused> {
    use crate::object::oom::{self, Answer};
    let mut answer = reservation_resize(entry, frames);
    if !matches!(answer, Err(Refused::Short(_)))
        || !heap_may_reclaim()
        || fallible::injecting_here()
    {
        return answer;
    }
    let _suspended = heap_scope_suspended();
    let _waiting = reservation::Waiting::begin(entry, frames);
    // Rounds yet without a reclaim, after one that found nothing.
    let mut dry = 0;
    for round in 0..oom::KERNEL_HEAP_ANSWERS {
        let Err(Refused::Short(_)) = answer else {
            return answer;
        };
        if dry == 0 {
            // A little more than it is short of, which the reclaim adds itself: what
            // the free count lacks of the programs' floor, with the growth in it.
            let (gave, all) = reclaimed_for_kernel(HEAP_RECLAIM_LEAST);
            let waited = another_within(round, gave);
            // With nothing given too: another's may have ended since.
            answer = reservation_resize(entry, frames);
            if answer.is_ok() {
                let _ = RESERVATION_RECLAIMED.fetch_add(u64::from(gave), Ordering::Relaxed);
                return answer;
            }
            let most = if all { GROWTH_RECLAIMS } else { HEAP_RECLAIMS };
            if waited || (gave && round < most) {
                continue;
            }
            if !gave {
                dry = GROWTH_DRY_ROUNDS;
            }
        } else {
            dry -= 1;
        }
        // No kill for frames a large free keeps for its shootdown: a purge
        // gives them back (`L.mm.143`, ledger 8583 C3).
        if !large::purge_held() && while_killing(oom::for_kernel_heap) != Answer::Retry {
            break;
        }
        answer = reservation_resize(entry, frames);
    }
    answer
}

/// Refused heap allocations a reclaim let in ([`heap_or_reclaim`]).
static HEAP_RECLAIMED: AtomicU64 = AtomicU64::new(0);

/// Refused reservation growths a reclaim let in ([`reservation_grow`]).
static RESERVATION_RECLAIMED: AtomicU64 = AtomicU64::new(0);

// CHECKS-ONLY: user/rehome_cache_check.rs
/// How many refused reservation growths a reclaim let in since boot: what
/// the check of L.mm.146 reads, as [`heap_reclaimed`] for L.mm.136.
pub(crate) fn reservation_reclaimed() -> u64 {
    RESERVATION_RECLAIMED.load(Ordering::Relaxed)
}

// CHECKS-ONLY: user/rehome_cache_check.rs
/// How many refused heap allocations a reclaim let in since boot: what the
/// check of L.mm.136 reads, to tell a refusal answered by a reclaim from an
/// allocation that found room without one.
pub(crate) fn heap_reclaimed() -> u64 {
    HEAP_RECLAIMED.load(Ordering::Relaxed)
}

/// The heap's own count of bytes out, the caches' objects included: what
/// the cache checks hold the caches' moves to.
pub(crate) fn heap_raw_allocated() -> usize {
    with_heap(|heap| heap.allocated_bytes())
}

/// Objects of `class` this processor's cache holds, or `None` before the
/// caches are reachable.
pub(crate) fn cached_here(class: usize) -> Option<usize> {
    with_cache(|cache| cache.held(class))
}

/// Bytes the caches hold, as [`heap_allocated`] takes them off.
pub(crate) fn cached_bytes() -> usize {
    CACHED.load(Ordering::Relaxed)
}

// CHECKS-ONLY: user/alloc_check.rs, fs/btrfs_write_check/clean_check.rs
/// Give everything every processor's cache holds back to the heap, one
/// cache lock at a time with the heap's under it (L.mm.97). Entered with no
/// cache lock held on this processor: one held here would be taken again,
/// so that stops the machine (FX-0012). Returns the objects given back.
#[doc(hidden)]
pub fn drain_caches() -> usize {
    let saved = <crate::arch::Irq as IrqControl>::disable();
    let here = crate::smp::this_cpu().map(|cpu| cpu.logical);
    let held = here
        .and_then(|cpu| HOLDING.get(cpu))
        .is_some_and(|flag| flag.load(Ordering::Relaxed));
    <crate::arch::Irq as IrqControl>::restore(saved);
    if held {
        crate::panic::fatal!(
            crate::panic::catalog::HEAP_DRAIN_UNDER_CACHE_LOCK,
            "the heap caches were drained with this processor's cache lock held"
        );
    }
    let mut given = 0;
    for lock in &CACHES {
        let mut cache = lock.lock();
        let before = cache.held_bytes();
        given += with_heap(|heap| cache.drain(heap, &mut KernelPages));
        let _ = CACHED.fetch_sub(before, Ordering::Relaxed);
    }
    given
}

#[global_allocator]
static ALLOCATOR: KernelAllocator = KernelAllocator;

/// Allocations the heap has refused, reserve and all, since boot.
static REFUSALS: AtomicU64 = AtomicU64::new(0);

/// How many allocations the heap has refused since boot: nonzero before the
/// panic an infallible allocation's failure ends in.
pub(crate) fn heap_refusals() -> u64 {
    REFUSALS.load(Ordering::Relaxed)
}

// ---------------------------------------------------------------------------
// Kernel mappings
// ---------------------------------------------------------------------------

/// Physical address of the root page table the loader installed.
static ROOT_TABLE: AtomicU64 = AtomicU64::new(0);

/// A window of kernel address space with nothing mapped in it, faulted in a
/// page at a time on first touch.
///
/// Stage 3 uses it to prove the fault path works end to end. It is the same
/// mechanism stage 6 uses for every anonymous user mapping, which is the point
/// of testing it this way: a fault is resolved by *making the mapping true* and
/// letting the instruction retry, never by stepping over it.
pub const DEMAND_WINDOW: u64 = crate::vmap::DEMAND_WINDOW;

/// Size of that window.
pub(crate) const DEMAND_WINDOW_SIZE: u64 = 2 * 1024 * 1024;

/// True if `address` is inside the on-demand window.
pub(crate) fn is_demand_window(address: u64) -> bool {
    (DEMAND_WINDOW..DEMAND_WINDOW + DEMAND_WINDOW_SIZE).contains(&address)
}

/// Physical memory as the kernel sees it once the frame allocator is up:
/// through the direct map, with page table frames from the buddy.
///
/// Replaces `EarlyMemory`'s pool in `.bss`, which only ever had sixteen frames
/// and existed to get the console mapped before there was an allocator.
struct KernelPhysMem;

// SAFETY: (TRANSLATE) `read` and `write` go through the direct map, which covers every byte
// of RAM and is the only mapping of it the kernel holds, so nothing can alias
// them. `allocate_table` returns a frame from the buddy allocator, which hands
// each one out once; it is page aligned because frames are, and zeroed here
// before it is returned.
unsafe impl PhysMem for KernelPhysMem {
    fn read(&self, at: PhysAddr) -> u64 {
        // SAFETY: (TRANSLATE) as documented on the impl; `at` is a descriptor address.
        unsafe { core::ptr::read_volatile(physmap(at.0) as *const u64) }
    }

    fn write(&mut self, at: PhysAddr, value: u64) {
        // SAFETY: (TRANSLATE) as documented on the impl.
        unsafe { core::ptr::write_volatile(physmap(at.0) as *mut u64, value) };
    }

    fn allocate_table(&mut self) -> Option<PhysAddr> {
        let frame = allocate_frames(0)?;
        let address = frame * PAGE_SIZE;
        // A page table built on someone else's leftovers translates to wherever
        // they pointed, so this zeroing is not optional.
        //
        // SAFETY: (TRANSLATE) the frame was just allocated to us and nothing else refers to
        // it; the direct map makes it writable.
        unsafe { core::ptr::write_bytes(physmap(address) as *mut u8, 0, PAGE_SIZE as usize) };
        Some(PhysAddr(address))
    }
}

/// A program's page tables: [`KernelPhysMem`], with every table it makes
/// charged to the job the running task is in, as [`allocate_user_frame`]
/// charges a page (`object::quota`). A table is freed through
/// [`deallocate_frames`], which takes the charge back wherever that happens.
///
/// A program's tables are refused at the [`WATERMARK`], as its pages are,
/// whether or not there is a job to charge (`L.mm.73`): the rule follows the
/// route, a user mapping, not the owner, so a program in the tree's root,
/// whose job has no slot, is held to it too.
struct ChargedTables {
    /// The job's quota slot, or `quota::NONE`.
    owner: u32,
    /// Whether these are a program's tables, for a user mapping.
    program: bool,
}

// SAFETY: (TRANSLATE) every descriptor access is `KernelPhysMem`'s, whose argument this
// inherits; `allocate_table` returns a frame the buddy allocator handed out
// once, page aligned, zeroed before it is returned, and charged besides.
unsafe impl PhysMem for ChargedTables {
    fn read(&self, at: PhysAddr) -> u64 {
        KernelPhysMem.read(at)
    }

    fn write(&mut self, at: PhysAddr, value: u64) {
        KernelPhysMem.write(at, value);
    }

    fn allocate_table(&mut self) -> Option<PhysAddr> {
        if !self.program {
            return KernelPhysMem.allocate_table();
        }
        // A program's table is a program's demand: refused at the watermark,
        // as its pages are, and zeroed for the reason
        // `KernelPhysMem::allocate_table` gives.
        let take = || {
            allocate_program_frames(0, self.owner).map(|frame| {
                zero_frame(frame);
                PhysAddr(frame * PAGE_SIZE)
            })
        };
        if self.owner == crate::object::quota::NONE {
            return take();
        }
        // Charged and tagged as a table, so that `memory.stat` counts it apart
        // and its free takes back a table's charge ([`TABLE_OWNER`]).
        crate::object::quota::charge_table(self.owner).ok()?;
        let table = take();
        let owned = table.and_then(|table| {
            with_frames(|frames| frames.set_owner(table.0 / PAGE_SIZE, self.owner | TABLE_OWNER))
                .and_then(Result::ok)
                .map(|()| table)
        });
        match (table, owned) {
            (_, Some(table)) => Some(table),
            (Some(table), None) => {
                // Not tagged, so this uncharges nothing; the charge goes below.
                deallocate_frames(table.0 / PAGE_SIZE, 0);
                crate::object::quota::uncharge_table(self.owner);
                None
            }
            (None, None) => {
                crate::object::quota::uncharge_table(self.owner);
                None
            }
        }
    }
}

/// Map `len` bytes of kernel address space at `virt` onto `phys`.
pub(crate) fn map_kernel(
    virt: u64,
    phys: u64,
    len: u64,
    flags: MapFlags,
) -> Result<(), ferrix_paging::MapError> {
    with_tables(|mapper| {
        mapper.map_range(
            &mut KernelPhysMem,
            VirtAddr(virt),
            PhysAddr(phys),
            len.next_multiple_of(PAGE_SIZE),
            flags,
        )
    })?;
    // The table walker is a separate observer of memory: on AArch64 it cannot
    // see a descriptor still sitting in a store buffer, and the barrier inside
    // this is what makes the mapping real.
    crate::arch::flush_tlb();
    Ok(())
}

/// Resolve a fault in the on-demand window by mapping a fresh zeroed page.
pub(crate) fn map_demand_page(address: u64) -> Result<(), MemoryError> {
    let page = address & !(PAGE_SIZE - 1);
    let frame = allocate_frames(0).ok_or(MemoryError::NoUsableMemory)?;

    // Anonymous memory reads as zero, and a page handed to a program still
    // holding the last owner's data is an information leak, so this is a
    // correctness requirement rather than tidiness.
    //
    // SAFETY: (FRAME) the frame was just allocated to us and the direct map covers it.
    unsafe { core::ptr::write_bytes(physmap(frame * PAGE_SIZE) as *mut u8, 0, PAGE_SIZE as usize) };

    map_kernel(page, frame * PAGE_SIZE, PAGE_SIZE, MapFlags::KERNEL_DATA)
        .map_err(|_| MemoryError::NoUsableMemory)
}

/// Translate a kernel virtual address the way the hardware would.
pub fn translate(virt: u64) -> Option<u64> {
    with_tables(|mapper| {
        mapper
            .translate(&KernelPhysMem, VirtAddr(virt))
            .map(|at| at.0)
    })
}

/// Translate an address through the tree rooted at `root`, the way the
/// hardware would if that root were installed.
///
/// The counterpart of [`map_in`], and it takes no lock for the same reason
/// that one does not: the caller owns the tree. An address space that other
/// processors may be faulting in holds its own lock across this.
pub fn translate_in(root: u64, virt: u64) -> Option<u64> {
    let mapper: Mapper<crate::arch::PageEncoding> = Mapper::new(PhysAddr(root));
    mapper
        .translate(&KernelPhysMem, VirtAddr(virt))
        .map(|at| at.0)
}

/// Visit the leaves of the tree rooted at `root` in address order, until
/// `visit` returns false. Takes no lock, as [`translate_in`]: the caller holds
/// the address space's own across it.
#[cfg_attr(
    not(target_arch = "x86_64"),
    expect(
        dead_code,
        reason = "only x86-64's machine check finds a poisoned frame's address"
    )
)]
pub(crate) fn for_each_leaf_in(root: u64, visit: impl FnMut(ferrix_paging::Leaf) -> bool) {
    let mapper: Mapper<crate::arch::PageEncoding> = Mapper::new(PhysAddr(root));
    let _ = mapper.for_each_leaf(&KernelPhysMem, visit);
}

/// The flags of the leaf mapping `virt` in the tree rooted at `root`, as
/// [`translate_in`] finds it: what a check reads a mapping's memory type from.
pub fn flags_in(root: u64, virt: u64) -> Option<MapFlags> {
    let mapper: Mapper<crate::arch::PageEncoding> = Mapper::new(PhysAddr(root));
    mapper.leaf_flags(&KernelPhysMem, VirtAddr(virt))
}

/// Physical address of the kernel's root page table, for a processor about to
/// install it.
pub fn root_table() -> u64 {
    ROOT_TABLE.load(Ordering::Relaxed)
}

/// Where physical address `phys` can be read and written: its alias in the
/// direct map. Read only over the kernel's own text and read-only data, which
/// the loaders seal there ([`check::check_sealed_image`]); every frame the allocator
/// hands out is outside that span, since the image is never freed.
pub fn direct_map(phys: u64) -> u64 {
    physmap(phys)
}

/// [`direct_map`] for an address that has to be RAM: its direct-map alias if
/// `phys` is in a run [`record_ram`] recorded, and `None` otherwise.
///
/// What a path that reaches memory a program's tables name asks, rather than
/// [`direct_map`]'s bare arithmetic. That arithmetic answers for any physical
/// address: above the direct map's span with an address nothing translates,
/// so the copy faults in the kernel (F-55); inside the span, in a hole or on
/// a device's registers, with an address that is unmapped or would be a
/// cacheable alias of memory mapped uncached elsewhere, which the Arm
/// architecture makes unpredictable and x86 answers with a machine check.
/// This answers only for RAM, where the direct map's attributes are the
/// memory's own.
///
/// The runs are whole pages, so an answer for one byte holds for its page.
/// Takes no lock and reads only atomics, so the panic path may ask it too.
pub fn direct_map_ram(phys: u64) -> Option<u64> {
    let count = RAM_RUN_COUNT.load(Ordering::Acquire);
    RAM_RUNS
        .iter()
        .take(count)
        .any(|(first, end)| {
            (first.load(Ordering::Relaxed)..end.load(Ordering::Relaxed)).contains(&phys)
        })
        .then(|| physmap(phys))
}

/// The RAM physical address behind the direct-map address `virt`, `None`
/// outside the direct map or off RAM. Lock-free, as [`direct_map_ram`], so
/// the machine check may ask it (`docs/MACHINE-CHECK-COPY.md` §3.2).
pub(crate) fn ram_behind(virt: u64) -> Option<u64> {
    let phys = virt
        .checked_sub(PHYSMAP.load(Ordering::Relaxed))?
        .checked_add(PHYSMAP_PHYS.load(Ordering::Relaxed))?;
    direct_map_ram(phys).map(|_| phys)
}

/// Whether [`record_ram`] has run, so that [`direct_map_ram`]'s `None` means
/// "not RAM" rather than "not known yet".
pub(crate) fn ram_recorded() -> bool {
    RAM_RUN_COUNT.load(Ordering::Acquire) != 0
}

/// Record the runs of RAM the direct map translates, for [`direct_map_ram`].
///
/// RAM as the memory map calls it ([`MemKind::is_ram`]) less a framebuffer
/// firmware carved out of it, whose pages are the display's and are mapped
/// to programs as a device's; merged where regions touch and clipped to the
/// direct map's span, as the loaders' own [`direct_map_runs`] walk is. Every
/// frame the allocator is ever given is in one: it is given usable RAM at
/// [`init`], and the loader's and ACPI's reclaimable RAM later.
///
/// # Errors
///
/// [`MemoryError::TooManyRamRuns`] if the runs do not fit [`RAM_RUNS`].
fn record_ram(view: &BootView<'_>) -> Result<(), MemoryError> {
    let info = view.raw();
    let ram = view
        .regions()
        .iter()
        .copied()
        .filter(|region| region.kind.is_ram() && region.kind != MemKind::Framebuffer);
    let mut runs = direct_map_runs(ram, info.physmap_phys, info.physmap_len);
    let mut count = 0_usize;
    // `RAM_RUNS` first: a zip stops at the shorter without taking one more
    // from the other, so a run that does not fit is left for the count below.
    for ((first, end), (start, len)) in RAM_RUNS.iter().zip(runs.by_ref()) {
        first.store(start, Ordering::Relaxed);
        end.store(start.saturating_add(len), Ordering::Relaxed);
        count = count.saturating_add(1);
    }
    let left = runs.count();
    if left != 0 {
        return Err(MemoryError::TooManyRamRuns(count.saturating_add(left)));
    }
    RAM_RUN_COUNT.store(count, Ordering::Release);
    Ok(())
}

// ---------------------------------------------------------------------------
// Page tables beside the kernel's
// ---------------------------------------------------------------------------

/// Map `len` bytes at `virt` onto `phys` in the tree rooted at `root`.
///
/// What starting a processor needs: a mapping the kernel's own tables must not
/// have — an identity map of the instructions that turn the MMU on — in a tree
/// only that processor installs, and only for as long as it takes. The caller
/// allocates and zeroes `root`, because where it may live differs: anywhere on
/// `AArch64`, below 4 GiB for x86-64's trampoline.
///
/// Takes no lock: a tree no processor has installed is nobody else's to walk.
/// `root` must not be the kernel's, which [`map_kernel`] is for.
pub(crate) fn map_in(
    root: u64,
    virt: u64,
    phys: u64,
    len: u64,
    flags: MapFlags,
) -> Result<(), ferrix_paging::MapError> {
    // Code a program will run: what the kernel wrote there, a file's pages or
    // a copy, has to be what every processor fetches before any can reach it.
    if flags.user && flags.execute {
        crate::arch::sync_instructions(direct_map(phys), len.next_multiple_of(PAGE_SIZE));
    }
    let mapper: Mapper<crate::arch::PageEncoding> = Mapper::new(PhysAddr(root));
    // A program's tables are charged to its job, which a user mapping always
    // is: the running task's, whoever's space it is (`object::quota`).
    let owner = if flags.user {
        crate::sched::running_group()
    } else {
        crate::object::quota::NONE
    };
    mapper.map_range(
        &mut ChargedTables {
            owner,
            program: flags.user,
        },
        VirtAddr(virt),
        PhysAddr(phys),
        len.next_multiple_of(PAGE_SIZE),
        flags,
    )
}

/// Make top-level `slots` of the tree rooted at `root` point where the
/// kernel's do, so that part of the address space looks the same through
/// either root.
///
/// Shared, not copied: the tables under those slots are the kernel's own. So
/// nothing may be mapped or unmapped through `root` inside them — [`map_in`]
/// and [`unmap_in`] on `root` have to stay in the slots that are its own.
///
/// x86-64's and RISC-V's, and deliberately not behind a conditional, for the
/// reason [`clear_root_slots`] gives: `AArch64` splits the halves across two
/// base registers, so a tree there never needs the kernel's half in it.
#[allow(
    dead_code,
    reason = "only x86-64 and RISC-V keep both halves in one root; see the doc comment"
)]
pub(crate) fn share_kernel_slots(root: u64, slots: core::ops::Range<usize>) {
    let kernel = ROOT_TABLE.load(Ordering::Relaxed);
    with_tables(|_| {
        for slot in slots {
            let offset = (slot as u64) * 8;
            let entry = KernelPhysMem.read(PhysAddr(kernel + offset));
            KernelPhysMem.write(PhysAddr(root + offset), entry);
        }
    });
}

/// Make the table under `root` that `virt` falls in, if there is none: a
/// region's top tables, which every normal root then shares
/// (`docs/microkernel/K11.md` §3), charged to the running task's job.
///
/// # Errors
///
/// [`ferrix_paging::MapError::OutOfMemory`].
pub(crate) fn ensure_top_in(root: u64, virt: u64) -> Result<(), ferrix_paging::MapError> {
    let mapper: Mapper<crate::arch::PageEncoding> = Mapper::new(PhysAddr(root));
    let flags = MapFlags {
        read: true,
        write: true,
        execute: true,
        user: true,
        global: false,
        device: false,
        uncached: false,
        write_combining: false,
    };
    mapper.ensure_top(
        &mut ChargedTables {
            owner: crate::sched::running_group(),
            program: true,
        },
        VirtAddr(virt),
        flags,
    )
}

/// A root table for a shared process's normal root, zeroed, charged as a table to
/// the job whose slot is `owner` (`docs/microkernel/K11.md` §3).
pub(crate) fn allocate_root_for(owner: u32) -> Option<Frame> {
    let mut tables = ChargedTables {
        owner,
        program: true,
    };
    tables.allocate_table().map(|table| table.0 / PAGE_SIZE)
}

/// Give back what [`allocate_root_for`] took: its free takes the charge back.
pub(crate) fn free_root(frame: Frame) {
    count(Route::UserTables, 1);
    deallocate_frames(frame, 0);
}

/// Copy root slot `slot` of the tree at `from` to the tree at `to`: a normal
/// root taking a restricted slot or a region's (`docs/microkernel/K11.md`
/// §3). Answers whether the source had anything there.
pub(crate) fn copy_root_slot(from: u64, to: u64, slot: usize) -> bool {
    let offset = (slot as u64) * 8;
    let entry = KernelPhysMem.read(PhysAddr(from + offset));
    if entry != 0 {
        KernelPhysMem.write(PhysAddr(to + offset), entry);
    }
    entry != 0
}

/// The root slot of the window (`restricted_window`): the user half's last, which is
/// no region's and no program's. Present only while one processor runs a stub in it.
#[cfg(ferrix_restricted_window = "on")]
pub(crate) const WINDOW_ROOT_SLOT: usize = 255;

/// Where a root table's entry `slot` is, through the direct map.
#[cfg(ferrix_restricted_window = "on")]
pub(crate) fn root_slot_pointer(root: u64, slot: usize) -> *mut u64 {
    (physmap(root) as *mut u64).wrapping_add(slot)
}

/// A frame's address through the direct map, zeroed, for the window's own tables.
#[cfg(ferrix_restricted_window = "on")]
pub(crate) fn window_frame() -> Option<(u64, *mut u64)> {
    let frame = allocate_frames(0)?;
    zero_frame(frame);
    let at = frame * PAGE_SIZE;
    Some((at, physmap(at) as *mut u64))
}

/// Give back a frame [`window_frame`] gave.
#[cfg(ferrix_restricted_window = "on")]
pub(crate) fn window_frame_free(at: u64) {
    deallocate_frames(at / PAGE_SIZE, 0);
}

/// The table root slot `slot` of the tree at `root` names, as an address: zero
/// for absent. The address alone, since a walker sets its accessed bit in
/// whichever root it walked.
pub(crate) fn root_slot_entry(root: u64, slot: usize) -> u64 {
    use ferrix_paging::Encoding as _;
    let entry = KernelPhysMem.read(PhysAddr(root + (slot as u64) * 8));
    if crate::arch::PageEncoding::is_present(entry) {
        crate::arch::PageEncoding::address(entry).0
    } else {
        0
    }
}

/// Take down what [`map_in`] built at `virt` in a live tree, and add to
/// `flush` both the addresses to shoot down and every table under `root` the
/// removal leaves empty.
///
/// The tables are unlinked here and given back only by
/// [`crate::smp::flush_tlb_pages`] for `flush`, once every processor it
/// reaches has answered: a processor may hold a walk through a table in its
/// paging-structure or walk caches until then (finding F-36, and
/// [`UnlinkedTables`]). The range is added to `flush` here rather than by
/// the caller so that the two cannot part: a table on the list is always
/// covered by an address the same shootdown invalidates.
///
/// Neither the root nor the frames the mappings pointed at are freed: the
/// caller allocated both and knows what they are.
pub(crate) fn unmap_in(
    root: u64,
    virt: u64,
    len: u64,
    flush: &mut crate::smp::TlbPages,
) -> Result<(), ferrix_paging::MapError> {
    unmap_in_keeping(root, virt, len, flush, false)
}

/// [`unmap_in`], leaving the tables directly under the root when `keep_top`:
/// a tree a second root copies root entries of (`docs/microkernel/K11.md` §3).
pub(crate) fn unmap_in_keeping(
    root: u64,
    virt: u64,
    len: u64,
    flush: &mut crate::smp::TlbPages,
    keep_top: bool,
) -> Result<(), ferrix_paging::MapError> {
    let len = len.next_multiple_of(PAGE_SIZE);
    let mut mapper: Mapper<crate::arch::PageEncoding> = Mapper::new(PhysAddr(root));
    if keep_top {
        mapper.keep_top();
    }
    let tables = flush.tables();
    let unmapped = mapper.unmap_range(&mut KernelPhysMem, VirtAddr(virt), len, |freed| {
        if let Released::Table { phys } = freed {
            // NOALLOC: the list is linked through the tables themselves.
            tables.push(phys);
        }
    });
    // Whatever came out before an error is down too, and is shot down with
    // the rest.
    flush.add_range(virt, len);
    let _ = unmapped?;
    Ok(())
}

/// Take the write permission away from every page mapped under `root` in
/// the `len` bytes at `virt`, leaving each mapped (`ferrix_paging::Mapper::
/// write_protect_range`); how many were writable. For `fork`'s parent, whose
/// private pages the child now shares: the caller shoots the space's
/// translations down before a write may count on reaching a fault.
///
/// No table is made or freed, so nothing is held for the shootdown.
pub(crate) fn write_protect_in(
    root: u64,
    virt: u64,
    len: u64,
) -> Result<u64, ferrix_paging::MapError> {
    let mapper: Mapper<crate::arch::PageEncoding> = Mapper::new(PhysAddr(root));
    mapper.write_protect_range(
        &mut KernelPhysMem,
        VirtAddr(virt),
        len.next_multiple_of(PAGE_SIZE),
    )
}

/// Make the page mapped under `root` at `virt` writable where it is, its
/// frame and every other bit kept (`ferrix_paging::Mapper::allow_write`);
/// whether a page is mapped there for it to do so. For a copy-on-write fault
/// whose writer holds the page alone: no shootdown is owed, since a processor
/// holding the read-only entry only faults once more, and the caller
/// invalidates this processor's own entry.
pub(crate) fn allow_write_in(root: u64, virt: u64) -> bool {
    let mapper: Mapper<crate::arch::PageEncoding> = Mapper::new(PhysAddr(root));
    mapper
        .allow_write(&mut KernelPhysMem, VirtAddr(virt))
        .is_ok()
}

/// [`unmap_in_keeping`] for a window's leaves (`AddressSpace::unmap`, ledger 6421): holes
/// stepped whole, and `flush` asked for each leaf that came down and nothing else, which
/// past its ceiling is the whole TLB. A table is unlinked only with a leaf, so `flush`'s
/// tables are released by a shootdown that names that leaf. An error may leave the
/// rest of the range unlooked at; it names the range, as `unmap_in_keeping` does.
#[cfg(ferrix_personality = "user")]
pub(crate) fn unmap_placed(root: u64, virt: u64, len: u64) -> crate::smp::TlbPages {
    let len = len.next_multiple_of(PAGE_SIZE);
    let mut mapper: Mapper<crate::arch::PageEncoding> = Mapper::new(PhysAddr(root));
    // A window is a restricted space, whose top tables a normal root shares; its teardown's
    // `prune_in` takes them (ledger 6458, U8).
    mapper.keep_top();
    let mut named = crate::smp::TlbPages::new();
    let unmapped =
        mapper.unmap_range_named(&mut KernelPhysMem, VirtAddr(virt), len, |at, freed| {
            match freed {
                // NOALLOC: the list is linked through the tables themselves.
                Released::Table { phys } => named.tables().push(phys),
                Released::Page { .. } => named.add(at.0),
            }
        });
    if unmapped.is_err() {
        named.add_range(virt, len);
    }
    named
}

/// [`unmap_in`] for a tree no processor can walk and none has a walk of
/// cached: one never installed, one every processor that ran it has left
/// with a flush of its whole TLB (a started processor's bring-up tree), or an
/// address space being dropped, which every processor left through the root
/// write that dropped its entries. Its tables go back at once.
///
/// Anything else is [`unmap_in`]'s, for the reason it gives.
pub(crate) fn unmap_unwalked(
    root: u64,
    virt: u64,
    len: u64,
) -> Result<(), ferrix_paging::MapError> {
    let mapper: Mapper<crate::arch::PageEncoding> = Mapper::new(PhysAddr(root));
    let _ = mapper.unmap_range(
        &mut KernelPhysMem,
        VirtAddr(virt),
        len.next_multiple_of(PAGE_SIZE),
        |freed| {
            if let Released::Table { phys } = freed {
                count(Route::UserTables, 1);
                deallocate_frames(phys.0 / PAGE_SIZE, 0);
            }
        },
    )?;
    Ok(())
}

/// Give back every table under `root` in the `len` bytes at `virt` that maps
/// nothing: what a [`map_in`] that ran out of memory part-way made above the
/// page it could not map, which no [`unmap_in`] prunes, since only a page's
/// removal does (`ferrix_paging::Mapper::prune_range`).
///
/// For a tree no processor can walk any more -- one being torn down -- which
/// is when such a table may go: a processor that walked through one while it
/// was linked may still hold the walk in its caches.
pub(crate) fn prune_in(root: u64, virt: u64, len: u64) {
    let mapper: Mapper<crate::arch::PageEncoding> = Mapper::new(PhysAddr(root));
    let _ = mapper.prune_range(&mut KernelPhysMem, VirtAddr(virt), len, |freed| {
        if let Released::Table { phys } = freed {
            count(Route::UserTables, 1);
            deallocate_frames(phys.0 / PAGE_SIZE, 0);
        }
    });
}

/// [`prune_in`] for a tree a processor may still walk: each table that maps
/// nothing is unlinked and handed to `flush`, which gives it back only after
/// its shootdown has reached every processor, and the shootdown is made a
/// whole flush, since no address of these tables is in it (a space's end on
/// its exiting task, `AddressSpace::empty_for_exit`). The tables directly
/// under the root stay when `keep_top`, as [`unmap_in_keeping`] leaves them.
pub(crate) fn prune_in_unlinking(
    root: u64,
    virt: u64,
    len: u64,
    flush: &mut crate::smp::TlbPages,
    keep_top: bool,
) {
    let mut mapper: Mapper<crate::arch::PageEncoding> = Mapper::new(PhysAddr(root));
    if keep_top {
        mapper.keep_top();
    }
    let tables = flush.tables();
    let _ = mapper.prune_range(&mut KernelPhysMem, VirtAddr(virt), len, |freed| {
        if let Released::Table { phys } = freed {
            // NOALLOC: the list is linked through the tables themselves.
            tables.push(phys);
        }
    });
    flush.everything();
}

/// Map the 4 KiB page `phys` at I/O address `iova` in the IOMMU tree rooted at
/// `root`, whose descriptors `E` encodes.
///
/// The IOMMU counterpart of [`map_in`]: the tables come from the frame
/// allocator through the direct map, and the caller owns the tree, so no lock
/// is taken. One page at a time, so no block mapping is ever built, which a
/// unit without superpages could not walk.
///
/// Every entry it writes and every table it makes is noted in `writes`, for a
/// unit whose walk does not snoop the caches (finding F-58): a fresh table is
/// cleaned to memory before it is linked, and the entries wait for the
/// caller's [`Unpublished::publish`].
pub(crate) fn map_io<E: Encoding>(
    root: u64,
    iova: u64,
    phys: u64,
    flags: MapFlags,
    writes: &mut Unpublished,
) -> Result<(), ferrix_paging::MapError> {
    let mut mapper: Mapper<E> = Mapper::new(PhysAddr(root));
    mapper.pages_only();
    mapper.map_range(
        &mut Walked::new(&mut KernelPhysMem, writes, WalkerClean),
        VirtAddr(iova),
        PhysAddr(phys),
        PAGE_SIZE,
        flags,
    )
}

/// The bytes of one IOMMU run: a 2 MiB second-level entry's span.
pub(crate) const IO_RUN: u64 = 2 << 20;

/// Map the [`IO_RUN`] bytes from `phys` at `iova`, both aligned to it, as one
/// 2 MiB entry, for a unit whose walk takes one (`L.iommu.106`).
///
/// Refused with `AlreadyMapped` where the run's slot holds a table, empty or
/// not, as [`map_io`] is for a page; the caller then maps it page by page
/// (`L.iommu.107`). Every entry it writes is noted in `writes`.
pub(crate) fn map_io_run<E: Encoding>(
    root: u64,
    iova: u64,
    phys: u64,
    flags: MapFlags,
    writes: &mut Unpublished,
) -> Result<(), ferrix_paging::MapError> {
    let mapper: Mapper<E> = Mapper::new(PhysAddr(root));
    mapper.map_range(
        &mut Walked::new(&mut KernelPhysMem, writes, WalkerClean),
        VirtAddr(iova),
        PhysAddr(phys),
        IO_RUN,
        flags,
    )
}

/// The span of the entry that maps `iova` under `root` -- [`PAGE_SIZE`] or
/// [`IO_RUN`] in an IOMMU's tables -- or `None` where nothing does.
pub(crate) fn io_entry_span<E: Encoding>(root: u64, iova: u64) -> Option<u64> {
    let mapper: Mapper<E> = Mapper::new(PhysAddr(root));
    mapper
        .mapping_level(&KernelPhysMem, VirtAddr(iova))
        .map(ferrix_paging::Level::span)
}

// CHECKS-ONLY: iommu/blocks_check.rs; home: in crate
/// Leave an empty leaf table linked in the 2 MiB slot over `iova` under
/// `root`, as no product path does: the page at `iova` is mapped, so the
/// table is made, and then its entry alone is cleared, the table kept.
/// What stage 10's fallback case puts a run's pin over (`L.iommu.107`);
/// the run's take-down prunes the table, as any emptied one.
pub(crate) fn link_empty_io_table<E: Encoding>(
    root: u64,
    iova: u64,
    writes: &mut Unpublished,
) -> Result<(), ferrix_paging::MapError> {
    map_io::<E>(root, iova, iova, MapFlags::DMA, writes)?;
    let mapper: Mapper<E> = Mapper::new(PhysAddr(root));
    let mut kernel = KernelPhysMem;
    let mut memory = LeafOnly {
        memory: Walked::new(&mut kernel, writes, WalkerClean),
        wrote: false,
    };
    // The table the prune reports is not given back: it stays linked.
    let _ = mapper.unmap_range(&mut memory, VirtAddr(iova), PAGE_SIZE, |_| {})?;
    Ok(())
}

/// A [`PhysMem`] that lets its first write through and drops the rest: an
/// unmap of one page then clears the leaf, and its prune of the table the
/// leaf leaves empty writes nothing.
struct LeafOnly<M: PhysMem> {
    /// The memory read and written.
    memory: M,
    /// Whether the one write has been made.
    wrote: bool,
}

// SAFETY: (TRANSLATE) every access is `memory`'s, whose implementation
// guarantees what the trait asks; a dropped write changes no byte.
unsafe impl<M: PhysMem> PhysMem for LeafOnly<M> {
    fn read(&self, at: PhysAddr) -> u64 {
        self.memory.read(at)
    }

    fn write(&mut self, at: PhysAddr, value: u64) {
        if !self.wrote {
            self.wrote = true;
            self.memory.write(at, value);
        }
    }

    fn allocate_table(&mut self) -> Option<PhysAddr> {
        self.memory.allocate_table()
    }
}

/// Take down the [`IO_RUN`] bytes at `iova`, whether [`map_io_run`] put one
/// entry there or [`map_io`] 512, adding every table it leaves empty to
/// `tables` as [`unmap_io`] does (`L.iommu.108`).
pub(crate) fn unmap_io_run<E: Encoding>(
    root: u64,
    iova: u64,
    tables: &mut UnlinkedTables,
    writes: &mut Unpublished,
) -> Result<(), ferrix_paging::MapError> {
    let mapper: Mapper<E> = Mapper::new(PhysAddr(root));
    let mut kernel = KernelPhysMem;
    let mut memory = Walked::new(&mut kernel, writes, WalkerClean);
    let _ = mapper.unmap_range(&mut memory, VirtAddr(iova), IO_RUN, |freed| {
        if let Released::Table { phys } = freed {
            // NOALLOC: the list is linked through the tables themselves.
            tables.push(phys);
        }
    })?;
    Ok(())
}

/// Take down the page [`map_io`] put at `iova`, adding every table under
/// `root` it leaves empty to `tables`.
///
/// Neither the frame the page pointed at nor the tables may be freed before
/// the unit's cached translations are invalidated: a unit caches the walk as
/// well as the leaf (VT-d's paging-structure caches, the SMMU's walk cache),
/// and would walk a freed table as the processor would (finding F-36). The
/// caller releases `tables` after the unit's flush has completed.
///
/// Every entry it clears is noted in `writes`, as [`map_io`]'s are.
pub(crate) fn unmap_io<E: Encoding>(
    root: u64,
    iova: u64,
    tables: &mut UnlinkedTables,
    writes: &mut Unpublished,
) -> Result<(), ferrix_paging::MapError> {
    let mapper: Mapper<E> = Mapper::new(PhysAddr(root));
    let mut kernel = KernelPhysMem;
    let mut memory = Walked::new(&mut kernel, writes, WalkerClean);
    let _ = mapper.unmap_range(&mut memory, VirtAddr(iova), PAGE_SIZE, |freed| {
        if let Released::Table { phys } = freed {
            // NOALLOC: the list is linked through the tables themselves.
            tables.push(phys);
        }
    })?;
    Ok(())
}

/// Cleaning for an IOMMU whose table walk does not snoop the caches: the
/// range, through the direct map, by [`crate::arch::clean_for_walker`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct WalkerClean;

impl Clean for WalkerClean {
    fn clean(&mut self, at: PhysAddr, len: u64) {
        crate::arch::clean_for_walker(physmap(at.0), len);
    }
}

/// Where I/O address `iova` leads in the IOMMU tree rooted at `root`, walked
/// as the unit would.
pub(crate) fn translate_io<E: Encoding>(root: u64, iova: u64) -> Option<u64> {
    let mapper: Mapper<E> = Mapper::new(PhysAddr(root));
    mapper
        .translate(&KernelPhysMem, VirtAddr(iova))
        .map(|at| at.0)
}

/// Run `body` with a mapper over the live kernel page tables, holding
/// [`TABLES`] throughout.
///
/// Reads take the lock as well as writes. A walk racing an unmap on another
/// CPU can follow a descriptor into a table that has just been freed and
/// handed to somebody else, and read whatever they wrote there as though it
/// were a translation.
fn with_tables<T>(body: impl FnOnce(Mapper<crate::arch::PageEncoding>) -> T) -> T {
    let _held = TABLES.lock();
    body(Mapper::new(PhysAddr(ROOT_TABLE.load(Ordering::Relaxed))))
}

/// Remove `len` bytes of kernel mapping at `virt`.
///
/// `released` is called once per leaf with the frame number and the order of
/// the block it was mapped at, and is where the caller decides whether the
/// memory behind the mapping goes back to the buddy allocator. A `vmap` of
/// anonymous pages frees them; a device window never allocated them.
///
/// **Unmap, invalidate everywhere, and only then free** — in that order. A
/// frame handed back before every processor has dropped its translation to it
/// can be allocated to somebody else while another processor still reads and
/// writes it through the old one. That is not a leak or a crash; it is two
/// owners of one page, and the symptom appears in whichever of them notices
/// first. So nothing is released until the shootdown returns — not even the
/// page tables, which a processor's walker may have cached as well.
///
/// Must not be called holding any lock, for the reason
/// [`crate::smp::flush_tlb_everywhere`] gives.
pub(crate) fn unmap_kernel(
    virt: u64,
    len: u64,
    released: impl FnMut(Frame, u8),
) -> Result<u64, ferrix_paging::MapError> {
    unmap_kernel_all(&[(virt, len)], released)
}

/// Remove several kernel mappings, each `(virt, len)`, under one shootdown.
///
/// The same order as [`unmap_kernel`] -- unmap, invalidate everywhere, and
/// only then free -- for all of them at once. A shootdown interrupts every
/// other processor and waits for each to answer, and it costs the same
/// whether one page or a thousand was unmapped before it. Freeing a thousand
/// exited tasks' stacks one at a time was a thousand shootdowns; this is one.
///
/// Returns the bytes removed in all. On an error part-way, whatever was
/// unmapped before it is still invalidated and freed, and the error is
/// returned afterwards.
pub(crate) fn unmap_kernel_all(
    ranges: &[(u64, u64)],
    released: impl FnMut(Frame, u8),
) -> Result<u64, ferrix_paging::MapError> {
    let mut pages: Deferred<(Frame, u8), DEFERRED_PAGES> = Deferred::new((0, 0));
    let mut tables: Deferred<Frame, 8> = Deferred::new(0);

    // Room for everything it could release, made before anything is unmapped.
    // An unmap happens as something is torn down, with nobody to tell that
    // memory ran out (finding F-23), so when there is no room it does the
    // work in pieces small enough for the inline slots instead, one shootdown
    // each: slower, and needing no memory at all.
    let page_bound = ranges.iter().fold(0_u64, |sum, &(_, len)| {
        sum.saturating_add(len.div_ceil(PAGE_SIZE))
    });
    let table_bound = page_bound / 512 + 4 * ranges.len() as u64 + 4;
    if !pages.make_room(page_bound) || !tables.make_room(table_bound) {
        return unmap_kernel_in_pieces(ranges, released);
    }
    unmap_and_release(ranges, &mut pages, &mut tables, released)
}

/// Unmap `ranges`, shoot the translations down everywhere, and only then
/// release what they held, holding it in `pages` and `tables` meanwhile.
fn unmap_and_release<const N: usize>(
    ranges: &[(u64, u64)],
    pages: &mut Deferred<(Frame, u8), N>,
    tables: &mut Deferred<Frame, 8>,
    mut released: impl FnMut(Frame, u8),
) -> Result<u64, ferrix_paging::MapError> {
    let mut removed = Ok(0u64);
    for &(virt, len) in ranges {
        let this = with_tables(|mapper| {
            mapper.unmap_range(
                &mut KernelPhysMem,
                VirtAddr(virt),
                len.next_multiple_of(PAGE_SIZE),
                |freed| match freed {
                    Released::Page { phys, level } => {
                        // Levels run root-to-leaf and orders run
                        // small-to-large, so the conversion is a subtraction
                        // rather than a table: a level-3 leaf is order 0 and
                        // a 2 MiB block is order 9.
                        let order = (ferrix_paging::Level::PAGE.depth() - level.depth()) * 9;
                        // NOALLOC: `Deferred::push`, into room made before the unmap began.
                        pages.push((phys.0 / PAGE_SIZE, order));
                    }
                    // A page table the mapper allocated through
                    // `KernelPhysMem`, which took it from the buddy
                    // allocator. It goes straight back there rather than to
                    // the caller: the caller asked to unmap a range and has
                    // no idea a table existed, and telling it about one would
                    // make every `released` closure in the tree have to know.
                    // NOALLOC: `Deferred::push`, into room made before the unmap began.
                    Released::Table { phys } => tables.push(phys.0 / PAGE_SIZE),
                },
            )
        });
        match (this, &mut removed) {
            (Ok(bytes), Ok(total)) => *total = total.saturating_add(bytes),
            (Err(error), removed) if removed.is_ok() => *removed = Err(error),
            _ => {}
        }
        if removed.is_err() {
            break;
        }
    }

    // Whatever was removed before an error is just as unmapped, and just as
    // cached in somebody's TLB, as it would have been after a success.
    crate::smp::flush_tlb_everywhere();
    for &(frame, order) in pages.iter() {
        released(frame, order);
    }
    for &frame in tables.iter() {
        count(Route::KernelTables, 1);
        deallocate_frames(frame, 0);
    }
    removed
}

/// Pages an unmap holds inline, and the size of the pieces
/// [`unmap_kernel_in_pieces`] cuts a range into.
const DEFERRED_PAGES: usize = 32;

/// [`unmap_kernel_all`] with no memory to spare: each range in pieces of at
/// most [`DEFERRED_PAGES`] pages, each piece unmapped, shot down and released
/// before the next, so that what one releases always fits inline. A piece
/// that small can empty at most one table at each level, which the eight
/// inline table slots hold.
fn unmap_kernel_in_pieces(
    ranges: &[(u64, u64)],
    mut released: impl FnMut(Frame, u8),
) -> Result<u64, ferrix_paging::MapError> {
    let piece = DEFERRED_PAGES as u64 * PAGE_SIZE;
    let mut total = 0_u64;
    for &(virt, len) in ranges {
        let end = virt.saturating_add(len.next_multiple_of(PAGE_SIZE));
        let mut at = virt;
        while at < end {
            let this = piece.min(end - at);
            let mut pages: Deferred<(Frame, u8), DEFERRED_PAGES> = Deferred::new((0, 0));
            let mut tables: Deferred<Frame, 8> = Deferred::new(0);
            let bytes = unmap_and_release(&[(at, this)], &mut pages, &mut tables, &mut released)?;
            total = total.saturating_add(bytes);
            at += this;
        }
    }
    Ok(total)
}

/// What an unmap released, held until every TLB has forgotten it.
///
/// Inline for an unmap of up to `N` things, which is every unmap the kernel
/// makes today, and spilling to the heap past that -- into room made before
/// the unmap began ([`Deferred::make_room`]), so that holding never
/// allocates. **Not a `Vec` from the
/// start**, and not for speed: an unmap that allocated would, whenever its
/// size class had no slab page, take one from the frame allocator and keep it
/// — and the stage 2 checks, which require an unmap to give back exactly the
/// frames its map took, would be measuring the heap's bookkeeping instead.
/// Frames or tables an unmap could not hold for release: see
/// [`Deferred::push`]. Zero on a correct kernel.
static LOST_TO_UNMAPS: AtomicU64 = AtomicU64::new(0);

#[derive(Debug)]
struct Deferred<T: Copy, const N: usize> {
    /// The first `N` items.
    inline: [T; N],
    /// How many of `inline` are in use.
    held: usize,
    /// The rest, for an unmap larger than `N`.
    spill: Vec<T>,
}

impl<T: Copy, const N: usize> Deferred<T, N> {
    /// An empty list; `blank` fills the unused inline slots.
    const fn new(blank: T) -> Self {
        Deferred {
            inline: [blank; N],
            held: 0,
            spill: Vec::new(),
        }
    }

    /// Make room to hold `count` things in all, beyond the inline ones.
    /// Returns whether there is room.
    fn make_room(&mut self, count: u64) -> bool {
        let spill = usize::try_from(count)
            .unwrap_or(usize::MAX)
            .saturating_sub(N);
        spill == 0 || fallible::try_reserve(&mut self.spill, spill).is_ok()
    }

    /// Hold on to `item`, in the room made for it.
    ///
    /// Past that room it is not held: the thing it names is never released,
    /// which loses memory rather than allocate on a path that cannot report
    /// failure. [`unmap_kernel_all`] makes room for the most an unmap can
    /// release, so this is not reached; [`LOST_TO_UNMAPS`] would count it.
    fn push(&mut self, item: T) {
        if let Some(slot) = self.inline.get_mut(self.held) {
            *slot = item;
            self.held += 1;
        } else if fallible::push_within(&mut self.spill, item).is_err() {
            let _ = LOST_TO_UNMAPS.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Everything held, in the order it was pushed.
    fn iter(&self) -> impl Iterator<Item = &T> {
        self.inline.iter().take(self.held).chain(self.spill.iter())
    }
}

/// Change what an existing kernel mapping permits.
pub(crate) fn protect_kernel(
    virt: u64,
    len: u64,
    flags: MapFlags,
) -> Result<(), ferrix_paging::MapError> {
    with_tables(|mapper| {
        mapper.protect_range(
            &mut KernelPhysMem,
            VirtAddr(virt),
            len.next_multiple_of(PAGE_SIZE),
            flags,
        )
    })?;
    // Everywhere: a permission narrowed on one processor and still wide in
    // another's TLB is not narrowed.
    crate::smp::flush_tlb_everywhere();
    Ok(())
}

// ---------------------------------------------------------------------------
// The image's span
// ---------------------------------------------------------------------------

/// Where the kernel image is physically, all of it -- text, read-only data,
/// data and `.bss` -- as its first byte and a length, learned from the
/// hand-off in [`init`]. Zero bytes until then.
static IMAGE_PHYS: AtomicU64 = AtomicU64::new(0);
static IMAGE_LEN: AtomicU64 = AtomicU64::new(0);

/// Whether `len` bytes of physical address space at `phys` touch the kernel's
/// own image.
///
/// What every interface that maps a physical address a caller names asks
/// before it maps anything: [`crate::vmap::map_device`], a user space's
/// device and window mappings, and early boot's device windows. The image's
/// text and read-only data have no writable mapping anywhere
/// ([`check::check_sealed_image`]), and a device window is writable, so a window over
/// them would undo the seal; its data and `.bss` are RAM the kernel uses
/// through cacheable mappings, which a device window would alias uncached. No
/// device's registers are in the image, so nothing is lost by refusing all of
/// it. A zero length is taken as one byte, so an empty range at the image is
/// refused too.
pub(crate) fn overlaps_image(phys: u64, len: u64) -> bool {
    image_span_overlaps(
        IMAGE_PHYS.load(Ordering::Relaxed),
        IMAGE_LEN.load(Ordering::Relaxed),
        phys,
        len,
    )
}

/// Whether `len` bytes at `phys` touch the `image_len` bytes at `image_phys`,
/// for a caller that has the hand-off in hand but runs before [`init`].
pub(crate) const fn image_span_overlaps(
    image_phys: u64,
    image_len: u64,
    phys: u64,
    len: u64,
) -> bool {
    let end = phys.saturating_add(if len == 0 { 1 } else { len });
    image_len > 0 && phys < image_phys.saturating_add(image_len) && image_phys < end
}

/// The kernel image's physical span, for the boot check that tries to map it.
pub(crate) fn image_span() -> (u64, u64) {
    (
        IMAGE_PHYS.load(Ordering::Relaxed),
        IMAGE_LEN.load(Ordering::Relaxed),
    )
}

// ---------------------------------------------------------------------------
// Reclaiming early boot
// ---------------------------------------------------------------------------

/// What reclaiming early-boot memory recovered.
#[derive(Clone, Copy, Debug, Default)]
pub struct Reclaimed {
    /// Frames the loader's own code and data occupied.
    pub(crate) loader_frames: u64,
    /// Frames the ACPI tables occupied.
    pub(crate) acpi_frames: u64,
}

impl Reclaimed {
    /// Frames recovered in total.
    pub const fn total(&self) -> u64 {
        self.loader_frames + self.acpi_frames
    }
}

/// Give the frame allocator the memory early boot has finished with.
///
/// Two kinds, and the ordering constraint on each is the whole of the risk.
///
/// * [`MemKind::Loader`] is the loader's own code and data. The kernel stopped
///   executing it at the jump, and nothing in the hand-off points into it —
///   the memory map and the command line were copied into the `BootInfo`
///   region, which is a different kind and is **not** reclaimed.
/// * [`MemKind::AcpiReclaim`] holds the firmware tables. Those are read
///   through the direct map by `crate::discovery::acpi`, so this must not run until the
///   last parse has finished; it is called from `kmain` after interrupt
///   bring-up for exactly that reason.
///
/// Deliberately *not* reclaimed: [`MemKind::PageTables`], which the kernel is
/// running on; [`MemKind::BootStack`], which it is running on too; and
/// [`MemKind::BootInfo`], which `BootView` borrows for the life of the system.
/// [`MemKind::Initrd`] is not reclaimed here either: the root's install reads
/// it after this ([`with_initrd`]), and [`give_back_initrd`] gives it back
/// once the root is final.
///
/// # Safety
///
/// (KMEM) Every reference into loader or ACPI-reclaim memory must be dead. In this
/// kernel that means being called from `kmain` after the last use of
/// `crate::discovery::acpi::Firmware`, and it is called exactly once.
pub unsafe fn reclaim_boot_memory(view: &BootView<'_>) -> Reclaimed {
    let mut reclaimed = Reclaimed::default();

    let _ = with_frames(|frames| {
        for region in view.regions() {
            if !region.kind.is_reclaimable() {
                continue;
            }
            // A region that ends below where the per-frame array starts, or
            // begins above where it ends, has no entry to mark — and handing
            // the allocator a frame it has no record of would be a write past
            // the end of that array. `Frames::insert_free` clamps, but saying
            // so here is what makes the clamp a decision rather than luck.
            // And nothing below `FIRST_MANAGED_FRAME`, should a loader or
            // ACPI region start at zero.
            let base = region.base / PAGE_SIZE;
            let first = base.max(FIRST_MANAGED_FRAME);
            let count = (region.len / PAGE_SIZE).saturating_sub(first - base);
            if count == 0 || first < frames.base() || first >= frames.end() {
                continue;
            }
            let count = count.min(frames.end() - first);

            frames.insert_free(first, count);
            match region.kind {
                MemKind::Loader => reclaimed.loader_frames += count,
                // Only `Loader` and `AcpiReclaim` pass `is_reclaimable` above,
                // which matches its kinds by name; every other kind -- `Pstore`
                // among them -- never reaches this count.
                _ => reclaimed.acpi_frames += count,
            }
        }
    });

    reclaimed
}

/// What [`give_back_initrd`] did.
#[derive(Clone, Copy, Debug, Default)]
pub struct GivenBack {
    /// Frames given to the allocator: the archive's whole pages it covers.
    pub frames: u64,
    /// The frames it manages after.
    pub managed: u64,
    /// The watermark after, computed from [`GivenBack::managed`].
    pub watermark: u64,
    /// The longest of its holds of the frame allocator's lock, in
    /// nanoseconds.
    pub longest_hold_nanos: u64,
    /// How many holds it took.
    pub holds: u64,
    /// The most frames one hold inserted: [`GIVE_BACK_BATCH`] at most.
    pub largest_batch: u64,
}

/// How many frames one hold of the frame allocator's lock gives back, at
/// most: 4 MiB, the allocator's largest block, so each batch is one block
/// where the archive's pages allow it and no hold describes more frames
/// than one block's (`docs/certification/MEMORY-AND-TIMING.md` §1.9).
// CHECKS-ONLY: fs::release_check, mm::seal_check, besides `give_back_initrd` here.
pub const GIVE_BACK_BATCH: u64 = 1024;

/// Where the loader put the initramfs: its physical base and its length,
/// inside the direct map.
#[derive(Clone, Copy, Debug)]
struct Initrd {
    /// The physical address of its first byte.
    base: u64,
    /// Its length in bytes.
    len: usize,
}

/// The initramfs as the loader handed it over, kept for the root's unpack
/// and the root disk's install until [`give_back_initrd`] gives its pages to
/// the frame allocator (`docs/RAM-RELEASE.md` §2).
///
/// No reference into it outlives a hold of this lock (`L.mm.100`): the
/// bytes are lent to a closure under it ([`with_initrd`]), and the give-back
/// takes the archive out under it before a page goes. A sleeping lock, since
/// the install holds it across an unpack of the whole system onto a disk.
static INITRD: ferrix_sync::Once<ferrix_sync::SleepLock<Option<Initrd>>> = ferrix_sync::Once::new();

/// Why the initramfs cannot be kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutsideDirectMap;

/// Keep the initramfs `view` describes for [`with_initrd`]: its length, or
/// `None` when the boot has none. Once; a later call keeps nothing new.
///
/// Its own checks, which [`with_initrd`]'s reading rests on: the range lies
/// inside one region the memory map calls [`MemKind::Initrd`], which the
/// frame allocator was never given (`MemKind::is_free_at_boot`) and nothing
/// writes after the hand-off, and inside the direct map.
///
/// # Errors
///
/// [`OutsideDirectMap`] when the loader put it where the direct map does
/// not reach, or outside an `Initrd` region, so it could not be read.
pub fn keep_initrd(view: &BootView<'_>) -> Result<Option<u64>, OutsideDirectMap> {
    let Some((base, len)) = view.initrd() else {
        return Ok(None);
    };
    let info = view.raw();
    if !initrd_readable(
        view.regions(),
        (base, len),
        (info.physmap_phys, info.physmap_len),
    ) {
        return Err(OutsideDirectMap);
    }
    let len_bytes = usize::try_from(len).map_err(|_| OutsideDirectMap)?;
    let _ = INITRD.call_once(|| {
        ferrix_sync::SleepLock::new(
            Some(Initrd {
                base,
                len: len_bytes,
            }),
            &crate::sync::SchedParker,
        )
    });
    Ok(Some(len))
}

/// Whether the archive at `base` for `len` bytes may be read through the
/// direct map: inside one region `regions` calls [`MemKind::Initrd`], and
/// inside the direct map at `physmap`'s base for its length. [`keep_initrd`]'s
/// test, which [`with_initrd`]'s SAFETY argument rests on; pure, so the
/// release check tries it on made-up maps (`L.mm.100`).
// CHECKS-ONLY: fs::release_check, besides `keep_initrd` here.
pub fn initrd_readable(
    regions: &[MemRegion],
    (base, len): (u64, u64),
    physmap: (u64, u64),
) -> bool {
    let Some(end) = base.checked_add(len) else {
        return false;
    };
    let Some(map_end) = physmap.0.checked_add(physmap.1) else {
        return false;
    };
    let described = regions.iter().any(|region| {
        region.kind == MemKind::Initrd
            && region.base <= base
            && end <= region.base.saturating_add(region.len)
    });
    described && base >= physmap.0 && end <= map_end
}

/// Run `read` on the initramfs, holding it for the call: `None` if the boot
/// had none, [`keep_initrd`] has not run, or [`give_back_initrd`] has given
/// it back (`L.mm.100`). What `read` answers cannot borrow the bytes.
///
/// A task's call, or bring-up's before the scheduler runs: once it runs, a
/// caller that may not block (an interrupt, a spin lock held) is refused
/// with `None` rather than left to sleep on the lock. `read` must not call
/// [`give_back_initrd`], which takes the same lock.
pub fn with_initrd<T>(read: impl FnOnce(&[u8]) -> T) -> Option<T> {
    if crate::sched::started() && !crate::sched::may_block() {
        return None;
    }
    let held = INITRD.get()?.lock();
    let initrd = (*held)?;
    // SAFETY: (KMEM) the loader read the archive into memory the map reports
    // as `Initrd`, which nothing writes after the hand-off, and
    // `keep_initrd` checked all of it is inside the direct map. Its frames go
    // to the allocator, or into a VMO, only once `give_back_initrd`, or
    // `initrd_cut::take_from` for a part of it, has taken them out of this
    // lock, which `held` keeps from happening until `read` has returned, and
    // `read`'s answer cannot borrow the slice.
    let bytes =
        unsafe { core::slice::from_raw_parts(direct_map(initrd.base) as *const u8, initrd.len) };
    Some(read(bytes))
}

/// The initramfs's physical base and length while it is kept: what the
/// release check compares the frames given back with.
// CHECKS-ONLY: fs::release_check
#[doc(hidden)]
pub fn initrd_span() -> Option<(u64, u64)> {
    let held = INITRD.get()?.lock();
    held.map(|initrd| (initrd.base, initrd.len as u64))
}

/// The frames of the archive at `[base, base + len)` that it fills whole and
/// that the allocator describes: rounded inward, since a page the loader
/// shares with anything at either end is not the archive's to give, and
/// clipped to the frame array, which on a 32-bit board ends where the direct
/// map does.
// CHECKS-ONLY: fs::release_check, mm::seal_check, besides `give_back_initrd` here.
pub fn initrd_frames(base: u64, len: u64) -> core::ops::Range<Frame> {
    with_frames(|frames| whole_frames(base, len, frames.base()..frames.end())).unwrap_or(0..0)
}

/// [`initrd_frames`]' arithmetic for a frame array covering `array`: the
/// frames inside `[base, base + len)` whole, from [`FIRST_MANAGED_FRAME`]
/// on, clipped to `array`; empty when none is. Pure, so the release check
/// tries it on made-up spans (`L.mm.99`).
// CHECKS-ONLY: fs::release_check, besides `initrd_frames` here.
pub fn whole_frames(
    base: u64,
    len: u64,
    array: core::ops::Range<Frame>,
) -> core::ops::Range<Frame> {
    let first = base
        .div_ceil(PAGE_SIZE)
        .max(FIRST_MANAGED_FRAME)
        .max(array.start);
    let end = (base.saturating_add(len) / PAGE_SIZE).min(array.end);
    if first < end { first..end } else { 0..0 }
}

/// Give the frame allocator the initramfs's pages once the root is final
/// (`L.mm.99`): the archive taken out of [`INITRD`] first, under the lock
/// every reader holds, so no reader has its bytes and none can again
/// (`L.mm.100`); then [`initrd_frames`], in batches of
/// [`GIVE_BACK_BATCH`], the lock dropped between them, and the watermark
/// computed again from the new managed count in the hold that inserts the
/// last batch, so no allocation sees the new total with the old watermark.
/// `None` when there is nothing to give: no archive, or it was given back,
/// so a second call gives nothing. Between two batches the watermark is
/// still the old one, a little lower than the new total asks for
/// (`docs/certification/MEMORY-AND-TIMING.md` §1.9).
///
/// `Frames::insert_free` takes only frames still `Reserved`: one the
/// allocator already had is skipped, never inserted twice. Each hold is
/// timed, and the longest is answered ([`GivenBack::longest_hold_nanos`]).
pub fn give_back_initrd() -> Option<GivenBack> {
    if crate::sched::started() && !crate::sched::may_block() {
        return None;
    }
    let initrd = INITRD.get()?.lock().take()?;
    Some(give_back(initrd_frames(initrd.base, initrd.len as u64)))
}

/// Give `range`, the archive's, to the allocator, in the batches and with the watermark
/// [`give_back_initrd`] describes.
fn give_back(range: core::ops::Range<Frame>) -> GivenBack {
    let mut given = GivenBack::default();
    let mut frame = range.start;
    loop {
        let next = ((frame / GIVE_BACK_BATCH + 1) * GIVE_BACK_BATCH).min(range.end);
        let last = next >= range.end;
        let _ = with_frames(|frames| {
            let start = crate::timer::now_nanos();
            let before = frames.managed_frames();
            if frame < next {
                frames.insert_free(frame, next - frame);
            }
            given.frames += frames.managed_frames() - before;
            given.holds += 1;
            given.largest_batch = given.largest_batch.max(next.saturating_sub(frame));
            if last {
                given.managed = frames.managed_frames();
                given.watermark = watermark_for(given.managed);
                WATERMARK.store(given.watermark, Ordering::Relaxed);
            }
            let held = crate::timer::now_nanos().saturating_sub(start);
            given.longest_hold_nanos = given.longest_hold_nanos.max(held);
        });
        if last {
            return given;
        }
        frame = next;
    }
}

/// How many frames of `range` the allocator still has `Reserved`: none of
/// the archive's once it is given back.
// CHECKS-ONLY: fs::release_check, mm::seal_check
#[doc(hidden)]
pub fn reserved_in(range: core::ops::Range<Frame>) -> u64 {
    with_frames(|frames| {
        range
            .filter(|&frame| frames.state(frame) == Some(ferrix_frame::State::Reserved))
            .count() as u64
    })
    .unwrap_or(0)
}

/// Clear a span of slots in the root page table.
///
/// Dead on `AArch64`, and deliberately not behind a conditional: the identity
/// map there is a whole second translation regime that is switched off at
/// `TCR_EL1`, so there is nothing to clear. A `cfg` here would be the first
/// crack in the rule that says architecture differences live under
/// `src/kernel/core/arch/`.
///
/// The one operation that cannot be expressed as unmapping a range: dropping
/// the loader's identity map on x86-64 means removing *everything* below the
/// upper half, and walking it page by page would be half a million
/// descriptors to discover what one store per top-level slot achieves.
#[allow(
    dead_code,
    reason = "only x86-64 drops its identity map this way; see the doc comment"
)]
pub(crate) fn clear_root_slots(slots: core::ops::Range<usize>) {
    let root = ROOT_TABLE.load(Ordering::Relaxed);
    with_tables(|_| {
        for slot in slots {
            KernelPhysMem.write(PhysAddr(root + (slot as u64) * 8), 0);
        }
    });
    crate::smp::flush_tlb_everywhere();
}

/// Zero a frame through the direct map.
///
/// Every path that hands memory to somebody — a fresh page table, an anonymous
/// page, a kernel stack — goes through this rather than repeating the
/// `write_bytes`, because a page handed out still holding the last owner's
/// data is an information leak and from stage 6 the last owner is another
/// process.
pub fn zero_frame(frame: Frame) {
    // SAFETY: (FRAME) the caller has just taken `frame` from the buddy allocator, so
    // nothing else refers to it, and the direct map covers every frame of RAM
    // and is writable.
    unsafe { core::ptr::write_bytes(physmap(frame * PAGE_SIZE) as *mut u8, 0, PAGE_SIZE as usize) };
}

/// Copy a whole frame through the direct map.
///
/// The copy in copy-on-write, and the only reason this is not
/// [`zero_frame`]'s neighbour by accident: both exist because a frame handed
/// to somebody must hold exactly what that somebody is entitled to see, and
/// this is the case where that is the sharer's current contents rather than
/// zeroes.
///
/// `destination` must be a frame the caller has just allocated and nothing
/// else refers to; `source` may be shared with any number of readers, which is
/// the situation that made the copy necessary.
pub(crate) fn copy_frame(destination: Frame, source: Frame) {
    // SAFETY: (FRAME) the direct map covers every frame of RAM and is writable. The
    // two frames are distinct -- the caller allocated `destination` while
    // `source` was already committed -- so the regions do not overlap, and
    // nothing else refers to `destination`.
    unsafe {
        core::ptr::copy_nonoverlapping(
            physmap(source * PAGE_SIZE) as *const u8,
            physmap(destination * PAGE_SIZE) as *mut u8,
            PAGE_SIZE as usize,
        );
    }
}

// ---------------------------------------------------------------------------
// Frame windows for the self-checks
// ---------------------------------------------------------------------------

/// A way frames reach or leave the allocator, counted for [`FrameWindow`]'s
/// report.
#[derive(Clone, Copy, Debug)]
enum Route {
    /// Taken with [`allocate_frames`].
    Allocated,
    /// Given back with [`deallocate_frames`].
    Freed,
    /// Freed by [`release_frame`] dropping the last reference.
    Released,
    /// Taken by the heap for a slab or a large allocation. A window nets out
    /// only the slab pages, so a move here does not by itself explain a miss:
    /// the report's large-page line says how much of it was large.
    HeapTaken,
    /// Given back by the heap, slab or large alike.
    HeapReturned,
    /// A user page table given back by [`unmap_unwalked`], or by the flush
    /// after an [`unmap_in`].
    UserTables,
    /// A kernel page table given back by a kernel unmap.
    KernelTables,
}

/// How many [`Route`]s there are.
const ROUTES: usize = 7;

/// Frames through each route since boot. Relaxed and lock-free: they are read
/// only by a check that is about to report, and a count a moment stale says
/// the same thing about which route moved.
static ROUTE_COUNTS: [AtomicU64; ROUTES] = [const { AtomicU64::new(0) }; ROUTES];

/// User page tables given back since boot, by [`unmap_unwalked`] or by the
/// flush after an [`unmap_in`]: for the check that the flush is what gives
/// them back.
pub(crate) fn user_tables_given_back() -> u64 {
    ROUTE_COUNTS
        .get(Route::UserTables as usize)
        .map_or(0, |counter| counter.load(Ordering::Relaxed))
}

/// Count `frames` through `route`.
fn count(route: Route, frames: u64) {
    if let Some(counter) = ROUTE_COUNTS.get(route as usize) {
        let _ = counter.fetch_add(frames, Ordering::Relaxed);
    }
}

/// What a frame window holds at one moment: the free frames and the heap's
/// slab pages together, the heap's live bytes and large pages, and every
/// route's count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Held {
    frames: u64,
    heap_bytes: usize,
    large_pages: usize,
    routes: [u64; ROUTES],
}

impl Held {
    /// Taken once two reads in a row agree on the frames, so that nothing
    /// freed between reading the free count and the slab count skews the
    /// pair. Only the frames must agree: the heap's bytes move whenever any
    /// processor allocates, console output included, and only feed the
    /// report, so they come from the read that settled the frames.
    ///
    /// A count moves only while other tasks allocate or free -- a draining
    /// reaper, the console thread, a delivery firer -- so after a few quick
    /// re-reads it sleeps between reads rather than holding its processor from
    /// them. Every window is taken in task context after the reaper wait, where
    /// sleeping is allowed; before the scheduler runs it keeps spinning, so a
    /// window opened that early still works. The quick re-reads come first
    /// because the common case settles at once, and a sleep would add a
    /// millisecond to every window. Bounded by the reaper's patience, since a busy
    /// machine may never be still; a count that never settled says so, so a
    /// mismatch from that cause names itself.
    fn now() -> Held {
        let read = || {
            let (slab_pages, large_pages, heap_bytes) = with_heap(|heap| {
                (
                    heap.slab_pages(),
                    heap.large_pages(),
                    // What callers hold: the caches' objects are the heap's
                    // allocated bytes no caller has (L.mm.96).
                    heap.allocated_bytes()
                        .saturating_sub(CACHED.load(Ordering::Relaxed)),
                )
            });
            Held {
                frames: free_frames().saturating_add(slab_pages as u64),
                heap_bytes,
                large_pages,
                routes: core::array::from_fn(|i| {
                    ROUTE_COUNTS
                        .get(i)
                        .map_or(0, |counter| counter.load(Ordering::Relaxed))
                }),
            }
        };
        let deadline =
            crate::timer::now_nanos().saturating_add(crate::sched::REAPER_PATIENCE_NANOS);
        /// Quick re-reads before the reads start sleeping.
        const SPINS: u32 = 8;
        /// How long a read sleeps once the quick re-reads have not settled.
        const SETTLE_NANOS: u64 = 1_000_000;
        let mut last = read();
        let mut reads = 0_u32;
        loop {
            if reads < SPINS || !crate::sched::started() {
                core::hint::spin_loop();
                reads += 1;
            } else {
                crate::sched::sleep_for(SETTLE_NANOS);
            }
            let next = read();
            if next.frames == last.frames {
                return next;
            }
            if crate::timer::now_nanos() >= deadline {
                crate::console::println!(
                    "  frame window: the count never settled, last read {} frames then {}",
                    last.frames,
                    next.frames,
                );
                return next;
            }
            last = next;
        }
    }
}

/// The free frames and the heap's slab pages together, read until stable:
/// what a [`FrameWindow`] holds constant, for a check that compares its own
/// counts.
pub fn held_frames() -> u64 {
    Held::now().frames
}

/// A self-check's window over the frames, opened after the reaper is quiet
/// and closed the same way.
///
/// What it holds constant is the free frames and the heap's slab pages taken
/// together. A slab page the heap takes or gives back inside the window moves
/// one frame between the two and changes nothing, so the first touch of a size
/// class, or a slab another task drains, no longer reads as a check's leak or
/// as a frame from outside. A large heap allocation stays in the frame count,
/// so a leaked stack, ring or buffer is still a failure.
///
/// So it proves frames and large allocations, and never small objects: a leak
/// of those is invisible to it by construction, because the slab pages such
/// objects force are exactly what it nets out. A check whose point is that a
/// small object is torn down proves that directly, with a `Weak` that must fail
/// to upgrade once the window closes. The heap's live bytes are kept too, and
/// every report prints how they moved, as a clue rather than a verdict: other
/// processors allocate meanwhile.
///
/// Every report on a mismatch prints how each [`Route`] moved, so a failure
/// names the way the frame went.
#[derive(Clone, Copy, Debug)]
pub struct FrameWindow {
    opened: Held,
}

impl FrameWindow {
    /// Open a window on the frames as they stand.
    pub fn open() -> FrameWindow {
        FrameWindow {
            opened: Held::now(),
        }
    }

    /// What the window held when it opened, as [`held_frames`] counts.
    pub(crate) fn held(&self) -> u64 {
        self.opened.frames
    }

    /// Print what the window held at open and holds now, and how the heap
    /// and each route moved between: for a check about to fail on its count.
    pub fn report(&self, check: &str) {
        self.report_at(check, &Held::now());
    }

    /// Frames kept since the window opened: above zero the check kept them,
    /// below zero something gave frames back inside the window.
    pub fn kept(&self) -> i64 {
        let now = Held::now();
        i64::try_from(self.opened.frames).unwrap_or(i64::MAX)
            - i64::try_from(now.frames).unwrap_or(i64::MAX)
    }

    /// Print how the heap and each route moved since the window opened.
    fn report_at(&self, check: &str, now: &Held) {
        let routes = |route: Route| {
            let at = |held: &Held| held.routes.get(route as usize).copied().unwrap_or(0);
            at(now).wrapping_sub(at(&self.opened))
        };
        let bytes = i64::try_from(now.heap_bytes).unwrap_or(i64::MAX)
            - i64::try_from(self.opened.heap_bytes).unwrap_or(i64::MAX);
        let large = i64::try_from(now.large_pages).unwrap_or(i64::MAX)
            - i64::try_from(self.opened.large_pages).unwrap_or(i64::MAX);
        crate::console::println!(
            "  {check:<8} held at open {} frames and {} heap bytes, now {} and {}",
            self.opened.frames,
            self.opened.heap_bytes,
            now.frames,
            now.heap_bytes,
        );
        crate::console::println!(
            "  {check:<8} heap {bytes:+} bytes, {large:+} large pages; frames allocated {}, freed {}, released {}, heap taken {}, heap returned {}, user tables {}, kernel tables {}",
            routes(Route::Allocated),
            routes(Route::Freed),
            routes(Route::Released),
            routes(Route::HeapTaken),
            routes(Route::HeapReturned),
            routes(Route::UserTables),
            routes(Route::KernelTables),
        );
    }
}

/// One machine word of kernel memory at `virt`, read where it is RAM:
/// translated through the kernel's page tables with [`TABLES`] held, and read
/// through the direct map's alias of the frame found, or `None` where nothing
/// is mapped, the frame is not RAM ([`direct_map_ram`]) or `virt` is not
/// word-aligned.
///
/// What `sched::inspect` reads another task's kernel stack with
/// (`docs/DEBUG.md` §1.1; the consultant's design review, ledger 2831,
/// conditions 2 and 3). Held per word: an unmap that empties a table frees it
/// after letting [`TABLES`] go and after its shootdown, so a walk under the
/// lock never follows a descriptor into a freed table, and the leaf it reads
/// is the frame the address is mapped to at that moment. A stack freed after
/// the lock is let go is read as whatever its frame holds next -- a wrong
/// value, never a fault, because the direct map holds every frame of RAM for
/// the kernel's whole life.
///
/// The read races the stores of the task whose stack it is, through an
/// alias that task's code cannot see. It is one aligned word, single-copy
/// atomic on x86-64 and AArch64 (eight bytes) and on ARMv7-A (four, one
/// `ldr`), so the value is one the word held, and the caller takes it as an
/// untrusted integer and never dereferences it. `direct_map_ram` answers only
/// for RAM inside the direct map's span, so a frame above ARMv7-A's direct map
/// answers `None`.
///
/// Bounded: one walk of at most the paging depth, plus one word, under an
/// interrupt-masking lock (`docs/certification/MEMORY-AND-TIMING.md` §2.2t).
pub(crate) fn read_kernel_word(virt: u64) -> Option<u64> {
    let word = size_of::<usize>() as u64;
    if !virt.is_multiple_of(word) {
        return None;
    }
    with_tables(|mapper| {
        let physical = mapper.translate(&KernelPhysMem, VirtAddr(virt))?.0;
        let alias = usize::try_from(direct_map_ram(physical)?).ok()?;
        // SAFETY: (KMEM) the direct map's alias of a frame of RAM, readable for
        // the kernel's whole life, so the read cannot fault; word-aligned as
        // `virt` is. It races the owning task's plain stores through an alias
        // its code cannot see: one aligned word, single-copy atomic on all
        // three architectures; the caller never dereferences the value.
        let value = unsafe { (alias as *const usize).read_volatile() };
        Some(value as u64)
    })
}
