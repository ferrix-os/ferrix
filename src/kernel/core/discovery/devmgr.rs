//! A `personality=user` kernel starts `devmgr` detached and hears nothing further of it:
//! what follows of its REPORT, of what it says later and of a later start is the other kernels',
//! in `devmgr/hybrid.rs`, and so is everything kept for that.
//!
//! Starting `devmgr`, and what the kernel says to it: `docs/DEVMGR.md` Â§2.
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
//! `docs/RAM-RELEASE.md` Â§2).
//!
//! The kernel reads the images; it never runs them. An image is memory
//! `process_create` loads, never a file mapping, which is what keeps a driver
//! from ever faulting on the disk it serves (`docs/DEVMGR.md` Â§5).
//!
//! The images are read through a [`ReadFile`] the filesystem registers at
//! bring-up, not by naming the filesystem: `devmgr` is part of the certified
//! item and the filesystem is not (`docs/certification/ITEM.md`).

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::convert::Infallible;
#[cfg(ferrix_kernel_memory = "retyped")]
use core::sync::atomic::AtomicU16;
use core::sync::atomic::{AtomicBool, Ordering};

use ferrix_blkring::control::DEVICE_RIGHTS;
use ferrix_bootinfo::{BootView, PAGE_SIZE, option_in};
use ferrix_devmgr_proto::{DEVICES_MAX_BYTES, Devices, NAME_BYTES};
pub(crate) use ferrix_errno::Errno;
use ferrix_kernel_driver_catalog::Catalog;
use ferrix_kernel_interfaces::DriverCatalog;
use ferrix_native_abi::handle::Handle;
use ferrix_native_abi::rights::Rights;
use ferrix_native_abi::status;
use ferrix_native_abi::types::CHANNEL_MAX_HANDLES;
use ferrix_sync::Once;

#[cfg(not(ferrix_personality = "user"))]
use super::first_image;
use crate::fallible;
#[cfg(ferrix_personality = "user")]
use crate::first_rows::Judge;
use crate::first_rows::{DEVMGR, Held};
use crate::object::channel::{Endpoint, Sender};
use crate::object::job::{self, Job};
use crate::object::process::{Host, Process};
use crate::object::{Object, Transfer};
use crate::sync::SpinLock;
use crate::syscall::native::{self, EntryPoint, StartRefused};
use crate::user::vmo::Vmo;
use crate::{device, sched, vmap};

#[cfg(not(ferrix_shape = "micro"))]
mod hybrid;
#[cfg(not(ferrix_shape = "micro"))]
pub use crate::devmgr_policy::Request;
#[cfg(not(ferrix_shape = "micro"))]
pub(crate) use hybrid::{
    ANSWERED, PENDING, REQUEST_PATIENCE_NANOS, devmgr_start, note_driver, report_request, starter,
};
#[cfg(not(ferrix_shape = "micro"))]
use hybrid::{BINDINGS, BY_INIT, fingerprint};
#[cfg(not(ferrix_shape = "micro"))]
pub use hybrid::{
    Bus, Report, bound_to, driver_ending, driver_of, drivers_on, location_of, published, request,
    start, wait_reported,
};

/// Micro has no Starter issuer. Preserve the ABI's handle and job errors
/// and fail closed if a future issuer ever supplies both capabilities.
#[cfg(ferrix_shape = "micro")]
pub(crate) fn devmgr_start(caller: &dyn Host, registers: &[u64; 6]) -> Result<usize, Errno> {
    let [starter, job, ..] = *registers;
    let _job = starter_and_job(caller.core(), starter, job)?;
    Err(status::NOT_SUPPORTED)
}

const DRIVERS: &[u8] = Catalog::DIRECTORY;

/// What `devmgr` is listed as.
const NAME: &[u8] = b"devmgr";

// `write_devices` encodes DEVICES into a stack array of this size, set by
// `ferrix-devmgr-proto`'s constants: a growth past it is a change here too
// (docs/certification/MEMORY-AND-TIMING.md section 1.1, F-82).
const _: () = assert!(
    DEVICES_MAX_BYTES <= 1048,
    "write_devices' stack buffer grew"
);

