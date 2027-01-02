//! The kernel's filesystem: one namespace, and what `src/lib/fs/common/vfs` needs from a
//! machine.
//!
//! Stage 8 of `docs/ROADMAP.md`. The VFS itself — dentries, mounts, the path
//! walk, tmpfs — is `src/lib/fs/common/vfs`, host-tested and fuzzed. What only the kernel
//! can supply is here: memory for file contents, a clock, device numbers, the
//! archive the loader handed over, and the one namespace every process
//! resolves paths in until stage 13 gives them namespaces of their own.
//!
//! # The root, and where it comes from
//!
//! A tmpfs, with the initramfs unpacked into it. That is Linux's answer to the
//! cycle `docs/ARCHITECTURE.md` §7 describes — the root filesystem needs a
//! block driver that lives on the root filesystem — and it is Ferrix's for
//! the same reason. `/tmp` is a tmpfs of its own on top, so that what a
//! program writes there is one mount that can later be bounded or discarded
//! without touching what the archive put in place.
//!
//! # Why the namespace cannot be missing
//!
//! [`namespace`] is total: if nothing has built the root yet, the first caller
//! gets an empty tmpfs, and [`init`] unpacks into that same one. A system call
//! that raced boot, or a self-check run in an unusual order, finds an empty
//! tree and gets `ENOENT` — a real answer — rather than a kernel that has to
//! decide what to do about a filesystem that does not exist.

pub(crate) mod anon;
#[cfg(not(ferrix_load_built = "lift"))]
pub mod bind_check;
pub(crate) mod blkio;
pub(crate) mod block;
#[cfg(not(ferrix_fs = "server"))]
pub(crate) mod btrfs;
#[cfg(ferrix_fs = "server")]
pub(crate) mod served;
#[cfg(ferrix_fs = "server")]
pub(crate) use served as btrfs;
#[cfg(not(ferrix_load_built = "lift"))]
pub mod btrfs_check;
pub mod btrfs_powerfail;
pub mod btrfs_write_check;
pub mod cgroupfs;

/// Under `--personality user`, the other side of the block ring: the core, or under
/// `fs=server` `btrfsd`, whose channel is `files` (`docs/microkernel/BTRFSD.md` §2).
///
/// # Errors
///
/// As the core's registration.
#[cfg(ferrix_load_built = "lift")]
pub fn start_block_side(files: u32) -> Result<(), Full> {
    #[cfg(ferrix_fs = "server")]
    {
        btrfs::start(files);
        Ok(())
    }
    #[cfg(not(ferrix_fs = "server"))]
    {
        let _ = files;
        crate::interfaces::block_ring::install()
    }
}

/// Every disk the block side has said is up by now is known here.
#[cfg(ferrix_load_built = "lift")]
pub fn settle_block_side() {
    #[cfg(ferrix_fs = "server")]
    btrfs::settle();
}
#[cfg(not(ferrix_load_built = "lift"))]
pub mod check;
pub(crate) mod console;
pub(crate) mod crashes;
pub mod data_disk;
pub(crate) mod devfs;
pub(crate) mod disk_file;
pub(crate) mod epoll;
#[cfg(not(ferrix_load_built = "lift"))]
pub mod epoll_check;
pub(crate) mod eventfd;
#[cfg(not(ferrix_load_built = "lift"))]
pub mod eventfd_check;
#[cfg(not(ferrix_load_built = "lift"))]
pub mod exec_check;
pub mod home_disk;
pub(crate) mod inotify;
#[cfg(not(ferrix_load_built = "lift"))]
pub mod kmem_check;
pub(crate) mod kmsg;
#[cfg(not(ferrix_load_built = "lift"))]
pub mod memfd_check;
#[cfg(not(ferrix_load_built = "lift"))]
pub mod mmap_check;
#[cfg(not(ferrix_load_built = "lift"))]
pub mod mount_check;
#[cfg(not(ferrix_load_built = "lift"))]
pub mod mountperm_check;
#[cfg(not(ferrix_load_built = "lift"))]
pub mod namespace_check;
#[cfg(not(ferrix_load_built = "lift"))]
pub mod netns_check;
pub(crate) mod nsfs;
mod pages;
pub(crate) mod partitions;
pub(crate) mod pidfd;
#[cfg(not(ferrix_load_built = "lift"))]
pub mod pidns_check;
pub(crate) mod pipe;
#[cfg(not(ferrix_load_built = "lift"))]
pub mod pipe_check;
pub(crate) mod portfd;
#[cfg(not(ferrix_load_built = "lift"))]
pub mod procaccess_check;
pub mod procfs;
pub(crate) mod pty;
#[cfg(not(ferrix_load_built = "lift"))]
pub(crate) mod pty_check;
#[cfg(not(ferrix_load_built = "lift"))]
pub mod release_check;
pub mod root_disk;
pub(crate) mod seam;
pub(crate) mod signalfd;
#[cfg(not(ferrix_load_built = "lift"))]
pub mod signalfd_check;
#[cfg(not(ferrix_load_built = "lift"))]
pub mod smallns_check;
pub(crate) mod socket;
pub(crate) mod sockname;
pub mod sysfs;
pub(crate) mod terminal;
#[cfg(not(ferrix_load_built = "lift"))]
pub mod timens_check;
pub mod timerfd;
#[cfg(not(ferrix_load_built = "lift"))]
pub mod timerfd_check;
pub mod tpm_test;
#[cfg(not(ferrix_load_built = "lift"))]
pub mod userns_check;
pub(crate) mod wake;
pub(crate) mod watchdog;

