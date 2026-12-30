//! Native services' ports on the wire (`docs/microkernel/NATIVE-SERVICES-NET.md` §3): which
//! frames `netd` steers to a unit's ring instead of the Linux side's `eth0`, and which of a
//! unit's and of `eth0`'s frames may reach the wire.
//!
//! The machine keeps one MAC (the wire's) and one IPv4 address (the Linux side's lease). A
//! unit is given exactly the TCP and UDP ports the kernel declared for it (its `FXSP`), and
//! the table here is built from those declarations alone ([`Steering::declare`]): never from
//! what a unit or `linuxd` sends. The rules, in both directions:
//!
//! * **From the wire**, to the wire's MAC: IPv4 TCP or UDP whose destination port is a
//!   unit's goes to that unit alone; an ICMP error (destination unreachable, time exceeded)
//!   quoting a TCP or UDP header whose source port is a unit's goes to that unit; ARP goes to
//!   `eth0` and a copy to every unit. IPv6 the same way, behind any extension headers, with
//!   ICMPv6's errors in ICMP's place and Neighbor Advertisements in ARP's. Everything else,
//!   broadcasts and multicasts included, to `eth0` as before.
//! * **From a unit**: only while a lease is held; the wire's MAC and the lease's address as
//!   source; TCP or UDP from one of its own ports, never 67 or 68; ARP requests naming the
//!   wire's MAC and the lease's address as the sender. In IPv6, while the machine has an
//!   address: that address as source; TCP or UDP from one of its own ports, never 546 or
//!   547; Neighbor Solicitations naming the wire's MAC. Nothing else: no ARP reply, no
//!   advertisement, no ICMP, no extension header, no fragment after the first (it carries no
//!   port to check). A unit's frame goes to the wire and nowhere else.
//! * **From `eth0`**: a TCP or UDP frame whose source port is a unit's is dropped, so a
//!   Linux program with a raw socket cannot speak as a unit's flow; and an IPv6 frame that
//!   hides its port behind headers that do not end, or in a later fragment. And nothing but
//!   a question of DNS goes to a cloud's metadata service: it gives whoever asks the
//!   machine's credentials, which are the units' to use and would let a Linux program act as
//!   they do.
//!
//! Fragments: an IPv4 fragment after the first carries no port, so from the wire it goes to
//! `eth0` (a unit's fragmented datagram is not reassembled for it in the MVP, stated) and
//! from a unit it is dropped.

use ferrix_netwire::ethernet::{self, ethertype};
use ferrix_netwire::{arp, icmpv4, icmpv6, ipv4, ipv6, ndp};

use crate::Mac;
use crate::dhcp::Address;
use crate::six;

/// Where a cloud answers a machine about itself, its credentials among the answers: the one
/// IPv4 address all clouds use, and Amazon's and Oracle's IPv6 ones.
const METADATA: Address = [169, 254, 169, 254];
const METADATA_SIX: [six::Address; 2] = [
    [
        0xFD, 0, 0x0E, 0xC2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x02, 0x54,
    ],
    [
        0xFD, 0, 0, 0xC1, 0, 0, 0, 0, 0, 0, 0, 0, 0xA9, 0xFE, 0xA9, 0xFE,
    ],
];
/// What may be asked there all the same: Oracle's resolver has the same address.
const DNS: u16 = 53;

/// The most units with ports.
pub const MAX_UNITS: usize = 8;
/// The most ports of each protocol a unit declares.
pub const MAX_UNIT_PORTS: usize = 16;
/// The most port ranges a unit declares.
pub const MAX_RANGES: usize = 4;

/// A protocol a port belongs to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Protocol {
    /// TCP.
    Tcp,
    /// UDP.
    Udp,
}

impl Protocol {
    /// From an IPv4 protocol number, which IPv6's next header shares.
    const fn of(number: u8) -> Option<Protocol> {
        match number {
            ipv4::protocol::TCP => Some(Protocol::Tcp),
            ipv4::protocol::UDP => Some(Protocol::Udp),
            _ => None,
        }
    }
}

/// A unit's declared ports: what its kernel-written `FXSP` says.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Declared {
    /// TCP ports, the first `tcp_count`.
    pub tcp: [u16; MAX_UNIT_PORTS],
    /// How many of `tcp`.
    pub tcp_count: usize,
    /// UDP ports, the first `udp_count`.
    pub udp: [u16; MAX_UNIT_PORTS],
    /// How many of `udp`.
    pub udp_count: usize,
    /// Ranges, `(protocol, first, last)`, the first `range_count`.
    pub ranges: [Option<(Protocol, u16, u16)>; MAX_RANGES],
    /// How many of `ranges`.
    pub range_count: usize,
}

