//! Native first processes, with no filesystem or Linux personality.
//! No driver restart. The only device handle goes to the trusted NIC driver.
use alloc::sync::Arc;

use crate::device::{self, Location};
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
) -> Result<(Arc<Bare>, crate::syscall::native::EntryPoint, u64), &'static str> {
    let space = AddressSpace::new().map_err(|_| "process memory")?;
    let at = mm::with_initrd(|archive| {
        let file = ferrix_cpio::file_named(archive, name).ok_or("missing native ELF")?;
        super::first_image::load(&space, file).map_err(|_| "invalid native ELF")
    })
    .ok_or("archive unavailable")??;
    let bare = Bare::new(space, Arc::clone(job::root()), None).map_err(|_| "process quota")?;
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
    fn start(name: &[u8], boot: Arc<Endpoint>) -> Result<Self, &'static str> {
        let (process, entry, handle) = load(name, boot)?;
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
fn start_web(
    net: &Endpoint,
    signer: &Endpoint,
    log: Arc<Endpoint>,
) -> Result<(Service, Arc<Endpoint>), &'static str> {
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
        Rights::WRITE | Rights::READ,
    )?;
    send(&a, b"FX-KEYS1", Object::Channel(sign), io)?;
    send(&a, b"FX-LODE1", Object::Channel(log), Rights::WRITE)?;
    send(signer, b"FX-PEER1", Object::Channel(keys), io)?;
    send(net, b"FX-PEER1", Object::Channel(a), io)?;
    Ok((Service::start(b"web", b)?, status))
}

// Only the kernel retains the receiver endpoint for recovery. A logger
// exit never stops the HTTP path. The sender has write-only rights.
struct Logger {
    active: Option<(Service, Arc<Endpoint>)>,
    reader: Arc<Endpoint>,
    retry: u64,
    attach: bool,
    starts: u64,
    peak: u64,
}
impl Logger {
    fn poll(&mut self, now: u64) {
        if self
            .active
            .as_ref()
            .is_some_and(|(s, _)| s.process.core().is_terminated())
        {
            self.active = None;
            self.retry = now.saturating_add(5_000_000_000);
            crate::println!("  lode     receiver exited, retry in 5s");
        }
        if self.active.is_none() && now >= self.retry {
            self.retry = now.saturating_add(5_000_000_000);
            if let Ok((control, boot)) = Endpoint::pair() {
                if let Ok(s) = Service::start(b"fg-lode", boot) {
                    self.starts = self.starts.saturating_add(1);
                    self.peak = 0;
                    self.active = Some((s, control));
                    self.attach = true;
                } else {
                    crate::println!("  lode     receiver unavailable");
                }
            }
        }
        if let Some((_, control)) = &self.active {
            if self.attach
                && send(
                    control,
                    b"FX-LODE1",
                    Object::Channel(Arc::clone(&self.reader)),
                    Rights::READ | Rights::WAIT,
                )
                .is_ok()
            {
                self.attach = false;
            }
            // Limit console work per supervisor tick. Never copy untrusted control bytes.
            for _ in 0..2 {
                let Ok(msg) = control.read(1024, 0, false) else {
                    break;
                };
                if msg.bytes.iter().all(|b| (32..127).contains(b))
                    && let Ok(line) = core::str::from_utf8(&msg.bytes)
                {
                    crate::console::write_unlogged(format_args!("  lode     {line}\n"));
                }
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
    let (reader, writer) = Endpoint::pair().map_err(|_| "log pipe")?;
    let signer = Service::start(b"signer", keys)?;
    let driver = Service::start(b"net", nic_boot)
        .inspect_err(|_| signer.process.kill(job::KILLED_STATUS))?;

    let mut logger = Logger {
        active: None,
        reader,
        retry: 0,
        attach: true,
        starts: 0,
        peak: 0,
    };
    logger.poll(crate::timer::now_nanos());
    let (web, mut status) = start_web(&net_control, &key_control, writer).inspect_err(|_| {
        if let Some((s, _)) = &logger.active {
            s.process.kill(job::KILLED_STATUS);
        }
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
    loop {
        sched::sleep_for(100_000_000);
        let now = crate::timer::now_nanos();
        logger.poll(now);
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
                        const BYTES: usize = 32 * 8;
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
                            let _ = status.write(Sender::KERNEL, sample, 0, || {
                                Ok::<_, ()>(alloc::vec::Vec::new())
                            });
                        }
                    }
                }
            }
        }
        if let Ok(msg) = status.read(160, 0, false)
            && msg.bytes.iter().all(|b| (32..127).contains(b))
        {
            crate::println!(
                "  web      {}",
                core::str::from_utf8(&msg.bytes).unwrap_or_default()
            );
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
                let Ok((reader, writer)) = Endpoint::pair() else {
                    next_retry = now.saturating_add(1_000_000_000);
                    continue;
                };
                match start_web(&net_control, &key_control, writer) {
                    Ok((replacement, reports)) => {
                        logger.reader = reader;
                        logger.attach = true;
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
