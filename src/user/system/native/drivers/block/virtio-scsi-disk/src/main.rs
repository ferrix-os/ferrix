//! The virtio-scsi disk driver process: a cloud's disk is a LUN behind a
//! virtio-scsi host, and this serves the first one to the kernel over the
//! block ring, as `blk` serves a virtio-blk disk.
//!
//! It drives a host whose queue the kernel holds and no other
//! (`docs/DMA-MEDIATION.md` §11): it maps no register and learns no address.
//! `ferrix-virtio-scsi`'s `lun` is what the bytes mean, tested on the host;
//! what is here is which request is where in the memory lent.
//!
//! # Which disk
//!
//! The first that says it is one, by target and then LUN, of 512-byte blocks.
//! One host is one disk here: the others are named in no request.
//!
//! # A disk that was reset
//!
//! Once it is up, a unit attention ends the driver: a disk that was reset may
//! have lost writes it had answered, and a flush asked after that would hide
//! it.

#![no_std]
#![no_main]

use ferrix_blkring::control::{Start, VMO_RIGHTS};
use ferrix_blkring::geometry::{Device as Geometry, DeviceFlags};
use ferrix_blkserve::Disk;
use ferrix_driver::dma::PAGE;
use ferrix_driver::held::{Device, Lent, MOST_SEGMENTS, is_held};
use ferrix_driver::{Bind, Probe, Step, Stopped, Stuck, block, virtio};
use ferrix_native_abi::queue::{Finished, Segment};
use ferrix_rt::native::device::Device as DeviceHandle;
use ferrix_rt::native::error::Error;
use ferrix_rt::native::handle::{Deadline, OwnedHandle};
use ferrix_rt::native::port::{self, Port};
use ferrix_rt::{Bootstrap, Kernel};
use ferrix_virtio::DeviceConfig;
use ferrix_virtio::blk::Status;
use ferrix_virtio::pci::{FEATURE_VERSION_1, STATUS_DEVICE_NEEDS_RESET};
use ferrix_virtio_blk::{Accepted, Completion, DeviceError, Drained, Op, Request, SubmitError};
use ferrix_virtio_scsi::SECTOR;
use ferrix_virtio_scsi::lun::{
    self, Answer, Ask, CACHE_PAGE_BYTES, CAPACITY_BYTES, INQUIRY_BYTES, REQUEST_BYTES,
    RESPONSE_BYTES, SENSE_BYTES, Unit,
};

ferrix_rt::entry!(main);

/// The held queue: the host's first request queue.
const QUEUE: usize = 0;
/// Descriptors in it, at most.
const QUEUE_SIZE: u16 = 128;
/// Requests in the device at a time, at most: the ring's entries.
const REQUESTS: usize = 64;
/// Bytes of the area a request has: its header, and its response after it.
const PLACE: u32 = 256;
/// Where the response is in a place.
const RESPONSE: u32 = 128;
/// Pages of requests and responses.
const AREA_PAGES: usize = REQUESTS * PLACE as usize / PAGE;
/// Pages of data region: what one ring's worth of requests reads and writes.
const DATA_PAGES: usize = 128;
/// The most blocks one request may carry, whatever the device allows.
const MOST_BLOCKS: u32 = 256;

/// Bytes of the host's configuration, to the end of `max_lun`, and the
/// fields looked at (virtio 1.2 §5.6.4).
const CONFIG_BYTES: usize = 36;
const CONFIG_NUM_QUEUES: u32 = 0;
const CONFIG_SEG_MAX: u32 = 4;
const CONFIG_MAX_SECTORS: u32 = 8;
const CONFIG_CMD_PER_LUN: u32 = 12;
const CONFIG_SENSE_SIZE: u32 = 20;
const CONFIG_CDB_SIZE: u32 = 24;
const CONFIG_MAX_TARGET: u32 = 30;
const CONFIG_MAX_LUN: u32 = 32;

/// The last target and the last LUN of each that are asked for a disk.
const LAST_TARGET: u8 = 15;
const LAST_LUN: u8 = 7;
/// How often a unit attention is answered with the question again, while the
/// disk is brought up.
const ATTENTIONS: usize = 8;
/// How long a command of the bring-up may take, and how long is slept
/// between two looks.
const PATIENCE_NANOS: u64 = 5_000_000_000;
const NAP_NANOS: u64 = 200_000;

