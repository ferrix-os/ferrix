//! The manager's side: NEEDS written into the buffer it has, and GIVEN read.

use super::{FILE_BYTES, GIVEN_MAGIC, HEADER, NEEDS_MAGIC, NET_BYTES, PATH_BYTES, VERSION};
use crate::asked::{compose::path, word};

/// A NEEDS being written: what it says in its header, then its files and then its nets.
#[derive(Debug)]
pub struct Writer<'b> {
    out: &'b mut [u8],
    files: u32,
    nets: u32,
}

impl<'b> Writer<'b> {
    /// Begin one in `out`, zeros after what is written.
    pub fn new(out: &'b mut [u8]) -> Self {
        out.fill(0);
        Self {
            out,
            files: 0,
            nets: 0,
        }
    }

    /// Where the next record goes.
    const fn at(&self) -> usize {
        HEADER + self.files as usize * FILE_BYTES + self.nets as usize * NET_BYTES
    }

    /// Ask for the file at `name`, as a `kind`. `None` for no room, a name too long, or one
    /// behind a unit's network.
    pub fn file(&mut self, name: &[u8], kind: u32) -> Option<()> {
        let at = self.at();
        (self.nets == 0).then_some(())?;
        path(self.out, at, name)?;
        let to = self.out.get_mut(at + PATH_BYTES..at + PATH_BYTES + 4)?;
        to.copy_from_slice(&kind.to_le_bytes());
        self.files += 1;
        Some(())
    }

    /// Ask for a unit's network pair, `declared` what it declares.
    pub fn net(&mut self, declared: &[u8; NET_BYTES]) -> Option<()> {
        let at = self.at();
        self.out
            .get_mut(at..at + NET_BYTES)?
            .copy_from_slice(declared);
        self.nets += 1;
        Some(())
    }

    /// The whole message: the promise, its scaled part and its fixed one, whether a file
    /// server is among what is started, and how many further Linux partitions there are.
    pub fn finish(
        self,
        (scaled, fixed): (u64, u64),
        server: bool,
        further: usize,
    ) -> Option<&'b [u8]> {
        let length = self.at();
        let pair = |low: u32, high: u32| u64::from(low) | u64::from(high) << 32;
        let words = [
            pair(NEEDS_MAGIC, VERSION),
            scaled,
            fixed,
            pair(self.files, self.nets),
            pair(u32::from(server), u32::try_from(further).ok()?),
        ];
        let head = self.out.get_mut(..HEADER)?;
        for (slot, word) in head.as_chunks_mut::<8>().0.iter_mut().zip(words) {
            *slot = word.to_le_bytes();
        }
        self.out.get(..length)
    }
}

/// The share GIVEN says, in bytes, or `None` for any other bytes.
#[must_use]
pub fn given(bytes: &[u8]) -> Option<u64> {
    (bytes.len() == 8 && word(bytes, 0)? == GIVEN_MAGIC).then_some(())?;
    Some(u64::from(word(bytes, 4)?) << 12)
}
