//! The initramfs handed on as it lies: its pages from one offset on taken from its readers,
//! for the archive linuxd is given ([`crate::partition_archive`], L.object.427).

use ferrix_bootinfo::PAGE_SIZE;
use ferrix_frame::Frame;

/// The span the initramfs had before its pages were taken.
static WHOLE: ferrix_sync::Once<(u64, u64)> = ferrix_sync::Once::new();

/// [`WHOLE`], for the check that nothing of an initramfs handed on is kept back.
// CHECKS-ONLY: mm::seal_check
#[cfg(ferrix_kernel_memory = "retyped")]
pub(crate) fn whole() -> Option<(u64, u64)> {
    WHOLE.get().copied()
}

/// Take the initramfs from its byte `at` on out of every reader's reach, and answer the
/// frames it fills whole there: still nobody's, for [`adopt`]. What is before `at` stays.
///
/// `None`, with nothing taken, where there is no archive, `at` is not inside it or begins no
/// page, the allocator does not describe each of those frames, or the caller may not block,
/// as [`super::give_back_initrd`]'s.
pub fn take_from(at: usize) -> Option<core::ops::Range<Frame>> {
    if crate::sched::started() && !crate::sched::may_block() {
        return None;
    }
    let mut held = super::INITRD.get()?.lock();
    let whole = (*held)?;
    let span = (whole.base, whole.len as u64);
    let pages = pages_from(span, at as u64)?;
    let (start, length) = (pages.start, pages.end - pages.start);
    if super::initrd_frames(start * PAGE_SIZE, length * PAGE_SIZE) != pages {
        return None;
    }
    let _ = WHOLE.call_once(|| span);
    // Out of every reader's reach under the lock they hold, before a page goes (`L.mm.100`).
    *held = (at > 0).then_some(super::Initrd { len: at, ..whole });
    Some(pages)
}

/// The pages the archive at `base` for `len` bytes fills whole from its byte `at` on; `None`
/// where that does not begin a page, or is not inside. Pure, so the check tries it on
/// made-up spans.
// CHECKS-ONLY: mm::seal_check, besides `take_from` here.
pub(crate) fn pages_from((base, len): (u64, u64), at: u64) -> Option<core::ops::Range<Frame>> {
    let start = base.checked_add(at)?;
    (at < len && start.is_multiple_of(PAGE_SIZE))
        .then(|| start / PAGE_SIZE..base.saturating_add(len) / PAGE_SIZE)
}

/// What is left of the initramfs to the allocator, and the watermark computed for it and the
/// pages [`adopt`]ed.
pub fn finish() {
    if super::give_back_initrd().is_none() {
        let _ = super::give_back(0..0);
    }
}

/// Make `frame`, one of [`take_from`]'s, a page of the running task's charge as
/// [`super::allocate_user_frame`] makes one, what it holds left as it is. Whether it was.
pub fn adopt(frame: Frame) -> bool {
    let owner = crate::object::quota::charge_target();
    if crate::object::quota::charge_frame(owner).is_err() {
        return false;
    }
    // Elsewhere no partition's job has a reservation to count it in.
    #[cfg(ferrix_kernel_memory = "retyped")]
    let entry = super::reservation_for(owner);
    let adopted = super::with_frames(|frames| {
        let adopted = frames.adopt(frame) && frames.set_owner(frame, owner).is_ok();
        #[cfg(ferrix_kernel_memory = "retyped")]
        if adopted && entry != super::reservation::NONE {
            super::reservation::adopted::adopted(entry, frame);
        }
        adopted
    }) == Some(true);
    if !adopted {
        crate::object::quota::uncharge_frame(owner);
    }
    adopted
}
