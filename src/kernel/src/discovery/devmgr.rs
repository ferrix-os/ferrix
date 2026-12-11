//! Starting `devmgr`, and what the kernel says to it: `docs/DEVMGR.md` §2.
//!
//! After the boot checks and before `init`, the kernel reads `/sbin/devmgr`
//! and every driver the initramfs lists in `/lib/drivers/MANIFEST` out of the
//! root, puts each driver's image in an anonymous VMO, and starts `devmgr`
//! as a native process whose bootstrap channel already holds one DEVICES
//! message: a job, every device node twice, and the images by name. It then
//! waits for `devmgr`'s REPORT, which says what it started, and prints it.
//! From then on the kernel's end of the channel carries PUBLISHED to
//! `devmgr` whenever a ring on a device accepts a HELLO, and DIED from it,
//! which a task of the kernel's prints.
//!
//! Under `ferrix.devmgr=init` the files the first start read are kept, and
//! every later start pid 1 asks for is made from those copies, never from a
//! path: by then `/` may be on a disk whose driver died with the last
//! `devmgr`, and the tmpfs the files came from given back (`KEPT`,
//! `docs/RAM-RELEASE.md` §2).
//!
//! The kernel reads the images; it never runs them. An image is memory
//! `process_create` loads, never a file mapping, which is what keeps a driver
//! from ever faulting on the disk it serves (`docs/DEVMGR.md` §5).
//!
//! The images are read through a [`ReadFile`] the filesystem registers at
//! bring-up, not by naming the filesystem: `devmgr` is part of the certified
//! item and the filesystem is not (`docs/certification/ITEM.md`).

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::convert::Infallible;
use core::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering};

use ferrix_blkring::Location;
use ferrix_blkring::control::DEVICE_RIGHTS;
use ferrix_bootinfo::{BootView, PAGE_SIZE, option_in};
use ferrix_devmgr_proto::{
    ANSWER_BUSY, ANSWER_DONE, ANSWER_FAILED, ANSWER_NO_DEVICE, BUS_PCI, BUS_PLATFORM,
    DEVICES_MAX_BYTES, Devices, Message, NAME_BYTES, SHORT_BYTES,
};
use ferrix_errno::Errno;
use ferrix_native_abi::handle::Handle;
use ferrix_native_abi::rights::Rights;
use ferrix_native_abi::signals::Signals;
use ferrix_native_abi::status;
use ferrix_native_abi::types::{CHANNEL_MAX_BYTES, CHANNEL_MAX_HANDLES};
use ferrix_sync::Once;

#[cfg(not(ferrix_personality = "user"))]
use super::first_image;
use crate::fallible::{self, AllocError};
use crate::first_rows::{DEVMGR, Held};
use crate::object::channel::{Endpoint, ReadError, Sender};
use crate::object::job::{self, Job};
use crate::object::process::{Exit, Host, Process, ProcessRef};
use crate::object::{Object, Transfer};
use crate::sched::WaitQueue;
use crate::sync::SpinLock;
use crate::syscall::native::{self, EntryPoint, StartRefused};
use crate::user::vmo::Vmo;
use crate::{device, sched, timer, vmap};

/// The program.
const PROGRAM: &[u8] = b"/sbin/devmgr";
/// Where the drivers are, and the file that lists them, one name per line.
const DRIVERS: &[u8] = b"/lib/drivers";
const MANIFEST: &[u8] = b"/lib/drivers/MANIFEST";
/// What `devmgr` is listed as.
const NAME: &[u8] = b"devmgr";

// `write_devices` encodes DEVICES into a stack array of this size, set by
// `ferrix-devmgr-proto`'s constants: a growth past it is a change here too
// (docs/certification/MEMORY-AND-TIMING.md section 1.1, F-82).
const _: () = assert!(
    DEVICES_MAX_BYTES <= 1048,
    "write_devices' stack buffer grew"
);

/// How long `devmgr` has to start every driver and report: a driver resets
/// and negotiates with its device, and the kernel's ring task publishes on
/// HELLO; generous under TCG.
const REPORT_PATIENCE_NANOS: u64 = 20_000_000_000;

/// The rights of the device handle `devmgr` hands on, the first of each
/// pair: a driver's, and `SET_LIMIT`, for the device's pin budget, which is
/// `devmgr`'s to set and never the driver's: every launch path narrows the
/// handle to exactly a driver's rights before it goes (`docs/NVIDIA.md`
/// §12.2).
pub(crate) const GIVEN_DEVICE_RIGHTS: Rights = Rights(DEVICE_RIGHTS.0 | Rights::SET_LIMIT.0);

/// The rights of the device handle `devmgr` keeps, the second of each pair:
/// the first's, and `DUPLICATE`, so a driver that died can be started again
/// with a handle of its own while `devmgr` keeps this one for the next
/// quiesce (`docs/DEVMGR.md` §4).
///
/// In a kernel whose nodes need an explicit bind it also has `BIND_DOMAIN`
/// (`docs/microkernel/K8.md` §2, `L.device.67`, `L.device.71`), the one
/// handle of the pair that ever does.
pub(crate) const KEPT_DEVICE_RIGHTS: Rights = Rights(
    GIVEN_DEVICE_RIGHTS.0
        | Rights::DUPLICATE.0
        | if device::EXPLICIT_BIND {
            Rights::BIND_DOMAIN.0
        } else {
            0
        },
);

// The kernel mints the right on the kept handle alone, and only where a node
// needs it (`L.device.67`, `L.device.71`).
const _: () = assert!(
    !GIVEN_DEVICE_RIGHTS.contains(Rights::BIND_DOMAIN)
        && !DEVICE_RIGHTS.contains(Rights::BIND_DOMAIN)
        && KEPT_DEVICE_RIGHTS.contains(Rights::BIND_DOMAIN) == device::EXPLICIT_BIND,
    "BIND_DOMAIN is on the kept handle of an explicit kernel, and nowhere else"
);

