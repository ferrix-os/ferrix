//! What a device's feature words offer, which the kernel reads of a device it does
//! not drive.

use ferrix_virtqueue::{FEATURE_ACCESS_PLATFORM, FEATURE_VERSION_1};

/// Whether a device that offers the feature words `low` and `high` is one
/// whose accesses go through the platform's translation: it offers
/// [`FEATURE_ACCESS_PLATFORM`], under version 1, which the bit is part of. A
/// word of all ones is what a register nobody answers reads, not an offer.
#[must_use]
pub const fn uses_platform_addresses(low: u32, high: u32) -> bool {
    const WANTED: u64 = FEATURE_VERSION_1 | FEATURE_ACCESS_PLATFORM;
    low != u32::MAX && high != u32::MAX && (high as u64) << 32 & WANTED == WANTED
}
