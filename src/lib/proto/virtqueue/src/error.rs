//! What a queue refuses, in a file of its own: a kernel that runs no queue still
//! names it.

/// Everything that can go wrong in a virtqueue.
///
/// The variants fall into two groups and the difference matters to a caller.
/// [`QueueError::EmptyChain`], [`QueueError::ChainTooLong`] and
/// [`QueueError::OutOfDescriptors`] are ordinary conditions a driver handles by
/// waiting or by splitting the request. The rest mean shared memory says
/// something impossible, which is a broken device or an attack, and the only
/// safe response is to stop using the queue and reset it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum QueueError {
    /// The queue size was zero, was not a power of two, or was above
    /// [`crate::MAX_QUEUE_SIZE`].
    BadQueueSize,
    /// A chain was requested with no buffers in it. There is nothing to
    /// publish, and an empty chain has no head index to name.
    EmptyChain,
    /// The chain has more buffers than the queue has descriptors, so it could
    /// never be satisfied however long the caller waits.
    ChainTooLong,
    /// The free list cannot cover this chain right now. Complete something and
    /// try again.
    OutOfDescriptors,
    /// An index read out of shared memory names a descriptor the queue does not
    /// have.
    DescriptorOutOfRange,
    /// Walking a descriptor chain visited more descriptors than the queue has,
    /// which means the `next` links form a cycle.
    ChainCycle,
    /// A used entry named a descriptor that is not the head of a chain
    /// currently in flight: one already completed, one on the free list, or one
    /// in the middle of another chain.
    NotAChainHead,
    /// `used.idx` moved backwards, or forwards by more than the queue can hold.
    /// Either way the driver has lost track of which entries it has seen.
    UsedIndexJumped,
    /// `avail.idx` moved backwards, or forwards by more than the queue can
    /// hold. The device-side mirror of [`QueueError::UsedIndexJumped`].
    AvailableIndexJumped,
    /// The caller's output slice is too short for the chain being read.
    OutputTooSmall,
    /// Freeing a chain reached a descriptor already on the free list, or would
    /// have made more descriptors free than the queue has. The device changed
    /// the chain's links after it was validated.
    FreeListCorrupt,
}