/// Read a whole file from the root the initramfs was unpacked into: how
/// `devmgr`'s program, its drivers and their manifest are read.
///
/// The filesystem's to answer and the load ring's to register, which it does
/// from `main.rs` before [`start`] runs.
///
/// The bytes come back in a [`vmap::Buffer`], not a heap `Vec`: a driver's
/// image is megabytes, and the heap serves nothing past one buddy block
/// (4 MiB). Read into a `Vec`, a driver one byte over that failed the whole
/// `devmgr` start with `NO_MEMORY`, and a machine whose disk and network
/// drivers `devmgr` starts came up with neither (the N150 box, 2026-10-22,
/// when its Intel GPU driver grew past 4 MiB).
pub(crate) type ReadFile = fn(&[u8]) -> Result<vmap::Buffer, Errno>;

/// The registered [`ReadFile`].
static READ_FILE: Once<ReadFile> = Once::new();

/// Read `devmgr`'s files with `read`. The first registration stands.
pub fn register_reader(read: ReadFile) {
    let _ = READ_FILE.call_once(|| read);
}

// CHECKS-ONLY: syscall/region_check.rs
/// Read a whole file as `devmgr`'s files are read: for a boot check's program.
///
/// # Errors
///
/// As the registered reader's.
#[doc(hidden)]
pub fn read_file(path: &[u8]) -> Result<vmap::Buffer, Errno> {
    READ_FILE.get().copied().unwrap_or(no_files)(path)
}

/// The [`ReadFile`] of a kernel whose filesystem registered none, which has
/// no `/sbin/devmgr` to start. `main.rs` checks that a boot of this kernel is
/// not one.
fn no_files(_path: &[u8]) -> Result<vmap::Buffer, Errno> {
    Err(Errno::ENOENT)
}

/// Whether a [`ReadFile`] is registered: the boot's check that [`start`]
/// has something to read `devmgr` with.
pub fn has_reader() -> bool {
    READ_FILE.get().is_some()
}

/// The kernel's end of `devmgr`'s bootstrap channel, once it is started.
static CHANNEL: SpinLock<Option<Arc<Endpoint>>> = SpinLock::new(None);

/// How long a write to `bind` or `unbind` waits for `devmgr`'s DONE: a bind
/// starts a driver and waits for it to publish, which takes seconds under
/// TCG, as REPORT does.
const REQUEST_PATIENCE_NANOS: u64 = REPORT_PATIENCE_NANOS;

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
/// was told, for sysfs to show (`docs/SYSFS.md` §3).
#[derive(Debug)]
struct Bindings {
    /// The drivers the manifest names, in DEVICES' order: a driver's number
    /// in every message is its place here.
    names: Vec<[u8; NAME_BYTES]>,
    /// The drivers `devmgr` said it can start, each with its bus.
    drivers: Vec<(u16, Bus)>,
    /// Which driver drives which device, by the device's index in
    /// `device::devices()`.
    bound: Vec<(usize, u16)>,
}

static BINDINGS: SpinLock<Bindings> = SpinLock::new(Bindings {
    names: Vec::new(),
    drivers: Vec::new(),
    bound: Vec::new(),
});

/// Requests sent and not yet collected: each token, and `devmgr`'s answer
/// once DONE has come.
static PENDING: SpinLock<Vec<(u16, Option<u32>)>> = SpinLock::new(Vec::new());

/// Woken whenever an answer arrives, or `devmgr` goes.
static ANSWERED: WaitQueue = WaitQueue::new();

/// The next request's token.
static NEXT_TOKEN: AtomicU16 = AtomicU16::new(1);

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

/// The driver that drives the device with index `device`, if one does.
pub fn driver_of(device: usize) -> Option<(u16, DriverName)> {
    let bindings = BINDINGS.lock();
    let (_, driver) = bindings.bound.iter().find(|(at, _)| *at == device)?;
    let name = bindings.names.get(usize::from(*driver))?;
    Some((*driver, DriverName(*name)))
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

/// What a write to `bind` or `unbind` asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    /// Start the driver on the device.
    Bind,
    /// Stop the driver the device has.
    Unbind,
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
    let wire_device = u32::try_from(device).map_err(|_| Errno::ENODEV)?;
    let token = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
    let message = match kind {
        Request::Bind => Message::Bind {
            device: wire_device,
            driver,
            token,
        },
        Request::Unbind => Message::Unbind {
            device: wire_device,
            driver,
            token,
        },
    };
    let bytes = fallible::try_to_vec(&message.encode()).map_err(|_| Errno::ENOMEM)?;
    fallible::try_push(&mut PENDING.lock(), (token, None)).map_err(|_| Errno::ENOMEM)?;
    let sent = channel.write(Sender::KERNEL, bytes, 0, || Ok::<_, Infallible>(Vec::new()));
    let answered = sent.is_ok()
        && ANSWERED.wait_until_deadline(
            || {
                PENDING
                    .lock()
                    .iter()
                    .any(|(at, answer)| *at == token && answer.is_some())
            },
            timer::now_nanos().saturating_add(REQUEST_PATIENCE_NANOS),
        );
    let answer = {
        let mut pending = PENDING.lock();
        let at = pending.iter().position(|(at, _)| *at == token);
        at.map(|at| pending.remove(at))
            .and_then(|(_, answer)| answer)
    };
    let result = match (sent, answered, answer) {
        (Err(_), _, _) => Err(Errno::EIO),
        (Ok(_), false, _) => Err(Errno::ETIMEDOUT),
        (Ok(_), true, Some(ANSWER_DONE)) => Ok(()),
        (Ok(_), true, Some(ANSWER_NO_DEVICE)) => Err(Errno::ENODEV),
        (Ok(_), true, Some(ANSWER_BUSY)) => Err(Errno::EBUSY),
        (Ok(_), true, _) => Err(Errno::EIO),
    };
    report_request(kind, device, driver, result);
    result
}

