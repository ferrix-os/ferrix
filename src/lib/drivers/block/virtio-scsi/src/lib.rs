//! A virtio-scsi driver for one volume, as logic over a transport and DMA memory it is
//! handed: bring-up, one command at a time, polled, and the sector session it serves.
//!
//! It exists for a machine whose data disk is a LUN behind virtio-scsi and whose guest
//! may route it no interrupt (`docs/ORACLE.md`). It is not a SCSI layer: no scan, no
//! tagged queueing, no CDB from a client.
//!
//! # A volume is named before it is written
//!
//! The disk beside the volume may be another system's. So a [`Volume`] says where it is
//! -- target, LUN, the LUN's capacity, its extent and its 32-byte id -- and
//! [`Driver::open`] reads the capacity and the header the volume begins with and refuses
//! any difference. No write command is built before that, and none ever for a sector
//! outside the volume or in its header.
//!
//! # Durability
//!
//! [`Driver::flush`] is SYNCHRONIZE CACHE. A LUN that answers it as an unknown command is
//! taken only if its caching page says it writes through and honours FUA; every write then
//! carries FUA, and a flush has nothing left to do.
//!
//! # A device that failed is not used again
//!
//! After a timeout the device may still own the buffers, and after a malformed answer
//! nothing it says is worth reading. Every such [`Error`] is kept, and each later command
//! answers it without touching the device. The process resets it and ends.

#![no_std]
#![cfg_attr(not(test), forbid(unsafe_code))]

pub mod lun;
mod volume;

pub use volume::{CONFIG_BYTES, HEADER_SECTORS, Volume};

use ferrix_virtio::pci::{self, CommonConfig, QueueAddresses};
use ferrix_virtio::{Buffer, DeviceConfig, Layout, QueueMemory, SplitQueue};

/// Bytes in a sector, the only block size taken.
pub const SECTOR: usize = 512;
/// The largest message of a session: a write's operation, sector and data.
pub const MESSAGE: usize = 5 + SECTOR;
/// Bytes of request memory: one request, one response and one sector.
pub const AREA_BYTES: usize = PAYLOAD + SECTOR;
/// How long a command may take.
pub const PATIENCE_NANOS: u64 = 5_000_000_000;

/// The request queue: 0 is control and 1 events, neither used.
const QUEUE: u16 = 2;
/// Descriptors in it: a command takes at most three.
const QUEUE_SIZE: u16 = 8;
/// Status reads a reset is given.
const RESET_POLLS: u32 = 100_000;
/// `struct virtio_scsi_config`, to the end of `max_lun`.
const CONFIG_LEN: u32 = 36;
/// `num_queues`, the request queues alone.
const CONFIG_NUM_QUEUES: u32 = 0;
/// `sense_size` and `cdb_size`, whose defaults the layouts below are for.
const CONFIG_SENSE_SIZE: u32 = 20;
const CONFIG_CDB_SIZE: u32 = 24;
/// The command request header: LUN, tag, three attribute bytes and the CDB.
pub const REQUEST_BYTES: usize = 19 + 32;
/// Where the CDB is in it.
pub const CDB: usize = 19;
/// The command response: four fields and the sense data.
pub const RESPONSE_BYTES: usize = 12 + SENSE_BYTES;
/// Bytes of sense data in it.
pub const SENSE_BYTES: usize = 96;
/// Where each is in the request memory.
const REQUEST: usize = 0;
const RESPONSE: usize = 64;
const PAYLOAD: usize = 512;

/// `READ CAPACITY(10)`'s answer.
const CAPACITY_BYTES: usize = 8;
/// A mode parameter header and one caching page.
const CACHE_PAGE_BYTES: usize = 24;
/// How often a unit attention is answered with the question again.
const ATTENTIONS: usize = 4;

/// SCSI statuses and sense keys.
const CHECK_CONDITION: u8 = 2;
const ILLEGAL_REQUEST: u8 = 5;
const UNIT_ATTENTION: u8 = 6;

/// The device beside its registers: its doorbell, and the clock its patience is read on.
pub trait Transport: CommonConfig + DeviceConfig {
    /// Ring queue `queue`'s doorbell, whose `queue_notify_off` is `notify_off`.
    fn notify(&mut self, queue: u16, notify_off: u16);
    /// Nanoseconds on a clock that never goes back, or `None` if it cannot be read.
    fn now(&self) -> Option<u64>;
    /// Let another program run: nothing has come back yet.
    fn relax(&self);
}

