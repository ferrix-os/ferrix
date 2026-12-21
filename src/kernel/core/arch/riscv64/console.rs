//! The console on RISC-V: the SBI's, through the legacy `putchar` and
//! `getchar` every implementation answers. Slow, and enough to boot on; the
//! 16550 on QEMU's `virt` and the softcores' UARTs get drivers of their own.

use super::sbi;

/// Nothing to bring up: the firmware's console is already the machine's.
pub(crate) const fn init() {}

/// Send one byte.
pub(crate) fn write_byte(byte: u8) {
    sbi::console_put(byte);
}

/// One received byte, if one is waiting.
pub(crate) fn read_byte() -> Option<u8> {
    sbi::console_get()
}

/// How many bytes the port takes now without anyone waiting: the SBI's
/// `putchar` returns once the byte is sent, so always one more.
pub(crate) const fn transmit_room() -> usize {
    1
}

/// Hand the port one byte.
pub(crate) fn put(byte: u8) {
    sbi::console_put(byte);
}

/// The SBI's console does not interrupt, and needs none to send.
pub(crate) const fn transmit_interrupt(_on: bool) {}

/// Nothing is ever pending from a console that does not interrupt.
pub(crate) const fn interrupt_pending() -> bool {
    false
}

// CHECKS-ONLY: stages_check.rs; home: in crate
/// What the console sends from, for the boot line.
pub fn transmit_buffer() -> &'static str {
    "the SBI's console, synchronous"
}

/// Nothing to wait for: every byte is sent when `put` returns.
pub(crate) const fn drain() {}
