//! How a starter in `linuxd`'s place hands Linux its start (`docs/microkernel/NINIT.md` §3.3),
//! and how it finds Linux's image in an archive it reads in pieces.
//!
//! **The hand-over** is one message: the start page as the kernel wrote it, but that where
//! its [`Numbers`] has a handle's number there is a 1, and the handles themselves in the order
//! of [`named`]. A number is good in one table alone, so the one who reads the message says
//! what the numbers are ([`taken`]): those its own read answered.

#![no_std]
#![forbid(unsafe_code)]

use ferrix_cpio::{FileType, MAX_ENTRIES};
use ferrix_native_abi::asked::{NUMBERS_AT, Numbers, PAGE_BYTES};
use ferrix_native_abi::handle::Handle;

#[cfg(test)]
mod tests;

/// The most handles a start page names.
pub const MOST_HANDLES: usize = 9;

/// The handles `numbers` names, zero for none, in the order they are handed on.
#[must_use]
pub const fn named(numbers: &Numbers) -> [u32; MOST_HANDLES] {
    [
        numbers.region,
        numbers.job,
        numbers.archive,
        numbers.debug_log,
        numbers.console,
        numbers.devmgr,
        numbers.cores,
        numbers.files,
        numbers.net_cores,
    ]
}

/// `numbers` with `handles` in the places of [`named`], and nothing where it names none.
const fn with(numbers: &Numbers, handles: [u32; MOST_HANDLES]) -> Numbers {
    let [
        region,
        job,
        archive,
        debug_log,
        console,
        devmgr,
        cores,
        files,
        net_cores,
    ] = handles;
    Numbers {
        region,
        job,
        archive,
        debug_log,
        console,
        devmgr,
        cores,
        files,
        net_cores,
        never: 0,
        archive_bytes: numbers.archive_bytes,
        frames: numbers.frames,
    }
}

/// The message's bytes: `page` with a 1 for each handle `numbers` names, and its two figures.
#[must_use]
pub fn message(page: &[u8; PAGE_BYTES], numbers: &Numbers) -> [u8; PAGE_BYTES] {
    let marks = with(numbers, named(numbers).map(|number| u32::from(number != 0)));
    written(page, &marks)
}

/// `page` with `numbers` over its own.
#[must_use]
pub fn written(page: &[u8; PAGE_BYTES], numbers: &Numbers) -> [u8; PAGE_BYTES] {
    let mut out = *page;
    for (slot, byte) in out.iter_mut().skip(NUMBERS_AT).zip(numbers.to_bytes()) {
        *slot = byte;
    }
    out
}

/// The numbers in `page`: what [`Numbers::to_bytes`] wrote there.
#[must_use]
pub fn given(page: &[u8; PAGE_BYTES]) -> Numbers {
    let mut words = [0_u64; size_of::<Numbers>() / 8];
    let bytes = page.get(NUMBERS_AT..).unwrap_or(&[]);
    for (word, eight) in words.iter_mut().zip(bytes.as_chunks::<8>().0) {
        *word = u64::from_le_bytes(*eight);
    }
    let [a, b, c, d, e, archive_bytes, frames] = words;
    let (low, high) = (|pair: u64| pair as u32, |pair: u64| (pair >> 32) as u32);
    Numbers {
        region: low(a),
        job: high(a),
        archive: low(b),
        debug_log: high(b),
        console: low(c),
        devmgr: high(c),
        cores: low(d),
        files: high(d),
        net_cores: low(e),
        never: high(e),
        archive_bytes,
        frames,
    }
}

/// The numbers of a page that came with `handles`, `marked` being the numbers in it: each
/// mark takes the next handle. `None` for a mark that is none, and unless each handle has its
/// mark and each mark its handle.
#[must_use]
pub fn taken(marked: &Numbers, handles: &[Handle]) -> Option<Numbers> {
    let mut left = handles.iter();
    let mut numbers = [0; MOST_HANDLES];
    for (number, mark) in numbers.iter_mut().zip(named(marked)) {
        *number = match mark {
            0 => 0,
            1 => left.next().filter(|handle| handle.0 != 0)?.0,
            _ => return None,
        };
    }
    (left.next().is_none() && marked.never == 0).then_some(with(marked, numbers))
}

/// Where in an archive a file's bytes are.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Found {
    /// The first of them.
    pub at: usize,
    /// How many.
    pub length: usize,
}

/// The regular file called `name` in an archive of `total` bytes, of which `read` fills a
/// buffer from an offset; `part` holds [`ferrix_cpio::MAX_HEAD`] bytes. `None` if there is
/// none, or nothing could be read, or the archive is malformed before it.
pub fn find(
    total: usize,
    name: &str,
    part: &mut [u8],
    mut read: impl FnMut(usize, &mut [u8]) -> bool,
) -> Option<Found> {
    let mut offset = 0;
    for _ in 0..MAX_ENTRIES {
        let left = total.checked_sub(offset)?;
        let length = left.min(part.len());
        let here = part.get_mut(..length)?;
        if !read(offset, here) {
            return None;
        }
        let head = ferrix_cpio::head_at(here, offset, total).ok()??;
        if head.entry.name == name && head.entry.file_type() == FileType::Regular {
            return Some(Found {
                at: head.data_at,
                length: head.data_len,
            });
        }
        offset = head.next;
    }
    None
}

/// Bytes of a page.
const PAGE: u64 = 4096;

/// The frames a loaded `image`'s segments take, each of its own pages.
#[must_use]
pub fn frames_of(image: &ferrix_elf::Elf<'_>) -> u64 {
    image
        .loadable()
        .map(|segment| {
            let end = segment.vaddr.saturating_add(segment.memsz);
            end.div_ceil(PAGE).saturating_sub(segment.vaddr / PAGE)
        })
        .fold(0, u64::saturating_add)
}
