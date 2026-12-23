//! btrfsd, the filesystem server (`docs/MICROKERNEL.md` §6.3,
//! `docs/microkernel/BTRFSD.md`): `ferrix-btrfs` and `ferrix-btrfs-vfs`, byte for
//! byte, in a process of their own, over the block ring in user space. The partition
//! manager starts it with a job of its own, measured.
//!
//! One instance serves one partition's disks to one client: BD.4's choice, so a
//! client cannot starve another's and no state of the crates is shared across
//! partitions. One thread: a request is answered before the next is read, and every
//! wait inside one has a bound.

#![no_std]
#![no_main]

extern crate alloc;

mod cache;
mod disks;
mod heap;
mod pass;

use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;

use ferrix_blkclient::{Mapped, Shared, held_mapping};
use ferrix_btrfs_vfs::Btrfs;
use ferrix_btrfs_vfs::rw::RwBtrfs;
use ferrix_fsproto::server::{Slot, Volume};
use ferrix_fsproto::wire::{ANSWER_BYTES, Answer, Op, REQUEST_MAX, Request, SLOT_BYTES};
use ferrix_linux_abi::errno::Errno;
use ferrix_native_abi::handle::Handle;
use ferrix_native_abi::signals::Signals;
use ferrix_rt::native::channel::{self, Channel, ReadError};
use ferrix_rt::native::error::Error;
use ferrix_rt::native::handle::{Deadline, Object as _, OwnedHandle};
use ferrix_rt::native::job::Job;
use ferrix_rt::native::port::{self, Port};
use ferrix_rt::native::space::Space;
use ferrix_rt::native::vmo::Vmo;
use ferrix_rt::{Bootstrap, Kernel};
use ferrix_sync::SpinParker;
use ferrix_vfs::{Clock, Timespec};

use crate::disks::{Mounted, Target, disks, install, now};

ferrix_rt::entry!(main);

/// The start's message: the handles after the debug log.
const START_HANDLES: usize = 5;
/// Port keys.
const KEY_CORES: u64 = 1;
const KEY_CONTROL: u64 = 2;
/// A driver's end closed.
const KEY_ENDS: u64 = 3;
const KEY_VOLUME: u64 = 0x1000;
/// The most volumes one client holds open.
const MOST_VOLUMES: usize = 32;
/// How often the loop looks at drivers on their way, whose channels are not on its
/// port. With none on its way it sleeps until something is said.
const LOOK_NANOS: u64 = 100_000_000;
/// The most requests one channel is served a turn, the control channel's and every
/// volume's alike; then it is armed again, and its packet queues behind whatever
/// other channel's is waiting (`docs/microkernel/BTRFSD-GRANTS.md` G.10 (a), which
/// allows eight). One: a client has one request out at a time, so a second read
/// found nothing and was a system call for each request; and a channel that does
/// hold more fires as it is armed, which costs what that read did.
const TURN_REQUESTS: usize = 1;

/// A channel's slot: bytes either side can write at any moment, copied.
struct SharedSlot {
    _mapped: Mapped<Kernel>,
    shared: Shared,
}

impl Slot for SharedSlot {
    fn read(&self, offset: usize, out: &mut [u8]) -> bool {
        self.shared.copy_out(offset, out)
    }

    fn write(&mut self, offset: usize, bytes: &[u8]) -> bool {
        self.shared.copy_in(offset, bytes)
    }
}

/// The slot from a client's VMO, of exactly the size the protocol says.
fn slot_of(vmo: Vmo<Kernel>) -> Result<SharedSlot, Errno> {
    if vmo.size().map_err(|_| Errno::EINVAL)? != SLOT_BYTES as u64 {
        return Err(Errno::EINVAL);
    }
    let (mapped, shared) = held_mapping(vmo).ok_or(Errno::EINVAL)?;
    Ok(SharedSlot {
        _mapped: mapped,
        shared,
    })
}

