//! The machine's IPv6 address, as `netd` follows it from the frames that pass through it
//! (`docs/microkernel/NATIVE-SERVICES-NET.md` §5.4), so that a native service gets the one
//! the Linux side holds. It is [`crate::lease`]'s counterpart, and as strict about whose
//! word it takes:
//!
//! * **The address** comes only from a DHCPv6 REPLY (RFC 8415) to the wire's MAC that
//!   answers the last question the Linux side sent: a SOLICIT with Rapid Commit, which the
//!   REPLY has too, a REQUEST, a RENEW or a REBIND; by its transaction id, the client's
//!   identifier and the association's name, as the client itself holds it. It must be a
//!   unicast address that is not of the link alone. It ends with its valid lifetime, with a
//!   REPLY that does not give one, whatever its reason, as the client gives it up then too,
//!   and when the Linux side releases or declines it.
//! * **The router** is the link-local source of a Router Advertisement (RFC 4861) that has
//!   not crossed a router (hop limit 255) and gives itself a lifetime, for that long. The
//!   first is kept while it lasts; another's advertisement does not replace it.
//!
//! An address formed by stateless autoconfiguration is not followed: no server gives it, so
//! nothing on the wire says that the Linux side has it.
//!
//! [`Follower`] is a value with no clock and no I/O, as the DHCPv4 one is.

use ferrix_netwire::checksum::Pseudo;
use ferrix_netwire::{ethernet, icmpv6, ipv6, udp};

use crate::Mac;
use crate::kept::{In, Out};

/// An IPv6 address.
pub type Address = [u8; 16];

/// The port a server listens on.
pub const SERVER_PORT: u16 = 547;
/// The port a client listens on.
pub const CLIENT_PORT: u16 = 546;
/// The most options read in one message, and in one association.
pub const MAX_OPTIONS: usize = 64;
/// A lifetime that does not end.
const FOR_EVER: u32 = u32::MAX;

/// The DHCPv6 message types the address follows.
mod kind {
    pub(super) const SOLICIT: u8 = 1;
    pub(super) const REQUEST: u8 = 3;
    pub(super) const RENEW: u8 = 5;
    pub(super) const REBIND: u8 = 6;
    pub(super) const REPLY: u8 = 7;
    pub(super) const RELEASE: u8 = 8;
    pub(super) const DECLINE: u8 = 9;
}

/// The DHCPv6 options read.
mod option {
    pub(super) const CLIENT: u16 = 1;
    pub(super) const SERVER: u16 = 2;
    pub(super) const IA_NA: u16 = 3;
    pub(super) const IA_ADDRESS: u16 = 5;
    pub(super) const STATUS: u16 = 13;
    pub(super) const RAPID_COMMIT: u16 = 14;
}

/// What a service is told: the machine's address, and its router if there is one.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Known {
    /// The address.
    pub address: Address,
    /// The router, a link-local address.
    pub router: Option<Address>,
}

/// The longest client identifier (RFC 8415 §11.1).
const LONGEST_NAME: usize = 130;

/// The client's last question.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Asked {
    id: [u8; 3],
    /// Who asked: its identifier, the first `length` bytes.
    name: [u8; LONGEST_NAME],
    length: usize,
    /// For which association.
    association: [u8; 4],
    /// Whether a REPLY needs Rapid Commit: to a SOLICIT.
    rapid: bool,
}

impl Asked {
    /// What `message` asks; none if a REPLY to it can give nothing.
    fn read(message: &Message<'_>) -> Option<Asked> {
        let rapid = message.kind == kind::SOLICIT;
        if rapid && message.find(option::RAPID_COMMIT).is_none() {
            return None;
        }
        let given = message.find(option::CLIENT)?;
        let mut name = [0; LONGEST_NAME];
        name.get_mut(..given.len())?.copy_from_slice(given);
        Some(Asked {
            id: message.id,
            name,
            length: given.len(),
            association: *message.find(option::IA_NA)?.first_chunk::<4>()?,
            rapid,
        })
    }

    /// Whether `message` is a server's answer to it.
    fn answered_by(&self, message: &Message<'_>) -> bool {
        message.kind == kind::REPLY
            && message.id == self.id
            && message.find(option::CLIENT) == self.name.get(..self.length)
            && message.find(option::SERVER).is_some()
            && (!self.rapid || message.find(option::RAPID_COMMIT).is_some())
    }
}

/// Something that ends: `None` never does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Held {
    address: Address,
    ends: Option<u64>,
}

/// What `netd` has seen.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Follower {
    wire: Mac,
    /// The client's last question, until it is answered.
    asked: Option<Asked>,
    address: Option<Held>,
    router: Option<Held>,
}

