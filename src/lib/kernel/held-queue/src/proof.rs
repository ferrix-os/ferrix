//! The proof of this crate's property, for the Kani model checker:
//! `cargo kani -p ferrix-held-queue`. No other build reads this file.
//!
//! # What is proved, and its bound
//!
//! A harness covers every value of every input it names, not samples.
//!
//! * The pins, from **every** table that [`valid`] admits:
//!   [`pins_stay_valid`] shows that a table stays so, whatever is pinned, and
//!   that no older pin moves; [`resolved_is_inside_the_pin`] that what is
//!   resolved lies in one page of the pin named; [`nothing_survives_a_release`]
//!   that a stale name is refused. By induction these hold for every sequence
//!   of calls. Bounds: tables of 4 slots and 16 pages where a kernel's have 8
//!   and 256, for the prover's memory: the sizes are parameters
//!   of the one code. And 3 pages in one call of `pin`.
//! * A chain, from every such table: [`a_chain_is_checked`]. Bound: 3
//!   buffers, where a queue takes 128. The check's loop carries two values
//!   from one buffer to the next, `writing` and `writable`, and three buffers
//!   take it through every change of the first.
//! * What reaches the ring: [`the_ring_holds_only_what_was_checked`], one
//!   chain of up to 2 buffers in an empty ring of 2 entries; and
//!   [`a_lying_device_gets_no_more`], a chain of 1, then any bytes at all in
//!   the used ring, a completion, and a chain of 1 again.
//! * [`agreed_features_keep_the_format`]: every input.
//!
//! Not proved: that the kernel frees no frame before `release`, that it
//! calls this under one lock, and anything of the device. Longer chains, ring
//! wrap and longer sequences are the model's (`tests/model`), by fuzzing.

use core::cell::Cell;

use ferrix_virtqueue::{Buffer, Layout, QueueMemory};

use crate::features::agreed;
use crate::queue::{DEVICE_WRITES, Queue, Segment, check};
use crate::slots::{PAGE, Slot, SlotId};

/// Pins in a proved table.
const MAX_SLOTS: usize = 4;
/// Pages in a proved table.
const MAX_PAGES: usize = 16;
/// The proved table.
type Slots = crate::slots::Slots<MAX_SLOTS, MAX_PAGES>;

/// Buffers in a proved chain.
const CHAIN: usize = 3;

/// Whether `address` is a page's, with a page after it.
fn is_page(address: u64) -> bool {
    address % u64::from(PAGE) == 0 && address <= u64::MAX - u64::from(PAGE)
}

/// Whether `slots` is a table the crate's own calls can make: every pin in
/// use is some pages, all of them in use. That each of those is a page is
/// asked where one is looked at.
fn valid(slots: &Slots) -> bool {
    let mut good = slots.epoch >= 1
        && slots.epoch <= 1 << 24
        && slots.slot_count <= MAX_SLOTS
        && slots.page_count <= MAX_PAGES;
    let mut index = 0;
    while index < MAX_SLOTS {
        let slot = slots.slots[index];
        good &= index >= slots.slot_count
            || (slot.count >= 1
                && slot.first <= MAX_PAGES
                && slot.count <= MAX_PAGES
                && slot.first + slot.count <= slots.page_count);
        index += 1;
    }
    good
}

/// Any table [`valid`] admits.
fn any_slots() -> Slots {
    let mut slots = Slots::new();
    slots.epoch = kani::any();
    slots.slot_count = kani::any();
    slots.page_count = kani::any();
    slots.pages = kani::any();
    let mut index = 0;
    while index < MAX_SLOTS {
        slots.slots[index] = Slot {
            first: kani::any(),
            count: kani::any(),
            writable: kani::any(),
        };
        index += 1;
    }
    kani::assume(valid(&slots));
    slots
}

/// Any buffer a driver can ask for.
fn any_segment() -> Segment {
    Segment {
        slot: kani::any(),
        offset: kani::any(),
        len: kani::any(),
        flags: kani::any(),
    }
}

/// The property, for one buffer: `len` bytes at `address` are in one page of
/// the live pin `segment` names, and the device writes only a writable one.
fn permitted(slots: &Slots, segment: &Segment, address: u64, len: u32, writes: bool) -> bool {
    let index = (segment.slot & 0xFF) as usize;
    if segment.slot >> 8 != slots.epoch || index >= slots.slot_count {
        return false;
    }
    let slot = slots.slots[index];
    let page = (segment.offset / PAGE) as usize;
    if page >= slot.count {
        return false;
    }
    let base = slots.pages[slot.first + page];
    len != 0
        && address >= base
        && address - base == u64::from(segment.offset % PAGE)
        && address - base + u64::from(len) <= u64::from(PAGE)
        && (!writes || slot.writable)
}

