//! The net core: everything a host needs between a socket and an interface.
//!
//! One value holds the interfaces, the routes, the neighbour cache and every
//! socket. It has no clock, no lock and no device: frames and a time go in,
//! frames come out, and the kernel is what gives it a lock, a timer and a
//! driver. That is the same shape `src/lib/network/nettcp` has and for the same reason --
//! it is the shape `cargo test` can drive.
//!
//! # The loopback is inside
//!
//! A packet routed to the loopback interface is not handed out; it goes back
//! into the input path on the next turn of [`Stack::poll_transmit`]. A caller
//! that never asks for a frame therefore never delivers one to itself, which
//! is why the poll loop is the thing to drive rather than the receive path.

use alloc::collections::{BTreeMap, VecDeque};
use alloc::vec::Vec;

use ferrix_kmem::{Charge, boxed_footprint};
use ferrix_nettcp::Connection;

use crate::addr::{Endpoint, IpAddress, Ipv4, Ipv6};
use crate::iface::{Address, Interface, Medium};
use crate::neighbor::Neighbors;
use crate::ports;
use crate::rand::Random;
use crate::reassembly::Reassembler;
use crate::route::{Origin, Route, Routes};
use crate::secret::{Purpose, Secret};
use crate::socket::{
    DatagramSocket, Error, Family, ListenSocket, RawSocket, Readiness, Shutdown, Socket, SocketId,
    StreamSocket,
};

/// Milliseconds on the stack's clock.
pub type Millis = u64;

/// A frame the stack wants put on an interface.
#[derive(Clone, Debug)]
pub struct Outgoing {
    /// Which interface it goes out of.
    pub interface: u32,
    /// The bytes: a complete Ethernet frame, or a bare IP packet on a
    /// loopback.
    pub frame: Vec<u8>,
}

/// A complete raw frame, or an owned IP datagram and its deferred
/// Ethernet header. Loopback always uses the raw representation.
#[derive(Clone, Debug)]
pub(crate) struct Pending {
    pub(crate) packet: Outgoing,
    pub(crate) header: Option<[u8; ferrix_netwire::ethernet::HEADER_LEN]>,
}

impl From<Outgoing> for Pending {
    fn from(packet: Outgoing) -> Self {
        Self {
            packet,
            header: None,
        }
    }
}

/// What the stack is built with.
#[derive(Clone, Copy, Debug)]
pub struct Config {
    /// How many bytes of payload a datagram socket holds by default.
    pub datagram_capacity: usize,
    /// What a TCP connection is built with.
    pub tcp: ferrix_nettcp::Config,
    /// The hop limit outgoing packets carry.
    pub hop_limit: u8,
    /// How many connections no program holds may wait out `TIME-WAIT`: one
    /// more, and the one nearest its end goes. Linux's `tcp_max_tw_buckets`.
    pub most_resting: usize,
    /// How many connections no program holds may still wait for their peer, to
    /// take what was sent or to close: one more, and the one opened first is
    /// reset. Linux's `tcp_max_orphans`.
    pub most_closing: usize,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            datagram_capacity: 212_992,
            tcp: ferrix_nettcp::Config::default(),
            hop_limit: 64,
            most_resting: 4_096,
            most_closing: 1_024,
        }
    }
}

/// What the whole stack has seen, for `/proc/net/snmp` and for a boot check.
#[derive(Clone, Copy, Debug, Default)]
pub struct Counters {
    /// Packets that arrived and were understood.
    pub delivered: u64,
    /// Packets dropped because nothing was listening.
    pub no_socket: u64,
    /// TCP segments without a matching connection or listener.
    pub tcp_unmatched: u64,
    /// Connection requests dropped because the listener's program had not
    /// taken the connections it has.
    pub tcp_backlog: u64,
    /// Requests answered with a SYN cookie, connections made of one, and
    /// segments that acknowledged none while they were about.
    pub cookies_sent: u64,
    /// See [`Counters::cookies_sent`].
    pub cookies_taken: u64,
    /// See [`Counters::cookies_sent`].
    pub cookies_refused: u64,
    /// TCP requests refused by resource accounting.
    pub tcp_charge: u64,
    /// UDP datagrams without a bound socket.
    pub udp_unbound: u64,
    /// Unmatched or ignored ICMP messages.
    pub icmp_unmatched: u64,
    /// Unhandled IP protocols.
    pub other_protocol: u64,
    /// Packets dropped because they were malformed.
    pub malformed: u64,
    /// Packets dropped because they were not for this host.
    pub not_ours: u64,
    /// Fragments that arrived.
    pub fragments: u64,
    /// Datagrams put back together.
    pub reassembled: u64,
    /// Connections accepted.
    pub accepted: u64,
    /// Connections this host started.
    pub connected: u64,
    /// Resets sent to a segment with nowhere to go.
    pub resets_sent: u64,
    /// Unreachable messages sent for a datagram with nowhere to go.
    pub unreachable_sent: u64,
    /// Resets, unreachables and echoes not sent, because the host they were
    /// for had been sent enough.
    pub answers_held: u64,
    /// Errors an unreachable message was carried back to a socket by.
    pub errors_reported: u64,
}

/// How many identification counters there are.
pub(crate) const IDENTIFICATIONS: usize = 64;

