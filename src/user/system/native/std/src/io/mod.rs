//! I/O: std's traits with their provided methods, and the types that need
//! no operating system under them.
//!
//! [`Read`], [`Write`], [`BufRead`] and [`Seek`] include the operations
//! used by rustls. [`Cursor`], [`BufReader`], the slice, `Vec`
//! and `VecDeque` impls, and [`empty`], [`sink`], [`repeat`] and [`copy`] are
//! pure. [`stdout`] and [`stderr`] are lines of the program's log; [`stdin`]
//! is always at its end. `BufWriter` and `LineWriter` are absent for now.

mod buffered;
mod cursor;
mod error;
mod impls;
mod stdio;
pub(crate) use stdio::flush_all;
mod util;

use alloc_crate::string::String;
use alloc_crate::vec::Vec;
use core::fmt;
use core::ops::{Deref, DerefMut};

pub use buffered::BufReader;
pub use cursor::Cursor;
pub use error::{Error, ErrorKind, Result};
pub use stdio::{
    _eprint, _eprint_line, _print, _print_line, Stderr, StderrLock, Stdin, StdinLock, Stdout,
    StdoutLock, stderr, stdin, stdout,
};
pub use util::{Empty, Repeat, Sink, copy, empty, repeat, sink};

/// What std answers a read past the end with.
const UNEXPECTED_EOF: Error =
    Error::message(ErrorKind::UnexpectedEof, "failed to fill whole buffer");

/// A byte source.
pub trait Read {
    /// Reads into `buf`, returning how many bytes; 0 at the end.
    fn read(&mut self, buf: &mut [u8]) -> Result<usize>;

