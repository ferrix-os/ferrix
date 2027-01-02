//! Who the kernel starts under `personality=user`, and with what
//! (`docs/MICROKERNEL.md` §5, `docs/microkernel/BOOT-AUTHORITY.md`): the
//! partition manager, `devmgr` and `linuxd`, from the initramfs, each with its
//! own row of handles, so that device authority never passes through init or
//! `linuxd`.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::convert::Infallible;
use core::sync::atomic::{AtomicBool, Ordering};

use ferrix_bootinfo::PAGE_SIZE;
use ferrix_errno::Errno;
use ferrix_kernel_interfaces::PartitionMemory;
use ferrix_kernel_partition_memory::Reservations;
use ferrix_native_abi::first::{self, READY_MAGIC};
use ferrix_native_abi::needs::{self, FILE_HANDED, FILE_IMAGE, Needs};
use ferrix_native_abi::rights::Rights;
use ferrix_native_abi::status;
use ferrix_native_abi::types::{CHANNEL_MAX_BYTES, CHANNEL_MAX_HANDLES};
use ferrix_partition_held::devices::{Device as Described, Devices};
use ferrix_partition_held::{FLAG_NEEDS_CERTIFIED, KIND_PCI, KIND_TPM};

use crate::console::println;
use crate::device::{self, DeviceNode, Location};
use crate::discovery::{devmgr, first_image};
use crate::fallible;
#[cfg(ferrix_personality = "user")]
use crate::first_rows::Judge;
use crate::first_rows::{Held, MANAGER};
use crate::object::Object;
use crate::object::bare::{Bare, Refused};
use crate::object::channel::{Endpoint, ReadError, Sender};
use crate::object::job;
use crate::object::process::{self, Host};
use crate::panic::{catalog, fatal};
use crate::sync::SpinLock;
use crate::syscall::native::{self, Argument, EntryPoint, Processes, StartRefused};
use crate::user::space::AddressSpace;
use crate::user::vmo::Vmo;
use crate::vmap;

/// The boot's check of regions and restricted mode, which `main.rs` hands in: product code
/// names no check (ledger 7184 B4.1, B4.3).
static REGION_CHECK: ferrix_sync::Once<fn()> = ferrix_sync::Once::new();

/// Hand in [`REGION_CHECK`].
pub fn set_region_check(check: fn()) {
    let _ = REGION_CHECK.call_once(|| check);
}

/// The boot's check of a sealed frame's refusals (`schedule=windows`, K9 §4), which `main.rs`
/// hands in: product code names no check.
#[cfg(ferrix_schedule = "windows")]
static FRAME_CHECK: ferrix_sync::Once<fn()> = ferrix_sync::Once::new();

/// Hand in [`FRAME_CHECK`].
#[cfg(ferrix_schedule = "windows")]
pub fn set_frame_check(check: fn()) {
    let _ = FRAME_CHECK.call_once(|| check);
}

/// Start the first processes, in `MICROKERNEL.md` §5's order, `linuxd` last:
/// its first program is init, which expects its devices' drivers to be there.
pub fn run(view: &ferrix_bootinfo::BootView<'_>) {
    if crate::mm::keep_initrd(view).is_err() {
        println!("  initrd   outside the direct map: no first process can start");
    }
    // Once, before anything is read by name: past it, a file that is not found is not there.
    // A damaged archive would else read as one with no description, and its safety
    // partitions never start (L.object.437).
    let whole = |a: &[u8]| ferrix_cpio::Archive::new(a).entries().all(|f| f.is_ok());
    if crate::mm::with_initrd(whole) == Some(false) {
        not_started("the startup archive is damaged");
    }
    native::register_processes(&PROCESSES);
    devmgr::register_reader(read_file);
    read_certified_list();
    flag_nodes();
    // Before K16's seal and before any process but its own: what it reads is the kernel's.
    if let Some(check) = REGION_CHECK.get() {
        check();
    }
    // Before any first process: the kernel's frame, or none of them (K9 §4, L.sched.161).
    #[cfg(ferrix_schedule = "windows")]
    if let Err(why) = crate::sched::windows::seal_default() {
        crate::panic::fatal!(
            catalog::FRAME_UNSEALED,
            "the frame did not seal: {}",
            why.says()
        );
    }
    #[cfg(ferrix_schedule = "windows")]
    if let Some(check) = FRAME_CHECK.get() {
        check();
    }
    let (served, manager) = start_manager();
    // `manager.end` lives as long as this: the boot task waits in here for the machine's end,
    // and dropping it would close the manager's channel, which is not its end.
    crate::partition_start::run(
        view,
        &manager.end,
        manager.id,
        served,
        manager.patience_nanos,
    );
}