/// The net core.
#[derive(Debug)]
pub struct Stack {
    /// The interfaces, in the order they were added.
    pub(crate) interfaces: Vec<Interface>,
    /// The routing table.
    pub(crate) routes: Routes,
    /// The neighbour cache.
    pub(crate) neighbors: Neighbors,
    /// Every socket, by identifier, and which of them moved.
    pub(crate) sockets: crate::table::Table,
    /// Connections every program has let go of and that only wait out
    /// `TIME-WAIT` (`resting.rs`), apart from [`Stack::sockets`] because every
    /// tick walks that table.
    pub(crate) resting: BTreeMap<u32, Socket>,
    /// No connection in `resting` is due before this.
    pub(crate) rest_until: Option<Millis>,
    /// The packet sockets, which share identifiers with [`Stack::sockets`]
    /// and are kept apart because they have no IP address to be found by.
    pub(crate) packets: BTreeMap<u32, crate::packet::PacketSocket>,
    /// The next identifier to hand out.
    next_id: u32,
    /// The unpredictability initial sequence numbers and ports come from.
    pub(crate) random: Random,
    /// Frames waiting to go out.
    pub(crate) egress: VecDeque<Pending>,
    /// Fragments waiting for their siblings.
    pub(crate) reassembly: Reassembler,
    /// What the stack was built with.
    pub(crate) config: Config,
    /// The identifications of IPv4 datagrams that may be fragmented, counted
    /// apart for hosts that hash apart.
    pub(crate) ip_ids: [u16; IDENTIFICATIONS],
    /// Until when each count of answers is spent (`answers.rs`): none before
    /// the first answer. On the heap, since a stack is made on a kernel's own.
    pub(crate) answered: Vec<Millis>,
    /// The key of every number a stranger must not foretell.
    pub(crate) secret: Secret,
    /// When a SYN cookie last went out.
    pub(crate) cookies_at: Option<Millis>,
    /// What has been seen.
    pub(crate) counters: Counters,
    /// Ports no socket of this stack may hold: the ones native service units declare
    /// (`docs/microkernel/NATIVE-SERVICES-NET.md` §4), each `(protocol, first, last)` with
    /// 6 for TCP and 17 for UDP. Empty unless the stack is told them, as under `present`.
    pub(crate) reserved: Vec<(u8, u16, u16)>,
}

impl Default for Stack {
    fn default() -> Stack {
        Stack::new(Config::default())
    }
}

impl Stack {
    /// A stack with a loopback interface, up, and its two routes.
    #[must_use]
    pub fn new(config: Config) -> Stack {
        let mut stack = Stack {
            interfaces: Vec::new(),
            routes: Routes::new(),
            neighbors: Neighbors::new(),
            sockets: crate::table::Table::default(),
            resting: BTreeMap::new(),
            rest_until: None,
            packets: BTreeMap::new(),
            next_id: 1,
            random: Random::new(0),
            egress: VecDeque::new(),
            reassembly: Reassembler::new(),
            config,
            ip_ids: [0; IDENTIFICATIONS],
            answered: Vec::new(),
            secret: Secret::default(),
            cookies_at: None,
            counters: Counters::default(),
            reserved: Vec::new(),
        };
        let loopback = Interface::loopback(1);
        stack.interfaces.push(loopback);
        stack.add_local_routes(1);
        stack
    }

    /// The stack of a network namespace made after the first: its loopback is
    /// there and down, with no address and no route, and it reassembles at
    /// most [`crate::reassembly::NAMESPACE_BYTES`] (`docs/NETNS.md` 2.2).
    #[must_use]
    pub fn new_namespace(config: Config) -> Stack {
        let mut stack = Stack::new(config);
        stack.interfaces.clear();
        stack.routes = Routes::new();
        stack.interfaces.push(Interface::loopback_down(1));
        stack.reassembly = Reassembler::with_limit(crate::reassembly::NAMESPACE_BYTES);
        stack
    }

    /// Reserve `spans` (protocol 6 or 17, first and last port): no socket of this stack
    /// binds one, by name (`AddressInUse`, as when another socket holds it) or by an
    /// implicit choice (NATIVE-SERVICES-NET.md §4, NET.6). Replaces what was reserved.
    ///
    /// # Errors
    ///
    /// [`Error::NoMemory`] for a list that does not fit.
    pub fn reserve_ports(
        &mut self,
        spans: impl Iterator<Item = (u8, u16, u16)>,
    ) -> Result<(), Error> {
        let mut reserved = Vec::new();
        for span in spans {
            reserved.try_reserve(1).map_err(|_| Error::NoMemory)?;
            // NOALLOC: the room is made by try_reserve just above.
            reserved.push(span);
        }
        self.reserved = reserved;
        Ok(())
    }

    /// Seed the generator that chooses initial sequence numbers and ephemeral
    /// ports, for a test: a stack on a network takes [`Stack::seed_secret`].
    /// A stack that is never seeded is deterministic and says so in
    /// [`crate::rand`].
    pub fn seed(&mut self, seed: u64) {
        self.random = Random::new(seed);
        let (low, high) = (self.random.next_u64(), self.random.next_u64());
        self.secret = Secret::new((u128::from(low) | (u128::from(high) << 64)).to_le_bytes());
    }

    /// Seed the stack from random bytes nobody else has, which a stack on a
    /// network needs: sequence numbers, SYN cookies and timestamps are only as
    /// hard to foretell as these. The key and the generator take bytes of their
    /// own, so that no number of one is ever a number of the other.
    pub fn seed_secret(&mut self, bytes: &[u8; 32]) {
        let (key, rest) = bytes.split_at(16);
        let half = |from: &[u8]| {
            let mut to = [0; 16];
            to.copy_from_slice(from);
            to
        };
        self.secret = Secret::new(half(key));
        self.random = Random::keyed(half(rest));
    }

