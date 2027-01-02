//! The one source of unpredictability the net core needs.
//!
//! Two things must not be guessable by a stranger: a connection's initial
//! sequence number, which `secret.rs` makes, and the source port a query
//! goes out from, which comes from here. Both are defences against an off-path
//! attacker who can send packets but not see them -- RFC 6528 for the first,
//! RFC 5452 for the second -- and both are worthless if the numbers come from
//! a counter, or from a generator whose next number follows from its last.
//!
//! Every host this one talks to sees the ports it was given, so a number here
//! is a keyed hash, `SipHash-2-4`, of how many came before it: knowing any
//! of them says nothing of the next without the key. It was `SplitMix64` until
//! 2027-01-02, whose state is its last output worked backwards. A stack seeded
//! with zero -- a test, or a boot before an entropy source exists -- is
//! deterministic, and says so here rather than looking random and not being.

use crate::secret::Secret;

/// A small, fast, seedable generator.
#[derive(Clone, Copy, Debug, Default)]
pub struct Random {
    /// The key nobody else has.
    key: Secret,
    /// How many numbers it has given.
    given: u64,
}

impl Random {
    /// A generator that will produce the same sequence for the same seed.
    #[must_use]
    pub const fn new(seed: u64) -> Random {
        Random::keyed((seed as u128).to_le_bytes())
    }

    /// A generator whose key is `bytes`, which only this host knows.
    #[must_use]
    pub const fn keyed(bytes: [u8; 16]) -> Random {
        Random {
            key: Secret::new(bytes),
            given: 0,
        }
    }

    /// The next 64 bits.
    pub fn next_u64(&mut self) -> u64 {
        self.given = self.given.wrapping_add(1);
        self.key.hash(&self.given.to_le_bytes())
    }

    /// The next 32 bits.
    pub fn next_u32(&mut self) -> u32 {
        (self.next_u64() >> 32) as u32
    }

    /// A number in `low..=high`, or `low` if the range is empty.
    pub fn in_range(&mut self, low: u16, high: u16) -> u16 {
        if high <= low {
            return low;
        }
        let span = (high - low) as u32 + 1;
        low + (self.next_u32() % span) as u16
    }
}
