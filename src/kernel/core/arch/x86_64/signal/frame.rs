//! The signal frame itself: what a handler is entered with and `rt_sigreturn`
//! reads back. Only a kernel with the Linux personality in ring 0 builds one, or
//! `linuxd`; no other reads this file.

use super::*;

/// Where `struct ucontext` starts in the frame.
pub(super) const UC: usize = 8;

/// Where `uc_stack` is.
pub(super) const UC_STACK: usize = UC + 16;

/// Where `uc_mcontext`, `struct sigcontext`, is.
pub(super) const MCONTEXT: usize = UC + 40;

/// Where `uc_sigmask` is.
pub(super) const UC_SIGMASK: usize = UC + 296;

/// Where the `siginfo` is.
pub(super) const INFO: usize = UC + 304;

/// Bytes in the frame.
pub(super) const FRAME_BYTES: usize = INFO + SIGINFO_BYTES;

/// `sigcontext.eflags`, relative to `uc_mcontext`. The seventeen general
/// registers come before it, in [`UserContext::registers`]'s order.
pub(super) const EFLAGS: usize = 136;

/// `sigcontext.cs`, a 16-bit selector.
pub(super) const CS: usize = 144;

/// `sigcontext.ss`, a 16-bit selector where Linux used to have padding.
pub(super) const SS: usize = 150;

/// `sigcontext.err`: a fault's error code.
pub(super) const ERR: usize = 152;

/// `sigcontext.trapno`: a fault's vector.
pub(super) const TRAPNO: usize = 160;

/// `sigcontext.cr2`: the address of a page fault.
pub(super) const CR2: usize = 176;

/// The signals an exception raises.
pub(super) const FAULT_SIGNALS: [u32; 5] = [SIGSEGV, SIGBUS, SIGILL, SIGFPE, SIGTRAP];

/// Where `si_code` is in a `siginfo`.
pub(super) const SI_CODE: usize = 8;

/// Where `si_addr` is in a `siginfo` for a fault.
pub(super) const SI_ADDR: usize = 16;

/// The page fault's vector.
pub(super) const PAGE_FAULT: u64 = 14;

/// `sigcontext.oldmask`: the saved mask's first word, for old readers.
pub(super) const OLDMASK: usize = 168;

/// `sigcontext.fpstate`: where the `FXSAVE` area is, or zero for none.
pub(super) const FPSTATE: usize = 184;

/// `UC_SIGCONTEXT_SS | UC_STRICT_RESTORE_SS`: the frame records `SS`, and a
/// return restores it. What Linux writes on a machine without `XSAVE` in use.
pub(super) const UC_FLAGS: u64 = 0x2 | 0x4;

/// Bytes in the `FXSAVE` area.
pub(super) const FXSAVE_BYTES: usize = 512;

/// Where `MXCSR` is in the area.
pub(super) const MXCSR: usize = 24;

/// Where `MXCSR_MASK` is: which `MXCSR` bits this processor has.
pub(super) const MXCSR_MASK: usize = 28;

/// Where the software-reserved bytes' first magic word is. Zero says the area
/// is plain `FXSAVE`, with no extended state after it; [`FP_XSTATE_MAGIC1`]
/// says an `XSAVE` area follows, as Linux's `struct _fpx_sw_bytes` has it.
pub(super) const SW_MAGIC1: usize = 464;

/// `_fpx_sw_bytes.extended_size`: the area's bytes with the second magic word.
pub(super) const SW_EXTENDED_SIZE: usize = 468;

/// `_fpx_sw_bytes.xfeatures`: the components the area has room for.
pub(super) const SW_XFEATURES: usize = 472;

/// `_fpx_sw_bytes.xstate_size`: the `XSAVE` area's bytes.
pub(super) const SW_XSTATE_SIZE: usize = 480;

/// Linux's `FP_XSTATE_MAGIC1`.
pub(super) const FP_XSTATE_MAGIC1: u32 = 0x4650_5853;

