//! The disks this server has: each driver's ring, taken from `devmgr`'s `CORE_OPEN`
//! (`docs/microkernel/BTRFSD.md` §2), and the volume's device over them.
//!
//! One thread, and a disk's requests wait for it in turn. A driver that dies parks
//! its disk: its requests wait for the next driver, up to [`PARK_PATIENCE_NANOS`],
//! and then answer `EIO`, the kernel core's rule. A mount keeps a disk's index, so
//! it goes on over the next driver.
//!
//! A disk's GUID partitions are read once, when it first comes up and before the
//! client is told of it, with `ferrix-partition`'s functions, the ones `linuxd`'s
//! devfs publishes `vda1`, `vda2` with: so a name the client sends for a partition
//! means the same sectors here as there, and the client, told only after, cannot
//! have written the table in between. A partition is not a disk of its own here:
//! it is a run of its disk's sectors ([`Volume`]), not told to the client, which
//! publishes it itself.
//!
//! **A disk that carries a service volume is withheld** (`docs/microkernel/BTRFSD-GRANTS.md`
//! G.1, G.2): one whose whole disk or any partition is a btrfs volume labelled with a
//! service prefix ([`SERVICE_PREFIXES`]). It is decided once, at the disk's first HELLO,
//! after its table is read and before the client is told of it, and holds for the boot:
//! the client is never told of the disk, and no name of it or its partitions names
//! anything ([`Disks::named`]). A superblock or table that will not read withholds the
//! disk too, said on the debug log; one that reads, with no btrfs on it or another
//! label, does not.

use alloc::vec;
use alloc::vec::Vec;
use core::cell::UnsafeCell;

use ferrix_blkclient::{Disk, Failure, accept};
use ferrix_blkring::control::CONTROL_RIGHTS;
use ferrix_btrfs::BtrfsError;
use ferrix_btrfs::volume::{Device as BtrfsDevice, ReadKind};
use ferrix_btrfs_write::Error as WriteError;
use ferrix_devmgr_proto::{CORE_BYTES, CoreOpen, CoreOpened, CorePublished};
use ferrix_fsproto::wire::DiskUp;
use ferrix_linux_abi::errno::Errno;
use ferrix_native_abi::handle::Handle;
use ferrix_native_abi::nr;
use ferrix_native_abi::rights::Requested;
use ferrix_native_abi::signals::Signals;
use ferrix_partition::{Error as TableError, Published, published, published_number};
use ferrix_rt::Kernel;
use ferrix_rt::native::channel::{self, Channel};
use ferrix_rt::native::handle::{Deadline, Object as _, OwnedHandle};
use ferrix_rt::native::job::{Job, Resource};
use ferrix_rt::native::port::Port;
use ferrix_rt::native::space::Space;

/// How long a driver has between its `CORE_OPEN` and its HELLO.
pub(crate) const HELLO_PATIENCE_NANOS: u64 = 10_000_000_000;
/// How long one request waits on a silent driver.
const REQUEST_PATIENCE_NANOS: u64 = 30_000_000_000;
/// How long a parked disk's requests wait for the next driver.
const PARK_PATIENCE_NANOS: u64 = 30_000_000_000;
/// The most disks and the most drivers on their way.
const MOST_DISKS: usize = 16;
/// How long one look at the cores' channel waits, while a disk is parked.
const PARKED_LOOK_NANOS: u64 = 10_000_000;

/// The labels of a service volume begin with one of these: an app's volume, a secrets
/// volume (`docs/microkernel/BTRFSD-GRANTS.md` G.1; the customer, 2026-12-12).
pub(crate) const SERVICE_PREFIXES: [&[u8]; 2] = [b"ferrix-svc-", b"ferrix-secrets"];
/// Where btrfs keeps a volume's primary superblock, and what of it is read.
const SUPERBLOCK: u64 = 0x1_0000;
const SUPERBLOCK_BYTES: usize = 4096;
const MAGIC: core::ops::Range<usize> = 0x40..0x48;
const LABEL: core::ops::Range<usize> = 0x12b..0x22b;

