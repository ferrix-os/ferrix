//! The disk through a queue the kernel holds (`docs/DMA-MEDIATION.md` §11).
//!
//! Each request is one chain: its header and status byte in the area, at its
//! place in the table, and the data between, a buffer a page.

use ferrix_blkserve::Disk;
use ferrix_driver::held::{Device, Lent, MOST_SEGMENTS};
use ferrix_driver::{Step, Stopped, Stuck, virtio};
use ferrix_native_abi::queue::{Finished, Segment};
use ferrix_rt::native::error::Error;
use ferrix_virtio::blk::{
    self, Config, HEADER_LEN, Header, Limits, RequestType, STATUS_LEN, Status,
};
use ferrix_virtio::pci::STATUS_DEVICE_NEEDS_RESET;
use ferrix_virtio_blk::{Accepted, Completion, DeviceError, Drained, Op, Request, SubmitError};

use crate::{AREA_PAGES, DATA_PAGES, QUEUE_SIZE};

const PAGE: u32 = ferrix_driver::dma::PAGE as u32;
/// Bytes of configuration a driver of [`WANTED`] looks at.
const CONFIG_BYTES: usize = 32;
/// Where the status bytes start in the area, past every header.
const STATUSES: u32 = QUEUE_SIZE as u32 * HEADER_LEN;
/// What no device writes as a status.
const UNWRITTEN: u8 = 0xFF;

/// The disk, driven through the kernel's calls.
#[derive(Debug)]
pub(crate) struct Blk {
    device: Device<virtio::Block>,
    /// Headers and status bytes.
    area: Lent,
    data: Lent,
    /// The requests in the device, at the place whose number is their token.
    requests: [Option<(u64, u64)>; QUEUE_SIZE as usize],
    pub(crate) limits: Limits,
    pub(crate) read_only: bool,
    pub(crate) flush: bool,
    broken: Option<DeviceError>,
}

impl Blk {
    /// Bring the disk up.
    pub(crate) fn new(device: Device<virtio::Block>) -> Result<Self, Step> {
        let opened = device
            .open(blk::DRIVER_FEATURES, QUEUE_SIZE)
            .map_err(|_| Step::Device)?;
        let mut config = [0; CONFIG_BYTES];
        let used = config
            .get_mut(..CONFIG_BYTES.min(opened.config as usize))
            .unwrap_or_default();
        let _ = device.config(used).map_err(|_| Step::Device)?;
        let mut limits = Config::read(&*used, opened.features)
            .and_then(|config| Limits::new(&config))
            .map_err(|_| Step::Device)?;
        // A buffer is up to a page here, and a chain has two besides data.
        if limits.max_segment_size < PAGE {
            return Err(Step::Device);
        }
        let room = opened.size.min(MOST_SEGMENTS as u32).saturating_sub(2);
        limits.max_segments = limits.max_segments.min(room);
        Ok(Blk {
            area: device.lend(AREA_PAGES)?,
            data: device.lend(DATA_PAGES)?,
            device,
            requests: [None; QUEUE_SIZE as usize],
            limits,
            read_only: opened.features & blk::FEATURE_RO != 0,
            flush: opened.features & blk::FEATURE_FLUSH != 0,
            broken: None,
        })
    }

    /// The data region, for HELLO.
    pub(crate) const fn data(&self) -> &Lent {
        &self.data
    }

    /// Reset the device, handing `abandoned` every request that dropped, and
    /// free its memory.
    pub(crate) fn stop(self, abandoned: &mut dyn FnMut(u64)) -> Result<Stopped, Stuck> {
        let stopped = self.device.close()?;
        for (id, _) in self.requests.into_iter().flatten() {
            abandoned(id);
        }
        self.area.memory.free(&stopped);
        self.data.memory.free(&stopped);
        Ok(stopped)
    }