/// Memory the device reads and writes, in one run of device addresses.
pub trait Area {
    /// The device address of its first byte.
    fn address(&self) -> u64;
    /// The byte at `offset`, below what the driver asked for.
    fn read_u8(&self, offset: usize) -> u8;
    /// Write it.
    fn write_u8(&mut self, offset: usize, value: u8);
}

/// Why the driver stopped. The discriminant is the process's exit status.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(i32)]
pub enum Error {
    /// The device would not agree to virtio 1.
    Negotiate = 70,
    /// Its configuration is not one these layouts are for.
    Config = 71,
    /// Its request queue could not be set up.
    Queue = 72,
    /// It would not start.
    Start = 73,
    /// A command before [`Driver::open`], or a second open: this driver's own fault.
    Order = 74,
    /// A sector outside the volume, or a write to its header: this driver's own fault.
    Extent = 75,
    /// The clock could not be read.
    Clock = 76,
    /// A command did not come back.
    Timeout = 77,
    /// The device broke the queue's rules, or asked for a reset.
    Transport = 78,
    /// A response cut short, or the target could not be reached.
    Response = 79,
    /// The LUN refused a command.
    Refused = 81,
    /// A command moved another number of bytes than asked.
    Residue = 82,
    /// The LUN is not of the capacity or block size named.
    Capacity = 83,
    /// The volume's header is not the one named.
    Header = 84,
    /// The LUN neither flushes nor writes through.
    Volatile = 86,
}

/// Where a driver is in its one life.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    /// The device has not been touched.
    New,
    /// The volume is the one named.
    Open,
    /// The device is not used again.
    Failed(Error),
}

/// What a command that reached the LUN came to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Answer {
    Good,
    /// The LUN has something to say first; asked again it answers.
    Attention,
    /// It has no such command.
    Unknown,
}

/// The commands built here: there are no others.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Command {
    Capacity,
    CachePage,
    Read(u32),
    Write { at: u32, through: bool },
    Flush,
}

impl Command {
    /// Its CDB, padded as the device's `cdb_size` has it.
    fn cdb(self) -> [u8; 32] {
        let mut cdb = [0; 32];
        let (operation, flags, at) = match self {
            Command::Capacity => (0x25, 0, 0),
            // MODE SENSE(6): no block descriptors, the current caching page.
            Command::CachePage => {
                cdb[..6].copy_from_slice(&[0x1a, 8, 8, 0, CACHE_PAGE_BYTES as u8, 0]);
                return cdb;
            }
            Command::Read(at) => (0x28, 0, at),
            Command::Write { at, through } => (0x2a, u8::from(through) << 3, at),
            Command::Flush => (0x35, 0, 0),
        };
        cdb[0] = operation;
        cdb[1] = flags;
        cdb[2..6].copy_from_slice(&at.to_be_bytes());
        cdb[8] = u8::from(matches!(self, Command::Read(_) | Command::Write { .. }));
        cdb
    }

    /// Bytes the device writes into the payload.
    fn answers(self) -> usize {
        match self {
            Command::Capacity => CAPACITY_BYTES,
            Command::CachePage => CACHE_PAGE_BYTES,
            Command::Read(_) => SECTOR,
            Command::Write { .. } | Command::Flush => 0,
        }
    }
}

/// The driver: the device, its request queue in `Q`, its request memory `A`, and the
/// volume it serves.
#[derive(Debug)]
pub struct Driver<T, Q, A> {
    transport: T,
    queue: SplitQueue<Q>,
    area: A,
    volume: Volume,
    notify_off: u16,
    tag: u64,
    through: bool,
    state: State,
}

impl<T: Transport, Q: QueueMemory, A: Area> Driver<T, Q, A> {
    /// Bytes the queue's memory must hold, in one run of device addresses.
    ///
    /// # Errors
    ///
    /// [`Error::Queue`], never for the size used here.
    pub fn queue_bytes() -> Result<usize, Error> {
        Ok(Self::layout()?.total_size)
    }

    fn layout() -> Result<Layout, Error> {
        Layout::for_size(QUEUE_SIZE).map_err(|_| Error::Queue)
    }

