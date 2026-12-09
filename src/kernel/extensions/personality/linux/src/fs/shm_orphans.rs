//! `/dev/shm` files an OOM kill's victim made, freed after a quiet delay
//! (`docs/OOM-REAPER.md` §3, the customer's decision of 2026-12-09; a stated
//! difference from Linux, `docs/microkernel/M5-LIFT.md`).
//!
//! A file in `/dev/shm` outlives its maker: POSIX shared memory stays until it is
//! unlinked, and an OOM kill of the program that filled it gives back none of its
//! pages. On the N150 under `max`, Steam's web helper filled `/dev/shm` with 436
//! segments of 25 MiB; the kill took it and freed nothing, and every fault after
//! took the next process until the box's shell was gone. Linux behaves the same,
//! and leaves the clean-up to `systemd-logind`'s `RemoveIPC=` at logout.
//!
//! Here a file the victim made is freed after its death when nothing uses it:
//!
//! * the `/dev/shm` store lists each file it makes with the process that made it
//!   ([`made`]), weakly;
//! * an OOM kill of that process marks its files ([`creator_killed`]) and wakes the
//!   reaper, a task of its own;
//! * once no space maps a marked file, its times and how many hold it are noted;
//!   from then on any use cancels it: a mapping, a read or a write (its access,
//!   change or modification time moves), or one more holder (an open);
//! * [`QUIET_SECONDS`] after that note with no use, it is unlinked and its pages go
//!   with its last reference, with a line naming it, its size and its maker.
//!
//! Only an OOM kill's victim, not every dead maker: a file a program leaves in
//! `/dev/shm` on purpose for the next one (a server's state across a restart) is
//! POSIX's to keep, and only a kill for memory says its maker's memory must come
//! back. The delay is the room the customer gave a survivor to take the file over.

use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};

use ferrix_vfs::Timespec;

use crate::sync::SpinLock;
use crate::user::vmo::Vmo;

/// How long a dead victim's file must go unused before it is freed: five
/// minutes, the customer's figure. A constant: a run-time knob would be one of the
/// setting entries a `max` image builds without (`runtime_settings = fixed`).
pub(crate) const QUIET_SECONDS: u64 = 300;

/// The longest the reaper sleeps between looks.
const LOOK_MOST_NANOS: u64 = 10_000_000_000;

/// The delay, in seconds.
const fn quiet_seconds() -> u64 {
    QUIET_SECONDS
}

/// What a dead victim's file looked like when nothing mapped it any more: from
/// then on a change is a use.
#[derive(Clone, Copy, Debug)]
struct Quiet {
    /// When it was noted, in `timer::now_nanos`.
    since: u64,
    atime: Timespec,
    mtime: Timespec,
    ctime: Timespec,
    /// References to its inode then: one more is an open.
    held: usize,
}

/// One file the `/dev/shm` store made.
#[derive(Debug)]
struct Made {
    vmo: Weak<Vmo>,
    /// The process that made it, by pid.
    creator: u32,
    /// Set when that process was killed for memory.
    orphaned: bool,
    /// Set once nothing mapped it after the kill.
    quiet: Option<Quiet>,
}

/// Every file the store made and still has.
static MADE: SpinLock<Vec<Made>> = SpinLock::new(Vec::new());

/// Whether the reaper's task runs.
static REAPING: AtomicBool = AtomicBool::new(false);

/// The `/dev/shm` store made `vmo` for the running process. With no process
/// (the kernel's own) or no room in the list, the file is not listed and is never
/// freed this way, as before.
pub(crate) fn made(vmo: &Arc<Vmo>) {
    let Some(process) = crate::syscall::process::current() else {
        return;
    };
    let creator = process.pid();
    let mut list = MADE.lock();
    list.retain(|made| made.vmo.strong_count() > 0);
    // FALLIBLE: a file not listed for want of memory is kept, as without the rule.
    if list.try_reserve(1).is_err() {
        return;
    }
    // NOALLOC: into the room reserved fallibly just above.
    list.push(Made {
        vmo: Arc::downgrade(vmo),
        creator,
        orphaned: false,
        quiet: None,
    });
}

/// Process `pid` was killed for memory: its files are the reaper's from now on.
pub(crate) fn creator_killed(pid: u32) {
    let any = {
        let mut list = MADE.lock();
        let mut any = false;
        for made in list.iter_mut().filter(|made| made.creator == pid) {
            made.orphaned = true;
            any = true;
        }
        any
    };
    if any
        && !REAPING.swap(true, Ordering::AcqRel)
        && crate::sched::spawn("shm-orphans", reap, 0, 1).is_err()
    {
        REAPING.store(false, Ordering::Release);
    }
}

/// The reaper: looks every tenth of the delay, at most [`LOOK_MOST_NANOS`], while
/// any file is orphaned.
fn reap(_: usize) {
    loop {
        let look = quiet_seconds()
            .saturating_mul(100_000_000)
            .clamp(1_000_000_000, LOOK_MOST_NANOS);
        crate::sched::sleep_for(look);
        if !look_once() {
            REAPING.store(false, Ordering::Release);
            // A kill between the last look and the flag's clearing marked a file:
            // start again rather than leave it.
            let more = MADE.lock().iter().any(|made| made.orphaned);
            if more && !REAPING.swap(true, Ordering::AcqRel) {
                continue;
            }
            return;
        }
    }
}

