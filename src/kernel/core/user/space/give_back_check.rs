//! What an object's owner may give back beside a window (`Vmo::give_back_unplaced`,
//! `docs/microkernel/M5-LIFT.md` §13): never a page a window was given, nor one held or
//! mapped by another, and a page that goes is gone from the owner's space first.

use alloc::sync::Arc;
use core::sync::atomic::{AtomicU64, Ordering};

use super::{Access, AddressSpace, PageRange, VmaFlags, Vmo};
use ferrix_bootinfo::PAGE_SIZE;

/// Where the made-up window's pages sit.
const BASE: u64 = 0x10_0000_0000;
/// The object's pages.
const PAGES: u64 = 64;
/// Rounds of a place against a give-back of the same page.
const ROUNDS: u64 = 4096;

/// What was seen: the cases, and of [`race`]'s rounds, those the give-back won and those the
/// place did.
#[derive(Debug, Clone, Copy)]
pub struct Report {
    /// Cases held.
    pub cases: u32,
    /// Rounds in which the page went before it was placed.
    pub gave_first: u64,
    /// Rounds in which it was placed first, and stayed.
    pub placed_first: u64,
}

/// Every case, or the first that did not hold.
///
/// Verifies: L.object.432, L.object.433
///
/// # Errors
///
/// What did not hold.
pub fn run() -> Result<Report, &'static str> {
    let window = window()?;
    let owner = AddressSpace::new().map_err(|_| "no owner's space")?;
    let memory = Vmo::new_anonymous(PAGES).map_err(|_| "no object")?;
    let at = map(&owner, &memory)?;
    for page in 0..PAGES {
        touch(&owner, at + page * PAGE_SIZE)?;
    }
    if memory.give_back_unplaced(&owner, 0, 1).is_some() {
        return Err("an object that keeps no record gave a page back");
    }
    if !memory.record_placed() || memory.record_placed() {
        return Err("the record was not made exactly once");
    }

    // A page of its own: its frame goes, its leaf in the owner's space before that.
    // Asked twice, it has nothing more to give.
    let begun = owner.shootdowns_begun();
    if memory.give_back_unplaced(&owner, 0, 0b11) != Some((0b11, 0)) || memory.committed() != 62 {
        return Err("two pages never placed did not both go");
    }
    if present(&owner, at) || owner.shootdowns_begun() == begun {
        return Err("a page went while its owner's leaf, or a processor's copy, could stand");
    }
    if memory.give_back_unplaced(&owner, 0, 0b11) != Some((0b11, 0)) || memory.committed() != 62 {
        return Err("two pages with no frame did not answer so");
    }

    // Placed: it stays, while the leaf stands and after, whether the place found the page
    // or made it.
    place(&window, &memory, 2)?;
    place(&window, &memory, 0)?;
    let stays = |why| match memory.give_back_unplaced(&owner, 0, 0b1111) {
        // Page 1 has no frame, page 3 is the owner's alone.
        Some((0b1010, 0b0101)) => Ok(()),
        _ => Err(why),
    };
    stays("a placed page was given back")?;
    let range = PageRange::from_len(BASE, PAGES * PAGE_SIZE).map_err(|_| "a range")?;
    let (mut flush, cpus) = window.window_take_down(range);
    if let Some(cpus) = cpus {
        window.shoot(&cpus, &mut flush);
    }
    stays("a page placed once was given back after its unmap")?;

    // Held for a device.
    let held = memory.hold(8, 1).map_err(|_| "no hold")?;
    if memory.give_back_unplaced(&owner, 8, 0b11) != Some((0b10, 0)) {
        return Err("a held page was given back, or called placed");
    }
    drop(held);
    if memory.give_back_unplaced(&owner, 8, 0b11) != Some((0b11, 0)) {
        return Err("a page let go was not given back");
    }

    // Mapped by another, through a handle it was given.
    let other = AddressSpace::new().map_err(|_| "no other space")?;
    let _ = map(&other, &memory)?;
    if memory.give_back_unplaced(&owner, 16, 1).is_some() {
        return Err("a page another space maps was given back");
    }
    drop(other);

    // Past the object, and a record asked for once a page may have been placed.
    if memory.give_back_unplaced(&owner, PAGES - 1, 0b10).is_some() {
        return Err("a page past the object was looked at");
    }
    let late = Vmo::new_anonymous(1).map_err(|_| "no second object")?;
    place(&window, &late, 0)?;
    if late.record_placed() {
        return Err("a record was begun after a place");
    }
    let gave_first = race(&window, &owner)?;
    Ok(Report {
        cases: 9,
        gave_first,
        placed_first: ROUNDS - gave_first,
    })
}

