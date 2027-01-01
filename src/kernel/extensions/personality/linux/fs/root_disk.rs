//! The btrfs root: `/` on a disk that outlives the boot.
//!
//! The kernel cannot start on it. The disk driver is a ring-3 program on the
//! root filesystem, so the root it starts on is the tmpfs the initramfs is
//! unpacked into (`fs`'s module comment, and `docs/ARCHITECTURE.md` §7).
//! Linux's answer is `switch_root`, and this is Ferrix's: once the driver is
//! serving the disk, [`switch`] mounts the btrfs volume on it at
//! [`SYSROOT`], installs the system on it from the same archive, mounts
//! `/dev`, `/dev/shm`, `/proc`, `/sys` and `/tmp` inside it, and from then
//! on every process the kernel makes has that volume as its `/`
//! ([`process_context`]). The
//! kernel's own checks keep the tmpfs, where their fixtures are mounted,
//! until the boot's last check; then the archive's names in it go
//! (`fs::release`), and the mount points, the directories above them and
//! `/lib/firmware` stay.
//!
//! # Which disk, and when
//!
//! The root disk is the btrfs disk labelled [`LABEL`], from the fourth
//! virtio-blk function, `vdd`, on: by label rather than by position, as
//! Linux's `root=LABEL=`, so another disk beside it (`/data`,
//! [`super::data_disk`], or `/home`, [`super::home_disk`]) is never mistaken
//! for it. `cargo xtask run` and
//! `run-compositor` attach `build/root.img`, a 1 GiB volume made from the
//! `root` fixture the first time and kept after that; the test boots do not
//! attach it, and without it — or with `ferrix.root=tmpfs` on the command
//! line — the root stays the tmpfs, as it always was.
//!
//! # The system on it
//!
//! The first boot unpacks the whole initramfs into the volume. A later boot
//! unpacks it again only if the archive is not the one the volume last got,
//! by its length and CRC-32C in [`STAMP`]: a rebuilt image's programs arrive,
//! and everything else a user put on the volume stays. A file the new archive
//! also carries is replaced by the archive's; one it no longer carries is
//! left where it was. A directory with files in it, where the archive has a
//! link or a file, is moved aside to `<name>.ferrix-old` and said, never
//! emptied (`ferrix_vfs::initramfs`).
//!
//! # What reaches the disk
//!
//! Whatever a program `fsync`s or `sync`s, at once; everything else at the
//! next commit, which [`commit_forever`] makes every [`COMMIT_INTERVAL`]
//! (for the data and home disks too, and for them even when `/` stays in
//! memory: [`start_committer`]) —
//! Linux's btrfs commits every 30 seconds by default for the same reason —
//! and once more when the kernel powers the machine off itself ([`sync`]).
//!
//! A root that will not mount or install is said, and the boot carries on
//! with the tmpfs: the disk holds somebody's files, and a machine that
//! refused to start over them would help nobody reach them.
//!
//! # When pid 1 starts `devmgr`
//!
//! Under `ferrix.devmgr=init` (`docs/INIT.md` §7.3, L12) the disk's driver
//! does not exist until pid 1 has started `devmgr`, so pid 1 starts on the
//! tmpfs and the switch comes after it: [`switch_after_devmgr`] waits for
//! `devmgr`'s REPORT, switches, mounts the data and home disks, gives back
//! the boot's copies of the system (`fs::release_boot_copies`), and tells
//! pid 1 where `/` is (`init::notify_root`). Pid 1 is moved onto the volume
//! by the switch itself: its root and working directory become the volume's
//! in the step that publishes [`process_context`], under pid 1's own filesystem
//! lock, which every thread sharing its context shares and every fork of it
//! takes. This is the one process the kernel re-roots, once. What pid 1 has
//! open keeps the root it was opened under, as after a `chroot`, and pid 1
//! starts nothing but `devmgr` before it is told, so nothing it made is left
//! behind on the tmpfs.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use ferrix_bootinfo::BootView;
use ferrix_btrfs::crc32c::crc32c;
use ferrix_btrfs_vfs::rw::RELOAD_PAUSE;
use ferrix_sync::Once;
use ferrix_vfs::initramfs::{self, makedev};
use ferrix_vfs::{Access, Context, Errno, FileSystem, Location, OpenFlags, SetAttributes};

