//! The committer's half of a volume read again after its reload ran out of
//! memory (F-168, `L.btrfs.155`).
//!
//! A fault on a file's page does not reload an aborted volume, so where a
//! program does nothing but fault, the disks' committer has to: the mount
//! wakes it as a reload runs out (`root_disk::read_volumes_again`), and it
//! reads the volumes again every quarter of a second while one is owed it
//! (`root_disk::read_again_until`). Until it has, every page-in answers
//! `ENOMEM`, which the fault answers with a reclaim and, in the end, a kill.
//!
//! This mounts the stage 12 disk as a mount of the kernel's, commits a file,
//! and fails this task's allocations until a commit has aborted and the
//! reload after it ran out as well. Then it waits as the committer does, on
//! its own task, and requires the volume read again, and the file whole. Then
//! once more with a wait that is over before it begins, as one is whose sleep
//! came back late: that has to read the volume again too.

use ferrix_btrfs_vfs::rw::RwBtrfs;
use ferrix_vfs::{FileSystem, NewNode};

use super::{crc32c, pattern};
use crate::fs;
use crate::timer::now_nanos;

/// The file whose commit the abort must leave.
const KEPT: &[u8] = b"reload-check";
/// Its length: more than one extent's page.
const KEPT_LEN: usize = 64 * 1024;
/// The name each attempt makes; at most one is ever committed.
const LOST: &[u8] = b"reload-check-lost";

/// How many allocations between two failures the check tries, one after the
/// other: few enough that the reload meets one, enough that a change has begun.
const PERIODS: core::ops::Range<u32> = 2..200;

/// How long one wait of the committer's is given: past the pause between two
/// reloads (`RELOAD_PAUSE`), so that a volume just refused is tried in it.
const WAIT_NANOS: u64 = 300_000_000;
/// How many of them.
const WAITS: usize = 20;

/// Run the check on the stage 12 disk, which nothing else has mounted.
/// Answers how many milliseconds the volume took to be read again.
///
/// # Errors
///
/// What did not hold, as a sentence.
///
/// The kernel's half of L.btrfs.155, whose own check is the mount's host test:
/// the committer is load code, as this check is.
pub(in crate::fs::btrfs_write_check) fn run(rdev: u64) -> Result<u64, &'static str> {
    let task = crate::sched::current_id().ok_or("reload-check: no task")?;
    let first = mount(rdev)?;
    let file = first
        .root()
        .create(KEPT, NewNode::Regular, 0o644)
        .map_err(|_| "reload-check: the file could not be made")?;
    let bytes = pattern(47, 0, KEPT_LEN);
    let _ = file
        .write_at(0, &bytes, false)
        .map_err(|_| "reload-check: the file could not be written")?;
    first
        .sync()
        .map_err(|_| "reload-check: the file could not be committed")?;
    drop((file, first));

    let (mut took, mut late) = (None, false);
    for period in PERIODS {
        let mounted = mount(rdev)?;
        let volume = fs::btrfs::writable_of(&mounted)
            .ok_or("reload-check: a writable mount is not listed")?;
        let root = mounted.root();
        crate::fallible::inject(task, period);
        let _ = root.create(LOST, NewNode::Regular, 0o644);
        let _ = mounted.sync();
        let _ = crate::fallible::stop_injecting();
        if !volume.reload_owed() {
            // Refused whole, committed, or aborted and reloaded: none of
            // them is what is looked for.
            let _ = root.unlink(LOST);
            continue;
        }
        if took.is_some() {
            crate::sched::sleep_for(WAIT_NANOS);
            if fs::root_disk::read_again_until(now_nanos(), true) || volume.reload_owed() {
                say_what_stands(&volume, period);
                return Err("reload-check: a wait already over did not read the volume again");
            }
            late = true;
            break;
        }
        let asked = now_nanos();
        let mut owed = false;
        for _ in 0..WAITS {
            owed = fs::root_disk::read_again_until(now_nanos().saturating_add(WAIT_NANOS), owed);
            if !volume.reload_owed() {
                took = Some(now_nanos().saturating_sub(asked) / 1_000_000);
                break;
            }
        }
        if took.is_none() {
            say_what_stands(&volume, period);
            return Err(
                "reload-check: the committer's wait did not read again a volume whose reload ran out of memory",
            );
        }
        if !whole(&mounted, &bytes)? {
            return Err("reload-check: the last commit did not read back after the reload");
        }
    }
    if took.is_some() && !late {
        return Err("reload-check: no second refused allocation left a volume short of its reload");
    }
    let took =
        took.ok_or("reload-check: no refused allocation left a volume short of its reload")?;
    // Leave the volume as the stage 12 check had it.
    let last = mount(rdev)?;
    last.root()
        .unlink(KEPT)
        .map_err(|_| "reload-check: the file could not be removed")?;
    let _ = last.root().unlink(LOST);
    last.sync()
        .map_err(|_| "reload-check: the last sync failed")?;
    Ok(took)
}

/// Print what tells a reload the committer never tried from one refused each
/// time, for a failure met once in about 300 boots (docs/backlog/flakes.md, fl-116):
/// the mount says that a reload ran out of memory once only. Past the pause
/// between two reloads first, within which none is tried.
fn say_what_stands(volume: &RwBtrfs<fs::btrfs::Disk>, period: u32) {
    let free = crate::mm::free_frames();
    let small = ferrix_fallible::try_filled(0_u8, 2048).is_ok();
    let node = ferrix_fallible::try_filled(0_u8, 16 * 1024).is_ok();
    crate::sched::sleep_for(WAIT_NANOS);
    let owed = volume.read_again();
    crate::console::println!(
        "  btrfs-rw reload-check at period {period}: {free} frames free, 2 KiB of heap given: \
         {small}, 16 KiB: {node}; read again by the check itself, a reload is still owed: {owed}"
    );
}

/// The disk mounted writable, as the kernel mounts one: listed for the
/// committer, and telling it.
fn mount(rdev: u64) -> Result<alloc::sync::Arc<dyn FileSystem>, &'static str> {
    fs::btrfs::mount_rw(rdev).map_err(|_| "reload-check: the disk would not mount writable")
}

/// Whether the kept file reads back as `bytes`.
fn whole(mounted: &alloc::sync::Arc<dyn FileSystem>, bytes: &[u8]) -> Result<bool, &'static str> {
    let file = mounted
        .root()
        .lookup(KEPT)
        .map_err(|_| "reload-check: the committed file is gone after the reload")?;
    let mut back = alloc::vec![0_u8; KEPT_LEN];
    let read = file
        .read_at(0, &mut back)
        .map_err(|_| "reload-check: the committed file could not be read after the reload")?;
    Ok(read == KEPT_LEN && crc32c(&back) == crc32c(bytes))
}
