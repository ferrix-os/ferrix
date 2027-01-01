//! The native system call handlers.
//!
//! Stage 9 of `docs/ROADMAP.md`. [`super::dispatch`] sends every number in
//! `0x1000..=0x1FFF` here before it asks any Linux table, so the two ABIs
//! never have to agree about a number. Each handler takes the core's
//! [`Process`], for the reason `syscall::process` gives: the boot self-check
//! drives them against processes it built, long before a program can make a
//! native call.
//!
//! # What is decided where
//!
//! Which handles are valid and what rights they carry is `src/lib/kernel/objects` and
//! `src/lib/proto/native-abi`. What an object does is [`crate::object`]. This file does
//! what only a system call layer can: turn registers and user pointers into
//! those calls, and their failures into the status a program sees.
//!
//! # What is answered above the item
//!
//! Most calls act on the core's objects and are answered here, by a `match`
//! the compiler holds exhaustive. Five make a device's control channel for a
//! subsystem in the load ring -- the block and network rings, the display, the
//! renderer and input -- one, `job_for_cgroup`, reads a cgroupfs directory,
//! one, `process_give`, needs to know whose child a process is, and one,
//! `port_fd`, makes a file descriptor. Those are answered by whatever
//! registered for them with
//! [`serve`], from `main.rs`'s `register_load`, and the boot stops (FX-0006)
//! if any of them has nothing registered ([`unserved`]): the exhaustiveness
//! the `match` gave them at compile time is kept, at boot, on every boot.
//!
//! Two more things come from above. A native process is made and started by
//! the personality whose process it is ([`Processes`]), and a quiesce waits
//! out every subsystem that serves a device through a channel ([`Server`]).
//! So this file names no module above the item, and the native ABI can be
//! read without the load ring behind it (`docs/certification/FINDINGS.md`,
//! F-07).
//!
//! # Objects are dropped outside the handle lock
//!
//! Every handler takes what it needs out of the table — an `Arc` of the
//! object, or objects by value — and lets the table's lock go before it acts
//! on them or drops them. An object's drop can free frames and drain a queue
//! of other objects, and none of that belongs under the lock another thread of
//! the same process needs to look a handle up. [`object::dispose`] is where
//! the dropping happens.
//!
//! # What is not here yet
//!
//! The calls that act on a process beyond making, starting, giving it its
//! bootstrap and reading how it ended, in `0x1035..=0x1037`. Those numbers do
//! not decode yet, and answer `ENOSYS`.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ferrix_bootinfo::PAGE_SIZE;
use ferrix_errno::Errno;
use ferrix_native_abi::exception::{self as exception_abi, Words};
use ferrix_native_abi::handle::Handle;
use ferrix_native_abi::nr::{self, NativeCall};
use ferrix_native_abi::rights::{Requested, Rights};
use ferrix_native_abi::signals::Signals;
use ferrix_native_abi::status;
use ferrix_native_abi::types::{
    self, ADDRESS_BY_VMO, ADDRESS_COMPARE, ADDRESS_SHARED, ADDRESS_WAIT_ANY_MAX,
    APERTURE_INFO_BYTES, AddressWord, ApertureInfo, CHANNEL_MAX_BYTES, CHANNEL_MAX_HANDLES,
    DEVICE_INFO_BYTES, DIRTY_STATE_AWAITING_CLEAN, DIRTY_STATE_DIRTY, DeviceBlock, DeviceInfo,
    JOB_LEVEL_SET, JOB_LEVEL_SHIFT, JOB_LEVEL_TOP, JOB_SEALED, JOB_SPECULATION_DOMAIN, MAP_EXECUTE,
    MAP_NO_PAGER, MAP_READ, MAP_WRITE, PAGER_OP_DECOMMIT, PAGER_OP_DETACH, PAGER_OP_DIRTY,
    PAGER_OP_FAIL, PAGER_OP_WRITEBACK_BEGIN, PAGER_OP_WRITEBACK_END, PAGER_VMO_NO_COPY_WAIT,
    PAGER_VMO_TRAP_DIRTY, POWER_READ_WORDS, PortPacket, ProcessStatus, ReadActual, ReadAttested,
    TREE_X86_POWER,
};
use ferrix_objects::message::Message;
use ferrix_objects::reach::Reach;
use ferrix_objects::table::TableError;
use ferrix_sync::Once;
use ferrix_vma::VmaFlags;

mod lift;
pub(crate) mod region;

use crate::arch;
use crate::audit;
use crate::claim::StillServed;
use crate::device::{ConfigRefusal, DeviceNode};
use crate::fallible;
use crate::hooks::{Full, Hooks};
use crate::object::channel::{self, ChannelMessage, Endpoint, ReadError, Sender, WriteFailure};
use crate::object::exception::{self, AttachRefused, Exception, Supervisor};
use crate::object::interrupt::{Interrupt, InterruptError};
use crate::object::io_mapping::{IoMapping, IoMappingError};
use crate::object::job::{self, Job};
use crate::object::pager::{
    Command, FaultMode, Pager, PagerLink, Refusal, TakeUpRefused, record_rebind,
};
use crate::object::port::{Observer, Port, PortError};
use crate::object::process::{Bootstrap, GiveRefused, Host, Process, ProcessRef};
use crate::object::quota::{self, Resource, Usage};
use crate::object::space::SpaceRef;
use crate::object::timer::{Clock as TimerClock, Timer};
use crate::object::{self, HandleTable, Object};
use crate::syscall::uaccess::{self, UserError};
use crate::trap::SyscallArgs;
use crate::user::address_wait::{self as waits, Key, Place, WaitError, Word};
use crate::user::space::{Access, AddressSpace, Ceiling, ProtectRefused, SpaceError};
use crate::user::vmo::{PageState, PagedWrite, SealRefusal, SupplyError, Vmo, VmoError};

/// The least of [`most_vmo_pages`]: four gibibytes, what a 32-bit caller's
/// size register can express.
const MAX_VMO_PAGES: u64 = 1 << 20;

/// The largest VMO a program may create, in pages: the machine's memory, and
/// never less than four gibibytes ([`MAX_VMO_PAGES`]).
///
/// A VMO costs nothing until it is written, each page charged to whoever
/// commits it, so this bounds what one call names rather than what it costs.
/// Four gibibytes alone held linuxd's arena, and so every Linux program of a
/// user kernel together, to four gibibytes on any machine: a game's working
/// set did not fit (`docs/microkernel/K16.md` §4.5).
fn most_vmo_pages() -> u64 {
    MAX_VMO_PAGES.max(crate::mm::managed_frames())
}

/// A handle's width in a user buffer.
const HANDLE_BYTES: usize = size_of::<u32>();

/// A pointer and a count, as two registers give them.
#[derive(Debug, Clone, Copy)]
struct Buffer {
    /// Where it starts in the caller's memory.
    at: u64,
    /// How many elements: bytes, or handles.
    count: u64,
}

/// The buffer at `at` of `count` elements, from two registers.
const fn buffer(at: u64, count: u64) -> Buffer {
    Buffer { at, count }
}

/// The call a native number names, or `None` for one outside the range or in
/// a gap.
///
/// Clamped into the range before the table is asked, for the reason
/// `arch::decode_syscall` gives: the table is a `match` the compiler makes a
/// jump table of, and the number is the program's (Spectre variant 1).
fn decode(number: usize) -> Option<NativeCall> {
    let offset = arch::nospec_index(number.wrapping_sub(nr::FIRST), nr::LAST - nr::FIRST + 1)?;
    nr::decode(nr::FIRST + offset)
}

/// A native call answered above the item, by what registered for it with
/// [`serve`].
///
/// Handed the caller as the personality's process, not the core's half of
/// it, so that a handler which needs more -- `job_for_cgroup` reads the
/// caller's descriptors and credentials -- can have its own type back
/// ([`object::process::downcast`]).
#[cfg(not(ferrix_shape = "micro"))]
pub(crate) type Handler = fn(&dyn Host, &[u64; 6]) -> Result<usize, Errno>;

/// One call the item leaves to the load ring, and what answers it.
#[cfg(not(ferrix_shape = "micro"))]
struct Served {
    /// The call.
    call: NativeCall,
    /// Its handler, once registered.
    handler: Once<Handler>,
}

#[cfg(not(ferrix_shape = "micro"))]
impl Served {
    /// `call`, answered by nothing yet.
    const fn new(call: NativeCall) -> Served {
        Served {
            call,
            handler: Once::new(),
        }
    }
}

/// The calls answered above the item, each registered once at bring-up.
///
/// A short list searched by call rather than an array indexed by number: the
/// search is over a decoded [`NativeCall`], never over a number a program
/// chose, so no bound here can be mispredicted into memory past it; and each
/// of these calls makes a channel for a driver, not the path a driver's work
/// takes. A `Once` per call, as [`crate::hooks`] keeps them: written at
/// bring-up, read without a lock.
#[cfg(not(ferrix_shape = "micro"))]
static SERVED: [Served; 21] = [
    Served::new(NativeCall::BlockRingCreate),
    Served::new(NativeCall::NetRingCreate),
    Served::new(NativeCall::DisplayControlCreate),
    Served::new(NativeCall::RenderControlCreate),
    Served::new(NativeCall::InputControlCreate),
    Served::new(NativeCall::SoundControlCreate),
    Served::new(NativeCall::LogControlCreate),
    Served::new(NativeCall::JobForCgroup),
    Served::new(NativeCall::ProcessGive),
    Served::new(NativeCall::PortFd),
    Served::new(NativeCall::ChardevControlCreate),
    Served::new(NativeCall::ChardevReply),
    Served::new(NativeCall::ChardevCopyIn),
    Served::new(NativeCall::ChardevCopyOut),
    Served::new(NativeCall::ChardevFile),
    Served::new(NativeCall::ChardevDmabufInstall),
    Served::new(NativeCall::ChardevDmabufResolve),
    Served::new(NativeCall::ChardevSyncInstall),
    Served::new(NativeCall::ChardevSyncSignal),
    Served::new(NativeCall::ChardevSyncResolve),
    Served::new(NativeCall::ChardevDmabufFence),
];

/// Answer `call` with `handler`. Called from `main.rs`'s `register_load`, by
/// the subsystem the call is about.
///
/// # Errors
///
/// [`Full`] when `call` is not one this table leaves to the load ring, or
/// already has a handler: either way the load registers more than the item
/// expects, and the boot says so.
#[cfg(not(ferrix_shape = "micro"))]
pub fn serve(call: NativeCall, handler: Handler) -> Result<(), Full> {
    let served = SERVED
        .iter()
        .find(|served| served.call == call)
        .ok_or(Full)?;
    let mut taken = false;
    let _ = served.handler.call_once(|| {
        taken = true;
        handler
    });
    if taken { Ok(()) } else { Err(Full) }
}

/// The first call left to the load ring that nothing answers: what the boot
/// checks is `None` before it goes on, so that a call the `match` in
/// [`dispatch`] no longer answers itself cannot go unanswered unseen.
#[cfg(not(ferrix_shape = "micro"))]
pub fn unserved() -> Option<NativeCall> {
    SERVED
        .iter()
        .find(|served| served.handler.get().is_none())
        .map(|served| served.call)
}

/// How many calls the load ring answers, for the boot's report.
#[cfg(not(ferrix_shape = "micro"))]
pub fn served_count() -> usize {
    SERVED
        .iter()
        .filter(|served| served.handler.get().is_some())
        .count()
}

/// Answer `call` through the table.
#[cfg(not(ferrix_shape = "micro"))]
fn served(call: NativeCall, caller: &dyn Host, a: &[u64; 6]) -> Result<usize, Errno> {
    let handler = SERVED
        .iter()
        .find(|served| served.call == call)
        .and_then(|served| served.handler.get())
        .ok_or(Errno::ENOSYS)?;
    handler(caller, a)
}

/// How a native process is made and started: what `process_create`,
/// `process_start` and `devmgr`'s own start need of the personality whose
/// process it is.
///
/// A native process is loaded from an ELF image into a process of the Linux
/// personality's -- it has descriptors and a thread like any other -- and
/// that loader and that process are above the item. So the item states what
/// it needs and the personality registers it, as it lends `init` its
/// `Launcher`.
#[derive(Debug)]
pub struct Processes {
    /// A new process with the ELF `image` loaded, named `name`, made and not
    /// started. Refused with the native status the caller hears.
    pub load: LoadNative,
    /// A new process with an empty address space, named `name`, made and not
    /// started: `load` without the loader (`docs/microkernel/K15.md` §2.1).
    pub make: MakeNative,
    /// Claim the process's start and make its first task; then ask the
    /// argument for the value its first argument register starts with, and
    /// run it. A refused argument gives the start back with nothing run.
    pub start: StartNative,
    /// Whether the calling thread of `caller` is to leave a wait rather than
    /// sleep on: its process is ending, or another of its threads is
    /// replacing the program.
    pub must_leave: fn(caller: &dyn Host) -> bool,
}

/// [`Processes::load`]: the process asking, an image and a name, and the
/// process made from them.
///
/// The new process runs as `creator` does, as a fork child runs as its
/// parent: making a process is not a way to become anyone else
/// (`docs/AUTH.md` §7, P0). With no creator -- one the kernel makes for
/// itself, as `devmgr` -- it is root's.
pub(crate) type LoadNative =
    fn(creator: Option<&dyn Host>, image: &[u8], name: &[u8]) -> Result<Arc<dyn Host>, Errno>;

/// [`Processes::make`]: as [`LoadNative`], with nothing loaded.
pub(crate) type MakeNative =
    fn(creator: Option<&dyn Host>, name: &[u8]) -> Result<Arc<dyn Host>, Errno>;

/// Where a process's first task enters and on what stack, each checked to lie
/// in user space by whoever chose them (`docs/microkernel/K15.md` §2.1).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct EntryPoint {
    /// The first instruction; on ARMv7-A bit 0 says Thumb.
    pub entry: u64,
    /// The stack pointer it starts with.
    pub stack: u64,
}

/// What gives a starting process its first argument, or refuses to.
pub type Argument<'a> = &'a mut dyn FnMut() -> Result<u64, Errno>;

/// [`Processes::start`].
pub(crate) type StartNative = fn(
    process: &Arc<dyn Host>,
    at: Option<EntryPoint>,
    argument: Argument<'_>,
) -> Result<(), StartRefused>;

/// Why [`Processes::start`] did not start a process.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StartRefused {
    /// It has no program loaded, has already ended, or was already started.
    Claimed,
    /// No task could be made for it.
    NoTask,
    /// The argument could not be given; its status.
    Argument(Errno),
}

/// The registered [`Processes`].
static PROCESSES: Once<&'static Processes> = Once::new();

/// Make and start native processes with `processes`. The first registration
/// stands.
pub fn register_processes(processes: &'static Processes) {
    let _ = PROCESSES.call_once(|| processes);
}

/// The registered [`Processes`], if one is: what `devmgr` starts with.
pub fn processes() -> Option<&'static Processes> {
    PROCESSES.get().copied()
}

/// Whether the calling thread of `caller` is to leave its wait: as the
/// personality says, or, with none registered, once its process has ended.
fn must_leave(caller: &dyn Host) -> bool {
    // A thread of a process no personality holds has no personality to ask:
    // its process's end, and a kick of a wait it made from restricted mode
    // (`docs/microkernel/K1.md` §2.4).
    if crate::sched::running_bare() {
        return caller.core().is_terminated() || crate::sched::work::restricted_kick_due();
    }
    match processes() {
        Some(processes) => (processes.must_leave)(caller),
        None => caller.core().is_terminated(),
    }
}

/// A subsystem that serves devices through a control channel, as a quiesce
/// sees it.
#[derive(Debug)]
pub struct Server {
    /// Wait, bounded, until nothing of it serves `node` any more, or until
    /// `cancelled`; refused while a live driver still does.
    pub wait_until_unserved: WaitUnserved,
    /// Let go of a claim it keeps on `node` past its driver's end, once the
    /// device reaches nothing: the block ring's, which a driver started again
    /// would otherwise be refused by.
    pub release: Option<fn(node: &Arc<DeviceNode>)>,
}

/// [`Server::wait_until_unserved`].
pub(crate) type WaitUnserved =
    fn(node: &Arc<DeviceNode>, cancelled: &dyn Fn() -> bool) -> Result<(), StillServed>;

/// What a quiesce waits out, in the order it was registered: the block and
/// net rings, the display, the renderer, input, audio and the chardev core;
/// on a boot whose checks run, `syscall::rehome_check`'s; and room for four
/// more.
static SERVERS: Hooks<Server, 12> = Hooks::new();

/// Have a quiesce wait out `server`.
///
/// # Errors
///
/// [`Full`] past twelve, which is more subsystems serving devices than the
/// item expects.
pub fn register_server(server: &'static Server) -> Result<(), Full> {
    SERVERS.register(server)
}

/// How many subsystems a quiesce waits out, for the boot's report.
pub fn server_count() -> usize {
    SERVERS.len()
}

/// Answer one native system call for `caller`, the calling thread's process.
///
/// # Errors
///
/// `ENOSYS` for a gap in the range, a call not built yet, or one left to the
/// load ring that nothing answers; `ESRCH` with no process, as the Linux half
/// answers; otherwise the call's own status.
pub fn dispatch(args: &SyscallArgs, caller: Option<&dyn Host>) -> Result<usize, Errno> {
    let Some(call) = decode(args.number) else {
        return crate::held::call(args, caller);
    };
    let caller = caller.ok_or(Errno::ESRCH)?;
    // A thread that adopted a live ticket charges what this call makes for
    // the request to the ticket's job (`object::ticket`); `CHARGE_TICKET`
    // itself never does, so a ticket's own charge is always its issuer's.
    let answered = if call == NativeCall::ChargeTicket {
        answer(call, caller, args.args)
    } else {
        object::ticket::charging_for_call(|| answer(call, caller, args.args))
    };
    record_call(call, args.number, caller.core(), &args.args, &answered);
    answered
}

/// The audit record of a call's answer, where it is one (finding F-21b,
/// `docs/certification/AUDIT.md` §1): every native call a handle's rights
/// refused -- here, where each call's answer passes, rather than at each of
/// the refusals -- and each handle given that carries authority, a job for
/// a cgroup or a device's control channel. Made with no lock held.
fn record_call(
    call: NativeCall,
    number: usize,
    process: &Process,
    a: &[u64; 6],
    answered: &Result<usize, Errno>,
) {
    let number = u32::try_from(number).unwrap_or(u32::MAX);
    let named = |id: u64| audit::Target {
        kind: audit::target::HANDLE,
        id,
    };
    let (event, target, detail) = match (call, answered) {
        (NativeCall::HandleDuplicate | NativeCall::HandleReplace, Err(status::ACCESS_DENIED)) => {
            let asked = a.get(1).copied().unwrap_or(0);
            (audit::WIDEN, named(a[0]), [number, asked as u32, 0])
        }
        // Audited by the call itself, with the device and the values.
        (NativeCall::DeviceSetLimit, _) => return,
        // A ticket's refusals and its ends, never a successful adoption,
        // issue or leave: one of each per request would flood the ring
        // (the consultant's answer to K7's Q5, ledger 2525).
        (NativeCall::ChargeTicket, Err(status::BAD_STATE) | Ok(_))
            if a.first().copied().is_some_and(|op| {
                op == types::TICKET_END || op == types::TICKET_ADOPT && answered.is_err()
            }) =>
        {
            let op = a.first().copied().unwrap_or(0);
            let id = a.get(2).copied().unwrap_or(0);
            (
                audit::TICKET,
                named(a.get(1).copied().unwrap_or(0)),
                [number, op as u32, id as u32],
            )
        }
        (_, Err(status::ACCESS_DENIED)) => (audit::RIGHTS, named(a[0]), [number, 0, 0]),
        (NativeCall::JobForCgroup, Ok(given)) => {
            (audit::DELEGATED, named(*given as u64), [number, 0, 0])
        }
        (
            NativeCall::BlockRingCreate
            | NativeCall::NetRingCreate
            | NativeCall::DisplayControlCreate
            | NativeCall::RenderControlCreate
            | NativeCall::InputControlCreate
            | NativeCall::SoundControlCreate
            | NativeCall::LogControlCreate
            | NativeCall::ChardevControlCreate
            | NativeCall::PowerControlCreate,
            Ok(given),
        ) => (audit::CONTROL, named(*given as u64), [number, 0, 0]),
        _ => return,
    };
    let (outcome, status) = match answered {
        Err(refused) => (
            audit::Outcome::Refused,
            i16::try_from(refused.0).unwrap_or(i16::MAX),
        ),
        Ok(_) => (audit::Outcome::Done, 0),
    };
    audit::record(
        event,
        outcome,
        status,
        audit::Subject::of(process),
        target,
        detail,
    );
}

/// Answer `call` for `caller`: see [`dispatch`].
#[allow(
    clippy::too_many_lines,
    reason = "one arm for each native call, the table it is: nothing to split"
)]
fn answer(call: NativeCall, caller: &dyn Host, a: [u64; 6]) -> Result<usize, Errno> {
    let process = caller.core();
    match call {
        NativeCall::HandleClose => handle_close(process, handle(a[0])),
        NativeCall::HandleDuplicate => handle_duplicate(process, handle(a[0]), a[1]),
        NativeCall::HandleReplace => handle_replace(process, handle(a[0]), a[1]),
        NativeCall::ChannelCreate => channel_create(process, a[0]),
        NativeCall::ChannelWrite => channel_write(
            process,
            handle(a[0]),
            buffer(a[1], a[2]),
            buffer(a[3], a[4]),
        ),
        NativeCall::ChannelRead | NativeCall::ChannelReadAttested => channel_read(
            process,
            handle(a[0]),
            buffer(a[1], a[2]),
            buffer(a[3], a[4]),
            Actual {
                at: a[5],
                attested: call == NativeCall::ChannelReadAttested,
            },
        ),
        NativeCall::ObjectId => object_id(process, handle(a[0]), a[1]),
        NativeCall::VmoCreate => vmo_create(process, a[0]),
        NativeCall::VmoRead => vmo_read(process, handle(a[0]), buffer(a[1], a[2]), a[3]),
        NativeCall::VmoWrite => vmo_write(process, handle(a[0]), buffer(a[1], a[2]), a[3]),
        NativeCall::VmoGetSize => vmo_get_size(process, handle(a[0]), a[1]),
        NativeCall::ObjectWaitOne => object_wait_one(caller, handle(a[0]), a[1], a[2], a[3]),
        // A program makes this call through `dispatch_write_read`, which
        // hands the words back; a boot check here gets the count alone.
        NativeCall::ChannelWriteRead => channel_write_read(caller, &a).map(|(count, _)| count),
        NativeCall::JobCreate
        | NativeCall::JobKill
        | NativeCall::JobSetLimit
        | NativeCall::JobGetQuota
        | NativeCall::ProcessCreate
        | NativeCall::ProcessStart
        | NativeCall::ProcessMake
        | NativeCall::ProcessRun
        | NativeCall::ExceptionChannelCreate
        | NativeCall::ExceptionState
        | NativeCall::ExceptionResolve
        | NativeCall::ChargeTicket => job_call(call, caller, &a),
        NativeCall::InterruptCreate | NativeCall::InterruptAck | NativeCall::InterruptBind => {
            interrupt_call(call, process, &a)
        }
        // Retired under this shape: each answers ENOSYS by the last arm, and devmgr
        // asks a core in user space for what these gave (MICROKERNEL.md §3).
        #[cfg(not(ferrix_shape = "micro"))]
        NativeCall::BlockRingCreate
        | NativeCall::NetRingCreate
        | NativeCall::DisplayControlCreate
        | NativeCall::RenderControlCreate
        | NativeCall::InputControlCreate
        | NativeCall::SoundControlCreate
        | NativeCall::LogControlCreate
        | NativeCall::JobForCgroup
        | NativeCall::ProcessGive
        | NativeCall::PortFd
        | NativeCall::ChardevControlCreate
        | NativeCall::ChardevReply
        | NativeCall::ChardevCopyIn
        | NativeCall::ChardevCopyOut
        | NativeCall::ChardevFile
        | NativeCall::ChardevDmabufInstall
        | NativeCall::ChardevDmabufResolve
        | NativeCall::ChardevSyncInstall
        | NativeCall::ChardevSyncSignal
        | NativeCall::ChardevSyncResolve
        | NativeCall::ChardevDmabufFence => served(call, caller, &a),
        NativeCall::DevmgrStart => crate::discovery::devmgr::devmgr_start(caller, &a),
        NativeCall::AuditRead => audit_read(process, handle(a[0]), a[1], a[2], a[3], a[4]),
        NativeCall::CpuService => cpu_service(process, handle(a[0]), a[1], a[2]),
        NativeCall::MemoryScrub => memory_scrub(process, handle(a[0]), a[1], a[2]),
        NativeCall::ProcessBootstrap => process_bootstrap(process),
        NativeCall::ProcessStatus => process_status(process, handle(a[0]), a[1]),
        NativeCall::PagerCreate
        | NativeCall::PagerCreateVmo
        | NativeCall::PagerSupply
        | NativeCall::PagerOp
        | NativeCall::PagerQueryDirty
        | NativeCall::PagerKeep
        | NativeCall::PagerTakeUp => pager_call(call, process, &a),
        NativeCall::IoMappingCreate
        | NativeCall::IoMappingMap
        | NativeCall::IoMappingMapCombining
        | NativeCall::DeviceInfo
        | NativeCall::DeviceAperture
        | NativeCall::DeviceConfigRead
        | NativeCall::DeviceConfigWrite
        | NativeCall::DeviceQuiesce
        | NativeCall::DeviceClock
        | NativeCall::DeviceSetLimit
        | NativeCall::DeviceGetLimit
        | NativeCall::DeviceIsolation
        | NativeCall::DeviceBindDomain
        | NativeCall::DeviceServed
        | NativeCall::VmoHold
        | NativeCall::PowerControlCreate
        | NativeCall::PowerSet
        | NativeCall::PowerRead => device_call(call, process, &a),
        NativeCall::VmoPin => vmo_pin(process, handle(a[0]), handle(a[1]), a[2], a[3], a[4]),
        NativeCall::VmoPinAddresses => vmo_pin_addresses(process, handle(a[0]), a[1], a[2]),
        NativeCall::PortCreate => port_create(process),
        NativeCall::PortQueue => port_queue(process, handle(a[0]), a[1]),
        NativeCall::PortWait => port_wait(caller, handle(a[0]), a[1], a[2]),
        NativeCall::ObjectWaitAsync => {
            object_wait_async(process, handle(a[0]), handle(a[1]), a[2], a[3])
        }
        NativeCall::VmoMap => vmo_map(process, handle(a[0]), a[1], a[2], a[3], a[4]),
        NativeCall::TimerCreate => timer_create(process, a[0], a[1]),
        NativeCall::TimerSet => timer_set(process, handle(a[0]), a[1], a[2]),
        NativeCall::TimerCancel => timer_cancel(process, handle(a[0])),
        NativeCall::AddressWait => address_wait(caller, &a),
        NativeCall::AddressWake => address_wake(process, &a),
        NativeCall::AddressRequeue => address_requeue(process, &a),
        NativeCall::AddressWaitAny => address_wait_any(caller, &a),
        NativeCall::VmoExecutable
        | NativeCall::VmoDigest
        | NativeCall::ProcessImages
        | NativeCall::ProcessSpace
        | NativeCall::SpaceCreate
        | NativeCall::SpaceMap
        | NativeCall::SpaceUnmap
        | NativeCall::SpaceProtect
        | NativeCall::SpaceRead
        | NativeCall::SpaceAllocate
        | NativeCall::SpaceWrite
        | NativeCall::SpaceClone => space_call(call, process, &a),
        NativeCall::DebugWrite
        | NativeCall::DebugRead
        | NativeCall::ObjectKind
        | NativeCall::ThreadYield
        | NativeCall::ClockRead
        | NativeCall::RandomFill
        | NativeCall::ConsoleRead
        | NativeCall::ThreadAffinity
        | NativeCall::BootstrapMove
        | NativeCall::SpaceWindow
        | NativeCall::SpacePlace
        | NativeCall::VmoGiveBack
        | NativeCall::ThreadReserve => lift::call(call, process, &a),
        NativeCall::JobDeclareBuffer => job_declare_buffer(process, handle(a[0]), handle(a[1])),
        NativeCall::RegionCreate
        | NativeCall::ProcessCreateShared
        | NativeCall::ProcessStartShared
        | NativeCall::ThreadCreate
        | NativeCall::ThreadSelf
        | NativeCall::ThreadExit
        | NativeCall::RestrictedKick
        | NativeCall::HandleToShared
        | NativeCall::HandleToPrivate
        | NativeCall::RestrictedContextRead
        | NativeCall::RestrictedVectorsRead
        | NativeCall::RestrictedVectorsWrite
        | NativeCall::RestrictedCopyWindow
        | NativeCall::RestrictedEnter
        | NativeCall::RestrictedResume
        | NativeCall::RestrictedContinue => region::answer(call, process, &a),
        #[cfg(ferrix_shape = "micro")]
        _ => Err(Errno::ENOSYS),
    }
}

/// The calls that act on an address space by handle (`docs/microkernel/K2.md`).
fn space_call(call: NativeCall, process: &Process, a: &[u64; 6]) -> Result<usize, Errno> {
    match call {
        NativeCall::VmoExecutable => vmo_executable(process, handle(a[0]), a[1]),
        NativeCall::VmoDigest => vmo_digest(process, handle(a[0]), a[1]),
        NativeCall::ProcessImages => process_images(process, handle(a[0]), a[1], a[2]),
        NativeCall::ProcessSpace => process_space(process, handle(a[0]), a[1]),
        NativeCall::SpaceCreate => space_create(process),
        NativeCall::SpaceMap => {
            space_map(process, handle(a[0]), handle(a[1]), a[2], a[3], a[4], a[5])
        }
        NativeCall::SpaceUnmap => space_unmap(process, handle(a[0]), a[1], a[2]),
        NativeCall::SpaceProtect => space_protect(process, handle(a[0]), a[1], a[2], a[3]),
        NativeCall::SpaceRead => space_read(process, handle(a[0]), a[1], a[2], a[3]),
        NativeCall::SpaceAllocate => space_allocate(process, handle(a[0]), a[1], a[2], a[3]),
        NativeCall::SpaceWrite => space_write(process, handle(a[0]), a[1], a[2], a[3]),
        NativeCall::SpaceClone => space_clone(process, handle(a[0])),
        _ => Err(Errno::ENOSYS),
    }
}

