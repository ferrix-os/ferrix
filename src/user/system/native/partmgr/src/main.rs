//! The partition manager (`docs/MICROKERNEL.md` §5,
//! `docs/microkernel/BOOT-AUTHORITY.md` §8): the first process the kernel
//! starts. It reads a static description, starts each safety partition it names
//! from the image the kernel sealed, holds their authority and supervises them.
//! So a safety partition's authority never passes through init, `linuxd` or
//! `devmgr`. It speaks to nothing uncertified and has no heap.
//!
//! The exit status is the diagnosis. Its death is the machine's safe state: the
//! kernel panics on it (`FX-0954`), a clean exit included.

#![no_std]
#![no_main]

mod asking;
mod needing;
mod services;

use ferrix_native_abi::first::{
    FIRST_BYTES, FIRST_FIXED_HANDLES, FIRST_HANDLES_ALONE, READY_MAGIC, decode,
};
use ferrix_native_abi::handle::Handle;
use ferrix_native_abi::rights::{Requested, Rights, TPM_DEVICE_RIGHTS, UNIT_LOG_RIGHTS};
use ferrix_native_abi::signals::Signals;
use ferrix_native_abi::types::CHANNEL_MAX_HANDLES;
use ferrix_partition_desc::{
    Description, KIND_TPM, LINK_NET, MAX_BYTES, MAX_HANDED, MAX_PARTITIONS, ROLE_FILES,
    ROLE_SERVICE, ROLE_TPM,
};
use ferrix_process_builder::build;
use ferrix_restart::Instant;
use ferrix_rt::native::channel::{self, Channel};
use ferrix_rt::native::device::Device;
use ferrix_rt::native::error::Error;
use ferrix_rt::native::handle::{Deadline, Object as _, OwnedHandle};
use ferrix_rt::native::job::Job;
use ferrix_rt::native::pending::Process;
use ferrix_rt::native::port::{self, Port};
use ferrix_rt::native::vmo::Vmo;
use ferrix_rt::{Bootstrap, Kernel};

ferrix_rt::entry!(main);

/// Where it gave up, as the exit status.
#[derive(Clone, Copy)]
pub(crate) enum Step {
    NoBootstrap = 1,
    Read = 2,
    Message = 3,
    Description = 4,
    Port = 5,
    Ready = 6,
    Wait = 7,
    /// The command line is longer than a start page holds.
    Line = 8,
    /// The request for partitions could not be written or sent.
    Ask = 9,
    /// What the rows need could not be asked for, or what was given is not that.
    Needs = 10,
}

/// What it keeps of a partition.
struct Running {
    /// Its row in the description.
    row: usize,
    name: [u8; 32],
    digest: [u8; 32],
    restarts: u32,
    /// Its start's number, from 0; a packet of an earlier one is stale.
    generation: u32,
    /// When it is tried again: a start of it failed.
    again: Option<Instant>,
    /// Whether it can be started once alone: a file server, whose channels are the kernel's
    /// one pair and go with a start, a failed one too.
    once: bool,
    job: Job<Kernel>,
    /// What memory is left to the manager and all it starts, in bytes, promised or not
    /// (`needs`). Said to a file server, whose cache keeps to a share of it.
    promise: u64,
    image: Vmo<Kernel>,
    process: Option<Process<Kernel>>,
    /// A file server's start channel, its last start's, kept rather than closed: the way
    /// a grant reaches it (BTRFSD-GRANTS.md §4, L.object.395). The TPM service's too:
    /// how each unit's `tpm` link reaches it (TPM-SEALED-KEYS.md §4, L.object.381).
    start_channel: Option<Channel<Kernel>>,
    /// The TPM's node, for the TPM row alone: kept by the manager, a duplicate with
    /// [`TPM_DEVICE_RIGHTS`] handed at each start (L.object.380).
    tpm_device: Option<Device<Kernel>>,
}

impl Running {
    /// Its name, for a line.
    fn shown(&self) -> &str {
        text(self.name.split(|&byte| byte == 0).next().unwrap_or(&[]))
    }

