//! How often this host answers what nobody here was waiting for.
//!
//! A segment for no connection is answered with a reset, a datagram for a port
//! nobody has with an unreachable, an echo request with its echo. Whoever asks
//! names who is answered, and may name somebody else: without a limit this
//! host sends a victim whatever a stranger pays for.
//!
//! The limit is one for each host answered, not one for all. One for all is a
//! count a stranger can read, by spending it with packets in another's name and
//! asking once in their own; that told which port a resolver's question was
//! out on (CVE-2020-25705). Hosts share a count only when they hash alike under
//! a key no stranger has, and what an unreachable takes off it is random, as
//! Linux has had it since, so that a shared count says little too.

use crate::addr::{Endpoint, IpAddress, Ipv6};
use crate::secret::Purpose;
use crate::stack::{Millis, Stack};

/// How many counts there are.
const COUNTS: usize = 64;

/// How far ahead of the clock a host's answers may run, which is how many it
/// gets at once: a second's worth.
const AHEAD: Millis = 1_000;

/// What an answer is, which says how many of it a host gets.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Answer {
    /// A reset for a segment of no connection: 200 a second.
    Reset,
    /// An unreachable for a datagram nobody takes: 10 to 30 ms each, 50 a
    /// second as they fall.
    Unreachable,
    /// An echo: 1,000 a second, as fast as a ping counted in milliseconds.
    Echo,
}

impl Stack {
    /// Whether to send `host` the answer now, which is then counted. Without
    /// the memory to count it, it is not sent.
    ///
    /// This host's own addresses are not counted. Whoever sends from one, or
    /// forges it, is answered here and the answer never leaves.
    pub(crate) fn may_answer(&mut self, host: IpAddress, answer: Answer, now: Millis) -> bool {
        if host.is_loopback() || self.interfaces.iter().any(|link| link.owns(host)) {
            return true;
        }
        if self.answered.is_empty() {
            if self.answered.try_reserve_exact(COUNTS).is_err() {
                return false;
            }
            // NOALLOC: the room is made by try_reserve_exact just above.
            self.answered.resize(COUNTS, 0);
        }
        let takes = match answer {
            Answer::Reset => 5,
            Answer::Unreachable => Millis::from(self.random.in_range(10, 30)),
            Answer::Echo => 1,
        };
        let end = Endpoint::new(network_of(host), 0);
        let hash = self.secret.number(Purpose::Answers, end, end, [0; 2]);
        let Some(until) = usize::try_from(hash % COUNTS as u64)
            .ok()
            .and_then(|at| self.answered.get_mut(at))
        else {
            return false;
        };
        let counted = (*until).max(now);
        if counted > now.saturating_add(AHEAD) {
            self.counters.answers_held += 1;
            return false;
        }
        *until = counted.saturating_add(takes);
        true
    }
}

/// Whose answers are counted together: an IPv4 host's, and those of an IPv6
/// network, every address of which one host can have.
fn network_of(host: IpAddress) -> IpAddress {
    match host {
        IpAddress::V4(_) => host,
        IpAddress::V6(address) => {
            let mut octets = address.octets();
            for octet in octets.iter_mut().skip(8) {
                *octet = 0;
            }
            IpAddress::V6(Ipv6::new(octets))
        }
    }
}