/// Assume the page `segment` names, if it names one, is a page:
/// [`pins_stay_valid`] shows it of every page in use.
fn assume_page(slots: &Slots, segment: &Segment) {
    let index = (segment.slot & 0xFF) as usize;
    if index < slots.slot_count {
        let slot = slots.slots[index];
        let page = (segment.offset / PAGE) as usize;
        if page < slot.count {
            kani::assume(is_page(slots.pages[slot.first + page]));
        }
    }
}

#[kani::proof]
#[kani::unwind(6)]
fn pins_stay_valid() {
    let mut slots = any_slots();
    let page: usize = kani::any();
    let pin: usize = kani::any();
    kani::assume(page < slots.page_count && pin < MAX_SLOTS);
    kani::assume(is_page(slots.pages[page]));
    let (pages_before, pins_before) = (slots.page_count, slots.slot_count);
    let (address, slot) = (slots.pages[page], slots.slots[pin]);

    let given: [u64; CHAIN] = kani::any();
    let count: usize = kani::any();
    kani::assume(count <= CHAIN);
    let writable: bool = kani::any();
    let made = slots.pin(given.iter().copied().take(count), writable);

    assert!(valid(&slots));
    assert!(slots.pages[page] == address);
    if pin < pins_before {
        let now = slots.slots[pin];
        assert!(now.first == slot.first && now.count == slot.count);
        assert!(now.writable == slot.writable);
    }
    match made {
        Ok(id) => {
            let made = slots.slots[pins_before];
            assert!(id.0 == slots.epoch << 8 | pins_before as u32);
            assert!(made.first == pages_before && made.count == count);
            assert!(made.writable == writable);
            let which: usize = kani::any();
            kani::assume(which < count);
            assert!(slots.pages[made.first + which] == given[which]);
            assert!(is_page(given[which]));
        }
        Err(_) => {
            assert!(slots.page_count == pages_before && slots.slot_count == pins_before);
        }
    }
    kani::cover!(made.is_ok());
}

#[kani::proof]
#[kani::unwind(6)]
fn resolved_is_inside_the_pin() {
    let slots = any_slots();
    let asked = any_segment();
    let writes: bool = kani::any();
    assume_page(&slots, &asked);
    let answer = slots.resolve(SlotId(asked.slot), asked.offset, asked.len, writes);
    if let Ok(address) = answer {
        assert!(permitted(&slots, &asked, address, asked.len, writes));
    }
    kani::cover!(answer.is_ok());
}

#[kani::proof]
#[kani::unwind(6)]
fn nothing_survives_a_release() {
    let mut slots = any_slots();
    let pinned_before = slots.epoch;
    let id: u32 = kani::any();
    // Any name given out so far, of this epoch or an older one.
    kani::assume(id >> 8 <= pinned_before);
    slots.release();
    assert!(valid(&slots));
    // Pinning again does not bring it back.
    let _ = slots.pin([0x1000], true);
    assert!(
        slots
            .resolve(SlotId(id), kani::any(), kani::any(), kani::any())
            .is_err()
    );
}

#[kani::proof]
#[kani::unwind(6)]
fn a_chain_is_checked() {
    let slots = any_slots();
    let chain: [Segment; CHAIN] = [any_segment(), any_segment(), any_segment()];
    let count: usize = kani::any();
    kani::assume(count <= CHAIN);
    for segment in &chain {
        assume_page(&slots, segment);
    }
    let mut out = [Buffer::readable(0, 0); CHAIN];
    let room: usize = kani::any();
    kani::assume(room <= CHAIN);
    let answer = check(&slots, &chain[..count], &mut out[..room]);
    if let Ok(writable) = answer {
        assert!(count != 0 && count <= room);
        let mut total = 0_u64;
        for index in 0..count {
            let (asked, given) = (&chain[index], &out[index]);
            let writes = asked.flags & DEVICE_WRITES != 0;
            assert!(asked.flags & !DEVICE_WRITES == 0);
            assert!(given.len == asked.len && given.device_writable == writes);
            assert!(permitted(&slots, asked, given.address, given.len, writes));
            if index != 0 {
                assert!(writes || !out[index - 1].device_writable);
            }
            if writes {
                total += u64::from(given.len);
            }
        }
        assert!(u64::from(writable) == total);
    }
    kani::cover!(answer.is_ok() && count == CHAIN);
}

/// Bytes of a ring of 2.
const RING: usize = 72;

/// A ring's memory, which the device's side can write as well.
struct Memory<'a>(&'a [Cell<u8>; RING]);

