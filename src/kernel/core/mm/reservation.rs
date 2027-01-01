//! Memory reservations: frames the kernel promises to a job
//! (`docs/microkernel/K12.md`, `docs/MICROKERNEL.md` §3 K12).
//!
//! A job's limit (`object::quota`, F-35, F-37) says how much it may hold. A
//! reservation says how much it will find: while a job holds fewer frames
//! *drawn* from its reservation than the reservation's size, the next frame
//! it asks for is there, whatever every other job and the kernel itself have
//! taken meanwhile. So a QM partition cannot take the memory a certified one
//! was promised.
//!
//! # The ledger
//!
//! A fixed table of [`MOST`] entries, each a `size` and a `drawn`, and one
//! machine-wide number, the **outstanding promise** `O`: the sum over the
//! entries of `size − drawn` where that is positive. `O` is how many of the
//! free frames belong to somebody. Every write to an entry and to `O` is made
//! while the frame allocator's lock (`mm::FRAMES`) is held, in the same hold
//! that takes or frees the frames it counts, so at every release of that lock
//! `O` is exact and `free >= O`. The fields are atomics only so that a
//! report may read them without the lock.
//!
//! A frame drawn from entry `r` is **tagged** `r + 1` in a byte array beside
//! the frame records (`TAGS`): written in the hold that takes it, cleared in
//! the one that frees it. The frame record's owner, the job its limit
//! charges, is a separate mark: a frame counts against a limit and is drawn
//! from a reservation independently.
//!
//! # The floors
//!
//! [`Floor`] is the one decision every route of the frame allocator makes
//! with the free count, under the lock: a frame drawn from a reservation with
//! room may take any free frame; a program's frame otherwise is refused below
//! the watermark plus `O`; the kernel's own below `O`. With no reservation
//! `O` is 0 and every route is as it was before K12.
//!
//! # The kernel's share
//!
//! A reservation's own heap (`Floor::Drawn`, the kernel objects its jobs make)
//! draws on it and on nothing else, while a program's frames go on past it as
//! plain frames. So a program that drew the whole promise would leave its own
//! kernel objects none, though the machine had frames for its pages: a file
//! server whose writes filled its partitions' promise could no longer send a
//! message (`docs/microkernel/K16.md` §4.4). An entry may keep a share,
//! [`keep`]: a program's frames draw on it only up to its size less that share,
//! and the heap's on the whole. The share is part of the promise, outstanding
//! until the heap draws it. None unless the kernel set one.

#[cfg(ferrix_kernel_memory = "retyped")]
pub(super) mod adopted;

use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};

use ferrix_frame::Frame;
use ferrix_sync::Once;

/// Entries the table holds: reservations bound or still draining.
pub(crate) const MOST: usize = 64;

/// No reservation: what a tag reads for a frame drawn from none, and what
/// [`Entry`] numbers are offset from.
pub(crate) const NONE: u8 = 0;

/// One reservation.
struct Slot {
    /// Frames promised.
    size: AtomicU64,
    /// Frames held now that were drawn from it.
    drawn: AtomicU64,
    /// Frames of it a program's frames do not draw: kept for its own heap,
    /// the kernel objects its jobs make ([`keep`]).
    kept: AtomicU64,
    /// Whether a job's quota slot owns it. An entry that is not bound and
    /// still has frames drawn is draining: nothing is promised by it, and it
    /// is reused only once the last of them is freed.
    bound: AtomicBool,
}

impl Slot {
    const fn new() -> Slot {
        Slot {
            size: AtomicU64::new(0),
            drawn: AtomicU64::new(0),
            kept: AtomicU64::new(0),
            bound: AtomicBool::new(false),
        }
    }

    /// What it adds to the outstanding promise.
    fn outstanding(&self) -> u64 {
        self.size
            .load(Ordering::Relaxed)
            .saturating_sub(self.drawn.load(Ordering::Relaxed))
    }
}