use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::fmt;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use ferrix_bootinfo::BootView;
use ferrix_sync::Once;
use ferrix_vfs::access::MAY_EXEC;
use ferrix_vfs::initramfs::{self, Removed, UnpackError, Unpacked, makedev};
use ferrix_vfs::tmpfs::Tmpfs;
use ferrix_vfs::{
    Clock, Context, Errno, FileType, Location, Namespace, OpenFile, OpenFlags, SetAttributes,
    Timespec,
};

use crate::hooks::Full;
use crate::mm;
use crate::object::quota;
use crate::power::Flush;
use crate::sync::SpinLock;
use crate::syscall::program::ProgramFile;
use crate::syscall::time;
use crate::vmap;

/// The first mount namespace: the kernel's own, and every process's until
/// an `unshare` or `clone` with `CLONE_NEWNS` gives it a copy
/// (`docs/NAMESPACES.md` §2.1).
static NAMESPACE: Once<Arc<Namespace>> = Once::new();

/// `/`'s commit before the machine stops: the root disk's last half-minute,
/// which its committer has not reached yet.
static ROOT_FLUSH: Flush = Flush {
    mount: "/",
    commit: root_disk::sync,
};

/// `/data`'s, which the root's committer also commits.
static DATA_FLUSH: Flush = Flush {
    mount: "/data",
    commit: data_disk::sync,
};

/// `/home`'s, which the root's committer also commits.
static HOME_FLUSH: Flush = Flush {
    mount: "/home",
    commit: home_disk::sync,
};

/// Register what the certified item reaches the filesystem through, which it
/// does without naming it: the commits power makes before the machine stops,
/// `/` first, how `devmgr` reads its program and drivers, the reclaim of the
/// dentry and inode caches, and the native
/// call that finds a job by its cgroupfs directory.
///
/// Called once from `main.rs`, before anything is mounted to commit and
/// before `devmgr` is started. A disk that is never mounted commits nothing,
/// so all three flushes are registered on every machine.
///
/// # Errors
///
/// [`Full`] when power's list of flushes is, or the native call already has
/// a handler.
pub fn install() -> Result<(), Full> {
    crate::power::register_flush(&ROOT_FLUSH)?;
    crate::power::register_flush(&DATA_FLUSH)?;
    crate::power::register_flush(&HOME_FLUSH)?;
    crate::discovery::devmgr::register_reader(read_from_root);
    crate::user::cache::install_shrinker(shrink_dentries);
    cgroupfs::install()?;
    portfd::install()
}