impl Declared {
    /// Whether `port` of `protocol` is this unit's.
    #[must_use]
    pub fn holds(&self, protocol: Protocol, port: u16) -> bool {
        let listed = match protocol {
            Protocol::Tcp => self.tcp.get(..self.tcp_count),
            Protocol::Udp => self.udp.get(..self.udp_count),
        };
        listed.is_some_and(|ports| ports.contains(&port))
            || self
                .ranges
                .iter()
                .take(self.range_count)
                .flatten()
                .any(|&(p, first, last)| p == protocol && (first..=last).contains(&port))
    }
}

/// Why a declaration was not taken.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refused {
    /// The unit's slot is past [`MAX_UNITS`] or already declared.
    Slot,
    /// A count past its bound, or a range whose first is past its last.
    Bounds,
    /// A port another unit has, or 0, or DHCP's: 67 and 68, 546 and 547.
    Overlap,
}

/// Where a frame from the wire goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FromWire {
    /// To `eth0`, as before.
    Eth0,
    /// To this unit alone.
    Unit(usize),
    /// To `eth0`, and a copy to every unit (ARP, a Neighbor Advertisement).
    Eth0AndEveryUnit,
}

/// Why a unit's or `eth0`'s frame was dropped, for the counters.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dropped {
    /// The unit holds no lease, or there is no such unit.
    NoLease,
    /// Another source MAC than the wire's.
    SourceMac,
    /// Another source address than the lease's.
    SourceAddress,
    /// A port that is not the unit's, or DHCP's.
    Port,
    /// An ARP reply, or a request or Neighbor Solicitation naming another sender.
    Arp,
    /// Anything else a unit may not send: ICMP, a fragment, an unreadable frame.
    Kind,
    /// From `eth0`: a source port a unit holds.
    UnitsPort,
    /// From `eth0`: to a cloud's metadata service, and no question of DNS.
    Metadata,
}

/// The machine's addresses, which a unit may speak from.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Held {
    /// The IPv4 lease's.
    pub four: Option<Address>,
    /// The IPv6 one.
    pub six: Option<six::Address>,
}

impl From<Option<Address>> for Held {
    fn from(four: Option<Address>) -> Held {
        Held { four, six: None }
    }
}

/// The steering table.
#[derive(Clone, Copy, Debug)]
pub struct Steering {
    wire: Mac,
    units: [Option<Declared>; MAX_UNITS],
}

impl Steering {
    /// No unit yet, on the wire whose MAC is `wire`.
    #[must_use]
    pub const fn new(wire: Mac) -> Steering {
        Steering {
            wire,
            units: [None; MAX_UNITS],
        }
    }

    /// Take unit `unit`'s declaration, the first message of its kernel-made pair. Refused
    /// past the bounds, for a slot already declared, or for a port another unit holds.
    pub fn declare(&mut self, unit: usize, declared: Declared) -> Result<(), Refused> {
        if declared.tcp_count > MAX_UNIT_PORTS
            || declared.udp_count > MAX_UNIT_PORTS
            || declared.range_count > MAX_RANGES
            || declared
                .ranges
                .iter()
                .take(declared.range_count)
                .any(|range| range.is_none_or(|(_, first, last)| first > last))
        {
            return Err(Refused::Bounds);
        }
        if self.units.get(unit).is_none_or(Option::is_some) {
            return Err(Refused::Slot);
        }
        if self.overlaps(&declared) {
            return Err(Refused::Overlap);
        }
        if let Some(slot) = self.units.get_mut(unit) {
            *slot = Some(declared);
        }
        Ok(())
    }

    /// Whether any port `declared` holds is another unit's, 0, or DHCP's of either family.
    fn overlaps(&self, declared: &Declared) -> bool {
        let reserved = |protocol, port| {
            port == 0
                || (protocol == Protocol::Udp
                    && matches!(port, 67 | 68 | six::CLIENT_PORT | six::SERVER_PORT))
                || self.owner(protocol, port).is_some()
        };
        let listed = |protocol, ports: &[u16]| ports.iter().any(|&port| reserved(protocol, port));
        listed(
            Protocol::Tcp,
            declared.tcp.get(..declared.tcp_count).unwrap_or(&[]),
        ) || listed(
            Protocol::Udp,
            declared.udp.get(..declared.udp_count).unwrap_or(&[]),
        ) || declared
            .ranges
            .iter()
            .take(declared.range_count)
            .flatten()
            .any(|&(protocol, first, last)| (first..=last).any(|port| reserved(protocol, port)))
    }