/// Linux's `FP_XSTATE_MAGIC2`, the word just past the `XSAVE` area.
pub(super) const FP_XSTATE_MAGIC2: u32 = 0x4650_5845;

/// Where `XSTATE_BV` is: the header's first word.
pub(super) const XSTATE_BV: usize = 512;

/// Where the upper halves of the `YMM` registers are, in the standard form.
pub(super) const AVX_AT: usize = 576;

/// Bytes of the `XSAVE` area a frame carries, for x87, SSE and AVX.
pub(super) const XSTATE_BYTES: usize = cpu::XSAVE_AREA_BYTES as usize;

/// `UC_FP_XSTATE`: `fpstate` is an `XSAVE` area, not `FXSAVE` alone.
pub(super) const UC_FP_XSTATE: u64 = 0x1;

/// The mask to assume when a processor reports none: Intel's documented
/// default, every bit but `DAZ`.
pub(super) const DEFAULT_MXCSR_MASK: u32 = 0xFFBF;

/// The flags a handler starts with cleared: trap, direction and resume, as on
/// Linux, so a handler runs its string instructions forwards.
pub(super) const FLAGS_CLEARED_FOR_HANDLER: u64 = (1 << 8) | (1 << 10) | (1 << 16);

/// `uc_flags`: [`UC_FLAGS`], and [`UC_FP_XSTATE`] when the frame carries an
/// `XSAVE` area.
pub(super) fn uc_flags() -> u64 {
    if frame_has_xstate() {
        UC_FLAGS | UC_FP_XSTATE
    } else {
        UC_FLAGS
    }
}

/// Whether a frame carries an `XSAVE` area: when the switch saves AVX, so
/// that a handler which uses it does not hand the interrupted code back
/// different `YMM` registers.
pub(super) fn frame_has_xstate() -> bool {
    cpu::extended_state_components() & cpu::XSTATE_AVX != 0
}

/// Bytes the floating-point area takes below the frame: `FXSAVE`'s alone, or
/// the `XSAVE` area and the magic word after it.
pub(super) fn fp_area_bytes() -> usize {
    if frame_has_xstate() {
        XSTATE_BYTES + 4
    } else {
        FXSAVE_BYTES
    }
}

/// Write the program's x87 and SSE state, as `FXSAVE` lays it out, to
/// `fpstate` -- and its AVX state after it, as `XSAVE` does, with the
/// software-reserved words that say so, when the switch saves AVX.
pub(super) fn write_fp_area(space: &AddressSpace, fpstate: u64) -> Result<(), BadFrame> {
    // SAFETY: (CONTEXT) on the running task's own way back to ring 3, so the processor
    // holds this program's x87, SSE and AVX registers.
    let state = unsafe { UserState::capture() };
    fp_area(&state)?.write(space, fpstate)
}

/// [`write_fp_area`]'s bytes for `state`: the `FXSAVE` image, and the rest of
/// the `XSAVE` area after it when the switch saves AVX. A 32-bit frame
/// carries the same bytes after its `fsave` environment (`compat`).
#[allow(
    clippy::disallowed_methods,
    reason = "the method's home: checks-only for the crates above, not here (ledger 1795, S3.2a)"
)]
pub(super) fn fp_area(state: &UserState) -> Result<FrameBytes, BadFrame> {
    let mut area = FrameBytes::zeroed(fp_area_bytes())?;
    area.put(0, &state.fxsave())?;
    if frame_has_xstate() {
        area.put_u32(SW_MAGIC1, FP_XSTATE_MAGIC1)?;
        area.put_u32(SW_EXTENDED_SIZE, (XSTATE_BYTES + 4) as u32)?;
        area.put_u64(SW_XFEATURES, cpu::extended_state_components())?;
        area.put_u32(SW_XSTATE_SIZE, XSTATE_BYTES as u32)?;
        area.put_u64(XSTATE_BV, state.xstate_bv())?;
        area.put(AVX_AT, &state.avx())?;
        area.put_u32(XSTATE_BYTES, FP_XSTATE_MAGIC2)?;
    } else {
        area.put_u32(SW_MAGIC1, 0)?;
    }
    Ok(area)
}

