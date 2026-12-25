//! Link the loader where firmware is told to copy it, and embed the kernel it
//! starts and the device tree that describes the board.
//!
//! They are named by `FERRIX_MIPS32_KERNEL` and `FERRIX_MIPS32_DTB`. Without
//! both the loader is built with nothing to load, and says so when run.

#![allow(
    clippy::print_stdout,
    reason = "stdout is how a build script communicates with cargo"
)]

use std::error::Error;
use std::path::Path;

fn main() -> Result<(), Box<dyn Error>> {
    let manifest = std::env::var("CARGO_MANIFEST_DIR")?;
    let script = Path::new(&manifest).join("linker").join("mips32.ld");
    println!("cargo::rustc-link-arg-bins=-T{}", script.display());
    println!("cargo::rerun-if-changed={}", script.display());
    println!("cargo::rerun-if-changed=build.rs");

    println!("cargo::rustc-check-cfg=cfg(payload)");
    println!("cargo::rerun-if-env-changed=FERRIX_MIPS32_KERNEL");
    println!("cargo::rerun-if-env-changed=FERRIX_MIPS32_DTB");
    let kernel = std::env::var_os("FERRIX_MIPS32_KERNEL");
    let tree = std::env::var_os("FERRIX_MIPS32_DTB");
    if let (Some(kernel), Some(tree)) = (kernel, tree) {
        for (name, path) in [("MIPS32_KERNEL", &kernel), ("MIPS32_DTB", &tree)] {
            let path = Path::new(path).canonicalize()?;
            println!("cargo::rerun-if-changed={}", path.display());
            println!("cargo::rustc-env={name}={}", path.display());
        }
        println!("cargo::rustc-cfg=payload");
    }
    Ok(())
}
