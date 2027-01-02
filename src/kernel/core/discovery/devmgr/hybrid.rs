//! What a kernel with the Linux layer in it does for `devmgr` past its start: it hears its
//! REPORT and what it says later, keeps which driver drives what for sysfs and how each
//! ended for the checks, and starts it again from what the first start read. No
//! `personality=user` kernel builds this file (docs/microkernel/FIRST-PROCESS.md §9.2).
use super::*;
use crate::devmgr_policy::Request;
use crate::fallible::AllocError;
use crate::object::channel::ReadError;
use crate::object::process::{Exit, ProcessRef};
use crate::sched::WaitQueue;
use crate::timer;
use core::sync::atomic::AtomicU64;
use ferrix_blkring::Location;
use ferrix_devmgr_proto::{ANSWER_FAILED, BUS_PCI, BUS_PLATFORM, Message, SHORT_BYTES};
use ferrix_native_abi::signals::Signals;
use ferrix_native_abi::types::CHANNEL_MAX_BYTES;

/// How long `devmgr` has to start every driver and report: a driver resets
/// and negotiates with its device, and the kernel's ring task publishes on
/// HELLO; generous under TCG.
const REPORT_PATIENCE_NANOS: u64 = 20_000_000_000;

/// How long a write to `bind` or `unbind` waits for `devmgr`'s DONE: a bind
/// starts a driver and waits for it to publish, which takes seconds under
/// TCG, as REPORT does.
pub(crate) const REQUEST_PATIENCE_NANOS: u64 = REPORT_PATIENCE_NANOS;

/// The kernel's end of `devmgr`'s bootstrap channel, once it is started.
pub(super) static CHANNEL: SpinLock<Option<Arc<Endpoint>>> = SpinLock::new(None);

/// The bus a driver drives devices on, as sysfs lists it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bus {
    /// PCI functions: `/sys/bus/pci`.
    Pci,
    /// Device tree nodes: `/sys/bus/platform`.
    Platform,
}

/// What `devmgr` has said about drivers: which it has, and which drives
/// which device. `devmgr` owns these facts -- its table matches devices to
/// drivers, and it starts and stops them -- and the kernel only keeps what it
/// was told, for sysfs to show (`docs/SYSFS.md` Â§3).
#[derive(Debug)]
pub(super) struct Bindings {
    /// The drivers the manifest names, in DEVICES' order: a driver's number
    /// in every message is its place here.
    pub(super) names: Vec<[u8; NAME_BYTES]>,
    /// The drivers `devmgr` said it can start, each with its bus.
    drivers: Vec<(u16, Bus)>,
    /// Which driver drives which device, by the device's index in
    /// `device::devices()`.
    bound: Vec<(usize, u16)>,
}

pub(super) static BINDINGS: SpinLock<Bindings> = SpinLock::new(Bindings {
    names: Vec::new(),
    drivers: Vec::new(),
    bound: Vec::new(),
});

/// Requests sent and not yet collected: each token, and `devmgr`'s answer
/// once DONE has come.
pub(crate) static PENDING: SpinLock<Vec<(u16, Option<u32>)>> = SpinLock::new(Vec::new());

/// Woken whenever an answer arrives, or `devmgr` goes.
pub(crate) static ANSWERED: WaitQueue = WaitQueue::new();

/// A driver's name, as the manifest gave it: a fixed array, so handing one
/// out allocates nothing. Reads as the name without its padding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DriverName([u8; NAME_BYTES]);

impl core::ops::Deref for DriverName {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        name_bytes(&self.0)
    }
}

/// The driver that drives the device with index `device`, if one does.
pub fn driver_of(device: usize) -> Option<(u16, DriverName)> {
    let bindings = BINDINGS.lock();
    let (_, driver) = bindings.bound.iter().find(|(at, _)| *at == device)?;
    let name = bindings.names.get(usize::from(*driver))?;
    Some((*driver, DriverName(*name)))
}

/// Reports from `devmgr` that there was no memory to record: sysfs does not
/// show those bindings.
static UNRECORDED: AtomicU64 = AtomicU64::new(0);

