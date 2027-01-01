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

use alloc::vec;
use alloc::vec::Vec;
use core::alloc::{GlobalAlloc, Layout};
use core::cell::UnsafeCell;

use ferrix_blkclient::{Mapped, Shared, held_mapping};
use ferrix_devmgr_proto::{CORE_BYTES, CoreOpen, CoreOpened, CorePublished};
use ferrix_native_abi::handle::Handle;
use ferrix_native_abi::nr;
use ferrix_native_abi::rights::Requested;
use ferrix_native_abi::signals::Signals;
use ferrix_netring::control::{
    CONTROL_RIGHTS, HELLO_RIGHTS, Hello, Interface, MAX_MESSAGE, Message, PORT_RIGHTS, Refusal,
    VMO_RIGHTS,
};
use ferrix_netring::driver::DriverSide;
use ferrix_netring::kernel::{Completed, KernelSide};
use ferrix_netring::layout::{Op, Status, Submission};
use ferrix_netring::{RingMemory, Wait};
use ferrix_netswitch::lease::Event as LeaseEvent;
use ferrix_netswitch::steer::{Dropped, FromWire};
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
/// How long a partition has to answer a `CORE_OPEN` or a HELLO.
const PARTITION_PATIENCE_NANOS: u64 = 10_000_000_000;
/// How long a driver has between its `CORE_OPEN` and its HELLO.
const HELLO_PATIENCE_NANOS: u64 = 10_000_000_000;
/// Keys on the one port, past the rings' two bells.
/// The internal link's interface in each partition.
const INTERNAL_NAME: &[u8] = b"int0";
const KEY_CORES: u64 = 16;
const KEY_PENDING: u64 = 17;
const KEY_WIRE_CONTROL: u64 = 18;
const KEY_PARTITION_CONTROL: u64 = 32;
/// A native service unit's channel, past this by its index.
const KEY_UNIT: u64 = 64;
/// The most units, as the steering table holds them.
const MAX_UNITS: u64 = ferrix_netswitch::steer::MAX_UNITS as u64;
/// A unit's interface's name.
const UNIT_NAME: &[u8] = b"eth0";
/// How many dropped frames are said, the rest only counted.
const SAID_DROPS: u64 = 16;
const NANOS_PER_SECOND: u64 = 1_000_000_000;

/// A bump over mapped VMOs: this program allocates at its start and at a driver's, a
/// fixed amount each, and frees nothing it would use again but through its reuse below.
struct Bump(UnsafeCell<(usize, usize)>);

// SAFETY: one thread.
unsafe impl Sync for Bump {}

#[global_allocator]
static HEAP: Bump = Bump(UnsafeCell::new((0, 0)));

// SAFETY: a block is live and unshared for ever: dealloc does nothing, and the bytes
// come from a mapping this keeps.
unsafe impl GlobalAlloc for Bump {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: one thread; no other reference lives now.
        let state = unsafe { &mut *self.0.get() };
        let size = layout.size().max(1);
        let mut start = state.0.next_multiple_of(layout.align().max(1));
        if state.0 == 0 || start + size > state.1 {
            let bytes = (size.next_multiple_of(4096)).max(256 * 1024);
            let Ok(made) = vmo::create(Kernel, bytes) else {
                return core::ptr::null_mut();
            };
            let Ok(at) = made.map(None, bytes, Protection::ReadWrite, 0) else {
                return core::ptr::null_mut();
            };
            state.1 = at + bytes;
            start = at;
        }
        state.0 = start + size;
        start as *mut u8
    }

    unsafe fn dealloc(&self, _: *mut u8, _: Layout) {}
}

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
    location: u32,
}

/// A partition, this side of its ring.
struct Partition {
    control: Channel<Kernel>,
    side: DriverSide,
    ring: Memory,
    data: Shared,
    bell: Port<Kernel>,
    /// Receive slots its core has given, waiting for a frame.
    empty: Vec<u32>,
    slot_bytes: usize,
    /// Kept: the mappings are this ring's for the partition's life.
    _vmos: [Vmo<Kernel>; 2],
    /// Where they are mapped here, and how long: a unit's ring is unmapped when a new
    /// start of the unit asks for a fresh one (NET.8).
    mapped: [(usize, usize); 2],
}

