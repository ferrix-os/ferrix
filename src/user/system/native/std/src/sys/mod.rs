//! The platform under the crate: what std's `sys` is to it.
//!
//! On a native target, the runtime and the native calls (`ferrix.rs`). On the
//! host, the host's own std (`host.rs`), so that the logic above can be
//! tested by `cargo test`. Everything platform-dependent goes through the
//! handful of functions both define.

#[cfg(target_os = "none")]
mod ferrix;
#[cfg(target_os = "none")]
pub(crate) use ferrix::*;

#[cfg(not(target_os = "none"))]
mod host;
#[cfg(not(target_os = "none"))]
pub(crate) use host::*;

/// Which of the two output streams a line came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stream {
    /// Standard output.
    Out,
    /// Standard error.
    Err,
}
