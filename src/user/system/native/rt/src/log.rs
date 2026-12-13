//! A native program's lines, each with the level its writer gives it.
//!
//! Every ring-3 driver and `devmgr` says what it does in lines, and lode
//! (`docs/LOGGING.md`) records each with a level. A line on standard error
//! arrives as the console's, `LOG_USER` at info, which says nothing, so lode
//! could only guess one from the words. Here a line is one record written
//! to `/dev/kmsg` as `<N>text`, `N` the level at [`LOG_DAEMON`]: the kernel
//! keeps both, and since no console line is ever of that facility lode
//! records the level as stated. A `/dev/kmsg` write also never waits for the
//! console's room, where a write to standard error from a task that may
//! sleep waits for the transmit ring to drain.
//!
//! `/dev/kmsg` is opened on the first line. Until it opens (before `/dev`
//! is there, or for a program not allowed to write it) lines go to standard
//! error as before, without a level, and each line asks again; after
//! [`MOST_TRIES`] refusals the program stops asking. [`open`] opens it at once,
//! for a program that says when its lines will not get there.
//!
//! ```text
//! ferrix_rt::warn!("intel: uapi refused {name} ({errno})");
//! ferrix_rt::log::line(Level::Info, format_args!("intel: GT up"));
//! ```

use core::fmt::{self, Write as _};
use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

pub use ferrix_linux_abi::kmsg::{LOG_DAEMON, Level};

use ferrix_linux_abi::errno::Errno;
use ferrix_native_abi::handle::Handle;

use crate::linux::{self, numbers};

mod watch;
pub use watch::Watch;
static INTEREST: AtomicU32 = AtomicU32::new(0);

/// Apply an absolute local lease. One process owns one source.
pub fn set_interest(word: u32) {
    INTEREST.store(word, Ordering::Relaxed);
}

/// Disabled paths read cached state only. Check time while a lease exists,
/// including after a long sleep or a lost connection to Lode.
#[must_use]
pub fn enabled(level: Level) -> bool {
    if level <= Level::Warning {
        return true;
    }
    let word = INTEREST.load(Ordering::Relaxed);
    if word != 0 {
        if let Some(max) = linux::monotonic_nanos()
            .ok()
            .and_then(|now| crate::interest::active(word, now))
        {
            return level as u8 <= max;
        }
        let _ = INTEREST.compare_exchange(word, 0, Ordering::Relaxed, Ordering::Relaxed);
    }
    level
        <= if debug_log().is_some() {
            Level::Notice
        } else {
            Level::Info
        }
}

/// The most text one line keeps; the rest is cut.
pub const LINE_MAX: usize = 480;

/// How many times a program asks to open `/dev/kmsg` before it keeps to
/// standard error.
pub const MOST_TRIES: u32 = 64;

/// `/dev/kmsg`'s descriptor once open, else [`UNOPENED`].
static FD: AtomicUsize = AtomicUsize::new(UNOPENED);

/// [`FD`] before `/dev/kmsg` opened.
const UNOPENED: usize = usize::MAX;

/// Opens refused so far.
static TRIES: AtomicU32 = AtomicU32::new(0);

/// The kernel's debug log's write handle, for a program started with one: a
/// native process under `personality=user`, with no `/dev/kmsg` to open
/// (`docs/microkernel/BOOT-AUTHORITY.md` §3). 0 for none.
static DEBUG_LOG: AtomicU32 = AtomicU32::new(0);

/// Dual bootstrap. Only devmgr gives a driver this private reader.
pub const INTEREST_MARK: &[u8] = b"ferrix-debug-log+interest-v1";
static READER: AtomicU32 = AtomicU32::new(0);

/// A first message on a bootstrap channel whose one handle is the debug log's: what
/// a devmgr with no `/dev/kmsg` puts ahead of a driver's START.
pub const BOOTSTRAP_MARK: &[u8] = b"ferrix-debug-log";

/// Take [`BOOTSTRAP_MARK`]'s message off `channel` if it is the first: by its sizes
/// first, which takes nothing, so no other program's first message is touched.
pub(crate) fn take_from_bootstrap(channel: &ferrix_native::channel::Channel<crate::Kernel>) {
    let mut mark = [0_u8; BOOTSTRAP_MARK.len()];
    let mut log = [Handle::INVALID; 1];
    let shape = channel.read(&mut [], &mut []);
    if matches!(&shape,Err(ferrix_native::channel::ReadError::TooSmall{bytes,handles})
        if *bytes==INTEREST_MARK.len() && *handles==2)
    {
        let mut bytes = [0; INTEREST_MARK.len()];
        let mut pair = [Handle::INVALID; 2];
        if let Ok(msg) = channel.read(&mut bytes, &mut pair) {
            if msg.handles == 2 && bytes.as_slice() == INTEREST_MARK {
                use_debug_log(pair[0]);
                use ferrix_native_abi::rights::{Requested, Rights};
                let reader = ferrix_native::handle::OwnedHandle::from_raw(crate::Kernel, pair[1]);
                if let Ok(reader) = reader.replace(Requested::Exactly(Rights::READ)) {
                    READER.store(reader.into_raw().0, Ordering::Release);
                }
            } else {
                for h in pair.into_iter().take(msg.handles) {
                    drop(ferrix_native::handle::OwnedHandle::from_raw(
                        crate::Kernel,
                        h,
                    ));
                }
            }
        }
        return;
    }
    let fits = matches!(
        shape,
        Err(ferrix_native::channel::ReadError::TooSmall { bytes, handles })
            if bytes == BOOTSTRAP_MARK.len() && handles == 1
    );
    if fits
        && let Ok(_) = channel.read(&mut mark, &mut log)
        && mark.as_slice() == BOOTSTRAP_MARK
    {
        use_debug_log(log[0]);
    }
}

