//! `build --disk-root`: a whole disk whose `/` is on the disk.
//!
//! An image without it carries the system in its initramfs, which the loader
//! reads into memory whole and the kernel unpacks into a tmpfs: every file
//! of the system is in memory twice at boot and once for good, whether or
//! not anything opens it. The kernel has always been able to do as Linux
//! does instead, with `/` on a btrfs volume labelled `ferrix-root` whose
//! pages are read when they are used
//! (the Linux personality's `fs/root_disk.rs`), but the
//! first boot had to put the system there itself, from the same whole
//! initramfs, and so every boot loaded all of it.
//!
//! This puts it there when the image is built:
//!
//! * [`boot_archive`] is what the initramfs then carries: the programs and
//!   the description the kernel starts, and the drivers, without which the
//!   volume could not be reached. As a Linux distribution's initramfs does,
//!   it holds what finds the root and no more; the description's services
//!   are part of it, since the kernel starts them from there.
//! * [`fill`] makes the volume and unpacks the whole system into it, with
//!   the kernel's own btrfs writer and the kernel's own unpacking, over a
//!   file: what a first boot would have done, by the same code, with the
//!   archive's owners and modes whoever builds. It writes the stamp the
//!   kernel compares with its archive, so the first boot finds its root as
//!   it wants it and copies nothing.
//! * [`write()`] lays the two out as a disk: a GUID partition table, the EFI
//!   system partition holding the image, and the volume.
//!
//! `run` and `run-compositor` keep their root volume between boots,
//! `build/root.img`, and [`install`] brings that up to date in the same way:
//! what the kernel did at the first boot of each build, from an initramfs of
//! everything.

use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};

use ferrix_btrfs::BtrfsError;
use ferrix_btrfs::crc32c::crc32c;
use ferrix_btrfs::volume::{Device, ReadKind};
use ferrix_btrfs_mkfs::{Options, Target};
use ferrix_btrfs_vfs::rw::RwBtrfs;
use ferrix_btrfs_write::WriteDevice;
use ferrix_partition::{ESP, LINUX_FILESYSTEM, Partition, usable, write_table};
use ferrix_sync::SpinParker;
use ferrix_vfs::tmpfs::HeapStorage;
use ferrix_vfs::{Clock, Namespace, OpenFlags, Timespec, initramfs as unpacking};

use crate::args::Args;
use crate::n150::{self, SECTOR};
use crate::paths::{self, Arch};
use crate::{Error, Result, btrfs_check, btrfs_disk, fat, initramfs, native, sha256, signing};

/// The label the kernel finds its root by.
const LABEL: &[u8] = b"ferrix-root";
/// Where the volume says which archive it was last given, as the kernel
/// writes it: the length and the CRC-32C, in hex (`root_disk.rs`'s `STAMP`).
const STAMP: &[u8] = b"/.ferrix-initramfs";
/// Where the volume says which system this put on it, in the same form, and
/// the kernel's stamp it wrote with it: the
/// kernel's stamp is of the boot archive, which can stay as it was while the
/// rest of the system changed. Only this reads it.
const SYSTEM_STAMP: &[u8] = b"/.ferrix-system";
/// The disk's name under `build/<arch>/`.
const FILE_NAME: &str = "ferrix-disk.img";
/// The disk's size where `--disk-bytes` gives none. Sparse: it takes what
/// the system in it does.
const DEFAULT_DISK_BYTES: u64 = 4 << 30;
/// Sectors in a MiB: partitions start and end on MiB boundaries.
const MIB_SECTORS: u64 = (1 << 20) / SECTOR;
/// The directories whose files the kernel reads before `/` is on the disk:
/// its own programs, the drivers, and what says how they are started.
/// And the units, which pid 1 reads before it starts devmgr where it is the one
/// that does (`ferrix.devmgr=init`).
const BOOT_DIRECTORIES: [&str; 4] = [
    native::DIRECTORY,
    native::DRIVERS,
    "etc/ferrix",
    "lib/ferrix/units",
];

