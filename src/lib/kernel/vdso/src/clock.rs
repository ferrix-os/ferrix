//! The clock's arithmetic, which every kernel does; the image beside it is only
//! for a kernel that maps one.

/// `ticks` of a `hz` counter in nanoseconds: `ticks * 10^9 / hz`, rounded
/// down, exactly, and `u64::MAX` past what 64 bits hold. The kernel's clock
/// (`timer::now_nanos`) is this, the [`crate::MODE_TSC`] functions' answer.
///
/// Common integer periods (including a 100 MHz HPET) need only a
/// saturating multiply. Other rates use the split below.
///
/// # Two narrow divisions, not one wide one
///
/// The kernel reads the clock several times on every switch and every wake,
/// and the product in 128 bits divided by `hz` is a library call of a hundred
/// cycles or so. Split at whole seconds, the same answer takes two 64-bit
/// divisions the processor does itself: the seconds times 10^9, plus the
/// ticks left over, fewer than a second's, times 10^9 over `hz`, which fits
/// 64 bits for any counter below 18 GHz. Exact, so every other reading of
/// the counter agrees with it to the nanosecond. A counter of zero hertz
/// counts nothing and reads zero.
#[must_use]
#[inline]
pub const fn counter_nanos(ticks: u64, hz: u64) -> u64 {
    match hz {
        100_000_000 => ticks.saturating_mul(10),
        10_000_000 => ticks.saturating_mul(100),
        1_000_000_000 => ticks,
        _ => split_nanos(ticks, hz),
    }
}

pub(super) const fn split_nanos(ticks: u64, hz: u64) -> u64 {
    const NANOS: u64 = 1_000_000_000;
    if hz == 0 {
        return 0;
    }
    let seconds = ticks / hz;
    let rest = ticks % hz;
    let Some(within) = rest.checked_mul(NANOS) else {
        // A counter past 18 GHz: the wide way, saturating rather than
        // truncating, as a wrong answer that is obviously wrong beats one
        // that looks plausible.
        let scaled = ticks as u128 * NANOS as u128 / hz as u128;
        return if scaled > u64::MAX as u128 {
            u64::MAX
        } else {
            scaled as u64
        };
    };
    seconds.saturating_mul(NANOS).saturating_add(within / hz)
}

/// The wall clock's offset while nothing has set it (NATIVE-SERVICES.md §8,
/// NS-11a). The kernel keeps the offset and whether it was set as this one
/// word, so a reader never sees one without the other; [`wall_offset`] never
/// answers it.
pub const WALL_UNSET: i64 = i64::MIN;

/// The offset from the counter's nanoseconds, `now`, that makes the wall
/// clock read `target` nanoseconds since the epoch: `target - now`, held to
/// 64 bits and never [`WALL_UNSET`]. Both are unsigned, so the difference
/// is above `-2^64` and below `2^64`; only the ends saturate.
#[must_use]
pub const fn wall_offset(target: u64, now: u64) -> i64 {
    let offset = target as i128 - now as i128;
    if offset > i64::MAX as i128 {
        i64::MAX
    } else if offset <= WALL_UNSET as i128 {
        WALL_UNSET + 1
    } else {
        offset as i64
    }
}

/// The wall clock in whole seconds since the epoch when the counter reads
/// `now` nanoseconds and the offset is `offset`, rounded down; `None` while
/// it is [`WALL_UNSET`] or would read before the epoch, so that a clock
/// nothing set is never taken for 1970.
#[must_use]
pub const fn wall_seconds(offset: i64, now: u64) -> Option<u64> {
    const NANOS: i128 = 1_000_000_000;
    if offset == WALL_UNSET {
        return None;
    }
    let real = now as i128 + offset as i128;
    if real < 0 {
        return None;
    }
    // Below 2^65 nanoseconds, so its seconds fit 64 bits.
    Some((real / NANOS) as u64)
}
