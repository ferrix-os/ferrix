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

/// The cap's data to hash: what PCR 9 is extended with when an event failed.
const CAP_DATA: &[u8] = b"ferrix: PCR 9 not measured whole; no seal over it is released";

/// The event that caps PCR 9 when one of the four failed (ledger 11803 M1): a
/// fixed text and digest, so that the PCR can never again reach the value the
/// four events would have left, whatever is extended after it.
#[must_use]
pub fn cap() -> Measurement {
    Measurement {
        text: b"ferrix measurement failed",
        digest: ferrix_sha256::digest(CAP_DATA),
    }
}

/// What one extend through the firmware came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Extended {
    /// The PCR was extended and the event logged.
    Done,
    /// The PCR was extended but the event log is full (`EFI_VOLUME_FULL`).
    LogFull,
    /// The PCR was not extended.
    Failed,
}

/// What the loader's measuring came to, and what it does next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Every event extended: start the kernel.
    Whole,
    /// The event at `failed` was not extended, after `failed` that were, and the cap
    /// extended (`capped`) or not: start the kernel; PCR 9 is not what a seal names
    /// either way, since at least one extend moved it off its reset value.
    Partial {
        /// The index of the event that failed.
        failed: usize,
        /// Whether the cap was extended after it.
        capped: bool,
    },
    /// No extend succeeded, the cap's included: PCR 9 is still at its reset value,
    /// from which a later program could extend the four public digests and unseal.
    /// The kernel must not start.
    Unmeasured,
}

impl Outcome {
    /// Whether the loader may start the kernel.
    #[must_use]
    pub const fn starts(self) -> bool {
        !matches!(self, Outcome::Unmeasured)
    }
}

/// Extend `events` in order through `extend`; at the first that fails, extend
/// [`cap`] once and stop. An extend whose log is full counts as extended.
pub fn extend_all(
    events: &[Measurement; EVENTS],
    mut extend: impl FnMut(&Measurement) -> Extended,
) -> Outcome {
    let moved = |extended: Extended| matches!(extended, Extended::Done | Extended::LogFull);
    for (failed, event) in events.iter().enumerate() {
        if !moved(extend(event)) {
            let capped = moved(extend(&cap()));
            return if failed == 0 && !capped {
                Outcome::Unmeasured
            } else {
                Outcome::Partial { failed, capped }
            };
        }
    }
    Outcome::Whole
}

/// Measure through `protocol`, firmware's TCG2 binding, when there is one: `events` makes the
/// four events and is called only then, so a machine with no TPM computes no digest; the
/// events are extended by [`extend_all`] through `extend`. `None` when there is no protocol.
pub fn measure_with<P>(
    protocol: Option<P>,
    events: impl FnOnce() -> [Measurement; EVENTS],
    mut extend: impl FnMut(&P, &Measurement) -> Extended,
) -> Option<Outcome> {
    let protocol = protocol?;
    Some(extend_all(&events(), |event| extend(&protocol, event)))
}
