//! Native services (`docs/microkernel/NATIVE-SERVICES.md` §2, §3.4; NS-4a): the
//! description's `ROLE_SERVICE` rows, each a unit of its app's service, started after
//! every other row, each in a measured job of its own, with exactly the SERVICE row of
//! handles (BOOT-AUTHORITY §3, ledger 11563 D4, L.object.389), and restarted whole
//! (ledger 11581 R1): a unit's end ends every job of its service, and only once each is
//! empty do the units start again, every channel between them made anew (L.object.392,
//! 394). Restarts are counted per service against the rows' one rule, `restarts` of them
//! within [`WINDOW`]; a service that has none left is down until its window is over, says
//! so, and is then started again (L.object.393). A start that failed is an end like any
//! other, but for a pause of [`PAUSE`] before the next.
//!
//! A unit's start message: [`START`], then the generation (`u32`), the count of handed
//! images (`u8`) and of channel ends (`u8`), two bytes of zero, then for each channel end
//! its link's name (32 bytes) and a byte, 0 for the link's `from` end and 1 for its `to`.
//! Its handles, in order: its job, the debug log, the handed images, the channel ends.

use core::time::Duration;

use ferrix_native_abi::handle::Handle;
use ferrix_native_abi::rights::{
    IMAGE_RIGHTS, Requested, Rights, UNIT_DATA_RIGHTS, UNIT_LOG_READER_RIGHTS, UNIT_LOG_RIGHTS,
    UNIT_NET_RIGHTS,
};
use ferrix_native_abi::signals::Signals;
use ferrix_partition_desc::{
    Description, HANDED_PUBLIC, LINK_CHANNEL, LINK_LOG, LINK_NET, LINK_TPM, MAX_HANDED,
    MAX_PARTITIONS,
};
use ferrix_process_builder::build;
use ferrix_restart::{Budget, Instant};
use ferrix_rt::Kernel;
use ferrix_rt::native::channel::{self, Channel};
use ferrix_rt::native::handle::{Deadline, Object as _, OwnedHandle};
use ferrix_rt::native::job::{Job, Resource};
use ferrix_rt::native::pending::Process;
use ferrix_rt::native::port::Port;
use ferrix_rt::native::vmo::Vmo;
use ferrix_tpmlink::{Grant, MODE_SEAL_AND_UNSEAL};

use crate::{say, text};

/// A unit's start message's first bytes.
pub(crate) const START: [u8; 8] = *b"FXUNIT01";

/// The most channel ends one unit is given.
pub(crate) const MOST_ENDS: usize = 8;

/// Bytes of a start message's head, before its ends.
const HEAD: usize = 16;
/// Bytes a channel end takes in a start message.
const END: usize = 33;
/// The largest start message.
const MESSAGE: usize = HEAD + MOST_ENDS * END;
/// The most handles a start message carries: job, log, handed, ends.
const MOST_HANDLES: usize = 2 + MAX_HANDED + MOST_ENDS;

/// How long a service's jobs have to be empty after their kill, in nanoseconds: past it
/// the service stays down rather than start beside what may be left of it.
const EMPTY_PATIENCE: u64 = 5_000_000_000;

/// The time a service's `restarts` are counted in, from the first of them. One that ends
/// over and over is held to that many starts in each, and is down for no longer than this;
/// ends that lie further apart never add up, however long the machine runs.
const WINDOW: Duration = Duration::from_secs(300);

/// What lies between a start that failed and the next: what it lacked, memory say, may have
/// come back by then, and a service's restarts are not gone in a moment.
pub(crate) const PAUSE: Duration = Duration::from_secs(1);

/// The rights each kind of handle a unit is given carries, the SERVICE row's
/// (`first_rows.rs`'s `SERVICE`, BOOT-AUTHORITY §3).
const UNIT_JOB: Rights = Rights::JOB;
const UNIT_LOG: Rights = UNIT_LOG_RIGHTS;
/// The same of the unit a `log` link names, which reads it too.
const UNIT_LOG_READER: Rights = UNIT_LOG_READER_RIGHTS;
const UNIT_IMAGE: Rights = IMAGE_RIGHTS;
/// A data file or public file: read and mapped, never executed or written.
const UNIT_DATA: Rights = UNIT_DATA_RIGHTS;
/// A unit's network end: a channel's rights but `DUPLICATE`.
const UNIT_NET: Rights = UNIT_NET_RIGHTS;