/// Write the image with `write_image`, carrying the boot archive of `system`
/// alone, and the disk that holds it and `system`. The disk's path.
pub(crate) fn write(
    arch: Arch,
    args: &Args,
    system: &[u8],
    write_image: impl Fn(&[u8]) -> Result<PathBuf>,
) -> Result<PathBuf> {
    if asks_for_memory(args) {
        return Err(Error::new(
            "--disk-root puts / on the disk, which ferrix.root=tmpfs leaves off",
        ));
    }
    if signing::slot_required()? {
        return Err(Error::new(
            "--disk-root writes no slot, and this profile's loader starts nothing but a signed \
             one: give a profile with slot_signing off, or --set for a development image",
        ));
    }
    let out = args
        .n150
        .disk
        .clone()
        .unwrap_or_else(|| paths::build_dir(arch).join(FILE_NAME));
    make_way(&out, args.reset_root, &btrfs_disk::root_path())?;
    let whole = fat::carried_programs(arch, system)?;
    refuse_keys(&whole)?;
    let (image, carried) = write_small(arch, system, write_image)?;
    let system = whole;

    let bytes = args.n150.disk_bytes.unwrap_or(DEFAULT_DISK_BYTES);
    let root = lay_out(&out, &image, bytes)?;
    let unpacked = fill(&out, &root, &system, &carried)?;
    check(&out, &root, arch)?;
    println!(
        "  disk {}: / on its btrfs volume of {} MiB, {} KiB of files put there; the loader reads \
         an initramfs of {} KiB, not {} KiB",
        out.display(),
        root.length >> 20,
        unpacked / 1024,
        carried.len().div_ceil(1024),
        system.len().div_ceil(1024)
    );
    Ok(out)
}

/// Hold what goes on the volume to the check of an image's parts, which sees
/// only the boot archive: no development or test key in a claimed profile's.
fn refuse_keys(system: &[u8]) -> Result<()> {
    signing::refuse_in_image(&[], system)
        .map_err(|why| Error::new(format!("the system for the root volume: {why}")))
}

/// Take the old disk at `out` away, where `replace` says to. A disk keeps what
/// its guest wrote, so without that it stays and this refuses; so it does for
/// one in use, and always for `kept`, the root `run` keeps.
fn make_way(out: &Path, replace: bool, kept: &Path) -> Result<()> {
    n150::refuse_devices(out)?;
    if !out.exists() {
        return Ok(());
    }
    let what = |why: &dyn fmt::Display| Error::new(format!("{}: {why}", out.display()));
    if kept.exists() && out.canonicalize()? == kept.canonicalize()? {
        return Err(what(&"this is the root `run` keeps, not a disk to write"));
    }
    if !replace {
        return Err(what(
            &"there is a disk here already, with what was written to it; --reset-root replaces it",
        ));
    }
    let held = Held::take(out)?;
    std::fs::remove_file(out).map_err(|error| what(&error))?;
    drop(held);
    Ok(())
}

/// Write the image with `write_image`, carrying the boot archive of `system`
/// alone: the image, and the archive as it has it, with pid 1's inputs and
/// without the programs' symbols under `--strip-kernel`, which are the bytes
/// the kernel stamps a root with.
fn write_small(
    arch: Arch,
    system: &[u8],
    write_image: impl Fn(&[u8]) -> Result<PathBuf>,
) -> Result<(PathBuf, Vec<u8>)> {
    let small = boot_archive(system)?;
    fat::keep_parts(true);
    let image = write_image(&small);
    fat::keep_parts(false);
    let image = image?;
    let at = fat::parts_dir(arch).join("INITRD.IMG");
    let carried = std::fs::read(&at)
        .map_err(|error| Error::new(format!("reading {}: {error}", at.display())))?;
    Ok((image, carried))
}

/// Whether the image's own options keep `/` in memory, `ferrix.root=tmpfs`: the
/// kernel then never looks at the disk, so the archive has to hold everything.
fn asks_for_memory(args: &Args) -> bool {
    ferrix_bootinfo::option_in(&args.kernel_options.join(" "), "ferrix.root") == Some("tmpfs")
}

