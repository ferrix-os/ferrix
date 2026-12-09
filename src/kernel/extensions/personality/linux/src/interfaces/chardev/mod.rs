//! The chardev core: device files a ring-3 driver serves, forwarded to it
//! undecoded (`docs/NVIDIA.md` §4.4, N1e; the consultant's design verdict,
//! ledger 294).
//!
//! The other cores decode every ioctl in the kernel and send typed messages.
//! NVIDIA's resource manager cannot be served that way: its ioctls carry
//! pointers RM follows itself. So this core passes open, ioctl and release
//! through as they are, and lets the driver reach the waiting program's
//! memory for exactly as long as the program waits.
//!
//! A driver (`nvrm`, started by devmgr with a device whose interrupts are
//! isolated) asks for a control channel with `chardev_control_create`. Its
//! end carries no `TRANSFER` and no `DUPLICATE`, so it stays the driver's.
//! The core's task for the control waits for HELLO, which lists the minors
//! of major 195 the driver serves; `ferrix_chardevctl::session` judges it,
//! and the kernel, not the driver, names each node (`ferrix_chardevctl::node`):
//! `nvidia<N>`, `nvidia-modeset`, `nvidiactl`, mode 0666, root's. The nodes
//! are published in `/dev` and READY goes back.
//!
//! From then on a program's open, ioctl and release on a node become a
//! REQUEST the task writes on the channel. The program's thread sleeps,
//! killably, until the driver answers with `chardev_reply`. Meanwhile the
//! driver may copy from and to the program's memory with `chardev_copy_in`
//! and `chardev_copy_out`, naming the request; once the request is answered
//! or abandoned, its id names nothing, and ids are never reused.
//!
//! # What holds
//!
//! * A copy reaches a program only while that program waits in a request
//!   to this control: abandoning a request marks it dead under its lock and
//!   then waits for any copy in flight, which re-checks between chunks of
//!   4 KiB, so the program waits out at most one chunk (N4).
//! * No copy waits on the driver: no page fault in this kernel is served
//!   by a ring-3 driver (the fault windows of `docs/NVIDIA.md` §11.4 are
//!   not built), so a copy's fault is the kernel's to resolve (N5). When
//!   windows land, these copies take the mode that refuses them.
//! * A REQUEST that finds the channel full waits, killably, for room; a
//!   RELEASE's room is reserved when its file is opened, so it is never
//!   lost and reaches the driver after every request of its file (N8).
//! * When the driver goes, its nodes go: every open file answers `ENODEV`
//!   for good, and every waiter wakes with `ENODEV` (N9).
//! * A signal abandons a request the driver has not been sent, which the
//!   program makes again (`ERESTARTSYS`, restarted under `SA_RESTART` as
//!   Linux restarts a call that has changed nothing), and one to a driver
//!   whose HELLO did not ask for interrupts (`EINTR`). A driver that did
//!   (`VERSION_INTERRUPTS`) is sent an `INTERRUPT` naming a request it has,
//!   once, and the program waits on for the answer: a wait that changed
//!   nothing answers `ERESTARTSYS`, work in progress finishes. Abandoned
//!   part-way, an Intel `EXECBUFFER2` had its copies refused after its batch
//!   was queued, and Mesa, told `EINTR`, submitted it again. A process that
//!   is ending abandons the request whatever its driver.
//!
//! A HELLO may list the render node alone, as the Intel GPU's driver does
//! (`docs/INTEL-GPU.md` §4.2; the consultant's K3 (1), ledger 2352): then
//! only `/dev/dri/renderD<N>` is published, numbered from 128 as Linux
//! numbers render minors, no minor of major 195 and no card. And a device
//! whose DMA must be translated before any program reaches it -- the Intel
//! integrated GPU (`DeviceNode::intel_gpu`) -- gets no node at all while its
//! unit does not translate: its HELLO is refused `Untranslated`, whatever it
//! lists, since every node it could serve is one a program opens (§4.4 (a),
//! `L.object.192`). Its driver may still bring the GPU up and run its own
//! commands; no program's commands reach it.
//!
//! An mmap is forwarded as a request too (N2; the consultant's ledger 300):
//! the driver answers with a VMO of its own or a range of its device's own
//! memory apertures, and the kernel maps that into the program once the
//! answer is in, never before ([`MapReply`]). An aperture mapping holds the
//! control's claim on the device, so no new driver serves it while a dead
//! one's mapping lives. Poll is never ready; read and write answer `EINVAL`,
//! as NVIDIA's nodes do (N11).

use alloc::collections::VecDeque;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::convert::Infallible;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use ferrix_chardevctl::message::{self, Message, Op, Request as Wire};
use ferrix_chardevctl::node::{MAJOR, RENDER_MINOR};
use ferrix_chardevctl::session::{self, Publication, Refusal};
use ferrix_linux_abi::errno::Errno;
use ferrix_native_abi::handle::Handle;
use ferrix_native_abi::nr::NativeCall;
use ferrix_native_abi::rights::Rights;
use ferrix_native_abi::signals::Signals;
use ferrix_native_abi::status;
use ferrix_native_abi::types::CHANNEL_MAX_HANDLES;

use crate::claim::{Claims, StillServed};
use crate::device::DeviceNode;
use crate::hooks::Full;
use crate::object::Object;
use crate::object::channel::{ChannelMessage, Endpoint, ReadError, Sender};
use crate::object::process::Host;
use crate::sched;
use crate::sched::WaitQueue;
use crate::sync::SpinLock;
use crate::syscall::native;
use crate::syscall::process::Process;
use crate::syscall::uaccess;
use crate::timer;
use crate::user::vmo::Vmo;

#[cfg(not(ferrix_load_built = "lift"))]
pub mod check;
pub(crate) mod dmabuf;
pub(crate) mod file;
/// Under a user kernel, READY with the calls channel, and its server
/// (`docs/INTEL-GPU.md` §16): where this core differs there.
#[cfg(ferrix_load_built = "lift")]
mod lift_calls;
#[cfg(ferrix_load_built = "lift")]
use lift_calls::ready;
pub(crate) mod sync;

/// The most requests one control has outstanding; the next is `EBUSY`.
pub(crate) const MAX_OUTSTANDING: usize = 256;

/// A copy's chunk: between chunks it checks the request is still alive.
const CHUNK: usize = 4096;