    /// A driver over a device not yet touched. `rings` holds [`Driver::queue_bytes`] and
    /// `area` [`AREA_BYTES`].
    ///
    /// # Errors
    ///
    /// [`Error::Queue`], never for the size used here.
    pub fn new(transport: T, rings: Q, area: A, volume: Volume) -> Result<Self, Error> {
        Ok(Driver {
            transport,
            queue: SplitQueue::new(Self::layout()?, rings),
            area,
            volume,
            notify_off: 0,
            tag: 0,
            through: false,
            state: State::New,
        })
    }

    /// Bring the device up, once, its queue being at device address `rings`, and make sure the
    /// volume is the one named.
    ///
    /// # Errors
    ///
    /// [`Error`]; nothing has been written to any LUN.
    pub fn open(&mut self, rings: u64) -> Result<(), Error> {
        match self.state {
            State::New => {}
            State::Open => return Err(Error::Order),
            State::Failed(error) => return Err(error),
        }
        let opened = self.bring_up(rings).and_then(|()| self.identify());
        self.keep(opened)?;
        self.state = State::Open;
        Ok(())
    }

    fn bring_up(&mut self, rings: u64) -> Result<(), Error> {
        let version = pci::FEATURE_VERSION_1;
        let device = &mut self.transport;
        let _ =
            pci::negotiate(device, version, version, RESET_POLLS).map_err(|_| Error::Negotiate)?;
        if device.config_len() < CONFIG_LEN
            || device.config_read32(CONFIG_NUM_QUEUES) == 0
            || device.config_read32(CONFIG_SENSE_SIZE) != SENSE_BYTES as u32
            || device.config_read32(CONFIG_CDB_SIZE) != 32
        {
            return Err(Error::Config);
        }
        let layout = *self.queue.layout();
        let addresses = QueueAddresses {
            descriptors: rings + layout.descriptor_table as u64,
            driver: rings + layout.available_ring as u64,
            device: rings + layout.used_ring as u64,
        };
        self.queue.set_interrupts_suppressed(true);
        self.notify_off = pci::activate_queue(device, QUEUE, QUEUE_SIZE, addresses, pci::NO_VECTOR)
            .map_err(|_| Error::Queue)?
            .notify_off;
        pci::driver_ok(device).map_err(|_| Error::Start)
    }

    fn identify(&mut self) -> Result<(), Error> {
        let mut answer = [0; CAPACITY_BYTES];
        self.settle(Command::Capacity)?;
        self.take(&mut answer);
        let [a, b, c, d, block @ ..] = answer;
        let sectors = u64::from(u32::from_be_bytes([a, b, c, d])) + 1;
        if sectors != self.volume.capacity() || block != (SECTOR as u32).to_be_bytes() {
            return Err(Error::Capacity);
        }
        let mut header = [0; SECTOR];
        self.settle(Command::Read(self.volume.header_at()))?;
        self.take(&mut header);
        if header != self.volume.header() {
            return Err(Error::Header);
        }
        if self.ask(Command::Flush)? == Answer::Good {
            return Ok(());
        }
        let mut page = [0; CACHE_PAGE_BYTES];
        self.settle(Command::CachePage)?;
        self.take(&mut page);
        if !writes_through(&page) {
            return Err(Error::Volatile);
        }
        self.through = true;
        Ok(())
    }

    /// Read `sector` of the volume, counted from after its header.
    ///
    /// # Errors
    ///
    /// [`Error`]; the driver is of no more use.
    pub fn read(&mut self, sector: u64, into: &mut [u8; SECTOR]) -> Result<(), Error> {
        self.ready()?;
        let at = self.volume.sector(sector).ok_or(Error::Extent);
        let read = at.and_then(|at| self.expect(Command::Read(at)));
        self.keep(read)?;
        self.take(into);
        Ok(())
    }

    /// Write `sector` of the volume, counted from after its header.
    ///
    /// # Errors
    ///
    /// As [`Driver::read`].
    pub fn write(&mut self, sector: u64, from: &[u8; SECTOR]) -> Result<(), Error> {
        self.ready()?;
        for (index, byte) in from.iter().enumerate() {
            self.area.write_u8(PAYLOAD + index, *byte);
        }
        let through = self.through;
        let at = self.volume.sector(sector).ok_or(Error::Extent);
        let written = at.and_then(|at| self.expect(Command::Write { at, through }));
        self.keep(written)
    }