impl Follower {
    /// Nothing seen yet, for the client whose hardware address is the wire's `wire`.
    #[must_use]
    pub const fn new(wire: Mac) -> Follower {
        Follower {
            wire,
            asked: None,
            address: None,
            router: None,
        }
    }

    /// The hardware address of the client followed.
    pub(crate) const fn wire(&self) -> Mac {
        self.wire
    }

    /// Write it for the next `netd` ([`crate::kept`]); its wire is the record's.
    pub(crate) fn put(&self, out: &mut Out<'_>) {
        for held in [self.address, self.router] {
            out.put_if(held.map(|held| held.address));
            out.put_end(held.and_then(|held| held.ends));
        }
        out.put(&[u8::from(self.asked.is_some())]);
        if let Some(asked) = &self.asked {
            out.put(&asked.id);
            out.put(&[u8::try_from(asked.length).unwrap_or(u8::MAX)]);
            out.put(&asked.name);
            out.put(&asked.association);
            out.put(&[u8::from(asked.rapid)]);
        }
    }

    /// The one [`Follower::put`] wrote, for the wire's `wire`; `None` for what it never
    /// writes.
    pub(crate) fn kept(wire: Mac, from: &mut In<'_>) -> Option<Follower> {
        let held = |from: &mut In<'_>, may: fn(&Address) -> bool| {
            let (address, ends) = (from.take_if()?, from.take_end()?);
            match address {
                Some(address) => may(&address).then_some(Some(Held { address, ends })),
                None => ends.is_none().then_some(None),
            }
        };
        let address = held(from, is_a_machines)?;
        let router = held(from, is_link_local)?;
        let asked = match from.byte()? {
            0 => None,
            1 => Some(Asked {
                id: from.take()?,
                length: Some(usize::from(from.byte()?)).filter(|&long| long <= LONGEST_NAME)?,
                name: from.take()?,
                association: from.take()?,
                rapid: match from.byte()? {
                    0 => false,
                    1 => true,
                    _ => return None,
                },
            }),
            _ => return None,
        };
        Some(Follower {
            wire,
            asked,
            address,
            router,
        })
    }

    /// The machine's address now, if it has one.
    #[must_use]
    pub fn known(&self) -> Option<Known> {
        self.address.map(|held| Known {
            address: held.address,
            router: self.router.map(|router| router.address),
        })
    }

    /// A frame the Linux side's interface sent.
    pub fn from_client(&mut self, frame: &[u8]) {
        let Some(packet) = Packet::read(frame).filter(|packet| packet.from == self.wire) else {
            return;
        };
        let Some(message) = packet.dhcp(CLIENT_PORT, SERVER_PORT) else {
            return;
        };
        match message.kind {
            kind::SOLICIT | kind::REQUEST | kind::RENEW | kind::REBIND => {
                self.asked = Asked::read(&message);
            }
            kind::RELEASE | kind::DECLINE => {
                self.asked = None;
                self.address = None;
            }
            _ => {}
        }
    }

    /// A frame from the wire, at `now`, in seconds.
    pub fn from_wire(&mut self, frame: &[u8], now: u64) {
        let Some(packet) = Packet::read(frame) else {
            return;
        };
        if let Some((router, lifetime)) = packet.advertisement() {
            self.advertised(router, lifetime, now);
            return;
        }
        if packet.to != self.wire {
            return;
        }
        let Some(message) = packet.dhcp(SERVER_PORT, CLIENT_PORT) else {
            return;
        };
        let Some(asked) = self.asked.filter(|asked| asked.answered_by(&message)) else {
            return;
        };
        self.asked = None;
        self.address = message
            .given(asked.association)
            .filter(|(_, lifetime)| *lifetime != 0)
            .map(|(address, lifetime)| Held {
                address,
                ends: end_of(lifetime, now),
            });
    }

    /// Let the time reach `now`.
    pub fn tick(&mut self, now: u64) {
        let stands = |held: &Held| held.ends.is_none_or(|ends| now < ends);
        self.address = self.address.filter(stands);
        self.router = self.router.filter(stands);
    }

    /// The router `address` says it is one for `lifetime` seconds more.
    fn advertised(&mut self, address: Address, lifetime: u16, now: u64) {
        self.tick(now);
        if self.router.is_none_or(|held| held.address == address) {
            self.router = (lifetime != 0).then_some(Held {
                address,
                ends: end_of(u32::from(lifetime), now),
            });
        }
    }
}

/// When a lifetime that begins `now` ends.
fn end_of(lifetime: u32, now: u64) -> Option<u64> {
    (lifetime != FOR_EVER).then(|| now.saturating_add(u64::from(lifetime)))
}

/// An IPv6 packet in its frame, untagged.
struct Packet<'a> {
    from: Mac,
    to: Mac,
    header: ipv6::Header,
    payload: &'a [u8],
}