/// Held at each start site rather than taken on trust (ledger 6564 Y.3): what the kernel
/// starts a first process or its drivers in holds them to sealed images.
pub(crate) fn must_be_measured(job: &job::Job) {
    if !job.measured() {
        not_started("a first process's job is not measured");
    }
}

/// The stop where a first process cannot start or be waited for: its job or space is not
/// measured, the archive has no manager, or the manager says no READY.
pub(crate) fn not_started(what: &str) -> ! {
    fatal!(catalog::FIRST_PROCESSES, "first processes: {what}");
}

/// The seal's check, which the composition root hands in: product code names no check.
#[cfg(ferrix_kernel_memory = "retyped")]
pub type SealCheck = fn(&job::Job, &job::Job) -> Result<(), &'static str>;
#[cfg(ferrix_kernel_memory = "retyped")]
static SEAL_CHECK: ferrix_sync::Once<SealCheck> = ferrix_sync::Once::new();

/// Hand in the seal's check, before [`run`].
#[cfg(ferrix_kernel_memory = "retyped")]
pub fn set_seal_check(check: SealCheck) {
    let _ = SEAL_CHECK.call_once(|| check);
}

/// The check of linuxd's promise (L.object.343): whether the initramfs was held at
/// the promise, then what the admission allowed and the arena made of it.
#[cfg(ferrix_kernel_memory = "retyped")]
pub type PromiseCheck = fn(&job::Job, bool, (u64, u64));

/// Hand in the check of linuxd's promise (L.object.343), before [`run`]: the
/// composition root's way to `partition_start`, whose module is the item's own.
#[cfg(ferrix_kernel_memory = "retyped")]
pub fn set_promise_check(check: PromiseCheck) {
    crate::partition_start::set_promise_check(check);
}

/// The memory the allocator manages, in bytes.
fn managed_bytes() -> u64 {
    crate::mm::managed_frames().saturating_mul(PAGE_SIZE)
}

/// K16: from here on the shared heap refuses, after the first processes are made and
/// before they run, and the seal holds itself to its rule (`docs/microkernel/K16.md`).
#[cfg(ferrix_kernel_memory = "retyped")]
pub(crate) fn seal() {
    /// The kernel pool: its name, its size, and past it a refusal (K16.4).
    const KERNEL_POOL: u64 = 16 << 20;
    /// The check's own job's promise.
    const PROBE: u64 = 256 << 10;
    let pool = job::root().new_child().ok();
    let promised = job::root().new_child().ok();
    let bare = job::root().new_child().ok();
    let (Some(pool), Some(promised), Some(bare)) = (pool, promised, bare) else {
        fatal!(catalog::FIRST_PROCESSES, "no jobs for the seal");
    };
    if pool.set_kernel_reservation(fitted(KERNEL_POOL)).is_err()
        || promised.set_kernel_reservation(PROBE).is_err()
    {
        fatal!(catalog::FIRST_PROCESSES, "no promise for the kernel pool");
    }
    crate::mm::seal::seal_after_boot(pool.draws_from());
    crate::mm::seal::count_at_the_seal();
    if let Some(check) = SEAL_CHECK.get()
        && let Err(why) = check(&promised, &bare)
    {
        fatal!(catalog::FIRST_PROCESSES, "the seal: {why}");
    }
    #[expect(
        clippy::mem_forget,
        reason = "AUDIT: the kernel pool's job is never given up: the seal draws on its promise for \
                  the rest of the boot"
    )]
    core::mem::forget(pool);
    fn report(_argument: usize) {
        loop {
            crate::sched::sleep_for(crate::mm::seal::report_period());
            crate::mm::seal::report();
        }
    }
    if crate::sched::spawn("seal report", report, 0, ferrix_sched::NICE_0_WEIGHT).is_err() {
        println!("  retyped  no task to report on");
    }
    println!("  retyped  sealed");
}

