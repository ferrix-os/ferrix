//! Collections: `alloc`'s, and std's [`HashMap`] and [`HashSet`].
//!
//! The hash map is this crate's own: open addressing with linear probing and
//! backward-shift deletion, in safe code, over the same [`RandomState`]
//! (SipHash-1-3, randomly keyed) std uses. No hash map is vendored in the
//! tree for native programs: `hashbrown` is in `Cargo.lock` only under a host
//! tool (`docs/certification/SOUP.md` lists it as one), and bringing it into
//! a program's runtime is a dependency decision of its own.
//!
//! [`RandomState`]: crate::hash::RandomState

pub mod hash_map;
pub mod hash_set;

pub use alloc_crate::collections::{
    BTreeMap, BTreeSet, BinaryHeap, LinkedList, TryReserveError, VecDeque, binary_heap, btree_map,
    btree_set, linked_list, vec_deque,
};
pub use hash_map::HashMap;
pub use hash_set::HashSet;
