//! [`HashMap`]: std's hash map, as open addressing in safe code.
//!
//! A table of `2^n` slots, each empty or holding a key, its value and its
//! hash. A key lives at the first free slot from its hash's home, probing one
//! slot on at a time; the table grows before it is three quarters full, so a
//! probe always ends at a free slot. Removing a key moves the keys after it
//! back into the gap, so no tombstones build up and a lookup's probe stays
//! as short as the keys' clustering. The hash is kept beside the key, so
//! growing never calls the hasher and an entry never needs it.
//!
//! The iteration order is the slots' order: arbitrary, as std's is, and
//! different between maps, since every [`RandomState`] has its own key.

use alloc_crate::vec::{self, Vec};
use core::borrow::Borrow;
use core::fmt;
use core::hash::{BuildHasher, Hash};
use core::iter::FusedIterator;
use core::marker::PhantomData;
use core::mem;
use core::ops::Index;
use core::slice;

use super::TryReserveError;
pub use crate::hash::{DefaultHasher, RandomState};

/// One key, its value and its hash.
#[derive(Clone)]
struct Bucket<K, V> {
    hash: u64,
    key: K,
    value: V,
}

/// The slots, and how many hold a key.
#[derive(Clone)]
struct Table<K, V> {
    slots: Vec<Option<Bucket<K, V>>>,
    len: usize,
}

/// The fewest slots, once there are any.
const MIN_SLOTS: usize = 8;

/// How many keys `slots` slots hold before they grow: three quarters.
const fn usable(slots: usize) -> usize {
    slots - slots / 4
}

/// The fewest slots, a power of two, that hold `keys` keys; 0 for none, and
/// `usize::MAX` for more than any table can have, which the allocation then
/// refuses.
fn slots_for(keys: usize) -> usize {
    if keys == 0 {
        return 0;
    }
    let mut slots = MIN_SLOTS;
    while usable(slots) < keys {
        match slots.checked_mul(2) {
            Some(more) => slots = more,
            None => return usize::MAX,
        }
    }
    slots
}

impl<K, V> Table<K, V> {
    const fn new() -> Table<K, V> {
        Table {
            slots: Vec::new(),
            len: 0,
        }
    }

