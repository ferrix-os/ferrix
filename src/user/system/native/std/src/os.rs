//! Native process resources.

/// Handles handed to a native Ferrix process.
#[cfg(target_os = "none")]
pub mod ferrix {
    pub use ferrix_rt::{Bootstrap, Kernel, log, native};

    /// Take the initial channel once. A process started without one gets None.
    #[must_use]
    pub fn bootstrap() -> Bootstrap {
        crate::rt::BOOTSTRAP
            .lock()
            .unwrap_or_else(crate::sync::PoisonError::into_inner)
            .take()
    }
}
