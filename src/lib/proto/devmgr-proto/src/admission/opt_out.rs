//! `ferrix.unisolated`, the one rule of admission the kernel applies itself.

/// What the kernel makes of `ferrix.unisolated` on a command line that
/// carries it as a bare word (`bare`) and with a value (`valued`): the
/// opt-out only for the bare word alone. A value, with or without the bare
/// word beside it, is said and gives no opt-out (ledger 3906 (2), 4153 (2)).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptOut {
    /// Not on the command line.
    Absent,
    /// The bare word alone: devmgr may start unisolated devices.
    On,
    /// A value was given: said, and no opt-out.
    Ignored,
}

/// [`OptOut`] for a command line.
#[must_use]
pub const fn opt_out(bare: bool, valued: bool) -> OptOut {
    match (bare, valued) {
        (_, true) => OptOut::Ignored,
        (true, false) => OptOut::On,
        (false, false) => OptOut::Absent,
    }
}
