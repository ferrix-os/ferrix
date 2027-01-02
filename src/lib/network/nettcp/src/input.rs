//! What a connection does with a segment that arrived.
//!
//! RFC 9293 section 3.10.7, in its order: the acceptability check, then reset,
//! then a connection request inside an open connection, then the
//! acknowledgment, then the data, then the peer's close. Doing them out of
//! order is how an implementation ends up accepting a reset it should have
//! ignored, which is the classic way to let a stranger close somebody's
//! connection.
//!
//! The window alone keeps no stranger out: one who knows the addresses and the
//! ports needs a few thousand guesses to fall into it. So a reset counts only
//! at the very number expected, and data only with an acknowledgment the peer
//! can have sent (RFC 5961). What fails either is answered with what is
//! expected, which a peer that meant it then uses, and a stranger never sees.

use ferrix_netwire::tcp::{Flags, Header, Segment};

use crate::conn::{Connection, Progress};
use crate::rtt::Millis;
use crate::seq::SeqNumber;
use crate::state::{Failure, State};

/// How often a connection answers a segment that may be a stranger's, Linux's
/// `tcp_invalid_ratelimit`. Counted for each connection apart: one count for
/// all would tell a stranger, who can spend it on a connection of their own,
/// which guesses at another were answered (CVE-2016-5696).
const CHALLENGE_EVERY: Millis = 500;

impl Connection {
    /// Take a segment that belongs to this connection.
    pub fn on_segment(&mut self, now: Millis, segment: &Segment<'_>) -> Progress {
        match self.state {
            State::Closed | State::Listen => Progress::default(),
            State::SynSent => self.in_syn_sent(now, segment),
            _ => self.synchronised(now, segment),
        }
    }

    /// A segment answering this end's connection request.
    fn in_syn_sent(&mut self, now: Millis, segment: &Segment<'_>) -> Progress {
        let header = &segment.header;
        let acknowledges = header.flags.contains(Flags::ACK);
        if acknowledges && !self.acknowledges_our_syn(header) {
            if !header.flags.contains(Flags::RST) {
                self.reset_pending = true;
            }
            return Progress::default();
        }
        if header.flags.contains(Flags::RST) {
            if acknowledges {
                self.fail(Failure::Refused);
                return Progress {
                    closed: true,
                    readable: true,
                    writable: true,
                };
            }
            return Progress::default();
        }
        if !header.flags.contains(Flags::SYN) {
            return Progress::default();
        }
        self.take_peer_syn(header);
        self.stamp_recent = (header.options.timestamp.map_or(0, |(value, _)| value), now);
        if acknowledges {
            self.open(now, SeqNumber(header.acknowledgment))
        } else {
            // A simultaneous open: both ends sent a request and neither has
            // answered. This end answers, and waits for the answer to its own.
            self.state = State::SynReceived;
            self.ack_immediately = true;
            Progress::default()
        }
    }

    /// Whether an acknowledgment names a sequence number this end has sent.
    fn acknowledges_our_syn(&self, header: &Header) -> bool {
        let ack = SeqNumber(header.acknowledgment);
        ack.follows(self.iss) && ack.precedes_or_equals(self.snd_nxt)
    }

    /// Record what the peer's connection request said.
    ///
    /// The window on a `SYN` is never scaled, whatever scale the same segment
    /// asks for: RFC 7323 section 2.2 makes the option take effect only from
    /// the segment after the handshake.
    fn take_peer_syn(&mut self, header: &Header) {
        self.irs = SeqNumber(header.sequence);
        self.rcv_nxt = self.irs.advance(1);
        self.snd_wnd = u32::from(header.window);
        self.snd_wnd_most = self.snd_wnd;
        self.snd_wl1 = SeqNumber(header.sequence);
        self.snd_wl2 = SeqNumber(header.acknowledgment);
        self.adopt_options(
            header.options.mss,
            header.options.window_scale,
            header.options.sack_permitted,
            header.options.timestamp.is_some(),
        );
    }

    /// The handshake finished: the connection is open.
    fn open(&mut self, now: Millis, ack: SeqNumber) -> Progress {
        self.snd_una = ack;
        self.state = State::Established;
        self.ack_immediately = true;
        self.measure_round_trip(now, ack);
        self.retransmit_at = None;
        Progress {
            writable: true,
            ..Progress::default()
        }
    }

