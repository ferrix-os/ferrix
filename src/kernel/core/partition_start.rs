//! Partitions made and started on the partition manager's one request
//! (`docs/microkernel/FIRST-PROCESS.md` §3, H.DEV.18). Which there are, what runs in them, what
//! they are told and how much memory they need is the manager's to say. The kernel makes a job,
//! a region and a process for each, one way for all, puts each one's handles into its own
//! table, settles the memory, seals, and starts them. The manager is given nothing of theirs.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::convert::Infallible;
use core::fmt;

use ferrix_bootinfo::{BootView, PAGE_SIZE};
#[cfg(ferrix_kernel_memory = "retyped")]
use ferrix_kernel_interfaces::PartitionMemory;
use ferrix_kernel_partition_memory::Reservations;
use ferrix_native_abi::asked::{self, Ask, Asked, NUMBERS_AT, Numbers};
use ferrix_native_abi::lift::{DEVICES_MOST, DeviceFact, EXIT_HALT, EXIT_POWER_OFF, EXIT_RESTART};
use ferrix_native_abi::restricted::SHARED_BASE;
use ferrix_native_abi::rights::Rights;
use ferrix_native_abi::types::{CHANNEL_MAX_BYTES, CHANNEL_MAX_HANDLES};
use ferrix_vma::VmaFlags;

use crate::boot_authority::{Served, not_started};
use crate::console::println;
use crate::discovery::{devmgr, first_image};
use crate::fallible;
use crate::first_rows::{FURTHER, Held, Judge, LINUXD};
use crate::mm;
use crate::object::Object;
use crate::object::bare::Bare;
use crate::object::channel::{Endpoint, ReadError, Sender};
use crate::object::job::{self, Job};
use crate::object::process::Host;
use crate::object::quota;
use crate::object::region::Region;
use crate::partition_archive::{self, Archive};
use crate::sync::SpinLock;
use crate::syscall::native::EntryPoint;
use crate::user::space::AddressSpace;
use crate::user::vmo::Vmo;

/// Where a partition's image goes, in its region.
const IMAGE_BASE: u64 = SHARED_BASE + (1 << 40);
/// Its start page, read only to it.
const START_PAGE: u64 = SHARED_BASE + (3 << 40);

/// What a partition is called on the console: its image's name, and its number past the first.
#[derive(Clone, Copy)]
struct Name<'a>(&'a [u8], usize);

impl fmt::Display for Name<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = self.0.rsplit(|&byte| byte == b'/').next().unwrap_or(&[]);
        let name = core::str::from_utf8(name).unwrap_or("?");
        match self.1 {
            0 => write!(out, "{name:<8}"),
            further => write!(out, "{name} {further}"),
        }
    }
}

/// A partition whose image is loaded.
struct Made<'a> {
    asked: Asked<'a>,
    name: Name<'a>,
    job: Arc<Job>,
    region: Arc<Region>,
    /// The debug log's number in its table.
    log: u32,
    at: EntryPoint,
}

/// A partition that wants nothing but its start.
struct Ready<'a> {
    name: Name<'a>,
    job: Arc<Job>,
    host: Arc<Bare>,
    at: EntryPoint,
}

/// Tell the manager of the machine, take its request, and make and start what it asks for.
/// Answers once the partition whose end is the machine's has ended, for `power::finish`.
pub(crate) fn run(
    view: &BootView<'_>,
    channel: &Endpoint,
    manager: u64,
    served: Served,
    patience_nanos: u64,
) {
    let request = request(view, channel, manager, patience_nanos);
    let Some(ask) = asked::parse(&request) else {
        not_started("the manager's request for partitions is malformed");
    };
    if ask.count() > 1 + served.further.len() {
        not_started("the manager asks for more partitions than the description names");
    }
    if let Err(why) = start_all(&ask, served) {
        not_started(why);
    }
}

