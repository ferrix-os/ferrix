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

/// What a program owns on this hart that no trap saves: its floating-point
/// registers, and a thread pointer `clone` gave it that it has not yet run
/// with. The kernel is built soft-float and never touches the former, so a
/// trap leaves them as the program had them; the scheduler saves the outgoing
/// program's copy and loads the incoming one's whenever it switches between
/// tasks that run user code. `tp` itself is one of the trap frame's
/// registers.
#[repr(C)]
#[derive(Debug, Clone, Default)]
pub struct UserState {
    /// `f0` to `f31`.
    floats: [u64; 32],
    /// `fcsr`.
    fcsr: u64,
    /// The `tp` [`UserState::set_thread_pointer`] gave a thread that has not
    /// returned to user mode since, which `resume_user` puts in its frame.
    given_thread_pointer: Option<u64>,
}

const _: () = assert!(
    core::mem::offset_of!(UserState, floats) == 0
        && core::mem::offset_of!(UserState, fcsr) == 32 * 8,
    "the save sequence stores fcsr after f31"
);

/// A vector image whose control word has reserved bits set.
#[derive(Debug)]
pub(crate) struct BadImage;

impl UserState {
    /// A program's state before it runs: every register zero, rounding to
    /// nearest, no exception flags.
    pub const fn new() -> UserState {
        UserState {
            floats: [0; 32],
            fcsr: 0,
            given_thread_pointer: None,
        }
    }

    /// A copy of the user state this hart holds right now: what a fork child
    /// inherits.
    ///
    /// # Safety
    ///
    /// (CONTEXT) The registers must be the calling task's own.
    pub unsafe fn capture() -> UserState {
        let mut state = UserState::new();
        // SAFETY: (CONTEXT) the caller's guarantee.
        unsafe { save_user_state(&mut state, false) };
        state
    }

    /// Give the thread `pointer` as its `tp`, as `CLONE_SETTLS` asks: applied
    /// when it first returns to user mode.
    pub const fn set_thread_pointer(&mut self, pointer: u64) {
        self.given_thread_pointer = Some(pointer);
    }

    /// The thread pointer [`UserState::set_thread_pointer`] gave, once.
    pub(super) const fn take_thread_pointer(&mut self) -> Option<u64> {
        self.given_thread_pointer.take()
    }

    /// A 32-bit x86 program's thread-local segment: none on this
    /// architecture.
    pub const fn set_thread_area(&mut self, _index: usize, _descriptor: u64) -> bool {
        false
    }

    /// `f0` to `f31` and `fcsr`, as a signal frame's `__riscv_d_ext_state`
    /// records them.
    pub(super) const fn floats(&self) -> (&[u64; 32], u64) {
        (&self.floats, self.fcsr)
    }

    /// The vector state as its image: `f0` to `f31`, then `fcsr` as a whole
    /// word (`docs/microkernel/K1.md` §5.2).
    pub(super) fn vector_image(&self) -> [u8; 264] {
        let mut image = [0; 264];
        for (out, value) in image
            .as_chunks_mut::<8>()
            .0
            .iter_mut()
            .zip(self.floats.iter().chain(core::iter::once(&self.fcsr)))
        {
            out.copy_from_slice(&value.to_le_bytes());
        }
        image
    }

    /// Replace the vector state with `image`, whose `fcsr` holds only the
    /// rounding mode and the five flags.
    ///
    /// # Errors
    ///
    /// [`BadImage`], with nothing changed.
    pub(super) fn set_vector_image(&mut self, image: &[u8; 264]) -> Result<(), BadImage> {
        let (words, _) = image.as_chunks::<8>();
        let fcsr = words
            .get(32)
            .copied()
            .map(u64::from_le_bytes)
            .ok_or(BadImage)?;
        if fcsr & !0xFF != 0 {
            return Err(BadImage);
        }
        for (register, word) in self.floats.iter_mut().zip(words) {
            *register = u64::from_le_bytes(*word);
        }
        self.fcsr = fcsr;
        Ok(())
    }

    /// Replace the floating-point registers, as `rt_sigreturn` does.
    pub(super) const fn set_floats(&mut self, floats: [u64; 32], fcsr: u64) {
        self.floats = floats;
        // `fcsr` is the rounding mode and the five flags.
        self.fcsr = fcsr & 0xFF;
    }
}

