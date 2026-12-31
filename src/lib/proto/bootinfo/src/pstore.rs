//! The kernel's log kept across a reset: the region's format, which the
//! loader and the kernel both compile from here (`docs/POSTMORTEM.md` §3).
//!
//! The region is a header page and a ring. The loader finds the region where
//! [`choose`] says it is, judges the header the previous boot's loader wrote
//! ([`validate`]), reports the text the previous kernel left in the ring
//! ([`Text`]), and writes a fresh header ([`encode`]) before it hands the
//! region to the kernel. The kernel checks the header once more, as the loader
//! left it ([`fresh`]), and from then on writes ring bytes, the one count,
//! [`WRITTEN_OFFSET`], and the stop word, [`STOP_OFFSET`], and nothing else.
//!
//! ```text
//!   0  magic      "FXPSTORE"
//!   8  version    u32 = 2
//!  12  header     u32 = 4096       the ring starts here
//!  16  capacity   u64              bytes of ring, a power of two
//!  24  sequence   u64              which boot wrote it
//!  32  crc        u32              CRC-32C of bytes 0..32
//!  36  reserved   u32 = 0
//!  64  written    u64              bytes ever recorded
//!  72  stop       u64              how the boot stopped: a code and its complement, 0 = none
//! 4096 ring       byte n at 4096 + n % capacity
//! ```
//!
//! Version 1 had no stop word (`docs/POSTMORTEM.md` §5). [`validate`] still
//! reads it, so the loader reports and keeps what a kernel before version 2
//! left; the kernel attaches to version 2 alone.
//!
//! Nothing checks the ring's bytes: a firmware that used the region's RAM on
//! its way up leaves a valid header over damaged text. So the text is called
//! unchecked wherever it is reported, and [`shown`] keeps what is printed of
//! it printable.

use crate::PAGE_SIZE;

mod found;

pub use found::{
    BankRules, Ended, Text, bad_frames, choose, defuse, encode, ended, left_page, shown,
    table_frame,
};

/// The region's first eight bytes.
pub const MAGIC: [u8; 8] = *b"FXPSTORE";
/// The header's layout version: the one [`encode`] writes and [`fresh`]
/// takes. Version 3 adds the bad-frame table (`docs/MACHINE-CHECK-RESTART.md`
/// §2.2).
pub const VERSION: u32 = 3;
/// The version before the bad-frame table, which [`validate`] still reads.
pub const VERSION_2: u32 = 2;
/// The version before the stop word, which [`validate`] still reads.
pub const VERSION_1: u32 = 1;
/// Bytes before the ring: one page.
pub const HEADER: u64 = PAGE_SIZE;
/// The ring's length the loader gives: 1 MiB.
pub const CAPACITY: u64 = 1 << 20;
/// The whole region the loader allocates.
pub const LEN: u64 = HEADER + CAPACITY;
/// The smallest ring a header may describe.
pub const MIN_CAPACITY: u64 = PAGE_SIZE;
/// The largest ring a header may describe.
pub const MAX_CAPACITY: u64 = 16 << 20;
/// Where the count of bytes ever recorded is, one of the two header fields
/// the kernel writes. Eight-byte aligned.
pub const WRITTEN_OFFSET: usize = 64;
/// A count at or above this is not one a kernel wrote: 256 TiB of log.
pub const WRITTEN_LIMIT: u64 = 1 << 48;
/// Where the stop word is ([`Stop::word`]), the other header field the
/// kernel writes. Eight-byte aligned.
pub const STOP_OFFSET: usize = WRITTEN_OFFSET + 8;
/// Where the bad-frame table's count is (version 3): how many entries the
/// kernel claimed, which may pass [`TABLE_ENTRIES`]. Eight-byte aligned.
pub const TABLE_COUNT_OFFSET: usize = 128;
/// Where the bad-frame table's entries start, each one word
/// ([`table_entry`]).
pub const TABLE_OFFSET: usize = TABLE_COUNT_OFFSET + 8;
/// How many entries the table holds.
pub const TABLE_ENTRIES: usize = 64;
/// Bytes of the header [`validate`] reads and [`encode`] writes.
pub const HEADER_BYTES: usize = TABLE_OFFSET + TABLE_ENTRIES * 8;
/// How far above the lowest conventional memory the region goes at least:
/// past where firmware does its own work before it hands over. OVMF
/// rewrites 8 to 27 MiB on every reset (its MEMFD and the firmware volumes
/// it decompresses, measured 2026-10-15), so 16 MiB, the first choice, lost
/// every record there.
pub const ABOVE_LOWEST: u64 = 64 << 20;
/// Where the region goes first, above the lowest conventional memory, when
/// the map has room there: past where another operating system booted on
/// the same machine puts its own image. Linux's EFI stub on a firmware with
/// no RNG protocol decompresses the kernel at 16 MiB (Ubuntu's 7.0 reaches
/// past 72 MiB), before its `memmap=` reservation takes effect, so a region
/// at 64 MiB is lost to the inspection Linux of the N150 box, and one at
/// 1 GiB is kept with `nokaslr memmap=2M$0x40000000`. A machine whose map has
/// no room there (a 512 MiB board) takes [`ABOVE_LOWEST`].
pub const PREFERRED_ABOVE_LOWEST: u64 = 1 << 30;
/// The alignment of the region's address.
pub const ALIGN: u64 = 2 << 20;