/// A file of the initramfs, whole, for `devmgr`'s start.
fn read_file(path: &[u8]) -> Result<vmap::Buffer, Errno> {
    let name = path.strip_prefix(b"/").unwrap_or(path);
    crate::mm::with_initrd(|archive| {
        let file = ferrix_cpio::file_named(archive, name).ok_or(Errno::ENOENT)?;
        let mut buffer = vmap::Buffer::zeroed(file.len()).map_err(|_| Errno::ENOMEM)?;
        buffer.copy_from_slice(file);
        Ok(buffer)
    })
    .ok_or(Errno::ENOENT)?
}

/// A native process needs no personality here: a process of its own over an
/// empty space. `process_make` and the first images come through this.
static PROCESSES: Processes = Processes {
    load: refuse_load,
    make,
    start,
    must_leave,
};

/// The kernel parses no image a program names in this build (K15 §2.4).
fn refuse_load(
    _creator: Option<&dyn Host>,
    _image: &[u8],
    _name: &[u8],
) -> Result<Arc<dyn Host>, Errno> {
    Err(Errno::ENOSYS)
}

/// An unstarted process in its creator's job, or, for a first image, in a job
/// of its own under the root.
fn make(creator: Option<&dyn Host>, _name: &[u8]) -> Result<Arc<dyn Host>, Errno> {
    let job = match creator {
        Some(creator) => creator.core().job(),
        None => {
            // devmgr's: measured, as the manager's is, so that everything K14 says of a
            // driver is shown there too (BA.4, ledger 6316 P1.4).
            let job = job::root().new_child().map_err(|_| status::NO_MEMORY)?;
            job.make_measured();
            #[cfg(ferrix_kernel_memory = "retyped")]
            job.set_kernel_reservation(fitted(16 << 20))
                .map_err(|_| status::NO_MEMORY)?;
            job
        }
    };
    let space = AddressSpace::new().map_err(|_| status::NO_MEMORY)?;
    if creator.is_none() {
        space.measure();
    }
    // Built in the creator's job and moved after: a creator at its own task limit is refused
    // here, fail-closed, even for a child meant for a job with room, and answers as
    // `process_create` does at the limit (F-130, ledger 10968 X1).
    let host = Bare::new_within(space, job, None).map_err(|why| match why {
        Refused::Limited => status::SHOULD_WAIT,
        Refused::NoMemory => status::NO_MEMORY,
    })?;
    Ok(host)
}

/// Its first thread, where its creator or the first image says.
fn start(
    process: &Arc<dyn Host>,
    at: Option<EntryPoint>,
    argument: Argument<'_>,
) -> Result<(), StartRefused> {
    let bare = process::downcast::<Bare>(Arc::clone(process)).ok_or(StartRefused::Claimed)?;
    let at = at.ok_or(StartRefused::Claimed)?;
    let value = argument().map_err(StartRefused::Argument)?;
    bare.start(at.entry, at.stack, value)
        .map_err(|_| StartRefused::NoTask)
}

/// Whether its waiting thread is to leave: its process has ended.
fn must_leave(caller: &dyn Host) -> bool {
    caller.core().is_terminated()
}

/// Whether a description named a safety partition's device.
static HELD: SpinLock<Vec<Arc<DeviceNode>>> = SpinLock::new(Vec::new());

/// Whether `node` is a safety partition's: never in DEVICES.
pub(crate) fn held_by_manager(node: &Arc<DeviceNode>) -> bool {
    HELD.lock().iter().any(|held| Arc::ptr_eq(held, node))
}

/// More than one message of the manager's holds: refused, never a slot dropped (ledger 6316
/// P1.1), since its count of slots would then shift and a held device be nobody's.
const TOO_MANY: &str = "more than one message to the manager holds";

/// The manager's path in the archive.
const MANAGER_PATH: &[u8] = b"sbin/partmgr";
/// The description's.
const DESCRIPTION: &[u8] = b"etc/ferrix/partitions";
/// How long the manager has to say READY: a bound, and a miss stops the boot
/// (`BOOT-AUTHORITY.md`, Q1). READY means started, not healthy.
const READY_PATIENCE_NANOS: u64 = 20_000_000_000;
const NANOS_PER_MILLI: u64 = 1_000_000;

/// A copy of a file of the archive in a sealed VMO, or `None` without the file.
fn sealed_file(path: &[u8]) -> Result<Option<(Arc<Vmo>, usize)>, &'static str> {
    crate::mm::with_initrd(|archive| {
        let Some(file) = ferrix_cpio::file_named(archive, path) else {
            return Ok(None);
        };
        devmgr::vmo_of(file).map(|vmo| Some((vmo, file.len())))
    })
    .unwrap_or(Ok(None))
}