/// The most one copy call moves.
pub(crate) const MAX_COPY: usize = 256 * CHUNK;

/// How long the core waits for its driver's HELLO.
const HELLO_PATIENCE_NANOS: u64 = 10_000_000_000;

/// How long the task sleeps before looking at the channel of its own accord.
const RECHECK_NANOS: u64 = 50_000_000;

/// The driver end's rights: no `TRANSFER`, no `DUPLICATE` (N2).
pub(crate) const DRIVER_RIGHTS: Rights = Rights(Rights::READ.0 | Rights::WRITE.0 | Rights::WAIT.0);

/// The highest errno a reply may name.
const MAX_ERRNO: i64 = 4095;

/// The devices a driver's control claims, which a quiesce waits out.
static CLAIMS: Claims = Claims::new();
/// Controls between creation and their task taking them.
static STARTING: SpinLock<Vec<Arc<Control>>> = SpinLock::new(Vec::new());
/// Whether `device`'s driver serves published device files through this
/// core: what lets the display core hand the same driver a card it can map
/// (displayctl's `copies`, `docs/DISPLAY.md` §2.1).
pub(crate) fn publishes_for(device: &Arc<DeviceNode>) -> bool {
    PUBLISHED
        .lock()
        .iter()
        .any(|(_, control)| Arc::ptr_eq(&control.device, device))
}

/// Every live control, for the native calls to find by their endpoint.
static CONTROLS: SpinLock<Vec<Arc<Control>>> = SpinLock::new(Vec::new());
/// The published nodes: each minor of major 195 and the control serving it.
static PUBLISHED: SpinLock<Vec<(u16, Arc<Control>)>> = SpinLock::new(Vec::new());
/// The published render nodes: each `renderD<N>`'s number, which the render
/// core lent, and the control serving it (N3b; the consultant's B8).
static RENDERS: SpinLock<Vec<(u32, Arc<Control>)>> = SpinLock::new(Vec::new());
static NEXT_ID: AtomicUsize = AtomicUsize::new(1);

/// One driver's control: its channel, its requests and its nodes.
pub(crate) struct Control {
    id: usize,
    /// The kernel's end, which the task writes requests on.
    kernel_end: Arc<Endpoint>,
    /// The driver's end, by identity only: a reply or copy must name it.
    driver_end: Weak<Endpoint>,
    device: Arc<DeviceNode>,
    /// The device's location word, which HELLO must name.
    location: u32,
    state: SpinLock<State>,
    /// The task's: woken when there is something to send.
    work: WaitQueue,
    /// Set once the driver is gone.
    gone: AtomicBool,
    /// Aperture mappings that hold the device's claim, and whether the
    /// claim has gone back: it goes back when the driver is gone and the
    /// last such mapping with it.
    apertures: SpinLock<Apertures>,
    /// Its live dmabufs, by cookie (N3b, [`dmabuf`]).
    dmabufs: SpinLock<dmabuf::Table>,
    /// Its unsignalled fences, by cookie (N3b sync, [`sync`]).
    syncs: SpinLock<sync::Table>,
    /// Whether its driver takes [`Op::Interrupt`] (its HELLO said so).
    interrupts: AtomicBool,
}

/// [`Control::apertures`].
#[derive(Debug, Default)]
struct Apertures {
    mapped: usize,
    released: bool,
}

/// What a request is answered with.
#[derive(Clone, Debug)]
pub(crate) enum Answer {
    /// An open's, a release's, or an ioctl's value.
    Value(usize),
    /// An mmap's: what to map, checked against the device and the rights.
    Map(MapReply),
}

/// What a driver answered an mmap with, checked (M1–M3).
#[derive(Clone, Debug)]
pub(crate) enum MapReply {
    /// Pages of a VMO the driver holds, from byte `offset`.
    Vmo { vmo: Arc<Vmo>, offset: u64 },
    /// A range wholly inside one of the device's memory apertures.
    Aperture { phys: u64, combining: bool },
}

/// What the control's lock guards.
struct State {
    /// The next request's id. Never reused.
    next_request: u64,
    /// The next file's identity. Never reused.
    next_file: u64,
    /// Outstanding requests, by ascending id.
    requests: Vec<Arc<Request>>,
    /// What the task has yet to write, in order.
    outgoing: VecDeque<Outgoing>,
    /// How many of `outgoing` are requests: at most [`MAX_OUTSTANDING`],
    /// whatever the table holds (F-63). A request leaves the table when it
    /// is answered or abandoned, which may be before the task has written
    /// it, so the table's count alone does not bound the queue.
    queued: usize,
    /// Files open, each holding one slot of `outgoing` for its release.
    holding: usize,
}

/// One message the task has yet to write.
enum Outgoing {
    Request(Arc<Request>),
    Release {
        file: u64,
        minor: u16,
    },
    /// A dmabuf's last reference went ([`dmabuf`]).
    DmabufRelease {
        cookie: u64,
    },
    /// The program waiting in a request the driver has has a signal to
    /// take ([`interrupt`]).
    Interrupt(Arc<Request>),
}

/// One program's request, outstanding until answered or abandoned.
pub(crate) struct Request {
    wire: Wire,
    /// The waiting program, whose memory the copies reach.
    client: Arc<Process>,
    inner: SpinLock<Inner>,
    waiters: WaitQueue,
}

/// A request's state.
#[derive(Clone, Debug)]
struct Inner {
    /// Cleared when the program abandons the request.
    alive: bool,
    /// The answer, once given: an errno or what was answered.
    answer: Option<Result<Answer, Errno>>,
    /// Copies in flight.
    copying: u32,
}

