//! What ring 0 reads of the files the partition manager lives by: the devices a description
//! keeps from `devmgr` ([`devices`]) and K14's list of certified images ([`certified`]). The
//! rest of a description is `ferrix-partition-desc`'s, which no kernel links
//! (`docs/microkernel/FIRST-PROCESS.md` §9.4, ledger 12929 E1).

#![no_std]

pub mod certified;
pub mod devices;

/// The file's first four bytes.
pub const MAGIC: [u8; 4] = *b"FXPD";
/// The one version.
pub const VERSION: u16 = 4;
/// Bytes of the header.
pub const HEADER_BYTES: usize = 32;
/// Bytes of a device.
pub const DEVICE_BYTES: usize = 112;
/// A PCI function.
pub const KIND_PCI: u32 = 1;
/// A device-tree node.
pub const KIND_TREE: u32 = 2;
/// The TPM's node (TPM-SEALED-KEYS.md §4), in a `ROLE_TPM` row alone.
pub const KIND_TPM: u32 = 3;
/// A driver of this device must pass K14's grant.
pub const FLAG_NEEDS_CERTIFIED: u32 = 1;
/// The most devices a description lists: what the manager's first message carries beside its
/// job, the debug log and the description.
pub const MAX_LISTED: usize = 61;

/// The little-endian half word at `at`; 0 past the end.
#[must_use]
pub fn half(bytes: &[u8], at: usize) -> u16 {
    bytes
        .get(at..)
        .and_then(<[u8]>::first_chunk)
        .map_or(0, |two| u16::from_le_bytes(*two))
}

/// The word at `at`; 0 past the end.
#[must_use]
pub fn word(bytes: &[u8], at: usize) -> u32 {
    bytes
        .get(at..)
        .and_then(<[u8]>::first_chunk)
        .map_or(0, |four| u32::from_le_bytes(*four))
}
