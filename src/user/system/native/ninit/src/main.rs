//! The native init, its first stage (`docs/microkernel/NINIT.md`): the kernel starts it where
//! it would start `linuxd`, and it starts Linux in a job and a region of their own, hands on
//! what it was given, and ends with what Linux ends with, which is the machine's as before.
//!
//! It has no heap and reads one file, Linux's image. It maps nothing it could not let go of:
//! it has no handle to its own space, so the archive is read in pieces.

#![no_std]
#![no_main]

use core::cell::UnsafeCell;

use ferrix_cpio::MAX_HEAD;
use ferrix_linux_start::{Found, MOST_HANDLES, find, frames_of, message};
use ferrix_native::channel;
use ferrix_native::handle::{Deadline, Object as _, OwnedHandle};
use ferrix_native::job::{Job, Resource};
use ferrix_native::pending::Process;
use ferrix_native::region::{process_start_shared, region_create};
use ferrix_native::space::{Access, Space};
use ferrix_native::vmo::Vmo;
use ferrix_native_abi::asked::{Numbers, PAGE_BYTES};
use ferrix_native_abi::handle::Handle;
use ferrix_native_abi::lift::{BOOT_MAGIC, BootPage, arena_needed};
use ferrix_native_abi::restricted::SHARED_BASE;
use ferrix_native_abi::rights::{Requested, Rights};
use ferrix_native_abi::signals::Signals;
use ferrix_native_abi::types::{PROCESS_EXITED, ProcessStatus};
use ferrix_rt::Kernel;

/// What it starts.
const LINUX: &str = "sbin/linuxd";
const PAGE: usize = 4096;
/// Linux's first stack, in its region: apart from its image, which is linked a terabyte
/// under it, and from its arena. What is under it is not mapped.
const STACK_TOP: u64 = SHARED_BASE + (2 << 40);
/// It is on that stack until it has made its own, before its root is built.
const STACK_BYTES: usize = 512 * 1024;
/// A piece of the archive.
const PIECE: usize = 64 * 1024;
const _: () = assert!(MAX_HEAD <= PIECE, "an entry's head fits a piece");

/// The statuses of a start that failed: none is one of `reboot(2)`'s three.
const NO_START_PAGE: i32 = 2;
const NOT_STARTED: i32 = 3;

/// The one piece of the archive held at a time.
struct Piece(UnsafeCell<[u8; PIECE]>);

// SAFETY: this program has one thread.
unsafe impl Sync for Piece {}

static BUFFER: Piece = Piece(UnsafeCell::new([0; PIECE]));

fn owned(number: u32) -> OwnedHandle<Kernel> {
    OwnedHandle::from_raw(Kernel, Handle(number))
}

#[unsafe(no_mangle)]
extern "C" fn ferrix_rt_start(boot: usize) -> ! {
    // SAFETY: the kernel mapped a start page here, whole and read only, and it stays.
    let bytes = unsafe { &*(boot as *const [u8; PAGE_BYTES]) };
    // SAFETY: as above; its first part is this, integers alone.
    let page = unsafe { &*(boot as *const BootPage) };
    if page.magic != BOOT_MAGIC {
        ferrix_rt::exit(NO_START_PAGE);
    }
    ferrix_rt::log::use_debug_log(Handle(page.given.debug_log));
    let status = start(bytes, page.given).map(|(job, process)| {
        let ended = process
            .wait_one(Signals::TERMINATED, Deadline::Never)
            .and_then(|_| process.status());
        // Its programs go with it, whoever of them is left; the kernel ends this
        // partition's whole job after this program (L.object.327).
        let _ = job.kill();
        ended
    });
    match status {
        Ok(Ok(status)) => {
            ferrix_rt::notice!("ninit    linuxd ended: {status:?}");
            ferrix_rt::exit(own(status))
        }
        Ok(Err(why)) => {
            ferrix_rt::notice!("ninit    linuxd's end cannot be told: {why:?}");
            ferrix_rt::exit(NOT_STARTED)
        }
        Err(why) => {
            ferrix_rt::notice!("ninit    linuxd was not started: {why}");
            ferrix_rt::exit(NOT_STARTED)
        }
    }
}