    /// A segment for a connection past the request.
    fn synchronised(&mut self, now: Millis, segment: &Segment<'_>) -> Progress {
        if !self.is_acceptable(segment) || self.is_from_before(now, &segment.header) {
            if !segment.header.flags.contains(Flags::RST) {
                self.ack_immediately = true;
            }
            if self.state == State::TimeWait {
                // A `FIN` sent again because this end's answer was lost. The
                // answer goes out again and the wait starts over, which is
                // what the wait is for.
                self.start_linger(now);
            }
            return Progress::default();
        }
        if segment.header.flags.contains(Flags::RST) {
            // RFC 5961 section 3: the window is no proof that the peer sent
            // this, the number expected is. A peer that did reset the
            // connection answers the challenge with a reset at that number.
            if SeqNumber(segment.header.sequence) == self.rcv_nxt {
                return self.take_reset();
            }
            self.challenge(now);
            return Progress::default();
        }
        if segment.header.flags.contains(Flags::SYN) {
            // RFC 5961 section 4: answer with an acknowledgment naming what is
            // really expected rather than resetting, so a forged request
            // cannot tear a connection down.
            self.challenge(now);
            return Progress::default();
        }
        if !segment.header.flags.contains(Flags::ACK) {
            return Progress::default();
        }
        if !self.may_acknowledge(SeqNumber(segment.header.acknowledgment)) {
            // Before its timestamp is kept or its data read: nothing else in
            // it is the peer's either.
            self.challenge(now);
            return Progress::default();
        }
        self.note_stamp(now, &segment.header);
        let mut progress = self.take_ack(now, &segment.header);
        if self.state == State::Closed {
            return progress;
        }
        progress = progress.or(self.take_data(now, segment));
        progress = progress.or(self.take_fin(now, segment));
        progress
    }

    /// Whether the peer can have sent this acknowledgment (RFC 5961 section 5):
    /// of nothing that was never sent, and no older than a segment that was on
    /// its way while a whole window was acknowledged. That leaves a stranger
    /// one guess in thousands, where any number did before.
    ///
    /// The answer to this end's own request is held to more, in
    /// [`Connection::take_ack`].
    fn may_acknowledge(&self, ack: SeqNumber) -> bool {
        if self.state == State::SynReceived {
            return true;
        }
        let oldest = self.snd_una.advance(self.snd_wnd_most.wrapping_neg());
        ack.follows_or_equals(oldest) && ack.precedes_or_equals(self.snd_max)
    }

    /// Say what is really expected to whoever sent a segment that only looks
    /// like the peer's, unless one was answered a moment ago.
    fn challenge(&mut self, now: Millis) {
        let lately = self
            .challenged_at
            .is_some_and(|at| now.saturating_sub(at) < CHALLENGE_EVERY);
        if !lately {
            self.challenged_at = Some(now);
            self.ack_immediately = true;
        }
    }

    /// PAWS (RFC 7323 section 5): whether the segment's timestamp is older than
    /// one already taken, so that its sequence number is from another time
    /// round. After 24 days of silence the clock itself may have wrapped.
    pub(crate) fn is_from_before(&self, now: Millis, header: &Header) -> bool {
        const OUTDATED: Millis = 24 * 24 * 60 * 60 * 1_000;
        let (recent, at) = self.stamp_recent;
        self.stamped
            && !header.flags.contains(Flags::RST)
            && now.saturating_sub(at) < OUTDATED
            && header
                .options
                .timestamp
                .is_some_and(|(value, _)| SeqNumber(value).precedes(SeqNumber(recent)))
    }

    /// Keep the peer's timestamp to echo: that of the segment the next
    /// acknowledgment answers, so that a delayed one is timed whole.
    fn note_stamp(&mut self, now: Millis, header: &Header) {
        if let Some((value, _)) = header.options.timestamp
            && self.stamped
            && SeqNumber(header.sequence).precedes_or_equals(self.last_ack)
        {
            self.stamp_recent = (value, now);
        }
    }

    /// RFC 9293's four-way acceptability test.
    fn is_acceptable(&self, segment: &Segment<'_>) -> bool {
        let sequence = SeqNumber(segment.header.sequence);
        let length = segment.header.sequence_len(segment.payload.len()) as u32;
        let window = self.receive_window();
        let end = self.rcv_nxt.advance(window);
        match (length, window) {
            (0, 0) => sequence == self.rcv_nxt,
            (0, _) => sequence.is_within(self.rcv_nxt, end),
            (_, 0) => false,
            (_, _) => {
                let last = sequence.advance(length - 1);
                sequence.is_within(self.rcv_nxt, end) || last.is_within(self.rcv_nxt, end)
            }
        }
    }