/// The firmware supplies the TPM location (L.object.379). Keep the full
/// location check, including the description's reserved bytes.
fn node_of(described: &Described<'_>) -> Result<Arc<DeviceNode>, &'static str> {
    use ferrix_kernel_interfaces::{DeviceRequest, PartitionDevices};
    use ferrix_kernel_partition_devices::Assignment;

    let request = match described.kind() {
        KIND_TPM => DeviceRequest::Tpm {
            names_a_place: described.names_a_place(),
        },
        KIND_PCI => DeviceRequest::Pci {
            location: described.bdf(),
            ids: described.ids(),
        },
        _ => DeviceRequest::Unsupported,
    };
    Assignment::select(
        request,
        device::devices(),
        |node| node.is_tpm(),
        |node| {
            if !matches!(node.location(), Location::Pci(_)) {
                return None;
            }
            let info = node.describe();
            Some((
                info.location,
                u32::from(info.vendor_id) | u32::from(info.device_id) << 16,
            ))
        },
        // DMA that nothing translates is in reach of everything, and a function behind an
        // aliasing bridge shares its requester id: `iommu::would_translate` reads false for both
        // (`ferrix_pci::topology::claims`). On an `SMMUv3` the stream is requester arithmetic and
        // `domain_placed` asks no `claims`, so an own domain is no proof there; this test and the
        // two below are what refuse an aliased function (ledger 7166 F.2).
        |node| node.reaches_memory(),
        |node| match node.location() {
            Location::Pci(function) => crate::iommu::would_translate(function),
            _ => false,
        },
        |node| match node.location() {
            Location::Pci(function) => crate::iommu::kept_apart(function),
            _ => Err("a device not directly below a root port"),
        },
    )
    .cloned()
}

/// Start the partition manager, on every boot, and wait for READY. With no description it
/// is a machine with no safety partition: said in a line, and to the manager. A malformed
/// one stops the boot (BA.2), and so does an image with no manager.
fn start_manager() -> (Served, Manager) {
    match try_start_manager() {
        Ok(started) => started,
        Err(why) => fatal!(catalog::PARTITION_DESCRIPTION, "first processes: {why}"),
    }
}

/// The other ends of a file server's channels, for `devmgr` and `linuxd`.
#[derive(Default)]
pub(crate) struct Served {
    pub(crate) block_cores: Option<Arc<Endpoint>>,
    pub(crate) files: Option<Arc<Endpoint>>,
    /// What `netd` opens each further Linux partition's rings on: the partition's end.
    pub(crate) further: Vec<Arc<Endpoint>>,
    /// `netd`'s end of each further partition's cores, then of each unit's network
    /// pair (NATIVE-SERVICES-NET.md §2), its `FXSP` queued first.
    pub(crate) netd_ends: Vec<Arc<Endpoint>>,
    /// How many of `netd_ends`, from the first, are partitions' cores; the rest are
    /// units' (F-147): said to `devmgr` by the kernel, so that no `netd` takes a unit's
    /// end for a partition's.
    pub(crate) netd_partition_ends: usize,
    /// What the manager and its file server are promised, or would be where nothing is, in
    /// bytes: what linuxd's arena leaves out where a file server serves (L.object.431).
    pub(crate) beside: u64,
}

/// The manager once it is ready: the kernel's end of its channel, which is never dropped, its
/// process as the kernel attests a sender, and how long it is given for an answer.
struct Manager {
    end: Arc<Endpoint>,
    id: u64,
    patience_nanos: u64,
}

/// The manager's own promise, before it runs: what it and what it starts need beyond this it
/// asks for once ([`provide`]).
const MANAGER_OWN: u64 = 16 << 20;

/// A promise of `full` bytes, or what one would be, as this machine's memory gives it
/// (K16 §4.6, `PartitionMemory::fitted`).
pub(crate) fn fitted(full: u64) -> u64 {
    Reservations::fitted(full, managed_bytes(), PAGE_SIZE)
}

/// The manager's and its partitions' promise of `bytes`, one entry (K12's one level), each
/// partition's job drawing on it by inheritance; a file server keeps its heap there too (§1,
/// K16 §4).
///
/// An eighth of it is kept from their programs' frames for the kernel objects their jobs
/// make, the same eighth linuxd's arena leaves inside its promise (K16 §4.1, §4.4): a file
/// server's heap is bounded by its own figure, not by this promise, and once its pages had
/// drawn the whole entry its next channel message found no frame (d09a's probe, the N150's
/// root under `max`).
#[cfg(ferrix_kernel_memory = "retyped")]
fn promise_for_partitions(job: &job::Job, bytes: u64) -> Result<(), &'static str> {
    job.set_kernel_reservation(bytes)
        .map_err(|_| "no promise for the partitions")?;
    job.keep_for_kernel_objects(bytes / 8)
        .map_err(|_| "no share of the partitions' promise kept for their kernel objects")
}

