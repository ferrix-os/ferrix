//! A test image of a native service unit on the network
//! (`docs/microkernel/NATIVE-SERVICES-NET.md` §7): `test-services --net`'s archive alone carries
//! it. It never ships in a product image.
//!
//! It reads its start (`partmgr`'s `services.rs` says its form) for its network end, says
//! `UNIT_HELLO` there, takes the ring `netd` offers as a partition's core takes one (the
//! ring's kernel side), waits for `ADDRESS`, and runs this tree's TCP/IP stack over the ring
//! with the lease's address: it answers TCP 7 with what it is sent, and says each echo.

#![no_std]
#![no_main]

extern crate alloc;

use alloc::vec;
use alloc::vec::Vec;
use core::alloc::{GlobalAlloc, Layout};
use core::cell::UnsafeCell;

use ferrix_blkclient::{Mapped, Shared, held_mapping};
use ferrix_native_abi::handle::Handle;
use ferrix_native_abi::rights::Requested;
use ferrix_native_abi::signals::Signals;
use ferrix_net::addr::{Endpoint, IpAddress, IpCidr, Ipv4};
use ferrix_net::iface::{Address, Interface};
use ferrix_net::route::{Origin, Route};
use ferrix_net::{Config, Family, SocketId, Stack};
use ferrix_netring::control::{MAX_MESSAGE, Message, PORT_RIGHTS, VMO_RIGHTS};
use ferrix_netring::kernel::{Completed, KernelSide};
use ferrix_netring::layout::{Op, Status};
use ferrix_netring::{RingMemory, Wait};
use ferrix_netswitch::unit::Said;
use ferrix_rt::native::channel::{self, Channel};
use ferrix_rt::native::handle::{Deadline, Object as _, OwnedHandle};
use ferrix_rt::native::pending::Protection;
use ferrix_rt::native::port::{self, Port};
use ferrix_rt::native::vmo::{self, Vmo};
use ferrix_rt::{Bootstrap, Kernel};

ferrix_rt::entry!(main);

/// The start's first bytes, as the manager writes them.
const START: [u8; 8] = *b"FXUNIT01";
/// Bytes of the start's head and of one end in it.
const HEAD: usize = 16;
const END: usize = 33;
/// The port it answers on.
const ECHO_PORT: u16 = 7;
/// How long to wait for `netd`, in nanoseconds.
const PATIENCE: u64 = 60_000_000_000;
/// Frames a turn.
const BUDGET: usize = 32;
/// The most connections it serves at once.
const MOST: usize = 4;

/// A bump over mapped VMOs, as `netd`'s: nothing freed is used again.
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

/// The ring's memory, in the net ring's trait.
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

/// The monotonic clock, in nanoseconds.
fn now() -> u64 {
    ferrix_rt::native::lift_calls::clock_read(Kernel, 0).unwrap_or(0)
}

/// The ring `netd` made, this side of it.
struct Ring {
    side: KernelSide,
    ring: Memory,
    data: Shared,
    bell: Port<Kernel>,
    slot_bytes: usize,
    entries: u32,
    mac: [u8; 6],
    mtu: u32,
}

/// The memory of the ring this process has, mapped here for its life: it has no way to
/// unmap it, so the next `netd` is given it back for its ring.
struct Room {
    /// The ring's object and its data's, to give again.
    own: [OwnedHandle<Kernel>; 2],
    mapped: [Mapped<Kernel>; 2],
}

impl Room {
    /// What `netd` offered, held and mapped.
    fn take(ring: OwnedHandle<Kernel>, data: OwnedHandle<Kernel>) -> Option<Room> {
        let map = |handle: &OwnedHandle<Kernel>| {
            let copy = handle.duplicate(Requested::Exactly(VMO_RIGHTS)).ok()?;
            Some(held_mapping(Vmo::from_owned(copy))?.0)
        };
        let mapped = [map(&ring)?, map(&data)?];
        Some(Room {
            own: [ring, data],
            mapped,
        })
    }

    /// Both as memory, the ring first.
    fn shared(&self) -> [Shared; 2] {
        // SAFETY: mapped for the process's life, and no other name for it is used: the last
        // ring's went with the `netd` that made it (`Netd::cut`).
        let of = |one: &Mapped<Kernel>| unsafe { Shared::from_raw(one.address(), one.bytes()) };
        let [ring, data] = &self.mapped;
        [of(ring), of(data)]
    }

