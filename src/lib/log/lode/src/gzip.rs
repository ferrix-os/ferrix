//! gzip unpacked (RFC 1952): what a sender of logs or a table of networks
//! comes in.

use alloc::vec::Vec;

/// The flags of a member's header.
const CHECKED: u8 = 2;
/// It has an extra field.
const EXTRA: u8 = 4;
/// It has a name.
const NAMED: u8 = 8;
/// It has a comment.
const COMMENTED: u8 = 16;

/// `bytes`, one gzip member, unpacked into at most `most` bytes; `None` for
/// what is none, or is larger. Its checksum is not compared, its length is.
#[must_use]
pub fn unpack(bytes: &[u8], most: usize) -> Option<Vec<u8>> {
    let (head, mut rest) = bytes.split_at_checked(10)?;
    let [0x1f, 0x8b, 8, flags, ..] = *head else {
        return None;
    };
    if flags & EXTRA != 0 {
        let (length, after) = rest.split_at_checked(2)?;
        let length = length
            .iter()
            .rev()
            .fold(0, |n, &byte| n << 8 | usize::from(byte));
        rest = after.get(length..)?;
    }
    for flag in [NAMED, COMMENTED] {
        if flags & flag != 0 {
            let end = rest.iter().position(|&byte| byte == 0)?;
            rest = rest.get(end + 1..)?;
        }
    }
    if flags & CHECKED != 0 {
        rest = rest.get(2..)?;
    }
    let (packed, trailer) = rest.split_at_checked(rest.len().checked_sub(8)?)?;
    let whole = miniz_oxide::inflate::decompress_to_vec_with_limit(packed, most).ok()?;
    let length = trailer
        .iter()
        .skip(4)
        .rev()
        .fold(0_u32, |n, &byte| n << 8 | u32::from(byte));
    (u32::try_from(whole.len()).ok()? == length).then_some(whole)
}