    /// The first sequence number of a connection (RFC 6528): a clock, so that
    /// one between the same ends begins past the last, plus a number of theirs.
    pub(crate) fn first_sequence(
        &self,
        local: Endpoint,
        remote: Endpoint,
        now: Millis,
    ) -> ferrix_nettcp::SeqNumber {
        let ends = self.secret.number(Purpose::Sequence, local, remote, [0; 2]) as u32;
        ferrix_nettcp::SeqNumber(ends.wrapping_add((now as u32).wrapping_mul(250)))
    }

    /// Where the timestamps between two ends start.
    pub(crate) fn stamp_offset(&self, local: Endpoint, remote: Endpoint) -> u32 {
        self.secret.number(Purpose::Stamp, local, remote, [0; 2]) as u32
    }

    /// What has been seen.
    #[must_use]
    pub const fn counters(&self) -> Counters {
        self.counters
    }

    /// How many bytes of half-arrived datagrams are being held, which a fuzz
    /// target holds to its ceiling.
    #[must_use]
    pub const fn reassembly_held(&self) -> usize {
        self.reassembly.held()
    }

    // ---------------------------------------------------------------- links

    /// Add an interface and answer the index it was given.
    pub fn add_interface(&mut self, mut interface: Interface) -> u32 {
        let index = self
            .interfaces
            .iter()
            .map(|existing| existing.index)
            .max()
            .unwrap_or(0)
            + 1;
        interface.index = index;
        self.interfaces.push(interface);
        index
    }

    /// Every interface.
    #[must_use]
    pub fn interfaces(&self) -> &[Interface] {
        &self.interfaces
    }

    /// The interface with that index.
    #[must_use]
    pub fn interface(&self, index: u32) -> Option<&Interface> {
        self.interfaces
            .iter()
            .find(|interface| interface.index == index)
    }

    /// The interface with that index, to change.
    pub fn interface_mut(&mut self, index: u32) -> Option<&mut Interface> {
        self.interfaces
            .iter_mut()
            .find(|interface| interface.index == index)
    }

    /// Take an interface away, with its routes and everything the neighbour
    /// cache learned over it.
    ///
    /// Answers whether there was one. A socket bound to one of its addresses
    /// is left alone: it keeps its name and stops receiving, which is what a
    /// program sees when a cable is pulled.
    pub fn remove_interface(&mut self, index: u32) -> bool {
        self.detach_interface(index).is_some()
    }

    /// Take an interface out of the stack and hand it back, with its routes
    /// and what the neighbour cache learned over it gone: the first half of
    /// moving it to another stack ([`Stack::attach_interface`]). Its addresses
    /// stay on it.
    pub fn detach_interface(&mut self, index: u32) -> Option<Interface> {
        let at = self
            .interfaces
            .iter()
            .position(|interface| interface.index == index)?;
        let interface = self.interfaces.remove(at);
        self.routes.remove_interface(index);
        self.neighbors.remove_interface(index);
        self.egress
            .retain(|outgoing| outgoing.packet.interface != index);
        Some(interface)
    }

    /// Put an interface taken from a stack into this one, under the next free
    /// index, and answer the index. Its name must be free here. Its routes
    /// are not restored: a route named an index of the other stack, and what
    /// an address implies is added.
    ///
    /// # Errors
    ///
    /// [`Error::AddressInUse`] when an interface of this stack has its name.
    pub fn attach_interface(&mut self, interface: Interface) -> Result<u32, Error> {
        if self.interface_by_name(interface.name.as_bytes()).is_some() {
            return Err(Error::AddressInUse);
        }
        let up = interface.is_up();
        let index = self.add_interface(interface);
        if up {
            self.add_local_routes(index);
        }
        Ok(index)
    }

    /// Give an interface another name.
    ///
    /// # Errors
    ///
    /// [`Error::NoDevice`] for an index that is not here,
    /// [`Error::AddressInUse`] for a name another interface has.
    pub fn rename_interface(&mut self, index: u32, name: &[u8]) -> Result<(), Error> {
        let name = crate::iface::Name::new(name);
        if self
            .interfaces
            .iter()
            .any(|each| each.index != index && each.name == name)
        {
            return Err(Error::AddressInUse);
        }
        self.interface_mut(index).ok_or(Error::NoDevice)?.name = name;
        Ok(())
    }

    /// How many addresses the interfaces hold between them.
    #[must_use]
    pub fn address_count(&self) -> usize {
        self.interfaces
            .iter()
            .map(|interface| interface.addresses.len())
            .sum()
    }

    /// The heap the tables hold that a program's own calls did not each pay
    /// for: interfaces and their addresses, routes, the neighbour cache with
    /// the packets it holds back, the counts of answers, and fragments waiting
    /// for their siblings.
    /// Sockets are charged when they are made and are not counted here. What
    /// a namespace's owner is charged for (`docs/NETNS.md` section 5).
    #[must_use]
    pub fn footprint(&self) -> usize {
        let interfaces = self.interfaces.iter().fold(0_usize, |total, interface| {
            total.saturating_add(size_of::<Interface>()).saturating_add(
                interface
                    .addresses
                    .capacity()
                    .saturating_mul(size_of::<Address>()),
            )
        });
        let routes = self
            .routes
            .entries()
            .len()
            .saturating_mul(size_of::<Route>());
        interfaces
            .saturating_add(routes)
            .saturating_add(self.neighbors.footprint())
            .saturating_add(self.answered.capacity().saturating_mul(size_of::<Millis>()))
            .saturating_add(self.reassembly.held())
    }