impl core::fmt::Debug for Control {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("Control")
            .field("id", &self.id)
            .field("gone", &self.gone.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

impl Control {
    /// Whether the driver is gone.
    pub(crate) fn is_gone(&self) -> bool {
        self.gone.load(Ordering::Acquire)
    }
}

/// Answer the chardev native calls.
///
/// # Errors
///
/// [`Full`] when the item has no room for a registration.
pub fn install() -> Result<(), Full> {
    native::serve(NativeCall::ChardevControlCreate, control_create)?;
    native::serve(NativeCall::ChardevReply, |caller, registers| {
        reply(&Native(caller), registers)
    })?;
    native::serve(NativeCall::ChardevCopyIn, |caller, registers| {
        copy(&Native(caller), registers, Way::In)
    })?;
    native::serve(NativeCall::ChardevCopyOut, |caller, registers| {
        copy(&Native(caller), registers, Way::Out)
    })?;
    native::serve(NativeCall::ChardevFile, |caller, registers| {
        file_of(&Native(caller), registers)
    })?;
    native::serve(NativeCall::ChardevDmabufInstall, |caller, registers| {
        dmabuf::install(&Native(caller), registers)
    })?;
    native::serve(NativeCall::ChardevDmabufResolve, |caller, registers| {
        dmabuf::resolve(&Native(caller), registers)
    })?;
    native::serve(NativeCall::ChardevSyncInstall, |caller, registers| {
        sync::install(&Native(caller), registers)
    })?;
    native::serve(NativeCall::ChardevSyncSignal, |caller, registers| {
        sync::signal(&Native(caller), registers)
    })?;
    native::serve(NativeCall::ChardevSyncResolve, |caller, registers| {
        sync::resolve(&Native(caller), registers)
    })?;
    native::serve(NativeCall::ChardevDmabufFence, |caller, registers| {
        dmabuf::fence(&Native(caller), registers)
    })?;
    native::register_server(&SERVER)
}

/// What a quiesce waits out for this core.
static SERVER: native::Server = native::Server {
    wait_until_unserved,
    release: None,
};

fn wait_until_unserved(
    node: &Arc<DeviceNode>,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), StillServed> {
    CLAIMS.wait_until_released(node, cancelled)
}

// ---------------------------------------------------------------------------
// The control and its task
// ---------------------------------------------------------------------------

/// `chardev_control_create`: the device's control channel, one per device,
/// for a device whose interrupts are isolated.
fn control_create(caller: &dyn Host, registers: &[u64; 6]) -> Result<usize, Errno> {
    let device = registers.first().copied().unwrap_or(0);
    native::control_channel(caller, device, DRIVER_RIGHTS, create)
}

fn create(node: &Arc<DeviceNode>) -> Result<Arc<Endpoint>, Errno> {
    if !node.may_take_vectors_and_pins() {
        return Err(status::ACCESS_DENIED);
    }
    let (kernel_end, driver_end) = Endpoint::pair().map_err(|_| status::NO_MEMORY)?;
    if !CLAIMS.claim(node, &kernel_end) {
        return Err(status::ALREADY_BOUND);
    }
    let made = make_control(node, &kernel_end, &driver_end);
    let Some(control) = made else {
        CLAIMS.release(node);
        return Err(status::NO_MEMORY);
    };
    let id = control.id;
    {
        // One guard for the room and the push, so no other push takes the
        // room between them.
        let mut starting = STARTING.lock();
        if starting.try_reserve(1).is_err() {
            drop(starting);
            CLAIMS.release(node);
            return Err(status::NO_MEMORY);
        }
        starting.push(control);
    }
    if sched::spawn("chardev", run, id, ferrix_sched::NICE_0_WEIGHT).is_err() {
        let _ = take_start(id);
        CLAIMS.release(node);
        return Err(status::NO_MEMORY);
    }
    Ok(driver_end)
}

/// A new control over `node`, its room reserved: the request table and the
/// outgoing queue hold [`MAX_OUTSTANDING`] without growing.
fn make_control(
    node: &Arc<DeviceNode>,
    kernel_end: &Arc<Endpoint>,
    driver_end: &Arc<Endpoint>,
) -> Option<Arc<Control>> {
    let mut requests = Vec::new();
    requests.try_reserve_exact(MAX_OUTSTANDING).ok()?;
    let mut outgoing = VecDeque::new();
    outgoing.try_reserve_exact(MAX_OUTSTANDING).ok()?;
    crate::fallible::try_arc(Control {
        id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
        kernel_end: Arc::clone(kernel_end),
        driver_end: Arc::downgrade(driver_end),
        device: Arc::clone(node),
        location: node.describe().location,
        state: SpinLock::new(State {
            next_request: 1,
            next_file: 1,
            requests,
            outgoing,
            queued: 0,
            holding: 0,
        }),
        work: WaitQueue::new(),
        gone: AtomicBool::new(false),
        interrupts: AtomicBool::new(false),
        apertures: SpinLock::new(Apertures::default()),
        dmabufs: SpinLock::new(Vec::new()),
        syncs: SpinLock::new(Vec::new()),
    })
    .ok()
}

fn take_start(id: usize) -> Option<Arc<Control>> {
    let mut starting = STARTING.lock();
    let at = starting.iter().position(|control| control.id == id)?;
    Some(starting.remove(at))
}

/// One control's task: HELLO, then the requests, until the driver goes.
fn run(id: usize) {
    let Some(control) = take_start(id) else {
        return;
    };
    let listed = {
        let mut controls = CONTROLS.lock();
        let room = controls.try_reserve(1).is_ok();
        if room {
            controls.push(Arc::clone(&control));
        }
        room
    };
    if listed && let Some(publication) = take_up(&control) {
        serve(&control);
        unpublish(&control, &publication);
    }
    finish(&control);
    CONTROLS.lock().retain(|held| !Arc::ptr_eq(held, &control));
    release_claim_if_unmapped(&control);
}

/// Give the device's claim back, once, if no aperture mapping holds it.
fn release_claim_if_unmapped(control: &Control) {
    let release = {
        let mut apertures = control.apertures.lock();
        let release = apertures.mapped == 0 && !apertures.released;
        if release {
            apertures.released = true;
        }
        release
    };
    if release {
        CLAIMS.release(&control.device);
    }
}

/// What an aperture mapping keeps: the control, whose claim on the device
/// stays held while it lives (the consultant's ruling, ledger 300).
pub(crate) struct ApertureKeeper {
    control: Arc<Control>,
}

impl Drop for ApertureKeeper {
    fn drop(&mut self) {
        {
            let mut apertures = self.control.apertures.lock();
            apertures.mapped = apertures.mapped.saturating_sub(1);
        }
        if self.control.is_gone() {
            release_claim_if_unmapped(&self.control);
        }
    }
}

/// A keeper for one more aperture mapping of `control`, or `ENODEV` once
/// its claim has gone back.
pub(crate) fn aperture_keeper(control: &Arc<Control>) -> Result<ApertureKeeper, Errno> {
    let mut apertures = control.apertures.lock();
    if apertures.released || control.is_gone() {
        return Err(Errno::ENODEV);
    }
    apertures.mapped = apertures.mapped.saturating_add(1);
    Ok(ApertureKeeper {
        control: Arc::clone(control),
    })
}

/// The first message, or `None` at the deadline or a closed channel.
fn receive(control: &Endpoint, deadline: u64) -> Option<ChannelMessage> {
    loop {
        match control.read(message::MAX_BYTES, CHANNEL_MAX_HANDLES, false) {
            Ok(message) => return Some(message),
            Err(ReadError::Empty) => {}
            Err(_) => return None,
        }
        let ready = control.waiters().wait_until_deadline(
            || {
                control
                    .signals()
                    .intersects(Signals::READABLE | Signals::PEER_CLOSED)
            },
            deadline,
        );
        if !ready {
            return None;
        }
    }
}

/// Say READY for `count` nodes on `control`; `false` if it could not be
/// said. Under a user kernel `lift_calls::ready`, which hands the calls
/// channel with it.
#[cfg(not(ferrix_load_built = "lift"))]
fn ready(control: &Arc<Control>, count: u8) -> bool {
    send(&control.kernel_end, &Message::Ready(count))
}

fn send(control: &Endpoint, message: &Message) -> bool {
    let bytes = message.encode().as_bytes().to_vec();
    control
        .write(Sender::KERNEL, bytes, 0, || {
            Ok::<Vec<_>, Infallible>(Vec::new())
        })
        .is_ok()
}

/// Wait for HELLO and publish its nodes, or refuse it.
fn take_up(control: &Arc<Control>) -> Option<Publication> {
    let deadline = timer::now_nanos().saturating_add(HELLO_PATIENCE_NANOS);
    let message = receive(&control.kernel_end, deadline)?;
    let handed = !message.handles.is_empty();
    crate::object::dispose(message.handles.into_iter().map(|(object, _)| object));
    let judged = match Message::decode(&message.bytes) {
        Ok(Message::Hello(hello)) if !handed => session::judge(&hello, control.location),
        _ => Err(Refusal::Protocol),
    }
    .and_then(|publication| {
        if !control.device.may_have_client_nodes() {
            Err(Refusal::Untranslated)
        } else {
            Ok(publication)
        }
    });
    let published =
        judged.and_then(|publication| publish(control, &publication).map(|()| publication));
    match published {
        Ok(publication) => {
            let count = u8::try_from(publication.count).unwrap_or(0);
            if !ready(control, count) {
                unpublish(control, &publication);
                return None;
            }
            control.device.hello_accepted();
            control
                .interrupts
                .store(publication.interrupts, Ordering::Release);
            let render = usize::from(publication.minors().contains(&RENDER_MINOR));
            crate::console::println!(
                "  chardev  {} node(s) of major {MAJOR} and {render} render node published for \
                 its driver",
                publication.count - render
            );
            Some(publication)
        }
        Err(refusal) => {
            crate::console::println!("  chardev  a driver was refused: {refusal}");
            let _ = send(&control.kernel_end, &Message::Refused(refusal));
            None
        }
    }
}

/// Publish `publication`'s minors for `control`: all or none. The render
/// node, if listed, is numbered by the render core, never by the driver
/// (the consultant's B8, ledger 316), and is not a minor of major 195.
fn publish(control: &Arc<Control>, publication: &Publication) -> Result<(), Refusal> {
    let render = publication.minors().contains(&RENDER_MINOR);
    let majors = publication
        .minors()
        .iter()
        .filter(|minor| **minor != RENDER_MINOR);
    let mut published = PUBLISHED.lock();
    if majors
        .clone()
        .any(|minor| published.iter().any(|(held, _)| held == minor))
    {
        return Err(Refusal::Taken);
    }
    published
        .try_reserve(publication.count)
        .map_err(|_| Refusal::NoMemory)?;
    if render {
        let mut renders = RENDERS.lock();
        renders.try_reserve(1).map_err(|_| Refusal::NoMemory)?;
        let index = crate::interfaces::render::lend_number(control.device.index())
            .ok_or(Refusal::NoMemory)?;
        // NOALLOC: reserved above.
        renders.push((index, Arc::clone(control)));
    }
    for minor in majors {
        // NOALLOC: reserved above.
        published.push((*minor, Arc::clone(control)));
    }
    Ok(())
}

fn unpublish(control: &Arc<Control>, publication: &Publication) {
    let _ = publication;
    PUBLISHED
        .lock()
        .retain(|(_, held)| !Arc::ptr_eq(held, control));
    // The number goes back under `RENDERS`, in the order `publish` takes
    // the two locks (`RENDERS`, then the render core's `LENT`), so no
    // allocation can fail between and lose it (the consultant's C3,
    // ledger 726).
    RENDERS.lock().retain(|(index, held)| {
        let mine = Arc::ptr_eq(held, control);
        if mine {
            crate::interfaces::render::return_number(*index);
        }
        !mine
    });
}

/// Write what is queued, and wait for more, until the driver goes.
fn serve(control: &Arc<Control>) {
    loop {
        let end = &control.kernel_end;
        if end.signals().intersects(Signals::PEER_CLOSED) {
            return;
        }
        // The driver says nothing after HELLO: anything it writes is a lie.
        match end.read(message::MAX_BYTES, CHANNEL_MAX_HANDLES, false) {
            Ok(message) => {
                crate::object::dispose(message.handles.into_iter().map(|(object, _)| object));
                crate::console::println!("  chardev  its driver wrote after HELLO; closing");
                return;
            }
            Err(ReadError::Empty) => {}
            Err(_) => return,
        }
        while end.peer_has_room() {
            let next = {
                let mut state = control.state.lock();
                let next = state.outgoing.pop_front();
                if let Some(Outgoing::Request(_) | Outgoing::Interrupt(_)) = next {
                    state.queued = state.queued.saturating_sub(1);
                }
                next
            };
            let Some(next) = next else {
                break;
            };
            // A request answered or abandoned before its turn is not
            // written: nobody waits for it (F-63).
            if let Outgoing::Request(request) | Outgoing::Interrupt(request) = &next {
                let inner = request.inner.lock();
                if !inner.alive || inner.answer.is_some() {
                    continue;
                }
            }
            let wire = match &next {
                Outgoing::Request(request) => request.wire,
                Outgoing::Release { file, minor } => Wire {
                    id: 0,
                    file: *file,
                    op: Op::Release,
                    minor: *minor,
                    pid: 0,
                    euid: 0,
                    egid: 0,
                    cmd: 0,
                    arg: 0,
                    pages: 0,
                },
                Outgoing::Interrupt(request) => Wire {
                    id: request.wire.id,
                    file: 0,
                    op: Op::Interrupt,
                    minor: 0,
                    pid: 0,
                    euid: 0,
                    egid: 0,
                    cmd: 0,
                    arg: 0,
                    pages: 0,
                },
                Outgoing::DmabufRelease { cookie } => Wire {
                    id: 0,
                    file: 0,
                    op: Op::DmabufRelease,
                    minor: 0,
                    pid: 0,
                    euid: 0,
                    egid: 0,
                    cmd: 0,
                    arg: *cookie,
                    pages: 0,
                },
            };
            if let Outgoing::Release { .. } | Outgoing::DmabufRelease { .. } = next {
                let mut state = control.state.lock();
                state.holding = state.holding.saturating_sub(1);
            }
            if !send(end, &Message::Request(wire)) {
                return;
            }
        }
        let deadline = timer::now_nanos().saturating_add(RECHECK_NANOS);
        let _ = control.work.wait_until_deadline(
            || {
                end.signals()
                    .intersects(Signals::READABLE | Signals::PEER_CLOSED)
                    || (end.peer_has_room() && !control.state.lock().outgoing.is_empty())
            },
            deadline,
        );
    }
}

/// The driver is gone: every waiter wakes with `ENODEV`, the table empties,
/// and every program's process is let go of here, in the task.
fn finish(control: &Arc<Control>) {
    control.gone.store(true, Ordering::Release);
    // Past this lock no dmabuf is made for this control: `find_or_make`
    // reads gone under it (the consultant's B3, ledger 726).
    drop(control.dmabufs.lock());
    let (requests, outgoing) = {
        let mut state = control.state.lock();
        state.queued = 0;
        (
            core::mem::take(&mut state.requests),
            core::mem::take(&mut state.outgoing),
        )
    };
    for request in &requests {
        answer(request, Err(Errno::ENODEV));
    }
    drop(outgoing);
    drop(requests);
    // Every fence it made, signalled ENODEV: no waiter hangs on a dead
    // driver (S4).
    sync::control_gone(control);
}

/// Answer `request`, once, and wake its program.
fn answer(request: &Request, outcome: Result<Answer, Errno>) {
    {
        let mut inner = request.inner.lock();
        if inner.answer.is_none() {
            inner.answer = Some(outcome);
        }
    }
    request.waiters.wake_all();
}

// ---------------------------------------------------------------------------
// The program's side
// ---------------------------------------------------------------------------

/// The control serving minor `minor` of major 195, if one is published.
pub(crate) fn published(minor: u16) -> Option<Arc<Control>> {
    PUBLISHED
        .lock()
        .iter()
        .find(|(held, _)| *held == minor)
        .map(|(_, control)| Arc::clone(control))
}

/// Every published minor, ascending.
pub(crate) fn published_minors() -> Vec<u16> {
    let published = PUBLISHED.lock();
    let mut minors = Vec::new();
    if minors.try_reserve(published.len()).is_ok() {
        minors.extend(published.iter().map(|(minor, _)| *minor));
    }
    drop(published);
    minors.sort_unstable();
    minors
}

/// The control serving `renderD<index>`, if a chardev driver serves it.
pub(crate) fn render_control(index: u32) -> Option<Arc<Control>> {
    RENDERS
        .lock()
        .iter()
        .find(|(held, _)| *held == index)
        .map(|(_, control)| Arc::clone(control))
}

/// Take one slot of `control`'s outgoing queue for a file's release.
pub(crate) fn hold_release(control: &Control) -> Result<(), Errno> {
    let mut state = control.state.lock();
    let holding = state.holding.saturating_add(1);
    let needed = (MAX_OUTSTANDING + holding).saturating_sub(state.outgoing.len());
    state
        .outgoing
        .try_reserve(needed)
        .map_err(|_| Errno::ENOMEM)?;
    state.holding = holding;
    Ok(())
}

/// Queue the release of `file`, whose slot [`hold_release`] took.
pub(crate) fn queue_release(control: &Control, file: u64, minor: u16) {
    {
        // Gone is read under the guard: `finish` sets it before it takes
        // the lock to empty the queue, so a release pushed here is never
        // pushed into the emptied queue, which has no room left.
        let mut state = control.state.lock();
        if control.is_gone() {
            state.holding = state.holding.saturating_sub(1);
            return;
        }
        // NOALLOC: the slot `hold_release` reserved.
        state.outgoing.push_back(Outgoing::Release { file, minor });
    }
    control.work.wake_all();
}

/// Give back a slot [`hold_release`] took that no release will use.
pub(crate) fn unhold_release(control: &Control) {
    let mut state = control.state.lock();
    state.holding = state.holding.saturating_sub(1);
}

/// Queue the release of the dmabuf `cookie` names, in the slot
/// [`hold_release`] took when it was made; nothing once the driver is gone
/// (the consultant's B4: the closer never waits on the driver).
pub(crate) fn queue_dmabuf_release(control: &Control, cookie: u64) {
    {
        let mut state = control.state.lock();
        if control.is_gone() {
            state.holding = state.holding.saturating_sub(1);
            return;
        }
        // NOALLOC: the slot `hold_release` reserved.
        state.outgoing.push_back(Outgoing::DmabufRelease { cookie });
    }
    control.work.wake_all();
}

/// A new file identity on `control`.
pub(crate) fn next_file(control: &Control) -> u64 {
    let mut state = control.state.lock();
    let file = state.next_file;
    state.next_file = file.saturating_add(1);
    file
}

/// What one request asks of a file: the REQUEST's own fields.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ask {
    /// The operation.
    pub(crate) op: Op,
    /// The file's identity.
    pub(crate) file: u64,
    /// Its node's minor.
    pub(crate) minor: u16,
    /// An ioctl's command; an mmap's protection and flags.
    pub(crate) cmd: u32,
    /// An ioctl's argument; an mmap's offset.
    pub(crate) arg: u64,
    /// An mmap's length in pages.
    pub(crate) pages: u32,
}

/// Send `ask` on `control` for `client` and wait for the answer.
///
/// # Errors
///
/// `ENODEV` once the driver is gone, `EBUSY` with [`MAX_OUTSTANDING`]
/// requests outstanding, `ERESTARTSYS` when a signal abandons a request no
/// driver read, `EINTR` when it abandons one a driver may have run, or the
/// errno the driver answered.
pub(crate) fn call(
    control: &Arc<Control>,
    client: &Arc<Process>,
    ask: Ask,
) -> Result<Answer, Errno> {
    let request = admit(control, client, ask)?;
    await_answer(control, &request, client)
}

/// Take a request in: in the table and queued for the task, or `EBUSY`
/// with [`MAX_OUTSTANDING`] outstanding or queued (F-63).
fn admit(control: &Arc<Control>, client: &Arc<Process>, ask: Ask) -> Result<Arc<Request>, Errno> {
    let Ask {
        op,
        file,
        minor,
        cmd,
        arg,
        pages,
    } = ask;
    let (euid, egid) = client
        .with_credentials(|credentials| (credentials.user.effective, credentials.group.effective));
    let request = {
        let mut state = control.state.lock();
        if control.is_gone() {
            return Err(Errno::ENODEV);
        }
        if state.requests.len() >= MAX_OUTSTANDING || state.queued >= MAX_OUTSTANDING {
            return Err(Errno::EBUSY);
        }
        let id = state.next_request;
        state.next_request = id.saturating_add(1);
        let request = crate::fallible::try_arc(Request {
            wire: Wire {
                id,
                file,
                op,
                minor,
                pid: client.pid(),
                euid,
                egid,
                cmd,
                arg,
                pages,
            },
            client: Arc::clone(client),
            inner: SpinLock::new(Inner {
                alive: true,
                answer: None,
                copying: 0,
            }),
            waiters: WaitQueue::new(),
        })
        .map_err(|_| Errno::ENOMEM)?;
        // NOALLOC: both reserved when the control was made: the table for
        // MAX_OUTSTANDING, which it holds fewer than, and the queue for
        // MAX_OUTSTANDING requests and a release per open file, of which
        // `queued` counts the requests (F-63).
        state.requests.push(Arc::clone(&request));
        state
            .outgoing
            .push_back(Outgoing::Request(Arc::clone(&request)));
        state.queued += 1;
        request
    };
    control.work.wake_all();
    Ok(request)
}

/// Wait for `request`'s answer, or abandon it on a signal -- unless its
/// driver takes interrupts and has the request already: then it is told,
/// and the answer waited for, since it may be running the request. Linux's
/// drivers take a signal only in a wait that has changed nothing yet; one
/// abandoned mid-way had its copies refused after its work was queued
/// (an Intel `EXECBUFFER2` ran, and the program, told `EINTR`, submitted
/// it again). A request no driver has read changed nothing either, so it
/// is taken back and the call made again once the handler has run
/// (`ERESTARTSYS`), as Linux restarts a call under `SA_RESTART`: told
/// `EINTR`, a program that does not call again lost a call Linux never
/// fails. A process that is ending abandons it still, `EINTR`.
fn await_answer(
    control: &Control,
    request: &Arc<Request>,
    client: &Process,
) -> Result<Answer, Errno> {
    let _ = request.waiters.wait_until_deadline(
        || request.inner.lock().answer.is_some() || client.signal_pending(),
        u64::MAX,
    );
    if request.inner.lock().answer.is_none() && !client.caller_must_leave() {
        match interrupt(control, request) {
            Interrupted::Told => {
                let _ = request.waiters.wait_until_deadline(
                    || request.inner.lock().answer.is_some() || client.caller_must_leave(),
                    u64::MAX,
                );
            }
            Interrupted::Unsent => {
                abandon(control, request);
                return Err(Errno::ERESTARTSYS);
            }
            Interrupted::Not => {}
        }
    }
    let answered = request.inner.lock().answer.clone();
    if let Some(answer) = answered {
        // A reply from one driver thread may come while another is still
        // copying for the request: the program's call returns only once no
        // copy can touch its memory (N4; the consultant's L1, ledger 297).
        drain(request);
        return answer;
    }
    abandon(control, request);
    Err(Errno::EINTR)
}

/// What [`interrupt`] did with a request whose program has a signal.
enum Interrupted {
    /// Its driver was sent an `INTERRUPT` naming it.
    Told,
    /// It was still queued, and is taken out: no driver ever reads it.
    Unsent,
    /// Neither: a driver that takes no interrupts has it, or the queue is
    /// at its bound.
    Not,
}

/// Act on a signal for `request`'s program, in one look at the queue under
/// its lock, so the control's task cannot write the request between the
/// look and the act: a request still queued is taken out ([`Interrupted::Unsent`]),
/// since no driver has seen it; one that has left the queue, to a driver
/// that takes interrupts, gets an `INTERRUPT` ([`Interrupted::Told`]); and
/// with the queue at its bound the old way is kept, so the queue never
/// outgrows its reserved room (F-63).
fn interrupt(control: &Control, request: &Arc<Request>) -> Interrupted {
    {
        let mut state = control.state.lock();
        let queued = state
            .outgoing
            .iter()
            .position(|held| matches!(held, Outgoing::Request(held) if Arc::ptr_eq(held, request)));
        if let Some(at) = queued {
            let _ = state.outgoing.remove(at);
            state.queued = state.queued.saturating_sub(1);
            return Interrupted::Unsent;
        }
        if !control.interrupts.load(Ordering::Acquire) || state.queued >= MAX_OUTSTANDING {
            return Interrupted::Not;
        }
        // NOALLOC: `queued` is below MAX_OUTSTANDING, the room reserved.
        state
            .outgoing
            .push_back(Outgoing::Interrupt(Arc::clone(request)));
        state.queued += 1;
    }
    control.work.wake_all();
    Interrupted::Told
}

/// Wait until no copy for `request` is in flight. Each copy re-checks the
/// request between chunks of 4 KiB, so this waits out one chunk at most.
fn drain(request: &Request) {
    let _ = request
        .waiters
        .wait_until_deadline(|| request.inner.lock().copying == 0, u64::MAX);
}

/// The program gave up on `request`: dead from here, out of the table, and
/// no copy for it still running when this returns (N4).
fn abandon(control: &Control, request: &Arc<Request>) {
    request.inner.lock().alive = false;
    {
        let mut state = control.state.lock();
        if let Ok(at) = state
            .requests
            .binary_search_by_key(&request.wire.id, |held| held.wire.id)
        {
            let _ = state.requests.remove(at);
        }
        // Not yet written, it never will be: out of the queue, so a driver
        // that stops reading cannot make the queue outgrow its room (F-63).
        let queued = state
            .outgoing
            .iter()
            .position(|held| matches!(held, Outgoing::Request(held) if Arc::ptr_eq(held, request)));
        if let Some(at) = queued {
            let _ = state.outgoing.remove(at);
            state.queued = state.queued.saturating_sub(1);
        }
    }
    drain(request); // and any copy in flight for it (N4)
}

// ---------------------------------------------------------------------------
// The driver's calls
// ---------------------------------------------------------------------------

/// The control whose driver end `handle` names in `caller`'s table, if any.
fn control_of(caller: &dyn Host, handle: u64) -> Result<Arc<Control>, Errno> {
    let endpoint = caller.core().with_handles(|table| {
        let (object, _) = table
            .get(Handle::from_register(handle))
            .map_err(|_| status::BAD_HANDLE)?;
        match object {
            Object::Channel(endpoint) => Ok(Arc::clone(endpoint)),
            _ => Err(status::WRONG_TYPE),
        }
    })?;
    CONTROLS
        .lock()
        .iter()
        .find(|control| core::ptr::eq(control.driver_end.as_ptr(), Arc::as_ptr(&endpoint)))
        .cloned()
        .ok_or(status::WRONG_TYPE)
}

/// Who makes a driver call, and how the core reaches what the call names in
/// it: its control, a VMO it hands over, and its own memory. A native
/// call's caller is [`Native`]; under a user kernel, which has retired the
/// calls, a CALL on the control's calls channel is the lift's
/// (`docs/INTEL-GPU.md` §16). The calls' rules are the same for both.
pub(crate) trait Driver {
    /// The control `handle` names: one whose driver end is the caller's.
    fn control(&self, handle: u64) -> Result<Arc<Control>, Errno>;
    /// The VMO `handle` names, and the rights it is held with.
    fn vmo(&self, handle: u64) -> Result<(Arc<Vmo>, Rights), Errno>;
    /// Fill `out` from the driver's memory at `at`.
    fn read(&self, at: u64, out: &mut [u8]) -> Result<(), Errno>;
    /// Write `bytes` into the driver's memory at `at`.
    fn write(&self, at: u64, bytes: &[u8]) -> Result<(), Errno>;
}

/// A native call's caller: its handle table and its own address space.
struct Native<'a>(&'a dyn Host);