    /// The receive window in bytes, which is what the peer was told, scaled
    /// back up.
    pub(crate) fn receive_window(&self) -> u32 {
        u32::from(self.advertised_window()) << self.rcv_wscale
    }

    /// The peer reset the connection.
    fn take_reset(&mut self) -> Progress {
        let failure = if self.state == State::SynReceived {
            Failure::Refused
        } else {
            Failure::Reset
        };
        self.fail(failure);
        Progress {
            readable: true,
            writable: true,
            closed: true,
        }
    }

    /// The acknowledgment: what it frees, what it says about the window, and
    /// which state it moves the connection to.
    fn take_ack(&mut self, now: Millis, header: &Header) -> Progress {
        let ack = SeqNumber(header.acknowledgment);
        // Any acknowledgment at all is the peer saying it is there. A window
        // probe that is answered with a window of zero is a working connection
        // with a program that has not read yet, and must not be counted
        // towards giving up; only a probe nobody answers is.
        self.probes = 0;
        if self.state == State::SynReceived {
            if !self.acknowledges_our_syn(header) {
                self.reset_pending = true;
                self.fail(Failure::Protocol);
                return Progress {
                    closed: true,
                    ..Progress::default()
                };
            }
            self.state = State::Established;
            self.measure_round_trip(now, ack);
        }
        let news = self.note_reported(header, ack);
        let mut progress = self.advance_una(now, header, ack, news);
        self.update_send_window(header, ack);
        progress = progress.or(self.after_ack(now));
        progress
    }

    /// Take the peer's report of what it has beyond `ack`, less any that names
    /// what was never sent. Answers whether it said anything new.
    fn note_reported(&mut self, header: &Header, ack: SeqNumber) -> bool {
        if !self.sack_permitted {
            return false;
        }
        let before = self.reported.held_before(self.snd_max);
        for block in header.options.sack() {
            let (left, right) = (SeqNumber(block.left), SeqNumber(block.right));
            if left.precedes(right)
                && left.follows(ack.max(self.snd_una))
                && right.precedes_or_equals(self.snd_max)
            {
                self.reported.note(left, right);
            }
        }
        self.reported.held_before(self.snd_max) != before
    }

    /// Move `SND.UNA` forward, or count a duplicate acknowledgment.
    fn advance_una(
        &mut self,
        now: Millis,
        header: &Header,
        ack: SeqNumber,
        news: bool,
    ) -> Progress {
        if !ack.follows(self.snd_una) {
            self.count_duplicate(header, ack, news);
            return Progress::default();
        }
        let previous = self.snd_una;
        let data = self.acknowledged_data(previous, ack);
        self.snd_una = ack;
        if self.snd_nxt.precedes(ack) {
            // A retransmission had rewound past what has arrived after all.
            self.snd_nxt = ack;
        }
        self.reported.trim_before(ack);
        self.repair = self.repair.map(|at| at.max(ack));
        self.send.discard(data as usize);
        self.measure_echo(now, header);
        self.measure_round_trip(now, ack);
        if self.congestion.recovered(ack) {
            self.congestion.leave_recovery();
            self.repair = None;
        }
        self.congestion.on_ack(data);
        self.rtt.clear_backoff();
        // RFC 6298 rule 5.3: an acknowledgment of new data restarts the timer,
        // it does not leave the old deadline standing. Leaving it standing is
        // a timer that expires on every segment of a long transfer, backs off
        // until the retransmission limit, and declares a working connection
        // dead.
        self.retransmit_at = None;
        self.arm_retransmit(now);
        Progress {
            writable: self.state.can_send(),
            ..Progress::default()
        }
    }

    /// How much of what `ack` freed was data from the send queue, rather than
    /// the sequence number a `SYN` or a `FIN` takes.
    fn acknowledged_data(&self, previous: SeqNumber, ack: SeqNumber) -> u32 {
        let total = ack.distance_from(previous);
        let mut control = 0;
        if previous == self.iss {
            control += 1;
        }
        if let Some(fin) = self.fin_seq
            && fin.follows_or_equals(previous)
            && fin.precedes(ack)
        {
            control += 1;
        }
        total.saturating_sub(control)
    }

