//! The signal frame itself: what a handler is entered with and `rt_sigreturn`
//! reads back. Only a kernel with the Linux personality in ring 0 builds one, or
//! `linuxd`; no other reads this file.

use super::*;

/// Where `struct ucontext` starts.
pub(super) const UC: usize = 128;

/// Where `uc_stack` is.
pub(super) const UC_STACK: usize = UC + 16;

/// Where `uc_sigmask` is.
pub(super) const UC_SIGMASK: usize = UC + 40;

/// Where `uc_mcontext` is, after 120 unused bytes and alignment to sixteen.
pub(super) const MCONTEXT: usize = UC + 176;

/// Where `regs[0]` is.
pub(super) const REGS: usize = MCONTEXT + 8;

/// Where `sp` is.
pub(super) const SP: usize = MCONTEXT + 256;

/// Where `pc` is.
pub(super) const PC: usize = MCONTEXT + 264;

/// Where `pstate` is.
pub(super) const PSTATE: usize = MCONTEXT + 272;

/// Where `__reserved` is, 16-byte aligned.
pub(super) const RESERVED: usize = MCONTEXT + 288;

/// Bytes in the frame.
pub(super) const FRAME_BYTES: usize = RESERVED + 4096;

/// `FPSIMD_MAGIC`.
pub(super) const FPSIMD_MAGIC: u32 = 0x4650_8001;

/// Bytes in `struct fpsimd_context`: header, `fpsr`, `fpcr`, 32 128-bit registers.
pub(super) const FPSIMD_BYTES: usize = 528;

/// Bytes in the frame record above the frame.
pub(super) const RECORD_BYTES: u64 = 16;

/// Write the frame record the handler's frame pointer names: the
/// interrupted frame pointer and link register.
pub(super) fn write_frame_record(
    space: &AddressSpace,
    at: u64,
    frame_pointer: Option<&u64>,
    link: Option<&u64>,
) -> Result<(), BadFrame> {
    let mut record = FrameBytes::zeroed(RECORD_BYTES as usize)?;
    record.put_u64(0, frame_pointer.copied().unwrap_or(0))?;
    record.put_u64(8, link.copied().unwrap_or(0))?;
    record.write(space, at)
}

/// Write `request`'s frame and point `context` at the handler: `x0` the
/// signal, `x1` the `siginfo`, `x2` the `ucontext`, `x29` the frame record,
/// `x30` the restorer.
pub fn setup_signal_frame(
    space: &AddressSpace,
    context: &mut UserContext,
    request: &FrameRequest,
) -> Result<(), BadFrame> {
    let record_at = request.stack.checked_sub(RECORD_BYTES).ok_or(BadFrame)? & !15;
    let frame_at = record_at.checked_sub(FRAME_BYTES as u64).ok_or(BadFrame)? & !15;
    let regs = &context.0;

    let mut frame = FrameBytes::zeroed(FRAME_BYTES)?;
    frame.put(0, &request.info)?;
    frame.put_stack(UC_STACK, request.altstack)?;
    frame.put_u64(UC_SIGMASK, request.mask)?;
    for (index, value) in regs.x.iter().enumerate() {
        frame.put_u64(REGS + index * 8, *value)?;
    }
    frame.put_u64(SP, regs.sp)?;
    frame.put_u64(PC, regs.elr)?;
    frame.put_u64(PSTATE, regs.spsr)?;

    // SAFETY: (CONTEXT) on the running task's own way back to EL0, so the processor
    // holds this program's floating-point and SIMD registers.
    let state = unsafe { UserState::capture() };
    let (fpcr, fpsr) = state.fp_control();
    frame.put_u32(RESERVED, FPSIMD_MAGIC)?;
    frame.put_u32(RESERVED + 4, FPSIMD_BYTES as u32)?;
    frame.put_u32(RESERVED + 8, fpsr as u32)?;
    frame.put_u32(RESERVED + 12, fpcr as u32)?;
    frame.put(RESERVED + 16, state.vectors())?;
    // The end record, eight zero bytes after the last one, is already zero.
    frame.write(space, frame_at)?;

    write_frame_record(space, record_at, regs.x.get(29), regs.x.get(30))?;

    let restorer = if request.flags & SA_RESTORER == 0 {
        0
    } else {
        request.restorer
    };
    let regs = &mut context.0;
    let values = [
        (0, u64::from(request.signal)),
        (1, frame_at),
        (2, frame_at + UC as u64),
        (29, record_at),
        (30, restorer),
    ];
    for (index, value) in values {
        if let Some(slot) = regs.x.get_mut(index) {
            *slot = value;
        }
    }
    regs.sp = frame_at;
    regs.elr = request.handler;
    Ok(())
}

/// Read the frame at the stack pointer a handler returned with and load
/// `context` from it.
///
/// Refused: a stack pointer not 16-byte aligned, which no frame this wrote
/// has; a record list that is not one `fpsimd_context` and an end record,
/// since nothing here writes any other. `pstate` keeps only the condition
/// flags, so a frame cannot hand a program another exception level or its
/// interrupts masked.
pub fn restore_signal_frame(
    space: &AddressSpace,
    context: &mut UserContext,
    rt: bool,
) -> Result<Restored, BadFrame> {
    let _ = rt;
    let frame_at = context.0.sp;
    if frame_at & 15 != 0 {
        return Err(BadFrame);
    }
    let frame = FrameBytes::read(space, frame_at, FRAME_BYTES)?;
    let fpsimd = find_fpsimd(&frame)?;

    let mut x = [0_u64; 31];
    for (index, slot) in x.iter_mut().enumerate() {
        *slot = frame.u64_at(REGS + index * 8)?;
    }
    let restored = Restored {
        mask: frame.u64_at(UC_SIGMASK)?,
        altstack: Some(frame.stack_at(UC_STACK)?),
    };
    let mut vectors = [0_u8; 512];
    vectors.copy_from_slice(frame.get(fpsimd + 16, 512)?);
    // SAFETY: (CONTEXT) inside the running task's own system call, so the registers are
    // its own; captured to keep the thread pointer as it is.
    let mut state = unsafe { UserState::capture() };
    state.set_fp(
        u64::from(frame.u32_at(fpsimd + 12)?),
        u64::from(frame.u32_at(fpsimd + 8)?),
        vectors,
    );
    // SAFETY: (CONTEXT) the running task's own registers, loaded from a state whose
    // thread pointer is the one it already has; the entry stack is unused
    // on this architecture.
    unsafe { switch::restore_user_state(&state, 0) };

    let regs = &mut context.0;
    regs.x = x;
    regs.sp = frame.u64_at(SP)?;
    regs.elr = frame.u64_at(PC)?;
    regs.spsr = frame.u64_at(PSTATE)? & PSTATE_NZCV | USER_SPSR;
    Ok(restored)
}

/// The offset of the one `fpsimd_context` in the frame's records.
pub(super) fn find_fpsimd(frame: &FrameBytes) -> Result<usize, BadFrame> {
    let magic = frame.u32_at(RESERVED)?;
    let size = frame.u32_at(RESERVED + 4)?;
    if magic != FPSIMD_MAGIC || size as usize != FPSIMD_BYTES {
        return Err(BadFrame);
    }
    let end = RESERVED + FPSIMD_BYTES;
    if frame.u32_at(end)? != 0 || frame.u32_at(end + 4)? != 0 {
        return Err(BadFrame);
    }
    Ok(RESERVED)
}
