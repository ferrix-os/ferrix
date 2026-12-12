//! std's own macros: printing, `dbg!`, `panic!` and the program's entry.

/// Prints to standard output, a line of the program's log once a newline
/// ends it.
#[macro_export]
macro_rules! print {
    ($($arg:tt)*) => {
        $crate::io::_print($crate::format_args!($($arg)*))
    };
}

/// Prints to standard output, with a newline: one line of the program's log.
#[macro_export]
macro_rules! println {
    () => {
        $crate::io::_print($crate::format_args!("\n"))
    };
    ($($arg:tt)*) => {
        $crate::io::_print_line($crate::format_args!($($arg)*))
    };
}

/// Prints to standard error, a line of the program's log once a newline
/// ends it.
#[macro_export]
macro_rules! eprint {
    ($($arg:tt)*) => {
        $crate::io::_eprint($crate::format_args!($($arg)*))
    };
}

/// Prints to standard error, with a newline: one line of the program's log.
#[macro_export]
macro_rules! eprintln {
    () => {
        $crate::io::_eprint($crate::format_args!("\n"))
    };
    ($($arg:tt)*) => {
        $crate::io::_eprint_line($crate::format_args!($($arg)*))
    };
}

/// Prints an expression and its value to standard error, and returns it:
/// std's own definition.
#[macro_export]
macro_rules! dbg {
    () => {
        $crate::eprintln!("[{}:{}:{}]", $crate::file!(), $crate::line!(), $crate::column!())
    };
    ($val:expr $(,)?) => {
        match $val {
            tmp => {
                $crate::eprintln!(
                    "[{}:{}:{}] {} = {:#?}",
                    $crate::file!(),
                    $crate::line!(),
                    $crate::column!(),
                    $crate::stringify!($val),
                    &&tmp as &dyn $crate::fmt::Debug,
                );
                tmp
            }
        }
    };
    ($($val:expr),+ $(,)?) => {
        ($($crate::dbg!($val)),+,)
    };
}

/// Names a program's `main`: what `fn main()` is to a program with the
/// compiler's std.
///
/// A program built against this crate is `#![no_main]`, because a bare
/// `fn main()` needs the `start` lang item, which only the compiler's `std`
/// can define. `main` takes nothing and returns anything that is a
/// [`process::Termination`](crate::process::Termination): `()`, an
/// [`ExitCode`](crate::process::ExitCode), or a `Result` of those whose error
/// is `Debug`. Before it runs, the bootstrap channel is kept for
/// `os::ferrix::bootstrap`; after it returns,
/// standard output and error are flushed and the process exits with the
/// status `main`'s value reports.
///
/// ```text
/// #![no_main]
/// std::main!(main);
/// fn main() -> std::io::Result<()> { Ok(()) }
/// ```
#[macro_export]
macro_rules! main {
    ($main:path) => {
        /// The program's start: `main`, run as std runs it.
        fn __ferrix_std_start(bootstrap: $crate::__private::Bootstrap) -> i32 {
            $crate::__private::lang_start(bootstrap, $main)
        }
        $crate::__private::entry!(__ferrix_std_start);
    };
}
