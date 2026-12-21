//! The Ferrix kernel's STM32 USART (the DK1's STM32MP157): a console port of
//! ST's own design, which the ARMv7-A console offers beside its PL011 when
//! the device tree describes one.
//!
//! Board support the core does not name: it describes the port as a
//! `board_uart::Uart`, and the composition root registers [`UART`] through
//! [`install`], before the console is brought up, when the profile builds
//! this crate in (`board_uart=stm32`, `docs/BUILD-FLAGS.md`). The core's
//! modules it names are re-exported beneath it, so every `crate::` path in its
//! driver names what it named in `src/kernel/core/arch/arm_common`. Not built into linuxd.
#![no_std]

// The core's modules its driver names, beneath this crate's root, so every
// `crate::` path in it names what it named in src/kernel/core. Not the core's
// whole tree, and no flag word of its own as the load ring's parts keep: a
// core-ring crate names nothing at the tree's root (check-item-boundary.py),
// and this one is built with the core's flags by the same build script.
pub use ferrix_kernel_core::{board_uart, early};

/// What belongs to one system on chip rather than to an architecture: the kernel's part in a board's devices.
pub mod platform {
    /// ST's systems on chip, by their vendor prefix `st`.
    pub mod st {
        /// The STM32 family's own peripherals.
        pub(crate) mod stm32 {
            pub(crate) mod usart;
        }
    }
}

use platform::st::stm32::usart;

/// The `compatible` string of ST's USART, which every UART on an STM32MP15
/// declares.
const COMPATIBLE: &str = "st,stm32h7-uart";

/// ST's USART, as the console drives a board's port.
pub(crate) static UART: board_uart::Uart = board_uart::Uart {
    compatible: COMPATIBLE,
    console: "stm32",
    init: usart::init,
    enable_receive_interrupt: usart::enable_receive_interrupt,
    write_byte: usart::write_byte,
    drain: usart::drain,
    read_byte: usart::read_byte,
    transmit_room: usart::transmit_room,
    put: usart::put,
    transmit_interrupt: usart::transmit_interrupt,
    transmit_buffer,
};

/// What the port sends from: it is firmware's choice whether the FIFO is on.
fn transmit_buffer() -> &'static str {
    if usart::has_fifo() {
        "an STM32 USART's FIFO"
    } else {
        "an STM32 USART's one register, its FIFO off"
    }
}

/// Offer [`UART`] to the console, before it is brought up.
pub fn install() {
    board_uart::register(&UART);
}