/// Say on the console how a request through sysfs went.
fn report_request(kind: Request, device: usize, driver: u16, result: Result<(), Errno>) {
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
                // taken before the seal, and refuses rather than grows (K16.9).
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

/// What `linuxd` is handed of `devmgr` (`docs/microkernel/BOOT-AUTHORITY.md`).
#[cfg(ferrix_personality = "user")]
#[derive(Debug)]
pub(crate) struct Detached {
    /// What was the kernel's end: REPORT, PUBLISHED, BIND and the rest.
    pub(crate) messages: Arc<Endpoint>,
    /// The device cores' end.
    pub(crate) cores: Arc<Endpoint>,
    /// The other end of what `netd` opens a partition's rings on.
    pub(crate) net_cores: Arc<Endpoint>,
}

/// Start `devmgr` for a kernel with no load in it: DEVICES written, its task
/// running, and the two channels above given to whoever serves the cores. The
/// kernel waits for no REPORT and hears nothing further: the message and the
/// core a driver's start waits on are `linuxd`'s now. `Ok(None)` when the image
/// has no `/sbin/devmgr`.
///
/// # Errors
///
/// What did not happen, as a sentence.
#[cfg(ferrix_personality = "user")]
pub(crate) fn start_detached(
    block_cores: Option<Arc<Endpoint>>,
    (further_net_cores, partitions): (Vec<Arc<Endpoint>>, usize),
) -> Result<Option<Detached>, &'static str> {
    let Some(files) = read_files()? else {
        return Ok(None);
    };
    let (messages, devmgr_end) = Endpoint::pair().map_err(|_| "no memory for devmgr's channel")?;
    let (cores, devmgr_cores) = Endpoint::pair().map_err(|_| "no memory for the cores' channel")?;
    let job = devmgr_job()?;
    let (net_cores, netd_cores) = Endpoint::pair().map_err(|_| "no memory for netd's channel")?;
    // `netd`'s first read on this channel: the further partitions' ends, by this
    // channel so that `devmgr` carries one handle however many partitions there are; then
    // the units' network ends. The message says how many, from the first, are partitions'
    // (`ferrix_native_abi::declared::further_ends`), its sender the kernel, so that no
    // `netd`, a restarted one included, takes a unit's end for a partition's (F-147).
    let mut more = Vec::new();
    fallible::try_reserve(&mut more, further_net_cores.len()).map_err(|_| "no memory")?;
    let count = further_net_cores.len();
    for end in further_net_cores {
        let _ = fallible::push_within(
            &mut more,
            (Object::Channel(end), const { DEVMGR.of(Held::Channel) }),
        );
    }
    let said = ferrix_native_abi::declared::further_ends(partitions.min(count))
        .ok_or("more partitions' ends than netd is told of")?;
    net_cores
        .write(
            Sender::KERNEL,
            fallible::try_to_vec(&said).map_err(|_| "no memory")?,
            count,
            || Ok::<_, Infallible>(more),
        )
        .map_err(|_| "netd's partitions could not be said")?;
    let _ = write_devices(
        &messages,
        files.images()?,
        Arc::clone(&job),
        Some(devmgr_cores),
        block_cores,
        Some(netd_cores),
    )?;
    let (process, at) = load(&files.set.image)?;
    // Not a start refused but the boot's stop: the row says so (ledger 6564 Y.3).
    crate::boot_authority::must_be_measured(&process.core().job());
    crate::boot_authority::must_be_measured(&job);
    if !process.core().own_space().is_measured() {
        crate::boot_authority::not_measured("devmgr's space is not measured");
    }
    // Before the start, so that no death is missed (BA.8).
    watch_detached(Arc::clone(&process), job)?;
    start_program(&process, at, devmgr_end, &messages)?;
    Ok(Some(Detached {
        messages,
        cores,
        net_cores,
    }))
}

/// `devmgr`'s death under `personality=user` (`docs/microkernel/BOOT-AUTHORITY.md` §4,
/// BA.8): nothing is left to quiesce its devices through its kept handles, so the
/// kernel does. The drivers' job is killed and every device it may have driven has its
/// DMA turned off. A dead driver's pins stay quarantined: no next HELLO is coming, so
/// they stay for the boot, each device's quarantine bounded by its budget. No device
/// of a safety partition's is among these. `linuxd` then finds its cores' channel closed.
#[cfg(ferrix_personality = "user")]
fn watch_detached(process: Arc<dyn Host>, job: Arc<Job>) -> Result<(), &'static str> {
    type Watched = (Arc<dyn Host>, Arc<Job>);
    static WATCHED: SpinLock<Option<Watched>> = SpinLock::new(None);
    *WATCHED.lock() = Some((process, job));
    fn watch(_argument: usize) {
        let Some((process, job)) = WATCHED.lock().take() else {
            return;
        };
        let core = process.core();
        let _ = core.exited().wait_trusting(|| core.is_terminated());
        crate::audit::first_process_ended(core);
        let _ = job.kill(137);
        let mut quiesced = 0_usize;
        let mut refused = 0_usize;
        for node in device::devices() {
            if crate::boot_authority::held_by_manager(node) || node.is_tpm() {
                continue;
            }
            match native::quiesce(node) {
                Ok(()) => quiesced += 1,
                Err(_) => refused += 1,
            }
        }
        crate::console::println!(
            "  devmgr   ended with {:?}: its drivers' job killed, {quiesced} devices quiesced, \
             {refused} would not be",
            core.exit_status(),
        );
    }
    sched::spawn("devmgr watch", watch, 0, ferrix_sched::NICE_0_WEIGHT)
        .map(|_| ())
        .map_err(|_| "no task to watch devmgr on")
}

