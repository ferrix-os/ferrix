//! The net core: one [`Stack`] behind one lock, and the task that drives it.
//!
//! `src/lib/network/net` is the whole of the logic and holds no lock, no clock and no
//! device. This module is the three things it lacks.
//!
//! # One core for each network namespace
//!
//! A [`NetCore`] is the kernel's half of one network namespace's stack
//! (`docs/NETNS.md`). [`core`] is the first namespace's, which the drivers and
//! the boot checks use; a socket or a call made by a process uses the
//! namespace it holds.
//!
//! # One lock, and nothing sleeps inside it
//!
//! The stack is behind a [`SpinLock`], which disables preemption, so nothing
//! that could sleep may happen while it is held -- no copy to user memory, no
//! allocation that could reclaim, no wait. Every call here takes what it needs
//! out of the stack into a kernel buffer, drops the lock, and only then
//! touches the program's memory. The pattern is `crate::fs::socket`'s and the
//! reason is the same one.
//!
//! # A wait queue for each socket
//!
//! Each socket has a queue of its own ([`NetCore::watch`]), and a call into
//! the stack wakes those of the sockets it moved. The stack knows of no queue:
//! it names the sockets that may have changed (`ferrix_net::Moved`), which it
//! can say, and be tested saying, without the kernel's waiting machinery.
//!
//! They all waited on one queue until 2026-12-30, on the ground that a host
//! has tens of sockets. It has, but each arrival and each receive woke every
//! one of them: on the N150, a download by one program woke an X server that
//! had no part in it 69,000 times a second, and Steam left open halved the
//! machine's throughput (986 to 551 Mbit/s).
//!
//! # The clock is milliseconds
//!
//! `src/lib/network/net` and `src/lib/network/nettcp` count in milliseconds, because a
//! retransmission timeout is a hundred of them and a nanosecond counter of
//! them overflows a `u32` in four seconds. The kernel counts in nanoseconds.
//! The conversion is [`now`], and it is the only place the two meet.

#[cfg(not(ferrix_load_built = "lift"))]
pub mod check;
pub mod device;
pub(crate) mod ifreq;
pub(crate) mod namespace;
pub mod netlink;
pub(crate) mod netns_file;
pub mod packet;
pub(crate) mod socket;
pub(crate) mod veth;

pub use namespace::first;
pub(crate) use namespace::{NetNamespace, acting};

use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;

use ferrix_linux_abi::errno::Errno;
use ferrix_net::stack::{Millis, Outgoing};
use ferrix_net::{Interface, Moved, SocketId, Stack};

use crate::object::port::Port;
use crate::sched::WaitQueue;
use crate::sync::SpinLock;

/// The ports native service units declare (`docs/microkernel/NATIVE-SERVICES-NET.md` §4),
/// from `linuxd`'s boot page, which every stack refuses to bind (NET.6); empty unless set,
/// as under `present`.
static RESERVED: SpinLock<Vec<(u8, u16, u16)>> = SpinLock::new(Vec::new());

/// Reserve `spans` (protocol, first, last) in every stack: the first namespace's now, and
/// each namespace made after. `linuxd` calls it once, at its start, from its boot page.
///
/// # Errors
///
/// `ENOMEM` for a list that does not fit.
pub fn set_reserved(spans: impl Iterator<Item = (u8, u16, u16)> + Clone) -> Result<(), Errno> {
    let mut held = Vec::new();
    for span in spans.clone() {
        held.try_reserve(1).map_err(|_| Errno::ENOMEM)?;
        // NOALLOC: the room is made by try_reserve just above.
        held.push(span);
    }
    first()
        .core()
        .with(|stack, _| stack.reserve_ports(spans))
        .map_err(|_| Errno::ENOMEM)?;
    *RESERVED.lock() = held;
    Ok(())
}

/// What [`set_reserved`] reserved, onto a new namespace's `stack`.
pub(crate) fn reserve_in(stack: &mut Stack) -> Result<(), Errno> {
    let held = RESERVED.lock();
    stack
        .reserve_ports(held.iter().copied())
        .map_err(|_| Errno::ENOMEM)
}