fn main(bootstrap: Bootstrap) -> i32 {
    block::run::<Scsi>(bootstrap)
}

/// A request in the device.
#[derive(Clone, Copy)]
struct Asked {
    /// The ring's name for it.
    id: u64,
    ask: Ask,
    /// Bytes it moves.
    bytes: u64,
}

/// The disk.
struct Scsi {
    device: Device<virtio::Scsi>,
    /// Requests and responses.
    area: Lent,
    data: Lent,
    /// The data region's handle for HELLO, until HELLO takes it.
    data_share: Option<OwnedHandle<Kernel>>,
    /// The requests in the device, by their place in the area, which is their
    /// token.
    requests: [Option<Asked>; REQUESTS],
    /// How many of those may be used.
    depth: usize,
    unit: Unit,
    blocks: u64,
    read_only: bool,
    /// The disk has no flush: every write is made durable before it is
    /// answered.
    through: bool,
    /// Buffers of data in one chain, at most.
    segments: usize,
    geometry: Geometry,
    broken: Option<DeviceError>,
}

/// A disk of `blocks`, as the ring announces it.
fn geometry(blocks: u64, most: u32, flags: DeviceFlags) -> Result<Geometry, Step> {
    let bytes = (DATA_PAGES * PAGE) as u64;
    Geometry::new(SECTOR as u32, blocks, most, flags, bytes).map_err(|_| Step::Hello)
}

/// The host's limits, once its layouts are the ones here.
fn limits(config: &[u8], size: u32) -> Option<(usize, u32, usize)> {
    let word = |at| config.config_read32(at);
    let known = config.len() >= CONFIG_BYTES
        && word(CONFIG_NUM_QUEUES) != 0
        && word(CONFIG_SENSE_SIZE) == SENSE_BYTES as u32
        && word(CONFIG_CDB_SIZE) == 32;
    if !known {
        return None;
    }
    // A chain has the request and the response besides.
    let room = size.min(MOST_SEGMENTS as u32).checked_sub(2)?;
    let segments = match word(CONFIG_SEG_MAX) {
        0 => room,
        most => most.min(room),
    };
    let most = match word(CONFIG_MAX_SECTORS) {
        0 => MOST_BLOCKS,
        most => most.min(MOST_BLOCKS),
    };
    let depth = match word(CONFIG_CMD_PER_LUN) {
        0 => 1,
        depth => depth.min(REQUESTS as u32),
    };
    (segments > 0).then_some((segments as usize, most, depth as usize))
}

impl Scsi {
    /// The segments of `len` bytes of `memory` from `at`, a page each at
    /// most, put in `chain` from `count` on; the count after.
    fn spread(
        memory: &Lent,
        (at, len): (u64, u64),
        writes: bool,
        chain: &mut [Segment; MOST_SEGMENTS],
        mut count: usize,
    ) -> Option<usize> {
        let page = PAGE as u64;
        let (mut at, end) = (at, at.checked_add(len)?);
        while at < end {
            let part = (page - at % page).min(end - at);
            *chain.get_mut(count)? = memory.segment(u32::try_from(at).ok()?, part as u32, writes);
            count += 1;
            at += part;
        }
        Some(count)
    }

    /// Hand `ask` to the device at `place`, its data at `at` of the data
    /// region.
    fn put(&mut self, place: usize, unit: Unit, ask: Ask, at: u64) -> Result<(), SubmitError> {
        let base = place as u32 * PLACE;
        for (at, byte) in (base as usize..).zip(ask.request(unit, place as u64)) {
            self.area.memory.write_u8(at, byte);
        }
        let response = base + RESPONSE;
        // What the device does not write must not read as a success.
        for at in 0..RESPONSE_BYTES {
            self.area.memory.write_u8(response as usize + at, 0xff);
        }
        let header = self.area.segment(base, REQUEST_BYTES as u32, false);
        let answer = self.area.segment(response, RESPONSE_BYTES as u32, true);
        let mut chain = [header; MOST_SEGMENTS];
        let count = if let Ask::Write { count, .. } = ask {
            let bytes = u64::from(count) * SECTOR as u64;
            Self::spread(&self.data, (at, bytes), false, &mut chain, 1).and_then(|count| {
                *chain.get_mut(count)? = answer;
                Some(count + 1)
            })
        } else {
            let bytes = u64::from(ask.answers());
            chain[1] = answer;
            Self::spread(&self.data, (at, bytes), true, &mut chain, 2)
        };
        let chain = count
            .filter(|count| *count <= self.segments + 2)
            .and_then(|count| chain.get(..count))
            .ok_or(SubmitError::TooLarge)?;
        match self.device.submit(QUEUE, chain, place as u64) {
            Ok(()) => Ok(()),
            Err(Error::ShouldWait) => Err(SubmitError::QueueFull),
            Err(_) => {
                self.broken = Some(DeviceError::Broken);
                Err(SubmitError::Broken)
            }
        }
    }