/// The filesystem's shrinker, which a reclaim that fell short of its pages
/// calls (`user::cache`): the dentry and inode caches every namespace
/// shares, then the clean tree nodes of the writable btrfs mounts. Those
/// are kernel heap charged to no job (`btrfs`, "Clean tree nodes are
/// reclaimable"), so only a reclaim that may take what the kernel's owner,
/// [`quota::NONE`], holds -- the whole machine's -- takes them.
fn shrink_dentries(takes: &dyn Fn(u32) -> bool, want: u64) -> u64 {
    let given = namespace().shrink(takes, want);
    if given >= want || !takes(quota::NONE) {
        return given;
    }
    given.saturating_add(btrfs::drop_clean(want - given))
}

/// Read the file at `path` in the root the initramfs was unpacked into.
///
/// Into a [`vmap::Buffer`] and no further: [`read_file`]'s copy into a `Vec`
/// is refused by the heap past 4 MiB, and drivers are larger than that.
fn read_from_root(path: &[u8]) -> Result<vmap::Buffer, Errno> {
    let at = namespace().resolve(&namespace().context(), None, path, true)?;
    read_location(at)
}

/// The next anonymous device minor, for filesystems with no device behind
/// them. Linux gives these major 0; so does Ferrix.
static NEXT_ANONYMOUS: AtomicU32 = AtomicU32::new(1);

/// Nanoseconds in a second.
const NANOS: u64 = 1_000_000_000;

/// The first namespace, built empty on first use if [`init`] has not run
/// yet: the one the kernel's own walks, `root_disk`, `devmgr` and the boot
/// checks use. A walk may go through it whatever namespace its context is
/// in, since crossing a mount point looks in the mount's own table; a change
/// to the tree goes through [`namespace_of`].
pub fn namespace() -> &'static Namespace {
    first_namespace()
}

/// The first namespace, shared.
pub(crate) fn first_namespace() -> &'static Arc<Namespace> {
    NAMESPACE.call_once(|| {
        Arc::new(Namespace::new(
            kernel_tmpfs(),
            Arc::new(crate::sync::SchedParker),
        ))
    })
}

/// The mount namespace `ctx` names: the one its mounts, unmounts and
/// `pivot_root` act on, and whose mounts `/proc/<pid>/mounts` lists.
pub(crate) fn namespace_of(ctx: &Context) -> Arc<Namespace> {
    ctx.ns
        .clone()
        .unwrap_or_else(|| Arc::clone(first_namespace()))
}

/// Whether `ctx` is in `ns`.
pub(crate) fn is_in(ctx: &Context, ns: &Namespace) -> bool {
    match &ctx.ns {
        Some(own) => core::ptr::eq(Arc::as_ptr(own), ns),
        None => core::ptr::eq(Arc::as_ptr(first_namespace()), ns),
    }
}

/// The user namespace that owns mount namespace `ns`: the one that was
/// current when it was copied, or the first for the kernel's own
/// (`docs/NAMESPACES.md` §12).
pub(crate) fn owner_of(ns: &Namespace) -> Arc<crate::syscall::userns::UserNamespace> {
    ns.owner()
        .and_then(|owner| {
            owner
                .downcast::<crate::syscall::userns::UserNamespace>()
                .ok()
        })
        .unwrap_or_else(|| Arc::clone(crate::syscall::userns::first()))
}

/// What [`release`] gave back.
#[derive(Debug, Clone, Copy, Default)]
pub struct Released {
    /// Whether there was an archive to give back.
    pub archive: bool,
    /// The archive's frames given to the allocator, the managed frames and
    /// the watermark after.
    pub given: mm::GivenBack,
    /// What the release took out of the tmpfs root after a switch; `None`
    /// when the tmpfs is kept.
    pub removed: Option<Removed>,
}

/// Whether [`release`] has run: once a boot.
static RELEASED: AtomicBool = AtomicBool::new(false);

/// What stays in the tmpfs root when a switch lets the rest of it go
/// (`L.user.173`), besides the directories mounts stand on and every
/// directory above a kept name, which the namespace keeps by itself:
/// `/lib/firmware`, where the display core reads `drm.edid_firmware`'s file
/// through this namespace at any card's HELLO (`interfaces/display/edid.rs`),
/// a driver restart's too, when the disk's own driver may be starting again.
pub(crate) fn spared(name: &[u8]) -> bool {
    name == b"lib/firmware" || name.starts_with(b"lib/firmware/")
}

