//! The card through queues the kernel holds (`docs/DMA-MEDIATION.md` §11).
//!
//! A receive buffer is one descriptor, the header and the frame after it, and
//! its number is its token. Every frame sent has the same header, of zeroes,
//! since no offload is ever agreed: one the device reads and nobody writes.

use ferrix_native_abi::queue::{COMPLETE_MOST, DEVICE_WRITES, FINISHED_BYTES, Finished, Segment};
use ferrix_netserve::Nic;
use ferrix_rt::Kernel;
use ferrix_rt::native::device::{Device, Interrupt};
use ferrix_rt::native::error::Error;
use ferrix_rt::native::pending::Protection;
use ferrix_rt::native::port::Port;
use ferrix_rt::native::vmo::{self, Vmo};
use ferrix_virtio::net::{self, Config, HEADER_LEN, Limits};
use ferrix_virtio::pci::STATUS_DEVICE_NEEDS_RESET;
use ferrix_virtio_net::{DeviceError, Event, Frame, SubmitError};

use crate::{
    KEY_INTERRUPT, PAGE, QUEUE_SIZE, RECEIVE_PAGES, SLOT_BYTES, Served, Step, TRANSMIT_PAGES,
    Window, fault,
};

/// The held queues, by the names the kernel has for them.
const RECEIVE: usize = 0;
const TRANSMIT: usize = 1;
/// Receive buffers, each of [`SLOT_BYTES`].
const BUFFERS: usize = RECEIVE_PAGES * PAGE / SLOT_BYTES as usize;
/// Bytes of the configuration looked at.
const CONFIG_BYTES: usize = net::CONFIG_LEN as usize;

/// Memory lent to the device, for as long as this process lives.
struct Lent {
    /// Kept so the mapping stays.
    _vmo: Vmo<Kernel>,
    /// The pin's name.
    slot: u32,
    window: Window,
}

impl Lent {
    fn new(device: &Device<Kernel>, pages: usize, read_only: bool) -> Result<Self, Step> {
        let len = pages * PAGE;
        let vmo = vmo::create(Kernel, len).map_err(|_| Step::Memory)?;
        let base = vmo
            .map(None, len, Protection::ReadWrite, 0)
            .map_err(|_| Step::Memory)?;
        let slot = device
            .queue_pin(&vmo, 0, len, read_only)
            .map_err(|_| Step::Memory)?;
        Ok(Lent {
            _vmo: vmo,
            slot,
            window: Window { base, len },
        })
    }
}

/// The card, driven through the kernel's calls.
pub(crate) struct Card {
    device: Device<Kernel>,
    interrupt: Interrupt<Kernel>,
    /// One header of zeroes.
    header: Lent,
    receive: Lent,
    transmit: Lent,
    /// Which receive buffers the device has.
    posted: [bool; BUFFERS],
    limits: Limits,
    mac: [u8; net::MAC_LEN],
    link_up: bool,
    broken: Option<DeviceError>,
    /// Whether a frame sent asked for [`fault`], in an armed build.
    fault_asked: bool,
}