global_asm!(
    r#"
    .section .text
    .balign 4
// void ferrix_user_save(u64 *floats): the unit turned on first, since a
// hart that has run only the kernel may have it off.
    .globl ferrix_user_save
ferrix_user_save:
    .option push
    .option arch, +d
    li    t0, {fs}
    csrs  sstatus, t0
    fsd   f0,  0*8(a0)
    fsd   f1,  1*8(a0)
    fsd   f2,  2*8(a0)
    fsd   f3,  3*8(a0)
    fsd   f4,  4*8(a0)
    fsd   f5,  5*8(a0)
    fsd   f6,  6*8(a0)
    fsd   f7,  7*8(a0)
    fsd   f8,  8*8(a0)
    fsd   f9,  9*8(a0)
    fsd   f10, 10*8(a0)
    fsd   f11, 11*8(a0)
    fsd   f12, 12*8(a0)
    fsd   f13, 13*8(a0)
    fsd   f14, 14*8(a0)
    fsd   f15, 15*8(a0)
    fsd   f16, 16*8(a0)
    fsd   f17, 17*8(a0)
    fsd   f18, 18*8(a0)
    fsd   f19, 19*8(a0)
    fsd   f20, 20*8(a0)
    fsd   f21, 21*8(a0)
    fsd   f22, 22*8(a0)
    fsd   f23, 23*8(a0)
    fsd   f24, 24*8(a0)
    fsd   f25, 25*8(a0)
    fsd   f26, 26*8(a0)
    fsd   f27, 27*8(a0)
    fsd   f28, 28*8(a0)
    fsd   f29, 29*8(a0)
    fsd   f30, 30*8(a0)
    fsd   f31, 31*8(a0)
    frcsr t1
    sd    t1,  32*8(a0)
    ret

// void ferrix_user_restore(const u64 *floats)
    .globl ferrix_user_restore
ferrix_user_restore:
    li    t0, {fs}
    csrs  sstatus, t0
    fld   f0,  0*8(a0)
    fld   f1,  1*8(a0)
    fld   f2,  2*8(a0)
    fld   f3,  3*8(a0)
    fld   f4,  4*8(a0)
    fld   f5,  5*8(a0)
    fld   f6,  6*8(a0)
    fld   f7,  7*8(a0)
    fld   f8,  8*8(a0)
    fld   f9,  9*8(a0)
    fld   f10, 10*8(a0)
    fld   f11, 11*8(a0)
    fld   f12, 12*8(a0)
    fld   f13, 13*8(a0)
    fld   f14, 14*8(a0)
    fld   f15, 15*8(a0)
    fld   f16, 16*8(a0)
    fld   f17, 17*8(a0)
    fld   f18, 18*8(a0)
    fld   f19, 19*8(a0)
    fld   f20, 20*8(a0)
    fld   f21, 21*8(a0)
    fld   f22, 22*8(a0)
    fld   f23, 23*8(a0)
    fld   f24, 24*8(a0)
    fld   f25, 25*8(a0)
    fld   f26, 26*8(a0)
    fld   f27, 27*8(a0)
    fld   f28, 28*8(a0)
    fld   f29, 29*8(a0)
    fld   f30, 30*8(a0)
    fld   f31, 31*8(a0)
    ld    t1,  32*8(a0)
    fscsr t1
    ret
    .option pop
"#,
    fs = const super::trap::SSTATUS_FS_INITIAL,
);

unsafe extern "C" {
    /// Store this hart's floating-point registers at `floats`: `f0` to
    /// `f31`, then `fcsr`, as [`UserState`] lays them out.
    fn ferrix_user_save(floats: *mut u64);
    /// Load them from `floats`.
    fn ferrix_user_restore(floats: *const u64);
}

/// Store the program state this hart holds into `state`.
///
/// # Safety
///
/// (CONTEXT) The registers must belong to the task `state` is for: it was the
/// last task with user state to run on this hart.
pub(crate) unsafe fn save_user_state(state: &mut UserState, _blocked: bool) {
    // SAFETY: (CONTEXT) `state` is a live, exclusively borrowed record, whose
    // layout the assembly's offsets are asserted against.
    unsafe { ferrix_user_save(core::ptr::from_mut(state).cast()) };
}

/// Load `state` onto this hart for the task about to run. `entry_stack` is
/// x86-64's; here the stack a trap lands on is set on every return.
///
/// # Safety
///
/// (CONTEXT) The task `state` belongs to must be the one this hart is
/// switching to.
pub(crate) unsafe fn restore_user_state(state: &mut UserState, _entry_stack: u64) {
    // SAFETY: (CONTEXT) as above; the kernel uses no floating-point register.
    unsafe { ferrix_user_restore(core::ptr::from_ref(state).cast()) };
}

/// Put this hart's user state back to a program's starting state, as
/// `execve` does.
///
/// # Safety
///
/// (CONTEXT) Must be called by the user task whose registers these are.
pub unsafe fn reset_user_state() {
    let fresh = UserState::new();
    // SAFETY: (CONTEXT) loading zeroed registers cannot affect the kernel.
    unsafe { ferrix_user_restore(core::ptr::from_ref(&fresh).cast()) };
}
