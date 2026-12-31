//! Signal frames on `AArch64`.
//!
//! Linux's `struct rt_sigframe` from `arch/arm64/kernel/signal.c`, the layout
//! QEMU's `linux-user/aarch64/signal.c` writes:
//!
//! | Offset | Field |
//! |---|---|
//! | 0 | `struct siginfo`, 128 bytes |
//! | 128 | `struct ucontext`: flags, link, `uc_stack`, `uc_sigmask`, 120 unused bytes |
//! | 304 | `uc_mcontext`, 16-byte aligned: fault address, `x0`-`x30`, `sp`, `pc`, `pstate` |
//! | 592 | `__reserved`, 4096 bytes of records: an `fpsimd_context`, then an end record |
//!
//! 4688 bytes, and above it a frame record -- the interrupted `x29` and `x30`
//! -- that the handler's `x29` points at, so a backtrace from inside a handler
//! walks on into the code it interrupted.
//!
//! The handler returns to `x30`, the restorer. Linux points it at the vDSO's
//! `__kernel_rt_sigreturn` when the handler has no `SA_RESTORER`, and so does
//! Ferrix: signal delivery hands this the vDSO's trampoline as the restorer
//! then (`syscall::vdso::sigreturn`). musl sets `SA_RESTORER` for every
//! handler; glibc on AArch64 never does, having no trampoline of its own, and
//! before the vDSO had one every glibc handler returned to address zero.

#[cfg(not(ferrix_shape = "micro"))]
mod frame;

#[cfg(not(ferrix_shape = "micro"))]
pub use frame::{restore_signal_frame, setup_signal_frame};

use ferrix_bootinfo::is_user_address;
use ferrix_linux_abi::types::SA_RESTORER;
use ferrix_native_abi::exception::Aarch64Registers as ExceptionRegisters;

use super::switch::{self, UserState};
use super::trap::{TrapFrame, USER_SPSR};
use crate::signal_frame::{BadFrame, FrameBytes, FrameRequest, Restored};
use crate::user::space::AddressSpace;

/// No red zone in the AAPCS64: nothing below the stack pointer is the
/// program's.
pub const SIGNAL_RED_ZONE: u64 = 0;

/// The condition flags, which are all of `pstate` a program may set.
const PSTATE_NZCV: u64 = 0xF000_0000;

/// A program's registers as the way back to EL0 will load them.
#[derive(Debug, Clone, Copy)]
#[repr(transparent)]
pub struct UserContext(TrapFrame);

impl UserContext {
    /// Whether a breakpoint leaves the pc after the instruction: `brk` leaves the pc at itself.
    pub(crate) const BREAKPOINT_LEAVES_PC_AFTER: bool = false;

    /// The registers a trap from EL0 saved.
    pub const fn from_trap(frame: &TrapFrame) -> UserContext {
        UserContext(*frame)
    }

    /// Put them back where the trap path restores them from.
    pub(crate) const fn store_trap(&self, frame: &mut TrapFrame) {
        *frame = self.0;
    }

    /// The program's stack pointer, `SP_EL0`.
    pub const fn stack_pointer(&self) -> u64 {
        self.0.sp
    }

    /// The value in the return register (`x0`), read as a signed result: what
    /// a system call left there, which the restart logic inspects for a
    /// kernel-internal restart code.
    pub const fn syscall_result(&self) -> isize {
        self.0.x[0] as isize
    }

    /// Overwrite the return register (`x0`) with `value`: how the restart
    /// logic turns a restart code into `EINTR` for a call that will not be
    /// restarted.
    pub const fn set_syscall_result(&mut self, value: isize) {
        self.0.x[0] = value as u64;
    }

    /// Rewind so the interrupted `svc #0` re-executes when the program
    /// resumes, as Linux's `arch_do_signal_or_restart` does. The instruction
    /// sits at `PC - 4`, and `x0` carried both the first argument and the
    /// result, so it is restored to `orig_arg0`. `x8`, the number, was never
    /// clobbered, so only a `restart_block` resume touches it -- to point the
    /// call at `restart_syscall`.
    pub const fn rewind_syscall(&mut self, orig_nr: u64, orig_arg0: u64, restart_block: bool) {
        let _ = orig_nr;
        self.0.x[0] = orig_arg0;
        if restart_block {
            self.0.x[8] = ferrix_linux_abi::nr::aarch64::RESTART_SYSCALL as u64;
        }
        self.0.elr = self.0.elr.wrapping_sub(4);
    }

    /// The registers as a supervisor reads them (`docs/microkernel/K4.md`
    /// §3.2): `PSTATE` only as a program may hold it, the condition flags
    /// over `EL0t`, so that a set read and written back unchanged is accepted.
    pub(crate) const fn supervised(&self) -> ExceptionRegisters {
        ExceptionRegisters {
            x: self.0.x,
            sp: self.0.sp,
            pc: self.0.elr,
            pstate: self.0.spsr & PSTATE_NZCV | USER_SPSR,
        }
    }

    /// These registers with a supervisor's `written` in place
    /// (`docs/microkernel/K4.md` §3.2, L.aarch64.66), or [`BadFrame`] with
    /// nothing changed.
    ///
    /// `restore_signal_frame`'s rule, from the same definitions, refusing
    /// where it masks: `PSTATE` is the condition flags over `USER_SPSR`
    /// exactly, so `EL0t` with `D`, `A` and `F` as a program runs and never
    /// `SS`, `IL`, `I` masked or another exception level; and, stricter than
    /// `sigreturn`, `pc` and `sp` are user addresses and `pc` is aligned.
    pub(crate) fn with_supervisors(
        &self,
        written: &ExceptionRegisters,
    ) -> Result<UserContext, BadFrame> {
        if written.pstate != written.pstate & PSTATE_NZCV | USER_SPSR
            || !is_user_address(written.pc)
            || !is_user_address(written.sp)
            || written.pc & 3 != 0
        {
            return Err(BadFrame);
        }
        let mut context = *self;
        context.0.x = written.x;
        context.0.sp = written.sp;
        context.0.elr = written.pc;
        context.0.spsr = written.pstate;
        Ok(context)
    }

    /// The saved program counter.
    pub(crate) const fn program_counter(&self) -> u64 {
        self.0.elr
    }
}