/// A handed file as the manager keeps it: its VMO, the row's digest, its flags.
type Handed = (Vmo<Kernel>, [u8; 32], u32);

/// What the manager keeps of one unit.
pub(crate) struct Unit {
    /// Its row in the description.
    row: usize,
    name: [u8; 32],
    digest: [u8; 32],
    /// Its own image, sealed, built from at each start.
    image: Vmo<Kernel>,
    /// Its handed files, as the manager holds them, with each one's digest and flags.
    handed: [Option<Handed>; MAX_HANDED],
    /// Its job's memory limit.
    limit: u64,
    /// Its share of its service's rate on the debug log, bytes a second (NS-12): the row's
    /// rate split evenly over the service's units, so that together they write no more.
    log_rate: u64,
    /// Whether a `log` link names it: its log handle reads the kernel log.
    reads_log: bool,
    /// Its end of the kernel's network pair, if its row has a `net` link: the one end kept
    /// across starts (11596 Q2), a duplicate without `DUPLICATE` given to each.
    net: Option<(Channel<Kernel>, [u8; 32])>,
    /// This start's job and process.
    job: Option<Job<Kernel>>,
    process: Option<Process<Kernel>>,
}

impl Unit {
    /// Its name, for a line.
    fn shown(&self) -> &str {
        text(self.name.split(|&byte| byte == 0).next().unwrap_or(&[]))
    }
}

/// What the manager keeps of one service: its first row stands for it.
pub(crate) struct Service {
    app: [u8; 32],
    /// Its restarts by the rows' rule, counted in [`WINDOW`]; `None` for a rule of none,
    /// which a [`Budget`] would read as no limit.
    restarts: Option<Budget>,
    /// Its start's number, from 0; a packet of an earlier one is stale.
    generation: u32,
    /// Whether it runs, or what it waits for.
    state: State,
}

/// Where a service stands.
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    /// Started; its units' ends are heard.
    Started,
    /// Its restarts are spent: started again at this time, the first of a new window.
    Until(Instant),
    /// A start of it failed: started again at this time, which is counted already.
    Paused(Instant),
    /// Not started again.
    Down,
}

impl Service {
    fn shown(&self) -> &str {
        text(self.app.split(|&byte| byte == 0).next().unwrap_or(&[]))
    }
}

/// Every unit and service, by row.
pub(crate) struct Services {
    pub(crate) units: [Option<Unit>; MAX_PARTITIONS],
    pub(crate) services: [Option<Service>; MAX_PARTITIONS],
}

/// A port packet's key for `row` in `generation`: the low half the row, as the
/// partitions' keys are, and a bit to tell a unit's from a partition's.
pub(crate) const fn key_of(row: usize, generation: u32) -> u64 {
    UNIT_KEY | (generation as u64) << 16 | row as u64
}

/// The bit of a unit's key.
pub(crate) const UNIT_KEY: u64 = 1 << 63;

impl Services {
    /// Nothing yet.
    pub(crate) const fn new() -> Self {
        Self {
            units: [const { None }; MAX_PARTITIONS],
            services: [const { None }; MAX_PARTITIONS],
        }
    }

