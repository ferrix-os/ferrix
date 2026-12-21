//! cgroupfs: the job tree, seen as cgroup v2 (`docs/CGROUPS.md` §3).
//!
//! Every directory is a job and every job beneath the root job is a
//! directory: one made by `mkdir` under its name, one native `job_create`
//! made as `job-<id>`. The job is the truth and this is a view of it, as
//! procfs is a view of processes, so nothing is stored here: each lookup asks
//! the job, and each file renders what the job says when it is opened.
//!
//! The text of every file, and how every write is read, is `ferrix-cgroupfs`'s,
//! where the host tests and the fuzzer reach it. What this module adds is the
//! kernel's half: which job, which process, which errno.
//!
//! # What is here, and what comes later
//!
//! The tree, `cgroup.procs` read and moves, `cgroup.kill`, `cgroup.events`
//! read and polled for `POLLPRI` (G3), the limits on depth and descendants,
//! and `cgroup.subtree_control` with three controllers to enable: `cpu`
//! (`cpu.weight`), `memory` (`memory.max`, `memory.current`,
//! `memory.events`) and `pids` (`pids.max`, `pids.current`, `pids.events`).
//! Each of their files reads and writes the job's quota (`object::quota`,
//! `FRU_RSA.1`), which a native job handle reaches as well. `cgroup.freeze`
//! reads `0` and refuses writes until F1.
//!
//! # Delegation (G4)
//!
//! Every directory and file has an owner, a group and a mode, which `chown`
//! and `chmod` change and a `mkdir` by someone other than root sets to its
//! maker, as kernfs does. They are kept on the job ([`Job::node`]), since a
//! directory here is made afresh at every lookup. A move by `cgroup.procs`
//! needs what Linux's cgroup v2 asks: write access to the target's
//! `cgroup.procs`, which the open checks, and to the `cgroup.procs` of the
//! common ancestor of where the process is and where it goes, checked here as
//! whoever opened the file. So a user given a subtree by `chown` moves its
//! processes within it and not out of it. `clone3`'s `CLONE_INTO_CGROUP`
//! asks the same, of the caller, through [`clone_target`]. The
//! no-internal-process rule is `ferrix-cgroupfs`'s and the job's.

use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::any::Any;

use ferrix_cgroupfs::controllers::{self, Controller, Set};
use ferrix_cgroupfs::files::{self, Kind};
use ferrix_cgroupfs::write::{self, Target};
use ferrix_cgroupfs::{Refusal, name, render};
use ferrix_linux_abi::errno::Errno;
use ferrix_native_abi::nr::NativeCall;
use ferrix_native_abi::rights::{Requested, Rights};
use ferrix_native_abi::status;
use ferrix_vfs::access::{Access, MAY_READ, MAY_WRITE};
use ferrix_vfs::{
    DirEntry, FIRST_CURSOR, FileSystem, FileType, Inode, Metadata, NewNode, OpenFile, Readiness,
    SetAttributes, StatFs, Timespec,
};

use crate::audit;
use crate::fs::{self, procfs};
use crate::hooks::Full;
use crate::object::Object;
use crate::object::job::{self, Job, JobError, NodeAttributes};
use crate::object::process::Host;
use crate::object::quota::{self, Counter, Mark, Resource};
use crate::sched::WaitQueue;
use crate::sync::SpinLock;
use crate::syscall::fd;
use crate::syscall::native;
use crate::syscall::process::{self, Process};
use crate::syscall::registry;

#[cfg(not(ferrix_load_built = "lift"))]
mod controllers_check;
#[cfg(not(ferrix_load_built = "lift"))]
mod cpu_check;
#[cfg(not(ferrix_load_built = "lift"))]
mod creator_check;
#[cfg(not(ferrix_load_built = "lift"))]
mod delegation_check;
#[cfg(not(ferrix_load_built = "lift"))]
mod events_check;
#[cfg(not(ferrix_load_built = "lift"))]
mod freeze_check;
#[cfg(not(ferrix_load_built = "lift"))]
mod io_check;
#[cfg(not(ferrix_load_built = "lift"))]
mod limits_check;
#[cfg(not(ferrix_load_built = "lift"))]
mod native_check;
#[cfg(not(ferrix_load_built = "lift"))]
mod oom_check;
#[cfg(not(ferrix_load_built = "lift"))]
mod reclaim_check;
#[cfg(not(ferrix_load_built = "lift"))]
mod sealed_check;

/// The result every operation here returns.
type Result<T> = core::result::Result<T, Errno>;

/// `CGROUP2_SUPER_MAGIC`, from `include/uapi/linux/magic.h`: how systemd
/// tells a cgroup v2 mount from a v1 one before trusting it.
const CGROUP2_SUPER_MAGIC: u64 = 0x6367_7270;

/// The controllers this kernel has built: `cpu`, `io`, `memory` and `pids`.
/// Three are over the job quotas; `io` is over what the disks' wrapper
/// counts (`fs::blkio`).
const BUILT: Set = Set::EMPTY
    .with(Controller::Cpu)
    .with(Controller::Io)
    .with(Controller::Memory)
    .with(Controller::Pids);

/// Where a directory's children begin in its cursor space, past its files.
const CHILD_CURSORS: u64 = 1 << 32;

/// A cgroupfs instance: a view of a subtree of the job tree -- the whole of it,
/// or, mounted by a process in a cgroup namespace, the namespace's.
#[derive(Debug)]
pub(crate) struct Cgroupfs {
    /// What every node shares.
    shared: Arc<Shared>,
    /// The cgroup its root directory is.
    root: Arc<Job>,
}

/// What every node of one instance shares.
#[derive(Debug)]
struct Shared {
    /// `st_dev`.
    device: u64,
    /// Every timestamp: when it was mounted.
    made: Timespec,
}

impl Cgroupfs {
    /// A cgroupfs over the root job, stamped with the time it was made.
    pub(crate) fn new() -> Cgroupfs {
        Cgroupfs::rooted_at(Arc::clone(job::root()))
    }

    /// A cgroupfs whose root directory is `root`: the root of a cgroup
    /// namespace, so that a process in it sees that cgroup as `/`.
    pub(crate) fn rooted_at(root: Arc<Job>) -> Cgroupfs {
        Cgroupfs {
            shared: Arc::new(Shared {
                device: fs::anonymous_device(),
                made: fs::clock().now(),
            }),
            root,
        }
    }
}

impl FileSystem for Cgroupfs {
    fn root(&self) -> Arc<dyn Inode> {
        Arc::new(Directory {
            job: Arc::clone(&self.root),
            shared: Arc::clone(&self.shared),
        })
    }

    fn name(&self) -> &'static str {
        "cgroup2"
    }

    fn device(&self) -> u64 {
        self.shared.device
    }

    fn statfs(&self) -> StatFs {
        StatFs {
            magic: CGROUP2_SUPER_MAGIC,
            block_size: 4096,
            name_max: 255,
            ..StatFs::default()
        }
    }
}

/// The errno Linux answers a refused write or name with.
fn errno(refusal: Refusal) -> Errno {
    match refusal {
        Refusal::Invalid => Errno::EINVAL,
        Refusal::Range => Errno::ERANGE,
        Refusal::NotSupported => Errno::EOPNOTSUPP,
        Refusal::TooLong => Errno::ENAMETOOLONG,
        Refusal::Busy => Errno::EBUSY,
    }
}

/// The errno Linux answers a move a job refused with.
fn move_errno(refused: JobError) -> Errno {
    match refused {
        // Linux's `cgroup_kn_lock_live` on a cgroup whose directory is gone.
        JobError::Removed => Errno::ENODEV,
        // `cgroup_migrate_vet_dst`.
        JobError::Internal => Errno::EBUSY,
        // A move is no way to change a criticality level (`docs/microkernel/K17.md`).
        JobError::OtherLevel => Errno::EPERM,
        JobError::NoMemory => Errno::ENOMEM,
        // A sealed job (`L.object.248`), which Linux has no counterpart of.
        JobError::Sealed => Errno::EPERM,
        // Sealed by the native `job_kill`, which Linux has no counterpart of.
        JobError::Killed
        | JobError::Exists
        | JobError::Missing
        | JobError::Busy
        | JobError::Limited => Errno::ENOENT,
    }
}

/// The identity the running process's permission checks are made as: its
/// filesystem ids and groups, or root's for the kernel's own checks.
fn caller_access() -> Access {
    process::current().map_or_else(Access::root, |caller| access_of(&caller))
}

/// The identity `process`'s permission checks are made as.
pub(crate) fn access_of(process: &Process) -> Access {
    process.with_credentials(|credentials| Access {
        uid: credentials.user.filesystem,
        gid: credentials.group.filesystem,
        groups: credentials.groups.clone(),
    })
}

/// The slot of `cgroup.procs` among a directory's nodes.
fn procs_slot() -> u64 {
    files::FILES
        .iter()
        .find(|file| file.kind == Kind::Procs)
        .map_or(0, |file| 1 + file_slot(file))
}

/// The inode number of a job's directory; its files follow it. A job's id is
/// never reused, so neither is a number.
fn ino(job: &Job, slot: u64) -> u64 {
    job.id().saturating_mul(32).saturating_add(slot)
}

/// The metadata of the node at `slot` of `job`'s directory -- 0 for the
/// directory itself, one past a file's place in [`files::FILES`] for a file --
/// with the owner, group and mode `chown` and `chmod` gave it, or root's and
/// `permissions` if neither did.
fn node_metadata(
    job: &Job,
    shared: &Shared,
    slot: u64,
    kind: FileType,
    permissions: u32,
) -> Metadata {
    let owned = job.node(slot).unwrap_or(NodeAttributes {
        uid: 0,
        gid: 0,
        permissions,
    });
    Metadata {
        ino: ino(job, slot),
        kind,
        permissions: owned.permissions,
        nlink: if kind == FileType::Directory { 2 } else { 1 },
        uid: owned.uid,
        gid: owned.gid,
        size: 0,
        rdev: 0,
        blocks: 0,
        block_size: 4096,
        atime: shared.made,
        mtime: shared.made,
        ctime: shared.made,
    }
}