/// Take in what a message from `devmgr` says about drivers. Answers whether
/// it was such a message.
fn record(message: Message) -> bool {
    match message {
        Message::Driver { driver, bus } => {
            let bus = match bus {
                BUS_PCI => Bus::Pci,
                BUS_PLATFORM => Bus::Platform,
                _ => return true,
            };
            let Ok(driver) = u16::try_from(driver) else {
                return true;
            };
            let mut bindings = BINDINGS.lock();
            if !bindings.drivers.iter().any(|(at, _)| *at == driver)
                && fallible::push_within(&mut bindings.drivers, (driver, bus)).is_err()
            {
                // sysfs will not list the driver: the table is full at the room
                // its first read took, and refuses rather than grows.
                let _ = UNRECORDED.fetch_add(1, Ordering::Relaxed);
            }
        }
        Message::Bound { device, driver } => {
            let (Ok(device), Ok(driver)) = (usize::try_from(device), u16::try_from(driver)) else {
                return true;
            };
            let mut bindings = BINDINGS.lock();
            bindings.bound.retain(|(at, _)| *at != device);
            if fallible::push_within(&mut bindings.bound, (device, driver)).is_err() {
                let _ = UNRECORDED.fetch_add(1, Ordering::Relaxed);
            }
        }
        Message::Unbound { device } => {
            if let Ok(device) = usize::try_from(device) {
                BINDINGS.lock().bound.retain(|(at, _)| *at != device);
            }
        }
        Message::Done { token, answer } => {
            if let Some((_, slot)) = PENDING.lock().iter_mut().find(|(at, _)| *at == token) {
                *slot = Some(answer);
            }
            ANSWERED.wake_all();
        }
        _ => return false,
    }
    true
}

/// How the driver of the device at `location` ended, if one was noted and
/// has.
pub fn driver_ending(location: Location) -> Option<(i32, Option<u32>)> {
    let exit = DRIVER_ENDINGS
        .lock()
        .iter()
        .find(|(at, _)| *at == location)
        .map(|(_, exit)| Arc::clone(exit))?;
    exit.status().map(|status| (status, exit.signal()))
}

/// A start's [`Set`], and whether it came from [`KEPT`].
struct Files {
    /// The program, the names and the images.
    set: Arc<Set>,
    /// Whether this is a start after the first, from the kept set.
    kept: bool,
}

impl Files {
    /// The images, for a DEVICES message of their own.
    fn images(&self) -> Result<Vec<Arc<Vmo>>, &'static str> {
        fallible::try_to_vec(&self.set.images).map_err(|_| "no memory for the drivers' images")
    }
}

/// The set the first `devmgr` pid 1 started was started with, kept for every
/// start after it (`L.user.174`): what MINIX 3's reincarnation server keeps
/// of a disk driver it may have to start again, and Fuchsia's bootfs of its
/// driver manager. After the root's switch the tmpfs those files were read
/// from is given back (`fs::release`), and the root disk's own driver dies
/// with a `devmgr`'s job, so no later start could read them from either
/// (`docs/RAM-RELEASE.md` Â§2). Only under `ferrix.devmgr=init`: on the
/// kernel path nothing starts a second `devmgr`.
///
/// The images are VMOs the kernel wrote once and hands with `READ` and
/// `TRANSFER` only, so nothing can change them; a start checks they have not
/// changed all the same, by [`fingerprint`], and refuses if they have.
static KEPT: SpinLock<Option<Arc<Set>>> = SpinLock::new(None);