    /// Take row `row`'s unit: its image and its handed images, from the manager's first
    /// message, each digest the row's.
    pub(crate) fn add(
        &mut self,
        description: &Description<'_>,
        row: usize,
        image: Vmo<Kernel>,
        handed: [Option<Vmo<Kernel>>; MAX_HANDED],
        net: Option<Channel<Kernel>>,
    ) {
        let Some(partition) = description.partition(row) else {
            return;
        };
        let mut name = [0_u8; 32];
        for (slot, byte) in name.iter_mut().zip(partition.name()) {
            *slot = *byte;
        }
        let mut kept: [Option<Handed>; MAX_HANDED] = [const { None }; MAX_HANDED];
        for ((slot, vmo), (_, digest, flags)) in kept.iter_mut().zip(handed).zip(partition.handed())
        {
            *slot = vmo.map(|vmo| (vmo, digest, flags));
        }
        if let Some(place) = self.units.get_mut(row) {
            *place = Some(Unit {
                row,
                name,
                digest: partition.digest(),
                image,
                handed: kept,
                limit: partition.limit_bytes(),
                log_rate: {
                    let units = description.service_of(row).count().max(1) as u64;
                    (u64::from(partition.log_rate()) / units).max(1)
                },
                reads_log: description
                    .links()
                    .any(|link| link.kind() == LINK_LOG && usize::from(link.from()) == row),
                net: net.map(|end| (end, net_name(description, row))),
                job: None,
                process: None,
            });
        }
        let first = description.service_of(row).next().unwrap_or(row);
        if first == row
            && let Some(place) = self.services.get_mut(row)
        {
            let mut app = [0_u8; 32];
            for (slot, byte) in app.iter_mut().zip(partition.app()) {
                *slot = *byte;
            }
            *place = Some(Service {
                app,
                restarts: (partition.restarts() > 0)
                    .then(|| Budget::new(partition.restarts(), WINDOW)),
                generation: 0,
                state: State::Started,
            });
        }
    }

    /// Start every service, in the order of its first row.
    pub(crate) fn start_all(
        &mut self,
        description: &Description<'_>,
        parent: &Job<Kernel>,
        port: &Port<Kernel>,
        log: Handle,
        tpm: Option<&Channel<Kernel>>,
    ) {
        for first in 0..MAX_PARTITIONS {
            if self.services.get(first).is_some_and(Option::is_some)
                && !self.start(description, first, parent, port, log, tpm)
            {
                self.failed(description, first);
            }
        }
    }

    /// A packet of `key`: a unit's end. Stale ones, of a start the service has left behind,
    /// are dropped; a live one ends the whole service and starts it again by its rule.
    pub(crate) fn ended(
        &mut self,
        description: &Description<'_>,
        key: u64,
        parent: &Job<Kernel>,
        port: &Port<Kernel>,
        log: Handle,
        tpm: Option<&Channel<Kernel>>,
    ) {
        let row = (key & 0xFFFF) as usize;
        let generation = ((key >> 16) & 0xFFFF_FFFF) as u32;
        let first = description.service_of(row).next().unwrap_or(row);
        let Some(Some(service)) = self.services.get(first) else {
            return;
        };
        if service.state != State::Started || service.generation != generation {
            return;
        }
        let status = self
            .units
            .get_mut(row)
            .and_then(Option::as_mut)
            .and_then(|unit| {
                unit.process
                    .as_ref()
                    .and_then(|process| process.status().ok())
            });
        let shown_unit = self
            .units
            .get(row)
            .and_then(Option::as_ref)
            .map_or("?", Unit::shown);
        let app = service.shown();
        say(format_args!(
            "service {app}: unit {shown_unit} ended: {status:?}; ending the service"
        ));
        let ended = self.end(description, first);
        if self.again(first, ended, false)
            && !self.start(description, first, parent, port, log, tpm)
        {
            self.failed(description, first);
        }
    }

    /// A start of the service whose first row is `first` failed: what of it did start is
    /// ended, and it is tried again after [`PAUSE`] if a restart is left.
    fn failed(&mut self, description: &Description<'_>, first: usize) {
        if let Some(Some(service)) = self.services.get(first) {
            say(format_args!(
                "service {}: a start of it failed; ending the service",
                service.shown()
            ));
        }
        let ended = self.end(description, first);
        let _ = self.again(first, ended, true);
    }

