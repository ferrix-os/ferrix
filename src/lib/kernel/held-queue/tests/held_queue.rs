//! The held queue against the model, and the lists by hand.
#![allow(
    clippy::missing_docs_in_private_items,
    clippy::arithmetic_side_effects,
    reason = "test code"
)]

mod model;

// The crate's own dependency, which no test names.
use ferrix_sync as _;

use ferrix_held_queue::features::{MOST_QUEUES, Refused, agreed, queues, shown};
use ferrix_held_queue::slots::{DeviceSlots, Outside, PinError};

/// Bytes from a seed: xorshift.
fn bytes(seed: u64, len: usize) -> Vec<u8> {
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 24) as u8
        })
        .collect()
}

#[test]
fn seeded_runs_break_no_rule_and_reach_everything() {
    let mut all = model::Reached::default();
    for seed in 1..=600 {
        let reached = model::run(&bytes(seed, 6000)).expect("no rule broken");
        all.taken += reached.taken;
        all.refused += reached.refused;
        all.finished += reached.finished;
        all.faults += reached.faults;
        all.resets += reached.resets;
        all.scribbles += reached.scribbles;
        all.forged += reached.forged;
        all.longest = all.longest.max(reached.longest);
    }
    assert!(all.taken > 10_000 && all.refused > 10_000, "{all:?}");
    assert!(all.finished > 5_000 && all.longest > 32, "{all:?}");
    assert!(all.forged > 100, "{all:?}");
    assert!(
        all.faults > 100 && all.resets > 1_000 && all.scribbles > 100,
        "{all:?}"
    );
}

#[test]
fn names_run_out_rather_than_come_back() {
    let mut slots = DeviceSlots::new();
    let first = slots.pin([0x1000], true).expect("room");
    for _ in 0..(1_u32 << 24) + 8 {
        slots.release();
        assert_eq!(slots.resolve(first, 0, 1, false), Err(Outside::Slot));
    }
    assert_eq!(slots.pin([0x1000], true), Err(PinError::Exhausted));
}

#[test]
fn an_address_with_no_page_after_it_is_no_page() {
    let mut slots = DeviceSlots::new();
    let top = u64::MAX - 4095;
    assert_eq!(slots.pin([top], true), Err(PinError::BadPage));
    assert_eq!(slots.pin([0x1008], true), Err(PinError::BadPage));
}

const VERSION_1: u64 = 1 << 32;

#[test]
fn only_a_listed_kind_with_version_1_and_no_iommu_is_driven() {
    assert_eq!(shown(2, VERSION_1 | 1 << 9), Ok(VERSION_1 | 1 << 9));
    // Balloon, graphics, sound.
    for kind in [5, 16, 25] {
        assert_eq!(shown(kind, VERSION_1), Err(Refused::Kind(kind)));
        assert_eq!(queues(kind), []);
    }
    assert_eq!(shown(2, 1 << 9), Err(Refused::Legacy));
    assert_eq!(shown(2, VERSION_1 | 1 << 33), Err(Refused::Translated));
}

#[test]
fn a_network_card_and_a_scsi_host_have_no_queue_but_those_for_data() {
    // The card's control queue is 2 or later, the host's control and event
    // queues are 0 and 1.
    assert_eq!(queues(1), [0, 1]);
    assert_eq!(queues(8), [2]);
    for kind in [1, 2, 8] {
        assert!(queues(kind).len() <= MOST_QUEUES);
    }
    // Checksum and segmentation offloads, merged buffers, a control queue,
    // several pairs, receive steering.
    for bit in [0, 1, 7, 8, 10, 11, 12, 14, 15, 17, 22, 60] {
        assert_eq!(shown(1, VERSION_1 | 1 << bit), Ok(VERSION_1), "bit {bit}");
    }
    assert_eq!(shown(8, VERSION_1 | 0xf), Ok(VERSION_1));
}

#[test]
fn nothing_that_changes_the_queue_is_offered_or_agreed() {
    // Indirect, event index, packed, in order, SR-IOV, notification data,
    // notification configuration, ring reset, administration queue.
    for bit in [28, 29, 34, 35, 37, 38, 39, 40, 41, 12] {
        let offered = VERSION_1 | 1 << bit;
        assert_eq!(shown(2, offered), Ok(VERSION_1), "bit {bit}");
        assert_eq!(
            agreed(2, offered, 1 << bit),
            Err(Refused::NotOffered(1 << bit))
        );
    }
}
