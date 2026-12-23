//! `dma_queues=kernel`: the queue of a virtio device on a virtual machine
//! with no IOMMU, held by the kernel (`docs/DMA-MEDIATION.md` §11).
//!
//! The dangerous act is one, writing an address where the device will read
//! it, and it happens in [`ferrix_held_queue`] alone. What is here gives that
//! crate its memory and its device:
//!
//! * the driver of a held node maps none of its registers and is told no
//!   address: [`holds`] is asked by every call that would give it either;
//! * [`Running`] is the one way the device is on. Making it resets the
//!   device, and it ends by [`stop`], which resets it again, reads that back,
//!   and only then lets the pinned pages and the ring go;
//! * a device that will not reset keeps its pages for good and is not driven
//!   again ([`State::Dead`]);
//! * a driver that dies leaves its device on, and what it was lent held: the
//!   device writes into pages nobody else has until the quiesce before the
//!   next driver, or that driver's open, stops it ([`quiesce`]).

use alloc::sync::Arc;
use core::sync::atomic::{AtomicBool, Ordering};

use ferrix_bootinfo::{BootView, PAGE_SIZE};
use ferrix_errno::Errno;
use ferrix_held_queue::features;
use ferrix_held_queue::queue::{DeviceQueue, Refusal, Segment, SubmitError};
use ferrix_held_queue::slots::DeviceSlots;
use ferrix_native_abi::handle::Handle;
use ferrix_native_abi::queue::{
    self, COMPLETE_MOST, CONFIG_MOST, FINISHED_BYTES, Finished, Opened, SEGMENT_BYTES, SUBMIT_MOST,
};
use ferrix_native_abi::rights::Rights;
use ferrix_native_abi::status;
use ferrix_native_abi::types::PIN_READ_ONLY;
use ferrix_pci::virtio::{
    MODERN_DEVICE_BASE, MODERN_DEVICE_LAST, TRANSITIONAL_DEVICE_FIRST, TRANSITIONAL_DEVICE_LAST,
    VENDOR,
};
use ferrix_virtio::pci::{
    self as transport, COMMON_CONFIG_LEN, CONFIG_GENERATION, CommonConfig, DEVICE_STATUS,
    QueueAddresses,
};
use ferrix_virtqueue::{Layout, QueueMemory};

use crate::device::{DeviceNode, RegisterBlock, VirtioBlocks};
use crate::mmio::Mmio;
use crate::object::process::{Exit, Host, Process};
use crate::sync::SpinLock;
use crate::syscall::{native, uaccess};
use crate::trap::SyscallArgs;
use crate::user::vmo::Held;
use crate::{arch, audit, mm, timer, vmap};

/// Held devices a machine has at most; one more is not driven.
const DEVICES: usize = 8;
/// The pins one device has at a time, as [`DeviceSlots`] counts them.
const PINS: usize = 8;
/// How long a device is given to say it has reset.
const RESET_NANOS: u64 = 100_000_000;
/// Reads of the status when the features are agreed, the device being reset
/// already.
const RESET_POLLS: u32 = 1000;
/// Reads of the configuration before one that keeps changing is given up.
const CONFIG_TRIES: u32 = 8;
/// The most bytes one pin has: what the slots have room for.
const MOST_PINNED: u64 = 256 * PAGE_SIZE;
/// The most queues one device has.
const QUEUES: usize = features::MOST_QUEUES;
/// The vector every queue of the device raises.
const VECTOR: u16 = 0;

/// Whether a hypervisor was positively seen at boot. Not `is_guest`, which
/// says yes on AArch64 when it cannot tell.
static GUEST: AtomicBool = AtomicBool::new(false);

/// Record what the machine is, before any program runs.
pub fn init(view: &BootView<'_>) {
    GUEST.store(arch::hypervisor_seen(view), Ordering::Release);
}

