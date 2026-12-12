//! Standard output and error, as lines of the program's log; standard input,
//! always at its end.
//!
//! The log takes whole lines (`ferrix_rt::log`), so each stream keeps what
//! was written after its last newline until the next one, a flush, or the
//! end of `main`; a line longer than the log's limit is said in pieces
//! rather than cut. Output and error go to the same log at different levels
//! (`docs/roadmap/native-std.md`: where standard output goes is a decision
//! of its own, and the log is where it starts).

use alloc_crate::string::String;
use alloc_crate::vec::Vec;
use core::fmt;

use super::{BufRead, Read, Result, Write};
use crate::sync::{Mutex, MutexGuard, PoisonError};
use crate::sys::{self, Stream};

/// What a stream holds after its last newline.
#[derive(Debug)]
pub(crate) struct LineBuffer {
    pending: Vec<u8>,
}

impl LineBuffer {
    pub(crate) const fn new() -> LineBuffer {
        LineBuffer {
            pending: Vec::new(),
        }
    }

    /// Takes `bytes`, handing every finished line, without its newline, to
    /// `emit`; a line that reaches `most` bytes is handed on in pieces.
    pub(crate) fn write(&mut self, bytes: &[u8], most: usize, emit: &mut impl FnMut(&str)) {
        for &byte in bytes {
            if byte == b'\n' {
                self.emit(emit);
                continue;
            }
            self.pending.push(byte);
            if self.pending.len() >= most {
                self.emit_piece(emit);
            }
        }
    }

    /// Hands on a full piece of a long line, keeping a character cut at its
    /// end for the next piece.
    fn emit_piece(&mut self, emit: &mut impl FnMut(&str)) {
        let cut = match core::str::from_utf8(&self.pending) {
            Err(error) if error.error_len().is_none() && error.valid_up_to() > 0 => {
                error.valid_up_to()
            }
            _ => self.pending.len(),
        };
        let rest = self.pending.split_off(cut);
        self.emit(emit);
        self.pending = rest;
    }

    /// Hands on what is pending, if anything.
    pub(crate) fn flush(&mut self, emit: &mut impl FnMut(&str)) {
        if !self.pending.is_empty() {
            self.emit(emit);
        }
    }

    fn emit(&mut self, emit: &mut impl FnMut(&str)) {
        emit(&String::from_utf8_lossy(&self.pending));
        self.pending.clear();
    }
}

static STDOUT: Mutex<LineBuffer> = Mutex::new(LineBuffer::new());
static STDERR: Mutex<LineBuffer> = Mutex::new(LineBuffer::new());

fn buffer(stream: Stream) -> &'static Mutex<LineBuffer> {
    match stream {
        Stream::Out => &STDOUT,
        Stream::Err => &STDERR,
    }
}

fn write_to(buffer: &mut LineBuffer, stream: Stream, bytes: &[u8]) {
    buffer.write(bytes, sys::LINE_MAX, &mut |line| {
        sys::write_line(stream, line);
    });
}

fn flush_to(buffer: &mut LineBuffer, stream: Stream) {
    buffer.flush(&mut |line| sys::write_line(stream, line));
}

/// Flushes both streams, if no one holds them: at the end of `main`, and
/// before a panic's line.
pub(crate) fn flush_all() {
    for stream in [Stream::Out, Stream::Err] {
        if let Ok(mut held) = buffer(stream).try_lock() {
            flush_to(&mut held, stream);
        }
    }
}

/// A handle to standard output: [`stdout`]'s.
#[derive(Debug)]
pub struct Stdout {
    _private: (),
}

/// Standard output, held.
#[derive(Debug)]
pub struct StdoutLock<'a> {
    inner: MutexGuard<'a, LineBuffer>,
}

/// A handle to standard error: [`stderr`]'s.
#[derive(Debug)]
pub struct Stderr {
    _private: (),
}

/// Standard error, held.
#[derive(Debug)]
pub struct StderrLock<'a> {
    inner: MutexGuard<'a, LineBuffer>,
}

/// Standard output: lines of the log at info.
#[must_use]
pub fn stdout() -> Stdout {
    Stdout { _private: () }
}

/// Standard error: lines of the log at warning.
#[must_use]
pub fn stderr() -> Stderr {
    Stderr { _private: () }
}