/// The table.
static SLOTS: [Slot; MOST] = [const { Slot::new() }; MOST];

/// The outstanding promise, `O`, in frames.
static OUTSTANDING: AtomicU64 = AtomicU64::new(0);

/// Frames that growths refused for want of free ones wait for ([`Waiting`]).
static WAITED: AtomicU64 = AtomicU64::new(0);

/// A growth that waits for what reclaims give back, held for as long as it does: a
/// program's frame is refused below its frames too, beside the promise. Without it the
/// programs take each frame a reclaim gives at the very count the growth is short of,
/// and it waits for as long as they ask: on the N150 a program was killed for it beside
/// 2.9 GB of clean cache (2027-01-01).
pub(super) struct Waiting(u64);

impl Waiting {
    /// `entry` waits to grow to `frames`.
    pub(super) fn begin(entry: Entry, frames: u64) -> Waiting {
        let grows = frames.saturating_sub(usage(entry).0);
        let _ = WAITED.fetch_add(grows, Ordering::Relaxed);
        Waiting(grows)
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        let _ = WAITED.fetch_sub(self.0, Ordering::Relaxed);
    }
}

/// What a program's plain frame must leave free beside the watermark: the promise, and
/// what growths wait for.
#[inline]
pub(crate) fn kept_from_programs() -> u64 {
    outstanding().saturating_add(WAITED.load(Ordering::Relaxed))
}

/// One tag a frame, from the lowest frame the allocator manages.
static TAGS: Once<(&'static [AtomicU8], Frame)> = Once::new();

/// A bound or draining entry: its index plus one, so that [`NONE`] is none.
pub type Entry = u8;

/// The entry's slot.
fn slot(entry: Entry) -> Option<&'static Slot> {
    usize::from(entry)
        .checked_sub(1)
        .and_then(|at| SLOTS.get(at))
}

/// Entries bound: while none is, no job draws, so an allocation asks nothing more
/// (ledger 5860, 6403). Written under the frame allocator's lock.
static BOUND: AtomicU32 = AtomicU32::new(0);

/// Whether any entry is bound.
#[inline]
pub(super) fn any_bound() -> bool {
    BOUND.load(Ordering::Relaxed) != 0
}

/// Hand the tag array to the ledger: one byte for each of the frames the
/// allocator manages from `base`, zeroed. Once, at `mm::init`.
pub(super) fn install(tags: &'static [AtomicU8], base: Frame) {
    let _ = TAGS.call_once(|| (tags, base));
}

/// The tag of `frame`, if the array covers it.
#[inline]
fn tag_of(frame: Frame) -> Option<&'static AtomicU8> {
    let (tags, base) = TAGS.get()?;
    let at = usize::try_from(frame.checked_sub(*base)?).ok()?;
    tags.get(at)
}

/// The reservation `frame` was drawn from, or [`NONE`]. Read with no lock:
/// a frame's tag changes only while it is taken or freed, never under a
/// holder of it.
#[inline]
pub(crate) fn drawn_from(frame: Frame) -> Entry {
    tag_of(frame).map_or(NONE, |tag| tag.load(Ordering::Acquire))
}

/// The outstanding promise, in frames: free frames that belong to a
/// reservation.
#[inline]
pub(crate) fn outstanding() -> u64 {
    OUTSTANDING.load(Ordering::Relaxed)
}

/// An entry's size and what is drawn from it, in frames.
pub(crate) fn usage(entry: Entry) -> (u64, u64) {
    slot(entry).map_or((0, 0), |slot| {
        (
            slot.size.load(Ordering::Relaxed),
            slot.drawn.load(Ordering::Relaxed),
        )
    })
}

/// Who a run of frames is taken for, and so how low it may take the free
/// count: the one decision of `L.mm.77` to `L.mm.79`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Floor {
    /// A program's memory or page tables, for a job with this reservation
    /// ([`NONE`] for none, or in interrupt context): drawn from it while it
    /// has room, held above the watermark and the promise otherwise.
    Program(Entry),
    /// The kernel's own: held above the promise.
    Kernel,
    /// A reservation's own heap pages (`L.mm.81`): drawn from it while it
    /// has room, and refused otherwise, never taken plain.
    Drawn(Entry),
}