/// Write the image of `system` with `write_image` for the machine `args` boots:
/// [`install`]ed on the root volume where that has one, which is `run` and
/// `run-compositor` without `--tmpfs-root` (`qemu::attach_root_disk`), and
/// carrying all of it everywhere else.
pub(crate) fn write_for_run(
    arch: Arch,
    args: &Args,
    system: &[u8],
    write_image: impl Fn(&[u8]) -> Result<PathBuf>,
) -> Result<PathBuf> {
    let keeps_a_root = matches!(args.command.as_deref(), Some("run" | "run-compositor"));
    if args.tmpfs_root || asks_for_memory(args) || !keeps_a_root {
        return write_image(system);
    }
    let (root, _) = btrfs_disk::ensure_root(args.reset_root || args.reset_flash)?;
    install(arch, &root, system, write_image)
}

/// Write the image with `write_image` for a machine whose root is `root`, the
/// volume `run` keeps, with `system` put on that here. What a user keeps on
/// the volume stays, as it does when the kernel unpacks a new build onto it.
///
/// Where this cannot (another machine has the volume, or it will not mount
/// here), the image carries all of `system`, and the kernel installs it.
fn install(
    arch: Arch,
    root: &Path,
    system: &[u8],
    write_image: impl Fn(&[u8]) -> Result<PathBuf>,
) -> Result<PathBuf> {
    let system_carried = fat::carried_programs(arch, system)?;
    refuse_keys(&system_carried)?;
    let (image, carried) = write_small(arch, system, &write_image)?;
    match refresh(root, &system_carried, &carried) {
        Ok(0) => println!("  root {}: holds this system already", root.display()),
        Ok(bytes) => println!(
            "  root {}: {} KiB of files put there; the loader reads an initramfs of {} KiB, not \
             {} KiB",
            root.display(),
            bytes / 1024,
            carried.len().div_ceil(1024),
            system_carried.len().div_ceil(1024)
        ),
        Err(why) => {
            println!(
                "  {why}\n  so the image carries the whole system, and the kernel installs it"
            );
            return write_image(system);
        }
    }
    Ok(image)
}

/// An image file nothing else writes while this is held: no guest, by the
/// lock QEMU takes on an image it writes, which `qemu-io` holds for us here, and
/// no other xtask, by a lock on the file itself, which `qemu-io` shares.
#[derive(Debug)]
struct Held {
    file: File,
    qemu: Child,
}

impl Held {
    /// Hold `image`, or say who has it or why that cannot be known.
    fn take(image: &Path) -> Result<Self> {
        let what = |why: String| Error::new(format!("{}: {why}", image.display()));
        let mut qemu = Command::new("qemu-io")
            .args(["-f", "raw"])
            .arg(image)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| what(format!("not known to be free: running qemu-io: {error}")))?;
        // Its first prompt comes once it has the image open, and nothing does
        // where it could not open it.
        let mut prompt = [0_u8; 1];
        let opened = match qemu.stdout.as_mut() {
            Some(out) => out.read(&mut prompt)? == 1,
            None => false,
        };
        if !opened {
            let said = qemu.wait_with_output()?;
            return Err(what(format!(
                "not free to write: {}",
                String::from_utf8_lossy(&said.stderr).trim()
            )));
        }
        // From here on dropping it lets `qemu-io` go.
        let file = OpenOptions::new().read(true).write(true).open(image);
        let file = match file {
            Ok(file) => file,
            Err(error) => {
                let_go(&mut qemu);
                return Err(what(error.to_string()));
            }
        };
        let held = Self { file, qemu };
        held.file
            .try_lock()
            .map_err(|error| what(format!("another xtask is writing it: {error}")))?;
        Ok(held)
    }

    /// The image, as another handle of the file that holds the lock.
    fn file(&self) -> Result<File> {
        Ok(self.file.try_clone()?)
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let _ = self.file.unlock();
        let_go(&mut self.qemu);
    }
}

