//! A program's user state as linuxd keeps it (docs/microkernel/M5-LIFT.md §4.2): the
//! floating-point registers, K1's vector image; `tp` is one of the context's registers.

/// What a program owns that K1's context does not carry: `f0` to `f31` and `fcsr`, and
/// a thread pointer `clone` gave, put into the context at the next entry.
#[repr(C)]
#[derive(Debug, Clone)]
pub struct UserState {
    /// `f0` to `f31`.
    floats: [u64; 32],
    /// `fcsr`: the rounding mode and the five flags.
    fcsr: u64,
    /// The thread pointer `CLONE_SETTLS` gave, until the context takes it.
    given_thread_pointer: Option<u64>,
}

/// A vector image with reserved bits set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BadImage;

impl UserState {
    /// A copy of the user state K1 holds of this thread: what a fork child inherits.
    ///
    /// # Safety
    ///
    /// (CONTEXT) On the program's own thread.
    pub unsafe fn capture() -> UserState {
        crate::restricted::capture_state()
    }

    /// Give the program `pointer` as its `tp`, as `CLONE_SETTLS` asks.
    pub const fn set_thread_pointer(&mut self, pointer: u64) {
        self.given_thread_pointer = Some(pointer);
    }

    /// The vector state as its image: `f0` to `f31`, then `fcsr` as a whole word
    /// (`docs/microkernel/K1.md` §5.2).
    pub fn vector_image(&self) -> [u8; 264] {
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

    /// Replace the vector state with `image`, whose `fcsr` holds only defined bits.
    ///
    /// # Errors
    ///
    /// [`BadImage`], with nothing changed.
    pub fn set_vector_image(&mut self, image: &[u8; 264]) -> Result<(), BadImage> {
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

    /// A 32-bit x86 program's thread-local segment: none on this architecture.
    pub const fn set_thread_area(&mut self, _index: usize, _descriptor: u64) -> bool {
        false
    }

    /// A program's state before it has run: every register zero, rounding to nearest.
    pub const fn new() -> UserState {
        UserState {
            floats: [0; 32],
            fcsr: 0,
            given_thread_pointer: None,
        }
    }

    /// `f0` to `f31` and `fcsr`, as a signal frame's `__riscv_d_ext_state` records them.
    pub const fn floats(&self) -> (&[u64; 32], u64) {
        (&self.floats, self.fcsr)
    }

    /// Replace the floating-point registers, as `rt_sigreturn` does.
    pub const fn set_floats(&mut self, floats: [u64; 32], fcsr: u64) {
        self.floats = floats;
        self.fcsr = fcsr & 0xFF;
    }

    /// The vector state as K1 reads and writes it.
    pub fn image(&self) -> [u8; 264] {
        self.vector_image()
    }

    /// Nothing to take from K1's context: `tp` stays in it.
    pub const fn read_context(&mut self, _context: &ferrix_native::region::Context) {}

    /// Put a thread pointer `clone` gave into K1's context.
    pub const fn write_context(&self, context: &mut ferrix_native::region::Context) {
        if let Some(pointer) = self.given_thread_pointer {
            context.x[3] = pointer;
        }
    }
}

/// Load `state`: the floating-point registers at once, a given thread pointer at the
/// program's next entry.
///
/// # Safety
///
/// (CONTEXT) On the program's own thread.
pub unsafe fn restore_user_state(state: &mut UserState, _entry_stack: u64) {
    crate::restricted::load_state(state);
}

/// As `execve` does.
///
/// # Safety
///
/// (CONTEXT) On the program's own thread.
pub unsafe fn reset_user_state() {
    crate::restricted::reset_state();
}
