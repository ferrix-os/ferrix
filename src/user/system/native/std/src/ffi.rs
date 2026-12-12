//! Native string types. There is no non-UTF-8 environment or pathname ABI.
pub use alloc_crate::ffi::{CString, FromVecWithNulError, IntoStringError, NulError};
pub use core::ffi::*;

/// Owned environment string.
pub type OsString = alloc_crate::string::String;
/// Borrowed environment string.
pub type OsStr = str;