/// Read `devmgr`, the manifest and every driver it names through the
/// registered reader -- or, after the first start under
/// `ferrix.devmgr=init`, take the [`KEPT`] set -- and note the names for
/// sysfs. `Ok(None)` without `/sbin/devmgr`.
fn read_files() -> Result<Option<Files>, &'static str> {
    let kept = KEPT.lock().clone();
    let (set, kept) = match kept {
        Some(set) => {
            if fingerprint(&set.image, &set.images, &set.pages) != Some(set.fingerprint) {
                crate::console::println!(
                    "  devmgr   the kept set is not as it was kept: its fingerprint differs; \
                     devmgr is not started"
                );
                return Err("devmgr's kept set changed after it was kept");
            }
            (set, true)
        }
        None => match read_set()? {
            Some(set) => {
                if by_init() {
                    *KEPT.lock() = Some(Arc::clone(&set));
                }
                (set, false)
            }
            None => return Ok(None),
        },
    };
    let mut bindings = BINDINGS.lock();
    bindings.names.clear();
    fallible::try_extend_from_slice(&mut bindings.names, &set.names)
        .map_err(|_| "no memory for the drivers' names")?;
    take_room(&mut bindings, set.names.len())?;
    Ok(Some(Files { set, kept }))
}

/// The room of the tables `devmgr`'s messages and its drivers fill, taken at its first
/// read: a driver each of the manifest's,
/// and a binding and an ending each of the devices, whose slice is fixed once
/// enumerated (`device::devices` answers a `'static` slice set once). A later read
/// takes nothing: the room is there. From here on a full table refuses at the push,
/// by [`fallible::push_within`], and never grows.
fn take_room(bindings: &mut Bindings, drivers: usize) -> Result<(), &'static str> {
    let devices = device::devices().len();
    let short = |vec_len: usize, want: usize| want.saturating_sub(vec_len);
    let drivers_short = short(bindings.drivers.len(), drivers);
    let bound_short = short(bindings.bound.len(), devices);
    fallible::try_reserve(&mut bindings.drivers, drivers_short)
        .and_then(|()| fallible::try_reserve(&mut bindings.bound, bound_short))
        .map_err(|_| "no memory for the drivers' tables")?;
    let mut endings = DRIVER_ENDINGS.lock();
    let endings_short = short(endings.len(), devices);
    fallible::try_reserve(&mut endings, endings_short)
        .map_err(|_| "no memory for the drivers' endings")
}

/// One FNV-1a over `program` and every page of `images`, read back from
/// the VMOs: what [`KEPT`] is checked against before each later start. Not a
/// defence against a writer, of which there is none, but the evidence that
/// none changed what a start hands on. `None` when a page does not read.
pub(super) fn fingerprint(program: &[u8], images: &[Arc<Vmo>], pages: &[u64]) -> Option<u64> {
    Catalog::fingerprint(
        program,
        images,
        pages,
        PAGE_SIZE as usize,
        |vmo, index, offset, piece| vmo.read_page(index, offset, piece).ok(),
    )
}

/// Whether the command line said `ferrix.devmgr=init`.
pub(super) static BY_INIT: AtomicBool = AtomicBool::new(false);

/// The process that last mapped each device's registers or took its interrupt,
/// as how it ends, by the device's PCI location: what a check that waits for a
/// driver's work looks at to say the driver died, and how, rather than that the
/// work never came. The record outlives the process, and the latest such
/// process replaces it: a boot check's own processes use a device before
/// devmgr's driver does.
static DRIVER_ENDINGS: SpinLock<Vec<(Location, Arc<Exit>)>> = SpinLock::new(Vec::new());

/// Note that `driver` mapped `node`'s registers or took its interrupt: it is
/// that device's driver now. Cheap when it is already noted, which every call
/// after its first is.
pub(crate) fn note_driver(node: &device::DeviceNode, driver: &Process) {
    let Some(location) = location_of(node) else {
        return;
    };
    note_ending(location, driver.exit_record());
}

/// Note `exit` as how the driver of the device at `location` ends: [`note_driver`]'s
/// table, refused when full at the room taken at `devmgr`'s first read.
fn note_ending(location: Location, exit: Arc<Exit>) {
    let replaced = {
        let mut drivers = DRIVER_ENDINGS.lock();
        match drivers.iter_mut().find(|(at, _)| *at == location) {
            Some((_, noted)) if Arc::ptr_eq(noted, &exit) => None,
            Some((_, noted)) => Some(core::mem::replace(noted, exit)),
            // Not noted when the table is full at that room: a check that asks
            // how the driver ended hears nothing, and nothing else depends on it.
            None => {
                let _ = fallible::push_within(&mut drivers, (location, exit));
                None
            }
        }
    };
    // A record let go of here may be the last reference to how an old driver
    // ended, and is dropped with the table unlocked.
    drop(replaced);
}