    /// An acknowledgment that acknowledged nothing new.
    ///
    /// Only a segment with no data, no flags of its own and no window change
    /// counts: RFC 5681 section 2 is precise about it, because a window update
    /// that happens to repeat an acknowledgment is not evidence of loss. One
    /// that reports something new is, whatever its window (RFC 6675).
    fn count_duplicate(&mut self, header: &Header, ack: SeqNumber, news: bool) {
        let window = u32::from(header.window) << self.snd_wscale;
        let bare = ack == self.snd_una
            && (window == self.snd_wnd || news)
            && !header.flags.contains(Flags::SYN)
            && !header.flags.contains(Flags::FIN);
        if !bare || self.snd_nxt == self.snd_una {
            return;
        }
        if self.congestion.on_duplicate_ack(self.reported.is_empty()) {
            let in_flight = self.in_flight();
            let _ = self.congestion.enter_recovery(in_flight, self.snd_max);
            // Fast retransmit: send the segment the peer is missing now rather
            // than when the timer fires. With reports, the gaps they show; with
            // none, everything from there.
            if self.reported.is_empty() {
                self.snd_nxt = self.snd_una;
            } else {
                self.repair = Some(self.snd_una);
                self.timed = None;
            }
        }
    }

    /// RFC 9293's `SND.WL1`/`SND.WL2` test, which keeps an old segment from
    /// shrinking a window a newer one opened.
    fn update_send_window(&mut self, header: &Header, ack: SeqNumber) {
        let sequence = SeqNumber(header.sequence);
        let newer = self.snd_wl1.precedes(sequence)
            || (self.snd_wl1 == sequence && self.snd_wl2.precedes_or_equals(ack));
        if !newer {
            return;
        }
        self.snd_wnd = u32::from(header.window) << self.snd_wscale;
        self.snd_wnd_most = self.snd_wnd_most.max(self.snd_wnd);
        self.snd_wl1 = sequence;
        self.snd_wl2 = ack;
        if self.snd_wnd > 0 {
            self.persist_at = None;
            self.probe_pending = false;
            self.probes = 0;
        }
    }

    /// The state changes an acknowledgment of this end's `FIN` causes.
    fn after_ack(&mut self, now: Millis) -> Progress {
        if !self.fin_acknowledged() {
            return Progress::default();
        }
        match self.state {
            State::FinWait1 => {
                self.state = State::FinWait2;
                self.start_linger(now);
                Progress::default()
            }
            State::Closing => {
                self.enter_time_wait();
                self.start_linger(now);
                Progress {
                    closed: true,
                    ..Progress::default()
                }
            }
            State::LastAck => {
                self.state = State::Closed;
                self.clear_timers();
                Progress {
                    closed: true,
                    readable: true,
                    writable: true,
                }
            }
            _ => Progress::default(),
        }
    }

    /// Whether this end's `FIN` has been acknowledged.
    pub(crate) fn fin_acknowledged(&self) -> bool {
        self.fin_seq.is_some_and(|fin| self.snd_una.follows(fin))
    }

    /// Enter `TIME-WAIT`, where the connection waits out anything still in the
    /// network that carries its numbers.
    pub(crate) fn enter_time_wait(&mut self) {
        self.state = State::TimeWait;
        self.retransmit_at = None;
        self.persist_at = None;
        self.send.clear();
    }

    /// Time by the echo of this end's timestamp, when a retransmission left no
    /// segment to time: the echo names the copy that arrived (RFC 7323
    /// section 4), which an acknowledgment alone does not.
    fn measure_echo(&mut self, now: Millis, header: &Header) {
        if !self.stamped || self.timed.is_some() {
            return;
        }
        if let Some((_, echo)) = header.options.timestamp {
            let took = self.stamp(now).wrapping_sub(echo);
            if i32::try_from(took).is_ok() {
                self.rtt.measure(Millis::from(took));
            }
        }
    }

    /// Time a segment whose acknowledgment has arrived.
    ///
    /// Karn's algorithm: a segment that was retransmitted is not timed, which
    /// [`Connection::arm_retransmit`] enforces by clearing the timing on every
    /// retransmission.
    fn measure_round_trip(&mut self, now: Millis, ack: SeqNumber) {
        let Some((sent_at, covers)) = self.timed else {
            return;
        };
        if !ack.follows_or_equals(covers) {
            return;
        }
        self.timed = None;
        self.rtt.measure(now.saturating_sub(sent_at));
    }
}