    /// Give up what was learned rather than configured, and the fragments
    /// held: a namespace that cannot pay for them drops them, as a host under
    /// memory pressure does. Interfaces, addresses and routes stay.
    pub fn shed(&mut self) {
        self.reassembly.flush();
        self.neighbors.shed();
    }

    /// The interface with that name.
    #[must_use]
    pub fn interface_by_name(&self, name: &[u8]) -> Option<&Interface> {
        self.interfaces
            .iter()
            .find(|interface| interface.name.as_bytes() == name)
    }

    /// Give an interface an address, and add the on-link route that follows.
    pub fn add_address(&mut self, index: u32, address: Address) -> Result<(), Error> {
        let interface = self
            .interface_mut(index)
            .ok_or(Error::AddressNotAvailable)?;
        interface.add_address(address);
        self.add_local_routes(index);
        Ok(())
    }

    /// Take an address away, and the routes that came with it.
    pub fn remove_address(&mut self, index: u32, address: IpAddress) -> Result<(), Error> {
        let interface = self
            .interface_mut(index)
            .ok_or(Error::AddressNotAvailable)?;
        let held = |interface: &Interface| {
            let mut held = interface.addresses.iter().map(|held| held.cidr);
            held.find(|cidr| cidr.address() == address)
        };
        let prefix = held(interface).ok_or(Error::AddressNotAvailable)?;
        let _ = interface.remove_address(address);
        let v4 = address.is_v4();
        let others = interface
            .addresses
            .iter()
            .any(|held| held.cidr.address().is_v4() == v4);
        // The other family's routes stand on its own addresses. IPv6 routes go through a
        // link-local router, so they stand while any IPv6 address does.
        if others && !v4 {
            let _ = self.routes.remove(prefix, index, None);
        } else {
            self.routes.remove_family(index, v4);
        }
        self.add_local_routes(index);
        Ok(())
    }

    /// Bring an interface up or down. Taking one down drops its routes and
    /// everything the neighbour cache learned over it.
    ///
    /// A loopback owns its addresses only while it is up, as Linux's does:
    /// bringing one up that has none gives it `127.0.0.1/8` and `::1`, and
    /// taking it down takes them away. A virtual Ethernet end is not running
    /// until its peer is up too, which the kernel, who can see both ends, says.
    pub fn set_up(&mut self, index: u32, up: bool) -> Result<(), Error> {
        let interface = self
            .interface_mut(index)
            .ok_or(Error::AddressNotAvailable)?;
        let loopback = interface.medium == Medium::Loopback;
        let running = if matches!(interface.backing, crate::iface::Backing::Veth { .. }) {
            0
        } else {
            crate::iface::IFF_RUNNING
        };
        if up {
            interface.flags |= crate::iface::IFF_UP | running;
            if loopback {
                interface.flags |= crate::iface::IFF_RUNNING | crate::iface::IFF_LOWER_UP;
                if interface.addresses.is_empty() {
                    interface
                        .addresses
                        .extend_from_slice(&Interface::loopback_addresses());
                }
            }
        } else {
            interface.flags &= !(crate::iface::IFF_UP | crate::iface::IFF_RUNNING);
            if loopback {
                interface.flags &= !crate::iface::IFF_LOWER_UP;
                interface.addresses.clear();
            }
        }
        if up {
            self.add_local_routes(index);
        } else {
            self.routes.remove_interface(index);
            self.neighbors.remove_interface(index);
        }
        Ok(())
    }

    /// The on-link route each of an interface's addresses implies.
    fn add_local_routes(&mut self, index: u32) {
        let Some(interface) = self.interface(index) else {
            return;
        };
        let prefixes: Vec<_> = interface
            .addresses
            .iter()
            .map(|address| address.cidr)
            .collect();
        for cidr in prefixes {
            self.routes.add(Route {
                destination: cidr,
                gateway: None,
                interface: index,
                metric: 0,
                origin: Origin::Kernel,
            });
        }
    }

    /// The routing table.
    #[must_use]
    pub const fn routes(&self) -> &Routes {
        &self.routes
    }

    /// The routing table, to change.
    pub const fn routes_mut(&mut self) -> &mut Routes {
        &mut self.routes
    }

    /// The neighbour cache.
    #[must_use]
    pub const fn neighbors(&self) -> &Neighbors {
        &self.neighbors
    }

    /// The neighbour cache, to change.
    pub const fn neighbors_mut(&mut self) -> &mut Neighbors {
        &mut self.neighbors
    }

    // -------------------------------------------------------------- sockets

    /// Open a UDP socket.
    pub fn open_udp(&mut self, family: Family) -> SocketId {
        let socket = DatagramSocket::new(family, self.config.datagram_capacity);
        self.install_socket(Socket::Udp(socket))
    }

    /// Open an ICMP echo socket, which answers `ping` without privilege.
    pub fn open_icmp(&mut self, family: Family) -> SocketId {
        let socket = DatagramSocket::new(family, self.config.datagram_capacity);
        self.install_socket(Socket::Icmp(socket))
    }

    /// Open a raw socket for `protocol`, which receives a copy of every packet
    /// of that protocol this host takes in and sends packets of it.
    ///
    /// Whether the caller may is not the stack's question: Linux keeps raw
    /// sockets behind `CAP_NET_RAW`, and the kernel asks that before this.
    pub fn open_raw(&mut self, family: Family, protocol: u8) -> SocketId {
        let socket = RawSocket::new(family, protocol, self.config.datagram_capacity);
        self.install_socket(Socket::Raw(socket))
    }