/// Give back the boot's copies of the system once the root is final
/// (`docs/RAM-RELEASE.md` §2): the initramfs archive's pages to the frame
/// allocator (`L.mm.99`), and after a switch to a root disk the tmpfs's
/// copy of it, the archive's names removed but for the mount points, the
/// directories above them and [`spared`] (`L.user.173`). A root in memory --
/// no root disk, `ferrix.root=tmpfs`, the live ISO, every test boot -- keeps
/// its tmpfs: it is `/`, and the checks' fixtures are in it.
///
/// Once a boot: a second call does nothing and answers `None`. Called on
/// the kernel path after the boot's checks, and under `ferrix.devmgr=init`
/// from the root's switch task on every way out of it; pid 1's inputs were
/// copied out of the archive when they were taken (`init::set_inputs`).
pub fn release() -> Option<Released> {
    if RELEASED.swap(true, Ordering::AcqRel) {
        return None;
    }
    let mut released = Released::default();
    if root_disk::switched() {
        let ns = namespace();
        let ctx = ns.context();
        released.removed = mm::with_initrd(|archive| {
            initramfs::remove(ns, &ctx, archive, &spared).unwrap_or_default()
        });
    }
    if let Some(given) = mm::give_back_initrd() {
        released.archive = true;
        released.given = given;
    }
    Some(released)
}

/// The release's boot check, which the composition root registers when the
/// checks run ([`check_release_with`]): [`release`] between a look before it
/// and a look after.
static RELEASE_CHECK: Once<fn() -> Option<Released>> = Once::new();

/// Have [`release_boot_copies`] release under `check`. The first
/// registration stands.
pub fn check_release_with(check: fn() -> Option<Released>) {
    let _ = RELEASE_CHECK.call_once(|| check);
}

/// [`release`], under its boot check when one is registered
/// ([`check_release_with`]), and said in one line either way.
pub fn release_boot_copies() {
    let released = match RELEASE_CHECK.get() {
        Some(check) => check(),
        None => release(),
    };
    let Some(released) = released else {
        return;
    };
    let tmpfs = match released.removed {
        Some(removed) => alloc::format!(
            "the tmpfs gave up {} names of it and kept {}",
            removed.removed,
            removed.kept
        ),
        None => alloc::string::String::from("the tmpfs stays: / is in memory"),
    };
    if released.archive {
        crate::console::println!(
            "  release  initramfs: {} pages ({} KiB) given to the frame allocator, MemTotal {} KiB, \
             watermark {} frames, {} holds of at most {} frames, the longest {} us; {tmpfs}",
            released.given.frames,
            released.given.frames * 4,
            released.given.managed * 4,
            released.given.watermark,
            released.given.holds,
            released.given.largest_batch,
            released.given.longest_hold_nanos / 1000,
        );
    } else {
        crate::console::println!("  release  no initramfs to give back; {tmpfs}");
    }
}

/// A device number no other filesystem has: `st_dev` for an in-memory one.
pub(crate) fn anonymous_device() -> u64 {
    makedev(0, NEXT_ANONYMOUS.fetch_add(1, Ordering::Relaxed))
}

/// The clock timestamps are taken from.
///
/// `CLOCK_REALTIME`: firmware's time at boot and the counter since, or the
/// counter since boot read as time since 1970 on a machine whose firmware
/// has no clock. The same clock `clock_gettime` answers, so a file written
/// now is dated now to every program that compares the two. It read the
/// counter alone once, and kept doing so after the real-time clock learned
/// firmware's time: every new file was dated 1970, older than any file a
/// tar archive unpacked, and automake's "newly created file is older than
/// distributed files" stopped curl's `configure` on Ferrix.
pub(crate) fn clock() -> Arc<dyn Clock> {
    Arc::new(RealtimeClock)
}

/// A new, empty tmpfs whose file contents are VMO pages, charged to the
/// running task's job: what `mount -t tmpfs` makes.
///
/// # Errors
///
/// `ENOMEM` past the job's memory limit.
pub(crate) fn new_tmpfs() -> Result<Arc<Tmpfs>, Errno> {
    Tmpfs::new(
        anonymous_device(),
        clock(),
        Arc::new(pages::VmoStorage),
        0o755,
    )
}