/// A handle from a register.
fn handle(register: u64) -> Handle {
    Handle::from_register(register)
}

/// A new handle as a return value.
///
/// Positive on every architecture: `src/lib/kernel/objects` keeps every handle value
/// below 2^31, so a 32-bit return register never reads one as an error.
fn returned(handle: Handle) -> usize {
    handle.0 as usize
}

/// The status a table refusal travels as.
fn table_error(error: TableError) -> Errno {
    match error {
        TableError::BadHandle => status::BAD_HANDLE,
        TableError::AccessDenied => status::ACCESS_DENIED,
        TableError::Full => status::NO_HANDLES,
        TableError::Repeated => status::INVALID_ARGS,
        TableError::NoMemory => status::NO_MEMORY,
    }
}

/// Every way a user copy fails is `EFAULT` to the program.
fn fault(_: UserError) -> Errno {
    status::FAULT
}

/// `handle_close`.
fn handle_close(process: &Process, handle: Handle) -> Result<usize, Errno> {
    let (object, _) = process
        .with_handles(|table| table.remove(handle))
        .map_err(table_error)?;
    object::dispose([object]);
    Ok(0)
}

/// `handle_duplicate`.
fn handle_duplicate(process: &Process, handle: Handle, rights: u64) -> Result<usize, Errno> {
    let requested = Requested::from_register(rights).ok_or(status::INVALID_ARGS)?;
    process
        .with_handles(|table| table.duplicate(handle, requested))
        .map(returned)
        .map_err(table_error)
}

/// `handle_replace`.
fn handle_replace(process: &Process, handle: Handle, rights: u64) -> Result<usize, Errno> {
    let requested = Requested::from_register(rights).ok_or(status::INVALID_ARGS)?;
    process
        .with_handles(|table| table.replace(handle, requested))
        .map(returned)
        .map_err(table_error)
}

/// `port_create`.
fn port_create(process: &Process) -> Result<usize, Errno> {
    let port = Port::new().map_err(|_| status::NO_MEMORY)?;
    insert_new(process, Object::Port(port), Rights::PORT)
}

/// `channel_create`.
fn channel_create(process: &Process, out: u64) -> Result<usize, Errno> {
    let (first, second) = Endpoint::pair().map_err(|_| status::NO_MEMORY)?;
    let mut ends = fallible::try_with_capacity(2).map_err(|_| status::NO_MEMORY)?;
    for end in [first, second] {
        let _ = fallible::push_within(&mut ends, (Object::Channel(end), Rights::CHANNEL));
    }
    let handles = insert_all(process, ends)?;
    let written = handle_bytes(&handles)
        .and_then(|bytes| uaccess::copy_to_user(process.own_space(), out, &bytes).map_err(fault));
    if let Err(problem) = written {
        // The program never learned the numbers, so nothing can close them
        // but this. Another thread may already have guessed one and closed
        // it, in which case the rest are that thread's to find.
        if let Ok(taken) = process.with_handles(|table| table.take_many(&handles, Rights::NONE)) {
            object::dispose(taken.into_iter().map(|(object, _)| object));
        }
        return Err(problem);
    }
    Ok(0)
}

/// Open a handle for each of `objects`, all or none; the objects are freed
/// when there is no room for all of them.
fn insert_all(process: &Process, objects: Vec<(Object, Rights)>) -> Result<Vec<Handle>, Errno> {
    let placed = process.with_handles(|table| {
        // FALLIBLE: the handle table's reserve refuses with `TableError::NoMemory`.
        if let Err(error) = table.reserve(objects.len()) {
            return Err((table_error(error), objects));
        }
        table
            .insert_many(objects)
            .map_err(|(why, objects)| (table_error(why), objects))
    });
    placed.map_err(|(status, objects)| {
        object::dispose(objects.into_iter().map(|(object, _)| object));
        status
    })
}

/// Whether any of `transfers` may not land in `process`'s table: the door's first
/// look, so a read with nothing refused goes on as ever.
fn transfers_refused(process: &Process, transfers: &[object::Transfer]) -> bool {
    let holder = process.exit().level();
    transfers
        .iter()
        .any(|(object, rights)| object::level::may_hold(holder, object, *rights).is_err())
}

/// [`deliver`] of a message with a handle its reader may not hold: the bytes
/// delivered, that handle's slot `Handle::INVALID` and the object disposed, each
/// refusal audited (`docs/microkernel/K17.md` §3). A read that cannot finish puts
/// the whole message back, the refused handles in it: the refusal counts at final
/// delivery alone.
fn deliver_some(
    process: &Process,
    endpoint: &Endpoint,
    message: ChannelMessage,
    at: Destination,
    through: UserCopy,
) -> Result<Vec<object::Transfer>, Undelivered> {
    let holder = process.exit().level();
    let Message {
        bytes: data,
        handles: mut transfers,
        sender,
    } = message;
    let count = transfers.len();
    let Ok(mut refused) = fallible::try_with_capacity(count) else {
        unread(
            endpoint,
            Message {
                bytes: data,
                handles: transfers,
                sender,
            },
        );
        return Err(Undelivered::Refused(status::NO_MEMORY));
    };
    let mut was_refused = [false; CHANNEL_MAX_HANDLES];
    // From the end, so that a removal leaves the earlier indices alone.
    for index in (0..count).rev() {
        let landing = transfers.get(index).is_some_and(|(object, rights)| {
            object::level::may_hold(holder, object, *rights).is_ok()
        });
        if !landing {
            // NOALLOC: room for every handle was had above.
            refused.push(transfers.remove(index));
            if let Some(mark) = was_refused.get_mut(index) {
                *mark = true;
            }
        }
    }
    // The whole message again: `refused` holds the highest index first.
    let restore = |mut kept: Vec<object::Transfer>, mut refused: Vec<object::Transfer>| {
        for (index, _) in was_refused.iter().enumerate().filter(|(_, mark)| **mark) {
            if let Some(transfer) = refused.pop() {
                // NOALLOC: the capacity the message came with.
                kept.insert(index, transfer);
            }
        }
        kept
    };
    // FALLIBLE: the handle table's reserve refuses with `TableError::NoMemory`.
    let placed = process.with_handles(|table| match table.reserve(transfers.len()) {
        Ok(()) => table
            .insert_many(transfers)
            .map_err(|(why, transfers)| (table_error(why), transfers)),
        Err(error) => Err((table_error(error), transfers)),
    });
    let values = match placed {
        Ok(values) => values,
        Err((why, kept)) => {
            unread(
                endpoint,
                Message {
                    bytes: data,
                    handles: restore(kept, refused),
                    sender,
                },
            );
            return Err(Undelivered::Refused(why));
        }
    };
    let mut slots = [Handle::INVALID; CHANNEL_MAX_HANDLES];
    let mut landed = values.iter();
    for (slot, mark) in slots.iter_mut().zip(&was_refused).take(count) {
        if !*mark {
            *slot = landed.next().copied().unwrap_or(Handle::INVALID);
        }
    }
    let slots = slots.get(..count).unwrap_or(&[]);
    if let Err(problem) = put_message(process, at, &data, slots, sender, through) {
        if let Ok(kept) = process.with_handles(|table| table.take_many(&values, Rights::NONE)) {
            unread(
                endpoint,
                Message {
                    bytes: data,
                    handles: restore(kept, refused),
                    sender,
                },
            );
        }
        return Err(problem);
    }
    Ok(refused)
}

/// A message's three parts to the reader: its bytes, its handle slots, its record.
fn put_message(
    process: &Process,
    at: Destination,
    data: &[u8],
    slots: &[Handle],
    sender: Sender,
    through: UserCopy,
) -> Result<(), Undelivered> {
    put_user(process, at.bytes, data, through)?;
    let bytes = handle_bytes(slots).map_err(Undelivered::Refused)?;
    put_user(process, at.handles, &bytes, through)?;
    let record = record_bytes(at.actual, data.len(), slots.len(), sender);
    put_user(
        process,
        at.actual.at,
        record.get(..at.actual.size()).unwrap_or_default(),
        through,
    )
}

/// Whether a job at `level` may map `vmo`: rules (b) and (d), audited.
fn may_map_at(process: &Process, vmo: &Vmo, level: u8) -> Result<(), Errno> {
    if vmo.may_map_at(level) {
        return Ok(());
    }
    record_level(
        process,
        audit::target::RESOURCE,
        0,
        level,
        vmo.highest_mapper(),
    );
    Err(status::ACCESS_DENIED)
}

/// `job_create`'s options bits that ask for a level.
const JOB_LEVEL_BITS: u64 = JOB_LEVEL_SET | (0b111 << JOB_LEVEL_SHIFT);

/// The level `job_create`'s options ask for, if they do.
fn job_level_asked(options: u64) -> Result<Option<u8>, Errno> {
    if options & JOB_LEVEL_SET == 0 {
        return if options & JOB_LEVEL_BITS == 0 {
            Ok(None)
        } else {
            Err(status::INVALID_ARGS)
        };
    }
    let level = ((options >> JOB_LEVEL_SHIFT) & 0b111) as u8;
    if level > JOB_LEVEL_TOP {
        return Err(status::INVALID_ARGS);
    }
    Ok(Some(level))
}

/// Audit a refusal between levels (`docs/microkernel/K17.md` rule g).
fn record_level(process: &Process, kind: u32, id: u64, holder: u8, object: u8) {
    audit::record(
        audit::LEVEL,
        audit::Outcome::Refused,
        0,
        audit::Subject::of(process),
        audit::Target { kind, id },
        [u32::from(holder), u32::from(object), 0],
    );
}

/// `job_declare_buffer`: `(job, vmo)`.
fn job_declare_buffer(process: &Process, job: Handle, vmo: Handle) -> Result<usize, Errno> {
    let job = job_in(process, job, Rights::SET_LIMIT)?;
    let vmo = process.with_handles(|table| vmo_in(table, vmo, Rights::MAP))?;
    if !vmo.declare_for(job.level()) {
        return Err(status::BAD_STATE);
    }
    audit::record(
        audit::BUFFER_DECLARED,
        audit::Outcome::Done,
        0,
        audit::Subject::of(process),
        audit::Target {
            kind: audit::target::JOB,
            id: job.id(),
        },
        [u32::from(job.level()), 0, 0],
    );
    Ok(0)
}

/// `channel_write`.
fn channel_write(
    process: &Process,
    channel: Handle,
    bytes: Buffer,
    handles: Buffer,
) -> Result<usize, Errno> {
    let byte_count = within(bytes.count, CHANNEL_MAX_BYTES)?;
    let handle_count = within(handles.count, CHANNEL_MAX_HANDLES)?;
    let data = copy_in(process, bytes.at, byte_count)?;
    let values = copy_in_handles(process, handles.at, handle_count)?;

    // The endpoints the message would carry, found first and let go of the
    // table again: the cycle check below takes the topology lock, which comes
    // before a handle table in the lock order, never inside one.
    let (writer, carried) = process.with_handles(|table| {
        let writer = channel_in(table, channel, Rights::WRITE)?;
        let carried = carried_endpoints(table, &values)?;
        refuse_the_writing_end(&writer, channel, &values, &carried)?;
        Ok::<_, Errno>((writer, carried))
    })?;

    // Held from the check to the push, so no other send can close a cycle in
    // between. Only a message carrying an endpoint takes it: nothing else can
    // add an edge to the graph it guards.
    let checked: Vec<*const Endpoint> =
        fallible::try_collect(carried.iter().map(Arc::as_ptr)).map_err(|_| status::NO_MEMORY)?;
    let _topology = if carried.is_empty() {
        None
    } else {
        let guard = object::TOPOLOGY.lock();
        reach_status(channel::check_carry(&writer, carried))?;
        Some(guard)
    };

    process.with_handles(|table| {
        // Looked up again rather than trusting `writer`: the handle may have
        // been closed since, and a closed handle must not write.
        let endpoint = channel_in(table, channel, Rights::WRITE)?;
        // And what is taken has to be what was checked. Between the two
        // lookups another thread of this process can close a handle and be
        // issued a new one, and handle values are predictable: a value that
        // named nothing at the first lookup, and so was not checked, could
        // name the writing end itself at the second. So the writing end and
        // the endpoints the message carries are compared, and a message whose
        // handles changed underneath it is refused as try-again.
        let carried_now = carried_endpoints(table, &values)?;
        if !Arc::ptr_eq(&endpoint, &writer)
            || carried_now
                .iter()
                .map(Arc::as_ptr)
                .ne(checked.iter().copied())
        {
            return Err(status::SHOULD_WAIT);
        }
        refuse_the_writing_end(&endpoint, channel, &values, &carried_now)?;
        endpoint
            .write(Sender::of(process), data, values.len(), || {
                table.take_many(&values, Rights::TRANSFER)
            })
            .map_err(write_status)
    })?;
    Ok(0)
}

/// What a cycle check's answer means for the send that asked.
fn reach_status(reach: Reach) -> Result<(), Errno> {
    match reach {
        Reach::Clear => Ok(()),
        Reach::Found => Err(status::INVALID_ARGS),
        Reach::TooFar => Err(status::TOO_BIG),
        Reach::NoMemory => Err(status::NO_MEMORY),
    }
}

/// The status a refused write travels as.
fn write_status(failure: WriteFailure<TableError>) -> Errno {
    match failure {
        WriteFailure::PeerClosed => status::PEER_CLOSED,
        WriteFailure::TooBig => status::TOO_BIG,
        WriteFailure::Full => status::SHOULD_WAIT,
        WriteFailure::Take(error) => table_error(error),
        WriteFailure::NoMemory => status::NO_MEMORY,
    }
}

/// Refuse a message carrying the end it is written through.
///
/// Zircon's rule, for the reason it has one: the handle a call is acting
/// through should not vanish half-way through the call. A duplicate of that
/// handle is the same end, so it is compared by object as well as by number.
/// The other end — the peer — needs no rule of its own: queued in its own
/// inbox it is the shortest cycle, and `channel::check_carry` refuses it with
/// the longer ones.
fn refuse_the_writing_end(
    writer: &Arc<Endpoint>,
    channel: Handle,
    values: &[Handle],
    carried: &[Arc<Endpoint>],
) -> Result<(), Errno> {
    if values.contains(&channel) || carried.iter().any(|other| Arc::ptr_eq(other, writer)) {
        return Err(status::INVALID_ARGS);
    }
    Ok(())
}

/// The channel endpoints among `values`.
///
/// A value that names nothing is skipped here; taking the handles refuses it
/// afterwards, with the status that says why.
fn carried_endpoints(table: &HandleTable, values: &[Handle]) -> Result<Vec<Arc<Endpoint>>, Errno> {
    fallible::try_collect(values.iter().filter_map(|&value| match table.get(value) {
        Ok((Object::Channel(endpoint), _)) => Some(Arc::clone(endpoint)),
        _ => None,
    }))
    .map_err(|_| status::NO_MEMORY)
}

/// Where a read's record goes, and which record it is: `channel_read`'s
/// [`ReadActual`], or `channel_read_attested`'s [`ReadAttested`], whose first
/// eight bytes are the same sizes.
#[derive(Debug, Clone, Copy)]
struct Actual {
    /// Its address in the reader's memory, which needs no alignment.
    at: u64,
    /// Whether it is a [`ReadAttested`] and so carries the writer.
    attested: bool,
}

impl Actual {
    /// How many bytes of the reader's memory a delivery writes.
    const fn size(self) -> usize {
        if self.attested {
            size_of::<ReadAttested>()
        } else {
            size_of::<ReadActual>()
        }
    }
}

/// `channel_read`, and `channel_read_attested` (`docs/microkernel/K6.md`
/// §4), which differ only in the record a delivery writes.
fn channel_read(
    process: &Process,
    channel: Handle,
    bytes: Buffer,
    handles: Buffer,
    actual: Actual,
) -> Result<usize, Errno> {
    let byte_capacity = capacity(bytes.count, CHANNEL_MAX_BYTES);
    let handle_capacity = capacity(handles.count, CHANNEL_MAX_HANDLES);
    let endpoint = process.with_handles(|table| channel_in(table, channel, Rights::READ))?;

    // A message carrying endpoints is taken only under the topology lock, and
    // the lock is held until it is delivered or put back: see
    // `Endpoint::read`. Everything else is read without it, so bulk traffic
    // never waits on it.
    //
    // And under the lock nothing may fault. Resolving a fault can copy a
    // copy-on-write page and then wait for every processor to drop the
    // translation it replaced, which no lock may be held across -- and a
    // reader's buffer is still shared copy-on-write after a `fork` until it is
    // first written. So a message delivered holding the lock is copied only
    // into pages already there to be written; when a buffer is not, the
    // message goes back, the lock goes, the buffers are faulted in, and the
    // read starts again. That ends unless another thread keeps undoing the
    // fault, as `AddressSpace::with_page`'s retry does.
    let mut topology = None;
    loop {
        let message = match endpoint.read(byte_capacity, handle_capacity, topology.is_some()) {
            Ok(message) => message,
            Err(ReadError::NeedsTopology) => {
                // Faulted in once before the lock, so that the usual message
                // -- small, into buffers the program has written -- is
                // delivered on the first round. Only as far as the end of the
                // byte buffer's first page, because the capacity can be far
                // larger than the message and faulting it all in would commit
                // memory nothing asked for. Best effort: a buffer this cannot
                // fault in is answered for when the message is delivered.
                let space = process.own_space();
                let first_page = usize::try_from(PAGE_SIZE - bytes.at % PAGE_SIZE).unwrap_or(0);
                let _ = uaccess::fault_in_for_write(space, bytes.at, byte_capacity.min(first_page));
                let _ = uaccess::fault_in_for_write(
                    space,
                    handles.at,
                    handle_capacity.saturating_mul(size_of::<u32>()),
                );
                let _ = uaccess::fault_in_for_write(space, actual.at, actual.size());
                // Ignored, so not the miss of any `FAULT` this call answers (6529 Q1).
                uaccess::forget_copy_miss();
                topology = Some(object::TOPOLOGY.lock());
                continue;
            }
            Err(ReadError::TooSmall { bytes, handles }) => {
                // Nothing was taken, so nothing needs the lock to go back.
                drop(topology);
                // The sizes only, whichever record: nothing about a message
                // not taken is told but what it needs.
                report_actual(process, actual.at, bytes, handles)?;
                return Err(status::BUFFER_TOO_SMALL);
            }
            Err(refused) => return Err(read_refusal(refused)),
        };
        let through = if topology.is_some() {
            UserCopy::Present
        } else {
            UserCopy::Faulting
        };
        let byte_count = message.bytes.len();
        let handle_count = message.handles.len();
        let at = Destination {
            bytes: bytes.at,
            handles: handles.at,
            actual,
        };
        match deliver(process, &endpoint, message, at, through) {
            Ok(refused) => {
                // Outside the lock: the record, and what the refused handles
                // held (`docs/microkernel/K17.md`).
                drop(topology);
                for (object, _) in refused {
                    record_level(
                        process,
                        audit::target::HANDLE,
                        0,
                        process.exit().level(),
                        object::level::level_of(&object),
                    );
                    object::dispose([object]);
                }
                return Ok(0);
            }
            Err(Undelivered::Refused(why)) => return Err(why),
            Err(Undelivered::WouldFault) => {
                let _ = FAULTED_ROUNDS.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
                drop(topology.take());
                let space = process.own_space();
                uaccess::fault_in_for_write(space, bytes.at, byte_count).map_err(fault)?;
                uaccess::fault_in_for_write(
                    space,
                    handles.at,
                    handle_count.saturating_mul(size_of::<u32>()),
                )
                .map_err(fault)?;
                uaccess::fault_in_for_write(space, actual.at, actual.size()).map_err(fault)?;
            }
        }
    }
}

/// `channel_write_read` for a program, with its audit record as
/// [`dispatch`] makes one: send up to three words from registers, then wait
/// for the next message on the same end and answer it in registers. See
/// [`NativeCall::ChannelWriteRead`].
///
/// # The round trip it replaces
///
/// A request and its answer used to be, on each side, a `channel_write`, an
/// `object_wait_one` and a `channel_read`, the bytes copied in and out of the
/// program's memory through a walk of its tables each way, and the message
/// queued in a heap buffer. Here they are one call, the bytes never touch the
/// program's memory, and a message the reader keeps up with is held in the
/// inbox's slot ([`Endpoint::write_small`]). The writer's wake puts the
/// reader on the writer's processor, and the writer's wait hands it the
/// processor: the switch is the only thing between the two programs.
///
/// # Errors
///
/// As the call's documentation says.
pub(crate) fn dispatch_write_read(
    args: &SyscallArgs,
    caller: &dyn Host,
) -> Result<(usize, [u64; 3]), Errno> {
    let answered = channel_write_read(caller, &args.args);
    let plain = answered.map(|(count, _)| count);
    record_call(
        NativeCall::ChannelWriteRead,
        args.number,
        caller.core(),
        &args.args,
        &plain,
    );
    answered
}

/// [`dispatch_write_read`]'s answer, before the audit record.
fn channel_write_read(caller: &dyn Host, a: &[u64; 6]) -> Result<(usize, [u64; 3]), Errno> {
    let process = caller.core();
    // A 32-bit program's all-ones register is `usize::MAX` there too.
    let count = usize::try_from(a[1]).unwrap_or(nr::WRITE_READ_NOTHING);
    let sending = count != nr::WRITE_READ_NOTHING;
    let needed = if sending {
        Rights::READ | Rights::WRITE
    } else {
        Rights::READ
    };
    let endpoint = process.with_handles(|table| channel_in(table, handle(a[0]), needed))?;
    if sending {
        send_words(process, &endpoint, count, a)?;
    }
    receive_words(&endpoint)
}

/// The bytes `channel_write_read` sends: the words in the third to fifth
/// argument registers, as they would lie in memory. The general write takes
/// the first `count`; the fast path's commit sends them as words, the bytes
/// past `count` zeroed ([`reply_words`]).
pub fn sent_bytes(a: &[u64; 6]) -> [u8; nr::CHANNEL_WRITE_READ_BYTES] {
    let mut bytes = [0_u8; nr::CHANNEL_WRITE_READ_BYTES];
    for (chunk, word) in bytes
        .as_chunks_mut::<{ size_of::<usize>() }>()
        .0
        .iter_mut()
        .zip(&a[2..5])
    {
        // The word as the program held it: a `usize` in its registers,
        // the low half of the register on a 32-bit processor.
        chunk.copy_from_slice(&(*word as usize).to_ne_bytes());
    }
    bytes
}

/// The words a reader of `count` bytes of `bytes` is answered with, the
/// bytes after `count` zero: what [`receive_words`] makes of a message held
/// in the slot, whose bytes past its length `Small::of` left zero.
pub fn words_of(bytes: &[u8], count: usize) -> [u64; 3] {
    let mut held = [0_u8; nr::CHANNEL_WRITE_READ_BYTES];
    if let (Some(to), Some(from)) = (held.get_mut(..count), bytes.get(..count)) {
        to.copy_from_slice(from);
    }
    let mut words = [0_u64; 3];
    for (word, chunk) in words
        .iter_mut()
        .zip(held.as_chunks::<{ size_of::<usize>() }>().0)
    {
        *word = usize::from_ne_bytes(*chunk) as u64;
    }
    words
}

/// The words the fast path's commit puts in the reader's reply cell for a
/// send of `count` bytes from `a`'s registers: the general path's write then
/// read, without the inbox between -- `words_of(&sent_bytes(a), count)`,
/// computed in registers. Each word is the program's `usize`, its bytes from
/// `count` on zero (`Small::of`'s rule, O7). Held to that composition for
/// every count and byte position by stage 9's reply-words case
/// (`object::fast_path_check`).
pub fn reply_words(count: usize, a: &[u64; 6]) -> [u64; 3] {
    const WORD: usize = size_of::<usize>();
    let mut words = [0_u64; 3];
    for (index, (word, &register)) in words.iter_mut().zip(&a[2..5]).enumerate() {
        // The bytes of this word the send holds: 0 to `WORD`.
        let held = count.saturating_sub(index * WORD).min(WORD);
        let value = register as usize;
        let kept = if held == WORD {
            value
        } else {
            // Little-endian (every target Ferrix builds for): the first
            // `held` bytes in memory are the low ones.
            value & ((1_usize << (held * 8)) - 1)
        };
        *word = kept as u64;
    }
    words
}

const _: () = assert!(
    cfg!(target_endian = "little"),
    "reply_words keeps the low bytes"
);

/// `channel_write_read`'s write: `count` bytes of the words in the third to
/// fifth argument registers, as they would lie in memory, stamped as
/// `process`'s (`docs/microkernel/K6.md` §3).
fn send_words(
    process: &Process,
    endpoint: &Endpoint,
    count: usize,
    a: &[u64; 6],
) -> Result<(), Errno> {
    if count > nr::CHANNEL_WRITE_READ_BYTES {
        return Err(status::TOO_BIG);
    }
    let bytes = sent_bytes(a);
    endpoint
        .write_small(Sender::of(process), bytes.get(..count).unwrap_or_default())
        .map_err(|failure| match failure {
            WriteFailure::PeerClosed => status::PEER_CLOSED,
            WriteFailure::TooBig => status::TOO_BIG,
            WriteFailure::Full => status::SHOULD_WAIT,
            WriteFailure::NoMemory | WriteFailure::Take(()) => status::NO_MEMORY,
        })
}

/// Whether a receive may park for a fast writer: on a boot that has the fast
/// path, and not from restricted mode, whose wait a kick must end.
#[cfg(ferrix_fast_ipc)]
fn may_park() -> bool {
    !crate::sched::running_restricted()
}

/// `channel_write_read`'s read: wait for the next message on `endpoint` and
/// answer its size and its words, the bytes after it zero.
fn receive_words(endpoint: &Endpoint) -> Result<(usize, [u64; 3]), Errno> {
    loop {
        match endpoint.read_small() {
            Ok(small) => return Ok((small.len, words_of(&small.bytes, small.len))),
            Err(ReadError::Empty) => {}
            Err(refused) => return Err(read_refusal(refused)),
        }
        // The fast path's receive half (`docs/OPAQUE-KERNEL.md` §9.7, part
        // 2), on a boot that has the fast path: park, so that a fast writer
        // can hand the next message over directly. Declined, it waits below
        // as before; woken without a reply, it carries on as after that wait.
        // From restricted mode, the general wait alone, which a kick ends.
        #[cfg(ferrix_fast_ipc)]
        if may_park() {
            match park_for_reply(endpoint) {
                Parked::Replied(answer) => return Ok(answer),
                Parked::Woken => {
                    if crate::sched::work::own_end() {
                        return Err(Errno::EINTR);
                    }
                    continue;
                }
                Parked::Declined => {}
            }
        }
        // Trusting the queue: a message and the peer's close both wake it,
        // and its process's end wakes the task. Two loads (2e): the end's
        // word, and the caller's `END` (`sched::work`), which the core posts
        // for every case the personality's `must_leave` answers true.
        let _ = endpoint.waiters().wait_trusting(|| {
            endpoint.readable_or_closed() || crate::sched::work::own_end_or_restricted_kick()
        });
        if crate::sched::work::restricted_kick_due() {
            return Err(status::INTERRUPTED);
        }
        if crate::sched::work::own_end() {
            return Err(Errno::EINTR);
        }
    }
}

/// What the receive half made of a wait.
#[cfg(ferrix_fast_ipc)]
#[derive(Debug)]
pub enum Parked {
    /// It could not park: the general wait runs.
    Declined,
    /// A commit handed it this reply.
    Replied((usize, [u64; 3])),
    /// It was woken some other way, or found its process ending at its last
    /// look, and is off its record.
    Woken,
}

/// The receive half alone (`docs/OPAQUE-KERNEL.md` §9.7, part 2): park the
/// running task on `endpoint`'s side, make the last look at `END` after a
/// `SeqCst` fence, and block through the general `schedule`, with
/// interrupts on as the general wait blocks. Woken by a commit, it takes its
/// reply; by anything else, it leaves its record and goes on as after the
/// general wait.
#[cfg(ferrix_fast_ipc)]
pub fn park_for_reply(endpoint: &Endpoint) -> Parked {
    let Some(task) = crate::sched::current() else {
        return Parked::Declined;
    };
    // No switch from the park's `BLOCKED` to the end of the last look at
    // `END`, as the general wait (F-69): a kill posted while the task was
    // still runnable woke nobody, and only that look finds it.
    let last_look = crate::sched::LastLook::hold();
    if !endpoint.park(&task) {
        return Parked::Declined;
    }
    if crate::sched::direct::block_parked(&task, last_look)
        && let Some(answer) = task.take_reply()
    {
        return Parked::Replied(answer);
    }
    endpoint.unpark(&task);
    Parked::Woken
}

/// Step 4's fast path for `channel_write_read` (`docs/OPAQUE-KERNEL.md`
/// §9.7, part 2), registered with the core's `SYSCALL` entry only when
/// `ipc_fastpath=on` (`fastpath.rs`): `a` is the call's six argument
/// registers. With interrupts masked from the entry, before the filter.
///
/// A send of at most 24 bytes to a reader parked on the other end, on a
/// processor with nothing else to run, is handed to the reader directly and
/// the processor with it (`Endpoint::send_direct`); every other call
/// declines, having changed nothing, and goes the general way. The caller is
/// parked meanwhile, and its call goes on when it runs again: with the reply
/// a later commit handed it, by the frame tail ([`Fast::Tail`]); or, woken
/// some other way, by the general continuation ([`Fast::Done`]).
///
/// [`Fast::Tail`]: crate::trap::Fast::Tail
/// [`Fast::Done`]: crate::trap::Fast::Done
#[cfg(ferrix_fast_ipc)]
pub fn fast_write_read(a: &[u64; 6]) -> crate::trap::Fast {
    // Its first act, as `trap::system_call`'s is: the frame tail or the
    // continuation lowers it. A decline lowers it here, since a declined
    // call need not reach `system_call` -- the filter may answer it, and
    // the entry then leaves without `call_left` -- and `system_call`
    // raises it again for itself (`L.object.169`).
    crate::sched::set_in_call_masked(true);
    let fast = fast_write_read_raised(a);
    if matches!(fast, crate::trap::Fast::Declined) {
        crate::sched::set_in_call_masked(false);
    }
    fast
}

