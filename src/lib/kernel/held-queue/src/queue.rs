//! One queue of a device: chains in, completions out.

use ferrix_virtqueue::{Buffer, Layout, QueueError, QueueMemory, SplitQueue};

use crate::slots::{Outside, SlotId, Slots};

/// A queue as the kernel has it: at most 128 entries. The proof is of the
/// same code with fewer.
pub type DeviceQueue<M> = Queue<M, 128>;

/// [`Segment::flags`]: the device writes this buffer.
pub const DEVICE_WRITES: u32 = 1;

/// One buffer of a chain, as the driver asks for it: four words.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Segment {
    /// The pin it is in, as [`Slots::pin`] named it.
    pub slot: u32,
    /// Bytes into the pin.
    pub offset: u32,
    /// Bytes long; it may not cross the end of a page.
    pub len: u32,
    /// [`DEVICE_WRITES`] or nothing.
    pub flags: u32,
}

/// Why a chain was refused.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refusal {
    /// No buffers, or more than the queue has entries.
    Length,
    /// Flags with no meaning.
    Flags,
    /// A buffer the device reads after one it writes.
    Order,
    /// A buffer that is not the driver's to give.
    Outside(Outside),
    /// The queue has no room until the device finishes something.
    Busy,
}

/// The queue says what no working device says. The device is to be reset.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fault {
    /// The ring is inconsistent.
    Queue(QueueError),
    /// It finished a chain that is not in flight.
    NotInFlight(u16),
    /// There is no ring: the queue is not started.
    Stopped,
}

/// What [`Queue::submit`] ends in when no chain was handed over.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SubmitError {
    /// The driver's doing: nothing was written.
    Refused(Refusal),
    /// The device's.
    Fault(Fault),
}

/// A chain the device has finished.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Done {
    /// What the driver called it.
    pub token: u64,
    /// Bytes the device says it wrote, at most what it was given to write.
    pub written: u32,
}

/// A chain in the device.
#[derive(Clone, Copy, Debug)]
struct InFlight {
    /// What the driver called it.
    token: u64,
    /// Bytes the device may write into it.
    writable: u32,
}

/// Turn `chain` into the buffers it stands for, in `out`; the bytes the
/// device may write.
///
/// # Errors
///
/// The first [`Refusal`]. What is in `out` then means nothing.
pub(crate) fn check<const SLOTS: usize, const PAGES: usize>(
    slots: &Slots<SLOTS, PAGES>,
    chain: &[Segment],
    out: &mut [Buffer],
) -> Result<u32, Refusal> {
    if chain.is_empty() || chain.len() > out.len() {
        return Err(Refusal::Length);
    }
    let mut writable = 0_u32;
    let mut writing = false;
    for (segment, buffer) in chain.iter().zip(out.iter_mut()) {
        if segment.flags & !DEVICE_WRITES != 0 {
            return Err(Refusal::Flags);
        }
        let writes = segment.flags == DEVICE_WRITES;
        if writing && !writes {
            return Err(Refusal::Order);
        }
        writing = writes;
        let address = slots
            .resolve(SlotId(segment.slot), segment.offset, segment.len, writes)
            .map_err(Refusal::Outside)?;
        *buffer = Buffer {
            address,
            len: segment.len,
            device_writable: writes,
        };
        if writes {
            // At most a page each and at most a queue's entries of them.
            writable = writable.saturating_add(segment.len);
        }
    }
    Ok(writable)
}

/// One queue the kernel holds, of at most `ENTRIES` entries. Its memory is
/// the kernel's: no driver maps it or learns where it is.
///
/// Its tables are kilobytes, too many for a kernel's stack, so it is made
/// once, [`Queue::STOPPED`], where it stays, and started and stopped there.
///
/// After any [`Fault`], one from [`Queue::submit`] included, the device may
/// hold a chain nobody has a record of: it is to be reset.
#[derive(Debug)]
pub struct Queue<M, const ENTRIES: usize> {
    /// The ring, while it is started.
    ring: Option<SplitQueue<M>>,
    /// Chains in the device, by the head they have there.
    in_flight: [Option<InFlight>; ENTRIES],
    /// The chain being checked. Here and not on the stack, for its size.
    buffers: [Buffer; ENTRIES],
}

