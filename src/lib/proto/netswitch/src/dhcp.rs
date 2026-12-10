//! A DHCPv4 message as `netd` reads it from a frame, to follow the Linux side's lease
//! (`docs/microkernel/NATIVE-SERVICES-NET.md` §5).
//!
//! The frame is read whole: Ethernet (untagged), IPv4 (no fragment, its header checksum
//! checked by `ferrix-netwire`), UDP between ports 67 and 68 (its checksum checked when the
//! sender set one), then the BOOTP fixed fields and the options after the magic cookie
//! (RFC 2131 §2, options RFC 2132). Only what the lease needs is kept; every length is
//! checked before it is read, and no option is read past the message's end.
//!
//! What it refuses, by answering `None`: a frame that is not that; a message whose options
//! overload `sname` or `file` (option 52), which the Linux client reads and this reader does
//! not, so that `netd` adopts nothing rather than read the message differently (it fails
//! closed: a service then has no address, never a wrong one); more than [`MAX_OPTIONS`]
//! option instances; an option running past the end; a hardware address that is not
//! Ethernet's six bytes. Options split into several instances are joined (RFC 3396), as the
//! Linux client joins them, up to each kept option's own bound.

use ferrix_netwire::checksum::Pseudo;
use ferrix_netwire::{ethernet, ipv4, udp};

use crate::Mac;

/// The port a server listens on.
pub const SERVER_PORT: u16 = 67;
/// The port a client listens on.
pub const CLIENT_PORT: u16 = 68;
/// The most option instances read in one message.
pub const MAX_OPTIONS: usize = 64;
/// The most name servers kept.
pub const MAX_DNS: usize = 4;

/// The magic cookie at offset 236.
const MAGIC: [u8; 4] = [0x63, 0x82, 0x53, 0x63];
/// Bytes before the options.
const FIXED: usize = 240;
/// The IPv4 EtherType.
const ETHERTYPE_IPV4: u16 = 0x0800;

/// The message types (option 53) the lease follows.
pub mod kind {
    /// A client asks for an address, renews or rebinds.
    pub const REQUEST: u8 = 3;
    /// A client found its address in use.
    pub const DECLINE: u8 = 4;
    /// A server gives the address.
    pub const ACK: u8 = 5;
    /// A server refuses.
    pub const NAK: u8 = 6;
    /// A client gives the address back.
    pub const RELEASE: u8 = 7;
}

/// The option codes read.
mod option {
    pub(super) const PAD: u8 = 0;
    pub(super) const NETMASK: u8 = 1;
    pub(super) const ROUTER: u8 = 3;
    pub(super) const DNS: u8 = 6;
    pub(super) const REQUESTED: u8 = 50;
    pub(super) const LEASE: u8 = 51;
    pub(super) const OVERLOAD: u8 = 52;
    pub(super) const KIND: u8 = 53;
    pub(super) const SERVER: u8 = 54;
    pub(super) const END: u8 = 255;
}

/// An IPv4 address.
pub type Address = [u8; 4];

/// The frame's IP and UDP around the message.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Around {
    /// The Ethernet source.
    pub source_mac: Mac,
    /// The IPv4 source address.
    pub source: Address,
    /// The IPv4 destination address.
    pub destination: Address,
    /// Whether the message went client to server (ports 68 to 67), else server to client.
    pub to_server: bool,
}

/// What a DHCP message says that a lease needs.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Message {
    /// `op`: 1 from a client, 2 from a server.
    pub op: u8,
    /// The transaction id.
    pub xid: u32,
    /// `ciaddr`.
    pub ciaddr: Address,
    /// `yiaddr`.
    pub yiaddr: Address,
    /// `chaddr`'s first six bytes.
    pub chaddr: Mac,
    /// Option 53.
    pub kind: Option<u8>,
    /// Option 54.
    pub server: Option<Address>,
    /// Option 50.
    pub requested: Option<Address>,
    /// Option 51, in seconds.
    pub lease: Option<u32>,
    /// Option 1.
    pub netmask: Option<Address>,
    /// Option 3's first router.
    pub router: Option<Address>,
    /// Option 6's first [`MAX_DNS`] servers.
    pub dns: [Address; MAX_DNS],
    /// How many of `dns` are set.
    pub dns_count: usize,
}

/// Read the DHCP message a frame carries, with what is around it, or `None`.
#[must_use]
pub fn read_frame(frame: &[u8]) -> Option<(Around, Message)> {
    let (ethernet, payload) = ethernet::Header::parse(frame).ok()?;
    if ethernet.vlan.is_some() || ethernet.ethertype != ETHERTYPE_IPV4 {
        return None;
    }
    let packet = ipv4::Header::parse(payload).ok()?;
    let header = packet.header;
    if header.protocol != ipv4::protocol::UDP || header.is_fragment() {
        return None;
    }
    let pseudo = Pseudo::V4 {
        source: header.source,
        destination: header.destination,
    };
    let datagram = udp::Header::parse(packet.payload, pseudo).ok()?;
    let ports = (
        datagram.header.source_port,
        datagram.header.destination_port,
    );
    let to_server = match ports {
        (CLIENT_PORT, SERVER_PORT) => true,
        (SERVER_PORT, CLIENT_PORT) => false,
        _ => return None,
    };
    let message = read_message(datagram.payload)?;
    let around = Around {
        source_mac: ethernet.source,
        source: header.source,
        destination: header.destination,
        to_server,
    };
    Some((around, message))
}