/// Record `change`'s owner, group and mode for the node `before` describes,
/// as chown and chmod leave them. Times are accepted and not kept: every
/// time here is the mount's.
fn set_node(job: &Job, slot: u64, before: &Metadata, change: &SetAttributes) -> Result<()> {
    job.set_node(
        slot,
        NodeAttributes {
            uid: change.uid.unwrap_or(before.uid),
            gid: change.gid.unwrap_or(before.gid),
            permissions: change
                .permissions
                .map_or(before.permissions, |permissions| permissions & 0o7777),
        },
    )
    .map_err(|_| Errno::ENOMEM)
}

/// The metadata of `job`'s `cgroup.procs`, whose write permission is what a
/// move is judged by.
fn procs_metadata(job: &Job, shared: &Shared) -> Metadata {
    node_metadata(job, shared, procs_slot(), FileType::Regular, 0o644)
}

/// The files whose write permission decides who may set `job`'s own limits,
/// the ones native `job_set_limit` reaches: whether its controller is
/// enabled or not, each has its owner and mode, which a delegation by
/// `chown` leaves root's.
const LIMIT_FILES: [Kind; 3] = [Kind::MemoryMax, Kind::PidsMax, Kind::CpuWeight];

/// The metadata of each of `job`'s [`LIMIT_FILES`].
fn limit_metadata(job: &Job, shared: &Shared) -> impl Iterator<Item = Metadata> {
    files::FILES
        .iter()
        .filter(|file| LIMIT_FILES.contains(&file.kind))
        .map(|file| {
            node_metadata(
                job,
                shared,
                1 + file_slot(file),
                FileType::Regular,
                u32::from(file.mode()),
            )
        })
}

/// Whether `who` may move a process from `from` to `to`, as Linux's
/// `cgroup_attach_permissions` decides for cgroup v2: write access to the
/// `cgroup.procs` of the nearest job containing both, and a destination the
/// no-internal-process rule allows. Write access to the destination's own
/// `cgroup.procs` is the caller's to have checked: the open of the file, or
/// [`clone_target`].
///
/// Linux's cgroup v1 also asked that the writer's effective uid match the
/// process's; v2 dropped that, the common ancestor being the delegation
/// boundary, and so does this.
fn attach_permissions(who: &Access, from: &Arc<Job>, to: &Arc<Job>, shared: &Shared) -> Result<()> {
    let mut common = Some(Arc::clone(from));
    while let Some(at) = common.take_if(|at| !at.contains(to)) {
        common = at.parent().cloned();
    }
    match common {
        Some(common) => who.require(&procs_metadata(&common, shared), MAY_WRITE)?,
        // Two trees with nothing above both: only a boot check's own jobs.
        None if who.privileged() => {}
        None => return Err(Errno::EACCES),
    }
    // Never into a subtree a supervisor watches (`docs/microkernel/K4.md`
    // §11 (2)): its supervisor would gain control of a process its holder
    // never made. No cgroup job can hold a channel -- their handles carry no
    // `SUPERVISE` -- so this is defence in depth, held by a check that forges
    // one.
    if crate::object::exception::job_supervised(to) {
        return Err(Errno::EBUSY);
    }
    to.admits().map_err(move_errno)
}

/// The job `clone3`'s `CLONE_INTO_CGROUP` starts a child of `parent` in: the
/// cgroupfs directory `file` is open on, if `parent`, whose job is `from`,
/// may put a process there. Linux's `cgroup_css_set_fork`, in its order.
///
/// # Errors
///
/// `EBADF` for a file that is not a cgroup directory -- a file inside one
/// included, as `cgroup_get_from_file` refuses it; `ENODEV` for one `rmdir`
/// removed; `EACCES` without write access to its `cgroup.procs` or the
/// common ancestor's; `EBUSY` for the no-internal-process rule.
pub(crate) fn clone_target(file: &OpenFile, parent: &Process, from: &Arc<Job>) -> Result<Arc<Job>> {
    let directory = Arc::clone(file.inode())
        .into_any()
        .downcast::<Directory>()
        .map_err(|_| Errno::EBADF)?;
    let to = &directory.job;
    if to.is_removed() {
        return Err(Errno::ENODEV);
    }
    // Linux's `cgroup_attach_permissions`: a cloner in a cgroup namespace
    // starts a child only inside its root.
    if !visible_in(&parent.nsproxy().cgroup, &[from, to]) {
        return Err(Errno::ENOENT);
    }
    let who = access_of(parent);
    who.require(&procs_metadata(to, &directory.shared), MAY_WRITE)?;
    attach_permissions(&who, from, to, &directory.shared)?;
    Ok(Arc::clone(to))
}

/// The job behind the cgroupfs directory `file` is open on, `O_PATH` or not,
/// with the metadata of that directory's `cgroup.procs`, by whose permissions
/// native `job_for_cgroup` decides what a handle to it may do
/// (`docs/CGROUPS.md` §5). `None` for a file that is not a cgroup directory,
/// a file inside one included, as [`clone_target`] refuses it.
pub(crate) fn directory_job(file: &OpenFile) -> Option<(Arc<Job>, Metadata)> {
    let directory = directory_of(file)?;
    let procs = procs_metadata(&directory.job, &directory.shared);
    Some((Arc::clone(&directory.job), procs))
}

/// The cgroupfs directory `file` is open on.
fn directory_of(file: &OpenFile) -> Option<Arc<Directory>> {
    Arc::clone(file.inode())
        .into_any()
        .downcast::<Directory>()
        .ok()
}

/// Answer native `job_for_cgroup` from here: the native ABI is the item's,
/// and names no filesystem, so cgroupfs registers into it. Called once from
/// `fs::install`.
///
/// # Errors
///
/// [`Full`] when the item has no room for the registration.
pub(crate) fn install() -> core::result::Result<(), Full> {
    native::serve(NativeCall::JobForCgroup, job_for_cgroup)
}

/// `job_for_cgroup`: a handle to the job behind a cgroupfs directory, with
/// the rights the caller's access to its `cgroup.procs` allows
/// (`docs/CGROUPS.md` §5): `WAIT` to read it, `MANAGE` as well to write it,
/// and `DUPLICATE` and `TRANSFER` with either, so a service manager can hand
/// the handle on. `SET_LIMIT` only with `MANAGE`, and only to whoever may
/// also write every one of its [`LIMIT_FILES`]: a user a cgroup was
/// delegated to by `chown` may fill and kill it, and not raise its own
/// limits. It is judged as the caller, whoever opened the descriptor,
/// since what is made is a new capability and not a use of the open file.
///
/// One way only: nothing names a cgroup's path from a job handle, because a
/// handle is a capability and a path is not.
pub(crate) fn job_for_cgroup(caller: &dyn Host, registers: &[u64; 6]) -> Result<usize> {
    let [dirfd, rights, ..] = *registers;
    let process = process::of_host(caller).ok_or(status::BAD_HANDLE)?;
    let requested = Requested::from_register(rights).ok_or(status::INVALID_ARGS)?;
    let file = fd::file(process, fd::arg(dirfd)).map_err(|_| status::BAD_HANDLE)?;
    let directory = directory_of(&file).ok_or(status::WRONG_TYPE)?;
    drop(file);
    let job = Arc::clone(&directory.job);
    if job.is_removed() {
        return Err(status::BAD_STATE);
    }
    let procs = procs_metadata(&job, &directory.shared);
    let who = access_of(process);
    let passed = Rights::DUPLICATE | Rights::TRANSFER;
    // A descriptor kept from before a cgroup namespace was entered names a
    // cgroup outside its root: no write rights over it, as a write is refused.
    let inside = visible_in(&process.nsproxy().cgroup, &[&job]);
    let allowed = if inside && who.permitted(&procs, MAY_WRITE) {
        let limits = limit_metadata(&job, &directory.shared)
            .all(|metadata| who.permitted(&metadata, MAY_WRITE));
        let managed = passed | Rights::WAIT | Rights::MANAGE;
        if limits {
            managed | Rights::SET_LIMIT
        } else {
            managed
        }
    } else if who.permitted(&procs, MAY_READ) {
        passed | Rights::WAIT
    } else {
        return Err(status::ACCESS_DENIED);
    };
    let granted = requested.resolve(allowed).ok_or(status::ACCESS_DENIED)?;
    // A cgroup above the caller's level is no way to a handle to it
    // (`docs/microkernel/K17.md` rule a).
    if job.level() > caller.core().exit().level() {
        return Err(status::ACCESS_DENIED);
    }
    native::insert_new(caller.core(), Object::Job(job), granted)
}

/// A job's directory.
#[derive(Debug)]
struct Directory {
    /// The job.
    job: Arc<Job>,
    /// The instance's device and timestamps.
    shared: Arc<Shared>,
}

impl Directory {
    /// The child job shown as `name`, if there is one.
    ///
    /// With no memory to list the children, there is none: the lookup is
    /// answered as `ENOENT` rather than stopping the machine.
    fn child(&self, name: &[u8]) -> Option<Arc<Job>> {
        self.job.children().ok()?.into_iter().find(|child| {
            child
                .display_name()
                .is_ok_and(|shown| shown.as_bytes() == name)
        })
    }

    /// Whether this is the root of the tree cgroupfs shows.
    fn is_root(&self) -> bool {
        self.job.is_root()
    }
}

