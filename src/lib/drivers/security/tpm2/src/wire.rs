//! TPM 2.0's wire format: big-endian integers and size-prefixed byte strings
//! (`TPM2B_*`), written into a caller's buffer and read back from a response,
//! every length checked before it is used.

use crate::Error;

/// A command being written into a buffer. Each write past the end marks it
/// failed instead of panicking; [`Writer::finish`] then answers
/// [`Error::TooLong`].
#[derive(Debug)]
pub struct Writer<'a> {
    /// Where the command goes.
    buf: &'a mut [u8],
    /// Bytes written so far.
    at: usize,
    /// Whether a write did not fit.
    overflowed: bool,
}

impl<'a> Writer<'a> {
    /// A command's header, its size left to [`Writer::finish`].
    pub fn command(buf: &'a mut [u8], tag: u16, code: u32) -> Self {
        let mut writer = Writer {
            buf,
            at: 0,
            overflowed: false,
        };
        writer.u16(tag);
        writer.u32(0);
        writer.u32(code);
        writer
    }

    /// Append bytes as they are.
    pub fn bytes(&mut self, bytes: &[u8]) {
        let end = self.at.checked_add(bytes.len());
        match end.and_then(|end| self.buf.get_mut(self.at..end)) {
            Some(room) => {
                room.copy_from_slice(bytes);
                self.at += bytes.len();
            }
            None => self.overflowed = true,
        }
    }

    /// Append one byte.
    pub fn u8(&mut self, value: u8) {
        self.bytes(&[value]);
    }

    /// Append a big-endian `u16`.
    pub fn u16(&mut self, value: u16) {
        self.bytes(&value.to_be_bytes());
    }

    /// Append a big-endian `u32`.
    pub fn u32(&mut self, value: u32) {
        self.bytes(&value.to_be_bytes());
    }

    /// Append a `TPM2B`: its length as a `u16`, then the bytes.
    pub fn sized(&mut self, bytes: &[u8]) {
        match u16::try_from(bytes.len()) {
            Ok(length) => {
                self.u16(length);
                self.bytes(bytes);
            }
            Err(_) => self.overflowed = true,
        }
    }

    /// Where the next byte goes, for a size written after its contents.
    #[must_use]
    pub fn mark(&self) -> usize {
        self.at
    }

    /// Write `value` at `at`, over bytes written earlier.
    pub fn patch_u16(&mut self, at: usize, value: u16) {
        match self.buf.get_mut(at..at.saturating_add(2)) {
            Some(place) if at.saturating_add(2) <= self.at => {
                place.copy_from_slice(&value.to_be_bytes());
            }
            _ => self.overflowed = true,
        }
    }

    /// Write `value` at `at`, over bytes written earlier.
    pub fn patch_u32(&mut self, at: usize, value: u32) {
        match self.buf.get_mut(at..at.saturating_add(4)) {
            Some(place) if at.saturating_add(4) <= self.at => {
                place.copy_from_slice(&value.to_be_bytes());
            }
            _ => self.overflowed = true,
        }
    }

    /// The command's length, with its size field written.
    pub fn finish(mut self) -> Result<usize, Error> {
        let size = u32::try_from(self.at).map_err(|_| Error::TooLong)?;
        self.patch_u32(2, size);
        if self.overflowed {
            return Err(Error::TooLong);
        }
        Ok(self.at)
    }
}

/// A response being read. Every read past the end is [`Error::Malformed`].
#[derive(Debug, Clone)]
pub struct Reader<'a> {
    /// What is left.
    rest: &'a [u8],
}

impl<'a> Reader<'a> {
    /// A reader over `bytes`.
    #[must_use]
    pub fn new(bytes: &'a [u8]) -> Self {
        Reader { rest: bytes }
    }

    /// The next `count` bytes.
    pub fn bytes(&mut self, count: usize) -> Result<&'a [u8], Error> {
        let (taken, rest) = self.rest.split_at_checked(count).ok_or(Error::Malformed)?;
        self.rest = rest;
        Ok(taken)
    }

    /// The next byte.
    pub fn u8(&mut self) -> Result<u8, Error> {
        let mut one = [0; 1];
        one.copy_from_slice(self.bytes(1)?);
        Ok(u8::from_be_bytes(one))
    }

    /// The next big-endian `u16`.
    pub fn u16(&mut self) -> Result<u16, Error> {
        let mut two = [0; 2];
        two.copy_from_slice(self.bytes(2)?);
        Ok(u16::from_be_bytes(two))
    }

    /// The next big-endian `u32`.
    pub fn u32(&mut self) -> Result<u32, Error> {
        let mut four = [0; 4];
        four.copy_from_slice(self.bytes(4)?);
        Ok(u32::from_be_bytes(four))
    }

    /// The next `TPM2B`'s contents, refused past `most` bytes.
    pub fn sized(&mut self, most: usize) -> Result<&'a [u8], Error> {
        let length = usize::from(self.u16()?);
        if length > most {
            return Err(Error::Malformed);
        }
        self.bytes(length)
    }

    /// The next `TPM2B` whole, its size field included, refused past `most`
    /// bytes of contents: what a later command takes back as it came.
    pub fn sized_whole(&mut self, most: usize) -> Result<&'a [u8], Error> {
        let whole = self.rest;
        let contents = self.sized(most)?;
        whole.get(..contents.len() + 2).ok_or(Error::Malformed)
    }

    /// The bytes not yet read.
    #[must_use]
    pub fn remaining(&self) -> usize {
        self.rest.len()
    }
}
