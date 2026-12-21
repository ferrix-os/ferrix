//! A console port that belongs to a board rather than to an architecture:
//! what the core asks of it, and nothing of any one board's.
//!
//! Each architecture drives the port its own machines share -- the PL011 on
//! the Arm pair, the 16550 on x86-64 -- itself. A system on chip with a UART
//! of its own design, as the STM32MP1's USART is, is board support: a board
//! crate under `src/kernel/extensions/board/` describes it as a [`Uart`], and
//! the composition root registers it first thing, before the console is
//! brought up, when the profile builds that crate in (`board_uart`,
//! `docs/BUILD-FLAGS.md`). The architecture's console then offers it beside
//! its own port, by the tree's `compatible` and by `console=`. A kernel built
//! with `board_uart=none` registers none, and drives its own port alone.
//!
//! The one port is a [`Once`]: read without a lock, so the console can write
//! through it from a panic.

use ferrix_sync::Once;

use crate::early::{EarlyError, EarlyMemory};

/// A board's console port, as its support describes it.
///
/// Its entries are called only after [`init`](Self::init) has mapped the
/// port, and each keeps the silence a driver keeps before then.
#[derive(Debug)]
pub struct Uart {
    /// The `compatible` string a device tree gives the port.
    pub compatible: &'static str,
    /// What `console=` names it.
    pub console: &'static str,
    /// Map the registers at physical address `phys` and record where they
    /// landed.
    pub init: fn(&mut EarlyMemory, u64) -> Result<(), EarlyError>,
    /// Interrupt when a received byte is waiting.
    pub enable_receive_interrupt: fn(),
    /// Send one byte, waiting for room.
    pub write_byte: fn(u8),
    /// Wait until everything written has been sent.
    pub drain: fn(),
    /// One received byte, if one is waiting.
    pub read_byte: fn() -> Option<u8>,
    /// How many bytes it can take now without anyone waiting.
    pub transmit_room: fn() -> usize,
    /// Hand it one byte, for a caller `transmit_room` said it had room for.
    pub put: fn(u8),
    /// Interrupt when it can take more to send, or stop.
    pub transmit_interrupt: fn(bool),
    /// What it sends from, for the boot line that says how the console sends.
    pub transmit_buffer: fn() -> &'static str,
}

/// The board's [`Uart`], if its support registered one.
static UART: Once<&'static Uart> = Once::new();

/// Offer `uart` to the console. The first registration stands.
pub fn register(uart: &'static Uart) {
    let _ = UART.call_once(|| uart);
}

/// The board's port, if one was registered.
#[cfg_attr(
    not(target_arch = "arm"),
    expect(dead_code, reason = "only the ARMv7-A console offers a board's port")
)]
pub(crate) fn registered() -> Option<&'static Uart> {
    UART.get().copied()
}