    /// Make every write answered so far durable.
    ///
    /// # Errors
    ///
    /// As [`Driver::read`].
    pub fn flush(&mut self) -> Result<(), Error> {
        self.ready()?;
        if self.through {
            return Ok(());
        }
        let flushed = self.expect(Command::Flush);
        self.keep(flushed)
    }

    /// Answer one message of a session in place, and say how long the answer is.
    ///
    /// Read is `1`, a little-endian sector; write `2`, sector, data; flush `3`, zero. The
    /// answer is `0`, with the data for a read, or `1` for a message that is none of these
    /// or names a sector the volume has not.
    ///
    /// # Errors
    ///
    /// As [`Driver::read`]: the device's failure, never the client's.
    pub fn serve(&mut self, message: &mut [u8; MESSAGE], len: usize) -> Result<usize, Error> {
        let [operation, a, b, c, d, data @ ..] = &*message;
        let sector = u64::from(u32::from_le_bytes([*a, *b, *c, *d]));
        let inside = self.volume.sector(sector).is_some();
        let answer = match (*operation, len) {
            (1, 5) if inside => {
                let mut read = [0; SECTOR];
                self.read(sector, &mut read)?;
                message[1..=SECTOR].copy_from_slice(&read);
                1 + SECTOR
            }
            (2, MESSAGE) if inside => {
                self.write(sector, data)?;
                1
            }
            (3, 5) if sector == 0 => {
                self.flush()?;
                1
            }
            _ => {
                message[0] = 1;
                return Ok(1);
            }
        };
        message[0] = 0;
        Ok(answer)
    }

    /// Take it apart: the device, to reset, and the memory it may own until then.
    pub fn into_parts(self) -> (T, Q, A) {
        (self.transport, self.queue.into_memory(), self.area)
    }

    /// Whether the volume may be used: it is known, and nothing has failed.
    fn ready(&self) -> Result<(), Error> {
        match self.state {
            State::New => Err(Error::Order),
            State::Open => Ok(()),
            State::Failed(error) => Err(error),
        }
    }

    /// Remember what ended its use.
    fn keep(&mut self, result: Result<(), Error>) -> Result<(), Error> {
        if let Err(error) = result {
            self.state = State::Failed(error);
        }
        result
    }

    /// Copy what the last command answered.
    fn take(&self, into: &mut [u8]) {
        for (index, byte) in into.iter_mut().enumerate() {
            *byte = self.area.read_u8(PAYLOAD + index);
        }
    }

    /// Issue `command`, which the LUN must do. A unit attention is a failure here: a LUN
    /// that was reset may have lost writes it had answered and not yet made durable, and
    /// a flush asked again would hide that.
    fn expect(&mut self, command: Command) -> Result<(), Error> {
        done(self.issue(command)?)
    }

    /// [`Driver::expect`] while the volume is being opened: as [`Driver::ask`].
    fn settle(&mut self, command: Command) -> Result<(), Error> {
        done(self.ask(command)?)
    }

    /// Issue `command`, and again while the LUN answers with a unit attention: a reset
    /// or a change it reports once, having done nothing. Only before the first write.
    fn ask(&mut self, command: Command) -> Result<Answer, Error> {
        for _ in 1..ATTENTIONS {
            let answer = self.issue(command)?;
            if answer != Answer::Attention {
                return Ok(answer);
            }
        }
        self.issue(command)
    }

    fn issue(&mut self, command: Command) -> Result<Answer, Error> {
        self.tag = self.tag.wrapping_add(1);
        let mut request = [0; REQUEST_BYTES];
        request[..8].copy_from_slice(&self.volume.lun());
        request[8..16].copy_from_slice(&self.tag.to_le_bytes());
        request[CDB..].copy_from_slice(&command.cdb());
        for (index, byte) in request.iter().enumerate() {
            self.area.write_u8(REQUEST + index, *byte);
        }
        // What the device does not write must not read as a success.
        for index in 0..RESPONSE_BYTES {
            self.area.write_u8(RESPONSE + index, 0xff);
        }
        let base = self.area.address();
        let answers = command.answers();
        let header = Buffer::readable(base + REQUEST as u64, REQUEST_BYTES as u32);
        let response = Buffer::writable(base + RESPONSE as u64, RESPONSE_BYTES as u32);
        let payload = base + PAYLOAD as u64;
        let head = match command {
            Command::Write { .. } => {
                let data = Buffer::readable(payload, SECTOR as u32);
                self.queue.add_chain(&[header, data, response])
            }
            Command::Flush => self.queue.add_chain(&[header, response]),
            _ => {
                let data = Buffer::writable(payload, answers as u32);
                self.queue.add_chain(&[header, response, data])
            }
        }
        .map_err(|_| Error::Transport)?;
        self.transport.notify(QUEUE, self.notify_off);
        let written = self.wait(head)?;
        self.judge(command, written)
    }

