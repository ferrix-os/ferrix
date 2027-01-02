//! netd, the network switch (`docs/MICROKERNEL.md` §2.3, `docs/microkernel/M8.md` §2):
//! the ring's kernel side toward the wire's driver, and the ring's driver side toward
//! each Linux partition's core, which sees a NIC and changes nothing. Frames go by
//! `ferrix_netswitch`.
//!
//! One thread. All of it is bounded per turn: [`BUDGET`] frames from each side, so a
//! partition flooding the switch costs another its share and no more. It holds no
//! device handle and speaks to no driver but on the ring. Both rings' memory can change
//! under it at any moment: a frame is copied here before anything reads it.

#![no_std]
#![no_main]

extern crate alloc;

mod heap;

use alloc::vec;
use alloc::vec::Vec;

use ferrix_blkclient::{Mapped, Shared, held_mapping};
use ferrix_devmgr_proto::{CORE_BYTES, CoreOpen, CoreOpened, CorePublished};
use ferrix_native_abi::handle::Handle;
use ferrix_native_abi::nr;
use ferrix_native_abi::rights::{Requested, Rights, UNIT_NET_RIGHTS};
use ferrix_native_abi::signals::Signals;
use ferrix_netring::control::{
    CONTROL_RIGHTS, HELLO_RIGHTS, Hello, Interface, MAX_MESSAGE, Message, PORT_RIGHTS, Refusal,
    VMO_RIGHTS,
};
use ferrix_netring::driver::DriverSide;
use ferrix_netring::kernel::{Completed, KernelSide};
use ferrix_netring::layout::{Op, Status, Submission};
use ferrix_netring::{RingMemory, Wait};
use ferrix_netswitch::kept::{self, Known as Addresses};
use ferrix_netswitch::lease::Event as LeaseEvent;
use ferrix_netswitch::slots::Slots;
use ferrix_netswitch::steer::{Dropped, FromWire};
use ferrix_netswitch::talk::{self, Does, End, Heard};
use ferrix_netswitch::{MAX_PORTS, Ports, Route, Switch};
use ferrix_rt::native::channel::{self, Channel};
use ferrix_rt::native::handle::{Deadline, Object as _, OwnedHandle};
use ferrix_rt::native::pending::Protection;
use ferrix_rt::native::port::{self, Port};
use ferrix_rt::native::space::Space;
use ferrix_rt::native::vmo::{self, Vmo};
use ferrix_rt::{Bootstrap, Kernel};

ferrix_rt::entry!(main);

/// Frames from each side in one turn.
const BUDGET: usize = 32;
/// How long a driver has between its `CORE_OPEN` and its HELLO.
const HELLO_PATIENCE_NANOS: u64 = 10_000_000_000;
/// Keys on the one port, past the rings' two bells.
/// The internal link's interface in each partition.
const INTERNAL_NAME: &[u8] = b"int0";
const KEY_CORES: u64 = 16;
const KEY_PENDING: u64 = 17;
const KEY_WIRE_CONTROL: u64 = 18;
const KEY_PARTITION_CONTROL: u64 = 32;
/// A partition's cores answered: this and the channel's place among them.
const KEY_PARTITION_CORES: u64 = 48;
const _: () = assert!(
    MAX_PORTS <= 16,
    "a key for each port, and for each partition's cores"
);
/// A native service unit's channel, past this by its index.
const KEY_UNIT: u64 = 64;
/// A unit spoke on the channel this `netd` gave it: this and its index.
const KEY_UNIT_TALK: u64 = 128;
/// The most units, as the steering table holds them.
const MAX_UNITS: u64 = ferrix_netswitch::steer::MAX_UNITS as u64;
/// A unit's interface's name.
const UNIT_NAME: &[u8] = b"eth0";
/// How many dropped frames are said, the rest only counted.
const SAID_DROPS: u64 = 16;
/// How many lines are said of what a unit or a partition can repeat.
const SAID_LINES: u64 = 64;
const _: () = assert!(
    ferrix_netswitch::slots::MOST == ferrix_netring::layout::MAX_ENTRIES as usize,
    "room for each slot of the largest ring"
);
const NANOS_PER_SECOND: u64 = 1_000_000_000;

/// A ring's memory, in the net ring's trait.
struct Memory(Shared);

impl RingMemory for Memory {
    fn read_u8(&self, offset: usize) -> u8 {
        ferrix_blkclient::RingMemory::read_u8(&self.0, offset)
    }

    fn write_u8(&mut self, offset: usize, value: u8) {
        ferrix_blkclient::RingMemory::write_u8(&mut self.0, offset, value);
    }

    fn barrier(&self) {
        ferrix_blkclient::RingMemory::barrier(&self.0);
    }

    fn read_u16(&self, offset: usize) -> u16 {
        ferrix_blkclient::RingMemory::read_u16(&self.0, offset)
    }

    fn read_u32(&self, offset: usize) -> u32 {
        ferrix_blkclient::RingMemory::read_u32(&self.0, offset)
    }

    fn write_u16(&mut self, offset: usize, value: u16) {
        ferrix_blkclient::RingMemory::write_u16(&mut self.0, offset, value);
    }

    fn write_u32(&mut self, offset: usize, value: u32) {
        ferrix_blkclient::RingMemory::write_u32(&mut self.0, offset, value);
    }
}

fn now() -> u64 {
    ferrix_rt::monotonic_nanos().unwrap_or(0)
}

/// The wire's driver, this side of its ring.
struct Wire {
    control: Channel<Kernel>,
    side: KernelSide,
    ring: Memory,
    data: Shared,
    bell: Port<Kernel>,
    slot_bytes: usize,
    entries: u32,
    mapped: [Mapped<Kernel>; 2],
}

/// A partition, this side of its ring.
struct Partition {
    control: Channel<Kernel>,
    side: DriverSide,
    ring: Memory,
    data: Shared,
    bell: Port<Kernel>,
    /// Receive slots its core has given, waiting for a frame.
    empty: Slots,
    /// Whether its other side broke the ring, and that was said.
    broke: bool,
    slot_bytes: usize,
    /// Kept: the mappings are this ring's for the partition's life.
    _owned: Owned,
    /// Where they are mapped here, and how long: a unit's ring is unmapped when a new
    /// start of the unit asks for a fresh one (NET.8).
    mapped: [(usize, usize); 2],
}

/// What keeps a ring's two objects, the ring and its data.
enum Owned {
    /// Made here, and shared with the other side.
    Made([Vmo<Kernel>; 2]),
    /// A unit's: what it had from an earlier `netd`, given back, held and mapped here.
    Given { _memory: [Mapped<Kernel>; 2] },
}

/// Memory for a ring and its data, mapped here.
struct Room {
    ring: Shared,
    data: Shared,
    owned: Owned,
    mapped: [(usize, usize); 2],
}

/// To whom a ring is offered: its interface, and the rights its memory is shared with.
#[derive(Clone, Copy)]
struct To<'a> {
    mac: [u8; 6],
    name: &'a [u8],
    rights: Rights,
}

/// A ring made here and offered, whose other side has not said `Ready` yet. Nobody waits
/// for it: its control channel wakes this side's port, and what comes there decides.
struct Offer {
    control: Channel<Kernel>,
    side: DriverSide,
    ring: Memory,
    data: Shared,
    entries: u32,
    slot_bytes: usize,
    owned: Owned,
    mapped: [(usize, usize); 2],
}

impl Offer {
    /// The other side's `Ready`, its bell with it: the ring is in use from here.
    fn taken(self, bell: Port<Kernel>) -> Partition {
        Partition {
            control: self.control,
            side: self.side,
            ring: self.ring,
            data: self.data,
            bell,
            empty: Slots::new(self.entries),
            broke: false,
            slot_bytes: self.slot_bytes,
            _owned: self.owned,
            mapped: self.mapped,
        }
    }
}

