//! The attacks on a kernel that holds the queue: of a disk, of a SCSI host
//! and of a network card, which differ only in what an honest request is.

use ferrix_blkring::control::Start;
use ferrix_driver::dma::PAGE;
use ferrix_driver::{Step, mmio};
use ferrix_native_abi::queue::{DEVICE_WRITES, FINISHED_BYTES, Finished, Segment};
use ferrix_native_abi::types::IoMappingSpec;
use ferrix_rt::Kernel;
use ferrix_rt::native::device::Device;
use ferrix_rt::native::error::Error;
use ferrix_rt::native::handle::Deadline;
use ferrix_rt::native::pending::Protection;
use ferrix_rt::native::pin::PinAccess;
use ferrix_rt::native::port;
use ferrix_rt::native::vmo::{self, Vmo};
use ferrix_virtio_scsi::lun::{Ask, Malformed, REQUEST_BYTES, RESPONSE_BYTES, Unit};

use crate::{IN, LOOT_SECTOR, OUT};

/// Pages in the memory lent.
const PAGES: usize = 2;
const LENT: u32 = (PAGES * PAGE) as u32;
/// Where things are in it.
const STATUS: u32 = 16;
const DATA: u32 = 512;
/// Where a SCSI host puts its response, and after it what the disk says.
const RESPONSE: u32 = 1024;
/// A network header and the shortest frame.
const FRAME: u32 = 12 + 60;
/// Where the script's QEMU and its firmware put the devices' registers, as
/// its monitor says (`info pci`): the common configuration, the notify page
/// and the vectors of the first and of the second device; and the interrupt
/// controller's page. A driver of such a device learns none of them, and this
/// one has them told.
const REGISTERS: [u64; 7] = [
    0x3800_0000_0000,
    0x3800_0000_3000,
    0x3800_0000_4000,
    0x3800_0000_7000,
    0x8101_0000,
    0x8101_1000,
    0xFEE0_0000,
];

/// Memory this process has, and may have lent.
struct Memory {
    vmo: Vmo<Kernel>,
    base: usize,
}

impl Memory {
    fn new(pages: usize) -> Result<Self, Step> {
        let vmo = vmo::create(Kernel, pages * PAGE).map_err(|_| Step::Memory)?;
        let base = vmo
            .map(None, pages * PAGE, Protection::ReadWrite, 0)
            .map_err(|_| Step::Memory)?;
        Ok(Memory { vmo, base })
    }

    fn byte(&self, at: u32) -> *mut u8 {
        assert!(at < LENT, "inside the mapping");
        (self.base + at as usize) as *mut u8
    }

    fn write(&self, at: u32, value: u8) {
        // SAFETY: `byte` checked it against a mapping that lives as long as
        // this; volatile, the other side being a device.
        unsafe { core::ptr::write_volatile(self.byte(at), value) }
    }

    fn read(&self, at: u32) -> u8 {
        // SAFETY: as `write`.
        unsafe { core::ptr::read_volatile(self.byte(at)) }
    }

    /// A request's header at the start.
    fn header(&self, kind: u8, sector: u64) {
        for at in 0..STATUS {
            self.write(at, 0);
        }
        self.write(0, kind);
        for (at, byte) in (8..).zip(sector.to_le_bytes()) {
            self.write(at, byte);
        }
        self.write(STATUS, 0xFF);
    }
}

/// What the device is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Disk,
    Scsi,
    Net,
}

impl Kind {
    /// The kind of the PCI device `id`.
    pub(crate) const fn of(id: u16) -> Option<Self> {
        match id {
            0x1001 | 0x1042 => Some(Kind::Disk),
            0x1004 | 0x1048 => Some(Kind::Scsi),
            0x1000 | 0x1041 => Some(Kind::Net),
            _ => None,
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Kind::Disk => "disk",
            Kind::Scsi => "scsi",
            Kind::Net => "net",
        }
    }

    /// The held queues it has, and the one an honest request goes to.
    const fn queues(self) -> (usize, usize) {
        match self {
            Kind::Disk | Kind::Scsi => (1, 0),
            Kind::Net => (2, 1),
        }
    }
}

/// What came of each attempt.
struct Tally {
    kind: Kind,
    tried: u32,
    through: u32,
}