/// The nanoseconds since boot.
pub(crate) fn now() -> u64 {
    ferrix_rt::monotonic_nanos().unwrap_or(0)
}

/// A driver that was given its channel and has not said HELLO.
pub(crate) struct Pending {
    pub(crate) channel: Channel<Kernel>,
    location: u32,
    until: u64,
}

/// A disk, its driver alive or parked.
pub(crate) struct Entry {
    pub(crate) name: [u8; 8],
    location: u32,
    pub(crate) disk: Option<Disk<Kernel>>,
    /// Whether the main loop's port hears of this driver's end.
    watched: bool,
    parked_at: u64,
    pub(crate) sectors: u64,
    pub(crate) sector_size: u32,
    /// Its GUID partitions, as `linuxd` publishes them; read once, at its first HELLO.
    pub(crate) partitions: Vec<Published>,
    /// Its volumes mounted: the whole disk's, or its partitions'.
    pub(crate) mounts: Vec<Mounted>,
    /// Kept from the client for the boot: it carries a service volume, or what would
    /// say whether it does did not read (G.1).
    /// None while a first read is waiting for its driver. A reentrant HELLO
    /// can call tell during that wait, before we know which disks to publish.
    withheld: Option<bool>,
}

/// A volume mounted on a disk, for as long as a channel has it open.
pub(crate) struct Mounted {
    /// Which: a partition's number, or `None` for the whole disk.
    pub(crate) partition: Option<u32>,
    pub(crate) filesystem: alloc::sync::Arc<dyn ferrix_vfs::FileSystem>,
    pub(crate) writable: bool,
    /// The same volume as its writer, whose clean tree nodes the cache's pass
    /// gives back (`crate::cache`); `None` for a reader.
    pub(crate) writer: Option<alloc::sync::Arc<ferrix_btrfs_vfs::rw::RwBtrfs<Volume>>>,
}

/// What a request's name names: a disk, or one of its partitions.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Target {
    /// The disk's entry.
    pub(crate) index: usize,
    /// The partition, or `None` for the whole disk.
    pub(crate) partition: Option<Published>,
}

/// Everything of the block side.
pub(crate) struct Disks {
    pub(crate) cores: Channel<Kernel>,
    pub(crate) entries: Vec<Entry>,
    pub(crate) pending: Vec<Pending>,
    pub(crate) events: Option<Channel<Kernel>>,
    /// Told about disks that came up before the client said HELLO.
    told: usize,
    space: Space<Kernel>,
    job: Job<Kernel>,
}

struct One(UnsafeCell<Option<Disks>>);

// SAFETY: btrfsd runs one thread.
unsafe impl Sync for One {}

static DISKS: One = One(UnsafeCell::new(None));

/// Set the disks up, once, before anything reads them.
pub(crate) fn install(cores: Channel<Kernel>, space: Space<Kernel>, job: Job<Kernel>) {
    // SAFETY: one thread, before any other use.
    unsafe {
        *DISKS.0.get() = Some(Disks {
            cores,
            entries: Vec::new(),
            pending: Vec::new(),
            events: None,
            told: 0,
            space,
            job,
        });
    }
}

/// The one set of disks.
pub(crate) fn disks() -> &'static mut Disks {
    #[expect(
        clippy::expect_used,
        reason = "AUDIT: install runs first thing in main"
    )]
    // SAFETY: one thread, and no caller holds this across a call that takes it
    // again: `Device` below goes through here only inside its own calls, and the
    // main loop's reference ends before it serves a request.
    unsafe {
        (*DISKS.0.get()).as_mut().expect("installed")
    }
}

fn unmap(at: usize, bytes: usize) {
    if let Err(why) = disks().space.unmap(at, bytes) {
        ferrix_rt::notice!("btrfsd   a dead driver's ring would not unmap: {why:?}");
    }
}

