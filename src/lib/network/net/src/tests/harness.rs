//! Two hosts and a length of wire, both under the test's control.
//!
//! Frames go from one stack's egress to the other's input with nothing in
//! between, so a test exercises the real Ethernet and IP encoding -- including
//! the address resolution a first packet needs -- rather than a shortcut. The
//! clock only moves when both hosts are idle and one has a timer armed.

use alloc::vec::Vec;

use crate::addr::{Endpoint, IpAddress, IpCidr, Ipv4, Ipv6};
use crate::iface::{Address, Interface};
use crate::route::{Origin, Route};
use crate::socket::{Socket, SocketId};
use crate::stack::{Config, Millis, Outgoing, Stack};
use crate::tcpin::find_stream;

/// The first host's address.
pub(crate) const ONE: Ipv4 = Ipv4::new([10, 0, 0, 1]);

/// The second host's address.
pub(crate) const TWO: Ipv4 = Ipv4::new([10, 0, 0, 2]);

/// The first host's IPv6 address.
pub(crate) const ONE_V6: Ipv6 = Ipv6::new([0xFD, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);

/// The second host's IPv6 address.
pub(crate) const TWO_V6: Ipv6 = Ipv6::new([0xFD, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2]);

/// How many turns of the loop one settle takes before the test is stuck.
const BUDGET: usize = 20_000;

/// How many times one settle moves the clock.
const TICKS: usize = 200;

/// Which host a test is talking about.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Host {
    /// The host at [`ONE`].
    One,
    /// The host at [`TWO`].
    Two,
}

/// See that the index finds the connection a walk of the table would.
fn found_as_by_walking(stack: &Stack) {
    let streams = stack.sockets.values();
    let streams = streams.filter(|socket| matches!(socket, Socket::Stream(_)));
    assert_eq!(stack.sockets.indexed(), streams.count());
    for (id, socket) in stack.sockets.iter() {
        if let Socket::Stream(stream) = socket {
            let (local, remote) = (stream.local, stream.remote);
            assert_eq!(
                stack.sockets.stream(local, remote),
                find_stream(&stack.sockets, local, remote),
                "looking for {id}"
            );
        }
    }
}

/// The next frame of `stack`. If it has none, no connection has: not even one
/// it did not ask.
fn next_frame(stack: &mut Stack, now: Millis) -> Option<Outgoing> {
    let frame = watched(stack, |stack| stack.poll_transmit(now));
    if frame.is_none() {
        // Asking all also lets go of the finished ones and arms a timer that
        // was not: neither may be left for it to do.
        let state = |stack: &Stack| (stack.sockets.len(), stack.resting.len(), stack.poll_at());
        let before = state(stack);
        stack.sockets.ask_all();
        let missed = stack.poll_transmit(now);
        assert_eq!(state(stack), before, "a connection was left undone");
        assert!(
            missed.is_none(),
            "a connection had {missed:?} and was not asked"
        );
    }
    frame
}

/// Run `body` on `stack`, and see that every socket whose readiness it changed
/// is named as moved: what waits for one is woken by nothing else.
pub(crate) fn watched<T>(stack: &mut Stack, body: impl FnOnce(&mut Stack) -> T) -> T {
    let look = |stack: &Stack| -> Vec<_> {
        stack
            .sockets()
            .map(|(id, _)| id)
            .chain(stack.packets.keys().copied().map(SocketId))
            .map(|id| (id, stack.readiness(id)))
            .collect()
    };
    let _ = stack.take_moved();
    let before = look(stack);
    let answer = body(stack);
    let moved = stack.take_moved();
    found_as_by_walking(stack);
    for (id, was) in before {
        let is = stack.readiness(id);
        let named = moved
            .sockets()
            .is_none_or(|mut sockets| sockets.any(|each| each == id));
        assert!(
            was == is || named,
            "{id:?} went from {was:?} to {is:?} unsaid"
        );
    }
    answer
}

/// Two hosts on one link.
pub(crate) struct Wire {
    /// The host at [`ONE`].
    pub(crate) one: Stack,
    /// The host at [`TWO`].
    pub(crate) two: Stack,
    /// The clock.
    pub(crate) now: Millis,
    /// The interface index the link is on, the same on both.
    link: u32,
    /// How many frames have crossed.
    pub(crate) frames: usize,
    /// The ordinals of the frames to throw away.
    pub(crate) lose: Vec<usize>,
}

impl Wire {
    /// Two hosts, each with an address and a route to the other.
    pub(crate) fn new() -> Wire {
        let mut one = host(ONE, ONE_V6, [0x52, 0x54, 0, 0, 0, 1]);
        let mut two = host(TWO, TWO_V6, [0x52, 0x54, 0, 0, 0, 2]);
        one.seed(0x1234_5678_9ABC_DEF0);
        two.seed(0x0FED_CBA9_8765_4321);
        Wire {
            one,
            two,
            now: 0,
            link: 2,
            frames: 0,
            lose: Vec::new(),
        }
    }

    /// The host named.
    pub(crate) fn host(&mut self, which: Host) -> &mut Stack {
        match which {
            Host::One => &mut self.one,
            Host::Two => &mut self.two,
        }
    }

    /// Carry frames until both hosts are idle, moving the clock when they are
    /// idle and a timer is armed.
    pub(crate) fn settle(&mut self) {
        let mut ticks = 0;
        for _ in 0..BUDGET {
            if self.carry() {
                continue;
            }
            ticks += 1;
            if ticks > TICKS || !self.tick() {
                return;
            }
        }
        panic!("the hosts never settled");
    }

