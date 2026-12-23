//! The calls on a queue the kernel holds for a driver
//! (`docs/DMA-MEDIATION.md` §11): how a virtio device is driven on a virtual
//! machine with no IOMMU, in a kernel built with `dma_queues=kernel`.
//!
//! In no other kernel is a number here served: each answers as any number
//! nobody has, `ENOSYS`, and [`HELD`] is never set.
//!
//! Every call takes the device's handle with `MANAGE`. After
//! [`DEVICE_QUEUE_OPEN`] the queue is the calling process's until it closes
//! it; another's call is `ALREADY_BOUND` while that process lives.

/// `device_isolation`'s bit: the kernel holds the device's queue. Its driver
/// maps none of its registers, pins nothing to it and is told no address;
/// the calls here are all it has.
pub const HELD: u64 = 1 << 3;

/// `(device, features, size, out: *Opened)`. Reset the device, agree on those
/// of `features` that it has and the kernel allows, and give it a queue of at
/// most `size` entries. `NOT_SUPPORTED` for a device with no version 1
/// interface. Each of its queues has that size, and is named by its place
/// among those held: a disk's one is 0, as is a SCSI host's first request
/// queue; a network device receives on 0 and sends on 1. All interrupt by the
/// device's vector 0, which the driver makes first.
pub const DEVICE_QUEUE_OPEN: usize = 0x10F0;
/// `(device, vmo, offset, length, options)` → the pin's name. Lend the
/// device whole pages of `vmo`, until the queue is closed. `options` is 0 or
/// `PIN_READ_ONLY`.
pub const DEVICE_QUEUE_PIN: usize = 0x10F1;
/// `(device, chain: *Segment, count, token, queue)`. Hand the device a chain
/// of buffers on `queue`. `ACCESS_DENIED` for one outside what was lent, `SHOULD_WAIT`
/// for want of room.
pub const DEVICE_QUEUE_SUBMIT: usize = 0x10F2;
/// `(device, out: *Finished, capacity, queue)` → how many chains the device
/// has finished on `queue` that were written to `out`, at most [`COMPLETE_MOST`].
pub const DEVICE_QUEUE_COMPLETE: usize = 0x10F3;
/// `(device, offset, out, length)` → the device's status byte. Read
/// `length` bytes, at most [`CONFIG_MOST`], of its own configuration, all of
/// one generation.
pub const DEVICE_QUEUE_CONFIG: usize = 0x10F4;
/// `(device)`. Reset the device, and take back all it was lent. Done already
/// if the kernel reset it for saying what no working device says.
pub const DEVICE_QUEUE_CLOSE: usize = 0x10F5;

/// The most one [`DEVICE_QUEUE_SUBMIT`] takes.
pub const SUBMIT_MOST: usize = 64;
/// The most one [`DEVICE_QUEUE_COMPLETE`] answers.
pub const COMPLETE_MOST: usize = 32;
/// The most one [`DEVICE_QUEUE_CONFIG`] reads.
pub const CONFIG_MOST: usize = 64;

/// A segment's flag: the device writes it.
pub const DEVICE_WRITES: u32 = 1;

/// One buffer of a chain. It may not cross the end of a page.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Segment {
    /// The pin it is in.
    pub slot: u32,
    /// Bytes into the pin.
    pub offset: u32,
    /// Bytes long.
    pub len: u32,
    /// [`DEVICE_WRITES`] or nothing.
    pub flags: u32,
}

/// Bytes of a [`Segment`].
pub const SEGMENT_BYTES: usize = 16;

impl Segment {
    /// As it travels.
    #[must_use]
    pub fn to_bytes(self) -> [u8; SEGMENT_BYTES] {
        words([self.slot, self.offset, self.len, self.flags])
    }

    /// As it came.
    #[must_use]
    pub fn from_bytes(bytes: [u8; SEGMENT_BYTES]) -> Self {
        let [slot, offset, len, flags] = unwords(bytes);
        Segment {
            slot,
            offset,
            len,
            flags,
        }
    }
}

/// A chain the device has finished.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Finished {
    /// What the driver called it.
    pub token: u64,
    /// Bytes the device says it wrote.
    pub written: u32,
    /// Zero.
    pub reserved: u32,
}

/// Bytes of a [`Finished`].
pub const FINISHED_BYTES: usize = 16;

impl Finished {
    /// As it travels.
    #[must_use]
    pub fn to_bytes(self) -> [u8; FINISHED_BYTES] {
        let (low, high) = halves(self.token);
        words([low, high, self.written, self.reserved])
    }

    /// As it came.
    #[must_use]
    pub fn from_bytes(bytes: [u8; FINISHED_BYTES]) -> Self {
        let [low, high, written, reserved] = unwords(bytes);
        Finished {
            token: whole(low, high),
            written,
            reserved,
        }
    }
}

/// What [`DEVICE_QUEUE_OPEN`] agreed.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Opened {
    /// The features.
    pub features: u64,
    /// The queue's entries.
    pub size: u32,
    /// Bytes of the device's own configuration.
    pub config: u32,
}

/// Bytes of an [`Opened`].
pub const OPENED_BYTES: usize = 16;

impl Opened {
    /// As it travels.
    #[must_use]
    pub fn to_bytes(self) -> [u8; OPENED_BYTES] {
        let (low, high) = halves(self.features);
        words([low, high, self.size, self.config])
    }

    /// As it came.
    #[must_use]
    pub fn from_bytes(bytes: [u8; OPENED_BYTES]) -> Self {
        let [low, high, size, config] = unwords(bytes);
        Opened {
            features: whole(low, high),
            size,
            config,
        }
    }
}

/// `value`'s halves in memory order.
fn halves(value: u64) -> (u32, u32) {
    let [a, b, c, d, e, f, g, h] = value.to_ne_bytes();
    (
        u32::from_ne_bytes([a, b, c, d]),
        u32::from_ne_bytes([e, f, g, h]),
    )
}

/// [`halves`] undone.
fn whole(first: u32, second: u32) -> u64 {
    let [a, b, c, d] = first.to_ne_bytes();
    let [e, f, g, h] = second.to_ne_bytes();
    u64::from_ne_bytes([a, b, c, d, e, f, g, h])
}

/// Four words as bytes.
fn words(words: [u32; 4]) -> [u8; 16] {
    let mut bytes = [0; 16];
    for (to, word) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(words) {
        *to = word.to_ne_bytes();
    }
    bytes
}

/// [`words`] undone.
fn unwords(bytes: [u8; 16]) -> [u32; 4] {
    let mut words = [0; 4];
    for (to, from) in words.iter_mut().zip(bytes.as_chunks::<4>().0) {
        *to = u32::from_ne_bytes(*from);
    }
    words
}
