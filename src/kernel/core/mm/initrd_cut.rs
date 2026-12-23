//! The initramfs cut to one part of it, the rest given to the allocator: a step of
//! [`crate::linuxd_move`] (L.object.427).

use ferrix_bootinfo::PAGE_SIZE;

/// The span the initramfs had before the first cut.
static WHOLE: ferrix_sync::Once<(u64, u64)> = ferrix_sync::Once::new();

/// [`WHOLE`], for the check that nothing of a moved initramfs is kept back.
// CHECKS-ONLY: mm::seal_check
pub(crate) fn whole() -> Option<(u64, u64)> {
    WHOLE.get().copied()
}

/// Keep `part` of the initramfs alone, and give the frames before and after it to the
/// allocator: the file still to be read once every other has been. Answers where `part`
/// is in what [`super::with_initrd`] lends from now on, which is `part` with the rest of the
/// pages it begins and ends in, so that a later [`super::give_back_initrd`] gives those whole.
///
/// `None`, with nothing given, where there is no archive, `part` is not inside it, or the
/// caller may not block, as [`super::give_back_initrd`]'s.
pub fn narrow_initrd(part: core::ops::Range<usize>) -> Option<core::ops::Range<usize>> {
    if crate::sched::started() && !crate::sched::may_block() {
        return None;
    }
    let mut held = super::INITRD.get()?.lock();
    let whole = (*held)?;
    let end = whole.base + whole.len as u64;
    let (from, to) = cut_initrd((whole.base, whole.len as u64), &part)?;
    let _ = WHOLE.call_once(|| (whole.base, whole.len as u64));
    // Out of every reader's reach under the lock they hold, then given (`L.mm.100`).
    *held = Some(super::Initrd {
        base: from,
        len: (to - from) as usize,
    });
    drop(held);
    for (base, end) in [(whole.base, from), (to, end)] {
        let _ = super::give_back(super::initrd_frames(base, end - base));
    }
    let start = part.start - (from - whole.base) as usize;
    Some(start..start + part.len())
}

/// Where to cut the archive at `base` for `len` bytes to keep `part` of it: the addresses
/// of `part` with the rest of the pages it begins and ends in, as far as the archive goes.
/// `None` for a part that is not inside. Pure, so the check tries it on made-up spans.
// CHECKS-ONLY: mm::seal_check, besides `narrow_initrd` here.
pub(crate) fn cut_initrd(
    (base, len): (u64, u64),
    part: &core::ops::Range<usize>,
) -> Option<(u64, u64)> {
    let (start, end) = (part.start as u64, part.end as u64);
    if start > end || end > len {
        return None;
    }
    let from = ((base + start) / PAGE_SIZE * PAGE_SIZE).max(base);
    let to = (base + end).next_multiple_of(PAGE_SIZE).min(base + len);
    Some((from, to))
}