use crate::console::println;
use crate::fs::{devfs, procfs, sysfs};
use crate::{fs, sched};

/// The label the root volume carries: `mkfs.btrfs -L ferrix-root`.
const LABEL: &[u8] = b"ferrix-root";

/// Where the volume is mounted in the kernel's own tree.
const SYSROOT: &[u8] = b"/sysroot";

/// The command-line option that keeps the tmpfs root.
const OPTION: &str = "ferrix.root";

/// Which archive the volume last got, relative to its root: the length and
/// the CRC-32C, in hex.
const STAMP: &[u8] = b"/.ferrix-initramfs";

/// How often everything written is committed without being asked.
const COMMIT_INTERVAL: u64 = 30_000_000_000;

/// Whether `ferrix.root=tmpfs` asked for the tmpfs root.
static TMPFS: AtomicBool = AtomicBool::new(false);

/// The volume, and where it is: set once [`switch`] has finished.
static ROOT: Once<(Arc<dyn FileSystem>, Location)> = Once::new();

/// The disk [`switch`] put `/` on.
static ROOT_RDEV: Once<u64> = Once::new();

/// Whether [`switch`] has put `/` on the root disk.
pub(crate) fn switched() -> bool {
    ROOT.get().is_some()
}

/// The disk `/` is on, once [`switch`] has put it there.
pub(crate) fn root_rdev() -> Option<u64> {
    ROOT_RDEV.get().copied()
}

/// Whether the disk numbered `rdev` holds the root volume, by its label.
pub(crate) fn is_root(rdev: u64) -> bool {
    fs::btrfs::label(rdev).as_deref() == Some(LABEL)
}

/// Read `ferrix.root`, once, early.
pub fn init(view: &BootView<'_>) {
    match view.option(OPTION) {
        None | Some("btrfs") => {}
        Some("tmpfs") => TMPFS.store(true, Ordering::Relaxed),
        Some(other) => println!("  root     {OPTION}={other} is not understood; btrfs is tried"),
    }
}

/// The context a new process starts in: the btrfs root once [`switch`] has
/// put it in place, and the kernel's tmpfs before that or without it.
pub(crate) fn process_context() -> Context {
    match ROOT.get() {
        Some((_, root)) => Context {
            root: root.clone(),
            cwd: root.clone(),
            who: Access::root(),
            ns: None,
        },
        None => fs::namespace().context(),
    }
}

/// Put `/` on the root disk, if this machine has one and nothing asked for
/// the tmpfs. Says what it did either way.
pub fn switch() {
    // Any disk or partition labelled `ferrix-root`: an installed disk's is
    // its second partition (`docs/INSTALLER.md` §4.2).
    fs::partitions::scan();
    let Some(disk) = devfs::disks()
        .into_iter()
        .find(|disk| is_root(makedev(disk.major, disk.minor)))
    else {
        return;
    };
    let rdev = makedev(disk.major, disk.minor);
    let name = core::str::from_utf8(&disk.name).unwrap_or("?");
    if TMPFS.load(Ordering::Relaxed) {
        println!("  root     {name} is not used: {OPTION}=tmpfs keeps / in memory");
        return;
    }
    match switch_to(rdev) {
        Ok(Installed::Fresh(bytes)) => println!(
            "  root     / is btrfs on {name}; the system was installed on it ({} KiB), \
             committed every {} s",
            bytes / 1024,
            COMMIT_INTERVAL / 1_000_000_000
        ),
        Ok(Installed::Kept) => println!(
            "  root     / is btrfs on {name}, as the last boot left it; committed every {} s",
            COMMIT_INTERVAL / 1_000_000_000
        ),
        Ok(Installed::Nothing) => println!(
            "  root     / is btrfs on {name}, with no initramfs to install from; committed \
             every {} s",
            COMMIT_INTERVAL / 1_000_000_000
        ),
        Err(why) => println!("  root     / stays in memory: {name} {why}"),
    }
}