/// What `devmgr` is started with: its own program, and every driver the
/// manifest names, by name and in a VMO of its own.
struct Set {
    /// `/sbin/devmgr`.
    image: vmap::Buffer,
    /// The manifest's names, in its order.
    names: Vec<[u8; NAME_BYTES]>,
    /// Each named driver's image, in the same order.
    images: Vec<Arc<Vmo>>,
    /// How many pages each image's VMO has, in the same order.
    pages: Vec<u64>,
    /// [`fingerprint`] of the program and the images, as they were read.
    fingerprint: u64,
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
/// (`docs/RAM-RELEASE.md` §2). Only under `ferrix.devmgr=init`: on the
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
    if set.names.len() > bindings.names.capacity() && sealed() {
        return Err("the drivers' names past their table's room after the seal");
    }
    fallible::try_extend_from_slice(&mut bindings.names, &set.names)
        .map_err(|_| "no memory for the drivers' names")?;
    take_room(&mut bindings, set.names.len())?;
    Ok(Some(Files { set, kept }))
}

/// The room of the tables `devmgr`'s messages and its drivers fill, taken at its first
/// read, before the seal (K16.9, ledger 10655 B2): a driver each of the manifest's,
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

/// The capacities of `devmgr`'s tables, names, drivers, bindings and endings: held
/// equal from the seal on (K16.9, ledger 10655 B1).
#[cfg(ferrix_kernel_memory = "retyped")]
pub(crate) fn capacities() -> [usize; 4] {
    let bindings = BINDINGS.lock();
    [
        bindings.names.capacity(),
        bindings.drivers.capacity(),
        bindings.bound.capacity(),
        DRIVER_ENDINGS.lock().capacity(),
    ]
}

/// CHECKS-ONLY (K16.9, ledger 10655 B4): through `record`, the path `devmgr`'s
/// messages take, the drivers' table and the bindings' are filled to their room
/// and asked for one more each: each refused and counted unrecorded, the room
/// unmoved; then the entries put in are taken out. Asked at the seal on a checked
/// `retyped` boot, where the kernel hears no `devmgr` (`start_detached`) and both
/// tables are empty. Answers what failed.
#[cfg(all(ferrix_kernel_memory = "retyped", ferrix_checks = "on"))]
pub(crate) fn tables_refuse_past_their_room() -> Result<(), &'static str> {
    const PLANTED: u32 = 0x8000;
    let before = capacities();
    let refused = UNRECORDED.load(Ordering::Relaxed);
    let (drivers, bound) = {
        let bindings = BINDINGS.lock();
        (
            bindings.drivers.capacity() - bindings.drivers.len(),
            bindings.bound.capacity() - bindings.bound.len(),
        )
    };
    for planted in (0_u32..).take(drivers + 1) {
        let _ = record(Message::Driver {
            driver: PLANTED + planted,
            bus: BUS_PCI,
        });
    }
    for placed in (0_u32..).take(bound + 1) {
        let _ = record(Message::Bound {
            device: PLANTED + placed,
            driver: PLANTED,
        });
    }
    let counted = UNRECORDED.load(Ordering::Relaxed) - refused;
    let endings_refused = endings_past_their_room()?;
    {
        let mut bindings = BINDINGS.lock();
        bindings
            .drivers
            .retain(|&(driver, _)| u32::from(driver) < PLANTED);
        bindings
            .bound
            .retain(|&(device, _)| device < PLANTED as usize);
    }
    if counted != 2 || !endings_refused {
        return Err("a push past a boot-sized table's room was not refused");
    }
    if capacities() != before {
        return Err("a boot-sized table's room moved");
    }
    Ok(())
}

/// CHECKS-ONLY: the drivers' endings filled to their room through [`note_ending`] and
/// asked for one more; whether that one was refused. The entries put in are taken out.
#[cfg(all(ferrix_kernel_memory = "retyped", ferrix_checks = "on"))]
fn endings_past_their_room() -> Result<bool, &'static str> {
    const PLANTED: u32 = 0xFFFF_0000;
    let exit = Exit::for_check(false).map_err(|_| "no memory for the check's exit record")?;
    let (room, before) = {
        let endings = DRIVER_ENDINGS.lock();
        (endings.capacity() - endings.len(), endings.len())
    };
    for at in 0..=room {
        note_ending(Location(PLANTED | at as u32), Arc::clone(&exit));
    }
    let mut endings = DRIVER_ENDINGS.lock();
    let noted = endings.len() - before;
    endings.retain(|(location, _)| location.raw() & PLANTED != PLANTED);
    Ok(noted == room)
}

/// Whether the seal has been made: never in a build without it.
fn sealed() -> bool {
    #[cfg(ferrix_kernel_memory = "retyped")]
    {
        crate::mm::seal::sealed()
    }
    #[cfg(not(ferrix_kernel_memory = "retyped"))]
    {
        false
    }
}

