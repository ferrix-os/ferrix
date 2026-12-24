//! Arena frames lent back to the kernel while the machine is short of them
//! (`docs/microkernel/M5-LIFT.md` §13).
//!
//! Linuxd fills its arena with file cache, and nothing outside it can take a page of that
//! back: the kernel's own answer to a full machine is to end its largest process, which is
//! the file server. So linuxd looks at what the kernel has left ([`watch`]) and, while that
//! is little, gives back free frames of the arena no program's space ever had
//! (`VMO_GIVE_BACK`): the kernel refuses the others, whose last leaf nobody can name. The
//! frames given back stay out of the arena's free list, with those never used, so linuxd
//! lives on what it holds, and its own reclaim makes room for a program as it always did.

use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use ferrix_frame::{Frame, State};
use ferrix_native_abi::lift::CLOCK_SPARE_FRAMES;

use super::{PlainLock, arena_frames, with_frames};

/// Frames one `VMO_GIVE_BACK` names at most, a word of each table below.
const BATCH: u64 = u32::BITS as u64;
/// How often the kernel is asked what it has left, near the marks and well above them.
const LOOK_NANOS: u64 = 100_000_000;
const LOOK_SELDOM_NANOS: u64 = 400_000_000;

/// A bit a frame each. Each is changed only by who holds the frame: its allocator under the
/// free list's lock, or [`give`], which claimed it.
struct Bits {
    /// It may hold memory of the kernel's: used since it last had none.
    used: alloc::vec::Vec<AtomicU32>,
    /// Out of the free list, though linuxd uses it for nothing.
    out: alloc::vec::Vec<AtomicU32>,
    /// Placed once, so the kernel never takes it back.
    placed: alloc::vec::Vec<AtomicU32>,
}

static BITS: ferrix_sync::Once<Bits> = ferrix_sync::Once::new();
/// One [`take_back`] at a time.
static TAKING: PlainLock<()> = PlainLock::new(());
/// How many bits of [`Bits::out`] are set.
static OUT: AtomicU64 = AtomicU64::new(0);
/// How many frames of the free list hold no memory: what linuxd could still take from the
/// kernel without asking.
static UNUSED: AtomicU64 = AtomicU64::new(0);
/// How many frames out a program's page may still take back before the next look.
static ALLOWANCE: AtomicU64 = AtomicU64::new(u64::MAX);
/// Frames the kernel took, those it never will, and calls it refused altogether.
static GIVEN: AtomicU64 = AtomicU64::new(0);
static PLACED: AtomicU64 = AtomicU64::new(0);
static ERRORS: AtomicU64 = AtomicU64::new(0);
/// How often linuxd took back all that was out for its own need, past what the kernel said it
/// could spare: the step after which nothing is left but to refuse.
static LAST: AtomicU64 = AtomicU64::new(0);

/// Have the kernel keep the record, before any page of the arena is placed. Without it, or
/// without room for the bits, nothing is ever given back.
pub fn init() {
    let words = arena_frames().div_ceil(BATCH) as usize;
    let table = || {
        let mut table = crate::fallible::try_with_capacity(words).ok()?;
        table.extend((0..words).map(|_| AtomicU32::new(0)));
        Some(table)
    };
    let (Some(used), Some(out), Some(placed)) = (table(), table(), table()) else {
        return;
    };
    if !crate::sys::arena::record_placed() {
        return;
    }
    // What was taken before this, the tables' own frames among it.
    let _ = with_frames(|frames| {
        for (word, bits) in used.iter().enumerate() {
            let first = word as u64 * BATCH;
            let taken = (0..u32::BITS)
                .filter(|&bit| !is_free(frames, first + u64::from(bit)))
                .fold(0, |mask, bit| mask | (1 << bit));
            bits.store(taken, Ordering::Relaxed);
        }
        UNUSED.store(frames.free_frames(), Ordering::Relaxed);
        let _ = BITS.call_once(|| Bits { used, out, placed });
    });
}

fn is_free(frames: &ferrix_frame::Frames<'_>, frame: Frame) -> bool {
    matches!(frames.state(frame), Some(State::Free | State::FreeTail))
}

