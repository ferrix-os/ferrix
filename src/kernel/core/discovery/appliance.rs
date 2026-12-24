//! Native first processes, with no filesystem or Linux personality.
//! No driver restart. The only device handle goes to the trusted NIC driver.
use alloc::sync::Arc;
use core::sync::atomic::{AtomicBool, Ordering};

use crate::device::{self, Location};
use crate::object::port::{Observer, Port};
use crate::object::{
    Object,
    bare::Bare,
    channel::{Endpoint, Sender},
    job,
    process::Host,
};
use crate::user::space::AddressSpace;
use crate::{fallible, mm, sched};
use ferrix_bootinfo::BootView;
use ferrix_native_abi::rights::Rights;
use ferrix_native_abi::signals::Signals;

mod extras;
use extras::Extras;

fn send(to: &Endpoint, data: &[u8], object: Object, rights: Rights) -> Result<(), &'static str> {
    let bytes = fallible::try_to_vec(data).map_err(|_| "boot data")?;
    let mut handles = fallible::try_with_capacity(1).map_err(|_| "boot handle")?;
    fallible::push_within(&mut handles, (object, rights)).map_err(|_| "handle limit")?;
    to.write(Sender::KERNEL, bytes, 1, || Ok::<_, ()>(handles))
        .map_err(|_| "send handle")
}

fn load(
    name: &[u8],
    boot: Arc<Endpoint>,
    owner: Arc<job::Job>,
) -> Result<(Arc<Bare>, crate::syscall::native::EntryPoint, u64), &'static str> {
    let space = AddressSpace::new().map_err(|_| "process memory")?;
    let at = mm::with_initrd(|archive| {
        let file = ferrix_cpio::file_named(archive, name).ok_or("missing native ELF")?;
        super::first_image::load(&space, file).map_err(|_| "invalid native ELF")
    })
    .ok_or("archive unavailable")??;
    let bare = Bare::new(space, owner, None).map_err(|_| "process quota")?;
    let h = bare
        .core()
        .with_handles(|t| {
            // FALLIBLE: handle insertion reports failure to the boot caller.
            t.insert(
                Object::Channel(boot),
                Rights::READ | Rights::WRITE | Rights::WAIT,
            )
        })
        .map_err(|_| "bootstrap")?;
    Ok((bare, at, u64::from(h.0)))
}

struct Service {
    process: Arc<Bare>,
    thread: Arc<crate::object::bare::ThreadRef>,
    at: u64,
}

impl Service {
    // Exit notifications are one-shot and arrive after handle disposal.
    // If reservation fails the periodic safety check still covers death.
    fn watch(&self, events: Option<&Arc<Port>>) {
        if let Some(port) = events
            && let Ok(observer) = Observer::new(port, 0, Signals::TERMINATED)
        {
            let _ = self.process.core().exit().observe(observer);
        }
    }

    fn start(name: &[u8], boot: Arc<Endpoint>) -> Result<Self, &'static str> {
        Self::start_in(name, boot, Arc::clone(job::root()))
    }
    fn start_in(
        name: &[u8],
        boot: Arc<Endpoint>,
        owner: Arc<job::Job>,
    ) -> Result<Self, &'static str> {
        let saved = sched::running_group();
        let target = owner.quota_index();
        if saved != target {
            sched::set_current_group(target);
        }
        let loaded = if sched::running_group() == target {
            load(name, boot, owner)
        } else {
            Err("charge group")
        };
        if saved != target {
            sched::set_current_group(saved);
        }
        let (process, entry, handle) = loaded?;
        let at = crate::timer::now_nanos();
        let thread = process.start_tracked(entry.entry, entry.stack, handle)?;
        Ok(Self {
            process,
            thread,
            at,
        })
    }
}

