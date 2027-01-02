//! `linuxd`'s start page as the partition manager writes it and `linuxd` reads it: no kernel
//! uses this (`docs/microkernel/FIRST-PROCESS.md` §3.1).

use super::{DeviceFact, RESERVED_AT, RESERVED_BYTES, RESERVED_MOST, RESERVED_SPAN_BYTES};
use crate::asked::{NUMBERS_AT, Numbers};

/// A boot page's first word: "FXLINUXD" backwards in memory order.
pub const BOOT_MAGIC: u64 = u64::from_le_bytes(*b"FXLINUXD");

/// The boot page, at the address `linuxd`'s first argument register names: the partition
/// manager's, but for the kernel's own numbers in it (`docs/microkernel/FIRST-PROCESS.md` §3.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(C)]
pub struct BootPage {
    /// [`BOOT_MAGIC`].
    pub magic: u64,
    /// The handles, in the shared table, the archive's length and the arena's frames: what the
    /// kernel could give linuxd at its start, so a program's memory runs out there, where the
    /// load's reclaim and OOM answer, before the kernel's does. [`super::ARENA_KEPT_FRAMES`] of them
    /// no program's page takes.
    pub given: Numbers,
    /// The kernel command line's length: its bytes start at [`super::COMMAND_LINE_AT`].
    pub command_line_bytes: u32,
    /// How many processors there are.
    pub processors: u32,
    /// How many [`DeviceFact`]s are at [`super::DEVICES_AT`] in the page.
    pub devices: u64,
    /// The time of day firmware gave at boot, in nanoseconds since the epoch; 0 for none.
    pub wall_clock: u64,
}

const _: () = assert!(
    core::mem::offset_of!(BootPage, given) == NUMBERS_AT,
    "the kernel writes its numbers where linuxd reads them"
);

/// Whether `linuxd` publishes `/dev/tpm-test` (R2's pass-through control, ledger 12038 A1,
/// 12057 C3): only when the Linux personality's `R2_PASSTHROUGH` is true, which no landed
/// tree has, and the boot page's [`Numbers::never`] names a handle. While
/// `passthrough` is false the node does not exist, whatever the field holds.
#[must_use]
pub const fn tpm_test_published(passthrough: bool, tpm_test: u32) -> bool {
    passthrough && tpm_test != 0
}

// The page's fixed part ends before the reserved table.
const _: () = assert!(
    size_of::<BootPage>() <= RESERVED_AT,
    "the boot page's fields reach the reserved table"
);

impl BootPage {
    /// What is not the kernel's of it, as the partition manager writes it: the first bytes of
    /// the page.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; size_of::<BootPage>()] {
        let mut out = [0; size_of::<BootPage>()];
        let words = [
            self.magic,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            u64::from(self.command_line_bytes) | u64::from(self.processors) << 32,
            self.devices,
            self.wall_clock,
        ];
        for (slot, word) in out.as_chunks_mut::<8>().0.iter_mut().zip(words) {
            *slot = word.to_le_bytes();
        }
        out
    }
}

/// The reserved table for `spans` (protocol, first, last), or `None` past
/// [`RESERVED_MOST`].
#[must_use]
pub fn reserved_table(spans: impl Iterator<Item = (u8, u16, u16)>) -> Option<[u8; RESERVED_BYTES]> {
    let mut out = [0_u8; RESERVED_BYTES];
    let mut count = 0_usize;
    for (protocol, first, last) in spans {
        if count == RESERVED_MOST {
            return None;
        }
        let at = 4 + count * RESERVED_SPAN_BYTES;
        let span = [protocol, 0]
            .into_iter()
            .chain(first.to_le_bytes())
            .chain(last.to_le_bytes());
        for (slot, byte) in out.iter_mut().skip(at).zip(span) {
            *slot = byte;
        }
        count += 1;
    }
    for (slot, byte) in out.iter_mut().zip((count as u32).to_le_bytes()) {
        *slot = byte;
    }
    Some(out)
}

/// The spans of a reserved table as a boot page holds it, at most [`RESERVED_MOST`]; a
/// count past it reads as that many.
pub fn reserved_spans(table: &[u8]) -> impl Iterator<Item = (u8, u16, u16)> + Clone + '_ {
    let word = |at: usize| {
        table
            .get(at..at + 2)
            .and_then(|two| <[u8; 2]>::try_from(two).ok())
            .map_or(0, u16::from_le_bytes)
    };
    let count = table
        .get(..4)
        .and_then(|four| <[u8; 4]>::try_from(four).ok())
        .map_or(0, u32::from_le_bytes) as usize;
    (0..count.min(RESERVED_MOST)).map(move |index| {
        let at = 4 + index * RESERVED_SPAN_BYTES;
        (
            table.get(at).copied().unwrap_or(0),
            word(at + 2),
            word(at + 4),
        )
    })
}

impl DeviceFact {
    /// From [`Self::to_bytes`].
    #[must_use]
    pub const fn from_bytes(bytes: &[u8; Self::BYTES]) -> DeviceFact {
        let [
            l0,
            l1,
            l2,
            l3,
            v0,
            v1,
            d0,
            d1,
            c0,
            c1,
            c2,
            c3,
            sv0,
            sv1,
            s0,
            s1,
            revision,
            secondary_bus,
            ..,
        ] = *bytes;
        DeviceFact {
            location: u32::from_le_bytes([l0, l1, l2, l3]),
            vendor: u16::from_le_bytes([v0, v1]),
            device: u16::from_le_bytes([d0, d1]),
            class: u32::from_le_bytes([c0, c1, c2, c3]),
            subsystem_vendor: u16::from_le_bytes([sv0, sv1]),
            subsystem: u16::from_le_bytes([s0, s1]),
            revision,
            secondary_bus,
        }
    }
}