/// [`read_files`]' first read, through the registered reader: the whole
/// set or nothing, so a set is kept only once every file of it was read.
fn read_set() -> Result<Option<Arc<Set>>, &'static str> {
    let read = READ_FILE.get().copied().unwrap_or(no_files);
    let Ok(image) = read(PROGRAM) else {
        return Ok(None);
    };
    let names = manifest(read)?;
    let mut images = fallible::try_with_capacity(names.len())
        .map_err(|_| "no memory for the drivers' images")?;
    let mut pages = fallible::try_with_capacity(names.len())
        .map_err(|_| "no memory for the drivers' images")?;
    for name in &names {
        let mut path = fallible::try_with_capacity(DRIVERS.len() + 1 + NAME_BYTES)
            .map_err(|_| "no memory for a driver's path")?;
        // NOALLOC: the room for all three was had just above.
        path.extend_from_slice(DRIVERS);
        // NOALLOC: the room for all three was had just above.
        path.push(b'/');
        // NOALLOC: the room for all three was had just above.
        path.extend_from_slice(name_bytes(name));
        let bytes = match read(&path) {
            Ok(bytes) => bytes,
            Err(errno) => {
                // Said here, because the start fails as `NO_MEMORY` and the
                // caller -- pid 1, often on a machine with no console anyone
                // reads -- learns nothing more than that.
                crate::console::println!(
                    "  devmgr   {} could not be read whole (err=-{}): devmgr is not started",
                    core::str::from_utf8(&path).unwrap_or("a driver"),
                    errno.0
                );
                return Err("a driver the manifest names could not be read");
            }
        };
        let _ = fallible::push_within(&mut images, vmo_of(&bytes)?);
        let _ = fallible::push_within(&mut pages, pages_of(&bytes));
    }
    let fingerprint = fingerprint(&image, &images, &pages)
        .ok_or("a driver's image could not be read back from its VMO")?;
    let set = fallible::try_arc(Set {
        image,
        names,
        images,
        pages,
        fingerprint,
    })
    .map_err(|_| "no memory for devmgr's files")?;
    Ok(Some(set))
}

/// FNV-1a's 64-bit offset basis and prime.
const FNV_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// `hash` carried over `bytes`, FNV-1a.
fn fnv(hash: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(hash, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(FNV_PRIME)
    })
}

/// One FNV-1a over `program` and every page of `images`, read back from
/// the VMOs: what [`KEPT`] is checked against before each later start. Not a
/// defence against a writer, of which there is none, but the evidence that
/// none changed what a start hands on. `None` when a page does not read.
fn fingerprint(program: &[u8], images: &[Arc<Vmo>], pages: &[u64]) -> Option<u64> {
    const PIECE: usize = 512;
    let mut hash = fnv(FNV_BASIS, program);
    let mut piece = [0_u8; PIECE];
    for (vmo, &count) in images.iter().zip(pages) {
        for index in 0..count {
            for offset in (0..PAGE_SIZE as usize).step_by(PIECE) {
                vmo.read_page(index, offset, &mut piece).ok()?;
                hash = fnv(hash, &piece);
            }
        }
    }
    Some(hash)
}

/// The pages [`vmo_of`] gives `bytes`.
fn pages_of(bytes: &[u8]) -> u64 {
    (bytes.len() as u64).div_ceil(PAGE_SIZE).max(1)
}

/// A safety partition's devices never reach devmgr: the filter is the
/// kernel's (`docs/microkernel/BOOT-AUTHORITY.md` §2). Nor does a TPM's node,
/// held by the manager or by nobody (`TPM-SEALED-KEYS.md` §4, L.device.91).
#[cfg(ferrix_personality = "user")]
fn devices_given() -> Result<Vec<Arc<device::DeviceNode>>, &'static str> {
    let mut kept = fallible::try_with_capacity(device::devices().len())
        .map_err(|_| "no memory for the devices' list")?;
    for node in device::devices()
        .iter()
        .filter(|node| !crate::boot_authority::held_by_manager(node) && !node.is_tpm())
    {
        let _ = fallible::push_within(&mut kept, Arc::clone(node));
    }
    crate::console::println!(
        "  devmgr   given {} devices, {} of a safety partition's kept back",
        kept.len(),
        device::devices().len() - kept.len(),
    );
    // What devmgr is given, read back from the list itself (L.device.91).
    let tpms = device::devices()
        .iter()
        .filter(|node| node.is_tpm())
        .count();
    let given = kept.iter().filter(|node| node.is_tpm()).count();
    if given > 0 {
        crate::console::println!("  devmgr   given {given} TPM nodes");
    } else if tpms > 0 {
        crate::console::println!(
            "  devmgr   given no TPM node: {tpms} kept from it (TPM-SEALED-KEYS.md section 4)"
        );
    }
    Ok(kept)
}

/// Each of `nodes` twice over: devmgr's own handle and the one it keeps for the driver.
fn give_devices<'a>(
    transfers: &mut Vec<Transfer>,
    nodes: impl Iterator<Item = &'a Arc<device::DeviceNode>>,
) {
    for node in nodes {
        for held in [
            const { DEVMGR.of(Held::DeviceGiven) },
            const { DEVMGR.of(Held::DeviceKept) },
        ] {
            let _ = fallible::push_within(transfers, (Object::Device(Arc::clone(node)), held));
        }
    }
}

