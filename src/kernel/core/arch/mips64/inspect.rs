//! Where a stopped task's stack holds what `sched::inspect` reads.

use crate::arch::inspect::{EntryFrame, SwitchFrame};
use crate::trap::Abi;

/// No fixed place in a stopped caller's stack names its call yet.
pub(crate) const fn entry_frame(_abi: Abi, _in_call: bool) -> Option<EntryFrame> {
    None
}

/// Where `ferrix_switch` leaves `fp` and `ra`.
pub(crate) const SWITCH_FRAME: SwitchFrame = SwitchFrame {
    frame_pointer: 8 * 8,
    return_address: 9 * 8,
};