struct Open {
    disk: usize,
    /// The partition's number, or `None` for the whole disk.
    partition: Option<u32>,
    channel: Channel<Kernel>,
    volume: Volume,
    slot: SharedSlot,
}

struct Client {
    control: Channel<Kernel>,
    slot: Option<SharedSlot>,
    open: Vec<Option<Open>>,
    port: Port<Kernel>,
    /// A scratch of the slot's size, so that a block op reads it once.
    scratch: Vec<u8>,
    clock: Arc<WallClock>,
}

/// What a writable mount's times come from: the wall clock the client gave at
/// HELLO, and the monotonic clock since.
#[derive(Debug)]
struct WallClock {
    at_hello_sec: i64,
    at_hello_nsec: i64,
    mono_at_hello: u64,
}

impl Clock for WallClock {
    fn now(&self) -> Timespec {
        let passed = now().saturating_sub(self.mono_at_hello);
        let nanos = self
            .at_hello_nsec
            .saturating_add((passed % 1_000_000_000) as i64);
        Timespec {
            tv_sec: self
                .at_hello_sec
                .saturating_add((passed / 1_000_000_000) as i64)
                .saturating_add(nanos / 1_000_000_000),
            tv_nsec: nanos % 1_000_000_000,
        }
    }
}

/// A file's most bytes on a writable mount, as the kernel's store says.
const MAX_FILE_SIZE: u64 = 1 << 46;

fn say_btrfs(why: core::fmt::Arguments<'_>) {
    ferrix_rt::notice!("btrfs    {why}");
}

/// The volume `target` names, mounted once whoever asks again, and as asked: one
/// volume is never two in one process, a writer and a reader. A disk's mounts are
/// keyed by which of its volumes: the whole disk's, or a partition's. Partitions
/// never share a sector (`ferrix-partition` refuses a table where two do), but
/// the whole disk shares every partition's: a mount of the one while the other is
/// mounted is refused, `EBUSY`.
fn volume_on(
    target: Target,
    dev_no: u64,
    writable: bool,
    clock: &Arc<WallClock>,
) -> Result<Arc<dyn ferrix_vfs::FileSystem>, Errno> {
    let index = target.index;
    let which = target.partition.map(|partition| partition.number);
    let entry = disks().entries.get(index).ok_or(Errno::ENXIO)?;
    if let Some(mounted) = entry
        .mounts
        .iter()
        .find(|mounted| mounted.partition == which)
    {
        if mounted.writable != writable {
            return Err(Errno::EBUSY);
        }
        return Ok(Arc::clone(&mounted.filesystem));
    }
    if entry
        .mounts
        .iter()
        .any(|mounted| mounted.partition.is_none() || which.is_none())
    {
        return Err(Errno::EBUSY);
    }
    let device = disks::Volume {
        index,
        sector: u64::from(entry.sector_size),
        partition: target.partition,
    };
    let (mounted, writer): (Arc<dyn ferrix_vfs::FileSystem>, _) = if writable {
        let writer = RwBtrfs::mount(
            device,
            dev_no,
            Arc::new(cache::CacheStorage::new(MAX_FILE_SIZE)),
            Arc::clone(clock) as Arc<dyn Clock>,
            &SpinParker,
            say_btrfs,
        )?;
        (
            Arc::clone(&writer) as Arc<dyn ferrix_vfs::FileSystem>,
            Some(writer),
        )
    } else {
        (
            Btrfs::mount(device, dev_no, Arc::new(pass::PassStorage))?
                as Arc<dyn ferrix_vfs::FileSystem>,
            None,
        )
    };
    if let Some(entry) = disks().entries.get_mut(index) {
        entry.mounts.push(Mounted {
            partition: which,
            filesystem: Arc::clone(&mounted),
            writable,
            writer,
        });
    }
    Ok(mounted)
}