    /// The unit holding `port` of `protocol`.
    fn owner(&self, protocol: Protocol, port: u16) -> Option<usize> {
        self.units
            .iter()
            .position(|unit| unit.is_some_and(|declared| declared.holds(protocol, port)))
    }

    /// Where a frame from the wire goes.
    #[must_use]
    pub fn from_wire(&self, frame: &[u8]) -> FromWire {
        let Ok((header, payload)) = ethernet::Header::parse(frame) else {
            return FromWire::Eth0;
        };
        if header.vlan.is_some() {
            return FromWire::Eth0;
        }
        if header.ethertype == ethertype::ARP {
            return FromWire::Eth0AndEveryUnit;
        }
        if header.destination != self.wire {
            return FromWire::Eth0;
        }
        match header.ethertype {
            ethertype::IPV4 => self
                .ipv4_owner(payload)
                .map_or(FromWire::Eth0, FromWire::Unit),
            ethertype::IPV6 => self.ipv6_target(payload),
            _ => FromWire::Eth0,
        }
    }

    /// The unit an IPv4 packet to the machine belongs to: by its destination port, or for
    /// an ICMP error by the source port of the header it quotes.
    fn ipv4_owner(&self, bytes: &[u8]) -> Option<usize> {
        let packet = ipv4::Header::parse(bytes).ok()?;
        if packet.header.fragment_offset != 0 {
            return None;
        }
        if let Some(protocol) = Protocol::of(packet.header.protocol) {
            let (_, destination) = ports(packet.payload)?;
            return self.owner(protocol, destination);
        }
        if packet.header.protocol != ipv4::protocol::ICMP {
            return None;
        }
        let message = icmpv4::Header::parse(packet.payload).ok()?;
        if !matches!(
            message.header.kind,
            icmpv4::kind::DESTINATION_UNREACHABLE | icmpv4::kind::TIME_EXCEEDED
        ) {
            return None;
        }
        let quoted = quoted_header(message.body)?;
        let protocol = Protocol::of(quoted.0)?;
        let (source, _) = ports(quoted.1)?;
        self.owner(protocol, source)
    }

    /// Where an IPv6 packet to the machine goes: by its destination port, or for an error by
    /// the source port of the header it quotes; an answer to somebody's Neighbor
    /// Solicitation to everybody, since the units ask in the machine's name.
    fn ipv6_target(&self, bytes: &[u8]) -> FromWire {
        let Ok(packet) = ipv6::Header::parse(bytes) else {
            return FromWire::Eth0;
        };
        let Ok(upper) = ipv6::upper_layer(packet.header.next_header, packet.payload) else {
            return FromWire::Eth0;
        };
        if upper.fragment.is_some_and(|fragment| fragment.offset != 0) {
            return FromWire::Eth0;
        }
        if upper.protocol == ipv6::next_header::ICMPV6
            && upper.bytes.first() == Some(&icmpv6::kind::NEIGHBOR_ADVERTISEMENT)
        {
            return FromWire::Eth0AndEveryUnit;
        }
        self.ipv6_owner(&packet.header, &upper)
            .map_or(FromWire::Eth0, FromWire::Unit)
    }

    /// The unit an IPv6 packet's upper layer belongs to.
    fn ipv6_owner(&self, header: &ipv6::Header, upper: &ipv6::UpperLayer<'_>) -> Option<usize> {
        if let Some(protocol) = Protocol::of(upper.protocol) {
            let (_, destination) = ports(upper.bytes)?;
            return self.owner(protocol, destination);
        }
        if upper.protocol != ipv6::next_header::ICMPV6 {
            return None;
        }
        let message =
            icmpv6::Message::parse(upper.bytes, header.source, header.destination).ok()?;
        if !matches!(
            message.kind,
            icmpv6::kind::DESTINATION_UNREACHABLE
                | icmpv6::kind::PACKET_TOO_BIG
                | icmpv6::kind::TIME_EXCEEDED
                | icmpv6::kind::PARAMETER_PROBLEM
        ) {
            return None;
        }
        // Four bytes the error's kind gives a meaning, then the packet, cut short: a unit
        // sends no extension header, so its flow's ports follow the fixed one.
        let quoted = message.body.get(4..)?;
        if quoted.first()? >> 4 != 6 {
            return None;
        }
        let protocol = Protocol::of(*quoted.get(6)?)?;
        let (source, _) = ports(quoted.get(ipv6::HEADER_LEN..)?)?;
        self.owner(protocol, source)
    }