/// Say [`asked::open`] on `channel` and wait for the answer: the one message, from the manager
/// itself and with no handle, or the boot stops.
fn request(view: &BootView<'_>, channel: &Endpoint, manager: u64, patience_nanos: u64) -> Vec<u8> {
    let read = || channel.read(CHANNEL_MAX_BYTES, CHANNEL_MAX_HANDLES, false);
    if !matches!(read(), Err(ReadError::Empty)) {
        not_started("the manager asked for partitions before it was told of the machine");
    }
    let told = facts(view).is_some_and(|body| {
        let none = || Ok::<_, Infallible>(Vec::new());
        channel.write(Sender::KERNEL, body, 0, none).is_ok()
    });
    if !told {
        not_started("the manager could not be told of the machine");
    }
    let deadline = crate::timer::now_nanos().saturating_add(patience_nanos);
    loop {
        match read() {
            Ok(message) if message.sender.process() != manager || !message.handles.is_empty() => {
                not_started("a request for partitions that is not the manager's");
            }
            Ok(message) => return message.bytes,
            Err(ReadError::Empty) if crate::timer::now_nanos() < deadline => {
                crate::sched::sleep_for(1_000_000);
            }
            // One with a channel's end, which this read does not take.
            Err(ReadError::NeedsTopology) => not_started("a request for partitions with a channel"),
            Err(_) => not_started("the manager asked for no partition in time"),
        }
    }
}

/// OPEN: the clock, the processors, the command line, and what the
/// enumeration read of each PCI function, for a sysfs: no handle, no address.
fn facts(view: &BootView<'_>) -> Option<Vec<u8>> {
    let mut facts = Vec::new();
    let (mut told, mut dropped) = (0_u32, 0_u32);
    for node in crate::device::devices() {
        let (crate::device::Location::Pci(address), Some(function)) =
            (node.location(), node.pci_function())
        else {
            continue;
        };
        if told as usize == DEVICES_MOST {
            dropped += 1;
            continue;
        }
        let fact = DeviceFact {
            location: u32::from(address.segment()) << 16
                | u32::from(address.bus()) << 8
                | u32::from(address.device()) << 3
                | u32::from(address.function()),
            vendor: function.vendor,
            device: function.device,
            class: function.class,
            subsystem_vendor: function.subsystem_vendor,
            subsystem: function.subsystem,
            revision: function.revision,
            secondary_bus: function.secondary_bus.unwrap_or(0xff),
        };
        fallible::try_extend_from_slice(&mut facts, &fact.to_bytes()).ok()?;
        told += 1;
    }
    if dropped != 0 {
        println!("  device   {dropped} past what a start page holds: no sysfs shows them");
    }
    let (line, processors) = (view.cmdline().as_bytes(), crate::smp::count() as u32);
    let mut out = Vec::new();
    for part in [
        &asked::open(view.wall_clock(), processors, told, line.len() as u32)[..],
        line,
        &facts,
    ] {
        fallible::try_extend_from_slice(&mut out, part).ok()?;
    }
    Some(out)
}

/// A partition's job, its region and its image: everything of it that is read from the
/// initramfs. It starts nothing. `apart`: each partition one speculation domain, so that a
/// switch between them is a barrier (ledger 6226 N.10).
fn make<'a>(asked: Asked<'a>, index: usize, apart: bool) -> Result<Made<'a>, &'static str> {
    let name = Name(asked.image, index);
    let job = job::root()
        .new_child_as(apart, false)
        .map_err(|_| "no job for it")?;
    #[cfg(ferrix_schedule = "windows")]
    crate::sched::windows::assign(&job, crate::sched::windows::FIRST)
        .map_err(|_| "its job took no partition")?;
    if apart {
        println!("  {name} speculation domain: {}", job.domain());
    }
    #[cfg(ferrix_kernel_memory = "retyped")]
    promise_first(&asked, name, &job)?;
    let region = Region::new(Arc::clone(&job)).map_err(|_| "no memory for a region")?;
    let at = mm::with_initrd(|archive| {
        let image = ferrix_cpio::file_named(archive, asked.image).ok_or("no such image")?;
        first_image::load_at(region.space(), image, IMAGE_BASE).map_err(|why| {
            println!("  {name} image refused: {why:?}");
            "its image was refused"
        })
    })
    .ok_or("no initramfs")??;
    // The first is the machine's own, where a starter may hand it on (L.object.450).
    let to = &*region;
    let log = match index {
        0 => give(to, Object::DebugLog, const { LINUXD.of(Held::DebugLog) }),
        _ => give(to, Object::DebugLog, const { FURTHER.of(Held::DebugLog) }),
    }?;
    Ok(Made {
        asked,
        name,
        job,
        region,
        log,
        at,
    })
}

