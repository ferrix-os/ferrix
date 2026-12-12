//! Rust's `std` for Ferrix's native programs, as an ordinary crate.
//!
//! A native program speaks the native ABI and has no `std` from the compiler:
//! nothing in the pinned stable toolchain builds one for a new operating
//! system. Cargo, though, lets a dependency be renamed `std`:
//!
//! ```toml
//! [dependencies]
//! std = { package = "ferrix-std", path = "../std" }
//! ```
//!
//! With this rename the compiler's own `extern crate std`, the prelude it
//! injects, and every `std::` path in the program resolve to this crate. A
//! vendored crate's `#[cfg(feature = "std")] extern crate std;` resolves here
//! too, once its manifest carries the same rename. This crate implements
//! a subset of the standard library for single-threaded native programs.
//! See `docs/roadmap/native-std.md` for the supported interfaces.
//!
//! # Entry
//!
//! A bare `fn main()` needs the `start` lang item, which only the real `std`
//! can define. A program is `#![no_main]` and names its `main` with
//! [`main!`]:
//!
//! ```text
//! #![no_main]
//!
//! std::main!(main);
//!
//! fn main() {
//!     let v = vec![1, 2, 3];
//!     println!("{} numbers", v.len());
//! }
//! ```
//!
//! # Runtime support
//!
//! Real, over the runtime (`ferrix-rt`): the heap, standard output and
//! standard error (both lines of the program's log), [`time::Instant`] over
//! the monotonic clock, [`thread::sleep`] over a port's deadline,
//! [`collections::HashMap`] keyed from the kernel's random fill, the
//! bootstrap channel (`os::ferrix`), exit and panic. A panic is
//! `panic = "abort"`: the runtime's handler says it on the log and the
//! process ends with status 101.
//!
//! Process and thread creation and sockets are absent. File operations
//! return [`io::ErrorKind::Unsupported`]. The environment is empty.
//! [`time::SystemTime::now`] yields no usable reading. Supply an explicit
//! time provider for TLS. Do not rely on the firmware's HTTP clock.
//!
//! # On the host
//!
//! Everything below but the runtime builds for the host too, standing on the
//! host's std, so `cargo test -p ferrix-std` reaches the logic: the I/O
//! traits, `Cursor`, the hash map, the locks and the print macros.

#![no_std]

extern crate alloc as alloc_crate;
#[cfg(not(target_os = "none"))]
extern crate std as host;

mod macros;
mod sys;

pub mod collections;
pub mod env;
pub use core::error;
pub mod ffi;
pub mod fs;
/// Paths for unsupported file operations.
pub mod path {
    /// A UTF-8 path.
    pub type Path = str;
}
pub mod hash;
pub mod io;
pub use core::net;
pub mod os;
pub use core::panic;
pub mod prelude;
pub mod process;
pub mod sync;
pub mod thread;
pub mod time;

#[cfg(target_os = "none")]
mod rt;

/// What [`main!`] expands to reaches through here; not for programs.
#[cfg(target_os = "none")]
#[doc(hidden)]
pub mod __private {
    pub use crate::rt::lang_start;
    pub use ferrix_rt::{Bootstrap, entry};
}

// The modules std takes from `core` and `alloc` unchanged.
pub use alloc_crate::{borrow, boxed, fmt, format, rc, slice, str, string, vec};
pub use core::{
    any, array, ascii, cell, char, clone, cmp, convert, default, f32, f64, future, hint, iter,
    marker, mem, num, ops, option, pin, primitive, ptr, result,
};

// The macros std re-exports from `core`.
pub use core::{
    assert, assert_eq, assert_ne, cfg, column, compile_error, concat, debug_assert,
    debug_assert_eq, debug_assert_ne, env, file, format_args, include, include_bytes, include_str,
    line, matches, module_path, option_env, stringify, todo, unimplemented, unreachable, write,
    writeln,
};

/// Memory allocation: `alloc`'s, under std's path.
pub mod alloc {
    pub use alloc_crate::alloc::*;
}

/// Asynchronous tasks: `core`'s, with `alloc`'s `Wake`.
pub mod task {
    pub use alloc_crate::task::*;
    pub use core::task::*;
}

/// The processor's intrinsics, as `core` has them.
pub mod arch {
    pub use core::arch::*;
}

#[cfg(test)]
mod tests;
