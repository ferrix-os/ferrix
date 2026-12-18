//! Signal frames on RISC-V: the context a program's registers are kept in
//! across a handler. Programs do not run on this port yet
//! (`docs/riscv64.md`), so the frame's layout is not written; the context
//! itself is the trap frame, which is what the other ports keep.

use ferrix_native_abi::exception::Riscv64Registers as ExceptionRegisters;

use super::trap::TrapFrame;
use crate::signal_frame::{BadFrame, FrameRequest, Restored};
use crate::user::space::AddressSpace;

/// No red zone in the RISC-V psABI.
pub const SIGNAL_RED_ZONE: u64 = 0;

/// A program's registers, as a signal sees them.
#[derive(Debug, Clone, Copy)]
pub struct UserContext {
    /// Everything the trap path saved.
    frame: TrapFrame,
}

impl UserContext {
    /// `ebreak` leaves the pc at itself.
    pub(crate) const BREAKPOINT_LEAVES_PC_AFTER: bool = false;

    /// The context a trap left.
    pub fn from_trap(frame: &TrapFrame) -> UserContext {
        UserContext { frame: *frame }
    }

    /// Put the context back into a trap frame.
    pub(crate) fn store_trap(&self, frame: &mut TrapFrame) {
        *frame = self.frame;
    }

    /// The program's stack pointer, `x2`.
    pub const fn stack_pointer(&self) -> u64 {
        self.frame.x[2]
    }

    /// A system call's result, in `a0`.
    pub const fn syscall_result(&self) -> isize {
        self.frame.x[10] as isize
    }

    /// Set a system call's result.
    pub const fn set_syscall_result(&mut self, value: isize) {
        self.frame.x[10] = value as u64;
    }

    /// Point the call back at its `ecall`, to be made again.
    pub fn rewind_syscall(&mut self, orig_nr: u64, orig_arg0: u64, restart_block: bool) {
        let _ = (orig_nr, restart_block);
        self.frame.x[10] = orig_arg0;
        self.frame.sepc -= 4;
    }

    /// The registers an exception's supervisor reads.
    pub(crate) fn supervised(&self) -> ExceptionRegisters {
        let mut x = [0_u64; 31];
        x.copy_from_slice(&self.frame.x[1..]);
        ExceptionRegisters {
            x,
            pc: self.frame.sepc,
        }
    }

    /// This context with the registers a supervisor wrote.
    pub(crate) fn with_supervisors(
        &self,
        written: &ExceptionRegisters,
    ) -> Result<UserContext, BadFrame> {
        let mut next = *self;
        next.frame.x[1..].copy_from_slice(&written.x);
        next.frame.sepc = written.pc;
        Ok(next)
    }

    /// Where the program is.
    pub(crate) const fn program_counter(&self) -> u64 {
        self.frame.sepc
    }
}

/// Lay out a signal frame: not on this port yet.
pub fn setup_signal_frame(
    _space: &AddressSpace,
    _context: &mut UserContext,
    _request: &FrameRequest,
) -> Result<(), BadFrame> {
    super::not_yet("a signal frame")
}

/// Read a signal frame back: not on this port yet.
pub fn restore_signal_frame(
    _space: &AddressSpace,
    _context: &mut UserContext,
    _rt: bool,
) -> Result<Restored, BadFrame> {
    super::not_yet("returning from a signal handler")
}