    /// The bytes `request` moves, once it is one this disk takes.
    fn checked(&self, request: &Request) -> Result<u64, SubmitError> {
        let sectors_per_block = self.limits.block_size / blk::SECTOR_SIZE;
        if request.count == 0 {
            return Err(SubmitError::Empty);
        }
        if !request.count.is_multiple_of(sectors_per_block)
            || !request.sector.is_multiple_of(u64::from(sectors_per_block))
        {
            return Err(SubmitError::NotAligned);
        }
        let end = request.sector.checked_add(u64::from(request.count));
        if end.is_none_or(|end| end > self.limits.capacity) {
            return Err(SubmitError::OutOfRange);
        }
        let bytes = u64::from(request.count) * u64::from(blk::SECTOR_SIZE);
        let end = request.data_offset.checked_add(bytes);
        if end.is_none_or(|end| end > u64::from(PAGE) * DATA_PAGES as u64) {
            return Err(SubmitError::OutsideData);
        }
        Ok(bytes)
    }

    /// The request that `done` finished.
    fn finish(&mut self, done: Finished) -> Result<Completion, DeviceError> {
        let place = usize::try_from(done.token).unwrap_or(usize::MAX);
        let (id, bytes) = self
            .requests
            .get_mut(place)
            .and_then(Option::take)
            .ok_or(DeviceError::Bookkeeping)?;
        let byte = self.area.memory.read_u8(STATUSES as usize + place);
        let status = Status::from_byte(byte).map_err(DeviceError::Protocol)?;
        Ok(Completion {
            id,
            status,
            bytes: if status == Status::Ok { bytes } else { 0 },
        })
    }

    /// Note that the device is no more to be used.
    const fn fail<T>(&mut self, why: DeviceError) -> Result<T, DeviceError> {
        self.broken = Some(why);
        Err(why)
    }
}

impl Disk for Blk {
    fn submit(&mut self, request: &Request) -> Result<Accepted, SubmitError> {
        if self.broken.is_some() {
            return Err(SubmitError::Broken);
        }
        let (kind, bytes) = match request.op {
            Op::Flush if !self.flush => {
                return Ok(Accepted::Completed(Completion {
                    id: request.id,
                    status: Status::Ok,
                    bytes: 0,
                }));
            }
            Op::Flush => (RequestType::Flush, 0),
            Op::Write if self.read_only => return Err(SubmitError::ReadOnly),
            Op::Write => (RequestType::Out, self.checked(request)?),
            Op::Read => (RequestType::In, self.checked(request)?),
        };
        let place = self
            .requests
            .iter()
            .position(Option::is_none)
            .ok_or(SubmitError::QueueFull)?;
        let header = Header {
            kind,
            sector: if bytes == 0 { 0 } else { request.sector },
        };
        let header_at = place as u32 * HEADER_LEN;
        for (at, byte) in (header_at as usize..).zip(header.encode()) {
            self.area.memory.write_u8(at, byte);
        }
        let status_at = STATUSES + place as u32;
        self.area.memory.write_u8(status_at as usize, UNWRITTEN);

        let mut chain = [self.area.segment(header_at, HEADER_LEN, false); MOST_SEGMENTS];
        let mut count = 1;
        let mut put = |segment: Segment| {
            let to = chain.get_mut(count).ok_or(SubmitError::TooLarge)?;
            *to = segment;
            count += 1;
            Ok(())
        };
        let (mut at, end) = (request.data_offset, request.data_offset + bytes);
        while at < end {
            // `checked` put it all inside the region, so both fit.
            let offset = at as u32;
            let len = (PAGE - offset % PAGE).min((end - at) as u32);
            put(self.data.segment(offset, len, kind.device_writes_data()))?;
            at += u64::from(len);
        }
        put(self.area.segment(status_at, STATUS_LEN, true))?;
        if count as u32 > self.limits.max_segments + 2 {
            return Err(SubmitError::TooLarge);
        }
        let chain = chain.get(..count).unwrap_or_default();
        match self.device.submit(0, chain, place as u64) {
            Ok(()) => {}
            Err(Error::ShouldWait) => return Err(SubmitError::QueueFull),
            Err(_) => {
                self.broken = Some(DeviceError::Broken);
                return Err(SubmitError::Broken);
            }
        }
        if let Some(slot) = self.requests.get_mut(place) {
            *slot = Some((request.id, bytes));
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
        let Ok(count) = self.device.finished(0, asked) else {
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
            config_changed: count == 0,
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