impl Client {
    /// A request on the control channel: its answer, and a handle to go with it.
    fn control_request(
        &mut self,
        bytes: &[u8],
        handles: &[Handle],
    ) -> (Answer, Option<OwnedHandle<Kernel>>) {
        let owned: Vec<OwnedHandle<Kernel>> = handles
            .iter()
            .map(|&handle| OwnedHandle::from_raw(Kernel, handle))
            .collect();
        let Ok(request) = Request::decode(bytes) else {
            return (Answer::refused(Errno::EINVAL), None);
        };
        if request.op == Op::Hello {
            return match self.hello(&request, owned) {
                Ok(events) => (Answer::OK, Some(events)),
                Err(errno) => (Answer::refused(errno), None),
            };
        }
        match self.answer_control(&request, owned) {
            Ok(done) => (done, None),
            Err(errno) => {
                ferrix_rt::notice!("btrfsd   {:?} refused: errno {}", request.op, errno.0);
                (Answer::refused(errno), None)
            }
        }
    }

    /// The first request: its slot, the wall clock, and the far end of the events
    /// channel in the answer.
    fn hello(
        &mut self,
        request: &Request<'_>,
        mut handles: Vec<OwnedHandle<Kernel>>,
    ) -> Result<OwnedHandle<Kernel>, Errno> {
        if self.slot.is_some() || handles.len() != 1 {
            return Err(Errno::EINVAL);
        }
        let vmo = handles.pop().ok_or(Errno::EINVAL)?;
        self.slot = Some(slot_of(Vmo::from_owned(vmo))?);
        self.clock = Arc::new(WallClock {
            at_hello_sec: request.a as i64,
            at_hello_nsec: (request.b % 1_000_000_000) as i64,
            mono_at_hello: now(),
        });
        let (near, far) = channel::create(Kernel).map_err(|_| Errno::ENOMEM)?;
        disks().events = Some(near);
        disks().tell();
        Ok(far.into_owned())
    }

    fn answer_control(
        &mut self,
        request: &Request<'_>,
        mut handles: Vec<OwnedHandle<Kernel>>,
    ) -> Result<Answer, Errno> {
        let target = disks().named(request.name).ok_or(Errno::ENXIO)?;
        let index = target.index;
        let size = u64::from(disks().entries.get(index).ok_or(Errno::ENXIO)?.sector_size);
        // The disk, or the partition the name is: its sectors, bounded.
        let volume = disks::Volume {
            index,
            sector: size,
            partition: target.partition,
        };
        match request.op {
            Op::Open => {
                if handles.len() != 2 {
                    return Err(Errno::EINVAL);
                }
                let free = self
                    .open
                    .iter()
                    .position(Option::is_none)
                    .or_else(|| (self.open.len() < MOST_VOLUMES).then_some(self.open.len()))
                    .ok_or(Errno::EMFILE)?;
                let near: Channel<Kernel> =
                    Channel::from_owned(handles.pop().ok_or(Errno::EINVAL)?);
                let vmo = handles.pop().ok_or(Errno::EINVAL)?;
                let slot = slot_of(Vmo::from_owned(vmo))?;
                let served =
                    Volume::new(volume_on(target, request.b, request.a == 1, &self.clock)?);
                let answer = served.root_answer();
                if free == self.open.len() {
                    self.open.push(None);
                }
                if near
                    .wait_async(
                        &self.port,
                        Signals::READABLE | Signals::PEER_CLOSED,
                        KEY_VOLUME + free as u64,
                    )
                    .is_err()
                {
                    return Err(Errno::ENOMEM);
                }
                if let Some(place) = self.open.get_mut(free) {
                    *place = Some(Open {
                        disk: index,
                        partition: target.partition.map(|partition| partition.number),
                        channel: near,
                        volume: served,
                        slot,
                    });
                }
                Ok(answer)
            }
            Op::Label => {
                // The superblock's, as `fs::btrfs::label` reads it, on the disk or
                // in the partition.
                let mut block = [0_u8; 4096];
                let Some(name) = disks::label(disks(), &volume, &mut block)? else {
                    return Ok(Answer::value(0));
                };
                let slot = self.slot.as_mut().ok_or(Errno::EINVAL)?;
                if !slot.write(0, name) {
                    return Err(Errno::EIO);
                }
                Ok(Answer::value(name.len() as u64))
            }
            Op::BlockRead | Op::BlockWrite => {
                let bytes = request
                    .b
                    .checked_mul(size)
                    .and_then(|bytes| usize::try_from(bytes).ok())
                    .filter(|&bytes| bytes <= SLOT_BYTES)
                    .ok_or(Errno::EINVAL)?;
                let room = self.scratch.get_mut(..bytes).ok_or(Errno::EINVAL)?;
                let slot = self.slot.as_mut().ok_or(Errno::EINVAL)?;
                if request.op == Op::BlockRead {
                    volume.read(request.a, room)?;
                    if !slot.write(0, room) {
                        return Err(Errno::EIO);
                    }
                } else {
                    if !slot.read(0, room) {
                        return Err(Errno::EIO);
                    }
                    volume.write(request.a, room)?;
                }
                Ok(Answer::OK)
            }
            Op::BlockFlush => {
                disks().flush(index)?;
                Ok(Answer::OK)
            }
            _ => Err(Errno::EINVAL),
        }
    }

