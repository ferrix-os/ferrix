//! Which sockets a call into the stack says moved: every one a waiter would
//! find changed ([`super::harness::watched`] asks that of every frame and tick
//! the other tests drive), and no bystander.

use alloc::vec::Vec;

use crate::addr::Ipv4;
use crate::socket::{Family, Socket, SocketId};
use crate::stack::Stack;
use crate::tests::harness::{Alone, TWO, Wire, at};

/// The sockets that moved since this was last asked, in order; `None` for any.
fn moved(stack: &mut Stack) -> Option<Vec<u32>> {
    let mut ids: Vec<u32> = stack.take_moved().sockets()?.map(|id| id.0).collect();
    ids.sort_unstable();
    Some(ids)
}

/// `count` connections from one host to a listener on the other: the clients,
/// the servers, and the listener.
fn connected(wire: &mut Wire, count: usize) -> (Vec<SocketId>, Vec<SocketId>, SocketId) {
    let listener = wire.two.open_tcp(Family::V4);
    wire.two
        .bind(listener, at(Ipv4::UNSPECIFIED, 80))
        .expect("bound");
    wire.two.listen(listener, 64).expect("listening");
    let mut clients = Vec::new();
    let mut servers = Vec::new();
    for _ in 0..count {
        let client = wire.one.open_tcp(Family::V4);
        wire.one
            .connect(client, at(TWO, 80), wire.now)
            .expect("connecting");
        wire.exchange();
        clients.push(client);
        servers.push(wire.two.accept(listener).expect("accepted"));
    }
    let _ = (wire.one.take_moved(), wire.two.take_moved());
    (clients, servers, listener)
}

/// The next frame `one` has for `two`, handed over.
fn deliver(wire: &mut Wire) {
    let outgoing = wire.one.poll_transmit(wire.now).expect("a frame to send");
    wire.two.receive(2, &outgoing.frame, wire.now);
}

#[test]
fn data_for_one_connection_moves_it_and_no_other() {
    let mut wire = Wire::new();
    let (clients, servers, _) = connected(&mut wire, 3);
    let _ = wire
        .one
        .send(clients[1], b"for the second", None, wire.now)
        .expect("sent");
    assert_eq!(moved(&mut wire.one), Some([clients[1].0].to_vec()));
    deliver(&mut wire);
    assert_eq!(moved(&mut wire.two), Some([servers[1].0].to_vec()));
}

/// An edge-triggered `epoll` hears of each arrival, though the socket could
/// be read before it: readiness alone would not tell.
#[test]
fn more_data_moves_a_connection_that_was_readable_already() {
    let mut wire = Wire::new();
    let (clients, servers, _) = connected(&mut wire, 2);
    for part in [&b"some"[..], b"and more"] {
        let _ = wire
            .one
            .send(clients[0], part, None, wire.now)
            .expect("sent");
        deliver(&mut wire);
        assert!(wire.two.readiness(servers[0]).readable);
        assert_eq!(moved(&mut wire.two), Some([servers[0].0].to_vec()));
        // The acknowledgment, without which the next part is held back.
        wire.settle();
    }
}

/// Every call asks every connection for something to send, and every tick
/// what the clock wants of it. One with nothing to say has not moved.
#[test]
fn asking_idle_connections_moves_none() {
    let mut wire = Wire::new();
    let _ = connected(&mut wire, 4);
    wire.exchange();
    let _ = (wire.one.take_moved(), wire.two.take_moved());
    assert!(wire.one.poll_transmit(wire.now).is_none());
    wire.one.on_timer(wire.now + 1);
    assert!(wire.one.poll_transmit(wire.now + 1).is_none());
    assert_eq!(moved(&mut wire.one), Some(Vec::new()));
}

#[test]
fn a_finished_handshake_moves_the_listener() {
    let mut wire = Wire::new();
    let (_, servers, listener) = connected(&mut wire, 1);
    let client = wire.one.open_tcp(Family::V4);
    wire.one
        .connect(client, at(TWO, 80), wire.now)
        .expect("connecting");
    deliver(&mut wire);
    let answer = wire.two.poll_transmit(wire.now).expect("a SYN-ACK");
    wire.one.receive(2, &answer.frame, wire.now);
    let _ = wire.two.take_moved();
    deliver(&mut wire);
    assert!(wire.two.readiness(listener).readable);
    let named = moved(&mut wire.two).expect("few enough to name");
    assert!(named.contains(&listener.0));
    assert!(!named.contains(&servers[0].0));
}