impl Inode for Directory {
    fn metadata(&self) -> Metadata {
        node_metadata(&self.job, &self.shared, 0, FileType::Directory, 0o755)
    }

    fn into_any(self: Arc<Self>) -> Arc<dyn Any + Send + Sync> {
        self
    }

    /// `chown` and `chmod` of the directory alone, as kernfs keeps them per
    /// node: delegating a subtree is a `chown` of the directory and of the
    /// files the delegate is to write (`cgroup.procs`, `cgroup.threads`,
    /// `cgroup.subtree_control`). The namespace has already checked the
    /// change is the caller's to make.
    fn set_attributes(&self, change: &SetAttributes) -> Result<()> {
        set_node(&self.job, 0, &self.metadata(), change)
    }

    /// Asked afresh on every walk: a native `job_create` adds a directory,
    /// and a job going away takes one, without the VFS seeing either.
    fn caches_lookups(&self) -> bool {
        false
    }

    fn lookup(&self, name: &[u8]) -> Result<Arc<dyn Inode>> {
        if let Some(file) = files::named(name, self.is_root(), offered(&self.job)) {
            return Ok(Arc::new(Interface {
                job: Arc::clone(&self.job),
                file,
                shared: Arc::clone(&self.shared),
            }));
        }
        let child = self.child(name).ok_or(Errno::ENOENT)?;
        Ok(Arc::new(Directory {
            job: child,
            shared: Arc::clone(&self.shared),
        }))
    }

    /// `mkdir`: a new named job. Anything else is refused, as kernfs refuses
    /// a file made in a cgroup directory.
    fn create(&self, name: &[u8], node: NewNode<'_>, permissions: u32) -> Result<Arc<dyn Inode>> {
        if node != NewNode::Directory {
            return Err(Errno::EACCES);
        }
        name::check(name).map_err(errno)?;
        if files::named(name, self.is_root(), offered(&self.job)).is_some()
            || self.child(name).is_some()
        {
            return Err(Errno::EEXIST);
        }
        let text = core::str::from_utf8(name).map_err(|_| Errno::EINVAL)?;
        // A reserved subtree is not the Linux partition's to fill
        // (`docs/microkernel/K12.md` §2.6, ledger 2550 (2)).
        if self.job.draws_from() != crate::mm::NO_RESERVATION {
            return Err(Errno::EBUSY);
        }
        // A cgroup made in a directory someone other than root may write is
        // a delegatee's own, and its refusals are charged to the audit
        // budget above it rather than starting one of their own.
        let here = self.metadata();
        let budget = if here.uid != 0 || here.permissions & 0o022 != 0 {
            job::Budget::Parents
        } else {
            job::Budget::Own
        };
        let child = self
            .job
            .new_named_child(text, budget)
            .map_err(|refused| match refused {
                JobError::Exists => Errno::EEXIST,
                JobError::Limited => Errno::EAGAIN,
                JobError::Removed => Errno::ENODEV,
                JobError::NoMemory => Errno::ENOMEM,
                JobError::Killed
                | JobError::Missing
                | JobError::Busy
                | JobError::Internal
                | JobError::OtherLevel
                | JobError::Sealed => Errno::ENOENT,
            })?;
        own_new(&child, permissions)?;
        Ok(Arc::new(Directory {
            job: child,
            shared: Arc::clone(&self.shared),
        }))
    }

    /// `rmdir`: only an empty named job. An anonymous one is held by the
    /// handles of whoever made it, and goes when they do.
    fn rmdir(&self, name: &[u8]) -> Result<()> {
        let text = core::str::from_utf8(name).map_err(|_| Errno::ENOENT)?;
        match self.job.remove_named_child(text) {
            Ok(_removed) => Ok(()),
            Err(JobError::Missing) if self.child(name).is_some() => Err(Errno::EBUSY),
            Err(JobError::Missing) => Err(Errno::ENOENT),
            Err(_) => Err(Errno::EBUSY),
        }
    }

    fn read_dir(&self, cursor: u64, emit: &mut dyn FnMut(DirEntry<'_>) -> bool) -> Result<()> {
        let root = self.is_root();
        let first = usize::try_from(cursor.saturating_sub(FIRST_CURSOR)).unwrap_or(usize::MAX);
        if cursor < CHILD_CURSORS {
            for (index, file) in files::of(root, offered(&self.job)).enumerate().skip(first) {
                let accepted = emit(DirEntry {
                    ino: ino(&self.job, 1 + file_slot(file)),
                    kind: FileType::Regular,
                    name: file.name.as_bytes(),
                    next: FIRST_CURSOR.saturating_add(index as u64 + 1),
                });
                if !accepted {
                    return Ok(());
                }
            }
        }
        // Children in id order, resumed by id, so a child made or removed
        // between two reads neither repeats nor hides another.
        let from = cursor.saturating_sub(CHILD_CURSORS);
        let mut children = self.job.children().map_err(|_| Errno::ENOMEM)?;
        children.sort_unstable_by_key(|child| child.id());
        for child in children.iter().filter(|child| child.id() >= from) {
            let name = child.display_name().map_err(|_| Errno::ENOMEM)?;
            let accepted = emit(DirEntry {
                ino: ino(child, 0),
                kind: FileType::Directory,
                name: name.as_bytes(),
                next: CHILD_CURSORS.saturating_add(child.id()).saturating_add(1),
            });
            if !accepted {
                break;
            }
        }
        Ok(())
    }
}

/// Give a job `mkdir` just made its maker's ownership, as Linux's
/// `cgroup_kn_set_ugid` does for the directory and every file in it: the
/// maker's filesystem ids, unless both are root's, which every node has
/// anyway. The directory takes the mode `mkdir` asked for, as kernfs gives
/// it.
fn own_new(job: &Job, permissions: u32) -> Result<()> {
    let who = caller_access();
    let root = who.uid == 0 && who.gid == 0;
    if permissions & 0o7777 != 0o755 || !root {
        job.set_node(
            0,
            NodeAttributes {
                uid: who.uid,
                gid: who.gid,
                permissions: permissions & 0o7777,
            },
        )
        .map_err(|_| Errno::ENOMEM)?;
    }
    if root {
        return Ok(());
    }
    for file in files::FILES {
        job.set_node(
            1 + file_slot(file),
            NodeAttributes {
                uid: who.uid,
                gid: who.gid,
                permissions: u32::from(file.mode()),
            },
        )
        .map_err(|_| Errno::ENOMEM)?;
    }
    Ok(())
}

/// A file's place in [`files::FILES`], which its inode number, and where its
/// owner is kept, are made from.
///
/// Found by its kind, which is one per file, and not by address: `FILES` is a
/// `const`, so the table `files::named` hands out a reference into need not
/// be the one this crate's copy of it is, and a comparison of addresses found
/// no file at all, giving every file the same inode number.
fn file_slot(file: &files::File) -> u64 {
    files::FILES
        .iter()
        .position(|each| each.kind == file.kind)
        .map_or(0, |at| at as u64)
}

/// One interface file of one job.
#[derive(Debug)]
struct Interface {
    /// The job it is a file of.
    job: Arc<Job>,
    /// Which file.
    file: &'static files::File,
    /// The instance's device and timestamps.
    shared: Arc<Shared>,
}

impl Interface {
    /// Its slot among its directory's nodes.
    fn slot(&self) -> u64 {
        1 + file_slot(self.file)
    }
}

impl Inode for Interface {
    fn metadata(&self) -> Metadata {
        node_metadata(
            &self.job,
            &self.shared,
            self.slot(),
            FileType::Regular,
            u32::from(self.file.mode()),
        )
    }

    fn into_any(self: Arc<Self>) -> Arc<dyn Any + Send + Sync> {
        self
    }

    /// `chown` and `chmod` of this one file.
    fn set_attributes(&self, change: &SetAttributes) -> Result<()> {
        set_node(&self.job, self.slot(), &self.metadata(), change)
    }

    /// Accepted and ignored, as kernfs ignores the `O_TRUNC` a shell's `>`
    /// asks for.
    fn set_len(&self, _len: u64) -> Result<()> {
        Ok(())
    }

    /// The contents as they are now, and a writer for a file that takes
    /// writes. `cgroup.events` and `memory.events` are the exceptions: they
    /// are rendered when read, and polled, so an open of one is an
    /// [`EventsFile`].
    fn open(&self) -> Result<Option<Arc<dyn Inode>>> {
        let metadata = self.metadata();
        if matches!(self.file.kind, Kind::Events | Kind::MemoryEvents) {
            return Ok(Some(Arc::new(EventsFile {
                job: Arc::clone(&self.job),
                kind: self.file.kind,
                metadata,
                rendered: SpinLock::new(Rendered::default()),
            })));
        }
        let bytes = contents(&self.job, self.file.kind);
        let job = Arc::clone(&self.job);
        let kind = self.file.kind;
        // A move is judged as whoever opened the file, as Linux judges it
        // with the opener's credentials, so a descriptor handed to someone
        // else carries only what its opener could do.
        let writer: Option<procfs::Writer> = self.file.writable.then(|| {
            let opener = Writer {
                who: caller_access(),
                shared: Arc::clone(&self.shared),
                // The opener's, not the writer's: a descriptor opened outside
                // a cgroup namespace and handed in must not move a process
                // across its root (Linux's CVE-2021-4197).
                ns: crate::syscall::nsproxy::acting().cgroup,
            };
            Box::new(move |data: &[u8]| write_to(&job, kind, data, &opener)) as procfs::Writer
        });
        procfs::snapshot(metadata, bytes, writer, Errno::EACCES).map(Some)
    }
}

/// One open of a `cgroup.events` or a `memory.events` (`docs/CGROUPS.md`
/// §4): what it says, rendered afresh by every read from its start, and
/// `POLLPRI` from a change until it is read that way again.
///
/// That is kernfs's `kernfs_generic_poll`. The job's event queue is woken at
/// every flip of populated -- its memory event queue at every OOM and OOM
/// kill counted in it -- and its wake count is the change counter: a read
/// from the start records the count it rendered at, and the file reports
/// priority (with `POLLERR`, as Linux does) while the count has moved since.
/// An open file not yet read reports it too, as on Linux, where the open
/// node's counter starts one ahead of a new open file's.
#[derive(Debug)]
struct EventsFile {
    /// The job it reports on.
    job: Arc<Job>,
    /// Which of the two files.
    kind: Kind,
    /// What `stat` reports, less the size, which is the last rendering's.
    metadata: Metadata,
    /// The last rendering.
    rendered: SpinLock<Rendered>,
}

/// What an [`EventsFile`] last rendered, and when.
#[derive(Debug, Default)]
struct Rendered {
    /// The text.
    bytes: Vec<u8>,
    /// The job's wake count read just before it was rendered, or `None`
    /// before the first read.
    seen: Option<u64>,
}

impl EventsFile {
    /// The queue woken at every change of what it says.
    fn queue(&self) -> &Arc<WaitQueue> {
        if self.kind == Kind::MemoryEvents {
            self.job.memory_events()
        } else {
            self.job.events()
        }
    }