    /// Reads into the first non-empty buffer of `bufs`.
    fn read_vectored(&mut self, bufs: &mut [IoSliceMut<'_>]) -> Result<usize> {
        let buf = bufs
            .iter_mut()
            .find(|buf| !buf.is_empty())
            .map_or(&mut [][..], |buf| &mut **buf);
        self.read(buf)
    }

    /// Reads everything to the end onto `buf`, returning how many bytes.
    fn read_to_end(&mut self, buf: &mut Vec<u8>) -> Result<usize> {
        default_read_to_end(self, buf)
    }

    /// Reads everything to the end onto `buf`, which must be UTF-8; on an
    /// error `buf` is as it was.
    fn read_to_string(&mut self, buf: &mut String) -> Result<usize> {
        let mut bytes = Vec::new();
        let count = self.read_to_end(&mut bytes)?;
        let text = String::from_utf8(bytes).map_err(|_| {
            Error::message(ErrorKind::InvalidData, "stream did not contain valid UTF-8")
        })?;
        buf.push_str(&text);
        Ok(count)
    }

    /// Fills `buf` exactly, or fails with [`ErrorKind::UnexpectedEof`].
    fn read_exact(&mut self, mut buf: &mut [u8]) -> Result<()> {
        while !buf.is_empty() {
            match self.read(buf) {
                Ok(0) => return Err(UNEXPECTED_EOF),
                Ok(count) => buf = buf.get_mut(count..).unwrap_or_default(),
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    /// This reader, borrowed, for an adapter that takes it by value.
    fn by_ref(&mut self) -> &mut Self
    where
        Self: Sized,
    {
        self
    }

    /// An iterator over the bytes.
    fn bytes(self) -> Bytes<Self>
    where
        Self: Sized,
    {
        Bytes { inner: self }
    }

    /// This reader, then `next`.
    fn chain<R: Read>(self, next: R) -> Chain<Self, R>
    where
        Self: Sized,
    {
        Chain {
            first: self,
            second: next,
            done_first: false,
        }
    }

    /// At most `limit` bytes of this reader.
    fn take(self, limit: u64) -> Take<Self>
    where
        Self: Sized,
    {
        Take { inner: self, limit }
    }
}

/// [`Read::read_to_end`]'s body, growing `buf` as the reader gives.
fn default_read_to_end<R: Read + ?Sized>(reader: &mut R, buf: &mut Vec<u8>) -> Result<usize> {
    let start = buf.len();
    loop {
        if buf.len() == buf.capacity() {
            buf.reserve(32);
        }
        let filled = buf.len();
        buf.resize(buf.capacity(), 0);
        let result = reader.read(buf.get_mut(filled..).unwrap_or_default());
        match result {
            Ok(0) => {
                buf.truncate(filled);
                return Ok(filled - start);
            }
            Ok(count) => buf.truncate(filled + count),
            Err(error) if error.kind() == ErrorKind::Interrupted => buf.truncate(filled),
            Err(error) => {
                buf.truncate(filled);
                return Err(error);
            }
        }
    }
}

/// Reads all of `reader` into a new string.
pub fn read_to_string<R: Read>(mut reader: R) -> Result<String> {
    let mut text = String::new();
    let _ = reader.read_to_string(&mut text)?;
    Ok(text)
}

/// A byte sink.
pub trait Write {
    /// Writes some of `buf`, returning how many bytes.
    fn write(&mut self, buf: &[u8]) -> Result<usize>;

    /// Writes from the first non-empty buffer of `bufs`.
    fn write_vectored(&mut self, bufs: &[IoSlice<'_>]) -> Result<usize> {
        let buf = bufs
            .iter()
            .find(|buf| !buf.is_empty())
            .map_or(&[][..], |buf| &**buf);
        self.write(buf)
    }

    /// Sends on whatever is buffered.
    fn flush(&mut self) -> Result<()>;

    /// Writes all of `buf`, or fails with [`ErrorKind::WriteZero`].
    fn write_all(&mut self, mut buf: &[u8]) -> Result<()> {
        while !buf.is_empty() {
            match self.write(buf) {
                Ok(0) => {
                    return Err(Error::message(
                        ErrorKind::WriteZero,
                        "failed to write whole buffer",
                    ));
                }
                Ok(count) => buf = buf.get(count..).unwrap_or_default(),
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    /// Writes formatted text: what `write!` calls.
    fn write_fmt(&mut self, args: fmt::Arguments<'_>) -> Result<()> {
        struct Adapter<'a, W: ?Sized> {
            inner: &'a mut W,
            error: Result<()>,
        }

        impl<W: Write + ?Sized> fmt::Write for Adapter<'_, W> {
            fn write_str(&mut self, text: &str) -> fmt::Result {
                self.inner.write_all(text.as_bytes()).map_err(|error| {
                    self.error = Err(error);
                    fmt::Error
                })
            }
        }

        let mut adapter = Adapter {
            inner: self,
            error: Ok(()),
        };
        match fmt::write(&mut adapter, args) {
            Ok(()) => Ok(()),
            Err(_) => match adapter.error {
                Err(error) => Err(error),
                Ok(()) => Err(Error::message(ErrorKind::Other, "formatter error")),
            },
        }
    }

    /// This writer, borrowed, for an adapter that takes it by value.
    fn by_ref(&mut self) -> &mut Self
    where
        Self: Sized,
    {
        self
    }
}

/// Where a seek counts from.
#[derive(Copy, PartialEq, Eq, Clone, Debug)]
pub enum SeekFrom {
    /// From the start.
    Start(u64),
    /// From the end.
    End(i64),
    /// From where the cursor is.
    Current(i64),
}

/// A cursor that can be moved.
pub trait Seek {
    /// Moves the cursor, returning its new place from the start.
    fn seek(&mut self, pos: SeekFrom) -> Result<u64>;

    /// Moves the cursor to the start.
    fn rewind(&mut self) -> Result<()> {
        let _ = self.seek(SeekFrom::Start(0))?;
        Ok(())
    }

    /// Where the cursor is, from the start.
    fn stream_position(&mut self) -> Result<u64> {
        self.seek(SeekFrom::Current(0))
    }

    /// Moves the cursor by `offset`.
    fn seek_relative(&mut self, offset: i64) -> Result<()> {
        let _ = self.seek(SeekFrom::Current(offset))?;
        Ok(())
    }
}

/// A reader with a buffer of its own.
pub trait BufRead: Read {
    /// The buffered bytes, filling the buffer first if it is empty.
    fn fill_buf(&mut self) -> Result<&[u8]>;

    /// Marks `amount` buffered bytes read.
    fn consume(&mut self, amount: usize);

    /// Reads onto `buf` up to and including `byte`, or to the end.
    fn read_until(&mut self, byte: u8, buf: &mut Vec<u8>) -> Result<usize> {
        let mut read = 0;
        loop {
            let (done, used) = {
                let available = match self.fill_buf() {
                    Ok(available) => available,
                    Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                    Err(error) => return Err(error),
                };
                match available.iter().position(|&b| b == byte) {
                    Some(at) => {
                        buf.extend_from_slice(available.get(..=at).unwrap_or_default());
                        (true, at + 1)
                    }
                    None => {
                        buf.extend_from_slice(available);
                        (available.is_empty(), available.len())
                    }
                }
            };
            self.consume(used);
            read += used;
            if done {
                return Ok(read);
            }
        }
    }

    /// Skips up to and including `byte`, or to the end.
    fn skip_until(&mut self, byte: u8) -> Result<usize> {
        let mut read = 0;
        loop {
            let (done, used) = {
                let available = match self.fill_buf() {
                    Ok(available) => available,
                    Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                    Err(error) => return Err(error),
                };
                match available.iter().position(|&b| b == byte) {
                    Some(at) => (true, at + 1),
                    None => (available.is_empty(), available.len()),
                }
            };
            self.consume(used);
            read += used;
            if done {
                return Ok(read);
            }
        }
    }

    /// Reads a line, newline included, onto `buf`; on bad UTF-8 `buf` is as
    /// it was.
    fn read_line(&mut self, buf: &mut String) -> Result<usize> {
        let mut bytes = Vec::new();
        let count = self.read_until(b'\n', &mut bytes)?;
        let text = String::from_utf8(bytes).map_err(|_| {
            Error::message(ErrorKind::InvalidData, "stream did not contain valid UTF-8")
        })?;
        buf.push_str(&text);
        Ok(count)
    }

    /// The pieces between `byte`s.
    fn split(self, byte: u8) -> Split<Self>
    where
        Self: Sized,
    {
        Split {
            buf: self,
            delim: byte,
        }
    }

    /// The lines, without their newlines (`\n` or `\r\n`).
    fn lines(self) -> Lines<Self>
    where
        Self: Sized,
    {
        Lines { buf: self }
    }
}

/// A buffer to write from, as a slice.
#[derive(Copy, Clone)]
#[repr(transparent)]
pub struct IoSlice<'a>(&'a [u8]);

impl<'a> IoSlice<'a> {
    /// Wraps `buf`.
    #[must_use]
    pub const fn new(buf: &'a [u8]) -> IoSlice<'a> {
        IoSlice(buf)
    }
}

impl Deref for IoSlice<'_> {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        self.0
    }
}

impl fmt::Debug for IoSlice<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.0, f)
    }
}

/// A buffer to read into, as a slice.
#[repr(transparent)]
pub struct IoSliceMut<'a>(&'a mut [u8]);

