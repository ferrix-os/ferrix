//! `LiteEth`'s MAC (`litex,liteeth`): its registers and frame buffers.
//!
//! Used by the driver process beside this. The device never reaches memory:
//! whoever holds it can disturb the network and nothing else.
#![no_std]

use core::ptr;

use ferrix_native_abi::types::IoMappingSpec;
use ferrix_netring::batch::Batch;
use ferrix_rt::Kernel;
use ferrix_rt::native::device::{Device, IoMapping};

/// The station address of the MAC's software side: `LiteEth`'s own, locally set.
pub const MAC: [u8; 6] = [0x10, 0xe2, 0xd5, 0, 0, 1];
/// The registers' page and the buffers, as the kernel's admission holds the
/// device tree to (`discovery::appliance`).
const REGISTERS: IoMappingSpec = IoMappingSpec {
    phys: 0xf000_2000,
    len: 0x1000,
};
/// Two receive buffers, then two transmit buffers.
const BUFFERS: IoMappingSpec = IoMappingSpec {
    phys: 0x8000_0000,
    len: 0x2000,
};
/// Bytes of one buffer.
const SLOT: usize = 2048;
/// Buffers in each direction.
const SLOTS: usize = 2;
/// The shortest frame Ethernet carries, without its checksum.
const SHORTEST: usize = 60;

/// The buffer a received frame is in.
const WRITER_SLOT: usize = 0x00;
/// Its length.
const WRITER_LENGTH: usize = 0x04;
/// How many frames found both buffers full, since power-on.
const WRITER_ERRORS: usize = 0x08;
/// How many frames began wrongly, and how many had a wrong checksum.
const PREAMBLE_ERRORS: usize = 0x3c;
const CHECKSUM_ERRORS: usize = 0x40;
/// Whether one is waiting; writing 1 gives its buffer back.
const WRITER_PENDING: usize = 0x10;
/// Whether a waiting one raises the interrupt.
const WRITER_ENABLE: usize = 0x14;
/// Send what `READER_SLOT` and `READER_LENGTH` say.
const READER_START: usize = 0x18;
/// Whether another send may be asked for.
const READER_READY: usize = 0x1c;
/// The buffer to send.
const READER_SLOT: usize = 0x24;
/// Its length.
const READER_LENGTH: usize = 0x28;

/// Mapped device memory.
#[derive(Debug)]
struct Block {
    /// Kept so the mapping stays.
    _mapping: IoMapping<Kernel>,
    /// Where it starts.
    base: usize,
    /// How long it is.
    len: usize,
}

impl Block {
    fn map(device: &Device<Kernel>, spec: IoMappingSpec) -> Option<Block> {
        let len = usize::try_from(spec.len).ok()?;
        let mapping = device.io_mapping(spec).ok()?;
        let base = mapping.map(None).ok()?;
        Some(Block {
            _mapping: mapping,
            base,
            len,
        })
    }

    fn read(&self, offset: usize) -> u32 {
        assert!(
            offset.is_multiple_of(4) && offset < self.len,
            "an aligned word inside the block"
        );
        // SAFETY: device memory the kernel mapped for this process for as long
        // as `_mapping` lives; the offset is aligned and inside it.
        unsafe { ptr::read_volatile((self.base + offset) as *const u32) }
    }

    fn write(&mut self, offset: usize, value: u32) {
        assert!(
            offset.is_multiple_of(4) && offset < self.len,
            "an aligned word inside the block"
        );
        // SAFETY: as for `read`, and the mapping is writable.
        unsafe { ptr::write_volatile((self.base + offset) as *mut u32, value) }
    }
}

/// The MAC.
#[derive(Debug)]
pub struct Mac {
    registers: Block,
    buffers: Block,
    /// The transmit buffer to fill next.
    next: usize,
    /// This board's IPv4 address in two halves, once it has said it.
    address: Option<[u16; 2]>,
    /// What [`Mac::counted`] answered when the MAC was mapped.
    before: [u32; 2],
}

impl Mac {
    /// Map `device`'s registers and buffers; `None` if it is not this one.
    #[must_use]
    pub fn new(device: &Device<Kernel>) -> Option<Mac> {
        let mut mac = Mac {
            registers: Block::map(device, REGISTERS)?,
            buffers: Block::map(device, BUFFERS)?,
            next: 0,
            address: None,
            before: [0; 2],
        };
        mac.before = mac.counted();
        Some(mac)
    }