impl Disks {
    /// One message from `devmgr`, if there is one.
    pub(crate) fn serve_core(&mut self) {
        let mut bytes = [0_u8; CORE_BYTES];
        let mut handles = [Handle::INVALID; 1];
        let Ok(got) = self.cores.read(&mut bytes, &mut handles) else {
            return;
        };
        let answer = self.open(
            bytes.get(..got.bytes).unwrap_or(&[]),
            handles[0],
            got.handles,
        );
        let reply = CoreOpened {
            status: answer.as_ref().err().map_or(0, |errno| u32::from(errno.0)),
        }
        .encode();
        if let Err(why) = answer.as_ref() {
            ferrix_rt::notice!("btrfsd   CORE_OPEN refused: errno {}", why.0);
        }
        let sent = match answer {
            Ok(end) => self.cores.write_with(&reply, [end]).is_ok(),
            Err(_) => self.cores.write(&reply).is_ok(),
        };
        if !sent {
            ferrix_rt::notice!("btrfsd   devmgr's channel would not take an answer");
        }
    }

    /// `CORE_OPEN`, checked: the device says where it is, the call is the block
    /// ring's and no other, and a live driver has it already is refused (CO.1, CO.2).
    fn open(
        &mut self,
        bytes: &[u8],
        device: Handle,
        count: usize,
    ) -> Result<OwnedHandle<Kernel>, Errno> {
        // No device handle comes with it: this server drives nothing, and the word
        // is compared with what its driver's HELLO says (CO.1, CO.2).
        if count != 0 {
            drop(OwnedHandle::from_raw(Kernel, device));
            return Err(Errno::EINVAL);
        }
        let open = CoreOpen::decode(bytes).ok_or(Errno::EINVAL)?;
        if open.call as usize != nr::BLOCK_RING_CREATE {
            return Err(Errno::ENOSYS);
        }
        let live = self.entries.iter().any(|entry| {
            entry.location == open.location
                && entry.disk.as_ref().is_some_and(|disk| !disk.is_gone())
        });
        if live
            || self
                .pending
                .iter()
                .any(|pending| pending.location == open.location)
        {
            return Err(Errno::EBUSY);
        }
        if self.pending.len() >= MOST_DISKS {
            return Err(Errno::ENOSPC);
        }
        let (near, far) = channel::create(Kernel).map_err(|_| Errno::ENOMEM)?;
        let far = far
            .into_owned()
            .replace(Requested::Exactly(CONTROL_RIGHTS))
            .map_err(|_| Errno::ENOMEM)?;
        self.pending.push(Pending {
            channel: near,
            location: open.location,
            until: now().saturating_add(HELLO_PATIENCE_NANOS),
        });
        Ok(far)
    }

    /// Whatever drivers said HELLO, or ran out of time.
    pub(crate) fn serve_pending(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let at = now();
        let mut index = 0;
        while index < self.pending.len() {
            let Some(pending) = self.pending.get(index) else {
                break;
            };
            let signals = pending
                .channel
                .wait_one(Signals::READABLE | Signals::PEER_CLOSED, Deadline::At(0))
                .unwrap_or(Signals::NONE);
            if signals.intersects(Signals::READABLE | Signals::PEER_CLOSED) {
                let pending = self.pending.remove(index);
                self.take_up(pending);
                continue;
            }
            if at > pending.until {
                let late = self.pending.remove(index);
                ferrix_rt::notice!("btrfsd   {:#x}: no HELLO in time", late.location);
                continue;
            }
            index += 1;
        }
    }

