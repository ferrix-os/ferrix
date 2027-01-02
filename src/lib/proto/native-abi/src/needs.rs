//! What the partition manager needs of the kernel before it is ready, asked once, and the
//! kernel's answer (`docs/microkernel/FIRST-PROCESS.md` §9.4). Bytes alone, little-endian and of
//! fixed width; the answer alone has handles.
//!
//! ```text
//! NEEDS, manager to kernel:  0  "FXPN", version u32 = 1
//!                            8  scaled u64: bytes of promise a small machine gives a part of
//!                           16  fixed u64: bytes of promise it gives whole
//!                           24  files u32, nets u32
//!                           32  server u32: 1, a file server's two channels
//!                           36  further u32: Linux partitions beside the machine's
//!                           40  files records of FILE_BYTES: path, 64 bytes, NUL-padded; kind
//!                               u32, one of FILE_*; zero u32
//!                               nets records of NET_BYTES: a `declared` message as it goes to
//!                               netd, for each unit with a network link
//! GIVEN, kernel to manager:  0  "FXPG", share u32: the pages promised to the manager and all it
//!                               starts, or what would be where nothing is promised.
//!        its handles: each file sealed, in the order asked; a file server's two ends, the
//!        cores' and the clients'; each unit's network end, in the order asked
//! ```

pub mod compose;
#[cfg(test)]
mod tests;

use crate::asked::{self, PATH_BYTES, path, word};
use crate::declared;
use crate::types::CHANNEL_MAX_HANDLES;

/// NEEDS's first word.
pub const NEEDS_MAGIC: u32 = u32::from_le_bytes(*b"FXPN");
/// GIVEN's first word.
pub const GIVEN_MAGIC: u32 = u32::from_le_bytes(*b"FXPG");
/// The one version.
pub const VERSION: u32 = 1;
/// Bytes before the files.
pub const HEADER: usize = 40;
/// Bytes of a file's record.
pub const FILE_BYTES: usize = PATH_BYTES + 8;
/// Bytes of a unit's network declaration.
pub const NET_BYTES: usize = declared::BYTES;
/// A partition's or a unit's own program.
pub const FILE_IMAGE: u32 = 0;
/// A program a unit is handed.
pub const FILE_HANDED: u32 = 1;
/// A file a unit is handed to read: never executable.
pub const FILE_DATA: u32 = 2;

/// A whole request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Needs<'a> {
    /// Bytes of promise a small machine gives a part of.
    pub scaled: u64,
    /// Bytes of promise it gives whole.
    pub fixed: u64,
    /// Whether a file server is among what the manager starts.
    pub server: bool,
    /// How many Linux partitions there are beside the machine's.
    pub further: usize,
    files: &'a [[u8; FILE_BYTES]],
    /// What each unit with a network link declares, as it goes to `netd`.
    pub nets: &'a [[u8; NET_BYTES]],
}

impl<'a> Needs<'a> {
    /// The files to seal: each one's path and kind.
    pub fn files(&self) -> impl Iterator<Item = (&'a [u8], u32)> + use<'a> {
        self.files.iter().filter_map(file)
    }
}

/// GIVEN's bytes, for a promise of `share` bytes.
#[must_use]
pub fn answer(share: u64) -> [u8; 8] {
    (u64::from(GIVEN_MAGIC) | share >> 12 << 32).to_le_bytes()
}

/// A file's path and kind, or `None` for a record that is none.
fn file(record: &[u8; FILE_BYTES]) -> Option<(&[u8], u32)> {
    let (path, kind) = (path(record, 0)?, word(record, PATH_BYTES)?);
    let good = !path.is_empty() && kind <= FILE_DATA && word(record, PATH_BYTES + 4)? == 0;
    good.then_some((path, kind))
}

/// The request `bytes` are, or `None` for any that are not one: every record of a file is
/// judged here, that what a unit declares is a declaration, since the kernel hands it on in its
/// own name, and that the answer fits one message.
#[must_use]
pub fn parse(bytes: &[u8]) -> Option<Needs<'_>> {
    let [count, nets, server, further] = [24, 28, 32, 36].map(|at| word(bytes, at));
    let (count, nets, server, further) =
        (count? as usize, nets? as usize, server?, further? as usize);
    let long = |at: usize| asked::bytes_at(bytes, at).map(u64::from_le_bytes);
    let whole = word(bytes, 0)? == NEEDS_MAGIC
        && word(bytes, 4)? == VERSION
        && server <= 1
        && further < asked::MOST
        && further + nets <= declared::NETD_FURTHER_ENDS
        && count + 2 * server as usize + nets <= CHANNEL_MAX_HANDLES;
    if !whole {
        return None;
    }
    let (files, said) = bytes.get(HEADER..)?.split_at_checked(count * FILE_BYTES)?;
    let ((files, _), (said, rest)) = (files.as_chunks(), said.as_chunks());
    let real = |net: &[u8; NET_BYTES]| declared::Declared::parse(net).is_some();
    let good = said.len() == nets && rest.is_empty() && said.iter().all(real);
    let good = good && files.iter().all(|it| file(it).is_some());
    good.then_some(Needs {
        scaled: long(8)?,
        fixed: long(16)?,
        server: server == 1,
        further,
        files,
        nets: said,
    })
}
