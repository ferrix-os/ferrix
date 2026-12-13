//! Bounded local INTEREST protocol. A zero lease restores the producer default.
//! The low three bits are syslog priority, the rest absolute monotonic seconds.
//! One word makes publication atomic even on 32-bit machines.

/// Known producers. The server never allocates entries for arbitrary names.
pub const SOURCES: [&str; 4] = ["net", "ahci", "nvme", "usbhid"];
/// Maximum diagnostic interval.
pub const MAX_SECONDS: u32 = 600;
/// A temporary local override or explicit cancellation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Change {
    /// Index into SOURCES.
    pub source: usize,
    /// Most verbose permitted level (4..7).
    pub level: u8,
    /// Zero for reset.
    pub seconds: u32,
}
impl Change {
    /// Shared strict parser for the CLI and the authenticated socket.
    #[must_use]
    pub fn parse(name: &str, level: &str, duration: &str) -> Option<Self> {
        let source = SOURCES.iter().position(|s| *s == name)?;
        let level = match level {
            "warning" => 4,
            "notice" => 5,
            "info" => 6,
            "debug" => 7,
            "reset" if duration == "0s" => {
                return Some(Self {
                    source,
                    level: 5,
                    seconds: 0,
                });
            }
            _ => return None,
        };
        let (digits, factor) = if let Some(s) = duration.strip_suffix('m') {
            (s, 60)
        } else {
            (duration.strip_suffix('s')?, 1)
        };
        if digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let seconds = digits.parse::<u32>().ok()?.checked_mul(factor)?;
        (1..=MAX_SECONDS).contains(&seconds).then_some(Self {
            source,
            level,
            seconds,
        })
    }
    /// Expire on a whole second, rounding down to avoid extending the lease.
    #[must_use]
    pub fn lease(self, now_ns: u64) -> Option<u32> {
        if self.seconds == 0 {
            return Some(0);
        }
        if now_ns == 0 || self.seconds > MAX_SECONDS || !(4..=7).contains(&self.level) {
            return None;
        }
        let end = u32::try_from(now_ns / 1_000_000_000)
            .ok()?
            .checked_add(self.seconds)?;
        Some(end.checked_mul(8)? | u32::from(self.level))
    }
}
/// Reject malformed, expired or implausibly distant deadlines.
#[must_use]
pub fn active(word: u32, now_ns: u64) -> Option<u8> {
    let left = u64::from(word >> 3).checked_sub(now_ns / 1_000_000_000)?;
    let level = (word & 7) as u8;
    (now_ns != 0 && level >= 4 && (1..=u64::from(MAX_SECONDS)).contains(&left)).then_some(level)
}
/// Versioned, fixed-length reply on the authenticated stream.
#[must_use]
pub fn frame(word: u32) -> [u8; 8] {
    let [a, b, c, d] = word.to_le_bytes();
    [b'I', b'N', b'T', 1, a, b, c, d]
}
/// Decode one complete frame.
#[must_use]
pub fn decode(bytes: [u8; 8]) -> Option<u32> {
    match bytes {
        [b'I', b'N', b'T', 1, a, b, c, d] => Some(u32::from_le_bytes([a, b, c, d])),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_lease_and_replay() {
        let c = Change::parse("net", "debug", "10m").unwrap();
        let lease = c.lease(1_500_000_000).unwrap();
        assert_eq!(decode(frame(lease)), Some(lease));
        assert_eq!(active(lease, 1_500_000_000), Some(7));
        assert_eq!(active(lease, 601_000_000_000), None);
        assert_eq!(active(lease, 0), None);
        assert_eq!(active(lease, 1), None);
        assert_eq!(c.lease(u64::MAX), None);
        assert_eq!(c.lease(0), None);
    }
    #[test]
    fn strict_commands_and_floor() {
        for d in [
            "0s",
            "-1s",
            "+1s",
            "01s",
            "11m",
            "601s",
            "4294967295m",
            "1s extra",
            "1",
        ] {
            assert!(Change::parse("net", "debug", d).is_none());
        }
        assert!(Change::parse("*", "info", "1m").is_none());
        assert!(Change::parse("net", "err", "1s").is_none());
        assert_eq!(
            Change::parse("net", "reset", "0s").unwrap().lease(1),
            Some(0)
        );
        for n in 0..4 {
            assert!(active(16 + n, 1_000_000_000).is_none());
        }
        for n in 4..8 {
            assert_eq!(active(16 + n, 1_000_000_000), Some(n as u8));
        }
        let mut bad = frame(16);
        bad[3] = 2;
        assert_eq!(decode(bad), None);
    }
}