/// The PCI location `devmgr`'s messages and every ring's HELLO name `node`
/// by, if it is a PCI function.
pub fn location_of(node: &device::DeviceNode) -> Option<Location> {
    let device::Location::Pci(address) = node.location() else {
        return None;
    };
    Some(Location::new(
        address.segment(),
        address.bus(),
        (address.device() << 3) | address.function(),
    ))
}

/// The drivers `devmgr` can start on `bus`: each one's number and name.
///
/// # Errors
///
/// [`AllocError`] when there is no memory for the list.
pub fn drivers_on(bus: Bus) -> Result<Vec<(u16, DriverName)>, AllocError> {
    let bindings = BINDINGS.lock();
    fallible::try_collect(
        bindings
            .drivers
            .iter()
            .filter(|(_, on)| *on == bus)
            .filter_map(|&(driver, _)| {
                let name = bindings.names.get(usize::from(driver))?;
                Some((driver, DriverName(*name)))
            }),
    )
}

/// The devices `driver` drives, by index, ascending.
///
/// # Errors
///
/// [`AllocError`] when there is no memory for the list.
pub fn bound_to(driver: u16) -> Result<Vec<usize>, AllocError> {
    let mut devices: Vec<usize> = fallible::try_collect(
        BINDINGS
            .lock()
            .bound
            .iter()
            .filter(|(_, by)| *by == driver)
            .map(|(device, _)| *device),
    )?;
    devices.sort_unstable();
    Ok(devices)
}

/// Ask `devmgr` to bind `driver` to the device with index `device`, or to
/// unbind it, and wait for the answer. The caller has checked what Linux
/// checks before it asks a driver anything: that the device exists on the
/// driver's bus, and for an unbind that this driver drives it.
///
/// # Errors
///
/// `ENODEV` when `devmgr` will not -- no such device, or the driver does not
/// take it -- or is not there; `EBUSY` when the device already has a
/// driver; `EIO` when the driver was started and did not publish, or
/// `devmgr` went; `ETIMEDOUT` when no answer came within the patience.
pub fn request(kind: Request, device: usize, driver: u16) -> Result<(), Errno> {
    let channel = CHANNEL.lock().clone().ok_or(Errno::ENODEV)?;
    crate::devmgr_policy::exchange(kind, device, driver, |token, message| {
        let bytes = fallible::try_to_vec(&message.encode()).map_err(|_| Errno::ENOMEM)?;
        fallible::try_push(&mut PENDING.lock(), (token, None)).map_err(|_| Errno::ENOMEM)?;
        let sent = channel.write(Sender::KERNEL, bytes, 0, || Ok::<_, Infallible>(Vec::new()));
        Ok(sent.is_ok())
    })
}

/// Say on the console how a request through sysfs went.
pub(crate) fn report_request(kind: Request, device: usize, driver: u16, result: Result<(), Errno>) {
    let what = match kind {
        Request::Bind => "bind",
        Request::Unbind => "unbind",
    };
    let at = device::devices().get(device).map(|node| node.location());
    let name = BINDINGS
        .lock()
        .names
        .get(usize::from(driver))
        .map_or(DriverName([0; NAME_BYTES]), |name| DriverName(*name));
    let name = core::str::from_utf8(&name).unwrap_or("?");
    match (at, result) {
        (Some(at), Ok(())) => crate::console::println!(
            "  devmgr   {what} of {name} and the device at {at}, asked through sysfs: done"
        ),
        (Some(at), Err(errno)) => {
            let said = match errno {
                Errno::ENODEV => "ENODEV",
                Errno::EBUSY => "EBUSY",
                Errno::ETIMEDOUT => "ETIMEDOUT",
                _ => "EIO",
            };
            crate::console::println!(
                "  devmgr   {what} of {name} and the device at {at}, asked through sysfs: {said}"
            );
        }
        (None, _) => {}
    }
}

