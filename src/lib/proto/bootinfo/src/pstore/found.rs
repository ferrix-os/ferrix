//! The loader's half and a reader's: where the region goes, the header a loader
//! writes, and what the previous boot left in it. The kernel only checks the header
//! and writes, in [`super`].

use super::*;

/// A fresh header for a ring of `capacity` bytes written by boot `sequence`:
/// nothing recorded yet.
#[must_use]
pub fn encode(capacity: u64, sequence: u64) -> [u8; HEADER_BYTES] {
    let mut header = [0u8; HEADER_BYTES];
    let fields: [(usize, &[u8]); 5] = [
        (0, &MAGIC),
        (8, &VERSION.to_le_bytes()),
        (12, &(HEADER as u32).to_le_bytes()),
        (16, &capacity.to_le_bytes()),
        (24, &sequence.to_le_bytes()),
    ];
    for (at, bytes) in fields {
        put(&mut header, at, bytes);
    }
    let crc = crc32c(header.get(..CHECKED).unwrap_or_default());
    put(&mut header, CHECKED, &crc.to_le_bytes());
    header
}

/// Copy `bytes` into `header` at `at`, where they fit.
pub(super) fn put(header: &mut [u8], at: usize, bytes: &[u8]) {
    if let Some(field) = header.get_mut(at..at.saturating_add(bytes.len())) {
        field.copy_from_slice(bytes);
    }
}

/// How a found region's boot ended, as its stop word says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ended {
    /// A version-1 header, which has no stop word.
    NotKept,
    /// The word is 0: the kernel never said it stopped.
    NoneRecorded,
    /// A stop the list names.
    Stopped(Stop),
    /// A whole word whose code the list does not name: a newer kernel's.
    Unknown(u32),
    /// A word whose halves do not match.
    Damaged(u64),
}

/// Judge a stop word.
#[must_use]
pub const fn ended(word: u64) -> Ended {
    if word == 0 {
        return Ended::NoneRecorded;
    }
    let code = word as u32;
    if (word >> 32) as u32 != !code || code == 0 {
        return Ended::Damaged(word);
    }
    match Stop::of(code) {
        Some(stop) => Ended::Stopped(stop),
        None => Ended::Unknown(code),
    }
}

impl core::fmt::Display for Ended {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Ended::NotKept => f.write_str("unknown, an older kernel's header"),
            Ended::NoneRecorded => f.write_str(
                "no stop recorded: a hang, a watchdog or a reset from outside the kernel",
            ),
            Ended::Stopped(stop) => f.write_str(stop.says()),
            Ended::Unknown(code) => write!(f, "unknown code {code} (a newer kernel's)"),
            Ended::Damaged(word) => write!(f, "its stop word is damaged ({word:#x})"),
        }
    }
}

impl Found {
    /// How its boot ended.
    #[must_use]
    pub const fn ended(&self) -> Ended {
        if self.version == VERSION_1 {
            Ended::NotKept
        } else {
            ended(self.stop)
        }
    }

    /// How many bytes of the ring are text: the last `written`, or the last
    /// `capacity - 1` once it went round, the slot of the place being
    /// claimed being in flight (as in the kernel's own log ring).
    #[must_use]
    pub const fn kept(&self) -> u64 {
        let most = self.capacity.saturating_sub(1);
        if self.written < most {
            self.written
        } else {
            most
        }
    }
}

/// The frame an entry names, if its halves match.
#[must_use]
pub const fn table_frame(word: u64) -> Option<u32> {
    let frame = word as u32;
    if (word >> 32) as u32 == !frame {
        Some(frame)
    } else {
        None
    }
}

/// The frames a version-3 header's bad-frame table names, in slot order,
/// the damaged entries left out: at most [`TABLE_ENTRIES`], however high
/// the count. None for an older version, which has no table.
pub fn bad_frames<'a>(
    header: &'a [u8; HEADER_BYTES],
    found: &Found,
) -> impl Iterator<Item = u32> + 'a {
    let count = if found.version == VERSION {
        usize::try_from(u64_at(header, TABLE_COUNT_OFFSET))
            .unwrap_or(usize::MAX)
            .min(TABLE_ENTRIES)
    } else {
        0
    };
    (0..count).filter_map(move |slot| table_frame(u64_at(header, TABLE_OFFSET + slot * 8)))
}

/// Whose rules a machine-check bank's record is read by, for [`left_page`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BankRules {
    /// Intel's: `MISCV` and a physical address of page grain or finer.
    Intel,
    /// AMD's: the poison bit.
    Amd,
}

