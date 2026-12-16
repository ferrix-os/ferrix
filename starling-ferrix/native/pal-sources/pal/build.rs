fn main() {
    println!(
        "cargo:rustc-link-arg-bins=-T{}",
        std::env::var("DEP_FERRIX_RT_LINKER_SCRIPT").unwrap()
    );
}