impl Driver for Native<'_> {
    fn control(&self, handle: u64) -> Result<Arc<Control>, Errno> {
        control_of(self.0, handle)
    }

    fn vmo(&self, handle: u64) -> Result<(Arc<Vmo>, Rights), Errno> {
        self.0.core().with_handles(|table| {
            let (object, rights) = table
                .get(Handle::from_register(handle))
                .map_err(|_| status::BAD_HANDLE)?;
            match object {
                Object::Vmo(vmo) => Ok((Arc::clone(vmo), rights)),
                _ => Err(status::WRONG_TYPE),
            }
        })
    }

    fn read(&self, at: u64, out: &mut [u8]) -> Result<(), Errno> {
        uaccess::copy_from_user(self.0.core().own_space(), at, out).map_err(|_| status::FAULT)
    }

    fn write(&self, at: u64, bytes: &[u8]) -> Result<(), Errno> {
        uaccess::copy_to_user(self.0.core().own_space(), at, bytes).map_err(|_| status::FAULT)
    }
}

/// The outstanding request `id` of `control`.
fn outstanding(control: &Control, id: u64) -> Result<Arc<Request>, Errno> {
    let state = control.state.lock();
    let at = state
        .requests
        .binary_search_by_key(&id, |held| held.wire.id)
        .map_err(|_| status::BAD_STATE)?;
    state.requests.get(at).cloned().ok_or(status::BAD_STATE)
}

