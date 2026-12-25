//! Changing tasks: the registers a called function keeps, and what a program
//! has that an exception does not save.

use core::arch::global_asm;

/// Bytes `ferrix_switch` leaves on the stack: `s0` to `s7`, `fp` and `ra`.
const FRAME_BYTES: u32 = 10 * 4;

global_asm!(
    r#"
    .section .text
    .set push
    .set noreorder
    .balign 4
    .globl ferrix_switch
ferrix_switch:
    addiu $29, $29, -{frame}
    sw    $16, 0*4($29)
    sw    $17, 1*4($29)
    sw    $18, 2*4($29)
    sw    $19, 3*4($29)
    sw    $20, 4*4($29)
    sw    $21, 5*4($29)
    sw    $22, 6*4($29)
    sw    $23, 7*4($29)
    sw    $30, 8*4($29)
    sw    $31, 9*4($29)
    sw    $29, 0($4)
    move  $29, $5
    lw    $16, 0*4($29)
    lw    $17, 1*4($29)
    lw    $18, 2*4($29)
    lw    $19, 3*4($29)
    lw    $20, 4*4($29)
    lw    $21, 5*4($29)
    lw    $22, 6*4($29)
    lw    $23, 7*4($29)
    lw    $30, 8*4($29)
    lw    $31, 9*4($29)
    jr    $31
    addiu $29, $29, {frame}

    .globl ferrix_task_entry
ferrix_task_entry:
    move  $25, $16
    jalr  $25
    move  $4, $17
    break
    nop
    .set pop
"#,
    frame = const FRAME_BYTES,
);

unsafe extern "C" {
    fn ferrix_switch(save: *mut u32, next: u32);
    fn ferrix_task_entry();
}

/// Leave this stack for `next`, and store where it was left in `save`.
///
/// # Safety
///
/// (CONTEXT) `next` came from here or from [`prepare_stack`], and interrupts
/// are masked.
pub(crate) unsafe fn switch_to(save: *mut u64, next: u64) {
    // The low word comes first; the high one is zero from the start and stays.
    // SAFETY: (CONTEXT) the caller's guarantee.
    unsafe { ferrix_switch(save.cast::<u32>(), next as u32) };
}

/// Lay out a new stack so that switching to it calls `entry(argument)`.
///
/// # Safety
///
/// (CONTEXT) `top` is the end of an unused, mapped, eight-byte aligned stack.
pub(crate) unsafe fn prepare_stack(
    top: u64,
    entry: extern "C" fn(usize) -> !,
    argument: usize,
) -> u64 {
    // Below the top, the four words a callee may store its arguments in.
    let frame: [u32; 14] = [
        entry as usize as u32, // s0
        argument as u32,       // s1
        0,
        0,
        0,
        0,
        0,
        0,
        0, // fp: the frame chain's end
        ferrix_task_entry as *const () as usize as u32,
        0,
        0,
        0,
        0,
    ];
    let stack_pointer = (top as u32) - size_of_val(&frame) as u32;
    // SAFETY: (CONTEXT) the caller's guarantee.
    unsafe {
        core::ptr::copy_nonoverlapping(frame.as_ptr(), stack_pointer as *mut u32, frame.len());
    };
    u64::from(stack_pointer)
}

/// What a program has beyond its frame: nothing yet. There is no floating
/// point, and the thread pointer, which `rdhwr` would read, is not served.
#[derive(Debug, Clone, Default)]
pub struct UserState {
    /// The thread pointer it was given.
    thread_pointer: u32,
}

impl UserState {
    /// A new program's.
    pub const fn new() -> UserState {
        UserState { thread_pointer: 0 }
    }

    /// The running program's.
    ///
    /// # Safety
    ///
    /// (CONTEXT) In the program's own task.
    pub const unsafe fn capture() -> UserState {
        UserState::new()
    }

    /// Give it a thread pointer.
    pub const fn set_thread_pointer(&mut self, pointer: u64) {
        self.thread_pointer = pointer as u32;
    }

    /// x86's alone.
    pub const fn set_thread_area(&mut self, _index: usize, _descriptor: u64) -> bool {
        false
    }
}

/// Keep what the task leaving has.
///
/// # Safety
///
/// (CONTEXT) In a switch, interrupts masked.
pub(crate) const unsafe fn save_user_state(_state: &mut UserState, _blocked: bool) {}

/// Give the task coming what it had.
///
/// # Safety
///
/// (CONTEXT) In a switch, interrupts masked.
pub(crate) const unsafe fn restore_user_state(_state: &mut UserState, _entry_stack: u64) {}

/// Leave a new program nothing of the last.
///
/// # Safety
///
/// (CONTEXT) In the program's own task.
pub const unsafe fn reset_user_state() {}