    /// Whether the job has changed since the last rendering.
    fn changed(&self) -> bool {
        self.rendered.lock().seen != Some(self.queue().wakes())
    }
}

impl Inode for EventsFile {
    fn metadata(&self) -> Metadata {
        Metadata {
            size: self.rendered.lock().bytes.len() as u64,
            ..self.metadata
        }
    }

    fn into_any(self: Arc<Self>) -> Arc<dyn Any + Send + Sync> {
        self
    }

    /// A read from the start renders the file again, as a `seq_file` does
    /// after `lseek` to 0, and that is what clears `POLLPRI`; a read further
    /// on continues the last rendering.
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize> {
        if offset == 0 {
            // The count before the text: a flip in between leaves the count
            // ahead of what was rendered, and the file still reporting.
            let seen = self.queue().wakes();
            let bytes = contents(&self.job, self.kind);
            *self.rendered.lock() = Rendered {
                bytes,
                seen: Some(seen),
            };
        }
        let rendered = self.rendered.lock();
        let start = usize::try_from(offset).unwrap_or(usize::MAX);
        let rest = rendered.bytes.get(start..).unwrap_or_default();
        let count = rest.len().min(buf.len());
        let (Some(to), Some(from)) = (buf.get_mut(..count), rest.get(..count)) else {
            return Ok(0);
        };
        to.copy_from_slice(from);
        Ok(count)
    }

    fn write_at(&self, _offset: u64, _data: &[u8], _append: bool) -> Result<(usize, u64)> {
        Err(Errno::EACCES)
    }

    /// Always readable, as kernfs's `DEFAULT_POLLMASK` is, and `POLLPRI`
    /// with `POLLERR` while the job has changed since the last rendering.
    fn poll(&self) -> Readiness {
        let changed = self.changed();
        Readiness {
            error: changed,
            priority: changed,
            ..Readiness::ALWAYS
        }
    }

    fn poll_changes(&self) -> Option<u64> {
        Some(self.queue().wakes())
    }

    /// The job's event queue, which every flip wakes, or its memory event
    /// queue, which every OOM and OOM kill counted in it wakes.
    fn poll_queues(&self, visit: &mut dyn FnMut(ferrix_vfs::WakeSource)) -> bool {
        visit(fs::wake::shared(self.queue()));
        true
    }