    /// What follows an end of the service whose first row is `first`, by its rule: whether
    /// to start it now. `ended`: every job of it is empty. `failed`: the end was a start
    /// that failed, and the next waits for [`PAUSE`].
    fn again(&mut self, first: usize, ended: bool, failed: bool) -> bool {
        let Some(Some(service)) = self.services.get_mut(first) else {
            return false;
        };
        let app = text(service.app.split(|&byte| byte == 0).next().unwrap_or(&[]));
        if !ended {
            service.state = State::Down;
            say(format_args!(
                "service {app} stays down: a job of it did not end, and none starts beside it"
            ));
            return false;
        }
        let time = clock();
        let Some(restarts) = service.restarts.as_mut() else {
            service.state = State::Down;
            say(format_args!("service {app} stays down: no restart left"));
            return false;
        };
        if !restarts.start(time) {
            // Without a clock nothing says when the window is over: down for good.
            let (Some(time), Some(at)) = (time, restarts.again()) else {
                service.state = State::Down;
                say(format_args!("service {app} stays down: no restart left"));
                return false;
            };
            service.state = State::Until(at);
            say(format_args!(
                "service {app} is down: no restart left; started again in {} s",
                at.saturating_since(time).as_secs()
            ));
            return false;
        }
        let left = restarts.left();
        if failed {
            // Without a clock there is no pause to wait for either.
            let Some(time) = time else {
                service.state = State::Down;
                say(format_args!(
                    "service {app} stays down: no clock to wait by"
                ));
                return false;
            };
            service.state = State::Paused(time + PAUSE);
            say(format_args!(
                "service {app}: starting it again in {} ms, {left} restarts left",
                PAUSE.as_millis()
            ));
            return false;
        }
        service.generation = service.generation.wrapping_add(1);
        say(format_args!(
            "service {app}: every job of it ended; starting it again, {left} restarts left"
        ));
        true
    }

    /// Start each service again whose time has come, and say when the next one's does: until
    /// then the manager waits. `None`: no service waits for a time.
    pub(crate) fn start_due(
        &mut self,
        description: &Description<'_>,
        parent: &Job<Kernel>,
        port: &Port<Kernel>,
        log: Handle,
        tpm: Option<&Channel<Kernel>>,
    ) -> Option<u64> {
        // With no clock there is no time to wait for, and a wait for one would spin.
        let time = clock()?;
        for first in 0..MAX_PARTITIONS {
            let Some(Some(service)) = self.services.get_mut(first) else {
                continue;
            };
            match service.state {
                State::Until(at) if at <= time => {
                    // It is the first start of a new window, so it is never over the budget.
                    let _ = service
                        .restarts
                        .as_mut()
                        .is_some_and(|restarts| restarts.start(Some(time)));
                    say(format_args!(
                        "service {}: its restarts are its own again; starting it",
                        service.shown()
                    ));
                }
                State::Paused(at) if at <= time => {}
                _ => continue,
            }
            service.state = State::Started;
            service.generation = service.generation.wrapping_add(1);
            if !self.start(description, first, parent, port, log, tpm) {
                self.failed(description, first);
            }
        }
        self.services
            .iter()
            .flatten()
            .filter_map(|service| match service.state {
                State::Until(at) | State::Paused(at) => Some(at.as_nanos()),
                State::Started | State::Down => None,
            })
            .min()
    }

    /// End every job of the service whose first row is `first`, then wait until each is
    /// empty, so that nothing of this start is left when the next one begins (11581 R1).
    /// Whether every one emptied in time.
    fn end(&mut self, description: &Description<'_>, first: usize) -> bool {
        for row in description.service_of(first) {
            if let Some(Some(unit)) = self.units.get(row)
                && let Some(job) = &unit.job
            {
                let _ = job.kill();
            }
        }
        let deadline = now().saturating_add(EMPTY_PATIENCE);
        let mut all = true;
        let mut count = 0_usize;
        for row in description.service_of(first) {
            let Some(Some(unit)) = self.units.get_mut(row) else {
                continue;
            };
            if let Some(job) = unit.job.take() {
                let emptied = job
                    .wait_one(Signals::EMPTY, Deadline::At(deadline))
                    .is_ok_and(|seen| seen.intersects(Signals::EMPTY));
                all &= emptied;
                count += 1;
            }
            // Its handles go here: the job's and the process's, before any start.
            unit.process = None;
        }
        if all {
            say(format_args!(
                "service: {count} jobs killed and empty before any unit starts again"
            ));
        }
        all
    }