    /// What the device said of `ask` at `place`, having written `written`.
    fn answer(&self, place: usize, ask: Ask, written: u32) -> Result<Answer, DeviceError> {
        let mut response = [0; RESPONSE_BYTES];
        let base = place * PLACE as usize + RESPONSE as usize;
        for (at, byte) in (base..).zip(&mut response) {
            *byte = self.area.memory.read_u8(at);
        }
        ask.judge(&response, written)
            .map_err(|_| DeviceError::Bookkeeping)
    }

    /// Ask `unit`, and wait for what it says: while nothing else is asked.
    fn ask_once(&mut self, nap: &Port<Kernel>, unit: Unit, ask: Ask) -> Result<Answer, Step> {
        self.put(0, unit, ask, 0).map_err(|_| Step::Device)?;
        let clock = || ferrix_rt::monotonic_nanos().map_err(|_| Step::Device);
        let until = clock()?.saturating_add(PATIENCE_NANOS);
        let mut done = [Finished::default()];
        while self
            .device
            .finished(QUEUE, &mut done)
            .map_err(|_| Step::Device)?
            == 0
        {
            let now = clock()?;
            if now > until {
                return Err(Step::Device);
            }
            let _ = nap.wait(Deadline::At(now.saturating_add(NAP_NANOS)));
        }
        self.answer(0, ask, done[0].written)
            .map_err(|_| Step::Device)
    }

    /// [`Scsi::ask_once`], again while the disk has something to say first.
    fn ask(&mut self, nap: &Port<Kernel>, unit: Unit, ask: Ask) -> Result<Answer, Step> {
        let mut answer = Answer::Attention;
        for _ in 0..ATTENTIONS {
            answer = self.ask_once(nap, unit, ask)?;
            if answer != Answer::Attention {
                break;
            }
        }
        Ok(answer)
    }

    /// The first `N` bytes of what was answered last.
    fn said<const N: usize>(&self) -> [u8; N] {
        core::array::from_fn(|at| self.data.memory.read_u8(at))
    }

    /// Find the disk, by its targets up to `targets` and their LUNs up to
    /// `luns`.
    fn find(&mut self, nap: &Port<Kernel>, targets: u8, luns: u8) -> Result<(), Step> {
        for target in 0..=targets {
            for lun in 0..=luns {
                let unit = Unit { target, lun };
                // A shorter answer leaves these as they are.
                self.data.memory.write_u8(0, 0x7f);
                match self.ask(nap, unit, Ask::Inquiry)? {
                    Answer::Good if lun::is_disk(&self.said::<{ INQUIRY_BYTES as usize }>()) => {}
                    Answer::Absent if lun == 0 => break,
                    _ => continue,
                }
                if self.ask(nap, unit, Ask::Capacity)? != Answer::Good {
                    continue;
                }
                let Some(blocks) = lun::blocks(self.said::<{ CAPACITY_BYTES as usize }>()) else {
                    continue;
                };
                self.unit = unit;
                self.blocks = blocks;
                return Ok(());
            }
        }
        Err(Step::Idle)
    }