    /// Wait for the chain at `head`, and answer how many bytes the device says it wrote.
    fn wait(&mut self, head: u16) -> Result<usize, Error> {
        let start = self.transport.now().ok_or(Error::Clock)?;
        let deadline = start.saturating_add(PATIENCE_NANOS);
        loop {
            let used = self.queue.take_used().map_err(|_| Error::Transport)?;
            let status = self.transport.read8(pci::DEVICE_STATUS);
            if status & (pci::STATUS_DEVICE_NEEDS_RESET | pci::STATUS_FAILED) != 0 {
                return Err(Error::Transport);
            }
            if let Some(used) = used {
                if used.head != head {
                    return Err(Error::Transport);
                }
                return usize::try_from(used.written).map_err(|_| Error::Transport);
            }
            if self.transport.now().ok_or(Error::Clock)? >= deadline {
                return Err(Error::Timeout);
            }
            self.transport.relax();
        }
    }

    fn judge(&self, command: Command, written: usize) -> Result<Answer, Error> {
        let byte = |at: usize| self.area.read_u8(RESPONSE + at);
        let word = |at| u32::from_le_bytes([byte(at), byte(at + 1), byte(at + 2), byte(at + 3)]);
        let (sense_len, residue, status, response) = (word(0), word(4), byte(10), byte(11));
        if written < RESPONSE_BYTES || response != 0 {
            return Err(Error::Response);
        }
        if status != 0 {
            let sense = core::array::from_fn(|at| byte(12 + at));
            let sensed =
                usize::try_from(sense_len).is_ok_and(|len| (14..=SENSE_BYTES).contains(&len));
            if status != CHECK_CONDITION || !sensed {
                return Err(Error::Refused);
            }
            return refusal(&sense).ok_or(Error::Refused);
        }
        // A device may count a write's data among what it wrote; nothing here reads it.
        let whole = RESPONSE_BYTES + command.answers();
        let counted = matches!(command, Command::Write { .. }) && written == whole + SECTOR;
        if sense_len != 0 || residue != 0 || (written != whole && !counted) {
            return Err(Error::Residue);
        }
        Ok(Answer::Good)
    }
}

/// A command the LUN did, or was to do.
fn done(answer: Answer) -> Result<(), Error> {
    match answer {
        Answer::Good => Ok(()),
        Answer::Attention | Answer::Unknown => Err(Error::Refused),
    }
}

/// What a CHECK CONDITION's current, fixed-format sense data says, if it is one of the
/// two answers taken.
fn refusal(sense: &[u8; 14]) -> Option<Answer> {
    if sense[0] & 0x7f != 0x70 {
        return None;
    }
    match (sense[2] & 15, sense[7] >= 6, sense[12], sense[13]) {
        (UNIT_ATTENTION, ..) => Some(Answer::Attention),
        // INVALID COMMAND OPERATION CODE.
        (ILLEGAL_REQUEST, true, 0x20, 0) => Some(Answer::Unknown),
        _ => None,
    }
}

/// Whether `page` is a whole mode header and one caching page of a LUN that is writable,
/// honours FUA (DPOFUA) and has its write cache off (WCE).
const fn writes_through(page: &[u8; CACHE_PAGE_BYTES]) -> bool {
    page[0] == CACHE_PAGE_BYTES as u8 - 1
        && page[1] == 0
        && page[2] & 0x90 == 0x10
        && page[3] == 0
        && page[4] & 0x7f == 8
        && page[5] == 18
        && page[6] & 4 == 0
}

#[cfg(test)]
mod tests;