    /// Start every unit of the service whose first row is `first`: its channels first,
    /// then each unit with its own. Whether every one of them started: the first that does
    /// not is the last one tried.
    fn start(
        &mut self,
        description: &Description<'_>,
        first: usize,
        parent: &Job<Kernel>,
        port: &Port<Kernel>,
        log: Handle,
        tpm: Option<&Channel<Kernel>>,
    ) -> bool {
        let Some(Some(service)) = self.services.get(first) else {
            return false;
        };
        let generation = service.generation;
        // Each unit's ends, made anew for this start (L.object.394).
        let mut ends: [Ends; MAX_PARTITIONS] =
            [const { [const { None }; MOST_ENDS] }; MAX_PARTITIONS];
        // Each `tpm` link's far end, for the TPM service once its unit's job exists.
        let mut grants: [Option<Pending>; MOST_ENDS] = [const { None }; MOST_ENDS];
        for (index, link) in description.links().enumerate() {
            let (from, to) = (usize::from(link.from()), usize::from(link.to()));
            if !description.service_of(first).any(|row| row == from) {
                continue;
            }
            if link.kind() == LINK_TPM {
                if !pend_tpm(&mut ends, &mut grants, from, index, &link) {
                    return false;
                }
                continue;
            }
            if link.kind() != LINK_CHANNEL {
                continue;
            }
            let Ok((near, far)) = channel::create(Kernel) else {
                say(format_args!("service: no channel for a link"));
                return false;
            };
            let mut name = [0_u8; 32];
            for (slot, byte) in name.iter_mut().zip(link.name()) {
                *slot = *byte;
            }
            place(&mut ends, from, near.into_owned(), name, 0);
            place(&mut ends, to, far.into_owned(), name, 1);
        }
        for row in description.service_of(first) {
            let Some(Some(unit)) = self.units.get_mut(row) else {
                continue;
            };
            let mut unit_ends = ends.get_mut(row).map(core::mem::take).unwrap_or_default();
            // Its network end: a duplicate of the kept one, without DUPLICATE (side 2).
            if let Some((end, name)) = &unit.net
                && let Some(slot) = unit_ends.iter_mut().find(|slot| slot.is_none())
            {
                match end.as_owned().duplicate(Requested::Exactly(UNIT_NET)) {
                    Ok(given) => *slot = Some((given, *name, 2)),
                    Err(_) => {
                        say(format_args!("service: no network end for a unit"));
                        return false;
                    }
                }
            }
            match start_unit(unit, generation, parent, port, log, unit_ends) {
                Ok(()) => say(format_args!(
                    "service unit {} started (start {generation}), its images' digests checked",
                    unit.shown()
                )),
                Err(why) => {
                    say(format_args!(
                        "service unit {} not started: {why}",
                        unit.shown()
                    ));
                    return false;
                }
            }
        }
        for pending in grants.into_iter().flatten() {
            let job = self
                .units
                .get(pending.row)
                .and_then(Option::as_ref)
                .and_then(|unit| unit.job.as_ref());
            grant_tpm(tpm, job, pending);
        }
        true
    }
}

/// A `tpm` link's far end, waiting for its unit's job: the row, the link's index, the
/// slot, the end.
struct Pending {
    row: usize,
    link: u16,
    slot: u8,
    end: OwnedHandle<Kernel>,
}

/// A `tpm` link of `from`'s (TPM-SEALED-KEYS.md §4, L.object.382): a channel made for
/// this start, its near end among the unit's (named as the link is, side 0), its far end
/// kept for the TPM service. Whether there was a channel for it.
fn pend_tpm(
    ends: &mut [Ends; MAX_PARTITIONS],
    grants: &mut [Option<Pending>; MOST_ENDS],
    from: usize,
    index: usize,
    link: &ferrix_partition_desc::Link<'_>,
) -> bool {
    let (Some(slot), Ok(index)) = (link.tpm_slot(), u16::try_from(index)) else {
        return true;
    };
    let Some(free) = grants.iter_mut().find(|free| free.is_none()) else {
        say(format_args!(
            "service: more than {MOST_ENDS} TPM links: one left out"
        ));
        return true;
    };
    let Ok((near, far)) = channel::create(Kernel) else {
        say(format_args!("service: no channel for a TPM link"));
        return false;
    };
    let mut name = [0_u8; 32];
    for (at, byte) in name.iter_mut().zip(link.name()) {
        *at = *byte;
    }
    place(ends, from, near.into_owned(), name, 0);
    *free = Some(Pending {
        row: from,
        link: index,
        slot,
        end: far.into_owned(),
    });
    true
}