/// The key a transmit wake-up is queued on a ring's port with: its bells are 1
/// and 2 and its control channel 3.
pub(crate) const TRANSMIT_KEY: u64 = 4;

/// Nanoseconds in a millisecond.
const NANOS_PER_MILLI: u64 = 1_000_000;

/// How long the driving task sleeps when the stack has no deadline of its
/// own, so that a wake-up lost anywhere costs a few milliseconds rather than a
/// wedged host.
const RECHECK_MILLIS: Millis = 50;

/// What the stack has been asked to send, and nobody has taken.
///
/// A frame is handed to the driver that owns its interface. Until one exists
/// the queue is where frames for a real interface stop, and the counter says
/// how many: a boot check that finds it climbing has found a route pointing at
/// an interface with no driver behind it.
#[derive(Debug, Default)]
struct Pending {
    /// Frames waiting for a driver.
    frames: Vec<Outgoing>,
    /// How many were dropped because nothing took them.
    dropped: u64,
}

/// The kernel's half of the net core.
#[derive(Debug)]
pub struct NetCore {
    /// The stack itself.
    stack: SpinLock<Stack>,
    /// Frames on their way out.
    ///
    /// Locked after the stack and before `transmit_wakers` when nested, as
    /// `take_frames` does: the stack, then this, then the wakers.
    pending: SpinLock<Pending>,
    /// Where what waits for no socket of the stack's waits: netlink's readers,
    /// whose replies are queued outside it.
    progress: Arc<WaitQueue>,
    /// Each open socket's queue.
    ///
    /// Taken with the stack unlocked, and held while the queues it names are
    /// woken, which takes no lock of the net core's.
    waiters: SpinLock<BTreeMap<SocketId, Arc<WaitQueue>>>,
    /// The port each driven interface's ring sleeps on, which hears when
    /// frames are queued for that interface. Without it a frame waits until
    /// the ring wakes for its driver or its recheck, up to 20 ms, and every
    /// acknowledgment of a download pays that. An interface with none has no
    /// ring serving it, and its frames are dropped.
    ///
    /// Locked last: `take_frames` holds the stack and `pending` while it
    /// reads this, and nothing holding this takes either.
    transmit_wakers: SpinLock<Vec<(u32, Arc<Port>)>>,
}

/// The first network namespace's net core: the one the ring-3 drivers, the
/// boot checks and every call made with no process attach to. A process's own
/// is [`NetNamespace::core`] of the namespace it is in (`docs/NETNS.md`).
pub fn core() -> &'static NetCore {
    first().core()
}

/// A stack with its loopback, seeded from the kernel's random numbers.
///
/// The seed is what makes an initial sequence number, a SYN cookie and an
/// ephemeral port unguessable. It was the time since boot until 2026-12-25,
/// which looks random in a log and is a few guesses to anyone who knows when
/// the machine started.
fn seeded(mut stack: Stack) -> Stack {
    let mut secret = [0; 32];
    crate::random::fill(&mut secret);
    stack.seed_secret(&secret);
    stack
}

/// The clock the stack counts in.
pub(crate) fn now() -> Millis {
    crate::timer::now_nanos() / NANOS_PER_MILLI
}

impl NetCore {
    /// A net core over `stack`.
    fn new(stack: Stack, progress: Arc<WaitQueue>) -> NetCore {
        NetCore {
            stack: SpinLock::new(seeded(stack)),
            pending: SpinLock::new(Pending::default()),
            progress,
            waiters: SpinLock::new(BTreeMap::new()),
            transmit_wakers: SpinLock::new(Vec::new()),
        }
    }

    /// Run `body` with the stack locked, then move what it produced and wake
    /// whoever was waiting for a socket that changed.
    ///
    /// Nothing inside `body` may sleep: the lock disables preemption. Copy out
    /// of the stack and act on it afterwards.
    pub fn with<T>(&self, body: impl FnOnce(&mut Stack, Millis) -> T) -> T {
        let (answer, crossing) = self.with_crossing(body);
        veth::forward(crossing);
        answer
    }