/// What the volume got from the archive.
enum Installed {
    /// The archive, unpacked: this many bytes of files.
    Fresh(u64),
    /// Nothing: it already had this archive.
    Kept,
    /// Nothing: there is no archive.
    Nothing,
}

fn switch_to(rdev: u64) -> Result<Installed, &'static str> {
    let ns = fs::namespace();
    let ctx = ns.context();
    let volume = fs::btrfs::mount_rw(rdev).map_err(|errno| match errno {
        Errno::EROFS => "is a volume the write path will not change",
        Errno::ENXIO => "went away",
        Errno::ENOMEM => "could not be mounted: memory ran out",
        _ => "is not a btrfs volume this kernel can mount writable",
    })?;
    match ns.mkdir(&ctx, None, SYSROOT, 0o755) {
        Ok(()) | Err(Errno::EEXIST) => {}
        Err(_) => return Err("has nowhere to be mounted"),
    }
    let at = ns
        .resolve(&ctx, None, SYSROOT, true)
        .map_err(|_| "has nowhere to be mounted")?;
    let _ = ns
        .mount(volume.clone(), &at)
        .map_err(|_| "could not be mounted")?;
    let root = ns
        .resolve(&ctx, None, SYSROOT, true)
        .map_err(|_| "could not be found after its mount")?;
    let inside = Context {
        root: root.clone(),
        cwd: root.clone(),
        who: Access::root(),
        ns: None,
    };

    let installed = install(&inside)?;
    mount_kernel_filesystems(&inside)?;
    volume.sync().map_err(|_| "could not commit the system")?;
    {
        // Pid 1, when it was started before the switch, moves with it: its
        // filesystem lock held across the publication, so a fork of it
        // copies either the old root before or the new one after.
        let pid1 = if crate::discovery::devmgr::by_init() {
            crate::syscall::registry::find(1)
        } else {
            None
        };
        let mut moved = pid1.as_ref().map(|pid1| pid1.fs_context().lock());
        let _ = ROOT.call_once(|| (volume, root.clone()));
        if let Some(context) = moved.as_mut() {
            context.root = root.clone();
            context.cwd = root;
        }
    }
    let _ = ROOT_RDEV.call_once(|| rdev);
    if !start_committer() {
        println!("  root     no commit task: only sync and fsync reach the disk");
    }
    Ok(installed)
}

/// Whether [`commit_forever`] has been started: by the root's switch, or by
/// the first writable data or home disk when `/` stays in memory.
static COMMITTER: AtomicBool = AtomicBool::new(false);

/// Start the one committer of every writable volume, unless it runs
/// already: whichever of the root, `/data` and `/home` is mounted writable
/// first starts it, and it commits all three, so a data disk under a root in
/// memory is committed every [`COMMIT_INTERVAL`] too, not only at `sync`.
/// Before 2026-10-15 only the root's switch started it, and a boot with `/`
/// in memory -- every test boot, `test-endfield-proton` among them -- held
/// what was written on `/data` in memory until a `sync`, an `fsync`, 32 MiB
/// of writes or the power-off: an hour of the launcher's registry and the
/// last files the game's unpacking wrote were not on the disk
/// (`docs/WINE.md` §10).
///
/// Whether a committer runs now.
pub(crate) fn start_committer() -> bool {
    if COMMITTER.swap(true, Ordering::SeqCst) {
        return true;
    }
    // Its first commit is a whole interval from now: on the clock
    // `/proc/uptime` reads, which K7 compares its power-off with.
    FIRST_COMMIT.store(
        crate::syscall::time::now_nanos().saturating_add(COMMIT_INTERVAL),
        Ordering::SeqCst,
    );
    let spawned = sched::spawn(
        "disk commit",
        commit_forever,
        0,
        ferrix_sched::NICE_0_WEIGHT,
    )
    .is_ok();
    if !spawned {
        COMMITTER.store(false, Ordering::SeqCst);
    }
    spawned
}