#[allow(
    unsafe_code,
    reason = "the trait is unsafe to implement; this is an array"
)]
// SAFETY: (DMA) as large as the ring of 2 laid out in it, and touched by one side
// at a time.
unsafe impl QueueMemory for Memory<'_> {
    fn read_u8(&self, offset: usize) -> u8 {
        self.0[offset].get()
    }
    fn write_u8(&mut self, offset: usize, value: u8) {
        self.0[offset].set(value);
    }
    fn read_u16(&self, offset: usize) -> u16 {
        u16::from_le_bytes([self.0[offset].get(), self.0[offset + 1].get()])
    }
    fn write_u16(&mut self, offset: usize, value: u16) {
        let [low, high] = value.to_le_bytes();
        self.0[offset].set(low);
        self.0[offset + 1].set(high);
    }
    fn barrier(&self) {}
}

/// Two pins of a page: one the device may write, one it may not.
fn two_pins() -> (Slots, u64, u64) {
    let mut slots = Slots::new();
    let (open, closed): (u64, u64) = (kani::any(), kani::any());
    kani::assume(is_page(open) && is_page(closed));
    kani::assume(open.abs_diff(closed) >= u64::from(PAGE));
    let _ = slots.pin([open], true).unwrap();
    let _ = slots.pin([closed], false).unwrap();
    (slots, open, closed)
}

/// Assert the property of every descriptor in the ring.
fn ring_is_good(queue: &Queue<Memory<'_>, 2>, open: u64, closed: u64) {
    let index: u16 = kani::any();
    kani::assume(index < 2);
    let found = queue.ring().unwrap().descriptor(index).unwrap();
    let within = |base: u64| {
        found.address >= base
            && found.address - base < u64::from(PAGE)
            && found.address - base + u64::from(found.len) <= u64::from(PAGE)
    };
    // A free entry names nothing: address and length are zero.
    let free = found.address == 0 && found.len == 0;
    assert!(free || within(open) || (within(closed) && !found.is_device_writable()));
    kani::cover!(!free && found.is_device_writable());
    kani::cover!(!free && within(closed));
}

#[kani::proof]
#[kani::unwind(6)]
fn the_ring_holds_only_what_was_checked() {
    let layout = Layout::for_size(2).unwrap();
    assert!(layout.total_size <= RING);
    let memory = [const { Cell::new(0) }; RING];
    let mut queue = Queue::<_, 2>::STOPPED;
    queue.start(layout, Memory(&memory)).unwrap();
    let (slots, open, closed) = two_pins();
    let chain = [any_segment(), any_segment()];
    let count: usize = kani::any();
    kani::assume(count <= 2);
    let _ = queue.submit(&slots, &chain[..count], kani::any());
    ring_is_good(&queue, open, closed);
}

#[kani::proof]
#[kani::unwind(6)]
fn a_lying_device_gets_no_more() {
    let layout = Layout::for_size(2).unwrap();
    let memory = [const { Cell::new(0) }; RING];
    let mut queue = Queue::<_, 2>::STOPPED;
    queue.start(layout, Memory(&memory)).unwrap();
    let (slots, open, closed) = two_pins();
    let first = any_segment();
    let token: u64 = kani::any();
    let taken = queue.submit(&slots, &[first], token).is_ok();

    // `idx` and both entries, at any value: the flags and the event index
    // decide nothing here.
    let mut at = layout.used_ring + 2;
    while at < layout.used_ring + 4 {
        memory[at].set(kani::any());
        at += 1;
    }
    let entry: [u8; 4] = kani::any();
    let mut index = 0;
    while index < 4 {
        memory[layout.used_ring + 4 + index].set(entry[index]);
        memory[layout.used_ring + 8 + index].set(kani::any());
        index += 1;
    }
    let done = queue.finished();
    if let Ok(Some(done)) = done {
        assert!(taken && done.token == token);
        assert!(done.written <= first.len);
        assert!(done.written == 0 || first.flags == DEVICE_WRITES);
    }
    kani::cover!(matches!(done, Ok(Some(_))));
    kani::cover!(done.is_err());

    let _ = queue.submit(&slots, &[any_segment()], kani::any());
    ring_is_good(&queue, open, closed);
}

#[kani::proof]
fn agreed_features_keep_the_format() {
    let (kind, offered, wanted): (u16, u64, u64) = (kani::any(), kani::any(), kani::any());
    let answer = agreed(kind, offered, wanted);
    if let Ok(features) = answer {
        // Bits 24 to 49 are the transport's: version 1 and no other.
        assert!(features >> 24 & 0x3ff_ffff == 1 << 8);
        assert!(features & !offered == 0);
        assert!(offered & 1 << 33 == 0);
        assert!(kind == 1 || kind == 2 || kind == 8);
    }
    kani::cover!(answer.is_ok());
}