/// K16 §4: a partition's memory is a promise, which the kernel objects made at its expense draw
/// on from here. One that asks for the rest is promised an eighth of what is free, taken again
/// as large as it can be once the initramfs is back ([`the_rest`]).
///
/// Where there is no room for the promise and for the image, whose own pages are the boot
/// task's and outside every promise, the image is not loaded: loading it would end the servers
/// beside it to make room (L.object.345). The machine's own partition then stops the boot by
/// name, and a further one is left out. By the image file's length, its symbols included and
/// its zeroed memory not.
#[cfg(ferrix_kernel_memory = "retyped")]
fn promise_first(asked: &Asked<'_>, name: Name<'_>, job: &Job) -> Result<(), &'static str> {
    let free = mm::free_frames();
    let promised = if asked.frames == 0 {
        free / 8
    } else {
        asked.frames
    };
    let image = mm::with_initrd(|archive| {
        ferrix_cpio::file_named(archive, asked.image).map_or(0, <[u8]>::len) as u64
    });
    let needed = image
        .unwrap_or(0)
        .div_ceil(PAGE_SIZE)
        .saturating_add(promised);
    let unpromised = free.saturating_sub(mm::program_floor());
    if unpromised < needed && name.1 == 0 {
        crate::panic::fatal!(
            crate::panic::catalog::RETYPED,
            "the machine is too small for kernel_memory=retyped: its partition's image and first \
             promise need {needed} frames, and {unpromised} are free and nobody's"
        );
    }
    if unpromised < needed {
        println!("  {name} needs {needed} frames, and {unpromised} are free and nobody's");
        return Err("the machine has no room for it");
    }
    job.set_kernel_reservation(promised * PAGE_SIZE)
        .map_err(|_| "no reservation for it")
}

/// The check of the promise of the rest (L.object.343), which the composition root hands in:
/// product code names no check.
#[cfg(ferrix_kernel_memory = "retyped")]
static PROMISE_CHECK: ferrix_sync::Once<crate::boot_authority::PromiseCheck> =
    ferrix_sync::Once::new();

/// Hand in the promise's check, before [`run`] (`boot_authority::set_promise_check`).
#[cfg(ferrix_kernel_memory = "retyped")]
pub(crate) fn set_promise_check(check: crate::boot_authority::PromiseCheck) {
    let _ = PROMISE_CHECK.call_once(|| check);
}

