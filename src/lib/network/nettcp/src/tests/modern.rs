//! What RFC 1191, RFC 2018 and RFC 7323 add: timestamps, selective recovery,
//! windows past 64 KiB, and paths that carry less than the link.

use alloc::vec::Vec;

use ferrix_netwire::checksum::Pseudo;
use ferrix_netwire::tcp::{Flags, Header, Options, Segment};

use crate::conn::{Config, FALLBACK_SEGMENT, FIRST_WINDOW};
use crate::rtt::MIN_RTO;
use crate::scoreboard::Scoreboard;
use crate::seq::SeqNumber;
use crate::tests::harness::{End, Link};

fn body(len: usize) -> Vec<u8> {
    (0..len).map(|index| (index % 251) as u8).collect()
}

#[test]
fn a_handshake_is_laid_out_as_other_stacks_lay_it_out() {
    let mut link = Link::pair();
    link.client.set_timestamp_offset(0x1122_3344);
    link.settle();
    let (_, answer, _) = link.log[1];
    let pseudo = Pseudo::V4 {
        source: [10, 0, 0, 2],
        destination: [10, 0, 0, 1],
    };
    let mut bytes = [0; 60];
    let written = answer.emit(&[], pseudo, &mut bytes).unwrap();
    // The segment size, SACK, the timestamps with the client's echoed, one
    // no-operation, the window scale: whole words, and no end-of-list.
    assert_eq!(
        bytes[20..written],
        [
            2, 4, 5, 180, 4, 2, 8, 10, 0, 0, 0, 0, 0x11, 0x22, 0x33, 0x44, 1, 3, 3, 7
        ]
    );
    // Forty-five whole segments: a handshake's window is never scaled.
    assert_eq!(answer.window, 65_160);
}

#[test]
fn an_answer_takes_up_only_what_was_offered() {
    let plain = Config {
        selective_ack: false,
        timestamps: false,
        ..Config::default()
    };
    let mut link = Link::new(plain, Config::default());
    link.settle();
    let (_, answer, _) = link.log[1];
    assert!(!answer.options.sack_permitted);
    assert_eq!(answer.options.timestamp, None);
    let sent = body(50_000);
    assert_eq!(link.transfer(End::Server, &sent), sent);
    assert!(
        link.log
            .iter()
            .all(|(_, header, _)| header.options.timestamp.is_none())
    );
}

#[test]
fn every_segment_after_the_handshake_is_stamped() {
    let mut link = Link::pair();
    link.settle();
    let sent = body(30_000);
    assert_eq!(link.transfer(End::Server, &sent), sent);
    assert!(
        link.log
            .iter()
            .all(|(_, header, _)| header.options.timestamp.is_some())
    );
}

#[test]
fn a_segment_from_before_the_numbers_wrapped_is_refused() {
    let mut link = Link::pair();
    link.client.set_timestamp_offset(1_000_000);
    link.settle();
    link.advance(5_000);
    let _ = link.client.write(b"now");
    link.settle();
    assert_eq!(link.drain(End::Server), b"now");
    link.settle();
    let old = |value| Header {
        source_port: 40_000,
        destination_port: 80,
        sequence: link.client.snd_nxt.0,
        acknowledgment: link.client.rcv_nxt.0,
        flags: Flags::ACK,
        window: 500,
        urgent_pointer: 0,
        options: Options {
            timestamp: Some((value, 0)),
            ..Options::default()
        },
    };
    let (stale, fresh) = (old(1_000_000 - 1), old(1_000_000 + 5_001));
    for (header, taken) in [(stale, &b""[..]), (fresh, b"then")] {
        let now = link.now;
        let segment = Segment {
            header,
            payload: b"then",
        };
        let _ = link.end(End::Server).on_segment(now, &segment);
        assert_eq!(link.drain(End::Server), taken);
    }
}

