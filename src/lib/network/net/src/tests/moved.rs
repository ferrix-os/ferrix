//! Which sockets a call into the stack says moved: every one a waiter would
//! find changed ([`super::harness::watched`] asks that of every frame and tick
//! the other tests drive), and no bystander.

use alloc::vec::Vec;

use crate::addr::Ipv4;
use crate::socket::{Family, SocketId};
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