    /// Open a TCP socket, which is neither connected nor listening yet.
    ///
    /// It is held as a listener with a backlog of zero until `connect` or
    /// `listen` decides which it is, because that is the one state a TCP
    /// socket has before either.
    pub fn open_tcp(&mut self, family: Family) -> SocketId {
        let address = unspecified(family);
        self.install_socket(Socket::Listen(ListenSocket {
            family,
            local: Endpoint::new(address, 0),
            backlog: 0,
            ready: VecDeque::new(),
            pending: Vec::new(),
            options: crate::socket::Options::default(),
            owner: ferrix_kmem::current(),
        }))
    }

    /// Put a socket in the table and answer its identifier.
    pub(crate) fn install_socket(&mut self, socket: Socket) -> SocketId {
        let id = self.allocate_id();
        let _ = self.sockets.put(id.0, socket);
        id
    }

    /// The next identifier no socket of either table holds.
    pub(crate) fn allocate_id(&mut self) -> SocketId {
        loop {
            let id = self.next_id;
            self.next_id = self.next_id.wrapping_add(1).max(1);
            if !self.sockets.contains_key(&id)
                && !self.resting.contains_key(&id)
                && !self.packets.contains_key(&id)
            {
                return SocketId(id);
            }
        }
    }

    /// The socket, if it is there.
    #[must_use]
    pub fn socket(&self, id: SocketId) -> Option<&Socket> {
        self.sockets.get(&id.0).or_else(|| self.resting.get(&id.0))
    }

    /// The socket, to change.
    pub fn socket_mut(&mut self, id: SocketId) -> Option<&mut Socket> {
        self.wake(id.0);
        self.sockets.get_mut(&id.0)
    }

    /// Every socket, for `/proc/net`.
    pub fn sockets(&self) -> impl Iterator<Item = (SocketId, &Socket)> {
        self.sockets
            .iter()
            .chain(&self.resting)
            .map(|(id, socket)| (SocketId(*id), socket))
    }

    /// Close a socket. A connected stream is reset unless it was closed
    /// cleanly first, which is what Linux does to an unread socket.
    pub fn close(&mut self, id: SocketId) {
        if self.packets.remove(&id.0).is_some() {
            self.sockets.moved.note(id.0);
            return;
        }
        let Some(socket) = self.sockets.remove(&id.0) else {
            return;
        };
        match socket {
            Socket::Stream(mut stream) => {
                stream.closing = true;
                let unread = stream.connection.receive_queued() > 0;
                if unread {
                    stream.connection.abort();
                } else {
                    stream.connection.close();
                }
                // Keep it until its close has been acknowledged, so the peer
                // sees a close rather than a connection that stopped
                // answering. `reap` takes it away when it reaches CLOSED.
                let _ = self.sockets.put(id.0, Socket::Stream(stream));
                self.detach_from_listeners(id);
                self.bound_closing();
            }
            Socket::Listen(listener) => {
                // Nobody will accept them now: reset each, and let `reap`
                // take it once it has closed, as it takes one a program let
                // go of. Left with its listener named and not closing, it
                // stayed in the table for good.
                for waiting in listener.ready.iter().chain(listener.pending.iter()) {
                    if let Some(Socket::Stream(stream)) = self.sockets.get_mut(&waiting.0) {
                        stream.connection.abort();
                        stream.closing = true;
                        stream.listener = None;
                    }
                }
            }
            Socket::Udp(_) | Socket::Icmp(_) | Socket::Raw(_) => {}
        }
    }

    /// Reset the connection opened first of those no program holds, where
    /// there are more than [`Config::most_closing`]. A client that never
    /// closes, or never takes what it asked for, costs its connection for a
    /// minute after the program is done with it, and nothing else counts them.
    fn bound_closing(&mut self) {
        let let_go = |socket: &Socket| {
            matches!(socket, Socket::Stream(stream)
                if stream.closing && !stream.connection.is_finished())
        };
        let mut closing = self.sockets.iter().filter(|(_, socket)| let_go(socket));
        let Some((&first, _)) = closing.next() else {
            return;
        };
        if closing.count() < self.config.most_closing {
            return;
        }
        if let Some(Socket::Stream(stream)) = self.sockets.get_mut(&first) {
            stream.connection.abort();
        }
    }

    /// Stop any listener from still counting `id` among its connections.
    fn detach_from_listeners(&mut self, id: SocketId) {
        self.sockets.each(|socket| {
            let Socket::Listen(listener) = socket else {
                return false;
            };
            let had = listener.ready.len();
            listener.ready.retain(|waiting| *waiting != id);
            listener.pending.retain(|waiting| *waiting != id);
            listener.ready.len() != had
        });
    }

    /// What the socket can do right now.
    #[must_use]
    pub fn readiness(&self, id: SocketId) -> Readiness {
        if let Some(packet) = self.packets.get(&id.0) {
            return packet.readiness();
        }
        self.socket(id)
            .map_or(Readiness::default(), Socket::readiness)
    }

    /// What the socket is bound to.
    #[must_use]
    pub fn local_endpoint(&self, id: SocketId) -> Option<Endpoint> {
        self.socket(id).map(Socket::local)
    }

    /// What the socket is connected to.
    #[must_use]
    pub fn remote_endpoint(&self, id: SocketId) -> Option<Endpoint> {
        self.socket(id).and_then(Socket::remote)
    }