/// `devmgr` is gone: nothing it said about drivers holds any longer, and no
/// request will be answered.
fn forget_devmgr() {
    {
        let mut bindings = BINDINGS.lock();
        bindings.drivers.clear();
        bindings.bound.clear();
    }
    for (_, answer) in PENDING.lock().iter_mut() {
        if answer.is_none() {
            *answer = Some(ANSWER_FAILED);
        }
    }
    ANSWERED.wake_all();
}

/// Put `devmgr_end` in `process`'s table as its bootstrap handle, and start
/// it with the handle's value.
///
/// Through what the personality registered ([`native::Processes`]): the ELF
/// loader and the process it loads into are above the item. The kernel's end
/// of the channel is published once devmgr's start is claimed and its task
/// made, and before it runs. The task runs for the life of the machine;
/// nothing here joins it.
fn start_program(
    process: &Arc<dyn Host>,
    at: EntryPoint,
    devmgr_end: Arc<Endpoint>,
    kernel_end: &Arc<Endpoint>,
) -> Result<(), &'static str> {
    let processes = native::processes().ok_or("nothing is registered to start devmgr with")?;
    let bootstrap = process
        .core()
        // FALLIBLE: the handle table's insert hands the object back.
        .with_handles(|table| table.insert(Object::Channel(devmgr_end), Rights::CHANNEL))
        .map_err(|_| "no room for devmgr's bootstrap handle")?;
    let mut publish = || {
        *CHANNEL.lock() = Some(Arc::clone(kernel_end));
        Ok(u64::from(bootstrap.0))
    };
    (processes.start)(process, Some(at), &mut publish).map_err(|why| match why {
        StartRefused::Claimed => "devmgr could not be claimed to start",
        StartRefused::NoTask | StartRefused::Argument(_) => "devmgr could not be started",
    })
}

/// What `devmgr` reported, for the boot log.
#[derive(Debug, Clone, Copy)]
pub struct Report {
    /// Device nodes handed over.
    pub devices: usize,
    /// Driver images handed over.
    pub drivers: usize,
    /// Drivers started whose disks the kernel accepted.
    pub started: u32,
    /// Devices that matched a driver and got none.
    pub failed: u32,
}

/// Start `devmgr` and wait for its REPORT. `Ok(None)` when the image carries
/// no `/sbin/devmgr`, which a boot without native programs is.
///
/// # Errors
///
/// What did not happen, as a sentence: `devmgr` could not be started, or
/// said nothing in time, or something other than REPORT.
pub fn start() -> Result<Option<Report>, &'static str> {
    let Some(files) = read_files()? else {
        return Ok(None);
    };
    let drivers = files.set.names.len();
    let (kernel_end, devmgr_end) =
        Endpoint::pair().map_err(|_| "no memory for devmgr's channel")?;
    let devices = write_devices(
        &kernel_end,
        files.images()?,
        devmgr_job()?,
        None,
        None,
        None,
    )?;
    let (process, at) = load(&files.set.image)?;
    start_program(&process, at, devmgr_end, &kernel_end)?;

    let (started, failed) = report(&kernel_end)?;
    if sched::spawn("devmgr listener", listen, 0, ferrix_sched::NICE_0_WEIGHT).is_err() {
        return Err("no task to hear devmgr on");
    }
    Ok(Some(Report {
        devices,
        drivers,
        started,
        failed,
    }))
}

/// Whether the one starter there is has been given out.
static STARTER_GIVEN: AtomicBool = AtomicBool::new(false);

/// The starter, for pid 1's bootstrap channel: once, and only under
/// `ferrix.devmgr=init`. `None` otherwise.
pub(crate) fn starter() -> Option<Object> {
    if !by_init() || STARTER_GIVEN.swap(true, Ordering::AcqRel) {
        return None;
    }
    Some(Object::Starter)
}

/// The `devmgr` a starter started, and the job it was started in.
struct Running {
    /// How it ended, once it has.
    exit: Arc<Exit>,
    /// Its job, which holds its drivers' jobs.
    job: Arc<Job>,
}

/// The last `devmgr` [`devmgr_start`] started.
static RUNNING: SpinLock<Option<Running>> = SpinLock::new(None);

