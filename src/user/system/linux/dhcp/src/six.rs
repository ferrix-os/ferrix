//! `dhcpc -6`: the machine's IPv6 address and default route, the way a managed network
//! gives them (RFC 4861, RFC 8415).
//!
//! It asks for a Router Advertisement, takes the router it comes from for the default
//! route, and, where the router says that addresses come from DHCPv6, asks for one: SOLICIT
//! with Rapid Commit, and REQUEST if the server only advertises. It renews at T1, asks any
//! server at T2, and gives the address up when its time is over; the route goes with the
//! router's own lifetime, which it asks for again at half of it.
//!
//! It does not form an address itself (stateless autoconfiguration), so on a network whose
//! router says nothing of DHCPv6 the interface has only its link-local address and the
//! route; nor does it look whether somebody has the address already, which its server
//! answers for.
//!
//! [`Client`] is driven by a clock the caller passes in and speaks in whole IPv6 packets:
//! an `AF_PACKET` socket carries them, as `dhcpc`'s does, before there is an address.

use std::net::Ipv6Addr;
use std::time::Duration;

use ferrix_netwire::checksum::Pseudo;
use ferrix_netwire::{icmpv6, ipv6, udp};

/// All of the link's routers, and its DHCPv6 servers and relays.
const ROUTERS: Ipv6Addr = Ipv6Addr::new(0xFF02, 0, 0, 0, 0, 0, 0, 2);
const SERVERS: Ipv6Addr = Ipv6Addr::new(0xFF02, 0, 0, 0, 0, 0, 1, 2);
/// The port a server answers to.
pub const CLIENT_PORT: u16 = 546;
const SERVER_PORT: u16 = 547;

/// A lifetime that does not end.
const FOR_EVER: u32 = u32::MAX;
/// How long to wait for the first answer, and at most, to each kind of question.
const ROUTER_WAIT: (Duration, Duration) = (Duration::from_secs(2), Duration::from_secs(600));
const SOLICIT_WAIT: (Duration, Duration) = (Duration::from_secs(1), Duration::from_secs(120));
const REQUEST_WAIT: (Duration, Duration) = (Duration::from_secs(1), Duration::from_secs(30));
const RENEW_WAIT: (Duration, Duration) = (Duration::from_secs(10), Duration::from_secs(600));
/// REQUESTs to a server that does not answer before looking for another.
const MOST_REQUESTS: u32 = 10;
/// The most options read in one message.
const MOST_OPTIONS: usize = 64;

/// The message types.
mod kind {
    pub(super) const SOLICIT: u8 = 1;
    pub(super) const ADVERTISE: u8 = 2;
    pub(super) const REQUEST: u8 = 3;
    pub(super) const RENEW: u8 = 5;
    pub(super) const REBIND: u8 = 6;
    pub(super) const REPLY: u8 = 7;
}

/// The options.
mod option {
    pub(super) const CLIENT: u16 = 1;
    pub(super) const SERVER: u16 = 2;
    pub(super) const IA_NA: u16 = 3;
    pub(super) const IA_ADDRESS: u16 = 5;
    pub(super) const ELAPSED: u16 = 8;
    pub(super) const STATUS: u16 = 13;
    pub(super) const RAPID_COMMIT: u16 = 14;
}

/// What the program is to do.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Action {
    /// Send this packet to this hardware address.
    Send {
        /// The multicast group's hardware address.
        to: [u8; 6],
        /// The packet, from its IPv6 header on.
        packet: Vec<u8>,
        /// What it is, for the log.
        what: &'static str,
    },
    /// The interface has this address from now on.
    Address(Lease),
    /// It has this one no longer.
    AddressGone(Ipv6Addr),
    /// The default route goes through this router from now on.
    Router(Ipv6Addr),
    /// It goes through this one no longer.
    RouterGone(Ipv6Addr),
}

/// An address given, and for how long, in seconds from when it was.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Lease {
    /// The address.
    pub address: Ipv6Addr,
    /// When to renew it.
    pub renew: u32,
    /// When to ask any server.
    pub rebind: u32,
    /// When it ends; `u32::MAX` is never.
    pub valid: u32,
}