/// Where the checked part of the header ends, and the CRC covers.
const CHECKED: usize = 32;

/// CRC-32C (Castagnoli, reflected), bit by bit: it covers 32 bytes once a
/// boot, so a table would be all cost.
#[must_use]
pub fn crc32c(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let low = crc & 1;
            crc >>= 1;
            if low != 0 {
                crc ^= 0x82F6_3B78;
            }
        }
    }
    !crc
}

/// Why a header was not taken for one.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refusal {
    /// The magic is not there: a cold boot, or RAM nobody wrote a region in.
    NothingThere,
    /// Another layout version.
    Version(u32),
    /// The header length, the capacity, or the capacity against the region's
    /// length is not one this format allows.
    Layout,
    /// The CRC of the checked part does not match.
    Crc,
    /// The count is beyond anything a kernel wrote.
    Written,
    /// Not a fresh header ([`fresh`]): something was recorded already.
    Recorded,
    /// Not a fresh header ([`fresh`]): a stop word is there, whole or not.
    Stopped,
    /// Not a fresh header ([`fresh`]): a byte of the bad-frame table is not
    /// zero.
    Tabled,
}

impl core::fmt::Display for Refusal {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Refusal::NothingThere => f.write_str("nothing there"),
            Refusal::Version(version) => write!(f, "damaged: version {version}"),
            Refusal::Layout => f.write_str("damaged: its layout is not this format's"),
            Refusal::Crc => f.write_str("damaged: its CRC does not match"),
            Refusal::Written => f.write_str("damaged: its count is out of bounds"),
            Refusal::Recorded => f.write_str("something was recorded already"),
            Refusal::Stopped => f.write_str("a stop was recorded already"),
            Refusal::Tabled => f.write_str("its bad-frame table is not empty"),
        }
    }
}

/// A header [`validate`] took.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Found {
    /// Its layout version: [`VERSION`], [`VERSION_2`] or [`VERSION_1`].
    pub version: u32,
    /// The ring's length.
    pub capacity: u64,
    /// The boot that wrote it.
    pub sequence: u64,
    /// Bytes ever recorded.
    pub written: u64,
    /// The stop word as it is there, unjudged ([`ended`]); a version-1
    /// header has none, whatever its bytes are.
    pub stop: u64,
}

/// How a boot stopped when it stopped on purpose: the closed list of codes
/// the stop word holds (`docs/POSTMORTEM.md` §5.1). Code 7 is the lockup
/// detector's (§6.2); 9 to 255 are kept for the stops later slices add.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stop {
    /// The first failure report began.
    Panic = 1,
    /// `reboot(2)`'s RESTART or RESTART2.
    Restart = 2,
    /// `reboot(2)`'s `POWER_OFF`.
    PowerOff = 3,
    /// `reboot(2)`'s HALT.
    Halt = 4,
    /// Init exited, and `ferrix.onexit=reset` asks for a reset.
    ExitReset = 5,
    /// Init exited, and the default powers off.
    ExitPowerOff = 6,
    /// A machine check stopped the machine: its first report
    /// (`docs/MACHINE-CHECK-RESTART.md` §2.1).
    MachineCheck = 8,
}

impl Stop {
    /// Every stop, in code order.
    pub const ALL: [Stop; 7] = [
        Stop::Panic,
        Stop::Restart,
        Stop::PowerOff,
        Stop::Halt,
        Stop::ExitReset,
        Stop::ExitPowerOff,
        Stop::MachineCheck,
    ];

    /// Its code.
    #[must_use]
    pub const fn code(self) -> u32 {
        self as u32
    }

    /// The stop word that records it: the code in the low half, its
    /// complement in the high half, so that no word of zeros, and no word
    /// one changed bit away from another stop's, reads as a stop.
    #[must_use]
    pub const fn word(self) -> u64 {
        let code = self.code();
        (code as u64) | ((!code as u64) << 32)
    }

    /// The stop a code names, if it names one.
    #[must_use]
    pub const fn of(code: u32) -> Option<Stop> {
        match code {
            1 => Some(Stop::Panic),
            2 => Some(Stop::Restart),
            3 => Some(Stop::PowerOff),
            4 => Some(Stop::Halt),
            5 => Some(Stop::ExitReset),
            6 => Some(Stop::ExitPowerOff),
            8 => Some(Stop::MachineCheck),
            _ => None,
        }
    }

