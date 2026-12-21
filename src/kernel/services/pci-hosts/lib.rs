//! PCI host admission without firmware, register or mapping access.
#![no_std]
#![forbid(unsafe_code)]

use core::ops::RangeInclusive;
use ferrix_kernel_interfaces::PciHostPolicy;

/// Preserve explicit segments and use the lowest free one for anonymous hosts.
#[derive(Debug)]
pub struct FirmwareOrder;

/// Whether two bus ranges share a bus.
fn buses_overlap(a: &RangeInclusive<u8>, b: &RangeInclusive<u8>) -> bool {
    a.start() <= b.end() && b.start() <= a.end()
}

impl PciHostPolicy for FirmwareOrder {
    fn admit<T>(
        requested: Option<u16>,
        reserved: impl Fn(u16) -> bool,
        mut accepted: impl Iterator<Item = (u16, RangeInclusive<u8>)> + Clone,
        validate: impl FnOnce(u16) -> Option<(T, RangeInclusive<u8>)>,
    ) -> Option<T> {
        let segment = requested.or_else(|| {
            (0..=u16::MAX).find(|&candidate| {
                !reserved(candidate) && !accepted.clone().any(|(used, _)| used == candidate)
            })
        })?;
        let (window, buses) = validate(segment)?;
        let overlaps =
            accepted.any(|(used, other)| used == segment && buses_overlap(&other, &buses));
        (!overlaps).then_some(window)
    }
}

#[cfg(test)]
mod pci_hosts_check;
