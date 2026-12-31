//! Signal frames on x86-64, and the way back to ring 3 that restores every
//! register.
//!
//! # The frame
//!
//! Linux's `struct rt_sigframe` from `arch/x86/include/asm/sigframe.h`, the
//! same layout QEMU's `linux-user/i386/signal.c` writes:
//!
//! | Offset | Field |
//! |---|---|
//! | 0 | `pretcode`: the restorer, which the handler's `ret` pops |
//! | 8 | `struct ucontext`: flags, link, `uc_stack`, `uc_mcontext` (256 bytes), `uc_sigmask` |
//! | 312 | `struct siginfo`, 128 bytes |
//!
//! and below it, 64-byte aligned, the 512-byte `FXSAVE` area `uc_mcontext.fpstate`
//! points at -- the first part of an 832-byte `XSAVE` area when the program
//! may use AVX, as Linux lays one out: its software-reserved bytes say so,
//! the header and the upper halves of the `YMM` registers follow, then
//! `FP_XSTATE_MAGIC2`, and `uc_flags` has `UC_FP_XSTATE`. The vDSO holds no way back from a handler -- Linux's x86-64 one
//! holds none either -- and there is no other, so a handler installed without
//! `SA_RESTORER` cannot be entered: Linux refuses the frame, and so does this.
//! Every libc sets it.
//!
//! # Why `rt_sigreturn` does not leave through `SYSRET`
//!
//! `SYSRET` loads the instruction pointer from `RCX` and the flags from `R11`,
//! so a program resumed through it gets those two registers back as the
//! address and the flags rather than as what the interrupted code held in
//! them. A handler can interrupt code anywhere, with `RCX` live, so the return
//! from one leaves through the trap stub's `IRETQ` path instead, which restores
//! all sixteen. Linux does the same.

#[cfg(not(ferrix_shape = "micro"))]
mod compat;
#[cfg(not(ferrix_shape = "micro"))]
mod frame;

#[cfg(not(ferrix_shape = "micro"))]
pub use frame::{restore_signal_frame, setup_signal_frame};

use ferrix_bootinfo::is_user_address;
use ferrix_linux_abi::types::{SA_RESTORER, SIGBUS, SIGFPE, SIGILL, SIGSEGV, SIGTRAP};
use ferrix_native_abi::exception::X86_64Registers as ExceptionRegisters;

use super::cpu;
use super::gdt;
use super::switch::{self, UserState};
use super::syscall::SyscallFrame;
use super::trap::TrapFrame;
use crate::signal_frame::{BadFrame, FrameBytes, FrameRequest, Restored, SIGINFO_BYTES};
use crate::user::space::AddressSpace;

/// Bytes below the stack pointer the System V ABI lets a leaf function use
/// without moving it, which a frame must not overwrite.
pub const SIGNAL_RED_ZONE: u64 = 128;

/// The flags a frame may give back: carry, parity, adjust, zero, sign,
/// direction, overflow and alignment check -- Linux's `FIX_EFLAGS` without the
/// trap and resume flags, since a trap flag set from a frame would single-step
/// the program into a kernel that has no `#DB` handler for it. Never `IOPL`,
/// never interrupts off.
const FLAGS_RESTORABLE: u64 =
    (1 << 0) | (1 << 2) | (1 << 4) | (1 << 6) | (1 << 7) | (1 << 10) | (1 << 11) | (1 << 18);
/// The flags every program runs with: interrupts on, and the reserved bit
/// that always reads as one.
const FLAGS_ALWAYS: u64 = 0x202;
/// A program's registers as the way back to ring 3 will load them: the whole
/// trap frame, whichever way the program came in.
#[derive(Debug, Clone, Copy)]
#[repr(transparent)]
pub struct UserContext(TrapFrame);

impl UserContext {
    /// Whether a breakpoint leaves the pc after the instruction: `int3` leaves the pc after itself.
    pub(crate) const BREAKPOINT_LEAVES_PC_AFTER: bool = true;

    /// The registers a trap from ring 3 saved.
    pub const fn from_trap(frame: &TrapFrame) -> UserContext {
        UserContext(*frame)
    }

    /// The registers as a frame.
    pub(super) const fn into_frame(self) -> TrapFrame {
        self.0
    }

    /// Put them back where the trap stub restores them from.
    pub(crate) const fn store_trap(&self, frame: &mut TrapFrame) {
        *frame = self.0;
    }