/// [`fast_write_read`] once it has raised `IN_CALL`.
#[cfg(ferrix_fast_ipc)]
fn fast_write_read_raised(a: &[u64; 6]) -> crate::trap::Fast {
    use crate::sched::direct::{self, Count};
    use crate::trap::Fast;
    // T2: nothing would filter the call.
    if !crate::trap::filter_quiet() {
        direct::count(Count::T2);
        return Fast::Declined;
    }
    // T3: a send of at most 24 bytes; a receive-only call is served by the
    // receive half on the general path.
    let Some(count) = usize::try_from(a[1])
        .ok()
        .filter(|&count| count <= nr::CHANNEL_WRITE_READ_BYTES)
    else {
        direct::count(Count::T3);
        return Fast::Declined;
    };
    // T4 and T5: the general lookup, with its clamp, the type and the rights,
    // on a table whose lock is free. A refusal is the general path's to
    // answer and audit. The caller is the processor record's borrow, good
    // across the park: the task is not freed while its own code runs.
    crate::sched::with_current(|caller| {
        let endpoint = caller.core_process().and_then(|core| {
            // SAFETY: (CONTEXT) masked from the entry, as this function's
            // contract says, and the lookup blocks on nothing.
            unsafe {
                core.try_with_handles_masked(|table| {
                    channel_in(table, handle(a[0]), Rights::READ | Rights::WRITE).ok()
                })
            }
            .flatten()
        });
        let Some(endpoint) = endpoint else {
            direct::count(Count::T4);
            return Fast::Declined;
        };
        let words = reply_words(count, a);
        // SAFETY: (CONTEXT) masked from the entry until the switch, as this
        // function's contract says.
        if let Err(declined) = unsafe { endpoint.send_direct(caller, count, words) } {
            direct::count(declined);
            release_unmasked(endpoint);
            return Fast::Declined;
        }
        // Running again: a commit handed over a reply, or something else
        // woke the park.
        if let Some((count, words)) = caller.take_reply() {
            release_unmasked(endpoint);
            return Fast::Tail(crate::syscall::write_read_outcome(Ok((count, words))));
        }
        Fast::Done(continue_general(endpoint, caller, a))
    })
    .unwrap_or_else(|| {
        direct::count(Count::T4);
        Fast::Declined
    })
}

/// Let go of the fast path's reference to the caller's endpoint with
/// interrupts open, then mask them again, as the fast path holds them
/// (F-65). The reference can be the end's last -- another thread of the
/// caller's process closed its handle while the caller was parked, or, on a
/// decline, on another processor between the lookup and the decline -- and
/// then the end closes here: its close takes locks, wakes its peer's parked
/// reader and frees memory, none of which a masked span may do (§9.7 part 2,
/// "waits on no lock"). Opened whether or not it is the last, because which
/// one is last is decided inside the release itself, free included. The
/// general continuation lets go of its own inside its unmasked span.
///
/// After the frame tail's reply is in hand and `finish_switch` has let the
/// run-queue lock go, with `IN_CALL` and the vector mark raised, so a block
/// here stays inside 3a's contract; the frame tail's looks after it see what
/// came in meanwhile. On a decline, before any switch, the entry goes on
/// masked as before.
#[cfg(ferrix_fast_ipc)]
fn release_unmasked(endpoint: Arc<Endpoint>) {
    arch::enable_interrupts();
    if !crate::sched::may_block() {
        crate::panic::fatal!(
            crate::panic::catalog::FAST_PATH_CONTINUATION_MASKED,
            "the fast path let go of its endpoint where its task may not block"
        );
    }
    drop(endpoint);
    arch::disable_interrupts();
}

/// The general continuation (`docs/OPAQUE-KERNEL.md` §9.7, part 2,
/// condition 3): a caller the fast path parked, woken without a reply,
/// carries on where `receive_words` carries on after its wait, with the
/// call's own arguments `a` -- interrupts opened first and the
/// `may_block` check made, then off its record, the call's end as
/// `dispatch_write_read` makes it, and the way back as `trap::system_call`
/// makes it. Returns with interrupts masked again.
#[cfg(ferrix_fast_ipc)]
fn continue_general(
    endpoint: Arc<Endpoint>,
    caller: &crate::sched::Task,
    a: &[u64; 6],
) -> crate::trap::Outcome {
    arch::enable_interrupts();
    if !crate::sched::may_block() {
        crate::panic::fatal!(
            crate::panic::catalog::FAST_PATH_CONTINUATION_MASKED,
            "the fast path's general continuation was reached where its task may not block"
        );
    }
    endpoint.unpark(caller);
    let answered = if crate::sched::work::own_end() {
        Err(Errno::EINTR)
    } else {
        receive_words(&endpoint)
    };
    // Let go here, with interrupts open, as the general path lets go at its
    // call's end: the last reference closes the end (F-65).
    drop::<Arc<Endpoint>>(endpoint);
    if let Some(thread) = caller.thread() {
        let plain = answered.map(|(count, _)| count);
        record_call(
            NativeCall::ChannelWriteRead,
            nr::CHANNEL_WRITE_READ,
            thread.process().core(),
            a,
            &plain,
        );
    }
    let outcome = crate::syscall::write_read_outcome(answered);
    crate::sched::regroup_current();
    // As `trap::system_call`'s way back: a job that has used its `cpu.max`
    // quota waits out the rest of its period here.
    crate::sched::throttle_current(crate::trap::must_attend);
    crate::sched::call_left();
    arch::disable_interrupts();
    outcome
}

/// The status a read that took nothing answers.
const fn read_refusal(refused: ReadError) -> Errno {
    match refused {
        ReadError::Empty => status::SHOULD_WAIT,
        ReadError::PeerClosed => status::PEER_CLOSED,
        ReadError::TooSmall { .. } | ReadError::NeedsTopology => status::BUFFER_TOO_SMALL,
    }
}

/// Deliveries under the topology lock that met a buffer page they could not
/// write in place, and went round again with the lock let go: counted for the
/// boot check, which has to see that path taken rather than assume it.
static FAULTED_ROUNDS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// How many times a `channel_read` has gone round again to fault a buffer in
/// with the topology lock let go: see [`FAULTED_ROUNDS`].
pub fn faulted_rounds() -> u64 {
    FAULTED_ROUNDS.load(core::sync::atomic::Ordering::Relaxed)
}

/// Where in the reader's memory a delivery goes.
#[derive(Debug, Clone, Copy)]
struct Destination {
    /// The message's bytes.
    bytes: u64,
    /// The new handles' values.
    handles: u64,
    /// The record saying how much of each arrived, and, attested, who
    /// wrote it.
    actual: Actual,
}

/// How a delivery may reach the reader's memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UserCopy {
    /// Faulting pages in as it goes, holding no lock.
    Faulting,
    /// Only through pages already there to be written, holding the topology
    /// lock.
    Present,
}

/// Why a message was not delivered. It has been put back, unless another
/// thread of the reader closed one of its new handles first.
#[derive(Debug)]
enum Undelivered {
    /// With this status for the program.
    Refused(Errno),
    /// A buffer page would first have had to be faulted in, which
    /// [`UserCopy::Present`] may not do.
    WouldFault,
}

/// Put a message's handles in the reader's table and its bytes in the
/// reader's memory, or put the message back.
///
/// Handles first, because a full table is the failure a program can do
/// something about, and finding it after the bytes were copied would mean
/// taking back a delivery the program might already be reading.
fn deliver(
    process: &Process,
    endpoint: &Endpoint,
    message: ChannelMessage,
    at: Destination,
    through: UserCopy,
) -> Result<Vec<object::Transfer>, Undelivered> {
    let Message {
        bytes: data,
        handles: transfers,
        sender,
    } = message;
    if !transfers.is_empty() && transfers_refused(process, &transfers) {
        return deliver_some(
            process,
            endpoint,
            Message {
                bytes: data,
                handles: transfers,
                sender,
            },
            at,
            through,
        );
    }
    // FALLIBLE: the handle table's reserve refuses with `TableError::NoMemory`.
    let placed = process.with_handles(|table| match table.reserve(transfers.len()) {
        Ok(()) => table
            .insert_many(transfers)
            .map_err(|(why, transfers)| (table_error(why), transfers)),
        Err(error) => Err((table_error(error), transfers)),
    });
    let values = match placed {
        Ok(values) => values,
        Err((why, transfers)) => {
            unread(
                endpoint,
                Message {
                    bytes: data,
                    handles: transfers,
                    sender,
                },
            );
            return Err(Undelivered::Refused(why));
        }
    };

    let copied = put_message(process, at, &data, &values, sender, through);
    if let Err(problem) = copied {
        // Taken back and requeued, so a bad buffer loses nothing. If another
        // thread of this process has already closed one of the new handles,
        // the rest stay where they are: that thread has seen them.
        // Taking them back needs a list; with no memory for one they stay,
        // as if that other thread had closed one.
        if let Ok(transfers) = process.with_handles(|table| table.take_many(&values, Rights::NONE))
        {
            unread(
                endpoint,
                Message {
                    bytes: data,
                    handles: transfers,
                    sender,
                },
            );
        }
        return Err(problem);
    }
    Ok(Vec::new())
}

/// Put `message` back at the head of `endpoint`'s queue, or free what it
/// carries if the queue could not grow to take it: the read putting it back
/// was failing anyway.
fn unread(endpoint: &Endpoint, message: ChannelMessage) {
    if let Err(message) = endpoint.unread(message) {
        object::dispose(message.handles.into_iter().map(|(object, _)| object));
    }
}

/// Copy `data` to `at` in the reader's memory, as `through` allows.
fn put_user(process: &Process, at: u64, data: &[u8], through: UserCopy) -> Result<(), Undelivered> {
    match through {
        UserCopy::Faulting => uaccess::copy_to_user(process.own_space(), at, data)
            .map_err(|why| Undelivered::Refused(fault(why))),
        UserCopy::Present => match uaccess::copy_to_user_present(process.own_space(), at, data) {
            Ok(true) => Ok(()),
            Ok(false) => Err(Undelivered::WouldFault),
            Err(why) => Err(Undelivered::Refused(fault(why))),
        },
    }
}

/// A [`ReadActual`], as the bytes a program reads.
fn actual_bytes(bytes: usize, handles: usize) -> [u8; 8] {
    let actual = ReadActual {
        bytes: u32::try_from(bytes).unwrap_or(u32::MAX),
        handles: u32::try_from(handles).unwrap_or(u32::MAX),
    };
    let [b0, b1, b2, b3] = actual.bytes.to_ne_bytes();
    let [h0, h1, h2, h3] = actual.handles.to_ne_bytes();
    [b0, b1, b2, b3, h0, h1, h2, h3]
}

/// The record a delivery writes, as the bytes a program reads: the
/// [`ReadActual`]'s sizes, then, for `channel_read_attested`, the writer's
/// process and job ids from the message's stamp ([`ReadAttested`]). The
/// caller writes the first [`Actual::size`] bytes.
fn record_bytes(
    actual: Actual,
    bytes: usize,
    handles: usize,
    sender: Sender,
) -> [u8; size_of::<ReadAttested>()] {
    let mut record = [0_u8; size_of::<ReadAttested>()];
    let (sizes, writer) = record.split_at_mut(size_of::<ReadActual>());
    sizes.copy_from_slice(&actual_bytes(bytes, handles));
    if actual.attested {
        let (process, job) = writer.split_at_mut(size_of::<u64>());
        process.copy_from_slice(&sender.process().to_ne_bytes());
        job.copy_from_slice(&sender.job().to_ne_bytes());
    }
    record
}

/// Write a [`ReadActual`] to `at`.
fn report_actual(process: &Process, at: u64, bytes: usize, handles: usize) -> Result<(), Errno> {
    uaccess::copy_to_user(process.own_space(), at, &actual_bytes(bytes, handles)).map_err(fault)
}

/// The channel endpoint a handle names, if it carries `needed`.
///
/// The type is checked before the rights, so a VMO handle passed where a
/// channel belongs is `WRONG_TYPE` whatever rights it carries: the more
/// useful of the two answers to whoever made the mistake.
fn channel_in(
    table: &HandleTable,
    channel: Handle,
    needed: Rights,
) -> Result<Arc<Endpoint>, Errno> {
    let (object, rights) = table.get(channel).map_err(table_error)?;
    let Object::Channel(endpoint) = object else {
        return Err(status::WRONG_TYPE);
    };
    if !rights.contains(needed) {
        return Err(status::ACCESS_DENIED);
    }
    Ok(Arc::clone(endpoint))
}

/// The VMO a handle names, if it carries `needed`.
fn vmo_in(table: &HandleTable, vmo: Handle, needed: Rights) -> Result<Arc<Vmo>, Errno> {
    vmo_held(table, vmo, needed).map(|(vmo, _)| vmo)
}

/// [`vmo_in`] for a call that pins: a pager's object or a disk file's is refused
/// `BAD_STATE`, since its pages are its source's to supply and take back
/// (`docs/microkernel/K3.md` §4), and a device's write would mark no page
/// (K3b, ledger 5981 (10)).
pub(crate) fn unpaged_vmo_in(
    table: &HandleTable,
    vmo: Handle,
    needed: Rights,
) -> Result<Arc<Vmo>, Errno> {
    let vmo = vmo_in(table, vmo, needed)?;
    if vmo.tracks_dirty() {
        return Err(status::BAD_STATE);
    }
    Ok(vmo)
}

/// A count from a register, if it is at most `max`.
fn within(count: u64, max: usize) -> Result<usize, Errno> {
    usize::try_from(count)
        .ok()
        .filter(|&count| count <= max)
        .ok_or(status::TOO_BIG)
}

/// A capacity from a register, clamped to what any message can need.
///
/// Clamped rather than refused: offering more room than a message can use is
/// not a mistake, and it bounds nothing this side allocates.
fn capacity(count: u64, max: usize) -> usize {
    usize::try_from(count).map_or(max, |count| count.min(max))
}

/// `count` bytes from the caller's memory.
fn copy_in(process: &Process, at: u64, count: usize) -> Result<Vec<u8>, Errno> {
    let mut data = fallible::try_filled(0_u8, count).map_err(|_| status::NO_MEMORY)?;
    if count > 0 {
        uaccess::copy_from_user(process.own_space(), at, &mut data).map_err(fault)?;
    }
    Ok(data)
}

/// `count` handle values from the caller's memory.
fn copy_in_handles(process: &Process, at: u64, count: usize) -> Result<Vec<Handle>, Errno> {
    let bytes = copy_in(process, at, count * HANDLE_BYTES)?;
    let mut handles = fallible::try_with_capacity(count).map_err(|_| status::NO_MEMORY)?;
    for word in bytes.as_chunks::<HANDLE_BYTES>().0 {
        fallible::push_within(&mut handles, Handle(u32::from_ne_bytes(*word)))
            .map_err(|_| status::INVALID_ARGS)?;
    }
    Ok(handles)
}

/// Handle values as a user buffer holds them.
fn handle_bytes(handles: &[Handle]) -> Result<Vec<u8>, Errno> {
    fallible::try_collect(handles.iter().flat_map(|handle| handle.0.to_ne_bytes()))
        .map_err(|_| status::NO_MEMORY)
}

/// A 64-bit value read through a pointer argument.
fn read_u64(process: &Process, at: u64) -> Result<u64, Errno> {
    let mut word = [0_u8; 8];
    uaccess::copy_from_user(process.own_space(), at, &mut word).map_err(fault)?;
    Ok(u64::from_ne_bytes(word))
}

/// `vmo_create`.
fn vmo_create(process: &Process, bytes: u64) -> Result<usize, Errno> {
    let pages = bytes.div_ceil(PAGE_SIZE);
    if pages > most_vmo_pages() {
        return Err(status::NO_MEMORY);
    }
    let vmo = Vmo::new_anonymous(pages).map_err(|_| status::NO_MEMORY)?;
    vmo.set_creator_level(process.exit().level());
    insert_new(process, Object::Vmo(vmo), Rights::VMO)
}

/// Which way a VMO copy goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Direction {
    /// Out of the VMO, into the caller's buffer.
    Read,
    /// Out of the caller's buffer, into the VMO.
    Write,
}

/// `vmo_read`.
fn vmo_read(process: &Process, vmo: Handle, buffer: Buffer, offset: u64) -> Result<usize, Errno> {
    vmo_copy(process, vmo, buffer, offset, Direction::Read)
}

/// `vmo_write`.
fn vmo_write(process: &Process, vmo: Handle, buffer: Buffer, offset: u64) -> Result<usize, Errno> {
    vmo_copy(process, vmo, buffer, offset, Direction::Write)
}

/// Copy between a VMO and the caller's memory, a page at a time.
///
/// Through a kernel page of scratch rather than frame to user page directly,
/// so the VMO's lock is never held across a user copy — which can fault a
/// page in, and take the address space's lock to do it.
fn vmo_copy(
    process: &Process,
    vmo: Handle,
    buffer: Buffer,
    offset: u64,
    direction: Direction,
) -> Result<usize, Errno> {
    let needed = match direction {
        Direction::Read => Rights::READ,
        Direction::Write => Rights::WRITE,
    };
    let vmo = process.with_handles(|table| vmo_in(table, vmo, needed))?;
    // The copy goes through the kernel's cached view of the frames, which an
    // object shared with a device past the caches, or mapped write-combining
    // by programs (`L.user.133`), must never have lines in.
    if vmo.is_coherent() || vmo.is_combining() {
        return Err(status::BAD_STATE);
    }
    let offset = read_u64(process, offset)?;
    let end = offset
        .checked_add(buffer.count)
        .ok_or(status::INVALID_ARGS)?;
    if end > vmo.len_bytes() || buffer.at.checked_add(buffer.count).is_none() {
        return Err(status::INVALID_ARGS);
    }

    let mut scratch =
        fallible::try_filled(0_u8, PAGE_SIZE as usize).map_err(|_| status::NO_MEMORY)?;
    let mut done = 0_u64;
    while done < buffer.count {
        let at = offset + done;
        let chunk = (PAGE_SIZE - at % PAGE_SIZE).min(buffer.count - done) as usize;
        let slot = scratch.get_mut(..chunk).ok_or(status::INVALID_ARGS)?;
        copy_page(process, &vmo, at, buffer.at + done, slot, direction)?;
        done += chunk as u64;
    }
    Ok(0)
}

/// Copy `slot.len()` bytes between the VMO at byte `at` and the caller's
/// memory at `user`, through `slot`, which lies within one page.
fn copy_page(
    process: &Process,
    vmo: &Vmo,
    at: u64,
    user: u64,
    slot: &mut [u8],
    direction: Direction,
) -> Result<(), Errno> {
    let within = (at % PAGE_SIZE) as usize;
    if let Some(link) = vmo.pager() {
        return copy_paged(process, vmo, link, at, user, slot, direction);
    }
    match direction {
        Direction::Read => {
            vmo.read_page(at / PAGE_SIZE, within, slot)
                .map_err(vmo_error)?;
            uaccess::copy_to_user(process.own_space(), user, slot).map_err(fault)
        }
        Direction::Write => {
            uaccess::copy_from_user(process.own_space(), user, slot).map_err(fault)?;
            vmo.write_page(at / PAGE_SIZE, within, slot)
                .map_err(vmo_error)
        }
    }
}

/// [`copy_page`] for a pager-backed object: an absent page is asked of the
/// pager, a write into a Clean page of a trap-dirty one is asked to be let
/// Dirty, each with the bounded wait of a kernel copy, and the copy is made
/// under the pages lock once the page is there (`docs/microkernel/K3.md`
/// §2.4). A refusal, or a page taken again [`PAGED_TRIES`] times, is
/// `FAULT` (the consultant's Q1, ledger 2858).
fn copy_paged(
    process: &Process,
    vmo: &Vmo,
    link: &PagerLink,
    at: u64,
    user: u64,
    slot: &mut [u8],
    direction: Direction,
) -> Result<(), Errno> {
    let (index, within) = (at / PAGE_SIZE, (at % PAGE_SIZE) as usize);
    let asked = |command| match link.request(vmo, index, command, FaultMode::Copy) {
        Ok(()) => Ok(()),
        Err(Refusal::NoMemory) => Err(status::NO_MEMORY),
        Err(_) => Err(status::FAULT),
    };
    if direction == Direction::Write {
        uaccess::copy_from_user(process.own_space(), user, slot).map_err(fault)?;
    }
    for _ in 0..PAGED_TRIES {
        let wanted = match direction {
            Direction::Read => read_paged(vmo, index, within, slot)?,
            Direction::Write => write_paged(vmo, link, index, within, slot)?,
        };
        let Some(command) = wanted else {
            return match direction {
                Direction::Read => {
                    uaccess::copy_to_user(process.own_space(), user, slot).map_err(fault)
                }
                Direction::Write => Ok(()),
            };
        };
        asked(command)?;
    }
    Err(status::FAULT)
}

/// One try of [`copy_paged`]'s read: `None` once `slot` holds the page's
/// bytes, or the request the page needs first.
fn read_paged(
    vmo: &Vmo,
    index: u64,
    within: usize,
    slot: &mut [u8],
) -> Result<Option<Command>, Errno> {
    let present = vmo.read_present(index, within, slot).map_err(vmo_error)?;
    Ok((!present).then_some(Command::Read))
}

/// One try of [`copy_paged`]'s write: `None` once `slot` is written and its
/// page Dirty, or the request the page needs first.
fn write_paged(
    vmo: &Vmo,
    link: &PagerLink,
    index: u64,
    within: usize,
    slot: &[u8],
) -> Result<Option<Command>, Errno> {
    let written = vmo
        .write_paged(index, within, slot, link.traps_dirty())
        .map_err(vmo_error)?;
    Ok(match written {
        PagedWrite::Done => None,
        PagedWrite::Absent => Some(Command::Read),
        PagedWrite::NeedsDirty => Some(Command::Dirty),
    })
}

/// The pager calls, 0x1074 to 0x1078 (`docs/microkernel/K3.md` §4).
fn pager_call(call: NativeCall, process: &Process, a: &[u64; 6]) -> Result<usize, Errno> {
    match call {
        NativeCall::PagerCreate => pager_create(process, handle(a[0]), a[1], a[2]),
        NativeCall::PagerKeep => pager_keep(process, handle(a[0])),
        NativeCall::PagerTakeUp => pager_take_up(process, handle(a[0]), handle(a[1])),
        NativeCall::PagerCreateVmo => pager_create_vmo(process, handle(a[0]), a[1]),
        NativeCall::PagerSupply => {
            pager_supply(process, handle(a[0]), handle(a[1]), handle(a[2]), a[3])
        }
        NativeCall::PagerOp => pager_op(process, handle(a[0]), handle(a[1]), a[2], a[3]),
        _ => pager_query_dirty(
            process,
            handle(a[0]),
            handle(a[1]),
            a[2],
            buffer(a[3], a[4]),
        ),
    }
}

/// The interrupt calls.
fn interrupt_call(call: NativeCall, process: &Process, a: &[u64; 6]) -> Result<usize, Errno> {
    match call {
        NativeCall::InterruptCreate => interrupt_create(process, handle(a[0]), a[1]),
        NativeCall::InterruptAck => interrupt_ack(process, handle(a[0])),
        _ => interrupt_bind(process, handle(a[0]), handle(a[1]), a[2]),
    }
}

/// How many times [`copy_paged`] asks for a page that is taken again before
/// it can be copied: as often as a fault fills one (`user::space`).
const PAGED_TRIES: usize = 64;

/// The pager `handle` names, if it carries `needed`.
fn pager_in(table: &HandleTable, handle: Handle, needed: Rights) -> Result<Arc<Pager>, Errno> {
    let (object, rights) = table.get(handle).map_err(table_error)?;
    let Object::Pager(pager) = object else {
        return Err(status::WRONG_TYPE);
    };
    if !rights.contains(needed) {
        return Err(status::ACCESS_DENIED);
    }
    Ok(Arc::clone(pager))
}

/// `N` native-endian words from the caller's memory at `at`: a pager call's
/// spec, read whole on every architecture, as `timer_set`'s is.
fn read_words<const N: usize>(process: &Process, at: u64) -> Result<[u64; N], Errno> {
    let mut words = [0_u64; N];
    for (index, word) in words.iter_mut().enumerate() {
        *word = read_u64(process, at.saturating_add(8 * index as u64))?;
    }
    Ok(words)
}

/// `pager_create`: a pager over `port` (WRITE), its faults bounded by the
/// `u64` at `wait_at`.
fn pager_create(
    process: &Process,
    port: Handle,
    wait_at: u64,
    options: u64,
) -> Result<usize, Errno> {
    if options != 0 {
        return Err(status::INVALID_ARGS);
    }
    let port = port_in(process, port, Rights::WRITE)?;
    let wait_ns = read_u64(process, wait_at)?;
    let pager = Pager::new(port, wait_ns, process.exit().level()).map_err(|_| status::NO_MEMORY)?;
    let pager = fallible::try_arc(pager).map_err(|_| status::NO_MEMORY)?;
    insert_new(process, Object::Pager(pager), Rights::PAGER_OBJECT)
}

/// `pager_keep`: the pager's one keeper (`docs/microkernel/K13.md`).
fn pager_keep(process: &Process, pager: Handle) -> Result<usize, Errno> {
    let pager = process.with_handles(|table| pager_in(table, pager, Rights::PAGER))?;
    let keeper = pager
        .keep()
        .map_err(|_| status::NO_MEMORY)?
        .ok_or(status::ALREADY_BOUND)?;
    drop(pager);
    let keeper = fallible::try_arc(keeper).map_err(|_| status::NO_MEMORY)?;
    insert_new(process, Object::PagerKeeper(keeper), Rights::KEEPER)
}

/// `pager_take_up`: a parked pager's handle again, its requests sent to `port`.
/// Audited: it is a grant of authority over the pager's clients.
fn pager_take_up(process: &Process, keeper: Handle, port: Handle) -> Result<usize, Errno> {
    let keeper = process.with_handles(|table| {
        let (object, rights) = table.get(keeper).map_err(table_error)?;
        let Object::PagerKeeper(keeper) = object else {
            return Err(status::WRONG_TYPE);
        };
        if !rights.contains(Rights::MANAGE) {
            return Err(status::ACCESS_DENIED);
        }
        Ok(Arc::clone(keeper))
    })?;
    let port = port_in(process, port, Rights::WRITE)?;
    let pager = keeper.take_up(&port).map_err(|why| match why {
        TakeUpRefused::NotParked => status::BAD_STATE,
        TakeUpRefused::NoMemory => status::NO_MEMORY,
    })?;
    record_rebind(
        audit::Subject::of(process),
        u32::try_from(pager.core().outstanding()).unwrap_or(u32::MAX),
    );
    let pager = fallible::try_arc(pager).map_err(|_| status::NO_MEMORY)?;
    insert_new(process, Object::Pager(pager), Rights::PAGER_OBJECT)
}

/// `pager_create_vmo`: a pager-backed VMO of `pages` pages with `key`.
fn pager_create_vmo(process: &Process, pager: Handle, spec_at: u64) -> Result<usize, Errno> {
    let pager = process.with_handles(|table| pager_in(table, pager, Rights::PAGER))?;
    let [key, pages, options] = read_words::<3>(process, spec_at)?;
    if options & !(PAGER_VMO_TRAP_DIRTY | PAGER_VMO_NO_COPY_WAIT) != 0 || pages == 0 {
        return Err(status::INVALID_ARGS);
    }
    if pages > most_vmo_pages() {
        return Err(status::NO_MEMORY);
    }
    let link = pager
        .core()
        .link(key, options)
        .map_err(|_| status::NO_MEMORY)?;
    // Served at the pager's level, whoever makes the VMO: a job above may hold a
    // lower job's pager, and what it maps is that lower job's to fill.
    let serving = pager.level();
    drop(pager);
    let vmo = Vmo::new_paged(pages, link).map_err(|_| status::NO_MEMORY)?;
    vmo.set_creator_level(process.exit().level());
    vmo.set_pager_level(serving);
    insert_new(process, Object::Vmo(vmo), Rights::VMO)
}

/// A pager, one of its VMOs and the VMO's link to it.
type PagerVmo = (Arc<Pager>, Arc<Vmo>, Arc<PagerLink>);

/// The pager `pager` names (with `PAGER`), the VMO `vmo` names, and its link
/// to that pager: `BAD_STATE` for a VMO that is not this pager's.
fn pager_and_vmo(process: &Process, pager: Handle, vmo: Handle) -> Result<PagerVmo, Errno> {
    let (pager, vmo) = process.with_handles(|table| {
        Ok((
            pager_in(table, pager, Rights::PAGER)?,
            vmo_in(table, vmo, Rights::NONE)?,
        ))
    })?;
    let link = vmo
        .pager()
        .filter(|link| pager.core().serves(link))
        .map(Arc::clone)
        .ok_or(status::BAD_STATE)?;
    Ok((pager, vmo, link))
}

/// A byte range of `vmo` as its first page and page count: both
/// page-aligned, not empty, inside the object.
fn page_range(vmo: &Vmo, offset: u64, length: u64) -> Result<(u64, u64), Errno> {
    if length == 0
        || !offset.is_multiple_of(PAGE_SIZE)
        || !length.is_multiple_of(PAGE_SIZE)
        || offset
            .checked_add(length)
            .is_none_or(|end| end > vmo.len_bytes())
    {
        return Err(status::INVALID_ARGS);
    }
    Ok((offset / PAGE_SIZE, length / PAGE_SIZE))
}

/// `pager_supply` (`docs/microkernel/K3.md` §2.7).
fn pager_supply(
    process: &Process,
    pager: Handle,
    vmo: Handle,
    aux: Handle,
    spec_at: u64,
) -> Result<usize, Errno> {
    let (pager, vmo, link) = pager_and_vmo(process, pager, vmo)?;
    let aux = process.with_handles(|table| vmo_in(table, aux, Rights::READ | Rights::WRITE))?;
    let [offset, length, aux_offset, options] = read_words::<4>(process, spec_at)?;
    if options != 0 || !aux_offset.is_multiple_of(PAGE_SIZE) {
        return Err(status::INVALID_ARGS);
    }
    let (first, count) = page_range(&vmo, offset, length)?;
    if !aux.is_anonymous() || link.is_gone() {
        return Err(status::BAD_STATE);
    }
    let _ = vmo
        .supply_from(&aux, aux_offset / PAGE_SIZE, first, count)
        .map_err(|why| match why {
            SupplyError::BadAux => status::BAD_STATE,
            SupplyError::Range => status::INVALID_ARGS,
            SupplyError::NoMemory => status::NO_MEMORY,
        })?;
    let _ = link.supplied(first, count);
    drop(pager);
    Ok(0)
}