    /// Its packets' key: its row, and its start's number above it. Never a unit's.
    const fn key(&self) -> u64 {
        (self.generation as u64) << 16 | self.row as u64
    }

    /// Say that it is not started again: what it was given for its one start is gone.
    fn lost(&self) {
        say(format_args!(
            "{} stays down: its channels went with that start",
            self.shown()
        ));
    }

    /// A start of it failed, which is an end like any other: tried again after
    /// [`services::PAUSE`] if a restart is left. A packet of the start that failed is stale.
    fn failed(&mut self, why: &str) {
        say(format_args!("{} not started: {why}", self.shown()));
        self.generation = self.generation.wrapping_add(1);
        if self.once {
            self.lost();
            return;
        }
        if self.restarts == 0 {
            say(format_args!("{} stays down: no restart left", self.shown()));
            return;
        }
        let Some(time) = services::clock() else {
            say(format_args!(
                "{} stays down: no clock to wait by",
                self.shown()
            ));
            return;
        };
        self.restarts -= 1;
        self.again = Some(time + services::PAUSE);
        say(format_args!(
            "{}: starting it again in {} ms, {} restarts left",
            self.shown(),
            services::PAUSE.as_millis(),
            self.restarts
        ));
    }
}

/// Start each partition again whose pause is over, and say when the next one's is.
fn start_due(
    running: &mut [Option<Running>; MAX_PARTITIONS],
    port: &Port<Kernel>,
    log: Handle,
) -> Option<u64> {
    let time = services::clock()?;
    for entry in running.iter_mut().flatten() {
        if entry.again.is_none_or(|at| at > time) {
            continue;
        }
        entry.again = None;
        match start(entry, port, log, None) {
            Ok(()) => say(format_args!("{} started again", entry.shown())),
            Err(why) => entry.failed(why),
        }
    }
    running
        .iter()
        .flatten()
        .filter_map(|entry| entry.again.map(Instant::as_nanos))
        .min()
}

/// The description's bytes: the most a file can be, static, since there is no heap.
static mut DESCRIPTION: [u8; MAX_BYTES] = [0; MAX_BYTES];

pub(crate) fn say(what: core::fmt::Arguments<'_>) {
    ferrix_rt::notice!("partmgr  {}", what);
}

pub(crate) fn text(bytes: &[u8]) -> &str {
    core::str::from_utf8(bytes).unwrap_or("?")
}

/// What a file server's start channel carries after its start: nothing yet. The grants
/// of `files` links are written here at each start of their service (BTRFSD-GRANTS.md §4,
/// d11k's slice), on the channel [`Running::start_channel`] keeps.
fn after_server_start(_channel: &Channel<Kernel>) {}

/// The TPM service's start message's first bytes (`tpmd`'s `START`).
const TPM_START: &[u8; 8] = b"TPMDSTRT";

/// What the TPM row's start channel carries first: [`TPM_START`] with the debug log and
/// a duplicate of the TPM's node with `MANAGE | TRANSFER` (the TPM row of BOOT-AUTHORITY §3,
/// L.object.380). The channel is kept: each unit's `tpm` link reaches the service on it as
/// a grant (`services::grant_tpm`), which the service takes from this job alone (K6).
fn start_tpm(
    near: &Channel<Kernel>,
    log: OwnedHandle<Kernel>,
    device: &Device<Kernel>,
) -> Result<(), &'static str> {
    let given = device
        .as_owned()
        .duplicate(Requested::Exactly(TPM_DEVICE_RIGHTS))
        .map_err(|_| "no handle on the TPM's node for it")?;
    let log = log
        .replace(Requested::Exactly(UNIT_LOG_RIGHTS))
        .map_err(|_| "no debug log for it")?;
    near.write_with(TPM_START, [log, given])
        .map_err(|_| "its start could not be written")
}

