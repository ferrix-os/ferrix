//! The native system call numbers.
//!
//! Grouped in blocks of eight by object, with gaps, so a call added to a
//! family later lands next to its siblings rather than at the end of the
//! table. A number, once assigned, is never reused for a different call.
//!
//! Each call's arguments are listed on its [`NativeCall`] variant in register
//! order. `*u64` means a pointer to a 64-bit value in the caller's memory, for
//! the reason the crate documentation gives.
//!
//! # The vector-state contract (x86-64 and ARMv7-A)
//!
//! Three calls, the native calls that block, are declared to destroy the
//! caller's vector registers: [`NativeCall::ChannelWriteRead`],
//! [`NativeCall::ObjectWaitOne`] and [`NativeCall::PortWait`]. Through any of
//! them the caller must assume that every vector register its architecture's
//! calling convention makes caller-saved is lost, as across a function call,
//! and keeps the rest:
//!
//! * x86-64, made with `SYSCALL`: the System V AMD64 ABI's `XMM0` to `XMM15`,
//!   the upper halves of `YMM0` to `YMM15`, and the x87 data registers are
//!   lost; `MXCSR` and the x87 control word are kept. No Linux number is
//!   affected, nor is `int $0x80`.
//! * ARMv7-A, made with `svc` (every program's entry, whatever its ABI): the
//!   AAPCS's `d0` to `d7` and `d16` to `d31` are lost; `d8` to `d15` and the
//!   whole `FPSCR` are kept.
//!
//! What a caller finds in a lost register is either its own value or the
//! register's initial state -- zero on ARMv7-A -- never a value another
//! program left. On AArch64 every call keeps the whole vector state.
//! `docs/OPAQUE-KERNEL.md` §9.8, 3a, and §9.14 give the designs; a program
//! that keeps a value in a lost register across one of the three loses it,
//! and harms only itself.

/// The first native number.
pub const FIRST: usize = 0x1000;
/// The last number the native range may ever use.
pub const LAST: usize = 0x1FFF;

/// [`NativeCall::HandleClose`].
pub const HANDLE_CLOSE: usize = 0x1000;
/// [`NativeCall::HandleDuplicate`].
pub const HANDLE_DUPLICATE: usize = 0x1001;
/// [`NativeCall::HandleReplace`].
pub const HANDLE_REPLACE: usize = 0x1002;

/// [`NativeCall::ObjectWaitOne`].
pub const OBJECT_WAIT_ONE: usize = 0x1008;
/// [`NativeCall::ObjectWaitAsync`].
pub const OBJECT_WAIT_ASYNC: usize = 0x1009;
/// [`NativeCall::ObjectId`].
pub const OBJECT_ID: usize = 0x100A;

/// [`NativeCall::ChannelCreate`].
pub const CHANNEL_CREATE: usize = 0x1010;
/// [`NativeCall::ChannelWrite`].
pub const CHANNEL_WRITE: usize = 0x1011;
/// [`NativeCall::ChannelRead`].
pub const CHANNEL_READ: usize = 0x1012;
/// [`NativeCall::ChannelWriteRead`].
pub const CHANNEL_WRITE_READ: usize = 0x1013;
/// [`NativeCall::ChannelReadAttested`].
pub const CHANNEL_READ_ATTESTED: usize = 0x1014;
/// The most bytes a [`NativeCall::ChannelWriteRead`] carries each way: three
/// words, which travel in registers.
pub const CHANNEL_WRITE_READ_BYTES: usize = 3 * size_of::<usize>();
/// [`NativeCall::ChannelWriteRead`]'s `count` for a call that only receives.
pub const WRITE_READ_NOTHING: usize = usize::MAX;

/// [`NativeCall::PortCreate`].
pub const PORT_CREATE: usize = 0x1018;
/// [`NativeCall::PortQueue`].
pub const PORT_QUEUE: usize = 0x1019;
/// [`NativeCall::PortWait`].
pub const PORT_WAIT: usize = 0x101A;
/// [`NativeCall::PortFd`].
pub const PORT_FD: usize = 0x101B;

/// [`NativeCall::VmoCreate`].
pub const VMO_CREATE: usize = 0x1020;
/// [`NativeCall::VmoRead`].
pub const VMO_READ: usize = 0x1021;
/// [`NativeCall::VmoWrite`].
pub const VMO_WRITE: usize = 0x1022;
/// [`NativeCall::VmoGetSize`].
pub const VMO_GET_SIZE: usize = 0x1023;
/// [`NativeCall::VmoMap`].
pub const VMO_MAP: usize = 0x1024;
/// [`NativeCall::VmoPin`].
pub const VMO_PIN: usize = 0x1025;
/// [`NativeCall::VmoPinAddresses`].
pub const VMO_PIN_ADDRESSES: usize = 0x1026;
/// [`NativeCall::VmoExecutable`].
pub const VMO_EXECUTABLE: usize = 0x1027;

/// [`NativeCall::JobCreate`].
pub const JOB_CREATE: usize = 0x1028;
/// [`NativeCall::JobKill`].
pub const JOB_KILL: usize = 0x1029;
/// [`NativeCall::JobForCgroup`].
pub const JOB_FOR_CGROUP: usize = 0x102A;
/// [`NativeCall::JobSetLimit`].
pub const JOB_SET_LIMIT: usize = 0x102B;
/// [`NativeCall::JobGetQuota`].
pub const JOB_GET_QUOTA: usize = 0x102C;

/// [`NativeCall::ProcessCreate`].
pub const PROCESS_CREATE: usize = 0x1030;
/// [`NativeCall::ProcessStart`].
pub const PROCESS_START: usize = 0x1031;
/// [`NativeCall::ProcessGive`].
pub const PROCESS_GIVE: usize = 0x1032;
/// [`NativeCall::ProcessBootstrap`].
pub const PROCESS_BOOTSTRAP: usize = 0x1033;
/// [`NativeCall::ProcessStatus`].
pub const PROCESS_STATUS: usize = 0x1034;
/// [`NativeCall::ProcessMake`].
pub const PROCESS_MAKE: usize = 0x10A0;
/// [`NativeCall::ProcessRun`].
pub const PROCESS_RUN: usize = 0x10A1;
/// [`NativeCall::ProcessSpace`].
pub const PROCESS_SPACE: usize = 0x1035;

/// [`NativeCall::InterruptCreate`].
pub const INTERRUPT_CREATE: usize = 0x1038;
/// [`NativeCall::InterruptBind`].
pub const INTERRUPT_BIND: usize = 0x1039;
/// [`NativeCall::InterruptAck`].
pub const INTERRUPT_ACK: usize = 0x103A;

/// [`NativeCall::IoMappingCreate`].
pub const IO_MAPPING_CREATE: usize = 0x1040;
/// [`NativeCall::IoMappingMap`].
pub const IO_MAPPING_MAP: usize = 0x1041;
/// [`NativeCall::IoMappingMapCombining`].
pub const IO_MAPPING_MAP_COMBINING: usize = 0x1042;

/// [`NativeCall::BlockRingCreate`].
pub const BLOCK_RING_CREATE: usize = 0x1048;

/// [`NativeCall::NetRingCreate`].
pub const NET_RING_CREATE: usize = 0x104B;
/// [`NativeCall::DisplayControlCreate`].
pub const DISPLAY_CONTROL_CREATE: usize = 0x104C;
/// [`NativeCall::InputControlCreate`].
pub const INPUT_CONTROL_CREATE: usize = 0x104D;
/// [`NativeCall::RenderControlCreate`].
pub const RENDER_CONTROL_CREATE: usize = 0x104E;
/// [`NativeCall::DeviceInfo`].
pub const DEVICE_INFO: usize = 0x1049;
/// [`NativeCall::DeviceQuiesce`].
pub const DEVICE_QUIESCE: usize = 0x104A;
/// [`NativeCall::DeviceClock`].
pub const DEVICE_CLOCK: usize = 0x104F;
/// [`NativeCall::SoundControlCreate`].
pub const SOUND_CONTROL_CREATE: usize = 0x1050;
/// [`NativeCall::LogControlCreate`].
pub const LOG_CONTROL_CREATE: usize = 0x1051;
/// [`NativeCall::DevmgrStart`].
pub const DEVMGR_START: usize = 0x1052;
/// [`NativeCall::AuditRead`].
pub const AUDIT_READ: usize = 0x1053;
/// [`NativeCall::DeviceAperture`].
pub const DEVICE_APERTURE: usize = 0x1054;
/// [`NativeCall::DeviceConfigRead`].
pub const DEVICE_CONFIG_READ: usize = 0x1055;
/// [`NativeCall::DeviceConfigWrite`].
pub const DEVICE_CONFIG_WRITE: usize = 0x1056;
/// [`NativeCall::DeviceSetLimit`].
pub const DEVICE_SET_LIMIT: usize = 0x1057;
/// [`NativeCall::DeviceGetLimit`].
pub const DEVICE_GET_LIMIT: usize = 0x1058;
/// [`NativeCall::DeviceIsolation`].
pub const DEVICE_ISOLATION: usize = 0x1059;
/// [`NativeCall::DeviceBindDomain`].
pub const DEVICE_BIND_DOMAIN: usize = 0x10C0;
/// [`NativeCall::DeviceServed`].
pub const DEVICE_SERVED: usize = 0x10C3;
/// [`NativeCall::VmoHold`].
pub const VMO_HOLD: usize = 0x10C4;
/// [`NativeCall::VmoDigest`].
pub const VMO_DIGEST: usize = 0x10C1;
/// [`NativeCall::ProcessImages`].
pub const PROCESS_IMAGES: usize = 0x10C2;
/// [`NativeCall::ChardevControlCreate`].
pub const CHARDEV_CONTROL_CREATE: usize = 0x105A;
/// [`NativeCall::ChardevReply`].
pub const CHARDEV_REPLY: usize = 0x105B;
/// [`NativeCall::ChardevCopyIn`].
pub const CHARDEV_COPY_IN: usize = 0x105C;
/// [`NativeCall::ChardevCopyOut`].
pub const CHARDEV_COPY_OUT: usize = 0x105D;
/// [`NativeCall::ChardevFile`].
pub const CHARDEV_FILE: usize = 0x105E;
/// [`NativeCall::ChardevDmabufInstall`]. `0x105F` is left for the chardev
/// core's event call.
pub const CHARDEV_DMABUF_INSTALL: usize = 0x1060;
/// [`NativeCall::ChardevDmabufResolve`].
pub const CHARDEV_DMABUF_RESOLVE: usize = 0x1061;
/// [`NativeCall::ChardevSyncInstall`].
pub const CHARDEV_SYNC_INSTALL: usize = 0x1062;
/// [`NativeCall::ChardevSyncSignal`].
pub const CHARDEV_SYNC_SIGNAL: usize = 0x1063;
/// [`NativeCall::ChardevSyncResolve`].
pub const CHARDEV_SYNC_RESOLVE: usize = 0x1064;
/// [`NativeCall::ChardevDmabufFence`].
pub const CHARDEV_DMABUF_FENCE: usize = 0x1065;
/// [`NativeCall::PowerControlCreate`].
pub const POWER_CONTROL_CREATE: usize = 0x1066;
/// [`NativeCall::PowerSet`].
pub const POWER_SET: usize = 0x1067;
/// [`NativeCall::PowerRead`].
pub const POWER_READ: usize = 0x1068;
/// [`NativeCall::CpuService`].
pub const CPU_SERVICE: usize = 0x1069;
/// [`NativeCall::MemoryScrub`].
pub const MEMORY_SCRUB: usize = 0x106A;
/// [`NativeCall::TimerCreate`].
pub const TIMER_CREATE: usize = 0x1071;
/// [`NativeCall::TimerSet`].
pub const TIMER_SET: usize = 0x1072;
/// [`NativeCall::TimerCancel`].
pub const TIMER_CANCEL: usize = 0x1073;
/// [`NativeCall::ExceptionChannelCreate`] (`docs/microkernel/K4.md`).
pub const EXCEPTION_CHANNEL_CREATE: usize = 0x1081;
/// [`NativeCall::ExceptionState`].
pub const EXCEPTION_STATE: usize = 0x1082;
/// [`NativeCall::ExceptionResolve`].
pub const EXCEPTION_RESOLVE: usize = 0x1083;