/// `pager_op` (`docs/microkernel/K3.md` §2.5, §2.8).
fn pager_op(
    process: &Process,
    pager: Handle,
    vmo: Handle,
    op: u64,
    spec_at: u64,
) -> Result<usize, Errno> {
    let (pager, vmo, link) = pager_and_vmo(process, pager, vmo)?;
    let [offset, length, value, request] = read_words::<4>(process, spec_at)?;
    if op == PAGER_OP_DETACH {
        link.detach();
        drop(pager);
        return Ok(0);
    }
    let range = page_range(&vmo, offset, length)?;
    let done = if op == PAGER_OP_FAIL {
        pager_fail(&link, range, value, request)
    } else if value != 0 || request != 0 {
        Err(status::INVALID_ARGS)
    } else {
        pager_page_op(&vmo, &link, op, range)
    };
    drop(pager);
    done.map(|()| 0)
}

/// `PAGER_OP_FAIL` over `(first, count)`: `EIO` or `ENOSPC`, of every request
/// or of the one named.
fn pager_fail(
    link: &PagerLink,
    (first, count): (u64, u64),
    value: u64,
    request: u64,
) -> Result<(), Errno> {
    let errno = match value {
        5 => Errno::EIO,
        28 => Errno::ENOSPC,
        _ => return Err(status::INVALID_ARGS),
    };
    let _ = link.fail(first, count, errno, request);
    Ok(())
}

/// Every `pager_op` but `FAIL` and `DETACH`, over `(first, count)`.
fn pager_page_op(
    vmo: &Vmo,
    link: &PagerLink,
    op: u64,
    (first, count): (u64, u64),
) -> Result<(), Errno> {
    match op {
        PAGER_OP_DIRTY => match vmo.dirty_range(first, count) {
            Ok(true) => {
                let _ = link.dirtied(first, count);
                Ok(())
            }
            Ok(false) => Err(status::BAD_STATE),
            Err(_) => Err(status::NO_MEMORY),
        },
        PAGER_OP_WRITEBACK_BEGIN => {
            let _ = vmo.writeback_begin(first, count);
            Ok(())
        }
        PAGER_OP_WRITEBACK_END => {
            let _ = vmo.writeback_end(first, count);
            Ok(())
        }
        PAGER_OP_DECOMMIT => vmo
            .decommit_clean(first, count)
            .map(|_| ())
            .map_err(|_| status::NO_MEMORY),
        _ => Err(status::INVALID_ARGS),
    }
}

/// `pager_query_dirty`: the Dirty and awaiting-clean runs of a range, as
/// `DirtyRange` records into `out`.
fn pager_query_dirty(
    process: &Process,
    pager: Handle,
    vmo: Handle,
    range_at: u64,
    out: Buffer,
) -> Result<usize, Errno> {
    let (pager, vmo, _) = pager_and_vmo(process, pager, vmo)?;
    drop(pager);
    let [offset, length] = read_words::<2>(process, range_at)?;
    let (first, count) = page_range(&vmo, offset, length)?;
    let room = usize::try_from(out.count).unwrap_or(usize::MAX);
    let (runs, more) = vmo
        .dirty_runs(first, count, room)
        .map_err(|_| status::NO_MEMORY)?;
    for (at, &(start, pages, state)) in runs.iter().enumerate() {
        let code = match state {
            PageState::AwaitingClean => DIRTY_STATE_AWAITING_CLEAN,
            _ => DIRTY_STATE_DIRTY,
        };
        let mut record = [0_u8; 24];
        for (bytes, word) in record.as_chunks_mut::<8>().0.iter_mut().zip([
            start * PAGE_SIZE,
            pages * PAGE_SIZE,
            code,
        ]) {
            bytes.copy_from_slice(&word.to_ne_bytes());
        }
        let to = out.at.saturating_add(24 * at as u64);
        uaccess::copy_to_user(process.own_space(), to, &record).map_err(fault)?;
    }
    if more {
        return Err(status::BUFFER_TOO_SMALL);
    }
    Ok(runs.len())
}

/// The status a VMO refusal travels as.
pub(crate) fn vmo_error(error: VmoError) -> Errno {
    match error {
        VmoError::OutOfRange { .. } => status::INVALID_ARGS,
        VmoError::OutOfMemory => status::NO_MEMORY,
        // Only `Vmo::read_present` answers it, which no native call reaches.
        VmoError::Poisoned(_) => status::FAULT,
        VmoError::Sealed => status::BAD_STATE,
    }
}

/// `vmo_get_size`.
fn vmo_get_size(process: &Process, vmo: Handle, out: u64) -> Result<usize, Errno> {
    let vmo = process.with_handles(|table| vmo_in(table, vmo, Rights::NONE))?;
    uaccess::copy_to_user(process.own_space(), out, &vmo.len_bytes().to_ne_bytes())
        .map_err(fault)?;
    Ok(0)
}

/// Open a handle to a new object, or free the object if there is no room.
pub fn insert_new(process: &Process, object: Object, rights: Rights) -> Result<usize, Errno> {
    // FALLIBLE: the handle table's reserve refuses with `TableError::NoMemory`.
    let placed = process.with_handles(|table| match table.reserve(1) {
        Ok(()) => table
            // FALLIBLE: the handle table's insert hands the object back.
            .insert(object, rights)
            .map_err(|object| (status::NO_HANDLES, object)),
        Err(error) => Err((table_error(error), object)),
    });
    match placed {
        Ok(handle) => Ok(returned(handle)),
        Err((why, object)) => {
            object::dispose([object]);
            Err(why)
        }
    }
}

fn waitable_object(process: &Process, handle: Handle) -> Result<Object, Errno> {
    process.with_handles(|table| {
        let (object, rights) = table.get(handle).map_err(table_error)?;
        if !rights.contains(Rights::WAIT) {
            return Err(status::ACCESS_DENIED);
        }
        Ok(object.clone())
    })
}

/// Only trust notifications for the signal transitions accounted for here.
fn waits_on_notifications(object: &Object, wanted: Signals) -> bool {
    // ThreadRef::mark_ended publishes the level with Release before
    // waking this queue. has_ended uses Acquire on the listed recheck.
    if matches!(object, Object::Thread(_)) {
        return wanted == Signals::TERMINATED;
    }
    // A writer publishes under the inbox lock. Drop sets the peer-closed
    // flag before waking this queue. signals() takes the lock and reads the
    // flag with acquire ordering. Direct delivery cannot bypass
    // a listed reader (channel::sendable). A kill or exec posts END,
    // paired with the fence in wait_trusting_until, as in port_wait.
    // An unlisted waiter still rechecks on allocation failure (F-23).
    let inputs = Signals::READABLE | Signals::PEER_CLOSED;
    matches!(object, Object::Channel(_))
        && wanted != Signals::NONE
        && wanted.intersection(inputs) == wanted
}

/// `object_wait_one`.
///
/// Levels, not events: a signal already asserted ends the wait at once, which
/// is what lets a program look, find nothing, and wait, without losing a
/// message that arrived in between.
///
/// The wait also ends if the calling process is killed. `process::kill` wakes
/// the task, but a wait with a condition of its own would go back to sleep and
/// sleep out its deadline first; so the condition includes it, and the call
/// then answers `EINTR`, which no program sees — its task ends on the way back
/// to user mode.
fn object_wait_one(
    caller: &dyn Host,
    handle: Handle,
    signals: u64,
    deadline_at: u64,
    observed_at: u64,
) -> Result<usize, Errno> {
    let process = caller.core();
    let wanted = Signals::from_register(signals).ok_or(status::INVALID_ARGS)?;
    let object = waitable_object(process, handle)?;
    let deadline = address_deadline(process, deadline_at)?.unwrap_or(u64::MAX);
    let notified = waits_on_notifications(&object, wanted);
    let leaving = || must_leave(caller) || (notified && crate::sched::work::own_end());
    let ready = || object.signals().intersects(wanted) || leaving();
    let satisfied = if notified {
        object.waiters().wait_trusting_until(ready, deadline)
    } else {
        object.waiters().wait_until_deadline(ready, deadline)
    };
    let observed = object.signals();
    object::dispose([object]);

    if observed_at != 0 {
        uaccess::copy_to_user(process.own_space(), observed_at, &observed.0.to_ne_bytes())
            .map_err(fault)?;
    }
    if leaving() {
        return Err(Errno::EINTR);
    }
    if satisfied {
        Ok(0)
    } else {
        Err(status::TIMED_OUT)
    }
}

/// The job a handle names, if it carries `needed`.
fn job_in(process: &Process, job: Handle, needed: Rights) -> Result<Arc<Job>, Errno> {
    job_and_rights_in(process, job, needed).map(|(job, _)| job)
}

/// [`job_in`], and the rights the handle carries.
fn job_and_rights_in(
    process: &Process,
    job: Handle,
    needed: Rights,
) -> Result<(Arc<Job>, Rights), Errno> {
    process.with_handles(|table| {
        let (object, rights) = table.get(job).map_err(table_error)?;
        let Object::Job(job) = object else {
            return Err(status::WRONG_TYPE);
        };
        if !rights.contains(needed) {
            return Err(status::ACCESS_DENIED);
        }
        Ok((Arc::clone(job), rights))
    })
}

/// Whether `process` may put work into `job` through a handle carrying
/// `rights` (`docs/microkernel/K12.md` §2.6, ledger 2550 (2)): a job that
/// draws from a reservation takes new processes and jobs only from inside
/// the reserved subtree, or through a handle with [`Rights::RESERVE`], so
/// nothing from outside draws from the promise.
fn may_put_work(process: &Process, job: &Job, rights: Rights) -> Result<(), Errno> {
    if rights.contains(Rights::RESERVE) || job.admits_work_from(&process.job()) {
        Ok(())
    } else {
        Err(status::ACCESS_DENIED)
    }
}

/// The calls on a job and on the processes made in one -- an exception
/// channel's attach to either, and the calls on the faults it reports,
/// among them (`docs/microkernel/K4.md`) -- and on the charging of a job by
/// ticket (`charge_ticket`), which `dispatch` hands on as one.
fn job_call(call: NativeCall, caller: &dyn Host, a: &[u64; 6]) -> Result<usize, Errno> {
    let [first, second, third, fourth, ..] = *a;
    let process = caller.core();
    match call {
        NativeCall::JobCreate => job_create(process, handle(first), second),
        NativeCall::JobKill => job_kill(process, handle(first)),
        NativeCall::JobSetLimit => job_set_limit(process, handle(first), second, third),
        NativeCall::JobGetQuota => job_get_quota(process, handle(first), second, third),
        #[cfg(not(ferrix_personality = "user"))]
        NativeCall::ProcessCreate => process_create(
            caller,
            handle(first),
            handle(second),
            Buffer {
                at: third,
                count: fourth,
            },
        ),
        #[cfg(not(ferrix_personality = "user"))]
        NativeCall::ProcessStart => process_start(process, handle(first), handle(second)),
        NativeCall::ProcessMake => process_make(
            caller,
            handle(first),
            Buffer {
                at: second,
                count: third,
            },
        ),
        NativeCall::ProcessRun => process_run(process, a),
        NativeCall::ExceptionChannelCreate => {
            exception_channel_create(process, handle(first), second, third)
        }
        NativeCall::ExceptionState => {
            exception_state(process, handle(first), second, third, fourth)
        }
        NativeCall::ExceptionResolve => exception_resolve(process, handle(first), second),
        NativeCall::ChargeTicket => {
            charge_ticket(process, first, handle(second), ticket_id(*a), a[4])
        }
        _ => Err(Errno::ENOSYS),
    }
}

/// The calls on a device node -- what it is, its apertures, its
/// configuration space, its quiesce, its clock and its limits -- and on the I/O mappings
/// made from one, which `dispatch` hands on as one.
fn device_call(call: NativeCall, process: &Process, a: &[u64; 6]) -> Result<usize, Errno> {
    let [first, second, third, fourth, ..] = *a;
    let device = handle(first);
    match call {
        NativeCall::IoMappingCreate => io_mapping_create(process, device, second),
        NativeCall::IoMappingMap => io_mapping_map(process, device, second, false),
        NativeCall::IoMappingMapCombining => io_mapping_map(process, device, second, true),
        NativeCall::DeviceInfo => device_info(process, device, second),
        NativeCall::DeviceAperture => device_aperture(process, device, second, third),
        NativeCall::DeviceConfigRead => device_config_read(process, device, second, third, fourth),
        NativeCall::DeviceConfigWrite => {
            device_config_write(process, device, second, third, fourth)
        }
        NativeCall::DeviceQuiesce => device_quiesce(process, device),
        NativeCall::DeviceClock => device_clock(process, device, second, third),
        NativeCall::DeviceSetLimit => device_set_limit(process, device, second, third),
        NativeCall::DeviceGetLimit => device_get_limit(process, device, second),
        NativeCall::DeviceIsolation => device_isolation(process, device),
        NativeCall::DeviceBindDomain => device_bind_domain(process, device),
        #[cfg(ferrix_personality = "user")]
        NativeCall::DeviceServed => device_served(process, device),
        #[cfg(ferrix_personality = "user")]
        NativeCall::VmoHold => vmo_hold(process, device),
        _ => power_call(call, process, a),
    }
}

/// `job_create`.
fn job_create(process: &Process, parent: Handle, options: u64) -> Result<usize, Errno> {
    let level_asked = job_level_asked(options)?;
    if options & !(JOB_SPECULATION_DOMAIN | JOB_SEALED | types::JOB_MEASURED | JOB_LEVEL_BITS) != 0
    {
        return Err(status::INVALID_ARGS);
    }
    // MANAGE on the parent is the authority both to make a job and to make
    // it one speculation domain (`docs/OPAQUE-KERNEL.md` §9.2): checked
    // before anything is made, so a refusal marks nothing.
    let (parent, held) = job_and_rights_in(process, parent, Rights::MANAGE)?;
    may_put_work(process, &parent, held)?;
    let domain = options & JOB_SPECULATION_DOMAIN != 0;
    let sealed = options & JOB_SEALED != 0;
    let made = match level_asked {
        Some(level) if level > parent.level() => {
            record_level(
                process,
                audit::target::JOB,
                parent.id(),
                level,
                parent.level(),
            );
            return Err(status::ACCESS_DENIED);
        }
        Some(level) => parent.new_child_at(domain, sealed, level),
        None => parent.new_child_as(domain, sealed),
    };
    let child = made.map_err(|why| match why {
        job::JobError::NoMemory => status::NO_MEMORY,
        _ => status::BAD_STATE,
    })?;
    if options & types::JOB_MEASURED != 0 {
        child.make_measured();
    }
    if domain {
        let (parent_id, domain) = (parent.id(), child.domain());
        audit::record(
            audit::DOMAIN,
            audit::Outcome::Done,
            0,
            audit::Subject::of(process),
            audit::Target {
                kind: audit::target::JOB,
                id: child.id(),
            },
            [parent_id as u32, (parent_id >> 32) as u32, domain as u32],
        );
    }
    // `RESERVE` only from a handle that has it (`L.object.221`).
    let rights = Rights(Rights::JOB_CREATED.0 | (held.0 & Rights::RESERVE.0));
    insert_new(process, Object::Job(child), rights)
}

/// `job_kill`.
///
/// Answers even when the caller is inside the job it kills: the kill ends the
/// caller's own process too, and its task stops on the way back to user mode
/// rather than here, with nothing held.
fn job_kill(process: &Process, job: Handle) -> Result<usize, Errno> {
    let job = job_in(process, job, Rights::MANAGE)?;
    let ended = job
        .kill(job::KILLED_STATUS)
        .map_err(|_| status::NO_MEMORY)?;
    audit::ended(
        audit::JOB_KILLED,
        audit::Subject::of(process),
        audit::Target {
            kind: audit::target::JOB,
            id: job.id(),
        },
        [u32::try_from(ended).unwrap_or(u32::MAX), 0, 0],
    );
    Ok(0)
}

/// What `job_set_limit` and `job_get_quota` name by `resource`: a quota, or
/// the processor weight.
enum Limited {
    /// A resource the job is charged for.
    Quota(Resource),
    /// `cpu.weight`.
    Weight,
    /// The job's reservation (`docs/microkernel/K12.md`).
    Reserve,
    /// The job tree's rate on the debug log (NS-12).
    DebugRate,
}

/// The limits `job_set_limit` sets by calls of their own: the reservation (K12) and the
/// debug-log rate (NS-12); `None` for the rest.
fn set_apart(
    process: &Process,
    job: Handle,
    limited: &Limited,
    at: u64,
) -> Option<Result<usize, Errno>> {
    match limited {
        Limited::Reserve => Some(job_reserve(process, job, at)),
        Limited::DebugRate => Some(job_debug_rate(process, job, at)),
        Limited::Quota(_) | Limited::Weight => None,
    }
}

/// `job_set_limit` of [`types::JOB_DEBUG_RATE`] (NS-12, L.object.401): the job tree's rate
/// on the debug log, set once and then only lowered, at most
/// [`types::SERVICE_LOG_RATE_MAX`]; `BAD_STATE` for a raise, `INVALID_ARGS` for zero or past
/// the most. A kernel without the debug log (`personality=linux`) has none to set.
fn job_debug_rate(process: &Process, job: Handle, at: u64) -> Result<usize, Errno> {
    let job = job_in(process, job, Rights::SET_LIMIT)?;
    let rate = read_u64(process, at)?;
    if rate == 0 || rate > types::SERVICE_LOG_RATE_MAX {
        return Err(status::INVALID_ARGS);
    }
    #[cfg(ferrix_personality = "user")]
    {
        // Only the manager rates a job, a service unit's own (ledger 11694 J1): a job with
        // a rated job above it is inside a service, and a rate of its own would give a
        // unit's child a second bucket.
        let inside_a_service = job
            .parent()
            .cloned()
            .and_then(object::process::rated_job)
            .is_some();
        if inside_a_service {
            return Err(status::BAD_STATE);
        }
        if job.debug_rate().set(rate) {
            Ok(0)
        } else {
            Err(status::BAD_STATE)
        }
    }
    #[cfg(not(ferrix_personality = "user"))]
    {
        let _ = job;
        Err(status::NOT_SUPPORTED)
    }
}

/// The resource a register names.
fn limited(resource: u64) -> Result<Limited, Errno> {
    match resource {
        types::JOB_MEMORY => Ok(Limited::Quota(Resource::Memory)),
        types::JOB_OBJECTS => Ok(Limited::Quota(Resource::Objects)),
        types::JOB_TASKS => Ok(Limited::Quota(Resource::Tasks)),
        types::JOB_CPU_WEIGHT => Ok(Limited::Weight),
        types::JOB_RESERVE => Ok(Limited::Reserve),
        types::JOB_DEBUG_RATE => Ok(Limited::DebugRate),
        _ => Err(status::INVALID_ARGS),
    }
}

/// `job_set_limit`: on a handle with [`Rights::SET_LIMIT`], not only
/// [`Rights::MANAGE`], so a delegated cgroup's own limits stay its
/// delegator's (`docs/CGROUPS.md` §5).
fn job_set_limit(process: &Process, job: Handle, resource: u64, at: u64) -> Result<usize, Errno> {
    let limited = limited(resource)?;
    if let Some(answer) = set_apart(process, job, &limited, at) {
        return answer;
    }
    let job = job_in(process, job, Rights::SET_LIMIT)?;
    let limit = read_u64(process, at)?;
    let number = match limited {
        Limited::Quota(resource) => audit::resource_number(resource),
        _ => ferrix_audit::resource::CPU_WEIGHT,
    };
    let set = match limited {
        Limited::Quota(Resource::Memory) => job.set_limit(
            Resource::Memory,
            // Whole pages, as `memory.max` keeps it.
            if limit == types::UNLIMITED {
                quota::UNLIMITED
            } else {
                limit - limit % PAGE_SIZE
            },
        ),
        Limited::Quota(resource) => job.set_limit(resource, limit),
        Limited::Reserve | Limited::DebugRate => false,
        Limited::Weight => {
            let weight = u32::try_from(limit)
                .ok()
                .filter(|weight| (quota::MIN_WEIGHT..=quota::MAX_WEIGHT).contains(weight))
                .ok_or(status::INVALID_ARGS)?;
            // As cgroupfs refuses `cpu.weight` while `cpu.idle` is set
            // (`docs/CGROUPS.md` §12): a weight set now would be lost when
            // the job is let off, which puts it at 100.
            if job.cpu_idle() {
                return Err(status::BAD_STATE);
            }
            job.set_cpu_weight(weight)
        }
    };
    if !set {
        return Err(status::BAD_STATE);
    }
    audit::limit_set(
        audit::LIMIT_SET,
        audit::Subject::of(process),
        job.id(),
        number,
        limit,
    );
    Ok(0)
}

/// `job_set_limit` with `JOB_RESERVE`: the job's reservation, in whole
/// pages, on a handle with [`Rights::RESERVE`] (`L.object.221`). Refused
/// `BAD_STATE` by a rule of `docs/microkernel/K12.md` §2.6 or on a
/// reservation the kernel made (`L.object.350`), `LIMIT_REACHED` with every
/// reservation bound, and `NO_MEMORY` when the free frames do not
/// cover it; each with nothing changed.
fn job_reserve(process: &Process, job: Handle, at: u64) -> Result<usize, Errno> {
    let job = job_in(process, job, Rights::RESERVE)?;
    let bytes = read_u64(process, at)?;
    if bytes == types::UNLIMITED {
        return Err(status::INVALID_ARGS);
    }
    let bytes = bytes - bytes % PAGE_SIZE;
    match job.set_reservation_by_call(bytes) {
        Ok(()) => {
            audit::limit_set(
                audit::LIMIT_SET,
                audit::Subject::of(process),
                job.id(),
                ferrix_audit::resource::RESERVE,
                bytes,
            );
            Ok(0)
        }
        Err(quota::ReserveError::Rule) => Err(status::BAD_STATE),
        Err(quota::ReserveError::NoEntry) => Err(status::LIMIT_REACHED),
        Err(quota::ReserveError::Short(short)) => {
            audit::reservation_refused(
                audit::Subject::of(process),
                job.id(),
                bytes,
                bytes.saturating_sub(short.saturating_mul(PAGE_SIZE)),
            );
            Err(status::NO_MEMORY)
        }
    }
}

/// A job's rate on the debug log (NS-12): zero when none is set, or on a kernel with no
/// debug log.
fn debug_rate_of(job: &Job) -> u64 {
    #[cfg(ferrix_personality = "user")]
    {
        job.debug_rate().rate()
    }
    #[cfg(not(ferrix_personality = "user"))]
    {
        let _ = job;
        0
    }
}

/// `job_get_quota`. A job with `cpu.idle` set reads the weight it keeps for
/// when it is let off, where its `cpu.weight` file reads 1.
fn job_get_quota(process: &Process, job: Handle, resource: u64, out: u64) -> Result<usize, Errno> {
    let job = job_in(process, job, Rights::WAIT)?;
    let [used, limit, refused] = match limited(resource)? {
        Limited::Weight => [0, u64::from(job.cpu_weight()), 0],
        // Its rate on the debug log, zero when none is set (NS-12).
        Limited::DebugRate => [0, debug_rate_of(&job), 0],
        // Its size, what is drawn from it, and the admissions refused it
        // (`L.object.224`).
        Limited::Reserve => job
            .reservation()
            .map_or([0, 0, 0], |usage| [usage.limit, usage.used, usage.refused]),
        Limited::Quota(resource) => {
            let usage = job.usage(resource).unwrap_or(Usage {
                used: 0,
                limit: quota::UNLIMITED,
                refused: 0,
            });
            [usage.used, usage.limit, usage.refused]
        }
    };
    let mut bytes = [0u8; 24];
    for (chunk, value) in bytes
        .as_chunks_mut::<8>()
        .0
        .iter_mut()
        .zip([used, limit, refused])
    {
        chunk.copy_from_slice(&value.to_ne_bytes());
    }
    uaccess::copy_to_user(process.own_space(), out, &bytes).map_err(fault)?;
    Ok(0)
}

/// `audit_read`: copy records of an audit ring to the holder of the audit
/// record's handle (`docs/certification/AUDIT.md` §4). The records are read
/// under the ring's leaf lock into a buffer of the kernel's, and copied out
/// after it is let go; the cursor comes in, and goes back out, in the
/// answer's second word, so it is 64 bits on every architecture. A count
/// of zero reads nothing and answers the cursor it was given.
fn audit_read(
    process: &Process,
    handle: Handle,
    which: u64,
    buffer: u64,
    count: u64,
    answer: u64,
) -> Result<usize, Errno> {
    let which = audit_ring(process, handle, which)?;
    let mut words = [0_u8; types::AUDIT_ANSWER_WORDS * 8];
    uaccess::copy_from_user(process.own_space(), answer, &mut words).map_err(fault)?;
    let from = words
        .get(8..16)
        .and_then(|bytes| <[u8; 8]>::try_from(bytes).ok())
        .map_or(0, u64::from_ne_bytes);
    let count = usize::try_from(count.min(nr::AUDIT_READ_MAX)).unwrap_or(0);
    let read = if count == 0 {
        audit::Read {
            copied: 0,
            next: from,
            lost: 0,
            id: audit::id(),
        }
    } else {
        copy_records(process, which, from, buffer, count)?
    };
    let told = [
        read.copied as u64,
        read.next,
        read.lost,
        read.id as u64,
        (read.id >> 64) as u64,
    ];
    for (chunk, value) in words.as_chunks_mut::<8>().0.iter_mut().zip(told) {
        chunk.copy_from_slice(&value.to_ne_bytes());
    }
    uaccess::copy_to_user(process.own_space(), answer, &words).map_err(fault)?;
    Ok(0)
}

/// `cpu_service(token, cpu, in_service)`: take processor `cpu` out of
/// service or bring it back, through the processor service token with
/// `MANAGE` -- lode's door (`docs/CORE-QUARANTINE.md` §4), ending in the
/// same function as root's `cpuN/online`.
fn cpu_service(process: &Process, token: Handle, cpu: u64, wanted: u64) -> Result<usize, Errno> {
    process.with_handles(|table| match table.get(token) {
        Ok((Object::CpuService, rights)) if rights.contains(Rights::MANAGE) => Ok(()),
        Ok((Object::CpuService, _)) => Err(status::ACCESS_DENIED),
        Ok(_) => Err(status::WRONG_TYPE),
        Err(_) => Err(status::BAD_HANDLE),
    })?;
    let cpu = usize::try_from(cpu)
        .ok()
        .filter(|&cpu| cpu < crate::smp::count())
        .ok_or(status::INVALID_ARGS)?;
    let wanted = match wanted {
        0 => false,
        1 => true,
        _ => return Err(status::INVALID_ARGS),
    };
    use crate::smp::service::{self, Door};
    service::set_in_service(cpu, wanted, Door::Lode, audit::Subject::of(process))
        .map(|()| 0)
        .map_err(service_status)
}

/// `memory_scrub(token, budget, answer)`: test up to `budget` free frames
/// with the RAM scrubber through the memory scrub token with `MANAGE`
/// (`docs/RAM-SCRUBBER.md` §4), and copy what the batch did to `answer`.
fn memory_scrub(
    process: &Process,
    token: Handle,
    budget: u64,
    answer: u64,
) -> Result<usize, Errno> {
    use crate::mm::scrub::{self, Refusal};
    process.with_handles(|table| match table.get(token) {
        Ok((Object::MemoryScrub, rights)) if rights.contains(Rights::MANAGE) => Ok(()),
        Ok((Object::MemoryScrub, _)) => Err(status::ACCESS_DENIED),
        Ok(_) => Err(status::WRONG_TYPE),
        Err(_) => Err(status::BAD_HANDLE),
    })?;
    let budget = u32::try_from(budget).map_err(|_| status::INVALID_ARGS)?;
    let batch = scrub::test_batch(budget).map_err(|refusal| match refusal {
        Refusal::Budget => status::INVALID_ARGS,
        Refusal::StandsDown => status::WRONG_TYPE,
        Refusal::Busy => status::SHOULD_WAIT,
    })?;
    let told = [
        u64::from(batch.tested),
        u64::from(batch.suspects),
        u64::from(batch.bad),
        u64::from(batch.retired),
        u64::from(batch.held),
        u64::from(batch.sweeps),
        u64::from(batch.stopped),
    ];
    let mut words = [0u8; types::MEMORY_SCRUB_ANSWER_WORDS * 8];
    for (chunk, value) in words.as_chunks_mut::<8>().0.iter_mut().zip(told) {
        chunk.copy_from_slice(&value.to_ne_bytes());
    }
    uaccess::copy_to_user(process.own_space(), answer, &words).map_err(fault)?;
    Ok(0)
}

/// What `cpu_service` answers for each refusal.
const fn service_status(refusal: crate::smp::service::Refusal) -> Errno {
    use crate::smp::service::Refusal;
    match refusal {
        Refusal::NoSuchProcessor => status::INVALID_ARGS,
        Refusal::Unsupported => status::WRONG_TYPE,
        Refusal::Scheduler(crate::sched::ServiceRefusal::TimedOut) => status::TIMED_OUT,
        Refusal::Interrupts | Refusal::Scheduler(_) => status::BAD_STATE,
    }
}

/// The ring `which` names, if `handle` is the audit record's with `READ`.
fn audit_ring(process: &Process, handle: Handle, which: u64) -> Result<audit::Which, Errno> {
    process.with_handles(|table| match table.get(handle) {
        Ok((Object::Audit, rights)) if rights.contains(Rights::READ) => Ok(()),
        Ok((Object::Audit, _)) => Err(status::ACCESS_DENIED),
        Ok(_) => Err(status::WRONG_TYPE),
        Err(_) => Err(status::BAD_HANDLE),
    })?;
    match which {
        types::AUDIT_HIGH => Ok(audit::Which::High),
        types::AUDIT_REFUSALS => Ok(audit::Which::Refusals),
        types::AUDIT_BOOT => Ok(audit::Which::Boot),
        _ => Err(status::INVALID_ARGS),
    }
}

