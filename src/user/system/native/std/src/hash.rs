//! Hashing: `core`'s traits, and std's [`RandomState`] and [`DefaultHasher`].
//!
//! [`DefaultHasher`] is SipHash-1-3, as std's is, and with the same keys it
//! gives the same values (a host test holds the two equal). [`RandomState`]
//! keys it as std does: two random words drawn once per process from the
//! kernel's random fill (`RANDOM_FILL`), the first of them counted up by one
//! for every new `RandomState`, so two maps never share a key and a key is
//! never known outside the process.

use core::sync::atomic::{AtomicU64, Ordering};

pub use core::hash::*;

use crate::sync::OnceLock;

/// The SipHash-1-3 state: one compression round per word, three to finish.
#[derive(Clone)]
struct Sip13 {
    length: usize,
    v0: u64,
    v1: u64,
    v2: u64,
    v3: u64,
    tail: u64,
    ntail: usize,
}

impl Sip13 {
    const fn new_with_keys(k0: u64, k1: u64) -> Self {
        Sip13 {
            length: 0,
            v0: k0 ^ 0x736f_6d65_7073_6575,
            v1: k1 ^ 0x646f_7261_6e64_6f6d,
            v2: k0 ^ 0x6c79_6765_6e65_7261,
            v3: k1 ^ 0x7465_6462_7974_6573,
            tail: 0,
            ntail: 0,
        }
    }

    const fn round(&mut self) {
        self.v0 = self.v0.wrapping_add(self.v1);
        self.v1 = self.v1.rotate_left(13);
        self.v1 ^= self.v0;
        self.v0 = self.v0.rotate_left(32);
        self.v2 = self.v2.wrapping_add(self.v3);
        self.v3 = self.v3.rotate_left(16);
        self.v3 ^= self.v2;
        self.v0 = self.v0.wrapping_add(self.v3);
        self.v3 = self.v3.rotate_left(21);
        self.v3 ^= self.v0;
        self.v2 = self.v2.wrapping_add(self.v1);
        self.v1 = self.v1.rotate_left(17);
        self.v1 ^= self.v2;
        self.v2 = self.v2.rotate_left(32);
    }

    const fn compress(&mut self, word: u64) {
        self.v3 ^= word;
        self.round();
        self.v0 ^= word;
    }

    /// Up to eight bytes as a little-endian word.
    fn word_of(bytes: &[u8]) -> u64 {
        bytes
            .iter()
            .enumerate()
            .fold(0, |word, (at, &byte)| word | (u64::from(byte) << (8 * at)))
    }

    fn write(&mut self, mut bytes: &[u8]) {
        self.length = self.length.wrapping_add(bytes.len());
        if self.ntail != 0 {
            let needed = 8 - self.ntail;
            let (head, rest) = bytes.split_at(needed.min(bytes.len()));
            self.tail |= Self::word_of(head) << (8 * self.ntail);
            if head.len() < needed {
                self.ntail += head.len();
                return;
            }
            self.compress(self.tail);
            self.ntail = 0;
            self.tail = 0;
            bytes = rest;
        }
        let (words, rest) = bytes.as_chunks::<8>();
        for word in words {
            self.compress(Self::word_of(word));
        }
        self.tail = Self::word_of(rest);
        self.ntail = rest.len();
    }

    fn finish(&self) -> u64 {
        let mut state = self.clone();
        let last = (((self.length as u64) & 0xff) << 56) | self.tail;
        state.compress(last);
        state.v2 ^= 0xff;
        state.round();
        state.round();
        state.round();
        state.v0 ^ state.v1 ^ state.v2 ^ state.v3
    }
}

/// std's default hasher: SipHash-1-3, keyed by its [`RandomState`], or with
/// zero keys from [`DefaultHasher::new`].
#[derive(Clone)]
pub struct DefaultHasher(Sip13);

impl DefaultHasher {
    /// A hasher with both keys zero, as std's `DefaultHasher::new`.
    #[must_use]
    pub const fn new() -> DefaultHasher {
        DefaultHasher(Sip13::new_with_keys(0, 0))
    }
}

impl Default for DefaultHasher {
    fn default() -> DefaultHasher {
        DefaultHasher::new()
    }
}

impl Hasher for DefaultHasher {
    fn write(&mut self, bytes: &[u8]) {
        self.0.write(bytes);
    }