/// Give the TPM service a `tpm` link's far end with its grant: the link, its slot, its
/// one mode, and the id of the job of the unit that holds the near end, whose messages
/// alone the service answers on it (K6; L.object.382, 383). The service takes grants from
/// this job alone. With no TPM row started, or no job for the unit, the end is closed
/// and the unit finds its link's peer gone.
fn grant_tpm(tpm: Option<&Channel<Kernel>>, job: Option<&Job<Kernel>>, pending: Pending) {
    let (Some(tpm), Some(job)) = (tpm, job) else {
        say(format_args!(
            "service: link {}'s TPM end closed: no TPM service, or no job for its unit",
            pending.link
        ));
        return;
    };
    let Ok(id) = job.as_owned().object_id() else {
        say(format_args!(
            "service: link {}: its unit's job has no id",
            pending.link
        ));
        return;
    };
    let grant = Grant {
        link: pending.link,
        slot: pending.slot,
        mode: MODE_SEAL_AND_UNSEAL,
        job: id,
    };
    if tpm.write_with(&grant.encode(), [pending.end]).is_err() {
        say(format_args!(
            "service: link {}'s grant could not reach the TPM service",
            pending.link
        ));
    }
}

/// Put an end in `row`'s list, or close it if the list is full.
fn place(
    ends: &mut [Ends; MAX_PARTITIONS],
    row: usize,
    end: OwnedHandle<Kernel>,
    name: [u8; 32],
    side: u8,
) {
    if let Some(slot) = ends
        .get_mut(row)
        .and_then(|list| list.iter_mut().find(|slot| slot.is_none()))
    {
        *slot = Some((end, name, side));
    } else {
        say(format_args!(
            "service: a unit with more than {MOST_ENDS} links: one left out"
        ));
    }
}

/// A channel end for a unit: the end, its link's name, and 0 for the link's `from` side
/// or 1 for its `to`.
type End = (OwnedHandle<Kernel>, [u8; 32], u8);
/// A unit's ends for one start.
type Ends = [Option<End>; MOST_ENDS];

/// The monotonic clock, in nanoseconds; 0 if it cannot be read.
fn now() -> u64 {
    clock().map_or(0, Instant::as_nanos)
}

/// The monotonic clock, if it can be read.
pub(crate) fn clock() -> Option<Instant> {
    ferrix_rt::native::lift_calls::clock_read(Kernel, 0)
        .ok()
        .map(Instant::from_nanos)
}

