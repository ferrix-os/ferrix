use crate::arch;
use crate::irq;
use core::sync::atomic::AtomicI64;
use core::sync::atomic::AtomicU64;
use core::sync::atomic::Ordering;
/// The kernel's clock, from the same counter and by the same sum where a ring-3
/// read can do it: what a deadline handed to the kernel is compared with.
pub fn now_nanos() -> u64 {
    ferrix_vdso::counter_nanos(arch::counter_now(), arch::counter_hz())
}
pub fn counter_hz() -> u64 {
    arch::counter_hz()
}

/// linuxd's own copy of the wall clock (NATIVE-SERVICES.md §8, NS-11a): set
/// from its boot page and by the Linux setters, never the kernel's.
static WALL_OFFSET: AtomicI64 = AtomicI64::new(ferrix_vdso::WALL_UNSET);
pub fn set_wall_clock(target: u64) {
    WALL_OFFSET.store(
        ferrix_vdso::wall_offset(target, now_nanos()),
        Ordering::Relaxed,
    );
}
pub fn wall_offset() -> Option<i64> {
    let offset = WALL_OFFSET.load(Ordering::Relaxed);
    (offset != ferrix_vdso::WALL_UNSET).then_some(offset)
}
pub fn restore_wall_offset(offset: Option<i64>) {
    WALL_OFFSET.store(offset.unwrap_or(ferrix_vdso::WALL_UNSET), Ordering::Relaxed);
}

pub fn ticks() -> u64 {
    now_nanos() / 1_000_000
}