/// Read up to `count` records of `which` from `from` into a buffer of the
/// kernel's, under the ring's lock, and copy them to `buffer` after it.
fn copy_records(
    process: &Process,
    which: audit::Which,
    from: u64,
    buffer: u64,
    count: usize,
) -> Result<audit::Read, Errno> {
    let mut records =
        fallible::try_filled(audit::Record::EMPTY, count).map_err(|_| status::NO_MEMORY)?;
    let read = audit::read(which, from, &mut records);
    let mut at = buffer;
    for record in records.iter().take(read.copied) {
        uaccess::copy_to_user(process.own_space(), at, &record.to_bytes()).map_err(fault)?;
        at = at.wrapping_add(ferrix_audit::RECORD_BYTES as u64);
    }
    // Only once every record is out: a copy that faulted gave the reader
    // none of them, and the power action must still print them as unread.
    if which == audit::Which::High {
        audit::read_through(read.next);
    }
    Ok(read)
}

/// The largest ELF image `process_create` reads out of a VMO: sixteen
/// mebibytes, copied into the kernel's own memory before it is loaded.
const MAX_IMAGE_BYTES: u64 = 16 << 20;

#[cfg(not(ferrix_shape = "micro"))]
/// `process_create`.
///
/// The image is read out of the VMO into kernel memory and loaded from there,
/// so the new process's code is ordinary memory of its own and no VMO is ever
/// mapped executable. The process is in `job` before the caller hears of it,
/// so a kill of the job reaches a process that was never started. It runs as
/// its creator, the `caller`, runs ([`LoadNative`]).
#[cfg(not(ferrix_personality = "user"))]
fn process_create(
    caller: &dyn Host,
    job: Handle,
    image: Handle,
    name: Buffer,
) -> Result<usize, Errno> {
    let process = caller.core();
    let (job, held) = job_and_rights_in(process, job, Rights::MANAGE)?;
    if !process.job().may_start_in(&job, true) {
        return Err(status::ACCESS_DENIED);
    }
    may_put_work(process, &job, held)?;
    let vmo = process.with_handles(|table| vmo_in(table, image, Rights::READ))?;
    // A measured job runs only a sealed image, and its digest is what the new
    // process carries (`docs/microkernel/K14.md` §3).
    let measured = job.measured();
    let digest = vmo.digest();
    if measured && digest.is_none() {
        return Err(unmeasured(process, NativeCall::ProcessCreate));
    }
    let name_len = usize::try_from(name.count)
        .ok()
        .filter(|&count| count <= nr::PROCESS_NAME_MAX)
        .ok_or(status::INVALID_ARGS)?;
    let name = copy_in(process, name.at, name_len)?;
    let processes = processes().ok_or(Errno::ENOSYS)?;
    let image = image_bytes(&vmo)?;
    // The child's first memory is its job's, not the caller's: loaded as a
    // task of that job, so a limit there bounds it (`object::quota`).
    let own = crate::sched::running_group();
    crate::sched::set_current_group(job.quota_index());
    let loaded = (processes.load)(Some(caller), &image, &name);
    crate::sched::set_current_group(own);
    let child = loaded?;
    drop(image);
    new_process_handle(process, &job, child, digest)
}

/// Put `child`, just made, in `job`, and answer a handle to it: what
/// `process_create` and `process_make` end with. The process is in `job` before
/// the caller hears of it, so a kill of the job reaches one never started. In a
/// measured job its space is measured before anyone can map into it, with `digest`,
/// the sealed image `process_create` loaded, recorded (`docs/microkernel/K14.md` §3);
/// `process_make` has none, and each sealed map records its own.
fn new_process_handle(
    process: &Process,
    job: &Arc<Job>,
    child: Arc<dyn Host>,
    digest: Option<[u8; 32]>,
) -> Result<usize, Errno> {
    if let Err(why) = child.core().move_new_to(job) {
        // A killed job takes nothing new, and one at its task limit no more
        // tasks. What was made is ended here, in the caller's task, where a
        // kill may run.
        child.kill(job::KILLED_STATUS);
        return Err(match why {
            job::JobError::Limited => status::SHOULD_WAIT,
            _ => status::BAD_STATE,
        });
    }
    // Made by something that does not pass, it never does (K14 §5, G.1).
    if !process.own_space().passes() {
        child.core().own_space().taint();
    }
    if job.measured() {
        let space = child.core().own_space();
        space.measure();
        if let Some(digest) = digest
            && space.note_image(digest).is_err()
        {
            child.kill(job::KILLED_STATUS);
            return Err(status::NO_MEMORY);
        }
    }
    let pid = child.core().pid();
    let created = ProcessRef::created(child).map_err(|_| status::NO_MEMORY)?;
    let handle = insert_new(process, Object::Process(created), Rights::PROCESS_CREATED)?;
    let made_in = job.id();
    audit::record(
        audit::PROCESS_MADE,
        audit::Outcome::Done,
        0,
        audit::Subject::of(process),
        audit::Target {
            kind: audit::target::PROCESS,
            id: u64::from(pid),
        },
        [made_in as u32, (made_in >> 32) as u32, 0],
    );
    Ok(handle)
}

/// `process_make`: `process_create` with the image taken out
/// (`docs/microkernel/K15.md` §2.1). The same job rules and the same audit
/// record; an empty address space, and no parser reached. The child is its job's
/// from before the caller hears of it, and what it costs to make is that job's.
fn process_make(caller: &dyn Host, job: Handle, name: Buffer) -> Result<usize, Errno> {
    let process = caller.core();
    let (job, held) = job_and_rights_in(process, job, Rights::MANAGE)?;
    may_put_work(process, &job, held)?;
    if !process.job().may_start_in(&job, true) {
        return Err(status::ACCESS_DENIED);
    }
    let name_len = usize::try_from(name.count)
        .ok()
        .filter(|&count| count <= nr::PROCESS_NAME_MAX)
        .ok_or(status::INVALID_ARGS)?;
    let name = copy_in(process, name.at, name_len)?;
    let processes = processes().ok_or(Errno::ENOSYS)?;
    let own = crate::sched::running_group();
    crate::sched::set_current_group(job.quota_index());
    let made = (processes.make)(Some(caller), &name);
    crate::sched::set_current_group(own);
    new_process_handle(process, &job, made?, None)
}

/// Whether a value may be entered at or started on: below the end of user space.
/// A process that a program can make runs in the machine's own word width, so
/// the end is `USER_VIRT_END`. `sysretq` raises `#GP` *in ring 0* on an address
/// that is not canonical, so this is the kernel's own safety, not the child's. On
/// ARMv7-A bit 0 of an entry says Thumb: the bound is even, so that bit cannot
/// move an address from one side of it to the other.
fn in_user_space(address: u64) -> bool {
    const _: () = assert!(
        ferrix_bootinfo::USER_VIRT_END.is_multiple_of(2),
        "the Thumb bit could cross the bound"
    );
    ferrix_bootinfo::is_user_address(address)
}

/// `process_run`: `process_start` with an entry point and a stack, each checked
/// before anything is claimed. A stack may be the very end of user space: the
/// first push goes below it.
fn process_run(process: &Process, a: &[u64; 6]) -> Result<usize, Errno> {
    let [target, entry, stack, bootstrap, ..] = *a;
    if !in_user_space(entry) || stack > ferrix_bootinfo::USER_VIRT_END {
        return Err(status::INVALID_ARGS);
    }
    start_with(
        process,
        handle(target),
        handle(bootstrap),
        Some(EntryPoint { entry, stack }),
    )
}

/// Every byte of a VMO, for `process_create` to load.
///
/// Into a [`crate::vmap::Buffer`], not a heap `Vec`: the heap serves nothing past
/// one buddy block (4 MiB), so an image one byte larger failed with
/// `NO_MEMORY` however much memory was free -- the N150 box's Intel GPU
/// driver, 4,270,752 bytes, "could not be started" (2026-10-22). The buffer
/// is limited by free frames and by [`MAX_IMAGE_BYTES`] instead.
pub fn image_bytes(vmo: &Vmo) -> Result<crate::vmap::Buffer, Errno> {
    let len = vmo.len_bytes();
    if len > MAX_IMAGE_BYTES {
        return Err(status::TOO_BIG);
    }
    let len = usize::try_from(len).map_err(|_| status::TOO_BIG)?;
    let mut bytes = crate::vmap::Buffer::zeroed(len).map_err(|_| status::NO_MEMORY)?;
    for (index, page) in bytes.chunks_mut(PAGE_SIZE as usize).enumerate() {
        vmo.read_page(index as u64, 0, page).map_err(vmo_error)?;
    }
    Ok(bytes)
}

#[cfg(not(ferrix_shape = "micro"))]
/// `process_start`.
///
/// In the order that makes a race harmless and a failure clean:
/// 1. The start is claimed first, so a second start is refused before it has
///    moved anything.
/// 2. The task is made next, without running: everything about the start that
///    can fail, failing with nothing moved.
/// 3. The bootstrap is moved under both tables, so it is in exactly one of them
///    throughout.
/// 4. Only then is the task run, with the bootstrap's value in its first
///    argument register, which cannot fail.
///
/// A process that ended before the claim is refused by the claim. One killed
/// between the claim and the move has a closed table that refuses the handle,
/// which then never leaves the caller, and the prepared task is freed on the
/// way out, after both tables' locks are let go. The `Control` held here keeps
/// a last handle closed meanwhile from killing the process under a start that
/// is about to succeed.
#[cfg(not(ferrix_personality = "user"))]
fn process_start(process: &Process, target: Handle, bootstrap: Handle) -> Result<usize, Errno> {
    start_with(process, target, bootstrap, None)
}

/// [`process_start`]'s steps, entering where the program loaded says, or at `at`.
fn start_with(
    process: &Process,
    target: Handle,
    bootstrap: Handle,
    at: Option<EntryPoint>,
) -> Result<usize, Errno> {
    let control = process.with_handles(|table| {
        let (object, rights) = table.get(target).map_err(table_error)?;
        let Object::Process(child) = object else {
            return Err(status::WRONG_TYPE);
        };
        if !rights.contains(Rights::MANAGE) {
            return Err(status::ACCESS_DENIED);
        }
        child.control().map(Arc::clone).ok_or(status::BAD_STATE)
    })?;
    let child = control.host().ok_or(status::BAD_STATE)?;
    // `PROCESS_START_SHARED` starts a process of a region, and only that: `PROCESS_RUN` is
    // answered from restricted mode, where this would be a normal-mode thread at an entry
    // the program chose (ledger 6575 D3).
    if child.core().region().is_some() {
        return Err(status::BAD_STATE);
    }
    let processes = processes().ok_or(status::BAD_STATE)?;
    {
        let space = child.core().own_space();
        let reach = ByHandle::of(process, space);
        let _layout = space.layout();
        reach.apply(space)?;
        space.mark_started();
    }
    let mut place = || {
        if bootstrap == Handle::default() {
            return Ok(0);
        }
        move_handle(process, child.core(), bootstrap).map(|placed| u64::from(placed.0))
    };
    (processes.start)(&child, at, &mut place).map_err(|why| match why {
        StartRefused::Claimed => status::BAD_STATE,
        StartRefused::NoTask => status::NO_MEMORY,
        StartRefused::Argument(status) => status,
    })?;
    control.started();
    Ok(0)
}

/// Move `handle` out of `from`'s table into `to`'s, and answer its value there.
///
/// Both tables are held for the move, `from`'s first, so the object is in
/// exactly one of them at every moment. A refusal checked before the move
/// leaves the handle where it was, under the value it had. The one refusal
/// found after it, an insert into `to` that fails although room was checked,
/// puts the object back into `from` under whatever value that insert gives,
/// or frees it if even that fails. Moving into a child whose start is claimed,
/// whose task has not run, cannot meet the same two locks taken the other way
/// round. Needs `TRANSFER`.
fn move_handle(from: &Process, to: &Process, handle: Handle) -> Result<Handle, Errno> {
    let level = to.exit().level();
    let outcome = from.with_handles(|source| {
        let (object, rights) = source.get(handle).map_err(table_error)?;
        if !rights.contains(Rights::TRANSFER) {
            return Err(status::ACCESS_DENIED);
        }
        object::level::may_hold(level, object, rights).map_err(|_| status::ACCESS_DENIED)?;
        to.with_private_handles(|target| {
            if target.is_closed() {
                return Err(status::BAD_STATE);
            }
            if target.room() == 0 {
                return Err(status::NO_HANDLES);
            }
            // FALLIBLE: the handle table's reserve refuses with `TableError::NoMemory`.
            target.reserve(1).map_err(table_error)?;
            let (object, rights) = source.remove(handle).map_err(table_error)?;
            // Room was there under this same lock, so the insert takes it; a
            // refusal anyway puts the object back rather than dropping it here.
            Ok(target
                // FALLIBLE: the handle table's insert hands the object back.
                .insert(object, rights)
                .map_err(|object| source.insert(object, rights))) // FALLIBLE: the handle table's insert.
        })
    })?;
    match outcome {
        Ok(placed) => Ok(placed),
        Err(Ok(_)) => Err(status::NO_HANDLES),
        Err(Err(object)) => {
            object::dispose([object]);
            Err(status::NO_HANDLES)
        }
    }
}

/// Move `handle` out of `from`'s table into `to`'s bootstrap slot, where
/// `process_bootstrap` finds it: the item's half of `process_give`. The
/// personality answers the call, since only it knows whose child `to` is and
/// whether it has completed an `execve`, and hands the move to this.
///
/// Under both locks, the table's first, so the object is in exactly one place
/// throughout, and the slot's state is judged in the same moment as the move:
/// an `execve` sealing the slot comes before the move or after it, never in
/// between. A refusal leaves the handle where it was, under its number.
///
/// # Errors
///
/// `BAD_HANDLE`, `ACCESS_DENIED` without `TRANSFER`, `ALREADY_BOUND` for a
/// slot given before, `BAD_STATE` for a sealed one.
pub fn give_bootstrap(from: &Process, to: &Process, handle: Handle) -> Result<usize, Errno> {
    give_bootstrap_from(from, to, handle, false)
}

/// [`give_bootstrap`], from the caller's private table when `private`, whatever
/// mode it runs in: `BOOTSTRAP_MOVE`, where linuxd has judged the Linux half.
pub(crate) fn give_bootstrap_from(
    from: &Process,
    to: &Process,
    handle: Handle,
    private: bool,
) -> Result<usize, Errno> {
    reach_into(from, to.own_space())?;
    let level = to.exit().level();
    let moved = |source: &mut HandleTable| {
        let (object, rights) = source.get(handle).map_err(table_error)?;
        if !rights.contains(Rights::TRANSFER) {
            return Err(status::ACCESS_DENIED);
        }
        object::level::may_hold(level, object, rights).map_err(|_| status::ACCESS_DENIED)?;
        to.with_bootstrap(|slot| {
            match slot.refusal() {
                Some(GiveRefused::Given) => return Err(status::ALREADY_BOUND),
                Some(GiveRefused::Sealed) => return Err(status::BAD_STATE),
                None => {}
            }
            let (object, rights) = source.remove(handle).map_err(table_error)?;
            *slot = Bootstrap::Held(object, rights);
            Ok(())
        })
    };
    if private {
        from.with_private_handles(moved)?;
    } else {
        from.with_handles(moved)?;
    }
    Ok(0)
}

/// `process_bootstrap`.
///
/// The slot is emptied first and the handle placed after, so two threads
/// asking at once cannot both be given it. A table with no room puts it back
/// for a later call; one closed meanwhile, by the process's end, leaves it to
/// be disposed of here, since the slot is sealed by then too.
fn process_bootstrap(process: &Process) -> Result<usize, Errno> {
    let Some((object, rights)) = process.with_bootstrap(Bootstrap::take) else {
        return Ok(returned(Handle::INVALID));
    };
    // FALLIBLE: the handle table's reserve refuses with `TableError::NoMemory`.
    let placed = process.with_handles(|table| match table.reserve(1) {
        Ok(()) => table
            // FALLIBLE: the handle table's insert hands the object back.
            .insert(object, rights)
            .map_err(|object| (status::NO_HANDLES, object)),
        Err(error) => Err((table_error(error), object)),
    });
    match placed {
        Ok(handle) => Ok(returned(handle)),
        Err((why, object)) => {
            if let Err(object) = process.with_bootstrap(|slot| slot.put_back(object, rights)) {
                object::dispose([object]);
            }
            Err(why)
        }
    }
}

/// `object_id` (`docs/microkernel/K6.md` §4): the id of the process or job
/// `target` names, a process's from its [`Exit`](object::process::Exit), so
/// an ended process still answers. Any rights: an id grants nothing.
/// A ticket's id from `charge_ticket`'s third and fourth registers, its low
/// and high 32 bits: the same on every architecture, ARMv7-A's 32-bit
/// registers included, so an id is never cut short.
fn ticket_id(a: [u64; 6]) -> u64 {
    (a[2] & u64::from(u32::MAX)) | (a[3] << 32)
}

/// `charge_ticket(op, channel, id_low, id_high, out)`: charging that follows the client
/// (`docs/microkernel/K7.md`, `object::ticket`).
///
/// `ISSUE` issues a ticket on the caller's end for the caller's own job and
/// process, read by the kernel under the process's membership lock (never
/// from an argument), and writes its id to `out`. `ADOPT` finds a live
/// ticket the other end issued, writes its issuer to `out`, and only then
/// makes it the calling task's adoption, so a fault on `out` adopts nothing.
/// `LEAVE` gives the adoption up. `END` ends a ticket from either end.
fn charge_ticket(
    process: &Process,
    op: u64,
    channel: Handle,
    id: u64,
    out: u64,
) -> Result<usize, Errno> {
    match op {
        types::TICKET_ISSUE => issue_ticket(process, channel, out),
        types::TICKET_ADOPT => adopt_ticket(process, channel, id, out),
        types::TICKET_LEAVE => {
            object::ticket::leave();
            Ok(0)
        }
        types::TICKET_END => {
            let endpoint =
                process.with_handles(|table| channel_in(table, channel, Rights::NONE))?;
            if endpoint.end_ticket(id) {
                Ok(0)
            } else {
                Err(status::BAD_STATE)
            }
        }
        _ => Err(status::INVALID_ARGS),
    }
}

/// `charge_ticket(ISSUE)`: a ticket on `channel` for the caller's own job
/// and process, its id written to `out`.
fn issue_ticket(process: &Process, channel: Handle, out: u64) -> Result<usize, Errno> {
    use object::ticket::IssueError;
    let endpoint = process.with_handles(|table| channel_in(table, channel, Rights::WRITE))?;
    let (issuer, slot) = process.issuer_and_slot();
    let id = endpoint
        .issue_ticket(issuer, slot)
        .map_err(|refused| match refused {
            IssueError::Full => status::SHOULD_WAIT,
            IssueError::PeerClosed => status::PEER_CLOSED,
            IssueError::NoMemory => status::NO_MEMORY,
        })?;
    if let Err(error) = uaccess::copy_to_user(process.own_space(), out, &id.to_ne_bytes()) {
        // An id nobody can name is a ticket nobody can end: end it.
        let _ = endpoint.end_ticket(id);
        return Err(fault(error));
    }
    Ok(0)
}

/// What `charge_ticket(ADOPT)` looks in.
enum Either {
    /// An outstanding request's ticket.
    Pager(Arc<Pager>),
    /// A ticket the channel's other end issued.
    Channel(Arc<Endpoint>),
}

/// `charge_ticket(ADOPT)`: the live ticket `id` the other end of a channel
/// issued, or an outstanding request's of a pager (`docs/microkernel/K3.md`
/// §2.6), becomes the calling task's adoption, once its issuer is written to
/// `out`, so a fault there adopts nothing.
fn adopt_ticket(process: &Process, end: Handle, id: u64, out: u64) -> Result<usize, Errno> {
    // The object out first, then the handle table let go: a registry's lock is
    // never taken under the table's (ledger 2925 (6), 6261 S1).
    let held = process.with_handles(|table| {
        let (object, rights) = table.get(end).map_err(table_error)?;
        match object {
            Object::Pager(pager) if rights.contains(Rights::PAGER) => {
                Ok(Either::Pager(Arc::clone(pager)))
            }
            Object::Pager(_) => Err(status::ACCESS_DENIED),
            _ => channel_in(table, end, Rights::READ).map(Either::Channel),
        }
    })?;
    let adopted = match held {
        Either::Pager(pager) => pager.core().adoptable_ticket(id),
        Either::Channel(endpoint) => endpoint.adoptable_ticket(id),
    }
    .ok_or(status::BAD_STATE)?;
    let issuer = adopted.issuer();
    let mut bytes = [0_u8; size_of::<types::TicketIssuer>()];
    for (to, word) in bytes
        .as_chunks_mut::<8>()
        .0
        .iter_mut()
        .zip([issuer.process(), issuer.job()])
    {
        to.copy_from_slice(&word.to_ne_bytes());
    }
    uaccess::copy_to_user(process.own_space(), out, &bytes).map_err(fault)?;
    object::ticket::adopt(adopted);
    Ok(0)
}

fn object_id(process: &Process, target: Handle, out: u64) -> Result<usize, Errno> {
    let id = process.with_handles(|table| {
        let (object, _) = table.get(target).map_err(table_error)?;
        match object {
            Object::Process(named) => Ok(named.exit().id()),
            Object::Job(job) => Ok(job.id()),
            _ => Err(status::WRONG_TYPE),
        }
    })?;
    uaccess::copy_to_user(process.own_space(), out, &id.to_ne_bytes()).map_err(fault)?;
    Ok(0)
}

/// `process_status`: how the process a handle names ended, or that it has
/// not, as a [`ProcessStatus`] (K6).
///
/// Read from the handle's [`crate::object::process::Exit`], which the
/// personality records once, the signal before the status before the flag
/// that says it ended, so a reader that sees the end sees both. A status the
/// personality recorded with a signal is that signal's death; any other is an
/// exit, of which a program's code is the low byte, as `exit_group` keeps it.
fn process_status(process: &Process, target: Handle, out: u64) -> Result<usize, Errno> {
    let ended = process.with_handles(|table| {
        let (object, rights) = table.get(target).map_err(table_error)?;
        let Object::Process(ended) = object else {
            return Err(status::WRONG_TYPE);
        };
        if !rights.contains(Rights::WAIT) {
            return Err(status::ACCESS_DENIED);
        }
        Ok(ended.clone())
    })?;
    let exit = ended.exit();
    let answer = match (exit.status(), exit.signal()) {
        (None, _) => ProcessStatus {
            state: types::PROCESS_RUNNING,
            value: 0,
        },
        (Some(_), Some(signal)) => ProcessStatus {
            state: types::PROCESS_KILLED,
            value: signal,
        },
        (Some(code), None) => ProcessStatus {
            state: types::PROCESS_EXITED,
            value: code.cast_unsigned() & 0xFF,
        },
    };
    // Through `dispose`, outside the table's lock: a handle closed meanwhile
    // can make this the last reference to an unstarted process, whose drop
    // ends it.
    object::dispose([Object::Process(ended)]);
    let [s0, s1, s2, s3] = answer.state.to_ne_bytes();
    let [v0, v1, v2, v3] = answer.value.to_ne_bytes();
    uaccess::copy_to_user(process.own_space(), out, &[s0, s1, s2, s3, v0, v1, v2, v3])
        .map_err(fault)?;
    Ok(0)
}

/// What an exception channel is attached to: the slot of a process or of a
/// job, and what the audit record names.
enum Supervised {
    /// A process, held while the attach runs.
    Process(Arc<dyn Host>),
    /// A job.
    Job(Arc<Job>),
}

impl Supervised {
    /// Its supervisor slot.
    fn slot(&self) -> &Supervisor {
        match self {
            Supervised::Process(host) => host.core().supervisor(),
            Supervised::Job(job) => job.supervisor(),
        }
    }

    /// What an audit record names it by.
    fn target(&self) -> audit::Target {
        match self {
            Supervised::Process(host) => audit::Target {
                kind: audit::target::PROCESS,
                id: u64::from(host.core().pid()),
            },
            Supervised::Job(job) => audit::Target {
                kind: audit::target::JOB,
                id: job.id(),
            },
        }
    }
}

/// `exception_channel_create(task, timeout_ms, options)`: attach an
/// exception channel to a process or a job and answer its read end
/// (`docs/microkernel/K4.md` §2.2).
///
/// Everything that can be refused is refused before anything is made:
/// `SUPERVISE`, the arguments, a process that has ended. The channel pair
/// is charged to the caller's job as `channel_create`'s is. The kernel's end
/// goes into the task's slot under its lock, which refuses a slot whose
/// channel's read end is open (`ALREADY_BOUND`) and one closed by the
/// process's end (`BAD_STATE`); only then is the read end placed, and if
/// that fails the slot is emptied again. A kernel end the slot let go of,
/// and every refused end, is disposed of with no lock held.
fn exception_channel_create(
    process: &Process,
    task: Handle,
    timeout_ms: u64,
    options: u64,
) -> Result<usize, Errno> {
    let supervised = supervised_in(process, task)?;
    if options != 0 || !(1..=types::EXCEPTION_TIMEOUT_MAX_MS).contains(&timeout_ms) {
        return Err(status::INVALID_ARGS);
    }
    if let Supervised::Process(host) = &supervised
        && host.core().is_terminated()
    {
        return Err(status::BAD_STATE);
    }
    // A supervisor can rewrite registers, so a holder that does not pass is
    // control of what it supervises (K14 §5, G.3).
    // A holder that passes stays so: it may map only what is listed from here on, as a
    // grant holds a driver to, or it could lose its pass and keep its control (P2.4).
    let holder_passes = takes_grant(process);
    match &supervised {
        Supervised::Job(job) => {
            // Published first, then the other's word read (ledger 6343), so that of this
            // and a grant at once one sees the other. Refused, the word stays: fail closed.
            if !holder_passes {
                job.note_outside_supervisor();
            }
            if job.granted_below() {
                return Err(status::BAD_STATE);
            }
        }
        Supervised::Process(host) => {
            let space = host.core().own_space();
            if !holder_passes && !space.taint_unless_granted() {
                return Err(status::BAD_STATE);
            }
            if holder_passes && space.granted() {
                return Err(status::BAD_STATE);
            }
        }
    }
    let read_end = attach_channel(&supervised, timeout_ms)?;
    // The read end placed last: refused, it is closed by `insert_new`'s
    // dispose, and the slot finds its peer closed and lets the kernel end
    // go at once.
    let placed = insert_new(
        process,
        Object::Channel(read_end),
        // On a space that passes, the channel stays with the holder that was
        // tested: it cannot be handed to one that was not (G.3).
        if holder_passes {
            Rights(Rights::EXCEPTION_CHANNEL.0 & !(Rights::DUPLICATE.0 | Rights::TRANSFER.0))
        } else {
            Rights::EXCEPTION_CHANNEL
        },
    );
    if placed.is_err() {
        object::dispose(supervised.slot().let_go_if_dead());
        return placed;
    }
    audit::record(
        audit::EXCEPTION_ATTACHED,
        audit::Outcome::Done,
        0,
        audit::Subject::of(process),
        supervised.target(),
        [timeout_ms as u32, 0, 0],
    );
    placed
}

/// The process or job `task` names, if the handle carries `SUPERVISE`: a
/// process through its handle's way back, `BAD_STATE` once it has gone.
fn supervised_in(process: &Process, task: Handle) -> Result<Supervised, Errno> {
    process.with_handles(|table| {
        let (object, rights) = table.get(task).map_err(table_error)?;
        let supervised = match object {
            Object::Process(target) => target
                .control()
                .and_then(|control| control.host())
                .map(Supervised::Process)
                .ok_or(status::BAD_STATE),
            Object::Job(job) => Ok(Supervised::Job(Arc::clone(job))),
            _ => return Err(status::WRONG_TYPE),
        };
        if !rights.contains(Rights::SUPERVISE) {
            return Err(status::ACCESS_DENIED);
        }
        supervised
    })
}

/// Make a channel and put its kernel end in `supervised`'s slot, answering
/// the read end. Every end refused or let go of is disposed of here, with
/// no lock held.
fn attach_channel(supervised: &Supervised, timeout_ms: u64) -> Result<Arc<Endpoint>, Errno> {
    let (kernel_end, read_end) = Endpoint::pair().map_err(|_| status::NO_MEMORY)?;
    match supervised
        .slot()
        .attach(Arc::clone(&kernel_end), timeout_ms)
    {
        Ok(let_go) => {
            object::dispose(let_go);
            drop(kernel_end);
            Ok(read_end)
        }
        Err((why, refused)) => {
            object::dispose([
                Object::Channel(refused),
                Object::Channel(kernel_end),
                Object::Channel(read_end),
            ]);
            Err(match why {
                AttachRefused::Bound => status::ALREADY_BOUND,
                AttachRefused::Closed => status::BAD_STATE,
            })
        }
    }
}

/// The exception a handle names, if it carries `needed`.
fn exception_in(
    process: &Process,
    exception: Handle,
    needed: Rights,
) -> Result<Arc<Exception>, Errno> {
    process.with_handles(|table| {
        let (object, rights) = table.get(exception).map_err(table_error)?;
        let Object::Exception(exception) = object else {
            return Err(status::WRONG_TYPE);
        };
        if !rights.contains(needed) {
            return Err(status::ACCESS_DENIED);
        }
        Ok(Arc::clone(exception))
    })
}

/// What an exception's refusal is to a program.
fn refused(why: exception::Refused) -> Errno {
    match why {
        exception::Refused::Decided => status::BAD_STATE,
        exception::Refused::Expired => status::TIMED_OUT,
        exception::Refused::Registers => status::INVALID_ARGS,
    }
}