struct Netd {
    port: Port<Kernel>,
    /// `devmgr` asks here for the wire's driver's control channel.
    cores: Channel<Kernel>,
    /// The partitions' cores, to ask for their rings.
    partition_cores: Vec<Channel<Kernel>>,
    /// Which port each of those channels was asked for and has not answered, one at a time:
    /// an answer names no port, so a second question beside it could take the first's.
    asked: [Option<usize>; MAX_PORTS],
    /// The next port to ask each of them for.
    unasked: [Option<usize>; MAX_PORTS],
    /// The rings offered to the partitions and not taken yet.
    offers: Ports<Offer>,
    /// The wire's state, as its driver last said it.
    link: bool,
    /// Where the first wire is: what the partitions are told of theirs.
    location: u32,
    space: Space<Kernel>,
    pending: Option<(Channel<Kernel>, u32, u64)>,
    wire: Option<Wire>,
    /// Each partition's ring, by its port's number on the switch, whoever answered.
    partitions: Ports<Partition>,
    switch: Option<Switch>,
    /// One frame, on its way, in this side's memory.
    frame: Vec<u8>,
    /// The wire's first offer: what each partition is offered.
    interface: Option<Hello>,
    /// How many rings units took, and when the second was: for the restart row's build alone.
    rings_taken: u32,
    second_ring: Option<u64>,
    /// Whether another `netd` ran before this one: the units' pairs are then only for `AGAIN`.
    again: bool,
    /// Each native service unit: its end of the kernel's pair and its declaration, which the kernel relayed.
    units: Vec<UnitPort>,
    /// The Linux side's DHCP lease, as `netd` follows it from the frames (§5).
    follower: Option<ferrix_netswitch::lease::Follower>,
    /// The machine's IPv6 address, followed the same way (§5.4), and what the units were
    /// last told of it.
    six: Option<ferrix_netswitch::six::Follower>,
    told_six: Option<ferrix_netswitch::six::Known>,
    /// The page the next `netd` finds them in, what was last written there and as which
    /// record (§5.5).
    page: Vmo<Kernel>,
    wrote: Option<Addresses>,
    records: u64,
    /// Frames dropped by the steering table's rules.
    drops: u64,
    /// Lines said of what a unit or a partition can bring about again and again.
    lines: core::cell::Cell<u64>,
    /// The steering table, from the units' declarations alone, once the wire's MAC is known.
    steering: Option<ferrix_netswitch::steer::Steering>,
    /// Room for a unit's message too large to be one of a unit's, taken once at the first
    /// such message so that it leaves the pair and the unit's next start is read.
    drain: Vec<u8>,
}

impl Netd {
    fn serve_core(&mut self) {
        let mut bytes = [0_u8; CORE_BYTES];
        let mut handles = [Handle::INVALID; 1];
        let Ok(got) = self.cores.read(&mut bytes, &mut handles) else {
            return;
        };
        let opened = CoreOpen::decode(bytes.get(..got.bytes).unwrap_or(&[]))
            .filter(|open| got.handles == 0 && open.call as usize == nr::NET_RING_CREATE)
            .filter(|_| self.wire.is_none() && self.pending.is_none())
            .and_then(|open| {
                let (near, far) = channel::create(Kernel).ok()?;
                let far = far
                    .into_owned()
                    .replace(Requested::Exactly(CONTROL_RIGHTS))
                    .ok()?;
                Some((near, far, open.location))
            });
        let sent = match opened {
            Some((near, far, location)) => {
                let wake = Signals::READABLE | Signals::PEER_CLOSED;
                let _ = near.wait_async(&self.port, wake, KEY_PENDING);
                self.pending = Some((near, location, now().saturating_add(HELLO_PATIENCE_NANOS)));
                self.cores
                    .write_with(&CoreOpened { status: 0 }.encode(), [far])
                    .is_ok()
            }
            None => self
                .cores
                .write(&CoreOpened { status: 16 }.encode())
                .is_ok(),
        };
        if !sent {
            ferrix_rt::notice!("netd     devmgr's channel would not take an answer");
        }
    }

    /// A driver's HELLO, checked as the kernel's core checks it.
    fn take_up(&mut self) {
        let Some((control, location, _)) = self.pending.take() else {
            return;
        };
        match self.wire_from(control) {
            Ok(mac_of_wire) => {
                ferrix_rt::notice!("netd     the wire is up at {location:#x}");
                let _ = self.cores.write(&CorePublished { location }.encode());
                if self.switch.is_none() {
                    self.switch = Some(Switch::new(
                        mac_of_wire,
                        port_count(self.partition_cores.len()),
                    ));
                    self.declare_units(mac_of_wire);
                    self.ask_partitions(location);
                }
                self.tell_link(true);
            }
            Err(why) => ferrix_rt::notice!("netd     {location:#x}: refused: {why:?}"),
        }
    }

    fn wire_from(&mut self, control: Channel<Kernel>) -> Result<[u8; 6], Refusal> {
        let mut bytes = [0_u8; MAX_MESSAGE];
        let mut handles = [Handle::INVALID; 3];
        let refuse = |why: Refusal, control: &Channel<Kernel>| {
            let mut out = [0_u8; MAX_MESSAGE];
            if let Ok(length) = Message::Refused(why).encode(&mut out) {
                let _ = control.write(out.get(..length).unwrap_or(&[]));
            }
            why
        };
        let Ok(got) = control.read(&mut bytes, &mut handles) else {
            return Err(Refusal::Malformed);
        };
        let [ring, data, bell] = handles.map(|handle| OwnedHandle::from_raw(Kernel, handle));
        let hello: Hello = match Message::decode(bytes.get(..got.bytes).unwrap_or(&[])) {
            Ok(Message::Hello(hello)) if got.handles == HELLO_RIGHTS.len() => hello,
            _ => return Err(refuse(Refusal::Malformed, &control)),
        };
        if let Err(why) = hello.validate() {
            return Err(refuse(why, &control));
        }
        let exactly = |handle: OwnedHandle<Kernel>, rights| {
            handle
                .replace(Requested::Exactly(rights))
                .map_err(|_| Refusal::Malformed)
        };
        let ring = exactly(ring, VMO_RIGHTS).map_err(|why| refuse(why, &control))?;
        let data = exactly(data, VMO_RIGHTS).map_err(|why| refuse(why, &control))?;
        let bell = exactly(bell, PORT_RIGHTS).map_err(|why| refuse(why, &control))?;
        let (ring_map, ring) = held_mapping(Vmo::from_owned(ring))
            .ok_or_else(|| refuse(Refusal::RingTooSmall, &control))?;
        let (data_map, data) = held_mapping(Vmo::from_owned(data))
            .ok_or_else(|| refuse(Refusal::DataTooSmall, &control))?;
        let memory = Memory(ring);
        let side = KernelSide::attach(&memory, ring_map.bytes(), data_map.bytes())
            .map_err(|_| refuse(Refusal::RingTooSmall, &control))?;
        let given = self
            .port
            .as_owned()
            .duplicate(Requested::Exactly(PORT_RIGHTS))
            .map_err(|_| refuse(Refusal::Malformed, &control))?;
        let mut out = [0_u8; MAX_MESSAGE];
        let length = Message::Ready
            .encode(&mut out)
            .map_err(|_| Refusal::Malformed)?;
        control
            .write_with(out.get(..length).unwrap_or(&[]), [given])
            .map_err(|_| Refusal::Malformed)?;
        let _ = control.wait_async(
            &self.port,
            Signals::READABLE | Signals::PEER_CLOSED,
            KEY_WIRE_CONTROL,
        );
        self.frame = vec![0; hello.slot_bytes as usize];
        self.wire = Some(Wire {
            control,
            side,
            ring: memory,
            data,
            bell: Port::from_owned(bell),
            slot_bytes: hello.slot_bytes as usize,
            entries: hello.entries,
            mapped: [ring_map, data_map],
        });
        self.interface = Some(hello);
        Ok(hello.interface.mac)
    }
}