/// The interval [`commit_forever`] commits at, in whole seconds, for the
/// mount lines.
const COMMIT_SECONDS: u64 = COMMIT_INTERVAL / 1_000_000_000;

/// When the committer's first commit is due, in nanoseconds on
/// `/proc/uptime`'s clock; zero before it is started.
static FIRST_COMMIT: AtomicU64 = AtomicU64::new(0);

/// The committer's line for a mount: how often, and when first, as
/// `every 30 s, first at 49.31 s of uptime`.
pub(crate) fn schedule() -> alloc::string::String {
    let first = FIRST_COMMIT.load(Ordering::SeqCst);
    alloc::format!(
        "every {COMMIT_SECONDS} s, first at {}.{:02} s of uptime",
        first / 1_000_000_000,
        (first % 1_000_000_000) / 10_000_000
    )
}

/// Unpack the initramfs into the volume, unless it already has this one:
/// the archive held for the whole of it (`mm::with_initrd`).
fn install(inside: &Context) -> Result<Installed, &'static str> {
    crate::mm::with_initrd(|archive| install_from(inside, archive))
        .unwrap_or(Ok(Installed::Nothing))
}

/// [`install`], from `archive`.
fn install_from(inside: &Context, archive: &[u8]) -> Result<Installed, &'static str> {
    let stamp = alloc::format!("{:x} {:08x}\n", archive.len(), crc32c(archive));
    let ns = fs::namespace();
    if read_stamp(inside).as_deref() == Some(stamp.as_bytes()) {
        return Ok(Installed::Kept);
    }
    // What stopped it is said: the reason was dropped until 2026-10-21,
    // and the N150 box kept / in memory for days on errno 39 alone -- a
    // directory of the volume's with files in it where the archive has a
    // link, which the unpack now moves aside and names (`docs/N150.md` §12).
    let (unpacked, set_aside) = initramfs::unpack_over(ns, inside, archive).map_err(|why| {
        println!("  root     the initramfs's unpack onto the volume stopped: {why}");
        "could not take the system: the initramfs did not unpack onto it"
    })?;
    for (was, now) in &set_aside {
        println!(
            "  root     /{} was a directory with files where the system has a link or a file; \
             kept as /{}",
            core::str::from_utf8(was).unwrap_or("?"),
            core::str::from_utf8(now).unwrap_or("?")
        );
    }
    // AoU-24 on the volume too: pid 1's inputs stay in the archive.
    if ns.resolve(inside, None, b"/.ferrix", false).is_ok() {
        return Err("could not take the system: pid 1's inputs were unpacked onto it");
    }
    // Written last, so a boot that dies part-way through installs again.
    write_stamp(inside, stamp.as_bytes()).map_err(|_| "could not record the system")?;
    Ok(Installed::Fresh(unpacked.bytes))
}

fn read_stamp(inside: &Context) -> Option<Vec<u8>> {
    let ns = fs::namespace();
    let at = ns.resolve(inside, None, STAMP, true).ok()?;
    let inode = at.inode().ok()?;
    let mut out = alloc::vec![0u8; 64];
    let read = inode.read_at(0, &mut out).ok()?;
    out.truncate(read);
    Some(out)
}

fn write_stamp(inside: &Context, stamp: &[u8]) -> Result<(), Errno> {
    let ns = fs::namespace();
    let flags = OpenFlags {
        write: true,
        create: true,
        truncate: true,
        ..OpenFlags::default()
    };
    let file = ns.open(inside, None, STAMP, &flags, 0o644)?;
    if file.write(stamp)? != stamp.len() {
        return Err(Errno::EIO);
    }
    Ok(())
}

