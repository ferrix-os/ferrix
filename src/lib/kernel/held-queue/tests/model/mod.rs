//! A flat model of a driver, its pins and its device, driven by bytes.
//!
//! The tests feed it seeded bytes and the `held_queue` fuzz target feeds it
//! the fuzzer's. It keeps its own list of what is pinned and decides for
//! itself whether a chain is good, by going over the pins, so that it shares
//! no arithmetic with the crate. After every step it reads the whole ring as
//! the device would:
//!
//! 1. every descriptor in it lies in one page the driver has pinned now, and
//!    lets the device write only where the pin does;
//! 2. a chain is taken exactly when the model says so, and one refused
//!    changes nothing in the ring;
//! 3. every chain taken is finished once, by its own token, and never with
//!    more bytes than the device was given to write;
//! 4. a device that says nonsense is a fault or nothing, never a panic.

#![allow(
    clippy::missing_docs_in_private_items,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    reason = "test code"
)]

use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;

use ferrix_held_queue::queue::{DEVICE_WRITES, DeviceQueue, Fault, Segment, SubmitError};
use ferrix_held_queue::slots::DeviceSlots;
use ferrix_virtqueue::{Layout, QueueError, QueueMemory, SplitQueueDevice};

const PAGE: u64 = 4096;

/// A rule broken.
#[derive(Debug)]
#[allow(dead_code, reason = "read through Debug")]
pub(crate) struct Violation(pub(crate) String);

/// How often each thing happened, so that a test can tell it was reached.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Reached {
    pub(crate) taken: u32,
    pub(crate) refused: u32,
    pub(crate) finished: u32,
    pub(crate) faults: u32,
    pub(crate) resets: u32,
    pub(crate) scribbles: u32,
    pub(crate) forged: u32,
    pub(crate) longest: usize,
}

/// Ring memory both sides hold.
#[derive(Clone)]
struct Shared(Rc<RefCell<Vec<u8>>>);

#[allow(unsafe_code, reason = "the trait is unsafe to implement")]
// SAFETY: a vector of the layout's size, whose two sides run one after the
// other.
unsafe impl QueueMemory for Shared {
    fn read_u8(&self, offset: usize) -> u8 {
        self.0.borrow()[offset]
    }
    fn write_u8(&mut self, offset: usize, value: u8) {
        self.0.borrow_mut()[offset] = value;
    }
    fn read_u16(&self, offset: usize) -> u16 {
        u16::from_le_bytes([self.read_u8(offset), self.read_u8(offset + 1)])
    }
    fn write_u16(&mut self, offset: usize, value: u16) {
        let [low, high] = value.to_le_bytes();
        self.write_u8(offset, low);
        self.write_u8(offset + 1, high);
    }
    fn barrier(&self) {}
}

/// Bytes, then zeroes.
struct Input<'a>(&'a [u8]);

impl Input<'_> {
    fn byte(&mut self) -> u8 {
        let Some((first, rest)) = self.0.split_first() else {
            return 0;
        };
        self.0 = rest;
        *first
    }
    fn word(&mut self) -> u32 {
        u32::from_le_bytes([self.byte(), self.byte(), self.byte(), self.byte()])
    }
}

struct Pin {
    id: u32,
    pages: Vec<u64>,
    writable: bool,
}

struct World {
    layout: Layout,
    memory: Shared,
    slots: DeviceSlots,
    queue: DeviceQueue<Shared>,
    device: SplitQueueDevice<Shared>,
    pins: Vec<Pin>,
    /// Names from before the last reset.
    stale: Vec<u32>,
    /// Bytes the device may write, by token.
    in_flight: BTreeMap<u64, u32>,
    /// What the device has taken: head, and what it will say it wrote.
    taken: VecDeque<u16>,
    next_token: u64,
    next_page: u64,
    reached: Reached,
}

