//! A virtio device whose queue the kernel holds (`docs/DMA-MEDIATION.md`
//! §11): what a driver has where there is no IOMMU. It maps no register and
//! learns no address; it names memory by the pin and the offset, and the
//! kernel checks each and writes the queue.

use core::marker::PhantomData;

use ferrix_blkring::control::Start;
use ferrix_native_abi::queue::{FINISHED_BYTES, Finished, Opened, Segment};
use ferrix_rt::Kernel;
use ferrix_rt::native::device::{Device as DeviceHandle, Interrupt};
use ferrix_rt::native::error::Error;
use ferrix_rt::native::port::Port;

use crate::dma::{Dma, PAGE};
use crate::start::Bind;
use crate::virtio::Kind;
use crate::{Step, Stopped, Stuck};

/// The most buffers one chain has.
pub const MOST_SEGMENTS: usize = ferrix_native_abi::queue::SUBMIT_MOST;

/// Memory lent to the device.
#[derive(Debug)]
pub struct Lent {
    /// This process's view of it.
    pub memory: Dma,
    /// The pin's name.
    slot: u32,
}

impl Lent {
    /// The `len` bytes at `offset`, for a chain; `writes` if the device
    /// writes them.
    #[must_use]
    pub const fn segment(&self, offset: u32, len: u32, writes: bool) -> Segment {
        Segment {
            slot: self.slot,
            offset,
            len,
            flags: writes as u32,
        }
    }
}

/// A virtio device of kind `K` whose queue the kernel holds.
#[derive(Debug)]
pub struct Device<K: Kind> {
    handle: DeviceHandle<Kernel>,
    interrupt: Interrupt<Kernel>,
    kind: PhantomData<K>,
}

/// Whether START is for such a device: it names no register.
#[must_use]
pub const fn is_held(start: &Start) -> bool {
    start.common.length == 0
}

impl<K: Kind> Bind for Device<K> {
    fn bind(
        handle: DeviceHandle<Kernel>,
        start: &Start,
        port: &Port<Kernel>,
        key: u64,
    ) -> Result<Self, Step> {
        if !K::matches(start.pci_device_id) {
            return Err(Step::Identity);
        }
        let interrupt = handle.interrupt(0).map_err(|_| Step::Registers)?;
        interrupt.bind(port, key).map_err(|_| Step::Events)?;
        Ok(Device {
            handle,
            interrupt,
            kind: PhantomData,
        })
    }
}

impl<K: Kind> Device<K> {
    /// Turn the device on, with those of `features` it has and a queue of at most
    /// `size` entries.
    ///
    /// # Errors
    ///
    /// [`Error::Unsupported`] for a device with no version 1 interface.
    pub fn open(&self, features: u64, size: u16) -> Result<Opened, Error> {
        self.handle.queue_open(features, size)
    }

    /// `pages` pages lent to the device until it is closed.
    ///
    /// # Errors
    ///
    /// [`Step::Memory`] if they cannot be had.
    pub fn lend(&self, pages: usize) -> Result<Lent, Step> {
        let memory = Dma::unpinned(pages)?;
        let slot = self
            .handle
            .queue_pin(memory.vmo(), 0, pages * PAGE, false)
            .map_err(|_| Step::Memory)?;
        Ok(Lent { memory, slot })
    }

    /// Hand the device `chain` on its held queue `queue`, to be called `token`.
    ///
    /// # Errors
    ///
    /// [`Error::ShouldWait`] with no room now; [`Error::TooBig`] past
    /// [`MOST_SEGMENTS`].
    pub fn submit(&self, queue: usize, chain: &[Segment], token: u64) -> Result<(), Error> {
        let mut bytes = [[0; 16]; MOST_SEGMENTS];
        let used = bytes.get_mut(..chain.len()).ok_or(Error::TooBig)?;
        for (to, segment) in used.iter_mut().zip(chain) {
            *to = segment.to_bytes();
        }
        self.handle.queue_submit(queue, used, token)
    }

    /// The chains finished since on its held queue `queue`, at the start of `out`; how many.
    ///
    /// # Errors
    ///
    /// [`Error::BadState`] once the device broke the protocol.
    pub fn finished(&self, queue: usize, out: &mut [Finished]) -> Result<usize, Error> {
        let mut bytes = [[0; FINISHED_BYTES]; ferrix_native_abi::queue::COMPLETE_MOST];
        let most = out.len().min(bytes.len());
        let count = self
            .handle
            .queue_complete(queue, bytes.get_mut(..most).unwrap_or_default())?;
        for (to, from) in out.iter_mut().zip(bytes.iter().take(count)) {
            *to = Finished::from_bytes(*from);
        }
        Ok(count)
    }

    /// Fill `out` from the start of the device's own configuration; its
    /// status byte.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgs`] past the configuration's end.
    pub fn config(&self, out: &mut [u8]) -> Result<u8, Error> {
        self.handle.queue_config(0, out)
    }

    /// Let the device interrupt again.
    pub fn acknowledge_interrupt(&self) {
        let _ = self.interrupt.ack();
    }

    /// Reset the device; the proof, for its memory.
    ///
    /// # Errors
    ///
    /// [`Stuck`] for a device that would not, whose pages the kernel keeps.
    pub fn close(&self) -> Result<Stopped, Stuck> {
        self.handle
            .queue_close()
            .map(|()| Stopped(()))
            .map_err(|_| Stuck)
    }
}