    /// Whether unit `unit`'s frame may go to the wire, while `lease` is what addresses the
    /// machine has (none of a family, and nothing of it goes).
    pub fn from_unit(
        &self,
        unit: usize,
        frame: &[u8],
        lease: impl Into<Held>,
    ) -> Result<(), Dropped> {
        let lease = lease.into();
        let declared = self
            .units
            .get(unit)
            .copied()
            .flatten()
            .ok_or(Dropped::NoLease)?;
        if lease == Held::default() {
            return Err(Dropped::NoLease);
        }
        let (header, payload) = ethernet::Header::parse(frame).map_err(|_| Dropped::Kind)?;
        if header.source != self.wire {
            return Err(Dropped::SourceMac);
        }
        if header.vlan.is_some() {
            return Err(Dropped::Kind);
        }
        let four = lease.four.ok_or(Dropped::NoLease);
        match header.ethertype {
            ethertype::ARP => self.unit_arp(payload, four?),
            ethertype::IPV4 => unit_ipv4(&declared, payload, four?),
            ethertype::IPV6 => {
                let six = lease.six.ok_or(Dropped::NoLease)?;
                self.unit_ipv6(&declared, payload, six)
            }
            _ => Err(Dropped::Kind),
        }
    }

    /// A unit's ARP: a request in the machine's name alone.
    fn unit_arp(&self, bytes: &[u8], address: Address) -> Result<(), Dropped> {
        let packet = arp::Packet::parse(bytes).map_err(|_| Dropped::Kind)?;
        if packet.operation != arp::Operation::Request
            || packet.sender_mac != self.wire
            || packet.sender_ip != address
        {
            return Err(Dropped::Arp);
        }
        Ok(())
    }

    /// A unit's IPv6: from the machine's address, TCP or UDP from its own port, never
    /// DHCPv6's; or a Neighbor Solicitation in the machine's name.
    fn unit_ipv6(
        &self,
        declared: &Declared,
        bytes: &[u8],
        address: six::Address,
    ) -> Result<(), Dropped> {
        let packet = ipv6::Header::parse(bytes).map_err(|_| Dropped::Kind)?;
        let header = packet.header;
        if header.source != address {
            return Err(Dropped::SourceAddress);
        }
        if header.next_header == ipv6::next_header::ICMPV6 {
            return self.unit_solicitation(&header, packet.payload);
        }
        // The fixed header alone: an extension header is a next header of neither protocol.
        let protocol = Protocol::of(header.next_header).ok_or(Dropped::Kind)?;
        let (source, destination) = ports(packet.payload).ok_or(Dropped::Kind)?;
        let dhcp = protocol == Protocol::Udp
            && (matches!(source, six::CLIENT_PORT | six::SERVER_PORT)
                || matches!(destination, six::CLIENT_PORT | six::SERVER_PORT));
        if dhcp || !declared.holds(protocol, source) {
            return Err(Dropped::Port);
        }
        Ok(())
    }

    /// A unit's ICMPv6: a Neighbor Solicitation, and in the wire's MAC's name if it names
    /// one.
    fn unit_solicitation(&self, header: &ipv6::Header, bytes: &[u8]) -> Result<(), Dropped> {
        let message = icmpv6::Message::parse(bytes, header.source, header.destination)
            .map_err(|_| Dropped::Kind)?;
        let Ok(Some(ndp::Ndp::NeighborSolicitation { target, options })) =
            ndp::Ndp::parse(&message)
        else {
            return Err(Dropped::Kind);
        };
        // To the one asked about, or to the group its address names.
        let [.., x, y, z] = target;
        let group = [0xFF, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0xFF, x, y, z];
        let to = header.destination;
        if header.hop_limit != 255 || (to != target && to != group) {
            return Err(Dropped::Kind);
        }
        // Every option, not the first: a reader may take another.
        let named = options.iter().all(|option| {
            option.kind == ndp::option_kind::SOURCE_LINK_LAYER && option.data == self.wire
        });
        if named { Ok(()) } else { Err(Dropped::Arp) }
    }