/// Whether a frame can be built for `request`: the handler must name a
/// restorer, because neither mode has a default one to return through here
/// -- there is no vDSO holding one -- and every libc gives one.
pub(super) const fn frame_is_buildable(request: &FrameRequest) -> Result<(), BadFrame> {
    if request.flags & SA_RESTORER == 0 {
        return Err(BadFrame);
    }
    Ok(())
}

/// Where the floating-point area and the frame go below `stack`: the area
/// 64-byte aligned, and the frame below it aligned so that on entry
/// `(sp + 8) % 16 == 0`, which is what a function expects just after a
/// `call` pushed its return address. Answers both addresses.
pub(super) fn place(stack: u64) -> Result<(u64, u64), BadFrame> {
    let fpstate = stack.checked_sub(fp_area_bytes() as u64).ok_or(BadFrame)? & !63;
    let below = fpstate.checked_sub(FRAME_BYTES as u64).ok_or(BadFrame)?;
    let frame_at = ((below + 8) & !15).checked_sub(8).ok_or(BadFrame)?;
    Ok((fpstate, frame_at))
}

/// Put what raised the signal in `frame`: the `siginfo`, and for a signal a
/// fault raised its vector and error code in the `sigcontext`, which a
/// handler for `SIGSEGV` reads to tell a page fault from a protection fault
/// and a write from a read, and a page fault's address.
///
/// A fault raised the signal when the interrupted context was entered by an
/// exception, the signal is one of the five an exception raises (`SIGSEGV`,
/// `SIGBUS`, `SIGILL`, `SIGFPE`, `SIGTRAP`), and the `siginfo`'s code is
/// above zero, which a signal a program sent never has. Any other signal
/// delivered on the way back from a page fault the kernel resolved --
/// `SIGCHLD` or `SIGIO`, whose codes are above zero too -- is not the
/// fault's, and its three fields stay zero, as the frame starts. The
/// address is the `siginfo`'s: the processor's `CR2` may be a later fault's
/// by now.
pub(super) fn put_cause(
    frame: &mut FrameBytes,
    context: &UserContext,
    request: &FrameRequest,
) -> Result<(), BadFrame> {
    frame.put(INFO, &request.info)?;
    let code = request
        .info
        .get(SI_CODE..SI_CODE + 4)
        .and_then(|bytes| bytes.try_into().ok())
        .map_or(0, i32::from_le_bytes);
    if context.0.vector >= 32 || code <= 0 || !FAULT_SIGNALS.contains(&request.signal) {
        return Ok(());
    }
    frame.put_u64(MCONTEXT + TRAPNO, context.0.vector)?;
    frame.put_u64(MCONTEXT + ERR, context.0.error_code)?;
    if context.0.vector == PAGE_FAULT {
        let address = request.info.get(SI_ADDR..SI_ADDR + 8).ok_or(BadFrame)?;
        frame.put(MCONTEXT + CR2, address)?;
    }
    Ok(())
}

/// Write `request`'s frame below its stack and point `context` at the handler:
/// `RDI` the signal, `RSI` the `siginfo`, `RDX` the `ucontext`, and the stack
/// pointer at `pretcode`, as if the handler had just been called from it.
pub fn setup_signal_frame(
    space: &AddressSpace,
    context: &mut UserContext,
    request: &FrameRequest,
) -> Result<(), BadFrame> {
    frame_is_buildable(request)?;
    // A handler an i386 call installed is entered on an i386 frame, in
    // compatibility mode -- except when a 64-bit program is delivered it on
    // its way back from a 64-bit `SYSCALL`, whose `SYSRET` drops the 32-bit
    // code selector and leaves `DS` and `ES` as they were (`docs/BACKLOG.md`;
    // Linux leaves through `IRET` for it and loads both). Any other is entered
    // on a 64-bit frame in 64-bit mode, even from 32-bit code: Wine's 32-bit Windows programs run in its
    // 64-bit process, whose handlers are 64-bit code (`docs/WINE.md` §7).
    // Linux decides the same way, by the handler and never by the mode
    // (`is_ia32_frame`).
    if request.abi == crate::trap::Abi::Compat {
        return compat::setup(space, context, request);
    }
    setup_native(space, context, request)
}