    fn mask(&self) -> usize {
        self.slots.len().wrapping_sub(1)
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "the hash's low bits choose the home slot"
    )]
    fn home(&self, hash: u64) -> usize {
        (hash as usize) & self.mask()
    }

    fn capacity(&self) -> usize {
        usable(self.slots.len())
    }

    /// The slot holding `key`.
    fn find<Q>(&self, hash: u64, key: &Q) -> Option<usize>
    where
        K: Borrow<Q>,
        Q: Eq + ?Sized,
    {
        if self.len == 0 {
            return None;
        }
        let mask = self.mask();
        let mut at = self.home(hash);
        for _ in 0..self.slots.len() {
            match self.slots.get(at)? {
                None => return None,
                Some(bucket) if bucket.hash == hash && bucket.key.borrow() == key => {
                    return Some(at);
                }
                Some(_) => at = (at + 1) & mask,
            }
        }
        None
    }

    fn bucket(&self, at: usize) -> Option<&Bucket<K, V>> {
        self.slots.get(at).and_then(Option::as_ref)
    }

    fn bucket_mut(&mut self, at: usize) -> Option<&mut Bucket<K, V>> {
        self.slots.get_mut(at).and_then(Option::as_mut)
    }

    /// The bucket an entry names.
    #[expect(
        clippy::expect_used,
        reason = "AUDIT: an entry's slot is one `find` or `insert_new` returned, and the entry \
                  borrows the table mutably, so nothing has moved or emptied it since"
    )]
    fn full(&self, at: usize) -> &Bucket<K, V> {
        self.bucket(at).expect("an entry's slot holds its key")
    }

    /// [`Table::full`], mutably.
    #[expect(
        clippy::expect_used,
        reason = "AUDIT: as `full`: the entry's slot is held, unmoved, while the entry borrows \
                  the table"
    )]
    fn full_mut(&mut self, at: usize) -> &mut Bucket<K, V> {
        self.bucket_mut(at).expect("an entry's slot holds its key")
    }

    /// Make room for `additional` more keys.
    fn reserve(&mut self, additional: usize) {
        let needed = self.len.saturating_add(additional);
        if needed > self.capacity() {
            self.resize(slots_for(needed));
        }
    }

    /// [`Table::reserve`], refusing rather than failing to allocate.
    fn try_reserve(&mut self, additional: usize) -> Result<(), TryReserveError> {
        let needed = self.len.saturating_add(additional);
        if needed <= self.capacity() {
            return Ok(());
        }
        let slots = slots_for(needed);
        let mut fresh: Vec<Option<Bucket<K, V>>> = Vec::new();
        fresh.try_reserve_exact(slots)?;
        self.rehash_into(fresh, slots);
        Ok(())
    }

    /// Move every key into a table of `slots` slots.
    fn resize(&mut self, slots: usize) {
        self.rehash_into(Vec::with_capacity(slots), slots);
    }

    fn rehash_into(&mut self, mut fresh: Vec<Option<Bucket<K, V>>>, slots: usize) {
        fresh.resize_with(slots, || None);
        let old = mem::replace(&mut self.slots, fresh);
        for bucket in old.into_iter().flatten() {
            let _ = self.place(bucket);
        }
    }

    /// Put `bucket` in the first free slot from its home, which there is:
    /// the table is never full.
    fn place(&mut self, bucket: Bucket<K, V>) -> usize {
        let mask = self.mask();
        let mut at = self.home(bucket.hash);
        loop {
            if let Some(slot) = self.slots.get_mut(at)
                && slot.is_none()
            {
                *slot = Some(bucket);
                return at;
            }
            at = (at + 1) & mask;
        }
    }

    /// Add a key that is not in the table; its slot.
    fn insert_new(&mut self, hash: u64, key: K, value: V) -> usize {
        self.reserve(1);
        self.len += 1;
        self.place(Bucket { hash, key, value })
    }

    /// Take the key at `at` out, and close the gap behind it.
    fn remove_at(&mut self, at: usize) -> Option<Bucket<K, V>> {
        let removed = self.slots.get_mut(at)?.take()?;
        self.len -= 1;
        let mask = self.mask();
        let mut hole = at;
        // A key at home may sit between the hole and a displaced key.
        // Scan to the end of the cluster, closing the hole only with
        // buckets whose circular probe sequence crosses it.
        let mut next = (hole + 1) & mask;
        while let Some(bucket) = self.bucket(next) {
            let home = self.home(bucket.hash);
            if (hole.wrapping_sub(home) & mask) < (next.wrapping_sub(home) & mask) {
                self.slots.swap(hole, next);
                hole = next;
            }
            next = (next + 1) & mask;
        }
        Some(removed)
    }
}

/// A map from keys to values, hashed with `S` (std's [`RandomState`] unless
/// told otherwise).
pub struct HashMap<K, V, S = RandomState> {
    table: Table<K, V>,
    hash_builder: S,
}

impl<K, V> HashMap<K, V, RandomState> {
    /// An empty map; it allocates on its first insert.
    #[must_use]
    pub fn new() -> HashMap<K, V, RandomState> {
        HashMap::with_hasher(RandomState::new())
    }

    /// An empty map with room for `capacity` keys.
    #[must_use]
    pub fn with_capacity(capacity: usize) -> HashMap<K, V, RandomState> {
        HashMap::with_capacity_and_hasher(capacity, RandomState::new())
    }
}

impl<K, V, S> HashMap<K, V, S> {
    /// An empty map hashing with `hash_builder`.
    pub const fn with_hasher(hash_builder: S) -> HashMap<K, V, S> {
        HashMap {
            table: Table::new(),
            hash_builder,
        }
    }

    /// An empty map with room for `capacity` keys, hashing with
    /// `hash_builder`.
    pub fn with_capacity_and_hasher(capacity: usize, hash_builder: S) -> HashMap<K, V, S> {
        let mut table = Table::new();
        table.resize(slots_for(capacity));
        HashMap {
            table,
            hash_builder,
        }
    }

    /// How many keys fit before the map grows.
    pub fn capacity(&self) -> usize {
        self.table.capacity()
    }