/// `chardev_reply(control, request, status, value)` (N7).
fn reply(driver: &dyn Driver, registers: &[u64; 6]) -> Result<usize, Errno> {
    let [handle, id, status_word, value, a4, a5] = *registers;
    let control = driver.control(handle)?;
    let request = {
        let mut state = control.state.lock();
        let at = state
            .requests
            .binary_search_by_key(&id, |held| held.wire.id)
            .map_err(|_| status::BAD_STATE)?;
        state.requests.remove(at)
    };
    let status = status_word as i64;
    let value = value as i64;
    let well_formed = status == 0 || (-MAX_ERRNO..=-1).contains(&status);
    let outcome = if !well_formed {
        Err(Errno::EIO)
    } else if status < 0 {
        Err(Errno(u16::try_from(-status).unwrap_or(5)))
    } else {
        match request.wire.op {
            // The kernel makes the descriptor; the driver's value is ignored.
            Op::Open | Op::Release => Ok(Answer::Value(0)),
            Op::Ioctl => usize::try_from(value)
                .ok()
                .filter(|value| i32::try_from(*value).is_ok())
                .map(Answer::Value)
                .ok_or(Errno::EIO),
            Op::Mmap => map_reply(driver, &control, &request, value as u64, a4, a5)
                .map(Answer::Map)
                .ok_or(Errno::EIO),
            // An import is answered with its status alone (K5).
            Op::DmabufImport => Ok(Answer::Value(0)),
            // Never a request anyone waits in.
            Op::DmabufRelease | Op::Interrupt => Err(Errno::EIO),
        }
    };
    let accepted = outcome.is_ok() || status < 0;
    answer(&request, outcome);
    if well_formed && accepted {
        Ok(0)
    } else {
        Err(status::INVALID_ARGS)
    }
}