/// `count` frames from `first` were taken out of the free list, whose lock is held.
pub(super) fn touched(first: Frame, count: u64) {
    let Some(bits) = BITS.get() else {
        return;
    };
    let end = first + count;
    let mut at = first;
    let mut fresh = 0;
    while at < end {
        let bit = at % BATCH;
        let many = (BATCH - bit).min(end - at);
        let mask = (u32::MAX >> (BATCH - many)) << bit;
        if let Some(word) = bits.used.get((at / BATCH) as usize)
            && word.load(Ordering::Relaxed) & mask != mask
        {
            fresh += (mask & !word.fetch_or(mask, Ordering::Relaxed)).count_ones();
        }
        at += many;
    }
    if fresh != 0 {
        let _ = UNUSED.fetch_sub(u64::from(fresh), Ordering::Relaxed);
    }
}

/// How many frames out a program's page may have back now: a burst of faults' worth at a
/// time, so that not each of them passes over the bits.
pub(super) fn allowance() -> u64 {
    const STEP: u64 = 256;
    ALLOWANCE.load(Ordering::Relaxed).min(STEP)
}

/// What the kernel has left, asked now.
pub(super) fn spare() -> u64 {
    crate::sys::clock(CLOCK_SPARE_FRAMES)
}

/// What linuxd keeps free of what it has: above the floor under which a program's page is
/// refused and a fork fails, room for the pages between two looks.
fn kept() -> u64 {
    super::kept_from_programs() + super::kept_from_programs() / 4
}

/// Put up to `most` frames into the free list again: whether any was. Touched, each is a
/// fresh frame of the kernel's.
pub(super) fn take_back(most: u64) -> bool {
    let Some(bits) = BITS.get() else {
        return false;
    };
    if most == 0 || OUT.load(Ordering::Relaxed) == 0 {
        return false;
    }
    let _taking = TAKING.lock();
    let mut left = most;
    for (word, out) in bits.out.iter().enumerate() {
        if left == 0 {
            break;
        }
        let mut mask = out.load(Ordering::Acquire);
        while u64::from(mask.count_ones()) > left {
            mask &= mask - 1;
        }
        if mask == 0 {
            continue;
        }
        let _ = out.fetch_and(!mask, Ordering::Relaxed);
        let many = u64::from(mask.count_ones());
        left -= many;
        let _ = OUT.fetch_sub(many, Ordering::Relaxed);
        // Counted before they are there to be taken: who takes one counts it off at once.
        let _ = UNUSED.fetch_add(many, Ordering::Relaxed);
        into_the_list(word as u64 * BATCH, mask);
    }
    let back = most - left;
    let _ = ALLOWANCE.try_update(Ordering::Relaxed, Ordering::Relaxed, |now| {
        (now != u64::MAX).then(|| now.saturating_sub(back))
    });
    back != 0
}

/// [`take_back`] of all that is out, for linuxd's own need when nothing less will do.
pub(super) fn take_back_all() -> bool {
    let back = take_back(u64::MAX);
    if back {
        let _ = LAST.fetch_add(1, Ordering::Relaxed);
    }
    back
}

/// The frames `mask` names from `first` on, into the free list.
fn into_the_list(first: Frame, mask: u32) {
    if mask == 0 {
        return;
    }
    let _ = with_frames(|frames| {
        for bit in (0..u32::BITS).filter(|bit| mask & (1 << bit) != 0) {
            let _ = frames.deallocate(first + u64::from(bit), 0);
        }
    });
}

