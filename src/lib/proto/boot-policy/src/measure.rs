//! What the UEFI loader measures into PCR 9 before it starts the kernel
//! (`docs/microkernel/TPM-SEALED-KEYS.md` §3, H.SIGN.8): four `EV_IPL` events,
//! in order, each over the 32-byte SHA-256 of the bytes the loader hands
//! over. The loader keeps the protocol's binding; which bytes, in which order,
//! with which event text, is this pure function.
//!
//! The initramfs is not measured whole: only the boot description and the
//! partition manager are taken from it, by name, as the kernel reads them
//! (`ferrix-cpio`'s `file_named`); a file the archive does not hold, or an
//! image with no archive, is measured as no bytes, so PCR 9 is then not what
//! any seal names.

use ferrix_cpio::file_named;

/// The PCR the four events extend.
pub const MEASURED_PCR: u32 = 9;
/// `EV_IPL`, the TCG's event type for what a boot loader measures.
pub const EV_IPL: u32 = 0x0000_000D;
/// How many events.
pub const EVENTS: usize = 4;
/// The boot description's path in the initramfs.
pub const DESCRIPTION_PATH: &[u8] = b"etc/ferrix/partitions";
/// The partition manager's path in the initramfs.
pub const MANAGER_PATH: &[u8] = b"sbin/partmgr";

/// One event: its text for the event log, and the digest the loader hands to
/// `HashLogExtendEvent` as the data to hash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Measurement {
    /// The event's data, as the log keeps it.
    pub text: &'static [u8],
    /// The SHA-256 of the item's bytes.
    pub digest: [u8; 32],
}

/// The four events, in the order they extend PCR 9: the kernel file as the
/// loader read it, the command line exactly as handed over (the bytes the
/// kernel parses), the boot description and the partition manager from
/// `archive`.
#[must_use]
pub fn measurements(
    kernel: &[u8],
    command_line: &[u8],
    archive: Option<&[u8]>,
) -> [Measurement; EVENTS] {
    let from_archive = |name: &[u8]| {
        archive
            .and_then(|bytes| file_named(bytes, name))
            .unwrap_or(&[])
    };
    [
        (b"ferrix kernel".as_slice(), kernel),
        (b"ferrix command line".as_slice(), command_line),
        (
            b"ferrix boot description".as_slice(),
            from_archive(DESCRIPTION_PATH),
        ),
        (
            b"ferrix partition manager".as_slice(),
            from_archive(MANAGER_PATH),
        ),
    ]
    .map(|(text, bytes)| Measurement {
        text,
        digest: ferrix_sha256::digest(bytes),
    })
}
