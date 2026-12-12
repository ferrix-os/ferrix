//! Link this native program at the addresses the ELF loader accepts.
#![allow(
    clippy::print_stdout,
    reason = "build scripts give Cargo flags on stdout"
)]

fn main() -> Result<(), std::env::VarError> {
    let script = std::env::var("DEP_FERRIX_STD_LINKER_SCRIPT")?;
    println!("cargo::rustc-link-arg-bins=-T{script}");
    Ok(())
}
