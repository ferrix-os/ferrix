//! [`Error`] and [`ErrorKind`], with std's variants and messages.

use alloc_crate::boxed::Box;
use core::fmt;

/// What an I/O call returns.
pub type Result<T> = core::result::Result<T, Error>;

/// An I/O error: a kind, and perhaps a message or an error of its own.
pub struct Error {
    repr: Repr,
}

enum Repr {
    Os(i32),
    Simple(ErrorKind),
    Message(ErrorKind, &'static str),
    Custom(Box<Custom>),
}

struct Custom {
    kind: ErrorKind,
    error: Box<dyn core::error::Error + Send + Sync>,
}

/// The kinds of I/O error, std's stable variants.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[non_exhaustive]
pub enum ErrorKind {
    /// An entity was not found.
    NotFound,
    /// The operation lacked the permissions to complete.
    PermissionDenied,
    /// The remote server refused the connection.
    ConnectionRefused,
    /// The remote server reset the connection.
    ConnectionReset,
    /// The remote host is not reachable.
    HostUnreachable,
    /// The network is not reachable.
    NetworkUnreachable,
    /// The remote server aborted the connection.
    ConnectionAborted,
    /// The operation needs a connection that is not there.
    NotConnected,
    /// A socket address is in use elsewhere.
    AddrInUse,
    /// A nonexistent interface or a non-local address was asked for.
    AddrNotAvailable,
    /// The system's networking is down.
    NetworkDown,
    /// The other end of a pipe was closed.
    BrokenPipe,
    /// An entity already exists.
    AlreadyExists,
    /// The operation would block, and blocking was not asked for.
    WouldBlock,
    /// A filesystem object is not a directory where one was expected.
    NotADirectory,
    /// A filesystem object is a directory where none was expected.
    IsADirectory,
    /// A directory is not empty.
    DirectoryNotEmpty,
    /// The filesystem or storage is read-only.
    ReadOnlyFilesystem,
    /// A network file handle is stale.
    StaleNetworkFileHandle,
    /// A parameter was incorrect.
    InvalidInput,
    /// Data were not valid for the operation.
    InvalidData,
    /// The operation's time ran out.
    TimedOut,
    /// A write returned `Ok(0)`.
    WriteZero,
    /// The storage is full.
    StorageFull,
    /// The file cannot be sought in.
    NotSeekable,
    /// A quota was exceeded.
    QuotaExceeded,
    /// A file is larger than allowed.
    FileTooLarge,
    /// A resource is busy.
    ResourceBusy,
    /// An executable file is busy.
    ExecutableFileBusy,
    /// A deadlock would have occurred.
    Deadlock,
    /// A cross-device link or rename.
    CrossesDevices,
    /// Too many links.
    TooManyLinks,
    /// A filename was invalid.
    InvalidFilename,
    /// An argument list was too long.
    ArgumentListTooLong,
    /// The operation was interrupted, and may be retried.
    Interrupted,
    /// This platform does not support the operation.
    Unsupported,
    /// An end of file came before what was asked for.
    UnexpectedEof,
    /// An allocation failed.
    OutOfMemory,
    /// The operation is in progress.
    InProgress,
    /// An error of no other kind.
    Other,
}

impl ErrorKind {
    const fn as_str(self) -> &'static str {
        use ErrorKind::*;
        match self {
            NotFound => "entity not found",
            PermissionDenied => "permission denied",
            ConnectionRefused => "connection refused",
            ConnectionReset => "connection reset",
            HostUnreachable => "host unreachable",
            NetworkUnreachable => "network unreachable",
            ConnectionAborted => "connection aborted",
            NotConnected => "not connected",
            AddrInUse => "address in use",
            AddrNotAvailable => "address not available",
            NetworkDown => "network down",
            BrokenPipe => "broken pipe",
            AlreadyExists => "entity already exists",
            WouldBlock => "operation would block",
            NotADirectory => "not a directory",
            IsADirectory => "is a directory",
            DirectoryNotEmpty => "directory not empty",
            ReadOnlyFilesystem => "read-only filesystem or storage medium",
            StaleNetworkFileHandle => "stale network file handle",
            InvalidInput => "invalid input parameter",
            InvalidData => "invalid data",
            TimedOut => "timed out",
            WriteZero => "write zero",
            StorageFull => "no storage space",
            NotSeekable => "seek on unseekable file",
            QuotaExceeded => "quota exceeded",
            FileTooLarge => "file too large",
            ResourceBusy => "resource busy",
            ExecutableFileBusy => "executable file busy",
            Deadlock => "deadlock",
            CrossesDevices => "cross-device link or rename",
            TooManyLinks => "too many links",
            InvalidFilename => "invalid filename",
            ArgumentListTooLong => "argument list too long",
            Interrupted => "operation interrupted",
            Unsupported => "unsupported",
            UnexpectedEof => "unexpected end of file",
            OutOfMemory => "out of memory",
            InProgress => "in progress",
            Other => "other error",
        }
    }
}