    /// The same queues, and the same answer, for its whole life.
    fn poll_queues_fixed(&self) -> bool {
        true
    }
}

/// The thread ids in `cgroup.threads`, as the reader's namespace numbers them.
fn thread_names(job: &Arc<Job>) -> Vec<u32> {
    let reader = crate::syscall::userns::acting();
    let ns = reader
        .as_ref()
        .and_then(|reader| reader.numbers())
        .map(|numbers| Arc::clone(numbers.namespace()));
    let mut tids: Vec<u32> = members_processes(job)
        .iter()
        .flat_map(|process| {
            procfs::thread_ids(process)
                .into_iter()
                .map(|tid| crate::syscall::pidns::thread_name_in(ns.as_ref(), process, tid))
                .collect::<Vec<u32>>()
        })
        .filter(|&tid| tid != 0)
        .collect();
    tids.sort_unstable();
    tids
}

/// `cpu.stat` of `job`.
fn render_cpu_stat(out: &mut Vec<u8>, job: &Arc<Job>) {
    // Whoever runs without a tick has not been charged for it yet.
    crate::sched::charge_running();
    let (user, system) = job.cpu_times();
    ferrix_cgroupfs::cpu::render_stat(
        out,
        ferrix_cgroupfs::cpu::Stat {
            usage: (user / 1000).saturating_add(system / 1000),
            user: user / 1000,
            system: system / 1000,
            periods: job.counted(Counter::Periods),
            throttled: job.counted(Counter::Throttled),
            throttled_us: job.counted(Counter::ThrottledNs) / 1000,
            bursts: job.counted(Counter::Bursts),
            burst_us: job.counted(Counter::BurstNs) / 1000,
        },
        offered(job).contains(Controller::Cpu),
    );
}

/// What a file of `job` says now.
fn contents(job: &Arc<Job>, kind: Kind) -> Vec<u8> {
    let mut out = Vec::new();
    match kind {
        Kind::Type => out.extend_from_slice(b"domain\n"),
        Kind::Procs => render::ids(&mut out, &members(job)),
        Kind::Threads => render::ids(&mut out, &thread_names(job)),
        Kind::Controllers => controllers::render(&mut out, offered(job)),
        Kind::SubtreeControl => controllers::render(&mut out, job.subtree_control()),
        Kind::Events => render::events(&mut out, job.is_populated(), job.frozen_seen()),
        Kind::MaxDescendants => render::limit(&mut out, job.limits().1),
        Kind::MaxDepth => render::limit(&mut out, job.limits().0),
        // With no memory to count them, as many as a count can say.
        Kind::Stat => render::stat(&mut out, job.descendants().unwrap_or(u32::MAX)),
        Kind::Freeze => out.extend_from_slice(if job.freeze_requested() {
            b"1\n"
        } else {
            b"0\n"
        }),
        Kind::Kill | Kind::MemoryReclaim => {}
        Kind::CpuWeight => render::number(&mut out, u64::from(shown_weight(job))),
        Kind::CpuIdle => render::number(&mut out, u64::from(job.cpu_idle())),
        Kind::CpuWeightNice => {
            let nice = ferrix_cgroupfs::cpu::nice_from_weight(shown_weight(job));
            out.extend_from_slice(alloc::format!("{nice}\n").as_bytes());
        }
        Kind::CpuMax => {
            let (quota, period) = job.bandwidth();
            ferrix_cgroupfs::cpu::render_max(
                &mut out,
                ferrix_cgroupfs::cpu::Max {
                    quota: (quota != quota::UNLIMITED).then_some(quota / 1000),
                    period: period / 1000,
                },
            );
        }
        Kind::CpuMaxBurst => render::number(&mut out, job.burst() / 1000),
        Kind::IoStat => {
            for (device, stat) in super::blkio::stats(job.quota_index()) {
                ferrix_cgroupfs::io::render_stat(&mut out, device, stat);
            }
        }
        Kind::IoMax => {
            for (device, limits) in super::blkio::limits(job.quota_index()) {
                ferrix_cgroupfs::io::render_max(&mut out, device, limits);
            }
        }
        Kind::IoWeight => {
            let slot = job.quota_index();
            ferrix_cgroupfs::io::render_weight(
                &mut out,
                super::blkio::default_weight(slot),
                &super::blkio::weights(slot),
            );
        }
        Kind::IoLatency => {
            for (device, micros) in super::blkio::latencies(job.quota_index()) {
                ferrix_cgroupfs::io::render_latency(&mut out, device, Some(micros));
            }
        }
        Kind::CpuStat => render_cpu_stat(&mut out, job),
        Kind::MemoryCurrent => render::number(&mut out, usage(job, Resource::Memory).used),
        Kind::MemoryMax => {
            let limit = usage(job, Resource::Memory).limit;
            render::max(&mut out, (limit != quota::UNLIMITED).then_some(limit));
        }
        Kind::MemoryHigh => render_mark(&mut out, job.mark(Mark::High), true),
        Kind::MemoryLow => render_mark(&mut out, job.mark(Mark::Low), false),
        Kind::MemoryMin => render_mark(&mut out, job.mark(Mark::Min), false),
        Kind::MemoryEvents => {
            let (oom, oom_kill) = job.oom_counts();
            render::memory_events(
                &mut out,
                render::MemoryEvents {
                    low: 0,
                    high: job.counted(Counter::High),
                    max: usage(job, Resource::Memory).refused,
                    oom,
                    oom_kill,
                },
            );
        }
        Kind::MemoryStat => render::memory_stat(&mut out, memory_stat(job)),
        Kind::PidsCurrent => render::number(&mut out, usage(job, Resource::Tasks).used),
        Kind::PidsMax => {
            let limit = usage(job, Resource::Tasks).limit;
            render::max(&mut out, (limit != quota::UNLIMITED).then_some(limit));
        }
        Kind::PidsEvents => render::pids_events(&mut out, usage(job, Resource::Tasks).refused),
    }
    out
}

/// A mark as `memory.high`, `memory.low` and `memory.min` print it: `max`
/// for none, else the number of bytes.
fn render_mark(out: &mut Vec<u8>, value: u64, max_is_none: bool) {
    if max_is_none {
        render::max(out, (value != quota::UNLIMITED).then_some(value));
    } else if value == quota::UNLIMITED {
        render::max(out, None);
    } else {
        render::number(out, value);
    }
}

/// What `memory.stat` says of `job`: the pages its programs hold in files'
/// caches counted by walking them, the kernel heap and the events by the
/// job's own counters.
fn memory_stat(job: &Job) -> render::MemoryStat {
    let (file, shmem) = match job.quota_index() {
        quota::NONE => (0, 0),
        slot => crate::user::cache::resident(slot),
    };
    let bytes = |pages: u64| pages.saturating_mul(ferrix_bootinfo::PAGE_SIZE);
    let kernel = usage(job, Resource::Kernel).used;
    let pagetables = usage(job, Resource::Tables).used;
    // What is left of its memory once the files' pages, the memory
    // filesystems', the heap and the page tables are counted: its programs'
    // own pages, System V shared memory and shared anonymous mappings (not in
    // the page cache; Linux counts them as `shmem`), and frames pinned for a
    // device. `pagetables` leaves out each space's root table, never charged.
    let anon = usage(job, Resource::Memory)
        .used
        .saturating_sub(bytes(file))
        .saturating_sub(bytes(shmem))
        .saturating_sub(kernel)
        .saturating_sub(pagetables);
    render::MemoryStat {
        anon,
        file: bytes(file),
        kernel,
        pagetables,
        shmem: bytes(shmem),
        pgscan: job.counted(Counter::Scanned),
        pgsteal: job.counted(Counter::Stolen),
        pgfault: job.counted(Counter::Faults),
        pgmajfault: job.counted(Counter::MajorFaults),
    }
}

/// What `job` holds of `resource`: nothing, and no limit, for the root,
/// which has no controller files anyway.
fn usage(job: &Job, resource: Resource) -> quota::Usage {
    job.usage(resource).unwrap_or(quota::Usage {
        used: 0,
        limit: quota::UNLIMITED,
        refused: 0,
    })
}

/// The live processes directly in `job`, not beneath it, in pid order.
///
/// None, with no memory to list them.
fn members_processes(job: &Arc<Job>) -> Vec<Arc<Process>> {
    registry::live()
        .unwrap_or_default()
        .into_iter()
        .filter(|process| Arc::ptr_eq(&process.job(), job) && !process.is_terminated())
        .collect()
}

/// Their pids, as the reading process's namespace numbers them: those it
/// cannot see are left out, in the order its numbers give.
fn members(job: &Arc<Job>) -> Vec<u32> {
    let reader = crate::syscall::userns::acting();
    let mut numbers: Vec<u32> = members_processes(job)
        .iter()
        .map(|process| {
            reader.as_ref().map_or(process.pid(), |reader| {
                crate::syscall::pidns::to_user(reader, process)
            })
        })
        .filter(|&number| number != 0)
        .collect();
    numbers.sort_unstable();
    numbers
}

/// What a job's `cgroup.controllers` lists: what its parent enables for
/// its children, or for the root, what is built.
fn offered(job: &Job) -> Set {
    job.parent()
        .map_or(BUILT, |parent| parent.subtree_control())
}

/// Who opened a file that takes writes, which a move is judged as.
struct Writer {
    /// The opener's identity.
    who: Access,
    /// The instance, for the metadata a permission is judged by.
    shared: Arc<Shared>,
    /// The opener's cgroup namespace, which a move is confined to.
    ns: Arc<crate::syscall::nsproxy::CgroupNamespace>,
}

/// Whether `ns` lets its holder see, and so move a process between, the
/// cgroups `jobs`: the first namespace sees all, another those at or under
/// its root.
fn visible_in(ns: &Arc<crate::syscall::nsproxy::CgroupNamespace>, jobs: &[&Arc<Job>]) -> bool {
    Arc::ptr_eq(ns, crate::syscall::nsproxy::initial_cgroup())
        || jobs.iter().all(|job| ns.root().contains(job))
}

/// The process writing, as the audit record's subject: the kernel when a
/// write comes from none.
fn writer() -> audit::Subject {
    process::current().map_or(audit::Subject::KERNEL, |process| {
        audit::Subject::of(process.core())
    })
}

/// Record the writer setting `job`'s limit on `resource` to `limit`.
fn limit_set(job: &Job, resource: Resource, limit: u64) {
    audit::limit_set(
        audit::CGROUP_LIMIT,
        writer(),
        job.id(),
        audit::resource_number(resource),
        limit,
    );
}

/// A pid written to `job`'s `cgroup.procs`: move that process in.
fn move_process(job: &Arc<Job>, data: &[u8], opener: &Writer) -> Result<()> {
    let target = write::parse_procs(data).map_err(errno)?;
    if job.is_removed() {
        return Err(Errno::ENODEV);
    }
    let process = match target {
        Target::Writer => process::current().ok_or(Errno::ESRCH)?,
        // A number in the writer's namespace, which must see it.
        Target::Pid(pid) => match crate::syscall::userns::acting() {
            Some(writer) => crate::syscall::pidns::find_in(&writer, pid),
            None => registry::find(pid),
        }
        .ok_or(Errno::ESRCH)?,
    };
    let left = process.job();
    // Linux's `cgroup_procs_write_permission`: a writer in a cgroup
    // namespace moves only between cgroups inside its own root, and
    // is told `ENOENT`, as if the rest of the tree were not there.
    if !visible_in(&opener.ns, &[&left, job]) {
        return Err(Errno::ENOENT);
    }
    attach_permissions(&opener.who, &left, job, &opener.shared)?;
    // Nothing from outside a reserved subtree moves into it
    // (`docs/microkernel/K12.md` §2.6, ledger 2550 (2)).
    if !job.admits_work_from(&left) {
        return Err(Errno::EBUSY);
    }
    // The move writes the process's freeze, which its threads read on their
    // way back to user mode: counted as a post from before that write until
    // `freeze_sync` has posted (`sched::work::audit`).
    let posting = crate::sched::work::posting();
    job.adopt(&process).map_err(move_errno)?;
    // Frozen with the cgroup it went into, thawed from the one it left; and
    // either may now be frozen, or no longer, as a whole.
    process.freeze_sync();
    drop(posting);
    settle_frozen(&left);
    settle_frozen(job);
    Ok(())
}

/// A write to `memory.high`, `memory.low` or `memory.min`.
fn set_mark(job: &Job, kind: Kind, data: &[u8]) -> Result<()> {
    let mark = match kind {
        Kind::MemoryHigh => Mark::High,
        Kind::MemoryLow => Mark::Low,
        _ => Mark::Min,
    };
    let value = write::parse_memory_max(data)
        .map_err(errno)?
        .map_or(quota::UNLIMITED, |bytes| {
            bytes - bytes % ferrix_bootinfo::PAGE_SIZE
        });
    // Not audited: the audit record names a limit that refuses charges, and
    // a mark refuses nothing.
    if !job.set_mark(mark, value) && job.usage(Resource::Memory).is_some() {
        // A `memory.high` above a reserved job (`L.object.223`).
        return Err(Errno::EBUSY);
    }
    Ok(())
}

/// A write to `memory.reclaim`: give back that many bytes, in whole pages
/// and rounded down, of the clean cache charged to `job` or beneath it, and
/// of the cached dentries and inodes nothing else holds, as
/// Linux's `memory_reclaim` does (`docs/CGROUPS.md` §10). The reclaim is the
/// one `memory.high` makes, so it never takes a sibling's pages and spares
/// what `memory.min` protects, and `memory.low`'s unless nothing else gives
/// (`user::cache::reclaim_asked`).
fn reclaim(job: &Job, data: &[u8]) -> Result<()> {
    let want = write::parse_reclaim(data)
        .map_err(errno)?
        .map_or(u64::MAX, |bytes| bytes / ferrix_bootinfo::PAGE_SIZE);
    let caller = process::current();
    let interrupted = || {
        caller
            .as_ref()
            .is_some_and(|process| process.signal_pending())
    };
    match crate::user::cache::reclaim_asked(job.quota_index(), want, &interrupted) {
        crate::user::cache::Asked::Given => Ok(()),
        crate::user::cache::Asked::Short => Err(Errno::EAGAIN),
        crate::user::cache::Asked::Interrupted => Err(Errno::EINTR),
    }
}

/// A write to `io.max`: a disk, then the limits to change on it.
fn set_io_max(job: &Job, data: &[u8]) -> Result<()> {
    let slot = job.quota_index();
    let ((major, minor), words) = ferrix_cgroupfs::io::parse_device(data).map_err(errno)?;
    if super::devfs::block_device(ferrix_vfs::initramfs::makedev(major, minor)).is_none() {
        return Err(Errno::ENODEV);
    }
    let held = super::blkio::limits_on(slot, (major, minor));
    let limits = ferrix_cgroupfs::io::parse_limits(words, held).map_err(errno)?;
    super::blkio::set_limits(slot, (major, minor), limits)
}

/// A write to `io.weight`: the cgroup's default, or its weight on one disk.
fn set_io_weight(job: &Job, data: &[u8]) -> Result<()> {
    use ferrix_cgroupfs::io::WeightWrite;
    let slot = job.quota_index();
    match ferrix_cgroupfs::io::parse_weight(data).map_err(errno)? {
        WeightWrite::Default(weight) => super::blkio::set_default_weight(slot, weight),
        WeightWrite::Device((major, minor), weight) => {
            if super::devfs::block_device(ferrix_vfs::initramfs::makedev(major, minor)).is_none() {
                return Err(Errno::ENODEV);
            }
            super::blkio::set_weight(slot, (major, minor), weight)
        }
    }
}

/// A write to `io.latency`: a disk, then its target.
fn set_io_latency(job: &Job, data: &[u8]) -> Result<()> {
    let slot = job.quota_index();
    let ((major, minor), words) = ferrix_cgroupfs::io::parse_device(data).map_err(errno)?;
    if super::devfs::block_device(ferrix_vfs::initramfs::makedev(major, minor)).is_none() {
        return Err(Errno::ENODEV);
    }
    let held = super::blkio::latency_on(slot, (major, minor));
    let target = ferrix_cgroupfs::io::parse_latency(words, held).map_err(errno)?;
    super::blkio::set_latency(slot, (major, minor), target)
}

/// A write to `cpu.max`.
fn set_cpu_max(job: &Job, data: &[u8]) -> Result<()> {
    let (_, period) = job.bandwidth();
    let max = ferrix_cgroupfs::cpu::parse_max(data, period / 1000).map_err(errno)?;
    if !ferrix_cgroupfs::cpu::burst_fits(max.quota, job.burst() / 1000) {
        return Err(Errno::EINVAL);
    }
    let runtime = max.quota.map_or(quota::UNLIMITED, |us| us * 1000);
    if job.set_bandwidth(runtime, max.period * 1000) {
        // Tasks of the job already running alone on a processor are cut by
        // a timer nothing has armed yet.
        crate::sched::rearm_timers();
        audit::limit_set(
            audit::CGROUP_LIMIT,
            writer(),
            job.id(),
            ferrix_audit::resource::CPU_MAX,
            max.quota.unwrap_or(u64::MAX),
        );
    }
    Ok(())
}

/// A write to `cpu.max.burst`: microseconds, no more than `cpu.max`'s quota
/// when there is one (`docs/CGROUPS.md` §12).
fn set_burst(job: &Job, data: &[u8]) -> Result<()> {
    let burst = ferrix_cgroupfs::cpu::parse_burst(data).map_err(errno)?;
    let (quota, _) = job.bandwidth();
    let quota = (quota != quota::UNLIMITED).then_some(quota / 1000);
    if !ferrix_cgroupfs::cpu::burst_fits(quota, burst) {
        return Err(Errno::EINVAL);
    }
    let _ = job.set_burst(burst * 1000);
    Ok(())
}

/// `job`'s `cpu.weight` as its files show it: with `cpu.idle` set, Linux's
/// `tg->shares` is the idle weight, which `cpu.weight` reads as 1.
fn shown_weight(job: &Job) -> u32 {
    if job.cpu_idle() {
        quota::MIN_WEIGHT
    } else {
        job.cpu_weight()
    }
}

/// A write to `cpu.idle`, as `sched_group_set_idle` makes it: the same value
/// again changes nothing, and a cgroup let off it is at `cpu.weight` 100
/// again, whatever it had before.
fn set_idle(job: &Job, data: &[u8]) -> Result<()> {
    let idle = ferrix_cgroupfs::cpu::parse_idle(data).map_err(errno)?;
    if idle == job.cpu_idle() {
        return Ok(());
    }
    let _ = job.set_cpu_idle(idle);
    if !idle && job.set_cpu_weight(quota::DEFAULT_WEIGHT) {
        // The weight changed as surely as a write of `cpu.weight` changes
        // it; `cpu.idle` itself is not audited, as `cpu.max.burst` is not.
        audit::limit_set(
            audit::CGROUP_LIMIT,
            writer(),
            job.id(),
            ferrix_audit::resource::CPU_WEIGHT,
            u64::from(quota::DEFAULT_WEIGHT),
        );
    }
    Ok(())
}

/// Set `job`'s `cpu.weight`, from either file that does, and record it.
/// `EINVAL` while its `cpu.idle` is set, as `sched_group_set_shares` refuses,
/// and `EINVAL` where the job takes no weight -- every job under
/// `schedule=windows`, which has no fair class to weigh (L.sched.169) -- so
/// a write the kernel refused is never answered as taken (F-153).
fn set_weight(job: &Job, weight: u32) -> Result<()> {
    if job.cpu_idle() {
        return Err(Errno::EINVAL);
    }
    if !job.set_cpu_weight(weight) {
        return Err(Errno::EINVAL);
    }
    audit::limit_set(
        audit::CGROUP_LIMIT,
        writer(),
        job.id(),
        ferrix_audit::resource::CPU_WEIGHT,
        u64::from(weight),
    );
    Ok(())
}

/// A write of `data` to a file of `job`, opened by `opener`.
fn write_to(job: &Arc<Job>, kind: Kind, data: &[u8], opener: &Writer) -> Result<usize> {
    match kind {
        Kind::Procs => move_process(job, data, opener)?,
        Kind::Kill => {
            write::parse_kill(data).map_err(errno)?;
            let ended = job.kill_members().map_err(|_| Errno::ENOMEM)?;
            audit::ended(
                audit::CGROUP_KILLED,
                writer(),
                audit::Target {
                    kind: audit::target::JOB,
                    id: job.id(),
                },
                [u32::try_from(ended).unwrap_or(u32::MAX), 0, 0],
            );
        }
        Kind::SubtreeControl => {
            let change = controllers::parse_change(data, BUILT).map_err(errno)?;
            job.change_subtree_control(change, offered(job))
                .map_err(|refused| match refused {
                    JobError::Busy | JobError::Internal => Errno::EBUSY,
                    JobError::NoMemory => Errno::ENOMEM,
                    _ => Errno::ENOENT,
                })?;
        }
        Kind::MaxDepth => job.set_max_depth(write::parse_limit(data).map_err(errno)?),
        Kind::MaxDescendants => job.set_max_descendants(write::parse_limit(data).map_err(errno)?),
        Kind::Type => write::parse_type(data).map_err(errno)?,
        Kind::Threads => return Err(Errno::EOPNOTSUPP),
        Kind::Freeze => {
            let on = write::parse_freeze(data).map_err(errno)?;
            if job.is_removed() {
                return Err(Errno::ENODEV);
            }
            freeze(job, on)?;
        }
        Kind::PidsMax => {
            let limit = write::parse_pids_max(data).map_err(errno)?;
            let limit = limit.unwrap_or(quota::UNLIMITED);
            if job.set_limit(Resource::Tasks, limit) {
                limit_set(job, Resource::Tasks, limit);
            }
        }
        Kind::MemoryMax => {
            let limit = write::parse_memory_max(data).map_err(errno)?;
            // Whole pages, as Linux's page counter keeps it.
            let bytes = limit.map_or(quota::UNLIMITED, |bytes| {
                bytes - bytes % ferrix_bootinfo::PAGE_SIZE
            });
            if job.set_limit(Resource::Memory, bytes) {
                limit_set(job, Resource::Memory, bytes);
            } else if job.usage(Resource::Memory).is_some() {
                // Below the job's reservation, or above a reserved job
                // (`L.object.223`).
                return Err(Errno::EBUSY);
            }
        }
        Kind::MemoryHigh | Kind::MemoryLow | Kind::MemoryMin => set_mark(job, kind, data)?,
        Kind::MemoryReclaim => reclaim(job, data)?,
        Kind::CpuWeight => set_weight(job, write::parse_weight(data).map_err(errno)?)?,
        Kind::CpuWeightNice => {
            set_weight(job, ferrix_cgroupfs::cpu::parse_nice(data).map_err(errno)?)?;
        }
        Kind::CpuIdle => set_idle(job, data)?,
        Kind::IoMax => set_io_max(job, data)?,
        Kind::IoWeight => set_io_weight(job, data)?,
        Kind::IoLatency => set_io_latency(job, data)?,
        Kind::CpuMax => set_cpu_max(job, data)?,
        Kind::CpuMaxBurst => set_burst(job, data)?,
        Kind::Controllers
        | Kind::Events
        | Kind::Stat
        | Kind::MemoryCurrent
        | Kind::MemoryEvents
        | Kind::MemoryStat
        | Kind::CpuStat
        | Kind::IoStat
        | Kind::PidsCurrent
        | Kind::PidsEvents => return Err(Errno::EACCES),
    }
    Ok(data.len())
}

/// Whether `job` is frozen as `cgroup.events` says: its subtree is to be
/// frozen, and every process in it, live, has parked (`docs/CGROUPS.md`
/// §11). A cgroup with no process is frozen as soon as it is asked to be.
fn is_frozen(job: &Arc<Job>, live: &[Arc<Process>]) -> bool {
    job.freezing()
        && live.iter().all(|process| {
            process.is_terminated()
                || !job.contains(&process.core().job())
                || (process.core().is_frozen() && process.is_parked())
        })
}

/// How many times [`settle_frozen`] writes what it saw of one cgroup.
const FROZEN_LOOKS: usize = 8;

/// Look again at whether `job`, and every cgroup above it, is frozen, and
/// wake whatever polls the `cgroup.events` of each that changed. Called when
/// a thread parks, leaves, or a process moves.
pub(crate) fn settle_frozen(job: &Arc<Job>) {
    let Ok(live) = registry::live() else {
        return;
    };
    let mut at = Some(Arc::clone(job));
    while let Some(current) = at {
        // Two threads parking at once each look and then write what they saw: a
        // look made before the other's park can write after it, and the last
        // thread of a frozen program leaves `frozen 0` for good. So each looks
        // again after its write, and writes again if that changed. The look only
        // moves on a park, a leave or a move, so it settles in a pass or two; eight
        // flips in one settle would end with the last look unwritten (F-105), stale
        // until the next park, leave or move.
        let mut now = is_frozen(&current, &live);
        for _ in 0..FROZEN_LOOKS {
            let _ = current.note_frozen(now);
            let again = is_frozen(&current, &live);
            if again == now {
                break;
            }
            now = again;
        }
        at = current.parent().cloned();
    }
}

/// `cgroup.freeze` written to `job`: freeze, or thaw, every process beneath
/// it (those a cgroup beneath it freezes of its own stay frozen), and settle
/// what `cgroup.events` says of each cgroup in the subtree and above it.
fn freeze(job: &Arc<Job>, on: bool) -> Result<()> {
    if job.freeze_requested() == on {
        return Ok(());
    }
    let tree = job.subtree().map_err(|_| Errno::ENOMEM)?;
    job.set_freeze(on);
    let live = registry::live().map_err(|_| Errno::ENOMEM)?;
    for process in &live {
        if job.contains(&process.core().job()) {
            process.freeze_sync();
        }
    }
    // A thaw is seen at once; a freeze is seen when the last has parked.
    for member in &tree {
        let _ = member.note_frozen(is_frozen(member, &live));
    }
    settle_frozen(job);
    Ok(())
}

/// `/proc/<pid>/cgroup` for a process in `job`.
pub(crate) fn proc_cgroup(job: &Job, root: &Job) -> Result<Vec<u8>> {
    let names = relative_names(job, root)?;
    let mut out = Vec::new();
    render::proc_cgroup(&mut out, names.iter().map(String::as_bytes));
    Ok(out)
}

/// The names that lead from `root` to `job`, climbing with `..` where `job` is
/// not beneath `root`: what Linux's `cgroup_path_ns` prints for a reader in a
/// cgroup namespace rooted at `root` (`/..` once for each level of `root`
/// below the two's closest common ancestor, then the names down to `job`). A
/// root's own path is empty, which the renderer writes as `/`.
pub(crate) fn relative_names(job: &Job, root: &Job) -> Result<Vec<String>> {
    let to_job = job.path_names().map_err(|_| Errno::ENOMEM)?;
    let to_root = root.path_names().map_err(|_| Errno::ENOMEM)?;
    // Names are unique among siblings, so the names are the path.
    let shared = to_job
        .iter()
        .zip(&to_root)
        .take_while(|(below, above)| below == above)
        .count();
    let mut names = Vec::new();
    for _ in shared..to_root.len() {
        names.try_reserve(1).map_err(|_| Errno::ENOMEM)?;
        names.push(String::from(".."));
    }
    for name in to_job.into_iter().skip(shared) {
        names.try_reserve(1).map_err(|_| Errno::ENOMEM)?;
        names.push(name);
    }
    Ok(names)
}

/// What [`check`] counted, for the boot line.
#[derive(Debug, Default)]
pub struct Report {
    /// Cgroups made and removed.
    pub made: u32,
    /// Writes and names refused as Linux refuses them.
    pub refusals: u32,
    /// Waits on `cgroup.events` that a release's wake ended.
    pub woken: u32,
    /// Moves judged by the delegation rules, allowed and refused.
    pub moves: u32,
    /// Whether a child started by `CLONE_INTO_CGROUP` found itself there.
    pub cloned: bool,
    /// Native registrations for `EMPTY` fired by the populated flip.
    pub emptied: u32,
    /// Writes to the controllers' files refused as Linux refuses them.
    pub controlled: u32,
    /// Processes the scoped OOM kill ended at a `memory.max`.
    pub oom_killed: u64,
    /// What a native process that uid 1000 made in its delegated cgroup
    /// exited with: the low byte of what `getuid` answered it
    /// (`docs/AUTH.md` §7, P0).
    pub created_as: u32,
    /// A delegatee's attempts on its own cgroup's limits, natively and
    /// through the files, refused.
    pub limits_refused: u32,
    /// Pages of files' caches that reclaim gave back, inside the cgroup
    /// asking and no other, and that read back as the source has them.
    pub reclaimed: u64,
    /// Checks of `cgroup.freeze` passed: a program frozen, held through
    /// `SIGCONT`, thawed, killed frozen, and the nested and moved cases.
    pub frozen: u32,
    /// Periods of a `cpu.max` in which a program was throttled: held to a
    /// fifth of a processor, in its cgroup and beneath one.
    pub throttled: u64,
    /// Requests the `io` controller charged to the right cgroups, and
    /// the ones `io.max` spaced out.
    pub disk_requests: u32,
}

/// Where [`check`] mounts its cgroupfs: under `/tmp`, and gone afterwards.
const CHECK_AT: &[u8] = b"/tmp/cgroup-check";

/// A check's failure, by name.
type Checked<T> = core::result::Result<T, &'static str>;

/// The check's way into its mount: paths beneath [`CHECK_AT`], driven
/// through the namespace as a program's calls would be.
struct Harness {
    /// The namespace.
    ns: &'static ferrix_vfs::Namespace,
    /// Root's view of it.
    ctx: ferrix_vfs::Context,
    /// What was counted.
    report: Report,
}

impl Harness {
    /// `tail` beneath the mount.
    fn path(tail: &[u8]) -> Vec<u8> {
        let mut path = Vec::from(CHECK_AT);
        path.extend_from_slice(tail);
        path
    }