impl Netd {
    /// The steering table from each unit's declaration, the kernel's, and nothing else.
    fn declare_units(&mut self, wire: [u8; 6]) {
        let mut steering = ferrix_netswitch::steer::Steering::new(wire);
        for (index, unit) in self.units.iter().enumerate() {
            let declared = &unit.declared;
            match steering.declare(index, steered(declared)) {
                Ok(()) => ferrix_rt::notice!(
                    "netd     unit {} (row {}) declared: {} TCP, {} UDP, {} ranges",
                    index,
                    declared.row(),
                    declared.tcp().count(),
                    declared.udp().count(),
                    declared.ranges().count()
                ),
                Err(why) => {
                    ferrix_rt::notice!("netd     unit {index}'s declaration refused: {why:?}");
                }
            }
        }
        self.steering = Some(steering);
        self.recall(wire);
        // Each unit's UNIT_HELLO, already queued or still to come.
        let wake = Signals::READABLE | Signals::PEER_CLOSED;
        for (index, unit) in self.units.iter().enumerate() {
            let _ = unit
                .pair
                .wait_async(&self.port, wake, KEY_UNIT + index as u64);
        }
        if self.again {
            for unit in 0..self.units.len() {
                self.call_again(unit);
            }
        }
    }

    /// The followers as the `netd` before this one kept them, or new ones: its page is all
    /// zero for the machine's first.
    fn recall(&mut self, wire: [u8; 6]) {
        let mut page = [0_u8; kept::BYTES];
        let found = self
            .page
            .read(&mut page, 0)
            .ok()
            .and_then(|()| kept::read(&page, wire));
        if let Some((record, known)) = found {
            (self.records, self.wrote) = (record, Some(known));
        }
        let known = found.map_or(
            Addresses {
                four: ferrix_netswitch::lease::Follower::new(wire),
                six: ferrix_netswitch::six::Follower::new(wire),
            },
            |(_, known)| known,
        );
        (self.follower, self.six) = (Some(known.four), Some(known.six));
        self.pass_time();
        let lease = self.follower.and_then(|follower| follower.lease());
        if lease.is_some() || self.six_known().is_some() {
            ferrix_rt::notice!(
                "netd     the last netd kept the machine's address: IPv4 {}, IPv6 {}",
                lease.is_some(),
                self.six_known().is_some()
            );
        }
    }

    /// Let the time reach now: an address whose end has passed is gone, and the units told.
    fn pass_time(&mut self) {
        let now = now() / NANOS_PER_SECOND;
        if let Some(event) = self.follower.as_mut().map(|follower| follower.tick(now)) {
            self.lease_event(event);
        }
        if let Some(six) = self.six.as_mut() {
            six.tick(now);
        }
    }

    /// Keep what the followers know for the next `netd`, if it changed: before the frame it
    /// was learned from goes on, so that nobody knows more than the next one will.
    fn keep(&mut self) {
        let (Some(four), Some(six)) = (self.follower, self.six) else {
            return;
        };
        let known = Addresses { four, six };
        if self.wrote == Some(known) {
            return;
        }
        // Not tried again until there is more to keep: a page that does not take one record
        // does not take the next turn's either.
        self.wrote = Some(known);
        self.records = self.records.saturating_add(1);
        if !kept::put(self.records, &known, |at, bytes| {
            self.page.write(bytes, at as u64).is_ok()
        }) {
            ferrix_rt::notice!("netd     the machine's address could not be kept");
        }
    }

    /// Ask each partition's cores for its ports, as `devmgr` opens a driver's. Port 0 is the
    /// first partition's uplink, ports 1 up the internal link's, its own first
    /// (`ferrix_netswitch`), so the first one's channel is asked for two, one after the other.
    fn ask_partitions(&mut self, location: u32) {
        self.location = location;
        let ports = port_count(self.partition_cores.len());
        for (index, cores) in self.partition_cores.iter().enumerate() {
            let _ = cores.wait_async(
                &self.port,
                Signals::READABLE | Signals::PEER_CLOSED,
                KEY_PARTITION_CORES + index as u64,
            );
            let first = if index == 0 { 0 } else { index + 1 };
            if let Some(next) = self.unasked.get_mut(index) {
                *next = (first < ports).then_some(first);
            }
        }
        for index in 0..self.partition_cores.len() {
            self.ask_next(index);
        }
    }

    /// The next port of partition `index`'s cores, unless one is asked for already.
    fn ask_next(&mut self, index: usize) {
        let (Some(asked), Some(unasked), Some(cores)) = (
            self.asked.get_mut(index),
            self.unasked.get_mut(index),
            self.partition_cores.get(index),
        ) else {
            return;
        };
        if asked.is_some() {
            return;
        }
        let Some(port) = unasked.take() else {
            return;
        };
        if port == 0 && port_count(self.partition_cores.len()) > 1 {
            *unasked = Some(1);
        }
        let open = CoreOpen {
            call: u32::try_from(nr::NET_RING_CREATE).unwrap_or(0),
            location: self.location | (port as u32) << 24,
        };
        if cores.write(&open.encode()).is_ok() {
            *asked = Some(port);
        } else {
            ferrix_rt::notice!("netd     port {port} could not be asked for");
        }
    }

    /// Partition `index`'s cores answered for the port they were asked for, however late: its
    /// ring is made and offered, and the next one asked for.
    fn serve_partition_cores(&mut self, index: usize) {
        let Some(cores) = self.partition_cores.get(index) else {
            return;
        };
        let mut bytes = [0_u8; CORE_BYTES];
        let mut handles = [Handle::INVALID; 1];
        let Ok(got) = cores.read(&mut bytes, &mut handles) else {
            // Gone with its partition, or woken for nothing: armed again only for the latter.
            if cores
                .wait_one(Signals::PEER_CLOSED, Deadline::At(0))
                .is_err()
            {
                self.arm_partition_cores(index);
            }
            return;
        };
        self.arm_partition_cores(index);
        let control = (got.handles == 1)
            .then(|| Channel::from_owned(OwnedHandle::from_raw(Kernel, handles[0])));
        let Some(port) = self.asked.get_mut(index).and_then(Option::take) else {
            if self.may_say() {
                ferrix_rt::notice!("netd     partition {index}'s cores answered what nobody asked");
            }
            return;
        };
        let opened = CoreOpened::decode(bytes.get(..got.bytes).unwrap_or(&[]))
            .filter(|opened| opened.status == 0)
            .and(control);
        let offer = opened.and_then(|control| self.offer_partition(port, control));
        match offer {
            Some(offer) => self.offers.set(port, offer),
            None if self.may_say() => {
                ferrix_rt::notice!("netd     port {port} took no interface");
            }
            None => {}
        }
        self.ask_next(index);
    }

    fn arm_partition_cores(&self, index: usize) {
        if let Some(cores) = self.partition_cores.get(index) {
            let _ = cores.wait_async(
                &self.port,
                Signals::READABLE | Signals::PEER_CLOSED,
                KEY_PARTITION_CORES + index as u64,
            );
        }
    }

    fn offer_partition(&self, port: usize, control: Channel<Kernel>) -> Option<Offer> {
        let hello = self.interface?;
        let name = if port == 0 {
            hello.interface.name()
        } else {
            INTERNAL_NAME
        };
        let mac = self.switch?.mac(port)?;
        let rights = VMO_RIGHTS;
        let room = self.make_room(&hello)?;
        let offer = self.offer_ring(control, &hello, To { mac, name, rights }, room)?;
        let _ = offer.control.wait_async(
            &self.port,
            Signals::READABLE | Signals::PEER_CLOSED,
            KEY_PARTITION_CONTROL + port as u64,
        );
        Some(offer)
    }