/// `MCi_STATUS`: the record is valid.
pub(super) const BANK_VAL: u64 = 1 << 63;

/// `MCi_STATUS`: uncorrected.
pub(super) const BANK_UC: u64 = 1 << 61;

/// `MCi_STATUS`: `MCi_MISC` holds something.
pub(super) const BANK_MISCV: u64 = 1 << 59;

/// `MCi_STATUS`: `MCi_ADDR` holds the address.
pub(super) const BANK_ADDRV: u64 = 1 << 58;

/// AMD's `MCA_STATUS`: the error is in poisoned data.
pub(super) const BANK_POISON: u64 = 1 << 43;

/// The page of an uncorrected record left in a machine-check bank that the
/// loader keeps out of the next boot (`docs/MACHINE-CHECK-RESTART.md` §2.7),
/// as a frame number: a valid, uncorrected record with a usable address --
/// Intel's with `MISCV` and `MCi_MISC` naming a physical address (mode 2)
/// of grain 12 bits or finer, AMD's with the poison bit -- and a frame that
/// fits 32 bits. `None` for anything else.
#[must_use]
pub const fn left_page(rules: BankRules, status: u64, address: u64, misc: u64) -> Option<u32> {
    if status & (BANK_VAL | BANK_UC | BANK_ADDRV) != (BANK_VAL | BANK_UC | BANK_ADDRV) {
        return None;
    }
    let usable = match rules {
        BankRules::Intel => {
            status & BANK_MISCV != 0 && (misc >> 6) & 0b111 == 2 && misc & 0x3f <= 12
        }
        BankRules::Amd => status & BANK_POISON != 0,
    };
    let frame = address >> 12;
    if usable && frame <= u32::MAX as u64 {
        Some(frame as u32)
    } else {
        None
    }
}

/// Where the region goes, given the conventional memory the firmware's map
/// describes as `(base, len)` ranges in any order, and the end of the direct
/// map: the lowest [`ALIGN`]ed address at least [`PREFERRED_ABOVE_LOWEST`]
/// above the lowest conventional byte rounded down to [`ALIGN`], whose `len`
/// bytes lie inside one range and end at or below `direct_end`; if there is
/// none, the same with [`ABOVE_LOWEST`]. The same map gives the same address,
/// which is how the next boot finds it again with nothing stored.
pub fn choose(
    conventional: impl IntoIterator<Item = (u64, u64)> + Clone,
    direct_end: u64,
    len: u64,
) -> Option<u64> {
    let lowest = conventional
        .clone()
        .into_iter()
        .filter(|&(_, size)| size != 0)
        .map(|(base, _)| base)
        .min()?;
    let lowest = lowest & !(ALIGN - 1);
    lowest_fit(
        conventional.clone(),
        lowest.checked_add(PREFERRED_ABOVE_LOWEST)?,
        direct_end,
        len,
    )
    .or_else(|| {
        lowest_fit(
            conventional,
            lowest.checked_add(ABOVE_LOWEST)?,
            direct_end,
            len,
        )
    })
}

/// The lowest [`ALIGN`]ed address at or above `floor` whose `len` bytes lie
/// inside one of the `conventional` ranges and end at or below `direct_end`.
pub(super) fn lowest_fit(
    conventional: impl IntoIterator<Item = (u64, u64)>,
    floor: u64,
    direct_end: u64,
    len: u64,
) -> Option<u64> {
    conventional
        .into_iter()
        .filter_map(|(base, size)| {
            let end = base.checked_add(size)?.min(direct_end);
            let start = align_up(base.max(floor))?;
            (start.checked_add(len)? <= end).then_some(start)
        })
        .min()
}

/// `at` rounded up to [`ALIGN`].
pub(super) const fn align_up(at: u64) -> Option<u64> {
    match at.checked_add(ALIGN - 1) {
        Some(up) => Some(up & !(ALIGN - 1)),
        None => None,
    }
}

/// The text a found region holds, in order: the bytes from the oldest kept
/// to the newest, read out of the ring.
#[derive(Clone, Copy, Debug)]
pub struct Text<'a> {
    /// The older part, from the oldest kept byte to the end of the ring.
    first: &'a [u8],
    /// The newer part, from the start of the ring.
    second: &'a [u8],
    /// Whether older bytes were overwritten, so the first line is only the
    /// end of one.
    cut: bool,
}

