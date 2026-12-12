//! The preludes, as std has them: what every module of a program sees
//! without a `use`.
//!
//! The compiler injects `use std::prelude::rust_20xx::*` for the program's
//! edition, and `std` is this crate under the rename, so these modules are
//! that prelude. Their contents are std's `prelude/v1.rs`, item for item,
//! among the stable ones; the macros std exports are here by name too, so a
//! program sees `println!` and `vec!` however the compiler reaches them.

/// The first version of the prelude, which every edition's extends.
pub mod v1 {
    pub use core::prelude::v1::*;

    pub use core::marker::{Send, Sized, Sync, Unpin};
    pub use core::ops::{AsyncFn, AsyncFnMut, AsyncFnOnce, Drop, Fn, FnMut, FnOnce};

    pub use core::mem::drop;
    pub use core::mem::{align_of, align_of_val, size_of, size_of_val};

    pub use core::convert::{AsMut, AsRef, From, Into};
    pub use core::iter::{DoubleEndedIterator, ExactSizeIterator};
    pub use core::iter::{Extend, IntoIterator, Iterator};
    pub use core::option::Option::{self, None, Some};
    pub use core::result::Result::{self, Err, Ok};

    pub use core::prelude::v1::{
        Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd, assert, assert_eq,
        assert_ne, cfg, column, compile_error, concat, debug_assert, debug_assert_eq,
        debug_assert_ne, env, file, format_args, include, include_bytes, include_str, line,
        matches, module_path, option_env, stringify, todo, unimplemented, unreachable, write,
        writeln,
    };

    pub use crate::{dbg, eprint, eprintln, format, print, println};

    /// `vec` and `panic` are both a module and a macro at the crate's root;
    /// the prelude takes the macros alone, as std's does, by hiding the
    /// modules behind empty ones of the same names.
    mod ambiguous_macros_only {
        #[expect(
            hidden_glob_reexports,
            reason = "std's own way to take only the macros"
        )]
        mod vec {}
        #[expect(
            hidden_glob_reexports,
            reason = "std's own way to take only the macros"
        )]
        mod panic {}
        pub use crate::*;
    }
    pub use self::ambiguous_macros_only::{panic, vec};

    pub use alloc_crate::borrow::ToOwned;
    pub use alloc_crate::boxed::Box;
    pub use alloc_crate::string::{String, ToString};
    pub use alloc_crate::vec::Vec;
}

/// The 2015 edition's prelude.
pub mod rust_2015 {
    pub use super::v1::*;
}

/// The 2018 edition's prelude.
pub mod rust_2018 {
    pub use super::v1::*;
}

/// The 2021 edition's prelude: `TryFrom`, `TryInto` and `FromIterator` too.
pub mod rust_2021 {
    pub use super::v1::*;
    pub use core::prelude::rust_2021::*;

    /// std's `panic!`, not `core`'s.
    pub use super::v1::panic;
}

/// The 2024 edition's prelude: `Future` and `IntoFuture` too.
pub mod rust_2024 {
    pub use super::v1::*;
    pub use core::prelude::rust_2024::*;

    /// std's `panic!`, not `core`'s.
    pub use super::v1::panic;
}