impl<'a> IoSliceMut<'a> {
    /// Wraps `buf`.
    pub const fn new(buf: &'a mut [u8]) -> IoSliceMut<'a> {
        IoSliceMut(buf)
    }
}

impl Deref for IoSliceMut<'_> {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        self.0
    }
}

impl DerefMut for IoSliceMut<'_> {
    fn deref_mut(&mut self) -> &mut [u8] {
        self.0
    }
}

impl fmt::Debug for IoSliceMut<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&*self.0, f)
    }
}

/// [`Read::bytes`]'s iterator.
#[derive(Debug)]
pub struct Bytes<R> {
    inner: R,
}

impl<R: Read> Iterator for Bytes<R> {
    type Item = Result<u8>;

    fn next(&mut self) -> Option<Result<u8>> {
        let mut byte = 0;
        loop {
            return match self.inner.read(core::slice::from_mut(&mut byte)) {
                Ok(0) => None,
                Ok(_) => Some(Ok(byte)),
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(error) => Some(Err(error)),
            };
        }
    }
}

/// [`Read::chain`]'s reader.
#[derive(Debug)]
pub struct Chain<T, U> {
    first: T,
    second: U,
    done_first: bool,
}

impl<T, U> Chain<T, U> {
    /// The two readers.
    pub fn into_inner(self) -> (T, U) {
        (self.first, self.second)
    }