    fn take_up(&mut self, pending: Pending) {
        let location = pending.location;
        let disk = match accept(
            Kernel,
            pending.channel,
            Deadline::At(0),
            REQUEST_PATIENCE_NANOS,
            now,
            unmap,
        ) {
            Ok(disk) => disk,
            Err(refused) => {
                ferrix_rt::notice!("btrfsd   {location:#x}: refused: {:?}", refused.0);
                return;
            }
        };
        if disk.location() != location {
            ferrix_rt::notice!("btrfsd   {location:#x}: its HELLO names another place");
            return;
        }
        let mut name = [0_u8; 8];
        for (slot, byte) in name.iter_mut().zip(disk.name()) {
            *slot = *byte;
        }
        let up = DiskUp {
            name,
            sectors: disk.capacity(),
            sector_size: disk.block_size(),
            flags: disk.flags(),
            location,
            max_sectors: disk.max_sectors(),
        };
        if let Some(entry) = self
            .entries
            .iter_mut()
            .find(|entry| entry.location == location)
        {
            entry.disk = Some(disk);
            entry.watched = false;
            ferrix_rt::notice!("btrfsd   {} is back", shown(&name));
        } else {
            if self.entries.len() >= MOST_DISKS {
                ferrix_rt::notice!("btrfsd   {location:#x}: too many disks");
                return;
            }
            self.entries.push(Entry {
                name,
                location,
                sectors: up.sectors,
                sector_size: up.sector_size,
                disk: Some(disk),
                watched: false,
                parked_at: 0,
                partitions: Vec::new(),
                mounts: Vec::new(),
                withheld: None,
            });
            // What a driver's sparse VMO cost this server: nothing (H.1).
            let holds = self
                .job
                .quota(Resource::Memory)
                .map_or(0, |quota| quota.used / 1024);
            ferrix_rt::notice!(
                "btrfsd   {} is up; this server holds {holds} KiB",
                shown(&name)
            );
            // Before the client is told of the disk, so that it cannot have written
            // the table this reads, nor a label the withholding reads.
            let index = self.entries.len().saturating_sub(1);
            let table_read = self.read_partitions(index);
            let withheld = self.withholds(index, table_read);
            if let Some(entry) = self.entries.get_mut(index) {
                entry.withheld = Some(withheld);
            }
        }
        // Told first: `linuxd` has every disk by the time `devmgr` reports.
        self.tell();
        let published = CorePublished { location }.encode();
        if self.cores.write(&published).is_err() {
            ferrix_rt::notice!("btrfsd   devmgr's channel would not take PUBLISHED");
        }
    }

    /// The disks the client has not been told of, if it is there to be told.
    pub(crate) fn tell(&mut self) {
        let Some(events) = self.events.as_ref() else {
            return;
        };
        while let Some(entry) = self.entries.get(self.told) {
            let Some(withheld) = entry.withheld else {
                return;
            };
            if withheld {
                self.told += 1;
                continue;
            }
            let up = DiskUp {
                name: entry.name,
                sectors: entry.sectors,
                sector_size: entry.sector_size,
                flags: entry.disk.as_ref().map_or(0, Disk::flags),
                location: entry.location,
                max_sectors: entry.disk.as_ref().map_or(1, Disk::max_sectors),
            };
            if events.write(&up.encode()).is_err() {
                return;
            }
            self.told += 1;
        }
    }

    /// The partitions of the disk at `index`, read off it: none for a disk with no
    /// table, or one `ferrix-partition` refuses, as `linuxd` sees it. False when the
    /// table would not read, or its bytes could not be had: whether a partition is
    /// there is then not known.
    fn read_partitions(&mut self, index: usize) -> bool {
        let Some(entry) = self.entries.get(index) else {
            return false;
        };
        let (name, sectors, size) = (entry.name, entry.sectors, entry.sector_size);
        let (found, read) =
            match published(sectors, size, |sector, out| self.read(index, sector, out)) {
                Ok(found) => (found, true),
                Err(TableError::Unreadable | TableError::NoMemory) => (Vec::new(), false),
                Err(_) => (Vec::new(), true),
            };
        if !found.is_empty() {
            ferrix_rt::notice!("btrfsd   {} has {} partitions", shown(&name), found.len());
        }
        if let Some(entry) = self.entries.get_mut(index) {
            entry.partitions = found;
        }
        read
    }