/// A new, empty tmpfs the kernel keeps for every job, charged to nobody: the
/// namespace's root, `/tmp` and `/dev/shm` as boot mounts them, the memfd
/// filesystem. Its files are charged to their makers.
pub(crate) fn kernel_tmpfs() -> Arc<Tmpfs> {
    Tmpfs::for_kernel(
        anonymous_device(),
        clock(),
        Arc::new(pages::VmoStorage),
        0o755,
    )
}

/// The most [`read_file`] will read: 64 MiB.
///
/// The whole file is built in kernel memory, and a caller naming a file large
/// enough to exhaust it in one call should get `EFBIG` rather than take the
/// kernel's memory with it. Programs are not read through here: `execve`
/// maps them from their files ([`open_program`]), whatever their size.
const READ_FILE_LIMIT: u64 = 64 * 1024 * 1024;

/// Read a whole regular file, resolving `path` from `start` -- or from the
/// context's working directory -- and following symbolic links.
///
/// What the kernel reads whole from a path: a native program `devmgr`
/// starts, a manifest, and the files the boot checks compare. One function
/// rather than a loop in each, so they cannot disagree about what a path
/// names or which files may be read whole.
///
/// A file that shrinks while it is read comes back as the bytes that were
/// there; one that grows comes back at the size it had when it was opened.
///
/// # Errors
///
/// What the path walk refuses; `EISDIR` for a directory and `EACCES` for any
/// other file that is not a regular one, which is what `execve` reports;
/// `EFBIG` past [`READ_FILE_LIMIT`]; `ENOMEM` if memory cannot hold it.
pub(crate) fn read_file(
    ctx: &Context,
    start: Option<&Location>,
    path: &[u8],
) -> Result<Vec<u8>, Errno> {
    let at = namespace().resolve(ctx, start, path, true)?;
    let buffer = read_location(at)?;
    let mut contents = Vec::new();
    contents
        .try_reserve_exact(buffer.len())
        .map_err(|_| Errno::ENOMEM)?;
    contents.extend_from_slice(&buffer);
    Ok(contents)
}

/// Read a whole regular file `name` beneath the directory `dir`, following
/// no symbolic link on the way from `dir` to it: `openat2`'s
/// `RESOLVE_NO_SYMLINKS`, which Ferrix has no call for.
///
/// The read for any name a user or a command line had a hand in: anything
/// the kernel reads whole from a name it did not choose itself should read
/// it through here, beneath the one directory it may come from, rather than
/// through [`read_file`], which follows links anywhere.
///
/// What the display core reads `drm.edid_firmware`'s file with. The name has
/// already been refused if it is absolute or climbs through `..`
/// (`ferrix_displayctl::edid::confined`), so a walk one component at a time
/// that never follows a link cannot leave `dir`: a link planted under
/// `/lib/firmware` that leads to `/etc/shadow` is `ELOOP`, and what every
/// program that opens the card can read stays a file that is there. `dir`
/// itself is resolved as any path is.
///
/// # Errors
///
/// `ELOOP` for a symbolic link anywhere after `dir`; `EINVAL` for an empty
/// or absolute name or a `..` component; otherwise [`read_file`]'s.
pub(crate) fn read_file_beneath(ctx: &Context, dir: &[u8], name: &[u8]) -> Result<Vec<u8>, Errno> {
    if name.first() == Some(&b'/') {
        return Err(Errno::EINVAL);
    }
    let ns = namespace();
    let mut at = ns.resolve(ctx, None, dir, true)?;
    let mut any = false;
    for component in name
        .split(|&byte| byte == b'/')
        .filter(|part| !part.is_empty())
    {
        if component == b".." {
            return Err(Errno::EINVAL);
        }
        at = ns.resolve(ctx, Some(&at), component, false)?;
        if ns.stat(&at)?.metadata.kind == FileType::Symlink {
            return Err(Errno::ELOOP);
        }
        any = true;
    }
    if !any {
        return Err(Errno::EINVAL);
    }
    let buffer = read_location(at)?;
    let mut contents = Vec::new();
    contents
        .try_reserve_exact(buffer.len())
        .map_err(|_| Errno::ENOMEM)?;
    contents.extend_from_slice(&buffer);
    Ok(contents)
}