    /// [`NetCore::with`], handing back the frames for the other end of a
    /// virtual pair instead of carrying them: the stack is unlocked when this
    /// returns, and the caller gives them to [`veth::forward`], which takes
    /// the other namespace's lock with none of this one's held.
    pub(crate) fn with_crossing<T>(
        &self,
        body: impl FnOnce(&mut Stack, Millis) -> T,
    ) -> (T, Vec<veth::Frame>) {
        let at = now();
        let (answer, queued_for, crossing, moved) = {
            let mut stack = self.stack.lock();
            let answer = body(&mut stack, at);
            let (queued_for, crossing) = self.take_frames(&mut stack, at);
            // Last: a frame taken may have come back up the loopback.
            (answer, queued_for, crossing, stack.take_moved())
        };
        self.wake_waiters(&moved);
        self.wake_transmitters(&queued_for);
        (answer, crossing)
    }

    /// Run `body` with the stack locked and read only, waking nobody.
    ///
    /// For a readiness question. [`NetCore::with`] wakes who waits for a
    /// socket `body` reached to change, which is wrong for a look: a wait that
    /// asks whether its socket is ready from inside its own wait would wake
    /// itself.
    pub fn look<T>(&self, body: impl FnOnce(&Stack) -> T) -> T {
        body(&self.stack.lock())
    }

    /// Let the clock reach now, and move what that produced.
    fn tick(&self) {
        let at = now();
        let (queued_for, crossing, moved) = {
            let mut stack = self.stack.lock();
            stack.on_timer(at);
            let (queued_for, crossing) = self.take_frames(&mut stack, at);
            (queued_for, crossing, stack.take_moved())
        };
        self.wake_waiters(&moved);
        self.wake_transmitters(&queued_for);
        veth::forward(crossing);
    }

    /// Give the stack's socket `id` a queue, woken after every change to it.
    ///
    /// # Errors
    ///
    /// `ENOMEM` with no memory for it.
    pub(crate) fn watch(&self, id: SocketId) -> Result<Arc<WaitQueue>, Errno> {
        let queue = crate::fallible::try_arc(WaitQueue::new()).map_err(|_| Errno::ENOMEM)?;
        let _ = crate::fallible::insert(&mut self.waiters.lock(), id, Arc::clone(&queue))
            .map_err(|_| Errno::ENOMEM)?;
        Ok(queue)
    }

    /// Forget the queue of the socket `id`, whose file has gone.
    pub(crate) fn unwatch(&self, id: SocketId) {
        let gone = self.waiters.lock().remove(&id);
        drop(gone);
    }

    /// Wake whoever waits for a socket in `moved`, with the stack unlocked.
    fn wake_waiters(&self, moved: &Moved) {
        if moved.is_empty() {
            return;
        }
        let waiters = self.waiters.lock();
        match moved.sockets() {
            Some(sockets) => {
                for queue in sockets.filter_map(|id| waiters.get(&id)) {
                    queue.wake_all();
                }
            }
            None => {
                for queue in waiters.values() {
                    queue.wake_all();
                }
            }
        }
    }

    /// Empty the stack's egress into the pending queue, and answer which
    /// interfaces got frames, and which frames are for the other end of a
    /// virtual pair.
    ///
    /// Called with the stack locked, and it allocates nothing the stack has
    /// not already allocated but those short lists: the frames are moved, not
    /// copied. A frame for an interface no ring serves -- one parked after
    /// its driver died -- is dropped, as a link with no carrier drops it, so
    /// that it cannot fill the queue every other interface shares.
    fn take_frames(&self, stack: &mut Stack, at: Millis) -> (Vec<u32>, Vec<veth::Frame>) {
        let mut pending = self.pending.lock();
        let wakers = self.transmit_wakers.lock();
        let mut interfaces = Vec::new();
        let mut crossing = Vec::new();
        while let Some(outgoing) = stack.poll_transmit(at) {
            if let Some((pair, end)) = stack
                .interface(outgoing.interface)
                .and_then(|each| veth::end_of(each.backing))
            {
                crossing.push(veth::Frame {
                    pair,
                    end,
                    bytes: outgoing.frame,
                });
                continue;
            }
            let served = wakers.iter().any(|(index, _)| *index == outgoing.interface);
            if !served || pending.frames.len() >= MAX_PENDING {
                pending.dropped += 1;
                continue;
            }
            if !interfaces.contains(&outgoing.interface) {
                interfaces.push(outgoing.interface);
            }
            pending.frames.push(outgoing);
        }
        (interfaces, crossing)
    }

