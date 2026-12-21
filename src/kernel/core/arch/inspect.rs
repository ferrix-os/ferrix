//! Where a task that is not running keeps what `sched::inspect` reads of it
//! (`docs/DEBUG.md` §1.1): the frame its entry from user mode saved at the
//! top of its kernel stack, and the two slots of the frame `ferrix_switch`
//! left at its saved stack pointer that start its call chain.
//!
//! Every offset is a byte offset taken with `offset_of!` from the struct the
//! assembly is already asserted against, never a number written here, so a
//! frame reordered there moves the view with it. Each architecture's own
//! values are in its `inspect.rs`.

/// Where the entry from user mode put a program's registers, as byte offsets
/// from the frame's start, which is `bytes` below the top of the task's
/// kernel stack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct EntryFrame {
    /// The frame's size: it begins this far below the stack's top.
    pub(crate) bytes: usize,
    /// The system call number.
    pub(crate) number: usize,
    /// The six argument registers, in order.
    pub(crate) args: [usize; 6],
    /// The program's stack pointer, where the frame holds it; `None` on
    /// ARMv7-A, whose user stack pointer is banked and not in the frame.
    pub(crate) sp: Option<usize>,
    /// Where the program resumes.
    pub(crate) pc: usize,
}

/// The two slots of the switch frame that start a switched-away task's call
/// chain, as byte offsets from its saved stack pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SwitchFrame {
    /// The frame pointer `ferrix_switch`'s caller ran with.
    pub(crate) frame_pointer: usize,
    /// Where `ferrix_switch` returns to.
    pub(crate) return_address: usize,
}

/// Where the two words of a frame record are, as byte offsets from the frame
/// pointer that names it: the caller's frame pointer and the return address.
/// What `sched::inspect` and `backtrace` follow from one record to the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FrameRecord {
    /// The caller's frame pointer.
    pub(crate) previous: i64,
    /// The return address.
    pub(crate) return_address: i64,
}

/// x86-64's, AArch64's and ARMv7-A's: the frame pointer names the record,
/// the caller's frame pointer first and the return address a word above.
#[cfg(not(target_arch = "riscv64"))]
pub(crate) const FRAME_RECORD: FrameRecord = FrameRecord {
    previous: 0,
    return_address: size_of::<usize>() as i64,
};

/// RISC-V's: the frame pointer is the frame's top, the caller's stack
/// pointer, and the prologue stores the return address one word below it and
/// the caller's frame pointer two (`sd ra, 8(sp)`, `sd s0, 0(sp)`,
/// `addi s0, sp, 16`).
#[cfg(target_arch = "riscv64")]
pub(crate) const FRAME_RECORD: FrameRecord = FrameRecord {
    previous: -2 * size_of::<usize>() as i64,
    return_address: -(size_of::<usize>() as i64),
};

impl FrameRecord {
    /// The record named by frame pointer `frame`: where it starts, and its
    /// two words' addresses, or `None` where they would wrap.
    pub(crate) fn at(self, frame: u64) -> Option<(u64, u64, u64)> {
        let previous = frame.checked_add_signed(self.previous)?;
        let address = frame.checked_add_signed(self.return_address)?;
        Some((previous.min(address), previous, address))
    }
}
