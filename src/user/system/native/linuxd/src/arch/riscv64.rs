//! The stack switch, on RISC-V.

/// Leave this stack for `top`, and call `start`, which does not return.
///
/// # Safety
///
/// `top` is the top of a stack of this thread's, and nothing on the old stack is used again.
pub(crate) unsafe fn onto_stack(top: usize, start: extern "C" fn() -> !) -> ! {
    // SAFETY: as the caller says.
    unsafe {
        core::arch::asm!(
            "mv sp, {top}",
            "mv s0, zero",
            "jalr {start}",
            "ebreak",
            top = in(reg) top,
            start = in(reg) start,
            options(noreturn),
        );
    }
}