/// End `qemu-io`, and wait until it has: its lock goes with it.
fn let_go(qemu: &mut Child) {
    drop(qemu.stdin.take());
    let _ = qemu.kill();
    let _ = qemu.wait();
}

/// Put `system` on the volume `root` unless it has it, and stamp it as the
/// root `carried` starts. The bytes of the files put there.
fn refresh(root: &Path, system: &[u8], carried: &[u8]) -> Result<u64> {
    // Until the volume is written and closed, whichever way this ends.
    let held = Held::take(root)?;
    refresh_held(held.file()?, system, carried)
        .map_err(|why| Error::new(format!("{}: the root: {why}", root.display())))
}

/// [`refresh`], on a volume that is held.
fn refresh_held(file: File, system: &[u8], carried: &[u8]) -> Result<u64> {
    let length = file.metadata()?.len();
    let volume = Volume {
        file: Arc::new(Mutex::new(file)),
        region: Region { start: 0, length },
    };
    put(&volume, system, carried)
}

/// The entries of `system` the boot needs before `/` is on the disk, with
/// the directories above them, as an archive of their own: those of
/// [`BOOT_DIRECTORIES`], and every image and handed file the partitions
/// description names, wherever an app installs it, since the kernel checks
/// and starts its services from the archive.
///
/// # Errors
///
/// An archive that does not parse.
pub(crate) fn boot_archive(system: &[u8]) -> Result<Vec<u8>> {
    let named = initramfs::named_by_description(system);
    initramfs::with_entries_kept(system, |name| {
        BOOT_DIRECTORIES.iter().any(|directory| {
            let below = name.strip_prefix(directory);
            let above = directory.strip_prefix(name);
            below.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
                || above.is_some_and(|rest| rest.starts_with('/'))
        }) || name == "."
            // Where the kernel mounts what a tmpfs root holds.
            || ["dev", "proc", "tmp"].contains(&name)
            || name == initramfs::INIT_DIRECTORY
            || name.starts_with(".ferrix")
            || named.iter().any(|file| {
                file.strip_prefix(name)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            })
    })
}

/// Where the root volume is on the disk, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Region {
    start: u64,
    length: u64,
}

/// Make the disk of `bytes` at `out`, its table written and `esp` in its
/// first partition; the rest of it is the root's.
fn lay_out(out: &Path, esp: &Path, bytes: u64) -> Result<Region> {
    let what = |why: String| Error::new(format!("{}: {why}", out.display()));
    let esp_bytes = std::fs::metadata(esp)
        .map_err(|error| Error::new(format!("{}: {error}", esp.display())))?
        .len();
    let sectors = bytes / SECTOR;
    let (first, last) =
        usable(sectors, SECTOR as u32).map_err(|error| what(format!("no room: {error}")))?;
    let esp_first = first.next_multiple_of(MIB_SECTORS);
    let esp_last = esp_first + (esp_bytes / SECTOR).next_multiple_of(MIB_SECTORS) - 1;
    let root_first = esp_last + 1;
    let root_end = (last + 1) / MIB_SECTORS * MIB_SECTORS;
    if root_end <= root_first {
        return Err(what(format!(
            "{} MiB hold no root beside an EFI system partition of {} MiB",
            bytes >> 20,
            esp_bytes >> 20
        )));
    }
    // Made anew ([`make_way`]): an old disk's root would show through.
    let mut disk = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(out)
        .map_err(|error| what(error.to_string()))?;
    disk.set_len(sectors * SECTOR)?;
    n150::write_esp(esp, &mut disk, esp_first)?;
    let partitions = [
        Partition::new(ESP, n150::guid(b"esp"), esp_first, esp_last, "ferrix-esp"),
        Partition::new(
            LINUX_FILESYSTEM,
            n150::guid(b"root"),
            root_first,
            root_end - 1,
            "ferrix-root",
        ),
    ];
    let table = write_table(sectors, SECTOR as u32, n150::guid(b"disk"), &partitions)
        .map_err(|error| what(format!("the partition table: {error}")))?;
    for (lba, sector) in table {
        let _ = disk.seek(SeekFrom::Start(lba * SECTOR))?;
        disk.write_all(&sector)?;
    }
    Ok(Region {
        start: root_first * SECTOR,
        length: (root_end - root_first) * SECTOR,
    })
}