    fn finish(&self) -> u64 {
        self.0.finish()
    }
}

/// Builds [`DefaultHasher`]s with a key no one outside the process knows:
/// what every [`HashMap`](crate::collections::HashMap) uses unless told
/// otherwise.
#[derive(Clone)]
pub struct RandomState {
    k0: u64,
    k1: u64,
}

/// The process's two random words, drawn on the first `RandomState`.
static KEYS: OnceLock<(u64, u64)> = OnceLock::new();

/// How many `RandomState`s have been made, added to the first key.
static MADE: AtomicU64 = AtomicU64::new(0);

impl RandomState {
    /// A new state, keyed apart from every other in the process.
    ///
    /// # Panics
    ///
    /// When the kernel gives no random bytes, as std's does: a map keyed with
    /// something an attacker could guess invites collision floods.
    #[must_use]
    pub fn new() -> RandomState {
        let &(k0, k1) = KEYS.get_or_init(random_keys);
        let made = MADE.fetch_add(1, Ordering::Relaxed);
        RandomState {
            k0: k0.wrapping_add(made),
            k1,
        }
    }
}

/// Two words from the kernel's random fill.
fn random_keys() -> (u64, u64) {
    let mut bytes = [0_u8; 16];
    if !crate::sys::random_fill(&mut bytes) {
        no_randomness();
    }
    let (first, second) = bytes.split_at(8);
    (Sip13::word_of(first), Sip13::word_of(second))
}

#[expect(
    clippy::panic,
    reason = "AUDIT: std panics the same way when the platform has no randomness; a hash map \
              keyed with a guessable key invites collision floods, which a program serving the \
              network must not be given silently"
)]
fn no_randomness() -> ! {
    ::core::panic!("the kernel gave no random bytes to key a HashMap with")
}

impl Default for RandomState {
    fn default() -> RandomState {
        RandomState::new()
    }
}

impl BuildHasher for RandomState {
    type Hasher = DefaultHasher;

    fn build_hasher(&self) -> DefaultHasher {
        DefaultHasher(Sip13::new_with_keys(self.k0, self.k1))
    }
}

impl core::fmt::Debug for RandomState {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("RandomState").finish_non_exhaustive()
    }
}

impl core::fmt::Debug for DefaultHasher {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("DefaultHasher").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::{BuildHasher, DefaultHasher, Hash, Hasher, RandomState};

    fn ours<T: Hash + ?Sized>(value: &T) -> u64 {
        let mut hasher = DefaultHasher::new();
        value.hash(&mut hasher);
        hasher.finish()
    }

    fn theirs<T: Hash + ?Sized>(value: &T) -> u64 {
        let mut hasher = host::hash::DefaultHasher::new();
        value.hash(&mut hasher);
        hasher.finish()
    }

    #[test]
    fn siphash_1_3_matches_the_host_std_with_zero_keys() {
        assert_eq!(ours(&0_u64), theirs(&0_u64));
        assert_eq!(ours(&0xdead_beef_u32), theirs(&0xdead_beef_u32));
        assert_eq!(ours(""), theirs(""));
        assert_eq!(ours("a"), theirs("a"));
        assert_eq!(ours("hello, world"), theirs("hello, world"));
        let long: alloc_crate::vec::Vec<u8> = (0..=255).collect();
        assert_eq!(ours(&long), theirs(&long));
        assert_eq!(
            ours(&(1_u8, 2_u16, 3_u32, "x")),
            theirs(&(1_u8, 2_u16, 3_u32, "x"))
        );
        for split in 0..20 {
            let mut a = DefaultHasher::new();
            let mut b = host::hash::DefaultHasher::new();
            let bytes: alloc_crate::vec::Vec<u8> = (0..40).collect();
            let (head, tail) = bytes.split_at(split);
            a.write(head);
            a.write(tail);
            b.write(&bytes);
            assert_eq!(a.finish(), b.finish(), "split at {split}");
        }
    }

    #[test]
    fn every_random_state_is_keyed_apart() {
        let one = RandomState::new();
        let two = RandomState::new();
        assert_ne!(one.hash_one(42_u32), two.hash_one(42_u32));
        assert_eq!(one.hash_one(42_u32), one.hash_one(42_u32));
    }
}
