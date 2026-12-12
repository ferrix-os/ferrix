//! Native services receive configuration through their bootstrap channel.
use crate::ffi::{OsStr, OsString};

/// The native environment is empty, including SSLKEYLOGFILE.
#[must_use]
pub fn var_os(_key: impl AsRef<OsStr>) -> Option<OsString> {
    None
}
