//! A disk's GUID partitions, published as disks of their own: `vda1`,
//! `vda2`, numbered as Linux numbers them, one minor above the disk's.
//!
//! The installer (`docs/INSTALLER.md` §5.2) writes an EFI system partition
//! and a root partition, and the next boot has to find the root on the
//! second. [`scan`] reads every whole disk's primary table once, when the
//! root is looked for, and registers each partition as a [`BlockDevice`]
//! that reads and writes its range of the disk. A disk whose table is
//! missing or damaged has no partitions, which is what a kernel looking for
//! its root should see. A table written later is seen by the next boot;
//! `BLKRRPART` does not read it again yet.
//!
//! Which entries a disk publishes, their names and their bounds are
//! `ferrix-partition`'s ([`published`], [`published_name`],
//! [`Published::on_disk`]): under `fs=server`, `btrfsd` reads the same table
//! with the same functions, before it tells this side of the disk, so that
//! `vda2` names the same sectors there as here.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ferrix_partition::{MOST_PUBLISHED, Published, published, published_name};
use ferrix_vfs::Errno;

use crate::console::println;
use crate::fs::block::BlockDevice;
use crate::fs::devfs::{self, BlockRegistration};
use crate::sync::SpinLock;

/// The registrations, kept for as long as the machine runs.
static PUBLISHED: SpinLock<Vec<BlockRegistration>> = SpinLock::new(Vec::new());

/// One partition: its disk and its range of sectors.
#[derive(Debug)]
struct Partition {
    /// The whole disk.
    disk: Arc<dyn BlockDevice>,
    /// Its number and its run of the disk's sectors.
    published: Published,
}

impl Partition {
    /// The disk's sector for `sector` of `bytes`, if the run is inside.
    fn on_disk(&self, sector: u64, bytes: usize) -> Result<u64, Errno> {
        let size = u64::from(self.disk.sector_size()).max(1);
        let count = (bytes as u64).div_ceil(size);
        self.published.on_disk(sector, count).ok_or(Errno::EIO)
    }
}

impl BlockDevice for Partition {
    fn read(&self, sector: u64, buf: &mut [u8]) -> Result<(), Errno> {
        self.disk.read(self.on_disk(sector, buf.len())?, buf)
    }

    fn sectors(&self) -> u64 {
        self.published.sectors
    }

    fn sector_size(&self) -> u32 {
        self.disk.sector_size()
    }

    fn read_only(&self) -> bool {
        self.disk.read_only()
    }

    fn offline(&self) -> bool {
        self.disk.offline()
    }

    fn write(&self, sector: u64, buf: &[u8]) -> Result<(), Errno> {
        self.disk.write(self.on_disk(sector, buf.len())?, buf)
    }

    fn flush(&self) -> Result<(), Errno> {
        self.disk.flush()
    }
}

/// Publish every whole disk's partitions, once; a later call does nothing.
pub(crate) fn scan() {
    if !PUBLISHED.lock().is_empty() {
        return;
    }
    for disk in devfs::disks() {
        // A whole disk's minor is a multiple of sixteen, and its name does
        // not end in a digit (`published_name` refuses one that does).
        if disk.minor % (MOST_PUBLISHED + 1) != 0 || published_name(&disk.name, 1).is_none() {
            continue;
        }
        let device = disk.device.as_ref();
        let Ok(found) = published(device.sectors(), device.sector_size(), |sector, out| {
            device.read(sector, out)
        }) else {
            continue;
        };
        for partition in found {
            let number = partition.number;
            let sectors = partition.sectors;
            let Some(name) = published_name(&disk.name, number) else {
                continue;
            };
            let partition = Arc::new(Partition {
                disk: Arc::clone(&disk.device),
                published: partition,
            });
            match devfs::register_block(&name, disk.major, disk.minor + number, partition) {
                Ok(registration) => {
                    println!(
                        "  disks    {} is a partition of {} sectors",
                        core::str::from_utf8(&name).unwrap_or("?"),
                        sectors
                    );
                    PUBLISHED.lock().push(registration);
                }
                Err(_) => println!(
                    "  disks    {} could not be published",
                    core::str::from_utf8(&name).unwrap_or("?")
                ),
            }
        }
    }
}