/// [`setup_signal_frame`]'s 64-bit frame. Apart (F-107): the frame is built in
/// a buffer on the stack before it is copied out, and in `setup_signal_frame`'s
/// frame that buffer stood below the i386 frame's own, the two never both in
/// use, on the deepest way out of a system call.
#[inline(never)]
pub(super) fn setup_native(
    space: &AddressSpace,
    context: &mut UserContext,
    request: &FrameRequest,
) -> Result<(), BadFrame> {
    let (fpstate, frame_at) = place(request.stack)?;
    write_fp_area(space, fpstate)?;

    let mut frame = FrameBytes::zeroed(FRAME_BYTES)?;
    frame.put_u64(0, request.restorer)?;
    frame.put_u64(UC, uc_flags())?;
    frame.put_stack(UC_STACK, request.altstack)?;
    for (index, value) in context.registers().iter().enumerate() {
        frame.put_u64(MCONTEXT + index * 8, *value)?;
    }
    frame.put_u64(MCONTEXT + EFLAGS, context.0.rflags)?;
    // The code selector the interrupted code ran in, 64-bit or 32-bit user
    // code, which a handler reads to know which mode it interrupted; `fs`
    // and `gs` stay zero, as Linux writes them.
    frame.put(MCONTEXT + CS, &(context.0.cs as u16).to_le_bytes())?;
    frame.put(MCONTEXT + SS, &(gdt::USER_DATA | 3).to_le_bytes())?;
    frame.put_u64(MCONTEXT + OLDMASK, request.mask)?;
    frame.put_u64(MCONTEXT + FPSTATE, fpstate)?;
    frame.put_u64(UC_SIGMASK, request.mask)?;
    put_cause(&mut frame, context, request)?;
    frame.write(space, frame_at)?;

    let regs = &mut context.0;
    regs.rdi = u64::from(request.signal);
    regs.rsi = frame_at + INFO as u64;
    regs.rdx = frame_at + UC as u64;
    regs.rax = 0;
    regs.rsp = frame_at;
    regs.rip = request.handler;
    regs.rflags &= !FLAGS_CLEARED_FOR_HANDLER;
    regs.cs = USER_CS;
    regs.ss = USER_SS;
    Ok(())
}

/// Read the frame a handler returned through -- its restorer's `ret` left the
/// stack pointer just past `pretcode` -- and load `context` from it.
///
/// Refused: an instruction pointer or stack pointer outside the user half,
/// and a frame giving back 32-bit user code with an instruction pointer at or
/// above 4 GiB, past that segment's limit: `IRETQ` would fault on either in
/// ring 0, where Linux has a fixup that turns the fault into `SIGSEGV` and
/// Ferrix has none ([`restored_code_selector`]). The flags are masked to what
/// a program may set, the code selector is ring 3's 64-bit or 32-bit user
/// code and the stack selector user data whatever the
/// frame says, and `MXCSR` is masked to the bits the processor has before
/// `FXRSTOR64` sees it.
pub fn restore_signal_frame(
    space: &AddressSpace,
    context: &mut UserContext,
    rt: bool,
) -> Result<Restored, BadFrame> {
    // A 32-bit program returns through an i386 frame, of the kind `rt` says.
    if context.is_compat() {
        return compat::restore(space, context, rt);
    }
    let _ = rt;
    let frame_at = context.0.rsp.checked_sub(8).ok_or(BadFrame)?;
    let frame = FrameBytes::read(space, frame_at, INFO)?;
    let mut registers = [0_u64; 17];
    for (index, slot) in registers.iter_mut().enumerate() {
        *slot = frame.u64_at(MCONTEXT + index * 8)?;
    }
    let [.., rsp, rip] = registers;
    let flags = frame.u64_at(MCONTEXT + EFLAGS)?;
    let cs = restored_code_selector(frame.u32_at(MCONTEXT + CS)? as u16, rip, rsp)?;
    let fpstate = frame.u64_at(MCONTEXT + FPSTATE)?;
    let restored = Restored {
        mask: frame.u64_at(UC_SIGMASK)?,
        altstack: Some(frame.stack_at(UC_STACK)?),
    };
    if fpstate != 0 {
        restore_fpu(space, fpstate)?;
    }
    context.set_registers(registers);
    context.0.rflags = flags & FLAGS_RESTORABLE | FLAGS_ALWAYS;
    context.0.cs = cs;
    context.0.ss = USER_SS;
    Ok(restored)
}