#[test]
fn a_refusal_moves_the_connection_it_ends() {
    let mut host = Alone::new();
    let client = host.stack.open_tcp(Family::V4);
    host.stack
        .connect(client, at(Ipv4::LOOPBACK, 81), host.now)
        .expect("connecting");
    let _ = host.stack.take_moved();
    // The reset comes back up the loopback while frames are polled for.
    assert!(host.stack.poll_transmit(host.now).is_none());
    assert!(host.stack.readiness(client).error);
    let named = moved(&mut host.stack).expect("few enough to name");
    assert!(named.contains(&client.0));
}

#[test]
fn more_sockets_than_are_named_are_all_said_to_have_moved() {
    let mut host = Alone::new();
    let first = host.stack.open_udp(Family::V4);
    assert_eq!(moved(&mut host.stack), Some([first.0].to_vec()));
    for _ in 0..40 {
        let _ = host.stack.open_udp(Family::V4);
    }
    assert_eq!(moved(&mut host.stack), None);
    assert_eq!(moved(&mut host.stack), Some(Vec::new()));
}

/// What one connection does costs nothing for the others: only it is asked
/// for something to send.
#[test]
fn a_change_to_one_connection_asks_no_other_for_something_to_send() {
    let mut wire = Wire::new();
    let (clients, servers, _) = connected(&mut wire, 9);
    wire.settle();
    assert!(wire.one.poll_transmit(wire.now).is_none());
    assert!(wire.two.poll_transmit(wire.now).is_none());
    let _ = wire
        .one
        .send(clients[4], b"for the fifth", None, wire.now)
        .expect("sent");
    let asked = |stack: &mut Stack| -> Option<Vec<u32>> {
        let unasked = stack.sockets.take_unasked();
        let ids = unasked.sockets()?.map(|id| id.0).collect();
        // Put back, for the poll that follows.
        stack.sockets.ask_all();
        Some(ids)
    };
    assert_eq!(asked(&mut wire.one), Some([clients[4].0].to_vec()));
    deliver(&mut wire);
    assert_eq!(asked(&mut wire.two), Some([servers[4].0].to_vec()));
}

/// The clock asks only the connections a timer of theirs came due for.
#[test]
fn a_tick_asks_only_the_connection_whose_timer_is_due() {
    let mut wire = Wire::new();
    let (clients, _, _) = connected(&mut wire, 5);
    wire.settle();
    assert!(wire.one.poll_transmit(wire.now).is_none());
    let _ = wire
        .one
        .send(clients[2], b"lost", None, wire.now)
        .expect("sent");
    // Sent, and never handed over.
    assert!(wire.one.poll_transmit(wire.now).is_some());
    assert!(wire.one.poll_transmit(wire.now).is_none());
    let Some(Socket::Stream(stream)) = wire.one.socket(clients[2]) else {
        panic!("the connection is there");
    };
    let due = stream.connection.poll_at().expect("a retransmission");
    wire.one.on_timer(due - 1);
    assert!(wire.one.sockets.take_unasked().is_empty());
    wire.one.on_timer(due);
    let unasked = wire.one.sockets.take_unasked();
    let ids: Vec<u32> = unasked.sockets().expect("few").map(|id| id.0).collect();
    assert_eq!(ids, [clients[2].0]);
}

/// Raw sockets are looked for only where there are any, and are found again
/// after others have gone.
#[test]
fn raw_sockets_are_counted_in_and_out() {
    let mut host = Alone::new();
    assert!(!host.stack.sockets.has_raw());
    let first = host.stack.open_raw(Family::V4, 1);
    let second = host.stack.open_raw(Family::V6, 58);
    host.stack.close(first);
    assert!(host.stack.sockets.has_raw());
    host.stack.close(second);
    assert!(!host.stack.sockets.has_raw());
}
