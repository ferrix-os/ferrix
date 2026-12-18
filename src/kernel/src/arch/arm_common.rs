//! Arm peripherals, not Arm architectures: register-level drivers for hardware
//! both Arm ISAs can have, which the architecture that uses them has already
//! found in the machine's description -- the MADT on AArch64, the device tree
//! on ARMv7-A.
//!
//! The GICv2 and the PL011 are shared by both. A board's own port, as the
//! STM32MP1's USART is, is board support (`crate::board_uart`), not here:
//! `armv7a::console` is where the device tree decides between it and a
//! PL011, as `aarch64::console` decides between a PL011 and what the Pixel 7
//! has, and the layering check keeps generic code from naming any of them. A
//! GICv3 is AArch64's alone, because its CPU interface is system registers,
//! and lives in `aarch64::gic`.

pub(super) mod gicv2;
pub(super) mod pl011;
pub(super) mod smt;
