//! Live Lode. All network roles are unprivileged. See docs/LOGGING.md.
mod live;
fn main() -> std::process::ExitCode {
    match live::run(&std::env::args().skip(1).collect::<Vec<_>>()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("lode-live: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}