    /// Whether the disk at `index` is withheld (G.1): its whole disk or a partition
    /// a service volume, or a table or superblock that would not read. Said, with
    /// why, when it is.
    fn withholds(&mut self, index: usize, table_read: bool) -> bool {
        let Some(entry) = self.entries.get(index) else {
            return true;
        };
        let (name, size) = (entry.name, u64::from(entry.sector_size));
        let mut volumes = Vec::new();
        if volumes.try_reserve(entry.partitions.len() + 1).is_err() {
            ferrix_rt::notice!(
                "btrfsd   {} withheld: no memory to read its volumes (fail closed)",
                shown(&name)
            );
            return true;
        }
        volumes.push((None, entry.sectors));
        volumes.extend(
            entry
                .partitions
                .iter()
                .map(|partition| (Some(*partition), partition.sectors)),
        );
        if !table_read {
            ferrix_rt::notice!(
                "btrfsd   {} withheld: its partition table would not read (fail closed)",
                shown(&name)
            );
            return true;
        }
        let mut block = [0_u8; SUPERBLOCK_BYTES];
        for (partition, sectors) in volumes {
            let volume = Volume {
                index,
                sector: size,
                partition,
            };
            let which = Which(partition.map(|partition| partition.number));
            // A volume too small to hold a superblock holds no btrfs: nothing to read.
            if sectors.saturating_mul(size) < SUPERBLOCK + SUPERBLOCK_BYTES as u64 {
                continue;
            }
            match label(self, &volume, &mut block) {
                Ok(Some(label)) if is_service_label(label) => {
                    ferrix_rt::notice!(
                        "btrfsd   {} withheld: {which} is a service volume",
                        shown(&name)
                    );
                    return true;
                }
                Ok(_) => {}
                Err(errno) => {
                    ferrix_rt::notice!(
                        "btrfsd   {} withheld: the superblock of {which} would not read: errno {} (fail closed)",
                        shown(&name),
                        errno.0
                    );
                    return true;
                }
            }
        }
        false
    }

    /// What `name` names: a disk by its own name, else a partition by the name
    /// `linuxd` gives it (`vda2`). A withheld disk's names name nothing (G.2).
    pub(crate) fn named(&self, name: &[u8]) -> Option<Target> {
        if let Some(index) = self
            .entries
            .iter()
            .position(|entry| entry.withheld == Some(false) && disk_name(entry) == name)
        {
            return Some(Target {
                index,
                partition: None,
            });
        }
        self.entries.iter().enumerate().find_map(|(index, entry)| {
            if entry.withheld != Some(false) {
                return None;
            }
            let number = published_number(disk_name(entry), name)?;
            let partition = *entry
                .partitions
                .iter()
                .find(|partition| partition.number == number)?;
            Some(Target {
                index,
                partition: Some(partition),
            })
        })
    }

    fn drive<R>(
        &mut self,
        index: usize,
        mut request: impl FnMut(&mut Disk<Kernel>) -> Result<R, Failure>,
    ) -> Result<R, Errno> {
        loop {
            let entry = self.entries.get_mut(index).ok_or(Errno::ENXIO)?;
            if let Some(disk) = entry.disk.as_mut() {
                match request(disk) {
                    Ok(done) => return Ok(done),
                    Err(Failure::Gone) => {
                        // The driver's memory goes now; the next one is a new
                        // accept (H.4).
                        entry.disk = None;
                        entry.parked_at = now();
                        ferrix_rt::notice!("btrfsd   {} parked", shown(&entry.name));
                    }
                    Err(Failure::Io) => {
                        ferrix_rt::notice!("btrfsd   {}: an I/O error", shown(&entry.name));
                        return Err(Errno::EIO);
                    }
                    Err(Failure::Range) => return Err(Errno::EINVAL),
                }
            }
            let parked_at = self.entries.get(index).ok_or(Errno::ENXIO)?.parked_at;
            if now().saturating_sub(parked_at) > PARK_PATIENCE_NANOS {
                return Err(Errno::EIO);
            }
            self.look(PARKED_LOOK_NANOS);
        }
    }

    /// Give `devmgr` and the drivers a moment.
    fn look(&mut self, nanos: u64) {
        let until = now().saturating_add(nanos);
        let signals = self
            .cores
            .wait_one(Signals::READABLE, Deadline::At(until))
            .unwrap_or(Signals::NONE);
        if signals.intersects(Signals::READABLE) {
            self.serve_core();
        }
        self.serve_pending();
    }