    /// Have `port` told when frames are queued for `interface`.
    pub(crate) fn wake_on_transmit(&self, interface: u32, port: &Arc<Port>) {
        let mut wakers = self.transmit_wakers.lock();
        wakers.retain(|(index, _)| *index != interface);
        wakers.push((interface, Arc::clone(port)));
    }

    /// Ring the port of each interface in `interfaces` that has one, with the
    /// stack unlocked. A port that already holds a packet is left alone: the
    /// ring drains everything it finds when it wakes, so one is enough.
    fn wake_transmitters(&self, interfaces: &[u32]) {
        if interfaces.is_empty() {
            return;
        }
        let ports: Vec<Arc<Port>> = self
            .transmit_wakers
            .lock()
            .iter()
            .filter(|(index, _)| interfaces.contains(index))
            .map(|(_, port)| Arc::clone(port))
            .collect();
        for port in ports {
            if port.is_empty() {
                let _ = port.queue_user(TRANSMIT_KEY, [0, 0]);
            }
        }
    }

    /// How many frames were dropped because no driver took them.
    pub(crate) fn dropped(&self) -> u64 {
        self.pending.lock().dropped
    }

    /// How many frames are waiting for a driver.
    pub(crate) fn queued(&self) -> usize {
        self.pending.lock().frames.len()
    }

    /// Take the frames waiting for an interface's driver.
    ///
    /// The driver asks for these when it has room. A frame for an interface
    /// whose driver has gone is dropped by [`NetCore::forget_interface`], not
    /// left to grow the queue.
    pub(crate) fn take_outgoing(&self, interface: u32, want: usize) -> Vec<Vec<u8>> {
        let mut pending = self.pending.lock();
        let mut mine = Vec::new();
        let mut kept = Vec::with_capacity(pending.frames.len());
        for outgoing in pending.frames.drain(..) {
            if outgoing.interface == interface && mine.len() < want {
                mine.push(outgoing.frame);
            } else {
                kept.push(outgoing);
            }
        }
        pending.frames = kept;
        mine
    }

    /// Hand a frame that arrived to the stack.
    pub(crate) fn receive(&self, interface: u32, frame: &[u8]) {
        self.with(|stack, at| stack.receive(interface, frame, at));
    }

    /// Hand a frame that arrived over a virtual pair to the stack, if the end
    /// it arrived on is up, and answer the frames that produced for the other
    /// end of a pair ([`veth::forward`] carries them).
    pub(crate) fn receive_crossing(&self, interface: u32, frame: &[u8]) -> Vec<veth::Frame> {
        self.with_crossing(|stack, at| {
            if stack.interface(interface).is_some_and(Interface::is_up) {
                stack.receive(interface, frame, at);
            }
        })
        .1
    }

    /// Add an interface, and answer the index it was given.
    pub fn add_interface(&self, interface: Interface) -> u32 {
        self.with(|stack, _| stack.add_interface(interface))
    }

    /// Keep an interface whose driver has gone for the next one: its carrier
    /// down, no ring told of its frames and none left waiting for it, but its
    /// index, addresses and routes as they were (`ferrix_kernel_net_ring::interfaces::net_ring`).
    pub fn park_interface(&self, index: u32) {
        self.set_carrier(index, false);
        self.transmit_wakers
            .lock()
            .retain(|(interface, _)| *interface != index);
        let mut pending = self.pending.lock();
        pending.frames.retain(|frame| frame.interface != index);
    }