/// Make the root volume in `region` of the disk `out`, and put `system` on
/// it, stamped as the root `carried` starts. The bytes of its files.
fn fill(out: &Path, region: &Region, system: &[u8], carried: &[u8]) -> Result<u64> {
    let what = |why: &dyn fmt::Display| Error::new(format!("{}: the root: {why}", out.display()));
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(out)
        .map_err(|error| what(&error))?;
    let mut volume = Volume {
        file: Arc::new(Mutex::new(file)),
        region: *region,
    };
    // Ids of the volume's own, from what makes it this one.
    let random = [b"fsid", b"disk", b"tree", b"subv"].map(|part| {
        let mut seed = part.to_vec();
        seed.extend(sha256::digest(system));
        seed.extend(n150::guid(part).0);
        let digest = sha256::digest(&seed);
        core::array::from_fn(|at| digest.get(at).copied().unwrap_or_default())
    });
    let made = ferrix_btrfs_mkfs::make(&Options::new(
        region.length,
        LABEL,
        random,
        u64::from(initramfs::FIXED_MTIME),
    ))
    .map_err(|error| what(&error))?;
    made.write_to(&mut volume).map_err(|error| what(&error))?;

    put(&volume, system, carried).map_err(|why| what(&why))
}

/// Unpack `system` over what `volume` holds, unless its stamp says it has it,
/// and stamp it as the root `carried` starts. The bytes of the files unpacked.
fn put(volume: &Volume, system: &[u8], carried: &[u8]) -> Result<u64> {
    let said = |what: &str, why: &dyn fmt::Debug| Error::new(format!("{what}: {why:?}"));
    let mounted = RwBtrfs::mount(
        volume.clone(),
        0,
        Arc::new(HeapStorage::new(volume.region.length)),
        Arc::new(Still),
        &SpinParker,
        |said| println!("  disk root: {said}"),
    )
    .map_err(|errno| said("it does not mount", &errno))?;
    let ns = Namespace::new(mounted.clone(), Arc::new(SpinParker));
    let ctx = ns.context();
    let held = |path: &[u8]| {
        let mut bytes = vec![0_u8; 64];
        let read = ns
            .resolve(&ctx, None, path, true)
            .and_then(|at| at.inode())
            .and_then(|inode| inode.read_at(0, &mut bytes))
            .unwrap_or(0);
        bytes.truncate(read);
        bytes
    };
    let mark = |path: &[u8], stamp: &str| {
        let flags = OpenFlags {
            write: true,
            create: true,
            truncate: true,
            ..OpenFlags::default()
        };
        let written = ns
            .open(&ctx, None, path, &flags, 0o644)
            .and_then(|file| file.write(stamp.as_bytes()));
        if written == Ok(stamp.len()) {
            Ok(())
        } else {
            Err(said("its stamp was not written", &written))
        }
    };
    let (ours, kernels) = (stamp(system), stamp(carried));
    // Ours counts only beside the kernel's stamp it was written with: a kernel
    // that has since installed another system left ours as it was.
    let mut both = ours.clone().into_bytes();
    both.extend(held(STAMP));
    let mut bytes = 0;
    if held(SYSTEM_STAMP) != both {
        let (unpacked, set_aside) = unpacking::unpack_over(&ns, &ctx, system)
            .map_err(|why| Error::new(format!("the system did not unpack onto it: {why}")))?;
        for (was, now) in &set_aside {
            println!(
                "  disk root: /{} had files where the system has a link or a file; kept as /{}",
                String::from_utf8_lossy(was),
                String::from_utf8_lossy(now)
            );
        }
        bytes = unpacked.bytes;
    }
    // After the files, so that a run cut short puts them there again.
    mark(SYSTEM_STAMP, &format!("{ours}{kernels}"))?;
    mark(STAMP, &kernels)?;
    mounted
        .sync()
        .map_err(|errno| said("it was not committed", &errno))?;
    Ok(bytes)
}