/// Check an mmap's answer: `value` a VMO handle with `a4` its byte offset,
/// or a physical address, by `a5`'s kind (M1–M3).
fn map_reply(
    driver: &dyn Driver,
    control: &Control,
    request: &Request,
    value: u64,
    a4: u64,
    a5: u64,
) -> Option<MapReply> {
    use ferrix_chardevctl::message::{MAP_APERTURE, MAP_KIND, MAP_VMO, MAP_WRITE_COMBINING};
    const PAGE: u64 = 4096;
    const PROT_WRITE: u32 = 2;
    let len = u64::from(request.wire.pages).checked_mul(PAGE)?;
    let write = request.wire.cmd & PROT_WRITE != 0;
    let combining = a5 & MAP_WRITE_COMBINING != 0;
    if a5 & !(MAP_KIND | MAP_WRITE_COMBINING) != 0 {
        return None;
    }
    match a5 & MAP_KIND {
        MAP_VMO => {
            if !a4.is_multiple_of(PAGE) {
                return None;
            }
            let (vmo, rights) = driver.vmo(value).ok()?;
            let needed = if write {
                Rights::READ.0 | Rights::WRITE.0
            } else {
                Rights::READ.0
            };
            if !rights.contains(Rights(needed)) {
                return None;
            }
            if a4.checked_add(len)? > vmo.len_bytes() {
                return None;
            }
            // Write-combining only for a VMO of the driver's own table, as
            // the one just found is, and only where the kernel makes it so
            // for every user mapping of it (K6, `L.user.132`).
            if combining && !(vmo.is_combining() || vmo.make_combining()) {
                return None;
            }
            Some(MapReply::Vmo { vmo, offset: a4 })
        }
        MAP_APERTURE => {
            let end = value.checked_add(len)?;
            if !value.is_multiple_of(PAGE) || len == 0 {
                return None;
            }
            let inside = (0..control.device.apertures().len()).find_map(|index| {
                let info = control.device.aperture_info(index)?;
                let aperture_end = info.phys.checked_add(info.len)?;
                (info.phys <= value && end <= aperture_end).then_some(info)
            })?;
            let prefetchable = inside.flags & ferrix_native_abi::types::APERTURE_PREFETCHABLE != 0;
            (!combining || prefetchable).then_some(MapReply::Aperture {
                phys: value,
                combining,
            })
        }
        _ => None,
    }
}