    /// The keys.
    pub fn keys(&self) -> Keys<'_, K, V> {
        Keys { inner: self.iter() }
    }

    /// The keys, the map consumed.
    pub fn into_keys(self) -> IntoKeys<K, V> {
        IntoKeys {
            inner: self.into_iter(),
        }
    }

    /// The values.
    pub fn values(&self) -> Values<'_, K, V> {
        Values { inner: self.iter() }
    }

    /// The values, mutably.
    pub fn values_mut(&mut self) -> ValuesMut<'_, K, V> {
        ValuesMut {
            inner: self.iter_mut(),
        }
    }

    /// The values, the map consumed.
    pub fn into_values(self) -> IntoValues<K, V> {
        IntoValues {
            inner: self.into_iter(),
        }
    }

    /// The keys and values.
    pub fn iter(&self) -> Iter<'_, K, V> {
        Iter {
            slots: self.table.slots.iter(),
            left: self.table.len,
        }
    }

    /// The keys and values, the values mutably.
    pub fn iter_mut(&mut self) -> IterMut<'_, K, V> {
        IterMut {
            slots: self.table.slots.iter_mut(),
            left: self.table.len,
        }
    }

    /// How many keys.
    pub fn len(&self) -> usize {
        self.table.len
    }

    /// Whether there are none.
    pub fn is_empty(&self) -> bool {
        self.table.len == 0
    }

    /// Every key and value, taken out.
    pub fn drain(&mut self) -> Drain<'_, K, V> {
        let left = mem::replace(&mut self.table.len, 0);
        let slots = mem::take(&mut self.table.slots);
        Drain {
            inner: IntoIter {
                slots: slots.into_iter(),
                left,
            },
            _map: PhantomData,
        }
    }

    /// Keeps only the keys and values `keep` says yes to.
    pub fn retain<F: FnMut(&K, &mut V) -> bool>(&mut self, mut keep: F) {
        let mut removed = false;
        for slot in &mut self.table.slots {
            let kept = match slot {
                Some(bucket) => keep(&bucket.key, &mut bucket.value),
                None => true,
            };
            if !kept {
                *slot = None;
                self.table.len -= 1;
                removed = true;
            }
        }
        // Emptied slots break the probes through them: place every key again.
        if removed {
            let slots = self.table.slots.len();
            self.table.resize(slots);
        }
    }

    /// Removes every key, keeping the room.
    pub fn clear(&mut self) {
        self.table.slots.iter_mut().for_each(|slot| *slot = None);
        self.table.len = 0;
    }

    /// The map's hasher.
    pub fn hasher(&self) -> &S {
        &self.hash_builder
    }
}

