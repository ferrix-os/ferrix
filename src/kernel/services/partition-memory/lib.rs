//! K16 boot promises. The kernel probes and enforces each job's reservation.
#![no_std]
#![forbid(unsafe_code)]

use ferrix_kernel_interfaces::PartitionMemory;
use ferrix_partition_desc::{ROLE_FILES, ROLE_LINUX, ROLE_MACHINE};

/// The managed memory from which every fixed promise is made whole. Below it each shrinks
/// in a line towards none at [`NONE_BELOW`], but not under its least part ([`LEAST_PART`]), so
/// that together they take a smaller share of a smaller machine, whose kernel and root take
/// a larger one (K16 §4.6).
const WHOLE_FROM: u64 = 512 << 20;

/// The least part of a fixed promise any machine makes, one in this many: a server with no
/// promise has no frame of its own, and is the first the kernel ends when memory is short.
/// Of a small promise that is too little for a server's own pages: not under [`LEAST_PAGES`].
const LEAST_PART: u64 = 128;

/// The fewest pages of a fixed promise any machine makes, unless the whole is less.
const LEAST_PAGES: u64 = 64;

/// What the kernel, the archive and the root need before any fixed promise is made.
const NONE_BELOW: u64 = 48 << 20;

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

    fn fitted(full: u64, managed: u64, page_size: u64) -> u64 {
        // In pages, so that no machine's memory overflows the product.
        let (pages, base) = (full / page_size, NONE_BELOW / page_size);
        let whole = WHOLE_FROM / page_size - base;
        let have = (managed / page_size).saturating_sub(base).min(whole);
        let line = pages.saturating_mul(have) / whole;
        line.max((pages / LEAST_PART).max(LEAST_PAGES).min(pages)) * page_size
    }

    fn manager(rows: impl Iterator<Item = (u32, u64)>, managed: u64, page_size: u64) -> (u64, u64) {
        const MANAGER_OWN: u64 = 16 << 20;
        const FILE_SERVER: u64 = 128 << 20;
        let mut bytes = Self::fitted(MANAGER_OWN, managed, page_size);
        for (role, pages) in rows {
            if role == ROLE_FILES {
                bytes += Self::fitted(FILE_SERVER, managed, page_size);
            } else if !matches!(role, ROLE_LINUX | ROLE_MACHINE) {
                bytes += pages.saturating_mul(page_size);
            }
        }
        (bytes, bytes / 8)
    }
}

impl Reservations {
    /// linuxd's arena, in frames, where nothing is promised to anyone
    /// (`kernel_memory=heap`): seven eighths of the `free` frames, less what the manager and
    /// a file server (`serves`, where there is one) would have been promised on this
    /// machine. The arena takes a frame when it is touched, so one sized over what they need
    /// fills with file cache until neither side finds a frame: linuxd was refused pages it had
    /// counted as free, and the kernel ended the server of `/` (F-166). The reserve pages of other rows are
    /// not left out, though the manager is told of them (`first::encode`).
    ///
    /// Never for the server's sake under what `serves` holds, the frames linuxd's root and first
    /// programs take: a disk held for a system that cannot start serves nobody.
    #[must_use]
    pub fn arena_unpromised(free: u64, managed: u64, serves: Option<u64>, page_size: u64) -> u64 {
        let row = serves.map(|_| (ROLE_FILES, 0));
        let beside = row.map_or(0, |row| {
            Self::manager(core::iter::once(row), managed, page_size).0 / page_size
        });
        let least = Self::arena_frames(free).min(serves.unwrap_or(0));
        Self::arena_frames(free.saturating_sub(beside)).max(least)
    }
}

#[cfg(test)]
mod partition_memory_check;
