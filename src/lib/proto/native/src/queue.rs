//! A virtio device whose queue the kernel holds: `ferrix_native_abi::queue`'s
//! calls, on the device's handle.
//!
//! Every one answers [`Error::AlreadyBound`] while another process has the
//! queue, [`Error::BadState`] while it is not open -- after a device that
//! said what no working device says, too, as the kernel then resets it --
//! and [`Error::Unsupported`] in a kernel that holds no queues.

use ferrix_native_abi::queue::{self, FINISHED_BYTES, OPENED_BYTES, Opened};
use ferrix_native_abi::types::PIN_READ_ONLY;

use crate::call::{Call, Syscall};
use crate::device::Device;
use crate::error::{Error, decode, decode_unit};
use crate::handle::{Object, register};
use crate::vmo::Vmo;

impl<S: Syscall> Device<S> {
    /// `DEVICE_QUEUE_OPEN`: turn the device on with those of `features` that
    /// are to be had, and a queue of at most `size` entries.
    ///
    /// # Errors
    ///
    /// [`Error::Unsupported`] for a device with no version 1 interface.
    pub fn queue_open(&self, features: u64, size: u16) -> Result<Opened, Error> {
        let mut out = [0; OPENED_BYTES];
        decode_unit(
            Call::new(queue::DEVICE_QUEUE_OPEN)
                .value(register(self.handle()))
                .value(features as usize)
                .value(usize::from(size))
                .output(&mut out)
                .make(self.syscall()),
        )?;
        Ok(Opened::from_bytes(out))
    }

    /// `DEVICE_QUEUE_PIN`: lend the device `length` bytes of `vmo` from
    /// `offset`, whole pages, until the queue closes; the pin's name.
    ///
    /// # Errors
    ///
    /// [`Error::LimitReached`] past what one device may be lent.
    pub fn queue_pin(
        &self,
        vmo: &Vmo<S>,
        offset: usize,
        length: usize,
        read_only: bool,
    ) -> Result<u32, Error> {
        let options = if read_only { PIN_READ_ONLY as usize } else { 0 };
        let named = decode(
            Call::new(queue::DEVICE_QUEUE_PIN)
                .value(register(self.handle()))
                .value(register(vmo.handle()))
                .value(offset)
                .value(length)
                .value(options)
                .make(self.syscall()),
        )?;
        u32::try_from(named).map_err(|_| Error::Unexpected(named))
    }

    /// `DEVICE_QUEUE_SUBMIT`: hand the device `chain` on the held queue
    /// `queue`, as `queue::Segment::to_bytes` writes each buffer, to be called
    /// `token`.
    ///
    /// # Errors
    ///
    /// [`Error::ShouldWait`] with no room, [`Error::AccessDenied`] for a
    /// buffer outside what was lent.
    pub fn queue_submit(
        &self,
        queue: usize,
        chain: &[[u8; queue::SEGMENT_BYTES]],
        token: u64,
    ) -> Result<(), Error> {
        decode_unit(
            Call::new(queue::DEVICE_QUEUE_SUBMIT)
                .value(register(self.handle()))
                .input(chain.as_flattened())
                .value(chain.len())
                .value(token as usize)
                .value(queue)
                .make(self.syscall()),
        )
    }

    /// `DEVICE_QUEUE_COMPLETE`: the chains the device has finished on the
    /// held queue `queue`, each as
    /// `queue::Finished::from_bytes` reads it, at the start of `out`; how
    /// many.
    ///
    /// # Errors
    ///
    /// As every call here.
    pub fn queue_complete(
        &self,
        queue: usize,
        out: &mut [[u8; FINISHED_BYTES]],
    ) -> Result<usize, Error> {
        let capacity = out.len();
        decode(
            Call::new(queue::DEVICE_QUEUE_COMPLETE)
                .value(register(self.handle()))
                .output(out.as_flattened_mut())
                .value(capacity)
                .value(queue)
                .make(self.syscall()),
        )
    }

    /// `DEVICE_QUEUE_CONFIG`: fill `out` from `offset` of the device's own
    /// configuration, and answer its status byte.
    ///
    /// # Errors
    ///
    /// [`Error::ShouldWait`] for a configuration that kept changing,
    /// [`Error::InvalidArgs`] past its end.
    pub fn queue_config(&self, offset: usize, out: &mut [u8]) -> Result<u8, Error> {
        let length = out.len();
        let status = decode(
            Call::new(queue::DEVICE_QUEUE_CONFIG)
                .value(register(self.handle()))
                .value(offset)
                .output(out)
                .value(length)
                .make(self.syscall()),
        )?;
        u8::try_from(status).map_err(|_| Error::Unexpected(status))
    }

    /// `DEVICE_QUEUE_CLOSE`: reset the device and take back what it was lent.
    ///
    /// # Errors
    ///
    /// [`Error::BadState`] for a device that would not reset.
    pub fn queue_close(&self) -> Result<(), Error> {
        decode_unit(
            Call::new(queue::DEVICE_QUEUE_CLOSE)
                .value(register(self.handle()))
                .make(self.syscall()),
        )
    }
}
