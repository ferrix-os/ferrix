//! The serial port: a 16550, which QEMU's Malta board has, or LiteX's UART,
//! which a softcore on an FPGA has. Both are reached through the uncached
//! unmapped window, so the console needs no translation and works before,
//! and after, anything that goes wrong with one.

use core::sync::atomic::{AtomicU32, Ordering};

use ferrix_fdt::{Fdt, Node};

use super::mmio;
use crate::early::EarlyError;

/// The uncached unmapped window, `kseg1`, onto the first 512 MiB.
const KSEG1: u64 = 0xA000_0000;
/// Its size.
const WINDOW: u64 = 0x2000_0000;

/// Which port, and so how its registers are used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Port {
    /// A 16550, its registers a byte wide and `1 << shift` apart.
    Ns16550 = 1,
    /// LiteX's UART, its registers a word wide.
    Litex = 2,
}

/// The port in use, zero for none; its registers' address; their spacing.
static PORT: AtomicU32 = AtomicU32::new(0);
static BASE: AtomicU32 = AtomicU32::new(0);
static SHIFT: AtomicU32 = AtomicU32::new(0);

/// 16550 registers.
mod ns16550 {
    pub(super) const DATA: u32 = 0;
    pub(super) const LINE_STATUS: u32 = 5;
    pub(super) const RECEIVED: u32 = 1 << 0;
    pub(super) const HOLDING_EMPTY: u32 = 1 << 5;
    pub(super) const ALL_SENT: u32 = 1 << 6;
}

/// LiteX UART registers, by word.
mod litex {
    pub(super) const DATA: u32 = 0;
    pub(super) const TX_FULL: u32 = 1;
    pub(super) const RX_EMPTY: u32 = 2;
    pub(super) const EVENT_PENDING: u32 = 4;
    pub(super) const EVENT_ENABLE: u32 = 5;
    pub(super) const TX_EMPTY: u32 = 6;
    pub(super) const EVENT_RECEIVE: u32 = 1 << 1;
}

impl Port {
    fn of(node: &Node<'_>) -> Option<Port> {
        if node.is_compatible("ns16550a") || node.is_compatible("ns16550") {
            Some(Port::Ns16550)
        } else if node.is_compatible("litex,liteuart") {
            Some(Port::Litex)
        } else {
            None
        }
    }
}

fn port() -> Option<Port> {
    match PORT.load(Ordering::Relaxed) {
        1 => Some(Port::Ns16550),
        2 => Some(Port::Litex),
        _ => None,
    }
}

/// Read register `index` of the port.
fn read(port: Port, index: u32) -> u32 {
    let base = u64::from(BASE.load(Ordering::Relaxed));
    match port {
        // SAFETY: (DEVICE) `init` checked that the window holds the registers.
        Port::Ns16550 => unsafe {
            u32::from(mmio::read8(
                base + u64::from(index << SHIFT.load(Ordering::Relaxed)),
            ))
        },
        // SAFETY: (DEVICE) as above.
        Port::Litex => unsafe { mmio::read32(base + u64::from(index * 4)) },
    }
}

/// Write register `index` of the port.
fn write(port: Port, index: u32, value: u32) {
    let base = u64::from(BASE.load(Ordering::Relaxed));
    match port {
        // SAFETY: (DEVICE) `init` checked that the window holds the registers.
        Port::Ns16550 => unsafe {
            mmio::write8(
                base + u64::from(index << SHIFT.load(Ordering::Relaxed)),
                value as u8,
            );
        },
        // SAFETY: (DEVICE) as above.
        Port::Litex => unsafe { mmio::write32(base + u64::from(index * 4), value) },
    }
}