/// Open a program: the file, with its headers read and nothing else, and the
/// absolute path of the file, symbolic links resolved.
///
/// Not [`read_file`]: a program is mapped from its file rather than read
/// whole (`syscall/load.rs`), so it may be any size, and costs its headers to
/// start.
///
/// The path is what `/proc/<pid>/exe` reports, and glibc's static startup
/// reads it back and asserts it is absolute. Taken from the location that was
/// opened rather than by resolving the string again, so the two cannot name
/// different files if the tree changes in between.
///
/// # Errors
///
/// What the path walk refuses; `EISDIR` for a directory and `EACCES` for any
/// other file that is not a regular one, and for a regular file the context
/// may not execute; and whatever opening it or reading its headers refuses.
pub fn open_program(
    ctx: &Context,
    start: Option<&Location>,
    path: &[u8],
) -> Result<(ProgramFile, Vec<u8>, SetIds), Errno> {
    let ns = namespace();
    let at = ns.resolve(ctx, start, path, true)?;
    let metadata = ns.stat(&at)?.metadata;
    match metadata.kind {
        FileType::Regular => ctx.who.require(&metadata, MAY_EXEC)?,
        FileType::Directory => return Err(Errno::EISDIR),
        _ => return Err(Errno::EACCES),
    }
    // Linux's `do_open_execat`: nothing on a `noexec` mount runs -- the
    // program, its `#!` interpreter, or its dynamic linker, all of which
    // come through here.
    if at.mount.no_exec() {
        return Err(Errno::EACCES);
    }
    let exe = ns.path_of(&at, &ctx.root);
    let set_ids = set_ids_on(&at, &metadata);
    let flags = OpenFlags {
        read: true,
        ..OpenFlags::default()
    };
    let file = ProgramFile::open(OpenFile::new(at, &flags)?)?;
    Ok((file, exe, set_ids))
}

/// The ids a program takes on when it runs: its owner where the file is
/// set-user-id, its group where it is set-group-id.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SetIds {
    /// The effective user id the program starts with, if any.
    pub uid: Option<u32>,
    /// The effective group id, if any.
    pub gid: Option<u32>,
}

impl SetIds {
    /// What an image from no file carries: nothing.
    pub const NONE: SetIds = SetIds {
        uid: None,
        gid: None,
    };
}

/// [`SetIds`] from a file's mode, as `bprm_fill_uid` reads it.
///
/// The set-group-id bit counts only where the group may execute; without that
/// it means mandatory locking, which is not a privilege to take on.
pub(crate) fn set_ids_of(metadata: &ferrix_vfs::Metadata) -> SetIds {
    SetIds {
        uid: (metadata.permissions & 0o4000 != 0).then_some(metadata.uid),
        gid: (metadata.permissions & 0o2010 == 0o2010).then_some(metadata.gid),
    }
}

/// [`set_ids_of`] for the file at `at`: nothing on a `nosuid` mount, as
/// Linux's `mnt_may_suid` has it.
pub(crate) fn set_ids_on(at: &Location, metadata: &ferrix_vfs::Metadata) -> SetIds {
    if at.mount.no_set_id() {
        SetIds::NONE
    } else {
        set_ids_of(metadata)
    }
}

/// The whole of the regular file at `at`: the half of [`read_file`] after the
/// walk, with every one of its refusals.
fn read_location(at: Location) -> Result<vmap::Buffer, Errno> {
    let metadata = namespace().stat(&at)?.metadata;
    match metadata.kind {
        FileType::Regular => {}
        FileType::Directory => return Err(Errno::EISDIR),
        _ => return Err(Errno::EACCES),
    }
    if metadata.size > READ_FILE_LIMIT {
        return Err(Errno::EFBIG);
    }
    let len = usize::try_from(metadata.size).map_err(|_| Errno::EFBIG)?;

    let flags = OpenFlags {
        read: true,
        ..OpenFlags::default()
    };
    let file = OpenFile::new(at, &flags)?;
    let mut contents = vmap::Buffer::zeroed(len).map_err(|_| Errno::ENOMEM)?;
    let mut done = 0;
    while done < len {
        let slot = contents.get_mut(done..).ok_or(Errno::EIO)?;
        let count = file.read(slot)?;
        if count == 0 {
            break;
        }
        done += count;
    }
    contents.truncate(done);
    Ok(contents)
}