/// [`NativeCall::AddressWait`]. `0x106F` is left for the family.
pub const ADDRESS_WAIT: usize = 0x106B;
/// [`NativeCall::AddressWake`].
pub const ADDRESS_WAKE: usize = 0x106C;
/// [`NativeCall::AddressRequeue`].
pub const ADDRESS_REQUEUE: usize = 0x106D;
/// [`NativeCall::AddressWaitAny`].
pub const ADDRESS_WAIT_ANY: usize = 0x106E;
/// [`NativeCall::SpaceCreate`]. `0x1079..=0x1080` is the address space's
/// block (`docs/microkernel/K2.md`).
pub const SPACE_CREATE: usize = 0x1079;
/// [`NativeCall::SpaceMap`].
pub const SPACE_MAP: usize = 0x107A;
/// [`NativeCall::SpaceUnmap`].
pub const SPACE_UNMAP: usize = 0x107B;
/// [`NativeCall::SpaceProtect`].
pub const SPACE_PROTECT: usize = 0x107C;
/// [`NativeCall::SpaceAllocate`].
pub const SPACE_ALLOCATE: usize = 0x107D;
/// [`NativeCall::SpaceRead`].
pub const SPACE_READ: usize = 0x107E;
/// [`NativeCall::SpaceWrite`].
pub const SPACE_WRITE: usize = 0x107F;
/// [`NativeCall::SpaceClone`].
pub const SPACE_CLONE: usize = 0x1080;
/// The most bytes one [`NativeCall::SpaceRead`] or [`NativeCall::SpaceWrite`]
/// copies: sixteen pages, each a step that holds one address space's lock
/// and never two.
pub const SPACE_COPY_MAX: usize = 64 * 1024;
/// [`NativeCall::PagerKeep`].
pub const PAGER_KEEP: usize = 0x10A2;
/// [`NativeCall::PagerTakeUp`].
pub const PAGER_TAKE_UP: usize = 0x10A3;
/// [`NativeCall::RestrictedEnter`].
pub const RESTRICTED_ENTER: usize = 0x1090;
/// [`NativeCall::RestrictedResume`].
pub const RESTRICTED_RESUME: usize = 0x1091;
/// [`NativeCall::RestrictedKick`].
pub const RESTRICTED_KICK: usize = 0x1092;
/// [`NativeCall::RestrictedContextRead`].
pub const RESTRICTED_CONTEXT_READ: usize = 0x1093;
/// [`NativeCall::RestrictedVectorsRead`].
pub const RESTRICTED_VECTORS_READ: usize = 0x1094;
/// [`NativeCall::RestrictedVectorsWrite`].
pub const RESTRICTED_VECTORS_WRITE: usize = 0x1095;
/// [`NativeCall::RestrictedCopyWindow`].
pub const RESTRICTED_COPY_WINDOW: usize = 0x1096;
/// [`NativeCall::RegionCreate`].
pub const REGION_CREATE: usize = 0x1097;
/// [`NativeCall::ProcessCreateShared`].
pub const PROCESS_CREATE_SHARED: usize = 0x1098;
/// [`NativeCall::ThreadCreate`].
pub const THREAD_CREATE: usize = 0x1099;
/// [`NativeCall::ThreadExit`].
pub const THREAD_EXIT: usize = 0x109A;
/// [`NativeCall::HandleToShared`].
pub const HANDLE_TO_SHARED: usize = 0x109B;
/// [`NativeCall::HandleToPrivate`].
pub const HANDLE_TO_PRIVATE: usize = 0x109C;
/// [`NativeCall::RestrictedContinue`].
pub const RESTRICTED_CONTINUE: usize = 0x109D;
/// [`NativeCall::ProcessStartShared`].
pub const PROCESS_START_SHARED: usize = 0x109E;
/// [`NativeCall::ThreadSelf`].
pub const THREAD_SELF: usize = 0x109F;
/// [`NativeCall::JobDeclareBuffer`].
pub const JOB_DECLARE_BUFFER: usize = 0x10E0;
/// [`NativeCall::PagerCreate`].
pub const PAGER_CREATE: usize = 0x1074;
/// [`NativeCall::PagerCreateVmo`].
pub const PAGER_CREATE_VMO: usize = 0x1075;
/// [`NativeCall::PagerSupply`].
pub const PAGER_SUPPLY: usize = 0x1076;
/// [`NativeCall::PagerOp`].
pub const PAGER_OP: usize = 0x1077;
/// [`NativeCall::PagerQueryDirty`].
pub const PAGER_QUERY_DIRTY: usize = 0x1078;
/// [`NativeCall::ChargeTicket`].
pub const CHARGE_TICKET: usize = 0x1070;
/// `(log handle, ptr, len)`. M5's lift (`docs/microkernel/M5-LIFT.md` §2): the debug log.
pub const DEBUG_WRITE: usize = 0x10B0;
/// `(log handle, seq, ptr, len)` → bytes: the kernel log's line `seq`, or the first kept
/// after it, as a [`crate::types::LogLine`] and its text; `SHOULD_WAIT` when there is none
/// yet, or each one tried was replaced as it was copied. The handle needs `READ`. A 32-bit
/// machine's register cuts `seq` to 32 bits.
pub const DEBUG_READ: usize = 0x10B1;
/// `(handle)` → the object's kind in bits 32 up ([`crate::lift`]) and the handle's rights below.
pub const OBJECT_KIND: usize = 0x10B9;
/// `()`. Give up the processor.
pub const THREAD_YIELD: usize = 0x10B4;
/// `(clock)` → nanoseconds. 0 monotonic, 1 realtime.
pub const CLOCK_READ: usize = 0x10B5;
/// `(ptr, len)`. Entropy.
pub const RANDOM_FILL: usize = 0x10B6;
/// `(console handle, ptr, len, deadline ptr)` → bytes.
pub const CONSOLE_READ: usize = 0x10B8;
/// `(thread, ptr, words)`: which processors a region's thread may run on.
pub const THREAD_AFFINITY: usize = 0x10BA;
/// `(process, private)`: move a handle of the caller's private table to a process's
/// bootstrap slot, from normal mode: it is never in the shared table on the way.
pub const BOOTSTRAP_MOVE: usize = 0x10BB;
/// `(space)`: a restricted space whose pages are placed, with no regions (K2's window).
pub const SPACE_WINDOW: usize = 0x10BC;
/// `(space, vmo, ptr, count)`: place pages of `vmo` in a window space.
pub const SPACE_PLACE: usize = 0x10BD;
/// `(job, runtime, deadline, period)`: the calling thread takes a time reservation, or gives
/// its reservation back when all three are zero. On a job handle with `SET_LIMIT` at or above
/// the caller's job. `NOT_SUPPORTED` in a kernel without `schedule=edf`.
pub const THREAD_RESERVE: usize = 0x10E1;
/// `(vmo, first, mask)`. M5's lift: linuxd's arena pages no program ever had, back to the kernel.
pub const VMO_GIVE_BACK: usize = 0x10BE;
/// The most records one [`NativeCall::AuditRead`] copies.
pub const AUDIT_READ_MAX: u64 = 64;
/// The largest name [`NativeCall::ProcessCreate`] takes, in bytes.
pub const PROCESS_NAME_MAX: usize = 32;