/// Start `running`'s partition. Each check is of the kernel's own record, never of
/// anything the image says of itself.
fn start(
    running: &mut Running,
    port: &Port<Kernel>,
    log: Handle,
    server: Option<[OwnedHandle<Kernel>; 2]>,
) -> Result<(), &'static str> {
    let mut digest = [0_u8; 32];
    running
        .image
        .digest(&mut digest)
        .map_err(|_| "its image has no digest: it is not sealed")?;
    if digest != running.digest {
        return Err("its image's digest is not the description's");
    }
    let name = text(running.name.split(|&byte| byte == 0).next().unwrap_or(&[]));
    let built = build(&running.job, &running.image, name, ferrix_rt::ELF_MACHINE)
        .map_err(|_| "it could not be built")?;
    built
        .process()
        .notify_on_exit(port, running.key())
        .map_err(|_| "its end could not be watched")?;
    // Its record against the description, exactly: nothing but this image.
    let mut record = [[0_u8; 32]; 2];
    let count = built
        .process()
        .images(&mut record)
        .map_err(|_| "its record could not be read")?;
    if count.count != 1 || count.unmeasured || record[0] != running.digest {
        return Err("its record is not exactly its image");
    }
    let (near, far) = channel::create(Kernel).map_err(|_| "no channel for it")?;
    // The debug log for its lines, on the channel only it holds.
    let line = OwnedHandle::from_raw(Kernel, log);
    let given = core::mem::ManuallyDrop::new(line)
        .duplicate(Requested::Same)
        .map_err(|_| "no debug log for it")?;
    if let Some(device) = running.tpm_device.as_ref() {
        start_tpm(&near, given, device)?;
        let process = built
            .run(far.into_owned())
            .map_err(|_| "it could not be started")?;
        running.process = Some(process);
        running.start_channel = Some(near);
        return Ok(());
    }
    match server {
        // Its channels, and its own space, so that it can let a dead driver's ring
        // go (H.4). It reaches nothing else with it.
        Some([cores, files]) => {
            let space = built
                .process()
                .space(Requested::Exactly(Rights(
                    Rights::MAP.0 | Rights::TRANSFER.0,
                )))
                .map_err(|_| "no space handle for it")?;
            // Its own job's figures, for its lines: read only (H.1's row).
            let job = running
                .job
                .as_owned()
                .duplicate(Requested::Exactly(Rights(
                    Rights::WAIT.0 | Rights::TRANSFER.0,
                )))
                .map_err(|_| "no job handle for it")?;
            let mut start = [0_u8; 16];
            start[..8].copy_from_slice(b"PARTITON");
            start[8..].copy_from_slice(&running.promise.to_ne_bytes());
            near.write_with(&start, [given, cores, files, space.into_owned(), job])
                .map_err(|_| "its start could not be written")?;
            let process = built
                .run(far.into_owned())
                .map_err(|_| "it could not be started")?;
            running.process = Some(process);
            // Kept: the file server's one channel from the manager (L.object.395).
            after_server_start(&near);
            running.start_channel = Some(near);
            return Ok(());
        }
        None => near
            .write_with(b"PARTITON", [given])
            .map_err(|_| "its start could not be written")?,
    }
    let process = built
        .run(far.into_owned())
        .map_err(|_| "it could not be started")?;
    running.process = Some(process);
    // `near` closes here: what it was told is in the channel for it to read.
    Ok(())
}

/// The TPM row's kept start channel, if the description has a TPM row that started.
fn tpm_channel<'r>(
    description: &Description<'_>,
    running: &'r [Option<Running>; MAX_PARTITIONS],
) -> Option<&'r Channel<Kernel>> {
    let row = description
        .partitions()
        .position(|partition| partition.role() == ROLE_TPM)?;
    running.get(row)?.as_ref()?.start_channel.as_ref()
}

/// Say READY to the kernel.
fn ready(channel: &Channel<Kernel>) -> Result<(), Step> {
    let mut ready = [0_u8; 8];
    ready[..4].copy_from_slice(&READY_MAGIC.to_le_bytes());
    channel.write(&ready).map_err(|_| Step::Ready)
}