/// The handles before the devices (`first::FIRST_FIXED_HANDLES`): the job, the debug log,
/// and the description where there is one.
fn push_fixed(
    job: &Arc<job::Job>,
    description: Option<Arc<Vmo>>,
    transfers: &mut Vec<(Object, Rights)>,
) -> Result<(), &'static str> {
    fallible::push_within(
        transfers,
        (
            Object::Job(Arc::clone(job)),
            const { MANAGER.of(Held::Job) },
        ),
    )
    .map_err(|_| TOO_MANY)?;
    fallible::push_within(
        transfers,
        (Object::DebugLog, const { MANAGER.of(Held::DebugLog) }),
    )
    .map_err(|_| TOO_MANY)?;
    if let Some(description) = description {
        fallible::push_within(
            transfers,
            (
                Object::Vmo(description),
                const { MANAGER.of(Held::Description) },
            ),
        )
        .map_err(|_| TOO_MANY)?;
    }
    Ok(())
}

/// Every device the description lists, kept from `devmgr` from here on and onto `transfers`,
/// in the table's order. Answers how many.
fn push_devices(
    listed: &Devices<'_>,
    transfers: &mut Vec<(Object, Rights)>,
) -> Result<u32, &'static str> {
    let mut devices = 0_u32;
    for described in listed.iter() {
        let node = node_of(&described)?;
        // Held to K14's grant from here, whatever the profile (ledger 6564 Y.1, 6803 (iv)).
        if described.flags() & FLAG_NEEDS_CERTIFIED != 0 {
            node.require_certified();
            println!("  certified a description holds a device to K14's grant");
        }
        // Two handles of one device would be two holders (H.DEV.12).
        if held_by_manager(&node) {
            return Err("a device is listed twice");
        }
        fallible::try_push(&mut HELD.lock(), Arc::clone(&node)).map_err(|_| "no memory")?;
        fallible::push_within(
            transfers,
            (Object::Device(node), const { MANAGER.of(Held::DeviceKept) }),
        )
        .map_err(|_| TOO_MANY)?;
        devices += 1;
    }
    Ok(devices)
}

/// A channel the kernel makes for two others: one end onto `given`, the manager's, and the
/// other answered.
fn pair_with(given: &mut Vec<(Object, Rights)>) -> Result<Arc<Endpoint>, &'static str> {
    let (ours, its) = Endpoint::pair().map_err(|_| "no memory for a channel of the manager's")?;
    let end = (Object::Channel(its), const { MANAGER.of(Held::Channel) });
    fallible::push_within(given, end).map_err(|_| TOO_MANY)?;
    Ok(ours)
}