impl<'a> Text<'a> {
    /// The text of `ring`, `found.capacity` bytes, as `found` describes it.
    /// A ring of another length has none.
    #[must_use]
    pub fn of(ring: &'a [u8], found: &Found) -> Text<'a> {
        let none = Text {
            first: &[],
            second: &[],
            cut: false,
        };
        if ring.len() as u64 != found.capacity || found.capacity == 0 {
            return none;
        }
        let kept = found.kept();
        let oldest = found.written.saturating_sub(kept);
        let start = (oldest % found.capacity) as usize;
        let count = kept as usize;
        let tail = ring.len().saturating_sub(start);
        let cut = oldest != 0;
        if count <= tail {
            Text {
                first: ring
                    .get(start..start.saturating_add(count))
                    .unwrap_or_default(),
                second: &[],
                cut,
            }
        } else {
            Text {
                first: ring.get(start..).unwrap_or_default(),
                second: ring.get(..count.saturating_sub(tail)).unwrap_or_default(),
                cut,
            }
        }
    }

    /// Its length in bytes.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.first.len().saturating_add(self.second.len())
    }

    /// Whether it holds nothing.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The byte at `at`, from the oldest.
    #[must_use]
    pub fn at(&self, at: usize) -> Option<u8> {
        match self.first.get(at) {
            Some(&byte) => Some(byte),
            None => self.second.get(at.checked_sub(self.first.len())?).copied(),
        }
    }

    /// Its two parts, oldest first: what a writer copies out.
    #[must_use]
    pub const fn parts(&self) -> (&'a [u8], &'a [u8]) {
        (self.first, self.second)
    }

    /// The lines of the text as `(start, end)` byte places, the newline
    /// excluded; a first line cut by the ring's wrap is skipped, as it is
    /// only part of one.
    fn lines(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        let mut start = 0;
        let mut skip = self.cut;
        (0..self.len()).filter_map(move |at| {
            if self.at(at) != Some(b'\n') {
                return None;
            }
            let line = (start, at);
            start = at.saturating_add(1);
            (!core::mem::take(&mut skip)).then_some(line)
        })
    }

    /// The last whole line starting with `marker`, the marker left off.
    #[must_use]
    pub fn last_line_after(&self, marker: &[u8]) -> Option<(usize, usize)> {
        self.lines()
            .filter(|&(start, end)| {
                end.saturating_sub(start) >= marker.len()
                    && marker
                        .iter()
                        .enumerate()
                        .all(|(index, &byte)| self.at(start.saturating_add(index)) == Some(byte))
            })
            .last()
            .map(|(start, end)| (start.saturating_add(marker.len()), end))
    }

    /// The last line that is not empty or blanks only, the newline-less tail
    /// included.
    #[must_use]
    pub fn last_line(&self) -> Option<(usize, usize)> {
        let mut end = self.len();
        while end > 0 && matches!(self.at(end.saturating_sub(1)), Some(b'\n' | b'\r' | b' ')) {
            end -= 1;
        }
        if end == 0 {
            return None;
        }
        let mut start = end;
        while start > 0 && self.at(start.saturating_sub(1)) != Some(b'\n') {
            start -= 1;
        }
        Some((start, end))
    }

    /// The bytes from `start` to `end`, at most `most` of them, each as
    /// [`shown`] prints it, into `out`, with every `FERRIX-` made `FERRIX_`
    /// ([`defuse`]); how many were written.
    pub fn shown_into(&self, (start, end): (usize, usize), most: usize, out: &mut [u8]) -> usize {
        let mut count = 0;
        for (slot, at) in out
            .iter_mut()
            .zip(start..end.min(start.saturating_add(most)))
        {
            *slot = shown(self.at(at).unwrap_or(b'?'));
            count += 1;
        }
        defuse(out.get_mut(..count).unwrap_or_default());
        count
    }
}

/// Make every `FERRIX-` in `line` read `FERRIX_`: the previous kernel's
/// words quoted in this boot's log must never read as one of this boot's
/// markers (`FERRIX-PANIC`, `FERRIX-BOOT-OK`), which whatever reads the log
/// looks for anywhere in a line.
pub fn defuse(line: &mut [u8]) {
    const MARK: &[u8] = b"FERRIX-";
    let mut at: usize = 0;
    while let Some(window) = line.get(at..at.saturating_add(MARK.len())) {
        if window == MARK
            && let Some(dash) = line.get_mut(at.saturating_add(MARK.len() - 1))
        {
            *dash = b'_';
        }
        at += 1;
    }
}

/// A byte of unchecked text as a report shows it: printable ASCII, tab and
/// newline as they are, anything else `?`.
#[must_use]
pub const fn shown(byte: u8) -> u8 {
    match byte {
        b'\t' | b'\n' | 0x20..=0x7E => byte,
        _ => b'?',
    }
}