    /// The program's stack pointer.
    pub const fn stack_pointer(&self) -> u64 {
        self.0.rsp
    }

    /// The value in the return register, read as a signed result: what a
    /// system call left there, which the restart logic inspects for a
    /// kernel-internal restart code.
    pub const fn syscall_result(&self) -> isize {
        self.0.rax as isize
    }

    /// Overwrite the return register with `value`: how the restart logic turns
    /// a restart code into `EINTR` for a call that will not be restarted.
    pub const fn set_syscall_result(&mut self, value: isize) {
        self.0.rax = value as u64;
    }

    /// Rewind so the interrupted `syscall` re-executes when the program
    /// resumes, as Linux's `arch_do_signal_or_restart` does. The two-byte
    /// `syscall` opcode sits at `RIP - 2`, and `RAX` carried both the number
    /// and the result, so it is restored to the number the call is re-entered
    /// with -- `restart_syscall`'s number for a `restart_block` resume, the
    /// original number otherwise. The System V argument registers were never
    /// clobbered, so `orig_arg0` is not needed here.
    ///
    /// A call through `int $0x80` rewinds the same way -- its opcode is two
    /// bytes too -- and restarts through i386's `restart_syscall`, which is
    /// the table that call was made in (`docs/I386.md` §3.2). `orig_nr` is
    /// already that table's number, being the one the program passed.
    pub const fn rewind_syscall(&mut self, orig_nr: u64, orig_arg0: u64, restart_block: bool) {
        let _ = orig_arg0;
        self.0.rax = match (
            restart_block,
            self.0.vector == super::trap::LEGACY_SYSCALL_VECTOR,
        ) {
            (true, true) => ferrix_linux_abi::nr::i386::RESTART_SYSCALL as u64,
            (true, false) => ferrix_linux_abi::nr::x86_64::RESTART_SYSCALL as u64,
            (false, _) => orig_nr,
        };
        self.0.rip = self.0.rip.wrapping_sub(2);
    }

    /// A program about to run from its first instruction, as `execve` leaves
    /// it: every register clear, interrupts open, and the selectors of the
    /// mode `abi` names -- 32-bit user code for an i386 image.
    pub(super) const fn entering(entry: u64, stack: u64, abi: crate::trap::Abi) -> UserContext {
        let (cs, ss) = match abi {
            crate::trap::Abi::Native => (USER_CS, USER_SS),
            crate::trap::Abi::Compat => (USER_CS32, USER_SS),
        };
        UserContext(TrapFrame {
            r15: 0,
            r14: 0,
            r13: 0,
            r12: 0,
            r11: 0,
            r10: 0,
            r9: 0,
            r8: 0,
            rbp: 0,
            rdi: 0,
            rsi: 0,
            rdx: 0,
            rcx: 0,
            rbx: 0,
            rax: 0,
            vector: 0,
            error_code: 0,
            rip: entry,
            cs,
            rflags: FLAGS_ALWAYS,
            rsp: stack,
            ss,
        })
    }

    /// The same registers with only what ring 3 may hold in the selectors and
    /// flags: user code (64- or 32-bit, as they were) and user data, and the
    /// flags a frame may give back (certification review, T.ESCALATE path 8).
    /// For a fork child resumed from its parent's trap frame, which the
    /// processor saved and so already holds nothing else; checked all the
    /// same, as a frame read back from a program is.
    pub(super) const fn sanitised(mut self) -> UserContext {
        if self.0.cs != USER_CS {
            self.0.cs = USER_CS32;
        }
        self.0.ss = USER_SS;
        self.0.rflags = self.0.rflags & FLAGS_RESTORABLE | FLAGS_ALWAYS;
        self
    }

    /// The registers as a supervisor reads them (`docs/microkernel/K4.md`
    /// §3.2): the flags only as a program may hold them, so that a set read
    /// and written back unchanged is accepted -- the processor's own `RF`,
    /// which it sets in the image a fault pushes, is not shown.
    pub(crate) const fn supervised(&self) -> ExceptionRegisters {
        let r = &self.0;
        ExceptionRegisters {
            general: [
                r.rax, r.rbx, r.rcx, r.rdx, r.rsi, r.rdi, r.rbp, r.rsp, r.r8, r.r9, r.r10, r.r11,
                r.r12, r.r13, r.r14, r.r15,
            ],
            rip: r.rip,
            rflags: r.rflags & FLAGS_RESTORABLE | FLAGS_ALWAYS,
            cs: r.cs,
            ss: r.ss,
            reserved: [0; 2],
        }
    }

