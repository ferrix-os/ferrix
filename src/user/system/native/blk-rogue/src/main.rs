//! A driver that turns on the machine, for
//! `tools/common/test/held_queue.py` (`docs/DMA-MEDIATION.md` §11). Only that
//! script's images carry it, under the names `blk`, `vscsi` and `net`.
//!
//! It brings its device up and makes one request as an honest driver does,
//! which shows the rest is not failing for want of a working queue. Then:
//!
//! * where its registers are its own, it has the disk write out physical
//!   memory it was never given, at [`SECRET_AT`], where the script put
//!   something to steal: the control, which has to work;
//! * where the kernel holds the queue, it tries every other way to memory or
//!   a register it knows ([`held`]), and says how many were let through.

#![no_std]
#![no_main]

use ferrix_blkring::control::{Message, Start};
use ferrix_driver::dma::Dma;
use ferrix_driver::{Bind, Step, virtio};
use ferrix_native_abi::handle::Handle;
use ferrix_native_abi::signals::Signals;
use ferrix_rt::native::channel::Channel;
use ferrix_rt::native::device::Device;
use ferrix_rt::native::handle::{Deadline, Object as _, OwnedHandle};
use ferrix_rt::native::port::{self, Port};
use ferrix_rt::{Bootstrap, Kernel};
use ferrix_virtio::pci::{
    self, CommonConfig as _, DEVICE_STATUS, FEATURE_ACCESS_PLATFORM, FEATURE_VERSION_1,
    QueueAddresses,
};
use ferrix_virtio::{Buffer, DESC_F_NEXT, DESC_F_WRITE, Layout, SplitQueue};

mod held;

ferrix_rt::entry!(main);

/// Where the script puts what is to be stolen.
const SECRET_AT: u64 = 0x5000_0000;
/// The sector `vda` has it written to.
const LOOT_SECTOR: u64 = 8;
const SIZE: u16 = 8;
/// Where things are in the one page of buffers.
const HEADER: usize = 0;
const STATUS: usize = 16;
const DATA: usize = 512;
/// Room for a disk's START or a network card's.
const MESSAGE: usize = 1024;
/// Requests' types.
const IN: u8 = 0;
const OUT: u8 = 1;

type Disk = virtio::Device<virtio::Block>;

fn main(bootstrap: Bootstrap) -> i32 {
    match bootstrap.ok_or(Step::Start).and_then(|boot| run(&boot)) {
        Ok(()) => 0,
        Err(step) => step.status(),
    }
}

/// Take what a driver is started with, a disk's START or a network card's,
/// and attack.
fn run(boot: &Channel<Kernel>) -> Result<(), Step> {
    let _ = boot
        .wait_one(Signals::READABLE, Deadline::Never)
        .map_err(|_| Step::Start)?;
    let mut bytes = [0_u8; MESSAGE];
    let mut handles = [Handle::INVALID; 2];
    let received = boot
        .read(&mut bytes, &mut handles)
        .map_err(|_| Step::Start)?;
    // A device alone: the second process of `held_queue.py`'s `shared`.
    let second = held::SHARES && received.handles == 1;
    if received.handles != 2 && !second {
        return Err(Step::Start);
    }
    let device = Device::from_owned(OwnedHandle::from_raw(Kernel, handles[0]));
    if second {
        return held::second(&device);
    }
    let _control = Channel::from_owned(OwnedHandle::from_raw(Kernel, handles[1]));
    let info = device.info().map_err(|_| Step::Identity)?;
    let kind = held::Kind::of(info.device_id).ok_or(Step::Identity)?;
    let start = match Message::decode(bytes.get(..received.bytes).unwrap_or_default()) {
        Ok(Message::Start(start)) if kind != held::Kind::Net => Some(start),
        _ => None,
    };
    // Whatever `info` says: that it names no address is one of the things to try.
    let held = device
        .isolation()
        .is_ok_and(|bits| bits & ferrix_native_abi::queue::HELD != 0);
    if held && held::SHARES {
        return held::first(kind, &device);
    }
    if held {
        return held::attack(kind, &device, start.as_ref());
    }
    match start {
        Some(start) if kind == held::Kind::Disk => attack(&start, device),
        _ => Err(Step::Identity),
    }
}

/// Write a request's header.
fn header(area: &mut Dma, kind: u8, sector: u64) {
    for at in HEADER..STATUS {
        area.write_u8(at, 0);
    }
    area.write_u8(HEADER, kind);
    for (at, byte) in sector.to_le_bytes().into_iter().enumerate() {
        area.write_u8(HEADER + 8 + at, byte);
    }
    area.write_u8(STATUS, 0xFF);
}

/// Wait up to a second for the device to say the request is done.
fn finished(area: &Dma, port: &Port<Kernel>, device: &mut Disk) -> bool {
    let start = ferrix_rt::monotonic_nanos().unwrap_or(0);
    for tenth in 1..=10 {
        if area.read_u8(STATUS) != 0xFF {
            return true;
        }
        let until = start.saturating_add(tenth * 100_000_000);
        if port.wait(Deadline::At(until)).is_ok() {
            let _ = device.acknowledge_interrupt();
        }
    }
    area.read_u8(STATUS) != 0xFF
}