    /// `UNIT_HELLO` on `own`, with the memory if there is any and it can be given.
    fn hello(room: Option<&Room>, own: &Channel<Kernel>) -> bool {
        let hello = Said::Hello.encode();
        let copies = room.and_then(|room| {
            let copy =
                |one: &OwnedHandle<Kernel>| one.duplicate(Requested::Exactly(VMO_RIGHTS)).ok();
            let [ring, data] = &room.own;
            Some([copy(ring)?, copy(data)?])
        });
        match copies {
            Some(copies) => own.write_with(&hello, copies).is_ok(),
            None => own.write(&hello).is_ok(),
        }
    }
}

fn main(bootstrap: Bootstrap) -> i32 {
    let Some(start): Option<Channel<Kernel>> = bootstrap else {
        return 1;
    };
    let Some((net, generation)) = network_end(&start) else {
        ferrix_rt::notice!("service-echo  FAILED: no network end in its start");
        return 2;
    };
    let Ok(port) = port::create(Kernel) else {
        return 3;
    };
    if net.write(&Said::Hello.encode()).is_err() {
        ferrix_rt::notice!("service-echo  FAILED: its UNIT_HELLO was not taken");
        return 4;
    }
    let mut netd = Netd {
        pair: &net,
        own: None,
        room: None,
        cut: false,
    };
    let Some((ring, address)) = netd.first(&port) else {
        return 5;
    };
    let (address, prefix, router) = address;
    let [a, b, c, d] = address;
    ferrix_rt::notice!(
        "service-echo  up at {a}.{b}.{c}.{d}/{prefix}, its ring fresh, TCP {ECHO_PORT}"
    );
    let status = serve(
        ring,
        (&port, &mut netd),
        (address, prefix, router),
        generation,
    );
    if status == PLANTED {
        declare_again(&net);
    }
    status
}

/// The lease, as `netd` says it: the address, its prefix and the router.
type Lease = ([u8; 4], u8, [u8; 4]);

/// One message, its handles owned.
struct Heard {
    bytes: [u8; MAX_MESSAGE],
    length: usize,
    handles: [Option<OwnedHandle<Kernel>>; 3],
}

impl Heard {
    /// The next message on `channel`, if one is there.
    fn on(channel: &Channel<Kernel>) -> Option<Heard> {
        let mut bytes = [0_u8; MAX_MESSAGE];
        let mut handles = [Handle::INVALID; 3];
        let got = channel.read(&mut bytes, &mut handles).ok()?;
        let mut count = 0;
        let handles = handles.map(|handle| {
            count += 1;
            (count <= got.handles).then(|| OwnedHandle::from_raw(Kernel, handle))
        });
        Some(Heard {
            bytes,
            length: got.bytes,
            handles,
        })
    }

    fn said(&self) -> &[u8] {
        self.bytes.get(..self.length).unwrap_or(&[])
    }
}

/// Where the unit hears `netd`: on the kernel's pair, where the machine's first one talks
/// and any later one says `AGAIN`, and on the channel the last `AGAIN` came with.
struct Netd<'a> {
    pair: &'a Channel<Kernel>,
    own: Option<Channel<Kernel>>,
    /// The ring's memory, whoever the ring is shared with.
    room: Option<Room>,
    /// Whether the ring in use is the last `netd`'s: its memory was given to the next one,
    /// and nothing here touches it until that offers its ring.
    cut: bool,
}

