//! Device register accesses, each exactly one load or store of the width asked.

use core::arch::asm;

/// One load and one store of a width.
macro_rules! width {
    ($read:ident, $load:literal, $write:ident, $store:literal, $type:ty) => {
        /// Read a register.
        ///
        /// # Safety
        ///
        /// (DEVICE) `at` is a mapped device register, aligned to its width.
        pub(crate) unsafe fn $read(at: u64) -> $type {
            let value: u32;
            // SAFETY: (DEVICE) the caller's guarantee.
            unsafe {
                asm!(concat!($load, " {v}, 0({a})"), a = in(reg) at as usize, v = out(reg) value, options(nostack));
            }
            value as $type
        }

        /// Write a register.
        ///
        /// # Safety
        ///
        /// (DEVICE) `at` is a mapped device register, aligned to its width.
        pub(crate) unsafe fn $write(at: u64, value: $type) {
            // SAFETY: (DEVICE) the caller's guarantee.
            unsafe {
                asm!(concat!($store, " {v}, 0({a})"), "sync", a = in(reg) at as usize, v = in(reg) u32::from(value), options(nostack));
            }
        }
    };
}

width!(read8, "lbu", write8, "sb", u8);
width!(read16, "lhu", write16, "sh", u16);
width!(read32, "lw", write32, "sw", u32);
