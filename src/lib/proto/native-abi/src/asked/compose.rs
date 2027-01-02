//! The manager's side: OPEN read, and ASK written into the buffer it has. Apart from what
//! the kernel reads, which is not this.

use super::{
    ASK_HEADER, ASK_MAGIC, ASKED_BYTES, Asked, BEHIND_AT, DEVMGR_AT, LINE_AT, OPEN_MAGIC, PAGE_AT,
    PATH_BYTES, PORTS_AT, VERSION, bytes_at, word,
};
use crate::lift::DeviceFact;

/// What the kernel says of the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Opened<'a> {
    /// Nanoseconds since the epoch at boot; 0 for none.
    pub wall_clock: u64,
    /// How many processors there are.
    pub processors: u32,
    /// The reserved ports, as a boot page holds them.
    pub ports: &'a [u8],
    /// The kernel command line.
    pub line: &'a [u8],
    /// The device facts, [`DeviceFact::BYTES`] each.
    pub facts: &'a [u8],
}

/// OPEN's fields, or `None` for any other bytes.
#[must_use]
pub fn opened(bytes: &[u8]) -> Option<Opened<'_>> {
    let (facts, line) = (word(bytes, 20)? as usize, word(bytes, 24)? as usize);
    let (line, facts_from) = (
        bytes.get(LINE_AT..LINE_AT.checked_add(line)?)?,
        LINE_AT.checked_add(line)?,
    );
    let said = word(bytes, 0)? == OPEN_MAGIC
        && word(bytes, 4)? == VERSION
        && word(bytes, 28)? == 0
        && bytes.len() == facts_from.checked_add(facts.checked_mul(DeviceFact::BYTES)?)?;
    said.then_some(Opened {
        wall_clock: bytes_at(bytes, 8).map(u64::from_le_bytes)?,
        processors: word(bytes, 16)?,
        ports: bytes.get(PORTS_AT..LINE_AT)?,
        line,
        facts: bytes.get(facts_from..)?,
    })
}

/// Write `path` at `at`, zeros after it. `None` for one too long for its field: one NUL at
/// the least is where a reader ends it.
fn path(out: &mut [u8], at: usize, path: &[u8]) -> Option<()> {
    let field = out.get_mut(at..at + PATH_BYTES)?;
    if path.len() >= PATH_BYTES {
        return None;
    }
    field.fill(0);
    field.get_mut(..path.len())?.copy_from_slice(path);
    Some(())
}

/// Write the header of an ASK for `count` partitions whose archive begins behind the file
/// `behind` and whose drivers the image at `devmgr` starts, and answer the message's length.
pub fn header(
    out: &mut [u8],
    count: usize,
    (behind, devmgr): (&[u8], &[u8]),
    lets_go: bool,
) -> Option<usize> {
    let words = [
        ASK_MAGIC,
        VERSION,
        u32::try_from(count).ok()?,
        u32::from(lets_go),
    ];
    let head = out.get_mut(..BEHIND_AT)?;
    for (slot, word) in head.as_chunks_mut::<4>().0.iter_mut().zip(words) {
        *slot = word.to_le_bytes();
    }
    path(out, BEHIND_AT, behind)?;
    path(out, DEVMGR_AT, devmgr)?;
    Some(ASK_HEADER + count * ASKED_BYTES)
}

/// Write record `index` of an ASK. `None` for a path too long for its field, or no room.
pub fn record(out: &mut [u8], index: usize, asked: &Asked<'_>) -> Option<()> {
    let from = ASK_HEADER + index * ASKED_BYTES;
    let record = out.get_mut(from..from + ASKED_BYTES)?;
    path(record, 0, asked.image)?;
    record
        .get_mut(PATH_BYTES..PAGE_AT)?
        .copy_from_slice(&asked.frames.to_le_bytes());
    record.get_mut(PAGE_AT..)?.copy_from_slice(asked.page);
    Some(())
}
