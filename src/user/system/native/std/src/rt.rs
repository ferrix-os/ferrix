//! Runtime hooks reached by the program's entry macro.
#[cfg(feature = "allocator")]
mod heap;

use crate::process::Termination;
use crate::sync::{Mutex, PoisonError};
use ferrix_rt::Bootstrap;

pub(crate) static BOOTSTRAP: Mutex<Bootstrap> = Mutex::new(None);

/// Save the bootstrap channel for the program and report the result of main.
pub fn lang_start<T: Termination>(bootstrap: Bootstrap, main: fn() -> T) -> i32 {
    *BOOTSTRAP.lock().unwrap_or_else(PoisonError::into_inner) = bootstrap;
    let code = main().report();
    crate::io::flush_all();
    code.code()
}