/// One look at `/dev/shm`: every orphaned file still named there is checked, and
/// freed when it has been quiet long enough. Answers whether any is still waiting.
fn look_once() -> bool {
    let ns = crate::fs::first_namespace();
    let ctx = ns.context();
    let Ok(directory) = ns.resolve(&ctx, None, b"/dev/shm", true) else {
        return false;
    };
    let Ok(directory) = directory.inode() else {
        return false;
    };
    let mut cursor = 0;
    let mut waiting = false;
    loop {
        let mut name = [0_u8; 256];
        let mut length = 0;
        let mut next = None;
        let _ = directory.read_dir(cursor, &mut |entry| {
            if entry.name == b"." || entry.name == b".." || entry.name.len() > name.len() {
                next = Some(entry.next);
                return false;
            }
            if let Some(room) = name.get_mut(..entry.name.len()) {
                room.copy_from_slice(entry.name);
                length = entry.name.len();
            }
            next = Some(entry.next);
            false
        });
        let Some(after) = next else {
            break;
        };
        cursor = after;
        if length == 0 {
            continue;
        }
        let Some(name) = name.get(..length) else {
            continue;
        };
        waiting |= look_at(ns, &ctx, directory.as_ref(), name);
    }
    MADE.lock().retain(|made| made.vmo.strong_count() > 0);
    waiting || MADE.lock().iter().any(|made| made.orphaned)
}

/// The file `name` in `/dev/shm`: if it is an orphan, note it quiet, cancel it on a
/// use, or free it once quiet long enough. Answers whether it is still waiting.
fn look_at(
    ns: &ferrix_vfs::Namespace,
    ctx: &ferrix_vfs::Context,
    directory: &dyn ferrix_vfs::Inode,
    name: &[u8],
) -> bool {
    let Ok(inode) = directory.lookup(name) else {
        return false;
    };
    let Some(vmo) = inode
        .mapping()
        .and_then(|object| object.downcast::<Vmo>().ok())
    else {
        return false;
    };
    let metadata = inode.metadata();
    // Ours, the directory's, and whatever else holds it.
    let held = Arc::strong_count(&inode);
    let now = crate::timer::now_nanos();
    let quiet_for = quiet_seconds().saturating_mul(1_000_000_000);
    let (creator, free) = {
        let mut list = MADE.lock();
        let Some(made) = list
            .iter_mut()
            .find(|made| made.orphaned && core::ptr::eq(made.vmo.as_ptr(), Arc::as_ptr(&vmo)))
        else {
            return false;
        };
        let creator = made.creator;
        if vmo.mapping_spaces() > 0 {
            // Its victim's mappings go as its space does; a mapping after the note
            // is a use.
            if made.quiet.take().is_some() {
                made.orphaned = false;
                drop(list);
                say_kept(name, creator);
                return false;
            }
            return true;
        }
        match made.quiet {
            None => {
                made.quiet = Some(Quiet {
                    since: now,
                    atime: metadata.atime,
                    mtime: metadata.mtime,
                    ctime: metadata.ctime,
                    held,
                });
                return true;
            }
            Some(quiet) => {
                let used = metadata.atime != quiet.atime
                    || metadata.mtime != quiet.mtime
                    || metadata.ctime != quiet.ctime
                    || held > quiet.held;
                if used {
                    made.orphaned = false;
                    made.quiet = None;
                    drop(list);
                    say_kept(name, creator);
                    return false;
                }
                (creator, now.saturating_sub(quiet.since) >= quiet_for)
            }
        }
    };
    if !free {
        return true;
    }
    let pages = vmo.committed() as u64;
    let target = Arc::as_ptr(&vmo);
    const DIRECTORY: &[u8] = b"/dev/shm/";
    let mut path = [0_u8; 9 + 256];
    let length = DIRECTORY.len() + name.len();
    if let Some(room) = path.get_mut(..DIRECTORY.len()) {
        room.copy_from_slice(DIRECTORY);
    }
    if let Some(room) = path.get_mut(DIRECTORY.len()..length) {
        room.copy_from_slice(name);
    }
    drop(inode);
    drop(vmo);
    match ns.unlink(ctx, None, path.get(..length).unwrap_or(DIRECTORY)) {
        Ok(()) => crate::console::println!(
            "  oom      /dev/shm/{}, {} KiB, made by pid {creator} killed for memory: \
             unlinked after {} s unused",
            core::str::from_utf8(name).unwrap_or("?"),
            pages * 4,
            quiet_seconds()
        ),
        Err(errno) => crate::console::println!(
            "  oom      /dev/shm/{}: made by pid {creator} killed for memory, not unlinked: \
             errno {}",
            core::str::from_utf8(name).unwrap_or("?"),
            errno.0
        ),
    }
    MADE.lock()
        .retain(|made| !core::ptr::eq(made.vmo.as_ptr(), target));
    false
}

/// An orphan used again: kept, and said.
fn say_kept(name: &[u8], creator: u32) {
    crate::console::println!(
        "  oom      /dev/shm/{}: made by pid {creator} killed for memory, used again: kept",
        core::str::from_utf8(name).unwrap_or("?")
    );
}