/// K16 §4.1 (`docs/microkernel/K16.md`): the promise of all that is left over, once the
/// initramfs is back and every other partition has its own, held to that order and size under
/// checks (L.object.343); and a machine whose arena would not hold the partition's root and its
/// programs refused by name before it runs (L.object.345). Answers the arena's frames.
///
/// What is left over is the pool's, the watermark's and the kernel's own. The frames of an
/// archive charged to the partition are among those it has drawn, and in no promise's way.
#[cfg(ferrix_kernel_memory = "retyped")]
fn the_rest(name: Name<'_>, job: &Arc<Job>, archive_len: u64) -> Result<u64, &'static str> {
    let drawn = job.reservation().map_or(0, |held| held.used / PAGE_SIZE);
    let (admitted, promised) = Reservations::linux(mm::free_frames() + drawn, |frames| {
        match job.set_kernel_reservation(frames * PAGE_SIZE) {
            Err(quota::ReserveError::Short(short)) => Some(short),
            _ => None,
        }
    })
    .ok_or("a reservation short by nothing")?;
    job.set_kernel_reservation(promised * PAGE_SIZE)
        .map_err(|_| "no reservation of the rest for it")?;
    // Seven eighths of the reservation, so 49/64 of what could be promised, by design (ledger
    // 7145 (f)). This eighth stays inside the reservation for what the kernel makes at the
    // partition's expense (the arena's page tables, the region and the start page, the kernel
    // heap of its objects), so that the arena, given whole, leaves room for them. Not measured:
    // an eighth is the conservative side of what they take.
    let arena = arena_of(name, promised, archive_len);
    if crate::checks::run()
        && let Some(check) = PROMISE_CHECK.get()
    {
        check(job, mm::with_initrd(|_| ()).is_some(), (admitted, arena));
    }
    Ok(arena)
}

/// The arena in a promise of `promised` frames, the rest's or a row's figure, and the stop where
/// it would not hold the machine's root and programs (L.object.345).
#[cfg(ferrix_kernel_memory = "retyped")]
fn arena_of(name: Name<'_>, promised: u64, archive_len: u64) -> u64 {
    let arena = Reservations::arena_frames(promised);
    let needed = ferrix_native_abi::lift::arena_needed(archive_len);
    println!("  {name} promised {promised} frames, its arena {arena}, {needed} needed");
    if mm::seal::arena_refused(arena, archive_len) {
        crate::panic::fatal!(
            crate::panic::catalog::RETYPED,
            "the machine is too small for kernel_memory=retyped: an arena of {arena} frames is \
             under the {needed} its partition's root and programs need: too little memory, or \
             too small a figure in its row"
        );
    }
    arena
}

/// The arena of the rest where nothing is promised (L.object.431): `serves`, whether a file
/// server is beside it, and `beside` what it and the manager would be promised; `archive_len`, the bytes of the root it unpacks. Beside the root it
/// needs the frames no program's page takes and 64 MiB for the programs, as under `retyped`
/// (`ferrix_native_abi::lift::arena_needed`).
#[cfg(not(ferrix_kernel_memory = "retyped"))]
fn the_rest(serves: bool, beside: u64, archive_len: u64) -> u64 {
    // The 64 MiB of `ferrix_native_abi::lift::ARENA_WORKING_FRAMES`.
    const BESIDE: u64 = ferrix_native_abi::lift::ARENA_KEPT_FRAMES + (64 << 20) / PAGE_SIZE;
    let least = serves.then_some(archive_len / PAGE_SIZE + BESIDE);
    Reservations::arena_unpromised(mm::free_frames(), beside / PAGE_SIZE, least)
}

/// Put an object into `region`'s table, and answer its number there.
fn give(region: &Region, object: Object, rights: Rights) -> Result<u32, &'static str> {
    region
        // NOALLOC: `insert` reserves room fallibly and answers `Err` without it.
        .with_handles(|table| table.insert(object, rights))
        .map(|handle| handle.0)
        .map_err(|_| "no room in its table")
}

impl<'a> Made<'a> {
    /// Give the partition what every one has beside what `numbers` says it was given, hold its
    /// whole table to `row` before anything runs in it (a miss stops the boot, L.object.321),
    /// map its start page with the kernel's numbers written over the manager's bytes, and
    /// make its process, which has not started.
    fn finish(
        self,
        archive: &Archive,
        frames: u64,
        row: &crate::first_rows::Rows,
        given: Numbers,
    ) -> Result<Ready<'a>, &'static str> {
        let to = &*self.region;
        let (own, job) = (Arc::clone(&self.region), Arc::clone(&self.job));
        let held = Object::Vmo(Arc::clone(&archive.0));
        // The rights of these three are the same in every partition's row.
        let numbers = Numbers {
            region: give(to, Object::Region(own), const { FURTHER.of(Held::Region) })?,
            job: give(to, Object::Job(job), const { FURTHER.of(Held::Job) })?,
            archive: give(to, held, const { FURTHER.of(Held::Archive) })?,
            debug_log: self.log,
            archive_bytes: archive.1,
            frames,
            ..given
        };
        let judged = to.with_handles(|table| {
            row.judge(table.handles().filter_map(|(handle, rights)| {
                table.get(handle).ok().map(|(object, _)| (object, rights))
            }))
        });
        judged.unwrap_or_else(|why| not_started(why));
        let page = Vmo::new_anonymous(1).map_err(|_| "no memory for its start page")?;
        page.commit_and_write(0, 0, self.asked.page)
            .and_then(|()| page.commit_and_write(0, NUMBERS_AT, &numbers.to_bytes()))
            .map_err(|_| "its start page could not be written")?;
        let _ = to
            .space()
            .map_object(Some(START_PAGE), PAGE_SIZE, page, 0, VmaFlags::READ)
            .map_err(|_| "its start page could not be mapped")?;
        let space = AddressSpace::new().map_err(|_| "no memory for a space")?;
        space
            .bind_region(to.space(), self.job.quota_index())
            .map_err(|_| "its space could not be bound to its region")?;
        to.enter().map_err(|_| "its region ended")?;
        let host = Bare::new(space, Arc::clone(&self.job), Some(self.region))
            .map_err(|_| "no memory for its process")?;
        Ok(Ready {
            name: self.name,
            job: self.job,
            host,
            at: self.at,
        })
    }
}