// Only the kernel retains the control endpoints. Each new incarnation gets
// a fresh packet pipe, signer pipe, status pipe and network random seed.
fn start_web(net: &Endpoint, signer: &Endpoint) -> Result<(Service, Arc<Endpoint>), &'static str> {
    let (sign, keys) = Endpoint::pair().map_err(|_| "signing channel")?;
    let (a, b) = Endpoint::pair().map_err(|_| "packet channel")?;
    let (status, report) = Endpoint::pair().map_err(|_| "report channel")?;
    let mut seed = [0u8; 8];
    crate::random::fill(&mut seed);
    let io = Rights::WRITE | Rights::READ | Rights::WAIT;
    send(
        &a,
        &seed,
        Object::Channel(report),
        Rights::WRITE | Rights::READ | Rights::WAIT,
    )?;
    send(&a, b"FX-KEYS1", Object::Channel(sign), io)?;

    send(signer, b"FX-PEER1", Object::Channel(keys), io)?;
    send(net, b"FX-PEER1", Object::Channel(a), io)?;
    Ok((Service::start(b"web", b)?, status))
}

// A generation owns both pipes. No retained reader can replay a rejected
// head. The existing per-web status FIFO orders replacement handles.
#[derive(Default)]
struct Logger {
    active: Option<(Service, Arc<Endpoint>)>,
    identity: Option<Service>,
    owner: Option<Arc<job::Job>>,
    next_identity: u64,
    retry: u64,
    attempts: [Option<u64>; 3],
    starts: u64,
    peak: u64,
    resets: u64,
    serial_drops: u64,
    next_interest: u64,
    next_counts: u64,
    live_attached: bool,
    next_live: u64,
}
impl Logger {
    fn identity(control: &Endpoint, owner: &Arc<job::Job>) -> Option<Service> {
        // Only the isolated identity process receives the boot sector.
        // No endpoint can be transferred by either application process.
        if let Some(seed) = mm::with_initrd(|archive| {
            let data = ferrix_cpio::file_named(archive, b"lode-id")?;
            if data.len() != 512 || !data.starts_with(b"FXLODE01") {
                return None;
            }
            fallible::try_to_vec(data.get(8..72)?).ok()
        })
        .flatten()
            && let Ok((client, server)) = Endpoint::pair()
            && client
                .write(Sender::KERNEL, seed, 0, || {
                    Ok::<_, ()>(alloc::vec::Vec::new())
                })
                .is_ok()
            && let Ok(identity) = Service::start_in(b"fg-identity", server, Arc::clone(owner))
            && send(
                control,
                b"FX-AUTH1",
                Object::Channel(client),
                Rights::READ | Rights::WRITE | Rights::WAIT,
            )
            .is_ok()
        {
            return Some(identity);
        }
        None
    }
    fn launch(&mut self, status: &Endpoint) -> Result<(Service, Arc<Endpoint>), &'static str> {
        use crate::object::quota::Resource;
        let owner = job::root().new_child_as(false, true).map_err(|_| "job")?;
        if !owner.set_limit(Resource::Memory, 16 * 1024 * 1024)
            || !owner.set_limit(Resource::Objects, 32)
            || !owner.set_limit(Resource::Tasks, 2)
            || !owner.set_bandwidth(10_000_000, 100_000_000)
        {
            return Err("limits");
        }
        let (control, boot) = Endpoint::pair().map_err(|_| "control")?;
        let (reader, writer) = Endpoint::pair().map_err(|_| "data")?;
        send(
            &control,
            b"FX-LODE1",
            Object::Channel(reader),
            Rights::READ | Rights::WAIT,
        )?;
        let service = Service::start_in(b"fg-lode", boot, Arc::clone(&owner))?;
        if let Err(e) = send(status, b"FX-LODE1", Object::Channel(writer), Rights::WRITE) {
            service.process.kill(job::KILLED_STATUS);
            return Err(e);
        }
        self.owner = Some(owner);
        self.next_identity = 0;
        Ok((service, control))
    }
    fn retire(&mut self, now: u64) {
        if let Some((s, _)) = self.active.take() {
            s.process.kill(job::KILLED_STATUS);
            if let Some(identity) = self.identity.take() {
                identity.process.kill(job::KILLED_STATUS);
            }
            self.owner = None;
            self.live_attached = false;
            self.resets = self.resets.saturating_add(1);
            self.retry = now.saturating_add(5_000_000_000);
            crate::println!("  lode     channel retired, queued logs may be lost");
        }
    }
    fn report_pin(public: &str) {
        if !public.is_empty() {
            crate::println!("  lode-pin {public}");
        }
    }

    /// Say what the receiver counts of itself: a tag and ten words, of which these three.
    fn report_counts(counts: &[u8]) {
        let word = |at: usize| {
            let bytes = counts.get(at..at + 8).and_then(|b| b.try_into().ok());
            bytes.map_or(0, u64::from_le_bytes)
        };
        let (received, dropped, clipped) = (word(8), word(40), word(80));
        crate::println!("  lode-stats received={received} dropped={dropped} clipped={clipped}");
    }

    fn drain(&mut self, now: u64, status: &Endpoint) {
        use crate::object::channel::ReadError;
        let Some((_, control)) = &self.active else {
            return;
        };
        let mut pressure = false;
        for _ in 0..2 {
            match control.read(1024, 0, false) {
                Ok(msg) if msg.bytes.as_slice() == b"FX-WARN1" => pressure = true,
                Ok(msg)
                    if msg.bytes.len() == 88
                        && msg.bytes.starts_with(b"FX-STAT1")
                        && crate::arch::bios::oracle() =>
                {
                    if now >= self.next_counts {
                        self.next_counts = now.saturating_add(900_000_000);
                        Self::report_counts(&msg.bytes);
                    }
                }
                // Only the current logger can request this pipe. Neither
                // endpoint gets TRANSFER. No destination or private key in ring 0.
                Ok(ref msg)
                    if msg.bytes.starts_with(b"FX-LIVE1")
                        && let Some(hex) = msg.bytes.get(8..)
                        && (hex.is_empty() || (320..=900).contains(&hex.len()))
                        && hex.len() % 2 == 0
                        && hex.iter().all(u8::is_ascii_hexdigit) =>
                {
                    if self.live_attached || now < self.next_live {
                        continue;
                    }
                    self.next_live = now.saturating_add(1_000_000_000);
                    let io = Rights::READ | Rights::WRITE | Rights::WAIT;
                    if let Ok((a, b)) = Endpoint::pair()
                            // Deliver to the logger last. Until then it
                            // retries on a bounded timer, even on a partial handoff.
                            && send(status, b"FX-LIVE1", Object::Channel(b), io).is_ok()
                            && send(control, b"FX-LIVE1", Object::Channel(a), io).is_ok()
                            && let Ok(public) = core::str::from_utf8(hex)
                    {
                        self.live_attached = true;
                        Self::report_pin(public);
                    }
                }
                Ok(msg)
                    if msg.bytes.starts_with(b"{")
                        && msg.bytes.ends_with(b"}")
                        && msg.bytes.iter().all(|b| (32..127).contains(b)) =>
                {
                    if !crate::console::try_lode_record(&msg.bytes) {
                        pressure = true;
                        self.serial_drops = self.serial_drops.saturating_add(1);
                    }
                }
                Err(ReadError::Empty) => break,
                _ => {
                    self.retire(now);
                    break;
                }
            }
        }
        // Only a fixed warning lease, no handles or caller-supplied
        // deadline. The status FIFO orders it before a replacement.
        if pressure && self.active.is_some() && now >= self.next_interest {
            self.next_interest = now.saturating_add(1_000_000_000);
            if let Ok(end) = u32::try_from(now / 1_000_000_000 + 2)
                && let Some(base) = end.checked_mul(8)
                && let Ok(mut msg) = fallible::try_with_capacity(8)
            {
                // NOALLOC: four of the eight bytes reserved above.
                msg.extend_from_slice(b"INT\x01");
                // NOALLOC: the remaining four bytes of the reservation.
                msg.extend_from_slice(&(base | 4).to_le_bytes());
                let _ = status.write(Sender::KERNEL, msg, 0, || {
                    Ok::<_, ()>(alloc::vec::Vec::new())
                });
            }
        }
    }
    fn poll(&mut self, now: u64, status: &Endpoint, events: Option<&Arc<Port>>, maintenance: bool) {
        if let Some((s, control)) = &self.active {
            if s.process.core().is_terminated() {
                self.retire(now);
                return;
            }
            if maintenance
                && now >= self.next_identity
                && self
                    .identity
                    .as_ref()
                    .is_none_or(|i| i.process.core().is_terminated())
                && let Some(owner) = &self.owner
            {
                self.next_identity = now.saturating_add(30_000_000_000);
                self.identity = Self::identity(control, owner);
            }
            if !maintenance || !control.readable_or_closed() {
                return;
            }
            self.drain(now, status);
            return;
        }
        if now < self.retry || status.peer_closed() {
            return;
        }
        if let Some(first) = self.attempts[0]
            && now.saturating_sub(first) < 60_000_000_000
        {
            self.retry = first.saturating_add(60_000_000_000);
            crate::println!("  lode     restart cooldown");
            return;
        }
        self.attempts.rotate_left(1);
        self.attempts[2] = Some(now);
        match self.launch(status) {
            Ok(pair) => {
                self.starts = self.starts.saturating_add(1);
                self.peak = 0;
                pair.0.watch(events);
                self.active = Some(pair);
            }
            Err(reason) => {
                self.retry = now.saturating_add(5_000_000_000);
                crate::println!("  lode     unavailable: {reason}");
            }
        }
    }
}
// The wire layout has six counters, one per quota, one frame counter,
// four five-word service records and two logger counters.
const SAMPLE_WORDS: usize = 6 + crate::object::quota::Resource::ALL.len() + 1 + 4 * 5 + 2;
const SAMPLE_BYTES: usize = SAMPLE_WORDS * 8;
const _: () = assert!(SAMPLE_BYTES == 272, "BIOS sample wire size changed");

