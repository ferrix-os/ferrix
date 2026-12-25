//! The processor's own counter and timer: `Count`, 32 bits wide, and the
//! interrupt it raises on line 7 when it meets `Compare`.

use core::sync::atomic::{AtomicU32, Ordering};

use ferrix_fdt::Fdt;

use super::cpu;

/// The interrupt line `Compare` raises.
pub(crate) const IRQ: u32 = 7;

/// The furthest ahead a comparison is set: half a turn of `Count`, so that
/// the counter is read at least once a turn and [`counter_now`] misses none.
const FURTHEST: u64 = 1 << 31;

/// `Count`'s frequency.
static HZ: AtomicU32 = AtomicU32::new(0);
/// Counts in 2^32 nanoseconds, which makes a delay a multiplication.
static SCALE: AtomicU32 = AtomicU32::new(0);
/// The 64-bit counter as last read, in halves, touched with interrupts masked;
/// the low one is `Count`.
static LAST_LOW: AtomicU32 = AtomicU32::new(0);
static LAST_HIGH: AtomicU32 = AtomicU32::new(0);

/// Take the frequency from the device tree's `/cpus`.
pub(crate) fn init(tree: &Fdt<'_>) -> Result<(), &'static str> {
    let hz = tree
        .find_node("/cpus")
        .and_then(|cpus| cpus.property("timebase-frequency"))
        .and_then(|property| property.as_u32())
        .filter(|&hz| hz != 0)
        .ok_or("the device tree's /cpus has no timebase-frequency")?;
    let scale = (u64::from(hz) << 32) / 1_000_000_000;
    let scale = u32::try_from(scale).map_err(|_| "a timebase-frequency above 1 GHz")?;
    HZ.store(hz, Ordering::Relaxed);
    SCALE.store(scale, Ordering::Relaxed);
    disarm();
    Ok(())
}

/// `Count`, carried on past 32 bits.
pub(crate) fn counter_now() -> u64 {
    let status = cpu::disable_interrupts();
    let count = cpu::read_count();
    let mut high = LAST_HIGH.load(Ordering::Relaxed);
    if count < LAST_LOW.load(Ordering::Relaxed) {
        high = high.wrapping_add(1);
        LAST_HIGH.store(high, Ordering::Relaxed);
    }
    LAST_LOW.store(count, Ordering::Relaxed);
    let now = u64::from(high) << 32 | u64::from(count);
    cpu::restore_interrupts(status);
    now
}

/// Its frequency.
pub(crate) fn counter_hz() -> u64 {
    u64::from(HZ.load(Ordering::Relaxed))
}

/// Interrupt after `ticks`, and forget an interrupt already raised.
fn set(ticks: u64) {
    let at = (counter_now() as u32).wrapping_add(ticks.min(FURTHEST) as u32);
    // SAFETY: (SYSREG) `Compare` decides only when the line is raised.
    unsafe { cpu::write_compare(at) };
}

/// Counts in `nanos`, rounded down.
fn ticks_in(nanos: u64) -> u64 {
    let scale = u64::from(SCALE.load(Ordering::Relaxed));
    let low = (nanos & 0xFFFF_FFFF) * scale >> 32;
    (nanos >> 32).saturating_mul(scale).saturating_add(low)
}

/// Interrupt in `nanos`. A comparison `Count` passes while it is being
/// written would wait a whole turn, so it is set again, further off.
pub(crate) fn arm(nanos: u64) {
    const RAISED: u32 = 1 << (8 + IRQ);
    let mut ticks = ticks_in(nanos).clamp(1, FURTHEST);
    loop {
        let before = cpu::read_count();
        set(ticks);
        let passed = u64::from(cpu::read_count().wrapping_sub(before));
        if passed < ticks || cpu::read_cause() & RAISED != 0 {
            return;
        }
        ticks = (ticks * 2).max(64).min(FURTHEST);
    }
}

/// As far off as a comparison goes. There is no off: the tick that comes then
/// is one nobody asked for, and keeps [`counter_now`] whole.
pub(crate) fn disarm() {
    set(FURTHEST);
}
