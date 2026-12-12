//! Sets using the same table and random keys as `HashMap`.
use super::{
    HashMap,
    hash_map::{IntoKeys, Keys},
};
use crate::hash::RandomState;
use core::{
    borrow::Borrow,
    fmt,
    hash::{BuildHasher, Hash},
};

/// An unordered set of unique keys.
#[derive(Clone)]
pub struct HashSet<T, S = RandomState>(HashMap<T, (), S>);

impl<T> HashSet<T> {
    /// An empty set.
    #[must_use]
    pub fn new() -> Self {
        Self(HashMap::new())
    }
    /// An empty set with room for at least capacity items.
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self(HashMap::with_capacity(capacity))
    }
}

impl<T, S> HashSet<T, S> {
    /// An empty set with the specified hash builder.
    pub const fn with_hasher(hasher: S) -> Self {
        Self(HashMap::with_hasher(hasher))
    }
    /// Number of members.
    pub fn len(&self) -> usize {
        self.0.len()
    }
    /// Whether there are no members.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// All members in unspecified order.
    pub fn iter(&self) -> Keys<'_, T, ()> {
        self.0.keys()
    }
    /// Remove all members.
    pub fn clear(&mut self) {
        self.0.clear();
    }
    /// Number of members that fit without reallocating.
    pub fn capacity(&self) -> usize {
        self.0.capacity()
    }
}

impl<T: Eq + Hash, S: BuildHasher> HashSet<T, S> {
    /// Add a key and return whether it was new.
    pub fn insert(&mut self, value: T) -> bool {
        self.0.insert(value, ()).is_none()
    }
    /// Test membership.
    pub fn contains<Q: Eq + Hash + ?Sized>(&self, key: &Q) -> bool
    where
        T: Borrow<Q>,
    {
        self.0.contains_key(key)
    }
    /// Remove a member and return whether it was present.
    pub fn remove<Q: Eq + Hash + ?Sized>(&mut self, key: &Q) -> bool
    where
        T: Borrow<Q>,
    {
        self.0.remove(key).is_some()
    }
    /// Member equal to the provided key.
    pub fn get<Q: Eq + Hash + ?Sized>(&self, key: &Q) -> Option<&T>
    where
        T: Borrow<Q>,
    {
        self.0.get_key_value(key).map(|pair| pair.0)
    }
}

impl<T: fmt::Debug, S> fmt::Debug for HashSet<T, S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.iter()).finish()
    }
}
impl<T, S: Default> Default for HashSet<T, S> {
    fn default() -> Self {
        Self(HashMap::default())
    }
}
impl<T: Hash + Eq, S: BuildHasher> PartialEq for HashSet<T, S> {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}
impl<T: Hash + Eq, S: BuildHasher> Eq for HashSet<T, S> {}
impl<T: Hash + Eq, S: BuildHasher> Extend<T> for HashSet<T, S> {
    fn extend<I: IntoIterator<Item = T>>(&mut self, iter: I) {
        self.0.extend(iter.into_iter().map(|value| (value, ())));
    }
}
impl<T: Hash + Eq, S: BuildHasher + Default> FromIterator<T> for HashSet<T, S> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        let mut set = Self::default();
        set.extend(iter);
        set
    }
}
impl<T: Hash + Eq, const N: usize> From<[T; N]> for HashSet<T> {
    fn from(values: [T; N]) -> Self {
        values.into_iter().collect()
    }
}
impl<'a, T, S> IntoIterator for &'a HashSet<T, S> {
    type Item = &'a T;
    type IntoIter = Keys<'a, T, ()>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}
impl<T, S> IntoIterator for HashSet<T, S> {
    type Item = T;
    type IntoIter = IntoKeys<T, ()>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_keys()
    }
}