/// See [`clock`].
#[derive(Debug)]
struct RealtimeClock;

impl Clock for RealtimeClock {
    fn now(&self) -> Timespec {
        let nanos = time::realtime_nanos();
        Timespec {
            tv_sec: i64::try_from(nanos / NANOS).unwrap_or(i64::MAX),
            tv_nsec: i64::try_from(nanos % NANOS).unwrap_or(0),
        }
    }
}

/// What building the root found.
#[derive(Debug, Clone, Copy)]
pub struct Report {
    /// The archive's size, if the loader handed one over.
    pub initramfs_bytes: Option<u64>,
    /// What unpacking it made.
    pub unpacked: Option<Unpacked>,
}

/// Why the root could not be built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InitError {
    /// The loader described an archive the direct map does not cover.
    OutsideDirectMap,
    /// The archive did not unpack.
    Unpack(UnpackError),
    /// `/tmp` could not be made or mounted.
    Tmp(Errno),
    /// A kernel filesystem could not be mounted on the directory named.
    Mount(&'static str, Errno),
    /// Pid 1's inputs were unpacked into the root, where a program could
    /// open them, when the unpacker must leave them in the archive
    /// (SAFETY-MANUAL AoU-24).
    InputsUnpacked,
}

impl fmt::Display for InitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InitError::OutsideDirectMap => f.write_str("the initramfs is outside the direct map"),
            InitError::Unpack(why) => write!(f, "the initramfs did not unpack: {why}"),
            InitError::Tmp(errno) => write!(f, "/tmp could not be mounted: errno {}", errno.0),
            InitError::Mount(at, errno) => {
                write!(f, "{at} could not be mounted: errno {}", errno.0)
            }
            InitError::InputsUnpacked => {
                f.write_str("pid 1's inputs were unpacked into the root: /.ferrix exists")
            }
        }
    }
}

impl InitError {
    /// Whether the root ran out of memory: tmpfs answers a write it has no
    /// frame for with `ENOSPC`, as Linux's does, so an unpack that stops there
    /// stopped for want of memory and says so (ledger 10111 C2, 10128 Y7).
    pub fn for_want_of_memory(&self) -> bool {
        matches!(self, InitError::Unpack(UnpackError::Entry { errno, .. }) if *errno == Errno::ENOSPC)
            || matches!(self, InitError::Unpack(UnpackError::Unread(Errno::ENOMEM)))
    }
}

/// Reads an archive's bytes from an offset; `false` when they could not be, which is said
/// as `EIO`: the bytes are in memory already, so there is no other want.
pub type ReadArchive = Box<dyn Fn(usize, &mut [u8]) -> bool + Send>;

/// An archive nobody holds whole.
struct InParts {
    /// Its length.
    length: usize,
    /// How its bytes are read.
    read: ReadArchive,
}

impl initramfs::Source for InParts {
    fn length(&self) -> usize {
        self.length
    }

    fn read(&self, offset: usize, into: &mut [u8]) -> Result<(), Errno> {
        (self.read)(offset, into).then_some(()).ok_or(Errno::EIO)
    }
}

/// What [`init`] unpacks instead of the archive `mm::with_initrd` lends, which then holds
/// only what is read of it by name. linuxd's, for a root kept in memory.
static IN_PARTS: SpinLock<Option<InParts>> = SpinLock::new(None);

/// Linux's own image, which a starter in its place reads from the archive of a root kept in
/// memory (`docs/microkernel/NINIT.md` §3.7): no program of Linux's runs it, so that root
/// has none.
const STARTED_FROM_IT: &[u8] = b"sbin/linuxd";

/// Have [`init`] unpack an archive of `length` bytes that `read` reads, a piece at a time
/// (`docs/microkernel/K16.md` §4.7). Answers with what is read of it by name, pid 1's
/// inputs and the drivers' names, as an archive to lend; `None` when it cannot be read.
pub fn unpack_in_parts(length: usize, read: ReadArchive) -> Option<Vec<u8>> {
    let source = InParts { length, read };
    let by_name = initramfs::picked_from(&source, |name| {
        name == b"lib/drivers/MANIFEST" || name.starts_with(b".ferrix/")
    })
    .ok()?;
    *IN_PARTS.lock() = Some(source);
    Some(by_name)
}

