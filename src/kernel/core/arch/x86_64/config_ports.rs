//! PCI configuration mechanism 1: a function's first 256 bytes of
//! configuration space, reached through the port pair 0xCF8 and 0xCFC.
//!
//! The pair is one selector and one window for the whole machine, so every
//! access holds [`Selector`], which masks interrupts, and puts the selector
//! back as it found it. The lock is a leaf: nothing is locked under it, and it
//! is taken under a node's configuration lock.

use super::{Irq, cpu};
use ferrix_sync::{IrqSpinLock, IrqSpinLockGuard};

/// The port that selects a function and a dword of its space.
const ADDRESS: u16 = 0xcf8;
/// The port the selected dword is read and written through.
pub(super) const DATA: u16 = 0xcfc;
/// Held for as long as what [`ADDRESS`] selects matters.
static SELECTOR: IrqSpinLock<(), Irq> = IrqSpinLock::new(());

/// Read a 32-bit word from an I/O port.
///
/// # Safety
/// (DEVICE) Caller must own the selector and supply a readable 32-bit port.
unsafe fn inl(port: u16) -> u32 {
    let value;
    // SAFETY: (DEVICE) the caller owns this readable port.
    unsafe {
        core::arch::asm!("in eax, dx", out("eax") value, in("dx") port, options(nomem, nostack, preserves_flags));
    }
    value
}

/// The port pair, for as long as this is held: what [`ADDRESS`] selected
/// before is put back when it goes, the lock still held.
pub(super) struct Selector {
    saved: u32,
    _guard: IrqSpinLockGuard<'static, (), Irq>,
}

impl Selector {
    /// Wait for the pair.
    pub(super) fn take() -> Self {
        let _guard = SELECTOR.lock();
        let mut pair = Selector { saved: 0, _guard };
        pair.saved = pair.read(ADDRESS);
        pair
    }

    /// Select the dword `selector` names.
    pub(super) fn select(&self, selector: u32) {
        // SAFETY: (DEVICE) the lock is held; a selector alone moves no data.
        unsafe { cpu::outl(ADDRESS, selector) };
    }

    /// Read `port`, one of the pair.
    pub(super) fn read(&self, port: u16) -> u32 {
        // SAFETY: (DEVICE) the lock is held for as long as this.
        unsafe { inl(port) }
    }
}

impl Drop for Selector {
    fn drop(&mut self) {
        self.select(self.saved);
    }
}

#[cfg(ferrix_dma_queues = "kernel")]
pub use function::Ports;

/// One function's configuration space, for a machine whose firmware describes
/// no window onto it.
#[cfg(ferrix_dma_queues = "kernel")]
mod function {
    use super::super::cpu;
    use super::{ADDRESS, DATA, Selector};
    use ferrix_pci::Address;

    /// The selector's bit that turns configuration cycles on.
    const ENABLE: u32 = 0x8000_0000;
    /// Bytes of configuration space mechanism 1 reaches.
    const BYTES: u64 = 256;

    /// A function, by what selects its first dword.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub struct Ports(u32);

    impl Ports {
        /// `function`'s space, if it is in the one segment the ports reach.
        #[must_use]
        pub fn of(function: Address) -> Option<Self> {
            (function.segment() == 0)
                .then(|| Ports(ENABLE | (u32::from(function.requester_id()) << 8)))
        }

        /// Whether the machine has the port pair: the selector keeps what is
        /// written to it, where a port with nothing behind it reads all ones.
        #[must_use]
        pub fn present() -> bool {
            let pair = Selector::take();
            pair.select(ENABLE);
            pair.read(ADDRESS) == ENABLE
        }

        /// Run `access` on the port for `width` bytes at `offset`, with the
        /// function selected; `None`, touching nothing, for an access outside
        /// the space or not aligned to its width.
        fn selected<T>(
            self,
            offset: u64,
            width: u64,
            access: impl FnOnce(&Selector, u16) -> T,
        ) -> Option<T> {
            let inside = offset.is_multiple_of(width)
                && offset.checked_add(width).is_some_and(|end| end <= BYTES);
            if !inside {
                return None;
            }
            let pair = Selector::take();
            pair.select(self.0 | (offset as u32 & 0xfc));
            Some(access(&pair, DATA + (offset as u16 & 3)))
        }

        /// Read 8 bits at `offset`.
        #[must_use]
        pub fn read8(self, offset: u64) -> u8 {
            // SAFETY: (DEVICE) `selected` owns the window while this runs.
            self.selected(offset, 1, |_, port| unsafe { cpu::inb(port) })
                .unwrap_or(u8::MAX)
        }

        /// Read 16 bits at `offset`.
        #[must_use]
        pub fn read16(self, offset: u64) -> u16 {
            // SAFETY: (DEVICE) as `read8`.
            self.selected(offset, 2, |_, port| unsafe { cpu::inw(port) })
                .unwrap_or(u16::MAX)
        }

        /// Read 32 bits at `offset`.
        #[must_use]
        pub fn read32(self, offset: u64) -> u32 {
            self.selected(offset, 4, Selector::read).unwrap_or(u32::MAX)
        }

        /// Write 8 bits at `offset`, and no neighbour of theirs.
        pub fn write8(self, offset: u64, value: u8) {
            // SAFETY: (DEVICE) as `read8`; the write is the caller's to make.
            let _ = self.selected(offset, 1, |_, port| unsafe { cpu::outb(port, value) });
        }

        /// Write 16 bits at `offset`, and no neighbour of theirs.
        pub fn write16(self, offset: u64, value: u16) {
            // SAFETY: (DEVICE) as `write8`.
            let _ = self.selected(offset, 2, |_, port| unsafe { cpu::outw(port, value) });
        }

        /// Write 32 bits at `offset`.
        pub fn write32(self, offset: u64, value: u32) {
            // SAFETY: (DEVICE) as `write8`.
            let _ = self.selected(offset, 4, |_, port| unsafe { cpu::outl(port, value) });
        }
    }
}