    /// Up to [`TURN_REQUESTS`] of the requests the control channel holds. False when
    /// its other side has gone.
    fn serve_control(&mut self) -> bool {
        let mut bytes = [0_u8; REQUEST_MAX];
        let mut handles = [Handle::INVALID; 2];
        for _ in 0..TURN_REQUESTS {
            let got = match self.control.read(&mut bytes, &mut handles) {
                Ok(got) => got,
                Err(ReadError::Failed(Error::ShouldWait)) => return true,
                Err(_) => return false,
            };
            let given = handles.get(..got.handles).unwrap_or(&[]);
            let (answer, handle) =
                self.control_request(bytes.get(..got.bytes).unwrap_or(&[]), given);
            let reply: [u8; ANSWER_BYTES] = answer.encode();
            let sent = match handle {
                Some(handle) => self.control.write_with(&reply, [handle]).is_ok(),
                None => self.control.write(&reply).is_ok(),
            };
            if !sent {
                return false;
            }
        }
        true
    }

    /// Up to [`TURN_REQUESTS`] of the requests volume `index`'s channel holds; it goes
    /// when its peer does.
    fn serve_volume(&mut self, index: usize) {
        let mut bytes = [0_u8; REQUEST_MAX];
        let mut handles = [Handle::INVALID; 1];
        let Some(place) = self.open.get_mut(index) else {
            return;
        };
        let Some(open) = place.as_mut() else {
            return;
        };
        let mut served = 0;
        let keep = loop {
            if served == TURN_REQUESTS {
                break true;
            }
            served += 1;
            let got = match open.channel.read(&mut bytes, &mut handles) {
                Ok(got) => got,
                Err(ReadError::Failed(Error::ShouldWait)) => break true,
                Err(_) => break false,
            };
            for handle in handles.iter().take(got.handles) {
                // No op here carries one: closed, not kept.
                drop(OwnedHandle::from_raw(Kernel, *handle));
            }
            // Asked before it is answered, so that the client's next open of the disk
            // finds the mount gone.
            if Request::decode(bytes.get(..got.bytes).unwrap_or(&[]))
                .is_ok_and(|request| request.op == Op::Close)
            {
                let _ = open.channel.write(&Answer::OK.encode());
                break false;
            }
            let answer = open
                .volume
                .serve(bytes.get(..got.bytes).unwrap_or(&[]), &mut open.slot);
            if open.channel.write(&answer.encode()).is_err() {
                break false;
            }
        };
        let armed = keep
            && open
                .channel
                .wait_async(
                    &self.port,
                    Signals::READABLE | Signals::PEER_CLOSED,
                    KEY_VOLUME + index as u64,
                )
                .is_ok();
        if !armed {
            let (disk, partition) = (open.disk, open.partition);
            *place = None;
            // The last channel of a volume: it goes with it, committed by the
            // client's unmount, so nothing of it outlives the mount.
            let others = self
                .open
                .iter()
                .flatten()
                .any(|other| other.disk == disk && other.partition == partition);
            if !others && let Some(entry) = disks().entries.get_mut(disk) {
                entry
                    .mounts
                    .retain(|mounted| mounted.partition != partition);
            }
        }
    }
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
    // Eight bytes of name, then the promise its job draws on, zero for none.
    let mut bytes = [0_u8; 16];
    let mut handles = [Handle::INVALID; START_HANDLES];
    let Ok(got) = start.read(&mut bytes, &mut handles) else {
        return 3;
    };
    if got.handles != START_HANDLES {
        return 4;
    }
    ferrix_rt::log::use_debug_log(handles[0]);
    let [.., a, b, c, d, e, f, g, h] = bytes;
    cache::keep_to(u64::from_ne_bytes([a, b, c, d, e, f, g, h]));
    let cores: Channel<Kernel> = Channel::from_owned(OwnedHandle::from_raw(Kernel, handles[1]));
    let control: Channel<Kernel> = Channel::from_owned(OwnedHandle::from_raw(Kernel, handles[2]));
    let space = Space::from_owned(OwnedHandle::from_raw(Kernel, handles[3]));
    let Ok(port) = port::create(Kernel) else {
        return 5;
    };
    install(
        cores,
        space,
        Job::from_owned(OwnedHandle::from_raw(Kernel, handles[4])),
    );
    let mut client = Client {
        control,
        slot: None,
        open: Vec::new(),
        port,
        scratch: vec![0; SLOT_BYTES],
        clock: Arc::new(WallClock {
            at_hello_sec: 0,
            at_hello_nsec: 0,
            mono_at_hello: now(),
        }),
    };
    ferrix_rt::notice!("btrfsd   up: serving one partition's disks");
    let wake = Signals::READABLE | Signals::PEER_CLOSED;
    if disks()
        .cores
        .wait_async(&client.port, wake, KEY_CORES)
        .is_err()
        || client
            .control
            .wait_async(&client.port, wake, KEY_CONTROL)
            .is_err()
    {
        return 6;
    }
    loop {
        let all_watched = disks().watch_ends(&client.port, KEY_ENDS);
        let deadline = if all_watched && disks().pending.is_empty() {
            Deadline::Never
        } else {
            Deadline::At(now().saturating_add(LOOK_NANOS))
        };
        match client.port.wait(deadline) {
            Ok(packet) if packet.key == KEY_CORES => {
                let wait = disks().cores.wait_one(Signals::READABLE, Deadline::At(0));
                if wait.is_ok_and(|signals| signals.intersects(Signals::READABLE)) {
                    disks().serve_core();
                }
                if disks()
                    .cores
                    .wait_async(&client.port, wake, KEY_CORES)
                    .is_err()
                {
                    return 7;
                }
            }
            Ok(packet) if packet.key == KEY_CONTROL => {
                if !client.serve_control() {
                    // Its client is gone: nothing here is anyone's now.
                    ferrix_rt::notice!("btrfsd   its client ended");
                    return 0;
                }
                if client
                    .control
                    .wait_async(&client.port, wake, KEY_CONTROL)
                    .is_err()
                {
                    return 8;
                }
            }
            Ok(packet) if packet.key >= KEY_VOLUME => {
                client.serve_volume((packet.key - KEY_VOLUME) as usize);
            }
            // A driver's end, or the timer for what the port does not hear of.
            Ok(_) | Err(_) => disks().notice_ends(),
        }
        disks().serve_pending();
        cache::look();
    }
}
