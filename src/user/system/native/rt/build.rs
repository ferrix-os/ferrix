//! Tells every native program where its linker script is.
//!
//! A program links with `-T`, emitted by its own build script, for the reason
//! `src/kernel/build.rs` gives at length: a link script in `.cargo/config.toml` is
//! merged with every configuration file above the checkout and can end up
//! passed twice. A build script's flag cannot be. But `rustc-link-arg` applies
//! only to the package that emits it, so this crate cannot pass the flag for
//! its dependents; it publishes the script's absolute path as `links`
//! metadata, which cargo hands each dependent's build script as
//! `DEP_FERRIX_RT_LINKER_SCRIPT`.

// A build script talks to cargo over stdout; that is the whole interface.
#![allow(
    clippy::print_stdout,
    reason = "stdout is how a build script communicates with cargo"
)]

use std::error::Error;
use std::path::Path;

/// The variable xtask names a program's backend in, and the values it may hold.
const PROGRAM_ABI: &str = "FERRIX_PROGRAM_ABI";
const PROGRAM_ABIS: [&str; 2] = ["native", "linux"];

fn main() -> Result<(), Box<dyn Error>> {
    // The backend `ferrix_rt::System` is (src/system.rs): set by xtask for an
    // image whose kernel answers one ABI; unset, the transitional one.
    println!("cargo::rustc-check-cfg=cfg(ferrix_program_abi, values(\"native\", \"linux\"))");
    println!("cargo::rerun-if-env-changed={PROGRAM_ABI}");
    match std::env::var(PROGRAM_ABI) {
        Ok(abi) if PROGRAM_ABIS.contains(&abi.as_str()) => {
            println!("cargo::rustc-cfg=ferrix_program_abi=\"{abi}\"");
        }
        Ok(abi) => {
            return Err(format!("{PROGRAM_ABI}={abi:?}: not one of {PROGRAM_ABIS:?}").into());
        }
        Err(std::env::VarError::NotPresent) => {}
        Err(why) => return Err(format!("{PROGRAM_ABI}: {why}").into()),
    }
    let manifest = std::env::var("CARGO_MANIFEST_DIR")?;
    let script = Path::new(&manifest).join("linker").join("native.ld");
    println!("cargo::metadata=LINKER_SCRIPT={}", script.display());
    println!("cargo::rerun-if-changed={}", script.display());
    println!("cargo::rerun-if-changed=build.rs");
    Ok(())
}