impl Ready<'_> {
    /// Start its process.
    fn start(&self) -> Result<(), &'static str> {
        let (entry, pid) = (self.at.entry, self.host.core().pid());
        self.host.start(entry, self.at.stack, START_PAGE)?;
        println!("  {} started at {entry:#x}, pid {pid}", self.name);
        Ok(())
    }

    /// Wait for its end. Its programs go with it (L.object.327): what is left of its job has
    /// nobody to answer its system calls. Answers its status.
    fn ended(&self) -> Option<i32> {
        let core = self.host.core();
        let _ = core.exited().wait_trusting(|| core.is_terminated());
        crate::audit::first_process_ended(core);
        println!("  {} ended with {:?}", self.name, core.exit_status());
        #[cfg(ferrix_kernel_memory = "retyped")]
        mm::seal::report();
        let killed = self.job.kill(137).unwrap_or(0);
        println!("  {} its job killed: {killed} processes left", self.name);
        core.exit_status()
    }

    /// Watch a further partition, whose end is its own, from a task of its own: made before
    /// the seal, as all else of it. The task outlives the request, and its image's name.
    fn watch(&self) -> Result<(), &'static str> {
        static WATCHED: SpinLock<[Option<Ready<'static>>; asked::MOST]> =
            SpinLock::new([const { None }; asked::MOST]);
        fn watch(index: usize) {
            let watched = WATCHED.lock().get_mut(index).and_then(Option::take);
            let _ = watched.and_then(|ready| ready.ended());
        }
        let index = self.name.1;
        if let Some(slot) = WATCHED.lock().get_mut(index) {
            *slot = Some(Ready {
                name: Name(b"partition", index),
                job: Arc::clone(&self.job),
                host: Arc::clone(&self.host),
                ..*self
            });
        }
        crate::sched::spawn("partition watch", watch, index, ferrix_sched::NICE_0_WEIGHT)
            .map(|_| ())
            .map_err(|_| "no task to watch it")
    }
}

/// What `reboot(2)` asked of the machine with the machine's partition's `status`, which only
/// the kernel can do. For any other its init ended, and the kernel's own rule for that follows
/// (`power::finish`).
fn what_was_asked(status: Option<i32>) {
    use ferrix_audit::power;
    use ferrix_bootinfo::pstore::Stop;
    let stop = |event, says, stop| {
        crate::audit::power(crate::audit::Subject::KERNEL, event);
        crate::watchdog::stop_for_shutdown(says);
        let _ = crate::console::pstore::stop(stop);
    };
    match status {
        Some(EXIT_RESTART) => {
            stop(power::RESTART, "a restart", Stop::Restart);
            crate::arch::reset();
        }
        Some(EXIT_POWER_OFF) => {
            stop(power::OFF, "a power-off", Stop::PowerOff);
            crate::arch::power_off();
        }
        Some(EXIT_HALT) => {
            stop(power::HALT, "a halt", Stop::Halt);
            crate::arch::shutdown();
        }
        _ => {}
    }
}