/// Whether the kernel holds `node`'s queue: a virtio device of a kind that is
/// listed, on a virtual machine shown to have no IOMMU. Asked by every call
/// that would tell a driver an address or give it a register.
pub fn holds(node: &DeviceNode) -> bool {
    kind_of(node).is_some_and(|kind| features::shown(kind, transport::FEATURE_VERSION_1).is_ok())
        && crate::iommu::proven_absent()
        && GUEST.load(Ordering::Acquire)
}

/// The virtio device type of `node`'s function, as enumeration read it.
fn kind_of(node: &DeviceNode) -> Option<u16> {
    let function = node.pci_function()?;
    let _ = function.virtio?;
    match function.device {
        _ if function.vendor != VENDOR => None,
        id @ MODERN_DEVICE_BASE..=MODERN_DEVICE_LAST => Some(id - MODERN_DEVICE_BASE),
        TRANSITIONAL_DEVICE_FIRST..=TRANSITIONAL_DEVICE_LAST => Some(function.subsystem),
        _ => None,
    }
}

/// A block of the device's registers, mapped for the kernel.
#[derive(Debug)]
struct Block {
    registers: Mmio,
    virt: u64,
    len: u32,
}

impl Block {
    /// Map `block`.
    fn map(block: RegisterBlock) -> Result<Self, Errno> {
        let phys = block
            .phys
            .checked_add(u64::from(block.offset))
            .ok_or(status::WRONG_TYPE)?;
        let virt =
            vmap::map_device(phys, u64::from(block.length)).map_err(|_| status::NO_MEMORY)?;
        Ok(Block {
            registers: Mmio::at(virt),
            virt,
            len: block.length,
        })
    }
}

impl Drop for Block {
    fn drop(&mut self) {
        let _ = vmap::unmap_device(self.virt);
    }
}

impl CommonConfig for Block {
    fn read8(&self, offset: u32) -> u8 {
        self.registers.read8(u64::from(offset))
    }
    fn read16(&self, offset: u32) -> u16 {
        self.registers.read16(u64::from(offset))
    }
    fn read32(&self, offset: u32) -> u32 {
        self.registers.read32(u64::from(offset))
    }
    fn write8(&mut self, offset: u32, value: u8) {
        self.registers.write8(u64::from(offset), value);
    }
    fn write16(&mut self, offset: u32, value: u16) {
        self.registers.write16(u64::from(offset), value);
    }
    fn write32(&mut self, offset: u32, value: u32) {
        self.registers.write32(u64::from(offset), value);
    }
}

/// The ring's page: the kernel's own, in no VMO and no program's map.
#[derive(Debug)]
struct Ring {
    frame: u64,
}

impl Ring {
    /// A zeroed page.
    fn new() -> Result<Self, Errno> {
        let frame = mm::allocate_frames(0).ok_or(status::NO_MEMORY)?;
        mm::zero_frame(frame);
        Ok(Ring { frame })
    }

    /// Its address, for the device.
    const fn phys(&self) -> u64 {
        self.frame * PAGE_SIZE
    }

    /// Where the kernel reaches `offset` of it.
    fn at(&self, offset: usize) -> u64 {
        mm::direct_map(self.phys()) + offset as u64
    }
}

// SAFETY: (DMA) the page is this ring's alone from `new` until `Running::stop`
// has seen the device reset, page-aligned, and holds the layout ([`start`]
// refuses one that does not fit). Each `u16` is one aligned access, `Layout`'s
// fields being at even offsets, and `barrier` orders them for the device.
unsafe impl QueueMemory for Ring {
    fn read_u8(&self, offset: usize) -> u8 {
        // SAFETY: (DMA) `offset` is inside the layout, so inside the page.
        unsafe { core::ptr::read_volatile(self.at(offset) as *const u8) }
    }
    fn write_u8(&mut self, offset: usize, value: u8) {
        // SAFETY: (DMA) as `read_u8`.
        unsafe { core::ptr::write_volatile(self.at(offset) as *mut u8, value) };
    }
    fn read_u16(&self, offset: usize) -> u16 {
        // SAFETY: (DMA) as `read_u8`, at an even offset.
        u16::from_le(unsafe { core::ptr::read_volatile(self.at(offset) as *const u16) })
    }
    fn write_u16(&mut self, offset: usize, value: u16) {
        // SAFETY: (DMA) as `read_u16`.
        unsafe { core::ptr::write_volatile(self.at(offset) as *mut u16, value.to_le()) };
    }
    fn barrier(&self) {
        arch::dma_barrier();
    }
}