/// A native system call.
///
/// `0x1036..=0x1037` is left for the calls that act on a process beyond
/// making, starting, giving it its bootstrap, reading how it ended and taking
/// its address space before it starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NativeCall {
    /// `(handle)`. Close a handle. The object lives on if anything else holds it.
    HandleClose,
    /// `(handle, rights)` → handle. A second handle with the same or fewer
    /// rights. Needs `DUPLICATE`.
    HandleDuplicate,
    /// `(handle, rights)` → handle. Swap a handle for one with the same or
    /// fewer rights; the original is closed. Needs no right, because it can
    /// only give something up.
    HandleReplace,
    /// `(handle, signals, deadline: *u64, observed: *u32)`. Block until any of
    /// `signals` is asserted or the deadline passes, then write the signals
    /// asserted at that moment. The deadline is absolute, in `CLOCK_MONOTONIC`
    /// nanoseconds; a null pointer waits forever, and a null `observed` is
    /// not written. Needs `WAIT`.
    ///
    /// On x86-64 and ARMv7-A it destroys the caller-saved vector registers,
    /// keeping the callee-saved ones and the control words (the module's
    /// vector-state contract).
    ObjectWaitOne,
    /// `(handle, port, signals, key: *u64)`. Queue one packet on `port`, with
    /// `key`, the next time any of `signals` is asserted — at once, if one
    /// already is. One-shot. Needs `WAIT` on the object and `WRITE` on the port.
    ObjectWaitAsync,
    /// `(handle, out: *u64)`. Write the id of the process or job `handle`
    /// names: a process's is given once, as it is made, and never to another
    /// process while the kernel runs, and is answered after the process has
    /// ended too; a job's is its number. What a sender's identity from
    /// [`NativeCall::ChannelReadAttested`] is compared with. Any rights, as
    /// an id grants nothing. `WRONG_TYPE` for any other object, `BAD_HANDLE`
    /// for a handle not held, `FAULT` for `out`.
    ObjectId,
    /// `(out: *[u32; 2])`. Make a channel, writing its two endpoints' handles.
    ChannelCreate,
    /// `(channel, bytes, byte_count, handles: *u32, handle_count)`. Send one
    /// message. The handles leave this process only if the write succeeds.
    /// Needs `WRITE`, and `TRANSFER` on every handle sent.
    ChannelWrite,
    /// `(channel, bytes, byte_capacity, handles: *u32, handle_capacity,
    /// actual: *ReadActual)`. Receive one message. If it does not fit, it stays
    /// queued and `actual` reports what it needs. Needs `READ`.
    ChannelRead,
    /// `(channel, count, w0, w1, w2)` → count. Send `count` bytes, at most
    /// [`CHANNEL_WRITE_READ_BYTES`], taken from the words `w0`, `w1`, `w2` as
    /// they would lie in memory, unless `count` is [`WRITE_READ_NOTHING`];
    /// then block until a message is readable on the same end, and receive
    /// it the same way if it carries no handles and fits in three words. The
    /// answer is its size in bytes, and its words come back in the second,
    /// third and fourth argument registers. One call where a round trip took
    /// a write, a wait and a read, and no copy through the program's memory:
    /// seL4's register messages under Zircon's `channel_call`. `PEER_CLOSED`
    /// when nothing more will come; `BUFFER_TOO_SMALL` for a message that
    /// needs [`NativeCall::ChannelRead`], left queued; `TIMED_OUT` never, as
    /// the call waits as long as it takes; and whatever a write is refused
    /// for, before it waits. The end of the caller's process, or another
    /// thread's `execve`, ends the wait with `EINTR`; a signal does not, as it
    /// ends no native wait. Needs `WRITE` to send and `READ` to receive.
    ///
    /// On x86-64 and ARMv7-A it destroys the caller-saved vector registers,
    /// keeping the callee-saved ones and the control words (the module's
    /// vector-state contract).
    ChannelWriteRead,
    /// `(channel, bytes, byte_capacity, handles: *u32, handle_capacity,
    /// actual: *ReadAttested)`. [`NativeCall::ChannelRead`], with the same
    /// rights and refusals, and with who wrote the message: the
    /// [`crate::types::ReadAttested`] written last, after the bytes and the
    /// handles, holds the writer's process id and the id of the job it was in
    /// at the write, both stamped by the kernel at the write and never taken
    /// from the message (`docs/microkernel/K6.md`). Zero and zero say the
    /// kernel wrote it: that the kernel wrote the message, not that its
    /// content is the kernel's own, since a kernel control channel may pass
    /// on bytes a program gave it. The stamp is the writer's, whoever holds
    /// the end now, and stays the same after the writer has ended. It names
    /// a process, not its credentials: a process keeps its id across
    /// `execve`, a set-id one included, so a privilege must never be cached
    /// by process id across an exec. On `BUFFER_TOO_SMALL` only the sizes
    /// are written. `actual` needs no alignment. Needs `READ`.
    /// [`NativeCall::ChannelWriteRead`] answers no sender.
    ChannelReadAttested,
    /// `()` → handle. Make a port.
    PortCreate,
    /// `(port, packet: *PortPacket)`. Queue a user packet. Needs `WRITE`.
    PortQueue,
    /// `(port, deadline: *u64, packet: *PortPacket)`. Take the next packet,
    /// waiting for one up to the deadline. Needs `READ`.
    ///
    /// On x86-64 and ARMv7-A it destroys the caller-saved vector registers,
    /// keeping the callee-saved ones and the control words (the module's
    /// vector-state contract).
    PortWait,
    /// `(port, flags)` → descriptor. A Linux file descriptor on the port,
    /// which `poll`, `select` and `epoll` report readable (`POLLIN`,
    /// `EPOLLIN`) while the port has a packet queued and not otherwise, and
    /// which wakes a waiter on it whenever a packet is queued: how a program
    /// that waits in `epoll_wait` hears a port (`docs/INIT.md` §9, K4). The
    /// descriptor only reports: packets are taken with `port_wait`, and a
    /// `read` or `write` of it is `EINVAL`. It keeps the port alive while it
    /// is open, whatever becomes of the handle. `flags` is
    /// [`crate::types::PORT_FD_CLOEXEC`] or zero. Needs `WAIT`; `INVALID_ARGS`
    /// for another flag, `NO_HANDLES` (`EMFILE`) when the descriptor table is
    /// full.
    PortFd,
    /// `(bytes)` → handle. Make an anonymous VMO, rounded up to whole pages.
    VmoCreate,
    /// `(vmo, buffer, count, offset: *u64)`. Copy out of a VMO. Needs `READ`.
    VmoRead,
    /// `(vmo, buffer, count, offset: *u64)`. Copy into a VMO. Needs `WRITE`.
    VmoWrite,
    /// `(vmo, size: *u64)`. The VMO's size in bytes.
    VmoGetSize,
    /// `(vmo, address, length, protection, offset: *u64)` → address. Map
    /// `length` bytes of a VMO from `offset`, both whole pages, at `address`,
    /// or wherever there is room if it is zero. Shared: a write through the
    /// mapping is a write to the VMO. `protection` is `MAP_READ`, or
    /// `MAP_READ | MAP_WRITE`; this call maps nothing executable (that is
    /// [`NativeCall::SpaceMap`]'s, through a space handle). Needs `MAP`, and
    /// `READ`/`WRITE` for the protection asked for.
    VmoMap,
    /// `(device, vmo, offset, length, options)` → handle. Pin a range of a VMO
    /// into the device's IOMMU domain, so the device may reach it, and hold
    /// its pages until the handle is closed. The range is whole pages, and
    /// `options` is [`crate::types::PIN_READ_ONLY`],
    /// [`crate::types::PIN_COHERENT`] or zero. Needs `MANAGE` on the device,
    /// `READ` on the VMO, and `WRITE` unless read-only. `VmoRead` and
    /// `VmoWrite` refuse a VMO a coherent pin has marked, with `BAD_STATE`.
    VmoPin,
    /// `(pin, addresses: *u64, capacity)` → pages. Write each pinned page's
    /// device address, in page order, up to `capacity`; the answer is how many
    /// pages the pin holds, whatever fits. Needs `READ`.
    VmoPinAddresses,
    /// `(vmo, options)` → handle. Replace a VMO handle with one that carries
    /// `EXECUTE` and not `WRITE`, keeping its other rights; the handle given
    /// is closed, as `HandleReplace` closes it. `options` must be zero. Needs
    /// `MAP` and `READ`. `VmoCreate` gives no `EXECUTE`, so this is the one
    /// way a VMO handle gets it.
    VmoExecutable,
    /// `(parent, options)` → handle. Make a job inside `parent`. Needs
    /// `MANAGE`. `options` is zero, or [`crate::types::JOB_SPECULATION_DOMAIN`]
    /// to make the job one speculation domain; any other bit is
    /// `INVALID_ARGS`.
    JobCreate,
    /// `(job)`. End every process in the job and every job inside it. Needs
    /// `MANAGE`.
    JobKill,
    /// `(dirfd, rights)` → handle. The job behind the cgroupfs directory the
    /// descriptor `dirfd` is open on (`docs/CGROUPS.md` §5): the one bridge
    /// from a cgroup path to a job handle, and one way only. The handle
    /// carries `DUPLICATE` and `TRANSFER`, `WAIT` if the caller may read that
    /// directory's `cgroup.procs`, and `MANAGE` too if it may write it;
    /// `rights` asks for a subset of those, or for all of them with
    /// [`crate::rights::SAME_RIGHTS`]. `BAD_HANDLE` for a descriptor not
    /// open, `WRONG_TYPE` for one that is not a cgroup directory,
    /// `ACCESS_DENIED` for rights past the caller's access, `BAD_STATE` for a
    /// cgroup `rmdir` removed.
    JobForCgroup,
    /// `(job, resource, limit: *u64)`. Limit what the job and every job
    /// inside it may hold at once of `resource`, one of
    /// [`crate::types::JOB_MEMORY`] (bytes, rounded down to pages),
    /// [`crate::types::JOB_OBJECTS`] and [`crate::types::JOB_TASKS`], or set
    /// its processor weight, [`crate::types::JOB_CPU_WEIGHT`] (1 to 10,000;
    /// 100 is a task's). [`crate::types::UNLIMITED`] lifts a limit. A limit
    /// below what the job holds takes nothing away and refuses every charge
    /// until it holds less. A charge past a limit is refused with `NO_MEMORY`
    /// for memory and objects and `SHOULD_WAIT` for tasks. `INVALID_ARGS` for
    /// another resource or a weight out of range, `BAD_STATE` for the root
    /// job, which nothing limits. Needs `MANAGE`; a program is bounded by a
    /// limit on a job above any it holds a handle to.
    JobSetLimit,
    /// `(job, resource, out: *[u64; 3])`. What the job and every job inside
    /// it hold of `resource` now, its limit, and how many charges that limit
    /// has refused, in that order; for [`crate::types::JOB_CPU_WEIGHT`], zero,
    /// the weight and zero. The root job holds nothing and has no limit.
    /// Needs `WAIT`.
    JobGetQuota,
    /// `(job, image, name, name_len)` → handle. Make a process in `job` from
    /// the ELF image the VMO holds, not yet running: the image is read out of
    /// the VMO and loaded as the process's own memory, with nothing on its
    /// stack. `name`, at most [`PROCESS_NAME_MAX`] bytes, is what it is listed
    /// as. The handle carries [`crate::rights::Rights::PROCESS`]; closing the
    /// last one to a process nobody started ends it. Needs `MANAGE` on the job
    /// and `READ` on the VMO.
    ProcessCreate,
    /// `(process, bootstrap)`. Start a process made by `process_create`,
    /// moving `bootstrap` into its table and entering it with that handle's
    /// value in its first argument register; zero starts it with no handle and
    /// zero there. Refused with `BAD_STATE` for a process already started or
    /// already ended, and the bootstrap then stays with the caller. Needs
    /// `MANAGE` on the process and `TRANSFER` on the bootstrap.
    ProcessStart,
    /// `(pid, handle)`. Move `handle` out of the caller's table and hold it
    /// as the bootstrap handle of `pid`, which must be the caller's own child
    /// and must not yet have completed an `execve`: how a Linux program that
    /// starts a native-aware one with `fork` and `execve` gives it a channel
    /// (`docs/INIT.md` §6, K3). The child takes it with
    /// [`NativeCall::ProcessBootstrap`], before or after its `execve`; it is
    /// kept across every `execve` until then, and closed if the child ends
    /// first. One give per process, ever. Needs `TRANSFER` on the handle.
    /// Refused, with the handle left where it was: `BAD_HANDLE` for a handle
    /// not held, `ACCESS_DENIED` without `TRANSFER`, `NO_PROCESS` for a pid
    /// that names no live process (or names a thread rather than a process),
    /// `NOT_CHILD` for a process that is not the caller's child,
    /// `ALREADY_BOUND` for a child given one before (taken or not), and
    /// `BAD_STATE` for a child that has completed an `execve` or has ended.
    ProcessGive,
    /// `()` → handle. The calling process's bootstrap handle, moved into its
    /// table: the one [`NativeCall::ProcessGive`] or the kernel gave it. Once:
    /// every later call answers zero, which is never a handle, and so does a
    /// call from a process given none. `NO_HANDLES` with a full table, and
    /// the handle is kept for a later call. Callable from any process, a
    /// Linux one by `syscall(0x1033)`.
    ProcessBootstrap,
    /// `(process, out: *ProcessStatus)`. Write how the process the handle
    /// names ended, or that it has not (`docs/INIT.md` §11, K6): a
    /// [`crate::types::ProcessStatus`] whose `state` is
    /// [`crate::types::PROCESS_RUNNING`], [`crate::types::PROCESS_EXITED`]
    /// with the exit code, or [`crate::types::PROCESS_KILLED`] with the
    /// signal that ended it. Ended means ended: the answer changes from
    /// running at the moment the process starts to end, which is before the
    /// handle asserts `TERMINATED`, so a waiter woken by `TERMINATED` always
    /// reads an end. Needs `WAIT`; `WRONG_TYPE` for a handle to anything but
    /// a process, `FAULT` for `out`.
    ProcessStatus,
    /// `(job, name, name_len)` → process handle. A process in `job` with an
    /// empty address space, not started: K15's [`NativeCall::ProcessCreate`]
    /// with the image taken out. The kernel parses nothing; the creator maps
    /// what the process runs through [`NativeCall::ProcessSpace`], with the
    /// loader library `ferrix-process-builder`. The same job rules as
    /// `ProcessCreate`: `MANAGE` on `job`, and a sealed creator stays in its
    /// tree. `name_len` is at most [`PROCESS_NAME_MAX`].
    ProcessMake,
    /// `(process, entry, stack, bootstrap)`. Run a process made by
    /// [`NativeCall::ProcessMake`], entering it at `entry` on `stack`, with the
    /// handle's value in its first argument register, zero meaning none. Needs
    /// `MANAGE` and, on the bootstrap, `TRANSFER`. `INVALID_ARGS` for an entry
    /// or a stack outside user space, before anything is claimed; `BAD_STATE`
    /// once started. A refused start moves nothing.
    ProcessRun,
    /// `(process, rights)` → handle. A handle to the address space of a
    /// process made by [`NativeCall::ProcessCreate`] that has not started,
    /// with `rights`, a subset of [`crate::rights::Rights::SPACE`]. Its
    /// owner, which pays for what by-handle calls commit there, is the
    /// process's job. Needs `MANAGE` on a handle `process_create` made;
    /// `ACCESS_DENIED` for any other process handle, `BAD_STATE` once the
    /// process has started or ended, `INVALID_ARGS` for rights outside
    /// `Rights::SPACE`. A space handle taken before the start keeps its
    /// rights after it.
    ProcessSpace,
    /// `(resource, vector)` → handle. Claim a hardware interrupt.
    InterruptCreate,
    /// `(interrupt, port, key: *u64)`. Deliver the interrupt to a port as
    /// packets carrying `key`. Needs `MANAGE`.
    InterruptBind,
    /// `(interrupt)`. Re-arm an interrupt after servicing it. Needs `MANAGE`.
    InterruptAck,
    /// `(resource, spec: *IoMappingSpec)` → handle. Claim an MMIO aperture.
    IoMappingCreate,
    /// `(mapping, address)` → address. Map an aperture. Needs `MAP`.
    IoMappingMap,
    /// `(mapping, address)` → address. Map an aperture write-combining, so
    /// the processor may gather stores into bursts: a GPU's aperture onto
    /// its own memory (`docs/NVIDIA.md` §4.3). Needs `MAP`, and an aperture
    /// the device says is prefetchable; `INVALID_ARGS` otherwise.
    IoMappingMapCombining,
    /// `(device)` → handle. Make the block ring a driver serves the device's
    /// disk through (`docs/BLOCK-RING.md`): the kernel keeps one end of the
    /// ring's control channel and answers with the other, on which the driver
    /// sends HELLO. Needs `MANAGE` on the device, which has one ring.
    BlockRingCreate,
    /// Make a net ring for a device this process holds with `MANAGE`, and
    /// answer the driver's end of its control channel.
    NetRingCreate,
    /// `(device)` → handle. Make the display control channel for a device this
    /// process holds with `MANAGE`, and answer the driver's end of it
    /// (`docs/DISPLAY.md` §2.2). One per device.
    DisplayControlCreate,
    /// `(device)` → handle. Make the input control channel for a device this
    /// process holds with `MANAGE`, and answer the driver's end of it
    /// (`docs/INPUT.md` §3.2). One per device.
    InputControlCreate,
    /// `(device)` → handle. Make the *render* control channel for a device
    /// this process holds with `MANAGE`, and answer the driver's end of it
    /// (`docs/GPU.md` §3.3). One per device, and separate from the display's:
    /// a card has two conversations, one about what is on the screen and one
    /// about what the GPU computes, and only the second has a second driver
    /// coming.
    RenderControlCreate,
    /// `(device, info)` → 0. Write a `DeviceInfo` at `info`: the device as
    /// enumeration found it, which is what whoever starts a driver on it puts
    /// in the driver's START. Any device handle will do.
    DeviceInfo,
    /// `(device)` → 0. The device's driver is gone and nothing else will
    /// reach the device: turn its bus mastering off and release its block
    /// ring, so the next driver can have it. Needs `MANAGE`; `BAD_STATE`
    /// while a driver still serves it.
    DeviceQuiesce,
    /// `(device, hz, options)` → hz. The rate nearest `hz` the kernel will
    /// run the device's pixel clock at, and with `CLOCK_SET`, that rate set.
    /// The clock is the one thing about a display the kernel keeps and its
    /// driver needs changed per mode: on an STM32MP15 DK board the divider
    /// of PLL4's Q output, which the kernel changes only while nothing else
    /// runs from it (`docs/DISPLAY.md` §6). Needs `MANAGE`; `WRONG_TYPE` for
    /// a device with no such clock, `BAD_STATE` when the clock cannot be set
    /// now.
    DeviceClock,
    /// `(device)` → handle. Make the sound control channel for a device this
    /// process holds with `MANAGE`, and answer the driver's end of it
    /// (`docs/AUDIO.md` §3.2). One per device.
    SoundControlCreate,
    /// `(device)` → handle. Make a control channel on which the device's
    /// driver reads the kernel log (`src/lib/proto/logctl`), and answer the driver's
    /// end of it. Needs `MANAGE` on a device whose binding may stream the log
    /// off the machine -- the Pixel 7's USB device controller -- and
    /// `ACCESS_DENIED` for any other; one reader at a time, `ALREADY_BOUND`
    /// while another holds it, and the claim ends when the channel closes.
    LogControlCreate,
    /// `(starter, job)` → handle. Ask the kernel to start `devmgr` in `job`
    /// (`docs/INIT.md` §7.3, L12): the kernel loads `/sbin/devmgr` itself,
    /// writes its DEVICES messages, and makes and starts it in `job` with
    /// that channel as its bootstrap, keeping the other end. The caller gets
    /// a handle to the process, with [`crate::rights::Rights::PROCESS`], which
    /// reaches nothing inside it; the channel never passes through the
    /// caller. `starter` is the one-shot capability the kernel gives pid 1
    /// on its bootstrap channel when the command line says
    /// `ferrix.devmgr=init` (needs `MANAGE`); `job` needs `MANAGE`.
    /// `ALREADY_BOUND` while a `devmgr` it started lives; `BAD_STATE` after
    /// one ended, until every driver it started has ended too.
    DevmgrStart,
    /// `audit_read(audit, which, buffer, count, answer)`: copy the audit
    /// record's whole records of ring `which` ([`crate::types::AUDIT_HIGH`],
    /// [`crate::types::AUDIT_REFUSALS`] or [`crate::types::AUDIT_BOOT`])
    /// numbered `from` or later into `buffer`, 64 bytes each as
    /// `src/lib/proto/audit` lays them out, at most `count` and at most
    /// [`AUDIT_READ_MAX`]. `answer` is [`crate::types::AUDIT_ANSWER_WORDS`]
    /// 64-bit words in the machine's order, and its second word is `from` on
    /// the way in, so that a sequence number is 64 bits on every
    /// architecture; the kernel then writes all five: how many were copied,
    /// the number to read from next, how many between `from` and the first
    /// copied the ring no longer held, and the boot's 128-bit audit id, low
    /// word first. A `count` of zero copies nothing and answers `from` as
    /// the next number. Needs `READ` on an audit handle, which only pid 1 is
    /// given (`docs/certification/AUDIT.md` §4). Never blocks: a reader
    /// polls.
    AuditRead,
    /// `(device, index, info: *ApertureInfo)` → 0. Write the device's
    /// aperture `index` as an [`crate::types::ApertureInfo`]: its whole
    /// 64-bit address and length, the BAR it came from and where in it, and
    /// whether it is prefetchable, whole pages and from a 64-bit BAR
    /// (`docs/NVIDIA.md` §12.1). `index` runs below
    /// [`crate::types::DeviceInfo::apertures`]; past it, `INVALID_ARGS`. Any
    /// device handle will do, as for `DeviceInfo`; `FAULT` for `info`.
    DeviceAperture,
    /// `(device, offset, width, value: *u32)` → 0. Read `width` bytes, 1, 2
    /// or 4, of the PCI function's configuration space at `offset`, a
    /// multiple of `width` below 4096, into the low bytes of `value`. Every
    /// byte is readable, the kernel's registers included; a function with
    /// only 256 bytes reads all ones above them. `INVALID_ARGS` for another
    /// width or offset, `WRONG_TYPE` for a device that is not a PCI function
    /// with configuration space, `BAD_STATE` for one the kernel refused.
    /// Needs `MANAGE`.
    DeviceConfigRead,
    /// `(device, offset, width, value)` → 0. Write the low `width` bytes of
    /// `value`, under the same rules of width and offset as
    /// [`NativeCall::DeviceConfigRead`]. Only a write every byte of which
    /// lies in the function's driver-writable ranges -- the bodies of its
    /// vendor-specific capabilities, virtio's `pci_cfg_data` excepted -- is
    /// made; any other is `ACCESS_DENIED` and writes nothing. Needs `MANAGE`.
    DeviceConfigWrite,
    /// `(device, which, value)` → 0. Set one of the device's limits:
    /// [`crate::types::DEVICE_LIMIT_ISOLATED_INTERRUPTS`], set-once -- with a
    /// value other than 0 it marks the device so that `interrupt_create`
    /// and `vmo_pin` are `ACCESS_DENIED` for it while the machine's
    /// interrupts are not isolated, and a value of 0 on a marked device is
    /// `ACCESS_DENIED` (`docs/NVIDIA.md` §12.3); or
    /// [`crate::types::DEVICE_LIMIT_PIN_PAGES`], its pin budget in
    /// pages (`docs/NVIDIA.md` §12.2): a pin that would take the pages its
    /// device's live pins hold past it is refused `LIMIT_REACHED`, and one
    /// that would take what its quarantine, its kept pins and its live pins
    /// hold past twice it is refused `QUARANTINE_FULL`. Needs `SET_LIMIT`,
    /// which `devmgr` holds and never hands a driver. `BAD_STATE` while the
    /// device has live pins, so a budget never changes under a driver;
    /// `NO_MEMORY`, with nothing changed, when budgets raised above the
    /// default would then hold more than the kernel's ceiling;
    /// `INVALID_ARGS` for another `which`.
    DeviceSetLimit,
    /// `(device, which)` → value. Read one of the device's limits:
    /// [`crate::types::DEVICE_LIMIT_PIN_PAGES`], its pin budget;
    /// [`crate::types::DEVICE_LIMIT_PIN_CEILING`], the machine's ceiling on
    /// raised budgets; [`crate::types::DEVICE_LIMIT_PIN_ROOM`], what of the
    /// ceiling other devices' raised budgets leave;
    /// [`crate::types::DEVICE_LIMIT_ISOLATED_INTERRUPTS`], 1 when the device
    /// is marked. Any device handle will do; `INVALID_ARGS` for another
    /// `which`.
    DeviceGetLimit,
    /// `(device)` → bits. How the device is isolated:
    /// [`crate::types::DEVICE_ISOLATION_DMA_TRANSLATED`] when an IOMMU
    /// translates its DMA, and
    /// [`crate::types::DEVICE_ISOLATION_INTERRUPTS`] when the machine's
    /// interrupts are isolated and its own messages remapped, so it raises
    /// only the vectors minted for it (`H.DMA.9`). Any device handle will
    /// do.
    DeviceIsolation,
    /// `(device)`. Attach the device's function to the IOMMU domain the
    /// kernel makes and keeps for it (`docs/microkernel/K8.md`). Needs
    /// `MANAGE` and `BIND_DOMAIN` on the handle. Takes and answers no domain,
    /// unit or table. `ALREADY_BOUND` when it is bound, `WRONG_TYPE` for a
    /// node that reaches no memory or a function that is never a bus master,
    /// `ACCESS_DENIED` for a domain that would not translate unless the boot
    /// carries `ferrix.unisolated`, `LIMIT_REACHED` when the function's only
    /// possible domain is held already.
    DeviceBindDomain,
    /// `(device)`. A server has accepted the next driver's HELLO: what a dead
    /// driver's pins kept goes back and the kernel's configuration is read back,
    /// what the kernel's cores do at HELLO (`docs/microkernel/M5-LIFT.md` §11).
    /// Needs `MANAGE`. `personality=user` only; `ENOSYS` otherwise.
    DeviceServed,
    /// `(vmo)`. A handle holding every page of it in place for as long as the handle lives,
    /// committed on the charge of the job it is charged to (`docs/microkernel/BTRFSD.md`,
    /// BD.2). Refuses pager-backed, file and physical VMOs. Needs `READ`
    /// and `MAP`. `personality=user` only.
    VmoHold,
    /// `(vmo, *out)`. The 32 bytes of a sealed VMO's digest
    /// (`docs/microkernel/K14.md` §4). Needs `READ`. `BAD_STATE` when it is
    /// not sealed, `SHOULD_WAIT` while its hash runs.
    VmoDigest,
    /// `(process, *out, capacity)` → count. The digests of what the process's
    /// space was given to run, up to `capacity`; the count is all of them,
    /// with [`crate::types::IMAGES_UNMEASURED`] set when its space is not
    /// measured. Needs `MANAGE`.
    ProcessImages,
    /// `(device)` → channel. The device's chardev control channel, one per
    /// device, for a driver whose device files the kernel forwards
    /// undecoded (`docs/NVIDIA.md` §4.4): HELLO on it lists the minors of
    /// major 195 it serves, and REQUESTs come back. The driver's end has no
    /// `TRANSFER` or `DUPLICATE`. Needs `MANAGE` on a device whose
    /// interrupts are isolated. Answered by the load ring.
    ChardevControlCreate,
    /// `(control, request, status, value)`. Answer an outstanding request:
    /// `status` zero or a negative errno, `value` an ioctl's return.
    /// `BAD_STATE` for a request that is not outstanding on this control.
    /// Answered by the load ring.
    ChardevReply,
    /// `(control, request, client address, buffer, length)`. Copy from the
    /// memory of the program waiting in the request into the caller's
    /// buffer. Only while the request is outstanding. Answered by the load
    /// ring.
    ChardevCopyIn,
    /// `(control, request, client address, buffer, length)`. The other way.
    /// Answered by the load ring.
    ChardevCopyOut,
    /// `(control, request, descriptor)` → file. The identity, on this
    /// control, of the file the waiting program's `descriptor` names:
    /// NVIDIA's `fget` for `NV_ESC_REGISTER_FD`. `BAD_HANDLE` for a
    /// descriptor that is not one of this control's files. Only while the
    /// request is outstanding. Answered by the load ring.
    ChardevFile,
    /// `(control, request, vmo, cookie, flags)` → descriptor. A dmabuf over
    /// the whole of `vmo`, installed as a new descriptor in the program
    /// waiting in the request: what `DRM_IOCTL_PRIME_HANDLE_TO_FD` answers
    /// (`docs/NVIDIA.md` §4.4, N3b). `flags` are
    /// [`crate::types::DMABUF_WRITABLE`] (the descriptor is read and write,
    /// which needs `WRITE` on `vmo`), [`crate::types::DMABUF_CLOEXEC`] and
    /// [`crate::types::DMABUF_TELL_MADE`]. One dmabuf per cookie on a
    /// control: while one lives, the call gives a new descriptor to it, and
    /// `ALREADY_BOUND` if `vmo` is another VMO; when the last reference to it
    /// goes, the driver gets one `DMABUF_RELEASE` naming the cookie. Needs
    /// `READ` and `TRANSFER` on `vmo`, which must be plain anonymous memory;
    /// `LIMIT_REACHED` past the control's dmabufs. Only while the request is
    /// outstanding. Answered by the load ring.
    ChardevDmabufInstall,
    /// `(control, request, descriptor, cookie: *u64)`. The cookie of the
    /// dmabuf the waiting program's `descriptor` names, if this same
    /// control made it: `PRIME_FD_TO_HANDLE`'s question. `BAD_HANDLE` for
    /// any other descriptor, a dmabuf of another control included. Only
    /// while the request is outstanding. Answered by the load ring.
    ChardevDmabufResolve,
    /// `(control, request, cookie, deadline_ms, flags)` → descriptor. A
    /// `sync_file` -- one fence, unsignalled -- installed as a new
    /// descriptor in the program waiting in the request: what nvidia-drm's
    /// `SEMSURF_FENCE_CREATE` answers (`docs/NVIDIA.md` §4.6, N3b sync).
    /// It reads as signalled with `ETIMEDOUT` once `deadline_ms` has passed,
    /// capped at [`crate::types::SYNC_DEADLINE_MAX_MS`] and
    /// [`crate::types::SYNC_DEADLINE_DEFAULT_MS`] for 0, and with `ENODEV`
    /// once the control is gone. `flags` is [`crate::types::SYNC_CLOEXEC`].
    /// `ALREADY_BOUND` for a cookie with a live unsignalled fence;
    /// `LIMIT_REACHED` past the control's fences. Only while the request is
    /// outstanding. Answered by the load ring.
    ChardevSyncInstall,
    /// `(control, cookie, status)`. Signal the control's fence `cookie` with
    /// `status`, 0 or a negative errno no lower than -4095, once. Not tied
    /// to a request. `BAD_STATE` for a cookie with no unsignalled fence.
    /// Answered by the load ring.
    ChardevSyncSignal,
    /// `(control, request, descriptor, cookie: *u64)` → signalled. The
    /// cookie of the fence the waiting program's `descriptor` names, if this
    /// same control made it, and 1 if it is signalled, 0 if not.
    /// `BAD_HANDLE` for any other descriptor. Only while the request is
    /// outstanding. Answered by the load ring.
    ChardevSyncResolve,
    /// `(control, dmabuf, cookie, deadline_ms, flags)`. Make a new fence
    /// `cookie`, unsignalled, as [`NativeCall::ChardevSyncInstall`] makes one
    /// but installed in no program, and put it in the fence slot of the
    /// control's own live dmabuf `dmabuf`, in place of the one there: what a
    /// program's `DMA_BUF_IOCTL_EXPORT_SYNC_FILE` then snapshots
    /// (`docs/INTEL-GPU.md` §5, K5). `flags` must be 0. Signalled with
    /// [`NativeCall::ChardevSyncSignal`], by deadline and at the control's
    /// end as every fence. `BAD_STATE` for a cookie no live dmabuf of this
    /// control has, `ALREADY_BOUND` for a fence cookie that is live,
    /// `LIMIT_REACHED` past the control's fences. Not tied to a request.
    /// Answered by the load ring.
    ChardevDmabufFence,
    /// `(device)` → claim. Claim the x86-64 power core (`docs/POWERCTL.md`):
    /// `MANAGE` on the power node (`TREE_X86_POWER`), `ACCESS_DENIED` for
    /// any other node, `ALREADY_BOUND` while another claim stands,
    /// `BAD_STATE` once the core is latched off, `WRONG_TYPE` where there is
    /// none (AArch64, ARMv7-A). The claim is a channel end with `WAIT`
    /// alone: it cannot be sent, copied, read or written, and it sees
    /// `PEER_CLOSED` when the kernel ends the claim.
    PowerControlCreate,
    /// `(claim, eighths)` → the register as read back. Set the VR current
    /// limit, `MSR_VR_CURRENT_CONFIG` bits 12:0, to `eighths` of an ampere
    /// (firmware's own value is how a driver takes its raise back):
    /// `INVALID_ARGS` outside firmware's own limit up to the model's
    /// ceiling, `SHOULD_WAIT` for a raise within a second of the last,
    /// `LIMIT_REACHED` for a raise while the kernel's backstop reads hot,
    /// `BAD_STATE` latched off or the register left to firmware.
    PowerSet,
    /// `(claim, words: *[u64; POWER_READ_WORDS])`. The power core's
    /// readings (`types::POWER_READ_*`), read only. Renews the lease.
    PowerRead,
    /// `(token, cpu, in_service)`. Take processor `cpu` out of service
    /// (`in_service` 0) or bring it back (1), through the processor service
    /// token with `MANAGE` (`docs/CORE-QUARANTINE.md` §4): `INVALID_ARGS`
    /// for a processor past the count or a flag other than 0 or 1,
    /// `ACCESS_DENIED` without `MANAGE`, `WRONG_TYPE` on another object or
    /// where interrupts cannot be moved (AArch64, ARMv7-A), `BAD_STATE` for
    /// a processor that may not go, `TIMED_OUT` for one that did not
    /// answer. A processor already as asked is answered 0.
    CpuService,
    /// `(token, budget, answer: *[u64; MEMORY_SCRUB_ANSWER_WORDS])`. Test up
    /// to `budget` free frames with the RAM scrubber, through the memory
    /// scrub token with `MANAGE` (`docs/RAM-SCRUBBER.md` §4); the answer is
    /// what the batch did (`types::MEMORY_SCRUB_ANSWER_WORDS`):
    /// `INVALID_ARGS` for a budget of 0 or past 64, `ACCESS_DENIED` without
    /// `MANAGE`, `WRONG_TYPE` on another object or where the scrubber stands
    /// down, `SHOULD_WAIT` while another batch runs, `FAULT` for an answer
    /// nothing maps.
    MemoryScrub,
    /// `(clock, options)` → handle. A disarmed timer on `clock`
    /// ([`crate::types::TIMER_CLOCK_MONOTONIC`] or
    /// [`crate::types::TIMER_CLOCK_BOOT`], the same counter while nothing
    /// suspends), with [`crate::rights::Rights::TIMER`]. `options` must be
    /// 0. Charged to the caller's job: one object, and its heap as kernel
    /// memory. `INVALID_ARGS` for another clock or an option bit,
    /// `NO_MEMORY` at either limit (`docs/microkernel/K10.md`).
    TimerCreate,
    /// `(timer, spec: *TimerSpec, options)`. Arm `timer` (`WRITE`) once, at
    /// the spec's deadline on its clock -- from now with
    /// [`crate::types::TIMER_RELATIVE`] -- to fire within its slack after
    /// it, never before; a deadline already past fires in the call. Clears
    /// `READABLE` and supersedes any earlier arm. When it fires the timer is
    /// `READABLE` until it is set or cancelled again: a port hears it
    /// through [`NativeCall::ObjectWaitAsync`], a thread through
    /// [`NativeCall::ObjectWaitOne`]. One-shot only.
    TimerSet,
    /// `(timer)`. Disarm `timer` (`WRITE`) and clear `READABLE`; nothing
    /// the cancelled arm would have fired signals afterwards.
    TimerCancel,
    /// `(task, timeout_ms, options)` → handle. Attach an exception channel
    /// to a process or a job (`docs/microkernel/K4.md` §2.2), and answer its
    /// read end, with [`crate::rights::Rights::EXCEPTION_CHANNEL`]. The
    /// kernel keeps the only writing end, so everything read from it is the
    /// kernel's. Needs `SUPERVISE` on `task`; `timeout_ms` in
    /// `1..=EXCEPTION_TIMEOUT_MAX_MS` and `options` 0, else `INVALID_ARGS`;
    /// `ALREADY_BOUND` while a channel whose read end is open is attached;
    /// `BAD_STATE` for a process that has ended. Closing every handle to the
    /// read end detaches it.
    ExceptionChannelCreate,
    /// `(exception, op, buffer, length)`. Read the faulting thread's
    /// registers into `buffer` (`STATE_READ`, needs `READ`), or replace them
    /// from it (`STATE_WRITE`, needs `WRITE`), as
    /// [`crate::exception::Registers`]; `length` must be its size. A write is
    /// checked as `sigreturn` checks a frame and refused whole
    /// (`INVALID_ARGS`) if any field is one a program may not hold. Only
    /// while the exception is unresolved: `BAD_STATE` after a verdict,
    /// `TIMED_OUT` after its wait expired.
    ExceptionState,
    /// `(exception, verdict)`. Resume the faulting thread, end its process,
    /// or hand the fault on (`docs/microkernel/K4.md` §2.5). Needs `MANAGE`;
    /// once: `BAD_STATE` after a verdict, `TIMED_OUT` after its wait
    /// expired; `INVALID_ARGS` for any other verdict.
    ExceptionResolve,
    /// `(address, expected: u32, bitset: u32, flags, deadline: *u64, vmo)`.
    /// Sleep while the 32-bit word at `address` holds `expected`, until a
    /// wake of the same word whose bitset shares a bit with `bitset`, or the
    /// deadline passes. The word is at a user address, or with
    /// `ADDRESS_BY_VMO` `address` bytes into the VMO `vmo` names. With
    /// `ADDRESS_SHARED`, a word in a shared mapping is the same word in every
    /// process that maps its VMO, and the same as the word named by handle
    /// and offset; without it, a word is this process's alone. The deadline
    /// is absolute, in `CLOCK_MONOTONIC` nanoseconds; a null pointer waits
    /// forever. A wake can come from any process that can read the word, so
    /// a woken caller reads its word again. `SHOULD_WAIT` if the word does
    /// not hold `expected`; `TIMED_OUT`; `EINTR` when the caller is to leave;
    /// `NO_MEMORY` when its job's memory refuses the waiter; `FAULT` for a
    /// word that cannot be read; `INVALID_ARGS` for a misaligned word, a
    /// zero bitset, a flag not defined or an offset past the VMO. By handle,
    /// needs `READ`. Keeps the caller's whole vector state.
    AddressWait,
    /// `(address, count: u32, bitset: u32, flags, vmo)` → woken. Wake up to
    /// `count` waits on the word, oldest first, whose bitset shares a bit
    /// with `bitset`; zero wakes none. Flags and refusals as
    /// [`NativeCall::AddressWait`]'s.
    AddressWake,
    /// `(from, to, wake: u32, move: u32, flags, expected: u32)` → woken or
    /// moved. Wake up to `wake` waits on the word at `from` and move up to
    /// `move` more onto the word at `to`, both user addresses. With
    /// `ADDRESS_COMPARE`, `SHOULD_WAIT` unless `from` still holds `expected`.
    /// `ADDRESS_BY_VMO` is refused with `INVALID_ARGS`.
    AddressRequeue,
    /// `(words: *AddressWord, count, flags, deadline: *u64)` → index. Sleep
    /// on up to `ADDRESS_WAIT_ANY_MAX` words, each while it holds its
    /// expected value, until a wake of any one; answer its index. `flags` is
    /// zero; each word's own flags may say `ADDRESS_SHARED` and nothing
    /// else. Answers and refusals as [`NativeCall::AddressWait`]'s.
    AddressWaitAny,
    /// `()` → handle. A new, empty address space, with
    /// [`crate::rights::Rights::SPACE`]; its owner is the caller's job.
    SpaceCreate,
    /// `(space, vmo, address, length, protection, offset: *u64)` → address.
    /// [`NativeCall::VmoMap`] into the space the handle names. `protection` is
    /// `MAP_READ`, `MAP_READ | MAP_WRITE` or `MAP_READ | MAP_EXECUTE`;
    /// writable and executable together is `INVALID_ARGS`. Needs `MAP` on the
    /// space, `MAP` and `READ` on the VMO, `WRITE` on the VMO for a writable
    /// mapping, and `EXECUTE` on both for an executable one.
    SpaceMap,
    /// `(space, address, length)`. Unmap whatever lies in the range, whole
    /// pages; a hole is not an error. Needs `MAP`.
    SpaceUnmap,
    /// `(space, address, length, protection)`. Change the protection of a
    /// range wholly mapped by handle, within what each region's handle
    /// allowed (`ACCESS_DENIED` past it), never writable and executable
    /// (`INVALID_ARGS`). `BAD_STATE` for a range that reaches a region not
    /// mapped by handle. Needs `MAP`, and `EXECUTE` for an executable
    /// protection.
    SpaceProtect,
    /// `(space, address, buffer, length)` → bytes. Copy out of the space into
    /// the caller's buffer, at most [`SPACE_COPY_MAX`] bytes, short at the
    /// first page that cannot be read (`FAULT` if that is the first).
    /// Honours the region's protection. A page it faults in is charged to the
    /// space's owner, and refused at the owner's limit with `NO_MEMORY`.
    /// Needs `READ`.
    SpaceRead,
    /// `(space, address, length, protection)` → address. Map fresh private
    /// anonymous memory, zero until written, at `address` or wherever there
    /// is room if it is zero: a clone copies it on write. `protection` as
    /// [`NativeCall::SpaceMap`]'s. Needs `MAP`, and `EXECUTE` for an
    /// executable protection.
    SpaceAllocate,
    /// `(space, address, buffer, length)` → bytes. Copy the caller's buffer
    /// into the space, at most [`SPACE_COPY_MAX`] bytes, short at the first
    /// page that cannot be written (`FAULT` if that is the first). Only
    /// through writable regions; a copy-on-write page is copied first. What it
    /// commits is charged to the space's owner. Needs `WRITE`.
    SpaceWrite,
    /// `(space)` → handle. A copy-on-write clone of the space, as `fork`
    /// clones one: private memory copied on the first write by either side,
    /// shared mappings shared. The new handle carries the given one's rights,
    /// never more; the clone is owned by the caller's job. Needs `READ`.
    SpaceClone,
    /// `(context: *Context)` → the exit. Enter restricted mode with `context`, which is copied once and checked (`docs/microkernel/K1.md` §4). Normal mode of a shared process only.
    RestrictedEnter,
    /// `(value)` → the exit. Put `value` in the program's result register and re-enter the held context: legal after a system call exit alone.
    RestrictedResume,
    /// `(log, ptr, len)`: bytes to the kernel's debug log.
    DebugWrite,
    /// [`DEBUG_READ`].
    DebugRead,
    /// `(handle)` → kind and rights.
    ObjectKind,
    /// `()`: give up the processor.
    ThreadYield,
    /// `(clock)` → nanoseconds.
    ClockRead,
    /// `(ptr, len)`: entropy.
    RandomFill,
    /// `(console, ptr, len)` → bytes, not waiting.
    ConsoleRead,
    /// `(thread, ptr, words)`: the processors it may run on; thread 0 is the caller.
    ThreadAffinity,
    /// `(process, private)`: a handle of the caller's private table to that process's
    /// bootstrap slot. Linuxd's half of `PROCESS_GIVE`.
    BootstrapMove,
    /// `(space)`: a restricted space whose pages are placed.
    SpaceWindow,
    /// `(space, vmo, ptr, count)` → how many. Pages of a VMO placed in a window space.
    SpacePlace,
    /// `(job, runtime, deadline, period)` → 0. The calling thread's time reservation.
    ThreadReserve,
    /// `(vmo, first, mask)` → of the pages `mask` names, bit `n` for page `first + n` and 32
    /// at most, those that hold no frame now: never placed in a window space and held by
    /// nobody, their contents gone; and from bit 32 on, those placed once, which stay for good. A page in neither
    /// is held, and may go later. With `mask` 0, before any page is placed: keep the
    /// record this needs. Needs
    /// `WRITE` and `MAP`, and the caller's region to be the VMO's only mapper.
    VmoGiveBack,
    /// `(thread)` → 0. Exit that thread from restricted mode, now or at its next entry. Needs `SIGNAL`.
    RestrictedKick,
    /// `(out: *mut Context)` → 0. The held context, its flags normalised so that an entry accepts them.
    RestrictedContextRead,
    /// `(out, length)` → bytes. The program's vector state, as the standard image.
    RestrictedVectorsRead,
    /// `(in, length)` → 0. Replace the program's vector state with an image the kernel checks.
    RestrictedVectorsWrite,
    /// `(start, end, landing)` → 0. The code in the region that may fault on the restricted half, and where it lands.
    RestrictedCopyWindow,
    /// `(job, space: *u64)` → region. A partition's shared half and shared handle table; its space's handle at `space`. Needs `MANAGE` on the job.
    RegionCreate,
    /// `(region, job, space, name, name_length, out_space: *u64)` → process. A process of the region, over `space` or a fresh space whose handle goes to `out_space`. Needs `MANAGE` on the region and the job.
    ProcessCreateShared,
    /// `(entry, stack, argument)` → thread. A thread of the caller's own process, in normal mode.
    ThreadCreate,
    /// `(status, whole_process). Ends the calling thread, or its process. Never returns.`
    ThreadExit,
    /// `(private, rights, options)` → handle. Move a handle of this process's private table to the shared one. Needs `TRANSFER`, and `DUPLICATE` with `HANDLE_KEEP`.
    HandleToShared,
    /// `(shared, rights)` → handle. Move a handle of the shared table to this process's private one. Needs `TRANSFER`.
    HandleToPrivate,
    /// `()` → the exit. Re-enter the held context exactly as it stands.
    RestrictedContinue,
    /// `()` → thread. A handle to the calling thread, in normal mode.
    ThreadSelf,
    /// `(process, entry, stack, bootstrap)` → 0. Start a process of a region at `entry` on `stack`, in normal mode, with `bootstrap` moved to the shared table and its value in the first argument register. Needs `MANAGE`.
    ProcessStartShared,
    /// `(job, vmo)` → 0. Declare the VMO a buffer lower levels may write and the
    /// job's level may map. Needs `SET_LIMIT` on the job and `MAP` on the VMO, which
    /// has no pager. Once (`docs/microkernel/K17.md`).
    JobDeclareBuffer,
    /// `(port, wait_ns: *u64, options)` → pager. A pager whose page requests
    /// go to `port` (WRITE), and whose faults wait at most the `u64` at
    /// `wait_ns`, clamped to [`crate::types::PAGER_WAIT_MIN_NS`] and
    /// [`crate::types::PAGER_WAIT_MAX_NS`], 0 for the maximum. `options` must
    /// be 0. The handle carries [`crate::rights::Rights::PAGER_OBJECT`]: no
    /// `DUPLICATE`, so its close is the pager's death
    /// (`docs/microkernel/K3.md` §2.1).
    PagerCreate,
    /// `(pager)` → keeper handle. A keeper of the pager, at most one, with
    /// `Rights::KEEPER`: with it, the pager's handle closing parks the pager
    /// rather than failing its requests, so the next instance of its server can
    /// take them up (K13, `docs/microkernel/K13.md`). Needs `PAGER`;
    /// `ALREADY_BOUND` for a second.
    PagerKeep,
    /// `(keeper, port)` → pager handle. Take up a parked pager: its open requests
    /// are sent again, each under its own id, to `port`. Needs `MANAGE` on the
    /// keeper and `WRITE` on the port; `BAD_STATE` unless parked; on `NO_MEMORY` it
    /// stays parked.
    PagerTakeUp,
    /// `(pager, spec: *PagerVmoSpec)` → VMO. A VMO of `pages` pages whose
    /// absent pages are the pager's, with `key` in its requests and the
    /// `PAGER_VMO_*` options. Needs `PAGER` on the pager.
    PagerCreateVmo,
    /// `(pager, vmo, aux, spec: *PagerSupplySpec)`. Move the committed pages
    /// of the anonymous `aux` (READ, WRITE) into the absent pages of `vmo`,
    /// skipping pages `vmo` holds; end the requests now satisfied.
    PagerSupply,
    /// `(pager, vmo, op, spec: *PagerOpSpec)`. One of the `PAGER_OP_*`
    /// operations on a range of `vmo`.
    PagerOp,
    /// `(pager, vmo, spec: *PagerRange, buffer: *DirtyRange, capacity)` →
    /// count. The Dirty and awaiting-clean runs of a range, lowest first;
    /// `BUFFER_TOO_SMALL` with the first `capacity` written when more remain.
    PagerQueryDirty,
    /// `(op, channel, id_low, id_high, out)`, the id's low and high 32 bits
    /// in two registers on every architecture. Charging that follows the client
    /// (`docs/microkernel/K7.md`): a ticket the kernel issues for the
    /// caller's own job on a channel, which a server thread adopts through
    /// the other end so that what its native calls make for the request is
    /// charged to the client. `op` is one of
    /// [`crate::types::TICKET_ISSUE`] (needs `WRITE`; writes the new id, a
    /// `u64`, to `out`; `SHOULD_WAIT` past
    /// [`crate::types::MAX_TICKETS`] live on this end, `PEER_CLOSED`),
    /// [`crate::types::TICKET_ADOPT`] (needs `READ`; writes the issuer, a
    /// [`crate::types::TicketIssuer`], to `out`; `BAD_STATE` for an id the
    /// other end of this channel did not issue or that has ended),
    /// [`crate::types::TICKET_LEAVE`] (the other arguments ignored) and
    /// [`crate::types::TICKET_END`] (either end; `BAD_STATE` for an id this
    /// channel has no live ticket for). `INVALID_ARGS` for another `op`.
    ChargeTicket,
}