/// This program's status for Linux's `status`: its own, `reboot(2)`'s three among them, and
/// for a signal what a shell says.
fn own(status: ProcessStatus) -> i32 {
    let value = i32::try_from(status.value).unwrap_or(i32::MAX);
    if status.state == PROCESS_EXITED {
        value
    } else {
        value.saturating_add(128)
    }
}

/// Start Linux with what `given` names. The archive and the channel ends go to it; of the
/// log and the console it gets a copy, and the first stays here, for this program's lines and
/// for the next Linux.
fn start(
    page: &[u8; PAGE_BYTES],
    given: Numbers,
) -> Result<(Job<Kernel>, Process<Kernel>), &'static str> {
    let partition = Job::from_owned(owned(given.job));
    let job = partition.create_child().map_err(|_| "no job for it")?;
    // What the partition is promised, where the kernel promises: none under a heap.
    let promised = partition
        .quota(Resource::Reserve)
        .map_or(0, |reserve| reserve.limit);
    job.set_limit(Resource::Memory, most(&given, promised))
        .map_err(|_| "its memory could not be limited")?;
    let (region, space) = region_create(&job).map_err(|_| "no region for it")?;
    let archive = Vmo::from_owned(owned(given.archive));
    let length = usize::try_from(given.archive_bytes).map_err(|_| "an archive past any")?;
    let loaded = load(&archive, length, &space)?;
    let top = usize::try_from(STACK_TOP).map_err(|_| "no region on this architecture")?;
    let low = top - STACK_BYTES;
    let _ = space
        .allocate(Some(low), STACK_BYTES, Access::ReadWrite)
        .map_err(|_| "no stack for it")?;
    drop(space);
    // Its own space's handle goes at once, and the region's with the rest below.
    let (process, _) = region
        .process_create(&job, b"linuxd")
        .map_err(|_| "no process for it")?;
    let copy = |number: u32, rights: Rights| {
        core::mem::ManuallyDrop::new(owned(number))
            .duplicate(Requested::Exactly(rights | Rights::TRANSFER))
            .map_err(|_| "a handle could not be copied for it")
    };
    // The kernel's own rights to a partition's job: it came with `SUPERVISE` besides.
    let inner = job
        .as_owned()
        .duplicate(Requested::Exactly(Rights::JOB))
        .map_err(|_| "no second handle to its job")?;
    let other = |number: u32| (number != 0).then(|| owned(number));
    // In `ferrix_linux_start::named`'s order.
    let places: [Option<OwnedHandle<Kernel>>; MOST_HANDLES] = [
        Some(region.into_owned()),
        Some(inner),
        Some(archive.into_owned()),
        Some(copy(given.debug_log, Rights::WRITE)?),
        Some(copy(given.console, Rights::READ)?),
        other(given.devmgr),
        other(given.cores),
        other(given.files),
        other(given.net_cores),
    ];
    let numbers = Numbers {
        frames: left(
            &given,
            loaded.frames + (STACK_BYTES / PAGE) as u64,
            promised != 0,
        )?,
        ..given
    };
    let (near, far) = channel::create(Kernel).map_err(|_| "no channel for it")?;
    near.write_slots(&message(page, &numbers), &mut together(places))
        .map_err(|_| "its start could not be written")?;
    process_start_shared(&process, loaded.entry, top, Some(far.into_owned()))
        .map_err(|_| "its process would not start")?;
    ferrix_rt::notice!(
        "ninit    linuxd started, {} frames of its memory for its image",
        loaded.frames
    );
    Ok((job, process))
}

/// The most memory Linux's job may have, in bytes: what the partition has but for this
/// program's own. That is what it is `promised`; where nothing is, what its figure is seven
/// eighths of (`docs/microkernel/K16.md` §4.1, L.object.431).
///
/// So that who runs out is ended inside that job. With the partition's whole memory gone and
/// no limit full, the kernel looks among all there is, where this program, `linuxd` and every
/// program of Linux's count as nothing, and of equals takes the oldest: this one.
fn most(given: &Numbers, promised: u64) -> u64 {
    /// A mebibyte: this program's stack, its tables and its handles.
    const OWN: u64 = 1 << 20;
    // Only `test-ninit`'s build: less than Linux comes up in.
    let starved: Option<u64> =
        option_env!("FERRIX_TEST_NINIT_LIMIT_MIB").and_then(|text| text.parse().ok());
    if let Some(mebibytes) = starved {
        return mebibytes << 20;
    }
    let whole = if promised == 0 {
        let frames = given.frames.saturating_add(given.frames / 7);
        frames.saturating_mul(PAGE as u64)
    } else {
        promised
    };
    whole.saturating_sub(OWN)
}