impl Drop for Ring {
    fn drop(&mut self) {
        mm::deallocate_frames(self.frame, 0);
    }
}

/// The registers of a device while it is on, or being turned on or off.
#[derive(Debug)]
struct Running {
    common: Block,
    notify: Block,
    config: Block,
    /// The held queues, by the device's numbers for them.
    queues: &'static [u16],
    /// Where in `notify` each one's doorbell is.
    doorbells: [u64; QUEUES],
}

impl Running {
    /// The held queue a driver calls `queue`: its place, and the device's
    /// number for it.
    fn named(&self, queue: u64) -> Result<(usize, u16), Errno> {
        let at = usize::try_from(queue)
            .ok()
            .and_then(|at| arch::nospec_index(at, self.queues.len()))
            .ok_or(status::INVALID_ARGS)?;
        let number = self.queues.get(at).ok_or(status::INVALID_ARGS)?;
        Ok((at, *number))
    }
}

/// Where a held device is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    /// Reset, with nothing lent to it.
    Off,
    /// Somebody is turning it on or off, with no lock held.
    Changing,
    /// A driver's.
    On,
    /// It would not reset. What it was lent stays in the unit for good and
    /// it is not driven again.
    Dead,
}

/// One held device, from its first start to the end of the boot. The epoch
/// in `slots` outlives every driver, so a name one was given is never good
/// for the next.
#[derive(Debug)]
struct Unit {
    /// The node's index in [`crate::device::devices`].
    node: Option<usize>,
    state: State,
    /// The process that opened the queue.
    owner: Option<Arc<Exit>>,
    /// The pins, by the names the driver has for them.
    slots: DeviceSlots,
    /// The pages behind `slots`, each kept until the device has reset.
    holds: [Option<Held>; PINS],
    /// Started while `On`, and kept in a unit that is `Dead`.
    queues: [DeviceQueue<Ring>; QUEUES],
    /// Some while `On`.
    running: Option<Running>,
}

/// The held devices. In place, for their size, and never given back: a
/// machine's devices are the machine's for the boot.
static UNITS: [SpinLock<Unit>; DEVICES] = [const {
    SpinLock::new(Unit {
        node: None,
        state: State::Off,
        owner: None,
        slots: DeviceSlots::new(),
        holds: [const { None }; PINS],
        queues: [const { DeviceQueue::STOPPED }; QUEUES],
        running: None,
    })
}; DEVICES];

/// `node`'s unit, if it has one.
fn unit_of(node: &DeviceNode) -> Option<&'static SpinLock<Unit>> {
    UNITS
        .iter()
        .find(|unit| unit.lock().node == Some(node.index()))
}

/// `node`'s unit, the first free one if it has none yet.
fn unit_for(node: &DeviceNode) -> Result<&'static SpinLock<Unit>, Errno> {
    UNITS
        .iter()
        .find(|unit| {
            let mut unit = unit.lock();
            // Units are taken in order and kept, so none past a free one is
            // this node's.
            *unit.node.get_or_insert(node.index()) == node.index()
        })
        .ok_or(status::LIMIT_REACHED)
}

impl Unit {
    /// The device, if `owner` has it on.
    fn of(&mut self, owner: &Arc<Exit>) -> Result<&mut Unit, Errno> {
        match &self.owner {
            Some(held) if !Arc::ptr_eq(held, owner) => Err(status::ALREADY_BOUND),
            Some(_) if self.state == State::On => Ok(self),
            _ => Err(status::BAD_STATE),
        }
    }

    /// Stop every queue: their rings, which the device no longer reaches.
    fn rings(&mut self) -> [Option<Ring>; QUEUES] {
        self.queues.each_mut().map(DeviceQueue::stop)
    }
}