    /// Learn how the disk is made durable.
    fn learn(&mut self, nap: &Port<Kernel>) -> Result<(), Step> {
        for at in 0..CACHE_PAGE_BYTES as usize {
            self.data.memory.write_u8(at, 0);
        }
        let page = self.ask(nap, self.unit, Ask::CachePage)? == Answer::Good;
        let caching = lun::caching(&self.said());
        self.read_only = page && caching.read_only;
        if self.read_only || self.ask(nap, self.unit, Ask::Flush)? == Answer::Good {
            return Ok(());
        }
        // A disk that neither flushes nor writes through keeps no promise.
        self.through = page && caching.through;
        if self.through {
            Ok(())
        } else {
            Err(Step::Device)
        }
    }

    /// Bring the disk up, the device being on.
    fn bring_up(&mut self, config: &[u8], size: u32) -> Result<(), Step> {
        let nap = port::create(Kernel).map_err(|_| Step::Events)?;
        let (segments, most, depth) = limits(config, size).ok_or(Step::Device)?;
        self.segments = segments;
        self.depth = depth;
        let targets = config.config_read16(CONFIG_MAX_TARGET);
        let luns = config.config_read32(CONFIG_MAX_LUN);
        self.find(
            &nap,
            u8::try_from(targets).map_or(LAST_TARGET, |last| last.min(LAST_TARGET)),
            u8::try_from(luns).map_or(LAST_LUN, |last| last.min(LAST_LUN)),
        )?;
        self.learn(&nap)?;
        let mut flags = DeviceFlags::FLUSH;
        if self.read_only {
            flags = flags.union(DeviceFlags::READ_ONLY);
        }
        // One page of slack, for data that does not start on a page.
        let pages = (segments - 1).clamp(1, DATA_PAGES);
        let most = most.min((pages * PAGE / SECTOR) as u32);
        self.geometry = geometry(self.blocks, most, flags)?;
        self.data_share = Some(self.data.memory.share(VMO_RIGHTS)?);
        Ok(())
    }

    /// What `request` asks of the disk, and the bytes it moves, once it is
    /// one this disk takes.
    fn checked(&self, request: &Request) -> Result<(Ask, u64), SubmitError> {
        if request.op == Op::Flush {
            return Ok((Ask::Flush, 0));
        }
        if request.op == Op::Write && self.read_only {
            return Err(SubmitError::ReadOnly);
        }
        if request.count == 0 {
            return Err(SubmitError::Empty);
        }
        let end = request.sector.checked_add(u64::from(request.count));
        if end.is_none_or(|end| end > self.blocks) {
            return Err(SubmitError::OutOfRange);
        }
        let at = u32::try_from(request.sector).map_err(|_| SubmitError::OutOfRange)?;
        let count = u16::try_from(request.count).map_err(|_| SubmitError::TooLarge)?;
        let bytes = u64::from(count) * SECTOR as u64;
        let end = request.data_offset.checked_add(bytes);
        if end.is_none_or(|end| end > (DATA_PAGES * PAGE) as u64) {
            return Err(SubmitError::OutsideData);
        }
        let ask = if request.op == Op::Write {
            let through = self.through;
            Ask::Write { at, count, through }
        } else {
            Ask::Read { at, count }
        };
        Ok((ask, bytes))
    }

    /// The request that `done` finished.
    fn finish(&mut self, done: Finished) -> Result<Completion, DeviceError> {
        let place = usize::try_from(done.token).unwrap_or(usize::MAX);
        let asked = self
            .requests
            .get_mut(place)
            .and_then(Option::take)
            .ok_or(DeviceError::Bookkeeping)?;
        let (status, bytes) = match self.answer(place, asked.ask, done.written)? {
            Answer::Good => (Status::Ok, asked.bytes),
            Answer::Attention => return Err(DeviceError::NeedsReset),
            Answer::Unknown => (Status::Unsupported, 0),
            Answer::Absent | Answer::Failed => (Status::IoError, 0),
        };
        Ok(Completion {
            id: asked.id,
            status,
            bytes,
        })
    }

    /// Note that the device is no more to be used.
    const fn fail<T>(&mut self, why: DeviceError) -> Result<T, DeviceError> {
        self.broken = Some(why);
        Err(why)
    }
}

/// The host as START gave it.
struct Host(Device<virtio::Scsi>);

impl Bind for Host {
    fn bind(
        device: DeviceHandle<Kernel>,
        start: &Start,
        port: &Port<Kernel>,
        key: u64,
    ) -> Result<Self, Step> {
        // Behind an IOMMU its registers would be this process's, and nothing
        // here drives one that way.
        if !is_held(start) {
            return Err(Step::Idle);
        }
        Bind::bind(device, start, port, key).map(Host)
    }
}