#[test]
fn only_what_is_missing_is_sent_again() {
    let mut link = Link::pair();
    link.settle();
    // Open the congestion window first.
    let first = body(200_000);
    assert_eq!(link.transfer(End::Client, &first), first);
    let from = link.log.len();
    link.lose = alloc::vec![link.sent + 2, link.sent + 9, link.sent + 17];
    let before = link.now;
    let sent = body(60_000);
    assert_eq!(link.client.write(&sent), sent.len());
    link.settle();
    let took = link.now - before;
    assert!(took < MIN_RTO, "a retransmission timer ran: {took} ms");
    assert_eq!(link.drain(End::Server), sent);
    let carried: usize = link.log[from..].iter().map(|(_, _, len)| len).sum();
    let segment = usize::from(link.client.segment_size());
    assert_eq!(carried, sent.len() + 3 * segment);
}

#[test]
fn a_retransmission_is_timed_by_the_echo() {
    let mut link = Link::pair();
    link.settle();
    let _ = link.client.write(b"lost once");
    let mut payload = [0; 2048];
    let _ = link.client.poll_transmit(link.now, &mut payload);
    let due = link.client.retransmit_at.unwrap();
    link.now = due;
    let _ = link.client.on_timer(due);
    let backed_off = link.client.rtt.timeout();
    let again = link.client.poll_transmit(due, &mut payload).unwrap();
    let segment = Segment {
        header: again.header,
        payload: &payload[..again.payload_len],
    };
    let _ = link.end(End::Server).on_segment(due, &segment);
    link.settle();
    // Karn's rule alone would have measured nothing.
    assert!(link.client.rtt.timeout() < backed_off);
    assert_eq!(link.client.rtt.backoff(), 0);
}

#[test]
fn the_window_grows_with_what_the_program_reads() {
    let ample = Config {
        send_capacity: 2 << 20,
        ..Config::default()
    };
    let mut link = Link::new(ample, Config::default());
    link.settle();
    let window = |link: &mut Link| link.end(End::Server).receive_window() as usize;
    assert!(window(&mut link) <= FIRST_WINDOW);
    // A program that reads nothing is not given more to hold.
    let _ = link.client.write(&body(60_000));
    link.settle();
    assert_eq!(link.end(End::Server).rcv_limit, FIRST_WINDOW);
    let _ = link.drain(End::Server);
    // Nor one that reads a little now and then.
    for _ in 0..20 {
        link.advance(50);
        let sent = body(10_000);
        assert_eq!(link.transfer(End::Client, &sent), sent);
    }
    assert!(link.end(End::Server).rcv_limit <= 2 * FIRST_WINDOW);
    for _ in 0..12 {
        link.advance(5);
        let sent = body(link.end(End::Server).rcv_limit);
        assert_eq!(link.transfer(End::Client, &sent), sent);
    }
    assert_eq!(
        link.end(End::Server).rcv_limit,
        Config::default().receive_capacity
    );
}

#[test]
fn a_path_that_says_it_is_narrower_is_sent_less_at_once() {
    let mut link = Link::pair();
    link.settle();
    let sent = body(20_000);
    assert_eq!(link.client.write(&sent), sent.len());
    let mut payload = [0; 2048];
    let refused = link.client.poll_transmit(link.now, &mut payload).unwrap();
    let sequence = SeqNumber(refused.header.sequence);
    // A report about nothing on its way is a guess.
    assert!(!link.client.on_too_big(sequence.advance(100_000), 1_200));
    assert_eq!(link.client.segment_size(), 1_448);
    let before = link.now;
    assert!(link.client.on_too_big(sequence, 1_360));
    assert_eq!(link.client.segment_size(), 1_348);
    // A larger size later is not believed, nor one too small to be true.
    assert!(!link.client.on_too_big(sequence, 1_400));
    link.carries = 1_380;
    link.exchange();
    assert_eq!(link.now, before);
    assert_eq!(link.drain(End::Server), sent);
}