    /// Partition port `port`'s control channel spoke: its `Ready`, if its ring is on offer.
    fn serve_partition_control(&mut self, port: usize) {
        let Some(offer) = self.offers.take(port) else {
            return;
        };
        let mut answer = [0_u8; MAX_MESSAGE];
        let mut ready = [Handle::INVALID; 1];
        let bell = offer
            .control
            .read(&mut answer, &mut ready)
            .ok()
            .and_then(|got| ready_bell(answer.get(..got.bytes)?, ready.get(..got.handles)?));
        let Some(bell) = bell else {
            for &handle in ready.iter().filter(|&&handle| handle != Handle::INVALID) {
                drop(OwnedHandle::from_raw(Kernel, handle));
            }
            self.withdraw(offer.mapped);
            ferrix_rt::notice!("netd     port {port} took no interface");
            return;
        };
        let partition = offer.taken(bell);
        tell(&partition.control, self.link);
        self.partitions.set(port, partition);
        ferrix_rt::notice!("netd     port {port} is up");
    }

    /// An offer nobody took: its memory goes.
    fn withdraw(&self, mapped: [(usize, usize); 2]) {
        for (at, bytes) in mapped {
            let _ = self.space.unmap(at, bytes);
        }
    }

    /// A ring made here, as a driver makes one, offered on `control` with `to`'s interface:
    /// to a partition's core, or to a native service unit
    /// (NATIVE-SERVICES-NET.md §2). It is in use once the other side says `Ready` there;
    /// nobody waits here for it.
    ///
    /// `room` is the ring's memory: made here, whose objects go with the offer, or what a
    /// unit gave back, of which it is given the bell alone. Unmapped again if it could not
    /// be offered.
    fn offer_ring(
        &self,
        control: Channel<Kernel>,
        hello: &Hello,
        to: To<'_>,
        room: Room,
    ) -> Option<Offer> {
        let mapped = room.mapped;
        let offer = self.offer_room(control, hello, to, room);
        if offer.is_none() {
            self.withdraw(mapped);
        }
        offer
    }

    fn offer_room(
        &self,
        control: Channel<Kernel>,
        hello: &Hello,
        to: To<'_>,
        room: Room,
    ) -> Option<Offer> {
        let mut ring = Memory(room.ring);
        let [(_, ring_bytes), _] = room.mapped;
        // The header whole, every index zero: nothing an earlier ring had in it is read.
        let side =
            DriverSide::create(&mut ring, ring_bytes, hello.entries, hello.slot_bytes).ok()?;
        let interface = Interface::new(to.name, to.mac, hello.interface.mtu, hello.interface.flags);
        let offer = Message::Hello(Hello {
            version: hello.version,
            entries: hello.entries,
            slot_bytes: hello.slot_bytes,
            interface,
        });
        let mut out = [0_u8; MAX_MESSAGE];
        let length = offer.encode(&mut out).ok()?;
        let given = self
            .port
            .as_owned()
            .duplicate(Requested::Exactly(PORT_RIGHTS))
            .ok()?;
        let out = out.get(..length)?;
        match &room.owned {
            Owned::Made([ring, data]) => {
                let share = |vmo: &Vmo<Kernel>| {
                    vmo.as_owned().duplicate(Requested::Exactly(to.rights)).ok()
                };
                control
                    .write_with(out, [share(ring)?, share(data)?, given])
                    .ok()
            }
            Owned::Given { .. } => control.write_with(out, [given]).ok(),
        }?;
        Some(Offer {
            control,
            side,
            ring,
            data: room.data,
            entries: hello.entries,
            slot_bytes: hello.slot_bytes as usize,
            owned: room.owned,
            mapped: room.mapped,
        })
    }

    /// A ring's memory and its data's, made here, charged here, bounded by the wire's own
    /// ring: as many entries, as many bytes a slot.
    fn make_room(&self, hello: &Hello) -> Option<Room> {
        let (ring_bytes, data_bytes) = (RING_BYTES, data_bytes(hello));
        let ring_vmo: Vmo<Kernel> = vmo::create(Kernel, ring_bytes).ok()?;
        let data_vmo: Vmo<Kernel> = vmo::create(Kernel, data_bytes).ok()?;
        let ring_at = ring_vmo
            .map(None, ring_bytes, Protection::ReadWrite, 0)
            .ok()?;
        let Ok(data_at) = data_vmo.map(None, data_bytes, Protection::ReadWrite, 0) else {
            let _ = self.space.unmap(ring_at, ring_bytes);
            return None;
        };
        Some(Room {
            // SAFETY: mapped above for the ring's life, and this the only name here.
            ring: unsafe { Shared::from_raw(ring_at, ring_bytes) },
            // SAFETY: as `ring`.
            data: unsafe { Shared::from_raw(data_at, data_bytes) },
            owned: Owned::Made([ring_vmo, data_vmo]),
            mapped: [(ring_at, ring_bytes), (data_at, data_bytes)],
        })
    }

    /// The memory of the ring an earlier `netd` made for a unit, as the unit gives it back,
    /// if it is that: exactly the sizes made here, and taken as a driver's is, held in the
    /// kernel before it is mapped, so that touching it costs its payer and stops nobody
    /// here. What is in it is a ring's as ever, the unit's to write at any moment.
    fn room_given(&self, hello: &Hello, given: [OwnedHandle<Kernel>; 2]) -> Option<Room> {
        let of_size = |handle: OwnedHandle<Kernel>, bytes: usize| {
            let handle = handle.replace(Requested::Exactly(VMO_RIGHTS)).ok()?;
            let vmo = Vmo::from_owned(handle);
            (vmo.size().ok()? == bytes as u64).then_some(vmo)
        };
        let [ring, data] = given;
        let ring = of_size(ring, RING_BYTES)?;
        let data = of_size(data, data_bytes(hello))?;
        let (ring_map, ring) = held_mapping(ring)?;
        let at = (ring_map.address(), ring_map.bytes());
        let Some((data_map, data)) = held_mapping(data) else {
            let _ = self.space.unmap(at.0, at.1);
            return None;
        };
        Some(Room {
            ring,
            data,
            mapped: [at, (data_map.address(), data_map.bytes())],
            owned: Owned::Given {
                _memory: [ring_map, data_map],
            },
        })
    }

    /// Tell every partition the wire's state, as its driver would.
    fn tell_link(&mut self, up: bool) {
        self.link = up;
        for partition in self.partitions.iter() {
            tell(&partition.control, up);
        }
    }

    /// The wire's driver ended, or broke its ring: its memory goes and the link is down.
    /// Each stack sees a cable pulled; the next driver is a new HELLO.
    fn wire_ended(&mut self) {
        if let Some(wire) = self.wire.take() {
            for one in &wire.mapped {
                let _ = self.space.unmap(one.address(), one.bytes());
            }
            self.tell_link(false);
            ferrix_rt::notice!("netd     the wire's driver ended");
        }
    }

    /// `frame`, `length` bytes of it, to each partition `route` names that has room. Full
    /// is dropped: a wire may drop.
    fn deliver(&mut self, route: Route, length: usize) {
        let frame = self.frame.get(..length).unwrap_or(&[]);
        for partition in self.partitions.reached(route) {
            if length > partition.slot_bytes {
                continue;
            }
            let Some(slot) = partition.empty.take() else {
                continue;
            };
            let at = slot as usize * partition.slot_bytes;
            if partition.data.copy_in(at, frame) {
                let _ =
                    partition
                        .side
                        .complete(&mut partition.ring, slot, length as u32, Status::Ok);
            }
        }
    }

    /// One turn of the wire: receives posted, completions drained, up to the budget.
    /// False when the ring broke.
    fn turn_wire(&mut self) -> bool {
        let mut done = [Completed {
            slot: 0,
            op: Op::Receive,
            length: 0,
            status: Status::Ok,
        }; BUDGET];
        let Some(wire) = self.wire.as_mut() else {
            return true;
        };
        let half = wire.entries / 2;
        while wire.side.outstanding() < half {
            let Some(slot) = wire.side.free_slot() else {
                break;
            };
            if wire
                .side
                .submit(&mut wire.ring, slot, Op::Receive, 0)
                .is_err()
            {
                break;
            }
        }
        let Ok(drained) = wire.side.drain(&mut wire.ring, &mut done) else {
            return false;
        };
        let slot_bytes = wire.slot_bytes;
        for one in done.iter().take(drained.taken) {
            if one.op != Op::Receive || one.status != Status::Ok {
                continue;
            }
            let length = (one.length as usize).min(slot_bytes);
            let Some(wire) = self.wire.as_ref() else {
                return true;
            };
            let Some(room) = self.frame.get_mut(..length) else {
                continue;
            };
            if !wire.data.copy_out(one.slot as usize * slot_bytes, room) {
                continue;
            }
            self.wire_frame(length);
        }
        true
    }