impl Netd<'_> {
    /// What came since the last turn, on either. A `netd` other than before is answered with
    /// `UNIT_HELLO` on its own channel. A ring offered is taken whenever it comes, and the
    /// last one is the one in use: the connections stay as they are, over a wire that was
    /// pulled and put back.
    fn heard(&mut self, port: &Port<Kernel>) -> (Option<Ring>, Option<Lease>) {
        let (mut ring, mut lease) = (None, None);
        while let Some(heard) = Heard::on(self.pair) {
            if Said::parse(heard.said()) == Some(Said::Again) {
                let [Some(own), ..] = heard.handles else {
                    continue;
                };
                let own = Channel::from_owned(own);
                self.cut = true;
                let answered = Room::hello(self.room.as_ref(), &own);
                ferrix_rt::notice!("service-echo  another netd, answered: {answered}");
                // Nothing the last one said stands: its ring is nobody's.
                (ring, self.own) = (None, Some(own));
            } else {
                take(
                    self.pair,
                    (heard, &mut self.room),
                    port,
                    &mut ring,
                    &mut lease,
                );
            }
        }
        if let Some(own) = self.own.as_ref() {
            while let Some(heard) = Heard::on(own) {
                take(own, (heard, &mut self.room), port, &mut ring, &mut lease);
            }
        }
        self.cut &= ring.is_none();
        (ring, lease)
    }

    /// The first ring and the first lease, each waited for and the last of each taken.
    fn first(&mut self, port: &Port<Kernel>) -> Option<(Ring, Lease)> {
        let until = now().saturating_add(PATIENCE);
        let (mut ring, mut lease) = (None, None);
        while now() < until {
            let (fresh, said) = self.heard(port);
            ring = fresh.or(ring);
            lease = said.or(lease);
            match (ring, lease) {
                (Some(ring), Some(lease)) => return Some((ring, lease)),
                (left, other) => (ring, lease) = (left, other),
            }
            let _ = port.wait(Deadline::At(now().saturating_add(10_000_000)));
        }
        let missing = if ring.is_none() {
            "no ring"
        } else {
            "no ADDRESS"
        };
        ferrix_rt::notice!("service-echo  FAILED: {missing} from netd");
        None
    }
}

/// `heard` on `net`: a ring offered, the lease, or a `CORE_OPEN` (F-147's case).
fn take(
    net: &Channel<Kernel>,
    (heard, room): (Heard, &mut Option<Room>),
    port: &Port<Kernel>,
    ring: &mut Option<Ring>,
    lease: &mut Option<Lease>,
) {
    if let Some(Said::Address {
        address,
        prefix,
        router,
    }) = Said::parse(heard.said())
    {
        *lease = Some((address, prefix, router));
    } else if matches!(Message::decode(heard.said()), Ok(Message::Hello(_))) {
        *ring = take_ring(net, heard, port, room);
    } else {
        answer_core_open(net, heard.said(), port);
    }
}

/// The status of the start that planted its frames and ends.
const PLANTED: i32 = 3;

/// A declaration of its own after the kernel's (NET.4): TCP 8 for its row, which `netd`
/// must refuse and steer nothing by, said on the unit's pair after its `UNIT_HELLO`.
fn declare_again(net: &Channel<Kernel>) {
    // One TCP port (the count at the payload's first byte), port 8 its first slot.
    let mut ports = [0_u8; ferrix_native_abi::declared::PORTS_BYTES];
    let head = [1_u8, 0, 0, 0].into_iter().chain(8_u16.to_le_bytes());
    for (slot, byte) in ports.iter_mut().zip(head) {
        *slot = byte;
    }
    let bytes = ferrix_native_abi::declared::encode(3, &ports);
    let sent = net.write(&bytes).is_ok();
    ferrix_rt::notice!("service-echo  its own declaration of TCP 8 sent: {sent}");
}

/// The start's handles: the network end is the one marked 2.
fn network_end(start: &Channel<Kernel>) -> Option<(Channel<Kernel>, u32)> {
    let _ = start
        .wait_one(Signals::READABLE | Signals::PEER_CLOSED, Deadline::Never)
        .ok()?;
    let mut bytes = [0_u8; HEAD + 8 * END];
    let mut handles = [Handle::INVALID; 16];
    let got = start.read(&mut bytes, &mut handles).ok()?;
    ferrix_rt::log::use_debug_log(handles.get(1).copied().unwrap_or(Handle::INVALID));
    if bytes.get(..8) != Some(&START[..]) {
        return None;
    }
    let handed = usize::from(bytes.get(12).copied().unwrap_or(0));
    let ends = usize::from(bytes.get(13).copied().unwrap_or(0));
    if got.handles != 2 + handed + ends {
        return None;
    }
    let at = (0..ends).find(|index| bytes.get(HEAD + index * END + 32) == Some(&2))?;
    let raw = handles.get(2 + handed + at).copied()?;
    let generation = bytes
        .get(8..12)
        .and_then(|four| <[u8; 4]>::try_from(four).ok())
        .map_or(0, u32::from_le_bytes);
    Some((
        Channel::from_owned(OwnedHandle::from_raw(Kernel, raw)),
        generation,
    ))
}