impl Card {
    /// Turn the device on, lend it its memory and give it every receive
    /// buffer.
    pub(crate) fn new(device: Device<Kernel>, port: &Port<Kernel>) -> Result<Self, Step> {
        let interrupt = device.interrupt(0).map_err(|_| Step::Registers)?;
        interrupt
            .bind(port, KEY_INTERRUPT)
            .map_err(|_| Step::Registers)?;
        let opened = device
            .queue_open(net::DRIVER_FEATURES, QUEUE_SIZE)
            .map_err(|_| Step::Device)?;
        let mut config = [0; CONFIG_BYTES];
        let used = config
            .get_mut(..CONFIG_BYTES.min(opened.config as usize))
            .unwrap_or_default();
        let _ = device.queue_config(0, used).map_err(|_| Step::Device)?;
        let config = Config::read(&*used, opened.features).map_err(|_| Step::Device)?;
        let limits = Limits::new(&config, opened.features).map_err(|_| Step::Device)?;
        let mac = config.mac.ok_or(Step::Device)?;
        if limits.buffer_len > SLOT_BYTES || opened.size < 4 {
            return Err(Step::Device);
        }
        let mut card = Card {
            header: Lent::new(&device, 1, true)?,
            receive: Lent::new(&device, RECEIVE_PAGES, false)?,
            transmit: Lent::new(&device, TRANSMIT_PAGES, true)?,
            device,
            interrupt,
            posted: [false; BUFFERS],
            limits,
            mac,
            link_up: config.link_up(),
            broken: None,
            fault_asked: false,
        };
        let buffers = (opened.size as usize).min(BUFFERS);
        for buffer in 0..buffers {
            card.post(buffer as u16).map_err(|_| Step::Device)?;
        }
        Ok(card)
    }

    /// Note that the device is no more to be used.
    const fn fail<T>(&mut self, why: DeviceError) -> Result<T, DeviceError> {
        self.broken = Some(why);
        Err(why)
    }

    /// Give the device receive buffer `buffer`.
    fn post(&mut self, buffer: u16) -> Result<(), DeviceError> {
        let Some(posted @ false) = self.posted.get_mut(usize::from(buffer)) else {
            return self.fail(DeviceError::Bookkeeping);
        };
        *posted = true;
        let segment = Segment {
            slot: self.receive.slot,
            offset: u32::from(buffer) * SLOT_BYTES,
            len: SLOT_BYTES,
            flags: DEVICE_WRITES,
        };
        // Never more than the queue has entries, so there is always room.
        match self
            .device
            .queue_submit(RECEIVE, &[segment.to_bytes()], u64::from(buffer))
        {
            Ok(()) => Ok(()),
            Err(_) => self.fail(DeviceError::Broken),
        }
    }

    /// [`Nic::submit`].
    fn hand_over(&mut self, frame: &Frame) -> Result<(), SubmitError> {
        if self.broken.is_some() {
            return Err(SubmitError::Broken);
        }
        if frame.len == 0 {
            return Err(SubmitError::Empty);
        }
        if frame.len > self.limits.frame_capacity {
            return Err(SubmitError::TooLong);
        }
        let offset = u32::try_from(frame.offset).map_err(|_| SubmitError::OutsideData)?;
        let header = Segment {
            slot: self.header.slot,
            offset: 0,
            len: HEADER_LEN,
            flags: 0,
        };
        // A ring slot is half a page, so a frame crosses none.
        let data = Segment {
            slot: self.transmit.slot,
            offset,
            len: frame.len,
            flags: 0,
        };
        let chain = [header.to_bytes(), data.to_bytes()];
        match self.device.queue_submit(TRANSMIT, &chain, frame.id) {
            Ok(()) => Ok(()),
            Err(Error::ShouldWait) => Err(SubmitError::QueueFull),
            Err(Error::AccessDenied) => Err(SubmitError::OutsideData),
            Err(_) => {
                self.broken = Some(DeviceError::Broken);
                Err(SubmitError::Broken)
            }
        }
    }

    /// [`Nic::drain`].
    fn take(&mut self, out: &mut [Event], room: usize) -> Result<usize, DeviceError> {
        // Before the look, so that one that finishes during it interrupts
        // again.
        let _ = self.interrupt.ack();
        if let Some(why) = self.broken {
            return Err(why);
        }
        let mut events = self.received(out, room)?;
        let rest = out.get_mut(events..).unwrap_or_default();
        events += self.sent(rest)?;
        if events == 0 {
            // An interrupt with nothing finished says something else.
            match self.device.queue_config(0, &mut []) {
                Ok(status) if status & STATUS_DEVICE_NEEDS_RESET == 0 => {}
                Ok(_) => return self.fail(DeviceError::NeedsReset),
                Err(_) => return self.fail(DeviceError::Broken),
            }
        }
        Ok(events)
    }