/// `/dev`, `/proc`, `/sys` and `/tmp` inside the volume, as `fs::init` makes
/// them in the tmpfs, so a process whose `/` is the volume finds them where
/// it looks -- and `/dev/shm`, a tmpfs over the new devfs's directory of that
/// name, as `fs::init` mounts one over its own.
///
/// Without that last one `/dev/shm` on a btrfs root was devfs's bare
/// directory, where nothing can be made: Chrome on the desktop, whose
/// profile is there, stopped before its first frame, and every POSIX shared
/// memory object and named semaphore failed with it. It is mounted after
/// `/dev`, which it is inside.
fn mount_kernel_filesystems(inside: &Context) -> Result<(), &'static str> {
    const NO_ROOM: &str = "has no room for /dev, /proc, /sys, /tmp or /dev/shm";
    let ns = fs::namespace();
    let mounts: [(&[u8], Arc<dyn FileSystem>, u32); 5] = [
        (b"/dev", Arc::new(devfs::Devfs::new()), 0o755),
        (b"/proc", Arc::new(procfs::Procfs::new()), 0o555),
        (b"/sys", Arc::new(sysfs::Sysfs::new()), 0o555),
        (b"/tmp", fs::kernel_tmpfs(), 0o1777),
        (b"/dev/shm", fs::kernel_tmpfs(), 0o1777),
    ];
    for (path, filesystem, mode) in mounts {
        // devfs carries `shm` already, so its `mkdir` answers `EEXIST`.
        match ns.mkdir(inside, None, path, mode) {
            Ok(()) | Err(Errno::EEXIST) => {}
            Err(_) => return Err(NO_ROOM),
        }
        let at = ns.resolve(inside, None, path, true).map_err(|_| NO_ROOM)?;
        let _ = ns
            .mount(filesystem, &at)
            .map_err(|_| "could not carry /dev, /proc, /sys, /tmp or /dev/shm")?;
    }
    // Sticky and writable by everyone, as every Unix `/tmp` and `/dev/shm`
    // is.
    let sticky = SetAttributes {
        permissions: Some(0o1777),
        ..SetAttributes::default()
    };
    for path in [&b"/tmp"[..], b"/dev/shm"] {
        let mounted = ns
            .resolve(inside, None, path, true)
            .map_err(|_| "lost its /tmp or /dev/shm")?;
        ns.set_attributes(&mounted, &sticky)
            .map_err(|_| "could not make /tmp or /dev/shm writable")?;
    }
    Ok(())
}

/// Set by [`read_volumes_again`] for the committer, which takes it.
static READ_AGAIN: AtomicBool = AtomicBool::new(false);

/// Where the committer waits for its next commit, or for [`READ_AGAIN`].
static WAKE: sched::WaitQueue = sched::WaitQueue::new();

/// Have the committer read the aborted volumes again whose reload ran out of
/// memory, from its own stack: a fault on a file's page does not
/// (`ferrix_btrfs_vfs::rw`, "A page-in does nothing but read"). What a
/// writable mount calls as a reload runs out, holding the volume's lock.
/// No volume of the server's does (`served::read_again`).
#[cfg_attr(
    ferrix_fs = "server",
    expect(dead_code, reason = "no mount here reloads")
)]
pub(crate) fn read_volumes_again() {
    READ_AGAIN.store(true, Ordering::SeqCst);
    WAKE.wake_all();
}

/// Wait until `due`, reading volumes again whenever that is asked: at once
/// and then every [`RELOAD_PAUSE`] until none is owed one, or it is `due`.
/// `owed` is whether one was as this was called; answers whether one is now.
pub(crate) fn read_again_until(due: u64, mut owed: bool) -> bool {
    let pause = u64::try_from(RELOAD_PAUSE.as_nanos()).unwrap_or(u64::MAX);
    loop {
        let next = if owed {
            crate::timer::now_nanos().saturating_add(pause).min(due)
        } else {
            due
        };
        // Taken before the volumes are looked at, so that one which runs out
        // again meanwhile asks again.
        let asked = WAKE.wait_trusting_until(|| READ_AGAIN.swap(false, Ordering::SeqCst), next);
        // Before `due` is looked at: a sleep that came back late, past it, would
        // otherwise end the wait with no try, and so each one after it.
        if asked || owed {
            owed = fs::btrfs::read_again();
        }
        if crate::timer::now_nanos() >= due {
            return owed;
        }
    }
}

/// Read volumes again if that was asked since, or is `owed`; answers whether
/// it is now. Between two commits, so that a fault on one volume does not wait
/// for the commit of the others.
fn read_again_between(owed: bool) -> bool {
    (READ_AGAIN.swap(false, Ordering::SeqCst) || owed) && fs::btrfs::read_again()
}