/// Make every partition `ask` names, settle the memory, seal, and start them: nothing of them
/// runs before the seal, and nothing is made for them after it. Then wait for the end of the
/// machine's. An error is that one's; a further one that cannot be made is said and left out.
fn start_all(ask: &Ask<'_>, served: Served) -> Result<(), &'static str> {
    // `devmgr` before any of them: its jobs' promises are figures, and the machine's
    // partition's may be the rest.
    let ends = (served.netd_ends, served.netd_partition_ends);
    let (devmgr, drivers) = devmgr::make_detached(ask.devmgr, served.block_cores, ends)
        .inspect_err(|why| println!("  devmgr   did not start: {why}"))
        .unwrap_or_default();
    let apart = ask.count() > 1;
    let mut records = ask.partitions().enumerate();
    let (_, machines) = records.next().ok_or("no partition asked for")?;
    let left_out = |name: Name<'_>, why: &&str| println!("  {name} did not start: {why}");
    // The others first: their promises are figures, and the machine's may be the rest.
    let mut others = [const { None }; asked::MOST];
    for (slot, ((index, asked), end)) in others.iter_mut().zip(records.zip(served.further)) {
        *slot = make(asked, index, apart)
            .map(|made| (made, end))
            .inspect_err(|why| left_out(Name(asked.image, index), why))
            .ok();
    }
    let first = make(machines, 0, apart)?;
    // Every image is loaded: the archive, the last read of the initramfs. One that is let go
    // is charged to its partition, whose programs then have its frames. One that is kept is
    // nobody's: inside the promise it would be counted into an arena that never has it.
    let payer = if ask.lets_go {
        first.job.quota_index()
    } else {
        quota::NONE
    };
    let archive = partition_archive::hand_on(ask.behind, payer)?;
    let frames = match first.asked.frames {
        #[cfg(ferrix_kernel_memory = "retyped")]
        0 => the_rest(first.name, &first.job, archive.1)?,
        #[cfg(not(ferrix_kernel_memory = "retyped"))]
        0 => the_rest(served.files.is_some(), served.beside, archive.1),
        // The figure is the promise, and the arena what the rest's would be of it.
        #[cfg(ferrix_kernel_memory = "retyped")]
        figure => arena_of(first.name, figure, archive.1),
        #[cfg(not(ferrix_kernel_memory = "retyped"))]
        figure => figure,
    };
    // The machine's own ends and its console.
    let region = Arc::clone(&first.region);
    let end = |end: Option<Arc<Endpoint>>| {
        end.map_or(Ok(0), |end| {
            give(
                &region,
                Object::Channel(end),
                const { LINUXD.of(Held::Channel) },
            )
        })
    };
    let numbers = Numbers {
        devmgr: end(devmgr.messages)?,
        cores: end(devmgr.cores)?,
        net_cores: end(devmgr.net_cores)?,
        files: end(served.files)?,
        console: give(&region, Object::Console, const { LINUXD.of(Held::Console) })?,
        ..Numbers::default()
    };
    let first = first.finish(&archive, frames, &LINUXD, numbers)?;
    let others = others.map(|other| {
        let (made, end) = other?;
        let (name, frames) = (made.name, made.asked.frames);
        give(
            &made.region,
            Object::Channel(end),
            const { FURTHER.of(Held::Channel) },
        )
        .and_then(|net_cores| {
            let numbers = Numbers {
                net_cores,
                ..Numbers::default()
            };
            made.finish(&archive, frames, &FURTHER, numbers)
        })
        .and_then(|ready| ready.watch().map(|()| ready))
        .inspect_err(|why| left_out(name, why))
        .ok()
    });
    drop(archive);
    #[cfg(ferrix_kernel_memory = "retyped")]
    {
        mm::seal::note_payer(&first.job);
        crate::boot_authority::seal();
    }
    if let Some(drivers) = drivers {
        drivers.start();
    }
    first.start()?;
    for other in others.iter().flatten() {
        let _ = other.start().inspect_err(|why| {
            left_out(other.name, why);
            // Ended, so that its watch does not wait for ever.
            other.host.kill(job::KILLED_STATUS);
        });
    }
    what_was_asked(first.ended());
    Ok(())
}
