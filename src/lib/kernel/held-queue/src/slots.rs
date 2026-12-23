//! The pages a device may reach, by the names its driver has for them.

use ferrix_sync::nospec;

/// Bytes in a page.
pub const PAGE: u32 = 4096;

/// The pins of one device as the kernel has them: 8, of 256 pages in all.
/// The proof is of the same code with other sizes.
pub type DeviceSlots = Slots<8, 256>;

/// Bits of a [`SlotId`] that say which slot; the rest are the epoch.
const INDEX_BITS: u32 = 8;
/// The last epoch: past it a device takes no more pins, so that no stale
/// name is ever good again.
const LAST_EPOCH: u32 = (1 << (32 - INDEX_BITS)) - 1;

/// A driver's name for a pin: which slot, and the epoch it was made in. It
/// says nothing about where the memory is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SlotId(pub u32);

/// Why a pin was not made.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PinError {
    /// No pages, or more slots or pages than there is room for.
    Full,
    /// An address is not a page's, or has no page after it.
    BadPage,
    /// The device was reset too often to tell a stale name from a good one.
    Exhausted,
}

/// A range that is not in a live pin, or not to be written.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outside {
    /// No live pin has the name.
    Slot,
    /// Empty, past the pin's end, or across the end of a page: the next
    /// page of a pin may be anywhere in memory.
    Range,
    /// The device would write a pin it may only read.
    ReadOnly,
}

/// One pin.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Slot {
    /// Its first page in [`Slots::pages`].
    pub(crate) first: usize,
    /// Its pages.
    pub(crate) count: usize,
    /// Whether the device may write it.
    pub(crate) writable: bool,
}

/// The pins of one device: at most `SLOTS`, of at most `PAGES` pages in all.
///
/// They only grow until the device is reset: the device may still use a
/// buffer it has said it is done with, so no pin ends before the device
/// does. [`Slots::release`] ends them all.
#[derive(Debug)]
pub struct Slots<const SLOTS: usize, const PAGES: usize> {
    /// Counts resets, from 1.
    pub(crate) epoch: u32,
    /// The pins.
    pub(crate) slots: [Slot; SLOTS],
    /// Pins in use.
    pub(crate) slot_count: usize,
    /// Every pinned page's physical address.
    pub(crate) pages: [u64; PAGES],
    /// Pages in use.
    pub(crate) page_count: usize,
}

impl<const SLOTS: usize, const PAGES: usize> Default for Slots<SLOTS, PAGES> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const SLOTS: usize, const PAGES: usize> Slots<SLOTS, PAGES> {
    /// No pins.
    #[must_use]
    pub const fn new() -> Self {
        const NONE: Slot = Slot {
            first: 0,
            count: 0,
            writable: false,
        };
        const { assert!(SLOTS <= 1 << INDEX_BITS, "a slot has a name") };
        Slots {
            epoch: 1,
            slots: [NONE; SLOTS],
            slot_count: 0,
            pages: [0; PAGES],
            page_count: 0,
        }
    }

    /// Add a pin of the pages at the physical addresses `pages`, which the
    /// device may write if `writable`. The caller keeps the frames until
    /// after [`Slots::release`].
    ///
    /// # Errors
    ///
    /// [`PinError`], with nothing added.
    pub fn pin(
        &mut self,
        pages: impl IntoIterator<Item = u64>,
        writable: bool,
    ) -> Result<SlotId, PinError> {
        if self.epoch > LAST_EPOCH {
            return Err(PinError::Exhausted);
        }
        let index = self.slot_count;
        let slot = self.slots.get_mut(index).ok_or(PinError::Full)?;
        let first = self.page_count;
        let mut end = first;
        for page in pages {
            if !page.is_multiple_of(u64::from(PAGE)) || page > u64::MAX - u64::from(PAGE) {
                return Err(PinError::BadPage);
            }
            // Past `page_count`, so in no pin until that moves below.
            *self.pages.get_mut(end).ok_or(PinError::Full)? = page;
            end += 1;
        }
        if end == first {
            return Err(PinError::Full);
        }
        *slot = Slot {
            first,
            count: end - first,
            writable,
        };
        self.slot_count = index + 1;
        self.page_count = end;
        // Below `SLOTS`, so in the index's bits.
        Ok(SlotId(self.epoch << INDEX_BITS | index as u32))
    }

    /// The physical address of the `len` bytes at `offset` into the pin
    /// `id`, which the device will write if `writes`.
    ///
    /// # Errors
    ///
    /// [`Outside`] unless every byte is in one page of that live pin and the
    /// device may do so.
    pub fn resolve(&self, id: SlotId, offset: u32, len: u32, writes: bool) -> Result<u64, Outside> {
        if id.0 >> INDEX_BITS != self.epoch {
            return Err(Outside::Slot);
        }
        let index = (id.0 & ((1 << INDEX_BITS) - 1)) as usize;
        let index = nospec::bounded(index, self.slot_count).ok_or(Outside::Slot)?;
        let slot = self.slots.get(index).ok_or(Outside::Slot)?;
        if writes && !slot.writable {
            return Err(Outside::ReadOnly);
        }
        let page = nospec::bounded((offset / PAGE) as usize, slot.count).ok_or(Outside::Range)?;
        let within = offset % PAGE;
        if len == 0 || len > PAGE - within {
            return Err(Outside::Range);
        }
        let physical = self.pages.get(slot.first + page).ok_or(Outside::Range)?;
        Ok(physical + u64::from(within))
    }

    /// Forget every pin: no name given out so far is good again.
    ///
    /// Only for a device that has been reset and has been seen to be, and
    /// whose queues are gone. Only after this may the frames be freed.
    pub fn release(&mut self) {
        self.slot_count = 0;
        self.page_count = 0;
        // Stays past the last once there.
        self.epoch = (self.epoch + 1).min(LAST_EPOCH + 1);
    }
}