impl<M, const ENTRIES: usize> Queue<M, ENTRIES> {
    /// A queue with no ring.
    pub const STOPPED: Self = Queue {
        ring: None,
        in_flight: [None; ENTRIES],
        buffers: [Buffer::readable(0, 0); ENTRIES],
    };
}

impl<M: QueueMemory, const ENTRIES: usize> Queue<M, ENTRIES> {
    /// The most entries it can have.
    pub const MOST: u16 = {
        assert!(ENTRIES <= 1 << 15, "a queue's size is a `u16`");
        ENTRIES as u16
    };

    /// Start with an empty ring in `memory`, laid out as `layout` has it.
    ///
    /// # Errors
    ///
    /// [`QueueError::BadQueueSize`] past `ENTRIES`, or if it is started.
    pub fn start(&mut self, layout: Layout, memory: M) -> Result<(), QueueError> {
        if usize::from(layout.queue_size) > ENTRIES || self.ring.is_some() {
            return Err(QueueError::BadQueueSize);
        }
        self.in_flight.fill(None);
        self.ring = Some(SplitQueue::new(layout, memory));
        Ok(())
    }

    /// Hand the device `chain`, a private copy of what the driver asked for,
    /// under the driver's name `token`. The doorbell is owed when
    /// [`Queue::wants_doorbell`].
    ///
    /// The work is bounded by the queue's size.
    ///
    /// # Errors
    ///
    /// [`SubmitError`].
    pub fn submit<const SLOTS: usize, const PAGES: usize>(
        &mut self,
        slots: &Slots<SLOTS, PAGES>,
        chain: &[Segment],
        token: u64,
    ) -> Result<(), SubmitError> {
        let ring = self
            .ring
            .as_mut()
            .ok_or(SubmitError::Fault(Fault::Stopped))?;
        let size = usize::from(ring.layout().queue_size);
        let out = self.buffers.get_mut(..size).unwrap_or_default();
        let writable = check(slots, chain, out).map_err(SubmitError::Refused)?;
        if chain.len() > usize::from(ring.free_descriptors()) {
            return Err(SubmitError::Refused(Refusal::Busy));
        }
        let buffers = self.buffers.get(..chain.len()).unwrap_or_default();
        let head = ring
            .add_chain(buffers)
            .map_err(|error| SubmitError::Fault(Fault::Queue(error)))?;
        match self.in_flight.get_mut(usize::from(head)) {
            Some(slot @ None) => {
                *slot = Some(InFlight { token, writable });
                Ok(())
            }
            // The device wrote over the table of free entries.
            _ => Err(SubmitError::Fault(Fault::NotInFlight(head))),
        }
    }

    /// The next chain the device has finished, if any.
    ///
    /// # Errors
    ///
    /// [`Fault`] for what no working device says.
    pub fn finished(&mut self) -> Result<Option<Done>, Fault> {
        let ring = self.ring.as_mut().ok_or(Fault::Stopped)?;
        let Some(used) = ring.take_used().map_err(Fault::Queue)? else {
            return Ok(None);
        };
        let chain = self
            .in_flight
            .get_mut(usize::from(used.head))
            .and_then(Option::take)
            .ok_or(Fault::NotInFlight(used.head))?;
        Ok(Some(Done {
            token: chain.token,
            written: used.written.min(chain.writable),
        }))
    }

    /// The ring as it stands, for a test or a proof to look at.
    #[must_use]
    pub const fn ring(&self) -> Option<&SplitQueue<M>> {
        self.ring.as_ref()
    }

    /// Whether the device wants its doorbell rung.
    #[must_use]
    pub fn wants_doorbell(&self) -> bool {
        self.ring
            .as_ref()
            .is_some_and(SplitQueue::device_wants_notification)
    }

    /// Stop: the ring's memory, which the device must no longer reach.
    pub fn stop(&mut self) -> Option<M> {
        self.ring.take().map(SplitQueue::into_memory)
    }
}
