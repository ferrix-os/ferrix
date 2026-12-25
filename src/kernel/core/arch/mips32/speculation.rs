//! Side-channel defences. The cores this port is for issue in order and are
//! on no list of affected parts; the clamped indices every architecture has
//! are kept, and nothing else is claimed.

use crate::arch::speculation::{Defences, HARDENED, record_this_cpu};
use crate::console::println;

/// The defences this processor gets.
fn plan() -> Defences {
    if HARDENED {
        Defences::CLAMPED_INDICES
    } else {
        Defences::NONE
    }
}

/// Decide, apply and report.
pub(crate) fn init() {
    let plan = plan();
    record_this_cpu(plan);
    println!("  cpu      speculation defences: {}", plan.names());
    println!("  cpu      speculation exposure: not assessed for this processor");
}

/// Apply on another processor.
pub(crate) fn apply_this_cpu() {
    record_this_cpu(plan());
}

/// No barrier is issued between programs.
pub(crate) const fn switch_barrier(_cpu: usize) -> bool {
    false
}

/// Nothing is left to say once every processor runs.
pub(crate) const fn report_once_started() {}

/// Nothing here can be wrong.
pub(crate) const fn check() -> Result<(), &'static str> {
    Ok(())
}

/// `index`, or zero where it is not below `len`, without a branch.
#[inline(always)]
pub(crate) fn clamp_index(index: usize, len: usize) -> usize {
    if !HARDENED {
        return index;
    }
    let below = usize::from(core::hint::black_box(index) < len);
    index & below.wrapping_neg()
}

/// `value`, or zero where it is not below `end`, without a branch.
#[inline(always)]
pub(crate) fn clamp_below(value: u64, end: u64) -> u64 {
    if !HARDENED {
        return value;
    }
    let below = u64::from(core::hint::black_box(value) < end);
    value & below.wrapping_neg()
}

/// No Arm part number.
pub const fn midr_of(_logical: usize) -> Option<u32> {
    None
}

/// No barrier on the way out of the kernel.
pub(crate) const fn exit_barrier_offered(_cpu: usize) -> bool {
    false
}

/// As [`switch_barrier`].
pub(crate) const fn exit_barrier(_cpu: usize) -> bool {
    false
}

/// As [`switch_barrier`].
pub(crate) const fn switch_barrier_in_domain(_cpu: usize) -> bool {
    false
}

/// No refill of the return stack.
pub(crate) const REFILL_IN_DOMAIN: bool = false;

/// As [`REFILL_IN_DOMAIN`].
pub(crate) const fn refill_wanted_in_domain() -> bool {
    REFILL_IN_DOMAIN
}