    /// Carry frames without letting the clock move.
    pub(crate) fn exchange(&mut self) {
        for _ in 0..BUDGET {
            if !self.carry() {
                return;
            }
        }
        panic!("the exchange never ended");
    }

    /// Move one frame, in whichever direction has one. Answers whether it
    /// did.
    fn carry(&mut self) -> bool {
        let now = self.now;
        if let Some(outgoing) = next_frame(&mut self.one, now) {
            let ordinal = self.frames;
            self.frames += 1;
            if !self.lose.contains(&ordinal) {
                let link = self.link;
                watched(&mut self.two, |stack| {
                    stack.receive(link, &outgoing.frame, now);
                });
            }
            return true;
        }
        if let Some(outgoing) = next_frame(&mut self.two, now) {
            let ordinal = self.frames;
            self.frames += 1;
            if !self.lose.contains(&ordinal) {
                let link = self.link;
                watched(&mut self.one, |stack| {
                    stack.receive(link, &outgoing.frame, now);
                });
            }
            return true;
        }
        false
    }

    /// Move the clock to the earliest armed timer. Answers whether there was
    /// one.
    fn tick(&mut self) -> bool {
        let next = [self.one.poll_at(), self.two.poll_at()]
            .into_iter()
            .flatten()
            .min();
        let Some(at) = next else {
            return false;
        };
        self.now = at.max(self.now);
        let at = self.now;
        watched(&mut self.one, |stack| stack.on_timer(at));
        watched(&mut self.two, |stack| stack.on_timer(at));
        true
    }

    /// Move the clock by hand.
    pub(crate) fn advance(&mut self, millis: Millis) {
        self.now += millis;
        let at = self.now;
        watched(&mut self.one, |stack| stack.on_timer(at));
        watched(&mut self.two, |stack| stack.on_timer(at));
    }

    /// Read everything a socket has, settling between reads.
    pub(crate) fn drain(&mut self, which: Host, id: SocketId) -> Vec<u8> {
        let mut out = Vec::new();
        let mut chunk = [0_u8; 2048];
        for _ in 0..4_000 {
            let taken = match self.host(which).recv(id, &mut chunk, false) {
                Ok(received) if received.bytes > 0 => received.bytes,
                _ => return out,
            };
            out.extend(chunk.iter().take(taken).copied());
        }
        out
    }
}

/// One host: a loopback, an Ethernet interface with an address of each family,
/// and a default route out of it.
fn host(address: Ipv4, address_v6: Ipv6, mac: [u8; 6]) -> Stack {
    let mut stack = Stack::new(Config::default());
    let index = stack.add_interface(Interface::ethernet(0, b"eth0", mac, 1500));
    stack
        .set_up(index, true)
        .expect("the interface was just added");
    stack
        .add_address(
            index,
            Address {
                cidr: IpCidr::new(IpAddress::V4(address), 24),
                peer: None,
            },
        )
        .expect("an interface takes an address");
    stack
        .add_address(
            index,
            Address {
                cidr: IpCidr::new(IpAddress::V6(address_v6), 64),
                peer: None,
            },
        )
        .expect("an interface takes an address");
    stack.routes_mut().add(Route {
        destination: IpCidr::new(IpAddress::V4(Ipv4::UNSPECIFIED), 0),
        gateway: None,
        interface: index,
        metric: 100,
        origin: Origin::Static,
    });
    stack
}

/// An endpoint from an IPv4 address and a port.
pub(crate) fn at(address: Ipv4, port: u16) -> Endpoint {
    Endpoint::new(IpAddress::V4(address), port)
}

/// An endpoint from an IPv6 address and a port.
pub(crate) fn at_v6(address: Ipv6, port: u16) -> Endpoint {
    Endpoint::new(IpAddress::V6(address), port)
}

/// One host on its own, for the loopback tests.
pub(crate) struct Alone {
    /// The host.
    pub(crate) stack: Stack,
    /// The clock.
    pub(crate) now: Millis,
}

impl Alone {
    /// A host with nothing but its loopback.
    pub(crate) fn new() -> Alone {
        let mut stack = Stack::new(Config::default());
        stack.seed(0xDEAD_BEEF_CAFE_F00D);
        Alone { stack, now: 0 }
    }

    /// Drive the stack until it is idle, moving the clock when it is.
    pub(crate) fn settle(&mut self) {
        let mut ticks = 0;
        for _ in 0..BUDGET {
            let now = self.now;
            if next_frame(&mut self.stack, now).is_some() {
                // A frame for a real interface, which this host has none of.
                continue;
            }
            ticks += 1;
            if ticks > TICKS {
                return;
            }
            let Some(at) = self.stack.poll_at() else {
                return;
            };
            self.now = at.max(self.now);
            let now = self.now;
            watched(&mut self.stack, |stack| stack.on_timer(now));
        }
        panic!("the host never settled");
    }

    /// Read everything a socket has.
    pub(crate) fn drain(&mut self, id: SocketId) -> Vec<u8> {
        let mut out = Vec::new();
        let mut chunk = [0_u8; 2048];
        for _ in 0..4_000 {
            let taken = match self.stack.recv(id, &mut chunk, false) {
                Ok(received) if received.bytes > 0 => received.bytes,
                _ => return out,
            };
            out.extend(chunk.iter().take(taken).copied());
        }
        out
    }
}