type Started = (
    &'static Arc<device::DeviceNode>,
    Arc<Endpoint>,
    Arc<Endpoint>,
    [Service; 3],
    Arc<Endpoint>,
);

/// Bind `node`'s domain, and have it held back or admitted as `devmgr`'s bind
/// would (`DeviceNode::ask_canary`).
fn bind(node: &device::DeviceNode) -> Result<(), &'static str> {
    let unisolated = super::devmgr::unisolated_allowed();
    node.bind_domain(unisolated).map_err(|_| "DMA domain")?;
    node.ask_canary(unisolated);
    Ok(())
}

/// Whether the web server's frames may go through `node`: the admitted virtio
/// card or, on a RISC-V board, the tree's MAC.
fn eligible(node: &device::DeviceNode) -> bool {
    #[cfg(all(
        target_arch = "riscv64",
        ferrix_level = "none",
        ferrix_personality = "none",
        ferrix_fs = "none"
    ))]
    if crate::arch::bios::tree_nic::is(node) {
        return true;
    }
    matches!(node.location(), Location::Pci(a) if a.requester_id()==0x18 && a.segment()==0)
        && node.pci_function().is_some_and(|p| {
            p.vendor == 0x1af4
                && matches!(p.device, 0x1000 | 0x1041)
                && p.virtio.is_some()
                && p.config_phys.is_none()
        })
}

