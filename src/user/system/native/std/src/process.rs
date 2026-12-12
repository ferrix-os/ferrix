//! Process termination through the native runtime.
use core::fmt::Debug;

/// A program's exit status.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ExitCode(u8);

impl ExitCode {
    /// A successful exit.
    pub const SUCCESS: Self = Self(0);
    /// A failed exit.
    pub const FAILURE: Self = Self(1);

    pub(crate) fn code(self) -> i32 {
        i32::from(self.0)
    }

    /// Terminate with this status.
    pub fn exit_process(self) -> ! {
        exit(self.code())
    }
}

impl From<u8> for ExitCode {
    fn from(code: u8) -> Self {
        Self(code)
    }
}

/// The result of main.
pub trait Termination {
    /// Convert a result to an exit status.
    fn report(self) -> ExitCode;
}

impl Termination for () {
    fn report(self) -> ExitCode {
        ExitCode::SUCCESS
    }
}

impl Termination for ExitCode {
    fn report(self) -> ExitCode {
        self
    }
}

impl<T: Termination, E: Debug> Termination for Result<T, E> {
    fn report(self) -> ExitCode {
        match self {
            Ok(value) => value.report(),
            Err(error) => {
                crate::eprintln!("Error: {error:?}");
                ExitCode::FAILURE
            }
        }
    }
}

/// Exit after flushing the program's output streams.
pub fn exit(code: i32) -> ! {
    crate::io::flush_all();
    crate::sys::exit(code)
}

/// End the process immediately.
pub fn abort() -> ! {
    crate::sys::exit(101)
}
