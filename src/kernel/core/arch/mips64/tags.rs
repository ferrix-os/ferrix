//! Which of the translation buffer's 255 user tags a space's root has, so that
//! a switch need not empty the buffer.
//!
//! A tag is given out once and not again until all have been used, when the
//! buffer is emptied and they start over. A root keeps its tag while it is
//! among the last few installed and no shootdown of its space has begun since:
//! a shootdown while the space was away did not reach its tag, so the space
//! then gets a new one, under which nothing is held. Tag 0 is no program's.

use core::cell::UnsafeCell;

use super::cpu;

/// Roots remembered.
const REMEMBERED: usize = 8;
/// The highest tag `EntryHi` holds.
const LAST: u64 = 255;

/// A root and the tag it has.
#[derive(Clone, Copy)]
struct Given {
    root: u64,
    space: u64,
    begun: u64,
    tag: u64,
}

/// Nobody's.
const NONE: Given = Given {
    root: 0,
    space: 0,
    begun: 0,
    tag: 0,
};

struct Tags {
    given: [Given; REMEMBERED],
    /// The entry to replace next.
    victim: usize,
    /// The last tag given out.
    last: u64,
}

struct Shared(UnsafeCell<Tags>);

// SAFETY: (SHARED) there is one processor, and `for_space` masks interrupts.
unsafe impl Sync for Shared {}

static TAGS: Shared = Shared(UnsafeCell::new(Tags {
    given: [NONE; REMEMBERED],
    victim: 0,
    last: 0,
}));

/// The tag for `root` of `space`, of which `begun` shootdowns have begun.
pub(super) fn for_space(root: u64, space: u64, begun: u64) -> u64 {
    let status = cpu::disable_interrupts();
    // SAFETY: (SHARED) interrupts are masked on the one processor.
    let tags = unsafe { &mut *TAGS.0.get() };
    let known = tags
        .given
        .iter_mut()
        .find(|given| given.tag != 0 && given.root == root && given.space == space);
    let tag = match known {
        Some(given) if given.begun == begun => given.tag,
        known => {
            let known = known.is_some();
            tags.renew(root, space, begun, known)
        }
    };
    cpu::restore_interrupts(status);
    tag
}

impl Tags {
    /// Give `root` a tag nothing is held under.
    fn renew(&mut self, root: u64, space: u64, begun: u64, known: bool) -> u64 {
        if self.last == LAST {
            cpu::flush_tlb();
            self.given = [NONE; REMEMBERED];
            self.last = 0;
        }
        self.last += 1;
        let given = Given {
            root,
            space,
            begun,
            tag: self.last,
        };
        let same = |entry: &&mut Given| entry.root == root && entry.space == space;
        if known && let Some(slot) = self.given.iter_mut().find(same) {
            *slot = given;
            return given.tag;
        }
        if let Some(slot) = self.given.get_mut(self.victim) {
            *slot = given;
        }
        self.victim = (self.victim + 1) % REMEMBERED;
        given.tag
    }
}
