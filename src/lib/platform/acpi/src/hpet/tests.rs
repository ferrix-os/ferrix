//! Host tests of `hpet.rs`.

use super::*;

/// QEMU's block: 64-bit counter, a 10 ns period, three comparators.
const QEMU: Capabilities = Capabilities(0x0098_9680_8086_A201);

/// The same block with the counter-size bit clear, as an AMD chipset's.
const NARROW: Capabilities = Capabilities(0x0429_B17F_8086_0701);

#[test]
fn the_counter_width_is_read_from_bit_thirteen() {
    assert!(QEMU.counter_is_64_bit());
    assert_eq!(QEMU.counter_mask(), u64::MAX);
    assert!(!NARROW.counter_is_64_bit());
    assert_eq!(NARROW.counter_mask(), 0xFFFF_FFFF);
}

#[test]
fn a_narrow_counter_is_subtracted_in_its_own_width() {
    // Across the wrap: 0x100 ticks to the top and 0x100 past it.
    assert_eq!(
        ticks_between(0xFFFF_FF00, 0x100, NARROW.counter_mask()),
        0x200
    );
    // And a 64-bit subtraction of the same reads is the bug: nearly 2^64.
    assert!(0x100u64.wrapping_sub(0xFFFF_FF00) > u64::from(u32::MAX));
    // Without a wrap both widths agree.
    assert_eq!(ticks_between(0x1000, 0x3000, NARROW.counter_mask()), 0x2000);
    assert_eq!(ticks_between(0x1000, 0x3000, QEMU.counter_mask()), 0x2000);
}

#[test]
fn a_wide_counter_is_subtracted_in_all_64_bits() {
    let earlier = 0x0000_0001_FFFF_FF00;
    let later = 0x0000_0002_0000_0100;
    assert_eq!(ticks_between(earlier, later, QEMU.counter_mask()), 0x200);
    assert_eq!(ticks_between(u64::MAX - 1, 1, QEMU.counter_mask()), 3);
}

#[test]
fn the_period_is_the_top_half_and_is_bounded() {
    assert_eq!(QEMU.period_fs(), Some(10_000_000));
    assert_eq!(QEMU.counter_hz(), Some(100_000_000));
    // 0x0429_B17F fs is 69.84 ns: the 14.318 MHz crystal a PC has, less
    // the fraction integer division drops.
    assert_eq!(NARROW.counter_hz(), Some(14_318_179));
    assert_eq!(Capabilities(0x8086_A201).period_fs(), None, "zero");
    assert_eq!(
        Capabilities((MAX_PERIOD_FS + 1) << 32).period_fs(),
        None,
        "slower than the specification allows"
    );
}

#[test]
fn a_frequency_is_measured_against_a_reference_without_overflow() {
    // Ten milliseconds of a 100 MHz HPET, against a 3.2 GHz TSC.
    let hpet_hz = 100_000_000;
    let window = hpet_hz / 100;
    let tsc = 32_000_000;
    assert_eq!(measured_hz(tsc, window, hpet_hz), Some(3_200_000_000));
    // A product far past 64 bits still divides back.
    assert_eq!(
        measured_hz(u64::MAX / 2, 1 << 40, 1 << 40),
        Some(u64::MAX / 2)
    );
    assert_eq!(
        measured_hz(1, 0, hpet_hz),
        None,
        "the reference never moved"
    );
    assert_eq!(measured_hz(u64::MAX, 1, u64::MAX), None, "does not fit");
}

/// A made-up measurement of 10,000 ticks.
fn made(hz: u64, slack: u64) -> Option<Measured> {
    Some(Measured {
        hz,
        slack,
        window: 10_000,
    })
}

#[test]
fn a_measurement_that_was_interrupted_is_made_again() {
    let mut calls = 0;
    let found = best_measured(|| {
        calls += 1;
        if calls < 3 {
            made(76, 2_240)
        } else {
            made(62, 50)
        }
    });
    assert_eq!(found, Some((62, 3)));
    assert_eq!(
        best_measured(|| made(62, 50)),
        Some((62, 1)),
        "a good one is the last"
    );
}

#[test]
fn the_least_interrupted_is_taken_where_none_was_good() {
    let mut calls = 0;
    let found = best_measured(|| {
        calls += 1;
        if calls == 4 {
            made(63, 51)
        } else {
            made(70, 900)
        }
    });
    assert_eq!(found, Some((63, MEASUREMENTS)));
    assert_eq!(best_measured(|| None), None);
    let mut first = true;
    let found = best_measured(|| {
        if core::mem::take(&mut first) {
            None
        } else {
            made(62, 1)
        }
    });
    assert_eq!(found, Some((62, 2)), "one that failed is not the end");
}