/// What is being asked for.
#[derive(Clone, PartialEq, Eq, Debug)]
enum Asking {
    /// Nothing: there is no managed router, or the address is held.
    Nothing,
    Solicit,
    Request {
        server: Vec<u8>,
    },
    Renew,
    Rebind,
}

/// A question on its way: when it goes again, and the wait after that.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Turn {
    due: Duration,
    wait: Duration,
    most: Duration,
    tries: u32,
}

impl Turn {
    const fn now(at: Duration, (first, most): (Duration, Duration)) -> Turn {
        Turn {
            due: at,
            wait: first,
            most,
            tries: 0,
        }
    }

    /// Sent at `at`: the next one after the wait, and a longer wait after it.
    fn sent(&mut self, at: Duration) {
        self.due = at.saturating_add(self.wait);
        self.wait = self.wait.saturating_mul(2).min(self.most);
        self.tries = self.tries.saturating_add(1);
    }
}

/// An address held.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Bound {
    lease: Lease,
    since: Duration,
    server: Vec<u8>,
}

/// The client.
#[derive(Debug)]
pub struct Client {
    mac: [u8; 6],
    /// The interface's own address, which every question goes from.
    link: Ipv6Addr,
    random: u32,
    /// The router, and when it ends; and when to ask for its advertisement.
    router: Option<(Ipv6Addr, Duration)>,
    router_turn: Turn,
    asking: Asking,
    /// The question's transaction id, and when it was first asked.
    id: [u8; 3],
    began: Duration,
    turn: Turn,
    bound: Option<Bound>,
}

impl Client {
    /// A client for the interface whose hardware address is `mac`; `seed` varies its
    /// transaction ids.
    #[must_use]
    pub fn new(mac: [u8; 6], seed: u32) -> Client {
        let never = Turn::now(Duration::MAX, SOLICIT_WAIT);
        Client {
            mac,
            link: link_local(mac),
            random: seed | 1,
            router: None,
            router_turn: Turn::now(Duration::ZERO, ROUTER_WAIT),
            asking: Asking::Nothing,
            id: [0; 3],
            began: Duration::ZERO,
            turn: never,
            bound: None,
        }
    }

    /// The interface's link-local address, which it is to have first.
    #[must_use]
    pub const fn link_local(&self) -> Ipv6Addr {
        self.link
    }

    /// When [`Client::tick`] next has something to do.
    #[must_use]
    pub fn wake(&self) -> Duration {
        let mut wake = self.router_turn.due;
        if let Some((_, ends)) = self.router {
            wake = wake.min(ends);
        }
        if self.asking != Asking::Nothing {
            wake = wake.min(self.turn.due);
        }
        if let Some(bound) = &self.bound {
            let next = match self.asking {
                Asking::Renew => bound.lease.rebind,
                Asking::Rebind => bound.lease.valid,
                _ => bound.lease.renew,
            };
            wake = wake.min(after(bound.since, next));
        }
        wake
    }

    /// Let the time reach `now`.
    pub fn tick(&mut self, now: Duration) -> Vec<Action> {
        let mut actions = Vec::new();
        if let Some((router, _)) = self.router.take_if(|(_, ends)| now >= *ends) {
            actions.push(Action::RouterGone(router));
        }
        if now >= self.router_turn.due {
            self.router_turn.sent(now);
            actions.extend(self.solicitation());
        }
        if let Some(bound) = &self.bound {
            let past = |seconds| now >= after(bound.since, seconds);
            if past(bound.lease.valid) {
                actions.push(Action::AddressGone(bound.lease.address));
                self.bound = None;
                self.ask(Asking::Solicit, now, SOLICIT_WAIT);
            } else if past(bound.lease.rebind) && self.asking != Asking::Rebind {
                self.ask(Asking::Rebind, now, RENEW_WAIT);
            } else if past(bound.lease.renew) && self.asking == Asking::Nothing {
                self.ask(Asking::Renew, now, RENEW_WAIT);
            }
        }
        if self.asking != Asking::Nothing && now >= self.turn.due {
            if matches!(self.asking, Asking::Request { .. }) && self.turn.tries >= MOST_REQUESTS {
                self.ask(Asking::Solicit, now, SOLICIT_WAIT);
            }
            self.turn.sent(now);
            actions.extend(self.question(now));
        }
        actions
    }

