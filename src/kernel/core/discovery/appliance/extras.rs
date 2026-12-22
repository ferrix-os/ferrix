//! What the UEFI appliance runs beside the web (`docs/ORACLE.md`): one data volume behind a
//! trusted driver, one application over it, and a counter. Each is there only if the
//! archive names it, and none on a BIOS boot.
use alloc::sync::Arc;

use super::{Service, send};
use crate::device::{self, Location};
use crate::mm;
use crate::object::channel::Endpoint;
use crate::object::process::Host;
use crate::object::quota::Resource;
use crate::object::{Object, job};
use ferrix_native_abi::rights::Rights;

/// The volume's block, which the driver reads and the kernel does not.
const VOLUME: &[u8] = b"starling-block-v1";
/// Its length.
const VOLUME_BYTES: usize = 72;
const DRIVER: &[u8] = b"starling-blk";
const APPLICATION: &[u8] = b"native-app";
const COUNTER: &[u8] = b"starling-counter";
/// Present, the application has the threaded limits.
const THREADED: &[u8] = b"starling-runtime";

/// A job's limits: memory in MiB, objects, tasks, and milliseconds in each 100.
struct Limits(u64, u64, u64, u64);
const SMALL: Limits = Limits(4, 32, 2, 10);
const DISK: Limits = Limits(4, 32, 2, 80);
const LARGE: Limits = Limits(256, 2048, 96, 80);

/// What the holder of an end of one of these channels may do with it.
fn channel_rights() -> Rights {
    Rights::READ | Rights::WRITE | Rights::WAIT
}

/// Whether the archive has a file of this name.
fn named(name: &[u8]) -> bool {
    mm::with_initrd(|archive| ferrix_cpio::file_named(archive, name).is_some()).unwrap_or(false)
}

/// One process in a job of its own, killed as this goes.
struct Confined {
    service: Service,
    owner: Arc<job::Job>,
}

impl Confined {
    fn start(name: &[u8], boot: Arc<Endpoint>, limits: &Limits) -> Result<Self, &'static str> {
        let owner = job::root().new_child_as(true, true).map_err(|_| "job")?;
        let Limits(memory, objects, tasks, busy) = *limits;
        if !owner.set_limit(Resource::Memory, memory << 20)
            || !owner.set_limit(Resource::Objects, objects)
            || !owner.set_limit(Resource::Tasks, tasks)
            || !owner.set_bandwidth(busy * 1_000_000, 100_000_000)
        {
            return Err("limits");
        }
        let service = Service::start_in(name, boot, Arc::clone(&owner))?;
        Ok(Self { service, owner })
    }

    fn kill(&self) {
        self.service.process.kill(job::KILLED_STATUS);
    }

    fn dead(&self) -> bool {
        self.service.process.core().is_terminated()
    }

    /// Dead, and every handle it had closed: what it talked to has been told.
    fn gone(&self) -> bool {
        self.dead() && self.service.process.core().exit().is_closed()
    }
}

impl Drop for Confined {
    fn drop(&mut self) {
        self.kill();
    }
}