impl fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Error {
    /// An error of `kind` carrying `error`, which may be a message.
    pub fn new<E>(kind: ErrorKind, error: E) -> Error
    where
        E: Into<Box<dyn core::error::Error + Send + Sync>>,
    {
        Error {
            repr: Repr::Custom(Box::new(Custom {
                kind,
                error: error.into(),
            })),
        }
    }

    /// An error of kind [`ErrorKind::Other`] carrying `error`.
    pub fn other<E>(error: E) -> Error
    where
        E: Into<Box<dyn core::error::Error + Send + Sync>>,
    {
        Error::new(ErrorKind::Other, error)
    }

    /// An error with a fixed message, made without allocating.
    pub(crate) const fn message(kind: ErrorKind, message: &'static str) -> Error {
        Error {
            repr: Repr::Message(kind, message),
        }
    }

    /// The platform's last error: a native process keeps none, so code 0.
    #[must_use]
    pub fn last_os_error() -> Error {
        Error::from_raw_os_error(0)
    }

    /// An error from a platform code.
    #[must_use]
    pub fn from_raw_os_error(code: i32) -> Error {
        Error {
            repr: Repr::Os(code),
        }
    }

    /// The platform code, for an error made from one.
    #[must_use]
    pub fn raw_os_error(&self) -> Option<i32> {
        match self.repr {
            Repr::Os(code) => Some(code),
            _ => None,
        }
    }

    /// The error this carries, for one made by [`Error::new`].
    #[must_use]
    pub fn get_ref(&self) -> Option<&(dyn core::error::Error + Send + Sync + 'static)> {
        match &self.repr {
            Repr::Custom(custom) => Some(&*custom.error),
            _ => None,
        }
    }

    /// The error this carries, mutably.
    pub fn get_mut(&mut self) -> Option<&mut (dyn core::error::Error + Send + Sync + 'static)> {
        match &mut self.repr {
            Repr::Custom(custom) => Some(&mut *custom.error),
            _ => None,
        }
    }

    /// The error this carries, unwrapped.
    #[must_use]
    pub fn into_inner(self) -> Option<Box<dyn core::error::Error + Send + Sync>> {
        match self.repr {
            Repr::Custom(custom) => Some(custom.error),
            _ => None,
        }
    }

    /// The error this carries as an `E`, or this error back.
    pub fn downcast<E>(self) -> core::result::Result<E, Error>
    where
        E: core::error::Error + Send + Sync + 'static,
    {
        match self.repr {
            Repr::Custom(custom) if custom.error.is::<E>() => {
                let Custom { kind, error } = *custom;
                error
                    .downcast::<E>()
                    .map(|error| *error)
                    .map_err(|error| Error {
                        repr: Repr::Custom(Box::new(Custom { kind, error })),
                    })
            }
            repr => Err(Error { repr }),
        }
    }

    /// The error's kind.
    #[must_use]
    pub fn kind(&self) -> ErrorKind {
        match &self.repr {
            Repr::Os(_) => ErrorKind::Other,
            Repr::Simple(kind) | Repr::Message(kind, _) => *kind,
            Repr::Custom(custom) => custom.kind,
        }
    }
}

impl From<ErrorKind> for Error {
    fn from(kind: ErrorKind) -> Error {
        Error {
            repr: Repr::Simple(kind),
        }
    }
}

impl From<alloc_crate::ffi::NulError> for Error {
    fn from(_: alloc_crate::ffi::NulError) -> Error {
        Error::message(ErrorKind::InvalidInput, "data provided contains a nul byte")
    }
}

impl From<alloc_crate::collections::TryReserveError> for Error {
    fn from(_: alloc_crate::collections::TryReserveError) -> Error {
        Error::from(ErrorKind::OutOfMemory)
    }
}

impl fmt::Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.repr {
            Repr::Os(code) => f
                .debug_struct("Os")
                .field("code", code)
                .field("kind", &ErrorKind::Other)
                .finish(),
            Repr::Simple(kind) => f.debug_tuple("Kind").field(kind).finish(),
            Repr::Message(kind, message) => f
                .debug_struct("Error")
                .field("kind", kind)
                .field("message", message)
                .finish(),
            Repr::Custom(custom) => f
                .debug_struct("Custom")
                .field("kind", &custom.kind)
                .field("error", &custom.error)
                .finish(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.repr {
            Repr::Os(code) => write!(f, "os error {code}"),
            Repr::Simple(kind) => f.write_str(kind.as_str()),
            Repr::Message(_, message) => f.write_str(message),
            Repr::Custom(custom) => fmt::Display::fmt(&custom.error, f),
        }
    }
}

impl core::error::Error for Error {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match &self.repr {
            Repr::Custom(custom) => custom.error.source(),
            _ => None,
        }
    }
}