#[test]
fn a_path_that_swallows_full_segments_is_found_out() {
    let mut link = Link::pair();
    link.settle();
    link.carries = 1_240;
    let sent = body(30_000);
    assert_eq!(link.transfer(End::Client, &sent), sent);
    assert_eq!(link.client.path_segment, FALLBACK_SEGMENT);
}

#[test]
fn reports_leave_room_for_themselves() {
    // Both ends send while both have gaps: every segment carries blocks, and
    // the harness refuses one that outgrows the link.
    let mut link = Link::pair();
    link.settle();
    link.lose = (link.sent..link.sent + 120).step_by(3).collect();
    let (up, down) = (body(60_000), body(50_000));
    assert_eq!(link.client.write(&up), up.len());
    assert_eq!(link.end(End::Server).write(&down), down.len());
    let (mut got_up, mut got_down) = (Vec::new(), Vec::new());
    for _ in 0..200 {
        link.settle();
        got_up.extend(link.drain(End::Server));
        got_down.extend(link.drain(End::Client));
    }
    assert_eq!((got_up, got_down), (up, down));
    let both = |(_, header, len): &(bool, Header, usize)| {
        *len > 0 && header.options.sack_blocks > 0 && header.options.timestamp.is_some()
    };
    assert!(link.log.iter().any(both));
}

#[test]
fn a_bad_wire_loses_nothing_whatever_it_drops() {
    let mut state = 1_u64;
    let mut random = |below: u64| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) % below
    };
    let (up, down) = (body(90_000), body(70_000));
    for round in 0..150 {
        let config = Config {
            timestamps: round % 3 != 0,
            selective_ack: round % 4 != 0,
            no_delay: round % 2 == 0,
            ..Config::default()
        };
        let mut link = Link::new(config, Config::default());
        link.settle();
        let odds = 4 + random(30);
        link.lose = (link.sent..link.sent + 3_000)
            .filter(|_| random(odds) == 0)
            .collect();
        assert_eq!(link.client.write(&up[..60_000]), 60_000);
        assert_eq!(link.end(End::Server).write(&down[..60_000]), 60_000);
        let (mut offset_up, mut offset_down) = (60_000, 60_000);
        let (mut got_up, mut got_down) = (Vec::new(), Vec::new());
        for _ in 0..400 {
            link.settle();
            got_up.extend(link.drain(End::Server));
            got_down.extend(link.drain(End::Client));
            offset_up += link.client.write(&up[offset_up..]);
            offset_down += link.end(End::Server).write(&down[offset_down..]);
        }
        assert!(
            got_up == up && got_down == down,
            "round {round}, one in {odds} lost: {} and {} came",
            got_up.len(),
            got_down.len()
        );
    }
}

#[test]
fn the_scoreboard_merges_steps_over_and_forgets() {
    let at = SeqNumber;
    let mut board = Scoreboard::new();
    board.note(at(100), at(200));
    board.note(at(300), at(400));
    board.note(at(200), at(250));
    assert_eq!(board.end_of(at(100)), Some(at(250)));
    assert_eq!(board.end_of(at(250)), None);
    assert_eq!(board.next_after(at(250)), Some(at(300)));
    assert_eq!(board.highest(), Some(at(400)));
    assert_eq!(board.held_before(at(350)), 200);
    board.note(at(90), at(500));
    assert_eq!(board.end_of(at(90)), Some(at(500)));
    board.trim_before(at(450));
    assert_eq!(board.held_before(at(500)), 50);
    board.trim_before(at(500));
    assert!(board.is_empty());
    // More than it has room for: the last ones are forgotten, none is wrong.
    for n in (0..40).rev() {
        board.note(at(n * 10), at(n * 10 + 5));
    }
    assert_eq!(board.end_of(at(0)), Some(at(5)));
    assert_eq!(board.held_before(at(10_000)), 8 * 5);
}