impl Probe for Scsi {
    type Device = Host;

    fn probe(Host(device): Host) -> Result<Self, Step> {
        let opened = device
            .open(FEATURE_VERSION_1, QUEUE_SIZE)
            .map_err(|_| Step::Device)?;
        let mut config = [0; CONFIG_BYTES];
        let used = config
            .get_mut(..CONFIG_BYTES.min(opened.config as usize))
            .unwrap_or_default();
        let _ = device.config(used).map_err(|_| Step::Device)?;
        let nothing = geometry(1, 1, DeviceFlags::default())?;
        let mut disk = Scsi {
            area: device.lend(AREA_PAGES)?,
            data: device.lend(DATA_PAGES)?,
            device,
            data_share: None,
            requests: [None; REQUESTS],
            depth: 1,
            unit: Unit { target: 0, lun: 0 },
            blocks: 0,
            read_only: false,
            through: false,
            segments: 1,
            geometry: nothing,
            broken: None,
        };
        match disk.bring_up(used, opened.size) {
            Ok(()) => Ok(disk),
            Err(step) => {
                let _ = block::Device::stop(disk, &mut |_| {});
                Err(step)
            }
        }
    }
}

impl Disk for Scsi {
    fn submit(&mut self, request: &Request) -> Result<Accepted, SubmitError> {
        if self.broken.is_some() {
            return Err(SubmitError::Broken);
        }
        let (ask, bytes) = self.checked(request)?;
        if ask == Ask::Flush && (self.through || self.read_only) {
            return Ok(Accepted::Completed(Completion {
                id: request.id,
                status: Status::Ok,
                bytes: 0,
            }));
        }
        let place = self
            .requests
            .iter()
            .take(self.depth)
            .position(Option::is_none)
            .ok_or(SubmitError::QueueFull)?;
        self.put(place, self.unit, ask, request.data_offset)?;
        if let Some(slot) = self.requests.get_mut(place) {
            *slot = Some(Asked {
                id: request.id,
                ask,
                bytes,
            });
        }
        Ok(Accepted::Queued { chains: 1 })
    }

    fn drain(&mut self, out: &mut [Completion]) -> Result<Drained, DeviceError> {
        if let Some(why) = self.broken {
            return Err(why);
        }
        // Before the look, so that one that finishes during it interrupts
        // again.
        self.device.acknowledge_interrupt();
        let mut finished = [Finished::default(); 32];
        let most = out.len().min(finished.len());
        let asked = finished.get_mut(..most).unwrap_or_default();
        let Ok(count) = self.device.finished(QUEUE, asked) else {
            return self.fail(DeviceError::Broken);
        };
        for (to, done) in out.iter_mut().zip(finished).take(count) {
            *to = match self.finish(done) {
                Ok(completion) => completion,
                Err(why) => return self.fail(why),
            };
        }
        if count == 0 {
            // An interrupt with nothing finished says something else.
            self.check()?;
        }
        Ok(Drained {
            completions: count,
            config_changed: false,
            more: count == most,
        })
    }

    fn busy(&self) -> bool {
        self.requests.iter().any(Option::is_some)
    }

    fn check(&mut self) -> Result<(), DeviceError> {
        match self.device.config(&mut []) {
            Ok(status) if status & STATUS_DEVICE_NEEDS_RESET == 0 => Ok(()),
            Ok(_) => self.fail(DeviceError::NeedsReset),
            Err(_) => self.fail(DeviceError::Broken),
        }
    }
}

impl block::Device for Scsi {
    fn geometry(&self) -> Geometry {
        self.geometry
    }

    fn data(&mut self) -> Result<OwnedHandle<Kernel>, Step> {
        self.data_share.take().ok_or(Step::Memory)
    }

    fn stop(self, abandoned: &mut dyn FnMut(u64)) -> Result<Stopped, Stuck> {
        let stopped = self.device.close()?;
        for asked in self.requests.into_iter().flatten() {
            abandoned(asked.id);
        }
        self.area.memory.free(&stopped);
        self.data.memory.free(&stopped);
        Ok(stopped)
    }
}