impl<'a> Packet<'a> {
    fn read(frame: &'a [u8]) -> Option<Packet<'a>> {
        let (link, payload) = ethernet::Header::parse(frame).ok()?;
        if link.vlan.is_some() || link.ethertype != ethernet::ethertype::IPV6 {
            return None;
        }
        let packet = ipv6::Header::parse(payload).ok()?;
        Some(Packet {
            from: link.source,
            to: link.destination,
            header: packet.header,
            payload: packet.payload,
        })
    }

    const fn pseudo(&self) -> Pseudo {
        Pseudo::V6 {
            source: self.header.source,
            destination: self.header.destination,
        }
    }

    /// The DHCPv6 message it carries from port `from` to port `to`, with no extension
    /// header before it and its checksum right.
    fn dhcp(&self, from: u16, to: u16) -> Option<Message<'a>> {
        if self.header.next_header != ipv6::next_header::UDP {
            return None;
        }
        let datagram = udp::Header::parse(self.payload, self.pseudo()).ok()?;
        let ports = datagram.header;
        if ports.source_port != from || ports.destination_port != to {
            return None;
        }
        let (&[kind, a, b, c], options) = datagram.payload.split_first_chunk::<4>()?;
        Some(Message {
            kind,
            id: [a, b, c],
            options: Options::read(options)?,
        })
    }

    /// The router and its lifetime, of a Router Advertisement from this link.
    fn advertisement(&self) -> Option<(Address, u16)> {
        let header = &self.header;
        if header.next_header != ipv6::next_header::ICMPV6
            || header.hop_limit != 255
            || !is_link_local(&header.source)
        {
            return None;
        }
        let message =
            icmpv6::Message::parse(self.payload, header.source, header.destination).ok()?;
        if message.kind != icmpv6::kind::ROUTER_ADVERTISEMENT || message.code != 0 {
            return None;
        }
        // The hop limit and the flags, the lifetime, then two times of four bytes.
        let (&[_, _, high, low, ..], _) = message.body.split_first_chunk::<12>()?;
        Some((header.source, u16::from_be_bytes([high, low])))
    }
}

/// A DHCPv6 message between a client and a server.
struct Message<'a> {
    kind: u8,
    id: [u8; 3],
    options: Options<'a>,
}

impl<'a> Message<'a> {
    fn find(&self, code: u16) -> Option<&'a [u8]> {
        self.options.find(code)
    }

    /// The first address the message gives to `association`, and for how long; none of one
    /// that refuses.
    fn given(&self, association: [u8; 4]) -> Option<(Address, u32)> {
        if refuses(&self.options) {
            return None;
        }
        // The association's name and its two times, then its options.
        let (name, rest) = self.find(option::IA_NA)?.split_first_chunk::<4>()?;
        let inside = Options::read(rest.get(8..)?)?;
        if *name != association || refuses(&inside) {
            return None;
        }
        let given = inside.find(option::IA_ADDRESS)?;
        let (address, rest) = given.split_first_chunk::<16>()?;
        let (&[_, _, _, _, a, b, c, d], _) = rest.split_first_chunk::<8>()?;
        is_a_machines(address).then_some((*address, u32::from_be_bytes([a, b, c, d])))
    }
}

/// Whether `options` have a status that is not success.
fn refuses(options: &Options<'_>) -> bool {
    options
        .find(option::STATUS)
        .is_some_and(|status| status.get(..2) != Some(&[0, 0]))
}

/// A chain of DHCPv6 options that was walked to its end.
#[derive(Clone, Copy)]
struct Options<'a>(&'a [u8]);

impl<'a> Options<'a> {
    fn read(bytes: &'a [u8]) -> Option<Options<'a>> {
        let mut rest = bytes;
        for _ in 0..=MAX_OPTIONS {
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
}

/// The first option of `bytes`: its code, its value, what follows it.
fn one(bytes: &[u8]) -> Option<(u16, &[u8], &[u8])> {
    let (&[a, b, c, d], rest) = bytes.split_first_chunk::<4>()?;
    let (value, rest) = rest.split_at_checked(usize::from(u16::from_be_bytes([c, d])))?;
    Some((u16::from_be_bytes([a, b]), value, rest))
}

/// Whether `address` is of the link alone, `fe80::/10`.
#[must_use]
pub const fn is_link_local(address: &Address) -> bool {
    let [a, b, ..] = *address;
    a == 0xFE && b & 0xC0 == 0x80
}

/// Whether a server may give a machine `address`: global or unique local unicast, which
/// leaves out the unspecified and the loopback address, the link's own and multicast.
const fn is_a_machines(address: &Address) -> bool {
    let [first, ..] = *address;
    first & 0xE0 == 0x20 || first & 0xFE == 0xFC
}
