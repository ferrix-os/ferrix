//! The candidate addresses a loader draws from.

/// Evenly spaced candidate addresses, less one run of them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Slots {
    /// The lowest candidate.
    pub(super) first: u64,
    /// The distance between two candidates.
    pub(super) step: u64,
    /// How many candidates there are before any are taken out.
    total: u64,
    /// The index of the first one taken out.
    skip_from: u64,
    /// How many are taken out.
    skip_len: u64,
}

impl Slots {
    /// No candidates at all.
    pub const NONE: Slots = Slots {
        first: 0,
        step: 0,
        total: 0,
        skip_from: 0,
        skip_len: 0,
    };

    /// `total` candidates, `step` apart, from `first`.
    #[must_use]
    pub const fn new(first: u64, step: u64, total: u64) -> Slots {
        Slots {
            first,
            step,
            total,
            skip_from: 0,
            skip_len: 0,
        }
    }

    /// How many candidates there are.
    #[must_use]
    pub const fn count(&self) -> u64 {
        self.total - self.skip_len
    }

    /// The base-two logarithm of [`Slots::count`], rounded down: the bits of
    /// position a uniform choice among them gives. Zero for one candidate or
    /// none.
    #[must_use]
    pub const fn bits(&self) -> u32 {
        match self.count() {
            0 => 0,
            count => 63 - count.leading_zeros(),
        }
    }

    /// Candidate `index`, counting only those not taken out.
    #[must_use]
    pub const fn nth(&self, index: u64) -> Option<u64> {
        if index >= self.count() {
            return None;
        }
        let index = if index >= self.skip_from {
            index + self.skip_len
        } else {
            index
        };
        Some(self.first + index * self.step)
    }

    /// The candidate a uniformly random `word` picks, or `None` if there are
    /// none. The modulo's bias is below one part in 2^44 for any count here,
    /// which is under 2^20.
    #[must_use]
    pub const fn pick(&self, word: u64) -> Option<u64> {
        match self.count() {
            0 => None,
            count => self.nth(word % count),
        }
    }

    /// These candidates, less every one whose `len` bytes would overlap
    /// `start..end`.
    #[must_use]
    pub const fn avoiding(self, len: u64, start: u64, end: u64) -> Slots {
        if self.total == 0 || self.step == 0 || end <= start {
            return self;
        }
        // Candidate i overlaps when first + i*step < end and
        // first + i*step + len > start.
        let low = if start < self.first + len {
            0
        } else {
            (start - self.first - len) / self.step + 1
        };
        if end <= self.first {
            return self;
        }
        let high = (end - 1 - self.first) / self.step;
        let high = if high >= self.total {
            self.total - 1
        } else {
            high
        };
        if low > high {
            return self;
        }
        Slots {
            skip_from: low,
            skip_len: high - low + 1,
            ..self
        }
    }
}