/// What [`take`] decided, for the caller to finish in the same hold.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Taking {
    /// Taken against this entry: tag the frames with [`drawn`].
    Drawn(Entry),
    /// Taken against nothing.
    Plain,
}

/// Whether `n` frames may be taken from `free` for `floor`, given the
/// watermark: `Some` with how they are to be counted, `None` when refused.
/// Under the frame allocator's lock.
///
/// * `L.mm.79`: a program's frames drawn from an entry with `drawn + n <=
///   size - kept` are given while `n` are free, and the entry's heap pages
///   with `drawn + n <= size`;
/// * `L.mm.77`: a program's frames otherwise only if `free − n >= W + O` and
///   what refused growths wait for ([`Waiting`], `L.mm.146`);
/// * `L.mm.78`: the kernel's own only if `free − n >= O`.
#[inline]
pub(super) fn take(floor: Floor, free: u64, n: u64, watermark: u64) -> Option<Taking> {
    let outstanding = outstanding();
    let (taking, least) = match floor {
        Floor::Program(entry) if room(entry, n, true) => (Taking::Drawn(entry), 0),
        Floor::Drawn(entry) if room(entry, n, false) => (Taking::Drawn(entry), 0),
        Floor::Drawn(_) => return None,
        Floor::Program(_) => (
            Taking::Plain,
            watermark.saturating_add(kept_from_programs()),
        ),
        Floor::Kernel => (Taking::Plain, outstanding),
    };
    (free.checked_sub(n)? >= least).then_some(taking)
}

/// Whether `entry` is bound and `n` more frames drawn from it stay within
/// its size, less the share it keeps for its heap when they are a program's.
#[inline]
fn room(entry: Entry, n: u64, program: bool) -> bool {
    slot(entry).is_some_and(|slot| {
        let size = slot.size.load(Ordering::Relaxed);
        let most = if program {
            size.saturating_sub(slot.kept.load(Ordering::Relaxed))
        } else {
            size
        };
        slot.bound.load(Ordering::Relaxed)
            && slot
                .drawn
                .load(Ordering::Relaxed)
                .checked_add(n)
                .is_some_and(|then| then <= most)
    })
}

/// Keep `frames` of `entry` from a program's frames, for the kernel objects
/// its jobs make (`L.mm.79`, `docs/microkernel/K16.md` §4.4): the promise is
/// unchanged, only who may draw its last frames. Under the frame allocator's
/// lock. Nothing for an entry not bound.
pub(super) fn keep(entry: Entry, frames: u64) {
    if let Some(slot) = slot(entry).filter(|slot| slot.bound.load(Ordering::Relaxed)) {
        slot.kept.store(frames, Ordering::Relaxed);
    }
}

/// Count `n` frames from `first`, just taken as [`Taking::Drawn`] of
/// `entry`: tagged, drawn, and out of the promise. Under the frame
/// allocator's lock, in the hold that took them.
pub(super) fn drawn(entry: Entry, first: Frame, n: u64) {
    let Some(slot) = slot(entry) else {
        return;
    };
    for frame in first..first.saturating_add(n) {
        if let Some(tag) = tag_of(frame) {
            tag.store(entry, Ordering::Release);
        }
    }
    adjust(slot, |slot| {
        let _ = slot.drawn.fetch_add(n, Ordering::Relaxed);
    });
}