    /// Read sectors.
    pub(crate) fn read(&mut self, index: usize, sector: u64, out: &mut [u8]) -> Result<(), Errno> {
        self.drive(index, |disk| disk.read(sector, out))
    }

    /// Write sectors.
    pub(crate) fn write(&mut self, index: usize, sector: u64, bytes: &[u8]) -> Result<(), Errno> {
        self.drive(index, |disk| disk.write(sector, bytes, false))
    }

    /// Flush.
    pub(crate) fn flush(&mut self, index: usize) -> Result<(), Errno> {
        self.drive(index, Disk::flush)
    }

    /// Have `port` hear of the end of each driver it does not yet, by a packet of
    /// `key`. True when it hears of every one: what is left out is looked for again
    /// on the loop's timer.
    pub(crate) fn watch_ends(&mut self, port: &Port<Kernel>, key: u64) -> bool {
        let mut every = true;
        for entry in &mut self.entries {
            if let Some(disk) = entry.disk.as_ref()
                && !entry.watched
            {
                entry.watched = disk.tell_end(port, key).is_ok();
                every &= entry.watched;
            }
        }
        every
    }

    /// A driver's end closed: what it held goes at once, in case nothing asks of
    /// its disk again.
    pub(crate) fn notice_ends(&mut self) {
        for entry in &mut self.entries {
            let ended = entry.disk.as_ref().is_some_and(Disk::driver_closed);
            if ended {
                entry.disk = None;
                entry.parked_at = now();
                ferrix_rt::notice!("btrfsd   {} parked: its driver ended", shown(&entry.name));
            }
        }
    }
}

impl ferrix_btrfs_write::WriteDevice for Volume {
    fn write_at(&mut self, physical: u64, data: &[u8]) -> Result<(), WriteError> {
        let failed = WriteError::DeviceWrite { physical };
        if data.is_empty() {
            return Ok(());
        }
        let len = data.len() as u64;
        let end = physical.checked_add(len).ok_or(failed)?;
        let first = physical / self.sector;
        if physical.is_multiple_of(self.sector) && len.is_multiple_of(self.sector) {
            return self.write(first, data).map_err(|_| failed);
        }
        let sectors = end.div_ceil(self.sector).saturating_sub(first);
        let bytes = usize::try_from(sectors.saturating_mul(self.sector)).map_err(|_| failed)?;
        let mut bounce = vec![0_u8; bytes];
        self.read(first, &mut bounce).map_err(|_| failed)?;
        let skip = usize::try_from(physical - first * self.sector).map_err(|_| failed)?;
        let patch = bounce.get_mut(skip..skip + data.len()).ok_or(failed)?;
        patch.copy_from_slice(data);
        self.write(first, &bounce).map_err(|_| failed)
    }

    fn flush(&mut self) -> Result<(), WriteError> {
        disks().flush(self.index).map_err(|_| WriteError::Flush)
    }
}

/// The btrfs label on `volume`, read from its primary superblock into `block`:
/// `None` where no btrfs magic is.
///
/// # Errors
///
/// What the read answers.
pub(crate) fn label<'a>(
    owner: &mut Disks,
    volume: &Volume,
    block: &'a mut [u8; SUPERBLOCK_BYTES],
) -> Result<Option<&'a [u8]>, Errno> {
    // The disk's first HELLO already holds the only mutable reference to
    // Disks. Going through Volume::read would take another one via disks().
    let sector = SUPERBLOCK / volume.sector.max(1);
    let bytes = usize::try_from(volume.sector).map_err(|_| Errno::EIO)?;
    let at = volume.on_disk(sector, bytes.max(block.len()))?;
    if bytes > block.len() {
        // A ring can present 8 to 64 KiB sectors. Read the one containing
        // the superblock in full so we can also publish ordinary disks.
        let mut whole = Vec::new();
        whole.try_reserve_exact(bytes).map_err(|_| Errno::ENOMEM)?;
        // NOALLOC: reserved above.
        whole.resize(bytes, 0);
        owner.read(volume.index, at, &mut whole)?;
        block.copy_from_slice(whole.get(..SUPERBLOCK_BYTES).ok_or(Errno::EIO)?);
    } else {
        owner.read(volume.index, at, block)?;
    }
    if block.get(MAGIC) != Some(&b"_BHRfS_M"[..]) {
        return Ok(None);
    }
    let field = block.get(LABEL).ok_or(Errno::EIO)?;
    let len = field
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(field.len());
    Ok(field.get(..len))
}