/// `exception_state(exception, op, buffer, length)`: read the faulting
/// thread's registers, or replace them, checked by the architecture's rule
/// (`docs/microkernel/K4.md` §3.2). The exception is taken out of the table
/// and let go of through `dispose`, outside the table's lock: a handle
/// closed meanwhile can make this the last reference, whose drop hands the
/// fault on.
fn exception_state(
    process: &Process,
    exception: Handle,
    op: u64,
    at: u64,
    length: u64,
) -> Result<usize, Errno> {
    let needed = match op {
        exception_abi::STATE_READ => Rights::READ,
        exception_abi::STATE_WRITE => Rights::WRITE,
        _ => return Err(status::INVALID_ARGS),
    };
    if length != <exception_abi::Registers as Words>::BYTES as u64 {
        return Err(status::INVALID_ARGS);
    }
    let exception = exception_in(process, exception, needed)?;
    let done = if op == exception_abi::STATE_READ {
        exception
            .registers()
            .map_err(refused)
            .and_then(|registers| {
                let mut bytes = [0_u8; <exception_abi::Registers as Words>::BYTES];
                registers.write(&mut bytes);
                uaccess::copy_to_user(process.own_space(), at, &bytes).map_err(fault)
            })
    } else {
        let mut bytes = [0_u8; <exception_abi::Registers as Words>::BYTES];
        uaccess::copy_from_user(process.own_space(), at, &mut bytes)
            .map_err(fault)
            .and_then(|()| {
                <exception_abi::Registers as Words>::read(&bytes).ok_or(status::INVALID_ARGS)
            })
            .and_then(|written| exception.set_registers(&written).map_err(refused))
    };
    object::dispose([Object::Exception(exception)]);
    done.map(|()| 0)
}

/// `exception_resolve(exception, verdict)`: resume, kill or hand on, once
/// (`docs/microkernel/K4.md` §2.5).
fn exception_resolve(process: &Process, exception: Handle, verdict: u64) -> Result<usize, Errno> {
    let verdict = match verdict {
        exception_abi::RESUME => exception::Verdict::Resume,
        exception_abi::KILL => exception::Verdict::Kill,
        exception_abi::HAND_ON => exception::Verdict::HandOn,
        _ => return Err(status::INVALID_ARGS),
    };
    let exception = exception_in(process, exception, Rights::MANAGE)?;
    let done = exception.resolve(verdict).map_err(refused);
    object::dispose([Object::Exception(exception)]);
    done.map(|()| 0)
}

/// The device node a handle names, if it carries `needed`.
///
/// A node `DeviceNode::verify_config` refused answers `BAD_STATE` to every
/// call that needs `MANAGE`, until reboot: its kernel-owned configuration
/// was rewritten behind the kernel, so nothing that drives it is given.
pub(crate) fn device_in(
    process: &Process,
    device: Handle,
    needed: Rights,
) -> Result<Arc<DeviceNode>, Errno> {
    let node = process.with_handles(|table| {
        let (object, rights) = table.get(device).map_err(table_error)?;
        let Object::Device(node) = object else {
            return Err(status::WRONG_TYPE);
        };
        if !rights.contains(needed) {
            return Err(status::ACCESS_DENIED);
        }
        Ok(Arc::clone(node))
    })?;
    // A refused node, and the function holding a firmware framebuffer lent
    // to its own node (`ferrix.efifb`), are driven by nobody.
    if needed.contains(Rights::MANAGE) && (node.is_refused() || node.yielded()) {
        return Err(status::BAD_STATE);
    }
    Ok(node)
}

/// `interrupt_create`.
///
/// The vector is the device's own by index, so a driver names "my second
/// interrupt" and cannot name a line its device does not have.
/// The device node `device` names in `process`, with `MANAGE`, for a call
/// that gives it a vector or a pin: refused `ACCESS_DENIED` while its
/// isolated-interrupts mark is set and the machine's interrupts are not
/// isolated. The refusal is the kernel's, whatever `devmgr` does
/// (`L.device.27`).
fn device_isolated_in(process: &Process, device: Handle) -> Result<Arc<DeviceNode>, Errno> {
    let node = device_in(process, device, Rights::MANAGE)?;
    if node.may_take_vectors_and_pins() {
        Ok(node)
    } else {
        Err(status::ACCESS_DENIED)
    }
}

fn interrupt_create(process: &Process, device: Handle, index: u64) -> Result<usize, Errno> {
    let node = device_isolated_in(process, device)?;
    // A device whose queue the kernel holds has no domain to be bound to.
    if !node.may_drive() && !crate::held::holds(&node) {
        return Err(status::BAD_STATE);
    }
    certified_grant(process, &node)?;
    // Taking a device's interrupt is what its driver does, and devmgr and a
    // quiesce never do: noted, so that a check waiting for the driver's work
    // can say how the driver ended.
    #[cfg(not(ferrix_shape = "micro"))]
    crate::discovery::devmgr::note_driver(&node, process);
    let vector = usize::try_from(index)
        .ok()
        .and_then(|index| node.vector(index))
        .ok_or(status::INVALID_ARGS)?;
    let interrupt = Interrupt::new(vector).map_err(|why| match why {
        InterruptError::Taken | InterruptError::AlreadyBound => status::ALREADY_BOUND,
        InterruptError::NotMaskable => status::INVALID_ARGS,
        InterruptError::NoMemory => status::NO_MEMORY,
    })?;
    insert_new(
        process,
        Object::Interrupt(interrupt),
        node.derived_rights(Rights::INTERRUPT),
    )
}

/// `interrupt_ack`.
fn interrupt_ack(process: &Process, interrupt: Handle) -> Result<usize, Errno> {
    let interrupt = process.with_handles(|table| {
        let (object, rights) = table.get(interrupt).map_err(table_error)?;
        let Object::Interrupt(interrupt) = object else {
            return Err(status::WRONG_TYPE);
        };
        if !rights.contains(Rights::MANAGE) {
            return Err(status::ACCESS_DENIED);
        }
        Ok(Arc::clone(interrupt))
    })?;
    interrupt.acknowledge().map_err(|_| status::INVALID_ARGS)?;
    object::dispose([Object::Interrupt(interrupt)]);
    Ok(0)
}

/// `io_mapping_create`.
///
/// `ACCESS_DENIED` for a range that is not inside one of the device's
/// apertures: that is memory this device does not have, and saying so is the
/// whole purpose of the call.
fn io_mapping_create(process: &Process, device: Handle, spec: u64) -> Result<usize, Errno> {
    let node = device_in(process, device, Rights::MANAGE)?;
    if !node.may_drive() {
        return Err(status::BAD_STATE);
    }
    certified_grant(process, &node)?;
    // Mapping a device's registers, likewise (see `interrupt_create`).
    #[cfg(not(ferrix_shape = "micro"))]
    crate::discovery::devmgr::note_driver(&node, process);
    // Registers of a device whose queue the kernel holds are the kernel's.
    if crate::held::holds(&node) {
        return Err(status::ACCESS_DENIED);
    }
    let phys = read_u64(process, spec)?;
    let len = read_u64(process, spec.checked_add(8).ok_or(status::FAULT)?)?;
    let aperture = node.aperture(phys, len).ok_or(status::ACCESS_DENIED)?;
    let mapping = IoMapping::new(aperture).map_err(|why| match why {
        IoMappingError::NotWholePages => status::INVALID_ARGS,
        IoMappingError::NoMemory => status::NO_MEMORY,
    })?;
    insert_new(
        process,
        Object::IoMapping(mapping),
        node.derived_rights(Rights::IO_MAPPING),
    )
}

/// Make a device's control channel for a subsystem above the item: the
/// shape `block_ring_create`, `net_ring_create`, `display_control_create`,
/// `render_control_create` and `input_control_create` share, lent to the
/// handlers their subsystems register ([`serve`]).
///
/// The device handle in the first register needs `MANAGE`, as everything
/// that gives a driver the device does; the rights and the capability are
/// decided here, in the item, and only the channel is the subsystem's to
/// make. The driver's end comes back as a handle with `rights`.
///
/// # Errors
///
/// As the handle lookup, or `create`'s status, or `NO_HANDLES`.
pub fn control_channel(
    caller: &dyn Host,
    device: u64,
    rights: Rights,
    create: impl FnOnce(&Arc<DeviceNode>) -> Result<Arc<Endpoint>, Errno>,
) -> Result<usize, Errno> {
    let process = caller.core();
    let node = device_in(process, handle(device), Rights::MANAGE)?;
    let driver_end = create(&node)?;
    insert_new(process, Object::Channel(driver_end), rights)
}

/// `power_control_create`, `power_set` and `power_read` (`docs/POWERCTL.md`
/// §5, §6). The claim needs `MANAGE` on the power node, as every control
/// channel's device does, and comes back with `WAIT` alone, so it can be
/// neither sent nor copied (`L.device.52`); the two calls take any handle to
/// a channel end, the core deciding whether it is the claim's.
fn power_call(call: NativeCall, process: &Process, a: &[u64; 6]) -> Result<usize, Errno> {
    if call == NativeCall::PowerControlCreate {
        let node = device_in(process, handle(a[0]), Rights::MANAGE)?;
        if node.tree_binding() != Some(TREE_X86_POWER) {
            return Err(status::ACCESS_DENIED);
        }
        return insert_new(process, Object::Channel(arch::power_claim()?), Rights::WAIT);
    }
    let claim = process.with_handles(|table| {
        let (object, _) = table.get(handle(a[0])).map_err(table_error)?;
        let Object::Channel(end) = object else {
            return Err(status::WRONG_TYPE);
        };
        Ok(Arc::clone(end))
    })?;
    match call {
        NativeCall::PowerSet => arch::power_set(&claim, a[1]),
        NativeCall::PowerRead => {
            let words = arch::power_read(&claim)?;
            let mut bytes = [0u8; 8 * POWER_READ_WORDS];
            for (chunk, word) in bytes.as_chunks_mut::<8>().0.iter_mut().zip(words) {
                chunk.copy_from_slice(&word.to_ne_bytes());
            }
            uaccess::copy_to_user(process.own_space(), a[1], &bytes).map_err(fault)?;
            Ok(0)
        }
        _ => Err(Errno::ENOSYS),
    }
}

/// `device_info`.
///
/// Any device handle will do: what enumeration found is not a capability, and
/// whoever holds the device at all may know what it is.
fn device_info(process: &Process, device: Handle, at: u64) -> Result<usize, Errno> {
    let node = device_in(process, device, Rights::NONE)?;
    let mut info = node.describe();
    if crate::held::holds(&node) {
        // Its driver is told no address: it could do nothing with one.
        [info.common, info.notify, info.isr, info.device] = [DeviceBlock::default(); 4];
    }
    uaccess::copy_to_user(process.own_space(), at, &info_bytes(&info)).map_err(fault)?;
    Ok(0)
}

/// `device_aperture`.
///
/// Any device handle will do, as for `device_info`. `INVALID_ARGS` for an
/// index at or past the device's apertures.
fn device_aperture(process: &Process, device: Handle, index: u64, at: u64) -> Result<usize, Errno> {
    let node = device_in(process, device, Rights::NONE)?;
    if crate::held::holds(&node) {
        return Err(status::ACCESS_DENIED);
    }
    let info = usize::try_from(index)
        .ok()
        .and_then(|index| node.aperture_info(index))
        .ok_or(status::INVALID_ARGS)?;
    uaccess::copy_to_user(process.own_space(), at, &aperture_bytes(&info)).map_err(fault)?;
    Ok(0)
}

/// An `ApertureInfo` as its user buffer holds it: field by field, in the
/// order declared.
fn aperture_bytes(info: &ApertureInfo) -> [u8; APERTURE_INFO_BYTES] {
    let mut bytes = [0; APERTURE_INFO_BYTES];
    let mut at = 0;
    let mut put = |source: &[u8]| {
        if let Some(slot) = bytes.get_mut(at..at + source.len()) {
            slot.copy_from_slice(source);
        }
        at += source.len();
    };
    put(&info.phys.to_ne_bytes());
    put(&info.len.to_ne_bytes());
    put(&[info.bar, info.flags]);
    put(&info.reserved);
    put(&info.offset.to_ne_bytes());
    bytes
}

/// The status a refused configuration access travels as.
fn config_status(why: ConfigRefusal) -> Errno {
    match why {
        ConfigRefusal::Arguments => status::INVALID_ARGS,
        ConfigRefusal::NotPci => status::WRONG_TYPE,
        ConfigRefusal::Unmapped => status::BAD_STATE,
        ConfigRefusal::Denied => status::ACCESS_DENIED,
    }
}

/// `device_config_read`. Needs `MANAGE`; the value goes to `out` as a `u32`
/// rather than in the return register, where on a 32-bit machine a read of
/// all ones would be taken for an error.
fn device_config_read(
    process: &Process,
    device: Handle,
    offset: u64,
    width: u64,
    out: u64,
) -> Result<usize, Errno> {
    let node = device_in(process, device, Rights::MANAGE)?;
    // Virtio has a window onto the registers in there (virtio 1.2 §4.1.4.9).
    if crate::held::holds(&node) {
        return Err(status::ACCESS_DENIED);
    }
    let value = node.config_read(offset, width).map_err(config_status)?;
    uaccess::copy_to_user(process.own_space(), out, &value.to_ne_bytes()).map_err(fault)?;
    Ok(0)
}

/// `device_config_write`. Needs `MANAGE`; a write any byte of which is not
/// the driver's is `ACCESS_DENIED`, and nothing is written.
fn device_config_write(
    process: &Process,
    device: Handle,
    offset: u64,
    width: u64,
    value: u64,
) -> Result<usize, Errno> {
    let node = device_in(process, device, Rights::MANAGE)?;
    // As for `device_config_read`.
    if crate::held::holds(&node) {
        return Err(status::ACCESS_DENIED);
    }
    if node.unproven() {
        return Err(status::BAD_STATE);
    }
    node.config_write(offset, width, value)
        .map_err(config_status)?;
    Ok(0)
}

/// A `DeviceInfo` as its user buffer holds it: field by field, in the order
/// declared, padded to `DEVICE_INFO_BYTES`.
fn info_bytes(info: &DeviceInfo) -> [u8; DEVICE_INFO_BYTES] {
    let mut bytes = [0; DEVICE_INFO_BYTES];
    let mut at = 0;
    let mut put = |source: &[u8]| {
        if let Some(slot) = bytes.get_mut(at..at + source.len()) {
            slot.copy_from_slice(source);
        }
        at += source.len();
    };
    for block in [info.common, info.notify, info.isr, info.device] {
        put(&block.phys.to_ne_bytes());
        put(&block.offset.to_ne_bytes());
        put(&block.length.to_ne_bytes());
    }
    put(&info.location.to_ne_bytes());
    put(&info.class.to_ne_bytes());
    put(&info.apertures.to_ne_bytes());
    put(&info.vectors.to_ne_bytes());
    put(&info.notify_off_multiplier.to_ne_bytes());
    put(&info.vendor_id.to_ne_bytes());
    put(&info.device_id.to_ne_bytes());
    put(&info.msix_table_size.to_ne_bytes());
    put(&info.virtio.to_ne_bytes());
    put(&info.subsystem_vendor_id.to_ne_bytes());
    put(&info.subsystem_id.to_ne_bytes());
    bytes
}

/// `device_quiesce`.
///
/// The driver is gone and the device must reach nothing: every subsystem
/// that serves devices through a channel waited out ([`Server`]), bus
/// mastering off, then any claim a subsystem keeps past its driver released
/// for the next one -- the block ring's.
/// `BAD_STATE` while a driver still serves the device through a ring, or if
/// the device's configuration space could not be reached; `TIMED_OUT` when
/// the driver is gone but its ring has not ended within the patience.
fn device_quiesce(process: &Process, device: Handle) -> Result<usize, Errno> {
    let node = device_in(process, device, Rights::MANAGE)?;
    quiesce_while(&node, &|| process.is_terminated())?;
    Ok(0)
}

/// Quiesce `node` as `device_quiesce` does, for the kernel itself: before a
/// `devmgr` pid 1 starts again is handed the devices its dead predecessor's
/// drivers served (`crate::discovery::devmgr`).
///
/// # Errors
///
/// `BAD_STATE` while a driver still serves the device, `TIMED_OUT` when its
/// core has not let go in time, `BAD_STATE` when its DMA cannot be turned off.
pub(crate) fn quiesce(node: &Arc<DeviceNode>) -> Result<(), Errno> {
    quiesce_while(node, &|| false)
}

/// The body of [`device_quiesce`], given when to give up waiting.
fn quiesce_while(node: &Arc<DeviceNode>, cancelled: &dyn Fn() -> bool) -> Result<(), Errno> {
    // A dead driver's ring, card or renderer may not have noticed the death
    // yet: wait for each, as long as the driver's end of its channel is
    // closed. A driver started again is refused its channel until they let
    // go (`crate::claim`).
    let still_served = |why| match why {
        // A driver still holds its end: refused for good.
        StillServed::ByADriver => status::BAD_STATE,
        // The driver is gone but the core has not let go in time: worth
        // asking again, and devmgr does.
        StillServed::Waiting => status::TIMED_OUT,
    };
    for server in SERVERS.iter() {
        (server.wait_until_unserved)(node, cancelled).map_err(still_served)?;
    }
    // The power core's claim is the item's own, not a server's: a live
    // holder refuses (H.DEV.2); the restore after a holder's death is the
    // core's own and waits for nothing (`L.device.53`).
    if node.tree_binding() == Some(TREE_X86_POWER) && !arch::power_unserved() {
        return Err(status::BAD_STATE);
    }
    crate::held::quiesce(node)?;
    node.disable_dma().map_err(|_| status::BAD_STATE)?;
    // What the dead driver, or its device's firmware, may have rewritten
    // through a BAR: a node whose kernel-owned registers read back other
    // than minted is refused, and so is the quiesce, so that no driver is
    // started on it again (SAFETY-MANUAL assumption of use-22).
    node.verify_config().map_err(|_| status::BAD_STATE)?;
    for release in SERVERS.iter().filter_map(|server| server.release) {
        release(node);
    }
    audit::record(
        audit::QUIESCED,
        audit::Outcome::Done,
        0,
        audit::Subject::KERNEL,
        audit::Target {
            kind: audit::target::DEVICE,
            id: node.index() as u64,
        },
        [0; 3],
    );
    Ok(())
}

/// `device_clock`.
///
/// The one clock a driver needs changed that lives in a controller every
/// peripheral shares: an STM32MP15 DK board's pixel clock, which is PLL4's Q
/// output in the RCC. The kernel does the rounding and the setting, and
/// refuses while anything else runs from that output; the driver says only
/// the rate it wants. Which device has such a clock is the board's to say,
/// when it registers the device's binding (`discovery::board::board_clock`). Any
/// other device has no clock here: `WRONG_TYPE`.
fn device_clock(process: &Process, device: Handle, hz: u64, options: u64) -> Result<usize, Errno> {
    use ferrix_native_abi::types::CLOCK_SET;
    if options & !CLOCK_SET != 0 || hz == 0 {
        return Err(status::INVALID_ARGS);
    }
    let node = device_in(process, device, Rights::MANAGE)?;
    let rate = crate::discovery::board::board_clock(&node, hz, options & CLOCK_SET != 0)
        .ok_or(status::WRONG_TYPE)?
        .map_err(|_| status::BAD_STATE)?;
    usize::try_from(rate).map_err(|_| status::BAD_STATE)
}

/// `vmo_pin`.
///
/// Whole pages of the VMO, held and pinned into the device's domain. The device
/// handle needs `MANAGE`, as minting its interrupts and mappings does. The VMO
/// needs `READ`, and `WRITE` unless the pin is read-only, since a device
/// writing a page is a write through the VMO.
///
/// `PIN_COHERENT` asks for memory the program and the device see alike, as
/// descriptors a controller polls need. For a device that snoops the caches
/// that is every pin, and the option changes nothing. For one that does not,
/// the pin must cover the whole object, which no mapping may name yet: the
/// object is marked coherent, so every mapping of it bypasses the caches, and
/// each of its frames is cleaned and dropped from them before the pin is
/// answered, so no line the kernel left -- zeroing the frame, or a copy in
/// before the pin -- is written back later over what the device wrote.
fn vmo_pin(
    process: &Process,
    device: Handle,
    vmo: Handle,
    offset: u64,
    length: u64,
    options: u64,
) -> Result<usize, Errno> {
    use ferrix_native_abi::types::{PIN_COHERENT, PIN_CONTIGUOUS, PIN_READ_ONLY};
    let page = PAGE_SIZE;
    let order = pin_block_order(options, offset, length)?;
    let read_only = options & PIN_READ_ONLY != 0;
    let node = device_isolated_in(process, device)?;
    certified_grant(process, &node)?;
    // What is lent to a device whose queue the kernel holds is lent through
    // that queue, which tells nobody where it is.
    if crate::held::holds(&node) {
        return Err(status::ACCESS_DENIED);
    }
    // A node nothing behind which reaches memory -- the firmware
    // framebuffer's, whose driver copies -- has no pin to give, and so no
    // physical address to tell.
    if !node.reaches_memory() {
        return Err(status::WRONG_TYPE);
    }
    // The first pin is what gives the device DMA, so it is where bus
    // mastering goes on, once the device has its domain.
    domain_then_dma(&node)?;
    let vmo = process.with_handles(|table| {
        if !read_only {
            let _ = vmo_in(table, vmo, Rights::WRITE)?;
        }
        unpaged_vmo_in(table, vmo, Rights::READ)
    })?;
    let past_caches = options & PIN_COHERENT != 0 && !node.dma_shape().coherent;
    if past_caches && (offset != 0 || length != vmo.len_bytes()) {
        return Err(status::INVALID_ARGS);
    }
    let (first, pages) = (offset / page, length / page);
    if options & PIN_CONTIGUOUS != 0 {
        return contiguous_pin(process, &node, &vmo, (first, pages), read_only, past_caches);
    }
    let held = if read_only && vmo.is_sealed() {
        vmo.hold_read(first, pages).map_err(vmo_error)?
    } else {
        hold_reclaiming(&node, &vmo, (first, pages), order)?
    };
    if past_caches {
        coherent_for_device(&vmo, &held)?;
    }
    let pin = pin_through(&node, held, dma_flags(read_only), process.exit_record())?;
    insert_new(process, Object::Pin(pin), Rights::PIN)
}

/// `vmo_pin`'s commit and hold of `range` (first page, pages) of `vmo`, with
/// `PIN_BLOCKS`' pre-commit up to `order` if it asks for one. At the
/// machine's floor, or a job's memory limit, clean file cache is room for
/// the pin as it is for a fault (`object::oom::reclaim_for`): without it a
/// GPU object pinned whole at its first bind, mmap or export answered
/// `ENOMEM` with gigabytes of cache to give back (2026-10-31, Endfield on
/// the N150 box). What one try committed stays committed, so each try after
/// a reclaim needs only the rest; at most [`PIN_RECLAIMS`] reclaims.
fn hold_reclaiming(
    node: &DeviceNode,
    vmo: &Arc<Vmo>,
    (first, pages): (u64, u64),
    order: Option<u8>,
) -> Result<crate::user::vmo::Held, Errno> {
    let mut tries = 0;
    loop {
        if let Some(order) = order {
            commit_blocks_for_pin(node, vmo, (first, pages), order)?;
        }
        match vmo.hold(first, pages) {
            Err(VmoError::OutOfMemory)
                if tries < PIN_RECLAIMS && object::oom::reclaim_for(pages) =>
            {
                tries += 1;
            }
            held => return held.map_err(vmo_error),
        }
    }
}

/// Reclaims one `vmo_pin` makes, each followed by another try, before it
/// answers `NO_MEMORY`: as many as a fault makes before the machine-wide OOM
/// kill (`object::oom::MACHINE_RECLAIMS`). A pin kills nobody: a driver
/// answers its program's `ENOMEM`.
const PIN_RECLAIMS: u32 = object::oom::MACHINE_RECLAIMS;

/// `vmo_pin`'s options and range, checked before anything else: the
/// largest block order `PIN_BLOCKS` asks for, if it does (L.object.254: an
/// order is `PIN_BLOCKS`' alone, and `PIN_BLOCKS` has one, up to the
/// allocator's largest block, and is no contiguous pin).
fn pin_block_order(options: u64, offset: u64, length: u64) -> Result<Option<u8>, Errno> {
    use ferrix_native_abi::types::{
        PIN_BLOCK_ORDER_MASK, PIN_BLOCK_ORDER_SHIFT, PIN_BLOCKS, PIN_COHERENT, PIN_CONTIGUOUS,
        PIN_READ_ONLY,
    };
    let known = PIN_READ_ONLY | PIN_COHERENT | PIN_CONTIGUOUS | PIN_BLOCKS | PIN_BLOCK_ORDER_MASK;
    let order = (options & PIN_BLOCK_ORDER_MASK) >> PIN_BLOCK_ORDER_SHIFT;
    let blocks = options & PIN_BLOCKS != 0;
    if options & !known != 0
        || blocks != (order != 0)
        || order > u64::from(crate::mm::MAX_ORDER)
        || (blocks && options & PIN_CONTIGUOUS != 0)
        || length == 0
        || !offset.is_multiple_of(PAGE_SIZE)
        || !length.is_multiple_of(PAGE_SIZE)
    {
        return Err(status::INVALID_ARGS);
    }
    Ok(blocks.then_some(order as u8))
}

/// `PIN_BLOCKS`' pre-commit of `range` (first page, pages) of `vmo`, up to
/// `order`: the budget before any frame is taken (ledger 5088 (2)), then
/// `Vmo::commit_blocks` over a range inside the object (the hold after it
/// refuses one that is not).
fn commit_blocks_for_pin(
    node: &DeviceNode,
    vmo: &Vmo,
    (first, pages): (u64, u64),
    order: u8,
) -> Result<(), Errno> {
    let count = usize::try_from(pages).map_err(|_| status::INVALID_ARGS)?;
    budget_allows(node, count)?;
    if first.saturating_add(pages) <= vmo.len_pages() {
        let _ = vmo.commit_blocks(first, pages, order);
    }
    Ok(())
}

/// A pin's IOMMU flags: read-only for the device, or read and write.
fn dma_flags(read_only: bool) -> ferrix_paging::MapFlags {
    if read_only {
        ferrix_paging::MapFlags::DMA_READ_ONLY
    } else {
        ferrix_paging::MapFlags::DMA
    }
}

/// `PIN_COHERENT` on a device that does not snoop the caches: every mapping
/// of `vmo` bypasses them from now on, and what `held` holds is written back
/// for the device to read.
fn coherent_for_device(vmo: &Vmo, held: &crate::user::vmo::Held) -> Result<(), Errno> {
    if !vmo.make_coherent() {
        return Err(status::BAD_STATE);
    }
    for frame in held.frames() {
        arch::flush_for_device(crate::mm::direct_map(*frame * PAGE_SIZE), PAGE_SIZE);
    }
    Ok(())
}

/// The status a refused contiguous run travels as.
fn run_status(why: crate::user::vmo::RunError) -> Errno {
    use crate::user::vmo::RunError;
    match why {
        RunError::NotAnonymous => status::WRONG_TYPE,
        RunError::TooLong | RunError::OutOfRange => status::INVALID_ARGS,
        RunError::Committed => status::BAD_STATE,
        RunError::OutOfMemory => status::NO_MEMORY,
    }
}

/// `count` more pages of live pins fit `node`'s budget, as far as can be
/// told before any frame is taken; `Pin::new` reserves them atomically after.
fn budget_allows(node: &DeviceNode, count: usize) -> Result<(), Errno> {
    if let Some(domain) = node.domain_made() {
        let now = object::pin::counts(&domain);
        if now.live.saturating_add(count) > now.budget {
            return Err(status::LIMIT_REACHED);
        }
    }
    Ok(())
}

/// Whether `held` is `count` frames from `block` on, one after another.
fn is_one_run(held: &crate::user::vmo::Held, block: u64, count: usize) -> bool {
    held.frames().len() == count
        && held
            .frames()
            .iter()
            .zip(block..)
            .all(|(&frame, expected)| frame == expected)
}

/// `vmo_pin` with `PIN_CONTIGUOUS`: fill the uncommitted `range` with one
/// run of charged frames, hold it, check what is held is one run, and pin
/// it. Arguments, rights and isolation were checked by the caller; the
/// budget is checked here before any frame is taken, and every refusal after
/// the run went in gives back exactly the frames it put there, so the VMO's
/// committed pages and the job's charge end as they began
/// (`docs/NVIDIA.md` §4.3; consultant ledger 293, D1-D3).
fn contiguous_pin(
    process: &Process,
    node: &DeviceNode,
    vmo: &Arc<Vmo>,
    (first, pages): (u64, u64),
    read_only: bool,
    past_caches: bool,
) -> Result<usize, Errno> {
    let count = usize::try_from(pages).map_err(|_| status::INVALID_ARGS)?;
    budget_allows(node, count)?;
    let block = vmo.commit_run(first, pages).map_err(run_status)?;
    let give_back = |why: Errno| {
        vmo.give_back_run(first, block, pages);
        why
    };
    let held = vmo
        .hold(first, pages)
        .map_err(|why| give_back(vmo_error(why)))?;
    // What the requirement rests on: the frames held, not how they were had.
    let checked = if is_one_run(&held, block, count) {
        if past_caches {
            coherent_for_device(vmo, &held)
        } else {
            Ok(())
        }
    } else {
        Err(status::BAD_STATE)
    };
    if let Err(why) = checked {
        drop(held);
        return Err(give_back(why));
    }
    let pin =
        pin_through(node, held, dma_flags(read_only), process.exit_record()).map_err(give_back)?;
    insert_new(process, Object::Pin(pin), Rights::PIN)
}

/// Pin `held` into `node`'s IOMMU domain with `flags`, for the process whose
/// end is `owner` (`object::pin`'s quarantine).
fn pin_through(
    node: &DeviceNode,
    held: crate::user::vmo::Held,
    flags: ferrix_paging::MapFlags,
    owner: Arc<object::process::Exit>,
) -> Result<Arc<object::pin::Pin>, Errno> {
    let domain = domain_of_call(node)?;
    let pin = object::pin::Pin::new(node, &domain, held, flags, owner).map_err(pin_status)?;
    fallible::try_arc(pin).map_err(|_| status::NO_MEMORY)
}

/// The status a refused pin travels as.
fn pin_status(why: object::pin::PinError) -> Errno {
    match why {
        object::pin::PinError::Domain(why) => domain_status(why),
        object::pin::PinError::NoMemory => status::NO_MEMORY,
        object::pin::PinError::LimitReached => status::LIMIT_REACHED,
        object::pin::PinError::QuarantineFull => status::QUARANTINE_FULL,
    }
}

