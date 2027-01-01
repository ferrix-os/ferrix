//! The initramfs handed on as it lies: its pages from one offset on taken from its readers,
//! for the archive linuxd is given ([`crate::linuxd_archive`], L.object.427).

use ferrix_bootinfo::PAGE_SIZE;
use ferrix_frame::Frame;

/// The span the initramfs had before its pages were taken.
static WHOLE: ferrix_sync::Once<(u64, u64)> = ferrix_sync::Once::new();

/// [`WHOLE`], for the check that nothing of an initramfs handed on is kept back.
// CHECKS-ONLY: mm::seal_check
pub(crate) fn whole() -> Option<(u64, u64)> {
    WHOLE.get().copied()
}

/// The frames the initramfs fills whole from its byte `at` on; `None` where there is no
/// archive, `at` is not inside it or begins no page, or the allocator does not describe every
/// one of them.
pub fn pages(at: usize) -> Option<core::ops::Range<Frame>> {
    let (base, len) = super::initrd_span()?;
    let pages = pages_from((base, len), at as u64)?;
    let described = super::initrd_frames(
        pages.start * PAGE_SIZE,
        (pages.end - pages.start) * PAGE_SIZE,
    );
    (described == pages).then_some(pages)
}

/// Take the initramfs from its byte `at` on out of every reader's reach, and answer its
/// [`pages`] there: still nobody's, for [`adopt`]. What is before `at` stays.
///
/// `None`, with nothing taken, where [`pages`] is, or the caller may not block, as
/// [`super::give_back_initrd`]'s.
pub fn take_from(at: usize) -> Option<core::ops::Range<Frame>> {
    if crate::sched::started() && !crate::sched::may_block() {
        return None;
    }
    let pages = pages(at)?;
    let mut held = super::INITRD.get()?.lock();
    let whole = (*held)?;
    let _ = WHOLE.call_once(|| (whole.base, whole.len as u64));
    // Out of every reader's reach under the lock they hold, before a page goes (`L.mm.100`).
    *held = (at > 0).then_some(super::Initrd {
        base: whole.base,
        len: at,
    });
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
    let entry = super::reservation_for(owner);
    let adopted = super::with_frames(|frames| {
        let adopted = frames.adopt(frame) && frames.set_owner(frame, owner).is_ok();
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