/// `netd`'s offer, `heard` on `net`: the ring, its memory and its bell, taken as a core takes
/// a driver's, answered `Ready` with this side's port. An offer of the bell alone is of a ring
/// in the memory this side gave, `room`'s.
fn take_ring(
    net: &Channel<Kernel>,
    heard: Heard,
    port: &Port<Kernel>,
    room: &mut Option<Room>,
) -> Option<Ring> {
    let Ok(Message::Hello(hello)) = Message::decode(heard.said()) else {
        return None;
    };
    let bell = match heard.handles {
        [Some(ring), Some(data), Some(bell)] => {
            *room = Some(Room::take(ring, data)?);
            bell
        }
        [Some(bell), None, None] => {
            ferrix_rt::notice!("service-echo  the ring is in the memory it had");
            bell
        }
        _ => return None,
    };
    let room = room.as_ref()?;
    let bell = bell.replace(Requested::Exactly(PORT_RIGHTS)).ok()?;
    let [ring, data] = room.shared();
    let [ring_map, data_map] = &room.mapped;
    let memory = Memory(ring);
    let side = KernelSide::attach(&memory, ring_map.bytes(), data_map.bytes()).ok()?;
    let given = port
        .as_owned()
        .duplicate(Requested::Exactly(PORT_RIGHTS))
        .ok()?;
    let mut out = [0_u8; MAX_MESSAGE];
    let length = Message::Ready.encode(&mut out).ok()?;
    net.write_with(out.get(..length)?, [given]).ok()?;
    Some(Ring {
        side,
        ring: memory,
        data,
        bell: Port::from_owned(bell),
        slot_bytes: hello.slot_bytes as usize,
        entries: hello.entries,
        mac: hello.interface.mac,
        mtu: hello.interface.mtu,
    })
}

/// `netd`'s `CORE_OPEN` on the unit's pair, which no unit may be sent (F-147): answered as a
/// partition's core answers it, a new channel for the ring, so that a row sees a unit
/// given a partition port, which only F-147's control lets happen. Said either way.
fn answer_core_open(net: &Channel<Kernel>, bytes: &[u8], port: &Port<Kernel>) {
    let Some(_asked) = ferrix_devmgr_proto::CoreOpen::decode(bytes) else {
        return;
    };
    let Ok((near, far)) = channel::create(Kernel) else {
        return;
    };
    let opened = ferrix_devmgr_proto::CoreOpened { status: 0 }.encode();
    let sent = net.write_with(&opened, [far.into_owned()]).is_ok();
    let until = Deadline::At(now().saturating_add(PATIENCE));
    let _ = near.wait_one(Signals::READABLE | Signals::PEER_CLOSED, until);
    let mut room = None;
    let ring = Heard::on(&near).and_then(|heard| take_ring(&near, heard, port, &mut room));
    let given = if sent && ring.is_some() {
        "a partition port"
    } else {
        "no ring"
    };
    ferrix_rt::notice!("service-echo  answered CORE_OPEN on its pair: {given}");
    // The ring and its control channel are kept for the process's life, as a partition's.
    let _kept = core::mem::ManuallyDrop::new((near, ring, room));
}

