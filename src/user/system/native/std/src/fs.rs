//! Native services have no ambient file access. Even if a library attempts
//! to read a path or create a key log, it must receive Unsupported.
use crate::{io, path::Path};

/// An ordinary path cannot yield a native file.
#[derive(Debug)]
pub struct File(core::convert::Infallible);

impl File {
    /// Returns Unsupported for every path.
    pub fn open(_path: impl AsRef<Path>) -> io::Result<Self> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

impl io::Read for File {
    fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
        match self.0 {}
    }
}

impl io::Write for File {
    fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
        match self.0 {}
    }

    fn flush(&mut self) -> io::Result<()> {
        match self.0 {}
    }
}

/// Options accepted by libraries even though open always fails.
#[derive(Debug, Default)]
pub struct OpenOptions(());

impl OpenOptions {
    /// New options.
    #[must_use]
    pub const fn new() -> Self {
        Self(())
    }

    /// Setting the append option grants no access.
    pub fn append(&mut self, _append: bool) -> &mut Self {
        self
    }

    /// Setting the create option grants no access.
    pub fn create(&mut self, _create: bool) -> &mut Self {
        self
    }

    /// Returns Unsupported for every path.
    pub fn open(&self, path: impl AsRef<Path>) -> io::Result<File> {
        File::open(path)
    }
}