    /// Whether a frame from `eth0` may go to the wire: not if it speaks from a unit's port.
    pub fn from_eth0(&self, frame: &[u8]) -> Result<(), Dropped> {
        let Ok((header, payload)) = ethernet::Header::parse(frame) else {
            return Ok(());
        };
        if to_metadata(header.ethertype, payload) {
            return Err(Dropped::Metadata);
        }
        let spoken = match header.ethertype {
            ethertype::IPV4 => ipv4_source(payload),
            ethertype::IPV6 => ipv6_source(payload)?,
            _ => None,
        };
        match spoken {
            Some((protocol, source)) if self.owner(protocol, source).is_some() => {
                Err(Dropped::UnitsPort)
            }
            _ => Ok(()),
        }
    }
}

/// A unit's IPv4: from the lease's address, TCP or UDP from its own port, never DHCP's.
fn unit_ipv4(declared: &Declared, bytes: &[u8], address: Address) -> Result<(), Dropped> {
    let packet = ipv4::Header::parse(bytes).map_err(|_| Dropped::Kind)?;
    if packet.header.source != address {
        return Err(Dropped::SourceAddress);
    }
    if packet.header.fragment_offset != 0 {
        return Err(Dropped::Kind);
    }
    let protocol = Protocol::of(packet.header.protocol).ok_or(Dropped::Kind)?;
    let (source, destination) = ports(packet.payload).ok_or(Dropped::Kind)?;
    let dhcp =
        protocol == Protocol::Udp && (matches!(source, 67 | 68) || matches!(destination, 67 | 68));
    if dhcp || !declared.holds(protocol, source) {
        return Err(Dropped::Port);
    }
    Ok(())
}

/// Whether a packet goes to a cloud's metadata service and is not surely DNS. The address is
/// read from its place in the header alone, so that a header that does not parse is no way by.
fn to_metadata(kind: u16, bytes: &[u8]) -> bool {
    match kind {
        ethertype::IPV4 => {
            bytes.get(16..20) == Some(&METADATA[..])
                && !ipv4::Header::parse(bytes).is_ok_and(|packet| {
                    packet.header.fragment_offset == 0
                        && Protocol::of(packet.header.protocol).is_some()
                        && ports(packet.payload).is_some_and(|(_, to)| to == DNS)
                })
        }
        ethertype::IPV6 => METADATA_SIX
            .iter()
            .any(|address| bytes.get(24..40) == Some(&address[..])),
        _ => false,
    }
}

/// The protocol and source port an IPv4 packet speaks from, if it says one.
fn ipv4_source(bytes: &[u8]) -> Option<(Protocol, u16)> {
    let packet = ipv4::Header::parse(bytes).ok()?;
    if packet.header.fragment_offset != 0 {
        return None;
    }
    let protocol = Protocol::of(packet.header.protocol)?;
    Some((protocol, ports(packet.payload)?.0))
}

/// The same of an IPv6 packet, behind any extension headers. One that hides what it speaks
/// from is refused: a chain that is not walked to its end, and TCP or UDP cut before its
/// ports, whose rest a later fragment would bring.
fn ipv6_source(bytes: &[u8]) -> Result<Option<(Protocol, u16)>, Dropped> {
    let packet = ipv6::Header::parse(bytes).map_err(|_| Dropped::Kind)?;
    let upper =
        ipv6::upper_layer(packet.header.next_header, packet.payload).map_err(|_| Dropped::Kind)?;
    // A later fragment: its first one was held to this.
    if upper.fragment.is_some_and(|fragment| fragment.offset != 0) {
        return Ok(None);
    }
    let Some(protocol) = Protocol::of(upper.protocol) else {
        return Ok(None);
    };
    let (source, _) = ports(upper.bytes).ok_or(Dropped::Kind)?;
    Ok(Some((protocol, source)))
}

/// The source and destination ports at the start of a TCP or UDP header.
fn ports(bytes: &[u8]) -> Option<(u16, u16)> {
    let source = u16::from_be_bytes(bytes.get(..2)?.try_into().ok()?);
    let destination = u16::from_be_bytes(bytes.get(2..4)?.try_into().ok()?);
    Some((source, destination))
}

/// The protocol and transport bytes of the IPv4 header an ICMP error quotes.
fn quoted_header(body: &[u8]) -> Option<(u8, &[u8])> {
    let first = *body.first()?;
    if first >> 4 != 4 {
        return None;
    }
    let length = usize::from(first & 0x0F).checked_mul(4)?;
    if length < ipv4::MIN_HEADER_LEN {
        return None;
    }
    let protocol = *body.get(9)?;
    Some((protocol, body.get(length..)?))
}