    /// Bind a socket to an address and a port.
    pub fn bind(&mut self, id: SocketId, requested: Endpoint) -> Result<(), Error> {
        let family = self.sockets.get(&id.0).ok_or(Error::NoSocket)?.family();
        self.check_bind_address(family, requested.address)?;
        // A raw socket is bound to an address and never to a port, and may be
        // bound again: `raw_bind` only records the address.
        if let Some(Socket::Raw(raw)) = self.sockets.get_mut(&id.0) {
            raw.datagram.local = Endpoint::new(requested.address, 0);
            return Ok(());
        }
        let port = if requested.port == 0 {
            self.choose_port(id, family)?
        } else {
            if self.port_taken(id, family, requested) {
                return Err(Error::AddressInUse);
            }
            requested.port
        };
        let endpoint = Endpoint::new(requested.address, port);
        match self.sockets.get_mut(&id.0).ok_or(Error::NoSocket)? {
            Socket::Udp(socket) | Socket::Icmp(socket) => {
                if socket.local.port != 0 {
                    return Err(Error::AlreadyDone);
                }
                socket.local = endpoint;
            }
            Socket::Listen(listener) => {
                if listener.local.port != 0 {
                    return Err(Error::AlreadyDone);
                }
                listener.local = endpoint;
            }
            Socket::Stream(_) | Socket::Raw(_) => return Err(Error::AlreadyDone),
        }
        Ok(())
    }

    /// Whether an address may be bound: it has to be one of this host's, or
    /// the unspecified one.
    fn check_bind_address(&self, family: Family, address: IpAddress) -> Result<(), Error> {
        if address.is_unspecified() {
            return Ok(());
        }
        if address.is_v4() != matches!(family, Family::V4) {
            // An `AF_INET6` socket binding an IPv4-mapped address is the one
            // case where the families may differ, and `Endpoint` has already
            // been given the mapped form.
            if !matches!(family, Family::V6) {
                return Err(Error::Invalid);
            }
        }
        let owned = self
            .interfaces
            .iter()
            .any(|interface| interface.owns(address));
        if owned {
            Ok(())
        } else {
            Err(Error::AddressNotAvailable)
        }
    }

    /// Whether another socket of the same protocol already holds that port.
    ///
    /// `SO_REUSEADDR` on both the socket binding and the one already there
    /// lifts the conflict, which is what lets a server bind a particular
    /// address on a port a wildcard socket also holds -- unless the one there
    /// is listening. Linux's `inet_csk_bind_conflict` keeps a listening
    /// socket's port to it whatever `SO_REUSEADDR` says: a second listener on
    /// an overlapping address could take connections meant for the first.
    /// (`SO_REUSEPORT`, which would share it on purpose, is not offered.)
    fn port_taken(&self, id: SocketId, family: Family, endpoint: Endpoint) -> bool {
        let this = self.sockets.get(&id.0);
        let stream = matches!(this, Some(Socket::Listen(_) | Socket::Stream(_)));
        let icmp = matches!(this, Some(Socket::Icmp(_)));
        // A native service unit's port: never this stack's, bound by name or chosen.
        let protocol = if stream { 6 } else { 17 };
        if !icmp
            && self
                .reserved
                .iter()
                .any(|&(of, first, last)| of == protocol && (first..=last).contains(&endpoint.port))
        {
            return true;
        }
        let reusing = this.is_some_and(|socket| socket.options().reuse_address);
        self.sockets
            .iter()
            .chain(&self.resting)
            .any(|(other, socket)| {
                if *other == id.0 {
                    return false;
                }
                let same_protocol = match socket {
                    Socket::Listen(_) | Socket::Stream(_) => stream,
                    Socket::Icmp(_) => icmp,
                    Socket::Udp(_) => !stream && !icmp,
                    // A raw socket holds no port.
                    Socket::Raw(_) => false,
                };
                if !same_protocol || socket.family() != family {
                    return false;
                }
                let held = socket.local();
                if held.port != endpoint.port {
                    return false;
                }
                let overlaps = held.address.is_unspecified()
                    || endpoint.address.is_unspecified()
                    || held.address == endpoint.address;
                if !overlaps {
                    return false;
                }
                is_listening(socket) || !(reusing && socket.options().reuse_address)
            })
    }

    /// Whether another socket is listening on a port and address overlapping
    /// `endpoint`: what [`Stack::listen`] refuses, as Linux's
    /// `inet_csk_listen_start` does, for two sockets bound side by side under
    /// `SO_REUSEADDR` before either listened.
    fn listener_on(&self, id: SocketId, family: Family, endpoint: Endpoint) -> bool {
        self.sockets.iter().any(|(other, socket)| {
            let held = socket.local();
            *other != id.0
                && is_listening(socket)
                && socket.family() == family
                && held.port == endpoint.port
                && (held.address.is_unspecified()
                    || endpoint.address.is_unspecified()
                    || held.address == endpoint.address)
        })
    }

    /// A free ephemeral port for this socket.
    fn choose_port(&mut self, id: SocketId, family: Family) -> Result<u16, Error> {
        let mut random = self.random;
        let address = unspecified(family);
        let chosen = ports::choose(&mut random, |candidate| {
            self.port_taken(id, family, Endpoint::new(address, candidate))
        });
        self.random = random;
        chosen.ok_or(Error::AddressInUse)
    }

