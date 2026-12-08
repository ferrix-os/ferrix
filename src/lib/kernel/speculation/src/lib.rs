//! Whether a core's exit barrier covers it against branch target injection
//! (Spectre v2): one decision of three states (`docs/certification/SPECULATION.md`,
//! ledger 10312 J1, J5).
//!
//! Under the `max` profile a restricted exit decides a barrier, and a core that
//! neither issues it nor shows itself unaffected stops the boot by name. What a
//! core is asked, and how, is its architecture's, in the kernel's `arch`; what the
//! answers mean is here, so that it is one function on every architecture and is
//! tested on the host.
//!
//! A pure crate: a function of the words it is handed, with no `unsafe`, no
//! allocation and no dependency.

#![no_std]
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

/// What firmware, or the processor's own enumeration, said about the barrier's
/// workaround on one core.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Workaround {
    /// It is given, and this core needs it: AArch64's `ARCH_WORKAROUND_1` answering 0
    /// about the core; on x86-64, `IBPB` enumerated.
    Required,
    /// This core does not need it: AArch64's `ARCH_WORKAROUND_1` answering 1 about
    /// the core. Firmware's word, carried by an assumption of use (`AoU-49`).
    NotRequired,
    /// Anything else: not implemented, not asked, no firmware to ask, or an answer
    /// with no meaning for this workaround. Unknown is never unaffected.
    Silent,
}

/// What one core and its firmware said that bears on the exit barrier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Said {
    /// The core's own register says branch targets cannot be trained across
    /// contexts: AArch64's `ID_AA64PFR0_EL1.CSV2` nonzero. No list of part numbers
    /// sets this, and x86-64 takes no such word.
    pub own_word: bool,
    /// What was said about the workaround on this core.
    pub workaround: Workaround,
}

/// The state a core is in. Exactly one, and no fourth.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cover {
    /// The core needs the workaround and it is given: the exit's barrier is issued.
    Issues,
    /// Unaffected by the core's own word.
    UnaffectedOwn,
    /// Unaffected by firmware's word about this core (`AoU-49`).
    UnaffectedFirmware,
    /// Neither, or unknown: under `max` this core stops the boot.
    Neither,
}

impl Cover {
    /// Whether a `max` kernel may go on with this core.
    #[must_use]
    pub const fn starts(self) -> bool {
        !matches!(self, Cover::Neither)
    }
}

/// The state of a core that said `said`.
///
/// The core's own word comes first: a core that cannot be trained needs no
/// workaround, whatever firmware offers. Without it, the workaround given is the
/// barrier, firmware's "not required" is firmware's word, and everything else is
/// [`Cover::Neither`].
#[must_use]
pub const fn cover(said: Said) -> Cover {
    if said.own_word {
        return Cover::UnaffectedOwn;
    }
    match said.workaround {
        Workaround::Required => Cover::Issues,
        Workaround::NotRequired => Cover::UnaffectedFirmware,
        Workaround::Silent => Cover::Neither,
    }
}
