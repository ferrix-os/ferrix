//! The driver against a LUN that behaves, and one that lies.

extern crate std;

use core::cell::{Cell, RefCell};
use std::rc::Rc;
use std::vec::Vec;
use std::{format, vec};

use ferrix_virtio::{Descriptor, SplitQueueDevice};

use super::*;

const RINGS: u64 = 0x1_0000;
const AREA: u64 = 0x2_0000;
const CAPACITY: u32 = 4096;
const FIRST: u32 = 1024;
const LENGTH: u32 = 64;
const ID: [u8; 32] = [7; 32];

#[derive(Clone)]
struct Memory(Rc<RefCell<Vec<u8>>>);

impl Memory {
    fn new(len: usize) -> Memory {
        Memory(Rc::new(RefCell::new(vec![0; len])))
    }
}

// SAFETY: a `Vec` longer than the layout, stepped by one side at a time.
unsafe impl QueueMemory for Memory {
    fn read_u8(&self, offset: usize) -> u8 {
        self.0.borrow()[offset]
    }
    fn write_u8(&mut self, offset: usize, value: u8) {
        self.0.borrow_mut()[offset] = value;
    }
    fn read_u16(&self, offset: usize) -> u16 {
        u16::from_le_bytes([
            QueueMemory::read_u8(self, offset),
            QueueMemory::read_u8(self, offset + 1),
        ])
    }
    fn write_u16(&mut self, offset: usize, value: u16) {
        let [low, high] = value.to_le_bytes();
        QueueMemory::write_u8(self, offset, low);
        QueueMemory::write_u8(self, offset + 1, high);
    }
    fn barrier(&self) {}
}

impl Area for Memory {
    fn address(&self) -> u64 {
        AREA
    }
    fn read_u8(&self, offset: usize) -> u8 {
        self.0.borrow()[offset]
    }
    fn write_u8(&mut self, offset: usize, value: u8) {
        self.0.borrow_mut()[offset] = value;
    }
}

/// How the LUN departs from doing what it is told.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Fault {
    None,
    Silent,
    NeedsReset,
    OtherHead,
    Short,
    Unreachable,
    Residue,
    Busy,
}

struct Lun {
    queue: SplitQueueDevice<Memory>,
    area: Memory,
    disk: Vec<u8>,
    /// Every CDB it was given.
    seen: Vec<[u8; 10]>,
    attentions: u32,
    flushes: bool,
    page: [u8; CACHE_PAGE_BYTES],
    fault: Fault,
    counts_writes: bool,
    status: u8,
}

impl Lun {
    fn sense(&mut self, key: u8, code: u8) -> u8 {
        let mut sense = [0; 18];
        sense[0] = 0x70;
        sense[2] = key;
        sense[7] = 10;
        sense[12] = code;
        self.put(RESPONSE + 12, &sense);
        self.put(RESPONSE, &18_u32.to_le_bytes());
        CHECK_CONDITION
    }

    fn put(&mut self, at: usize, bytes: &[u8]) {
        self.area.0.borrow_mut()[at..at + bytes.len()].copy_from_slice(bytes);
    }

    fn get(&self, at: usize, len: usize) -> Vec<u8> {
        self.area.0.borrow()[at..at + len].to_vec()
    }