/// What the manager asked for, given: the promise of what it starts, each file sealed here as
/// a row's image always was, its digest the kernel's, which the manager compares with the
/// row's (L.object.391), and its ends of a file server's two channels and of each unit's
/// network pair. What stays is the other ends, for `devmgr` and the partitions.
///
/// A unit's declaration is the first message on its pair, as the manager said it and the kernel
/// wrote it (L.object.397).
fn provide(job: &job::Job, channel: &Endpoint, needs: &Needs<'_>) -> Result<Served, &'static str> {
    let mut served = Served {
        beside: fitted(MANAGER_OWN) + fitted(needs.scaled),
        ..Served::default()
    };
    let share = served.beside.saturating_add(needs.fixed);
    if share > managed_bytes() {
        return Err("the manager needs more memory than the machine has");
    }
    #[cfg(ferrix_kernel_memory = "retyped")]
    promise_for_partitions(job, share)?;
    #[cfg(not(ferrix_kernel_memory = "retyped"))]
    let _ = job;
    let mut given = Vec::new();
    fallible::try_reserve(&mut given, CHANNEL_MAX_HANDLES).map_err(|_| "no memory")?;
    for (path, kind) in needs.files() {
        let (file, _) =
            sealed_file(path)?.ok_or("a file the manager needs is not in the archive")?;
        // Data never executable, even in the manager's hands (11656 H1).
        let rights = match kind {
            FILE_IMAGE => const { MANAGER.of(Held::Image) },
            FILE_HANDED => const { MANAGER.of(Held::Handed) },
            _ => const { MANAGER.of(Held::Data) },
        };
        fallible::push_within(&mut given, (Object::Vmo(file), rights)).map_err(|_| TOO_MANY)?;
    }
    if needs.server {
        if !cfg!(ferrix_fs = "server") {
            return Err("a file server asked of a kernel that has its own");
        }
        // Until a volume is bound by the description (BTRFSD.md, BD.3): every disk `devmgr`
        // opens would be the server's. The TPM's node is no disk.
        if HELD.lock().iter().any(|held| !held.is_tpm()) {
            return Err("a file server beside a safety device");
        }
        served.block_cores = Some(pair_with(&mut given)?);
        served.files = Some(pair_with(&mut given)?);
    }
    for _ in 0..needs.further {
        let (linux_end, netd_end) =
            Endpoint::pair().map_err(|_| "no memory for a partition's channel")?;
        fallible::try_push(&mut served.netd_ends, netd_end).map_err(|_| "no memory")?;
        fallible::try_push(&mut served.further, linux_end).map_err(|_| "no memory")?;
    }
    // Every partition's end is there: the units' come after them (F-147).
    served.netd_partition_ends = served.netd_ends.len();
    for declared in needs.nets {
        let (unit_end, netd_end) =
            Endpoint::pair().map_err(|_| "no memory for a unit's network pair")?;
        let body = fallible::try_to_vec(declared).map_err(|_| "no memory")?;
        unit_end
            .write(Sender::KERNEL, body, 0, || Ok::<_, Infallible>(Vec::new()))
            .map_err(|_| "a unit's declaration could not be written")?;
        fallible::try_push(&mut served.netd_ends, netd_end).map_err(|_| "no memory")?;
        let end = (
            Object::Channel(unit_end),
            const { MANAGER.of(Held::Channel) },
        );
        fallible::push_within(&mut given, end).map_err(|_| TOO_MANY)?;
    }
    MANAGER.judge(given.iter().map(|(object, rights)| (object, *rights)))?;
    let said = fallible::try_to_vec(&needs::answer(share)).map_err(|_| "no memory")?;
    let handles = given.len();
    channel
        .write(Sender::KERNEL, said, handles, || Ok::<_, Infallible>(given))
        .map_err(|_| "what the manager needs could not be given")?;
    Ok(served)
}

/// The file the image's builder puts behind the programs it puts first in the archive: its
/// first byte says whether the image was built with a description.
const NATIVE_END: &[u8] = b"sbin/.native-end";

/// Hold what the builder says of the description against what was found. A header in the archive
/// has no checksum, so one changed byte in the description's name or mode leaves an archive
/// that reads whole and has no description: taken for an image without one, it would boot
/// and its safety partitions never start (L.object.437).
fn as_it_was_built(found: bool) -> Result<(), &'static str> {
    let said = crate::mm::with_initrd(|archive| {
        // An empty one says neither.
        ferrix_cpio::file_named(archive, NATIVE_END).map(|said| said.first().copied())
    });
    match said.flatten() {
        None => println!("  partmgr  the image does not say whether it has a description"),
        Some(said) if said != Some(if found { b'd' } else { b'n' }) => {
            return Err("the image's description is not as its builder says");
        }
        _ => {}
    }
    Ok(())
}

/// The description, sealed for the manager, and its bytes read back whole for the one
/// parser: neither in an image that has none, which is said.
fn read_description() -> Result<(Option<Arc<Vmo>>, Option<vmap::Buffer>), &'static str> {
    let found = sealed_file(DESCRIPTION)?;
    as_it_was_built(found.is_some())?;
    let Some((description, _)) = found else {
        println!("  partmgr  no description in the image: no safety partition");
        return Ok((None, None));
    };
    let bytes = read_file(DESCRIPTION).map_err(|_| "the description could not be read")?;
    Ok((Some(description), Some(bytes)))
}