/// Use the port the device tree names as the console.
pub(crate) fn init(tree: &Fdt<'_>) -> Result<(), EarlyError> {
    let node = tree.console().ok_or(EarlyError::NoConsole)?;
    let port = Port::of(&node).ok_or(EarlyError::NoConsole)?;
    let registers = node.reg().next().ok_or(EarlyError::NoConsole)?;
    if registers.address >= WINDOW - 0x1000 {
        return Err(EarlyError::NoConsole);
    }
    let shift = node
        .property("reg-shift")
        .and_then(|property| property.as_u32())
        .unwrap_or(0);
    SHIFT.store(shift.min(4), Ordering::Relaxed);
    BASE.store((KSEG1 + registers.address) as u32, Ordering::Relaxed);
    PORT.store(port as u32, Ordering::Relaxed);
    Ok(())
}

/// The interrupt line the port raises, where it goes straight to the
/// processor. Malta's goes through a PC's interrupt controller, which this
/// port does not drive, so there the console is polled.
pub(crate) fn receive_interrupt(tree: &Fdt<'_>) -> Option<u32> {
    let node = tree.console()?;
    if port() != Some(Port::Litex) {
        return None;
    }
    node.property("interrupts")?
        .as_u32()
        .filter(|line| (2..super::timer::IRQ).contains(line))
}

/// Raise that line for a received byte.
pub(crate) fn enable_receive_interrupt() {
    if port() == Some(Port::Litex) {
        write(Port::Litex, litex::EVENT_ENABLE, litex::EVENT_RECEIVE);
    }
}

/// Whether the port takes a byte now.
fn has_room(port: Port) -> bool {
    match port {
        Port::Ns16550 => read(port, ns16550::LINE_STATUS) & ns16550::HOLDING_EMPTY != 0,
        Port::Litex => read(port, litex::TX_FULL) == 0,
    }
}

/// Send a byte, waiting for room.
pub(crate) fn write_byte(byte: u8) {
    let Some(port) = port() else { return };
    while !has_room(port) {
        core::hint::spin_loop();
    }
    put(byte);
}

/// Send a byte there is room for.
pub(crate) fn put(byte: u8) {
    match port() {
        Some(port @ Port::Ns16550) => write(port, ns16550::DATA, u32::from(byte)),
        Some(port @ Port::Litex) => write(port, litex::DATA, u32::from(byte)),
        None => {}
    }
}

/// A received byte, if there is one.
pub(crate) fn read_byte() -> Option<u8> {
    let port = port()?;
    match port {
        Port::Ns16550 => (read(port, ns16550::LINE_STATUS) & ns16550::RECEIVED != 0)
            .then(|| read(port, ns16550::DATA) as u8),
        Port::Litex => {
            if read(port, litex::RX_EMPTY) != 0 {
                return None;
            }
            let byte = read(port, litex::DATA) as u8;
            write(port, litex::EVENT_PENDING, litex::EVENT_RECEIVE);
            Some(byte)
        }
    }
}

/// How many bytes there is room for: at least so many.
pub(crate) fn transmit_room() -> usize {
    port().map_or(0, |port| usize::from(has_room(port)))
}

/// Wait until everything sent has left.
pub(crate) fn drain() {
    let Some(port) = port() else { return };
    let sent = || match port {
        Port::Ns16550 => read(port, ns16550::LINE_STATUS) & ns16550::ALL_SENT != 0,
        Port::Litex => read(port, litex::TX_EMPTY) != 0,
    };
    while !sent() {
        core::hint::spin_loop();
    }
}

/// Neither port is asked for a transmit interrupt.
pub(crate) const fn transmit_interrupt(_on: bool) {}

/// No interrupt of the port's is taken outside the ordinary way.
pub(crate) const fn interrupt_pending() -> bool {
    false
}

// CHECKS-ONLY: stages_check.rs; home: in crate
/// What holds bytes on their way out.
pub fn transmit_buffer() -> &'static str {
    match port() {
        Some(Port::Ns16550) => "a 16550",
        Some(Port::Litex) => "LiteX's UART",
        None => "no port",
    }
}
