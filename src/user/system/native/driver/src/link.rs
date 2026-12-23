//! A driver's end of a mediated device (`docs/DMA-MEDIATION.md`): what
//! stands where its registers and its pins would be.
//!
//! A mediator that is gone, or that ended this driver, reads as all ones,
//! as a PCI device that is gone does. No status reads zero then, so no
//! reset is ever taken for done that was not.

use ferrix_mediator::registers::Width;
use ferrix_mediator::wire::{BYTES, DOORBELL, Request, answered};
use ferrix_native_abi::handle::Handle;
use ferrix_native_abi::rights::{Requested, Rights};
use ferrix_native_abi::signals::Signals;
use ferrix_rt::Kernel;
use ferrix_rt::native::channel::Channel;
use ferrix_rt::native::handle::{Deadline, Object, OwnedHandle};
use ferrix_rt::native::port::Port;
use ferrix_rt::native::vmo::Vmo;

use crate::Step;
use crate::dma::Dma;

/// The mediator, from the driver's side.
pub(crate) struct Link {
    channel: Channel<Kernel>,
    /// The mediator's port, for doorbells.
    bell: Port<Kernel>,
    /// The device configuration's length.
    pub(crate) config_len: u32,
    /// Whether the device interrupts through MSI-X.
    pub(crate) msix: bool,
}

/// Wait for an answer on `channel`: its value and the handle with it.
fn answer(channel: &Channel<Kernel>) -> Option<(u64, Option<OwnedHandle<Kernel>>)> {
    let _ = channel
        .wait_one(Signals::READABLE | Signals::PEER_CLOSED, Deadline::Never)
        .ok()?;
    let mut bytes = [0_u8; BYTES];
    let mut handles = [Handle::INVALID; 1];
    let received = channel.read(&mut bytes, &mut handles).ok()?;
    let handle = (received.handles == 1).then(|| OwnedHandle::from_raw(Kernel, handles[0]));
    Some((answered(bytes.get(..received.bytes)?)?, handle))
}

impl Link {
    /// Take up the device behind `channel`, its wakes to come on `port`
    /// under `key`.
    pub(crate) fn bind(
        channel: Channel<Kernel>,
        port: &Port<Kernel>,
        key: u64,
    ) -> Result<Link, Step> {
        let key = u32::try_from(key).map_err(|_| Step::Events)?;
        let ours = port
            .as_owned()
            .duplicate(Requested::Exactly(Rights::WRITE | Rights::TRANSFER))
            .map_err(|_| Step::Events)?;
        channel
            .write_with(&Request::Bind { key }.encode(), [ours])
            .map_err(|_| Step::Registers)?;
        let (value, handle) = answer(&channel).ok_or(Step::Registers)?;
        Ok(Link {
            channel,
            bell: Port::from_owned(handle.ok_or(Step::Registers)?),
            config_len: value as u32,
            msix: value >> 32 != 0,
        })
    }

    /// Ask, and wait for the answer.
    fn ask(&self, request: Request) -> Option<(u64, Option<OwnedHandle<Kernel>>)> {
        self.channel.write(&request.encode()).ok()?;
        answer(&self.channel)
    }

    /// Read a common configuration register.
    pub(crate) fn read(&self, width: Width, offset: u32) -> u32 {
        self.ask(Request::Read { width, offset })
            .map_or(u32::MAX, |(value, _)| value as u32)
    }

    /// Write one, and wait until it is written.
    pub(crate) fn write(&self, width: Width, offset: u32, value: u32) {
        let _ = self.ask(Request::Write {
            width,
            offset,
            value,
        });
    }

    /// Read the device's own configuration.
    pub(crate) fn config(&self, width: Width, offset: u32) -> u32 {
        self.ask(Request::Config { width, offset })
            .map_or(u32::MAX, |(value, _)| value as u32)
    }

    /// Say that chains were published. A full port has as much queued
    /// already, and each makes the mediator look at the whole queue.
    pub(crate) fn notify(&self) {
        let _ = self.bell.queue(DOORBELL, [0; 2]);
    }

    /// Borrow `pages` pages.
    pub(crate) fn memory(&self, pages: usize) -> Result<Dma, Step> {
        let asked = u32::try_from(pages).map_err(|_| Step::Memory)?;
        match self.ask(Request::Memory { pages: asked }) {
            Some((region, Some(vmo))) => Dma::lent(Vmo::from_owned(vmo), pages, region),
            _ => Err(Step::Memory),
        }
    }
}