/// Bus mastering for the disk function, off as this goes: whatever the driver left
/// running reaches no memory after it.
struct Mastering(&'static Arc<device::DeviceNode>);

impl Mastering {
    fn off(&self) {
        if self.0.disable_dma().is_err() {
            crate::println!("  disk     would not be turned off, guest halted");
            crate::arch::halt();
        }
    }
}

impl Drop for Mastering {
    fn drop(&mut self) {
        self.off();
    }
}

/// The node `arch::bios::web_disk` published: 00:04.0, with no configuration window.
fn is_disk(node: &device::DeviceNode) -> bool {
    matches!(node.location(), Location::Pci(a) if a.requester_id() == 0x20 && a.segment() == 0)
        && node.pci_function().is_some_and(|p| {
            p.vendor == 0x1af4
                && matches!(p.device, 0x1004 | 0x1048)
                && p.virtio.is_some()
                && p.config_phys.is_none()
        })
}

/// The volume's driver, and the function it drives. The driver goes first.
struct Volume {
    driver: Confined,
    control: Arc<Endpoint>,
    function: Mastering,
}

impl Volume {
    fn open() -> Result<Self, &'static str> {
        let mut start = [0; 8 + VOLUME_BYTES];
        let (tag, block) = start.split_at_mut(8);
        tag.copy_from_slice(b"FX-BLK01");
        mm::with_initrd(|archive| {
            let file = ferrix_cpio::file_named(archive, VOLUME)?;
            (file.len() == VOLUME_BYTES).then(|| block.copy_from_slice(file))
        })
        .flatten()
        .ok_or("not a volume's block")?;
        let node = device::devices()
            .iter()
            .find(|node| is_disk(node))
            .ok_or("no eligible VirtIO SCSI function")?;
        node.verify_config().map_err(|_| "PCI verification")?;
        let function = Mastering(node);
        node.bind_domain(crate::discovery::devmgr::unisolated_allowed())
            .map_err(|_| "DMA domain")?;
        let (control, boot) = Endpoint::pair().map_err(|_| "channel")?;
        send(
            &control,
            &start,
            Object::Device(Arc::clone(node)),
            Rights::MANAGE,
        )?;
        Ok(Self {
            driver: Confined::start(DRIVER, boot, &DISK)?,
            control,
            function,
        })
    }

    /// Give `client` a session: the driver takes it once the one before has closed.
    fn attach(&self, client: &Endpoint) -> Result<(), &'static str> {
        let (ours, theirs) = Endpoint::pair().map_err(|_| "session")?;
        send(
            &self.control,
            b"FX-DB002",
            Object::Channel(ours),
            channel_rights(),
        )?;
        send(
            client,
            b"FX-DB002",
            Object::Channel(theirs),
            channel_rights(),
        )
    }

    /// Kill the driver and turn the function off now. A call the driver was in may still
    /// turn it on, so it goes off again as this is dropped, once the driver has gone.
    fn stop(&self) {
        self.driver.kill();
        self.function.off();
    }

    /// Whether an application may be started over it.
    fn serves(&self) -> bool {
        !self.driver.dead()
    }

    /// Whether it can serve no more.
    fn failed(&self) -> bool {
        self.driver.dead() || self.function.0.verify_config().is_err()
    }
}

impl Drop for Volume {
    fn drop(&mut self) {
        self.stop();
        // A second for the driver to leave the call it may be in, before the last "off".
        for _ in 0..100 {
            if self.driver.gone() {
                return;
            }
            crate::sched::sleep_for(10_000_000);
        }
        crate::println!("  disk     its driver has not ended");
    }
}

/// Bytes the sample gains: a tag, and six words for each of the three.
const SAMPLE_BYTES: usize = 8 + 3 * 6 * 8;

/// The three, and what the sample says of each: the application, the counter, the disk.
#[derive(Default)]
pub(super) struct Extras {
    /// Whether the archive names any of them.
    present: bool,
    volume_named: bool,
    volume: Option<Volume>,
    application: Option<Confined>,
    counter: Option<Confined>,
    /// The web that has channels to them, by how many had started: a new web is owed new
    /// ones, however soon it came.
    attached: Option<u64>,
    counts: [Counts; 3],
}

/// What is kept of one of the three beside its process: pages now, most pages since it was
/// last started, and how often it was started.
#[derive(Default, Clone, Copy)]
struct Counts {
    pages: u64,
    peak: u64,
    starts: u64,
}

impl Counts {
    fn started(&mut self, started: bool) {
        self.starts = self.starts.saturating_add(u64::from(started));
        self.peak = 0;
    }
}

impl Extras {
    /// Start what the archive names for the web at the other end of `status`. One that
    /// will not start is said and left out: the web runs without it.
    pub(super) fn open(status: &Endpoint) -> Self {
        let mut extras = Self::default();
        if !crate::arch::bios::oracle() {
            return extras;
        }
        extras.volume_named = named(VOLUME);
        extras.present = extras.volume_named || named(APPLICATION) || named(COUNTER);
        if extras.volume_named {
            extras.volume = Volume::open()
                .inspect_err(|reason| crate::println!("  disk     offline: {reason}"))
                .ok();
            let [_, _, disk] = &mut extras.counts;
            disk.started(extras.volume.is_some());
        }
        extras.attached = Some(1);
        extras.attach(status);
        extras
    }