/// Write the DEVICES messages on `kernel_end`: `job` for the drivers, every
/// device node twice, and `images` by the names [`read_files`] noted.
/// Answers how many device nodes went.
fn write_devices(
    kernel_end: &Endpoint,
    images: Vec<Arc<Vmo>>,
    job: Arc<Job>,
    mut cores: Option<Arc<Endpoint>>,
    mut block_cores: Option<Arc<Endpoint>>,
    mut net_cores: Option<Arc<Endpoint>>,
) -> Result<usize, &'static str> {
    let names = {
        let bindings = BINDINGS.lock();
        fallible::try_to_vec(&bindings.names).map_err(|_| "no memory for the drivers' names")?
    };
    #[cfg(ferrix_personality = "user")]
    let kept = devices_given()?;
    #[cfg(ferrix_personality = "user")]
    let nodes = kept.as_slice();
    #[cfg(not(ferrix_personality = "user"))]
    let nodes = device::devices();
    // As many DEVICES messages as the handles need: the first with the job
    // and the images, the rest with devices only. ARMv7-A publishes 36
    // device nodes, and a message carries 64 handles.
    let mut images = Some(images);
    let mut job = Some(job);
    let mut index = 0;
    let mut first = true;
    while first || index < nodes.len() {
        // What the message carries beside its devices -- the job, the images,
        // the debug log and each cores' channel, on the first -- counted by the
        // message's own `handles`, so the room left for devices is what the
        // message will carry and never more than a channel takes.
        let mut message = Devices {
            devices: 0,
            more: 0,
            first,
            names: if first { &names } else { &[] },
            unisolated_allowed: unisolated_allowed(),
            explicit_bind: device::EXPLICIT_BIND,
            debug_log: cfg!(ferrix_personality = "user"),
            cores: cores.is_some() && first,
            block_cores: block_cores.is_some() && first,
            net_cores: net_cores.is_some() && first,
        };
        let room = CHANNEL_MAX_HANDLES.saturating_sub(message.handles()) / 2;
        let take = room.min(nodes.len() - index);
        message.devices = u32::try_from(take).map_err(|_| "too many devices")?;
        message.more = u32::try_from(nodes.len() - index - take).map_err(|_| "too many devices")?;
        let mut bytes = [0_u8; DEVICES_MAX_BYTES];
        let len = message
            .encode(&mut bytes)
            .ok_or("more drivers than one DEVICES message names")?;
        let mut transfers: Vec<Transfer> = fallible::try_with_capacity(message.handles())
            .map_err(|_| "no memory for a DEVICES message's handles")?;
        if let Some(job) = job.take() {
            let _ = fallible::push_within(
                &mut transfers,
                (Object::Job(job), const { DEVMGR.of(Held::Job) }),
            );
        }
        give_devices(&mut transfers, nodes.iter().skip(index).take(take));
        if let Some(images) = images.take() {
            for vmo in images {
                let _ = fallible::push_within(
                    &mut transfers,
                    (Object::Vmo(vmo), const { DEVMGR.of(Held::Image) }),
                );
            }
        }
        #[cfg(ferrix_personality = "user")]
        if first {
            let _ = fallible::push_within(
                &mut transfers,
                (Object::DebugLog, const { DEVMGR.of(Held::DebugLog) }),
            );
        }
        if let Some(cores) = cores.take() {
            let _ = fallible::push_within(
                &mut transfers,
                (Object::Channel(cores), const { DEVMGR.of(Held::Channel) }),
            );
        }
        if let Some(block) = block_cores.take() {
            let _ = fallible::push_within(
                &mut transfers,
                (Object::Channel(block), const { DEVMGR.of(Held::Channel) }),
            );
        }
        if let Some(net) = net_cores.take() {
            let _ = fallible::push_within(
                &mut transfers,
                (Object::Channel(net), const { DEVMGR.of(Held::Channel) }),
            );
        }
        #[cfg(ferrix_personality = "user")]
        DEVMGR.judge(transfers.iter().map(|(object, rights)| (object, *rights)))?;
        let handles = transfers.len();
        let body = fallible::try_to_vec(bytes.get(..len).unwrap_or(&[]))
            .map_err(|_| "no memory for a DEVICES message")?;
        kernel_end
            .write(Sender::KERNEL, body, handles, || {
                Ok::<_, Infallible>(transfers)
            })
            .map_err(|_| "DEVICES could not be written to devmgr's channel")?;
        index += take;
        first = false;
    }
    Ok(nodes.len())
}

/// What the kernel hands `devmgr` a driver's image with: read, map executable,
/// move; no write, no duplicate (`docs/microkernel/K15.md` §2.5, L.object.299).
pub(crate) const fn image_rights() -> Rights {
    const { DEVMGR.of(Held::Image) }
}

/// Load `devmgr`'s `image` into a process of its own, not started, by the one
/// loader the kernel keeps. It runs as root whoever asked (`native::MakeNative`
/// with no creator): it is the kernel's, however it was asked for. A process
/// whose image is refused is ended here, never run.
fn load(image: &[u8]) -> Result<(Arc<dyn Host>, EntryPoint), &'static str> {
    let processes = native::processes().ok_or("nothing is registered to start devmgr with")?;
    let process = (processes.make)(None, NAME).map_err(|_| "no memory for devmgr's process")?;
    #[cfg(ferrix_personality = "user")]
    let loaded = vmo_of(image).and_then(|sealed| {
        crate::boot_authority::load_sealed(process.core().own_space(), &sealed, image.len())
    });
    #[cfg(not(ferrix_personality = "user"))]
    let loaded = first_image::load(process.core().own_space(), image)
        .map_err(|_| "/sbin/devmgr does not load");
    match loaded {
        Ok(at) => Ok((process, at)),
        Err(why) => {
            process.kill(job::KILLED_STATUS);
            Err(why)
        }
    }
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

/// The command-line option that has pid 1 start `devmgr` (`docs/INIT.md`
/// §7.3, L12): `init`. Without it, or with `kernel`, the kernel starts it at
/// bring-up, as [`start`] does -- the certified configuration
/// (`docs/certification/ITEM.md` §5).
const OPTION: &str = "ferrix.devmgr";

/// Whether the command line said `ferrix.devmgr=init`.
static BY_INIT: AtomicBool = AtomicBool::new(false);