    /// What the loader says of it.
    #[must_use]
    pub const fn says(self) -> &'static str {
        match self {
            Stop::Panic => "a panic",
            Stop::Restart => "a restart a program asked for (reboot(2))",
            Stop::PowerOff => "a power-off a program asked for (reboot(2))",
            Stop::Halt => "a halt a program asked for (reboot(2))",
            Stop::ExitReset => "a reset after init exited (ferrix.onexit=reset)",
            Stop::ExitPowerOff => "a power-off after init exited",
            Stop::MachineCheck => "a machine check",
        }
    }
}

/// Read a little-endian `u32` at `at`.
fn u32_at(bytes: &[u8], at: usize) -> u32 {
    let mut word = [0u8; 4];
    if let Some(field) = bytes.get(at..at.saturating_add(4)) {
        word.copy_from_slice(field);
    }
    u32::from_le_bytes(word)
}

/// Read a little-endian `u64` at `at`.
#[must_use]
pub fn u64_at(bytes: &[u8], at: usize) -> u64 {
    let mut word = [0u8; 8];
    if let Some(field) = bytes.get(at..at.saturating_add(8)) {
        word.copy_from_slice(field);
    }
    u64::from_le_bytes(word)
}

/// Whether `capacity` is a ring length this format allows.
#[must_use]
pub const fn capacity_allowed(capacity: u64) -> bool {
    capacity.is_power_of_two() && capacity >= MIN_CAPACITY && capacity <= MAX_CAPACITY
}

/// Judge the first [`HEADER_BYTES`] of a region of `len` bytes.
pub fn validate(header: &[u8; HEADER_BYTES], len: u64) -> Result<Found, Refusal> {
    if header.get(..8) != Some(&MAGIC[..]) {
        return Err(Refusal::NothingThere);
    }
    let version = u32_at(header, 8);
    if version != VERSION && version != VERSION_2 && version != VERSION_1 {
        return Err(Refusal::Version(version));
    }
    let capacity = u64_at(header, 16);
    if u64::from(u32_at(header, 12)) != HEADER
        || !capacity_allowed(capacity)
        || HEADER.checked_add(capacity) != Some(len)
    {
        return Err(Refusal::Layout);
    }
    if crc32c(header.get(..CHECKED).unwrap_or_default()) != u32_at(header, CHECKED) {
        return Err(Refusal::Crc);
    }
    let written = u64_at(header, WRITTEN_OFFSET);
    if written >= WRITTEN_LIMIT {
        return Err(Refusal::Written);
    }
    Ok(Found {
        version,
        capacity,
        sequence: u64_at(header, 24),
        written,
        stop: u64_at(header, STOP_OFFSET),
    })
}

/// Judge a header as the loader leaves it for the kernel: one [`validate`]
/// takes, of version [`VERSION`] exactly, with nothing recorded and a stop
/// word of 0. The kernel's acceptance, before it writes a byte there.
pub fn fresh(header: &[u8; HEADER_BYTES], len: u64) -> Result<Found, Refusal> {
    let found = validate(header, len)?;
    if found.version != VERSION {
        return Err(Refusal::Version(found.version));
    }
    if found.written != 0 {
        return Err(Refusal::Recorded);
    }
    if found.stop != 0 {
        return Err(Refusal::Stopped);
    }
    if header
        .get(TABLE_COUNT_OFFSET..HEADER_BYTES)
        .is_none_or(|table| table.iter().any(|&byte| byte != 0))
    {
        return Err(Refusal::Tabled);
    }
    Ok(found)
}

/// The table entry that records frame `frame`: its number in the low half,
/// the complement in the high half, the stop word's rule, so a word of
/// zeros or a scribbled word names no frame.
#[must_use]
pub const fn table_entry(frame: u32) -> u64 {
    (frame as u64) | ((!frame as u64) << 32)
}

/// What the command line asks of the region, `ferrix.pstore=`: on with no
/// option or exactly `on`, off with exactly `off`, and anything else is not
/// understood and taken as off, since a misspelt switch should not keep a
/// log nobody asked for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Switch<'a> {
    /// No option, or `on`.
    On,
    /// `off`.
    Off,
    /// Any other value, taken as off.
    NotUnderstood(&'a str),
}

/// The option [`switch`] reads.
pub const OPTION: &str = "ferrix.pstore";

/// Read [`OPTION`] from `cmdline`.
#[must_use]
pub fn switch(cmdline: &str) -> Switch<'_> {
    match crate::option_in(cmdline, OPTION) {
        None | Some("on") => Switch::On,
        Some("off") => Switch::Off,
        Some(other) => Switch::NotUnderstood(other),
    }
}

#[cfg(test)]
mod tests;