    fn step(&mut self) {
        let head = self.queue.next_chain().unwrap().expect("a chain");
        let mut chain = [Descriptor {
            address: 0,
            len: 0,
            flags: 0,
            next: 0,
        }; 8];
        let count = self.queue.read_chain(head, &mut chain).unwrap();
        let chain = &chain[..count];
        assert_eq!(chain[0].address, AREA + REQUEST as u64);
        assert_eq!(chain[0].len as usize, REQUEST_BYTES);
        assert!(!chain[0].is_device_writable());
        let request = self.get(REQUEST, REQUEST_BYTES);
        assert_eq!(request[..8], [1, 1, 0x40, 1, 0, 0, 0, 0]);
        let cdb: [u8; 10] = request[CDB..CDB + 10].try_into().unwrap();
        self.seen.push(cdb);
        self.put(RESPONSE, &[0; RESPONSE_BYTES]);
        let at = u32::from_be_bytes([cdb[2], cdb[3], cdb[4], cdb[5]]) as usize * SECTOR;
        let mut written = RESPONSE_BYTES;
        let readable = chain[1..].iter().filter(|part| !part.is_device_writable());
        assert_eq!(readable.count(), usize::from(cdb[0] == 0x2a));
        let status = if self.attentions > 0 {
            self.attentions -= 1;
            self.sense(UNIT_ATTENTION, 0x29)
        } else {
            match cdb[0] {
                0x25 => {
                    let mut answer = [0; 8];
                    let last = (self.disk.len() / SECTOR - 1) as u32;
                    answer[..4].copy_from_slice(&last.to_be_bytes());
                    answer[4..].copy_from_slice(&512_u32.to_be_bytes());
                    self.put(PAYLOAD, &answer);
                    written += 8;
                    0
                }
                0x28 => {
                    let sector = self.disk[at..at + SECTOR].to_vec();
                    self.put(PAYLOAD, &sector);
                    written += SECTOR;
                    0
                }
                0x2a => {
                    let sector = self.get(PAYLOAD, SECTOR);
                    self.disk[at..at + SECTOR].copy_from_slice(&sector);
                    if self.counts_writes {
                        written += SECTOR;
                    }
                    0
                }
                0x35 if self.flushes => 0,
                0x1a => {
                    let page = self.page;
                    self.put(PAYLOAD, &page);
                    written += page.len();
                    0
                }
                _ => self.sense(ILLEGAL_REQUEST, 0x20),
            }
        };
        self.put(RESPONSE + 10, &[status]);
        let mut done = head;
        match self.fault {
            Fault::None => {}
            Fault::Silent => return,
            Fault::NeedsReset => self.status |= pci::STATUS_DEVICE_NEEDS_RESET,
            Fault::OtherHead => done = (head + 1) % QUEUE_SIZE,
            Fault::Short => written = RESPONSE_BYTES - 1,
            Fault::Unreachable => self.put(RESPONSE + 11, &[3]),
            Fault::Residue => self.put(RESPONSE + 4, &[1]),
            Fault::Busy => self.put(RESPONSE + 10, &[8]),
        }
        self.queue.complete(done, written as u32).unwrap();
    }
}

#[derive(Clone)]
struct Device {
    lun: Rc<RefCell<Lun>>,
    now: Rc<Cell<u64>>,
    config: [u32; 9],
    features: u32,
    selected: u32,
}

impl CommonConfig for Device {
    fn read8(&self, offset: u32) -> u8 {
        assert_eq!(offset, pci::DEVICE_STATUS);
        self.lun.borrow().status
    }
    fn read16(&self, offset: u32) -> u16 {
        match offset {
            pci::QUEUE_SIZE => 128,
            pci::QUEUE_MSIX_VECTOR => pci::NO_VECTOR,
            _ => 0,
        }
    }
    fn read32(&self, offset: u32) -> u32 {
        assert_eq!(offset, pci::DEVICE_FEATURE);
        if self.selected == 1 { self.features } else { 0 }
    }
    fn write8(&mut self, offset: u32, value: u8) {
        assert_eq!(offset, pci::DEVICE_STATUS);
        self.lun.borrow_mut().status = value;
    }
    fn write16(&mut self, _: u32, _: u16) {}
    fn write32(&mut self, offset: u32, value: u32) {
        if offset == pci::DEVICE_FEATURE_SELECT {
            self.selected = value;
        }
    }
}

impl DeviceConfig for Device {
    fn config_len(&self) -> u32 {
        36
    }
    fn config_read8(&self, _: u32) -> u8 {
        0
    }
    fn config_read16(&self, _: u32) -> u16 {
        0
    }
    fn config_read32(&self, offset: u32) -> u32 {
        self.config[offset as usize / 4]
    }
}