struct Netd {
    port: Port<Kernel>,
    /// `devmgr` asks here for the wire's driver's control channel.
    cores: Channel<Kernel>,
    /// The partitions' cores, to ask for their rings.
    partition_cores: Vec<Channel<Kernel>>,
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
    /// Each native service unit: its end of the kernel's pair and what the kernel declared.
    units: Vec<UnitPort>,
    /// The Linux side's DHCP lease, as `netd` follows it from the frames (§5).
    follower: Option<ferrix_netswitch::lease::Follower>,
    /// The machine's IPv6 address, followed the same way (§5.4), and what the units were
    /// last told of it.
    six: Option<ferrix_netswitch::six::Follower>,
    told_six: Option<ferrix_netswitch::six::Known>,
    /// Frames dropped by the steering table's rules.
    drops: u64,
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
        match self.wire_from(control, location) {
            Ok(mac_of_wire) => {
                ferrix_rt::notice!("netd     the wire is up at {location:#x}");
                let _ = self.cores.write(&CorePublished { location }.encode());
                if self.switch.is_none() {
                    self.switch = Some(Switch::new(
                        mac_of_wire,
                        port_count(self.partition_cores.len()),
                    ));
                    self.open_partitions();
                    self.declare_units(mac_of_wire);
                }
                self.tell_link(true);
            }
            Err(why) => ferrix_rt::notice!("netd     {location:#x}: refused: {why:?}"),
        }
    }

    fn wire_from(&mut self, control: Channel<Kernel>, location: u32) -> Result<[u8; 6], Refusal> {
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
            location,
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
                    "netd     unit {} (row {}) declared by the kernel: {} TCP, {} UDP, {} ranges",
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
        self.follower = Some(ferrix_netswitch::lease::Follower::new(wire));
        self.six = Some(ferrix_netswitch::six::Follower::new(wire));
        // Each unit's UNIT_HELLO, already queued or still to come.
        let wake = Signals::READABLE | Signals::PEER_CLOSED;
        for (index, unit) in self.units.iter().enumerate() {
            let _ = unit
                .control
                .wait_async(&self.port, wake, KEY_UNIT + index as u64);
        }
    }

    /// Each partition's ring, made as a driver makes one, opened as `devmgr` opens one.
    fn open_partitions(&mut self) {
        let Some(hello) = self.interface else {
            return;
        };
        let Some(switch) = self.switch else {
            return;
        };
        for port in 0..port_count(self.partition_cores.len()) {
            match self.open_partition(port, &hello, &switch) {
                Some(partition) => {
                    self.partitions.set(port, partition);
                    ferrix_rt::notice!("netd     port {port} is up");
                }
                None => ferrix_rt::notice!("netd     port {port} took no interface"),
            }
        }
    }

    fn open_partition(&self, index: usize, hello: &Hello, switch: &Switch) -> Option<Partition> {
        // Port 0 is the first partition's uplink, ports 1 up the internal link's, its
        // own first (`ferrix_netswitch`): a partition's cores by its index on that link.
        let cores = self.partition_cores.get(index.saturating_sub(1))?;
        let location = self.wire.as_ref()?.location | (index as u32) << 24;
        let open = CoreOpen {
            call: u32::try_from(nr::NET_RING_CREATE).ok()?,
            location,
        };
        cores.write(&open.encode()).ok()?;
        let until = Deadline::At(now().saturating_add(PARTITION_PATIENCE_NANOS));
        let _ = cores
            .wait_one(Signals::READABLE | Signals::PEER_CLOSED, until)
            .ok()?;
        let mut bytes = [0_u8; CORE_BYTES];
        let mut handles = [Handle::INVALID; 1];
        let got = cores.read(&mut bytes, &mut handles).ok()?;
        let opened = CoreOpened::decode(bytes.get(..got.bytes)?)?;
        if opened.status != 0 || got.handles != 1 {
            return None;
        }
        let control: Channel<Kernel> =
            Channel::from_owned(OwnedHandle::from_raw(Kernel, handles[0]));
        let name = if index == 0 {
            hello.interface.name()
        } else {
            INTERNAL_NAME
        };
        self.offer_ring(
            control,
            hello,
            switch.mac(index)?,
            name,
            KEY_PARTITION_CONTROL + index as u64,
        )
    }

    /// A ring made here, as a driver makes one, offered on `control` with an interface of
    /// `mac` and `name`, and taken once the other side says `Ready`: a partition's core's,
    /// or a native service unit's (NATIVE-SERVICES-NET.md §2). Its control channel then
    /// wakes `key` on this side's port.
    fn offer_ring(
        &self,
        control: Channel<Kernel>,
        hello: &Hello,
        mac: [u8; 6],
        name: &[u8],
        key: u64,
    ) -> Option<Partition> {
        // This partition's memory: made here, charged here, bounded by the wire's own
        // ring: as many entries, as many bytes a slot.
        let slot_bytes = hello.slot_bytes as usize;
        let data_bytes = (slot_bytes * hello.entries as usize).next_multiple_of(4096);
        let ring_bytes = 64 * 1024_usize;
        let ring_vmo: Vmo<Kernel> = vmo::create(Kernel, ring_bytes).ok()?;
        let data_vmo: Vmo<Kernel> = vmo::create(Kernel, data_bytes).ok()?;
        let ring_at = ring_vmo
            .map(None, ring_bytes, Protection::ReadWrite, 0)
            .ok()?;
        let data_at = data_vmo
            .map(None, data_bytes, Protection::ReadWrite, 0)
            .ok()?;
        // SAFETY: mapped above for the partition's life, and this the only name here.
        let ring = unsafe { Shared::from_raw(ring_at, ring_bytes) };
        // SAFETY: as `ring`.
        let data = unsafe { Shared::from_raw(data_at, data_bytes) };
        let mut ring = Memory(ring);
        let side =
            DriverSide::create(&mut ring, ring_bytes, hello.entries, hello.slot_bytes).ok()?;
        let interface = Interface::new(name, mac, hello.interface.mtu, hello.interface.flags);
        let offer = Message::Hello(Hello {
            version: hello.version,
            entries: hello.entries,
            slot_bytes: hello.slot_bytes,
            interface,
        });
        let mut out = [0_u8; MAX_MESSAGE];
        let length = offer.encode(&mut out).ok()?;
        let share = |vmo: &Vmo<Kernel>| {
            vmo.as_owned()
                .duplicate(Requested::Exactly(VMO_RIGHTS))
                .ok()
        };
        let given = self
            .port
            .as_owned()
            .duplicate(Requested::Exactly(PORT_RIGHTS))
            .ok()?;
        control
            .write_with(
                out.get(..length)?,
                [share(&ring_vmo)?, share(&data_vmo)?, given],
            )
            .ok()?;
        let until = Deadline::At(now().saturating_add(PARTITION_PATIENCE_NANOS));
        let _ = control
            .wait_one(Signals::READABLE | Signals::PEER_CLOSED, until)
            .ok()?;
        let mut answer = [0_u8; MAX_MESSAGE];
        let mut ready = [Handle::INVALID; 1];
        let got = control.read(&mut answer, &mut ready).ok()?;
        if !matches!(
            Message::decode(answer.get(..got.bytes)?),
            Ok(Message::Ready)
        ) || got.handles != 1
        {
            return None;
        }
        let bell = Port::from_owned(OwnedHandle::from_raw(Kernel, ready[0]));
        let _ = control.wait_async(&self.port, Signals::READABLE | Signals::PEER_CLOSED, key);
        Some(Partition {
            control,
            side,
            ring,
            data,
            bell,
            empty: Vec::with_capacity(hello.entries as usize),
            slot_bytes,
            _vmos: [ring_vmo, data_vmo],
            mapped: [(ring_at, ring_bytes), (data_at, data_bytes)],
        })
    }

    /// Tell every partition the wire's state, as its driver would.
    fn tell_link(&self, up: bool) {
        let mut out = [0_u8; MAX_MESSAGE];
        let Ok(length) = Message::Link(up).encode(&mut out) else {
            return;
        };
        for partition in self.partitions.iter() {
            let _ = partition.control.write(out.get(..length).unwrap_or(&[]));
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
            let Some(slot) = partition.empty.pop() else {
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

    /// One partition's turn, up to the budget.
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
            return false;
        };
        for one in taken.iter().take(consumed.taken) {
            let Some(partition) = self.partitions.get_mut(index) else {
                return true;
            };
            if one.op == Op::Receive {
                partition.empty.push(one.slot);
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
        let Some(slot) = ring.empty.pop() else {
            return;
        };
        if ring.data.copy_in(slot as usize * ring.slot_bytes, frame) {
            let _ = ring
                .side
                .complete(&mut ring.ring, slot, length as u32, Status::Ok);
        }
    }

    /// One unit's turn, up to the budget: its frames to the wire, each held to the
    /// steering table's rules with the lease held now (§3, NET.1-NET.3).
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
            return false;
        };
        for one in taken.iter().take(consumed.taken) {
            let Some(ring) = self.units.get_mut(unit).and_then(|unit| unit.ring.as_mut()) else {
                return true;
            };
            if one.op == Op::Receive {
                ring.empty.push(one.slot);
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
                tell_unit_six(index, &unit.control, known);
            }
        }
    }

    /// `ADDRESS` for `lease`, or `ADDRESS_GONE` for none, to every unit with a ring.
    fn tell_units(&self, lease: Option<ferrix_netswitch::lease::Lease>) {
        for (index, unit) in self.units.iter().enumerate() {
            if unit.ring.is_some() {
                tell_unit(index, &unit.control, lease);
            }
        }
    }

    /// A unit's message: `UNIT_HELLO` is a start, which gets a fresh ring, the old one's
    /// memory unmapped and its frames dropped with it (NET.8), and the lease if one stands.
    fn serve_unit(&mut self, unit: usize) {
        let Some(port) = self.units.get(unit) else {
            return;
        };
        // Room for the longest message a unit's pair carries, the kernel's declaration; a
        // longer one, or one with handles, is read whole and refused, never left queued
        // in front of the unit's next start (ledger 11750 S2).
        let mut bytes = [0_u8; ferrix_native_abi::declared::BYTES];
        let mut handles = [Handle::INVALID; ferrix_native_abi::types::CHANNEL_MAX_HANDLES];
        let got = match port.control.read(&mut bytes, &mut handles) {
            Ok(got) => Some((got.bytes, got.handles)),
            Err(channel::ReadError::TooSmall { .. }) => {
                if self.drain.is_empty() {
                    self.drain = alloc::vec![0_u8; ferrix_native_abi::types::CHANNEL_MAX_BYTES];
                }
                // Read whole and refused: not one of a unit's messages.
                port.control
                    .read(&mut self.drain, &mut handles)
                    .ok()
                    .map(|got| (usize::MAX, got.handles))
            }
            Err(channel::ReadError::Failed(_)) => None,
        };
        for &handle in handles.iter().take(got.map_or(0, |(_, held)| held)) {
            drop(OwnedHandle::from_raw(Kernel, handle));
        }
        let wake = Signals::READABLE | Signals::PEER_CLOSED;
        let _ = port
            .control
            .wait_async(&self.port, wake, KEY_UNIT + unit as u64);
        // A message with handles, or past the room, is none of a unit's: a lone zero byte
        // stands for it.
        let heard = got.map(|(length, held)| {
            let message = bytes.get(..length).filter(|_| held == 0).unwrap_or(&[0; 1]);
            ferrix_netswitch::unit::later(message)
        });
        let said = match heard {
            Some(Ok(said)) => Some(said),
            Some(Err(why)) => {
                self.drops = self.drops.saturating_add(1);
                if self.drops <= SAID_DROPS {
                    ferrix_rt::notice!("netd     unit {unit}'s message refused: {why:?}");
                }
                None
            }
            None => None,
        };
        if said != Some(ferrix_netswitch::unit::Said::Hello) {
            return;
        }
        if let Some(old) = self.units.get_mut(unit).and_then(|port| port.ring.take()) {
            for (at, bytes) in old.mapped {
                let _ = self.space.unmap(at, bytes);
            }
        }
        let (Some(hello), Some(port)) = (self.interface, self.units.get(unit)) else {
            return;
        };
        let Ok(control) = port.control.as_owned().duplicate(Requested::Same) else {
            return;
        };
        let mac = hello.interface.mac;
        let ring = self.offer_ring(
            Channel::from_owned(control),
            &hello,
            mac,
            UNIT_NAME,
            KEY_UNIT + unit as u64,
        );
        let fresh = ring.is_some();
        if let Some(port) = self.units.get_mut(unit) {
            port.ring = ring;
        }
        if fresh {
            ferrix_rt::notice!(
                "netd     unit {unit} started: a fresh ring, the old one's frames dropped"
            );
            let lease = self
                .follower
                .as_ref()
                .and_then(ferrix_netswitch::lease::Follower::lease);
            if let (Some(lease), Some(port)) = (lease, self.units.get(unit)) {
                tell_unit(unit, &port.control, Some(lease));
            }
            if let (Some(known), Some(port)) = (self.told_six, self.units.get(unit)) {
                tell_unit_six(unit, &port.control, Some(known));
            }
        } else {
            ferrix_rt::notice!("netd     unit {unit} took no ring");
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
        // Only `test-services --net`'s F-147 case: a `netd` that serves a unit ends after so
        // many turns, so that `devmgr` starts it again; one that serves none lives on.
        let unit_dies_after: Option<u32> =
            option_env!("FERRIX_TEST_NETD_UNIT_DIES_AFTER").and_then(|text| text.parse().ok());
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
            if !self.units.is_empty() && unit_dies_after.is_some_and(|after| turns > after) {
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
            if let Some(event) = self
                .follower
                .as_mut()
                .map(|follower| follower.tick(now() / NANOS_PER_SECOND))
            {
                self.lease_event(event);
            }
            if let Some(six) = self.six.as_mut() {
                six.tick(now() / NANOS_PER_SECOND);
            }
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
                    key if (KEY_UNIT..KEY_UNIT + MAX_UNITS).contains(&key) => {
                        self.serve_unit((key - KEY_UNIT) as usize);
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
    // START: devmgr's channel, this process's space, its debug log, a partition's cores each.
    let mut bytes = [0_u8; 8];
    let mut handles = [Handle::INVALID; 4];
    let Ok(got) = start.read(&mut bytes, &mut handles) else {
        return 3;
    };
    if got.handles != 4 {
        return 4;
    }
    ferrix_rt::log::use_debug_log(handles[2]);
    let Ok(port) = port::create(Kernel) else {
        return 5;
    };
    // The first partition's cores, and from devmgr, who keeps them for every next `netd`,
    // the further ones' (ledger 6226 N.5).
    let first: Channel<Kernel> = Channel::from_owned(OwnedHandle::from_raw(Kernel, handles[3]));
    let mut partition_cores = Vec::with_capacity(MAX_PORTS);
    partition_cores.push(first);
    let mut unit_ends = Vec::new();
    // All written before this process ran, so that an empty channel is the end of them:
    // each further end, `devmgr` saying as the kernel said whether it is a partition's
    // cores or a unit's network end (F-147).
    for _ in 0..ferrix_native_abi::declared::NETD_FURTHER_ENDS {
        let mut said = [0_u8; 8];
        let mut end = [Handle::INVALID; 1];
        match start.read(&mut said, &mut end) {
            Ok(got) if got.handles == 1 => {
                let end = Channel::from_owned(OwnedHandle::from_raw(Kernel, end[0]));
                // Only `PART` is a partition's: a unit's end, or any other word, is
                // served only as a unit, with the kernel's `FXSP`.
                if said == ferrix_native_abi::declared::FURTHER_PARTITION {
                    partition_cores.push(end);
                } else {
                    unit_ends.push(end);
                }
            }
            _ => break,
        }
    }
    // Each native service unit's pair, made by the kernel, its `FXSP` the first message
    // (NATIVE-SERVICES-NET.md §2, NET.4): taken only as the kernel's, and a unit's end
    // without it is served as nothing, never as a partition's (F-147).
    let (units, unserved) = units_of(unit_ends);
    // A unit's end without the kernel's `FXSP` is served as nothing (F-147).
    drop(unserved);
    let mut netd = Netd {
        port,
        cores: Channel::from_owned(OwnedHandle::from_raw(Kernel, handles[0])),
        partition_cores,
        space: Space::from_owned(OwnedHandle::from_raw(Kernel, handles[1])),
        pending: None,
        wire: None,
        partitions: Ports::default(),
        switch: None,
        frame: Vec::new(),
        interface: None,
        units,
        steering: None,
        six: None,
        told_six: None,
        follower: None,
        drops: 0,
        drain: Vec::new(),
    };
    ferrix_rt::notice!(
        "netd     up: {} partitions, {} service units",
        netd.partition_cores.len(),
        netd.units.len()
    );
    netd.run()
}

/// A native service unit: its end of the kernel's pair, what the kernel declared, and its
/// ring, made at each of its starts.
struct UnitPort {
    control: Channel<Kernel>,
    declared: ferrix_native_abi::declared::Declared,
    ring: Option<Partition>,
}

/// `ADDRESS_SIX` for `known` on unit `unit`'s channel.
fn tell_unit_six(
    unit: usize,
    control: &Channel<Kernel>,
    known: Option<ferrix_netswitch::six::Known>,
) {
    if control
        .write(&ferrix_netswitch::unit::Six(known).encode())
        .is_err()
    {
        ferrix_rt::notice!("netd     unit {unit} was not told the IPv6 address");
    }
}

/// `ADDRESS` for `lease`, or `ADDRESS_GONE`, on unit `unit`'s channel.
fn tell_unit(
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
    if control.write(&said.encode()).is_err() {
        ferrix_rt::notice!("netd     unit {unit} could not be told its address");
    }
}

/// The units among `ends`, each taken only with the kernel's `FXSP` as its first message
/// (`ferrix_netswitch::unit::first`); an end without it is a unit's still, so it is
/// refused and served as nothing: a restarted `netd` finds no `FXSP` left and serves no
/// unit until the machine boots again (F-147, the MVP's limit).
fn units_of(ends: Vec<Channel<Kernel>>) -> (Vec<UnitPort>, Vec<Channel<Kernel>>) {
    let mut units = Vec::with_capacity(ends.len());
    let mut unserved = Vec::new();
    for (index, end) in ends.into_iter().enumerate() {
        let mut bytes = [0_u8; ferrix_native_abi::declared::BYTES + 1];
        let mut none = [Handle::INVALID; 0];
        let taken = match end.read_attested(&mut bytes, &mut none) {
            Ok((got, writer)) => ferrix_netswitch::unit::first(
                ferrix_netswitch::unit::Writer {
                    process: writer.process,
                    job: writer.job,
                },
                bytes.get(..got.bytes).unwrap_or(&[]),
            )
            .map_err(|why| ferrix_rt::notice!("netd     unit end {index} refused: {why:?}")),
            Err(_) => {
                ferrix_rt::notice!(
                    "netd     unit end {index} refused: no declaration of the kernel's on it"
                );
                Err(())
            }
        };
        match taken {
            Ok(declared) => units.push(UnitPort {
                control: end,
                declared,
                ring: None,
            }),
            Err(()) => unserved.push(end),
        }
    }
    (units, unserved)
}

/// A kernel-written declaration as the steering table takes it.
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