impl<K, V, S> HashMap<K, V, S>
where
    K: Eq + Hash,
    S: BuildHasher,
{
    fn hash<Q: Hash + ?Sized>(&self, key: &Q) -> u64 {
        self.hash_builder.hash_one(key)
    }

    /// Makes room for `additional` more keys.
    ///
    /// # Panics
    ///
    /// When the room cannot be counted in a `usize`, as `Vec`'s does.
    pub fn reserve(&mut self, additional: usize) {
        self.table.reserve(additional);
    }

    /// Makes room for `additional` more keys, or says why not.
    pub fn try_reserve(&mut self, additional: usize) -> Result<(), TryReserveError> {
        self.table.try_reserve(additional)
    }

    /// Gives back as much room as the keys allow.
    pub fn shrink_to_fit(&mut self) {
        self.shrink_to(0);
    }

    /// Gives back room, keeping at least `min_capacity`.
    pub fn shrink_to(&mut self, min_capacity: usize) {
        let slots = slots_for(self.table.len.max(min_capacity));
        if slots < self.table.slots.len() {
            self.table.resize(slots);
        }
    }

    /// The key's entry, to look at or change in place.
    pub fn entry(&mut self, key: K) -> Entry<'_, K, V> {
        let hash = self.hash(&key);
        match self.table.find(hash, &key) {
            Some(index) => Entry::Occupied(OccupiedEntry {
                table: &mut self.table,
                index,
            }),
            None => Entry::Vacant(VacantEntry {
                table: &mut self.table,
                hash,
                key,
            }),
        }
    }

    /// The value for `key`.
    pub fn get<Q>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.get_key_value(key).map(|(_, value)| value)
    }

    /// The key and value for `key`.
    pub fn get_key_value<Q>(&self, key: &Q) -> Option<(&K, &V)>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        let at = self.table.find(self.hash(key), key)?;
        self.table
            .bucket(at)
            .map(|bucket| (&bucket.key, &bucket.value))
    }

    /// Whether there is a value for `key`.
    pub fn contains_key<Q>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.table.find(self.hash(key), key).is_some()
    }

    /// The value for `key`, mutably.
    pub fn get_mut<Q>(&mut self, key: &Q) -> Option<&mut V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        let at = self.table.find(self.hash(key), key)?;
        self.table.bucket_mut(at).map(|bucket| &mut bucket.value)
    }

    /// Sets `key`'s value, returning the old one; the old key is kept.
    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        let hash = self.hash(&key);
        if let Some(bucket) = self
            .table
            .find(hash, &key)
            .and_then(|at| self.table.bucket_mut(at))
        {
            return Some(mem::replace(&mut bucket.value, value));
        }
        let _ = self.table.insert_new(hash, key, value);
        None
    }

    /// Removes `key`, returning its value.
    pub fn remove<Q>(&mut self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.remove_entry(key).map(|(_, value)| value)
    }

    /// Removes `key`, returning it and its value.
    pub fn remove_entry<Q>(&mut self, key: &Q) -> Option<(K, V)>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        let at = self.table.find(self.hash(key), key)?;
        self.table
            .remove_at(at)
            .map(|bucket| (bucket.key, bucket.value))
    }
}

impl<K: Clone, V: Clone, S: Clone> Clone for HashMap<K, V, S> {
    fn clone(&self) -> Self {
        HashMap {
            table: self.table.clone(),
            hash_builder: self.hash_builder.clone(),
        }
    }
}

impl<K, V, S> PartialEq for HashMap<K, V, S>
where
    K: Eq + Hash,
    V: PartialEq,
    S: BuildHasher,
{
    fn eq(&self, other: &HashMap<K, V, S>) -> bool {
        self.len() == other.len()
            && self
                .iter()
                .all(|(key, value)| other.get(key).is_some_and(|theirs| *value == *theirs))
    }
}

impl<K: Eq + Hash, V: Eq, S: BuildHasher> Eq for HashMap<K, V, S> {}

impl<K: fmt::Debug, V: fmt::Debug, S> fmt::Debug for HashMap<K, V, S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

impl<K, V, S: Default> Default for HashMap<K, V, S> {
    fn default() -> HashMap<K, V, S> {
        HashMap::with_hasher(S::default())
    }
}

impl<K, Q, V, S> Index<&Q> for HashMap<K, V, S>
where
    K: Eq + Hash + Borrow<Q>,
    Q: Eq + Hash + ?Sized,
    S: BuildHasher,
{
    type Output = V;

    #[expect(
        clippy::expect_used,
        reason = "AUDIT: std's `map[&key]` panics on a missing key, and code written against \
                  std relies on that; a caller who wants no panic calls `get`"
    )]
    fn index(&self, key: &Q) -> &V {
        self.get(key).expect("no entry found for key")
    }
}

impl<'a, K, V, S> IntoIterator for &'a HashMap<K, V, S> {
    type Item = (&'a K, &'a V);
    type IntoIter = Iter<'a, K, V>;

    fn into_iter(self) -> Iter<'a, K, V> {
        self.iter()
    }
}

impl<'a, K, V, S> IntoIterator for &'a mut HashMap<K, V, S> {
    type Item = (&'a K, &'a mut V);
    type IntoIter = IterMut<'a, K, V>;

    fn into_iter(self) -> IterMut<'a, K, V> {
        self.iter_mut()
    }
}

impl<K, V, S> IntoIterator for HashMap<K, V, S> {
    type Item = (K, V);
    type IntoIter = IntoIter<K, V>;

    fn into_iter(self) -> IntoIter<K, V> {
        IntoIter {
            left: self.table.len,
            slots: self.table.slots.into_iter(),
        }
    }
}

