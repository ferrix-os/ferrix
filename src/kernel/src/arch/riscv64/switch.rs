//! Switching between kernel tasks on RISC-V: the callee-saved registers on
//! the old task's stack, its stack pointer into the scheduler's record, and
//! the new task's popped back the same way.

use core::arch::global_asm;

/// Bytes the switch pushes: `ra`, `s0` to `s11`, and one word to keep the
/// stack 16-byte aligned.
const FRAME_BYTES: u64 = 14 * 8;

global_asm!(
    r#"
    .section .text
    .balign 4
// void ferrix_switch(u64 *save, u64 next)
//   a0 = where to write this context's stack pointer
//   a1 = the stack pointer to resume
    .globl ferrix_switch
ferrix_switch:
    addi sp, sp, -{frame}
    sd   ra,  0*8(sp)
    sd   s0,  1*8(sp)
    sd   s1,  2*8(sp)
    sd   s2,  3*8(sp)
    sd   s3,  4*8(sp)
    sd   s4,  5*8(sp)
    sd   s5,  6*8(sp)
    sd   s6,  7*8(sp)
    sd   s7,  8*8(sp)
    sd   s8,  9*8(sp)
    sd   s9,  10*8(sp)
    sd   s10, 11*8(sp)
    sd   s11, 12*8(sp)
    sd   sp, 0(a0)
    mv   sp, a1
    ld   ra,  0*8(sp)
    ld   s0,  1*8(sp)
    ld   s1,  2*8(sp)
    ld   s2,  3*8(sp)
    ld   s3,  4*8(sp)
    ld   s4,  5*8(sp)
    ld   s5,  6*8(sp)
    ld   s6,  7*8(sp)
    ld   s7,  8*8(sp)
    ld   s8,  9*8(sp)
    ld   s9,  10*8(sp)
    ld   s10, 11*8(sp)
    ld   s11, 12*8(sp)
    addi sp, sp, {frame}
    ret

// Where a task starts the first time it is switched to: `prepare_stack` left
// its entry point in s1 and its argument in s2, and a zero frame pointer in s0
// that ends any backtrace here.
    .globl ferrix_task_entry
ferrix_task_entry:
    mv   a0, s2
    jalr s1
    unimp
"#,
    frame = const FRAME_BYTES,
);

unsafe extern "C" {
    /// Save into `save`, resume `next`.
    fn ferrix_switch(save: *mut u64, next: u64);
    /// The trampoline above.
    fn ferrix_task_entry();
}

/// Switch from the running task to the one whose saved stack pointer is
/// `next`, writing the running one's into `save`.
///
/// # Safety
///
/// (CONTEXT) `next` is a stack pointer this function or [`prepare_stack`]
/// left, whose stack is mapped and belongs to the task being resumed, and
/// `save` is where the scheduler will look for the running task's.
pub(crate) unsafe fn switch_to(save: *mut u64, next: u64) {
    // SAFETY: (CONTEXT) the caller's contract.
    unsafe { ferrix_switch(save, next) };
}

/// Lay out a new task's first switch frame at the top of its stack, so that
/// switching to the returned stack pointer runs `entry(argument)`.
///
/// # Safety
///
/// (CONTEXT) `[top - FRAME_BYTES, top)` is mapped, writable and the new
/// task's alone, and `top` is 16-byte aligned.
pub(crate) unsafe fn prepare_stack(
    top: u64,
    entry: extern "C" fn(usize) -> !,
    argument: usize,
) -> u64 {
    // Lowest address first, as the `ld`s above read it.
    let frame: [u64; 14] = [
        ferrix_task_entry as *const () as usize as u64, // ra
        0,                                              // s0: the frame chain's end
        entry as usize as u64,                          // s1
        argument as u64,                                // s2
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0, // the alignment word
    ];
    let stack_pointer = top - FRAME_BYTES;
    // SAFETY: (CONTEXT) the caller's contract: the frame is inside the stack.
    unsafe {
        core::ptr::copy_nonoverlapping(frame.as_ptr(), stack_pointer as *mut u64, frame.len());
    }
    stack_pointer
}

/// What a program owns on this hart that no trap saves: its thread pointer
/// and its floating-point registers. The kernel is built soft-float and
/// never touches the latter; programs do not run on this port yet, so the
/// record is kept and moved by nothing.
#[repr(C)]
#[derive(Debug, Clone, Default)]
pub struct UserState {
    /// The program's `tp`.
    thread_pointer: u64,
    /// `f0` to `f31`.
    floats: [u64; 32],
    /// `fcsr`.
    fcsr: u64,
}

impl UserState {
    /// A program's state before it runs.
    pub const fn new() -> UserState {
        UserState {
            thread_pointer: 0,
            floats: [0; 32],
            fcsr: 0,
        }
    }
}

/// Save the running program's state into `state`: nothing to move yet.
///
/// # Safety
///
/// (CONTEXT) as the other architectures'.
pub(crate) unsafe fn save_user_state(state: &mut UserState, _blocked: bool) {
    let _ = state;
}

/// Load `state` for the program about to run: nothing to move yet.
///
/// # Safety
///
/// (CONTEXT) as the other architectures'.
pub(crate) unsafe fn restore_user_state(state: &mut UserState, _entry_stack: u64) {
    let _ = state;
}

/// Give the running thread a new image's state: nothing to clear yet.
///
/// # Safety
///
/// (CONTEXT) as the other architectures'.
pub unsafe fn reset_user_state() {}