    /// Everything in the file at `whole`, read to the end as a program reads
    /// it. `fs::read_file` sizes its buffer from `stat`, and a generated file
    /// -- here as in procfs -- says 0.
    fn read_path(&self, whole: &[u8]) -> Result<Vec<u8>> {
        let flags = ferrix_vfs::OpenFlags {
            read: true,
            ..ferrix_vfs::OpenFlags::default()
        };
        let file = self.ns.open(&self.ctx, None, whole, &flags, 0)?;
        Harness::read_to_end(&file)
    }

    /// Everything left in an open file, read to the end.
    fn read_to_end(file: &OpenFile) -> Result<Vec<u8>> {
        let mut contents = Vec::new();
        let mut chunk = [0_u8; 256];
        loop {
            let count = file.read(&mut chunk)?;
            let Some(read) = chunk.get(..count).filter(|read| !read.is_empty()) else {
                return Ok(contents);
            };
            contents.extend_from_slice(read);
        }
    }

    /// The file at `tail` beneath the mount, opened for reading.
    fn open_read(&self, tail: &[u8]) -> Result<Arc<OpenFile>> {
        let flags = ferrix_vfs::OpenFlags {
            read: true,
            ..ferrix_vfs::OpenFlags::default()
        };
        self.ns
            .open(&self.ctx, None, &Harness::path(tail), &flags, 0)
    }