/// The command-line word that lets `devmgr` start a bus master whose DMA
/// is not translated or whose interrupts are not isolated
/// (`docs/DMA-GATE.md`, `L.device.58`): the bare word only; no certified
/// profile permits it, so a boot with it carries no claim.
const UNISOLATED_OPTION: &str = "ferrix.unisolated";

/// Whether the command line carries [`UNISOLATED_OPTION`] as a bare word.
static UNISOLATED: AtomicBool = AtomicBool::new(false);

/// Read [`OPTION`] and [`UNISOLATED_OPTION`], once, early.
pub fn read_option(view: &BootView<'_>) {
    let tree = crate::discovery::fdt::open(view).ok();
    read_unisolated(view, tree.as_ref());
    let value = view.option(OPTION).or_else(|| {
        tree.as_ref()
            .and_then(|tree| option_in(tree.bootargs()?, OPTION))
    });
    match value {
        None | Some("kernel") => {}
        Some("init") => {
            BY_INIT.store(true, Ordering::Relaxed);
            crate::console::println!(
                "  devmgr   {OPTION}=init: pid 1 starts devmgr, and / waits for its disk"
            );
        }
        Some(other) => crate::console::println!(
            "  devmgr   {OPTION}={other} is not understood; the kernel starts devmgr"
        ),
    }
}

/// Read [`UNISOLATED_OPTION`]: the bare word turns it on, said on its line
/// and recorded in the audit configuration (`Config::Unisolated`) at
/// bring-up; a word with a value is said and ignored (ledger 3906 (2), (4)).
fn read_unisolated(view: &BootView<'_>, tree: Option<&ferrix_fdt::Fdt<'_>>) {
    let bootargs = tree.and_then(ferrix_fdt::Fdt::bootargs);
    let bare = view.flag(UNISOLATED_OPTION)
        || bootargs.is_some_and(|args| ferrix_bootinfo::flag_in(args, UNISOLATED_OPTION));
    let valued = view.option(UNISOLATED_OPTION).is_some()
        || bootargs.is_some_and(|args| option_in(args, UNISOLATED_OPTION).is_some());
    // The bare word alone; a value, beside it or not, gives no opt-out
    // (ledger 3906 (2), 4153 (2)).
    match ferrix_devmgr_proto::admission::opt_out(bare, valued) {
        ferrix_devmgr_proto::admission::OptOut::Absent => {}
        ferrix_devmgr_proto::admission::OptOut::Ignored => crate::console::println!(
            "  devmgr   {UNISOLATED_OPTION} takes no value: ignored, and every bus master \
             still needs its DMA translated and its interrupts isolated"
        ),
        ferrix_devmgr_proto::admission::OptOut::On => {
            UNISOLATED.store(true, Ordering::Relaxed);
            crate::console::println!(
                "  devmgr   {UNISOLATED_OPTION}: devmgr may start drivers of devices whose DMA \
                 is not translated or whose interrupts are not isolated; their drivers are \
                 trusted with all of memory; this configuration carries no claim"
            );
        }
    }
}

/// Whether the command line carries `ferrix.unisolated`, for the audit
/// configuration and DEVICES' flags.
pub fn unisolated_allowed() -> bool {
    UNISOLATED.load(Ordering::Relaxed)
}

/// Whether pid 1 starts `devmgr` on this boot.
pub fn by_init() -> bool {
    BY_INIT.load(Ordering::Relaxed)
}

/// Make the drivers' job, `drivers.slice`, at bring-up as [`start`] does,
/// for the `devmgr` pid 1 starts: init runs `devmgr.service` in it, and
/// takes it, as on the kernel path, for a cgroup the kernel made.
///
/// # Errors
///
/// When there was no memory for it.
pub fn make_drivers_job() -> Result<(), &'static str> {
    let job = drivers_job()?;
    *DRIVERS_KEPT.lock() = Some(job);
    Ok(())
}

/// `drivers.slice` under `ferrix.devmgr=init`, or as stage 10's check made it
/// ahead of a user kernel's `devmgr`, held for the life of the machine: a
/// job's parent holds it only weakly, and on the kernel path it is `devmgr`
/// that holds it. [`drivers_job`] answers it while it is held.
static DRIVERS_KEPT: SpinLock<Option<Arc<Job>>> = SpinLock::new(None);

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
/// the starter, and answer a handle to the process (`docs/INIT.md` §7.3).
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