impl<K, V, S> FromIterator<(K, V)> for HashMap<K, V, S>
where
    K: Eq + Hash,
    S: BuildHasher + Default,
{
    fn from_iter<T: IntoIterator<Item = (K, V)>>(iter: T) -> HashMap<K, V, S> {
        let mut map = HashMap::with_hasher(S::default());
        map.extend(iter);
        map
    }
}

impl<K, V, S> Extend<(K, V)> for HashMap<K, V, S>
where
    K: Eq + Hash,
    S: BuildHasher,
{
    fn extend<T: IntoIterator<Item = (K, V)>>(&mut self, iter: T) {
        let iter = iter.into_iter();
        let (lower, _) = iter.size_hint();
        self.reserve(if self.is_empty() {
            lower
        } else {
            lower.div_ceil(2)
        });
        for (key, value) in iter {
            let _ = self.insert(key, value);
        }
    }
}

impl<'a, K, V, S> Extend<(&'a K, &'a V)> for HashMap<K, V, S>
where
    K: Eq + Hash + Copy,
    V: Copy,
    S: BuildHasher,
{
    fn extend<T: IntoIterator<Item = (&'a K, &'a V)>>(&mut self, iter: T) {
        self.extend(iter.into_iter().map(|(&key, &value)| (key, value)));
    }
}

impl<K: Eq + Hash, V, const N: usize> From<[(K, V); N]> for HashMap<K, V, RandomState> {
    fn from(pairs: [(K, V); N]) -> HashMap<K, V, RandomState> {
        HashMap::from_iter(pairs)
    }
}

/// A key's place in a map, full or empty: [`HashMap::entry`]'s.
pub enum Entry<'a, K: 'a, V: 'a> {
    /// The key is there.
    Occupied(OccupiedEntry<'a, K, V>),
    /// The key is not.
    Vacant(VacantEntry<'a, K, V>),
}

/// A key that is in the map.
pub struct OccupiedEntry<'a, K, V> {
    table: &'a mut Table<K, V>,
    index: usize,
}

/// A key that is not in the map, and where it would go.
pub struct VacantEntry<'a, K, V> {
    table: &'a mut Table<K, V>,
    hash: u64,
    key: K,
}

impl<'a, K, V> Entry<'a, K, V> {
    /// The value, inserting `default` if there is none.
    pub fn or_insert(self, default: V) -> &'a mut V {
        match self {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry.insert(default),
        }
    }

    /// The value, inserting what `default` makes if there is none.
    pub fn or_insert_with<F: FnOnce() -> V>(self, default: F) -> &'a mut V {
        match self {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry.insert(default()),
        }
    }

    /// The value, inserting what `default` makes of the key if there is
    /// none.
    pub fn or_insert_with_key<F: FnOnce(&K) -> V>(self, default: F) -> &'a mut V {
        match self {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let value = default(&entry.key);
                entry.insert(value)
            }
        }
    }

    /// The key.
    pub fn key(&self) -> &K {
        match self {
            Entry::Occupied(entry) => entry.key(),
            Entry::Vacant(entry) => entry.key(),
        }
    }

    /// Changes the value, if there is one, with `f`.
    #[must_use]
    pub fn and_modify<F: FnOnce(&mut V)>(self, f: F) -> Self {
        match self {
            Entry::Occupied(mut entry) => {
                f(entry.get_mut());
                Entry::Occupied(entry)
            }
            Entry::Vacant(entry) => Entry::Vacant(entry),
        }
    }

    /// Sets the value, returning the entry.
    pub fn insert_entry(self, value: V) -> OccupiedEntry<'a, K, V> {
        match self {
            Entry::Occupied(mut entry) => {
                let _ = entry.insert(value);
                entry
            }
            Entry::Vacant(entry) => entry.insert_entry(value),
        }
    }
}

impl<'a, K, V: Default> Entry<'a, K, V> {
    /// The value, inserting the default if there is none.
    pub fn or_default(self) -> &'a mut V {
        self.or_insert_with(V::default)
    }
}

impl<'a, K, V> OccupiedEntry<'a, K, V> {
    /// The key in the map.
    pub fn key(&self) -> &K {
        &self.table.full(self.index).key
    }

