//! Several segments' records in sequence order, each segment read only once
//! the order reaches it and dropped when its last record is given.
//!
//! A reader that prints the whole log needs every record once, in sequence
//! order. Reading every segment first and sorting holds the whole store in
//! memory, several times its bytes on disk as records. But a segment's header
//! says the sequence number its first record has, and a segment's records
//! are in order, so the order can be had by merging: a segment is read when
//! the next record to give could be its own, and let go when it is spent.
//! What is held at once is then the segments whose sequence ranges overlap,
//! one per class of segment being written at a time, however many segments
//! the store keeps.

use alloc::vec::{IntoIter, Vec};

use crate::record::Record;

/// A segment being given: its next record and the rest.
#[derive(Debug)]
struct Held {
    /// Which segment, by its place in the caller's list.
    index: usize,
    /// The next record of it to give.
    next: Record,
    /// Its records after that one.
    rest: IntoIter<Record>,
}

/// The records of a list of segments, lowest sequence number first; of two
/// records with one number, the earlier segment's first, which is the order a
/// stable sort of every segment's records one after another gives.
///
/// `read` is given a segment's place in the list and answers its records,
/// oldest first; it is called once a segment, and not before the order
/// reaches the segment's first sequence number.
pub struct InOrder<F> {
    /// The segments not read yet, as (first sequence number, place), the
    /// next one to read last.
    waiting: Vec<(u64, usize)>,
    /// The segments read and not spent.
    held: Vec<Held>,
    /// What reads a segment.
    read: F,
    /// The most segments held at once so far.
    most: usize,
}

impl<F> core::fmt::Debug for InOrder<F> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("InOrder")
            .field("waiting", &self.waiting)
            .field("held", &self.held.len())
            .field("most", &self.most)
            .finish_non_exhaustive()
    }
}

impl<F: FnMut(usize) -> Vec<Record>> InOrder<F> {
    /// The merge of the segments whose first sequence numbers are `firsts`,
    /// in the list's order. A segment whose header's number is higher than a
    /// record it holds is still given whole, its early records late.
    pub fn new(firsts: &[u64], read: F) -> Self {
        let mut waiting: Vec<(u64, usize)> = firsts.iter().copied().zip(0..).collect();
        waiting.sort_unstable_by_key(|&order| core::cmp::Reverse(order));
        InOrder {
            waiting,
            held: Vec::new(),
            read,
            most: 0,
        }
    }

    /// The most segments whose records were held at one time so far.
    #[must_use]
    pub fn most_held(&self) -> usize {
        self.most
    }

    /// Read the next waiting segment if a record of it could come before
    /// `lowest`, the next record held; whether one was read.
    fn read_one_before(&mut self, lowest: Option<(u64, usize)>) -> bool {
        let Some(&next) = self.waiting.last() else {
            return false;
        };
        if lowest.is_some_and(|lowest| lowest < next) {
            return false;
        }
        let _ = self.waiting.pop();
        let mut rest = (self.read)(next.1).into_iter();
        if let Some(first) = rest.next() {
            self.held.push(Held {
                index: next.1,
                next: first,
                rest,
            });
            self.most = self.most.max(self.held.len());
        }
        true
    }
}

impl<F: FnMut(usize) -> Vec<Record>> Iterator for InOrder<F> {
    type Item = Record;

    fn next(&mut self) -> Option<Record> {
        loop {
            let lowest = self
                .held
                .iter()
                .map(|held| (held.next.seqnum, held.index))
                .min();
            if self.read_one_before(lowest) {
                continue;
            }
            let (_, index) = lowest?;
            let at = self.held.iter().position(|held| held.index == index)?;
            let held = self.held.get_mut(at)?;
            return Some(match held.rest.next() {
                Some(after) => core::mem::replace(&mut held.next, after),
                None => self.held.swap_remove(at).next,
            });
        }
    }
}