/// The AVX state an area at `at` carries, if it is a whole `XSAVE` area as
/// [`write_fp_area`] writes one: both magic words, the sizes it was written
/// with. `None` for plain `FXSAVE` -- a frame from before, or one a program
/// built -- after which AVX is loaded in its initial state, as Linux does.
pub(super) fn xstate_in(
    space: &AddressSpace,
    at: u64,
    legacy: &FrameBytes,
) -> Option<(u64, [u8; 256])> {
    if !frame_has_xstate()
        || legacy.u32_at(SW_MAGIC1).ok()? != FP_XSTATE_MAGIC1
        || legacy.u32_at(SW_XSTATE_SIZE).ok()? as usize != XSTATE_BYTES
        || legacy.u32_at(SW_EXTENDED_SIZE).ok()? as usize != XSTATE_BYTES + 4
    {
        return None;
    }
    let area = FrameBytes::read(space, at, XSTATE_BYTES + 4).ok()?;
    if area.u32_at(XSTATE_BYTES).ok()? != FP_XSTATE_MAGIC2 {
        return None;
    }
    let avx = area.get(AVX_AT, 256).ok()?.first_chunk::<256>().copied()?;
    Some((area.u64_at(XSTATE_BV).ok()?, avx))
}

/// Load the x87 and SSE registers from the `FXSAVE` area at `at`, and the
/// AVX registers from the `XSAVE` area it may begin.
#[allow(
    clippy::disallowed_methods,
    reason = "the method's home: checks-only for the crates above, not here (ledger 1795, S3.2a)"
)]
pub(super) fn restore_fpu(space: &AddressSpace, at: u64) -> Result<(), BadFrame> {
    let area = FrameBytes::read(space, at, FXSAVE_BYTES)?;
    // SAFETY: (CONTEXT) inside the running task's own system call, so the registers are
    // its own; captured only to learn `MXCSR_MASK` and to carry the area.
    let mut state = unsafe { UserState::capture() };
    let mut live = FrameBytes::zeroed(FXSAVE_BYTES)?;
    live.put(0, &state.fxsave())?;
    let mask = match live.u32_at(MXCSR_MASK)? {
        0 => DEFAULT_MXCSR_MASK,
        mask => mask,
    };
    let mut wanted = FrameBytes::zeroed(FXSAVE_BYTES)?;
    wanted.put(0, area.get(0, FXSAVE_BYTES)?)?;
    wanted.put_u32(MXCSR, area.u32_at(MXCSR)? & mask)?;
    state
        .fxsave_mut()
        .copy_from_slice(wanted.get(0, FXSAVE_BYTES)?);
    // x87 and SSE from the legacy area whatever else there is; AVX from the
    // frame when it carries it, its initial state when it does not.
    let (components, avx) = xstate_in(space, at, &area).unwrap_or((0, [0; 256]));
    state.set_xstate_bv(components & cpu::XSTATE_AVX | cpu::XSTATE_X87_SSE);
    *state.avx_mut() = avx;
    // SAFETY: (CONTEXT) the registers are the running task's, `MXCSR` was masked to
    // the bits this processor reports, and `XSTATE_BV` names only enabled
    // components, so neither `FXRSTOR64` nor `XRSTOR64` has anything to refuse.
    unsafe { switch::load_fpu(&state) };
    Ok(())
}