/// The stack over the ring: frames in and out, and TCP 7 answered.
fn serve(
    mut ring: Ring,
    (port, netd): (&Port<Kernel>, &mut Netd<'_>),
    (address, prefix, router): Lease,
    generation: u32,
) -> i32 {
    let Some((mut stack, index, listener)) = stack_on(&ring, address, prefix, router) else {
        return 7;
    };
    let mut frame = vec![0_u8; ring.slot_bytes];
    let mut open: [Option<SocketId>; MOST] = [None; MOST];
    let mut done = [Completed {
        slot: 0,
        op: Op::Receive,
        length: 0,
        status: Status::Ok,
    }; BUDGET];
    loop {
        let millis = now() / 1_000_000;
        // A fresh ring under the same stack: what was on the old one is lost, as on a wire.
        if let (Some(fresh), _) = netd.heard(port) {
            ring = fresh;
            ferrix_rt::notice!("service-echo  another ring under the same connections");
        }
        // Between two `netd`s there is no wire: the ring's memory is the next one's to set up.
        if netd.cut {
            let _ = port.wait(Deadline::At(now().saturating_add(10_000_000)));
            continue;
        }
        // Receive slots posted, half the ring, and what came drained into the stack.
        while ring.side.outstanding() < ring.entries / 2 {
            let Some(slot) = ring.side.free_slot() else {
                break;
            };
            if ring
                .side
                .submit(&mut ring.ring, slot, Op::Receive, 0)
                .is_err()
            {
                break;
            }
        }
        let Ok(drained) = ring.side.drain(&mut ring.ring, &mut done) else {
            ferrix_rt::notice!("service-echo  FAILED: its ring broke");
            return 9;
        };
        for one in done.iter().take(drained.taken) {
            if one.op != Op::Receive || one.status != Status::Ok {
                continue;
            }
            let length = (one.length as usize).min(ring.slot_bytes);
            let Some(room) = frame.get_mut(..length) else {
                continue;
            };
            if ring
                .data
                .copy_out(one.slot as usize * ring.slot_bytes, room)
            {
                stack.receive(index, room, millis);
            }
        }
        stack.on_timer(millis);
        if echo(&mut stack, listener, &mut open, millis) && generation == 0 {
            return plant_and_end(&mut ring, port, address);
        }
        while let Some(out) = stack.poll_transmit(millis) {
            let Some(slot) = ring.side.free_slot() else {
                break;
            };
            if out.frame.len() <= ring.slot_bytes
                && ring
                    .data
                    .copy_in(slot as usize * ring.slot_bytes, &out.frame)
            {
                let _ = ring.side.submit(
                    &mut ring.ring,
                    slot,
                    Op::Transmit,
                    u32::try_from(out.frame.len()).unwrap_or(0),
                );
            }
        }
        if let Some(bell) = ring.side.publish(&mut ring.ring) {
            let _ = ring.bell.queue(bell.key(), bell.packet().data);
        }
        if matches!(
            ring.side.prepare_to_sleep(&mut ring.ring),
            Ok(Wait::Pending(_))
        ) {
            continue;
        }
        let _ = port.wait(Deadline::At(now().saturating_add(10_000_000)));
        ring.side.woke(&mut ring.ring);
    }
}

/// The stack: one interface, the ring's, with the lease's address and its router as the
/// default route, and TCP 7 listening. Answers it, the interface's index and the listener.
fn stack_on(
    ring: &Ring,
    address: [u8; 4],
    prefix: u8,
    router: [u8; 4],
) -> Option<(Stack, u32, SocketId)> {
    let mut stack = Stack::new(Config::default());
    let index = stack.add_interface(Interface::ethernet(2, b"eth0", ring.mac, ring.mtu));
    let own = IpAddress::V4(Ipv4::new(address));
    if stack
        .add_address(
            index,
            Address {
                cidr: IpCidr::new(own, prefix),
                peer: None,
            },
        )
        .is_err()
        || stack.set_up(index, true).is_err()
    {
        ferrix_rt::notice!("service-echo  FAILED: its interface would not come up");
        return None;
    }
    if router != [0; 4] {
        stack.routes_mut().add(Route {
            destination: IpCidr::new(IpAddress::V4(Ipv4::new([0; 4])), 0),
            gateway: Some(IpAddress::V4(Ipv4::new(router))),
            interface: index,
            metric: 0,
            origin: Origin::Static,
        });
    }
    let listener = stack.open_tcp(Family::V4);
    let any = Endpoint::new(IpAddress::V4(Ipv4::new([0; 4])), ECHO_PORT);
    if stack.bind(listener, any).is_err() || stack.listen(listener, MOST).is_err() {
        ferrix_rt::notice!("service-echo  FAILED: TCP {ECHO_PORT} would not listen");
        return None;
    }
    Some((stack, index, listener))
}

/// The first start's last act (NATIVE-SERVICES-NET.md §7 steps 3 and 6): the planted
/// frames `netd` must drop, then its end, so that the service starts again. Its status.
fn plant_and_end(ring: &mut Ring, port: &Port<Kernel>, address: [u8; 4]) -> i32 {
    // The first start's last act (NATIVE-SERVICES-NET.md §7 steps 3 and 6): the
    // planted frames netd must drop, then its end, so the service starts again.
    let spoofs = spoofs(ring.mac, address);
    for spoof in &spoofs {
        if let Some(slot) = ring.side.free_slot()
            && ring.data.copy_in(slot as usize * ring.slot_bytes, spoof)
        {
            let length = u32::try_from(spoof.len()).unwrap_or(0);
            let _ = ring.side.submit(&mut ring.ring, slot, Op::Transmit, length);
        }
    }
    if let Some(bell) = ring.side.publish(&mut ring.ring) {
        let _ = ring.bell.queue(bell.key(), bell.packet().data);
    }
    ferrix_rt::notice!(
        "service-echo  {} planted frames sent; ending, status 3",
        spoofs.len()
    );
    let _ = port.wait(Deadline::At(now().saturating_add(500_000_000)));
    PLANTED
}

/// The frames a unit may not send, each of which `netd` must drop (NATIVE-SERVICES-NET.md
/// §7 step 3, NET.1-NET.3): another source MAC, another source address, an ARP reply, a
/// DHCP DISCOVER, a port outside its set, and an IPv6 frame on a machine that has no IPv6
/// address (§5.4).
fn spoofs(mac: [u8; 6], address: [u8; 4]) -> [Vec<u8>; 6] {
    let mut other_mac = mac;
    if let Some(last) = other_mac.last_mut() {
        *last ^= 1;
    }
    [
        udp_frame(other_mac, address, 61_000, 9),
        udp_frame(mac, [10, 0, 2, 99], 61_000, 9),
        arp_reply(mac, address),
        udp_frame(mac, address, 68, 67),
        udp_frame(mac, address, 5_000, 9),
        ethernet(mac, 0x86DD, &[0x60, 0, 0, 0, 0, 0, 17, 64]),
    ]
}

/// An Ethernet frame to everyone from `source`, of `ethertype`, carrying `payload`.
fn ethernet(source: [u8; 6], ethertype: u16, payload: &[u8]) -> Vec<u8> {
    let mut frame = vec![0xFF_u8; 6];
    frame.extend_from_slice(&source);
    frame.extend_from_slice(&ethertype.to_be_bytes());
    frame.extend_from_slice(payload);
    frame
}

/// A UDP datagram of eight zero bytes to 10.0.2.2.
fn udp_frame(mac: [u8; 6], from: [u8; 4], source: u16, destination: u16) -> Vec<u8> {
    let mut packet = vec![0x45_u8, 0, 0, 36, 0, 0, 0x40, 0, 64, 17, 0, 0];
    packet.extend_from_slice(&from);
    packet.extend_from_slice(&[10, 0, 2, 2]);
    let sum = checksum(&packet);
    if let Some(slot) = packet.get_mut(10..12) {
        slot.copy_from_slice(&sum.to_be_bytes());
    }
    packet.extend_from_slice(&source.to_be_bytes());
    packet.extend_from_slice(&destination.to_be_bytes());
    packet.extend_from_slice(&16_u16.to_be_bytes());
    packet.extend_from_slice(&[0; 2]);
    packet.extend_from_slice(&[0; 8]);
    ethernet(mac, 0x0800, &packet)
}

/// An ARP reply in the machine's name, which only the Linux side may give.
fn arp_reply(mac: [u8; 6], address: [u8; 4]) -> Vec<u8> {
    let mut packet = vec![0_u8, 1, 8, 0, 6, 4, 0, 2];
    packet.extend_from_slice(&mac);
    packet.extend_from_slice(&address);
    packet.extend_from_slice(&[0xFF; 6]);
    packet.extend_from_slice(&[10, 0, 2, 2]);
    ethernet(mac, 0x0806, &packet)
}

/// The Internet checksum of `bytes`.
fn checksum(bytes: &[u8]) -> u16 {
    let mut sum: u32 = bytes
        .chunks(2)
        .map(|pair| {
            u32::from(u16::from_be_bytes([
                pair.first().copied().unwrap_or(0),
                pair.get(1).copied().unwrap_or(0),
            ]))
        })
        .sum();
    while sum > 0xFFFF {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    !(sum as u16)
}

/// Take what connections arrived, and send each what it was sent.
fn echo(
    stack: &mut Stack,
    listener: SocketId,
    open: &mut [Option<SocketId>; MOST],
    millis: u64,
) -> bool {
    let mut ended = false;
    if let Some(slot) = open.iter_mut().find(|slot| slot.is_none())
        && let Ok(accepted) = stack.accept(listener)
    {
        *slot = Some(accepted);
        ferrix_rt::notice!("service-echo  a connection on TCP {ECHO_PORT}");
    }
    let mut buffer = [0_u8; 512];
    for slot in open.iter_mut() {
        let Some(id) = *slot else {
            continue;
        };
        match stack.recv(id, &mut buffer, false) {
            Ok(got) if got.bytes > 0 => {
                let sent = stack
                    .send(id, buffer.get(..got.bytes).unwrap_or(&[]), None, millis)
                    .unwrap_or(0);
                ferrix_rt::notice!("service-echo  echoed {sent} bytes");
            }
            Ok(_) => {
                stack.close(id);
                *slot = None;
                ended = true;
            }
            Err(_) => {}
        }
    }
    ended
}