fn try_start_manager() -> Result<(Served, Manager), &'static str> {
    let (description, bytes) = read_description()?;
    let listed = bytes
        .as_deref()
        .map_or(Some(Devices::default()), Devices::read)
        .ok_or("the description is malformed")?;
    let mut transfers = Vec::new();
    fallible::try_reserve(&mut transfers, CHANNEL_MAX_HANDLES).map_err(|_| "no memory")?;
    let job = job::root()
        .new_child_as(false, true)
        .map_err(|_| "no job for the partitions")?;
    #[cfg(ferrix_schedule = "windows")]
    crate::sched::windows::assign(&job, crate::sched::windows::FIRST)
        .map_err(|_| "the partitions' job took no partition")?;
    job.make_measured();
    must_be_measured(&job);
    #[cfg(ferrix_kernel_memory = "retyped")]
    promise_for_partitions(&job, fitted(MANAGER_OWN))?;
    push_fixed(&job, description, &mut transfers)?;
    let devices = push_devices(&listed, &mut transfers)?;
    MANAGER.judge(transfers.iter().map(|(object, rights)| (object, *rights)))?;
    let (kernel_end, manager_end) = Endpoint::pair().map_err(|_| "no memory for its channel")?;
    let described = bytes.as_deref().map_or(0, <[u8]>::len);
    let body = fallible::try_to_vec(&first::encode(devices, described)).map_err(|_| "no memory")?;
    let handles = transfers.len();
    kernel_end
        .write(Sender::KERNEL, body, handles, || {
            Ok::<_, Infallible>(transfers)
        })
        .map_err(|_| "its first message could not be written")?;
    let (host, core) = first_process(&job)?;
    if !core.own_space().is_measured() {
        not_started("the manager's space is not measured");
    }
    let bootstrap = core        // FALLIBLE: the handle table's insert hands the object back.
        .with_handles(|table| table.insert(Object::Channel(manager_end), Rights::CHANNEL))
        .map_err(|_| "no room for its bootstrap")?;
    host.bare
        .start(host.at.entry, host.at.stack, u64::from(bootstrap.0))?;
    watch_manager(Arc::clone(&host.bare));
    let patience_nanos = match listed.ready_millis {
        0 => READY_PATIENCE_NANOS,
        millis => u64::from(millis).saturating_mul(NANOS_PER_MILLI),
    };
    let deadline = crate::timer::now_nanos().saturating_add(patience_nanos);
    let id = Sender::of(&core).process();
    let (mut served, mut images) = (None, 0);
    loop {
        match kernel_end.read(CHANNEL_MAX_BYTES, CHANNEL_MAX_HANDLES, false) {
            Ok(said) if said.sender.process() != id || !said.handles.is_empty() => {
                not_started("a message that is not the manager's before READY");
            }
            Ok(said) if said.bytes.starts_with(&READY_MAGIC.to_le_bytes()) => {
                println!("  partmgr  ready: {images} partitions, {devices} devices held");
                let manager = Manager {
                    end: kernel_end,
                    id,
                    patience_nanos,
                };
                return Ok((served.unwrap_or_default(), manager));
            }
            // Once: what it has been given stays as it is.
            Ok(said) => {
                let Some(needs) = needs::parse(&said.bytes).filter(|_| served.is_none()) else {
                    not_started("what the manager needs is malformed, or asked for twice");
                };
                images = needs.files().filter(|file| file.1 == FILE_IMAGE).count();
                served =
                    Some(provide(&job, &kernel_end, &needs).unwrap_or_else(|why| not_started(why)));
            }
            Err(ReadError::Empty) => {
                if crate::timer::now_nanos() > deadline {
                    not_started("the manager said nothing in time");
                }
                crate::sched::sleep_for(10_000_000);
            }
            // One with a channel's end, which this read does not take.
            Err(ReadError::NeedsTopology) => {
                not_started("a message with a channel before READY");
            }
            // A manager that ended is the watch's to say, FX-0954, and it runs at once;
            // one still alive that closed its channel is this.
            Err(_) => {
                crate::sched::sleep_for(1_000_000_000);
                not_started("the manager closed its channel before READY");
            }
        }
    }
}

/// A process started by the kernel: a measured space with the image in it, and its
/// digest on its record.
struct First {
    bare: Arc<Bare>,
    at: EntryPoint,
}