/// The debug log's handle if this program was started with one, for a duplicate
/// to hand on to what it starts.
pub fn debug_log() -> Option<Handle> {
    match DEBUG_LOG.load(Ordering::Relaxed) {
        0 => None,
        handle => Some(Handle(handle)),
    }
}

/// Say every line on the debug log through `handle` from now on.
pub fn use_debug_log(handle: Handle) {
    DEBUG_LOG.store(handle.0, Ordering::Relaxed);
}

/// Say `arguments` at `level`: one record per line of it on `/dev/kmsg`, or
/// the text on standard error while that is not open.
pub fn line(level: Level, arguments: fmt::Arguments<'_>) {
    if !enabled(level) {
        return;
    }
    let mut text = Buffer::<LINE_MAX>::default();
    let _ = text.write_fmt(arguments);
    let debug = DEBUG_LOG.load(Ordering::Relaxed);
    if debug != 0 {
        let _ = text.write_str("\n");
        let _ =
            ferrix_native::lift_calls::debug_write(crate::Kernel, Handle(debug), text.as_bytes());
        return;
    }
    let Some(fd) = kmsg() else {
        let _ = text.write_str("\n");
        let _ = linux::write(2, text.as_bytes());
        return;
    };
    let priority = level.priority(LOG_DAEMON);
    for piece in text.as_bytes().split(|&byte| byte == b'\n') {
        if piece.is_empty() {
            continue;
        }
        let mut record = Buffer::<{ LINE_MAX + 8 }>::default();
        let _ = write!(record, "<{priority}>");
        record.push(piece);
        record.push(b"\n");
        let _ = linux::write(fd, record.as_bytes());
    }
}

/// Open `/dev/kmsg` for this program's lines now, rather than at its first
/// line, so that a program can say when its lines will not get there.
///
/// # Errors
///
/// What `openat` answered: `ENOENT` before `/dev` is there, `EACCES` for a
/// program that may not write it.
pub fn open() -> Result<(), Errno> {
    if FD.load(Ordering::Relaxed) != UNOPENED {
        return Ok(());
    }
    const AT_FDCWD: usize = (-100_isize).cast_unsigned();
    const O_WRONLY: usize = 1;
    const O_CLOEXEC: usize = 0o2_000_000;
    let path = b"/dev/kmsg\0";
    // SAFETY: `path` is NUL-terminated and borrowed for the call.
    let fd = unsafe {
        linux::call(
            numbers::OPENAT,
            [
                AT_FDCWD,
                path.as_ptr().addr(),
                O_WRONLY | O_CLOEXEC,
                0,
                0,
                0,
            ],
        )
    }
    .inspect_err(|_| {
        let _ = TRIES.fetch_add(1, Ordering::Relaxed);
    })?;
    // Another thread may have opened it first: keep its descriptor.
    if FD
        .compare_exchange(UNOPENED, fd, Ordering::Relaxed, Ordering::Relaxed)
        .is_err()
    {
        let _ = linux::close(fd);
    }
    Ok(())
}

/// `/dev/kmsg`'s descriptor, opening it if this program has not yet and
/// may still try.
fn kmsg() -> Option<usize> {
    if FD.load(Ordering::Relaxed) == UNOPENED && TRIES.load(Ordering::Relaxed) < MOST_TRIES {
        let _ = open();
    }
    let fd = FD.load(Ordering::Relaxed);
    (fd != UNOPENED).then_some(fd)
}

/// Text formatted into a fixed buffer and cut at its end.
struct Buffer<const N: usize> {
    bytes: [u8; N],
    len: usize,
}

impl<const N: usize> Default for Buffer<N> {
    fn default() -> Self {
        Buffer {
            bytes: [0; N],
            len: 0,
        }
    }
}

impl<const N: usize> Buffer<N> {
    fn push(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            if let Some(slot) = self.bytes.get_mut(self.len) {
                *slot = byte;
                self.len += 1;
            }
        }
    }

    fn as_bytes(&self) -> &[u8] {
        self.bytes.get(..self.len).unwrap_or(&[])
    }
}

impl<const N: usize> fmt::Write for Buffer<N> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.push(text.as_bytes());
        Ok(())
    }
}

/// A line at [`Level::Err`]: something failed, and what it was for did not
/// happen.
#[macro_export]
macro_rules! err {
    ($($arguments:tt)*) => {
        $crate::log::line($crate::log::Level::Err, ::core::format_args!($($arguments)*))
    };
}

/// A line at [`Level::Warning`]: something refused, lost or worked around.
#[macro_export]
macro_rules! warn {
    ($($arguments:tt)*) => {
        $crate::log::line($crate::log::Level::Warning, ::core::format_args!($($arguments)*))
    };
}

/// A line at [`Level::Notice`]: normal, but worth seeing.
#[macro_export]
macro_rules! notice {
    ($($arguments:tt)*) => {
        if $crate::log::enabled($crate::log::Level::Notice) { $crate::log::line($crate::log::Level::Notice, ::core::format_args!($($arguments)*)) }
    };
}

/// A line at [`Level::Info`]: a step done, a device found.
#[macro_export]
macro_rules! info {
    ($($arguments:tt)*) => {
        if $crate::log::enabled($crate::log::Level::Info) { $crate::log::line($crate::log::Level::Info, ::core::format_args!($($arguments)*)) }
    };
}

/// A line at [`Level::Debug`]: per-call and per-frame figures.
#[macro_export]
macro_rules! debug {
    ($($arguments:tt)*) => {
        if $crate::log::enabled($crate::log::Level::Debug) { $crate::log::line($crate::log::Level::Debug, ::core::format_args!($($arguments)*)) }
    };
}
