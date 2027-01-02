//! The partition manager's one request for the partitions that are not safety partitions,
//! and what the kernel tells it first (`docs/microkernel/FIRST-PROCESS.md` §3.1). Bytes
//! alone, little-endian and of fixed width; no handle goes with either.
//!
//! ```text
//! OPEN, kernel to manager:   0  "FXPO", version u32 = 2
//!                            8  wall clock u64
//!                           16  processors u32, device facts u32
//!                           24  command line bytes u32, zero u32
//!                           32  the reserved ports' table, `lift::RESERVED_BYTES`
//!                          160  the command line, then the facts
//! ASK, manager to kernel:    0  "FXPA", version u32 = 2, count u32, flags u32
//!                           16  the file the archive begins behind, 64 bytes, NUL-padded;
//!                               empty: all of it. There is one archive, for all of them
//!                           80  `devmgr`'s image's path, 64 bytes, NUL-padded; empty: none.
//!                               Whoever is named is given every device that is not held back
//!                          144  count records of ASKED_BYTES, the first the machine's:
//!                                 0  image's path in the archive, 64 bytes, NUL-padded
//!                                64  frames u64, 0: the rest
//!                                72  start page, 4096 bytes
//! ```
//!
//! The first record's partition is the machine's: its end is the machine's end, and it has the
//! console, `devmgr`'s ends and the file server's. It alone may ask for the rest.

pub mod compose;
#[cfg(test)]
mod tests;

use crate::lift::RESERVED_BYTES;

/// OPEN's first word.
pub const OPEN_MAGIC: u32 = u32::from_le_bytes(*b"FXPO");
/// ASK's first word.
pub const ASK_MAGIC: u32 = u32::from_le_bytes(*b"FXPA");
/// The one version of both.
pub const VERSION: u32 = 2;
/// Where OPEN's reserved ports are.
pub const PORTS_AT: usize = 32;
/// Where OPEN's command line starts.
pub const LINE_AT: usize = PORTS_AT + RESERVED_BYTES;
/// Bytes before ASK's records.
pub const ASK_HEADER: usize = DEVMGR_AT + PATH_BYTES;
/// Where ASK names the file the archive begins behind.
const BEHIND_AT: usize = 16;
/// Where it names `devmgr`'s image.
const DEVMGR_AT: usize = BEHIND_AT + PATH_BYTES;
/// Bytes of a path.
pub const PATH_BYTES: usize = 64;
/// Bytes of a start page.
pub const PAGE_BYTES: usize = 4096;
/// Where a record's start page is.
const PAGE_AT: usize = PATH_BYTES + 8;
/// Bytes of a record.
pub const ASKED_BYTES: usize = PAGE_AT + PAGE_BYTES;
/// The most partitions one request names.
pub const MOST: usize = 4;
/// ASK's one flag: its partition lets the archive go once it is up, which is then charged to
/// it. For one partition alone: another would go on holding it.
pub const LETS_GO: u32 = 1;
/// Where in a start page [`Numbers`] are.
pub const NUMBERS_AT: usize = 8;

/// What is the kernel's in a start page: the numbers of the handles it put into the
/// partition's own table, the archive's length and the frames the partition may hold. The
/// kernel writes them all, every time, zero where it gives nothing, over whatever the manager
/// has there (L.object.444).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(C)]
pub struct Numbers {
    /// The partition's region.
    pub region: u32,
    /// The partition's job.
    pub job: u32,
    /// The archive, read only.
    pub archive: u32,
    /// The debug log's write handle.
    pub debug_log: u32,
    /// The console's input; the machine's partition's alone, as the next three.
    pub console: u32,
    /// `devmgr`'s channel, what was the kernel's end; 0 with no `devmgr`.
    pub devmgr: u32,
    /// The device cores' channel, `devmgr`'s requests for a driver's control channel.
    pub cores: u32,
    /// The file server's channel; 0 where the kernel has its own file systems.
    pub files: u32,
    /// The channel `netd` opens this partition's rings on; 0 with no `devmgr`.
    pub net_cores: u32,
    /// Always 0 (R2's pass-through control, `docs/microkernel/TPM-SEALED-KEYS.md` §9).
    pub never: u32,
    /// The archive's length in bytes.
    pub archive_bytes: u64,
    /// The frames the partition may hold.
    pub frames: u64,
}