    /// A frame from the wire, `length` bytes of [`Netd::frame`]: the lease follower reads it
    /// (§5), then the steering table sends it to a unit, to `eth0`, or to both (§3).
    fn wire_frame(&mut self, length: usize) {
        let frame = self.frame.get(..length).unwrap_or(&[]);
        let event = self
            .follower
            .as_mut()
            .map(|follower| follower.from_wire(frame, now() / NANOS_PER_SECOND));
        if let Some(six) = self.six.as_mut() {
            six.from_wire(frame, now() / NANOS_PER_SECOND);
        }
        self.keep();
        let frame = self.frame.get(..length).unwrap_or(&[]);
        let target = self
            .steering
            .as_ref()
            .map_or(FromWire::Eth0, |steering| steering.from_wire(frame));
        if let Some(event) = event {
            self.lease_event(event);
        }
        self.six_event();
        if let FromWire::Unit(unit) = target {
            self.deliver_unit(unit, length);
            return;
        }
        let frame = self.frame.get(..length).unwrap_or(&[]);
        if let Some(route) = self.switch.as_ref().map(|switch| switch.from_wire(frame)) {
            self.deliver(route, length);
        }
        if target == FromWire::Eth0AndEveryUnit {
            for unit in 0..self.units.len() {
                self.deliver_unit(unit, length);
            }
        }
    }

    /// One partition's turn, up to the budget. False when its ring broke, once.
    fn turn_partition(&mut self, index: usize) -> bool {
        let mut taken = [Submission {
            slot: 0,
            length: 0,
            op: Op::Receive,
        }; BUDGET];
        let Some(partition) = self.partitions.get_mut(index) else {
            return true;
        };
        let Ok(consumed) = partition.side.take(&mut partition.ring, &mut taken) else {
            return core::mem::replace(&mut partition.broke, true);
        };
        for one in taken.iter().take(consumed.taken) {
            let Some(partition) = self.partitions.get_mut(index) else {
                return true;
            };
            if one.op == Op::Receive {
                let _ = partition.empty.give(one.slot);
                continue;
            }
            let slot_bytes = partition.slot_bytes;
            let length = (one.length as usize).min(slot_bytes);
            let Some(room) = self.frame.get_mut(..length) else {
                continue;
            };
            let copied = partition
                .data
                .copy_out(one.slot as usize * slot_bytes, room);
            // Sent, as far as the partition is told: a wire drops without saying.
            let _ =
                partition
                    .side
                    .complete(&mut partition.ring, one.slot, length as u32, Status::Ok);
            if !copied {
                continue;
            }
            let Some(route) = self
                .switch
                .as_ref()
                .map(|switch| switch.from_partition(index, room))
            else {
                continue;
            };
            if route.wire && self.eth0_may_send(length) {
                self.transmit(length);
            }
            self.deliver(route, length);
        }
        true
    }

    /// Whether a frame of the Linux side's uplink may go to the wire: never from a unit's
    /// port (§3's last row, NET.3); and its DHCP messages are the lease follower's (§5).
    fn eth0_may_send(&mut self, length: usize) -> bool {
        let frame = self.frame.get(..length).unwrap_or(&[]);
        let event = self
            .follower
            .as_mut()
            .map(|follower| follower.from_client(frame));
        if let Some(six) = self.six.as_mut() {
            six.from_client(frame);
        }
        self.keep();
        let frame = self.frame.get(..length).unwrap_or(&[]);
        let allowed = match self.steering.as_ref() {
            Some(steering) => steering.from_eth0(frame),
            None => Ok(()),
        };
        if let Some(event) = event {
            self.lease_event(event);
        }
        self.six_event();
        match allowed {
            Ok(()) => true,
            Err(why) => {
                self.dropped(None, why);
                false
            }
        }
    }

    /// `length` bytes of [`Netd::frame`] onto the wire, if its ring has a slot.
    fn transmit(&mut self, length: usize) {
        if let Some(wire) = self.wire.as_mut()
            && let Some(slot) = wire.side.free_slot()
            && wire.data.copy_in(
                slot as usize * wire.slot_bytes,
                self.frame.get(..length).unwrap_or(&[]),
            )
        {
            let _ = wire
                .side
                .submit(&mut wire.ring, slot, Op::Transmit, length as u32);
        }
    }

    /// `ADDRESS_SIX` for `known` on unit `unit`'s channel.
    fn tell_unit_six(
        &self,
        unit: usize,
        control: &Channel<Kernel>,
        known: Option<ferrix_netswitch::six::Known>,
    ) {
        if control
            .write(&ferrix_netswitch::unit::Six(known).encode())
            .is_err()
            && self.may_say()
        {
            ferrix_rt::notice!("netd     unit {unit} was not told the IPv6 address");
        }
    }

    /// `ADDRESS` for `lease`, or `ADDRESS_GONE`, on unit `unit`'s channel.
    fn tell_unit(
        &self,
        unit: usize,
        control: &Channel<Kernel>,
        lease: Option<ferrix_netswitch::lease::Lease>,
    ) {
        use ferrix_netswitch::unit::Said;
        let said = match lease {
            Some(lease) => Said::Address {
                address: lease.address,
                prefix: lease.prefix,
                router: lease.router.unwrap_or([0; 4]),
            },
            None => Said::Gone,
        };
        if control.write(&said.encode()).is_err() && self.may_say() {
            ferrix_rt::notice!("netd     unit {unit} could not be told its address");
        }
    }

    /// Whether one more line may be said of what a unit or a partition can bring about as
    /// often as it likes: the first few are, as of the frames dropped.
    fn may_say(&self) -> bool {
        self.lines.set(self.lines.get().saturating_add(1));
        self.lines.get() <= SAID_LINES
    }

    /// A frame dropped, counted and, the first few, said.
    fn dropped(&mut self, unit: Option<usize>, why: Dropped) {
        self.drops = self.drops.saturating_add(1);
        if self.drops <= SAID_DROPS {
            match unit {
                Some(unit) => ferrix_rt::notice!("netd     unit {unit}'s frame dropped: {why:?}"),
                None => ferrix_rt::notice!("netd     eth0's frame dropped: {why:?}"),
            }
        }
    }

    /// `frame`, `length` bytes of it, to unit `unit`'s ring, if it has one with room.
    fn deliver_unit(&mut self, unit: usize, length: usize) {
        let frame = self.frame.get(..length).unwrap_or(&[]);
        let Some(ring) = self.units.get_mut(unit).and_then(|unit| unit.ring.as_mut()) else {
            return;
        };
        if length > ring.slot_bytes {
            return;
        }
        let Some(slot) = ring.empty.take() else {
            return;
        };
        if ring.data.copy_in(slot as usize * ring.slot_bytes, frame) {
            let _ = ring
                .side
                .complete(&mut ring.ring, slot, length as u32, Status::Ok);
        }
    }