/// The frames that are Linux's arena's once `paid` of them are its image's and its stack's:
/// what was paid is not the arena's to have. Where the partition is `promised` its memory the
/// kernel held the whole figure to what the arena needs, before anything was paid of it, so
/// what is left is held to the same here. Elsewhere it refuses no machine, nor does this.
fn left(given: &Numbers, paid: u64, promised: bool) -> Result<u64, &'static str> {
    let left = given.frames.saturating_sub(paid);
    let needed = arena_needed(given.archive_bytes);
    if promised && left < needed && needed <= given.frames {
        ferrix_rt::notice!(
            "ninit    {left} frames are left for linuxd's arena, and its root and programs need {needed}"
        );
        return Err("the machine is too small");
    }
    Ok(left)
}

/// `places` with those that hold something first, in their order.
fn together(
    places: [Option<OwnedHandle<Kernel>>; MOST_HANDLES],
) -> [Option<OwnedHandle<Kernel>>; MOST_HANDLES] {
    let mut out = [const { None }; MOST_HANDLES];
    for (slot, handle) in out.iter_mut().zip(places.into_iter().flatten()) {
        *slot = Some(handle);
    }
    out
}

/// Linux's image, in its region.
struct Loaded {
    entry: usize,
    frames: u64,
}

/// Linux's image from `archive`, `length` bytes long, into `space`, at the addresses it is
/// linked at: each segment's pages, its bytes, then what the segment may do. The kernel
/// refuses a page that may be written and run.
fn load(
    archive: &Vmo<Kernel>,
    length: usize,
    space: &Space<Kernel>,
) -> Result<Loaded, &'static str> {
    // SAFETY: this program has one thread, and this function, the one user of it, is
    // called once.
    let buffer = unsafe { &mut *BUFFER.0.get() };
    let (piece, head) = buffer.split_at_mut(PIECE / 2);
    let read = |offset: usize, into: &mut [u8]| archive.read(into, offset as u64).is_ok();
    let Found { at, length } = find(length, LINUX, piece, read).ok_or("no sbin/linuxd")?;
    let head = head
        .get_mut(..length.min(PIECE / 2))
        .ok_or("no room for its head")?;
    if !read(at, head) {
        return Err("its head could not be read");
    }
    let image = ferrix_elf::Elf::parse(head).map_err(|_| "it is no program")?;
    image
        .validate_segments_within(length as u64)
        .map_err(|_| "it is malformed")?;
    for segment in image.loadable() {
        let first = usize::try_from(segment.vaddr).map_err(|_| "a segment out of reach")?;
        let memory = usize::try_from(segment.memsz).map_err(|_| "a segment out of reach")?;
        let bytes = usize::try_from(segment.filesz).map_err(|_| "a segment out of reach")?;
        let from = at + usize::try_from(segment.offset).map_err(|_| "a segment out of reach")?;
        let low = first & !(PAGE - 1);
        let pages = (first + memory).next_multiple_of(PAGE) - low;
        let _ = space
            .allocate(Some(low), pages, Access::ReadWrite)
            .map_err(|_| "no memory for its image")?;
        let mut done = 0;
        while done < bytes {
            let some = piece
                .get_mut(..(bytes - done).min(PIECE / 2))
                .ok_or("no room for a piece")?;
            if !read(from + done, some) {
                return Err("its image could not be read");
            }
            match space.write(first + done, some) {
                Ok(wrote) if wrote != 0 => done += wrote,
                _ => return Err("its image could not be written"),
            }
        }
        let access = match (segment.is_executable(), segment.is_writable()) {
            (true, _) => Access::ReadExecute,
            (false, true) => Access::ReadWrite,
            (false, false) => Access::Read,
        };
        space
            .protect(low, pages, access)
            .map_err(|_| "its image's pages would not take their rights")?;
    }
    Ok(Loaded {
        entry: usize::try_from(image.entry()).map_err(|_| "an entry out of reach")?,
        frames: frames_of(&image),
    })
}