const GIVEN_DEVICE_RIGHTS: Rights = DEVMGR.of(Held::DeviceGiven);
const KEPT_DEVICE_RIGHTS: Rights = DEVMGR.of(Held::DeviceKept);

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

/// What `linuxd` is handed of `devmgr` (`docs/microkernel/BOOT-AUTHORITY.md`);
/// nothing where there is none.
#[cfg(ferrix_personality = "user")]
#[derive(Debug, Default)]
pub(crate) struct Detached {
    /// What was the kernel's end: REPORT, PUBLISHED, BIND and the rest.
    pub(crate) messages: Option<Arc<Endpoint>>,
    /// The device cores' end.
    pub(crate) cores: Option<Arc<Endpoint>>,
    /// The other end of what `netd` opens a partition's rings on.
    pub(crate) net_cores: Option<Arc<Endpoint>>,
}

/// A `devmgr` made whole that has not run: what is left is its start, after the seal
/// (L.object.442).
#[cfg(ferrix_personality = "user")]
pub(crate) struct Waiting {
    process: Arc<dyn Host>,
    at: EntryPoint,
    /// Its bootstrap channel's number in its own table, what it is started with.
    bootstrap: u64,
}

#[cfg(ferrix_personality = "user")]
impl Waiting {
    /// Start it. One that cannot be started is ended, so that the ends `linuxd` was given
    /// close and its watch says so, and the boot goes on.
    pub(crate) fn start(&self) {
        let bootstrap = self.bootstrap;
        let started = native::processes().is_some_and(|processes| {
            (processes.start)(&self.process, Some(self.at), &mut || Ok(bootstrap)).is_ok()
        });
        if started {
            crate::console::println!("  devmgr   started: its channels go to linuxd");
        } else {
            crate::console::println!("  devmgr   did not start: no task for it");
            self.process.kill(job::KILLED_STATUS);
        }
    }
}

/// `netd`'s first message on the channel it opens a partition's rings on: its further ends, by
/// this channel so that `devmgr` carries one handle, and the kernel's word how many of them,
/// from the first, are partitions' cores, the rest units' (F-147). A count past the most
/// cannot be, the ends being held to it; were it, the zero word that stood for it would make
/// devmgr keep none.
#[cfg(ferrix_personality = "user")]
fn say_further_ends(
    net_cores: &Endpoint,
    (further_net_cores, partitions): (Vec<Arc<Endpoint>>, usize),
) -> Result<(), &'static str> {
    let partitions = partitions.min(further_net_cores.len());
    let said = ferrix_native_abi::declared::further_ends(partitions).unwrap_or_default();
    let mut more = Vec::new();
    fallible::try_reserve(&mut more, further_net_cores.len()).map_err(|_| "no memory")?;
    let count = further_net_cores.len();
    for end in further_net_cores {
        let _ = fallible::push_within(
            &mut more,
            (Object::Channel(end), const { DEVMGR.of(Held::Channel) }),
        );
    }
    net_cores
        .write(
            Sender::KERNEL,
            fallible::try_to_vec(&said).map_err(|_| "no memory")?,
            count,
            || Ok::<_, Infallible>(more),
        )
        .map_err(|_| "netd's partitions could not be said")
}