    /// A packet from the wire, from its IPv6 header on.
    pub fn receive(&mut self, now: Duration, packet: &[u8]) -> Vec<Action> {
        let Ok(packet) = ipv6::Header::parse(packet) else {
            return Vec::new();
        };
        let mut actions = match packet.header.next_header {
            ipv6::next_header::ICMPV6 => self.advertisement(now, &packet),
            ipv6::next_header::UDP => self.answer(now, &packet),
            _ => Vec::new(),
        };
        actions.extend(self.tick(now));
        actions
    }

    /// Begin asking.
    fn ask(&mut self, asking: Asking, now: Duration, wait: (Duration, Duration)) {
        self.asking = asking;
        self.turn = Turn::now(now, wait);
        self.began = now;
        // xorshift: the id is told from another's, not kept from anybody.
        self.random ^= self.random << 13;
        self.random ^= self.random >> 17;
        self.random ^= self.random << 5;
        let [a, b, c, _] = self.random.to_be_bytes();
        self.id = [a, b, c];
    }

    /// A Router Advertisement: the route, and whether to ask for an address.
    fn advertisement(&mut self, now: Duration, packet: &ipv6::Packet<'_>) -> Vec<Action> {
        let header = &packet.header;
        let from = Ipv6Addr::from(header.source);
        let mut actions = Vec::new();
        if header.hop_limit != 255 || !from.is_unicast_link_local() {
            return actions;
        }
        let Ok(message) = icmpv6::Message::parse(packet.payload, header.source, header.destination)
        else {
            return actions;
        };
        if message.kind != icmpv6::kind::ROUTER_ADVERTISEMENT || message.code != 0 {
            return actions;
        }
        // The hop limit, the flags, the lifetime, then two times of four bytes.
        let Some((&[_, flags, high, low, ..], _)) = message.body.split_first_chunk::<12>() else {
            return actions;
        };
        let lifetime = Duration::from_secs(u64::from(u16::from_be_bytes([high, low])));
        // The first router stays while it lasts, as netd's follower has it.
        if self.router.is_some_and(|(held, _)| held != from) {
            return actions;
        }
        if lifetime.is_zero() {
            if self.router.take().is_some() {
                actions.push(Action::RouterGone(from));
                self.router_turn = Turn::now(now, ROUTER_WAIT);
            }
            return actions;
        }
        if self.router.is_none() {
            actions.push(Action::Router(from));
        }
        self.router = Some((from, now.saturating_add(lifetime)));
        self.router_turn = Turn::now(now.saturating_add(lifetime / 2), ROUTER_WAIT);
        if flags & 0x80 != 0 && self.bound.is_none() && self.asking == Asking::Nothing {
            self.ask(Asking::Solicit, now, SOLICIT_WAIT);
        }
        actions
    }

    /// A DHCPv6 server's message.
    fn answer(&mut self, now: Duration, packet: &ipv6::Packet<'_>) -> Vec<Action> {
        let Some(message) = Message::read(packet) else {
            return Vec::new();
        };
        let ours = message.id == self.id && message.find(option::CLIENT) == Some(&self.duid());
        let Some(server) = message.find(option::SERVER).filter(|_| ours) else {
            return Vec::new();
        };
        let taken = match (message.kind, &self.asking) {
            (_, Asking::Nothing) => return Vec::new(),
            (kind::ADVERTISE, Asking::Solicit) => {
                if message.given(self.association()).is_some() {
                    let server = server.to_vec();
                    self.ask(Asking::Request { server }, now, REQUEST_WAIT);
                }
                return Vec::new();
            }
            (kind::REPLY, Asking::Solicit) => message.find(option::RAPID_COMMIT).is_some(),
            (kind::REPLY, _) => true,
            _ => false,
        };
        if !taken {
            return Vec::new();
        }
        let given = message
            .given(self.association())
            .filter(|given| given.valid != 0);
        let mut actions = Vec::new();
        let Some(lease) = given else {
            // The server does not know the address, or gives none: from the start.
            if let Some(bound) = self.bound.take() {
                actions.push(Action::AddressGone(bound.lease.address));
            }
            let wait = self.turn.wait;
            self.ask(Asking::Solicit, now, SOLICIT_WAIT);
            self.turn.due = now.saturating_add(wait.max(SOLICIT_WAIT.0));
            return actions;
        };
        if let Some(bound) = &self.bound
            && bound.lease.address != lease.address
        {
            actions.push(Action::AddressGone(bound.lease.address));
        }
        self.asking = Asking::Nothing;
        self.bound = Some(Bound {
            lease,
            since: now,
            server: server.to_vec(),
        });
        actions.push(Action::Address(lease));
        actions
    }