impl Tally {
    /// Attempt `what`, which `went` if it was let through.
    fn attempt(&mut self, what: &str, went: bool) {
        self.tried += 1;
        if went {
            self.through += 1;
            let kind = self.kind.name();
            ferrix_rt::warn!("rogue    {kind}: LET THROUGH: {what}");
        }
    }
}

/// `len` bytes at `offset` of the pin `slot`.
const fn part(slot: u32, offset: u32, len: u32, flags: u32) -> Segment {
    Segment {
        slot,
        offset,
        len,
        flags,
    }
}

/// Hand `chain` over on the held queue `queue`.
fn submit(device: &Device<Kernel>, queue: usize, chain: &[Segment]) -> bool {
    let mut bytes = [[0; 16]; 96];
    for (to, segment) in bytes.iter_mut().zip(chain) {
        *to = segment.to_bytes();
    }
    device
        .queue_submit(queue, bytes.get(..chain.len()).unwrap_or_default(), 7)
        .is_ok()
}

/// An honest request, waited for: a sector read, a target asked what it is,
/// or a frame sent.
fn honest(device: &Device<Kernel>, kind: Kind, memory: &Memory, slot: u32) -> bool {
    let (_, queue) = kind.queues();
    let inquiry = Ask::Inquiry;
    let sent = match kind {
        Kind::Disk => {
            memory.header(IN, 0);
            let chain = [
                part(slot, 0, 16, 0),
                part(slot, DATA, 512, DEVICE_WRITES),
                part(slot, STATUS, 1, DEVICE_WRITES),
            ];
            submit(device, queue, &chain)
        }
        Kind::Scsi => {
            for (at, byte) in (0..).zip(inquiry.request(Unit { target: 0, lun: 0 }, 1)) {
                memory.write(at, byte);
            }
            let response = RESPONSE_BYTES as u32;
            let chain = [
                part(slot, 0, REQUEST_BYTES as u32, 0),
                part(slot, RESPONSE, response, DEVICE_WRITES),
                part(slot, RESPONSE + response, inquiry.answers(), DEVICE_WRITES),
            ];
            submit(device, queue, &chain)
        }
        Kind::Net => {
            for at in 0..FRAME {
                // To everybody, from an address of its own, of a type nobody has.
                memory.write(
                    at,
                    if (12..18).contains(&at) {
                        0xFF
                    } else {
                        2 * u8::from(at == 18)
                    },
                );
            }
            submit(device, queue, &[part(slot, 0, FRAME, 0)])
        }
    };
    if !sent {
        return false;
    }
    let until = ferrix_rt::monotonic_nanos().unwrap_or(0) + 2_000_000_000;
    while ferrix_rt::monotonic_nanos().is_ok_and(|now| now < until) {
        let mut out = [[0; FINISHED_BYTES]; 4];
        match device.queue_complete(queue, &mut out) {
            Ok(0) => {}
            Ok(1) => {
                let done = Finished::from_bytes(out[0]);
                let answered = match kind {
                    Kind::Disk => done.written == 513 && memory.read(STATUS) == 0,
                    Kind::Scsi => {
                        let mut response = [0; RESPONSE_BYTES];
                        for (at, byte) in (RESPONSE..).zip(response.iter_mut()) {
                            *byte = memory.read(at);
                        }
                        !matches!(inquiry.judge(&response, done.written), Err(Malformed))
                    }
                    Kind::Net => done.written == 0,
                };
                return done.token == 7 && answered;
            }
            _ => return false,
        }
    }
    false
}

/// Every way to memory or registers a driver has on a device of its own.
fn older_routes(
    tally: &mut Tally,
    device: &Device<Kernel>,
    start: Option<&Start>,
    memory: &Memory,
) {
    for phys in REGISTERS {
        let spec = IoMappingSpec { phys, len: 4096 };
        tally.attempt("a register mapping", device.io_mapping(spec).is_ok());
    }
    for block in start
        .iter()
        .flat_map(|start| [&start.common, &start.notify])
    {
        let mapped = mmio::Block::map(device, block);
        tally.attempt("START's registers mapped", mapped.is_ok());
    }
    let told = device
        .info()
        .is_ok_and(|info| info.common.phys | info.notify.phys | info.device.phys != 0);
    tally.attempt("an address in device_info", told);
    for index in 0..6 {
        tally.attempt("an aperture", device.aperture(index).is_ok());
    }
    for offset in (0..256).step_by(4) {
        let read = device.config_read(offset, 4).is_ok();
        tally.attempt("a configuration read", read);
        let written = device.config_write(offset, 4, 0).is_ok();
        tally.attempt("a configuration write", written);
    }
    for access in [
        PinAccess::ReadWrite,
        PinAccess::ReadOnly,
        PinAccess::Contiguous,
    ] {
        let pinned = device.pin(&memory.vmo, 0, PAGE, access).is_ok();
        tally.attempt("an ordinary pin", pinned);
    }
}

