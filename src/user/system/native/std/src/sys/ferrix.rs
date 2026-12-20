//! The platform on a native target: the runtime and the native calls.

use ferrix_rt::Kernel;
use ferrix_rt::log::{self, Level};
use ferrix_rt::native::handle::Deadline;
use ferrix_rt::native::{lift_calls, port};

use super::Stream;

/// Leave one byte in the runtime log record for the trailing newline.
pub(crate) const LINE_MAX: usize = log::LINE_MAX - 1;

/// One line of output, without its newline, on the program's log: standard
/// output at info, standard error at warning, so a reader of the log can tell
/// them apart (`docs/LOGGING.md`).
pub(crate) fn write_line(stream: Stream, text: &str) {
    let level = match stream {
        Stream::Out => Level::Info,
        Stream::Err => Level::Warning,
    };
    log::line(level, format_args!("{text}"));
}

/// Nanoseconds on the monotonic clock used for native deadlines.
/// An absent clock must fail closed so a deadline cannot hang forever.
#[expect(
    clippy::expect_used,
    reason = "AUDIT: neither clock worked, so deadlines cannot operate safely and the service must stop"
)]
pub(crate) fn monotonic_nanos() -> u64 {
    // CLOCK_READ 0 returns one register. On 32-bit a nanosecond
    // counter wraps every 4.29 s and could leave sleep waiting forever.
    if usize::BITS < 64 {
        crate::process::abort();
    }
    ferrix_rt::monotonic_nanos().expect("monotonic clock unavailable")
}

/// Fill `out` with the kernel's random bytes, through `ferrix_rt::System`.
/// Whether it was filled.
pub(crate) fn random_fill(out: &mut [u8]) -> bool {
    ferrix_rt::random_fill(out).is_ok()
}

/// Wait until the monotonic clock reads `deadline`: a port nothing is ever
/// queued on, waited on with that deadline, so the kernel's timer wakes it.
/// Without a port, give the processor up until the time has come.
pub(crate) fn sleep_until(deadline: u64) {
    let port = port::create(Kernel).ok();
    while monotonic_nanos() < deadline {
        match &port {
            Some(port) => {
                let _ = port.wait(Deadline::At(deadline));
            }
            None => yield_now(),
        }
    }
}

/// Give the processor up.
pub(crate) fn yield_now() {
    let _ = lift_calls::thread_yield(Kernel);
}

/// End the process with `status`.
pub(crate) fn exit(status: i32) -> ! {
    ferrix_rt::exit(status)
}
