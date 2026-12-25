//! What a build for one architecture takes of what this crate has for all:
//! the layout of its address space.

#[cfg(all(target_pointer_width = "32", not(target_arch = "mips")))]
use crate::LAYOUT_32;
#[cfg(all(target_pointer_width = "64", not(target_arch = "mips64")))]
use crate::LAYOUT_64;
#[cfg(target_arch = "mips")]
use crate::LAYOUT_MIPS32;
#[cfg(target_arch = "mips64")]
use crate::LAYOUT_MIPS64;
use crate::Layout;

/// The layout this build uses.
#[cfg(all(target_pointer_width = "64", not(target_arch = "mips64")))]
pub const LAYOUT: Layout = LAYOUT_64;
/// The layout this build uses.
#[cfg(all(target_pointer_width = "32", not(target_arch = "mips")))]
pub const LAYOUT: Layout = LAYOUT_32;
/// The layout this build uses.
#[cfg(target_arch = "mips")]
pub const LAYOUT: Layout = LAYOUT_MIPS32;
/// The layout this build uses.
#[cfg(target_arch = "mips64")]
pub const LAYOUT: Layout = LAYOUT_MIPS64;
