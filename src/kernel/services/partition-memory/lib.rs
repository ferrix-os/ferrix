//! K16 boot promises. The kernel probes and enforces each job's reservation.
#![no_std]
#![forbid(unsafe_code)]

use ferrix_kernel_interfaces::PartitionMemory;
use ferrix_partition_desc::{ROLE_FILES, ROLE_LINUX};

/// The linked partition sizing policy.
#[derive(Debug)]
pub struct Reservations;

impl PartitionMemory for Reservations {
    fn linux(mut free: u64, mut shortfall: impl FnMut(u64) -> Option<u64>) -> Option<(u64, u64)> {
        while let Some(short) = shortfall(free) {
            if short == 0 {
                return None;
            }
            free = free.saturating_sub(short);
        }
        Some((free, Self::arena_frames(free)))
    }

    fn arena_frames(promised: u64) -> u64 {
        // Round down before multiplying, once per holdback.
        promised / 8 * 7
    }

    fn manager(rows: impl Iterator<Item = (u32, u64)>, page_size: u64) -> (u64, u64) {
        const MANAGER_OWN: u64 = 16 << 20;
        const FILE_SERVER: u64 = 128 << 20;
        let mut bytes = MANAGER_OWN;
        for (role, pages) in rows {
            if role == ROLE_FILES {
                bytes += FILE_SERVER;
            } else if role != ROLE_LINUX {
                bytes += pages.saturating_mul(page_size);
            }
        }
        (bytes, bytes / 8)
    }
}

#[cfg(test)]
mod partition_memory_check;
