//! The HPET's own capability register, and counting with a counter that may
//! be 32 bits wide.
//!
//! The description table says where the timer block is and what it claims;
//! the block's general capabilities register at offset zero is the answer.
//! Reading that register is `MMIO` and the kernel's business. What it *means*
//! is a pure function of 64 bits, and so is the arithmetic a narrow counter
//! needs, which is exactly the part that goes wrong silently: a 32-bit main
//! counter wraps every five minutes at a typical 14.3 `MHz`, and two reads
//! subtracted in 64 bits across the wrap give an interval of about 584
//! millennia.
//!
//! ```
//! # use ferrix_acpi::hpet::{Capabilities, ticks_between};
//! let caps = Capabilities(0x0429_B17F_8086_0701); // an AMD part: 32-bit counter
//! assert!(!caps.counter_is_64_bit());
//! assert_eq!(ticks_between(0xFFFF_FF00, 0x0000_0100, caps.counter_mask()), 0x200);
//! ```

/// Offset of the general capabilities and ID register.
pub const CAPABILITIES: u64 = 0x000;

/// Capabilities: the main counter is 64 bits wide rather than 32
/// (`COUNT_SIZE_CAP`).
const COUNTER_64BIT: u64 = 1 << 13;

/// Capabilities: the main counter's period, in femtoseconds, is the top half.
const PERIOD_SHIFT: u32 = 32;

/// The slowest period the specification permits: 100 ns, or 10 `MHz`.
///
/// Firmware reporting something slower has not described an HPET, and dividing
/// by whatever it did say would produce a frequency the rest of the kernel
/// would then trust.
pub const MAX_PERIOD_FS: u64 = 0x05F5_E100;

/// Femtoseconds in a second, the unit the period is stated in.
const FEMTOS_PER_SECOND: u64 = 1_000_000_000_000_000;

/// The general capabilities and ID register, as read.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Capabilities(pub u64);

impl Capabilities {
    /// Whether the main counter is 64 bits wide.
    #[must_use]
    pub const fn counter_is_64_bit(self) -> bool {
        self.0 & COUNTER_64BIT != 0
    }

    /// The bits of the main counter that count: all 64, or the low 32.
    ///
    /// A 32-bit counter's upper register reads as zero, so a 64-bit read of it
    /// is harmless; what is not harmless is believing the difference of two.
    #[must_use]
    pub const fn counter_mask(self) -> u64 {
        if self.counter_is_64_bit() {
            u64::MAX
        } else {
            u32::MAX as u64
        }
    }

    /// The main counter's period in femtoseconds, if the specification allows
    /// it: non-zero and no slower than [`MAX_PERIOD_FS`].
    #[must_use]
    pub const fn period_fs(self) -> Option<u64> {
        let period = self.0 >> PERIOD_SHIFT;
        if period == 0 || period > MAX_PERIOD_FS {
            None
        } else {
            Some(period)
        }
    }

    /// How fast the main counter counts, if the period is one an HPET can
    /// have.
    #[must_use]
    pub const fn counter_hz(self) -> Option<u64> {
        match self.period_fs() {
            Some(period) => Some(FEMTOS_PER_SECOND / period),
            None => None,
        }
    }
}

/// Ticks a counter `mask` wide advanced from `earlier` to `later`.
///
/// Correct across one wrap, which is all two reads can tell apart: a counter
/// that wrapped twice between them looks the same as one that wrapped once.
/// Keeping reads closer together than a wrap period is the caller's half.
#[must_use]
pub const fn ticks_between(earlier: u64, later: u64, mask: u64) -> u64 {
    later.wrapping_sub(earlier) & mask
}

/// The frequency of a counter that advanced `counted` while a reference
/// counting at `reference_hz` advanced `reference_ticks`.
///
/// `None` for a reference that did not move, or an answer that does not fit.
/// Done in 128 bits: a TSC counts in gigahertz, and the product overflows 64
/// bits over a window of a few seconds.
#[must_use]
pub fn measured_hz(counted: u64, reference_ticks: u64, reference_hz: u64) -> Option<u64> {
    if reference_ticks == 0 {
        return None;
    }
    let hz = u128::from(counted) * u128::from(reference_hz) / u128::from(reference_ticks);
    u64::try_from(hz).ok().filter(|&hz| hz != 0)
}

/// One measurement of a counter's rate against a reference's, and how much it can be
/// trusted.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Measured {
    /// The rate it found.
    pub hz: u64,
    /// How long the readings took that it takes for made at one time, in ticks of the
    /// clock they were timed by.
    pub slack: u64,
    /// How long it measured, in the same ticks.
    pub window: u64,
}

/// Measurements made at most, before the best of them is taken.
pub const MEASUREMENTS: u32 = 8;

/// The best of up to [`MEASUREMENTS`] of `measure`: the first whose slack is within a two
/// hundredth of its window, or else the one with the least. `None` if none was made.
///
/// A processor that stops between two readings meant to be one -- a hypervisor's that is
/// not run, or any in firmware's management mode -- measures a rate that is wrong by all
/// of the pause, and nothing shows it later but times that are off. The slack shows it.
///
/// The rate, and how many measurements were asked for, which a caller says where it was
/// more than one: that rate is what a boot's deadlines are all made of.
pub fn best_measured(mut measure: impl FnMut() -> Option<Measured>) -> Option<(u64, u32)> {
    let mut best: Option<Measured> = None;
    let mut asked = 0;
    while asked < MEASUREMENTS {
        asked += 1;
        let Some(made) = measure() else {
            continue;
        };
        if best.is_none_or(|best| made.slack < best.slack) {
            best = Some(made);
        }
        if made.slack.saturating_mul(200) <= made.window {
            break;
        }
    }
    best.map(|best| (best.hz, asked))
}

#[cfg(test)]
mod tests;