/// The job `devmgr_start` names, when the caller holds the starter with
/// `MANAGE` and the job with `MANAGE`.
fn starter_and_job(core: &Process, starter: u64, job: u64) -> Result<Arc<Job>, Errno> {
    core.with_handles(|table| {
        match table.get(Handle::from_register(starter)) {
            Ok((Object::Starter, rights)) if rights.contains(Rights::MANAGE) => {}
            Ok((Object::Starter, _)) => return Err(status::ACCESS_DENIED),
            Ok(_) => return Err(status::WRONG_TYPE),
            Err(_) => return Err(status::BAD_HANDLE),
        }
        match table.get(Handle::from_register(job)) {
            Ok((Object::Job(job), rights)) if rights.contains(Rights::MANAGE) => {
                Ok(Arc::clone(job))
            }
            Ok((Object::Job(_), _)) => Err(status::ACCESS_DENIED),
            Ok(_) => Err(status::WRONG_TYPE),
            Err(_) => Err(status::BAD_HANDLE),
        }
    })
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
/// table, refused when full at the room taken before the seal.
fn note_ending(location: Location, exit: Arc<Exit>) {
    let replaced = {
        let mut drivers = DRIVER_ENDINGS.lock();
        match drivers.iter_mut().find(|(at, _)| *at == location) {
            Some((_, noted)) if Arc::ptr_eq(noted, &exit) => None,
            Some((_, noted)) => Some(core::mem::replace(noted, exit)),
            // Not noted when the table is full at the room taken before the
            // seal (K16.9): a check that asks how the driver ended hears
            // nothing, and nothing else depends on it.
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

/// What the drivers' job has for its kernel objects, until a description says (K16 §4).
#[cfg(ferrix_kernel_memory = "retyped")]
const DRIVERS_RESERVATION: u64 = 64 << 20;

/// How many drivers' promises [`drivers_job`] has made: one on a boot that holds
/// one drivers' job (`syscall::rehome_check::check_one_promise`, L.object.348).
#[cfg(ferrix_kernel_memory = "retyped")]
static DRIVERS_PROMISED: AtomicU16 = AtomicU16::new(0);

/// [`DRIVERS_PROMISED`], for the check.
#[cfg(ferrix_kernel_memory = "retyped")]
pub(crate) fn drivers_promised() -> u16 {
    DRIVERS_PROMISED.load(Ordering::Acquire)
}

/// The name of the job `devmgr` is given, beneath the root job:
/// `docs/CGROUPS.md` §2.1, and the slice `docs/INIT.md` §5.1 shows drivers in.
pub(crate) const DRIVERS_JOB: &str = "drivers.slice";

/// The job `devmgr` makes each driver's job under, named [`DRIVERS_JOB`] in
/// the root job so that cgroupfs shows the drivers there.
///
/// The slice [`make_drivers_job`] made ahead of its `devmgr` is that `devmgr`'s:
/// on a user kernel stage 10's check makes it before `devmgr` starts, and a
/// second job beside it ran the drivers outside `drivers.slice` while the check
/// read a slice nothing ran in, and under `kernel_memory=retyped` held a second
/// promise nobody drew (F-121). With none kept, a second start, which a boot
/// never makes, finds the name taken and gets an anonymous job in its place
/// rather than none, as does a named child refused for memory: under checks
/// [`devmgr_job`] stops the boot on either.
///
/// # Errors
///
/// When there was no memory for any job at all.
fn drivers_job() -> Result<Arc<Job>, &'static str> {
    if let Some(kept) = DRIVERS_KEPT.lock().as_ref() {
        return Ok(Arc::clone(kept));
    }
    let root = job::root();
    let job = root
        .new_named_child_as(DRIVERS_JOB, job::Budget::Own, true)
        .or_else(|_| root.new_child_as(false, true))
        .or_else(|_| Job::new_root_as(true))
        .map_err(|_| "no memory for the drivers' job")?;
    // Its partition before anything is in it (K9 §4). An existing named job keeps its own.
    #[cfg(ferrix_schedule = "windows")]
    if job.partition() != sched::windows::FIRST {
        sched::windows::assign(&job, sched::windows::FIRST)
            .map_err(|_| "the drivers' job took no partition")?;
    }
    // K14 holds of drivers where the kernel's first processes are measured (BA.4).
    #[cfg(ferrix_personality = "user")]
    job.make_measured();
    // K16 §4: the drivers' kernel objects are theirs (`docs/microkernel/K16.md`).
    #[cfg(ferrix_kernel_memory = "retyped")]
    {
        job.set_kernel_reservation(DRIVERS_RESERVATION)
            .map_err(|_| "no reservation for the drivers' job")?;
        let _ = DRIVERS_PROMISED.fetch_add(1, Ordering::AcqRel);
    }
    Ok(job)
}

/// The job a `devmgr` is started in: [`drivers_job`]'s, held to `drivers.slice`
/// under checks (`syscall::rehome_check::check_one_slice`, F-121).
///
/// # Errors
///
/// As [`drivers_job`].
fn devmgr_job() -> Result<Arc<Job>, &'static str> {
    let job = drivers_job()?;
    if crate::checks::run() {
        crate::syscall::rehome_check::check_one_slice(&job);
        #[cfg(ferrix_kernel_memory = "retyped")]
        crate::syscall::rehome_check::check_one_promise();
    }
    Ok(job)
}

/// The manifest's names, each NUL-padded to a driver name; an image without
/// one lists no drivers.
fn manifest(read: ReadFile) -> Result<Vec<[u8; NAME_BYTES]>, &'static str> {
    let Ok(text) = read(MANIFEST) else {
        return Ok(Vec::new());
    };
    let mut names = Vec::new();
    for line in text
        .split(|&byte| byte == b'\n')
        .filter(|line| !line.is_empty() && line.len() <= NAME_BYTES)
    {
        let mut name = [0; NAME_BYTES];
        for (slot, byte) in name.iter_mut().zip(line) {
            *slot = *byte;
        }
        fallible::try_push(&mut names, name).map_err(|_| "no memory for the manifest")?;
    }
    Ok(names)
}

/// A name without its padding.
fn name_bytes(name: &[u8; NAME_BYTES]) -> &[u8] {
    let end = name
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(NAME_BYTES);
    name.get(..end).unwrap_or(&[])
}

/// `bytes` in a VMO of its own: anonymous memory the kernel filled.
pub(crate) fn vmo_of(bytes: &[u8]) -> Result<Arc<Vmo>, &'static str> {
    let pages = pages_of(bytes);
    let vmo = Vmo::new_anonymous(pages).map_err(|_| "no memory for a driver's image")?;
    for (index, chunk) in bytes.chunks(PAGE_SIZE as usize).enumerate() {
        vmo.write_page(index as u64, 0, chunk)
            .map_err(|_| "a driver's image did not fit its VMO")?;
    }
    // Sealed by the kernel, its handles having no WRITE to seal with (K14.12).
    #[cfg(ferrix_personality = "user")]
    let _ = vmo
        .seal()
        .map_err(|_| "a driver's image could not be sealed")?;
    Ok(vmo)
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
