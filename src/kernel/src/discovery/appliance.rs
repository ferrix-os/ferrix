//! Native first processes, with no filesystem or Linux personality.
//! No driver restart. The only device handle goes to the trusted NIC driver.
use alloc::sync::Arc;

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

fn send(to: &Endpoint, data: &[u8], object: Object, rights: Rights) -> Result<(), &'static str> {
    let mut bytes = fallible::try_with_capacity(data.len()).map_err(|_| "boot data")?;
    bytes.extend_from_slice(data);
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
            let mut bytes = fallible::try_with_capacity(64).ok()?;
            bytes.extend_from_slice(&data[8..72]);
            Some(bytes)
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
    fn poll(&mut self, now: u64, status: &Endpoint, events: Option<&Arc<Port>>, maintenance: bool) {
        use crate::object::channel::ReadError;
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
            let mut pressure = false;
            for _ in 0..2 {
                match control.read(1024, 0, false) {
                    Ok(msg) if msg.bytes.as_slice() == b"FX-WARN1" => pressure = true,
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
                            if !public.is_empty() {
                                crate::println!("  lode-pin {public}");
                            }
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
                    msg.extend_from_slice(b"INT\x01");
                    msg.extend_from_slice(&(base | 4).to_le_bytes());
                    let _ = status.write(Sender::KERNEL, msg, 0, || {
                        Ok::<_, ()>(alloc::vec::Vec::new())
                    });
                }
            }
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
fn launch(view: &BootView<'_>) -> Result<(), &'static str> {
    // Exclude deliberate boot failures. Keep one baseline across web restarts.
    let boot_quota = crate::object::quota::Resource::ALL.map(crate::object::quota::refused_charges);
    let boot_frames = mm::program_refusals();
    let nic = device::devices()
        .iter()
        .find(|node| {
            matches!(node.location(), Location::Pci(a) if a.requester_id()==0x18 && a.segment()==0)
                && node.pci_function().is_some_and(|p| {
                    p.vendor == 0x1af4
                        && matches!(p.device, 0x1000 | 0x1041)
                        && p.virtio.is_some()
                        && p.config_phys.is_none()
                })
        })
        .ok_or("no eligible VirtIO NIC")?;
    nic.verify_config().map_err(|_| "PCI verification")?;
    nic.bind_domain(super::devmgr::unisolated_allowed())
        .map_err(|_| "DMA domain")?;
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

    let mut logger = Logger::default();
    let (web, mut status) = start_web(&net_control, &key_control).inspect_err(|_| {
        driver.process.kill(job::KILLED_STATUS);
        signer.process.kill(job::KILLED_STATUS);
        let _ = nic.disable_dma();
    })?;
    crate::println!(
        "  web      native ring 3: net (one trusted NIC), web (HTTP/TLS), signer (keys only), fg-lode (logs)"
    );
    let mut services = [driver, web, signer];
    let mut starts = [1u64; 3];
    let mut recent = [None; 3];
    let mut next_retry = 0;
    let mut peaks = [0u64; 3];
    let mut high = 0u64;
    let mut previous = None;
    let mut sample_at = 0;
    let events = Port::new().ok();
    for service in &services {
        service.watch(events.as_ref());
    }
    let mut check_at = 0u64;
    let mut report_at = 0u64;
    let mut watching = false;
    let mut seen_irq = false;
    loop {
        let start = crate::timer::now_nanos();
        if start < check_at {
            if let Some(port) = &events {
                // A stale event cannot disarm a replacement status reader.
                if !watching
                    && start >= report_at
                    && !status.peer_closed()
                    && let Ok(o) =
                        Observer::new(port, starts[1], Signals::READABLE | Signals::PEER_CLOSED)
                {
                    watching = status.observe(o).is_ok();
                }
                let _ = port
                    .waiters()
                    .wait_trusting_until(|| !port.is_empty(), check_at);
                while let Some(p) = port.take() {
                    if p.key == starts[1] {
                        watching = false;
                    }
                }
            } else {
                sched::sleep_for(check_at - start);
            }
        }
        let now = crate::timer::now_nanos();
        let maintenance = now >= check_at;
        logger.poll(now, &status, events.as_ref(), maintenance);
        if maintenance {
            // Preserve the console drain budget, RSS peak resolution and PCI
            // readback cadence independently of the notification rate.
            check_at = now.saturating_add(100_000_000);
            let managed = mm::managed_frames();
            let free = mm::free_frames();
            high = high.max(managed.saturating_sub(free));
            let resident = services
                .each_ref()
                .map(|s| s.process.core().own_space().resident().total());
            for (peak, value) in peaks.iter_mut().zip(resident) {
                *peak = (*peak).max(value);
            }
            let log_rss = logger
                .active
                .as_ref()
                .map_or(0, |(s, _)| s.process.core().own_space().resident().total());
            logger.peak = logger.peak.max(log_rss);
            if now >= sample_at {
                sample_at = now.saturating_add(1_000_000_000);
                if let Ok(times) = sched::cpu_times() {
                    let (busy, idle, switches) =
                        times.iter().fold((0u64, 0u64, 0u64), |(b, i, s), cpu| {
                            (
                                b.saturating_add(cpu.busy_ns),
                                i.saturating_add(cpu.idle_ns),
                                s.saturating_add(cpu.switches),
                            )
                        });
                    if let Some((b, i)) = previous.replace((busy, idle)) {
                        let running = busy.saturating_sub(b);
                        let total = running.saturating_add(idle.saturating_sub(i));
                        if let Some(load) = running.saturating_mul(10_000).checked_div(total) {
                            // One bounded, best-effort sample. No process identifiers or addresses.
                            const BYTES: usize = 34 * 8;
                            if let Ok(mut sample) = fallible::try_with_capacity(BYTES) {
                                for n in [managed, free, load, now / 1_000_000, switches, high] {
                                    sample.extend_from_slice(&n.to_le_bytes());
                                }
                                for (resource, initial) in crate::object::quota::Resource::ALL
                                    .into_iter()
                                    .zip(boot_quota)
                                {
                                    let refused = crate::object::quota::refused_charges(resource)
                                        .saturating_sub(initial);
                                    sample.extend_from_slice(&refused.to_le_bytes());
                                }
                                sample.extend_from_slice(
                                    &mm::program_refusals()
                                        .saturating_sub(boot_frames)
                                        .to_le_bytes(),
                                );
                                for (i, service) in services.iter().enumerate() {
                                    let cpu = service.thread.task().map_or(0, |t| t.runtime());
                                    for n in [
                                        now.saturating_sub(service.at) / 1_000_000,
                                        cpu,
                                        resident[i],
                                        peaks[i],
                                        starts[i].saturating_sub(1),
                                    ] {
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
                                    sample.extend_from_slice(&n.to_le_bytes());
                                }
                                sample.extend_from_slice(&logger.resets.to_le_bytes());
                                sample.extend_from_slice(&logger.serial_drops.to_le_bytes());
                                let _ = status.write(Sender::KERNEL, sample, 0, || {
                                    Ok::<_, ()>(alloc::vec::Vec::new())
                                });
                            }
                        }
                    }
                }
            }
            if !seen_irq
                && nic.vector_count() != 0
                && net_control.readable_or_closed()
                && let Ok(msg) = net_control.read(8, 0, false)
                && msg.bytes.as_slice() == b"FX-IRQ01"
            {
                seen_irq = true;
                crate::println!("  net      first MSI-X port wake");
            }
        }
        if now >= report_at && status.readable_or_closed() {
            report_at = now.saturating_add(100_000_000);
            if let Ok(msg) = status.read(160, 0, false)
                && msg.bytes.iter().all(|b| (32..127).contains(b))
            {
                crate::println!(
                    "  web      {}",
                    core::str::from_utf8(&msg.bytes).unwrap_or_default()
                );
            }
        }
        let driver_dead = services[0].process.core().is_terminated();
        let signer_dead = services[2].process.core().is_terminated();
        let web_dead = services[1].process.core().is_terminated();
        if !driver_dead && !signer_dead && nic.verify_config().is_ok() {
            if !web_dead {
                continue;
            }
            // Wait for handle disposal before issuing a replacement. A
            // queued request or reply from a former peer cannot cross over.
            if now < next_retry
                || !status.peer_closed()
                || !services[1].process.core().exit().is_closed()
            {
                continue;
            }
            if recent[0].is_none_or(|t| now.saturating_sub(t) >= 60_000_000_000) {
                crate::println!(
                    "  web      web exit {:?}, restarting",
                    services[1].process.core().exit_status()
                );
                recent.rotate_left(1);
                recent[2] = Some(now);
                match start_web(&net_control, &key_control) {
                    Ok((replacement, reports)) => {
                        logger.retire(now);
                        replacement.watch(events.as_ref());
                        watching = false;
                        report_at = 0;
                        services[1] = replacement;
                        status = reports;
                        starts[1] = starts[1].saturating_add(1);
                        peaks[1] = 0;
                        next_retry = 0;
                        sample_at = 0;
                        continue;
                    }
                    Err(reason) => {
                        crate::println!("  web      restart failed: {reason}");
                        next_retry = now.saturating_add(1_000_000_000);
                        continue;
                    }
                }
            } else {
                // Keep healthy peers and the signing key during a crash loop.
                next_retry = recent[0].unwrap_or(now).saturating_add(60_000_000_000);
                crate::println!("  web      restart cooldown");
                continue;
            }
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
        nic.disable_dma()?;
        return Err("supervision stopped");
    }
}

/// Run only after the web option and unisolated DMA admission were verified.
pub fn serve(view: &BootView<'_>) -> ! {
    if let Err(reason) = launch(view) {
        crate::println!("FERRIX-WEB-STOPPED {reason}");
    }
    loop {
        sched::sleep_for(60_000_000_000);
    }
}
