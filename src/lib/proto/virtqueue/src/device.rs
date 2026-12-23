//! The device side of a split virtqueue.
//!
//! In a file of its own because no kernel names it: the tests of the driver's
//! side step it, and the libraries of the drivers in ring 3 test against it.

use core::fmt;

use crate::{
    AVAIL_F_NO_INTERRUPT, DESC_FLAGS, DESC_LEN, DESC_NEXT, Descriptor, Layout, QueueError,
    QueueMemory, USED_F_NO_NOTIFY,
};

/// The device side of a split virtqueue.
///
/// Consumes the available ring and writes the used ring. In Ferrix this is the
/// kernel end of a ring shared with a userspace driver, so it treats the
/// available ring exactly as sceptically as [`SplitQueue`](crate::SplitQueue) treats the used
/// ring: every index range-checked, every chain walk bounded.
pub struct SplitQueueDevice<M> {
    /// Where the three areas are.
    layout: Layout,
    /// The shared memory itself.
    memory: M,
    /// Available entries consumed so far, wrapping at 65536.
    last_avail_idx: u16,
    /// Shadow of `used.idx`: completions published, wrapping at 65536.
    used_idx: u16,
}

impl<M> fmt::Debug for SplitQueueDevice<M> {
    /// Does not print the memory, for the reason [`SplitQueue`](crate::SplitQueue) does not.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SplitQueueDevice")
            .field("queue_size", &self.layout.queue_size)
            .field("last_avail_idx", &self.last_avail_idx)
            .field("used_idx", &self.used_idx)
            .finish_non_exhaustive()
    }
}

impl<M: QueueMemory> SplitQueueDevice<M> {
    /// Attach to a queue that has just been reset.
    ///
    /// Both indices start at zero because that is where the driver's start;
    /// this is not a way to attach to a queue that is already running.
    pub const fn new(layout: Layout, memory: M) -> Self {
        Self {
            layout,
            memory,
            last_avail_idx: 0,
            used_idx: 0,
        }
    }

    /// The layout this queue was built with.
    #[must_use]
    pub const fn layout(&self) -> &Layout {
        &self.layout
    }

    /// The shared memory, for a caller that needs to inspect it.
    #[must_use]
    pub const fn memory(&self) -> &M {
        &self.memory
    }

    /// Take the memory back.
    pub fn into_memory(self) -> M {
        self.memory
    }

    /// Completions published so far, wrapping at 65536. This is `used.idx`.
    #[must_use]
    pub const fn used_index(&self) -> u16 {
        self.used_idx
    }

    /// Whether the driver has published a chain the device has not taken.
    #[must_use]
    pub fn has_available(&self) -> bool {
        self.memory.read_u16(self.layout.available_idx()) != self.last_avail_idx
    }

    /// Take the head index of the next chain the driver published.
    ///
    /// # Ordering
    ///
    /// `avail.idx` is read, then [`QueueMemory::barrier`] runs, then the ring
    /// entry is read — the mirror of what the driver does on the used ring, and
    /// necessary for the same reason.
    ///
    /// # Errors
    ///
    /// [`QueueError::AvailableIndexJumped`] if `avail.idx` moved impossibly,
    /// and [`QueueError::DescriptorOutOfRange`] if the entry names a descriptor
    /// this queue does not have.
    pub fn next_chain(&mut self) -> Result<Option<u16>, QueueError> {
        let avail_idx = self.memory.read_u16(self.layout.available_idx());
        if avail_idx == self.last_avail_idx {
            return Ok(None);
        }
        if avail_idx.wrapping_sub(self.last_avail_idx) > self.layout.queue_size {
            return Err(QueueError::AvailableIndexJumped);
        }

        self.memory.barrier();

        let slot = self.last_avail_idx % self.layout.queue_size;
        let head = self.memory.read_u16(self.layout.available_entry(slot));
        if head >= self.layout.queue_size {
            return Err(QueueError::DescriptorOutOfRange);
        }

        self.last_avail_idx = self.last_avail_idx.wrapping_add(1);
        Ok(Some(head))
    }

