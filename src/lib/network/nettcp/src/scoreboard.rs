//! What the peer says it has beyond the acknowledgment (RFC 2018), so that a
//! retransmission sends the gaps and not what is already there.
//!
//! A fixed number of ranges, merged as they touch. One that finds no place is
//! forgotten: the worst it costs is bytes sent twice. The ranges are advice,
//! which a peer may take back, so a retransmission timeout forgets them all.

use crate::seq::SeqNumber;

/// The most separate ranges kept.
const RANGES: usize = 8;

/// The ranges, in order, none touching another.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Scoreboard {
    ranges: [(SeqNumber, SeqNumber); RANGES],
    used: usize,
}

impl Scoreboard {
    /// Nothing reported.
    pub(crate) const fn new() -> Scoreboard {
        Scoreboard {
            ranges: [(SeqNumber(0), SeqNumber(0)); RANGES],
            used: 0,
        }
    }

    fn ranges(&self) -> impl Iterator<Item = (SeqNumber, SeqNumber)> + '_ {
        self.ranges.iter().take(self.used).copied()
    }

    /// Whether nothing is reported.
    pub(crate) const fn is_empty(&self) -> bool {
        self.used == 0
    }

    /// Forget everything.
    pub(crate) const fn clear(&mut self) {
        self.used = 0;
    }

    /// Note that the peer has `left` up to `right`.
    pub(crate) fn note(&mut self, left: SeqNumber, right: SeqNumber) {
        let (mut left, mut right) = (left, right);
        let mut kept = Scoreboard::new();
        let mut placed = false;
        for (from, to) in self.ranges() {
            if to.precedes(left) {
                kept.place(from, to);
            } else if from.follows(right) {
                if !placed {
                    kept.place(left, right);
                    placed = true;
                }
                kept.place(from, to);
            } else {
                left = left.min(from);
                right = right.max(to);
            }
        }
        if !placed {
            kept.place(left, right);
        }
        *self = kept;
    }

    fn place(&mut self, left: SeqNumber, right: SeqNumber) {
        if let Some(slot) = self.ranges.get_mut(self.used) {
            *slot = (left, right);
            self.used += 1;
        }
    }

    /// Forget what is before `una`, which is acknowledged outright.
    pub(crate) fn trim_before(&mut self, una: SeqNumber) {
        let mut kept = Scoreboard::new();
        for (from, to) in self.ranges() {
            if to.follows(una) {
                kept.place(from.max(una), to);
            }
        }
        *self = kept;
    }

    /// The end of the range `at` is in, if it is in one.
    pub(crate) fn end_of(&self, at: SeqNumber) -> Option<SeqNumber> {
        self.ranges()
            .find(|(from, to)| at.follows_or_equals(*from) && at.precedes(*to))
            .map(|(_, to)| to)
    }

    /// The first place from `at` on that is in no range.
    pub(crate) fn gap_from(&self, at: SeqNumber) -> SeqNumber {
        self.end_of(at).unwrap_or(at)
    }

    /// The first range that begins after `at`.
    pub(crate) fn next_after(&self, at: SeqNumber) -> Option<SeqNumber> {
        self.ranges()
            .find(|(from, _)| from.follows(at))
            .map(|(from, _)| from)
    }

    /// The end of the last range.
    pub(crate) fn highest(&self) -> Option<SeqNumber> {
        self.ranges().last().map(|(_, to)| to)
    }

    /// How many bytes before `at` are reported.
    pub(crate) fn held_before(&self, at: SeqNumber) -> u32 {
        self.ranges()
            .filter(|(from, _)| from.precedes(at))
            .fold(0, |sum, (from, to)| {
                sum.saturating_add(to.min(at).distance_from(from))
            })
    }
}