    /// Take the port that hears of frames queued for an interface away, so
    /// that it can be given to the interface's next stack.
    pub(crate) fn take_waker(&self, index: u32) -> Option<Arc<Port>> {
        let mut wakers = self.transmit_wakers.lock();
        let at = wakers
            .iter()
            .position(|(interface, _)| *interface == index)?;
        let (_, port) = wakers.remove(at);
        self.pending
            .lock()
            .frames
            .retain(|frame| frame.interface != index);
        Some(port)
    }

    /// Take an interface away, and drop what was waiting for it.
    pub(crate) fn forget_interface(&self, index: u32) {
        let _ = self.with(|stack, _| stack.remove_interface(index));
        self.transmit_wakers
            .lock()
            .retain(|(interface, _)| *interface != index);
        let mut pending = self.pending.lock();
        pending.frames.retain(|frame| frame.interface != index);
    }

    /// Say whether an interface's link is up.
    pub(crate) fn set_carrier(&self, index: u32, up: bool) {
        self.with(|stack, _| {
            if let Some(interface) = stack.interface_mut(index) {
                if up {
                    interface.flags |=
                        ferrix_net::iface::IFF_RUNNING | ferrix_net::iface::IFF_LOWER_UP;
                } else {
                    interface.flags &=
                        !(ferrix_net::iface::IFF_RUNNING | ferrix_net::iface::IFF_LOWER_UP);
                }
            }
        });
    }

    /// Where netlink's readers wait.
    pub(crate) fn progress(&self) -> &WaitQueue {
        &self.progress
    }

    /// The same queue as a source a wait can hold, which keeps it alive for
    /// as long as it waits: a namespace can end under a waiter.
    pub(crate) fn progress_source(&self) -> ferrix_vfs::WakeSource {
        crate::fs::wake::shared(&self.progress)
    }

    /// When the stack next has something to do, in milliseconds.
    fn poll_at(&self) -> Option<Millis> {
        self.stack.lock().poll_at()
    }
}

/// How many frames may wait for a driver before the oldest are dropped.
///
/// A host whose driver has stopped taking frames must not grow a queue until
/// it runs out of memory; it must drop packets, which is what a network does
/// to a host that cannot keep up.
const MAX_PENDING: usize = 512;

/// Start the task that drives the stacks.
///
/// # Errors
///
/// If the scheduler cannot take another task.
pub fn start() -> Result<(), &'static str> {
    let _ = core();
    let _ = crate::sched::spawn("net core", run, 0, ferrix_sched::NICE_0_WEIGHT)?;
    Ok(())
}

/// The driving task: let the clock reach now in every namespace's stack, move
/// what that produced, and sleep until the earliest deadline of any.
fn run(_argument: usize) {
    let mut live: Vec<Arc<NetNamespace>> = Vec::new();
    loop {
        namespace::live(&mut live);
        let mut soonest: Option<Millis> = None;
        for each in &live {
            let core = each.core();
            core.tick();
            soonest = match (soonest, core.poll_at()) {
                (Some(one), Some(other)) => Some(one.min(other)),
                (one, other) => one.or(other),
            };
        }
        // Dropped here, where no lock is held: the last reference to a
        // namespace may be this one.
        live.clear();
        let at = now();
        let next = soonest.map_or(at.saturating_add(RECHECK_MILLIS), |deadline| {
            deadline.clamp(at, at.saturating_add(RECHECK_MILLIS))
        });
        // Never sleep until a moment that has already arrived. A deadline in
        // the past would otherwise turn this loop into a spin that starves
        // every other task on the processor, which is the worst way for a
        // timer to be wrong: everything else slows down and nothing says why.
        let next = next.max(at.saturating_add(1));
        let nanos = next.saturating_mul(NANOS_PER_MILLI);
        crate::sched::sleep_until(nanos);
    }
}