/// Whether `number` is in the native range at all.
///
/// The dispatcher asks this before any Linux table, which is what keeps the
/// two ABIs from ever having to agree on a number.
#[must_use]
pub const fn is_native(number: usize) -> bool {
    number >= FIRST && number <= LAST
}

/// What a native number does when it comes from restricted mode
/// (`docs/microkernel/K1.md` §2.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FromRestricted {
    /// The kernel answers it against the private table, and the thread stays.
    Answered,
    /// It exits, as a Linux number does: `linuxd` answers it.
    Exits,
    /// It is normal mode's: refused `BAD_STATE`, and the thread stays.
    NormalOnly,
}

/// What an answered call does when its copy misses a restricted space that is a
/// cache of `linuxd`'s (M5-LIFT §10, ledger 6326 (P2)).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CopyMiss {
    /// No effect is taken before its copies: it may run again.
    Rerun,
    /// It takes something first and gives it back when the copy fails
    /// (`Endpoint::unread`, `Port::put_back`): it may run again.
    Restores,
    /// It answers `FAULT`: anything not shown to be one of the other two.
    AnswersFault,
}

// A single row owns the wire number and both restricted-mode decisions.
// NativeCall stays independent: a variant without a row fails all three
// exhaustive matches. The only default is for gaps in the number space.
macro_rules! native_calls {
    ($($call:ident => $nr:ident, $restricted:ident, $miss:ident;)+) => {
        /// Every native call, in number order.
        pub const ALL: [NativeCall; 137] = [$(NativeCall::$call,)+];

        /// The call a number names, or `None` for a gap.
        #[must_use]
        #[deny(unreachable_patterns)]
        pub const fn decode(number: usize) -> Option<NativeCall> {
            match number {
                $(self::$nr => Some(NativeCall::$call),)+
                _ => None,
            }
        }

        /// The number a call is made with.
        #[must_use]
        pub const fn number(call: NativeCall) -> usize {
            match call {
                $(NativeCall::$call => self::$nr,)+
            }
        }

        /// The exhaustive restricted-mode policy required by K1 section 2.2.
        #[must_use]
        pub const fn from_restricted(call: NativeCall) -> FromRestricted {
            match call {
                $(NativeCall::$call => FromRestricted::$restricted,)+
            }
        }

        /// The exhaustive copy-miss policy for an answered call (N9).
        #[must_use]
        pub const fn copy_miss(call: NativeCall) -> CopyMiss {
            match call {
                $(NativeCall::$call => CopyMiss::$miss,)+
            }
        }
    };
}