    /// Removes the key, returning it and its value.
    pub fn remove_entry(self) -> (K, V) {
        let bucket = self.table.remove_at(self.index);
        let Bucket { key, value, .. } = bucket.unwrap_or_else(|| vacated());
        (key, value)
    }

    /// The value.
    pub fn get(&self) -> &V {
        &self.table.full(self.index).value
    }

    /// The value, mutably, for as long as the entry.
    pub fn get_mut(&mut self) -> &mut V {
        &mut self.table.full_mut(self.index).value
    }

    /// The value, mutably, for as long as the map's borrow.
    pub fn into_mut(self) -> &'a mut V {
        &mut self.table.full_mut(self.index).value
    }

    /// Sets the value, returning the old one.
    pub fn insert(&mut self, value: V) -> V {
        mem::replace(self.get_mut(), value)
    }

    /// Removes the key, returning its value.
    pub fn remove(self) -> V {
        self.remove_entry().1
    }
}

#[expect(
    clippy::panic,
    reason = "AUDIT: an occupied entry's slot holds its key while the entry borrows the map \
              (`Table::full`), so removing it always finds one"
)]
fn vacated() -> ! {
    ::core::panic!("an occupied entry's slot holds its key")
}

impl<'a, K, V> VacantEntry<'a, K, V> {
    /// The key that would be inserted.
    pub fn key(&self) -> &K {
        &self.key
    }

    /// The key, back.
    pub fn into_key(self) -> K {
        self.key
    }

    /// Inserts the key with `value`, returning the value.
    pub fn insert(self, value: V) -> &'a mut V {
        let index = self.table.insert_new(self.hash, self.key, value);
        &mut self.table.full_mut(index).value
    }

    /// Inserts the key with `value`, returning the entry.
    pub fn insert_entry(self, value: V) -> OccupiedEntry<'a, K, V> {
        let index = self.table.insert_new(self.hash, self.key, value);
        OccupiedEntry {
            table: self.table,
            index,
        }
    }
}

impl<K: fmt::Debug, V: fmt::Debug> fmt::Debug for Entry<'_, K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Entry::Occupied(entry) => f.debug_tuple("Entry").field(entry).finish(),
            Entry::Vacant(entry) => f.debug_tuple("Entry").field(entry).finish(),
        }
    }
}

impl<K: fmt::Debug, V: fmt::Debug> fmt::Debug for OccupiedEntry<'_, K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OccupiedEntry")
            .field("key", self.key())
            .field("value", self.get())
            .finish()
    }
}

impl<K: fmt::Debug, V> fmt::Debug for VacantEntry<'_, K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("VacantEntry").field(self.key()).finish()
    }
}

/// The keys and values: [`HashMap::iter`]'s.
pub struct Iter<'a, K, V> {
    slots: slice::Iter<'a, Option<Bucket<K, V>>>,
    left: usize,
}

impl<'a, K, V> Iterator for Iter<'a, K, V> {
    type Item = (&'a K, &'a V);

    fn next(&mut self) -> Option<(&'a K, &'a V)> {
        let bucket = self.slots.by_ref().find_map(Option::as_ref)?;
        self.left -= 1;
        Some((&bucket.key, &bucket.value))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.left, Some(self.left))
    }
}

impl<K, V> Clone for Iter<'_, K, V> {
    fn clone(&self) -> Self {
        Iter {
            slots: self.slots.clone(),
            left: self.left,
        }
    }
}

/// The keys and values, the values mutably: [`HashMap::iter_mut`]'s.
pub struct IterMut<'a, K, V> {
    slots: slice::IterMut<'a, Option<Bucket<K, V>>>,
    left: usize,
}

impl<'a, K, V> Iterator for IterMut<'a, K, V> {
    type Item = (&'a K, &'a mut V);

    fn next(&mut self) -> Option<(&'a K, &'a mut V)> {
        let bucket = self.slots.by_ref().find_map(Option::as_mut)?;
        self.left -= 1;
        Some((&bucket.key, &mut bucket.value))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.left, Some(self.left))
    }
}