/// Whether `label` is a service volume's (G.1).
fn is_service_label(label: &[u8]) -> bool {
    SERVICE_PREFIXES
        .iter()
        .any(|prefix| label.starts_with(prefix))
}

/// Which volume of a disk, to say: the whole disk, or a partition by its number.
struct Which(Option<u32>);

impl core::fmt::Display for Which {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self.0 {
            Some(number) => write!(formatter, "partition {number}"),
            None => formatter.write_str("the whole disk"),
        }
    }
}

/// A disk's name, its NUL padding off.
fn disk_name(entry: &Entry) -> &[u8] {
    entry.name.split(|&byte| byte == 0).next().unwrap_or(&[])
}

/// A NUL-padded name, to print.
pub(crate) fn shown(name: &[u8]) -> &str {
    core::str::from_utf8(name.split(|&byte| byte == 0).next().unwrap_or(&[])).unwrap_or("?")
}

/// A disk, or one partition of it, as a btrfs volume reads it: bytes at physical
/// offsets, in whole sectors. The same arithmetic as the kernel's glue, in
/// `fs/btrfs.rs`; a partition's sectors are bounded and moved as `linuxd`'s
/// `fs/partitions.rs` bounds and moves them, by [`Published::on_disk`].
#[derive(Clone, Debug)]
pub(crate) struct Volume {
    pub(crate) index: usize,
    pub(crate) sector: u64,
    /// The partition it is, or `None` for the whole disk.
    pub(crate) partition: Option<Published>,
}

impl Volume {
    /// The disk's sector for `bytes` from the volume's own `sector`; `EINVAL` for a
    /// run that leaves its partition.
    fn on_disk(&self, sector: u64, bytes: usize) -> Result<u64, Errno> {
        let Some(partition) = self.partition else {
            return Ok(sector);
        };
        let count = (bytes as u64).div_ceil(self.sector.max(1));
        partition.on_disk(sector, count).ok_or(Errno::EINVAL)
    }

    /// Read whole sectors from the volume's `sector`.
    pub(crate) fn read(&self, sector: u64, out: &mut [u8]) -> Result<(), Errno> {
        let at = self.on_disk(sector, out.len())?;
        disks().read(self.index, at, out)
    }

    /// Write whole sectors at the volume's `sector`.
    pub(crate) fn write(&self, sector: u64, bytes: &[u8]) -> Result<(), Errno> {
        let at = self.on_disk(sector, bytes.len())?;
        disks().write(self.index, at, bytes)
    }
}

impl BtrfsDevice for Volume {
    fn read_at(
        &mut self,
        physical: u64,
        buf: &mut [u8],
        _kind: ReadKind,
    ) -> Result<(), BtrfsError> {
        let failed = BtrfsError::DeviceRead { physical };
        if buf.is_empty() {
            return Ok(());
        }
        let len = buf.len() as u64;
        let end = physical.checked_add(len).ok_or(failed)?;
        let first = physical / self.sector;
        if physical.is_multiple_of(self.sector) && len.is_multiple_of(self.sector) {
            return self.read(first, buf).map_err(|_| failed);
        }
        let sectors = end.div_ceil(self.sector).saturating_sub(first);
        let bytes = usize::try_from(sectors.saturating_mul(self.sector)).map_err(|_| failed)?;
        let mut bounce = vec![0_u8; bytes];
        self.read(first, &mut bounce).map_err(|_| failed)?;
        let skip = usize::try_from(physical - first * self.sector).map_err(|_| failed)?;
        let taken = bounce.get(skip..skip + buf.len()).ok_or(failed)?;
        buf.copy_from_slice(taken);
        Ok(())
    }
}