/// Run the operations in `data`.
///
/// # Errors
///
/// The first [`Violation`].
pub(crate) fn run(data: &[u8]) -> Result<Reached, Violation> {
    let mut input = Input(data);
    let layout = Layout::for_size(1 << (input.byte() % 8))
        .map_err(|error| Violation(format!("a power of two up to 128: {error:?}")))?;
    let memory = Shared(Rc::new(RefCell::new(vec![0; layout.total_size])));
    let mut queue = DeviceQueue::STOPPED;
    queue
        .start(layout, memory.clone())
        .map_err(|error| Violation(format!("a size a queue has: {error:?}")))?;
    let mut world = World {
        layout,
        slots: DeviceSlots::new(),
        queue,
        device: SplitQueueDevice::new(layout, memory.clone()),
        memory,
        pins: Vec::new(),
        stale: Vec::new(),
        in_flight: BTreeMap::new(),
        taken: VecDeque::new(),
        next_token: 0,
        next_page: 0x10_0000,
        reached: Reached::default(),
    };
    while !input.0.is_empty() {
        match input.byte() % 16 {
            0..=1 => world.pin(&mut input)?,
            2..=8 => world.submit(&mut input)?,
            9..=12 => world.device_works(&mut input)?,
            14 if input.byte() < 32 => world.reset(),
            15 if input.byte() < 32 => {
                // The last thing a broken device is asked.
                world.device_lies(&mut input)?;
                world.reset();
            }
            // One that writes over the table too, which may then say
            // anything: no panic and an end to every loop is all there is.
            13 if input.byte() < 8 => {
                world.device_scribbles(&mut input);
                world.reset();
            }
            // One that makes a single entry look like a chain it was given.
            13 if input.byte() < 128 => {
                world.device_forges(&mut input)?;
                world.reset();
            }
            _ => {}
        }
        world.look()?;
    }
    Ok(world.reached)
}

fn broken<T>(what: impl Into<String>) -> Result<T, Violation> {
    Err(Violation(what.into()))
}

impl World {
    fn pin(&mut self, input: &mut Input<'_>) -> Result<(), Violation> {
        let count = usize::from(input.byte() % 40);
        let writable = !input.byte().is_multiple_of(4);
        let skew = if input.byte() == 7 { 8 } else { 0 };
        let pages: Vec<u64> = (0..count as u64)
            .map(|index| self.next_page + index * 3 * PAGE + skew)
            .collect();
        self.next_page += count as u64 * 3 * PAGE;
        let held: usize = self.pins.iter().map(|pin| pin.pages.len()).sum();
        let good = count != 0 && self.pins.len() < 8 && held + count <= 256 && skew == 0;
        match self.slots.pin(pages.iter().copied(), writable) {
            Ok(id) if good && !self.stale.contains(&id.0) => {
                self.pins.push(Pin {
                    id: id.0,
                    pages,
                    writable,
                });
                Ok(())
            }
            Err(_) if !good => Ok(()),
            other => broken(format!("pin of {count}: {other:?}, good {good}")),
        }
    }

    fn segment(&self, input: &mut Input<'_>, writes: bool) -> Segment {
        let kind = input.byte();
        let mut segment = Segment {
            slot: input.word(),
            offset: input.word(),
            len: input.word(),
            flags: u32::from(writes) * DEVICE_WRITES,
        };
        // Mostly aimed at a pin, and mostly inside a page of it.
        if kind != 0 && !self.pins.is_empty() {
            let pin = &self.pins[segment.slot as usize % self.pins.len()];
            segment.slot = pin.id;
            segment.offset %= pin.pages.len() as u32 * PAGE as u32 + u32::from(kind == 1);
            let room = PAGE as u32 - segment.offset % PAGE as u32;
            segment.len = segment.len % room + u32::from(kind != 2);
        }
        match kind {
            3 => segment.flags = input.word(),
            4 if !self.stale.is_empty() => {
                segment.slot = self.stale[segment.len as usize % self.stale.len()];
            }
            5 => segment.len = segment.len.saturating_add(PAGE as u32),
            // Past the pin's end, where another's pages are in the table.
            6..=9 => {
                let held = self.pins.iter().find(|pin| pin.id == segment.slot);
                let end = held.map_or(0, |pin| pin.pages.len() as u32 * PAGE as u32);
                segment.offset = segment.offset % (4 * PAGE as u32) + end;
                segment.len = 1;
            }
            // A slot guessed from one that is live.
            10..=13 if !self.pins.is_empty() => {
                segment.slot = self.pins[0].id & !0xFF | u32::from(input.byte() % 16);
                segment.offset %= PAGE as u32;
                segment.len = 1;
            }
            14..=17 => segment.len = 0,
            // Out of its page by less than another page's length.
            18..=21 => {
                let within = segment.offset % PAGE as u32;
                if within != 0 {
                    segment.len = PAGE as u32 - within + 1 + segment.len % within;
                }
            }
            _ => {}
        }
        segment
    }

