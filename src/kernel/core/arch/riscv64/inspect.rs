//! Where things are in this architecture's frames, for the stack inspector.

use core::mem::offset_of;

use super::trap::TrapFrame;
use crate::arch::inspect::{EntryFrame, SwitchFrame};
use crate::trap::Abi;

/// Register `x`'s offset in a trap frame.
const fn x(register: usize) -> usize {
    offset_of!(TrapFrame, x) + register * size_of::<u64>()
}

/// A system call's frame: the number in `a7`, the arguments in `a0` to `a5`.
const FRAME: EntryFrame = EntryFrame {
    bytes: size_of::<TrapFrame>(),
    number: x(17),
    args: [x(10), x(11), x(12), x(13), x(14), x(15)],
    sp: Some(x(2)),
    pc: offset_of!(TrapFrame, sepc),
};

/// The entry frame, once programs run here.
pub(crate) const fn entry_frame(_abi: Abi, _in_call: bool) -> Option<EntryFrame> {
    let _ = FRAME;
    None
}

/// The switch's frame: `ra` at 0, `s0` at 8.
pub(crate) const SWITCH_FRAME: SwitchFrame = SwitchFrame {
    frame_pointer: size_of::<u64>(),
    return_address: 0,
};