    /// Start listening. A backlog of zero is taken as one, as Linux does.
    pub fn listen(&mut self, id: SocketId, backlog: usize) -> Result<(), Error> {
        let family = self.sockets.get(&id.0).ok_or(Error::NoSocket)?.family();
        let needs_port = matches!(
            self.sockets.get(&id.0),
            Some(Socket::Listen(listener)) if listener.local.port == 0
        );
        if needs_port {
            let port = self.choose_port(id, family)?;
            if let Some(Socket::Listen(listener)) = self.sockets.get_mut(&id.0) {
                listener.local.port = port;
            }
        } else if let Some(socket @ Socket::Listen(_)) = self.sockets.get(&id.0)
            && !is_listening(socket)
            && self.listener_on(id, family, socket.local())
        {
            return Err(Error::AddressInUse);
        }
        match self.sockets.get_mut(&id.0).ok_or(Error::NoSocket)? {
            Socket::Listen(listener) => {
                listener.backlog = backlog.max(1);
                Ok(())
            }
            _ => Err(Error::AlreadyDone),
        }
    }

    /// Take the oldest connection that finished its handshake.
    pub fn accept(&mut self, id: SocketId) -> Result<SocketId, Error> {
        match self.sockets.get_mut(&id.0).ok_or(Error::NoSocket)? {
            Socket::Listen(listener) if listener.backlog > 0 => {
                listener.ready.pop_front().ok_or(Error::WouldBlock)
            }
            Socket::Listen(_) => Err(Error::Invalid),
            _ => Err(Error::WrongKind),
        }
    }

    /// Shut a socket down in one or both directions.
    pub fn shutdown(&mut self, id: SocketId, how: Shutdown) -> Result<(), Error> {
        match self.sockets.get_mut(&id.0).ok_or(Error::NoSocket)? {
            Socket::Udp(socket)
            | Socket::Icmp(socket)
            | Socket::Raw(RawSocket {
                datagram: socket, ..
            }) => {
                if matches!(how, Shutdown::Read | Shutdown::Both) {
                    socket.read_shut = true;
                }
                if matches!(how, Shutdown::Write | Shutdown::Both) {
                    socket.write_shut = true;
                }
                Ok(())
            }
            Socket::Stream(stream) => {
                if matches!(how, Shutdown::Read | Shutdown::Both) {
                    stream.read_shut = true;
                }
                if matches!(how, Shutdown::Write | Shutdown::Both) {
                    stream.connection.close();
                }
                Ok(())
            }
            Socket::Listen(_) => Err(Error::NotConnected),
        }
    }

    /// Take and clear the error a socket is holding, as `SO_ERROR` does.
    pub fn take_error(&mut self, id: SocketId) -> Option<Error> {
        match self.sockets.get_mut(&id.0)? {
            Socket::Udp(socket) | Socket::Icmp(socket) => socket.take_error(),
            Socket::Raw(raw) => raw.datagram.take_error(),
            Socket::Stream(stream) => stream.error.take().or_else(|| {
                stream.connection.failure().map(|failure| match failure {
                    ferrix_nettcp::Failure::Refused => Error::Refused,
                    ferrix_nettcp::Failure::TimedOut => Error::TimedOut,
                    ferrix_nettcp::Failure::Reset | ferrix_nettcp::Failure::Protocol => {
                        Error::Reset
                    }
                })
            }),
            Socket::Listen(_) => None,
        }
    }

    /// Turn a stream socket into a connection to `remote`.
    ///
    /// The handshake has not started when this answers: the `SYN` goes out on
    /// the next [`Stack::poll_transmit`], and the caller waits on
    /// [`Stack::readiness`].
    pub fn connect(&mut self, id: SocketId, remote: Endpoint, now: Millis) -> Result<(), Error> {
        match self.sockets.get(&id.0).ok_or(Error::NoSocket)? {
            Socket::Udp(_) | Socket::Icmp(_) => self.connect_datagram(id, remote),
            Socket::Raw(_) => self.connect_raw(id, remote),
            Socket::Listen(listener) if listener.backlog == 0 => {
                self.connect_stream(id, remote, now)
            }
            Socket::Listen(_) => Err(Error::AlreadyDone),
            Socket::Stream(_) => Err(Error::AlreadyDone),
        }
    }

    /// A datagram socket's connect only records where sends go.
    fn connect_datagram(&mut self, id: SocketId, remote: Endpoint) -> Result<(), Error> {
        let bound = self.sockets.get(&id.0).ok_or(Error::NoSocket)?.local();
        let remote = towards_self(remote, bound.address);
        let source = self.source_for(remote.address)?;
        let family = self.sockets.get(&id.0).ok_or(Error::NoSocket)?.family();
        let port = match self.sockets.get(&id.0) {
            Some(socket) if socket.local().port != 0 => socket.local().port,
            _ => self.choose_port(id, family)?,
        };
        let Some(Socket::Udp(socket) | Socket::Icmp(socket)) = self.sockets.get_mut(&id.0) else {
            return Err(Error::WrongKind);
        };
        if socket.local.address.is_unspecified() {
            socket.local.address = source;
        }
        socket.local.port = port;
        socket.remote = Some(remote);
        Ok(())
    }

    /// A raw socket's connect records the peer's address, and this host's
    /// address towards it if the socket was not bound; there are no ports.
    fn connect_raw(&mut self, id: SocketId, remote: Endpoint) -> Result<(), Error> {
        let source = self.source_for(remote.address)?;
        let Some(Socket::Raw(raw)) = self.sockets.get_mut(&id.0) else {
            return Err(Error::WrongKind);
        };
        if raw.datagram.local.address.is_unspecified() {
            raw.datagram.local.address = source;
        }
        raw.datagram.remote = Some(Endpoint::new(remote.address, 0));
        Ok(())
    }

