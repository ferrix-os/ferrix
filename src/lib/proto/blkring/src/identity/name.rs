//! A disk's name and the numbers it stands for.

use super::*;

/// The disk index a HELLO `name` denotes: `vda` is 0, `vdz` 25, `vdaa` 26,
/// `vdzzz` 18277.
///
/// `None` unless the name is `vd`, then one to three lowercase ASCII letters,
/// then only NUL bytes — which is also the check the kernel refuses a
/// malformed name by.
#[must_use]
pub fn disk_index(name: &[u8; NAME_BYTES]) -> Option<u32> {
    let [b'v', b'd', first, second, third, 0, 0, 0] = *name else {
        return None;
    };
    let letters = match (second, third) {
        (0, 0) => 1,
        (0, _) => return None,
        (_, 0) => 2,
        _ => 3,
    };
    let mut index = 0_u32;
    for letter in [first, second, third].into_iter().take(letters) {
        if !letter.is_ascii_lowercase() {
            return None;
        }
        // Each digit is 1 to 26, and three of them stay below 2^15.
        index = index * 26 + u32::from(letter - b'a') + 1;
    }
    // A name has at least one letter, so `index` is at least 1.
    Some(index - 1)
}

/// The minor of the whole disk `index` denotes: `index × 16`.
///
/// `None` past [`MAX_DISK_INDEX`], which no name can denote.
#[must_use]
pub const fn whole_disk_minor(index: u32) -> Option<u32> {
    if index > MAX_DISK_INDEX {
        None
    } else {
        Some(index * MINORS_PER_DISK)
    }
}

/// A well-formed disk name: `vd` and one to three lowercase letters.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct DiskName([u8; NAME_BYTES]);

impl DiskName {
    /// Check HELLO's name bytes.
    #[must_use]
    pub fn new(bytes: [u8; NAME_BYTES]) -> Option<Self> {
        disk_index(&bytes).map(|_| DiskName(bytes))
    }

    /// The name of disk `index`, as Linux's `virtblk_name_format` writes it:
    /// `vda` for 0, `vdaa` for 26. `None` past [`MAX_DISK_INDEX`].
    #[must_use]
    pub fn for_index(index: u32) -> Option<Self> {
        if index > MAX_DISK_INDEX {
            return None;
        }
        // Least significant letter first; at most three, since the index is
        // in range.
        let mut letters = [0_u8; 3];
        let mut len = 0;
        let mut rest = index;
        for slot in &mut letters {
            // `rest % 26` is below 26.
            *slot = b'a' + (rest % 26) as u8;
            len += 1;
            match (rest / 26).checked_sub(1) {
                Some(next) => rest = next,
                None => break,
            }
        }
        let [low, middle, high] = letters;
        let bytes = match len {
            1 => [b'v', b'd', low, 0, 0, 0, 0, 0],
            2 => [b'v', b'd', middle, low, 0, 0, 0, 0],
            _ => [b'v', b'd', high, middle, low, 0, 0, 0],
        };
        Some(DiskName(bytes))
    }

    /// The bytes HELLO carries, NUL-padded.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; NAME_BYTES] {
        &self.0
    }

    /// The name without its padding, such as `"vda"`.
    #[must_use]
    pub fn as_str(&self) -> &str {
        let len = self
            .0
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(NAME_BYTES);
        self.0
            .get(..len)
            .and_then(|name| core::str::from_utf8(name).ok())
            .unwrap_or("")
    }

    /// The disk index: `vda` is 0.
    #[must_use]
    pub fn index(&self) -> u32 {
        // A `DiskName` was checked when it was made, so this always has a
        // value; zero is never reached.
        disk_index(&self.0).unwrap_or(0)
    }

    /// The whole disk's minor: [`DiskName::index`] × 16.
    #[must_use]
    pub fn minor(&self) -> u32 {
        self.index() * MINORS_PER_DISK
    }
}

impl fmt::Display for DiskName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}
