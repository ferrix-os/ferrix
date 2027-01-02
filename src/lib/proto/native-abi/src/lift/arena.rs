//! How large Linux's arena has to be at the least: the kernel's measure, and a starter's.
//! A file of its own, since ring 0's size is counted by whole files.

use super::ARENA_KEPT_FRAMES;

/// The frames Linux's arena needs at its start: what the kernel holds the machine's own
/// partition's figure to under `kernel_memory=retyped`, and `ninit` what it hands on
/// (`docs/microkernel/K16.md`, R.5): the root it unpacks from the initramfs of
/// `archive_bytes`, the frames a program's page never takes, and the programs'
/// own, [`ARENA_WORKING_FRAMES`].
///
/// In an arena under 128 MiB the kept frames are an eighth of it
/// (`arena_kept`), and the programs' own a figure chosen for the
/// least image, [`ARENA_LEAST_FRAMES`]: the least arena whose other seven eighths hold the root
/// and those. Nor under twice the root and [`UNPACK_FRAMES`]: while linuxd unpacks a root
/// kept in memory, its promise holds the archive beside it.
#[must_use]
pub const fn arena_needed(archive_bytes: u64) -> u64 {
    let root = archive_bytes.div_ceil(4096);
    let whole = root + ARENA_KEPT_FRAMES + ARENA_WORKING_FRAMES;
    // Of an arena of `a`, `a - a / 8` is not kept: the least `a` for which that is the root and those.
    let running = (root + ARENA_LEAST_FRAMES - 1).saturating_mul(8) / 7 + 1;
    let unpacking = root.saturating_mul(2) + UNPACK_FRAMES;
    let small = if running > unpacking {
        running
    } else {
        unpacking
    };
    if small < whole { small } else { whole }
}

/// The arena the programs of a boot run in beyond the root and the floor, measured
/// (`docs/microkernel/K16.md` §4.1, R.5): the heaviest row, test-init under `fs=server` on
/// `x86_64`, peaks at 14824 frames, so 1560 frames (about 6 MiB) of room.
pub const ARENA_WORKING_FRAMES: u64 = 64 << 20 >> 12;

/// What an arena under 128 MiB leaves beyond its root and the kept frames, for the programs
/// and linuxd's own heap (`docs/microkernel/K16.md` §4.7). Chosen, not measured: between a
/// machine that left the least image about 500 frames and ran it, and one that left it about
/// 330 and did not, one boot of each.
pub const ARENA_LEAST_FRAMES: u64 = 384;

/// linuxd's own heap while it unpacks its root: a round figure, not a measurement.
pub const UNPACK_FRAMES: u64 = 128;