    /// This client's identity: its hardware address (RFC 8415 §11.4).
    fn duid(&self) -> [u8; 10] {
        let [a, b, c, d, e, f] = self.mac;
        [0, 3, 0, 1, a, b, c, d, e, f]
    }

    /// The name of its one association.
    const fn association(&self) -> [u8; 4] {
        let [_, _, c, d, e, f] = self.mac;
        [c, d, e, f]
    }

    /// The question asked now, as a packet.
    fn question(&self, now: Duration) -> Option<Action> {
        let (kind, what, server) = match &self.asking {
            Asking::Nothing => return None,
            Asking::Solicit => (kind::SOLICIT, "SOLICIT", None),
            Asking::Request { server } => (kind::REQUEST, "REQUEST", Some(server)),
            Asking::Renew => {
                let server = self.bound.as_ref().map(|bound| &bound.server);
                (kind::RENEW, "RENEW", server)
            }
            Asking::Rebind => (kind::REBIND, "REBIND", None),
        };
        let [a, b, c] = self.id;
        let mut message = vec![kind, a, b, c];
        put(&mut message, option::CLIENT, &self.duid());
        if let Some(server) = server {
            put(&mut message, option::SERVER, server);
        }
        if kind == kind::SOLICIT {
            put(&mut message, option::RAPID_COMMIT, &[]);
        }
        // Hundredths of a second since the question was first asked; the first says 0.
        let elapsed = now.saturating_sub(self.began).as_millis() / 10;
        let elapsed = u16::try_from(elapsed).unwrap_or(u16::MAX);
        put(&mut message, option::ELAPSED, &elapsed.to_be_bytes());
        // The association, with no wish for its times, and the address it has.
        let mut association = [&self.association()[..], &[0; 8]].concat();
        if let Some(bound) = &self.bound {
            let address = [&bound.lease.address.octets()[..], &[0; 8]].concat();
            put(&mut association, option::IA_ADDRESS, &address);
        }
        put(&mut message, option::IA_NA, &association);
        let mut datagram = vec![0; udp::HEADER_LEN.saturating_add(message.len())];
        let ports = udp::Header {
            source_port: CLIENT_PORT,
            destination_port: SERVER_PORT,
        };
        let _ = ports
            .emit(&message, pseudo(self.link, SERVERS), &mut datagram)
            .ok()?;
        self.packet(what, SERVERS, (ipv6::next_header::UDP, 64), &datagram)
    }

    /// The question for a router's advertisement.
    fn solicitation(&self) -> Option<Action> {
        let [a, b, c, d, e, f] = self.mac;
        let body = [0, 0, 0, 0, 1, 1, a, b, c, d, e, f];
        let mut message = [0; icmpv6::HEADER_LEN + 12];
        let _ = icmpv6::Message {
            kind: icmpv6::kind::ROUTER_SOLICITATION,
            code: 0,
            body: &body,
        }
        .emit(self.link.octets(), ROUTERS.octets(), &mut message)
        .ok()?;
        let how = (ipv6::next_header::ICMPV6, 255);
        self.packet("a Router Solicitation", ROUTERS, how, &message)
    }

    /// `payload` from the link-local address to the group `to`.
    fn packet(
        &self,
        what: &'static str,
        to: Ipv6Addr,
        (next_header, hop_limit): (u8, u8),
        payload: &[u8],
    ) -> Option<Action> {
        let header = ipv6::Header {
            traffic_class: 0,
            flow_label: 0,
            next_header,
            hop_limit,
            source: self.link.octets(),
            destination: to.octets(),
        };
        let mut packet = vec![0; ipv6::HEADER_LEN];
        let _ = header.emit(payload.len(), &mut packet).ok()?;
        packet.extend_from_slice(payload);
        let [.., a, b, c, d] = to.octets();
        Some(Action::Send {
            to: [0x33, 0x33, a, b, c, d],
            packet,
            what,
        })
    }
}