/// Start one unit: a measured job of its own with its row's limit, its image's digest and
/// its handed images' compared with the row's, the process's record exactly its image,
/// and the SERVICE row of handles.
fn start_unit(
    unit: &mut Unit,
    generation: u32,
    parent: &Job<Kernel>,
    port: &Port<Kernel>,
    log: Handle,
    ends: Ends,
) -> Result<(), &'static str> {
    let mut digest = [0_u8; 32];
    unit.image
        .digest(&mut digest)
        .map_err(|_| "its image has no digest: it is not sealed")?;
    if digest != unit.digest {
        return Err("its image's digest is not the description's");
    }
    for (vmo, wanted, flags) in unit.handed.iter().flatten() {
        vmo.digest(&mut digest)
            .map_err(|_| "a handed image has no digest: it is not sealed")?;
        // A public file is named without a digest, and none is compared (11632 T5).
        if *flags != HANDED_PUBLIC && digest != *wanted {
            return Err("a handed image's digest is not the description's");
        }
    }
    let job = parent
        .create_measured_child()
        .map_err(|_| "no job for it")?;
    job.set_limit(Resource::Memory, unit.limit)
        .map_err(|_| "its job's limit could not be set")?;
    // Before the unit runs: its tree's rate on the debug log, which no process of it can
    // raise (NS-12, L.object.401).
    job.set_debug_rate(unit.log_rate)
        .map_err(|_| "its job's debug-log rate could not be set")?;
    let name = unit.shown();
    let built = build(&job, &unit.image, name, ferrix_rt::ELF_MACHINE)
        .map_err(|_| "it could not be built")?;
    built
        .process()
        .notify_on_exit(port, key_of(unit.row, generation))
        .map_err(|_| "its end could not be watched")?;
    let mut record = [[0_u8; 32]; 2];
    let count = built
        .process()
        .images(&mut record)
        .map_err(|_| "its record could not be read")?;
    if count.count != 1 || count.unmeasured || record[0] != unit.digest {
        return Err("its record is not exactly its image");
    }
    let mut handles: [Option<OwnedHandle<Kernel>>; MOST_HANDLES] = [const { None }; MOST_HANDLES];
    let mut next = 0_usize;
    give(
        &mut handles,
        &mut next,
        job.as_owned()
            .duplicate(Requested::Exactly(UNIT_JOB))
            .map_err(|_| "no job handle for it")?,
    );
    let line = core::mem::ManuallyDrop::new(OwnedHandle::from_raw(Kernel, log));
    give(
        &mut handles,
        &mut next,
        line.duplicate(Requested::Exactly(if unit.reads_log {
            UNIT_LOG_READER
        } else {
            UNIT_LOG
        }))
        .map_err(|_| "no debug log for it")?,
    );
    let mut handed = 0_u8;
    for (vmo, _, flags) in unit.handed.iter().flatten() {
        let rights = if *flags == 0 { UNIT_IMAGE } else { UNIT_DATA };
        give(
            &mut handles,
            &mut next,
            vmo.as_owned()
                .duplicate(Requested::Exactly(rights))
                .map_err(|_| "no handed image for it")?,
        );
        handed += 1;
    }
    let mut message = [0_u8; MESSAGE];
    let mut count_ends = 0_u8;
    let mut at = HEAD;
    for (end, name, side) in ends.into_iter().flatten() {
        if let Some(slot) = message.get_mut(at..at + 32) {
            slot.copy_from_slice(&name);
        }
        if let Some(byte) = message.get_mut(at + 32) {
            *byte = side;
        }
        at += END;
        give(&mut handles, &mut next, end);
        count_ends += 1;
    }
    head(&mut message, generation, handed, count_ends);
    let (near, far) = channel::create(Kernel).map_err(|_| "no channel for it")?;
    near.write_slots(message.get(..at).unwrap_or(&[]), &mut handles)
        .map_err(|_| "its start could not be written")?;
    let process = built
        .run(far.into_owned())
        .map_err(|_| "it could not be started")?;
    unit.job = Some(job);
    unit.process = Some(process);
    Ok(())
}

/// Put `handle` in the next free slot of `handles`; past the last, it is closed.
fn give(
    handles: &mut [Option<OwnedHandle<Kernel>>; MOST_HANDLES],
    next: &mut usize,
    handle: OwnedHandle<Kernel>,
) {
    if let Some(slot) = handles.get_mut(*next) {
        *slot = Some(handle);
        *next += 1;
    }
}

/// Write a start message's head into `message`: [`START`], the generation, the counts.
fn head(message: &mut [u8; MESSAGE], generation: u32, handed: u8, ends: u8) {
    let mut bytes = [0_u8; HEAD];
    for (slot, byte) in bytes.iter_mut().zip(
        START
            .iter()
            .chain(&generation.to_le_bytes())
            .chain(&[handed, ends]),
    ) {
        *slot = *byte;
    }
    if let Some(place) = message.get_mut(..HEAD) {
        place.copy_from_slice(&bytes);
    }
}

/// The name of row `row`'s `net` link, for its start message.
fn net_name(description: &Description<'_>, row: usize) -> [u8; 32] {
    let mut name = [0_u8; 32];
    if let Some(link) = description
        .links()
        .find(|link| link.kind() == LINK_NET && usize::from(link.from()) == row)
    {
        for (slot, byte) in name.iter_mut().zip(link.name()) {
            *slot = *byte;
        }
    }
    name
}