    /// These registers with a supervisor's `written` in place of the ones it
    /// may change (`docs/microkernel/K4.md` §3.2, `L.x86_64.186`), or
    /// [`BadFrame`] with nothing changed.
    ///
    /// The rules are `restore_signal_frame`'s (`docs/I386.md` I2a and I2b,
    /// T.ESCALATE path 8), from the same definitions, and refuse where that
    /// masks: the code selector is 64-bit or 32-bit user code exactly, with
    /// `rip` and `rsp` in the user half and `rip` below 4 GiB for 32-bit
    /// code (`restored_code_selector`); the stack selector is user data; the
    /// flags hold `FLAGS_ALWAYS` and nothing outside `FLAGS_RESTORABLE`, so
    /// never `IOPL`, `VM`, `VIF`, `VIP`, `NT`, `RF`, `TF` or interrupts off.
    /// The vector and error code the trap saved are kept.
    pub(crate) fn with_supervisors(
        &self,
        written: &ExceptionRegisters,
    ) -> Result<UserContext, BadFrame> {
        if written.reserved != [0; 2]
            || written.ss != USER_SS
            || (written.cs != USER_CS && written.cs != USER_CS32)
            || written.rflags & FLAGS_ALWAYS != FLAGS_ALWAYS
            || written.rflags & !(FLAGS_RESTORABLE | FLAGS_ALWAYS) != 0
        {
            return Err(BadFrame);
        }
        let [
            rax,
            rbx,
            rcx,
            rdx,
            rsi,
            rdi,
            rbp,
            rsp,
            r8,
            r9,
            r10,
            r11,
            r12,
            r13,
            r14,
            r15,
        ] = written.general;
        let cs = restored_code_selector(written.cs as u16, written.rip, rsp)?;
        if cs != written.cs {
            return Err(BadFrame);
        }
        let mut context = *self;
        let r = &mut context.0;
        (r.rax, r.rbx, r.rcx, r.rdx, r.rsi, r.rdi, r.rbp, r.rsp) =
            (rax, rbx, rcx, rdx, rsi, rdi, rbp, rsp);
        (r.r8, r.r9, r.r10, r.r11, r.r12, r.r13, r.r14, r.r15) =
            (r8, r9, r10, r11, r12, r13, r14, r15);
        r.rip = written.rip;
        r.rflags = written.rflags;
        r.cs = cs;
        r.ss = USER_SS;
        Ok(context)
    }

    /// The saved program counter.
    pub(crate) const fn program_counter(&self) -> u64 {
        self.0.rip
    }

    /// True if these registers are a 32-bit program's: its code selector is
    /// compatibility mode's.
    pub(crate) const fn is_compat(&self) -> bool {
        self.0.cs == USER_CS32
    }

    /// The registers a system call saved. `SYSCALL` put the return address in
    /// `RCX` and the flags in `R11`, so those two are also what the program
    /// holds in them when it resumes.
    pub(super) const fn from_syscall(frame: &SyscallFrame) -> UserContext {
        UserContext(TrapFrame {
            r15: frame.r15,
            r14: frame.r14,
            r13: frame.r13,
            r12: frame.r12,
            r11: frame.r11,
            r10: frame.r10,
            r9: frame.r9,
            r8: frame.r8,
            rbp: frame.rbp,
            rdi: frame.rdi,
            rsi: frame.rsi,
            rdx: frame.rdx,
            rcx: frame.rcx,
            rbx: frame.rbx,
            rax: frame.rax,
            vector: 0,
            error_code: 0,
            rip: frame.rcx,
            cs: USER_CS,
            rflags: frame.r11,
            rsp: frame.user_rsp,
            ss: USER_SS,
        })
    }

    /// Put them back where the `SYSRET` path restores them from. That path
    /// takes the address from `RCX` and the flags from `R11`, so those are
    /// what goes there: right for entering a handler, whose `RCX` and `R11`
    /// hold nothing, and never used to resume an interrupted context.
    pub(super) const fn store_syscall(&self, frame: &mut SyscallFrame) {
        let regs = &self.0;
        frame.r15 = regs.r15;
        frame.r14 = regs.r14;
        frame.r13 = regs.r13;
        frame.r12 = regs.r12;
        frame.rbp = regs.rbp;
        frame.rbx = regs.rbx;
        frame.r9 = regs.r9;
        frame.r8 = regs.r8;
        frame.r10 = regs.r10;
        frame.rdx = regs.rdx;
        frame.rsi = regs.rsi;
        frame.rdi = regs.rdi;
        frame.rax = regs.rax;
        frame.r11 = regs.rflags;
        frame.rcx = regs.rip;
        frame.user_rsp = regs.rsp;
    }