    /// Read the chain starting at `head` into `out`, returning its length.
    ///
    /// # Errors
    ///
    /// [`QueueError::DescriptorOutOfRange`] for an index outside the queue,
    /// [`QueueError::ChainCycle`] if the links loop, and
    /// [`QueueError::OutputTooSmall`] if `out` cannot hold the whole chain.
    pub fn read_chain(&self, head: u16, out: &mut [Descriptor]) -> Result<usize, QueueError> {
        let size = self.layout.queue_size;
        let mut index = head;
        let mut count: usize = 0;
        loop {
            if index >= size {
                return Err(QueueError::DescriptorOutOfRange);
            }
            let descriptor = self.read_descriptor(index);
            let Some(slot) = out.get_mut(count) else {
                return Err(QueueError::OutputTooSmall);
            };
            *slot = descriptor;
            count += 1;
            if !descriptor.has_next() {
                return Ok(count);
            }
            if count >= size as usize {
                return Err(QueueError::ChainCycle);
            }
            index = descriptor.next;
        }
    }

    /// Report a chain finished, having written `written` bytes into it.
    ///
    /// # Ordering
    ///
    /// The used entry is written, then [`QueueMemory::barrier`] runs, then
    /// `used.idx` is updated, so the driver cannot see an index pointing at a
    /// half-written entry.
    ///
    /// # Errors
    ///
    /// [`QueueError::DescriptorOutOfRange`] if `head` is not a descriptor of
    /// this queue.
    pub fn complete(&mut self, head: u16, written: u32) -> Result<(), QueueError> {
        if head >= self.layout.queue_size {
            return Err(QueueError::DescriptorOutOfRange);
        }

        let slot = self.used_idx % self.layout.queue_size;
        let entry = self.layout.used_entry(slot);
        self.memory.write_u32(entry, u32::from(head));
        self.memory.write_u32(entry + 4, written);

        self.memory.barrier();

        self.used_idx = self.used_idx.wrapping_add(1);
        self.memory.write_u16(self.layout.used_idx(), self.used_idx);
        Ok(())
    }

    /// Tell the driver it need not notify on publish, or withdraw that.
    pub fn set_notifications_suppressed(&mut self, suppressed: bool) {
        let flags = if suppressed { USED_F_NO_NOTIFY } else { 0 };
        self.memory.write_u16(self.layout.used_flags(), flags);
    }

    /// Whether the device has asked not to be notified.
    #[must_use]
    pub fn notifications_suppressed(&self) -> bool {
        self.memory.read_u16(self.layout.used_flags()) & USED_F_NO_NOTIFY != 0
    }

    /// Whether the driver wants an interrupt when a chain completes.
    ///
    /// [`QueueMemory::barrier`] runs first, between the `used.idx` store of
    /// [`SplitQueueDevice::complete`] and this load, for the reason
    /// [`device_wants_notification`](crate::SplitQueue::device_wants_notification) gives from the
    /// other side.
    #[must_use]
    pub fn driver_wants_interrupt(&self) -> bool {
        self.memory.barrier();
        self.memory.read_u16(self.layout.available_flags()) & AVAIL_F_NO_INTERRUPT == 0
    }

    /// Set `avail_event`: with `VIRTIO_F_EVENT_IDX` negotiated, the driver
    /// notifies only once `avail.idx` reaches this value.
    pub fn set_avail_event(&mut self, value: u16) {
        self.memory.write_u16(self.layout.avail_event(), value);
    }

    /// Read `used_event`, the index at which the driver wants interrupting.
    #[must_use]
    pub fn used_event(&self) -> u16 {
        self.memory.read_u16(self.layout.used_event())
    }

    /// Read descriptor `index`, which the caller has range-checked.
    fn read_descriptor(&self, index: u16) -> Descriptor {
        let offset = self.layout.descriptor(index);
        Descriptor {
            address: self.memory.read_u64(offset),
            len: self.memory.read_u32(offset + DESC_LEN),
            flags: self.memory.read_u16(offset + DESC_FLAGS),
            next: self.memory.read_u16(offset + DESC_NEXT),
        }
    }
}