    /// The MAC's own counts of frames it could not take, since power-on: for
    /// want of a buffer, and because they came damaged.
    fn counted(&self) -> [u32; 2] {
        [
            self.registers.read(WRITER_ERRORS),
            self.registers
                .read(PREAMBLE_ERRORS)
                .wrapping_add(self.registers.read(CHECKSUM_ERRORS)),
        ]
    }

    /// Every frame lost so far, as the server is told it: the low half counts
    /// those there was no room for, `dropped` by software among them; the high
    /// half those that came damaged. Three slow reads, so not for each frame.
    #[must_use]
    pub fn lost(&self, dropped: u64) -> u64 {
        let [full, damaged] = self.counted();
        let [full_before, damaged_before] = self.before;
        let room = dropped.saturating_add(u64::from(full.wrapping_sub(full_before)));
        room.min(u64::from(u32::MAX)) | u64::from(damaged.wrapping_sub(damaged_before)) << 32
    }

    /// Have a waiting frame raise the interrupt.
    pub fn enable_interrupt(&mut self) {
        self.registers.write(WRITER_ENABLE, 1);
    }

    /// Copy the next received frame out and give its buffer back. False: none
    /// was waiting.
    pub fn receive(&mut self, batch: &mut Batch, dropped: &mut u64) -> bool {
        if self.registers.read(WRITER_PENDING) & 1 == 0 {
            return false;
        }
        let slot = self.registers.read(WRITER_SLOT) as usize % SLOTS;
        let length = self.registers.read(WRITER_LENGTH) as usize;
        if !self.wanted(slot * SLOT, length) {
            self.registers.write(WRITER_PENDING, 1);
            return true;
        }
        if let Some(out) = batch.reserve(length) {
            for (word, bytes) in out.chunks_mut(4).enumerate() {
                let value = self.buffers.read(slot * SLOT + word * 4).to_le_bytes();
                for (to, from) in bytes.iter_mut().zip(value) {
                    *to = from;
                }
            }
        } else {
            *dropped = dropped.saturating_add(1);
        }
        self.registers.write(WRITER_PENDING, 1);
        true
    }

    /// Whether the web server could have a use for the frame at `base`: all sent
    /// to one station, and of those sent to everyone the ones that ask for this
    /// board's address or offer it one. A home network sends several of the
    /// others a second, and each would wake the server for nothing.
    fn wanted(&self, base: usize, length: usize) -> bool {
        let half = |at: usize| {
            let word = self.buffers.read(base + (at & !3)) >> ((at & 2) * 8);
            (word as u16).swap_bytes()
        };
        let to_all = self.buffers.read(base) & 1 != 0;
        if !to_all || length < 42 {
            return !to_all;
        }
        match half(12) {
            // ARP: the address asked for.
            0x0806 => self.address.is_none_or(|ours| [half(38), half(40)] == ours),
            // IPv4 without options, UDP, to a DHCP client.
            0x0800 => half(14) >> 8 == 0x45 && half(22) & 0xff == 17 && half(36) == 68,
            _ => false,
        }
    }

    /// Learn this board's address from what it sends: an ARP packet's sender.
    fn learn(&mut self, frame: &[u8]) {
        if let Some(&[0x08, 0x06]) = frame.get(12..14)
            && let Some(&[a, b, c, d]) = frame.get(28..32)
            && [a, b, c, d] != [0; 4]
        {
            self.address = Some([u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d])]);
        }
    }

    /// Whether another frame can be sent.
    #[must_use]
    pub fn ready(&self) -> bool {
        self.registers.read(READER_READY) & 1 != 0
    }

    /// Send `frame`; only after [`Mac::ready`].
    pub fn send(&mut self, frame: &[u8]) {
        self.learn(frame);
        let base = (SLOTS + self.next) * SLOT;
        let length = frame.len().clamp(SHORTEST, SLOT);
        let mut words = frame.chunks(4);
        for at in (0..length).step_by(4) {
            let mut value = [0_u8; 4];
            for (to, from) in value.iter_mut().zip(words.next().unwrap_or_default()) {
                *to = *from;
            }
            self.buffers.write(base + at, u32::from_le_bytes(value));
        }
        self.registers.write(READER_SLOT, self.next as u32);
        self.registers.write(READER_LENGTH, length as u32);
        self.registers.write(READER_START, 1);
        self.next = (self.next + 1) % SLOTS;
    }
}