/// Have the network driver's turns come soon. On one processor it copies a
/// frame in far less than a slice, and what it sends should not wait for the
/// rest of the web server's.
fn hasten(driver: &Service) {
    if crate::arch::bios::HASTEN_DRIVER
        && let Some(task) = driver.thread.task()
    {
        sched::set_request(&task, sched::MIN_SLICE_NS);
    }
}

fn start_services(view: &BootView<'_>) -> Result<Started, &'static str> {
    let nic = device::devices()
        .iter()
        .find(|node| eligible(node))
        .ok_or("no eligible NIC")?;
    nic.verify_config().map_err(|_| "PCI verification")?;
    bind(nic)?;
    let _ = mm::keep_initrd(view)
        .map_err(|_| "archive map")?
        .ok_or("no archive")?;
    if !crate::random::ready_for_signing() {
        return Err("TLS needs a seeded generator");
    }
    let (key_control, keys) = Endpoint::pair().map_err(|_| "signer control")?;
    let (net_control, nic_boot) = Endpoint::pair().map_err(|_| "driver control")?;
    send(
        &net_control,
        b"FX-WIRE2",
        Object::Device(Arc::clone(nic)),
        Rights::MANAGE,
    )?;

    let signer = Service::start(b"signer", keys)?;
    let driver = Service::start(b"net", nic_boot)
        .inspect_err(|_| signer.process.kill(job::KILLED_STATUS))?;

    hasten(&driver);
    let (web, status) = start_web(&net_control, &key_control).inspect_err(|_| {
        driver.process.kill(job::KILLED_STATUS);
        signer.process.kill(job::KILLED_STATUS);
        let _ = nic.disable_dma();
    })?;
    crate::println!(
        "  web      native ring 3: net (one trusted NIC), web (HTTP/TLS), signer (keys only), fg-lode (logs)"
    );

    Ok((nic, net_control, key_control, [driver, web, signer], status))
}

fn wait(
    events: Option<&Arc<Port>>,
    status: &Arc<Endpoint>,
    check_at: u64,
    report_at: u64,
    generation: u64,
    watching: &mut bool,
) {
    let start = crate::timer::now_nanos();
    if start < check_at {
        if let Some(port) = events {
            // A stale event cannot disarm a replacement status reader.
            if !*watching
                && start >= report_at
                && !status.peer_closed()
                && let Ok(o) =
                    Observer::new(port, generation, Signals::READABLE | Signals::PEER_CLOSED)
            {
                *watching = status.observe(o).is_ok();
            }
            let _ = port
                .waiters()
                .wait_trusting_until(|| !port.is_empty(), check_at);
            while let Some(p) = port.take() {
                if p.key == generation {
                    *watching = false;
                }
            }
        } else {
            sched::sleep_for(check_at - start);
        }
    }
}

#[derive(Default)]
struct Samples {
    boot_quota: [u64; crate::object::quota::Resource::ALL.len()],
    boot_frames: u64,
    peaks: [u64; 3],
    high: u64,
    previous: Option<(u64, u64)>,
    sample_at: u64,
}
impl Samples {
    fn update(
        &mut self,
        now: u64,
        services: &[Service; 3],
        starts: [u64; 3],
        extras: &mut Extras,
        logger: &mut Logger,
        status: &Endpoint,
    ) {
        let managed = mm::managed_frames();
        let free = mm::free_frames();
        self.high = self.high.max(managed.saturating_sub(free));
        let resident = services
            .each_ref()
            .map(|s| s.process.core().own_space().resident().total());
        for (peak, value) in self.peaks.iter_mut().zip(resident) {
            *peak = (*peak).max(value);
        }
        let log_rss = logger
            .active
            .as_ref()
            .map_or(0, |(s, _)| s.process.core().own_space().resident().total());
        logger.peak = logger.peak.max(log_rss);
        extras.measure();
        if now < self.sample_at {
            return;
        }
        self.sample_at = now.saturating_add(1_000_000_000);
        let Ok(times) = sched::cpu_times() else {
            return;
        };
        let (busy, idle, switches) = times.iter().fold((0u64, 0u64, 0u64), |(b, i, s), cpu| {
            (
                b.saturating_add(cpu.busy_ns),
                i.saturating_add(cpu.idle_ns),
                s.saturating_add(cpu.switches),
            )
        });
        let Some((b, i)) = self.previous.replace((busy, idle)) else {
            return;
        };
        let running = busy.saturating_sub(b);
        let total = running.saturating_add(idle.saturating_sub(i));
        let Some(load) = running.saturating_mul(10_000).checked_div(total) else {
            return;
        };
        let Ok(mut sample) = fallible::try_with_capacity(SAMPLE_BYTES + extras.sample_bytes())
        else {
            return;
        };
        for n in [managed, free, load, now / 1_000_000, switches, self.high] {
            // NOALLOC: within the fixed SAMPLE_BYTES reservation above.
            sample.extend_from_slice(&n.to_le_bytes());
        }
        for (resource, initial) in crate::object::quota::Resource::ALL
            .into_iter()
            .zip(self.boot_quota)
        {
            let refused = crate::object::quota::refused_charges(resource).saturating_sub(initial);
            // NOALLOC: within the fixed SAMPLE_BYTES reservation above.
            sample.extend_from_slice(&refused.to_le_bytes());
        }
        // NOALLOC: within the fixed SAMPLE_BYTES reservation above.
        sample.extend_from_slice(
            &mm::program_refusals()
                .saturating_sub(self.boot_frames)
                .to_le_bytes(),
        );
        for (((service, rss), peak), started) in
            services.iter().zip(resident).zip(self.peaks).zip(starts)
        {
            let cpu = service.thread.task().map_or(0, |t| t.runtime());
            for n in [
                now.saturating_sub(service.at) / 1_000_000,
                cpu,
                rss,
                peak,
                started.saturating_sub(1),
            ] {
                // NOALLOC: within the fixed SAMPLE_BYTES reservation above.
                sample.extend_from_slice(&n.to_le_bytes());
            }
        }
        let (age, cpu) = logger.active.as_ref().map_or((0, 0), |(s, _)| {
            (
                now.saturating_sub(s.at) / 1_000_000,
                s.thread.task().map_or(0, |t| t.runtime()),
            )
        });
        for n in [
            age,
            cpu,
            log_rss,
            logger.peak,
            logger.starts.saturating_sub(1),
        ] {
            // NOALLOC: within the fixed SAMPLE_BYTES reservation above.
            sample.extend_from_slice(&n.to_le_bytes());
        }
        // NOALLOC: within the fixed SAMPLE_BYTES reservation above.
        sample.extend_from_slice(&logger.resets.to_le_bytes());
        // NOALLOC: within the fixed SAMPLE_BYTES reservation above.
        sample.extend_from_slice(&logger.serial_drops.to_le_bytes());
        extras.sample(now, &mut sample);
        let _ = status.write(Sender::KERNEL, sample, 0, || {
            Ok::<_, ()>(alloc::vec::Vec::new())
        });
    }
}

#[derive(Default)]
struct Restarts {
    recent: [Option<u64>; 3],
    next_retry: u64,
}

impl Restarts {
    fn try_web(
        &mut self,
        now: u64,
        web: &Service,
        status: &Endpoint,
        net: &Endpoint,
        keys: &Endpoint,
    ) -> Option<(Service, Arc<Endpoint>)> {
        // Wait for handle disposal. A queued request or reply from a former
        // peer must never cross over to a replacement.
        if now < self.next_retry || !status.peer_closed() || !web.process.core().exit().is_closed()
        {
            return None;
        }
        if let Some(first) = self.recent[0]
            && now.saturating_sub(first) < 60_000_000_000
        {
            self.next_retry = first.saturating_add(60_000_000_000);
            crate::println!("  web      restart cooldown");
            return None;
        }
        crate::println!(
            "  web      web exit {:?}, restarting",
            web.process.core().exit_status()
        );
        self.recent.rotate_left(1);
        self.recent[2] = Some(now);
        match start_web(net, keys) {
            Ok(pair) => {
                self.next_retry = 0;
                Some(pair)
            }
            Err(reason) => {
                crate::println!("  web      restart failed: {reason}");
                self.next_retry = now.saturating_add(1_000_000_000);
                None
            }
        }
    }
}

/// What the web says once it serves, before where: its word alone, checked by nobody.
const READY_LINE: &[u8] = b"TLS-READY ";
/// Whether a web of this boot has said so.
static READY: AtomicBool = AtomicBool::new(false);
/// How long after boot the UEFI appliance's web may take to.
const READY_BY: u64 = 600_000_000_000;

/// Reset a UEFI appliance no web of which was ever ready, so that a boot entry tried once
/// gives way to the one before it. Returns on any other machine.
fn give_way(why: &str) {
    if crate::arch::bios::oracle() && !READY.load(Ordering::Acquire) {
        crate::println!("FERRIX-WEB-RESETTING {why}");
        crate::arch::reset();
    }
}

fn overdue(now: u64) {
    if now >= READY_BY {
        give_way("not ready in time");
    }
}

fn report(now: u64, status: &Endpoint, report_at: &mut u64) {
    if now >= *report_at && status.readable_or_closed() {
        *report_at = now.saturating_add(100_000_000);
        if let Ok(msg) = status.read(160, 0, false)
            && msg.bytes.iter().all(|b| (32..127).contains(b))
        {
            if msg.bytes.len() > READY_LINE.len() && msg.bytes.starts_with(READY_LINE) {
                READY.store(true, Ordering::Release);
            }
            crate::println!(
                "  web      {}",
                core::str::from_utf8(&msg.bytes).unwrap_or_default()
            );
        }
    }
}

fn launch(view: &BootView<'_>) -> Result<(), &'static str> {
    // Exclude deliberate boot failures. Keep one baseline across web restarts.
    let boot_quota = crate::object::quota::Resource::ALL.map(crate::object::quota::refused_charges);
    let boot_frames = mm::program_refusals();
    let (nic, net_control, key_control, mut services, mut status) = start_services(view)?;
    let mut extras = Extras::open(&status);
    let mut logger = Logger::default();

    let mut starts = [1u64; 3];
    let mut restarts = Restarts::default();
    let mut samples = Samples {
        boot_quota,
        boot_frames,
        ..Samples::default()
    };
    let events = Port::new().ok();
    for service in &services {
        service.watch(events.as_ref());
    }
    let mut check_at = 0u64;
    let mut report_at = 0u64;
    let mut watching = false;
    let mut seen_irq = false;
    loop {
        wait(
            events.as_ref(),
            &status,
            check_at,
            report_at,
            starts[1],
            &mut watching,
        );
        let now = crate::timer::now_nanos();
        let maintenance = now >= check_at;
        overdue(now);
        logger.poll(now, &status, events.as_ref(), maintenance);
        if maintenance {
            let web_lives = !services[1].process.core().is_terminated();
            extras.poll(&status, web_lives.then_some(starts[1]));
            // Preserve the console drain budget, RSS peak resolution and PCI
            // readback cadence independently of the notification rate.
            check_at = now.saturating_add(crate::arch::bios::CHECK_NS);
            samples.update(now, &services, starts, &mut extras, &mut logger, &status);
            if !seen_irq
                && nic.vector_count() != 0
                && net_control.readable_or_closed()
                && let Ok(msg) = net_control.read(8, 0, false)
                && msg.bytes.as_slice() == b"FX-IRQ01"
            {
                seen_irq = true;
                crate::println!("  net      first {} port wake", crate::arch::bios::NIC_WAKE);
            }
        }
        report(now, &status, &mut report_at);
        let driver_dead = services[0].process.core().is_terminated();
        let signer_dead = services[2].process.core().is_terminated();
        let web_dead = services[1].process.core().is_terminated();
        if !driver_dead && !signer_dead && nic.verify_config().is_ok() {
            if !web_dead {
                continue;
            }
            if let Some((replacement, reports)) =
                restarts.try_web(now, &services[1], &status, &net_control, &key_control)
            {
                logger.retire(now);
                replacement.watch(events.as_ref());
                watching = false;
                report_at = 0;
                services[1] = replacement;
                status = reports;
                starts[1] = starts[1].saturating_add(1);
                samples.peaks[1] = 0;
                samples.sample_at = 0;
            }
            continue;
        }
        crate::println!(
            "  web      stopped: driver {:?}, server {:?}, signer {:?}",
            services[0].process.core().exit_status(),
            services[1].process.core().exit_status(),
            services[2].process.core().exit_status()
        );
        if let Some((s, _)) = &logger.active {
            s.process.kill(job::KILLED_STATUS);
        }
        for s in &services {
            s.process.kill(job::KILLED_STATUS);
        }
        // The network's device first: the disk's driver may take a second to end.
        let off = nic.disable_dma();
        drop(extras);
        off?;
        return Err("supervision stopped");
    }
}

/// Run only after the web option and unisolated DMA admission were verified.
pub fn serve(view: &BootView<'_>) -> ! {
    if let Err(reason) = launch(view) {
        crate::println!("FERRIX-WEB-STOPPED {reason}");
        give_way(reason);
    }
    loop {
        sched::sleep_for(60_000_000_000);
    }
}