/// `chardev_file(control, request, descriptor)`: the identity of the file
/// the waiting program's descriptor names, if it is one of this control's.
fn file_of(driver: &dyn Driver, registers: &[u64; 6]) -> Result<usize, Errno> {
    let [handle, id, descriptor, ..] = *registers;
    let control = driver.control(handle)?;
    let request = outstanding(&control, id)?;
    {
        let inner = request.inner.lock();
        if !inner.alive || inner.answer.is_some() {
            return Err(status::BAD_STATE);
        }
    }
    let file = crate::syscall::fd::file(&request.client, crate::syscall::fd::arg(descriptor))
        .map_err(|_| status::BAD_HANDLE)?;
    let opened = file::of(file.io()).ok_or(status::BAD_HANDLE)?;
    if !Arc::ptr_eq(opened.control(), &control) {
        return Err(status::BAD_HANDLE);
    }
    usize::try_from(opened.identity()).map_err(|_| status::BAD_HANDLE)
}

/// Which way a copy goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Way {
    /// From the program to the driver.
    In,
    /// From the driver to the program.
    Out,
}

/// `chardev_copy_in(control, request, client, buffer, length)` with
/// [`Way::In`], `chardev_copy_out` with [`Way::Out`].
fn copy(driver: &dyn Driver, registers: &[u64; 6], way: Way) -> Result<usize, Errno> {
    let [handle, id, client_at, buffer, length, _] = *registers;
    let length = usize::try_from(length).map_err(|_| status::INVALID_ARGS)?;
    if length > MAX_COPY {
        return Err(status::INVALID_ARGS);
    }
    let control = driver.control(handle)?;
    let request = outstanding(&control, id)?;
    begin_copy(&request)?;
    let moved = copy_chunks(driver, &request, way, client_at, buffer, length);
    copy_done(&request);
    moved.map(|()| 0)
}