    /// Fill `done` with what the device finished on `queue`; how many.
    fn finished(
        &mut self,
        queue: usize,
        done: &mut [[u8; FINISHED_BYTES]],
    ) -> Result<usize, DeviceError> {
        match self.device.queue_complete(queue, done) {
            Ok(count) => Ok(count),
            Err(_) => self.fail(DeviceError::Broken),
        }
    }

    /// Frames that arrived, at most `room`.
    fn received(&mut self, out: &mut [Event], room: usize) -> Result<usize, DeviceError> {
        let room = room.min(out.len());
        let mut events = 0;
        let mut bytes = [[0; FINISHED_BYTES]; COMPLETE_MOST];
        while events < room {
            let most = (room - events).min(COMPLETE_MOST);
            let asked = bytes.get_mut(..most).unwrap_or_default();
            let count = self.finished(RECEIVE, asked)?;
            for done in bytes.iter().take(count) {
                let done = Finished::from_bytes(*done);
                let buffer = u16::try_from(done.token).unwrap_or(u16::MAX);
                let Some(posted @ true) = self.posted.get_mut(usize::from(buffer)) else {
                    return self.fail(DeviceError::Bookkeeping);
                };
                *posted = false;
                let len = done.written.saturating_sub(HEADER_LEN);
                if len == 0 || len > self.limits.frame_capacity {
                    // No frame of this link's: the buffer goes back.
                    self.post(buffer)?;
                    continue;
                }
                if let Some(to) = out.get_mut(events) {
                    *to = Event::Received {
                        buffer,
                        offset: u64::from(buffer) * u64::from(SLOT_BYTES) + u64::from(HEADER_LEN),
                        len,
                    };
                    events += 1;
                }
            }
            if count < most {
                break;
            }
        }
        Ok(events)
    }

    /// Frames that were sent, as many as `out` has room for.
    fn sent(&mut self, out: &mut [Event]) -> Result<usize, DeviceError> {
        let mut events = 0;
        let mut bytes = [[0; FINISHED_BYTES]; COMPLETE_MOST];
        while events < out.len() {
            let most = (out.len() - events).min(COMPLETE_MOST);
            let asked = bytes.get_mut(..most).unwrap_or_default();
            let count = self.finished(TRANSMIT, asked)?;
            for (to, done) in out.iter_mut().skip(events).zip(bytes.iter().take(count)) {
                let id = Finished::from_bytes(*done).token;
                *to = Event::Sent { id };
            }
            events += count;
            if count < most {
                break;
            }
        }
        Ok(events)
    }
}

impl Nic for Card {
    fn submit(&mut self, frame: &Frame) -> Result<(), SubmitError> {
        self.hand_over(frame)
    }

    fn release(&mut self, buffer: u16) -> Result<(), DeviceError> {
        self.post(buffer)
    }

    fn drain(&mut self, out: &mut [Event], receive_room: usize) -> Result<usize, DeviceError> {
        self.take(out, receive_room)
    }

    fn write_transmit(&mut self, offset: u64, frame: &[u8]) {
        if fault::asked(frame) {
            self.fault_asked = true;
        }
        self.transmit.window.write(offset, frame);
    }

    fn read_receive(&self, offset: u64, out: &mut [u8]) {
        self.receive.window.read(offset, out);
    }

    fn transmit_slot(&self, index: u32) -> (u64, u32) {
        (u64::from(index) * u64::from(SLOT_BYTES), SLOT_BYTES)
    }
}

impl Served for Card {
    fn interface(&self) -> ([u8; net::MAC_LEN], u32, bool) {
        (self.mac, u32::from(self.limits.mtu), self.link_up)
    }

    fn fault_asked(&self) -> bool {
        self.fault_asked
    }

    fn stop(self) -> bool {
        self.device.queue_close().is_ok()
    }
}
