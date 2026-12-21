//! Signal frames on RISC-V, as Linux's `arch/riscv/kernel/signal.c` writes
//! its `rt_sigframe`:
//!
//! | offset | contents |
//! |---|---|
//! | 0 | `siginfo_t`, 128 bytes |
//! | 128 | `struct ucontext`: flags, link, `uc_stack`, `uc_sigmask` and 120 unused bytes |
//! | 304 | `uc_mcontext.sc_regs`: `pc`, then `x1` to `x31` |
//! | 560 | `sc_fpregs`, the D extension's state: `f0` to `f31`, then `fcsr` |
//! | 1076 | the extension list's terminator: a zero reserved word and a zero header |
//!
//! 1088 bytes in all. There is no `SA_RESTORER` here: a handler's `ra` is the
//! vDSO's trampoline (`super::vdso_spec`), which the delivery path passes as
//! the restorer.

use ferrix_bootinfo::is_user_address;
use ferrix_linux_abi::types::SA_RESTORER;
use ferrix_native_abi::exception::Riscv64Registers as ExceptionRegisters;

use super::switch::{self, UserState};
use super::trap::TrapFrame;
use crate::signal_frame::{BadFrame, FrameBytes, FrameRequest, Restored};
use crate::user::space::AddressSpace;

/// Where the `ucontext` starts: after the `siginfo_t`.
const UC: usize = 128;
/// `uc_stack`.
const UC_STACK: usize = UC + 16;
/// `uc_sigmask`.
const UC_SIGMASK: usize = UC + 40;
/// `uc_mcontext`, after the 128-byte `sigset_t` Linux reserves, aligned to 16.
const MCONTEXT: usize = UC + 176;
/// `sc_fpregs`, after the 32 words of `sc_regs`.
const FP: usize = MCONTEXT + 32 * 8;
/// `fcsr`, after `f0` to `f31`.
const FCSR: usize = FP + 32 * 8;
/// The union's last twelve bytes: a reserved word, then the first extension
/// header, whose zero magic and size end the list.
const EXTENSION_END: usize = FP + 516;
/// The whole frame, a multiple of 16.
const FRAME_BYTES: usize = FP + 528;

const _: () = assert!(FRAME_BYTES == 1088 && FRAME_BYTES % 16 == 0);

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
    ///
    /// `a0` carried both the first argument and the result, so it is put
    /// back; `a7`, the number, was never clobbered, so only a `restart_block`
    /// resume touches it, to point the call at `restart_syscall`.
    pub const fn rewind_syscall(&mut self, orig_nr: u64, orig_arg0: u64, restart_block: bool) {
        let _ = orig_nr;
        self.frame.x[10] = orig_arg0;
        if restart_block {
            self.frame.x[17] = ferrix_linux_abi::nr::riscv64::RESTART_SYSCALL as u64;
        }
        self.frame.sepc = self.frame.sepc.wrapping_sub(4);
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
        // Stricter than `sigreturn`: `pc` and `sp` are user addresses, and
        // `pc` is at least halfword aligned, as the C extension allows.
        if !is_user_address(written.pc) || !is_user_address(written.x[1]) || written.pc & 1 != 0 {
            return Err(BadFrame);
        }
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

/// Write `request`'s frame and point `context` at the handler: `a0` the
/// signal, `a1` the `siginfo`, `a2` the `ucontext`, `ra` the restorer, `sp`
/// the frame.
pub fn setup_signal_frame(
    space: &AddressSpace,
    context: &mut UserContext,
    request: &FrameRequest,
) -> Result<(), BadFrame> {
    let frame_at = request
        .stack
        .checked_sub(FRAME_BYTES as u64)
        .ok_or(BadFrame)?
        & !15;
    let regs = &context.frame;

    let mut frame = FrameBytes::zeroed(FRAME_BYTES)?;
    frame.put(0, &request.info)?;
    frame.put_stack(UC_STACK, request.altstack)?;
    frame.put_u64(UC_SIGMASK, request.mask)?;
    frame.put_u64(MCONTEXT, regs.sepc)?;
    for (index, value) in regs.x.iter().enumerate().skip(1) {
        frame.put_u64(MCONTEXT + index * 8, *value)?;
    }
    // SAFETY: (CONTEXT) on the running task's own way back to user mode, so
    // the hart holds this program's floating-point registers.
    let state = unsafe { UserState::capture() };
    let (floats, fcsr) = state.floats();
    for (index, value) in floats.iter().enumerate() {
        frame.put_u64(FP + index * 8, *value)?;
    }
    frame.put_u32(FCSR, fcsr as u32)?;
    // The reserved word and the terminating header are already zero.
    frame.write(space, frame_at)?;

    let restorer = if request.flags & SA_RESTORER == 0 {
        0
    } else {
        request.restorer
    };
    let regs = &mut context.frame;
    regs.x[1] = restorer;
    regs.x[2] = frame_at;
    regs.x[10] = u64::from(request.signal);
    regs.x[11] = frame_at;
    regs.x[12] = frame_at + UC as u64;
    regs.sepc = request.handler;
    Ok(())
}

/// Read the frame at the stack pointer a handler returned with and load
/// `context` from it.
///
/// Refused: a stack pointer not 16-byte aligned, which no frame this wrote
/// has, and an extension list that is not empty, since nothing here writes
/// one. `sstatus` is the one the call came in with, so a frame cannot hand a
/// program supervisor mode.
pub fn restore_signal_frame(
    space: &AddressSpace,
    context: &mut UserContext,
    rt: bool,
) -> Result<Restored, BadFrame> {
    let _ = rt;
    let frame_at = context.frame.x[2];
    if frame_at & 15 != 0 {
        return Err(BadFrame);
    }
    let frame = FrameBytes::read(space, frame_at, FRAME_BYTES)?;
    for word in 0..3 {
        if frame.u32_at(EXTENSION_END + word * 4)? != 0 {
            return Err(BadFrame);
        }
    }

    let mut x = [0_u64; 32];
    for (index, slot) in x.iter_mut().enumerate().skip(1) {
        *slot = frame.u64_at(MCONTEXT + index * 8)?;
    }
    let pc = frame.u64_at(MCONTEXT)?;
    let mut floats = [0_u64; 32];
    for (index, slot) in floats.iter_mut().enumerate() {
        *slot = frame.u64_at(FP + index * 8)?;
    }
    let restored = Restored {
        mask: frame.u64_at(UC_SIGMASK)?,
        altstack: Some(frame.stack_at(UC_STACK)?),
    };
    // SAFETY: (CONTEXT) inside the running task's own system call, so the
    // registers are its own.
    let mut state = unsafe { UserState::capture() };
    state.set_floats(floats, u64::from(frame.u32_at(FCSR)?));
    // SAFETY: (CONTEXT) the running task's own registers; the entry stack is
    // unused on this architecture.
    unsafe { switch::restore_user_state(&mut state, 0) };

    context.frame.x = x;
    context.frame.sepc = pc;
    Ok(restored)
}
