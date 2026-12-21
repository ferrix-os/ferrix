//! Device register accesses: one load or store each, in program order with
//! every other access, as the other ports' are.

/// One byte from `at`.
///
/// # Safety
///
/// (DEVICE) `at` is a mapped device address, aligned to the access's width.
pub(crate) unsafe fn read8(at: u64) -> u8 {
    // SAFETY: (DEVICE) the caller's.
    unsafe { core::ptr::read_volatile(at as *const u8) }
}

/// One byte to `at`.
///
/// # Safety
///
/// (DEVICE) as [`read8`].
pub(crate) unsafe fn write8(at: u64, value: u8) {
    // SAFETY: (DEVICE) as `read8`.
    unsafe { core::ptr::write_volatile(at as *mut u8, value) }
}

/// Two bytes from `at`.
///
/// # Safety
///
/// (DEVICE) as [`read8`].
pub(crate) unsafe fn read16(at: u64) -> u16 {
    // SAFETY: (DEVICE) as `read8`.
    unsafe { core::ptr::read_volatile(at as *const u16) }
}

/// Two bytes to `at`.
///
/// # Safety
///
/// (DEVICE) as [`read8`].
pub(crate) unsafe fn write16(at: u64, value: u16) {
    // SAFETY: (DEVICE) as `read8`.
    unsafe { core::ptr::write_volatile(at as *mut u16, value) }
}

/// Four bytes from `at`.
///
/// # Safety
///
/// (DEVICE) as [`read8`].
pub(crate) unsafe fn read32(at: u64) -> u32 {
    // SAFETY: (DEVICE) as `read8`.
    unsafe { core::ptr::read_volatile(at as *const u32) }
}

/// Four bytes to `at`.
///
/// # Safety
///
/// (DEVICE) as [`read8`].
pub(crate) unsafe fn write32(at: u64, value: u32) {
    // SAFETY: (DEVICE) as `read8`.
    unsafe { core::ptr::write_volatile(at as *mut u32, value) }
}
