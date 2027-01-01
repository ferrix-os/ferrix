//! What a program waits for, and whether anything can still wake it
//! (`docs/WAIT-CHAIN.md`).
//!
//! A window that does not answer may be working, waiting for a program that
//! works, waiting for one that is stuck, or stuck itself, and only the last
//! two are worth ending -- and then the right one. `/proc` says what each
//! thread is blocked in ([`parse`], [`read`]); from a pipe's other end, a
//! parent's children and a lock's own process follows who could wake it; and
//! what is left when everything that can still go on has been struck out is a
//! deadlock ([`judge`]). [`show`] says it.
//!
//! **It errs one way.** Whatever is not understood or not visible -- a
//! socket, a shared lock, a descriptor table it may not read -- counts as
//! something that may still come, so a program is called stuck only when
//! every way on it knows of is closed. A signal it does not count, and says
//! so: every wait here ends at one. Two rare ways on it does not see:
//! `docs/WAIT-CHAIN.md` §2 names them.

pub mod judge;
pub mod look;
pub mod parse;
pub mod read;
pub mod show;

#[cfg(test)]
mod tests;
