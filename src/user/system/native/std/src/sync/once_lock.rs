//! [`OnceLock`]: a cell written once, then shared.

use core::cell::UnsafeCell;
use core::fmt;

use super::Once;

/// A value set once and read by anyone after.
pub struct OnceLock<T> {
    once: Once,
    value: UnsafeCell<Option<T>>,
}

// SAFETY: the value is written once, under `once`, before `once` completes,
// and only read after; readers on any thread share `&T`, so `T: Sync`, and
// the thread that writes it may not be the one that made it, so `T: Send`.
unsafe impl<T: Sync + Send> Sync for OnceLock<T> {}
// SAFETY: moving the cell moves the `T`.
unsafe impl<T: Send> Send for OnceLock<T> {}

impl<T> OnceLock<T> {
    /// An empty cell.
    #[must_use]
    pub const fn new() -> OnceLock<T> {
        OnceLock {
            once: Once::new(),
            value: UnsafeCell::new(None),
        }
    }

    /// The value, if it is set.
    pub fn get(&self) -> Option<&T> {
        if !self.once.is_completed() {
            return None;
        }
        // SAFETY: `once` completed, so the one write happened before this
        // read, and nothing writes again but through `&mut self`.
        unsafe { (*self.value.get()).as_ref() }
    }

    /// The value, borrowed through `&mut self`.
    pub fn get_mut(&mut self) -> Option<&mut T> {
        self.value.get_mut().as_mut()
    }

    /// Sets the value if it is not set; gives `value` back if it was.
    pub fn set(&self, value: T) -> Result<(), T> {
        let mut value = Some(value);
        self.initialize(|| value.take());
        value.map_or(Ok(()), Err)
    }

    /// The value, set by `f` first if it is not.
    pub fn get_or_init<F: FnOnce() -> T>(&self, f: F) -> &T {
        let mut f = Some(f);
        self.initialize(|| f.take().map(|f| f()));
        self.get_initialized()
    }

    /// Waits until the value is set, and returns it.
    pub fn wait(&self) -> &T {
        self.once.wait();
        self.get_initialized()
    }

    /// The value, the cell consumed.
    pub fn into_inner(self) -> Option<T> {
        self.value.into_inner()
    }

    /// The value, taken out; the cell is empty again.
    pub fn take(&mut self) -> Option<T> {
        let value = self.value.get_mut().take();
        *self = OnceLock::new();
        value
    }

    /// Run `make` under `once` if no one has, and store what it gives.
    fn initialize(&self, make: impl FnOnce() -> Option<T>) {
        self.once.call_once_force(|_| {
            let value = make();
            // SAFETY: inside `once`'s one call, before it completes: no
            // reader can see the cell yet, and no other writer runs.
            unsafe { *self.value.get() = value };
        });
    }

    #[expect(
        clippy::expect_used,
        reason = "AUDIT: called only once `once` has completed, and its one call always \
                  stores a value (`get_or_init` and `wait`; `set`'s call is the one that may \
                  store none, and it does not come here)"
    )]
    fn get_initialized(&self) -> &T {
        self.get().expect("a completed OnceLock holds its value")
    }
}

impl<T> Default for OnceLock<T> {
    fn default() -> OnceLock<T> {
        OnceLock::new()
    }
}

impl<T> From<T> for OnceLock<T> {
    fn from(value: T) -> OnceLock<T> {
        let cell = OnceLock::new();
        let _ = cell.set(value);
        cell
    }
}

impl<T: Clone> Clone for OnceLock<T> {
    fn clone(&self) -> OnceLock<T> {
        let cell = OnceLock::new();
        if let Some(value) = self.get() {
            let _ = cell.set(value.clone());
        }
        cell
    }
}

impl<T: PartialEq> PartialEq for OnceLock<T> {
    fn eq(&self, other: &OnceLock<T>) -> bool {
        self.get() == other.get()
    }
}

impl<T: Eq> Eq for OnceLock<T> {}

impl<T: fmt::Debug> fmt::Debug for OnceLock<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut out = f.debug_tuple("OnceLock");
        let _ = match self.get() {
            Some(value) => out.field(value),
            None => out.field(&format_args!("<uninit>")),
        };
        out.finish()
    }
}