    /// Whether `segment` is one byte range the driver has, said by going
    /// over the pages rather than by the crate's arithmetic.
    fn allowed(&self, segment: &Segment) -> bool {
        let writes = segment.flags == 1;
        self.pins.iter().any(|pin| {
            pin.id == segment.slot
                && (pin.writable || !writes)
                && (0..pin.pages.len() as u64).any(|page| {
                    let start = u64::from(segment.offset);
                    let end = start + u64::from(segment.len);
                    end > start && start >= page * PAGE && end <= (page + 1) * PAGE
                })
        })
    }

    fn submit(&mut self, input: &mut Input<'_>) -> Result<(), Violation> {
        let size = usize::from(self.layout.queue_size);
        let count = match input.byte() {
            0 => 0,
            1 => size + 1,
            other => 1 + usize::from(other) % size.min(if other < 128 { 4 } else { size }),
        };
        let reads = usize::from(input.byte()) % (count + 1);
        let mut chain: Vec<Segment> = (0..count)
            .map(|index| self.segment(input, index >= reads))
            .collect();
        if input.byte() == 9 {
            chain.reverse();
        }
        let ordered = chain
            .windows(2)
            .all(|pair| pair[0].flags != 1 || pair[1].flags == 1);
        let good = count != 0
            && count
                <= self
                    .queue
                    .ring()
                    .map_or(0, |ring| usize::from(ring.free_descriptors()))
            && ordered
            && chain
                .iter()
                .all(|segment| segment.flags <= 1 && self.allowed(segment));

        let before = self.memory.0.borrow().clone();
        let token = self.next_token;
        match self.queue.submit(&self.slots, &chain, token) {
            Ok(()) if good => {
                self.next_token += 1;
                let writable = chain.iter().filter(|segment| segment.flags == 1);
                let _ = self
                    .in_flight
                    .insert(token, writable.map(|segment| segment.len).sum());
                self.reached.taken += 1;
                self.reached.longest = self.reached.longest.max(count);
                Ok(())
            }
            Err(SubmitError::Refused(_)) if !good => {
                self.reached.refused += 1;
                if before != *self.memory.0.borrow() {
                    return broken("a refused chain changed the ring");
                }
                Ok(())
            }
            other => broken(format!("{chain:?}: {other:?}, good {good}")),
        }
    }

    /// The device takes chains and finishes some, in an order of its own.
    fn device_works(&mut self, input: &mut Input<'_>) -> Result<(), Violation> {
        while let Some(head) = self
            .device
            .next_chain()
            .map_err(|error| Violation(format!("the device reads: {error:?}")))?
        {
            self.taken.push_back(head);
        }
        for _ in 0..input.byte() % 8 {
            let Some(which) = usize::from(input.byte()).checked_rem(self.taken.len()) else {
                break;
            };
            let Some(head) = self.taken.remove(which) else {
                break;
            };
            let written = input.word();
            self.device
                .complete(head, written)
                .map_err(|error| Violation(format!("the device finishes: {error:?}")))?;
            match self.queue.finished() {
                Ok(Some(done)) => {
                    let Some(writable) = self.in_flight.remove(&done.token) else {
                        return broken(format!("{done:?} is not in flight"));
                    };
                    if done.written != written.min(writable) {
                        return broken(format!("{done:?} of {writable}, device said {written}"));
                    }
                    self.reached.finished += 1;
                }
                other => return broken(format!("a finished chain: {other:?}")),
            }
        }
        match self.queue.finished() {
            Ok(None) => Ok(()),
            other => broken(format!("nothing finished: {other:?}")),
        }
    }