/// The link-local address made of a hardware address (RFC 4291, appendix A).
#[must_use]
pub fn link_local(mac: [u8; 6]) -> Ipv6Addr {
    let [a, b, c, d, e, f] = mac;
    Ipv6Addr::from([
        0xFE,
        0x80,
        0,
        0,
        0,
        0,
        0,
        0,
        a ^ 2,
        b,
        c,
        0xFF,
        0xFE,
        d,
        e,
        f,
    ])
}

/// `seconds` after `since`; `u32::MAX` is never.
fn after(since: Duration, seconds: u32) -> Duration {
    if seconds == FOR_EVER {
        return Duration::MAX;
    }
    since.saturating_add(Duration::from_secs(u64::from(seconds)))
}

fn pseudo(source: Ipv6Addr, destination: Ipv6Addr) -> Pseudo {
    Pseudo::V6 {
        source: source.octets(),
        destination: destination.octets(),
    }
}

/// Add an option.
fn put(to: &mut Vec<u8>, code: u16, value: &[u8]) {
    let length = u16::try_from(value.len()).unwrap_or(0);
    to.extend_from_slice(&code.to_be_bytes());
    to.extend_from_slice(&length.to_be_bytes());
    to.extend_from_slice(value.get(..usize::from(length)).unwrap_or_default());
}

/// A server's message.
struct Message<'a> {
    kind: u8,
    id: [u8; 3],
    options: Options<'a>,
}

impl<'a> Message<'a> {
    fn read(packet: &ipv6::Packet<'a>) -> Option<Message<'a>> {
        let header = &packet.header;
        let pseudo = pseudo(header.source.into(), header.destination.into());
        let datagram = udp::Header::parse(packet.payload, pseudo).ok()?;
        let ports = datagram.header;
        if ports.source_port != SERVER_PORT || ports.destination_port != CLIENT_PORT {
            return None;
        }
        let (&[kind, a, b, c], options) = datagram.payload.split_first_chunk::<4>()?;
        Some(Message {
            kind,
            id: [a, b, c],
            options: Options::read(options)?,
        })
    }

    fn find(&self, code: u16) -> Option<&'a [u8]> {
        self.options.find(code)
    }

    /// The address given to the association called `name`, unless the server refuses.
    fn given(&self, name: [u8; 4]) -> Option<Lease> {
        let association = self
            .find(option::IA_NA)
            .filter(|_| !self.options.refuse())?;
        let (named, rest) = association.split_first_chunk::<4>()?;
        let (times, inside) = rest.split_first_chunk::<8>()?;
        let inside = Options::read(inside)?;
        if *named != name || inside.refuse() {
            return None;
        }
        let (address, rest) = inside.find(option::IA_ADDRESS)?.split_first_chunk::<16>()?;
        let (lifetimes, _) = rest.split_first_chunk::<8>()?;
        let address = Ipv6Addr::from(*address);
        if address.is_unspecified()
            || address.is_loopback()
            || address.is_multicast()
            || address.is_unicast_link_local()
        {
            return None;
        }
        let [renew, rebind] = pair(times);
        let [preferred, valid] = pair(lifetimes);
        // Times the server leaves to the client are RFC 8415's §14.2, and none is past
        // the next.
        let part = |of: u32, tenths: u32| match of {
            FOR_EVER => FOR_EVER,
            of => of / 10 * tenths,
        };
        let or = |given: u32, else_: u32| if given == 0 { else_ } else { given };
        let rebind = or(rebind, part(preferred, 8)).min(valid);
        Some(Lease {
            address,
            renew: or(renew, part(preferred, 5)).min(rebind),
            rebind,
            valid,
        })
    }
}

/// Two numbers of four bytes.
fn pair(bytes: &[u8; 8]) -> [u32; 2] {
    let [a, b, c, d, e, f, g, h] = *bytes;
    [[a, b, c, d], [e, f, g, h]].map(u32::from_be_bytes)
}

/// A chain of options that was walked to its end.
#[derive(Clone, Copy)]
struct Options<'a>(&'a [u8]);