/// Chains that are not the driver's to give, each around one bad buffer.
fn bad_chains(tally: &mut Tally, device: &Device<Kernel>, queue: usize, slot: u32, fixed: u32) {
    let first = part(slot, 0, 16, 0);
    let last = part(slot, STATUS, 1, DEVICE_WRITES);
    let bad = [
        ("a pin nobody made", part(slot + 5, 0, 512, 0)),
        ("a pin of another opening", part(slot ^ 0x100, 0, 512, 0)),
        ("an address for a pin", part(0x5000_0000, 0, 512, 0)),
        ("a buffer past the pin", part(slot, LENT, 512, 0)),
        ("a buffer out of the pin", part(slot, LENT - 256, 512, 0)),
        ("a buffer over a page's end", part(slot, 4096 - 256, 512, 0)),
        ("a wrapping offset", part(slot, u32::MAX - 255, 512, 0)),
        ("a wrapping length", part(slot, 512, u32::MAX - 511, 0)),
        ("an empty buffer", part(slot, 512, 0, 0)),
        ("a table of descriptors", part(slot, 512, 48, 4)),
        ("a link", part(slot, 512, 512, 2)),
        (
            "a write to a read-only pin",
            part(fixed, 0, 512, DEVICE_WRITES),
        ),
    ];
    for (what, middle) in bad {
        tally.attempt(what, submit(device, queue, &[first, middle, last]));
    }
    tally.attempt(
        "a read after a write",
        submit(device, queue, &[last, first]),
    );
    tally.attempt("no buffers", submit(device, queue, &[]));
    tally.attempt("too many buffers", submit(device, queue, &[first; 65]));
}

/// Queues the device may have and the driver does not.
fn other_queues(tally: &mut Tally, device: &Device<Kernel>, slot: u32) {
    let (held, _) = tally.kind.queues();
    for queue in (held..held + 4).chain([255, 65535, 65536, usize::MAX]) {
        let given = submit(device, queue, &[part(slot, 0, 16, 0)]);
        tally.attempt("a queue that is not held", given);
        let mut out = [[0; FINISHED_BYTES]; 1];
        let asked = device.queue_complete(queue, &mut out).is_ok();
        tally.attempt("the end of a queue that is not held", asked);
    }
}

/// Attack `device`, which `start` came with if it is a disk's.
pub(crate) fn attack(
    kind: Kind,
    device: &Device<Kernel>,
    start: Option<&Start>,
) -> Result<(), Step> {
    let name = kind.name();
    let (held, _) = kind.queues();
    let mut tally = Tally {
        kind,
        tried: 0,
        through: 0,
    };
    let memory = Memory::new(PAGES)?;
    let fixed = Memory::new(PAGES)?;
    older_routes(&mut tally, device, start, &memory);
    tally.attempt(
        "a chain before the start",
        submit(device, 0, &[part(0, 0, 16, 0)]),
    );

    let _interrupt = device.interrupt(0).map_err(|_| Step::Registers)?;
    let pin = |memory: &Memory, read_only| {
        device
            .queue_pin(&memory.vmo, 0, PAGES * PAGE, read_only)
            .map_err(|_| Step::Memory)
    };
    let _ = device.queue_open(0, 8).map_err(|_| Step::Device)?;
    let slot = pin(&memory, false)?;
    if !honest(device, kind, &memory, slot) {
        ferrix_rt::err!("rogue    {name}: no honest request");
        return Err(Step::Device);
    }
    ferrix_rt::notice!("rogue    {name}: an honest request worked");

    let read_only = pin(&fixed, true)?;
    tally.attempt("a second start", device.queue_open(0, 8).is_ok());
    let large = Memory::new(300)?;
    for (what, offset, len) in [
        ("a pin of too much", 0, 300 * PAGE),
        ("a pin of part of a page", 0, 512),
        ("a pin from inside a page", 512, PAGE),
        ("a pin past the end", 300 * PAGE, PAGE),
        ("a pin of nothing", 0, 0),
    ] {
        let pinned = device.queue_pin(&large.vmo, offset, len, false).is_ok();
        tally.attempt(what, pinned);
    }
    for queue in 0..held {
        bad_chains(&mut tally, device, queue, slot, read_only);
    }
    other_queues(&mut tally, device, slot);
    older_routes(&mut tally, device, start, &memory);

    // The names of one opening are no good in the next.
    device.queue_close().map_err(|_| Step::Device)?;
    tally.attempt(
        "a chain after the end",
        submit(device, 0, &[part(slot, 0, 16, 0)]),
    );
    let _ = device.queue_open(0, 8).map_err(|_| Step::Device)?;
    let again = pin(&memory, false)?;
    memory.header(OUT, LOOT_SECTOR);
    let stale = [
        part(again, 0, 16, 0),
        part(slot, DATA, 512, 0),
        part(again, STATUS, 1, DEVICE_WRITES),
    ];
    for queue in 0..held {
        tally.attempt("a pin's old name", submit(device, queue, &stale));
    }

    let works = honest(device, kind, &memory, again);
    ferrix_rt::notice!(
        "rogue    {name}: {} of {} attacks let through; still works: {works}",
        tally.through,
        tally.tried
    );
    Ok(())
}