/// `device_set_limit`.
///
/// The device's pin budget, set by whoever holds `SET_LIMIT` on it: `devmgr`,
/// which hands its drivers the device without it, so the budget is the
/// delegator's as a job's limits are (`docs/NVIDIA.md` §12.2). The budget
/// belongs to the node, through its domain, and outlives every driver.
/// `BAD_STATE` while the device has live pins, and `NO_MEMORY` past the
/// kernel's ceiling, with nothing changed.
///
/// Every answer on a device handle is audited, as `job_set_limit`'s is: a
/// set as `DEVICE_LIMIT_SET`, a refusal -- `SET_LIMIT` missing included --
/// as `DEVICE_LIMIT`, each with the device, the limit, and the old and new
/// values. So the rights refusal is made here, with the device in hand,
/// rather than by `device_in`, and `record_call` leaves this call to it.
fn device_set_limit(
    process: &Process,
    device: Handle,
    which: u64,
    value: u64,
) -> Result<usize, Errno> {
    let (node, rights) = device_and_rights(process, device)?;
    let mut old = if which == types::DEVICE_LIMIT_ISOLATED_INTERRUPTS {
        u64::from(node.isolated_marked())
    } else {
        object::pin::budget_of(&node) as u64
    };
    let answered = set_limit_on(&node, rights, which, value).map(|was| {
        old = was as u64;
        0
    });
    audit::device_limit(
        audit::Subject::of(process),
        node.index(),
        which,
        [old, value],
        &answered,
    );
    answered
}

/// [`device_set_limit`]'s decision on `node` for a handle with `rights`:
/// the budget it replaced, or why not.
fn set_limit_on(node: &DeviceNode, rights: Rights, which: u64, value: u64) -> Result<usize, Errno> {
    if !rights.contains(Rights::SET_LIMIT) {
        return Err(status::ACCESS_DENIED);
    }
    if which == types::DEVICE_LIMIT_ISOLATED_INTERRUPTS {
        return set_isolated_mark(node, value);
    }
    if which != types::DEVICE_LIMIT_PIN_PAGES {
        return Err(status::INVALID_ARGS);
    }
    // A node nothing behind which reaches memory has no budget to set, and
    // gets no domain to keep one in.
    if !node.reaches_memory() {
        return Err(status::WRONG_TYPE);
    }
    // A budget no `usize` holds is past any ceiling.
    let pages = usize::try_from(value).map_err(|_| status::NO_MEMORY)?;
    let domain = domain_of_call(node)?;
    object::pin::set_budget(&domain, pages).map_err(|why| match why {
        object::pin::BudgetError::LivePins => status::BAD_STATE,
        object::pin::BudgetError::PastCeiling => status::NO_MEMORY,
    })
}

/// The device node a handle names, and the rights the handle carries.
fn device_and_rights(
    process: &Process,
    device: Handle,
) -> Result<(Arc<DeviceNode>, Rights), Errno> {
    process.with_handles(|table| {
        let (object, rights) = table.get(device).map_err(table_error)?;
        let Object::Device(node) = object else {
            return Err(status::WRONG_TYPE);
        };
        Ok((Arc::clone(node), rights))
    })
}

/// `device_get_limit`. Any device handle will do: the numbers say what a
/// pin may take, which a driver may know.
/// The isolated-interrupts mark, set-once (`L.device.27`, G5): a value other
/// than 0 sets it, and 0 on a marked node would clear it, which is refused.
/// Answers what the mark was.
fn set_isolated_mark(node: &DeviceNode, value: u64) -> Result<usize, Errno> {
    let was = node.isolated_marked();
    if value == 0 {
        return if was {
            Err(status::ACCESS_DENIED)
        } else {
            Ok(0)
        };
    }
    node.mark_isolated();
    Ok(usize::from(was))
}

/// The device's domain, then its bus mastering: a pin the domain is
/// refused for leaves bus mastering off (ledger 4108 (1)), and a device
/// whose switch cannot be reached gets no pin.
fn domain_then_dma(node: &DeviceNode) -> Result<(), Errno> {
    let _ = domain_of_call(node)?;
    node.enable_dma().map_err(|_| status::BAD_STATE)
}

/// The domain a native call reaches: `BAD_STATE` on an explicit node nobody
/// bound, none made on the way (`L.device.68`).
fn domain_of_call(node: &DeviceNode) -> Result<Arc<crate::iommu::Domain>, Errno> {
    if node.unproven() {
        return Err(status::BAD_STATE);
    }
    node.domain_for_call().map_err(|why| match why {
        crate::device::DomainAnswer::Unbound => status::BAD_STATE,
        crate::device::DomainAnswer::NoMemory => status::NO_MEMORY,
    })
}

/// K14's grant at each call that gives a driver a device's vector, aperture or
/// pin (`docs/microkernel/K14.md` §5): on a node that needs it, the calling process
/// passes, or `BAD_STATE` and its own event. A pass is recorded: from then on the
/// space takes no change from outside, and its job's tree no new supervisor.
pub(crate) fn certified_grant(process: &Process, node: &DeviceNode) -> Result<(), Errno> {
    if !node.needs_certified() {
        return Ok(());
    }
    if !takes_grant(process) {
        let refused = status::BAD_STATE;
        audit::record(
            audit::UNMEASURED,
            audit::Outcome::Refused,
            i16::try_from(refused.0).unwrap_or(i16::MAX),
            audit::Subject::of(process),
            audit::Target {
                kind: audit::target::NONE,
                id: 0,
            },
            [1, 0, 0],
        );
        return Err(refused);
    }
    Ok(())
}

/// K14's whole test (§5, ledger 6343): it passes, nothing that does not supervises its job,
/// and from here on it is held to the list. Each side of a grant and a supervisor's attach
/// publishes its word, then reads the other's, both sequentially consistent, so that one
/// of two at once sees the other: a refused grant leaves the stricter state, by design.
fn takes_grant(process: &Process) -> bool {
    if !process.own_space().passes() || !process.own_space().try_grant() {
        return false;
    }
    process.job().note_grant();
    !process.job().supervised_from_outside()
}

/// A by-handle change to a space from `process`, K14 §5's rule: refused once the
/// space was granted, a mark on it if the caller does not pass, or from anyone outside
/// once its process has started. The mark is made before the change. Read in two
/// steps, so that the caller's pass is had before the target's layout lock and no two
/// spaces' locks nest (G.1), and the test made under that lock, the one the start is
/// marked under (G.2).
struct ByHandle {
    outside: bool,
    caller_passes: bool,
}

impl ByHandle {
    fn of(process: &Process, target: &AddressSpace) -> ByHandle {
        let outside = !core::ptr::eq(Arc::as_ptr(process.own_space()), target);
        ByHandle {
            outside,
            caller_passes: outside && process.own_space().passes(),
        }
    }

    /// Under `target`'s layout lock.
    fn apply(&self, target: &AddressSpace) -> Result<(), Errno> {
        if self.outside && !target.reached(self.caller_passes) {
            return Err(status::BAD_STATE);
        }
        Ok(())
    }
}

/// [`ByHandle`] for a call that changes nothing of the space's layout itself.
fn reach_into(process: &Process, target: &AddressSpace) -> Result<(), Errno> {
    let reach = ByHandle::of(process, target);
    let _layout = target.layout();
    reach.apply(target)
}

/// `device_bind_domain` (`docs/microkernel/K8.md` §2).
///
/// `BIND_DOMAIN` is on the handle `devmgr` keeps. A successful bind writes no
/// audit record: it grants nothing until a driver pins (K8.7). A refusal on
/// the rights, or on an untranslated domain, is `ACCESS_DENIED` and so the
/// funnel's RIGHTS record; the other refusals write none.
///
/// Verifies through `object::authority_check`: L.device.66, L.device.69.
fn device_bind_domain(process: &Process, device: Handle) -> Result<usize, Errno> {
    use crate::device::BindRefusal;
    let node = device_in(process, device, Rights::MANAGE | Rights::BIND_DOMAIN)?;
    // A passing holder may bind an untranslated node that needs one (BA.10).
    let admitted = crate::discovery::devmgr::unisolated_allowed()
        || (node.needs_certified() && process.own_space().passes());
    let bound = node.bind_domain(admitted);
    // A controller that can be asked shows its unit before anything of it is
    // given out; once a boot, so a second bind asks nothing.
    if matches!(bound, Ok(()) | Err(BindRefusal::Already)) {
        node.ask_canary(crate::discovery::devmgr::unisolated_allowed());
    }
    bound.map(|()| 0).map_err(|why| match why {
        BindRefusal::NoDma => status::WRONG_TYPE,
        BindRefusal::Already => status::ALREADY_BOUND,
        BindRefusal::Untranslated => status::UNTRANSLATED,
        BindRefusal::Held => status::LIMIT_REACHED,
        BindRefusal::NoMemory => status::NO_MEMORY,
    })
}

/// `device_served` (`docs/microkernel/M5-LIFT.md` §11, `docs/microkernel/BTRFSD.md`, BD.1): what a core in the
/// kernel does at an accepted HELLO, for a core that is not in the kernel. devmgr
/// calls it on a server's word, and calling it early widens nothing the driver it
/// holds the handle of could not already reach: V-20.
#[cfg(ferrix_personality = "user")]
fn device_served(process: &Process, device: Handle) -> Result<usize, Errno> {
    let node = device_in(process, device, Rights::MANAGE)?;
    // The two kernel steps a HELLO to the in-kernel core makes. A live driver
    // holds MANAGE as well and could call this too: today's HELLO is the same
    // trust. Releasing the quarantine early widens nothing translated, where
    // an unmapped page faults, and untranslated only an unisolated or K14
    // node is admitted (K8.3).
    node.served().map_err(|_| status::BAD_STATE)?;
    // Any live driver holding MANAGE can call this, so the line is said only when the
    // figure moves (ledger 6933 BF.4, BA.6).
    static LAST_SAID: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(u64::MAX);
    let held = crate::user::vmo::server_held_pages();
    if LAST_SAID.swap(held, core::sync::atomic::Ordering::Relaxed) != held {
        crate::console::println!(
            "  served   a next driver accepted; {held} pages held for servers, {}",
            node.location()
        );
    }
    Ok(0)
}

/// The most bytes [`vmo_hold`] holds: a ring and a driver's data region, which
/// a kernel core held with no more than these, never a disk's worth.
#[cfg(ferrix_personality = "user")]
const HOLD_MOST_PAGES: u64 = (64 * 1024 * 1024) / 4096;

/// `vmo_hold` (BD.2, H.1, H.2): a server's hold of a VMO a driver made, which
/// its decommit or its job's limit can then not fault.
///
/// The bound comes first, and every page is committed on the charge of the job
/// that pays for the object: the driver's, so a sparse VMO costs the server
/// nothing but the list of frames, bounded by [`HOLD_MOST_PAGES`], and at its
/// limit the driver is the one refused. A user kernel's ring 0 makes nothing
/// write-combining (ledger 6426), so no view is taken here.
#[cfg(ferrix_personality = "user")]
fn vmo_hold(process: &Process, vmo: Handle) -> Result<usize, Errno> {
    let vmo =
        process.with_handles(|table| unpaged_vmo_in(table, vmo, Rights::READ | Rights::MAP))?;
    if !vmo.is_anonymous() {
        return Err(status::BAD_STATE);
    }
    let pages = vmo.len_pages();
    if pages > HOLD_MOST_PAGES {
        return Err(status::INVALID_ARGS);
    }
    let held = vmo.hold_whole_on_payer().map_err(vmo_error)?;
    let object = Object::Held(fallible::try_arc(held).map_err(|_| status::NO_MEMORY)?);
    insert_new(process, object, Rights(Rights::TRANSFER.0))
}

/// `device_isolation`: how the device is isolated, as
/// `DEVICE_ISOLATION_*` bits (`L.device.27`).
///
/// Bit 0 answers for the domain the device has, made here if no pin has
/// made it yet: devmgr asks before it starts the driver, while nothing is
/// pinned, and the domain is the node's for life, so the answer is the one
/// the driver's pins will get (`L.device.55`). On an explicit node none is
/// made here: an unbound one answers untranslated, and devmgr binds first
/// (`L.device.68`). A node that can be given no
/// domain -- one reaching no memory, a function whose identity domain is
/// held -- answers 0. A refused or yielded node's domain may be made too,
/// which widens nothing: a domain maps only what is pinned into it, and
/// such a node is given no pins.
fn device_isolation(process: &Process, device: Handle) -> Result<usize, Errno> {
    let node = device_in(process, device, Rights::NONE)?;
    let translated = node
        .domain_for_call()
        .is_ok_and(|domain| domain.translated())
        && !node.unproven()
        && !node.excused();
    let mut bits = 0;
    if translated {
        bits |= types::DEVICE_ISOLATION_DMA_TRANSLATED;
    }
    if node.interrupts_isolated() {
        bits |= types::DEVICE_ISOLATION_INTERRUPTS;
    }
    // A node that reaches no memory has no DMA to isolate (`L.device.57`).
    if !node.reaches_memory() {
        bits |= types::DEVICE_ISOLATION_NO_DMA;
    }
    // What its driver says goes through the kernel's own checks, so neither
    // memory nor an interrupt is in its reach.
    if crate::held::holds(&node) {
        bits |= ferrix_native_abi::queue::HELD;
    }
    if node.confined() {
        bits |= types::DEVICE_ISOLATION_CONFINED;
    }
    Ok(bits as usize)
}

fn device_get_limit(process: &Process, device: Handle, which: u64) -> Result<usize, Errno> {
    let node = device_in(process, device, Rights::NONE)?;
    match which {
        types::DEVICE_LIMIT_ISOLATED_INTERRUPTS => Ok(usize::from(node.isolated_marked())),
        types::DEVICE_LIMIT_PIN_PAGES => Ok(object::pin::budget_of(&node)),
        types::DEVICE_LIMIT_PIN_CEILING => Ok(object::pin::ceiling()),
        types::DEVICE_LIMIT_PIN_ROOM => Ok(node
            .domain_made()
            .map_or_else(object::pin::ceiling_room, |domain| {
                object::pin::room(&domain)
            })),
        _ => Err(status::INVALID_ARGS),
    }
}

/// The status a refused pin travels as.
fn domain_status(why: crate::iommu::DomainError) -> Errno {
    use crate::iommu::DomainError;
    match why {
        DomainError::Empty => status::INVALID_ARGS,
        DomainError::OutOfRange | DomainError::Tables => status::NO_MEMORY,
        DomainError::AlreadyPinned => status::ALREADY_BOUND,
        DomainError::Foreign | DomainError::Unit(_) => status::BAD_STATE,
        DomainError::Reserved => status::ACCESS_DENIED,
    }
}

/// `vmo_pin_addresses`. Writes up to `capacity` device addresses, and answers
/// how many pages the pin holds.
fn vmo_pin_addresses(
    process: &Process,
    pin: Handle,
    at: u64,
    capacity: u64,
) -> Result<usize, Errno> {
    let pin = process.with_handles(|table| {
        let (object, rights) = table.get(pin).map_err(table_error)?;
        let Object::Pin(pin) = object else {
            return Err(status::WRONG_TYPE);
        };
        if !rights.contains(Rights::READ) {
            return Err(status::ACCESS_DENIED);
        }
        Ok(Arc::clone(pin))
    })?;
    let addresses = pin.addresses();
    let count =
        usize::try_from(capacity).map_or(addresses.len(), |capacity| capacity.min(addresses.len()));
    let bytes = fallible::try_collect(
        addresses
            .iter()
            .take(count)
            .flat_map(|address| address.to_ne_bytes()),
    );
    let written = match &bytes {
        Err(_) => Err(status::NO_MEMORY),
        Ok(bytes) if bytes.is_empty() => Ok(()),
        Ok(bytes) => uaccess::copy_to_user(process.own_space(), at, bytes).map_err(fault),
    };
    drop(bytes);
    let pages = addresses.len();
    object::dispose([Object::Pin(pin)]);
    written.map(|()| pages)
}

/// `io_mapping_map`. A zero address means wherever it fits.
fn io_mapping_map(
    process: &Process,
    mapping: Handle,
    address: u64,
    combining: bool,
) -> Result<usize, Errno> {
    let mapping = process.with_handles(|table| {
        let (object, rights) = table.get(mapping).map_err(table_error)?;
        let Object::IoMapping(mapping) = object else {
            return Err(status::WRONG_TYPE);
        };
        if !rights.contains(Rights::MAP) {
            return Err(status::ACCESS_DENIED);
        }
        Ok(Arc::clone(mapping))
    })?;
    // Gathered stores reach a register as one burst, or out of order: only
    // memory the device says reads have no side effects on may combine. The
    // driver is trusted to combine only memory: the prefetchable bit is the
    // device's own claim. And on x86-64 not before every processor's PAT has
    // its write-combining entry, without which the mapping would be
    // write-through.
    if combining && (!mapping.prefetchable() || !object::io_mapping::combining_ready()) {
        return Err(status::INVALID_ARGS);
    }
    let at = (address != 0).then_some(address);
    let mapped = mapping
        .map_into(process.caller_space(), at, combining)
        .map_err(space_status)?;
    usize::try_from(mapped).map_err(|_| status::INVALID_ARGS)
}

/// `vmo_map`.
///
/// Always shared; [`crate::user::space::AddressSpace::map_object`] says why.
/// The protection needs the rights that grant it, so a read-only handle maps
/// read-only or not at all. Every mapping reads, because none of the
/// processors Ferrix runs on can make a user page writable and not readable.
fn vmo_map(
    process: &Process,
    vmo: Handle,
    address: u64,
    length: u64,
    protection: u64,
    offset_at: u64,
) -> Result<usize, Errno> {
    let bits = u32::try_from(protection).map_err(|_| status::INVALID_ARGS)?;
    // A safety partition maps what it chose and no pager's object: the
    // kernel's part of K3's assumption of use (`docs/microkernel/K3.md` §5).
    let no_pager = bits & MAP_NO_PAGER != 0;
    let write = match bits & !MAP_NO_PAGER {
        MAP_READ => false,
        bits if bits == MAP_READ | MAP_WRITE => true,
        _ => return Err(status::INVALID_ARGS),
    };
    let needed = if write {
        Rights::MAP | Rights::READ | Rights::WRITE
    } else {
        Rights::MAP | Rights::READ
    };
    let (vmo, held) = process.with_handles(|table| vmo_held(table, vmo, needed))?;
    if no_pager && vmo.is_pager_backed() {
        return Err(status::WRONG_TYPE);
    }
    let offset = read_u64(process, offset_at)?;
    let flags = VmaFlags {
        write,
        ..VmaFlags::READ
    };
    // Never executable here, whatever the handle carries: an executable
    // mapping is `space_map`'s, through a space handle with `EXECUTE`.
    let ceiling = Ceiling::Handle {
        write: held.contains(Rights::WRITE),
        execute: false,
    };
    let at = (address != 0).then_some(address);
    may_map_at(process, &vmo, process.exit().level())?;
    let mapped = process
        .caller_space()
        .map_by_handle(at, length, vmo, offset, flags, ceiling)
        .map_err(space_status)?;
    usize::try_from(mapped).map_err(|_| status::INVALID_ARGS)
}

/// The VMO a handle names and the rights it carries, if they include
/// `needed`.
fn vmo_held(table: &HandleTable, vmo: Handle, needed: Rights) -> Result<(Arc<Vmo>, Rights), Errno> {
    let (object, rights) = table.get(vmo).map_err(table_error)?;
    let Object::Vmo(vmo) = object else {
        return Err(status::WRONG_TYPE);
    };
    if !rights.contains(needed) {
        return Err(status::ACCESS_DENIED);
    }
    Ok((Arc::clone(vmo), rights))
}

/// What a protection word asks for, as `(write, execute)`: `MAP_READ`,
/// `MAP_READ | MAP_WRITE` or `MAP_READ | MAP_EXECUTE`. Writable and
/// executable together is never valid (ASR-2), nor is any other bit;
/// `SPACE_MAP` takes `MAP_NO_PAGER` off before it asks.
fn space_protection(protection: u64) -> Result<(bool, bool), Errno> {
    match u32::try_from(protection) {
        Ok(MAP_READ) => Ok((false, false)),
        Ok(bits) if bits == MAP_READ | MAP_WRITE => Ok((true, false)),
        Ok(bits) if bits == MAP_READ | MAP_EXECUTE => Ok((false, true)),
        _ => Err(status::INVALID_ARGS),
    }
}

/// The space a handle names, if the handle carries `needed`.
fn space_in(process: &Process, space: Handle, needed: Rights) -> Result<Arc<SpaceRef>, Errno> {
    space_held(process, space, needed).map(|(space, _)| space)
}

/// The space a handle names and the rights it carries, if they include
/// `needed`.
fn space_held(
    process: &Process,
    space: Handle,
    needed: Rights,
) -> Result<(Arc<SpaceRef>, Rights), Errno> {
    process.with_handles(|table| {
        let (object, rights) = table.get(space).map_err(table_error)?;
        let Object::Space(space) = object else {
            return Err(status::WRONG_TYPE);
        };
        if !rights.contains(needed) {
            return Err(status::ACCESS_DENIED);
        }
        Ok((Arc::clone(space), rights))
    })
}

/// `vmo_executable`.
///
/// The handle is taken out and a new one put in under one hold of the table,
/// with room for it had first, so the VMO is under exactly one of the two
/// handles throughout and a refusal changes nothing.
fn vmo_executable(process: &Process, vmo: Handle, options: u64) -> Result<usize, Errno> {
    match options {
        0 => {
            // In a measured job only a sealed image is ever run (K14 §3).
            if process.caller_space().is_measured() {
                return Err(unmeasured(process, NativeCall::VmoExecutable));
            }
        }
        types::VMO_SEAL => {
            // Freeze and hash outside the table's lock: the hash runs long.
            // WRITE is the authority to freeze the object for every other
            // holder of it too, which K14.9 accepts.
            let held = process.with_handles(|table| {
                vmo_in(table, vmo, Rights::READ | Rights::MAP | Rights::WRITE)
            })?;
            let _ = held.seal().map_err(|why| match why {
                SealRefusal::Kind
                | SealRefusal::Busy
                | SealRefusal::Shared
                | SealRefusal::Already => status::BAD_STATE,
                SealRefusal::TooLong => status::INVALID_ARGS,
                SealRefusal::NoMemory => status::NO_MEMORY,
            })?;
        }
        _ => return Err(status::INVALID_ARGS),
    }
    let placed = process.with_handles(|table| {
        let _ = vmo_held(table, vmo, Rights::MAP | Rights::READ).map_err(|why| (why, None))?;
        // FALLIBLE: the handle table's reserve refuses with `TableError::NoMemory`.
        let reserved = table.reserve(1);
        reserved.map_err(|error| (table_error(error), None))?;
        let (object, held) = table
            .remove(vmo)
            .map_err(|error| (table_error(error), None))?;
        let rights = Rights((held.0 & !Rights::WRITE.0) | Rights::EXECUTE.0);
        // FALLIBLE: the handle table's insert hands the object back.
        let inserted = table.insert(object, rights);
        inserted.map_err(|object| (status::NO_HANDLES, Some(object)))
    });
    match placed {
        Ok(handle) => Ok(returned(handle)),
        Err((why, object)) => {
            // Not reached with room reserved; were it, the VMO goes.
            object::dispose(object);
            Err(why)
        }
    }
}

/// An executable mapping refused for want of a measurement: its own audit
/// event, and `BAD_STATE`, so the funnel writes no RIGHTS record for it
/// (`docs/microkernel/K14.md`, K14 Q2).
fn unmeasured(process: &Process, call: NativeCall) -> Errno {
    let refused = status::BAD_STATE;
    audit::record(
        audit::UNMEASURED,
        audit::Outcome::Refused,
        i16::try_from(refused.0).unwrap_or(i16::MAX),
        audit::Subject::of(process),
        audit::Target {
            kind: audit::target::NONE,
            id: 0,
        },
        [u32::try_from(nr::number(call)).unwrap_or(u32::MAX), 0, 0],
    );
    refused
}

/// `vmo_digest`.
fn vmo_digest(process: &Process, vmo: Handle, out: u64) -> Result<usize, Errno> {
    let vmo = process.with_handles(|table| vmo_in(table, vmo, Rights::READ))?;
    if !vmo.is_sealed() {
        return Err(status::BAD_STATE);
    }
    let digest = vmo.digest().ok_or(status::SHOULD_WAIT)?;
    uaccess::copy_to_user(process.own_space(), out, &digest).map_err(|_| status::FAULT)?;
    Ok(0)
}

/// `process_images`: the kernel's record of what a process was given to run.
/// No call reaches inside the process through this: it is the kernel's list,
/// not the process's memory (`Rights::PROCESS`).
fn process_images(
    process: &Process,
    target: Handle,
    out: u64,
    capacity: u64,
) -> Result<usize, Errno> {
    let child = process.with_handles(|table| {
        let (object, held) = table.get(target).map_err(table_error)?;
        let Object::Process(child) = object else {
            return Err(status::WRONG_TYPE);
        };
        if !held.contains(Rights::MANAGE) {
            return Err(status::ACCESS_DENIED);
        }
        // Only a process made through the native ABI has a way back to it.
        child.control().map(Arc::clone).ok_or(status::ACCESS_DENIED)
    })?;
    let host = child.host().ok_or(status::BAD_STATE)?;
    let space = host.core().own_space();
    let mut digests = [[0_u8; 32]; crate::user::space::MAX_IMAGES];
    let count = space.images_into(&mut digests);
    let wanted = usize::try_from(capacity).unwrap_or(usize::MAX).min(count);
    for (index, digest) in digests.iter().take(wanted).enumerate() {
        let at = out.checked_add(index as u64 * 32).ok_or(status::FAULT)?;
        uaccess::copy_to_user(process.own_space(), at, digest).map_err(|_| status::FAULT)?;
    }
    Ok(if space.is_measured() {
        count
    } else {
        count | types::IMAGES_UNMEASURED
    })
}

/// `process_space`.
///
/// Only a process `process_create` made, through a handle carrying its
/// `Control` and `MANAGE`, and only before it starts: once its task is
/// listed, or once it has ended, no call reaches its memory from a process
/// handle (`docs/microkernel/K2.md` §2.2). A space handle taken before the
/// start keeps its rights after it.
fn process_space(process: &Process, target: Handle, rights: u64) -> Result<usize, Errno> {
    let rights = match Requested::from_register(rights).ok_or(status::INVALID_ARGS)? {
        Requested::Same => Rights::SPACE,
        Requested::Exactly(rights) if Rights::SPACE.contains(rights) => rights,
        Requested::Exactly(_) => return Err(status::INVALID_ARGS),
    };
    let control = process.with_handles(|table| {
        let (object, held) = table.get(target).map_err(table_error)?;
        let Object::Process(child) = object else {
            return Err(status::WRONG_TYPE);
        };
        if !held.contains(Rights::MANAGE) {
            return Err(status::ACCESS_DENIED);
        }
        // A process the kernel started has no way back: nothing inside it is
        // reachable from its handle.
        child.control().map(Arc::clone).ok_or(status::ACCESS_DENIED)
    })?;
    let child = control.host().ok_or(status::BAD_STATE)?;
    let core = child.core();
    reach_into(process, core.own_space())?;
    // Counted first, then judged: `execve` reads the count, so a child that starts
    // and execs a set-id file between the two either sees this handle and raises
    // nothing, or has started by the test below, and the handle goes unanswered
    // (ledger 6162 N1, L.object.309).
    let space = SpaceRef::of(
        Arc::clone(core.own_space()),
        core.quota_slot(),
        core.exit().level(),
    )
    .map_err(|_| status::NO_MEMORY)?;
    if !control.is_unstarted() || core.is_terminated() || core.with_tasks(|tasks| !tasks.is_empty())
    {
        return Err(status::BAD_STATE);
    }
    insert_new(process, Object::Space(space), rights)
}

/// `space_create`.
fn space_create(process: &Process) -> Result<usize, Errno> {
    let space = SpaceRef::create(process.exit().level()).map_err(|_| status::NO_MEMORY)?;
    // A measured caller's new space is measured, sticky from here (K14.7).
    if process.caller_space().is_measured() {
        space.space().measure();
    }
    insert_new(process, Object::Space(space), Rights::SPACE)
}

/// `space_map`: [`vmo_map`] into the space the handle names, with
/// executable mappings through handles that carry `EXECUTE`
/// (`docs/microkernel/K2.md` §2.3, §2.4).
/// `SPACE_WINDOW` and `SPACE_PLACE`'s look-ups (`native::lift`).
#[cfg(ferrix_personality = "user")]
pub(crate) fn lift_space(
    process: &Process,
    space: u64,
    needed: Rights,
) -> Result<Arc<SpaceRef>, Errno> {
    let handle = Handle(u32::try_from(space).map_err(|_| status::BAD_HANDLE)?);
    let target = space_in(process, handle, needed)?;
    reach_into(process, target.space())?;
    Ok(target)
}
#[cfg(ferrix_personality = "user")]
pub(crate) fn lift_vmo(
    process: &Process,
    vmo: u64,
    needed: Rights,
) -> Result<(Arc<Vmo>, Rights), Errno> {
    let handle = Handle(u32::try_from(vmo).map_err(|_| status::BAD_HANDLE)?);
    process.with_handles(|table| vmo_held(table, handle, needed))
}
#[cfg(ferrix_personality = "user")]
pub(crate) fn lift_space_status(why: SpaceError) -> Errno {
    space_status(why)
}

fn space_map(
    process: &Process,
    space: Handle,
    vmo: Handle,
    address: u64,
    length: u64,
    protection: u64,
    offset_at: u64,
) -> Result<usize, Errno> {
    // As `vmo_map`: a safety partition maps no pager's object it did not
    // choose, by handle no more than into itself (L.object.231).
    let no_pager = protection & u64::from(MAP_NO_PAGER) != 0;
    let (write, execute) = space_protection(protection & !u64::from(MAP_NO_PAGER))?;
    let on_space = if execute {
        Rights::MAP | Rights::EXECUTE
    } else {
        Rights::MAP
    };
    let target = space_in(process, space, on_space)?;
    let reach = ByHandle::of(process, target.space());
    #[cfg(ferrix_personality = "user")]
    if target.space().is_window() {
        return Err(status::BAD_STATE);
    }
    let mut on_vmo = Rights::MAP | Rights::READ;
    if write {
        on_vmo = on_vmo | Rights::WRITE;
    }
    // `EXECUTE` on the VMO handle is the ceiling's to require: an executable
    // mapping past it is refused by the space, `ACCESS_DENIED` as any right.
    let (vmo, held) = process.with_handles(|table| vmo_held(table, vmo, on_vmo))?;
    if no_pager && vmo.is_pager_backed() {
        return Err(status::WRONG_TYPE);
    }
    let offset = read_u64(process, offset_at)?;
    let flags = VmaFlags {
        write,
        execute,
        ..VmaFlags::READ
    };
    let ceiling = Ceiling::Handle {
        write: held.contains(Rights::WRITE),
        execute: held.contains(Rights::EXECUTE),
    };
    let at = (address != 0).then_some(address);
    // At the level of the space it lands in, not the caller's.
    may_map_at(process, &vmo, target.level())?;
    let _layout = target.space().layout();
    reach.apply(target.space())?;
    let mapped = target
        .charging_owner(|| {
            target
                .space()
                .map_by_handle(at, length, vmo, offset, flags, ceiling)
        })
        .map_err(|why| match why {
            SpaceError::Unmeasured => unmeasured(process, NativeCall::SpaceMap),
            why => space_status(why),
        })?;
    usize::try_from(mapped).map_err(|_| status::INVALID_ARGS)
}