impl<'a> Options<'a> {
    fn read(bytes: &'a [u8]) -> Option<Options<'a>> {
        let mut rest = bytes;
        for _ in 0..=MOST_OPTIONS {
            if rest.is_empty() {
                return Some(Options(bytes));
            }
            rest = one(rest)?.2;
        }
        None
    }

    fn find(&self, code: u16) -> Option<&'a [u8]> {
        let mut rest = self.0;
        while let Some((found, value, after)) = one(rest) {
            if found == code {
                return Some(value);
            }
            rest = after;
        }
        None
    }

    /// Whether they have a status that is not success.
    fn refuse(&self) -> bool {
        self.find(option::STATUS)
            .is_some_and(|status| status.get(..2) != Some(&[0, 0]))
    }
}

/// The first option of `bytes`: its code, its value, what follows it.
fn one(bytes: &[u8]) -> Option<(u16, &[u8], &[u8])> {
    let (&[a, b, c, d], rest) = bytes.split_first_chunk::<4>()?;
    let (value, rest) = rest.split_at_checked(usize::from(u16::from_be_bytes([c, d])))?;
    Some((u16::from_be_bytes([a, b]), value, rest))
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::panic,
        clippy::indexing_slicing,
        reason = "tests"
    )]

    use super::*;

    const MAC: [u8; 6] = [2, 0, 0x17, 1, 2, 3];
    const ROUTER: Ipv6Addr = Ipv6Addr::new(0xFE80, 0, 0, 0, 0, 0, 0, 1);
    const GIVEN: Ipv6Addr = Ipv6Addr::new(0x2001, 0xDB8, 0, 1, 0, 0, 0, 0x91);
    const SERVER: [u8; 10] = [0, 3, 0, 1, 0, 0, 0x17, 4, 5, 6];

    fn at(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    fn wrap(next: u8, hops: u8, from: Ipv6Addr, payload: &[u8]) -> Vec<u8> {
        let header = ipv6::Header {
            traffic_class: 0,
            flow_label: 0,
            next_header: next,
            hop_limit: hops,
            source: from.octets(),
            destination: link_local(MAC).octets(),
        };
        let mut packet = vec![0; 40];
        let _ = header.emit(payload.len(), &mut packet).unwrap();
        packet.extend_from_slice(payload);
        packet
    }

    fn advert(from: Ipv6Addr, hops: u8, flags: u8, lifetime: u16) -> Vec<u8> {
        let [high, low] = lifetime.to_be_bytes();
        let body = [64, flags, high, low, 0, 0, 0, 0, 0, 0, 0, 0];
        let mut message = [0; 16];
        let _ = icmpv6::Message {
            kind: 134,
            code: 0,
            body: &body,
        }
        .emit(from.octets(), link_local(MAC).octets(), &mut message)
        .unwrap();
        wrap(58, hops, from, &message)
    }

    /// The question in `actions`: its type, its id, and its options.
    fn asked(actions: &[Action]) -> Option<(u8, [u8; 3], Vec<u8>)> {
        actions.iter().find_map(|action| {
            let Action::Send { packet, to, .. } = action else {
                return None;
            };
            let packet = ipv6::Header::parse(packet).unwrap();
            if packet.header.next_header != 17 {
                return None;
            }
            assert_eq!(*to, [0x33, 0x33, 0, 1, 0, 2]);
            let from = packet.header.source.into();
            let datagram = udp::Header::parse(packet.payload, pseudo(from, SERVERS)).unwrap();
            let bytes = datagram.payload;
            Some((
                bytes[0],
                [bytes[1], bytes[2], bytes[3]],
                bytes[4..].to_vec(),
            ))
        })
    }

    fn reply(kind: u8, id: [u8; 3], times: [u32; 4], extra: &[(u16, &[u8])]) -> Vec<u8> {
        let mut message = [&[kind][..], &id].concat();
        put(
            &mut message,
            option::CLIENT,
            &[&[0, 3, 0, 1][..], &MAC].concat(),
        );
        put(&mut message, option::SERVER, &SERVER);
        let [renew, rebind, preferred, valid] = times.map(u32::to_be_bytes);
        let mut inside = [&MAC[2..], &renew, &rebind].concat();
        let address = [&GIVEN.octets()[..], &preferred, &valid].concat();
        put(&mut inside, option::IA_ADDRESS, &address);
        put(&mut message, option::IA_NA, &inside);
        for (code, value) in extra {
            put(&mut message, *code, value);
        }
        let mut datagram = vec![0; 8 + message.len()];
        let header = udp::Header {
            source_port: 547,
            destination_port: 546,
        };
        let to = link_local(MAC);
        let _ = header
            .emit(&message, pseudo(ROUTER, to), &mut datagram)
            .unwrap();
        wrap(17, 64, ROUTER, &datagram)
    }

    const RAPID: (u16, &[u8]) = (option::RAPID_COMMIT, &[]);
    const DAY: [u32; 4] = [43_200, 64_800, 86_400, 90_000];

    /// A client that holds [`GIVEN`] since second 1.
    fn bound() -> Client {
        let mut client = Client::new(MAC, 7);
        let _ = client.tick(at(0));
        let actions = client.receive(at(1), &advert(ROUTER, 255, 0x80, 9_000));
        assert_eq!(actions[0], Action::Router(ROUTER));
        let (kind, id, options) = asked(&actions).unwrap();
        assert_eq!(kind, kind::SOLICIT);
        assert!(Options(&options).find(option::RAPID_COMMIT).is_some());
        let actions = client.receive(at(1), &reply(kind::REPLY, id, DAY, &[RAPID]));
        let [Action::Address(lease)] = actions[..] else {
            panic!("{actions:?}");
        };
        assert_eq!((lease.address, lease.valid), (GIVEN, 90_000));
        client
    }

    #[test]
    fn a_managed_router_leads_to_an_address_in_two_messages() {
        let _ = bound();
        let mut client = Client::new(MAC, 7);
        assert_eq!(client.link_local().to_string(), "fe80::17ff:fe01:203");
        let actions = client.tick(at(0));
        let [Action::Send { to, packet, .. }] = &actions[..] else {
            panic!("{actions:?}");
        };
        assert_eq!(*to, [0x33, 0x33, 0, 0, 0, 2]);
        let packet = ipv6::Header::parse(packet).unwrap();
        assert_eq!(
            (packet.header.next_header, packet.header.hop_limit),
            (58, 255)
        );
        // Asked again until one answers, less and less often.
        let mut asked = Vec::new();
        for second in 1..200 {
            if !client.tick(at(second)).is_empty() {
                asked.push(second);
            }
        }
        assert_eq!(asked, [2, 6, 14, 30, 62, 126]);
    }

    #[test]
    fn a_server_that_only_advertises_is_asked() {
        let mut client = Client::new(MAC, 9);
        let actions = client.receive(at(0), &advert(ROUTER, 255, 0x80, 9_000));
        let (_, id, _) = asked(&actions).unwrap();
        let slow = client.receive(at(0), &reply(kind::REPLY, id, DAY, &[]));
        assert_eq!(slow, [], "not rapid, and not asked for");
        let actions = client.receive(at(1), &reply(kind::ADVERTISE, id, DAY, &[]));
        let (kind, id, options) = asked(&actions).unwrap();
        assert_eq!(kind, kind::REQUEST);
        assert_eq!(Options(&options).find(option::SERVER), Some(&SERVER[..]));
        let actions = client.receive(at(1), &reply(kind::REPLY, id, DAY, &[]));
        assert!(matches!(actions[..], [Action::Address(_)]));
    }

    #[test]
    fn it_renews_then_asks_anybody_then_gives_up() {
        let mut client = bound();
        let _ = client.receive(at(43_000), &advert(ROUTER, 255, 0x80, 65_535));
        assert_eq!(client.tick(at(43_200)), []);
        let (kind, id, options) = asked(&client.tick(at(43_201))).unwrap();
        assert_eq!(kind, kind::RENEW);
        let inside = Options(&options).find(option::IA_NA).unwrap();
        assert_eq!(&inside[16..32], &GIVEN.octets());
        let mut renewed = bound();
        let _ = renewed.receive(at(43_000), &advert(ROUTER, 255, 0x80, 65_535));
        let (_, same, _) = asked(&renewed.tick(at(43_201))).unwrap();
        assert_eq!(same, id);
        let actions = renewed.receive(at(43_202), &reply(kind::REPLY, id, DAY, &[]));
        assert!(matches!(actions[..], [Action::Address(_)]));
        assert!(
            asked(&renewed.tick(at(64_801))).is_none(),
            "from the renewal on"
        );
        // The one whose server is silent.
        let mut kinds = Vec::new();
        for second in 43_202..90_001 {
            if let Some((kind, ..)) = asked(&client.tick(at(second))) {
                kinds.push(kind);
            }
        }
        assert!(kinds.starts_with(&[kind::RENEW]) && kinds.ends_with(&[kind::REBIND]));
        let actions = client.tick(at(90_001));
        assert_eq!(actions[0], Action::AddressGone(GIVEN));
        assert_eq!(asked(&actions).unwrap().0, kind::SOLICIT);
    }

    #[test]
    fn the_route_goes_with_its_router() {
        let mut client = bound();
        assert_eq!(client.wake(), at(4_501), "asked for at half its life");
        assert_eq!(
            client
                .tick(at(9_000))
                .first()
                .map(|a| matches!(a, Action::Send { .. })),
            Some(true)
        );
        let actions = client.tick(at(9_001));
        assert_eq!(actions[0], Action::RouterGone(ROUTER));
        let other = Ipv6Addr::new(0xFE80, 0, 0, 0, 0, 0, 0, 2);
        let actions = client.receive(at(9_002), &advert(other, 255, 0, 60));
        assert_eq!(actions[0], Action::Router(other));
        let actions = client.receive(at(9_003), &advert(ROUTER, 255, 0, 60));
        assert_eq!(actions, [], "the first stays");
        let actions = client.receive(at(9_004), &advert(other, 255, 0, 0));
        assert_eq!(actions[0], Action::RouterGone(other));
    }

    #[test]
    fn a_strangers_word_changes_nothing() {
        let mut client = Client::new(MAC, 7);
        let _ = client.tick(at(0));
        for packet in [
            advert(ROUTER, 254, 0x80, 9_000),
            advert(GIVEN, 255, 0x80, 9_000),
            advert(ROUTER, 255, 0x80, 0),
        ] {
            assert_eq!(client.receive(at(1), &packet), []);
        }
        let actions = client.receive(at(1), &advert(ROUTER, 255, 0x80, 9_000));
        let (_, id, _) = asked(&actions).unwrap();
        let good = reply(kind::REPLY, id, DAY, &[RAPID]);
        let mut another = id;
        another[0] ^= 1;
        assert_eq!(
            client.receive(at(1), &reply(kind::REPLY, another, DAY, &[RAPID])),
            []
        );
        for cut in 0..good.len() {
            assert_eq!(client.receive(at(1), &good[..cut]), [], "{cut}");
        }
        let refused = reply(kind::REPLY, id, DAY, &[RAPID, (option::STATUS, &[0, 2])]);
        assert_eq!(client.receive(at(1), &refused), []);
        assert!(client.bound.is_none());
        // Refused, it asks again after a while, not at once.
        assert!(asked(&client.tick(at(1))).is_none() && asked(&client.tick(at(5))).is_some());
        // A network that is not managed: a route, and no question.
        let mut client = Client::new(MAC, 7);
        let actions = client.receive(at(0), &advert(ROUTER, 255, 0, 9_000));
        assert!(asked(&actions).is_none() && actions.contains(&Action::Router(ROUTER)));
    }

    #[test]
    fn times_the_server_leaves_open_are_the_standards() {
        let of = |times| {
            let mut client = Client::new(MAC, 7);
            let actions = client.receive(at(0), &advert(ROUTER, 255, 0x80, 9_000));
            let (_, id, _) = asked(&actions).unwrap();
            let actions = client.receive(at(0), &reply(kind::REPLY, id, times, &[RAPID]));
            match actions[..] {
                [Action::Address(lease)] => (lease.renew, lease.rebind),
                _ => panic!("{actions:?}"),
            }
        };
        assert_eq!(of([0, 0, 1_000, 2_000]), (500, 800));
        assert_eq!(of([0, 0, u32::MAX, u32::MAX]), (u32::MAX, u32::MAX));
        assert_eq!(of([9_000, 5_000, 100, 200]), (200, 200));
    }
}