/// The keys and values, the map consumed.
pub struct IntoIter<K, V> {
    slots: vec::IntoIter<Option<Bucket<K, V>>>,
    left: usize,
}

impl<K, V> Iterator for IntoIter<K, V> {
    type Item = (K, V);

    fn next(&mut self) -> Option<(K, V)> {
        let bucket = self.slots.by_ref().flatten().next()?;
        self.left -= 1;
        Some((bucket.key, bucket.value))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.left, Some(self.left))
    }
}

/// Every key and value, taken out: [`HashMap::drain`]'s.
pub struct Drain<'a, K, V> {
    inner: IntoIter<K, V>,
    _map: PhantomData<&'a mut HashMap<K, V>>,
}

impl<K, V> Iterator for Drain<'_, K, V> {
    type Item = (K, V);

    fn next(&mut self) -> Option<(K, V)> {
        self.inner.next()
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.inner.size_hint()
    }
}

/// The keys: [`HashMap::keys`]'s.
pub struct Keys<'a, K, V> {
    inner: Iter<'a, K, V>,
}

impl<'a, K, V> Iterator for Keys<'a, K, V> {
    type Item = &'a K;

    fn next(&mut self) -> Option<&'a K> {
        self.inner.next().map(|(key, _)| key)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.inner.size_hint()
    }
}

impl<K, V> Clone for Keys<'_, K, V> {
    fn clone(&self) -> Self {
        Keys {
            inner: self.inner.clone(),
        }
    }
}

/// The values: [`HashMap::values`]'s.
pub struct Values<'a, K, V> {
    inner: Iter<'a, K, V>,
}

impl<'a, K, V> Iterator for Values<'a, K, V> {
    type Item = &'a V;

    fn next(&mut self) -> Option<&'a V> {
        self.inner.next().map(|(_, value)| value)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.inner.size_hint()
    }
}

impl<K, V> Clone for Values<'_, K, V> {
    fn clone(&self) -> Self {
        Values {
            inner: self.inner.clone(),
        }
    }
}

/// The values, mutably: [`HashMap::values_mut`]'s.
pub struct ValuesMut<'a, K, V> {
    inner: IterMut<'a, K, V>,
}

impl<'a, K, V> Iterator for ValuesMut<'a, K, V> {
    type Item = &'a mut V;

    fn next(&mut self) -> Option<&'a mut V> {
        self.inner.next().map(|(_, value)| value)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.inner.size_hint()
    }
}

/// The keys, the map consumed: [`HashMap::into_keys`]'s.
pub struct IntoKeys<K, V> {
    inner: IntoIter<K, V>,
}

impl<K, V> Iterator for IntoKeys<K, V> {
    type Item = K;

    fn next(&mut self) -> Option<K> {
        self.inner.next().map(|(key, _)| key)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.inner.size_hint()
    }
}

/// The values, the map consumed: [`HashMap::into_values`]'s.
pub struct IntoValues<K, V> {
    inner: IntoIter<K, V>,
}

impl<K, V> Iterator for IntoValues<K, V> {
    type Item = V;

    fn next(&mut self) -> Option<V> {
        self.inner.next().map(|(_, value)| value)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.inner.size_hint()
    }
}

/// `ExactSizeIterator`, `FusedIterator` and a `Debug` that names the
/// iterator, for each iterator above.
macro_rules! iterator_traits {
    ($($name:ident<$($lifetime:lifetime,)? K, V>),* $(,)?) => {$(
        impl<K, V> ExactSizeIterator for $name<$($lifetime,)? K, V> {}
        impl<K, V> FusedIterator for $name<$($lifetime,)? K, V> {}
        impl<K, V> fmt::Debug for $name<$($lifetime,)? K, V> {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_struct(stringify!($name))
                    .field("len", &self.size_hint().0)
                    .finish_non_exhaustive()
            }
        }
    )*};
}

iterator_traits!(
    Iter<'_, K, V>,
    IterMut<'_, K, V>,
    IntoIter<K, V>,
    Drain<'_, K, V>,
    Keys<'_, K, V>,
    Values<'_, K, V>,
    ValuesMut<'_, K, V>,
    IntoKeys<K, V>,
    IntoValues<K, V>,
);

#[cfg(test)]
mod tests;