    /// One unit's turn, up to the budget: its frames to the wire, each held to the
    /// steering table's rules with the lease held now (§3, NET.1-NET.3). False when its ring
    /// broke, once.
    fn turn_unit(&mut self, unit: usize) -> bool {
        let mut taken = [Submission {
            slot: 0,
            length: 0,
            op: Op::Receive,
        }; BUDGET];
        let Some(ring) = self.units.get_mut(unit).and_then(|unit| unit.ring.as_mut()) else {
            return true;
        };
        let Ok(consumed) = ring.side.take(&mut ring.ring, &mut taken) else {
            return core::mem::replace(&mut ring.broke, true);
        };
        for one in taken.iter().take(consumed.taken) {
            let Some(ring) = self.units.get_mut(unit).and_then(|unit| unit.ring.as_mut()) else {
                return true;
            };
            if one.op == Op::Receive {
                let _ = ring.empty.give(one.slot);
                continue;
            }
            let slot_bytes = ring.slot_bytes;
            let length = (one.length as usize).min(slot_bytes);
            let Some(room) = self.frame.get_mut(..length) else {
                continue;
            };
            let copied = ring.data.copy_out(one.slot as usize * slot_bytes, room);
            let _ = ring
                .side
                .complete(&mut ring.ring, one.slot, length as u32, Status::Ok);
            if !copied {
                continue;
            }
            let lease = ferrix_netswitch::steer::Held {
                four: self
                    .follower
                    .as_ref()
                    .and_then(ferrix_netswitch::lease::Follower::lease)
                    .map(|lease| lease.address),
                six: self.six_known().map(|known| known.address),
            };
            let frame = self.frame.get(..length).unwrap_or(&[]);
            let allowed = self
                .steering
                .as_ref()
                .map_or(Err(Dropped::NoLease), |steering| {
                    steering.from_unit(unit, frame, lease)
                });
            match allowed {
                Ok(()) => self.transmit(length),
                Err(why) => self.dropped(Some(unit), why),
            }
        }
        true
    }

    /// What the lease follower saw, told to every unit with a ring (§5): `ADDRESS`, or
    /// `ADDRESS_GONE`, or both for an address that changed.
    fn lease_event(&self, event: LeaseEvent) {
        match event {
            LeaseEvent::Bound(lease)
            | LeaseEvent::Renewed {
                lease, news: true, ..
            } => self.tell_units(Some(lease)),
            LeaseEvent::Changed { now: lease, .. } => {
                self.tell_units(None);
                self.tell_units(Some(lease));
            }
            LeaseEvent::Gone(_) => self.tell_units(None),
            LeaseEvent::Renewed { .. } | LeaseEvent::Nothing | LeaseEvent::Ignored => {}
        }
    }

    /// The machine's IPv6 address now.
    fn six_known(&self) -> Option<ferrix_netswitch::six::Known> {
        self.six.and_then(|six| six.known())
    }

    /// `ADDRESS_SIX` to every unit with a ring, if there is news (§5.4).
    fn six_event(&mut self) {
        let known = self.six_known();
        if known == self.told_six {
            return;
        }
        self.told_six = known;
        for (index, unit) in self.units.iter().enumerate() {
            if unit.ring.is_some() {
                self.tell_unit_six(index, unit.control(), known);
            }
        }
    }

    /// `ADDRESS` for `lease`, or `ADDRESS_GONE` for none, to every unit with a ring.
    fn tell_units(&self, lease: Option<ferrix_netswitch::lease::Lease>) {
        for (index, unit) in self.units.iter().enumerate() {
            if unit.ring.is_some() {
                self.tell_unit(index, unit.control(), lease);
            }
        }
    }

    /// A unit's message: `UNIT_HELLO` is a start, which gets a fresh ring, the old one's
    /// memory unmapped and its frames dropped with it (NET.8), and the lease if one stands.
    ///
    /// What each message gets, by where it came, is [`talk::does`]'s to say. On the kernel's
    /// pair a later `netd` takes a `UNIT_HELLO` for a start of the unit, or for one an earlier
    /// `netd` left unread, and answers both with `AGAIN`.
    fn serve_unit(&mut self, unit: usize, end: End) {
        use ferrix_netswitch::unit::Said;
        let Some(port) = self.units.get(unit) else {
            return;
        };
        let (channel, key) = match (end, port.talk.as_ref()) {
            (End::Pair, _) => (&port.pair, KEY_UNIT),
            (End::Own, Some(talk)) => (talk, KEY_UNIT_TALK),
            (End::Own, None) => return,
        };
        // Room for the longest message a unit's pair carries, the kernel's declaration; a
        // longer one, or one with handles, is read whole and refused, never left queued
        // in front of the unit's next start (ledger 11750 S2).
        let mut bytes = [0_u8; ferrix_native_abi::declared::BYTES];
        let mut handles = [Handle::INVALID; ferrix_native_abi::types::CHANNEL_MAX_HANDLES];
        let got = match channel.read(&mut bytes, &mut handles) {
            Ok(got) => Some((got.bytes, got.handles)),
            Err(channel::ReadError::TooSmall { .. }) => {
                if self.drain.is_empty() {
                    self.drain = alloc::vec![0_u8; ferrix_native_abi::types::CHANNEL_MAX_BYTES];
                }
                // Read whole and refused: not one of a unit's messages.
                channel
                    .read(&mut self.drain, &mut handles)
                    .ok()
                    .map(|got| (usize::MAX, got.handles))
            }
            Err(channel::ReadError::Failed(_)) => None,
        };
        let wake = Signals::READABLE | Signals::PEER_CLOSED;
        // A channel whose other end is gone and empty would wake for ever: a unit's next
        // start speaks on the pair, whose other end the manager keeps.
        if got.is_some()
            || channel
                .wait_one(Signals::PEER_CLOSED, Deadline::At(0))
                .is_err()
        {
            let _ = channel.wait_async(&self.port, wake, key + unit as u64);
        }
        let Some((length, held)) = got else {
            return;
        };
        let offered = port.offer.is_some();
        // Owned from here, so that whatever is not taken below is closed.
        let mut handles = handles
            .into_iter()
            .take(held)
            .map(|handle| OwnedHandle::from_raw(Kernel, handle));
        let (first, second) = (handles.next(), handles.next());
        handles.for_each(drop);
        // One past the room is none of a unit's: no byte stands for it.
        let message = bytes.get(..length).unwrap_or(&[]);
        let said = ferrix_netswitch::unit::later(message);
        let heard = match held {
            0 | 2 if said == Ok(Said::Hello) => Heard::Hello { memory: held == 2 },
            1 if matches!(Message::decode(message), Ok(Message::Ready)) => Heard::Ready,
            _ => Heard::Other,
        };
        match talk::does(self.again, offered, end, heard) {
            Does::CallAgain => self.call_again(unit),
            Does::Offer { in_memory } => {
                let given = first.zip(second).filter(|_| in_memory);
                self.start_unit(unit, given.map(|(ring, data)| [ring, data]));
            }
            Does::Use => {
                if let Some(bell) = first {
                    self.unit_ready(unit, Port::from_owned(bell));
                }
            }
            Does::Pass => {}
            Does::Refuse => {
                let why = said
                    .err()
                    .unwrap_or(ferrix_netswitch::unit::Refused::NotAUnitsMessage);
                self.drops = self.drops.saturating_add(1);
                if self.drops <= SAID_DROPS {
                    ferrix_rt::notice!("netd     unit {unit}'s message refused: {why:?}");
                }
            }
        }
    }

    /// Say `AGAIN` to unit `unit` on the kernel's pair, with one end of a fresh channel: this
    /// `netd`'s conversation with it, in place of any it had.
    fn call_again(&mut self, unit: usize) {
        self.drop_rings(unit);
        let Some(port) = self.units.get_mut(unit) else {
            return;
        };
        port.talk = None;
        let Ok((near, far)) = channel::create(Kernel) else {
            return;
        };
        let _ = near.wait_async(
            &self.port,
            Signals::READABLE | Signals::PEER_CLOSED,
            KEY_UNIT_TALK + unit as u64,
        );
        let again = ferrix_netswitch::unit::Said::Again.encode();
        // As the pair's own end is given a unit: it cannot be made two (`L.object.396`).
        let far = far
            .into_owned()
            .replace(Requested::Exactly(UNIT_NET_RIGHTS))
            .ok();
        if far.is_some_and(|far| port.pair.write_with(&again, [far]).is_ok()) {
            port.talk = Some(near);
        } else if self.may_say() {
            ferrix_rt::notice!("netd     unit {unit} could not be told of this netd");
        }
    }