/// Read a DHCP message's bytes (the UDP payload), or `None`.
#[must_use]
pub fn read_message(bytes: &[u8]) -> Option<Message> {
    let fixed = bytes.get(..FIXED)?;
    let (htype, hlen) = (*fixed.get(1)?, *fixed.get(2)?);
    if htype != 1 || hlen != 6 || fixed.get(236..240)? != MAGIC {
        return None;
    }
    let mut message = Message {
        op: *fixed.first()?,
        xid: u32::from_be_bytes(array(fixed, 4)?),
        ciaddr: array(fixed, 12)?,
        yiaddr: array(fixed, 16)?,
        chaddr: array(fixed, 28)?,
        ..Message::default()
    };
    let mut joined = Joined::default();
    let mut walk = bytes.get(FIXED..)?;
    let mut seen = 0_usize;
    while let Some((&code, rest)) = walk.split_first() {
        match code {
            option::PAD => {
                walk = rest;
                continue;
            }
            option::END => break,
            _ => {}
        }
        seen = seen.checked_add(1)?;
        if seen > MAX_OPTIONS {
            return None;
        }
        let (&length, rest) = rest.split_first()?;
        let value = rest.get(..usize::from(length))?;
        walk = rest.get(usize::from(length)..)?;
        if code == option::OVERLOAD {
            return None;
        }
        joined.add(code, value);
    }
    joined.fill(&mut message);
    Some(message)
}

/// Four or six bytes at `at`.
fn array<const N: usize>(bytes: &[u8], at: usize) -> Option<[u8; N]> {
    bytes.get(at..at.checked_add(N)?)?.try_into().ok()
}

/// One kept option's bytes, joined across its instances (RFC 3396), up to `N`.
#[derive(Clone, Copy, Debug)]
struct Kept<const N: usize> {
    bytes: [u8; N],
    length: usize,
    present: bool,
}

impl<const N: usize> Default for Kept<N> {
    fn default() -> Self {
        Kept {
            bytes: [0; N],
            length: 0,
            present: false,
        }
    }
}

impl<const N: usize> Kept<N> {
    /// Append `value`; past `N`, the rest is not kept (the leading bytes are what is read).
    fn add(&mut self, value: &[u8]) {
        self.present = true;
        for &byte in value {
            if let Some(slot) = self.bytes.get_mut(self.length) {
                *slot = byte;
                self.length = self.length.saturating_add(1);
            }
        }
    }

    /// The bytes joined, when the option was present.
    fn value(&self) -> Option<&[u8]> {
        self.present
            .then(|| self.bytes.get(..self.length))
            .flatten()
    }
}

/// The options a lease reads, joined.
#[derive(Clone, Copy, Debug, Default)]
struct Joined {
    kind: Kept<1>,
    server: Kept<4>,
    requested: Kept<4>,
    lease: Kept<4>,
    netmask: Kept<4>,
    router: Kept<4>,
    dns: Kept<{ 4 * MAX_DNS }>,
}

impl Joined {
    /// One instance of `code`: kept if the lease reads it, skipped otherwise.
    fn add(&mut self, code: u8, value: &[u8]) {
        match code {
            option::KIND => self.kind.add(value),
            option::SERVER => self.server.add(value),
            option::REQUESTED => self.requested.add(value),
            option::LEASE => self.lease.add(value),
            option::NETMASK => self.netmask.add(value),
            option::ROUTER => self.router.add(value),
            option::DNS => self.dns.add(value),
            _ => {}
        }
    }

    /// Into `message`: a fixed-length option of the wrong length is read as absent.
    fn fill(&self, message: &mut Message) {
        message.kind = self.kind.value().and_then(|v| v.first().copied());
        message.server = exact(self.server.value());
        message.requested = exact(self.requested.value());
        message.lease = exact(self.lease.value()).map(u32::from_be_bytes);
        message.netmask = exact(self.netmask.value());
        message.router = self
            .router
            .value()
            .and_then(|v| v.get(..4))
            .and_then(|v| v.try_into().ok());
        if let Some(servers) = self.dns.value() {
            let (whole, _) = servers.as_chunks::<4>();
            for (slot, server) in message.dns.iter_mut().zip(whole) {
                *slot = *server;
                message.dns_count = message.dns_count.saturating_add(1);
            }
        }
    }
}

/// Four bytes, exactly.
fn exact(value: Option<&[u8]>) -> Option<[u8; 4]> {
    value.filter(|v| v.len() == 4)?.try_into().ok()
}

/// The prefix length of `mask`, or `None` for a mask whose ones are not contiguous.
#[must_use]
pub fn prefix_of(mask: Address) -> Option<u8> {
    let bits = u32::from_be_bytes(mask);
    let ones = bits.leading_ones();
    if bits.checked_shl(ones).unwrap_or(0) != 0 {
        return None;
    }
    u8::try_from(ones).ok()
}
