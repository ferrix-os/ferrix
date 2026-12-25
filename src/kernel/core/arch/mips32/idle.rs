//! Sleeping until there is work.
//!
//! The scheduler looks for work with interrupts masked and then asks for a
//! sleep that an interrupt already pending ends at once. Release 2 does not
//! promise that `wait` returns for a masked interrupt, and the GS232's never
//! does, so interrupts are let in first. One taken between `ei` and `wait`
//! would then be the one to wait for: every interrupt that finds the processor
//! in those few instructions returns past the `wait` instead.

use core::arch::global_asm;

use super::trap::TrapFrame;

global_asm!(
    r#"
    .section .text
    .set push
    .set noreorder
    .balign 32
    .globl ferrix_idle
ferrix_idle:
    ei
    ehb
    wait
    .globl ferrix_idle_end
ferrix_idle_end:
    jr    $31
    nop
    .set pop
"#
);

unsafe extern "C" {
    safe fn ferrix_idle();
    safe fn ferrix_idle_end();
}

/// Let interrupts in and sleep until one is taken, one already pending
/// included.
pub(super) fn wait() {
    ferrix_idle();
}

/// If the exception came from inside [`wait`], go on after its `wait`.
pub(super) fn step_over_wait(frame: &mut TrapFrame) {
    let start = ferrix_idle as *const () as usize as u32;
    let end = ferrix_idle_end as *const () as usize as u32;
    if frame.epc.wrapping_sub(start) < end.wrapping_sub(start) {
        frame.epc = end;
    }
}