/// Answer the native call `args`, which no other part of the kernel serves.
///
/// # Errors
///
/// `ENOSYS` for a number that is not of [`queue`]; otherwise the call's own.
pub fn call(args: &SyscallArgs, caller: Option<&dyn Host>) -> Result<usize, Errno> {
    if !(queue::DEVICE_QUEUE_OPEN..=queue::DEVICE_QUEUE_CLOSE).contains(&args.number) {
        return Err(Errno::ENOSYS);
    }
    let process = caller.ok_or(Errno::ESRCH)?.core();
    let answered = answer(args.number, process, args.args);
    if answered == Err(status::ACCESS_DENIED) {
        audit::record(
            audit::RIGHTS,
            audit::Outcome::Refused,
            i16::try_from(status::ACCESS_DENIED.0).unwrap_or(i16::MAX),
            audit::Subject::of(process),
            audit::Target {
                kind: audit::target::HANDLE,
                id: args.args[0],
            },
            [args.number as u32, 0, 0],
        );
    }
    answered
}

/// [`call`], for a number that is one of these.
fn answer(number: usize, process: &Process, a: [u64; 6]) -> Result<usize, Errno> {
    let node = native::device_in(process, Handle::from_register(a[0]), Rights::MANAGE)?;
    native::certified_grant(process, &node)?;
    if !holds(&node) {
        return Err(status::WRONG_TYPE);
    }
    let owner = process.exit_record();
    if number == queue::DEVICE_QUEUE_OPEN {
        return open(process, &node, owner, [a[1], a[2], a[3]]);
    }
    let unit = unit_of(&node).ok_or(status::BAD_STATE)?;
    match number {
        queue::DEVICE_QUEUE_PIN => pin(process, unit, &owner, [a[1], a[2], a[3], a[4]]),
        queue::DEVICE_QUEUE_SUBMIT => {
            submit(process, &node, unit, &owner, [a[1], a[2], a[3], a[4]])
        }
        queue::DEVICE_QUEUE_COMPLETE => complete(process, &node, unit, &owner, [a[1], a[2], a[3]]),
        queue::DEVICE_QUEUE_CONFIG => config(process, unit, &owner, [a[1], a[2], a[3]]),
        _ => {
            let state = {
                let unit = unit.lock();
                let other = |held: &Arc<Exit>| !Arc::ptr_eq(held, &owner);
                if unit.owner.as_ref().is_some_and(other) {
                    return Err(status::ALREADY_BOUND);
                }
                unit.state
            };
            // After a fault it is off already, which is all that is asked.
            if state != State::Off {
                stop(&node, unit)?;
            }
            Ok(0)
        }
    }
}

/// `DEVICE_QUEUE_OPEN`.
fn open(
    process: &Process,
    node: &DeviceNode,
    owner: Arc<Exit>,
    [wanted, size, out]: [u64; 3],
) -> Result<usize, Errno> {
    let unit = unit_for(node)?;
    // A driver that died left it on, its pages held for it.
    quiesce(node)?;
    {
        let mut unit = unit.lock();
        if unit.state != State::Off {
            return Err(status::BAD_STATE);
        }
        unit.state = State::Changing;
        unit.owner = Some(owner);
    }
    let started = start(node, unit, wanted, u16::try_from(size).unwrap_or(u16::MAX));
    let opened = {
        let mut unit = unit.lock();
        match started {
            Ok((running, opened)) => {
                unit.running = Some(running);
                unit.state = State::On;
                opened
            }
            Err((why, halted)) => {
                let rings = halted.then(|| unit.rings());
                unit.state = if halted { State::Off } else { State::Dead };
                unit.owner = None;
                drop(unit);
                drop(rings);
                return Err(why);
            }
        }
    };
    uaccess::copy_to_user(process.own_space(), out, &opened.to_bytes())
        .map_err(|_| status::FAULT)?;
    Ok(0)
}