    /// The seventeen registers `struct sigcontext` opens with, in its order.
    const fn registers(&self) -> [u64; 17] {
        let r = &self.0;
        [
            r.r8, r.r9, r.r10, r.r11, r.r12, r.r13, r.r14, r.r15, r.rdi, r.rsi, r.rbp, r.rbx,
            r.rdx, r.rax, r.rcx, r.rsp, r.rip,
        ]
    }

    /// Load the seventeen from a `struct sigcontext`'s order.
    const fn set_registers(&mut self, values: [u64; 17]) {
        let [
            r8,
            r9,
            r10,
            r11,
            r12,
            r13,
            r14,
            r15,
            rdi,
            rsi,
            rbp,
            rbx,
            rdx,
            rax,
            rcx,
            rsp,
            rip,
        ] = values;
        let r = &mut self.0;
        r.r8 = r8;
        r.r9 = r9;
        r.r10 = r10;
        r.r11 = r11;
        r.r12 = r12;
        r.r13 = r13;
        r.r14 = r14;
        r.r15 = r15;
        r.rdi = rdi;
        r.rsi = rsi;
        r.rbp = rbp;
        r.rbx = rbx;
        r.rdx = rdx;
        r.rax = rax;
        r.rcx = rcx;
        r.rsp = rsp;
        r.rip = rip;
    }
}

/// Ring 3's code selector, with its requested privilege level.
const USER_CS: u64 = (gdt::USER_CODE | 3) as u64;
/// Ring 3's 32-bit code selector, likewise: compatibility mode's.
const USER_CS32: u64 = (gdt::USER_CODE32 | 3) as u64;

/// Ring 3's stack selector, likewise.
const USER_SS: u64 = (gdt::USER_DATA | 3) as u64;

/// The code selector a 64-bit frame's `cs` gives back: 32-bit user code
/// where the frame holds it, with its requested privilege level put in as
/// Linux's `restore_sigcontext` puts it in (`sc.cs | 3`), and 64-bit user
/// code for anything else.
///
/// The 32-bit one is how Wine resumes a 32-bit Windows program after its
/// 64-bit handler has run (`docs/WINE.md` §7): the frame it was handed says
/// `0x23`, and it gives that back. Linux loads any selector a frame holds
/// and lets `IRET` refuse one that is not a code segment a program may run
/// in; here no other value is ever loaded, as before, so a frame naming a
/// kernel selector resumes in 64-bit user code.
///
/// Refused, with `rip` and `rsp` the frame's: either outside the user half,
/// and 32-bit user code with `rip` at or above 4 GiB, past that segment's
/// limit, which `IRETQ` checks and faults on in ring 0.
fn restored_code_selector(saved: u16, rip: u64, rsp: u64) -> Result<u64, BadFrame> {
    if !is_user_address(rip) || !is_user_address(rsp) {
        return Err(BadFrame);
    }
    let cs = (saved | 3) as u64;
    if cs != USER_CS32 {
        return Ok(USER_CS);
    }
    if rip > u64::from(u32::MAX) {
        return Err(BadFrame);
    }
    Ok(USER_CS32)
}

unsafe extern "C" {
    /// Load `frame` onto the stack pointer and leave through the trap stub's
    /// restore path: every register, and `IRETQ`.
    fn ferrix_resume_trap_frame(frame: *const TrapFrame) -> !;
}

/// Resume ring 3 from `context` through `IRETQ`, restoring every register.
/// Does not return.
///
/// # Safety
///
/// (CONTEXT) Must be called by a user task with its address space and user state loaded,
/// from its own kernel stack, with nothing owned left on the stack above, and
/// with `context`'s selectors ring 3's and its instruction and stack pointers
/// user addresses -- which [`restore_signal_frame`] and
/// [`setup_signal_frame`] leave true.
pub(super) unsafe fn resume_context(context: &UserContext) -> ! {
    // SAFETY: (CONTEXT) the caller's guarantee is the assembly's contract.
    unsafe { ferrix_resume_trap_frame(core::ptr::from_ref(&context.0)) }
}