/// Count `n` frames from `first` as freed: each tagged one leaves its
/// entry's drawn count, and the promise takes back what that makes
/// outstanding again (`L.mm.80`). Under the frame allocator's lock, in the
/// hold that frees them.
#[inline]
pub(super) fn freed(first: Frame, n: u64) {
    for frame in first..first.saturating_add(n) {
        let Some(tag) = tag_of(frame) else {
            continue;
        };
        // Read first, and written only when set: under the lock no other
        // writer races it, and a frame drawn from nothing, the common case,
        // costs one load.
        let entry = tag.load(Ordering::Acquire);
        if entry == NONE {
            continue;
        }
        tag.store(NONE, Ordering::Release);
        if let Some(slot) = slot(entry) {
            adjust(slot, |slot| {
                let _ = slot
                    .drawn
                    .try_update(Ordering::Relaxed, Ordering::Relaxed, |drawn| {
                        Some(drawn.saturating_sub(1))
                    });
            });
        }
    }
}

/// Change `slot` by `change`, and the promise by what that changes of the
/// slot's part of it. Under the frame allocator's lock.
fn adjust(slot: &Slot, change: impl FnOnce(&Slot)) {
    let before = slot.outstanding();
    change(slot);
    let after = slot.outstanding();
    let _ = OUTSTANDING.try_update(Ordering::Relaxed, Ordering::Relaxed, |outstanding| {
        Some(outstanding.saturating_add(after).saturating_sub(before))
    });
}

/// Bind a free entry: unbound with nothing drawn from it. Its heap's kept pages
/// are given back before this (`reservation_bind`), so that what is drawn is the
/// new job's alone and a reservation of any size is whole (ledger 6260).
pub(super) fn bind() -> Option<Entry> {
    let at = SLOTS.iter().position(|slot| {
        !slot.bound.load(Ordering::Relaxed) && slot.drawn.load(Ordering::Relaxed) == 0
    })?;
    let slot = SLOTS.get(at)?;
    slot.size.store(0, Ordering::Relaxed);
    slot.kept.store(0, Ordering::Relaxed);
    slot.bound.store(true, Ordering::Relaxed);
    let _ = BOUND.fetch_add(1, Ordering::Relaxed);
    Entry::try_from(at + 1).ok()
}

/// Whether the slot at `at` is bound.
pub(super) fn is_bound(at: usize) -> bool {
    SLOTS
        .get(at)
        .is_some_and(|slot| slot.bound.load(Ordering::Relaxed))
}

/// Unbind `entry`: nothing promised by it from now on, and it drains
/// (`L.object.225`). Under the frame allocator's lock.
pub(super) fn unbind(entry: Entry) {
    if let Some(slot) = slot(entry) {
        adjust(slot, |slot| slot.size.store(0, Ordering::Relaxed));
        if slot.bound.swap(false, Ordering::Relaxed) {
            let _ = BOUND.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

/// Why a resize was refused.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refused {
    /// The free frames could not cover it: how many more it needed.
    Short(u64),
    /// The entry is not bound.
    Unbound,
}

/// Make `entry`'s size `frames`, if the free count allows (`L.mm.76`):
/// growing what it adds to the promise by `d` needs `free − d >= W + O`;
/// shrinking always succeeds. Under the frame allocator's lock.
pub(super) fn resize(entry: Entry, frames: u64, free: u64, watermark: u64) -> Result<(), Refused> {
    let Some(slot) = slot(entry).filter(|slot| slot.bound.load(Ordering::Relaxed)) else {
        return Err(Refused::Unbound);
    };
    let then = frames.saturating_sub(slot.drawn.load(Ordering::Relaxed));
    let grows = then.saturating_sub(slot.outstanding());
    let least = watermark
        .saturating_add(outstanding())
        .saturating_add(grows);
    // A resize that adds nothing to the promise -- a shrink, to below what
    // is drawn as well -- is always admitted (`L.mm.76`), even with the free
    // count under the watermark: giving a promise back must not wait for
    // room (a writable mount's, after each operation, W1).
    if grows > 0 && free < least {
        return Err(Refused::Short(least - free));
    }
    adjust(slot, |slot| slot.size.store(frames, Ordering::Relaxed));
    Ok(())
}
