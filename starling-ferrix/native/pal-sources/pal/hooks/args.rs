pub use super::common::Args;
unsafe extern "Rust" {
    fn fx_args() -> Vec<crate::ffi::OsString>;
}
pub fn args() -> Args {
    Args::new(unsafe { fx_args() })
}