    /// What unit `unit` had of rings, in use or on offer, goes, its frames with it.
    fn drop_rings(&mut self, unit: usize) {
        let Some(port) = self.units.get_mut(unit) else {
            return;
        };
        let (ring, offer) = (port.ring.take(), port.offer.take());
        let old = ring
            .map(|ring| ring.mapped)
            .into_iter()
            .chain(offer.map(|offer| offer.mapped));
        for (at, bytes) in old.flatten() {
            let _ = self.space.unmap(at, bytes);
        }
    }

    /// A start of unit `unit`: what an earlier one had or was offered goes, its frames with
    /// it (NET.8), and a ring is offered: a fresh one, or, to a unit that only has another
    /// `netd` than before, one in the memory it had from that (`given`), which a unit has no
    /// way to let go of.
    fn start_unit(&mut self, unit: usize, given: Option<[OwnedHandle<Kernel>; 2]>) {
        self.drop_rings(unit);
        let (Some(hello), Some(port)) = (self.interface, self.units.get(unit)) else {
            return;
        };
        let Ok(control) = port.control().as_owned().duplicate(Requested::Same) else {
            return;
        };
        // The unit's channel wakes its key already: `serve_unit` arms it once a message, and
        // a second arming here would leave one more behind at each start.
        let given = given.and_then(|given| self.room_given(&hello, given));
        // With `DUPLICATE`, so that a unit can keep them and give them to the next `netd`; it
        // could hand them on already, with `TRANSFER`.
        let to = To {
            mac: hello.interface.mac,
            name: UNIT_NAME,
            rights: VMO_RIGHTS | Rights::DUPLICATE,
        };
        let offer = given
            .or_else(|| self.make_room(&hello))
            .and_then(|room| self.offer_ring(Channel::from_owned(control), &hello, to, room));
        if offer.is_none() && self.may_say() {
            ferrix_rt::notice!("netd     unit {unit} could be offered no ring");
        }
        if let Some(port) = self.units.get_mut(unit) {
            port.offer = offer;
        }
    }

    /// Unit `unit` took the ring on offer: it is in use, and the unit is told the lease if one
    /// stands. A `Ready` with nothing on offer is an earlier start's, and nothing.
    fn unit_ready(&mut self, unit: usize, bell: Port<Kernel>) {
        let Some(port) = self.units.get_mut(unit) else {
            return;
        };
        let Some(offer) = port.offer.take() else {
            return;
        };
        let kept = matches!(offer.owned, Owned::Given { .. });
        port.ring = Some(offer.taken(bell));
        self.rings_taken = self.rings_taken.saturating_add(1);
        if self.rings_taken == 2 {
            self.second_ring = Some(now());
        }
        // It can say `UNIT_HELLO` as often as it likes.
        if self.may_say() {
            if kept {
                ferrix_rt::notice!("netd     unit {unit} goes on: a ring in the memory it had");
            } else {
                ferrix_rt::notice!(
                    "netd     unit {unit} started: a fresh ring, the old one's frames dropped"
                );
            }
        }
        let lease = self
            .follower
            .as_ref()
            .and_then(ferrix_netswitch::lease::Follower::lease);
        if let (Some(lease), Some(port)) = (lease, self.units.get(unit)) {
            self.tell_unit(unit, port.control(), Some(lease));
        }
        if let (Some(known), Some(port)) = (self.told_six, self.units.get(unit)) {
            self.tell_unit_six(unit, port.control(), Some(known));
        }
    }

    fn publish_all(&mut self) {
        if let Some(wire) = self.wire.as_mut()
            && let Some(bell) = wire.side.publish(&mut wire.ring)
        {
            let _ = wire.bell.queue(bell.key(), bell.packet().data);
        }
        for partition in self
            .partitions
            .iter_mut()
            .chain(self.units.iter_mut().filter_map(|unit| unit.ring.as_mut()))
        {
            if let Some(bell) = partition.side.publish(&mut partition.ring) {
                let _ = partition.bell.queue(bell.key(), bell.packet().data);
            }
        }
    }

    /// Whether anything is left to do before sleeping.
    fn must_go_on(&mut self) -> bool {
        let mut pending = false;
        if let Some(wire) = self.wire.as_mut()
            && matches!(
                wire.side.prepare_to_sleep(&mut wire.ring),
                Ok(Wait::Pending(_))
            )
        {
            pending = true;
        }
        for partition in self
            .partitions
            .iter_mut()
            .chain(self.units.iter_mut().filter_map(|unit| unit.ring.as_mut()))
        {
            if matches!(
                partition.side.prepare_to_sleep(&mut partition.ring),
                Ok(Wait::Pending(_))
            ) {
                pending = true;
            }
        }
        pending
    }

    fn woke(&mut self) {
        if let Some(wire) = self.wire.as_mut() {
            wire.side.woke(&mut wire.ring);
        }
        for partition in self
            .partitions
            .iter_mut()
            .chain(self.units.iter_mut().filter_map(|unit| unit.ring.as_mut()))
        {
            partition.side.woke(&mut partition.ring);
        }
    }

    fn serve_wire_control(&mut self) {
        let Some(wire) = self.wire.as_ref() else {
            return;
        };
        let mut bytes = [0_u8; MAX_MESSAGE];
        match wire.control.read(&mut bytes, &mut []) {
            Ok(got) => {
                if let Ok(Message::Link(up)) =
                    Message::decode(bytes.get(..got.bytes).unwrap_or(&[]))
                {
                    self.tell_link(up);
                }
                if let Some(wire) = self.wire.as_ref() {
                    let wake = Signals::READABLE | Signals::PEER_CLOSED;
                    let _ = wire.control.wait_async(&self.port, wake, KEY_WIRE_CONTROL);
                }
            }
            Err(_) => self.wire_ended(),
        }
    }

    fn run(&mut self) -> i32 {
        // Only `test-netd`'s build: the row's way of killing it, since nothing can
        // from outside.
        let dies_after: Option<u32> =
            option_env!("FERRIX_TEST_NETD_DIES_AFTER").and_then(|text| text.parse().ok());
        // Only `test-services --net`'s restart case: the machine's first `netd` ends by itself
        // so many seconds after a unit's second start took its ring, at the first thing that
        // wakes it. The next one lives on.
        let unit_dies_after: Option<u64> = option_env!("FERRIX_TEST_NETD_UNIT_DIES_AFTER")
            .and_then(|text| text.parse().ok())
            .filter(|_| !self.again);
        let mut turns = 0_u32;
        let wake = Signals::READABLE | Signals::PEER_CLOSED;
        if self.cores.wait_async(&self.port, wake, KEY_CORES).is_err() {
            return 5;
        }
        loop {
            turns = turns.saturating_add(1);
            if dies_after.is_some_and(|after| turns > after) {
                return 99;
            }
            if let (Some(after), Some(taken)) = (unit_dies_after, self.second_ring)
                && now() > taken.saturating_add(after.saturating_mul(NANOS_PER_SECOND))
            {
                return 99;
            }
            let mut live = true;
            if self.wire.is_some() && !self.turn_wire() {
                self.wire_ended();
                live = false;
            }
            for index in 0..MAX_PORTS {
                if !self.turn_partition(index) {
                    ferrix_rt::notice!("netd     partition {index}'s ring broke");
                }
            }
            // Before the units are served: after a long sleep an address may be over.
            self.pass_time();
            self.keep();
            self.six_event();
            for unit in 0..self.units.len() {
                if !self.turn_unit(unit) {
                    ferrix_rt::notice!("netd     unit {unit}'s ring broke");
                }
            }
            self.publish_all();
            if live && self.must_go_on() {
                continue;
            }
            let until = self
                .pending
                .as_ref()
                .map_or(Deadline::Never, |(_, _, until)| Deadline::At(*until));
            match self.port.wait(until) {
                Ok(packet) => match packet.key {
                    KEY_CORES => {
                        self.serve_core();
                        let _ = self.cores.wait_async(&self.port, wake, KEY_CORES);
                    }
                    KEY_PENDING => self.take_up(),
                    KEY_WIRE_CONTROL => self.serve_wire_control(),
                    key if (KEY_PARTITION_CONTROL..KEY_PARTITION_CORES).contains(&key) => {
                        self.serve_partition_control((key - KEY_PARTITION_CONTROL) as usize);
                    }
                    key if (KEY_PARTITION_CORES..KEY_UNIT).contains(&key) => {
                        self.serve_partition_cores((key - KEY_PARTITION_CORES) as usize);
                    }
                    key if (KEY_UNIT..KEY_UNIT + MAX_UNITS).contains(&key) => {
                        self.serve_unit((key - KEY_UNIT) as usize, End::Pair);
                    }
                    key if (KEY_UNIT_TALK..KEY_UNIT_TALK + MAX_UNITS).contains(&key) => {
                        self.serve_unit((key - KEY_UNIT_TALK) as usize, End::Own);
                    }
                    _ => {}
                },
                Err(_) => {
                    if self
                        .pending
                        .as_ref()
                        .is_some_and(|(_, _, until)| now() > *until)
                    {
                        self.pending = None;
                        ferrix_rt::notice!("netd     a driver said no HELLO in time");
                    }
                }
            }
            self.woke();
        }
    }
}