impl Transport for Device {
    fn notify(&mut self, queue: u16, _: u16) {
        assert_eq!(queue, QUEUE);
        self.lun.borrow_mut().step();
    }
    fn now(&self) -> Option<u64> {
        Some(self.now.get())
    }
    fn relax(&self) {
        self.now.set(self.now.get() + PATIENCE_NANOS / 4);
    }
}

type Fake = Driver<Device, Memory, Memory>;

fn config() -> [u8; CONFIG_BYTES] {
    let mut config = [0; CONFIG_BYTES];
    config[..10].copy_from_slice(b"FXVOL001\x01\x01");
    config[16..24].copy_from_slice(&u64::from(CAPACITY).to_le_bytes());
    config[24..32].copy_from_slice(&u64::from(FIRST).to_le_bytes());
    config[32..40].copy_from_slice(&u64::from(LENGTH).to_le_bytes());
    config[40..].copy_from_slice(&ID);
    config
}

/// A driver not yet open, and its device.
fn made(change: impl FnOnce(&mut Lun)) -> (Fake, Device) {
    let volume = Volume::parse(&config()).unwrap();
    let rings = Memory::new(Fake::queue_bytes().unwrap());
    let area = Memory::new(AREA_BYTES);
    let mut disk = vec![0; CAPACITY as usize * SECTOR];
    let header = FIRST as usize * SECTOR;
    disk[header..header + SECTOR].copy_from_slice(&volume.header());
    let mut page = [0; CACHE_PAGE_BYTES];
    page[..7].copy_from_slice(&[23, 0, 0x10, 0, 8, 18, 0]);
    let layout = Layout::for_size(QUEUE_SIZE).unwrap();
    let mut lun = Lun {
        queue: SplitQueueDevice::new(layout, rings.clone()),
        area: area.clone(),
        disk,
        seen: Vec::new(),
        attentions: 0,
        flushes: true,
        page,
        fault: Fault::None,
        counts_writes: false,
        status: 0,
    };
    change(&mut lun);
    let device = Device {
        lun: Rc::new(RefCell::new(lun)),
        now: Rc::new(Cell::new(0)),
        config: [1, 126, 0xffff, 128, 8, 96, 32, 0xff_0000, 16383],
        features: 1,
        selected: 0,
    };
    let driver = Driver::new(device.clone(), rings, area, volume).unwrap();
    (driver, device)
}

fn opened(change: impl FnOnce(&mut Lun)) -> (Fake, Device) {
    let (mut driver, device) = made(change);
    driver.open(RINGS).unwrap();
    device.lun.borrow_mut().seen.clear();
    (driver, device)
}

fn writes(device: &Device) -> usize {
    let lun = device.lun.borrow();
    lun.seen.iter().filter(|cdb| cdb[0] == 0x2a).count()
}

#[test]
fn a_volume_is_what_its_block_says_and_nothing_loose() {
    let volume = Volume::parse(&config()).unwrap();
    assert_eq!(volume.sector(0), Some(FIRST + 8));
    assert_eq!(
        volume.sector(u64::from(LENGTH) - 9),
        Some(FIRST + LENGTH - 1)
    );
    assert_eq!(volume.sector(u64::from(LENGTH) - 8), None);
    assert_eq!(volume.sector(u64::MAX), None);
    let broken: [(usize, &[u8]); 9] = [
        (0, b"FXVOL002"),
        (10, &[1]),
        (24, &0_u64.to_le_bytes()),
        (24, &u64::MAX.to_le_bytes()),
        (24, &u64::from(CAPACITY - LENGTH + 1).to_le_bytes()),
        (32, &8_u64.to_le_bytes()),
        (32, &u64::from(CAPACITY).to_le_bytes()),
        (16, &(1_u64 << 32).to_le_bytes()),
        (40, &[0; 32]),
    ];
    for (at, bytes) in broken {
        let mut config = config();
        config[at..at + bytes.len()].copy_from_slice(bytes);
        assert_eq!(Volume::parse(&config), None, "at {at}: {bytes:?}");
    }
}

