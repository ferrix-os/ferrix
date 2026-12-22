//! The virtio-scsi driver process: one volume of one LUN, for the Linux-free appliance
//! (`docs/ORACLE.md`), served by the sector over a channel to one client at a time.
//!
//! `ferrix-virtio-scsi` is the device, the volume and the session's messages, tested on
//! the host. What is here is the conversation with the kernel: the device and the
//! volume's block arrive in `FX-BLK01`, and each client's channel in `FX-DB002`. The
//! kernel routes the function no interrupt, so a command is polled for, with the
//! processor given away between looks.
//!
//! The exit status is a `ferrix_driver::Step`, an [`Error`] of the logic crate from 70
//! up, or 0 when the kernel closed the control channel.

#![no_std]
#![no_main]

use ferrix_blkring::control::{Block, Start};
use ferrix_driver::dma::Dma;
use ferrix_driver::{Step, virtio};
use ferrix_native_abi::types::DeviceInfo;
use ferrix_rt::native::channel::Channel;
use ferrix_rt::native::device::Device as Peripheral;
use ferrix_rt::native::handle::OwnedHandle;
use ferrix_rt::native::{Deadline, Handle, Object, Signals};
use ferrix_rt::{Bootstrap, Kernel};
use ferrix_virtio::pci;
use ferrix_virtio_scsi::{CONFIG_BYTES, Error, MESSAGE, Volume};

ferrix_rt::entry!(main);

type Link = Channel<Kernel>;
type Device = virtio::Device<virtio::Scsi>;
type Driver = ferrix_virtio_scsi::Driver<Device, Dma, Dma>;

/// The kernel's first message: this, then the volume's block, with the device.
const START: &[u8; 8] = b"FX-BLK01";
/// A client's channel.
const CLIENT: &[u8; 8] = b"FX-DB002";
/// Status reads the last reset is given.
const RESET_POLLS: u32 = 100_000;

fn main(bootstrap: Bootstrap) -> i32 {
    let Some(control) = bootstrap else {
        return Step::Start.status();
    };
    match prepare(&control) {
        Ok((driver, rings)) => run(driver, rings, &control),
        Err(step) => step.status(),
    }
}

/// Wait for a message of `tag` and `rest`, with one handle. `None` once the other end
/// has closed.
fn receive(
    link: &Link,
    tag: &[u8; 8],
    rest: &mut [u8],
) -> Result<Option<OwnedHandle<Kernel>>, Step> {
    let mut bytes = [0; 8 + CONFIG_BYTES];
    let mut handles = [Handle::INVALID];
    let signals = link
        .wait_one(Signals::READABLE | Signals::PEER_CLOSED, Deadline::Never)
        .map_err(|_| Step::Control)?;
    if !signals.intersects(Signals::READABLE) {
        return Ok(None);
    }
    let read = link
        .read(&mut bytes, &mut handles)
        .map_err(|_| Step::Control)?;
    let handle = (read.handles == 1).then(|| OwnedHandle::from_raw(Kernel, handles[0]));
    let message = bytes.get(..read.bytes).ok_or(Step::Control)?;
    match (message.strip_prefix(tag), handle) {
        (Some(body), Some(handle)) if body.len() == rest.len() => {
            rest.copy_from_slice(body);
            Ok(Some(handle))
        }
        _ => Err(Step::Control),
    }
}

/// The driver over the device and the volume the kernel names, and its queue's device
/// address. The device has not been touched.
fn prepare(control: &Link) -> Result<(Driver, u64), Step> {
    let mut config = [0; CONFIG_BYTES];
    let handle = receive(control, START, &mut config)?.ok_or(Step::Start)?;
    let volume = Volume::parse(&config).ok_or(Step::Start)?;
    let handle = Peripheral::from_owned(handle);
    let info = handle.info().map_err(|_| Step::Identity)?;
    let device = Device::polled(handle, &start(&info))?;
    let rings = device.dma(1)?;
    let area = device.dma(1)?;
    let at = rings.device_pages().first().copied().ok_or(Step::Memory)?;
    let driver = Driver::new(device, rings, area, volume).map_err(|_| Step::Device)?;
    Ok((driver, at))
}

/// What devmgr's START would say of the device, had this machine a devmgr.
fn start(info: &DeviceInfo) -> Start {
    macro_rules! block {
        ($field:ident) => {
            Block {
                phys: info.$field.phys,
                offset: info.$field.offset,
                length: info.$field.length,
            }
        };
    }
    Start {
        common: block!(common),
        notify: block!(notify),
        isr: block!(isr),
        device: block!(device),
        notify_off_multiplier: info.notify_off_multiplier,
        msix_table_size: 0,
        pci_device_id: info.device_id,
        location: info.location,
        name: *b"scsi\0\0\0\0",
        pci_subsystem_vendor_id: info.subsystem_vendor_id,
        pci_subsystem_id: info.subsystem_id,
    }
}

/// Serve until the kernel closes `control` or the device fails, then reset the device:
/// memory it may still write is freed only once it has.
fn run(mut driver: Driver, rings: u64, control: &Link) -> i32 {
    let status = match driver.open(rings) {
        Ok(()) => clients(&mut driver, control),
        Err(error) => error as i32,
    };
    let (mut device, rings, area) = driver.into_parts();
    if pci::reset(&mut device, RESET_POLLS).is_ok()
        && let Some(stopped) = device.stopped()
    {
        rings.free(&stopped);
        area.free(&stopped);
        status
    } else {
        Step::Wedged.status()
    }
}

/// Serve one client after another, with everything the last one wrote made durable
/// before the next is answered.
fn clients(driver: &mut Driver, control: &Link) -> i32 {
    loop {
        let client = match receive(control, CLIENT, &mut []) {
            Ok(Some(handle)) => Link::from_owned(handle),
            Ok(None) => return Step::Idle.status(),
            Err(step) => return step.status(),
        };
        if let Err(error) = session(driver, &client).and_then(|()| driver.flush()) {
            return error as i32;
        }
    }
}

/// Answer `client` until it goes. Only the device's failure ends the driver.
fn session(driver: &mut Driver, client: &Link) -> Result<(), Error> {
    let mut message = [0; MESSAGE];
    while client
        .wait_one(Signals::READABLE | Signals::PEER_CLOSED, Deadline::Never)
        .is_ok_and(|signals| signals.intersects(Signals::READABLE))
    {
        let Ok(read) = client.read(&mut message, &mut []) else {
            break;
        };
        let answer = driver.serve(&mut message, read.bytes)?;
        let sent = message
            .get(..answer)
            .is_some_and(|m| client.write(m).is_ok());
        if !sent {
            break;
        }
    }
    Ok(())
}