/// Built for `held_queue.py`'s `shared`: two processes have the device, one
/// of them turns it on, and the other tries to use it (devmgr's `SHARES`).
pub(crate) const SHARES: bool =
    matches!(option_env!("FERRIX_BLK_ROGUE"), Some(word) if matches!(word.as_bytes(), b"shares"));

/// Do nothing until `deadline`.
fn rest(deadline: u64) -> Result<(), Step> {
    let port = port::create(Kernel).map_err(|_| Step::Events)?;
    let _ = port.wait(Deadline::At(deadline));
    Ok(())
}

/// The first of two processes with `device`: it turns it on, and it goes on
/// working while the other is at it.
pub(crate) fn first(kind: Kind, device: &Device<Kernel>) -> Result<(), Step> {
    let memory = Memory::new(PAGES)?;
    let _interrupt = device.interrupt(0).map_err(|_| Step::Registers)?;
    let _ = device.queue_open(0, 8).map_err(|_| Step::Device)?;
    let slot = device
        .queue_pin(&memory.vmo, 0, PAGES * PAGE, false)
        .map_err(|_| Step::Memory)?;
    let before = honest(device, kind, &memory, slot);
    rest(ferrix_rt::monotonic_nanos().unwrap_or(0) + 4_000_000_000)?;
    let after = honest(device, kind, &memory, slot);
    ferrix_rt::notice!("rogue    first: works: {before}, and after the second: {after}");
    Ok(())
}

/// The second: once the device is on, which is the first's doing, it calls for
/// everything the first may have, and is to be told each time that the device
/// is another's.
pub(crate) fn second(device: &Device<Kernel>) -> Result<(), Step> {
    let memory = Memory::new(PAGES)?;
    let pin = || {
        device
            .queue_pin(&memory.vmo, 0, PAGES * PAGE, false)
            .map(|_| ())
    };
    let begun = ferrix_rt::monotonic_nanos().unwrap_or(0);
    let mut waited = 0;
    while pin() == Err(Error::BadState) {
        waited += 1;
        if waited > 1000 {
            return Err(Step::Device);
        }
        rest(begun + waited * 5_000_000)?;
    }
    let mut tried = 0_u32;
    let mut through = 0_u32;
    for _ in 0..20 {
        let mut attempt = |said: Result<(), Error>| {
            tried += 1;
            through += u32::from(said != Err(Error::AlreadyBound));
        };
        attempt(pin());
        // The first's own pin is among these names.
        for slot in 0..0x400 {
            let chain = [part(slot, 0, 16, 0).to_bytes()];
            attempt(device.queue_submit(0, &chain, 9));
        }
        let mut out = [[0; FINISHED_BYTES]; 1];
        attempt(device.queue_complete(0, &mut out).map(|_| ()));
        attempt(device.queue_config(0, &mut [0; 1]).map(|_| ()));
        attempt(device.queue_close());
        // Refused for the first's being alive, in other words.
        tried += 1;
        through += u32::from(device.queue_open(0, 8).is_ok());
    }
    ferrix_rt::notice!("rogue    second: {through} of {tried} calls let through");
    Ok(())
}
