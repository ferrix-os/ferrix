//! [`LazyLock`]: a value made on first use.

use core::fmt;
use core::ops::Deref;

use super::{Mutex, OnceLock, PoisonError};

/// A value made by its function the first time anyone reads it.
pub struct LazyLock<T, F = fn() -> T> {
    cell: OnceLock<T>,
    init: Mutex<Option<F>>,
}

impl<T, F: FnOnce() -> T> LazyLock<T, F> {
    /// A lock that will make its value with `f`.
    pub const fn new(f: F) -> LazyLock<T, F> {
        LazyLock {
            cell: OnceLock::new(),
            init: Mutex::new(Some(f)),
        }
    }

    /// The value, made first if it has not been.
    pub fn force(this: &LazyLock<T, F>) -> &T {
        this.cell.get_or_init(|| {
            let init = this
                .init
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            match init {
                Some(init) => init(),
                None => made_twice(),
            }
        })
    }

    /// The value, the lock consumed: made first if it had not been.
    pub fn into_inner(this: LazyLock<T, F>) -> Result<T, F> {
        let LazyLock { cell, init } = this;
        match cell.into_inner() {
            Some(value) => Ok(value),
            None => match init.into_inner().unwrap_or_else(PoisonError::into_inner) {
                Some(init) => Err(init),
                None => made_twice(),
            },
        }
    }
}

#[expect(
    clippy::panic,
    reason = "AUDIT: the function is taken only inside the cell's one initialization, which \
              always stores the value, so a second taker cannot exist; std panics with the \
              same words where a panic inside the function poisoned the lock, which here \
              ends the process instead"
)]
fn made_twice() -> ! {
    ::core::panic!("LazyLock instance has previously been poisoned")
}

impl<T, F: FnOnce() -> T> Deref for LazyLock<T, F> {
    type Target = T;

    fn deref(&self) -> &T {
        LazyLock::force(self)
    }
}

impl<T: Default> Default for LazyLock<T> {
    fn default() -> LazyLock<T> {
        LazyLock::new(T::default)
    }
}

impl<T: fmt::Debug, F> fmt::Debug for LazyLock<T, F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut out = f.debug_tuple("LazyLock");
        let _ = match self.cell.get() {
            Some(value) => out.field(value),
            None => out.field(&format_args!("<uninit>")),
        };
        out.finish()
    }
}