/// Reset the device of `node`, agree on the features `wanted`, give it its
/// queues of at most `size` entries and turn it on.
///
/// # Errors
///
/// Why not, and whether the device is seen off, with no way to a ring.
fn start(
    node: &DeviceNode,
    unit: &SpinLock<Unit>,
    wanted: u64,
    size: u16,
) -> Result<(Running, Opened), (Errno, bool)> {
    let Prepared {
        mut running,
        opened,
        layout,
        multiplier,
    } = prepare(node, wanted, size)?;
    let mut bases = [0; QUEUES];
    for (at, base) in bases.iter_mut().enumerate().take(running.queues.len()) {
        let ring = Ring::new().map_err(|why| (why, true))?;
        *base = ring.phys();
        let mut unit = unit.lock();
        let queue = unit.queues.get_mut(at).ok_or((status::BAD_STATE, true))?;
        let started = queue.start(layout, ring);
        started.map_err(|_| (status::BAD_STATE, true))?;
    }
    // From here the device knows the rings' addresses: whatever fails, it is
    // stopped as one that ran.
    match activate(node, &mut running, &layout, bases, multiplier) {
        Ok(()) => Ok((running, opened)),
        Err(why) => Err((why, halt(node, &mut running))),
    }
}

/// A device reset and agreed with, that knows of no ring.
struct Prepared {
    running: Running,
    opened: Opened,
    layout: Layout,
    /// Of the notify offsets.
    multiplier: u32,
}

/// [`start`] up to the ring, which the device has not been told of.
///
/// # Errors
///
/// As [`start`]'s: a device that will not reset is not seen off, and has its
/// bus mastering taken away.
fn prepare(node: &DeviceNode, wanted: u64, size: u16) -> Result<Prepared, (Errno, bool)> {
    let (kind, blocks) = kind_of(node)
        .zip(node.pci_function().and_then(|function| function.virtio))
        .ok_or((status::WRONG_TYPE, true))?;
    let mut running = map(kind, &blocks).map_err(|why| (why, true))?;
    if !reset(&mut running.common) {
        let _ = node.disable_dma();
        return Err((status::BAD_STATE, false));
    }
    agree(kind, running, wanted, size, blocks.notify_multiplier).map_err(|why| (why, true))
}

/// The registers of a device of `kind`, mapped for the kernel.
fn map(kind: u16, blocks: &VirtioBlocks) -> Result<Running, Errno> {
    if blocks.common.length < COMMON_CONFIG_LEN {
        return Err(status::WRONG_TYPE);
    }
    Ok(Running {
        common: Block::map(blocks.common)?,
        notify: Block::map(blocks.notify)?,
        config: Block::map(blocks.device.ok_or(status::WRONG_TYPE)?)?,
        queues: features::queues(kind),
        doorbells: [0; QUEUES],
    })
}

/// Agree on features and a size with a device that is reset.
fn agree(
    kind: u16,
    mut running: Running,
    wanted: u64,
    size: u16,
    multiplier: u32,
) -> Result<Prepared, Errno> {
    let device = |_| status::BAD_STATE;
    let common = &mut running.common;
    let offered = transport::device_features(common);
    // Those of the driver's that are to be had; it is told which.
    let features = features::shown(kind, offered)
        .and_then(|shown| features::agreed(kind, offered, wanted & shown))
        .map_err(|_| status::NOT_SUPPORTED)?;
    let features = transport::negotiate(common, features, features, RESET_POLLS).map_err(device)?;
    let mut size = size.min(DeviceQueue::<Ring>::MOST);
    for &queue in running.queues {
        size = size.min(transport::queue_max_size(common, queue).map_err(device)?);
    }
    let size = size.checked_ilog2().map_or(0, |log| 1 << log);
    let layout = Layout::for_size(size).map_err(|_| status::INVALID_ARGS)?;
    if layout.total_size as u64 > PAGE_SIZE {
        return Err(status::BAD_STATE);
    }
    let opened = Opened {
        features,
        size: u32::from(size),
        config: running.config.len,
    };
    Ok(Prepared {
        running,
        opened,
        layout,
        multiplier,
    })
}