fn first_process(job: &Arc<job::Job>) -> Result<(First, Arc<process::Process>), &'static str> {
    let (image, len) = sealed_file(MANAGER_PATH)?
        .unwrap_or_else(|| not_started("the manager's image is not in the archive"));
    let space = AddressSpace::new().map_err(|_| "no memory for a space")?;
    space.measure();
    let at = load_sealed(&space, &image, len)?;
    let bare = Bare::new(space, Arc::clone(job), None).map_err(|_| "no memory for a process")?;
    let core = Arc::clone(bare.core_arc());
    Ok((First { bare, at }, core))
}

/// The kernel's own loader into a measured space, K14 §3's named exception: "executable
/// only from sealed" holds of what a program asks for, and a first process has no
/// creator to ask (ledger 6316 P1.3, L.object.334). Its pages are anonymous copies, made by
/// the kernel, of the bytes of the sealed `image`, read from that VMO and no other copy,
/// so that the digest on the space's record is of what runs.
pub(crate) fn load_sealed(
    space: &AddressSpace,
    image: &Vmo,
    len: usize,
) -> Result<EntryPoint, &'static str> {
    let digest = image.digest().ok_or("the image was not measured")?;
    let mut bytes = vmap::Buffer::zeroed(len).map_err(|_| "no memory for the image")?;
    for (index, page) in bytes.chunks_mut(PAGE_SIZE as usize).enumerate() {
        image
            .read_page(index as u64, 0, page)
            .map_err(|_| "the image would not read")?;
    }
    let at = first_image::load(space, &bytes).map_err(|_| "the image was refused")?;
    space
        .note_image(digest)
        .map_err(|_| "no room for its digest")?;
    Ok(at)
}

/// Whether the manager's watch has seen it end, for the check.
static MANAGER_ENDED: AtomicBool = AtomicBool::new(false);

/// The kernel's watch on the manager: its end is the machine's safe state.
fn watch_manager(bare: Arc<Bare>) {
    static WATCHED: SpinLock<Option<Arc<Bare>>> = SpinLock::new(None);
    *WATCHED.lock() = Some(bare);
    fn watch(_argument: usize) {
        let Some(bare) = WATCHED.lock().clone() else {
            return;
        };
        let core = bare.core();
        let _ = core.exited().wait_trusting(|| core.is_terminated());
        crate::audit::first_process_ended(core);
        MANAGER_ENDED.store(true, Ordering::Release);
        fatal!(
            catalog::PARTITION_MANAGER_ENDED,
            "the partition manager ended with {:?}",
            core.exit_status()
        );
    }
    if crate::sched::spawn("manager watch", watch, 0, ferrix_sched::NICE_0_WEIGHT).is_err() {
        fatal!(catalog::FIRST_PROCESSES, "no task to watch the manager on");
    }
}

/// The certified list's path in the archive.
const CERTIFIED: &[u8] = b"etc/ferrix/certified";

/// Read the certified list, once, before any process runs (K14 §5). A malformed
/// one is an empty list and a line, never a stop: a list names what may hold a
/// grant, so an empty one grants nothing.
fn read_certified_list() {
    let Ok(bytes) = read_file(CERTIFIED) else {
        return;
    };
    let Some(list) = ferrix_partition_held::certified::parse(&bytes) else {
        println!("  certified the list is malformed: nothing is on it");
        return;
    };
    let mut digests = Vec::new();
    if fallible::try_reserve(&mut digests, list.count()).is_err() {
        println!("  certified no memory for the list: nothing is on it");
        return;
    }
    for digest in list.digests() {
        let _ = fallible::push_within(&mut digests, digest);
    }
    println!("  certified {} images on the list", digests.len());
    // NOALLOC: `try_reserve` above made the capacity the count, so nothing moves.
    crate::user::space::certified::set(digests.into_boxed_slice());
}

/// Hold to K14's grant every node of a certified profile whose DMA nothing would
/// translate, before any handle exists (K14.4, G.5). An over-approximation of
/// "DMA-capable": every node but the two the kernel synthesises. `fast` and `max` flag them
/// from now, at level none until M7 too; another profile flags none, whatever
/// `ferrix.unisolated` says.
fn flag_nodes() {
    if !crate::iommu::HELD_TO_K14 {
        return;
    }
    let mut flagged = 0_usize;
    for node in device::devices() {
        let translated = match node.location() {
            Location::Pci(function) => crate::iommu::would_translate(function),
            Location::VirtioMmio(_) | Location::Tree(_) => false,
        };
        if node.wants_certified(translated) {
            node.require_certified();
            flagged += 1;
        }
    }
    println!("  certified {flagged} nodes held to K14's grant by this profile");
}