/// Make `devmgr`, whose image is the archive's at `program`, for a kernel with no load in
/// it: its jobs with their promises, DEVICES written, its watch and its process, and the two
/// channels above for whoever serves the cores. The kernel waits for no REPORT and hears
/// nothing further: the message and the core a driver's start waits on are `linuxd`'s.
/// None of it, said in a line, where none is named or the archive has no such file.
///
/// # Errors
///
/// What did not happen, as a sentence.
#[cfg(ferrix_personality = "user")]
pub(crate) fn make_detached(
    program: &[u8],
    block_cores: Option<Arc<Endpoint>>,
    netd_ends: (Vec<Arc<Endpoint>>, usize),
) -> Result<(Detached, Option<Waiting>), &'static str> {
    let path = core::str::from_utf8(program).unwrap_or("?");
    if program.is_empty() {
        crate::console::println!("  devmgr   not asked for: no driver is started");
        return Ok((Detached::default(), None));
    }
    let Some(files) = read_set(program)? else {
        crate::console::println!("  devmgr   not started: the image carries no {path}");
        return Ok((Detached::default(), None));
    };
    let (messages, devmgr_end) = Endpoint::pair().map_err(|_| "no memory for devmgr's channel")?;
    let (cores, devmgr_cores) = Endpoint::pair().map_err(|_| "no memory for the cores' channel")?;
    let job = devmgr_job()?;
    let (net_cores, netd_cores) = Endpoint::pair().map_err(|_| "no memory for netd's channel")?;
    say_further_ends(&net_cores, netd_ends)?;
    let _ = write_devices(
        &messages,
        fallible::try_to_vec(&files.images).map_err(|_| "no memory for the drivers' images")?,
        Arc::clone(&job),
        Some(devmgr_cores),
        block_cores,
        Some(netd_cores),
        &files.names,
    )?;
    let (process, at) = load(&files.image)?;
    crate::console::println!("  devmgr   {path} is loaded and given the devices");
    // Not a start refused but the boot's stop: the row says so (ledger 6564 Y.3).
    crate::boot_authority::must_be_measured(&process.core().job());
    crate::boot_authority::must_be_measured(&job);
    if !process.core().own_space().is_measured() {
        crate::boot_authority::not_started("devmgr's space is not measured");
    }
    let bootstrap = process
        .core()
        // FALLIBLE: the handle table's insert hands the object back.
        .with_handles(|table| table.insert(Object::Channel(devmgr_end), Rights::CHANNEL))
        .map_err(|_| "no room for devmgr's bootstrap handle")?;
    // Last, so that it watches none but what is whole, and before the start, so that no
    // death is missed (BA.8).
    watch_detached(Arc::clone(&process), job)?;
    let ends = Detached {
        messages: Some(messages),
        cores: Some(cores),
        net_cores: Some(net_cores),
    };
    let waiting = Waiting {
        process,
        at,
        bootstrap: u64::from(bootstrap.0),
    };
    Ok((ends, Some(waiting)))
}

/// `devmgr`'s death under `personality=user` (`docs/microkernel/BOOT-AUTHORITY.md` Â§4,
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
        .map_err(|_| {
            // Kept there, it would hold its job's promise. Dropped with the lock let go.
            let unwatched = WATCHED.lock().take();
            drop(unwatched);
            "no task to watch devmgr on"
        })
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
    #[cfg(not(ferrix_shape = "micro"))]
    pages: Vec<u64>,
    /// [`fingerprint`] of the program and the images, as they were read.
    #[cfg(not(ferrix_shape = "micro"))]
    fingerprint: u64,
}

/// Read `devmgr`, the manifest and every driver it names, through the registered
/// reader: the whole set or nothing. A kernel that may start `devmgr` again keeps what
/// its first start read (`hybrid::read_files`), so only once every file of it was read.
fn read_set(
    #[cfg(ferrix_shape = "micro")] program: &[u8],
) -> Result<Option<Arc<Set>>, &'static str> {
    #[cfg(not(ferrix_shape = "micro"))]
    let program = Catalog::PROGRAM;
    let read = READ_FILE.get().copied().unwrap_or(no_files);
    let Ok(image) = read(program) else {
        return Ok(None);
    };
    let names = manifest(read)?;
    let mut images = fallible::try_with_capacity(names.len())
        .map_err(|_| "no memory for the drivers' images")?;
    #[cfg(not(ferrix_shape = "micro"))]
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
        #[cfg(not(ferrix_shape = "micro"))]
        let _ = fallible::push_within(&mut pages, pages_of(&bytes));
    }
    #[cfg(not(ferrix_shape = "micro"))]
    let fingerprint = fingerprint(&image, &images, &pages)
        .ok_or("a driver's image could not be read back from its VMO")?;
    let set = fallible::try_arc(Set {
        image,
        names,
        images,
        #[cfg(not(ferrix_shape = "micro"))]
        pages,
        #[cfg(not(ferrix_shape = "micro"))]
        fingerprint,
    })
    .map_err(|_| "no memory for devmgr's files")?;
    Ok(Some(set))
}

/// The pages [`vmo_of`] gives `bytes`.
fn pages_of(bytes: &[u8]) -> u64 {
    (bytes.len() as u64).div_ceil(PAGE_SIZE).max(1)
}