/// Tell the device where its rings are, and turn it on.
fn activate(
    node: &DeviceNode,
    running: &mut Running,
    layout: &Layout,
    bases: [u64; QUEUES],
    multiplier: u32,
) -> Result<(), Errno> {
    let device = |_| status::BAD_STATE;
    let common = &mut running.common;
    let doorbells = running.doorbells.iter_mut();
    for ((&queue, base), doorbell) in running.queues.iter().zip(bases).zip(doorbells) {
        let addresses = QueueAddresses {
            descriptors: base + layout.descriptor_table as u64,
            driver: base + layout.available_ring as u64,
            device: base + layout.used_ring as u64,
        };
        let active = transport::activate_queue(common, queue, layout.queue_size, addresses, VECTOR)
            .map_err(device)?;
        *doorbell = transport::notify_offset(active.notify_off, multiplier);
        let end = doorbell.checked_add(2).ok_or(status::BAD_STATE)?;
        if active.vector != VECTOR || end > u64::from(running.notify.len) {
            return Err(status::BAD_STATE);
        }
    }
    // A change of the configuration, or a device in need of a reset, comes on
    // the queues' vector too; one that has no room for it is asked instead.
    let _ = transport::set_config_vector(common, VECTOR);
    node.enable_dma().map_err(|_| status::BAD_STATE)?;
    transport::driver_ok(common).map_err(device)
}

/// `DEVICE_QUEUE_PIN`.
fn pin(
    process: &Process,
    unit: &SpinLock<Unit>,
    owner: &Arc<Exit>,
    [vmo, offset, length, options]: [u64; 4],
) -> Result<usize, Errno> {
    if options & !PIN_READ_ONLY != 0
        || !(1..=MOST_PINNED).contains(&length)
        || !offset.is_multiple_of(PAGE_SIZE)
        || !length.is_multiple_of(PAGE_SIZE)
    {
        return Err(status::INVALID_ARGS);
    }
    let writable = options & PIN_READ_ONLY == 0;
    let vmo = process.with_handles(|table| {
        let vmo = Handle::from_register(vmo);
        if writable {
            let _ = native::unpaged_vmo_in(table, vmo, Rights::WRITE)?;
        }
        native::unpaged_vmo_in(table, vmo, Rights::READ)
    })?;
    // No room is made by ending anybody or by dropping a cache: a driver
    // whose pages do not fit does not start.
    let held = vmo
        .hold(offset / PAGE_SIZE, length / PAGE_SIZE)
        .map_err(native::vmo_error)?;
    // Dropped with no lock held, if it is not taken.
    let mut held = Some(held);
    let mut unit = unit.lock();
    let named = unit.of(owner).and_then(|unit| {
        let free = unit.holds.iter_mut().find(|hold| hold.is_none());
        let (free, pages) = free.zip(held.as_ref()).ok_or(status::LIMIT_REACHED)?;
        let pages = pages.frames().iter().map(|frame| frame * PAGE_SIZE);
        let id = unit
            .slots
            .pin(pages, writable)
            .map_err(|_| status::LIMIT_REACHED)?;
        *free = held.take();
        Ok(id.0 as usize)
    });
    drop(unit);
    drop(held);
    named
}

/// A segment of no pin's.
const NOTHING: Segment = Segment {
    slot: 0,
    offset: 0,
    len: 0,
    flags: 0,
};

