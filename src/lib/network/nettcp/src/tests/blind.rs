//! Segments from a stranger who knows the connection is there, its addresses
//! and its ports, and has to guess its numbers (RFC 5961).

use ferrix_netwire::checksum::Pseudo;
use ferrix_netwire::tcp::{Flags, Header, Options};

use crate::state::State;
use crate::tests::harness::{CLIENT, CLIENT_PORT, End, Link, SERVER, SERVER_PORT};

/// An open connection that has carried data both ways.
fn open() -> Link {
    let mut link = Link::pair();
    link.settle();
    assert_eq!(link.transfer(End::Client, b"hello"), b"hello");
    assert_eq!(link.transfer(End::Server, b"well met"), b"well met");
    link
}

/// What a stranger sends in the client's name, without timestamps.
fn forged(sequence: u32, acknowledgment: u32, flags: Flags) -> Header {
    Header {
        source_port: CLIENT_PORT,
        destination_port: SERVER_PORT,
        sequence,
        acknowledgment,
        flags,
        window: 1_000,
        urgent_pointer: 0,
        options: Options::default(),
    }
}

/// Hand the server `header` and `payload`, and answer the acknowledgment it
/// sends at once, if it sends one.
fn arrive(link: &mut Link, header: &Header, payload: &[u8]) -> Option<Header> {
    let pseudo = Pseudo::V4 {
        source: CLIENT,
        destination: SERVER,
    };
    let mut bytes = [0_u8; 256];
    let len = header.emit(payload, pseudo, &mut bytes).unwrap();
    let segment = Header::parse(&bytes[..len], pseudo).unwrap();
    let now = link.now;
    let server = link.end(End::Server);
    let _ = server.on_segment(now, &segment);
    let mut body = [0_u8; 2_048];
    server.poll_transmit(now, &mut body).map(|out| out.header)
}

#[test]
fn a_reset_that_only_falls_in_the_window_closes_nothing() {
    for past in [1, 2, 1_000, 60_000] {
        let mut link = open();
        let expected = link.end(End::Server).rcv_nxt;
        let reset = forged(expected.advance(past).0, 0, Flags::RST);
        let answer = arrive(&mut link, &reset, &[]);
        assert_eq!(link.end(End::Server).state(), State::Established, "{past}");
        // A peer that did reset the connection answers this with the number.
        let answer = answer.expect("the peer is told what is expected");
        assert_eq!(answer.acknowledgment, expected.0);
        assert!(!answer.flags.contains(Flags::RST));
    }
}

#[test]
fn a_reset_at_the_number_expected_closes_the_connection() {
    let mut link = open();
    let expected = link.end(End::Server).rcv_nxt;
    let _ = arrive(&mut link, &forged(expected.0, 0, Flags::RST), &[]);
    assert_eq!(link.end(End::Server).state(), State::Closed);
}

#[test]
fn data_with_an_acknowledgment_the_peer_cannot_have_sent_is_not_read() {
    let mut link = open();
    let server = link.end(End::Server);
    let (expected, sent, window) = (server.rcv_nxt, server.snd_max, server.snd_wnd);
    let before = server.stamp_recent;
    let never_sent = [1, 2, 70_000, 1 << 30, (1 << 31) - 1, 1 << 31];
    let long_gone = [window + 1, window + 70_000, 1 << 30, (1 << 31) - 1];
    let acknowledgments = never_sent
        .map(|past| sent.advance(past))
        .into_iter()
        .chain(long_gone.map(|back| sent.advance(back.wrapping_neg())));
    for acknowledgment in acknowledgments {
        let flags = Flags::ACK.union(Flags::PSH);
        let mut header = forged(expected.0, acknowledgment.0, flags);
        header.options.timestamp = Some((before.0.wrapping_add(1 << 30), 0));
        let _ = arrive(&mut link, &header, b"evil");
        let server = link.end(End::Server);
        assert_eq!(
            server.receive_queued(),
            0,
            "acknowledging {acknowledgment:?}"
        );
        assert_eq!(server.rcv_nxt, expected);
        // Nor its timestamp, by which the peer's own would be from before.
        assert_eq!(server.stamp_recent, before);
    }
    assert_eq!(link.transfer(End::Client, b"still here"), b"still here");
}

#[test]
fn data_that_was_overtaken_by_an_acknowledgment_is_read() {
    let mut link = open();
    let server = link.end(End::Server);
    let (expected, sent) = (server.rcv_nxt, server.snd_una);
    // Sent before the peer had the last eight bytes.
    let header = forged(expected.0, sent.advance(8_u32.wrapping_neg()).0, Flags::ACK);
    let _ = arrive(&mut link, &header, b"late");
    assert_eq!(link.drain(End::Server), b"late");
}

#[test]
fn a_stranger_s_guesses_are_answered_twice_a_second_at_most() {
    let mut link = open();
    let server = link.end(End::Server);
    let (expected, sent) = (server.rcv_nxt, server.snd_max);
    let guesses = [
        forged(expected.advance(9).0, 0, Flags::RST),
        forged(expected.0, 0, Flags::SYN),
        forged(expected.0, sent.advance(9).0, Flags::ACK),
    ];
    let mut answered = 0;
    for turn in 0..3_000 {
        link.now += 1;
        let guess = &guesses[turn % guesses.len()];
        answered += usize::from(arrive(&mut link, guess, &[]).is_some());
    }
    assert_eq!(answered, 6);
    assert_eq!(link.end(End::Server).state(), State::Established);
}