/// Whether the `devmgr` a starter started has reported, and the queue
/// woken when it does, or when it could not.
static REPORTED: AtomicBool = AtomicBool::new(false);
static REPORTED_QUEUE: WaitQueue = WaitQueue::new();

/// What a started `devmgr` was handed, for its REPORT line: device nodes,
/// drivers, and whether they came from the [`KEPT`] set.
static HANDED: SpinLock<(usize, usize, bool)> = SpinLock::new((0, 0, false));

/// Wait until the `devmgr` pid 1 started has reported, or `deadline` passes.
/// Whether it reported.
pub fn wait_reported(deadline: u64) -> bool {
    REPORTED_QUEUE.wait_until_deadline(|| REPORTED.load(Ordering::Acquire), deadline)
}

/// `devmgr_start(starter, job)`: start `devmgr` in `job` for the holder of
/// the starter, and answer a handle to the process (`docs/INIT.md` Â§7.3).
/// Every start is checked as it is made ([`handed_only_to_devmgr`]).
///
/// The kernel does all of it: reads `devmgr` and the drivers, writes DEVICES
/// on a channel whose other end becomes `devmgr`'s bootstrap handle, makes
/// the process in `job` and starts it. The caller gets
/// [`Rights::PROCESS`] on the process, which starts, waits and reads how it
/// ended and reaches nothing inside it: no call reads or writes its memory
/// or takes its handles, and `process_start` on it is `BAD_STATE`, since it
/// has started. `ALREADY_BOUND` while a `devmgr` it started lives;
/// `BAD_STATE` after, until every process in that `devmgr`'s job has ended,
/// and then every device is quiesced before the next one is handed them.
pub(crate) fn devmgr_start(caller: &dyn Host, registers: &[u64; 6]) -> Result<usize, Errno> {
    let [starter, job, ..] = *registers;
    let core = caller.core();
    let job = starter_and_job(core, starter, job)?;
    may_start_again()?;
    let drivers = job.id();
    let started = start_in(job)?;
    let handle = native::insert_new(core, Object::Process(started.created), Rights::PROCESS)?;
    if let Err(problem) = handed_only_to_devmgr(caller, &started.process, &started.end, handle) {
        crate::panic::fatal!(
            crate::panic::catalog::DEVMGR_BY_INIT,
            "devmgr started by pid 1 self-check failed: {problem}"
        );
    }
    crate::audit::record(
        crate::audit::DEVMGR_STARTED,
        crate::audit::Outcome::Done,
        0,
        crate::audit::Subject::of(core),
        crate::audit::Target {
            kind: crate::audit::target::PROCESS,
            id: u64::from(started.process.core().pid()),
        },
        [drivers as u32, (drivers >> 32) as u32, 0],
    );
    Ok(handle)
}

/// A `devmgr` [`start_in`] started.
struct Started {
    /// The process.
    process: Arc<dyn Host>,
    /// What the caller's handle to it is made from.
    created: ProcessRef,
    /// Its end of the DEVICES channel, for the check.
    end: Arc<Endpoint>,
}

/// Read `devmgr` and its drivers, write DEVICES, make `devmgr` in `job` and
/// start it, and start the task that hears it.
fn start_in(job: Arc<Job>) -> Result<Started, Errno> {
    let files = read_files()
        .map_err(|_| status::NO_MEMORY)?
        .ok_or(status::BAD_STATE)?;
    let drivers = files.set.names.len();
    let (kernel_end, devmgr_end) = Endpoint::pair().map_err(|_| status::NO_MEMORY)?;
    let images = files.images().map_err(|_| status::NO_MEMORY)?;
    let devices = write_devices(&kernel_end, images, Arc::clone(&job), None, None, None)
        .map_err(|_| status::NO_MEMORY)?;
    let (process, at) = load(&files.set.image).map_err(|_| status::BAD_STATE)?;
    let kill = |process: &Arc<dyn Host>| process.kill(job::KILLED_STATUS);
    if process.core().move_new_to(&job).is_err() {
        kill(&process);
        return Err(status::BAD_STATE);
    }
    let exit = process.core().exit_record();
    let Ok(created) = ProcessRef::created(Arc::clone(&process)) else {
        kill(&process);
        return Err(status::NO_MEMORY);
    };
    let end = Arc::clone(&devmgr_end);
    start_program(&process, at, devmgr_end, &kernel_end).map_err(|_| status::BAD_STATE)?;
    *HANDED.lock() = (devices, drivers, files.kept);
    REPORTED.store(false, Ordering::Release);
    let replaced = RUNNING.lock().replace(Running { exit, job });
    drop(replaced);
    let heard = sched::spawn(
        "devmgr listener",
        report_then_listen,
        0,
        ferrix_sched::NICE_0_WEIGHT,
    );
    if heard.is_err() {
        crate::console::println!("  devmgr   no task to hear devmgr on");
    }
    Ok(Started {
        process,
        created,
        end,
    })
}

