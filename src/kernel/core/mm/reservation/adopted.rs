//! Counting a frame that was never free (L.object.427), under `kernel_memory=retyped`.

use core::sync::atomic::Ordering;

use super::{Entry, Frame, adjust, slot, tag_of};

/// Count `frame`, which was never free, as held by `entry`'s jobs: tagged and drawn, and the
/// entry larger by it, so that the promise stays what it was and nobody's room is taken. As it
/// is freed it is the entry's, as any other drawn (`L.mm.80`). Under the frame allocator's lock.
pub(in crate::mm) fn adopted(entry: Entry, frame: Frame) {
    let Some(slot) = slot(entry) else {
        return;
    };
    if let Some(tag) = tag_of(frame) {
        tag.store(entry, Ordering::Release);
    }
    adjust(slot, |slot| {
        let _ = slot.size.fetch_add(1, Ordering::Relaxed);
        let _ = slot.drawn.fetch_add(1, Ordering::Relaxed);
    });
}
