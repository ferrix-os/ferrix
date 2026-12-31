//! What a queue's tree holds: an entity, whichever class's queue it is on. The fair
//! queue is beside it in the crate's root, and a kernel of another class runs none of
//! that.

use crate::tree::Key;

/// One entity, while it is on a queue.
#[derive(Debug)]
pub(crate) struct Entity<T> {
    /// The caller's name for it.
    pub(crate) id: u64,
    /// Its share of the CPU.
    pub(crate) weight: u32,
    /// Virtual nanoseconds of service, advancing at `NICE_0_WEIGHT / weight`
    /// times the rate it runs.
    pub(crate) vruntime: u64,
    /// Where its current request ends, in virtual time.
    pub(crate) deadline: u64,
    /// Real nanoseconds it has run for.
    pub(crate) sum_exec: u64,
    /// The slice it asks for, or zero for the queue's: [`crate::EntityState::request_ns`].
    pub(crate) request_ns: u64,
    /// The caller's data: always there while the entity is on a queue, and
    /// taken out as it leaves, so that the slot it came in goes back empty.
    pub(crate) payload: Option<T>,
}

impl<T> Entity<T> {
    /// Where it sorts in the tree.
    pub(crate) const fn key(&self) -> Key {
        Key {
            deadline: self.deadline,
            id: self.id,
        }
    }
}