    /// The two readers, borrowed.
    pub fn get_ref(&self) -> (&T, &U) {
        (&self.first, &self.second)
    }

    /// The two readers, borrowed mutably.
    pub fn get_mut(&mut self) -> (&mut T, &mut U) {
        (&mut self.first, &mut self.second)
    }
}

impl<T: Read, U: Read> Read for Chain<T, U> {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        if !self.done_first {
            match self.first.read(buf)? {
                0 if !buf.is_empty() => self.done_first = true,
                count => return Ok(count),
            }
        }
        self.second.read(buf)
    }
}

impl<T: BufRead, U: BufRead> BufRead for Chain<T, U> {
    fn fill_buf(&mut self) -> Result<&[u8]> {
        if !self.done_first {
            match self.first.fill_buf()? {
                [] => self.done_first = true,
                _ => return self.first.fill_buf(),
            }
        }
        self.second.fill_buf()
    }

    fn consume(&mut self, amount: usize) {
        if self.done_first {
            self.second.consume(amount);
        } else {
            self.first.consume(amount);
        }
    }
}

/// [`Read::take`]'s reader.
#[derive(Debug)]
pub struct Take<T> {
    inner: T,
    limit: u64,
}

impl<T> Take<T> {
    /// How many bytes may still be read.
    pub fn limit(&self) -> u64 {
        self.limit
    }

    /// Sets how many bytes may still be read.
    pub fn set_limit(&mut self, limit: u64) {
        self.limit = limit;
    }

    /// The reader.
    pub fn into_inner(self) -> T {
        self.inner
    }

    /// The reader, borrowed.
    pub fn get_ref(&self) -> &T {
        &self.inner
    }

    /// The reader, borrowed mutably.
    pub fn get_mut(&mut self) -> &mut T {
        &mut self.inner
    }
}

impl<T: Read> Read for Take<T> {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        if self.limit == 0 {
            return Ok(0);
        }
        let most = usize::try_from(self.limit).map_or(buf.len(), |limit| limit.min(buf.len()));
        let count = self.inner.read(buf.get_mut(..most).unwrap_or_default())?;
        self.limit = self.limit.saturating_sub(count as u64);
        Ok(count)
    }
}

impl<T: BufRead> BufRead for Take<T> {
    fn fill_buf(&mut self) -> Result<&[u8]> {
        if self.limit == 0 {
            return Ok(&[]);
        }
        let limit = self.limit;
        let available = self.inner.fill_buf()?;
        let most = usize::try_from(limit).map_or(available.len(), |l| l.min(available.len()));
        Ok(available.get(..most).unwrap_or_default())
    }

    fn consume(&mut self, amount: usize) {
        let amount = usize::try_from(self.limit).map_or(amount, |limit| limit.min(amount));
        self.limit = self.limit.saturating_sub(amount as u64);
        self.inner.consume(amount);
    }
}

/// [`BufRead::split`]'s iterator.
#[derive(Debug)]
pub struct Split<B> {
    buf: B,
    delim: u8,
}

impl<B: BufRead> Iterator for Split<B> {
    type Item = Result<Vec<u8>>;

    fn next(&mut self) -> Option<Result<Vec<u8>>> {
        let mut piece = Vec::new();
        match self.buf.read_until(self.delim, &mut piece) {
            Ok(0) => None,
            Ok(_) => {
                if piece.last() == Some(&self.delim) {
                    let _ = piece.pop();
                }
                Some(Ok(piece))
            }
            Err(error) => Some(Err(error)),
        }
    }
}

/// [`BufRead::lines`]'s iterator.
#[derive(Debug)]
pub struct Lines<B> {
    buf: B,
}

impl<B: BufRead> Iterator for Lines<B> {
    type Item = Result<String>;

    fn next(&mut self) -> Option<Result<String>> {
        let mut line = String::new();
        match self.buf.read_line(&mut line) {
            Ok(0) => None,
            Ok(_) => {
                if line.ends_with('\n') {
                    let _ = line.pop();
                    if line.ends_with('\r') {
                        let _ = line.pop();
                    }
                }
                Some(Ok(line))
            }
            Err(error) => Some(Err(error)),
        }
    }
}

#[cfg(test)]
mod tests;