/// The `count` segments the driver wrote at `at`, in `chain`: the kernel's own
/// copy, made before anything of it is looked at, since the driver may be
/// changing it now.
fn asked<'a>(
    process: &Process,
    at: u64,
    count: u64,
    chain: &'a mut [Segment; SUBMIT_MOST],
) -> Result<&'a [Segment], Errno> {
    let count = usize::try_from(count).map_err(|_| status::INVALID_ARGS)?;
    let chain = chain.get_mut(..count).ok_or(status::INVALID_ARGS)?;
    let mut bytes = [0; SUBMIT_MOST * SEGMENT_BYTES];
    let asked = bytes
        .get_mut(..count * SEGMENT_BYTES)
        .ok_or(status::INVALID_ARGS)?;
    uaccess::copy_from_user(process.own_space(), at, asked).map_err(|_| status::FAULT)?;
    for (to, bytes) in chain.iter_mut().zip(asked.as_chunks::<SEGMENT_BYTES>().0) {
        let from = queue::Segment::from_bytes(*bytes);
        *to = Segment {
            slot: from.slot,
            offset: from.offset,
            len: from.len,
            flags: from.flags,
        };
    }
    Ok(chain)
}

/// `DEVICE_QUEUE_SUBMIT`.
fn submit(
    process: &Process,
    node: &DeviceNode,
    unit: &SpinLock<Unit>,
    owner: &Arc<Exit>,
    [at, count, token, queue]: [u64; 4],
) -> Result<usize, Errno> {
    let mut chain = [NOTHING; SUBMIT_MOST];
    let chain = asked(process, at, count, &mut chain)?;
    let submitted = {
        let mut unit = unit.lock();
        let unit = unit.of(owner)?;
        let running = unit.running.as_mut().ok_or(status::BAD_STATE)?;
        let (at, number) = running.named(queue)?;
        let doorbell = running.doorbells.get(at).ok_or(status::INVALID_ARGS)?;
        let queue = unit.queues.get_mut(at).ok_or(status::INVALID_ARGS)?;
        let submitted = queue.submit(&unit.slots, chain, token);
        if submitted.is_ok() && queue.wants_doorbell() {
            arch::dma_barrier();
            running.notify.registers.write16(*doorbell, number);
        }
        submitted
    };
    if matches!(submitted, Err(SubmitError::Fault(_))) {
        stop(node, unit)?;
    }
    submitted.map(|()| 0).map_err(answer_to)
}

/// What a driver is told of a chain that was not taken.
const fn answer_to(why: SubmitError) -> Errno {
    match why {
        SubmitError::Refused(Refusal::Busy) => status::SHOULD_WAIT,
        SubmitError::Refused(Refusal::Outside(_)) => status::ACCESS_DENIED,
        SubmitError::Refused(_) => status::INVALID_ARGS,
        SubmitError::Fault(_) => status::BAD_STATE,
    }
}

/// `DEVICE_QUEUE_COMPLETE`.
fn complete(
    process: &Process,
    node: &DeviceNode,
    unit: &SpinLock<Unit>,
    owner: &Arc<Exit>,
    [out, capacity, queue]: [u64; 3],
) -> Result<usize, Errno> {
    let mut bytes = [0; COMPLETE_MOST * FINISHED_BYTES];
    let most = usize::try_from(capacity).map_or(COMPLETE_MOST, |most| most.min(COMPLETE_MOST));
    let mut count = 0;
    let mut broken = false;
    {
        let mut unit = unit.lock();
        let unit = unit.of(owner)?;
        let running = unit.running.as_ref().ok_or(status::BAD_STATE)?;
        let (at, _) = running.named(queue)?;
        let queue = unit.queues.get_mut(at).ok_or(status::INVALID_ARGS)?;
        for to in bytes
            .as_chunks_mut::<FINISHED_BYTES>()
            .0
            .iter_mut()
            .take(most)
        {
            match queue.finished() {
                Ok(Some(done)) => {
                    *to = Finished {
                        token: done.token,
                        written: done.written,
                        reserved: 0,
                    }
                    .to_bytes();
                    count += 1;
                }
                Ok(None) => break,
                Err(_) => {
                    broken = true;
                    break;
                }
            }
        }
    }
    if broken {
        stop(node, unit)?;
        return Err(status::BAD_STATE);
    }
    let written = bytes.get(..count * FINISHED_BYTES).unwrap_or_default();
    uaccess::copy_to_user(process.own_space(), out, written).map_err(|_| status::FAULT)?;
    Ok(count)
}

