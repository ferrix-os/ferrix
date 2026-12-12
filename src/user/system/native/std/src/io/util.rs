//! [`empty`], [`sink`], [`repeat`] and [`copy`].

use super::{BufRead, ErrorKind, Read, Result, Write};

/// A reader at its end and a writer that takes everything: [`empty`]'s.
#[derive(Clone, Copy, Debug, Default)]
pub struct Empty;

/// A reader at its end, which is also a writer that takes and drops
/// everything.
#[must_use]
pub const fn empty() -> Empty {
    Empty
}

impl Read for Empty {
    fn read(&mut self, _: &mut [u8]) -> Result<usize> {
        Ok(0)
    }
}

impl BufRead for Empty {
    fn fill_buf(&mut self) -> Result<&[u8]> {
        Ok(&[])
    }

    fn consume(&mut self, _: usize) {}
}

impl Write for Empty {
    fn write(&mut self, buf: &[u8]) -> Result<usize> {
        Ok(buf.len())
    }

    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

/// A writer that takes and drops everything: [`sink`]'s.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sink;

/// A writer that takes and drops everything.
#[must_use]
pub const fn sink() -> Sink {
    Sink
}

impl Write for Sink {
    fn write(&mut self, buf: &[u8]) -> Result<usize> {
        Ok(buf.len())
    }

    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

/// A reader that gives one byte for ever: [`repeat`]'s.
#[derive(Clone, Copy, Debug)]
pub struct Repeat {
    byte: u8,
}

/// A reader that gives `byte` for ever.
#[must_use]
pub const fn repeat(byte: u8) -> Repeat {
    Repeat { byte }
}

impl Read for Repeat {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        buf.fill(self.byte);
        Ok(buf.len())
    }
}

/// Copies all of `reader` into `writer`, returning how many bytes.
pub fn copy<R: Read + ?Sized, W: Write + ?Sized>(reader: &mut R, writer: &mut W) -> Result<u64> {
    let mut buf = [0_u8; 1024];
    let mut copied = 0_u64;
    loop {
        let count = match reader.read(&mut buf) {
            Ok(0) => return Ok(copied),
            Ok(count) => count,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        writer.write_all(buf.get(..count).unwrap_or_default())?;
        copied += count as u64;
    }
}