/// Count one more copy for `request`, which must be alive and unanswered:
/// the program's call does not return while it runs (N4). A dmabuf's
/// install and resolve count as copies too, so a descriptor never lands in
/// a program that has already given up.
fn begin_copy(request: &Request) -> Result<(), Errno> {
    let mut inner = request.inner.lock();
    if !inner.alive || inner.answer.is_some() {
        return Err(status::BAD_STATE);
    }
    inner.copying = inner.copying.saturating_add(1);
    Ok(())
}

/// One copy for `request` is over: wake the program if it was waiting for
/// the last one, on either way out of its call, its request answered or
/// abandoned (N4).
fn copy_done(request: &Request) {
    let drained = {
        let mut inner = request.inner.lock();
        inner.copying = inner.copying.saturating_sub(1);
        inner.copying == 0 && (!inner.alive || inner.answer.is_some())
    };
    if drained {
        request.waiters.wake_all();
    }
}

/// Move `length` bytes chunk by chunk, re-checking between chunks that the
/// request is alive and unanswered.
fn copy_chunks(
    driver: &dyn Driver,
    request: &Request,
    way: Way,
    client_at: u64,
    buffer: u64,
    length: usize,
) -> Result<(), Errno> {
    let mut bounce = Vec::new();
    bounce
        .try_reserve_exact(CHUNK.min(length))
        .map_err(|_| status::NO_MEMORY)?;
    bounce.resize(CHUNK.min(length), 0);
    let client = request.client.space();
    let mut done = 0;
    while done < length {
        {
            let inner = request.inner.lock();
            if !inner.alive || inner.answer.is_some() {
                return Err(status::BAD_STATE);
            }
        }
        let chunk = CHUNK.min(length - done);
        let offset = u64::try_from(done).map_err(|_| status::INVALID_ARGS)?;
        let from_client = client_at.checked_add(offset).ok_or(status::INVALID_ARGS)?;
        let in_driver = buffer.checked_add(offset).ok_or(status::INVALID_ARGS)?;
        let slice = bounce.get_mut(..chunk).ok_or(status::INVALID_ARGS)?;
        match way {
            Way::In => {
                uaccess::copy_from_user(client, from_client, slice).map_err(|_| status::FAULT)?;
                driver.write(in_driver, slice)?;
            }
            Way::Out => {
                driver.read(in_driver, slice)?;
                uaccess::copy_to_user(client, from_client, slice).map_err(|_| status::FAULT)?;
            }
        }
        done += chunk;
    }
    Ok(())
}