fn main(bootstrap: Bootstrap) -> i32 {
    match run(bootstrap) {
        Ok(()) => 0,
        Err(step) => step as i32,
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "the manager's one sequence, read in one place: read, start each, supervise"
)]
fn run(bootstrap: Bootstrap) -> Result<(), Step> {
    let channel: Channel<Kernel> = bootstrap.ok_or(Step::NoBootstrap)?;
    let _ = channel
        .wait_one(Signals::READABLE | Signals::PEER_CLOSED, Deadline::Never)
        .map_err(|_| Step::Read)?;
    let mut bytes = [0_u8; FIRST_BYTES];
    let mut handles = [Handle::INVALID; CHANNEL_MAX_HANDLES];
    let got = channel
        .read(&mut bytes, &mut handles)
        .map_err(|_| Step::Read)?;
    let (devices, described) =
        decode(bytes.get(..got.bytes).unwrap_or(&[])).ok_or(Step::Message)?;
    let handle = |index: usize| {
        OwnedHandle::from_raw(
            Kernel,
            handles.get(index).copied().unwrap_or(Handle::INVALID),
        )
    };
    let job = Job::from_owned(handle(0));
    let log = handles[1];
    ferrix_rt::log::use_debug_log(log);
    // The kernel's word that there is none, and its handles agreeing: nothing to start, and
    // the machine still stops if this process ends (`FX-0954`).
    if described == 0 {
        if got.handles != FIRST_HANDLES_ALONE {
            return Err(Step::Message);
        }
        ready(&channel)?;
        say(format_args!("no description: no safety partition to start"));
        asking::ask(&channel, &Description::default())?;
        let port = port::create(Kernel).map_err(|_| Step::Port)?;
        loop {
            let _ = port.wait(Deadline::Never).map_err(|_| Step::Wait)?;
        }
    }
    let description_vmo = Vmo::from_owned(handle(2));

    let place = core::ptr::addr_of_mut!(DESCRIPTION);
    // SAFETY: this is the process's one thread, and nothing else names the array.
    let store = unsafe { &mut *place };
    let size = description_vmo.size().map_err(|_| Step::Description)? as usize;
    let file = store.get_mut(..size).ok_or(Step::Description)?;
    description_vmo
        .read(file, 0)
        .map_err(|_| Step::Description)?;
    // The kernel read its device table alone; this reads the whole, the file as long as the
    // kernel found it and not the VMO's whole pages.
    let file = file.get(..described as usize).ok_or(Step::Description)?;
    let description = Description::parse(file).map_err(|why| {
        say(format_args!("the description is malformed: {why:?}"));
        Step::Description
    })?;
    let listed: usize = description
        .partitions()
        .map(|partition| partition.devices().count())
        .sum();
    if listed != devices as usize || got.handles != FIRST_FIXED_HANDLES + listed {
        return Err(Step::Message);
    }
    let given = needing::ask(&channel, &description)?;
    let mut server_ends = given.server();
    let port = port::create(Kernel).map_err(|_| Step::Port)?;
    let mut running: [Option<Running>; MAX_PARTITIONS] = [const { None }; MAX_PARTITIONS];
    let mut units = services::Services::new();
    let (mut next_device, mut next_image, mut next_handed) = (FIRST_FIXED_HANDLES, 0, 0);
    for (index, partition) in description.partitions().enumerate() {
        // The machine's own partition and any further one are the kernel's to start, when it
        // is asked: no image and no device of theirs is here.
        if !needing::started_here(&partition) {
            continue;
        }
        let image = Vmo::from_owned(given.image(next_image));
        next_image += 1;
        // A service's unit is started with the rest of its service, after every other row.
        if partition.role() == ROLE_SERVICE {
            let mut handed: [Option<Vmo<Kernel>>; MAX_HANDED] = [const { None }; MAX_HANDED];
            for slot in handed.iter_mut().take(partition.handed().count()) {
                *slot = Some(Vmo::from_owned(given.handed(next_handed)));
                next_handed += 1;
            }
            // Its network end, the kernel's pair's, kept for every start (11596 Q2).
            let net = description
                .links()
                .filter(|link| link.kind() == LINK_NET)
                .position(|link| usize::from(link.from()) == index)
                .map(|at| Channel::from_owned(given.net(at)));
            units.add(&description, index, image, handed, net);
            continue;
        }
        let mut name = [0_u8; 32];
        for (slot, byte) in name.iter_mut().zip(partition.name()) {
            *slot = *byte;
        }
        // Each device bound before anyone can drive it (K8), in the manager's hands; the
        // TPM's node, which reaches no memory and has no domain to bind, kept for its row.
        let mut tpm_device = None;
        let mut unbound = None;
        for described in partition.devices() {
            let device = Device::from_owned(handle(next_device));
            next_device += 1;
            if described.kind() == KIND_TPM {
                tpm_device = Some(device);
                continue;
            }
            // Bound already, by the boot's own checks say, is bound; a device that reaches no
            // memory has nothing to confine. `devmgr` reads the answers so too.
            match device.bind_domain() {
                Ok(()) | Err(Error::AlreadyBound | Error::WrongType) => {}
                Err(why) => unbound = Some(why),
            }
            // Kept for the machine's life, a safety partition's device: no close.
            let _ = device.into_owned().into_raw();
        }
        // Nothing of it runs beside a device that is not confined to it, and asking again
        // would not confine it.
        if let Some(why) = unbound {
            say(format_args!(
                "{} stays down: a device's domain could not be bound: {why:?}",
                text(partition.name())
            ));
            continue;
        }
        let Ok(child) = job.create_measured_child() else {
            say(format_args!("{}: no job for it", text(partition.name())));
            continue;
        };
        let mut entry = Running {
            row: index,
            name,
            digest: partition.digest(),
            restarts: partition.restarts(),
            generation: 0,
            again: None,
            once: partition.role() == ROLE_FILES,
            job: child,
            promise: given.share,
            image,
            process: None,
            start_channel: None,
            tpm_device: (partition.role() == ROLE_TPM)
                .then_some(tpm_device)
                .flatten(),
        };
        let gifts = if partition.role() == ROLE_FILES {
            server_ends.take()
        } else {
            None
        };
        match start(&mut entry, &port, log, gifts) {
            Ok(()) => say(format_args!(
                "{} started, its image's digest checked",
                text(partition.name())
            )),
            Err(why) => entry.failed(why),
        }
        if let Some(slot) = running.get_mut(index) {
            *slot = Some(entry);
        }
    }
    let tpm = tpm_channel(&description, &running);
    units.start_all(&description, &job, &port, log, tpm);
    ready(&channel)?;
    say(format_args!("{} partitions in hand", description.count()));
    asking::ask(&channel, &description)?;

    // Supervision: one port, an end or an exception at a time, and no longer than until
    // something is due to be started again.
    loop {
        let partition = start_due(&mut running, &port, log);
        let tpm = tpm_channel(&description, &running);
        let service = units.start_due(&description, &job, &port, log, tpm);
        let due = [partition, service].into_iter().flatten().min();
        let packet = match port.wait(due.map_or(Deadline::Never, Deadline::At)) {
            Ok(packet) => packet,
            Err(Error::TimedOut) => continue,
            Err(_) => return Err(Step::Wait),
        };
        if packet.key & services::UNIT_KEY != 0 {
            let tpm = tpm_channel(&description, &running);
            units.ended(&description, packet.key, &job, &port, log, tpm);
            continue;
        }
        let Some(Some(entry)) = running.get_mut((packet.key & 0xFFFF) as usize) else {
            continue;
        };
        // A packet of a start it has left behind.
        if packet.key != entry.key() {
            continue;
        }
        let status = entry
            .process
            .take()
            .and_then(|process| process.status().ok());
        say(format_args!("{} ended: {status:?}", entry.shown()));
        if entry.restarts == 0 {
            say(format_args!(
                "{} stays down: no restart left",
                entry.shown()
            ));
            continue;
        }
        if entry.once {
            entry.lost();
            continue;
        }
        entry.restarts -= 1;
        entry.generation = entry.generation.wrapping_add(1);
        match start(entry, &port, log, None) {
            Ok(()) => say(format_args!("{} started again", entry.shown())),
            Err(why) => entry.failed(why),
        }
    }
}