/// What the other task of [`race`] works on, and how far it is.
static RACED: crate::sync::SpinLock<Option<(Arc<Vmo>, Arc<AddressSpace>)>> =
    crate::sync::SpinLock::new(None);
/// The round the placing task may begin, and the one it finished.
static ROUND: AtomicU64 = AtomicU64::new(0);
static DONE: AtomicU64 = AtomicU64::new(0);
/// Rounds in which the page went.
static WENT: AtomicU64 = AtomicU64::new(0);

/// Places against give-backs of the same page: whichever comes first, a leaf that stands
/// names the frame its page holds. In how many rounds the page went first.
fn race(window: &AddressSpace, owner: &Arc<AddressSpace>) -> Result<u64, &'static str> {
    let memory = Vmo::new_anonymous(ROUNDS).map_err(|_| "no object to race over")?;
    if !memory.record_placed() {
        return Err("no record to race over");
    }
    *RACED.lock() = Some((Arc::clone(&memory), Arc::clone(owner)));
    ROUND.store(0, Ordering::SeqCst);
    DONE.store(0, Ordering::SeqCst);
    WENT.store(0, Ordering::SeqCst);
    let giver = crate::sched::spawn("give-back", give, 0, ferrix_sched::NICE_0_WEIGHT)?;
    let mut torn = false;
    for page in 0..ROUNDS {
        let _ = memory.commit(page).map_err(|_| "no page to race over")?;
        ROUND.store(page + 1, Ordering::SeqCst);
        linger(page, 1);
        let at = BASE + (page % PAGES) * PAGE_SIZE;
        let (done, _) = window.place(&memory, true, false, &[(at, page * PAGE_SIZE, true, false)]);
        while DONE.load(Ordering::SeqCst) <= page {
            crate::sched::give_way();
        }
        let named = crate::mm::translate_in(window.root_table(), at);
        torn |= done != 1 || named != memory.page(page).map(|frame| frame * PAGE_SIZE);
    }
    crate::sched::wait_until_gone(&giver, 10_000_000_000)?;
    drop(RACED.lock().take());
    if torn {
        return Err("a leaf names a frame its page gave back");
    }
    Ok(WENT.load(Ordering::SeqCst))
}

/// Let the other task go first by a little, ever another little, in every second round.
fn linger(page: u64, turn: u64) {
    if page % 2 == turn {
        for _ in 0..(page % 64) * 16 {
            core::hint::spin_loop();
        }
    }
}

/// The other side of [`race`].
fn give(_: usize) {
    let Some((memory, owner)) = RACED.lock().clone() else {
        return;
    };
    for page in 0..ROUNDS {
        while ROUND.load(Ordering::SeqCst) <= page {
            crate::sched::give_way();
        }
        linger(page, 0);
        if memory.give_back_unplaced(&owner, page, 1) == Some((1, 0)) {
            let _ = WENT.fetch_add(1, Ordering::SeqCst);
        }
        DONE.store(page + 1, Ordering::SeqCst);
    }
}

fn window() -> Result<Arc<AddressSpace>, &'static str> {
    let region = AddressSpace::new_region().map_err(|_| "no region")?;
    let space = AddressSpace::new().map_err(|_| "no space")?;
    space
        .bind_region(&region, crate::sched::running_group())
        .map_err(|_| "not bound")?;
    space.open_window().map_err(|_| "no window")?;
    Ok(space)
}

fn map(space: &AddressSpace, memory: &Arc<Vmo>) -> Result<u64, &'static str> {
    space
        .map_object(
            None,
            memory.len_bytes(),
            Arc::clone(memory),
            0,
            VmaFlags {
                read: true,
                write: true,
                shared: true,
                ..VmaFlags::NONE
            },
        )
        .map_err(|_| "not mapped")
}

fn touch(space: &AddressSpace, at: u64) -> Result<(), &'static str> {
    space.fault(at, Access::WRITE).map_err(|_| "a touch failed")
}

fn present(space: &AddressSpace, at: u64) -> bool {
    crate::mm::translate_in(space.root_table(), at).is_some()
}

/// Page `page` of `memory` in the window, at its own place.
fn place(space: &AddressSpace, memory: &Arc<Vmo>, page: u64) -> Result<(), &'static str> {
    let at = page * PAGE_SIZE;
    match space.place(memory, true, false, &[(BASE + at, at, true, false)]) {
        (1, None) => Ok(()),
        _ => Err("a page was not placed"),
    }
}