/// `space_unmap`: `munmap` in the space the handle names.
fn space_unmap(
    process: &Process,
    space: Handle,
    address: u64,
    length: u64,
) -> Result<usize, Errno> {
    let target = space_in(process, space, Rights::MAP)?;
    let reach = ByHandle::of(process, target.space());
    if length == 0 || !address.is_multiple_of(PAGE_SIZE) || !length.is_multiple_of(PAGE_SIZE) {
        return Err(status::INVALID_ARGS);
    }
    let _layout = target.space().layout();
    reach.apply(target.space())?;
    target
        .space()
        .unmap(address, length)
        .map_err(space_status)?;
    Ok(0)
}

/// `space_protect`.
fn space_protect(
    process: &Process,
    space: Handle,
    address: u64,
    length: u64,
    protection: u64,
) -> Result<usize, Errno> {
    let (write, execute) = space_protection(protection)?;
    let needed = if execute {
        Rights::MAP | Rights::EXECUTE
    } else {
        Rights::MAP
    };
    let target = space_in(process, space, needed)?;
    #[cfg(ferrix_personality = "user")]
    if target.space().is_window() {
        return Err(status::NOT_SUPPORTED);
    }
    let reach = ByHandle::of(process, target.space());
    let flags = VmaFlags {
        write,
        execute,
        ..VmaFlags::READ
    };
    let _layout = target.space().layout();
    reach.apply(target.space())?;
    target
        .space()
        .protect_by_handle(address, length, flags)
        .map_err(|why| match why {
            ProtectRefused::NotByHandle => status::BAD_STATE,
            ProtectRefused::Beyond if execute && target.space().is_measured() => {
                unmeasured(process, NativeCall::SpaceProtect)
            }
            ProtectRefused::Beyond => status::ACCESS_DENIED,
            ProtectRefused::Space(why) => space_status(why),
        })?;
    Ok(0)
}

/// `space_allocate`: private anonymous memory in the space the handle
/// names, copied on write by a clone (`docs/microkernel/K2.md` §2.3).
fn space_allocate(
    process: &Process,
    space: Handle,
    address: u64,
    length: u64,
    protection: u64,
) -> Result<usize, Errno> {
    // Protection 0 here alone: a reservation with no access, which a creator
    // protects later (`L.object.297`); `SPACE_MAP` and `SPACE_PROTECT` refuse it.
    let (readable, (write, execute)) = if protection == 0 {
        (false, (false, false))
    } else {
        (true, space_protection(protection)?)
    };
    // Private memory has no VMO handle to ask: the space handle's EXECUTE is
    // the only right an executable allocation needs, and it is asked here.
    let runnable = if execute {
        Rights::EXECUTE
    } else {
        Rights::NONE
    };
    let target = space_in(process, space, Rights::MAP | runnable)?;
    let reach = ByHandle::of(process, target.space());
    let flags = VmaFlags {
        read: readable,
        write,
        execute,
        ..VmaFlags::NONE
    };
    let at = (address != 0).then_some(address);
    let _layout = target.space().layout();
    reach.apply(target.space())?;
    let mapped = target
        .charging_owner(|| target.space().allocate_by_handle(at, length, flags))
        .map_err(|why| match why {
            SpaceError::Unmeasured => unmeasured(process, NativeCall::SpaceAllocate),
            why => space_status(why),
        })?;
    usize::try_from(mapped).map_err(|_| status::INVALID_ARGS)
}

/// `space_clone`: a copy-on-write clone of the space the handle names, as
/// `fork` clones one, answered with the handle's own rights and never more.
fn space_clone(process: &Process, space: Handle) -> Result<usize, Errno> {
    let (source, rights) = space_held(process, space, Rights::READ)?;
    #[cfg(ferrix_personality = "user")]
    if source.space().is_window() {
        return Err(status::NOT_SUPPORTED);
    }
    // Clone launders nothing: a measured caller takes no copy of a space that
    // may hold unsealed executable regions (K14.6). The clone keeps the
    // source's state, either way, in `AddressSpace::fork`.
    if process.caller_space().is_measured() && !source.space().is_measured() {
        return Err(unmeasured(process, NativeCall::SpaceClone));
    }
    // Nothing forks a region (`docs/microkernel/K11.md` §2.2).
    if source.space().is_region() {
        return Err(status::NOT_SUPPORTED);
    }
    // A clone keeps every mapping's VMO at the source's level: a space of another
    // level is not cloned (`docs/microkernel/K17.md` §3).
    if source.level() != process.exit().level() {
        record_level(
            process,
            audit::target::HANDLE,
            0,
            process.exit().level(),
            source.level(),
        );
        return Err(status::ACCESS_DENIED);
    }
    let clone = source.clone_space().map_err(|_| status::NO_MEMORY)?;
    insert_new(process, Object::Space(clone), rights)
}

/// `space_write`: copy the caller's buffer into the space the handle names,
/// a page step at a time through one bounce page, as [`space_read`] copies
/// the other way: the caller's lock, then the target's, never both. A page
/// the step faults in, and the copy-on-write copy it makes, are the space
/// owner's; a write needs a writable region and never makes one.
fn space_write(
    process: &Process,
    space: Handle,
    address: u64,
    buffer: u64,
    length: u64,
) -> Result<usize, Errno> {
    let target = space_in(process, space, Rights::WRITE)?;
    #[cfg(ferrix_personality = "user")]
    if target.space().is_window() {
        return Err(status::NOT_SUPPORTED);
    }
    let reach = ByHandle::of(process, target.space());
    let length = usize::try_from(length)
        .unwrap_or(usize::MAX)
        .min(nr::SPACE_COPY_MAX);
    if length == 0 {
        return Ok(0);
    }
    let mut bounce =
        fallible::try_filled(0_u8, PAGE_SIZE as usize).map_err(|_| status::NO_MEMORY)?;
    space_steps(address, length, |done, to, step| {
        let from = buffer.checked_add(done as u64).ok_or(status::FAULT)?;
        let chunk = bounce.get_mut(..step).ok_or(status::FAULT)?;
        uaccess::copy_from_user(process.own_space(), from, chunk).map_err(fault)?;
        let chunk = bounce.get(..step).ok_or(status::FAULT)?;
        // Each step: a start or a grant can come between two (G.2).
        {
            let _layout = target.space().layout();
            reach.apply(target.space())?;
        }
        target.charging_owner(|| write_target(target.space(), to, chunk))
    })
}

/// Write `data` into `space` at `to`, all in one page, faulting the page in
/// for a write -- which copies a copy-on-write page -- with the space's own
/// fault, never `oom::fault`, if it is not there to be written yet.
fn write_target(space: &AddressSpace, to: u64, data: &[u8]) -> Result<(), Errno> {
    // As `read_target`.
    if to.saturating_add(data.len() as u64) > space.ceiling() {
        return Err(status::FAULT);
    }
    for _ in 0..SPACE_COPY_TRIES {
        match uaccess::copy_to_user_present(space, to, data) {
            Ok(true) => return Ok(()),
            Ok(false) => {}
            Err(_) => return Err(status::FAULT),
        }
        match space.fault(to, Access::WRITE) {
            Ok(()) => {}
            Err(why) if object::oom::is_charge_refusal(&why) => return Err(status::NO_MEMORY),
            Err(_) => return Err(status::FAULT),
        }
    }
    Err(status::FAULT)
}

/// How many times a by-handle copy faults one page in before it gives up: a
/// page taken away between the fault and the copy (reclaim, a racing unmap)
/// is faulted in again, but not for ever.
const SPACE_COPY_TRIES: usize = 4;

/// `space_read`: copy out of the space the handle names, a page step at a
/// time through one bounce page, a fallible allocation for the call's length.
///
/// Each step reads the target under the target's lock, with nothing else
/// held, and then writes the caller's buffer under the caller's lock: never
/// two spaces' locks at once (`user::space`'s lock order). At most
/// [`nr::SPACE_COPY_MAX`] bytes, so at most sixteen steps. A page the step
/// faults in is the space owner's to pay for, and a refusal at the owner's
/// limit is `NO_MEMORY` to the caller, with no throttle and no kill: the
/// fault is the space's own, not `oom::fault` (K2 review, ledger 2845 (3)).
fn space_read(
    process: &Process,
    space: Handle,
    address: u64,
    buffer: u64,
    length: u64,
) -> Result<usize, Errno> {
    let target = space_in(process, space, Rights::READ)?;
    #[cfg(ferrix_personality = "user")]
    if target.space().is_window() {
        return Err(status::NOT_SUPPORTED);
    }
    let length = usize::try_from(length)
        .unwrap_or(usize::MAX)
        .min(nr::SPACE_COPY_MAX);
    if length == 0 {
        return Ok(0);
    }
    let mut bounce =
        fallible::try_filled(0_u8, PAGE_SIZE as usize).map_err(|_| status::NO_MEMORY)?;
    space_steps(address, length, |done, from, step| {
        let chunk = bounce.get_mut(..step).ok_or(status::FAULT)?;
        target.charging_owner(|| read_target(target.space(), from, chunk))?;
        let to = buffer.checked_add(done as u64).ok_or(status::FAULT)?;
        let chunk = bounce.get(..step).ok_or(status::FAULT)?;
        uaccess::copy_to_user(process.own_space(), to, chunk).map_err(fault)
    })
}

/// Run a by-handle copy of `length` bytes from `address` a page step at a
/// time, `copy` taking each step's offset into the copy, its address in the
/// target and its length. The bytes copied: short at the first step that
/// fails, or that step's error if it is the first.
fn space_steps(
    address: u64,
    length: usize,
    mut copy: impl FnMut(usize, u64, usize) -> Result<(), Errno>,
) -> Result<usize, Errno> {
    let mut done = 0_usize;
    while done < length {
        let step = space_step(address, done, length)
            .and_then(|(at, step)| copy(done, at, step).map(|()| step));
        match step {
            Ok(step) => done += step,
            Err(why) if done == 0 => return Err(why),
            Err(_) => break,
        }
    }
    Ok(done)
}

/// The next step of a by-handle copy of `length` bytes from `address` with
/// `done` copied: its address in the target, and its length, which keeps it
/// in one page.
fn space_step(address: u64, done: usize, length: usize) -> Result<(u64, usize), Errno> {
    let from = address.checked_add(done as u64).ok_or(status::FAULT)?;
    let in_page = (PAGE_SIZE - from % PAGE_SIZE) as usize;
    Ok((from, in_page.min(length - done)))
}

/// Read `out.len()` bytes of `space` at `from`, all in one page, faulting
/// the page in with the space's own fault (never `oom::fault`) if it is not
/// there yet.
fn read_target(space: &AddressSpace, from: u64, out: &mut [u8]) -> Result<(), Errno> {
    // By the handle's space alone: never routed to a region, even for the
    // caller's own (`docs/microkernel/K11.md` §4).
    if from.saturating_add(out.len() as u64) > space.ceiling() {
        return Err(status::FAULT);
    }
    for _ in 0..SPACE_COPY_TRIES {
        match uaccess::copy_from_user_present(space, from, out) {
            Ok(true) => return Ok(()),
            Ok(false) => {}
            Err(_) => return Err(status::FAULT),
        }
        match space.fault(from, Access::READ) {
            Ok(()) => {}
            Err(why) if object::oom::is_charge_refusal(&why) => return Err(status::NO_MEMORY),
            Err(SpaceError::OutOfMemory) => return Err(status::NO_MEMORY),
            Err(_) => return Err(status::FAULT),
        }
    }
    Err(status::FAULT)
}

/// The status an address space's refusal travels as.
fn space_status(why: SpaceError) -> Errno {
    match why {
        SpaceError::OutOfMemory => status::NO_MEMORY,
        SpaceError::Refused(_) => status::ACCESS_DENIED,
        // Another mapping holds the pages with another memory type.
        SpaceError::OtherMemoryType => status::ALREADY_BOUND,
        // Not a right the caller lacks: the object has no measurement. Its own
        // event says so (`audit::UNMEASURED`), and the funnel writes no RIGHTS.
        SpaceError::Unmeasured | SpaceError::Backing(VmoError::Sealed) => status::BAD_STATE,
        SpaceError::ImagesFull => status::LIMIT_REACHED,
        SpaceError::NotUserRange(_)
        | SpaceError::BadRange
        | SpaceError::NotMapped(_)
        | SpaceError::Backing(_)
        | SpaceError::PastEnd(_)
        | SpaceError::Unreadable(_)
        | SpaceError::Evicted => status::INVALID_ARGS,
    }
}

/// The port a handle names, if it carries `needed`: for the port calls, and
/// for `port_fd`, which the load ring answers.
pub fn port_in(process: &Process, port: Handle, needed: Rights) -> Result<Arc<Port>, Errno> {
    process.with_handles(|table| {
        let (object, rights) = table.get(port).map_err(table_error)?;
        let Object::Port(port) = object else {
            return Err(status::WRONG_TYPE);
        };
        if !rights.contains(needed) {
            return Err(status::ACCESS_DENIED);
        }
        Ok(Arc::clone(port))
    })
}

/// `port_queue`. The kind and signals the caller wrote are ignored: a program
/// queues user packets, and may not forge a signal packet.
fn port_queue(process: &Process, port: Handle, packet: u64) -> Result<usize, Errno> {
    let port = port_in(process, port, Rights::WRITE)?;
    let key = read_u64(process, packet)?;
    let first = read_u64(process, packet.checked_add(16).ok_or(status::FAULT)?)?;
    let second = read_u64(process, packet.checked_add(24).ok_or(status::FAULT)?)?;
    crate::sched::trip::port_rung(port.waiters());
    port.queue_user(key, [first, second])
        .map_err(|_| status::SHOULD_WAIT)?;
    Ok(0)
}

/// `port_wait`.
///
/// A packet taken and then not delivered, because the caller's buffer
/// faulted, is put back at the head of the queue. The wait also ends when the
/// caller is killed, or another of its process's threads replaces the program,
/// for the reason `object_wait_one` gives.
fn port_wait(
    caller: &dyn Host,
    port: Handle,
    deadline_at: u64,
    packet_at: u64,
) -> Result<usize, Errno> {
    let process = caller.core();
    let port = port_in(process, port, Rights::READ)?;
    let deadline = if deadline_at == 0 {
        u64::MAX
    } else {
        read_u64(process, deadline_at)?
    };
    let packet = loop {
        // Trusting the queue, as `channel_write_read` does: no recheck, so a
        // driver waiting here with nothing to do is not woken 200 times a
        // second (backlog p2-138). No wake is missed:
        // - **A packet.** Every path that queues one (`Port::queue_user`,
        //   `queue_signal`, `queue_interrupt`, `put_back`, and an interrupt
        //   handler's `queue_from_interrupt` followed by `fire`'s wake)
        //   pushes under the port's queue lock and then wakes this queue,
        //   which takes its waiter lock. The wait lists the task and marks it
        //   blocked under that waiter lock, and only then reads the queue
        //   under its lock (`is_empty`). A push whose wake drains the list
        //   before the listing is seen by that read, through the two locks; a
        //   wake after the listing finds the task blocked and wakes it.
        // - **A kill and another thread's `execve`**, the `END` the core
        //   posts for every case `must_leave` answers true, read by
        //   `own_end` under `wait_trusting`'s fence pair with
        //   `sched::work::wake_posted`.
        // A task there was no memory to list still rechecks (F-23).
        let _ = port.waiters().wait_trusting_until(
            || !port.is_empty() || crate::sched::work::own_end() || must_leave(caller),
            deadline,
        );
        if must_leave(caller) || crate::sched::work::own_end() {
            return Err(Errno::EINTR);
        }
        // Another waiter on the same port may have taken the packet that
        // woke this one; that is a spurious wake-up, not a timeout.
        if let Some(packet) = port.take() {
            crate::sched::trip::port_taken(port.waiters(), packet.kind == types::PACKET_INTERRUPT);
            break packet;
        }
        if crate::timer::now_nanos() >= deadline {
            return Err(status::TIMED_OUT);
        }
    };
    if let Err(problem) =
        uaccess::copy_to_user(process.own_space(), packet_at, &packet_bytes(&packet))
    {
        port.put_back(packet);
        return Err(fault(problem));
    }
    Ok(0)
}

/// A packet as the ABI lays it out: key, kind, signals, two data words.
fn packet_bytes(packet: &PortPacket) -> [u8; 32] {
    let [first, second] = packet.data;
    let fields = packet
        .key
        .to_ne_bytes()
        .into_iter()
        .chain(packet.kind.to_ne_bytes())
        .chain(packet.signals.to_ne_bytes())
        .chain(first.to_ne_bytes())
        .chain(second.to_ne_bytes());
    let mut bytes = [0_u8; 32];
    for (slot, byte) in bytes.iter_mut().zip(fields) {
        *slot = byte;
    }
    bytes
}

/// `object_wait_async`.
///
/// Channels and jobs, whose signals change in task context under a lock the
/// registration can share. An interrupt reaches a port by being bound to
/// it, which is a call of its own; a VMO, a device node, an I/O mapping and a
/// port have no signal that changes, and are refused rather than accepted
/// into a registration that could never fire.
fn object_wait_async(
    process: &Process,
    watched: Handle,
    port: Handle,
    signals: u64,
    key_at: u64,
) -> Result<usize, Errno> {
    let wanted = Signals::from_register(signals).ok_or(status::INVALID_ARGS)?;
    if wanted == Signals::NONE || wanted.intersects(Signals::WRITABLE) {
        return Err(status::INVALID_ARGS);
    }
    let key = read_u64(process, key_at)?;
    let port = port_in(process, port, Rights::WRITE)?;
    let target = process.with_handles(|table| {
        let (object, rights) = table.get(watched).map_err(table_error)?;
        if !rights.contains(Rights::WAIT) {
            return Err(status::ACCESS_DENIED);
        }
        Ok(object.clone())
    })?;

    let Ok(observer) = Observer::new(&port, key, wanted) else {
        object::dispose([target]);
        return Err(status::NO_MEMORY);
    };
    let registered = observe(&target, observer);
    object::dispose([target]);
    match registered {
        None => Err(status::WRONG_TYPE),
        Some(Ok(())) => Ok(0),
        Some(Err(_)) => Err(status::NO_MEMORY),
    }
}

/// `timer_create` (`docs/microkernel/K10.md` §3): a disarmed timer on
/// `clock`, charged to the caller's job.
fn timer_create(process: &Process, clock: u64, options: u64) -> Result<usize, Errno> {
    let clock = match clock {
        types::TIMER_CLOCK_MONOTONIC => TimerClock::Monotonic,
        types::TIMER_CLOCK_BOOT => TimerClock::Boot,
        _ => return Err(status::INVALID_ARGS),
    };
    if options != 0 {
        return Err(status::INVALID_ARGS);
    }
    let timer = Timer::new(clock).map_err(|_| status::NO_MEMORY)?;
    insert_new(process, Object::Timer(timer), Rights::TIMER)
}

/// The timer a handle names, if it carries `needed`.
fn timer_in(process: &Process, timer: Handle, needed: Rights) -> Result<Arc<Timer>, Errno> {
    process.with_handles(|table| {
        let (object, rights) = table.get(timer).map_err(table_error)?;
        let Object::Timer(timer) = object else {
            return Err(status::WRONG_TYPE);
        };
        if !rights.contains(needed) {
            return Err(status::ACCESS_DENIED);
        }
        Ok(Arc::clone(timer))
    })
}

/// `timer_set`: the deadline and slack read whole through `spec_at`, on
/// every architecture.
fn timer_set(process: &Process, timer: Handle, spec_at: u64, options: u64) -> Result<usize, Errno> {
    if options & !types::TIMER_RELATIVE != 0 {
        return Err(status::INVALID_ARGS);
    }
    let timer = timer_in(process, timer, Rights::WRITE)?;
    let mut bytes = [0_u8; types::TIMER_SPEC_BYTES];
    let read = uaccess::copy_from_user(process.own_space(), spec_at, &mut bytes).map_err(fault);
    let set = read.and_then(|()| {
        let spec = types::TimerSpec::from_bytes(&bytes).ok_or(status::INVALID_ARGS)?;
        timer.core().set(
            spec.deadline,
            spec.slack,
            options & types::TIMER_RELATIVE != 0,
        );
        Ok(0)
    });
    object::dispose([Object::Timer(timer)]);
    set
}

/// `timer_cancel`.
fn timer_cancel(process: &Process, timer: Handle) -> Result<usize, Errno> {
    let timer = timer_in(process, timer, Rights::WRITE)?;
    timer.core().cancel();
    object::dispose([Object::Timer(timer)]);
    Ok(0)
}

/// Register `observer` on `target`, or `None` for an object with no signal
/// that changes.
fn observe(target: &Object, observer: Observer) -> Option<Result<(), PortError>> {
    match target {
        Object::Channel(endpoint) => Some(endpoint.observe(observer)),
        Object::Job(job) => Some(job.observe(observer)),
        Object::Process(process) => Some(process.exit().observe(observer)),
        Object::Timer(timer) => Some(timer.core().observe(observer)),
        Object::Vmo(_)
        | Object::Space(_)
        | Object::Port(_)
        | Object::Device(_)
        | Object::Interrupt(_)
        | Object::IoMapping(_)
        | Object::Pin(_)
        | Object::Pager(_)
        | Object::PagerKeeper(_)
        | Object::Starter
        | Object::Audit
        | Object::DebugLog
        | Object::Console
        | Object::CpuService
        | Object::MemoryScrub
        | Object::Region(_)
        | Object::Thread(_)
        | Object::Exception(_) => None,
        #[cfg(ferrix_personality = "user")]
        Object::Held(_) => None,
    }
}

/// The interrupt a handle names, if it carries `needed`.
fn interrupt_in(
    process: &Process,
    interrupt: Handle,
    needed: Rights,
) -> Result<Arc<Interrupt>, Errno> {
    process.with_handles(|table| {
        let (object, rights) = table.get(interrupt).map_err(table_error)?;
        let Object::Interrupt(interrupt) = object else {
            return Err(status::WRONG_TYPE);
        };
        if !rights.contains(needed) {
            return Err(status::ACCESS_DENIED);
        }
        Ok(Arc::clone(interrupt))
    })
}

/// `interrupt_bind`.
fn interrupt_bind(
    process: &Process,
    interrupt: Handle,
    port: Handle,
    key_at: u64,
) -> Result<usize, Errno> {
    let key = read_u64(process, key_at)?;
    let port = port_in(process, port, Rights::WRITE)?;
    let interrupt = interrupt_in(process, interrupt, Rights::MANAGE)?;
    let bound = interrupt.bind(&port, key).map_err(|why| match why {
        InterruptError::AlreadyBound | InterruptError::Taken => status::ALREADY_BOUND,
        InterruptError::NotMaskable => status::INVALID_ARGS,
        InterruptError::NoMemory => status::NO_MEMORY,
    });
    object::dispose([Object::Interrupt(interrupt)]);
    bound.map(|()| 0)
}

/// The status a native caller sees for what the address-wait table answered:
/// `EINTR` for a caller that is to leave, as `object_wait_one` answers.
fn address_status(error: WaitError) -> Errno {
    match error {
        WaitError::Changed => status::SHOULD_WAIT,
        WaitError::Fault => status::FAULT,
        WaitError::NoMemory => status::NO_MEMORY,
        WaitError::Interrupted => Errno::EINTR,
        WaitError::TimedOut => status::TIMED_OUT,
    }
}

/// A 32-bit argument from a register: a register with any upper bit set is
/// refused rather than cut.
fn word_argument(register: u64) -> Result<u32, Errno> {
    u32::try_from(register).map_err(|_| status::INVALID_ARGS)
}

/// The word an address call names, keyed: `address` in the caller's space,
/// shared by its mapping's VMO with `ADDRESS_SHARED`, or with
/// `ADDRESS_BY_VMO` `address` bytes into the VMO the handle `vmo` names,
/// which needs `READ`. `allowed` is the flags this call takes; any other bit
/// is refused, K11's bit 3 among them.
fn address_word(
    process: &Process,
    (address, flags, vmo): (u64, u64, u64),
    allowed: u64,
    (expected, bitset): (u32, u32),
) -> Result<Word, Errno> {
    if flags & !allowed != 0 || bitset == 0 || !address.is_multiple_of(4) {
        return Err(status::INVALID_ARGS);
    }
    if flags & ADDRESS_BY_VMO != 0 {
        let object = process.with_handles(|table| vmo_in(table, handle(vmo), Rights::READ))?;
        if address
            .checked_add(4)
            .is_none_or(|end| end > object.len_bytes())
        {
            return Err(status::INVALID_ARGS);
        }
        return Ok(Word {
            place: Place::Object,
            expected,
            key: Key::in_object(object, address),
            bitset,
        });
    }
    Ok(Word {
        place: Place::User(address),
        expected,
        key: Key::new(
            AddressSpace::routed(process.own_space(), address),
            address,
            flags & ADDRESS_SHARED != 0,
        ),
        bitset,
    })
}

/// A deadline from its pointer: none for a null pointer.
fn address_deadline(process: &Process, at: u64) -> Result<Option<u64>, Errno> {
    if at == 0 {
        return Ok(None);
    }
    read_u64(process, at).map(Some)
}

/// `address_wait`: sleep while a word holds `expected` (K5).
fn address_wait(caller: &dyn Host, a: &[u64; 6]) -> Result<usize, Errno> {
    let [address, expected, bitset, flags, deadline_at, vmo] = *a;
    let process = caller.core();
    let word = address_word(
        process,
        (address, flags, vmo),
        ADDRESS_SHARED | ADDRESS_BY_VMO,
        (word_argument(expected)?, word_argument(bitset)?),
    )?;
    let deadline = address_deadline(process, deadline_at)?;
    waits::wait_on(
        process.own_space(),
        core::slice::from_ref(&word),
        deadline,
        &|| must_leave(caller),
        process.quota_slot(),
    )
    .map(|_| 0)
    .map_err(address_status)
}

/// `address_wake`: wake up to `count` waits on a word, oldest first (K5).
fn address_wake(process: &Process, a: &[u64; 6]) -> Result<usize, Errno> {
    let [address, count, bitset, flags, vmo, _] = *a;
    let count = word_argument(count)?;
    let word = address_word(
        process,
        (address, flags, vmo),
        ADDRESS_SHARED | ADDRESS_BY_VMO,
        (0, word_argument(bitset)?),
    )?;
    let limit = usize::try_from(count).unwrap_or(usize::MAX);
    Ok(waits::wake(&word.key, limit, word.bitset))
}

/// `address_requeue`: wake some waits on one word and move others onto
/// another, both at user addresses in the caller's space (K5).
fn address_requeue(process: &Process, a: &[u64; 6]) -> Result<usize, Errno> {
    let [from, to, wake, moved, flags, expected] = *a;
    let (wake, moved, expected) = (
        word_argument(wake)?,
        word_argument(moved)?,
        word_argument(expected)?,
    );
    let allowed = ADDRESS_SHARED | ADDRESS_COMPARE;
    let source = address_word(
        process,
        (from, flags, 0),
        allowed,
        (expected, waits::MATCH_ANY),
    )?;
    let target = address_word(process, (to, flags, 0), allowed, (0, waits::MATCH_ANY))?;
    let counts = (
        usize::try_from(wake).unwrap_or(usize::MAX),
        usize::try_from(moved).unwrap_or(usize::MAX),
    );
    let compare = (flags & ADDRESS_COMPARE != 0).then_some(&source);
    waits::requeue(
        process.own_space(),
        &source.key,
        &target.key,
        counts,
        compare,
    )
    .map_err(address_status)
}

/// `address_wait_any`: sleep on up to `ADDRESS_WAIT_ANY_MAX` words until a
/// wake of any one, and answer its index (K5).
fn address_wait_any(caller: &dyn Host, a: &[u64; 6]) -> Result<usize, Errno> {
    let [words_at, count, flags, deadline_at, ..] = *a;
    let process = caller.core();
    let count = usize::try_from(count).map_err(|_| status::INVALID_ARGS)?;
    if flags != 0 || count == 0 || count > ADDRESS_WAIT_ANY_MAX || words_at == 0 {
        return Err(status::INVALID_ARGS);
    }
    let size = size_of::<AddressWord>();
    let mut vector: Vec<u8> =
        fallible::try_filled(0, count * size).map_err(|_| status::NO_MEMORY)?;
    uaccess::copy_from_user(process.own_space(), words_at, &mut vector).map_err(fault)?;
    let mut words: Vec<Word> = fallible::try_with_capacity(count).map_err(|_| status::NO_MEMORY)?;
    for element in vector.chunks_exact(size) {
        let field = |at: usize, bytes: &mut [u8]| {
            if let Some(source) = element.get(at..at + bytes.len()) {
                bytes.copy_from_slice(source);
            }
        };
        let (mut address, mut expected, mut word_flags) = ([0_u8; 8], [0_u8; 4], [0_u8; 4]);
        field(0, &mut address);
        field(8, &mut expected);
        field(12, &mut word_flags);
        let word = address_word(
            process,
            (
                u64::from_ne_bytes(address),
                u64::from(u32::from_ne_bytes(word_flags)),
                0,
            ),
            ADDRESS_SHARED,
            (u32::from_ne_bytes(expected), waits::MATCH_ANY),
        )?;
        // NOALLOC: room for `count` words was reserved above.
        let _ = fallible::push_within(&mut words, word);
    }
    drop(vector);
    let deadline = address_deadline(process, deadline_at)?;
    waits::wait_on(
        process.own_space(),
        &words,
        deadline,
        &|| must_leave(caller),
        process.quota_slot(),
    )
    .map_err(address_status)
}