    /// The device writes over any of its used ring.
    fn device_lies(&mut self, input: &mut Input<'_>) -> Result<(), Violation> {
        let used = self.layout.used_ring;
        let len = self.layout.total_size - used;
        for _ in 0..1 + input.byte() % 16 {
            let at = used + input.word() as usize % len;
            self.memory.0.borrow_mut()[at] = input.byte();
        }
        for _ in 0..=self.layout.queue_size {
            match self.queue.finished() {
                Ok(Some(done)) => {
                    // It can finish early, but not twice and not another's.
                    let Some(writable) = self.in_flight.remove(&done.token) else {
                        return broken(format!("{done:?} is not in flight"));
                    };
                    if done.written > writable {
                        return broken(format!("{done:?} of {writable}"));
                    }
                }
                Ok(None) => break,
                Err(_) => {
                    self.reached.faults += 1;
                    break;
                }
            }
        }
        self.look()
    }

    /// The device writes over any of the ring, the driver's half included,
    /// and the driver goes on until the first fault.
    fn device_scribbles(&mut self, input: &mut Input<'_>) {
        let len = self.layout.total_size;
        for _ in 0..1 + input.byte() % 32 {
            let at = input.word() as usize % len;
            self.memory.0.borrow_mut()[at] = input.byte();
        }
        for _ in 0..8 {
            let chain = [self.segment(input, true)];
            if matches!(
                self.queue.submit(&self.slots, &chain, self.next_token),
                Err(SubmitError::Fault(_))
            ) || self.queue.finished().is_err()
            {
                self.reached.scribbles += 1;
                break;
            }
        }
    }

    /// The device makes an entry of the table, free or inside a chain, look
    /// like a chain of one, and says it finished that: every mark the ring
    /// reads is then as it should be, and what is left to refuse it is the
    /// driver's own list.
    fn device_forges(&mut self, input: &mut Input<'_>) -> Result<(), Violation> {
        let entry = u16::from(input.byte()) % self.layout.queue_size;
        let flags = self.layout.descriptor_table + usize::from(entry) * 16 + 12;
        {
            let mut memory = self.memory.0.borrow_mut();
            memory[flags..flags + 2].fill(0);
            memory[flags + 2..flags + 4].copy_from_slice(&entry.to_le_bytes());
        }
        let _ = self.device.complete(entry, input.word());
        match self.queue.finished() {
            Ok(Some(done)) if self.in_flight.remove(&done.token).is_none() => {
                broken(format!("{done:?} is not in flight, by entry {entry}"))
            }
            Ok(_) => Ok(()),
            Err(Fault::NotInFlight(_)) => {
                self.reached.forged += 1;
                Ok(())
            }
            Err(_) => Ok(()),
        }
    }

    fn reset(&mut self) {
        *self.memory.0.borrow_mut() = vec![0xA5; self.layout.total_size];
        self.slots.release();
        let _ = self.queue.stop();
        let _ = self.queue.start(self.layout, self.memory.clone());
        self.device = SplitQueueDevice::new(self.layout, self.memory.clone());
        self.stale.extend(self.pins.drain(..).map(|pin| pin.id));
        self.in_flight.clear();
        self.taken.clear();
        self.reached.resets += 1;
    }

    /// Every descriptor in the ring, as the device would follow it.
    fn look(&self) -> Result<(), Violation> {
        for index in 0..self.layout.queue_size {
            let Ok(found) = self
                .queue
                .ring()
                .map_or(Err(QueueError::DescriptorOutOfRange), |ring| {
                    ring.descriptor(index)
                })
            else {
                return broken("an entry of the table cannot be read");
            };
            if found.address == 0 && found.len == 0 {
                continue;
            }
            let inside = self.pins.iter().any(|pin| {
                (pin.writable || !found.is_device_writable())
                    && pin.pages.iter().any(|page| {
                        found.len != 0
                            && found.address >= *page
                            && found.address + u64::from(found.len) <= page + PAGE
                    })
            });
            if !inside {
                return broken(format!("the device can reach {found:x?}"));
            }
        }
        Ok(())
    }
}
