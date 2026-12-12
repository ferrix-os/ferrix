//! Passes the runtime's linker script on to the programs that link this crate.
//!
//! A program written against `std` depends on this crate, not on `ferrix-rt`,
//! and `links` metadata reaches only a package's direct dependents
//! (`src/user/system/native/rt/build.rs`). So this crate publishes the path it
//! was given again, as `DEP_FERRIX_STD_LINKER_SCRIPT`. On the host, where the
//! runtime is not a dependency, there is nothing to pass on.

// A build script talks to cargo over stdout; that is the whole interface.
#![allow(
    clippy::print_stdout,
    reason = "stdout is how a build script communicates with cargo"
)]

fn main() {
    println!("cargo::rerun-if-env-changed=DEP_FERRIX_RT_LINKER_SCRIPT");
    if let Ok(script) = std::env::var("DEP_FERRIX_RT_LINKER_SCRIPT") {
        println!("cargo::metadata=LINKER_SCRIPT={script}");
    }
}
