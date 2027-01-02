//! What `netd` does at each message of a unit's (`docs/microkernel/NATIVE-SERVICES-NET.md`
//! §2), as a value: which conversation the message belongs to, and what it is answered with.
//!
//! Either side may end at any point and be started again, and what it and the other said is
//! then still queued on the kernel's pair, which outlives both. The rule that makes this
//! come out right is one: **a `netd` that is not the machine's first takes nothing on the
//! pair but `UNIT_HELLO`, and answers each with a new channel.** What no unit says is refused
//! there as anywhere, a declaration above all (NET.4). Its host test, `talk_tests.rs`, ends
//! either side at each message, in every order, and wants both to have the same ring after.
//! That a `Ready` there is passed over is caution alone: what it says is an earlier
//! conversation's, and a start of the unit, which drops its ring, always follows it.

/// Where a unit's message came.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum End {
    /// On the kernel's pair.
    Pair,
    /// On the channel this `netd` gave the unit with its last `AGAIN`.
    Own,
}

/// What came.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Heard {
    /// `UNIT_HELLO`, and whether the memory of the ring the unit had came with it.
    Hello {
        /// Whether it did.
        memory: bool,
    },
    /// `Ready`, with the unit's bell.
    Ready,
    /// Anything else.
    Other,
}

/// What `netd` does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Does {
    /// Drop what the unit had of rings and say `AGAIN` on the pair, with a new channel in
    /// place of any it had.
    CallAgain,
    /// Drop what the unit had of rings and offer one where the message came.
    Offer {
        /// In the memory that came with it, not in fresh memory.
        in_memory: bool,
    },
    /// The ring on offer is in use.
    Use,
    /// Nothing: an earlier conversation's.
    Pass,
    /// Not one of a unit's messages in this conversation: refused, and said.
    Refuse,
}

/// What a `netd` does at `heard` on `end`: `again` if another ran before it, `offered` if a
/// ring is on offer to the unit and not taken.
#[must_use]
pub const fn does(again: bool, offered: bool, end: End, heard: Heard) -> Does {
    match (end, heard) {
        (End::Pair, Heard::Hello { memory: false }) if again => Does::CallAgain,
        (End::Pair, Heard::Ready) if again => Does::Pass,
        // A start of the unit speaks on the pair, and its ring is of fresh memory (NET.8).
        (End::Pair, Heard::Hello { memory: true }) | (_, Heard::Other) => Does::Refuse,
        (_, Heard::Hello { memory }) => Does::Offer { in_memory: memory },
        (_, Heard::Ready) if offered => Does::Use,
        (_, Heard::Ready) => Does::Pass,
    }
}