/// Say the wire's state on a partition's `control`.
fn tell(control: &Channel<Kernel>, up: bool) {
    let mut out = [0_u8; MAX_MESSAGE];
    if let Ok(length) = Message::Link(up).encode(&mut out) {
        let _ = control.write(out.get(..length).unwrap_or(&[]));
    }
}

/// The bell in `message`, if it is `Ready` with exactly that; otherwise its handles are
/// left to the caller.
fn ready_bell(message: &[u8], handles: &[Handle]) -> Option<Port<Kernel>> {
    let &[bell] = handles else {
        return None;
    };
    matches!(Message::decode(message), Ok(Message::Ready))
        .then(|| Port::from_owned(OwnedHandle::from_raw(Kernel, bell)))
}

/// Bytes of a ring made here.
const RING_BYTES: usize = 64 * 1024;

/// Bytes of the data of a ring made here, for the wire's own `hello`.
fn data_bytes(hello: &Hello) -> usize {
    (hello.slot_bytes as usize * hello.entries as usize).next_multiple_of(4096)
}

/// One port alone with one partition, which sees exactly today's interface; with more, the
/// uplink and one internal port each.
const fn port_count(partitions: usize) -> usize {
    if partitions > 1 { partitions + 1 } else { 1 }
}

fn main(bootstrap: Bootstrap) -> i32 {
    let Some(start): Option<Channel<Kernel>> = bootstrap else {
        return 1;
    };
    if start
        .wait_one(Signals::READABLE | Signals::PEER_CLOSED, Deadline::Never)
        .is_err()
    {
        return 2;
    }
    // START: devmgr's channel, this process's space, its debug log, the first partition's
    // cores, and the page one `netd` keeps the machine's addresses in for the next.
    let mut bytes = [0_u8; 8];
    let mut handles = [Handle::INVALID; 5];
    let Ok(got) = start.read(&mut bytes, &mut handles) else {
        return 3;
    };
    if got.handles != 5 {
        return 4;
    }
    let again = bytes.get(4..).is_some_and(|before| before != [0; 4]);
    ferrix_rt::log::use_debug_log(handles[2]);
    let Ok(port) = port::create(Kernel) else {
        return 5;
    };
    // The first partition's cores, and from devmgr, who keeps them for every next `netd`,
    // the further ones' (ledger 6226 N.5).
    let first: Channel<Kernel> = Channel::from_owned(OwnedHandle::from_raw(Kernel, handles[3]));
    let mut partition_cores = Vec::with_capacity(MAX_PORTS);
    partition_cores.push(first);
    let mut units = Vec::new();
    // All written before this process ran, so that an empty channel is the end of them:
    // each further end, `devmgr` saying as the kernel said whether it is a partition's
    // cores or a unit's network end (F-147), and of a unit its declaration, which the kernel relayed.
    for _ in 0..ferrix_native_abi::declared::NETD_FURTHER_ENDS {
        let mut said = [0_u8; ferrix_netswitch::unit::GIVEN_BYTES];
        let mut end = [Handle::INVALID; 1];
        let Ok(got) = start.read(&mut said, &mut end) else {
            break;
        };
        if got.handles != 1 {
            break;
        }
        let end = Channel::from_owned(OwnedHandle::from_raw(Kernel, end[0]));
        let said = said.get(..got.bytes).unwrap_or(&[]);
        if said == ferrix_native_abi::declared::FURTHER_PARTITION {
            partition_cores.push(end);
        } else if let Some(declared) = ferrix_netswitch::unit::declared_of(said) {
            units.push(UnitPort {
                pair: end,
                talk: None,
                declared,
                ring: None,
                offer: None,
            });
        } else {
            // A unit's end with no declaration, or any other word: served as nothing, never
            // as a partition's (F-147, NET.4).
            ferrix_rt::notice!("netd     a unit's end refused: no declaration of the kernel's");
        }
    }
    let mut netd = Netd {
        port,
        cores: Channel::from_owned(OwnedHandle::from_raw(Kernel, handles[0])),
        partition_cores,
        asked: [None; MAX_PORTS],
        unasked: [None; MAX_PORTS],
        offers: Ports::default(),
        link: false,
        location: 0,
        space: Space::from_owned(OwnedHandle::from_raw(Kernel, handles[1])),
        pending: None,
        wire: None,
        partitions: Ports::default(),
        switch: None,
        frame: Vec::new(),
        interface: None,
        rings_taken: 0,
        second_ring: None,
        again,
        units,
        steering: None,
        six: None,
        told_six: None,
        page: Vmo::from_owned(OwnedHandle::from_raw(Kernel, handles[4])),
        wrote: None,
        records: 0,
        follower: None,
        drops: 0,
        lines: core::cell::Cell::new(0),
        drain: Vec::new(),
    };
    ferrix_rt::notice!(
        "netd     up: {} partitions, {} service units",
        netd.partition_cores.len(),
        netd.units.len()
    );
    netd.run()
}

/// A native service unit: its end of the kernel's pair, its declaration, and its
/// ring, made at each of its starts.
struct UnitPort {
    /// The kernel's pair: where the machine's first `netd` and the unit talk, and where a
    /// later one only says `AGAIN`.
    pair: Channel<Kernel>,
    /// A later `netd`'s own channel with the unit.
    talk: Option<Channel<Kernel>>,
    declared: ferrix_native_abi::declared::Declared,
    ring: Option<Partition>,
    /// The ring its last start was offered, until it takes it.
    offer: Option<Offer>,
}

impl UnitPort {
    /// Where this `netd` and the unit talk.
    fn control(&self) -> &Channel<Kernel> {
        self.talk.as_ref().unwrap_or(&self.pair)
    }
}

/// A declaration the kernel relayed as the steering table takes it.
fn steered(declared: &ferrix_native_abi::declared::Declared) -> ferrix_netswitch::steer::Declared {
    use ferrix_netswitch::steer::{Declared, Protocol};
    let mut out = Declared::default();
    for (slot, port) in out.tcp.iter_mut().zip(declared.tcp()) {
        *slot = port;
        out.tcp_count += 1;
    }
    for (slot, port) in out.udp.iter_mut().zip(declared.udp()) {
        *slot = port;
        out.udp_count += 1;
    }
    for (slot, (protocol, first, last)) in out.ranges.iter_mut().zip(declared.ranges()) {
        let protocol = if protocol == ferrix_native_abi::declared::TCP {
            Protocol::Tcp
        } else {
            Protocol::Udp
        };
        *slot = Some((protocol, first, last));
        out.range_count += 1;
    }
    out
}
