//! Speculation on RISC-V: the in-order cores this port targets, and QEMU,
//! do not speculate past a bounds check or across a privilege change, so no
//! barrier is planned; the clamps keep their branch-free form all the same.

use crate::arch::speculation::{Defences, HARDENED, record_this_cpu};
use crate::console::println;

/// Record the plan for the boot hart and say it.
pub(crate) fn init() {
    let plan = if HARDENED {
        Defences::CLAMPED_INDICES
    } else {
        Defences::NONE
    };
    record_this_cpu(plan);
    println!("  cpu      speculation defences: {}", plan.names());
}

/// As [`init`], for another hart.
pub(crate) fn apply_this_cpu() {
    record_this_cpu(if HARDENED {
        Defences::CLAMPED_INDICES
    } else {
        Defences::NONE
    });
}

/// No barrier between programs.
pub(crate) const fn switch_barrier(_cpu: usize) -> bool {
    false
}

/// Nothing to report once started.
pub(crate) const fn report_once_started() {}

/// Nothing to check of a plan with no barrier.
pub(crate) const fn check() -> Result<(), &'static str> {
    Ok(())
}

/// `index` if it is below `len`, zero otherwise, without a branch.
#[inline(always)]
pub(crate) fn clamp_index(index: usize, len: usize) -> usize {
    if !HARDENED {
        return index;
    }
    let below = usize::from(core::hint::black_box(index < len));
    index & below.wrapping_neg()
}

/// `value` if it is below `end`, zero otherwise, without a branch.
#[inline(always)]
pub(crate) fn clamp_below(value: u64, end: u64) -> u64 {
    if !HARDENED {
        return value;
    }
    let below = u64::from(core::hint::black_box(value < end));
    value & below.wrapping_neg()
}

/// No main ID register on RISC-V.
pub const fn midr_of(_logical: usize) -> Option<u32> {
    None
}

/// No exit barrier.
pub(crate) const fn exit_barrier_offered(_cpu: usize) -> bool {
    false
}

/// No exit barrier.
pub(crate) const fn exit_barrier(_cpu: usize) -> bool {
    false
}

/// No barrier inside a domain.
pub(crate) const fn switch_barrier_in_domain(_cpu: usize) -> bool {
    false
}

/// No refill inside a domain.
pub(crate) const REFILL_IN_DOMAIN: bool = false;

/// As [`REFILL_IN_DOMAIN`].
pub(crate) const fn refill_wanted_in_domain() -> bool {
    REFILL_IN_DOMAIN
}