/// A safety partition's devices never reach devmgr: the filter is the
/// kernel's (`docs/microkernel/BOOT-AUTHORITY.md` Â§2). Nor does a TPM's node,
/// held by the manager or by nobody (`TPM-SEALED-KEYS.md` Â§4, L.device.91).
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
/// device node twice, and `images` by their names: the set's own, `names`, or what
/// `hybrid::read_files` noted of it for sysfs.
/// Answers how many device nodes went.
fn write_devices(
    kernel_end: &Endpoint,
    images: Vec<Arc<Vmo>>,
    job: Arc<Job>,
    mut cores: Option<Arc<Endpoint>>,
    mut block_cores: Option<Arc<Endpoint>>,
    mut net_cores: Option<Arc<Endpoint>>,
    #[cfg(ferrix_shape = "micro")] names: &[[u8; NAME_BYTES]],
) -> Result<usize, &'static str> {
    #[cfg(not(ferrix_shape = "micro"))]
    let noted = {
        let bindings = BINDINGS.lock();
        fallible::try_to_vec(&bindings.names).map_err(|_| "no memory for the drivers' names")?
    };
    #[cfg(not(ferrix_shape = "micro"))]
    let names = noted.as_slice();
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
            names: if first { names } else { &[] },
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
/// move; no write, no duplicate (`docs/microkernel/K15.md` Â§2.5, L.object.299).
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
        let digest = sealed.digest().unwrap_or_default();
        let [high, low] = [0, 16].map(|at| {
            let half = digest.get(at..).and_then(|half| half.first_chunk());
            half.map_or(0, |half| u128::from_be_bytes(*half))
        });
        crate::console::println!("  devmgr   its image's digest is {high:032x}{low:032x}");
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

/// The command-line option that has pid 1 start `devmgr` (`docs/INIT.md`
/// Â§7.3, L12): `init`. Without it, or with `kernel`, the kernel starts it at
/// bring-up, as [`start`] does -- the certified configuration
/// (`docs/certification/ITEM.md` Â§5).
const OPTION: &str = "ferrix.devmgr";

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
        #[cfg(not(ferrix_shape = "micro"))]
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
#[cfg(not(ferrix_shape = "micro"))]
pub fn by_init() -> bool {
    BY_INIT.load(Ordering::Relaxed)
}

/// Never: this kernel starts `devmgr` itself, whatever the word says.
#[cfg(ferrix_shape = "micro")]
pub fn by_init() -> bool {
    false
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

/// What the drivers' job has for its kernel objects, until a description says (K16 Â§4).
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
/// `docs/CGROUPS.md` Â§2.1, and the slice `docs/INIT.md` Â§5.1 shows drivers in.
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
    // Its partition before anything is in it (K9 Â§4). An existing named job keeps its own.
    #[cfg(ferrix_schedule = "windows")]
    if job.partition() != sched::windows::FIRST {
        sched::windows::assign(&job, sched::windows::FIRST)
            .map_err(|_| "the drivers' job took no partition")?;
    }
    // K14 holds of drivers where the kernel's first processes are measured (BA.4).
    #[cfg(ferrix_personality = "user")]
    job.make_measured();
    // K16 Â§4: the drivers' kernel objects are theirs (`docs/microkernel/K16.md`).
    #[cfg(ferrix_kernel_memory = "retyped")]
    {
        job.set_kernel_reservation(crate::boot_authority::fitted(DRIVERS_RESERVATION))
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

fn name_bytes(name: &[u8; NAME_BYTES]) -> &[u8] {
    Catalog::name_bytes(name)
}

/// The manifest's names, each NUL-padded to a driver name; an image without
/// one lists no drivers.
fn manifest(read: ReadFile) -> Result<Vec<[u8; NAME_BYTES]>, &'static str> {
    let Ok(text) = read(Catalog::MANIFEST) else {
        return Ok(Vec::new());
    };
    let mut names = Vec::new();
    for name in Catalog::names::<NAME_BYTES>(&text) {
        fallible::try_push(&mut names, name).map_err(|_| "no memory for the manifest")?;
    }
    Ok(names)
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
