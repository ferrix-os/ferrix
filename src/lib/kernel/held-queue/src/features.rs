//! Which devices are driven this way, and what they may be told they can do.
//!
//! An allow-list twice over. A kind is here once it is known that no payload
//! of it names memory. That a reset which reads back has stopped it is what
//! virtio asks of every device, and is not shown here for any kind
//! (`docs/DMA-MEDIATION.md` §11, Q4). A feature is
//! here if it leaves the queue as this crate writes it: indirect descriptors,
//! packed rings, a queue's own reset, the administration queue, SR-IOV and
//! notification data are not, and so are never agreed to.

use ferrix_virtqueue::{FEATURE_ACCESS_PLATFORM, FEATURE_VERSION_1};

/// The most queues one device has here.
pub const MOST_QUEUES: usize = 2;

/// The virtio device types' numbers.
const NET: u16 = 1;
const BLOCK: u16 = 2;
const SCSI: u16 = 8;

/// A block device's own features (virtio 1.2 §5.2.3) that a driver may use:
/// limits, geometry, read-only, flush, topology, write cache, discard and
/// write zeroes. Not several queues, as one is held.
const BLOCK_FEATURES: u64 =
    1 << 1 | 1 << 2 | 1 << 4 | 1 << 5 | 1 << 6 | 1 << 9 | 1 << 10 | 1 << 11 | 1 << 13 | 1 << 14;

/// A network device's own features (virtio 1.2 §5.1.3) that a driver may use:
/// its MTU, its address, the link's state and its speed, all of which only
/// report. No offload, so that no header says anything of a frame; not
/// several pairs of queues, and no control queue.
const NET_FEATURES: u64 = 1 << 3 | 1 << 5 | 1 << 16 | 1 << 63;

/// None of a SCSI host's own features (virtio 1.2 §5.6.3): protection
/// information, and what only its control and event queues are for, which are
/// not held.
const SCSI_FEATURES: u64 = 0;

/// The queues of a device of `kind` that are held, by the device's numbers
/// for them, at most [`MOST_QUEUES`]: a network device's first pair, a disk's
/// first, a SCSI host's first request queue. The others are never turned on.
#[must_use]
pub const fn queues(kind: u16) -> &'static [u16] {
    match kind {
        NET => &[0, 1],
        BLOCK => &[0],
        SCSI => &[2],
        _ => &[],
    }
}

/// Why a device or a driver's choice was refused.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refused {
    /// A kind that is not listed.
    Kind(u16),
    /// The device has no version 1 interface.
    Legacy,
    /// The device says its addresses go through a translation, so there is an
    /// IOMMU, and the machine is not one of those this is for.
    Translated,
    /// The driver chose features it was not offered.
    NotOffered(u64),
}

/// What a driver of the device `kind`, which offers `offered`, is shown.
///
/// # Errors
///
/// [`Refused`] for a device that is not driven this way.
pub const fn shown(kind: u16, offered: u64) -> Result<u64, Refused> {
    let own = match kind {
        NET => NET_FEATURES,
        BLOCK => BLOCK_FEATURES,
        SCSI => SCSI_FEATURES,
        _ => return Err(Refused::Kind(kind)),
    };
    if offered & FEATURE_ACCESS_PLATFORM != 0 {
        return Err(Refused::Translated);
    }
    if offered & FEATURE_VERSION_1 == 0 {
        return Err(Refused::Legacy);
    }
    Ok(offered & (own | FEATURE_VERSION_1))
}

/// What the kernel agrees with the device when the driver chose `wanted`.
///
/// # Errors
///
/// [`Refused`] as [`shown`], or for a choice outside it.
pub const fn agreed(kind: u16, offered: u64, wanted: u64) -> Result<u64, Refused> {
    let shown = match shown(kind, offered) {
        Ok(shown) => shown,
        Err(refused) => return Err(refused),
    };
    if wanted & !shown != 0 {
        return Err(Refused::NotOffered(wanted & !shown));
    }
    Ok(wanted | FEATURE_VERSION_1)
}
