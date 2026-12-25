//! Signal frames, which are the Linux personality's and not written for this
//! port, and the registers a supervisor reads and writes, which are.

use ferrix_bootinfo::is_user_address;
use ferrix_native_abi::exception::Mips32Registers as ExceptionRegisters;

use super::trap::TrapFrame;
use crate::signal_frame::{BadFrame, FrameRequest, Restored};
use crate::user::space::AddressSpace;

/// Bytes below the stack pointer a program may be using.
pub const SIGNAL_RED_ZONE: u64 = 0;

/// The registers of a program stopped in the kernel.
#[derive(Debug, Clone, Copy)]
pub struct UserContext {
    frame: TrapFrame,
}

impl UserContext {
    /// The pc of a breakpoint is the instruction itself.
    pub(crate) const BREAKPOINT_LEAVES_PC_AFTER: bool = false;

    /// From an entry's frame.
    pub fn from_trap(frame: &TrapFrame) -> UserContext {
        UserContext { frame: *frame }
    }

    /// Into the frame the return goes through.
    pub(crate) fn store_trap(&self, frame: &mut TrapFrame) {
        *frame = self.frame;
    }

    /// The stack pointer.
    pub fn stack_pointer(&self) -> u64 {
        u64::from(self.frame.r[29])
    }

    /// The program counter.
    pub(crate) fn program_counter(&self) -> u64 {
        u64::from(self.frame.epc)
    }

    /// What the system call answered.
    pub fn syscall_result(&self) -> isize {
        self.frame.r[2] as i32 as isize
    }

    /// Answer the system call.
    pub fn set_syscall_result(&mut self, value: isize) {
        self.frame.r[2] = value as u32;
    }

    /// Make the call again: its number is what the answer overwrote.
    pub fn rewind_syscall(&mut self, orig_nr: u64, orig_arg0: u64, _restart_block: bool) {
        self.frame.r[2] = orig_nr as u32;
        self.frame.r[4] = orig_arg0 as u32;
        self.frame.epc = self.frame.epc.wrapping_sub(4);
    }

    /// The registers as a supervisor reads them.
    pub(crate) fn supervised(&self) -> ExceptionRegisters {
        ExceptionRegisters {
            r: self.frame.r,
            hi: self.frame.hi,
            lo: self.frame.lo,
            pc: self.frame.epc,
            reserved: 0,
        }
    }

    /// The registers a supervisor wrote, or a refusal.
    pub(crate) fn with_supervisors(
        &self,
        written: &ExceptionRegisters,
    ) -> Result<UserContext, BadFrame> {
        let [zero, ..] = written.r;
        if written.reserved != 0
            || zero != 0
            || written.pc & 3 != 0
            || !is_user_address(u64::from(written.pc))
            || !is_user_address(u64::from(written.r[29]))
        {
            return Err(BadFrame);
        }
        let mut context = *self;
        context.frame.r = written.r;
        context.frame.hi = written.hi;
        context.frame.lo = written.lo;
        context.frame.epc = written.pc;
        Ok(context)
    }
}

/// Refused: no Linux program runs on this port.
pub fn setup_signal_frame(
    _space: &AddressSpace,
    _context: &mut UserContext,
    _request: &FrameRequest,
) -> Result<(), BadFrame> {
    Err(BadFrame)
}

/// Refused, as [`setup_signal_frame`].
pub fn restore_signal_frame(
    _space: &AddressSpace,
    _context: &mut UserContext,
    _rt: bool,
) -> Result<Restored, BadFrame> {
    Err(BadFrame)
}
