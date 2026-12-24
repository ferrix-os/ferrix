//! Calls into the supervisor binary interface: the machine-mode firmware
//! under this kernel (OpenSBI on QEMU's `virt`), which owns what supervisor
//! mode may not touch -- the timer comparator before Sstc, other harts'
//! software interrupts, starting a hart, and the machine's reset.
//!
//! Each call is an `ecall` with the extension in `a7`, the function in `a6`
//! and the arguments in `a0`..`a5`; the firmware answers an error in `a0` and
//! a value in `a1` (the SBI specification v2.0, chapter 3).

use core::arch::asm;
use core::sync::atomic::{AtomicBool, Ordering};

/// The base extension: what the firmware implements.
const BASE: u64 = 0x10;
/// The timer extension, `TIME`.
const TIME: u64 = 0x5449_4D45;
/// The IPI extension, `sPI`.
const IPI: u64 = 0x0073_5049;
/// The remote fence extension, `RFNC`.
const RFENCE: u64 = 0x5246_4E43;
/// The hart state management extension, `HSM`.
const HSM: u64 = 0x0048_534D;
/// The system reset extension, `SRST`.
const SRST: u64 = 0x5352_5354;
/// The legacy console's `putchar`, which every SBI implementation still
/// answers and which needs no buffer the firmware can read.
const LEGACY_PUTCHAR: u64 = 0x01;
/// The legacy console's `getchar`: a byte, or -1 when none is waiting.
const LEGACY_GETCHAR: u64 = 0x02;

/// One call: `(error, value)`.
fn call(extension: u64, function: u64, args: [u64; 3]) -> (i64, u64) {
    let error: i64;
    let value: u64;
    // SAFETY: (FIRMWARE) an `ecall` from supervisor mode traps into the SBI
    // implementation, which reads `a0`..`a2`, `a6` and `a7`, writes `a0` and
    // `a1`, and returns to the next instruction; it touches no memory of the
    // kernel's but what a call's arguments name, which none here do.
    unsafe {
        asm!(
            "ecall",
            inlateout("a0") args[0] => error,
            inlateout("a1") args[1] => value,
            in("a2") args[2],
            in("a6") function,
            in("a7") extension,
            options(nostack),
        );
    }
    (error, value)
}

/// One legacy call, which answers in `a0` alone.
fn legacy(extension: u64, argument: u64) -> i64 {
    let answer: i64;
    // SAFETY: (FIRMWARE) as in `call`.
    unsafe {
        asm!("ecall", inlateout("a0") argument => answer, in("a7") extension, options(nostack));
    }
    answer
}

/// Whether the firmware implements `extension` (the base extension's
/// `probe_extension`).
pub(crate) fn has(extension: u64) -> bool {
    let (error, value) = call(BASE, 3, [extension, 0, 0]);
    error == 0 && value != 0
}

/// Send one byte to the firmware's console.
pub(crate) fn console_put(byte: u8) {
    let _ = legacy(LEGACY_PUTCHAR, u64::from(byte));
}

/// One byte from the firmware's console, if one is waiting.
pub(crate) fn console_get() -> Option<u8> {
    u8::try_from(legacy(LEGACY_GETCHAR, 0)).ok()
}

/// Raise this hart's supervisor timer interrupt at `instant`, in `time`
/// ticks, clearing any that is pending; `u64::MAX` is never.
pub(crate) fn set_timer(instant: u64) {
    if OWN_TIMER.load(Ordering::Relaxed) {
        // SAFETY: (SYSREG) `stimecmp` exists: every hart lists `Sstc`, and
        // the firmware opens it to the supervisor (`menvcfg.STCE`) where it
        // does. Written while the timer is this kernel's alone.
        unsafe { asm!("csrw 0x14d, {}", in(reg) instant, options(nostack, nomem)) };
        return;
    }
    let _ = call(TIME, 0, [instant, 0, 0]);
}

/// Whether [`set_timer`] writes `stimecmp` itself instead of asking the firmware.
static OWN_TIMER: AtomicBool = AtomicBool::new(false);

/// Whether [`set_timer`] is one instruction.
#[cfg(not(ferrix_schedule = "windows"))]
pub(crate) fn has_own_timer() -> bool {
    OWN_TIMER.load(Ordering::Relaxed)
}

/// Every hart has the `Sstc` extension: set the timer without the firmware.
pub(crate) fn use_own_timer() {
    OWN_TIMER.store(true, Ordering::Relaxed);
}

/// Raise a supervisor software interrupt on the harts `mask` names, counted
/// from `base` (`base` of `u64::MAX` is every hart).
pub(crate) fn send_ipi(mask: u64, base: u64) -> Result<(), &'static str> {
    match call(IPI, 0, [mask, base, 0]).0 {
        0 => Ok(()),
        _ => Err("the SBI refused to send an inter-processor interrupt"),
    }
}

/// Have the harts `mask` names, from `base`, drop their translations of
/// `[start, start + size)` in every address space; `size` of `u64::MAX` is all.
pub(crate) fn remote_sfence_vma(mask: u64, base: u64, start: u64, size: u64) {
    // Arguments beyond three: `a3`. The fence is `RFNC`'s function 1.
    // SAFETY: (FIRMWARE) as in `call`, with `a3` read too.
    unsafe {
        asm!(
            "ecall",
            inlateout("a0") mask => _,
            inlateout("a1") base => _,
            in("a2") start,
            in("a3") size,
            in("a6") 1_u64,
            in("a7") RFENCE,
            options(nostack),
        );
    }
}

/// Start hart `hart` at physical address `entry`, with `a0` its id and `a1`
/// `opaque`, in supervisor mode with translation off.
pub(crate) fn hart_start(hart: u64, entry: u64, opaque: u64) -> Result<(), &'static str> {
    match call(HSM, 0, [hart, entry, opaque]).0 {
        0 => Ok(()),
        -3 => Err("the SBI refused to start a hart: an invalid start address"),
        -5 => Err("the SBI refused to start a hart: an invalid start address or hart id"),
        -6 => Err("the SBI refused to start a hart: it is already running"),
        _ => Err("the SBI refused to start a hart"),
    }
}

/// Hart `hart`'s state, as the SBI's `hart_get_status` gives it: 0 started,
/// 1 stopped, 2 and 3 on the way to either, 4 to 6 suspended or on the way.
/// `None` for a hart the SBI does not know.
pub(crate) fn hart_status(hart: u64) -> Option<u64> {
    match call(HSM, 2, [hart, 0, 0]) {
        (0, status) => Some(status),
        _ => None,
    }
}

/// Whether the firmware can start harts at all.
pub(crate) fn can_start_harts() -> bool {
    has(HSM)
}

/// Shut the machine down (`reset_type` 0) or reboot it (1). Returns only if
/// the firmware refused.
pub(crate) fn system_reset(reboot: bool) {
    let _ = call(SRST, 0, [u64::from(reboot), 0, 0]);
}