    /// A stream socket's connect starts the handshake.
    fn connect_stream(&mut self, id: SocketId, remote: Endpoint, now: Millis) -> Result<(), Error> {
        let bound = self.sockets.get(&id.0).ok_or(Error::NoSocket)?.local();
        let remote = towards_self(remote, bound.address);
        let source = self.source_for(remote.address)?;
        let family = self.sockets.get(&id.0).ok_or(Error::NoSocket)?.family();
        let bound = self
            .sockets
            .get(&id.0)
            .map(Socket::local)
            .unwrap_or_else(|| Endpoint::new(unspecified(family), 0));
        let port = if bound.port == 0 {
            self.choose_port(id, family)?
        } else {
            bound.port
        };
        let local = Endpoint::new(
            if bound.address.is_unspecified() {
                source
            } else {
                bound.address
            },
            port,
        );
        let iss = self.first_sequence(local, remote, now);
        let options = self
            .sockets
            .get(&id.0)
            .map(Socket::options)
            .unwrap_or_default();
        let config = self.tcp_config(remote.address);
        let mut connection = Connection::connect(config, local.port, remote.port, iss);
        connection.set_timestamp_offset(self.stamp_offset(local, remote));
        let heap = Charge::bytes(boxed_footprint::<StreamSocket>() + crate::table::STREAM_ENTRY)
            .map_err(|_| Error::NoMemory)?;
        connection
            .charge_to(heap.owner())
            .map_err(|_| Error::NoMemory)?;
        let _ = self.sockets.put(
            id.0,
            Socket::Stream(alloc::boxed::Box::new(StreamSocket {
                family,
                local,
                remote,
                connection,
                options,
                error: None,
                read_shut: false,
                listener: None,
                closing: false,
                heap,
            })),
        );
        self.counters.connected += 1;
        let _ = now;
        Ok(())
    }

    /// An address of this host to send to `destination` from.
    pub(crate) fn source_for(&self, destination: IpAddress) -> Result<IpAddress, Error> {
        let hop = self.routes.lookup(destination).ok_or(Error::Unreachable)?;
        let interface = self.interface(hop.interface).ok_or(Error::Unreachable)?;
        if !interface.is_up() {
            return Err(Error::Unreachable);
        }
        interface
            .source_for(destination)
            .ok_or(Error::AddressNotAvailable)
    }

    /// Whether that interface loops packets back to this host.
    pub(crate) fn is_loopback(&self, index: u32) -> bool {
        self.interface(index)
            .is_some_and(|interface| matches!(interface.medium, Medium::Loopback))
    }
}

/// The unspecified address of a family.
pub(crate) fn unspecified(family: Family) -> IpAddress {
    match family {
        Family::V4 => IpAddress::V4(Ipv4::UNSPECIFIED),
        Family::V6 => IpAddress::V6(Ipv6::UNSPECIFIED),
    }
}

/// Where a connect or a datagram to `remote` goes, for a socket bound to
/// `bound`: the unspecified address means this host, exactly as on Linux.
///
/// * IPv4 `0.0.0.0` (`__ip_route_output_key`, which `ip_route_connect` and
///   `udp_sendmsg` reach): the socket's own bound address, or `127.0.0.1`
///   when it is not bound to one.
/// * IPv6 `::` (`tcp_v6_connect`, `ip6_datagram_connect`, `udpv6_sendmsg`):
///   `::1`; for a socket bound to an IPv4-mapped address, `127.0.0.1`. A
///   mapped `::ffff:0.0.0.0` reaches here as IPv4 `0.0.0.0` (the caller
///   normalises it), as Linux hands it to `tcp_v4_connect`.
///
/// The destination is Linux's; the delivery is not yet, for one case. Linux
/// delivers a packet to any of the host's own addresses through the loopback
/// (its local table). This stack has no local table: a packet to one of the
/// host's own non-loopback addresses is routed like any other and leaves on
/// the wire. So a socket bound to a non-loopback address that connects or
/// sends to `0.0.0.0` is sent to that address *on the wire*, where Linux
/// would deliver it locally (docs/backlog, the local table's row). The
/// unbound case, and a socket bound to a loopback address, go to the
/// loopback as on Linux.
///
/// A hosts file that sends a name to `0.0.0.0` -- the usual way to block a
/// host -- relies on it: on Linux a connect to a closed port is refused at
/// once by the loopback. Routed out of the default route instead, the SYN
/// went unanswered and every connect to a blocked host took the six SYN
/// retransmits (about two minutes) to fail.
pub(crate) fn towards_self(remote: Endpoint, bound: IpAddress) -> Endpoint {
    let address = match remote.address {
        IpAddress::V4(address) if address.is_unspecified() => match bound {
            IpAddress::V4(own) if !own.is_unspecified() => IpAddress::V4(own),
            _ => IpAddress::V4(Ipv4::LOOPBACK),
        },
        IpAddress::V6(address) if address.is_unspecified() => match bound {
            IpAddress::V4(own) if !own.is_unspecified() => IpAddress::V4(Ipv4::LOOPBACK),
            _ => IpAddress::V6(Ipv6::LOOPBACK),
        },
        _ => return remote,
    };
    Endpoint::new(address, remote.port)
}

/// Whether `socket` is a TCP socket that has been told to listen.
fn is_listening(socket: &Socket) -> bool {
    matches!(socket, Socket::Listen(listener) if listener.backlog > 0)
}