/// Give back what is free past what linuxd [`kept`]: `need` frames that hold memory first,
/// and with the rest, the frames that hold none are put out of reach.
fn give(need: u64) {
    let Some(bits) = BITS.get() else {
        return;
    };
    let free = super::free_frames();
    let left = free.saturating_sub(kept());
    let holding = free.saturating_sub(UNUSED.load(Ordering::Relaxed));
    let mut holding_left = left.min(need).min(holding);
    let mut unused_left = left - holding_left;
    for (word, ((used, out), placed)) in bits
        .used
        .iter()
        .zip(&bits.out)
        .zip(&bits.placed)
        .enumerate()
    {
        if holding_left == 0 && unused_left == 0 {
            return;
        }
        let first = word as u64 * BATCH;
        // Out of the free list first: nobody else can be given one while the kernel looks.
        // Which of them hold memory is read under the lock their users marked it under.
        let (unused, holding) = with_frames(|frames| {
            let known = placed.load(Ordering::Relaxed);
            let used = used.load(Ordering::Relaxed);
            let (mut unused, mut holding) = (0_u32, 0_u32);
            for bit in (0..u32::BITS).filter(|bit| known & (1 << bit) == 0) {
                let frame = first + u64::from(bit);
                let (mask, room) = if used & (1 << bit) == 0 {
                    (&mut unused, unused_left)
                } else {
                    (&mut holding, holding_left)
                };
                if u64::from(mask.count_ones()) < room
                    && is_free(frames, frame)
                    && frames.claim(frame).is_some()
                {
                    *mask |= 1 << bit;
                }
            }
            (unused, holding)
        })
        .unwrap_or((0, 0));
        let mut gone = 0;
        if holding != 0 {
            match crate::sys::arena::give_back(first, holding) {
                Ok((absent, fixed)) => {
                    gone = absent & holding;
                    let _ = placed.fetch_or(fixed & holding, Ordering::Relaxed);
                    let _ = PLACED
                        .fetch_add(u64::from((fixed & holding).count_ones()), Ordering::Relaxed);
                }
                Err(why) => {
                    if ERRORS.fetch_add(1, Ordering::Relaxed) == 0 {
                        crate::println!("  linuxd   the kernel takes no frame back: {why:?}");
                    }
                    holding_left = 0;
                }
            }
            into_the_list(first, holding & !gone);
            let _ = used.fetch_and(!gone, Ordering::Relaxed);
        }
        let put_out = gone | unused;
        // Counted before it is there to be taken, so that no taker counts below nothing.
        let _ = OUT.fetch_add(u64::from(put_out.count_ones()), Ordering::Relaxed);
        let _ = out.fetch_or(put_out, Ordering::Release);
        let _ = GIVEN.fetch_add(u64::from(gone.count_ones()), Ordering::Relaxed);
        let _ = UNUSED.fetch_sub(u64::from(unused.count_ones()), Ordering::Relaxed);
        unused_left -= u64::from(unused.count_ones());
        holding_left = holding_left.saturating_sub(u64::from(gone.count_ones()));
    }
}

/// The marks: short below the first, enough again above the second.
fn marks() -> (u64, u64) {
    /// 8 MiB and 64.
    const LEAST: u64 = 2048;
    const MOST: u64 = 16384;
    let low = (arena_frames() / 16).clamp(LEAST, MOST);
    (low, 2 * low)
}

/// Look at what the kernel has left, for as long as linuxd runs.
pub fn watch(_: usize) {
    if BITS.get().is_none() {
        return;
    }
    let (low, high) = marks();
    let mut short = false;
    let mut times = 0_u64;
    let mut least = u64::MAX;
    let mut pause = LOOK_NANOS;
    let mut last_said = false;
    loop {
        crate::sched::sleep_for(pause);
        let spare = spare();
        let last = LAST.load(Ordering::Relaxed);
        if last != 0 && !last_said {
            last_said = true;
            crate::println!(
                "  linuxd   took back every frame it had lent, for its own need: {spare} spare"
            );
        }
        pause = if spare > 4 * high {
            LOOK_SELDOM_NANOS
        } else {
            LOOK_NANOS
        };
        if spare >= if short { high } else { low } {
            short = false;
            ALLOWANCE.store(spare.saturating_sub(low), Ordering::Relaxed);
            continue;
        }
        let began = !short;
        short = true;
        ALLOWANCE.store(0, Ordering::Relaxed);
        give(high - spare);
        let after = self::spare();
        // What the kernel still misses, and room to put the frames that hold nothing out of
        // reach: linuxd would otherwise take that much more before the next look.
        let unused = UNUSED.load(Ordering::Relaxed);
        let want = high.saturating_sub(after).saturating_add(unused);
        let mut stolen = 0;
        if want != 0 {
            stolen = crate::user::cache::reclaim(crate::object::quota::NONE, want).stolen;
            if stolen == 0 && after < high {
                // No cache left to live on: half of what there is, rather than a program ended.
                ALLOWANCE.store(after / 2, Ordering::Relaxed);
            } else {
                give(high.saturating_sub(after));
            }
        }
        least = least.min(spare);
        times += u64::from(began);
        // The first time, and ever more rarely.
        if began && times.is_power_of_two() {
            crate::println!(
                "  linuxd   the machine is short, {times} times now: {spare} frames spare, {} after, \
                 {least} at least; {} given, {} placed, {} errors; {} out, {} free, {} of them \
                 unused, {unused} before {stolen} of cache went; all taken back {last} times",
                self::spare(),
                GIVEN.load(Ordering::Relaxed),
                PLACED.load(Ordering::Relaxed),
                ERRORS.load(Ordering::Relaxed),
                OUT.load(Ordering::Relaxed),
                super::free_frames(),
                UNUSED.load(Ordering::Relaxed),
            );
        }
    }
}