    /// Start the counter and the application, and give the web a channel to each.
    fn attach(&mut self, status: &Endpoint) {
        let say = |what: &str, reason: &str| {
            crate::println!("  native   no {what}: {reason}");
        };
        if named(COUNTER) {
            self.counter = Self::start(status, COUNTER, b"FX-APP01", &SMALL, None)
                .inspect_err(|reason| say("counter", reason))
                .ok();
            let [_, counts, _] = &mut self.counts;
            counts.started(self.counter.is_some());
        }
        // An application whose volume is not there would run on nothing.
        if named(APPLICATION)
            && (!self.volume_named || self.volume.as_ref().is_some_and(Volume::serves))
        {
            let limits = if named(THREADED) { &LARGE } else { &SMALL };
            let volume = self.volume.as_ref();
            self.application = Self::start(status, APPLICATION, b"FX-CHAT1", limits, volume)
                .inspect_err(|reason| say("application", reason))
                .ok();
            let [counts, _, _] = &mut self.counts;
            counts.started(self.application.is_some());
        }
    }

    fn start(
        status: &Endpoint,
        name: &[u8],
        tag: &[u8; 8],
        limits: &Limits,
        volume: Option<&Volume>,
    ) -> Result<Confined, &'static str> {
        let (client, boot) = Endpoint::pair().map_err(|_| "channel")?;
        if let Some(volume) = volume {
            volume.attach(&client)?;
        }
        let confined = Confined::start(name, boot, limits)?;
        send(status, tag, Object::Channel(client), channel_rights())?;
        crate::println!(
            "  native   {} started: {} MiB, {} tasks, {} ms in 100",
            core::str::from_utf8(name).unwrap_or_default(),
            limits.0,
            limits.2,
            limits.3
        );
        Ok(confined)
    }

    /// Look after them: ten times a second, `web` being the one now
    /// running, by how many had started, and `status` its channel.
    pub(super) fn poll(&mut self, status: &Endpoint, web: Option<u64>) {
        if !self.present {
            return;
        }
        if let Some(volume) = self.volume.as_ref().filter(|volume| volume.failed()) {
            volume.stop();
            if let Some(application) = &self.application {
                application.kill();
            }
        }
        // Its driver is not started again: what it had not made durable is unknown.
        if let Some(gone) = self.volume.take_if(|volume| volume.driver.gone()) {
            let status = gone.driver.service.process.core().exit_status();
            crate::println!("  disk     stopped {status:?}");
        }
        if self.attached != web {
            for service in [&self.application, &self.counter].into_iter().flatten() {
                service.kill();
            }
        }
        for (what, slot) in [
            ("application", &mut self.application),
            ("counter", &mut self.counter),
        ] {
            if let Some(gone) = slot.take_if(|service| service.gone()) {
                let status = gone.service.process.core().exit_status();
                crate::println!("  native   {what} stopped {status:?}");
            }
        }
        if web.is_some()
            && self.attached != web
            && self.application.is_none()
            && self.counter.is_none()
        {
            self.attached = web;
            self.attach(status);
        }
    }

    fn rows(&self) -> [Option<&Confined>; 3] {
        [
            self.application.as_ref(),
            self.counter.as_ref(),
            self.volume.as_ref().map(|volume| &volume.driver),
        ]
    }

    /// Read what each holds now.
    pub(super) fn measure(&mut self) {
        let pages = self.rows().map(|row| {
            row.map_or(0, |confined| {
                let process = confined.service.process.core();
                process.own_space().resident().total()
            })
        });
        for (counts, now) in self.counts.iter_mut().zip(pages) {
            counts.pages = now;
            counts.peak = counts.peak.max(now);
        }
    }

    /// What [`Extras::sample`] adds.
    pub(super) fn sample_bytes(&self) -> usize {
        if self.present { SAMPLE_BYTES } else { 0 }
    }

    /// Add to a sample with room for [`Extras::sample_bytes`]: for each, whether it runs,
    /// its age, processor time, pages, most pages, and how often it was started again.
    pub(super) fn sample(&self, now: u64, sample: &mut alloc::vec::Vec<u8>) {
        if !self.present {
            return;
        }
        // NOALLOC: within the caller's reservation, SAMPLE_BYTES more than its own.
        sample.extend_from_slice(b"FX-SVC01");
        for (row, counts) in self.rows().into_iter().zip(self.counts) {
            let (age, busy) = row.map_or((0, 0), |confined| {
                let (user, system) = confined.owner.cpu_times();
                let age = now.saturating_sub(confined.service.at) / 1_000_000;
                (age, user.saturating_add(system))
            });
            let again = counts.starts.saturating_sub(1);
            let alive = u64::from(row.is_some());
            for word in [alive, age, busy, counts.pages, counts.peak, again] {
                // NOALLOC: within the caller's reservation, as above.
                sample.extend_from_slice(&word.to_le_bytes());
            }
        }
    }
}
