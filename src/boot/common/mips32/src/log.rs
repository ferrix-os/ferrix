//! Lines on the serial port the device tree names, a 16550 or LiteX's UART.

use core::ptr;
use core::sync::atomic::{AtomicU32, Ordering};

use ferrix_fdt::Fdt;

/// The uncached window onto the first 512 MiB of physical memory.
const KSEG1: u32 = 0xA000_0000;

/// LiteX's UART to use until the device tree has been read, for an exception
/// before that: its physical address in hexadecimal, given when the loader is
/// built (`MIPS32_EARLY_UART`). Zero without one.
const EARLY: u32 = match option_env!("MIPS32_EARLY_UART") {
    Some(text) => match u32::from_str_radix(text, 16) {
        Ok(address) => KSEG1 | address,
        Err(_) => panic!("MIPS32_EARLY_UART is not a hexadecimal address"),
    },
    None => 0,
};

/// The registers' address, zero for no port.
static BASE: AtomicU32 = AtomicU32::new(EARLY);
/// A 16550's register spacing as a shift, or [`LITEX`].
static KIND: AtomicU32 = AtomicU32::new(if EARLY == 0 { 0 } else { LITEX });
/// LiteX's UART rather than a 16550.
const LITEX: u32 = u32::MAX;

/// Use the console the device tree names, if it is one of the two.
pub(crate) fn init(tree: &Fdt<'_>) {
    let Some(node) = tree.console() else { return };
    let kind = if node.is_compatible("litex,liteuart") {
        LITEX
    } else if node.is_compatible("ns16550a") {
        node.property("reg-shift")
            .and_then(|property| property.as_u32())
            .unwrap_or(0)
            .min(4)
    } else {
        return;
    };
    let Some(registers) = node.reg().next() else {
        return;
    };
    KIND.store(kind, Ordering::Relaxed);
    BASE.store(KSEG1 | registers.address as u32, Ordering::Relaxed);
}

/// Send one byte.
fn byte(value: u8) {
    let base = BASE.load(Ordering::Relaxed) as usize;
    let kind = KIND.load(Ordering::Relaxed);
    if base == 0 {
        return;
    }
    // SAFETY: the registers of the port `init` found, in the uncached window:
    // LiteX's are words, data and then transmit-full; a 16550's are bytes, its
    // line status the fifth.
    unsafe {
        if kind == LITEX {
            while ptr::read_volatile((base + 4) as *const u32) != 0 {}
            ptr::write_volatile(base as *mut u32, u32::from(value));
        } else {
            while ptr::read_volatile((base + (5 << kind)) as *const u8) & 0x20 == 0 {}
            ptr::write_volatile(base as *mut u8, value);
        }
    }
}

/// The port as a `core::fmt` sink, for [`say!`].
#[derive(Debug)]
pub(crate) struct Writer;

impl core::fmt::Write for Writer {
    fn write_str(&mut self, value: &str) -> core::fmt::Result {
        for each in value.bytes() {
            if each == b'\n' {
                byte(b'\r');
            }
            byte(each);
        }
        Ok(())
    }
}

/// Print a line.
macro_rules! say {
    ($($argument:tt)*) => {{
        use core::fmt::Write as _;
        let _ = writeln!($crate::log::Writer, $($argument)*);
    }};
}
pub(crate) use say;