native_calls! {
    // Call => number, restricted-mode action, copy-miss action.
    HandleClose => HANDLE_CLOSE, Answered, Rerun;
    HandleDuplicate => HANDLE_DUPLICATE, Answered, Rerun;
    HandleReplace => HANDLE_REPLACE, Answered, Rerun;
    ObjectWaitOne => OBJECT_WAIT_ONE, Answered, Rerun;
    ObjectWaitAsync => OBJECT_WAIT_ASYNC, Answered, Rerun;
    ObjectId => OBJECT_ID, Answered, Rerun;
    ChannelCreate => CHANNEL_CREATE, Answered, Rerun;
    ChannelWrite => CHANNEL_WRITE, Answered, Rerun;
    ChannelRead => CHANNEL_READ, Answered, Restores;
    ChannelWriteRead => CHANNEL_WRITE_READ, Answered, AnswersFault;
    ChannelReadAttested => CHANNEL_READ_ATTESTED, Answered, Restores;
    PortCreate => PORT_CREATE, Answered, Rerun;
    PortQueue => PORT_QUEUE, Answered, Rerun;
    PortWait => PORT_WAIT, Answered, Restores;
    PortFd => PORT_FD, Exits, AnswersFault;
    VmoCreate => VMO_CREATE, Answered, Rerun;
    VmoRead => VMO_READ, Answered, Rerun;
    VmoWrite => VMO_WRITE, Answered, Rerun;
    VmoGetSize => VMO_GET_SIZE, Answered, Rerun;
    VmoMap => VMO_MAP, Answered, AnswersFault;
    VmoPin => VMO_PIN, Answered, AnswersFault;
    VmoPinAddresses => VMO_PIN_ADDRESSES, Answered, AnswersFault;
    VmoExecutable => VMO_EXECUTABLE, Answered, AnswersFault;
    JobCreate => JOB_CREATE, Answered, AnswersFault;
    JobKill => JOB_KILL, Answered, AnswersFault;
    JobForCgroup => JOB_FOR_CGROUP, Exits, AnswersFault;
    JobSetLimit => JOB_SET_LIMIT, Answered, AnswersFault;
    JobGetQuota => JOB_GET_QUOTA, Answered, Rerun;
    ProcessCreate => PROCESS_CREATE, Answered, Rerun;
    ProcessStart => PROCESS_START, Answered, Rerun;
    ProcessGive => PROCESS_GIVE, Exits, AnswersFault;
    ProcessBootstrap => PROCESS_BOOTSTRAP, Answered, AnswersFault;
    ProcessStatus => PROCESS_STATUS, Answered, Rerun;
    ProcessSpace => PROCESS_SPACE, Answered, AnswersFault;
    InterruptCreate => INTERRUPT_CREATE, Answered, AnswersFault;
    InterruptBind => INTERRUPT_BIND, Answered, AnswersFault;
    InterruptAck => INTERRUPT_ACK, Answered, AnswersFault;
    IoMappingCreate => IO_MAPPING_CREATE, Answered, AnswersFault;
    IoMappingMap => IO_MAPPING_MAP, Answered, AnswersFault;
    IoMappingMapCombining => IO_MAPPING_MAP_COMBINING, Answered, AnswersFault;
    BlockRingCreate => BLOCK_RING_CREATE, Answered, AnswersFault;
    DeviceInfo => DEVICE_INFO, Answered, AnswersFault;
    DeviceQuiesce => DEVICE_QUIESCE, Answered, AnswersFault;
    NetRingCreate => NET_RING_CREATE, Answered, AnswersFault;
    DisplayControlCreate => DISPLAY_CONTROL_CREATE, Answered, AnswersFault;
    InputControlCreate => INPUT_CONTROL_CREATE, Answered, AnswersFault;
    RenderControlCreate => RENDER_CONTROL_CREATE, Answered, AnswersFault;
    DeviceClock => DEVICE_CLOCK, Answered, AnswersFault;
    SoundControlCreate => SOUND_CONTROL_CREATE, Answered, AnswersFault;
    LogControlCreate => LOG_CONTROL_CREATE, Answered, AnswersFault;
    DevmgrStart => DEVMGR_START, NormalOnly, AnswersFault;
    AuditRead => AUDIT_READ, Answered, AnswersFault;
    DeviceAperture => DEVICE_APERTURE, Answered, AnswersFault;
    DeviceConfigRead => DEVICE_CONFIG_READ, Answered, AnswersFault;
    DeviceConfigWrite => DEVICE_CONFIG_WRITE, Answered, AnswersFault;
    DeviceSetLimit => DEVICE_SET_LIMIT, Answered, AnswersFault;
    DeviceGetLimit => DEVICE_GET_LIMIT, Answered, AnswersFault;
    DeviceIsolation => DEVICE_ISOLATION, Answered, AnswersFault;
    ChardevControlCreate => CHARDEV_CONTROL_CREATE, Answered, AnswersFault;
    ChardevReply => CHARDEV_REPLY, Answered, AnswersFault;
    ChardevCopyIn => CHARDEV_COPY_IN, Answered, AnswersFault;
    ChardevCopyOut => CHARDEV_COPY_OUT, Answered, AnswersFault;
    ChardevFile => CHARDEV_FILE, Answered, AnswersFault;
    ChardevDmabufInstall => CHARDEV_DMABUF_INSTALL, Answered, AnswersFault;
    ChardevDmabufResolve => CHARDEV_DMABUF_RESOLVE, Answered, AnswersFault;
    ChardevSyncInstall => CHARDEV_SYNC_INSTALL, Answered, AnswersFault;
    ChardevSyncSignal => CHARDEV_SYNC_SIGNAL, Answered, AnswersFault;
    ChardevSyncResolve => CHARDEV_SYNC_RESOLVE, Answered, AnswersFault;
    ChardevDmabufFence => CHARDEV_DMABUF_FENCE, Answered, AnswersFault;
    PowerControlCreate => POWER_CONTROL_CREATE, Answered, AnswersFault;
    PowerSet => POWER_SET, Answered, AnswersFault;
    PowerRead => POWER_READ, Answered, AnswersFault;
    CpuService => CPU_SERVICE, Answered, AnswersFault;
    MemoryScrub => MEMORY_SCRUB, Answered, AnswersFault;
    AddressWait => ADDRESS_WAIT, Answered, AnswersFault;
    AddressWake => ADDRESS_WAKE, Answered, AnswersFault;
    AddressRequeue => ADDRESS_REQUEUE, Answered, AnswersFault;
    AddressWaitAny => ADDRESS_WAIT_ANY, Answered, AnswersFault;
    ChargeTicket => CHARGE_TICKET, Answered, AnswersFault;
    TimerCreate => TIMER_CREATE, Answered, AnswersFault;
    TimerSet => TIMER_SET, Answered, AnswersFault;
    TimerCancel => TIMER_CANCEL, Answered, AnswersFault;
    PagerCreate => PAGER_CREATE, Answered, AnswersFault;
    PagerCreateVmo => PAGER_CREATE_VMO, Answered, AnswersFault;
    PagerSupply => PAGER_SUPPLY, Answered, AnswersFault;
    PagerOp => PAGER_OP, Answered, AnswersFault;
    PagerQueryDirty => PAGER_QUERY_DIRTY, Answered, AnswersFault;
    SpaceCreate => SPACE_CREATE, Answered, AnswersFault;
    SpaceMap => SPACE_MAP, Answered, AnswersFault;
    SpaceUnmap => SPACE_UNMAP, Answered, AnswersFault;
    SpaceProtect => SPACE_PROTECT, Answered, AnswersFault;
    SpaceAllocate => SPACE_ALLOCATE, Answered, AnswersFault;
    SpaceRead => SPACE_READ, Answered, Rerun;
    SpaceWrite => SPACE_WRITE, Answered, AnswersFault;
    SpaceClone => SPACE_CLONE, Answered, AnswersFault;
    ExceptionChannelCreate => EXCEPTION_CHANNEL_CREATE, Answered, AnswersFault;
    ExceptionState => EXCEPTION_STATE, Answered, AnswersFault;
    ExceptionResolve => EXCEPTION_RESOLVE, Answered, AnswersFault;
    RestrictedEnter => RESTRICTED_ENTER, NormalOnly, AnswersFault;
    RestrictedResume => RESTRICTED_RESUME, NormalOnly, AnswersFault;
    RestrictedKick => RESTRICTED_KICK, Answered, AnswersFault;
    RestrictedContextRead => RESTRICTED_CONTEXT_READ, NormalOnly, AnswersFault;
    RestrictedVectorsRead => RESTRICTED_VECTORS_READ, NormalOnly, AnswersFault;
    RestrictedVectorsWrite => RESTRICTED_VECTORS_WRITE, NormalOnly, AnswersFault;
    RestrictedCopyWindow => RESTRICTED_COPY_WINDOW, NormalOnly, AnswersFault;
    RegionCreate => REGION_CREATE, NormalOnly, AnswersFault;
    ProcessCreateShared => PROCESS_CREATE_SHARED, NormalOnly, AnswersFault;
    ThreadCreate => THREAD_CREATE, NormalOnly, AnswersFault;
    ThreadExit => THREAD_EXIT, NormalOnly, AnswersFault;
    HandleToShared => HANDLE_TO_SHARED, NormalOnly, AnswersFault;
    HandleToPrivate => HANDLE_TO_PRIVATE, NormalOnly, AnswersFault;
    RestrictedContinue => RESTRICTED_CONTINUE, NormalOnly, AnswersFault;
    ProcessStartShared => PROCESS_START_SHARED, NormalOnly, AnswersFault;
    ThreadSelf => THREAD_SELF, NormalOnly, AnswersFault;
    ProcessMake => PROCESS_MAKE, Answered, AnswersFault;
    ProcessRun => PROCESS_RUN, Answered, AnswersFault;
    PagerKeep => PAGER_KEEP, Answered, AnswersFault;
    PagerTakeUp => PAGER_TAKE_UP, Answered, AnswersFault;
    DebugWrite => DEBUG_WRITE, NormalOnly, AnswersFault;
    DebugRead => DEBUG_READ, NormalOnly, AnswersFault;
    ThreadYield => THREAD_YIELD, NormalOnly, AnswersFault;
    ClockRead => CLOCK_READ, NormalOnly, AnswersFault;
    RandomFill => RANDOM_FILL, NormalOnly, AnswersFault;
    ConsoleRead => CONSOLE_READ, NormalOnly, AnswersFault;
    ObjectKind => OBJECT_KIND, NormalOnly, AnswersFault;
    ThreadAffinity => THREAD_AFFINITY, NormalOnly, AnswersFault;
    BootstrapMove => BOOTSTRAP_MOVE, NormalOnly, AnswersFault;
    SpaceWindow => SPACE_WINDOW, NormalOnly, AnswersFault;
    SpacePlace => SPACE_PLACE, NormalOnly, AnswersFault;
    VmoGiveBack => VMO_GIVE_BACK, NormalOnly, AnswersFault;
    DeviceBindDomain => DEVICE_BIND_DOMAIN, Answered, AnswersFault;
    VmoDigest => VMO_DIGEST, Answered, Rerun;
    ProcessImages => PROCESS_IMAGES, Answered, AnswersFault;
    DeviceServed => DEVICE_SERVED, Answered, AnswersFault;
    VmoHold => VMO_HOLD, Answered, AnswersFault;
    JobDeclareBuffer => JOB_DECLARE_BUFFER, NormalOnly, AnswersFault;
    ThreadReserve => THREAD_RESERVE, NormalOnly, AnswersFault;
}
