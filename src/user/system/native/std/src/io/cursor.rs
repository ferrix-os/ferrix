//! [`Cursor`]: a place in an in-memory buffer.

use alloc_crate::boxed::Box;
use alloc_crate::vec::Vec;

use super::{BufRead, Error, ErrorKind, Read, Result, Seek, SeekFrom, Write};

/// An in-memory buffer and a position in it, which reads and writes move.
#[derive(Debug, Default, Eq, PartialEq, Clone)]
pub struct Cursor<T> {
    inner: T,
    pos: u64,
}

impl<T> Cursor<T> {
    /// A cursor at the start of `inner`.
    pub const fn new(inner: T) -> Cursor<T> {
        Cursor { inner, pos: 0 }
    }

    /// The buffer.
    pub fn into_inner(self) -> T {
        self.inner
    }

    /// The buffer, borrowed.
    pub const fn get_ref(&self) -> &T {
        &self.inner
    }

    /// The buffer, borrowed mutably.
    pub const fn get_mut(&mut self) -> &mut T {
        &mut self.inner
    }

    /// The position.
    pub const fn position(&self) -> u64 {
        self.pos
    }

    /// Moves the position.
    pub const fn set_position(&mut self, pos: u64) {
        self.pos = pos;
    }
}

impl<T: AsRef<[u8]>> Cursor<T> {
    /// What is left after the position.
    fn remaining(&self) -> &[u8] {
        let bytes = self.inner.as_ref();
        let at = usize::try_from(self.pos).map_or(bytes.len(), |pos| pos.min(bytes.len()));
        bytes.get(at..).unwrap_or_default()
    }
}

impl<T: AsRef<[u8]>> Seek for Cursor<T> {
    fn seek(&mut self, style: SeekFrom) -> Result<u64> {
        let (base, offset) = match style {
            SeekFrom::Start(n) => {
                self.pos = n;
                return Ok(n);
            }
            SeekFrom::End(n) => (self.inner.as_ref().len() as u64, n),
            SeekFrom::Current(n) => (self.pos, n),
        };
        match base.checked_add_signed(offset) {
            Some(n) => {
                self.pos = n;
                Ok(self.pos)
            }
            None => Err(Error::message(
                ErrorKind::InvalidInput,
                "invalid seek to a negative or overflowing position",
            )),
        }
    }

    fn stream_position(&mut self) -> Result<u64> {
        Ok(self.pos)
    }
}

impl<T: AsRef<[u8]>> Read for Cursor<T> {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        let count = Read::read(&mut self.remaining(), buf)?;
        self.pos += count as u64;
        Ok(count)
    }

    fn read_exact(&mut self, buf: &mut [u8]) -> Result<()> {
        let result = Read::read_exact(&mut self.remaining(), buf);
        match result {
            Ok(()) => self.pos += buf.len() as u64,
            Err(_) => self.pos = self.inner.as_ref().len() as u64,
        }
        result
    }
}

impl<T: AsRef<[u8]>> BufRead for Cursor<T> {
    fn fill_buf(&mut self) -> Result<&[u8]> {
        Ok(self.remaining())
    }

    fn consume(&mut self, amount: usize) {
        self.pos = self.pos.saturating_add(amount as u64);
    }
}

/// Write into a fixed slice at `pos`: what fits.
fn slice_write(pos: &mut u64, slice: &mut [u8], data: &[u8]) -> usize {
    let at = usize::try_from(*pos).map_or(slice.len(), |pos| pos.min(slice.len()));
    let room = slice.get_mut(at..).unwrap_or_default();
    let count = room.len().min(data.len());
    if let (Some(to), Some(from)) = (room.get_mut(..count), data.get(..count)) {
        to.copy_from_slice(from);
    }
    *pos += count as u64;
    count
}

/// Write into a growing vector at `pos`, filling any gap before it with
/// zeros.
fn vec_write(pos: &mut u64, vec: &mut Vec<u8>, data: &[u8]) -> Result<usize> {
    let at = usize::try_from(*pos).map_err(|_| {
        Error::message(
            ErrorKind::InvalidInput,
            "cursor position exceeds maximum possible vector length",
        )
    })?;
    let end = at
        .checked_add(data.len())
        .filter(|&end| isize::try_from(end).is_ok())
        .ok_or_else(|| Error::message(ErrorKind::InvalidInput, "cursor write too large"))?;
    vec.try_reserve(end.saturating_sub(vec.len()))
        .map_err(|_| Error::message(ErrorKind::OutOfMemory, "cursor allocation failed"))?;
    if vec.len() < at {
        vec.resize(at, 0);
    }
    let overlap = (vec.len() - at).min(data.len());
    let (over, after) = data.split_at(overlap);
    if let Some(to) = vec.get_mut(at..at + overlap) {
        to.copy_from_slice(over);
    }
    vec.extend_from_slice(after);
    *pos += data.len() as u64;
    Ok(data.len())
}

impl Write for Cursor<&mut [u8]> {
    fn write(&mut self, buf: &[u8]) -> Result<usize> {
        Ok(slice_write(&mut self.pos, self.inner, buf))
    }

    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

impl<const N: usize> Write for Cursor<[u8; N]> {
    fn write(&mut self, buf: &[u8]) -> Result<usize> {
        Ok(slice_write(&mut self.pos, &mut self.inner, buf))
    }

    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

impl Write for Cursor<Box<[u8]>> {
    fn write(&mut self, buf: &[u8]) -> Result<usize> {
        Ok(slice_write(&mut self.pos, &mut self.inner, buf))
    }

    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

impl Write for Cursor<&mut Vec<u8>> {
    fn write(&mut self, buf: &[u8]) -> Result<usize> {
        vec_write(&mut self.pos, self.inner, buf)
    }

    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

impl Write for Cursor<Vec<u8>> {
    fn write(&mut self, buf: &[u8]) -> Result<usize> {
        vec_write(&mut self.pos, &mut self.inner, buf)
    }

    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}