/// The committer: wait, commit, forever.
fn commit_forever(_: usize) {
    let mut owed = false;
    loop {
        let due = crate::timer::now_nanos().saturating_add(COMMIT_INTERVAL);
        owed = read_again_until(due, owed);
        if sync().is_err() {
            println!("  root     the periodic commit of / failed");
        }
        owed = read_again_between(owed);
        if fs::data_disk::sync().is_err() {
            println!("  data     the periodic commit of /data failed");
        }
        owed = read_again_between(owed);
        if fs::home_disk::sync().is_err() {
            println!("  home     the periodic commit of /home failed");
        }
    }
}

/// Commit the root volume now, if `/` is on one.
///
/// # Errors
///
/// What the commit said.
pub(crate) fn sync() -> Result<(), Errno> {
    match ROOT.get() {
        Some((volume, _)) => volume.sync(),
        None => Ok(()),
    }
}

/// How long [`switch_after_devmgr`] waits for the `devmgr` pid 1 starts to
/// report: pid 1 has to be loaded and started first, then `devmgr` has to
/// start every driver, under TCG.
const DEVMGR_PATIENCE_NANOS: u64 = 60_000_000_000;

/// Under `ferrix.devmgr=init`: a task that waits for `devmgr`'s REPORT,
/// then does what bring-up does without the option -- the switch and the
/// data disk -- checks that pid 1 moved, and tells pid 1 where `/` is.
pub fn switch_after_devmgr() {
    if sched::spawn("root switch", after_devmgr, 0, ferrix_sched::NICE_0_WEIGHT).is_err() {
        println!("  root     no task to switch / on: it stays in memory");
        fs::release_boot_copies();
        crate::init::notify_root(false);
    }
}

/// The task [`switch_after_devmgr`] starts.
fn after_devmgr(_: usize) {
    let deadline = crate::timer::now_nanos().saturating_add(DEVMGR_PATIENCE_NANOS);
    if !crate::discovery::devmgr::wait_reported(deadline) {
        println!("  root     devmgr did not report in time: / stays in memory");
        fs::release_boot_copies();
        crate::init::notify_root(false);
        return;
    }
    switch();
    fs::data_disk::mount();
    fs::home_disk::mount();
    let switched = ROOT.get().is_some();
    if switched && let Err(problem) = check_pid1_moved() {
        crate::panic::fatal!(
            crate::panic::catalog::ROOT_PID1,
            "the root switch's self-check failed: {problem}"
        );
    }
    // The root is final: the archive and, after a switch, the tmpfs's copy
    // of it go before pid 1 hears where `/` is (`docs/RAM-RELEASE.md` §2).
    fs::release_boot_copies();
    crate::init::notify_root(switched);
}

/// Pid 1's root and working directory are the volume's, and a fork of it
/// sees the volume as `/`.
fn check_pid1_moved() -> Result<(), &'static str> {
    let (_, volume_root) = ROOT.get().ok_or("the switch published no root")?;
    let pid1 = crate::syscall::registry::find(1).ok_or("there is no pid 1 to have moved")?;
    let (root, cwd) = {
        let context = pid1.fs_context().lock();
        (context.root.clone(), context.cwd.clone())
    };
    if !root.same(volume_root) {
        return Err("pid 1's root is not the volume after the switch");
    }
    if !cwd.same(volume_root) {
        return Err("pid 1's working directory is not the volume after the switch");
    }
    let child = crate::syscall::process::fork_for_check(&pid1)
        .map_err(|_| "no memory to fork pid 1 for the check")?;
    let seen = child.fs_context().lock().root.clone();
    crate::syscall::process::kill(&child, crate::object::job::KILLED_STATUS);
    if !seen.same(volume_root) {
        return Err("a fork of pid 1 does not see the volume as /");
    }
    println!(
        "  root     pid 1 moved onto the volume with the switch: its root and working directory \
         are the volume's, and a fork of it sees the volume as /"
    );
    Ok(())
}