    /// The file at `tail` beneath the mount, read whole.
    fn read(&self, tail: &[u8]) -> Result<Vec<u8>> {
        self.read_path(&Harness::path(tail))
    }

    /// Whether the file at `tail` reads exactly `expected`.
    fn reads(&self, tail: &[u8], expected: &[u8]) -> bool {
        self.read(tail).as_deref() == Ok(expected)
    }

    /// Write `data` to the file at `tail`, in one write.
    fn write(&self, tail: &[u8], data: &[u8]) -> Result<usize> {
        let flags = ferrix_vfs::OpenFlags {
            write: true,
            ..ferrix_vfs::OpenFlags::default()
        };
        self.ns
            .open(&self.ctx, None, &Harness::path(tail), &flags, 0)?
            .write(data)
    }

    /// `mkdir` at `tail`.
    fn mkdir(&self, tail: &[u8]) -> Result<()> {
        self.ns.mkdir(&self.ctx, None, &Harness::path(tail), 0o755)
    }

    /// `rmdir` at `tail`.
    fn rmdir(&self, tail: &[u8]) -> Result<()> {
        self.ns.rmdir(&self.ctx, None, &Harness::path(tail))
    }

    /// Whether something is at `tail`.
    fn exists(&self, tail: &[u8]) -> bool {
        self.ns
            .resolve(&self.ctx, None, &Harness::path(tail), true)
            .is_ok()
    }

