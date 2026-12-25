//! SYN cookies: answering connection requests when there is no room to keep
//! them (Bernstein, 1996; RFC 4987 section 3.6).
//!
//! A request costs its sender nothing, and a table of the ones not completed
//! yet is soon full of requests nobody means to complete. From then on the
//! answer's sequence number *is* the table: it says when it was made and what
//! segment size was asked for, and carries a proof only this host can make for
//! these two ends. Whoever acknowledges it has received it, so has an address,
//! and only then is a connection made.
//!
//! A sequence number has no room for the other options. A peer that uses
//! timestamps carries them back in the lowest bits of the one it echoes, which
//! is where Linux puts them too; one that does not gets a connection without.

use ferrix_nettcp::{Connection, Request, SeqNumber};
use ferrix_netwire::tcp::{Flags, Header, Segment};

use crate::addr::Endpoint;
use crate::secret::Purpose;
use crate::stack::{Millis, Stack};

/// How long a cookie's clock stands still. One is good for this long after
/// that moment ends, so between one and two of these.
const TICK: Millis = 64_000;

/// The segment sizes a cookie's three bits can say.
const SIZES: [u16; 8] = [536, 1_024, 1_220, 1_340, 1_400, 1_440, 1_452, 1_460];

/// The bits of a timestamp that carry options: whether SACK is permitted, and
/// the window scale, of which [`NO_SCALE`] is none.
const STAMP_BITS: u32 = 5;
const NO_SCALE: u32 = 15;

impl Stack {
    /// The cookie for a request that began at `sequence`, in the clock's tick
    /// `tick`, for the segment size at `size` in [`SIZES`].
    fn cookie(
        &self,
        local: Endpoint,
        remote: Endpoint,
        sequence: u32,
        tick: u32,
        size: u32,
    ) -> SeqNumber {
        let proof = self.secret.number(
            Purpose::CookieProof,
            local,
            remote,
            [sequence, (tick << 3) | size],
        ) as u32;
        let plain = (tick << 27) | (size << 24) | (proof & 0x00FF_FFFF);
        SeqNumber(plain.wrapping_add(self.cookie_mask(local, remote)))
    }

    fn cookie_mask(&self, local: Endpoint, remote: Endpoint) -> u32 {
        self.secret
            .number(Purpose::CookieMask, local, remote, [0; 2]) as u32
    }

    /// The answer to `request` that keeps nothing here.
    pub(crate) fn cookie_answer(
        &mut self,
        local: Endpoint,
        remote: Endpoint,
        request: Request,
        now: Millis,
    ) -> Option<Header> {
        let mss = request.mss.unwrap_or(0);
        let size = SIZES.iter().rposition(|size| *size <= mss).unwrap_or(0);
        let iss = self.cookie(
            local,
            remote,
            request.sequence.0,
            (now / TICK) as u32,
            size as u32,
        );
        let mut request = Request {
            mss: SIZES.get(size).copied(),
            ..request
        };
        if request.timestamp.is_none() {
            request.window_scale = None;
            request.selective_ack = false;
        }
        // Made only to write the header, and gone with it: its queues are empty.
        let mut answer = Connection::accept(
            self.tcp_config(remote.address),
            local.port,
            remote.port,
            iss,
            &request,
        );
        answer.set_timestamp_offset(self.stamp_offset(local, remote));
        let mut header = answer.poll_transmit(now, &mut [])?.header;
        if let Some((value, echo)) = header.options.timestamp {
            let scale = request.window_scale.map_or(NO_SCALE, |scale| {
                u32::from(scale.min(ferrix_nettcp::conn::MAX_WINDOW_SCALE))
            });
            let carried = (u32::from(request.selective_ack) << 4) | scale;
            let whole = 1 << STAMP_BITS;
            let mut stamp = (value & !(whole - 1)) | carried;
            // Never ahead of the clock: the next one must not be behind it.
            if SeqNumber(stamp).follows(SeqNumber(value)) {
                stamp = stamp.wrapping_sub(whole);
            }
            header.options.timestamp = Some((stamp, echo));
        }
        self.cookies_at = Some(now);
        self.counters.cookies_sent += 1;
        Some(header)
    }

    /// The connection `segment` completes, if it acknowledges a cookie of this
    /// host's that is still good.
    ///
    /// Looked at only while cookies are about: at any other time a guess has
    /// nothing to hit.
    pub(crate) fn redeem_cookie(
        &mut self,
        local: Endpoint,
        remote: Endpoint,
        segment: &Segment<'_>,
        now: Millis,
    ) -> Option<Connection> {
        let header = &segment.header;
        let recent = self
            .cookies_at
            .is_some_and(|at| now.saturating_sub(at) < 2 * TICK);
        if !recent
            || !header.flags.contains(Flags::ACK)
            || header.flags.contains(Flags::SYN)
            || header.flags.contains(Flags::RST)
        {
            return None;
        }
        let iss = SeqNumber(header.acknowledgment.wrapping_sub(1));
        let sequence = header.sequence.wrapping_sub(1);
        let plain = iss.0.wrapping_sub(self.cookie_mask(local, remote));
        let size = (plain >> 24) & 7;
        let tick = (now / TICK) as u32;
        // Of this tick or of the one before, whichever the top bits name.
        let made = tick.wrapping_sub(tick.wrapping_sub(plain >> 27) & 31);
        if tick.wrapping_sub(made) > 1 || self.cookie(local, remote, sequence, made, size) != iss {
            self.counters.cookies_refused += 1;
            return None;
        }
        let carried = header
            .options
            .timestamp
            .map(|(_, echo)| echo & ((1 << STAMP_BITS) - 1));
        let scale = carried.map_or(NO_SCALE, |carried| carried & NO_SCALE);
        let request = Request {
            sequence: SeqNumber(sequence),
            window: header.window,
            mss: SIZES.get(size as usize).copied(),
            window_scale: (scale != NO_SCALE).then_some(scale as u8),
            selective_ack: carried.is_some_and(|carried| carried >> 4 == 1),
            timestamp: header.options.timestamp.map(|(value, _)| value),
        };
        let mut connection = Connection::resume(
            self.tcp_config(remote.address),
            local.port,
            remote.port,
            iss,
            &request,
        );
        connection.set_timestamp_offset(self.stamp_offset(local, remote));
        self.counters.cookies_taken += 1;
        Some(connection)
    }
}