/// Build the root: unpack the initramfs, if there is one, and mount `/tmp`
/// and the kernel's own filesystems.
///
/// Called once, from `kmain`, after the frame allocator and before anything
/// that opens a file.
///
/// # Errors
///
/// [`InitError`].
pub fn init(view: &BootView<'_>) -> Result<Report, InitError> {
    let ns = namespace();
    let ctx = ns.context();

    let mut report = Report {
        initramfs_bytes: None,
        unpacked: None,
    };
    if let Some(len) = mm::keep_initrd(view).map_err(|_| InitError::OutsideDirectMap)? {
        let unpacked = mm::with_initrd(|archive| {
            // Pid 1's inputs, which the unpack below leaves out of the root:
            // read where the archive is, through the interface init defines,
            // which keeps a copy of each.
            let _ = crate::init::set_inputs(initramfs::init_entries(archive).map(|entry| {
                crate::init::InputEntry {
                    name: entry.name,
                    regular: entry.regular,
                    directory: entry.directory,
                    links: entry.links,
                    data: entry.data,
                }
            }));
            let in_parts = IN_PARTS.lock().take();
            match in_parts {
                Some(source) => initramfs::unpack_from(ns, &ctx, &source, Some(STARTED_FROM_IT)),
                None => initramfs::unpack(ns, &ctx, archive),
            }
        })
        .ok_or(InitError::OutsideDirectMap)?;
        report.initramfs_bytes = Some(len);
        report.unpacked = Some(unpacked.map_err(InitError::Unpack)?);
        // AoU-24, checked on every boot: the unpacker left pid 1's inputs in
        // the archive. Fails closed: a root with a copy beside them is no root.
        if ns.resolve(&ctx, None, b"/.ferrix", false).is_ok() {
            return Err(InitError::InputsUnpacked);
        }
    } else {
        // No archive, no inputs: said once, so that init's own check finds
        // them taken and a second `set_inputs` refused.
        let _ = crate::init::set_inputs(core::iter::empty());
    }

    match ns.mkdir(&ctx, None, b"/tmp", 0o1777) {
        Ok(()) | Err(Errno::EEXIST) => {}
        Err(errno) => return Err(InitError::Tmp(errno)),
    }
    let tmp = ns
        .resolve(&ctx, None, b"/tmp", true)
        .map_err(InitError::Tmp)?;
    let _ = ns.mount(kernel_tmpfs(), &tmp).map_err(InitError::Tmp)?;
    let mounted = ns
        .resolve(&ctx, None, b"/tmp", true)
        .map_err(InitError::Tmp)?;
    // Sticky and writable by everyone, as every Unix `/tmp` is: a program
    // that checks the mode before trusting the directory is right to.
    let sticky = SetAttributes {
        permissions: Some(0o1777),
        ..SetAttributes::default()
    };
    ns.set_attributes(&mounted, &sticky)
        .map_err(InitError::Tmp)?;

    devfs::mount().map_err(|errno| InitError::Mount("/dev", errno))?;
    procfs::mount().map_err(|errno| InitError::Mount("/proc", errno))?;
    sysfs::mount().map_err(|errno| InitError::Mount("/sys", errno))?;

    // `/dev/shm`, where POSIX shared memory and named semaphores live. devfs
    // carries the directory and nothing else; the files are in a tmpfs mounted
    // over it, as a Linux init script mounts one there. It is mounted here
    // rather than left to an init program because there is not always one: a
    // static busybox, a compositor started as init, and the kernel's own
    // checks all expect the directory to work.
    let shm = ns
        .resolve(&ctx, None, b"/dev/shm", true)
        .map_err(|errno| InitError::Mount("/dev/shm", errno))?;
    let _ = ns
        .mount(kernel_tmpfs(), &shm)
        .map_err(|errno| InitError::Mount("/dev/shm", errno))?;
    let mounted = ns
        .resolve(&ctx, None, b"/dev/shm", true)
        .map_err(|errno| InitError::Mount("/dev/shm", errno))?;
    ns.set_attributes(&mounted, &sticky)
        .map_err(|errno| InitError::Mount("/dev/shm", errno))?;
    Ok(report)
}
