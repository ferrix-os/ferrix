//! Monotonic time for deadlines. The firmware clock used for HTTP dates
//! cannot establish certificate validity. `SystemTime` exposes no reading.
pub use core::time::Duration;
use core::{
    fmt,
    ops::{Add, Sub},
};

/// A reading of the monotonic clock.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Instant(Duration);

impl Instant {
    /// Read the monotonic clock. On native targets this requires 64-bit
    /// registers. The process stops if the full reading is unavailable.
    #[must_use]
    pub fn now() -> Self {
        Self(Duration::from_nanos(crate::sys::monotonic_nanos()))
    }
    /// Time elapsed since this instant, saturating at zero.
    #[must_use]
    pub fn elapsed(&self) -> Duration {
        Self::now().duration_since(*self)
    }
    /// Time since an earlier instant, saturating at zero.
    #[must_use]
    pub fn duration_since(&self, earlier: Self) -> Duration {
        self.0.saturating_sub(earlier.0)
    }
    /// Time since an earlier instant, saturating at zero.
    #[must_use]
    pub fn saturating_duration_since(&self, earlier: Self) -> Duration {
        self.duration_since(earlier)
    }
    /// None if the argument is later.
    #[must_use]
    pub fn checked_duration_since(&self, earlier: Self) -> Option<Duration> {
        self.0.checked_sub(earlier.0)
    }
    /// Add a duration, returning None on overflow.
    #[must_use]
    pub fn checked_add(&self, d: Duration) -> Option<Self> {
        self.0.checked_add(d).map(Self)
    }
    /// Subtract a duration, returning None on underflow.
    #[must_use]
    pub fn checked_sub(&self, d: Duration) -> Option<Self> {
        self.0.checked_sub(d).map(Self)
    }
}

impl Sub for Instant {
    type Output = Duration;
    fn sub(self, other: Self) -> Duration {
        self.duration_since(other)
    }
}
impl Sub<Duration> for Instant {
    type Output = Self;
    fn sub(self, d: Duration) -> Self {
        Self(self.0 - d)
    }
}
impl Add<Duration> for Instant {
    type Output = Self;
    fn add(self, d: Duration) -> Self {
        Self(self.0 + d)
    }
}

/// A wall time. Native code must supply its own trusted clock for TLS.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SystemTime(Option<Duration>);

/// The start of 1970 UTC.
pub const UNIX_EPOCH: SystemTime = SystemTime::UNIX_EPOCH;

impl SystemTime {
    /// The start of 1970 UTC.
    pub const UNIX_EPOCH: Self = Self(Some(Duration::ZERO));

    /// An unavailable reading. Calling `duration_since` on it always fails.
    #[must_use]
    pub fn now() -> Self {
        Self(None)
    }

    /// Elapsed time, or an error when the reading is unavailable or earlier.
    pub fn duration_since(&self, earlier: Self) -> Result<Duration, SystemTimeError> {
        match (self.0, earlier.0) {
            (Some(now), Some(then)) => now
                .checked_sub(then)
                .ok_or_else(|| SystemTimeError(then.saturating_sub(now))),
            _ => Err(SystemTimeError(Duration::ZERO)),
        }
    }
}

/// The clock was unavailable or went backwards.
#[derive(Clone, Copy, Debug)]
pub struct SystemTimeError(Duration);
impl SystemTimeError {
    /// Magnitude of the negative difference, zero if unavailable.
    #[must_use]
    pub fn duration(&self) -> Duration {
        self.0
    }
}
impl fmt::Display for SystemTimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("wall clock unavailable or went backwards")
    }
}
impl core::error::Error for SystemTimeError {}