#[test]
fn a_sector_written_is_read_back_and_lands_after_the_header() {
    let (mut driver, device) = opened(|_| {});
    driver.write(3, &[0xa5; SECTOR]).unwrap();
    driver.flush().unwrap();
    let mut read = [0; SECTOR];
    driver.read(3, &mut read).unwrap();
    assert_eq!(read, [0xa5; SECTOR]);
    let lun = device.lun.borrow();
    let at = (FIRST as usize + 8 + 3) * SECTOR;
    assert_eq!(lun.disk[at..at + SECTOR], [0xa5; SECTOR]);
    let [a, b, c, d] = (FIRST + 11).to_be_bytes();
    assert_eq!(
        lun.seen,
        [
            [0x2a, 0, a, b, c, d, 0, 0, 1, 0],
            [0x35, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            [0x28, 0, a, b, c, d, 0, 0, 1, 0],
        ]
    );
}

#[test]
fn many_commands_reuse_the_queue() {
    let (mut driver, _) = opened(|lun| lun.counts_writes = true);
    for round in 0..70_000_u32 {
        let byte = round as u8;
        driver
            .write(u64::from(round % 56), &[byte; SECTOR])
            .unwrap();
        let mut read = [0; SECTOR];
        driver.read(u64::from(round % 56), &mut read).unwrap();
        assert_eq!(read[0], byte);
    }
}

#[test]
fn another_disk_is_refused_before_anything_is_written() {
    type Change = fn(&mut Lun);
    let wrong: [(Change, Error); 4] = [
        (|lun| lun.disk.truncate(SECTOR * 2048), Error::Capacity),
        (
            |lun| lun.disk[FIRST as usize * SECTOR + 30] ^= 1,
            Error::Header,
        ),
        (
            |lun| lun.disk[FIRST as usize * SECTOR + 511] = 1,
            Error::Header,
        ),
        (|lun| lun.disk[FIRST as usize * SECTOR] = 0, Error::Header),
    ];
    for (change, error) in wrong {
        let (mut driver, device) = made(change);
        assert_eq!(driver.open(RINGS), Err(error));
        assert_eq!(driver.write(0, &[0; SECTOR]), Err(error));
        assert_eq!(writes(&device), 0);
    }
}

#[test]
fn a_device_of_another_shape_is_refused() {
    for (word, value) in [(0, 0), (5, 252), (6, 16)] {
        let (driver, _) = made(|_| {});
        let (mut device, rings, area) = driver.into_parts();
        device.config[word] = value;
        let volume = Volume::parse(&config()).unwrap();
        let mut driver = Driver::new(device, rings, area, volume).unwrap();
        assert_eq!(driver.open(RINGS), Err(Error::Config));
    }
    let (driver, _) = made(|_| {});
    let (mut device, rings, area) = driver.into_parts();
    device.features = 0;
    let volume = Volume::parse(&config()).unwrap();
    let mut driver = Driver::new(device, rings, area, volume).unwrap();
    assert_eq!(driver.open(RINGS), Err(Error::Negotiate));
}

#[test]
fn a_lun_without_a_flush_must_write_through() {
    let (mut driver, device) = opened(|lun| lun.flushes = false);
    driver.write(0, &[1; SECTOR]).unwrap();
    driver.flush().unwrap();
    let seen = device.lun.borrow().seen.clone();
    assert_eq!(seen.len(), 1, "a flush has nothing left to do");
    assert_eq!(seen[0][..2], [0x2a, 8], "the write forces unit access");

    // No FUA, write-protected, a write cache on, another page, a longer header.
    for (at, value) in [(2, 0), (2, 0x90), (6, 4), (4, 10), (3, 8), (0, 24)] {
        let (mut driver, _) = made(|lun| {
            lun.flushes = false;
            lun.page[at] = value;
        });
        assert_eq!(driver.open(RINGS), Err(Error::Volatile), "byte {at}");
    }
}

#[test]
fn an_attention_is_taken_only_before_the_first_write() {
    let (mut driver, _) = made(|lun| lun.attentions = 3);
    driver.open(RINGS).unwrap();
    let (mut driver, _) = made(|lun| lun.attentions = 4);
    assert_eq!(driver.open(RINGS), Err(Error::Refused));

    let (mut driver, device) = opened(|_| {});
    driver.write(0, &[1; SECTOR]).unwrap();
    device.lun.borrow_mut().attentions = 1;
    assert_eq!(driver.flush(), Err(Error::Refused), "the write may be lost");
    assert_eq!(driver.flush(), Err(Error::Refused), "and stays so");
}

#[test]
fn a_device_that_fails_is_not_asked_again() {
    for (fault, error) in [
        (Fault::Silent, Error::Timeout),
        (Fault::NeedsReset, Error::Transport),
        (Fault::OtherHead, Error::Transport),
        (Fault::Short, Error::Response),
        (Fault::Unreachable, Error::Response),
        (Fault::Residue, Error::Residue),
        (Fault::Busy, Error::Refused),
    ] {
        let (mut driver, device) = opened(|_| {});
        device.lun.borrow_mut().fault = fault;
        let mut read = [0; SECTOR];
        assert_eq!(driver.read(0, &mut read), Err(error), "{fault:?}");
        device.lun.borrow_mut().fault = Fault::None;
        assert_eq!(driver.read(0, &mut read), Err(error), "{fault:?} again");
        assert_eq!(driver.flush(), Err(error), "{fault:?} again");
        assert_eq!(device.lun.borrow().seen.len(), 1, "{fault:?}");
    }
}

#[test]
fn a_session_answers_the_client_and_never_ends_on_it() {
    let (mut driver, device) = opened(|_| {});
    let message = |operation: u8, sector: u32, fill: u8| {
        let mut message = [fill; MESSAGE];
        message[0] = operation;
        message[1..5].copy_from_slice(&sector.to_le_bytes());
        message
    };
    let mut write = message(2, 5, 0x3c);
    assert_eq!(driver.serve(&mut write, MESSAGE), Ok(1));
    assert_eq!(write[0], 0);
    let mut read = message(1, 5, 0);
    assert_eq!(driver.serve(&mut read, 5), Ok(1 + SECTOR));
    assert_eq!(read[0], 0);
    assert_eq!(read[1..=SECTOR], [0x3c; SECTOR]);
    assert_eq!(driver.serve(&mut message(3, 0, 0), 5), Ok(1));
    let before = device.lun.borrow().seen.len();
    for (operation, sector, len) in [
        (0, 0, 5),
        (4, 0, 5),
        (1, 0, 0),
        (1, 0, 6),
        (1, LENGTH - 8, 5),
        (1, u32::MAX, 5),
        (2, 0, 5),
        (2, LENGTH - 8, MESSAGE),
        (3, 1, 5),
        (3, 0, MESSAGE),
    ] {
        let mut refused = message(operation, sector, 0);
        let case = format!("{operation} {sector} {len}");
        assert_eq!(driver.serve(&mut refused, len), Ok(1), "{case}");
        assert_eq!(refused[0], 1, "{case}");
    }
    assert_eq!(device.lun.borrow().seen.len(), before);
}

#[test]
fn nothing_is_issued_before_the_volume_is_known() {
    let (mut driver, device) = made(|_| {});
    let mut sector = [0; SECTOR];
    assert!(driver.write(0, &sector).is_err());
    assert!(driver.read(0, &mut sector).is_err());
    assert!(driver.flush().is_err());
    assert!(device.lun.borrow().seen.is_empty());
    driver.open(RINGS).unwrap();
    assert_eq!(writes(&device), 0, "nothing was left in the queue");
}

#[test]
fn a_driver_is_opened_once() {
    let (mut driver, device) = made(|lun| lun.fault = Fault::Busy);
    assert_eq!(driver.open(RINGS), Err(Error::Refused));
    device.lun.borrow_mut().fault = Fault::None;
    let seen = device.lun.borrow().seen.len();
    assert_eq!(driver.open(RINGS), Err(Error::Refused));
    assert_eq!(device.lun.borrow().seen.len(), seen);
    let (mut driver, _) = opened(|_| {});
    assert_eq!(driver.open(RINGS), Err(Error::Order));
}
