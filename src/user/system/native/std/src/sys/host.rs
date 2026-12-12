//! The platform on the host: the host's own std, for the tests.

use host::io::Write as _;

use super::Stream;

/// The same piece size as on a native target, so the tests see the cut.
pub(crate) const LINE_MAX: usize = 479;

/// Every line written, in tests, for them to find their own.
#[cfg(test)]
pub(crate) static WRITTEN: host::sync::Mutex<host::vec::Vec<(Stream, host::string::String)>> =
    host::sync::Mutex::new(host::vec::Vec::new());

/// One line of output on the host's standard error.
pub(crate) fn write_line(stream: Stream, text: &str) {
    #[cfg(test)]
    if let Ok(mut written) = WRITTEN.lock() {
        written.push((stream, host::string::String::from(text)));
    }
    let tag = match stream {
        Stream::Out => "out",
        Stream::Err => "err",
    };
    let _ = writeln!(host::io::stderr(), "[{tag}] {text}");
}

/// Nanoseconds since the first reading.
pub(crate) fn monotonic_nanos() -> u64 {
    static START: host::sync::OnceLock<host::time::Instant> = host::sync::OnceLock::new();
    let start = START.get_or_init(host::time::Instant::now);
    u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX)
}

/// Fill `out` from the host's randomly keyed hasher.
pub(crate) fn random_fill(out: &mut [u8]) -> bool {
    use core::hash::{BuildHasher as _, Hasher as _};
    for (at, chunk) in out.chunks_mut(8).enumerate() {
        let mut hasher = host::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_usize(at);
        let word = hasher.finish().to_le_bytes();
        for (byte, random) in chunk.iter_mut().zip(word) {
            *byte = random;
        }
    }
    true
}

/// Sleep on the host until `deadline`.
pub(crate) fn sleep_until(deadline: u64) {
    let now = monotonic_nanos();
    if let Some(left) = deadline.checked_sub(now) {
        host::thread::sleep(core::time::Duration::from_nanos(left));
    }
}

/// Give the processor up.
pub(crate) fn yield_now() {
    host::thread::yield_now();
}

/// End the host process.
pub(crate) fn exit(status: i32) -> ! {
    #[expect(clippy::exit, reason = "this is `std::process::exit`, on the host")]
    host::process::exit(status)
}
