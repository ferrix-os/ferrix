//! An NVMe controller's registers, and what the kernel does with them.
//!
//! The driver is a ring-3 process over `ferrix-nvme`. The kernel uses a
//! controller for one thing, before that process is given it: to see that the
//! IOMMU the controller is said to be behind stands in its way ([`canary`],
//! `src/kernel/core/iommu/canary.rs`). What both need is here, so that ring 0
//! holds none of the driver:
//!
//! * [`regs`]: the register offsets and the bits used;
//! * [`canary`]: one command waited for;
//! * [`Registers`] and [`Clock`]: what both are written against, so that a
//!   test can stand in for a controller.

#![no_std]
#![forbid(unsafe_code)]

pub mod canary;
pub mod regs;

/// The controller's registers, in its first BAR.
///
/// A 64-bit register is read and written as two 32-bit halves, low first,
/// which the specification allows and every bus can do.
pub trait Registers {
    /// Read the 32-bit register at `offset`.
    fn read(&self, offset: u32) -> u32;
    /// Write the 32-bit register at `offset`.
    fn write(&mut self, offset: u32, value: u32);
}

/// Time, for timeouts and the waits between polls.
pub trait Clock {
    /// Nanoseconds on a clock that only moves forward.
    fn now_nanos(&self) -> u64;
    /// Wait about `nanos` between two polls of a condition. The process
    /// sleeps; a test's clock moves on.
    fn pause(&mut self, nanos: u64);
}