impl Numbers {
    /// As the kernel writes them.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; size_of::<Numbers>()] {
        let pair = |low: u32, high: u32| u64::from(low) | u64::from(high) << 32;
        let words = [
            pair(self.region, self.job),
            pair(self.archive, self.debug_log),
            pair(self.console, self.devmgr),
            pair(self.cores, self.files),
            pair(self.net_cores, self.never),
            self.archive_bytes,
            self.frames,
        ];
        let mut out = [0; size_of::<Numbers>()];
        for (slot, word) in out.as_chunks_mut::<8>().0.iter_mut().zip(words) {
            *slot = word.to_le_bytes();
        }
        out
    }
}

/// A whole request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ask<'a> {
    /// The file the archive begins behind; empty for the whole of it.
    pub behind: &'a [u8],
    /// The path of the image that starts the drivers and is given the devices; empty for none.
    pub devmgr: &'a [u8],
    /// Whether its one partition lets the archive go ([`LETS_GO`]).
    pub lets_go: bool,
    /// The records, every one of them good.
    records: &'a [[u8; ASKED_BYTES]],
}

impl<'a> Ask<'a> {
    /// The partitions, the machine's first.
    pub fn partitions(&self) -> impl Iterator<Item = Asked<'a>> + use<'a> {
        self.records.iter().filter_map(record)
    }

    /// How many there are.
    #[must_use]
    pub const fn count(&self) -> usize {
        self.records.len()
    }
}

/// One partition asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Asked<'a> {
    /// Its image's path in the archive.
    pub image: &'a [u8],
    /// The frames it is promised; 0 for the rest.
    pub frames: u64,
    /// Its start page, but for [`Numbers`].
    pub page: &'a [u8; PAGE_BYTES],
}

/// The words OPEN begins with; the ports, the command line and the facts follow.
#[must_use]
pub fn open(wall_clock: u64, processors: u32, facts: u32, line: u32) -> [u8; PORTS_AT] {
    let mut out = [0; PORTS_AT];
    let words = [
        u64::from(OPEN_MAGIC) | u64::from(VERSION) << 32,
        wall_clock,
        u64::from(processors) | u64::from(facts) << 32,
        u64::from(line),
    ];
    for (slot, word) in out.as_chunks_mut::<8>().0.iter_mut().zip(words) {
        *slot = word.to_le_bytes();
    }
    out
}

/// The little-endian word of `N` bytes at `at`.
fn bytes_at<const N: usize>(bytes: &[u8], at: usize) -> Option<[u8; N]> {
    bytes.get(at..)?.first_chunk::<N>().copied()
}

/// The word at `at`.
fn word(bytes: &[u8], at: usize) -> Option<u32> {
    bytes_at(bytes, at).map(u32::from_le_bytes)
}

/// The path at `at`: what is before its first NUL, and nothing but NULs after that. Of
/// printable bytes alone: the kernel says it in lines of its own.
fn path(record: &[u8], at: usize) -> Option<&[u8]> {
    let field = record.get(at..at + PATH_BYTES)?;
    let end = field.iter().position(|&byte| byte == 0)?;
    let (path, rest) = field.split_at_checked(end)?;
    let good = path.iter().all(u8::is_ascii_graphic) && rest.iter().all(|&byte| byte == 0);
    good.then_some(path)
}

/// A record, or `None` for one whose path is none.
fn record(record: &[u8; ASKED_BYTES]) -> Option<Asked<'_>> {
    let asked = Asked {
        image: path(record, 0)?,
        frames: bytes_at(record, PATH_BYTES).map(u64::from_le_bytes)?,
        page: record.get(PAGE_AT..)?.first_chunk()?,
    };
    (!asked.image.is_empty()).then_some(asked)
}

/// The request `bytes` are, or `None` for any that are not one: every record is judged here.
#[must_use]
pub fn parse(bytes: &[u8]) -> Option<Ask<'_>> {
    let (count, flags) = (word(bytes, 8)? as usize, word(bytes, 12)?);
    let (records, rest) = bytes.get(ASK_HEADER..)?.as_chunks::<ASKED_BYTES>();
    let whole = word(bytes, 0)? == ASK_MAGIC
        && word(bytes, 4)? == VERSION
        && (1..=MOST).contains(&count)
        && records.len() == count
        && rest.is_empty()
        && (flags == 0 || flags == LETS_GO && count == 1);
    // The rest is the machine's partition's to ask for.
    let good = |(index, bytes)| record(bytes).is_some_and(|it| index == 0 || it.frames != 0);
    (whole && records.iter().enumerate().all(good)).then_some(Ask {
        behind: path(bytes, BEHIND_AT)?,
        devmgr: path(bytes, DEVMGR_AT)?,
        lets_go: flags == LETS_GO,
        records,
    })
}