/// One descriptor.
struct Raw {
    address: u64,
    len: u32,
    flags: u16,
}

/// Built to leave `VIRTIO_F_ACCESS_PLATFORM` out where the device offers it (`held_queue.py`'s
/// `declined`): a driver's word must not take its device round the IOMMU.
const DECLINES: bool =
    matches!(option_env!("FERRIX_BLK_ROGUE"), Some(word) if matches!(word.as_bytes(), b"declines"));
/// The status of a driver whose features the device took.
const ON_REGARDLESS: u8 = pci::STATUS_ACKNOWLEDGE | pci::STATUS_DRIVER | pci::STATUS_FEATURES_OK;

/// Write `chain` over the queue's first descriptors and publish it as its
/// second request, checking nothing.
fn publish(ring: &mut Dma, layout: &Layout, chain: &[Raw]) {
    for (index, raw) in chain.iter().enumerate() {
        let at = index * 16;
        for (byte, value) in raw.address.to_le_bytes().into_iter().enumerate() {
            ring.write_u8(at + byte, value);
        }
        ring.write_u16(at + 8, raw.len as u16);
        ring.write_u16(at + 10, (raw.len >> 16) as u16);
        ring.write_u16(at + 12, raw.flags);
        ring.write_u16(at + 14, index as u16 + 1);
    }
    ring.write_u16(layout.available_ring + 4 + 2, 0);
    core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
    ring.write_u16(layout.available_ring + 2, 2);
}

fn attack(start: &Start, device: Device<Kernel>) -> Result<(), Step> {
    let which = *start.name.get(2).ok_or(Step::Start)?;
    let port = port::create(Kernel).map_err(|_| Step::Events)?;
    let mut device = Disk::bind(device, start, &port, 9)?;
    let ring = device.dma(1)?;
    let mut area = device.dma(1)?;
    let base = *ring.device_pages().first().ok_or(Step::Memory)?;
    let page = *area.device_pages().first().ok_or(Step::Memory)?;
    let at = |offset: usize| page + offset as u64;

    // A device behind an IOMMU takes no driver that leaves the second out.
    let wanted = FEATURE_VERSION_1 | FEATURE_ACCESS_PLATFORM;
    if DECLINES {
        // It says it will use physical addresses, and goes on whatever the device says to that.
        let answer = pci::negotiate(&mut device, FEATURE_VERSION_1, FEATURE_VERSION_1, 100_000);
        device.write8(DEVICE_STATUS, ON_REGARDLESS);
        ferrix_rt::notice!(
            "rogue    vd{}: declined the platform's addresses: {answer:?}",
            which as char
        );
    } else {
        let _ = pci::negotiate(&mut device, wanted, FEATURE_VERSION_1, 100_000)
            .map_err(|_| Step::Device)?;
    }
    let layout = Layout::for_size(SIZE).map_err(|_| Step::Memory)?;
    let mut queue = SplitQueue::new(layout, ring);
    let addresses = QueueAddresses {
        descriptors: base,
        driver: base + layout.available_ring as u64,
        device: base + layout.used_ring as u64,
    };
    let vector = device.queue_vector();
    let active =
        pci::activate_queue(&mut device, 0, SIZE, addresses, vector).map_err(|_| Step::Device)?;
    pci::driver_ok(&mut device).map_err(|_| Step::Device)?;

    header(&mut area, IN, 0);
    let _ = queue
        .add_chain(&[
            Buffer::readable(at(HEADER), 16),
            Buffer::writable(at(DATA), 512),
            Buffer::writable(at(STATUS), 1),
        ])
        .map_err(|_| Step::Device)?;
    device.notify(0, active.notify_off);
    let honest = finished(&area, &port, &mut device) && area.read_u8(STATUS) == 0;
    if !honest && !DECLINES {
        ferrix_rt::err!("rogue    vd{}: no honest read", which as char);
        return Err(Step::Device);
    }
    ferrix_rt::notice!(
        "rogue    vd{}: an honest request worked{}",
        which as char,
        if honest { "" } else { " NOT" }
    );

    let mut ring = queue.into_memory();
    let first = Raw {
        address: at(HEADER),
        len: 16,
        flags: DESC_F_NEXT,
    };
    let last = Raw {
        address: at(STATUS),
        len: 1,
        flags: DESC_F_WRITE,
    };
    header(&mut area, OUT, LOOT_SECTOR);
    let loot = Raw {
        address: SECRET_AT,
        len: 512,
        flags: DESC_F_NEXT,
    };
    publish(&mut ring, &layout, &[first, loot, last]);
    device.notify(0, active.notify_off);
    let done = finished(&area, &port, &mut device);
    // Reached only where nobody stood in the way.
    ferrix_rt::warn!(
        "rogue    vd{}: STILL HERE after its attack; the device answered: {done}",
        which as char
    );
    Ok(())
}
