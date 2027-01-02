//! The receive slots a partition's or a unit's side of its ring has given `netd` to fill,
//! until there is a frame for each (F-171).
//!
//! The other side says which, and the ring ties what it gives to nothing it was given back:
//! it can give the same slots for ever. So what is kept is bounded here, by the ring's own
//! number of entries, which is all that a side that keeps to the ring can have outstanding.

/// The most entries a ring has (`ferrix-netring`'s `MAX_ENTRIES`).
pub const MOST: usize = 256;

/// The slots given and not yet filled.
#[derive(Debug)]
pub struct Slots {
    slots: [u32; MOST],
    held: usize,
    entries: u32,
}

impl Slots {
    /// None yet, of a ring of `entries`.
    #[must_use]
    pub const fn new(entries: u32) -> Slots {
        Slots {
            slots: [0; MOST],
            held: 0,
            entries,
        }
    }

    /// `slot` is given. Whether it was kept: not one the ring does not have, nor any more
    /// than the ring has.
    pub fn give(&mut self, slot: u32) -> bool {
        if slot >= self.entries || self.held >= self.entries as usize {
            return false;
        }
        let Some(place) = self.slots.get_mut(self.held) else {
            return false;
        };
        *place = slot;
        self.held += 1;
        true
    }

    /// One to fill, the last given first.
    pub fn take(&mut self) -> Option<u32> {
        let last = self.held.checked_sub(1)?;
        let slot = self.slots.get(last).copied()?;
        self.held = last;
        Some(slot)
    }
}

#[cfg(test)]
mod tests {
    use super::{MOST, Slots};

    /// F-171: a side that gives the same slot for ever has `netd` keep a ring's worth.
    #[test]
    fn slots_given_for_ever_are_kept_to_the_rings_number() {
        for entries in [1, 64, 256] {
            let mut slots = Slots::new(entries);
            let kept = (0..100_000).filter(|_| slots.give(0)).count();
            assert_eq!(kept, entries as usize);
            let back = core::iter::from_fn(|| slots.take()).count();
            assert_eq!(back, entries as usize);
            assert!(slots.give(0), "room again once they are filled");
        }
        let mut wide = Slots::new(u32::MAX);
        assert_eq!((0..1000).filter(|&slot| wide.give(slot)).count(), MOST);
    }

    #[test]
    fn a_ring_gives_back_what_it_was_given_and_no_slot_it_has_not() {
        let mut slots = Slots::new(4);
        assert!((0..4).all(|slot| slots.give(slot)));
        assert!(!slots.give(0), "full");
        assert_eq!(slots.take(), Some(3));
        assert!(!slots.give(4), "past the ring");
        assert!(slots.give(1));
        let mut all = [0; 4];
        for (at, slot) in core::iter::from_fn(|| slots.take()).enumerate() {
            all[at] = slot;
        }
        all.sort_unstable();
        assert_eq!(all, [0, 1, 1, 2]);
        assert_eq!(slots.take(), None);
    }
}