/// `DEVICE_QUEUE_CONFIG`.
fn config(
    process: &Process,
    unit: &SpinLock<Unit>,
    owner: &Arc<Exit>,
    [offset, out, length]: [u64; 3],
) -> Result<usize, Errno> {
    let mut bytes = [0; CONFIG_MOST];
    let asked = usize::try_from(length)
        .ok()
        .and_then(|length| bytes.get_mut(..length))
        .ok_or(status::INVALID_ARGS)?;
    let device = {
        let mut unit = unit.lock();
        let running = unit.of(owner)?.running.as_mut().ok_or(status::BAD_STATE)?;
        let end = offset.checked_add(length).ok_or(status::INVALID_ARGS)?;
        if end > u64::from(running.config.len) {
            return Err(status::INVALID_ARGS);
        }
        let generation = |running: &Running| running.common.read8(CONFIG_GENERATION);
        let mut settled = asked.is_empty();
        for _ in 0..CONFIG_TRIES {
            if settled {
                break;
            }
            let before = generation(running);
            for (at, byte) in (offset..).zip(asked.iter_mut()) {
                *byte = running.config.registers.read8(at);
            }
            settled = generation(running) == before;
        }
        if !settled {
            return Err(status::SHOULD_WAIT);
        }
        running.common.read8(DEVICE_STATUS)
    };
    uaccess::copy_to_user(process.own_space(), out, asked).map_err(|_| status::FAULT)?;
    Ok(usize::from(device))
}

/// Take back `node`'s device from a driver that died, for a quiesce and for
/// the next driver: reset, with nothing lent to it.
///
/// # Errors
///
/// `BAD_STATE` while its driver lives, or for a device that will not reset.
pub(crate) fn quiesce(node: &DeviceNode) -> Result<(), Errno> {
    let Some(unit) = unit_of(node) else {
        return Ok(());
    };
    let state = {
        let unit = unit.lock();
        if unit
            .owner
            .as_ref()
            .is_some_and(|owner| !owner.is_terminated())
        {
            return Err(status::BAD_STATE);
        }
        unit.state
    };
    match state {
        State::Off => Ok(()),
        _ => stop(node, unit),
    }
}

/// Turn the device off: reset it, see that it has, and only then let go of
/// everything it was lent. One that does not reset has its bus mastering
/// taken away, and what it was lent stays in its unit for good.
fn stop(node: &DeviceNode, unit: &SpinLock<Unit>) -> Result<(), Errno> {
    let mut running = {
        let mut unit = unit.lock();
        if unit.state != State::On {
            return Err(status::BAD_STATE);
        }
        let running = unit.running.take().ok_or(status::BAD_STATE)?;
        unit.state = State::Changing;
        running
    };
    // With no lock held: it may take [`RESET_NANOS`].
    let halted = halt(node, &mut running);
    let (rings, holds) = {
        let mut unit = unit.lock();
        unit.owner = None;
        if !halted {
            unit.state = State::Dead;
            return Err(status::BAD_STATE);
        }
        unit.slots.release();
        unit.state = State::Off;
        let holds = core::mem::replace(&mut unit.holds, [const { None }; PINS]);
        (unit.rings(), holds)
    };
    // With no lock held: the last of a memory object may go with them.
    drop(rings);
    drop(holds);
    Ok(())
}

/// Reset the device and take its bus mastering away; whether both are seen
/// done, after which it reaches nothing.
fn halt(node: &DeviceNode, running: &mut Running) -> bool {
    let stopped = reset(&mut running.common);
    node.disable_dma().is_ok() && stopped
}

/// Reset the device and see it done, within [`RESET_NANOS`].
fn reset(common: &mut Block) -> bool {
    common.write8(DEVICE_STATUS, 0);
    let deadline = timer::now_nanos().saturating_add(RESET_NANOS);
    loop {
        if common.read8(DEVICE_STATUS) == 0 {
            return true;
        }
        if timer::now_nanos() > deadline {
            return false;
        }
        core::hint::spin_loop();
    }
}
