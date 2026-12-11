//! The boot check's reading of a wake run past its window on a processor whose timer is honest
//! (x86-64, `docs/microkernel/K9.md` §4, WN.4; finding F-148): a host stall of the held
//! processor, measured by its own picks, or a run outside the window.
//!
//! A pure function of the numbers it is handed: the held processor's picks from the wake to
//! the task's first stamp, each with the instant the class decided at and the deadline the timer
//! was last asked for, the deadline that fired or the one the stall held back.

/// One pick of the held processor while a WN.4 attempt waits for its stamp.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pick {
    /// The instant the class decided with.
    pub at: u64,
    /// The deadline the timer was last asked for when it decided.
    pub asked: u64,
    /// Whether it picked the woken task.
    pub chose: bool,
}

/// The attempt: its task's window, absolute, and the frame it repeats in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attempt {
    /// The start of the task's window in the frame of the wake.
    pub start: u64,
    /// The window's length.
    pub length: u64,
    /// The major frame.
    pub major: u64,
    /// A pick later than this after the deadline asked is a stall: the boot's own measure (10800
    /// W4, 10878 J3).
    pub stall: u64,
    /// Whether the check runs under a hypervisor (ledger 12023 C1). On bare metal a late first
    /// pick is the machine's own defect (masked interrupts, an SMI), never excused.
    pub guest: bool,
}

/// A stamp at or past the end of its window that no stall explains.
pub const OUTSIDE: &str = "windows: a task woken in partition 0's window ran outside its own";
/// A pick inside one of the task's windows that left it waiting.
pub const NOT_RUN: &str = "windows: a task was runnable in its window and not run";
/// The picks to the stamp not all kept.
pub const UNKEPT: &str =
    "windows: a task woken in partition 0's window ran late and its picks were not all kept";

/// A stamp `ran` at or past its window's end judged by the held processor's `picks`, in order,
/// from the wake to at least the stamp (`kept`: none of them dropped). `Ok` with the windows the
/// task missed when every one of them is a measured stall: no pick inside it, and the first pick
/// after its start asked for no later than that start and made more than [`Attempt::stall`]
/// after it, so the timer's interrupt came past the whole window; and the stamp inside the task's
/// window of a later frame, at or after a pick there that chose it. Anything else is a run outside
/// the window by the check's sentence, and so is every late stamp on bare metal
/// ([`Attempt::guest`] false).
///
/// # Errors
///
/// The check's sentence: [`OUTSIDE`], [`NOT_RUN`] or [`UNKEPT`].
pub fn late_run(
    attempt: Attempt,
    ran: u64,
    picks: &[Pick],
    kept: bool,
) -> Result<u64, &'static str> {
    let Attempt {
        start,
        length,
        major,
        stall,
        guest,
    } = attempt;
    if !guest {
        return Err(OUTSIDE);
    }
    if !kept {
        return Err(UNKEPT);
    }
    if ran < start || major == 0 {
        return Err(OUTSIDE);
    }
    let frames = (ran - start) / major;
    let last = start + frames * major;
    let in_last = ran < last + length;
    if frames == 0 || !in_last {
        return Err(OUTSIDE);
    }
    for frame in 0..frames {
        let open = start + frame * major;
        stalled_across(open, open + length, picks, stall)?;
    }
    let chosen_there = picks
        .iter()
        .any(|pick| pick.chose && (last..=ran).contains(&pick.at));
    if !chosen_there {
        return Err(OUTSIDE);
    }
    Ok(frames)
}

/// One window `open..close` the task missed: no pick inside it, and the first pick after its
/// start asked for no later than that start and made more than `stall` after the ask.
fn stalled_across(open: u64, close: u64, picks: &[Pick], stall: u64) -> Result<(), &'static str> {
    if let Some(pick) = picks.iter().find(|pick| (open..close).contains(&pick.at)) {
        return Err(if pick.chose { OUTSIDE } else { NOT_RUN });
    }
    let Some(first) = picks.iter().find(|pick| pick.at >= open) else {
        return Err(OUTSIDE);
    };
    let armed_for_it = first.asked <= open;
    let measured_late = first.at.saturating_sub(first.asked) > stall;
    if armed_for_it && measured_late {
        Ok(())
    } else {
        Err(OUTSIDE)
    }
}