/// What the kernel stamps a root it gave `archive` with.
fn stamp(archive: &[u8]) -> String {
    format!("{:x} {:08x}\n", archive.len(), crc32c(archive))
}

/// Hold the volume to `btrfs check`, where the host has it: a writer that is
/// not ours reading what ours wrote.
fn check(out: &Path, region: &Region, arch: Arch) -> Result<()> {
    let Ok(checker) = btrfs_check::Checker::required() else {
        println!("  disk root: btrfs-progs is not here, so the volume is not checked");
        return Ok(());
    };
    let alone = out.with_extension("root");
    let checked = copy_region(out, region, &alone).and_then(|()| checker.run(&alone, arch));
    let _ = std::fs::remove_file(&alone);
    checked
}

/// Copy `region` of `from` to the file `to`, runs of zeros left out.
fn copy_region(from: &Path, region: &Region, to: &Path) -> Result<()> {
    let mut from = File::open(from)?;
    let _ = from.seek(SeekFrom::Start(region.start))?;
    let mut from = from.take(region.length);
    let mut to = File::create(to)?;
    to.set_len(region.length)?;
    n150::copy_sparse(&mut from, &mut to, 0)
}

/// Every time a file made here is given: the archive's own.
#[derive(Debug)]
struct Still;

impl Clock for Still {
    fn now(&self) -> Timespec {
        Timespec {
            tv_sec: i64::from(initramfs::FIXED_MTIME),
            tv_nsec: 0,
        }
    }
}

/// The root volume's bytes, in the disk's file.
#[derive(Debug, Clone)]
struct Volume {
    file: Arc<Mutex<File>>,
    region: Region,
}

impl Volume {
    /// Do `with` at byte `at` of the volume, if `length` bytes there are its.
    fn at(
        &self,
        at: u64,
        length: usize,
        with: impl FnOnce(&mut File) -> std::io::Result<()>,
    ) -> std::io::Result<()> {
        let end = at.checked_add(length as u64);
        if end.is_none_or(|end| end > self.region.length) {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        let mut file = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = file.seek(SeekFrom::Start(self.region.start + at))?;
        with(&mut file)
    }
}

impl Volume {
    /// Wait until what was written is on the host's disk.
    fn sync(&self) -> std::io::Result<()> {
        self.file
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .sync_data()
    }
}

impl Device for Volume {
    fn read_at(
        &mut self,
        physical: u64,
        buf: &mut [u8],
        _kind: ReadKind,
    ) -> std::result::Result<(), BtrfsError> {
        self.at(physical, buf.len(), |file| file.read_exact(buf))
            .map_err(|_| BtrfsError::DeviceRead { physical })
    }
}

impl WriteDevice for Volume {
    fn write_at(&mut self, physical: u64, data: &[u8]) -> ferrix_btrfs_write::Result<()> {
        self.at(physical, data.len(), |file| file.write_all(data))
            .map_err(|_| ferrix_btrfs_write::Error::DeviceWrite { physical })
    }

    /// The file is on the host's disk when this returns: the superblock is
    /// written after a flush and names what was written before it, and a kept
    /// root holds a user's files.
    fn flush(&mut self) -> ferrix_btrfs_write::Result<()> {
        self.sync().map_err(|_| ferrix_btrfs_write::Error::Flush)
    }
}

impl Target for Volume {
    type Error = std::io::Error;

    fn write_at(&mut self, at: u64, data: &[u8]) -> std::io::Result<()> {
        self.at(at, data.len(), |file| file.write_all(data))
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.sync()
    }
}

#[cfg(test)]
mod tests;