/// The check `devmgr_start` makes of every start, as the caller: the
/// channel's `devmgr` end is in `devmgr`'s table and in no handle of the
/// caller's, `process_start` on the handle the caller got is `BAD_STATE` and
/// leaves that so, and a second start while it lives is `ALREADY_BOUND`.
fn handed_only_to_devmgr(
    caller: &dyn Host,
    process: &Arc<dyn Host>,
    end: &Arc<Endpoint>,
    handle: usize,
) -> Result<(), &'static str> {
    let holds = |host: &dyn Host| {
        host.core().with_handles(|table| {
            table.handles().any(|(handle, _)| {
                matches!(table.get(handle), Ok((Object::Channel(held), _)) if Arc::ptr_eq(held, end))
            })
        })
    };
    if !holds(&**process) {
        return Err("devmgr does not hold its end of the DEVICES channel");
    }
    if holds(caller) {
        return Err("the caller holds devmgr's end of the DEVICES channel");
    }
    let args = crate::trap::SyscallArgs {
        abi: crate::trap::Abi::Native,
        number: ferrix_native_abi::nr::PROCESS_START,
        args: [handle as u64, 0, 0, 0, 0, 0],
        ip: 0,
    };
    if native::dispatch(&args, Some(caller)) != Err(status::BAD_STATE) {
        return Err("process_start on the handle to a started devmgr was not BAD_STATE");
    }
    if holds(caller) {
        return Err("a call on the process handle gave the caller devmgr's channel");
    }
    if may_start_again() != Err(status::ALREADY_BOUND) {
        return Err("a second devmgr_start while devmgr lives was not ALREADY_BOUND");
    }
    if !STARTS_CHECKED.swap(true, Ordering::Relaxed) {
        crate::console::println!(
            "  devmgr   pid 1 got only a process handle: devmgr holds its DEVICES end and pid 1 \
             none, process_start on it BAD_STATE, a second start ALREADY_BOUND"
        );
    }
    Ok(())
}

/// Whether [`handed_only_to_devmgr`] has said its line.
static STARTS_CHECKED: AtomicBool = AtomicBool::new(false);

/// Refuse a second `devmgr` while the first lives, or before its drivers
/// have all ended; and before a new one, quiesce every device, as `devmgr`
/// quiesces a device whose driver died -- it cannot, having died itself.
fn may_start_again() -> Result<(), Errno> {
    {
        let running = RUNNING.lock();
        let Some(running) = running.as_ref() else {
            return Ok(());
        };
        if !running.exit.is_closed() {
            return Err(status::ALREADY_BOUND);
        }
        if !running.job.signals().intersects(Signals::EMPTY) {
            return Err(status::BAD_STATE);
        }
    }
    for node in device::devices() {
        native::quiesce(node).map_err(|_| status::BAD_STATE)?;
    }
    Ok(())
}