impl Stdout {
    /// Holds standard output until the lock drops.
    pub fn lock(&self) -> StdoutLock<'static> {
        StdoutLock {
            inner: STDOUT.lock().unwrap_or_else(PoisonError::into_inner),
        }
    }
}

impl Stderr {
    /// Holds standard error until the lock drops.
    pub fn lock(&self) -> StderrLock<'static> {
        StderrLock {
            inner: STDERR.lock().unwrap_or_else(PoisonError::into_inner),
        }
    }
}

impl Write for StdoutLock<'_> {
    fn write(&mut self, buf: &[u8]) -> Result<usize> {
        write_to(&mut self.inner, Stream::Out, buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> Result<()> {
        flush_to(&mut self.inner, Stream::Out);
        Ok(())
    }
}

impl Write for StderrLock<'_> {
    fn write(&mut self, buf: &[u8]) -> Result<usize> {
        write_to(&mut self.inner, Stream::Err, buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> Result<()> {
        flush_to(&mut self.inner, Stream::Err);
        Ok(())
    }
}

impl Write for Stdout {
    fn write(&mut self, buf: &[u8]) -> Result<usize> {
        self.lock().write(buf)
    }

    fn flush(&mut self) -> Result<()> {
        self.lock().flush()
    }
}

impl Write for &Stdout {
    fn write(&mut self, buf: &[u8]) -> Result<usize> {
        self.lock().write(buf)
    }

    fn flush(&mut self) -> Result<()> {
        self.lock().flush()
    }
}

impl Write for Stderr {
    fn write(&mut self, buf: &[u8]) -> Result<usize> {
        self.lock().write(buf)
    }

    fn flush(&mut self) -> Result<()> {
        self.lock().flush()
    }
}

impl Write for &Stderr {
    fn write(&mut self, buf: &[u8]) -> Result<usize> {
        self.lock().write(buf)
    }

    fn flush(&mut self) -> Result<()> {
        self.lock().flush()
    }
}

/// A handle to standard input, which a native process does not have: every
/// read is at its end.
#[derive(Debug)]
pub struct Stdin {
    _private: (),
}

/// Standard input, held.
#[derive(Debug)]
pub struct StdinLock<'a> {
    _not_static: core::marker::PhantomData<&'a ()>,
}

/// Standard input: always at its end.
#[must_use]
pub fn stdin() -> Stdin {
    Stdin { _private: () }
}

impl Stdin {
    /// Holds standard input.
    pub fn lock(&self) -> StdinLock<'static> {
        StdinLock {
            _not_static: core::marker::PhantomData,
        }
    }

    /// Reads a line onto `buf`: none, ever.
    pub fn read_line(&self, buf: &mut String) -> Result<usize> {
        self.lock().read_line(buf)
    }

    /// The lines of standard input: none.
    pub fn lines(self) -> super::Lines<StdinLock<'static>> {
        self.lock().lines()
    }
}

impl Read for Stdin {
    fn read(&mut self, _: &mut [u8]) -> Result<usize> {
        Ok(0)
    }
}

impl Read for StdinLock<'_> {
    fn read(&mut self, _: &mut [u8]) -> Result<usize> {
        Ok(0)
    }
}

impl BufRead for StdinLock<'_> {
    fn fill_buf(&mut self) -> Result<&[u8]> {
        Ok(&[])
    }

    fn consume(&mut self, _: usize) {}
}

/// `print!`'s body.
#[doc(hidden)]
pub fn _print(args: fmt::Arguments<'_>) {
    let _ = stdout().lock().write_fmt(args);
}

/// `println!`'s body: the text and its newline under one lock.
#[doc(hidden)]
pub fn _print_line(args: fmt::Arguments<'_>) {
    let mut out = stdout().lock();
    let _ = out.write_fmt(args);
    let _ = out.write(b"\n");
}

/// `eprint!`'s body.
#[doc(hidden)]
pub fn _eprint(args: fmt::Arguments<'_>) {
    let _ = stderr().lock().write_fmt(args);
}

/// `eprintln!`'s body: the text and its newline under one lock.
#[doc(hidden)]
pub fn _eprint_line(args: fmt::Arguments<'_>) {
    let mut out = stderr().lock();
    let _ = out.write_fmt(args);
    let _ = out.write(b"\n");
}