    /// Require the error an operation answered, `got`, to be `errno`, and
    /// count it.
    fn refused(&mut self, got: Option<Errno>, errno: Errno, what: &'static str) -> Checked<()> {
        match got {
            Some(got) if got == errno => {
                self.report.refusals += 1;
                Ok(())
            }
            _ => Err(what),
        }
    }
}

#[cfg(not(ferrix_load_built = "lift"))]
/// Stage 13's cgroupfs check, landing G2: a mount of `cgroup2` shows the job
/// tree, `mkdir` makes a job and `rmdir` takes an empty one, a pid written to
/// `cgroup.procs` moves that process, `/proc/<pid>/cgroup` and
/// `cgroup.events` say where it is and that its cgroup is populated,
/// `cgroup.kill` ends it and leaves the cgroup to be removed, the limits on
/// descendants hold, and what Linux refuses is refused.
///
/// # Errors
///
/// The first thing that was not as Linux has it, by name.
pub fn check(from_here: fn()) -> Checked<Report> {
    let ns = fs::namespace();
    let mut harness = Harness {
        ns,
        ctx: ns.context(),
        report: Report::default(),
    };
    match ns.mkdir(&harness.ctx, None, CHECK_AT, 0o755) {
        Ok(()) | Err(Errno::EEXIST) => {}
        Err(_) => return Err("could not make the cgroupfs check's mount point"),
    }
    let at = ns
        .resolve(&harness.ctx, None, CHECK_AT, true)
        .map_err(|_| "the cgroupfs check's mount point did not resolve")?;
    let _mount = ns
        .mount(Arc::new(Cgroupfs::new()), &at)
        .map_err(|_| "cgroup2 did not mount")?;

    let process =
        process::new_for_check().map_err(|_| "could not make a process for the cgroupfs check")?;
    check_the_root(&harness, process.pid())?;
    check_a_move_and_a_kill(&mut harness, &process)?;
    check_no_move_under_a_supervisor(&mut harness)?;
    check_the_limits(&mut harness)?;
    harness.report.woken = events_check::run(&mut harness)?;
    let delegated = delegation_check::run(&mut harness)?;
    harness.report.moves = delegated.moves;
    harness.report.cloned = delegated.cloned;
    harness.report.emptied = native_check::run(&mut harness)?;
    sealed_check::run(&mut harness)?;
    harness.report.controlled = controllers_check::run(&mut harness, &process)?;
    harness.report.oom_killed = oom_check::run(&mut harness)?;
    harness.report.created_as = creator_check::run(&mut harness)?;
    harness.report.limits_refused = limits_check::run(&mut harness)?;
    harness.report.reclaimed = reclaim_check::run(&mut harness)?;
    // From here on the check makes no fatal fault of a program's and opens no
    // frame window, and most of it is waiting: what the caller starts here runs
    // beside it (`stages_check`'s table says why).
    from_here();
    harness.report.frozen = freeze_check::run(&mut harness)?;
    harness.report.throttled = cpu_check::run(&mut harness)?;
    harness.report.disk_requests = io_check::run(&mut harness)?;

    let root = ns
        .resolve(&harness.ctx, None, CHECK_AT, true)
        .map_err(|_| "the cgroupfs mount did not resolve")?;
    ns.unmount(&root).map_err(|_| "cgroup2 did not unmount")?;
    let _ = ns.rmdir(&harness.ctx, None, CHECK_AT);
    drop(process);
    Ok(harness.report)
}

/// The root lists every process not moved elsewhere, and has none of the
/// files Linux keeps off it.
fn check_the_root(harness: &Harness, pid: u32) -> Checked<()> {
    let listed = alloc::format!("{pid}");
    let procs = harness
        .read(b"/cgroup.procs")
        .map_err(|_| "the root's cgroup.procs did not read")?;
    if !procs
        .split(|&byte| byte == b'\n')
        .any(|line| line == listed.as_bytes())
    {
        return Err("a new process is not listed in the root's cgroup.procs");
    }
    if harness.exists(b"/cgroup.kill") {
        return Err("the root cgroup has a cgroup.kill");
    }
    Ok(())
}

/// A cgroup made, a process moved in by its pid and seen there, the cgroup
/// kept while populated, then emptied by `cgroup.kill` and removed.
fn check_a_move_and_a_kill(harness: &mut Harness, process: &Process) -> Checked<()> {
    const EMPTY: &[u8] = b"populated 0\nfrozen 0\n";
    const FULL: &[u8] = b"populated 1\nfrozen 0\n";
    let pid = process.pid();
    let listed = alloc::format!("{pid}\n");

    harness
        .mkdir(b"/check-a")
        .map_err(|_| "mkdir in cgroupfs failed")?;
    harness.report.made += 1;
    if !harness.reads(b"/check-a/cgroup.events", EMPTY) {
        return Err("a new cgroup's cgroup.events does not say it is empty");
    }
    let again = harness.mkdir(b"/check-a");
    harness.refused(
        again.err(),
        Errno::EEXIST,
        "mkdir over a cgroup was not EEXIST",
    )?;
    let over = harness.mkdir(b"/cgroup.procs");
    harness.refused(
        over.err(),
        Errno::EEXIST,
        "mkdir over an interface file was not EEXIST",
    )?;

    let _ = harness
        .write(b"/check-a/cgroup.procs", listed.as_bytes())
        .map_err(|_| "writing a pid to cgroup.procs failed")?;
    if process.job().name() != Some("check-a") {
        return Err("a pid written to cgroup.procs did not move its process");
    }
    if !harness.reads(b"/check-a/cgroup.procs", listed.as_bytes()) {
        return Err("a cgroup's cgroup.procs does not list the process moved into it");
    }
    let proc_path = alloc::format!("/proc/{pid}/cgroup");
    if harness.read_path(proc_path.as_bytes()).as_deref() != Ok(&b"0::/check-a\n"[..]) {
        return Err("/proc/<pid>/cgroup does not name the cgroup the process was moved to");
    }
    if !harness.reads(b"/check-a/cgroup.events", FULL) {
        return Err("a cgroup with a process in it does not say it is populated");
    }
    let busy = harness.rmdir(b"/check-a");
    harness.refused(
        busy.err(),
        Errno::EBUSY,
        "rmdir of a populated cgroup was not EBUSY",
    )?;

    let zero = harness.write(b"/check-a/cgroup.kill", b"0\n");
    harness.refused(
        zero.err(),
        Errno::ERANGE,
        "cgroup.kill took a number other than 1",
    )?;
    let _ = harness
        .write(b"/check-a/cgroup.kill", b"1\n")
        .map_err(|_| "writing 1 to cgroup.kill failed")?;
    if !process.is_terminated() {
        return Err("cgroup.kill did not end the process in its cgroup");
    }
    if !harness.reads(b"/check-a/cgroup.events", EMPTY) {
        return Err("a killed cgroup does not say it is empty");
    }
    harness
        .rmdir(b"/check-a")
        .map_err(|_| "rmdir of an emptied cgroup failed")?;
    if harness.exists(b"/check-a") {
        return Err("a removed cgroup can still be found");
    }
    Ok(())
}

/// K4's case o (`docs/microkernel/K4.md` §11 (2)): no `cgroup.procs` move
/// into a subtree a supervisor watches. No handle that can reach a cgroup
/// job carries `SUPERVISE`, so the channel is forged here, attached to a new
/// cgroup's job by the kernel's own call; the move is `EBUSY` while its read
/// end is open and is taken once it is closed. L.trap.13's evidence beside
/// stage 9's `exceptions` line: the `cgroups` line.
fn check_no_move_under_a_supervisor(harness: &mut Harness) -> Checked<()> {
    harness
        .mkdir(b"/check-k4")
        .map_err(|_| "mkdir in cgroupfs failed")?;
    let flags = ferrix_vfs::OpenFlags {
        read: true,
        ..ferrix_vfs::OpenFlags::default()
    };
    let directory = harness
        .ns
        .open(&harness.ctx, None, &Harness::path(b"/check-k4"), &flags, 0)
        .map_err(|_| "a new cgroup's directory did not open")?;
    let (job, _) = directory_job(&directory).ok_or("a cgroup's directory names no job")?;
    drop(directory);
    let (kernel_end, read_end) = crate::object::channel::Endpoint::pair()
        .map_err(|_| "no memory for a forged exception channel")?;
    let let_go = job
        .supervisor()
        .attach(kernel_end, 1_000)
        .map_err(|_| "a forged exception channel was refused by a cgroup's job")?;
    crate::object::dispose(let_go);
    let process =
        process::new_for_check().map_err(|_| "could not make a process for the supervised move")?;
    let listed = alloc::format!("{}\n", process.pid());
    let refused = harness.write(b"/check-k4/cgroup.procs", listed.as_bytes());
    harness.refused(
        refused.err(),
        Errno::EBUSY,
        "a process was moved into a cgroup a supervisor watches",
    )?;
    if process.job().name() == Some("check-k4") {
        return Err("a refused move into a supervised cgroup moved the process");
    }
    crate::object::dispose([Object::Channel(read_end)]);
    let _ = harness
        .write(b"/check-k4/cgroup.procs", listed.as_bytes())
        .map_err(|_| "a move into a cgroup whose supervisor detached was refused")?;
    if process.job().name() != Some("check-k4") {
        return Err("a move into a cgroup whose supervisor detached did not move it");
    }
    let _ = harness
        .write(b"/check-k4/cgroup.kill", b"1\n")
        .map_err(|_| "writing 1 to cgroup.kill failed")?;
    drop(process);
    harness
        .rmdir(b"/check-k4")
        .map_err(|_| "rmdir of the supervised cgroup failed")?;
    Ok(())
}

/// `cgroup.max.descendants` holds and `cgroup.stat` counts, and what the
/// rest of the files refuse is refused.
fn check_the_limits(harness: &mut Harness) -> Checked<()> {
    harness
        .mkdir(b"/check-b")
        .map_err(|_| "mkdir of a second cgroup failed")?;
    let _ = harness
        .write(b"/check-b/cgroup.max.descendants", b"1\n")
        .map_err(|_| "writing cgroup.max.descendants failed")?;
    harness
        .mkdir(b"/check-b/c")
        .map_err(|_| "mkdir within cgroup.max.descendants failed")?;
    harness.report.made += 2;
    let past = harness.mkdir(b"/check-b/d");
    harness.refused(
        past.err(),
        Errno::EAGAIN,
        "mkdir past cgroup.max.descendants was not EAGAIN",
    )?;
    if !harness.reads(
        b"/check-b/cgroup.stat",
        b"nr_descendants 1\nnr_dying_descendants 0\n",
    ) {
        return Err("cgroup.stat does not count a cgroup's descendant");
    }
    for (file, data, errno, what) in [
        (
            &b"/check-b/cgroup.subtree_control"[..],
            &b"+hugetlb\n"[..],
            Errno::EINVAL,
            "cgroup.subtree_control enabled a controller that is not built",
        ),
        (
            b"/check-b/cgroup.max.depth",
            b"-1\n",
            Errno::ERANGE,
            "cgroup.max.depth took a negative limit",
        ),
        (
            b"/check-b/cgroup.type",
            b"threaded\n",
            Errno::EOPNOTSUPP,
            "cgroup.type took threaded",
        ),
        (
            b"/check-b/cgroup.procs",
            b"-1\n",
            Errno::EINVAL,
            "cgroup.procs took a negative pid",
        ),
    ] {
        let outcome = harness.write(file, data);
        harness.refused(outcome.err(), errno, what)?;
    }
    harness
        .rmdir(b"/check-b/c")
        .map_err(|_| "rmdir of an empty nested cgroup failed")?;
    harness
        .rmdir(b"/check-b")
        .map_err(|_| "rmdir of an emptied cgroup failed")
}