/// The listener of a `devmgr` pid 1 started: its REPORT, said as the
/// kernel's own start says it, then the checks that the channel went only to
/// it, then every DIED and RESTARTED after.
fn report_then_listen(_: usize) {
    let Some(channel) = CHANNEL.lock().clone() else {
        return;
    };
    let (devices, drivers, kept) = *HANDED.lock();
    let from = if kept {
        "; from the kept set, its fingerprint as when it was kept"
    } else {
        ""
    };
    match report(&channel) {
        Ok((started, failed)) => crate::console::println!(
            "  devmgr   started by pid 1: {devices} devices, {drivers} drivers, {started} started, \
             {failed} failed{from}"
        ),
        Err(why) => crate::console::println!("  devmgr   started by pid 1, and then: {why}"),
    }
    REPORTED.store(true, Ordering::Release);
    REPORTED_QUEUE.wake_all();
    listen(0);
}

/// Tell `devmgr` that the disk of the device at `location` is published.
/// Nothing, before `devmgr` is started or if it is gone.
pub fn published(location: Location) {
    let Some(channel) = CHANNEL.lock().clone() else {
        return;
    };
    let message = Message::Published {
        location: location.raw(),
    }
    .encode();
    // Not sent when there is no memory to: `devmgr` then treats the driver as
    // one that never published, as it would a driver that failed.
    let Ok(bytes) = fallible::try_to_vec(&message) else {
        return;
    };
    let _ = channel.write(Sender::KERNEL, bytes, 0, || Ok::<_, Infallible>(Vec::new()));
}

/// Wait for REPORT on `channel`.
fn report(channel: &Endpoint) -> Result<(u32, u32), &'static str> {
    let deadline = timer::now_nanos().saturating_add(REPORT_PATIENCE_NANOS);
    loop {
        match channel.read(CHANNEL_MAX_BYTES, CHANNEL_MAX_HANDLES, false) {
            Ok(message) => {
                crate::object::dispose(message.handles.into_iter().map(|(object, _)| object));
                // Its drivers, and each one it starts, come before REPORT.
                match Message::decode(&message.bytes) {
                    Ok(Message::Report { started, failed }) => return Ok((started, failed)),
                    Ok(said) if record(said) => continue,
                    _ => return Err("devmgr said something other than REPORT first"),
                }
            }
            Err(ReadError::Empty) => {}
            Err(_) => return Err("devmgr closed its channel before reporting"),
        }
        let ready = channel.waiters().wait_until_deadline(
            || {
                channel
                    .signals()
                    .intersects(Signals::READABLE | Signals::PEER_CLOSED)
            },
            deadline,
        );
        if !ready {
            return Err("devmgr reported nothing within the patience");
        }
    }
}

/// The kernel's task on `devmgr`'s channel after REPORT: prints each DIED
/// and RESTARTED.
fn listen(_: usize) {
    let Some(channel) = CHANNEL.lock().clone() else {
        return;
    };
    loop {
        match channel.read(SHORT_BYTES, CHANNEL_MAX_HANDLES, false) {
            Ok(message) => {
                crate::object::dispose(message.handles.into_iter().map(|(object, _)| object));
                match Message::decode(&message.bytes) {
                    Ok(Message::Died { location, status }) => crate::console::println!(
                        "  devmgr   the driver of {location:#010x} ended with status {status}; the device is quiesced"
                    ),
                    Ok(Message::Restarted { location, restarts }) => crate::console::println!(
                        "  devmgr   the driver of {location:#010x} was started again and published (restart {restarts})"
                    ),
                    Ok(said) => {
                        let _ = record(said);
                    }
                    Err(_) => {}
                }
            }
            Err(ReadError::Empty) => {
                let _ = channel.waiters().wait_until_deadline(
                    || {
                        channel
                            .signals()
                            .intersects(Signals::READABLE | Signals::PEER_CLOSED)
                    },
                    u64::MAX,
                );
            }
            Err(_) => {
                // A `devmgr` pid 1 started again has a channel of its own by
                // now; what this one knew is forgotten only if it is still
                // the one there is.
                let current = CHANNEL
                    .lock()
                    .as_ref()
                    .is_some_and(|now| Arc::ptr_eq(now, &channel));
                if current {
                    forget_devmgr();
                }
                crate::console::println!(
                    "  devmgr   devmgr is gone; no driver will be started again until it is"
                );
                return;
            }
        }
    }
}
