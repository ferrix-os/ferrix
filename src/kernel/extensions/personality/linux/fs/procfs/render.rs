//! What each file under `/proc` says.
//!
//! The kernel's half of every file: gathering the numbers. The arranging of
//! them is `src/lib/fs/common/procfs`'s. Wherever a field has nothing true to put in it,
//! the comment at the place it is filled says so and says why, because a
//! plausible number with no source is the one kind of wrong answer nobody
//! goes looking for.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::fmt;

use ferrix_bootinfo::{Arch, PAGE_SIZE};
use ferrix_fallible::Chunks;
use ferrix_kmem::Charge;
use ferrix_net::IpAddress;
use ferrix_procfs::filesystems::{self, Filesystem};
use ferrix_procfs::kstat::{self, CpuTimes, Kstat};
use ferrix_procfs::loadavg::{self as loadavg_text, Loadavg};
use ferrix_procfs::maps::{self, Mapping, Width};
use ferrix_procfs::meminfo::{self, Meminfo};
use ferrix_procfs::mounts::{self, Mount, MountInfo};
use ferrix_procfs::net as procfs_net;
use ferrix_procfs::partitions::{self, Partition};
use ferrix_procfs::stat::{self, Stat};
use ferrix_procfs::status::{self, SignalMasks, State, Status};
use ferrix_procfs::sysctl;
use ferrix_vfs::fd::MAX_LIMIT;
use ferrix_vfs::{Errno, Location, MountFlags, Namespace, OpenFile, Result};

use super::{JobMeter, Kernel, ThreadOf};
use crate::arch;
use crate::fs;
use crate::fs::{block, devfs};
use crate::irq;
use crate::mm;
use crate::sched;
use crate::smp;
use crate::syscall::attributes;
use crate::syscall::memfd;
use crate::syscall::nsproxy;
use crate::syscall::pidns::{self, PidNamespace};
use crate::syscall::process::{self, Process};
use crate::syscall::registry::PID_MAX;
use crate::syscall::system::{RELEASE, SYSNAME, VERSION};
use crate::syscall::time;
use crate::syscall::userns::{self, Kind as IdKind, UserNamespace};
use crate::user::space::Region;

/// Nanoseconds in a second.
const NANOS: u64 = 1_000_000_000;

/// Clock ticks a second, as `AT_CLKTCK` tells every program; `stat`'s times
/// are counted in these.
const CLOCK_TICKS: u64 = 100;

/// The signal a process's parent is sent when it exits: `SIGCHLD`.
const SIGCHLD: i32 = 17;

/// Append formatted text. Formatting into a vector cannot fail.
fn put(out: &mut Vec<u8>, arguments: fmt::Arguments<'_>) {
    struct Sink<'a>(&'a mut Vec<u8>);
    impl fmt::Write for Sink<'_> {
        fn write_str(&mut self, text: &str) -> fmt::Result {
            self.0.extend_from_slice(text.as_bytes());
            Ok(())
        }
    }
    let _ = fmt::Write::write_fmt(&mut Sink(out), arguments);
}

// -- The top level ------------------------------------------------------------

/// `/proc/self`: the caller's pid. `ENOENT` from a kernel thread, which has
/// no process to name, as on Linux.
pub(super) fn self_link(_: &Kernel) -> Result<Vec<u8>> {
    self_link_in(None)
}

/// `/proc/self` as an instance mounted in pid namespace `ns` (`None` for the
/// first) names the caller: by the number that namespace gives it, and
/// `ENOENT` if it gives it none -- a program reading another namespace's
/// procfs.
pub(super) fn self_link_in(ns: Option<&Arc<PidNamespace>>) -> Result<Vec<u8>> {
    let process = userns::acting().ok_or(Errno::ENOENT)?;
    let number = pidns::name_in(ns, &process);
    if number == 0 {
        return Err(Errno::ENOENT);
    }
    let mut target = Vec::new();
    put(&mut target, format_args!("{number}"));
    Ok(target)
}

/// `/proc/cpuinfo`: a block per online processor, as Linux writes it.
///
/// The arranging is `ferrix_procfs::cpuinfo`'s; here is what it is given.
/// On x86-64, `CPUID` on the reading processor, which it decodes as Linux
/// does, and what the kernel enabled of what `CPUID` offers. On the Arm
/// pair, each processor's `MIDR` and the `AT_HWCAP` words programs get.
/// Both take each processor's number, and on x86-64 its APIC ID.
/// On x86-64 every block is the reading processor's `CPUID`: on a hybrid
/// part, whose E-cores answer some leaves differently from its P-cores,
/// that differs from Linux, which reads each processor at its start.
///
/// `cpu MHz` and `bogomips` are the TSC's rate, which Steam's runtime reads
/// when there is no cpufreq and stops without, and only when the kernel's
/// counter is the TSC: then its rate was measured against the HPET. When
/// the counter is the HPET, its rate says nothing about the processor's,
/// and both lines are left out rather than wrong. On Arm, `BogoMIPS` is the
/// generic timer's rate, as on Linux.
pub(super) fn cpuinfo(_: &Kernel) -> Result<Vec<u8>> {
    use ferrix_procfs::cpuinfo::{arm, x86};
    let mut out = Vec::new();
    let Some(topology) = smp::topology() else {
        return Ok(out);
    };
    let online = topology.cpus().iter().filter(|cpu| cpu.in_service());
    match arch::ARCH {
        Arch::X86_64 => {
            let processors: Vec<x86::Processor> = online
                .map(|cpu| x86::Processor {
                    number: cpu.logical,
                    apic_id: u32::try_from(cpu.hardware_id).unwrap_or(u32::MAX),
                })
                .collect();
            let enabled = x86::Enabled {
                xcr0: arch::user_extended_state(),
                // `AT_HWCAP2`'s `FSGSBASE`, set where user mode may use them.
                fsgsbase: arch::user_hwcaps().1 & (1 << 1) != 0,
                // `CR4.PKE` stays clear: no protection keys.
                protection_keys: false,
                // Four-level page tables only.
                five_level_paging: false,
            };
            let cpuid = |leaf, subleaf| arch::cpuid(leaf, subleaf).unwrap_or_default();
            let khz = arch::vdso_can_read_counter().then(|| arch::counter_hz() / 1000);
            x86::render(
                &mut out,
                &x86::Identity::read(&cpuid, enabled),
                &processors,
                khz,
            );
        }
        Arch::AArch64 | Arch::Armv7a => {
            let processors: Vec<arm::Processor> = online
                .map(|cpu| arm::Processor {
                    number: cpu.logical,
                    midr: arch::midr_of(cpu.logical),
                })
                .collect();
            let (hwcap, hwcap2) = arch::user_hwcaps();
            let machine = if arch::ARCH == Arch::AArch64 {
                arm::Machine::Aarch64 { hwcap, hwcap2 }
            } else {
                let platform = arch::user_platform(crate::trap::Abi::Native)
                    .and_then(|name| core::str::from_utf8(name).ok())
                    .unwrap_or("v7l");
                arm::Machine::Armv7a {
                    hwcap,
                    hwcap2,
                    platform,
                }
            };
            arm::render(&mut out, machine, &processors, arch::counter_hz());
        }
        // Linux's RISC-V block (`arch/riscv/kernel/cpu.c`): the hart, the ISA
        // a program may use (`AT_HWCAP`'s letters) and the paging mode.
        // Reserved first, so a program reading the file meets ENOMEM rather
        // than a stopped machine: a block is at most `RISCV_BLOCK` bytes,
        // two 20-digit numbers in it, and nothing below reallocates.
        Arch::Riscv64 => {
            const RISCV_BLOCK: usize = 96;
            let blocks = online.clone().count();
            out.try_reserve(blocks.saturating_mul(RISCV_BLOCK))
                .map_err(|_| Errno::ENOMEM)?;
            for cpu in online {
                put(
                    &mut out,
                    format_args!(
                        "processor\t: {}\nhart\t\t: {}\nisa\t\t: rv64imafdc\nmmu\t\t: sv48\n\n",
                        cpu.logical, cpu.hardware_id
                    ),
                );
            }
        }
        // No Linux personality is built for either.
        Arch::Mips32 | Arch::Mips64 => {}
    }
    Ok(out)
}

/// `/proc/filesystems`: the filesystem types `mount` takes, in the order
/// Linux registers them, sysfs first; only btrfs needs a block device.
///
/// The same names `syscall::fsctl`'s `filesystem_named` matches: a type this
/// file lists and `mount` refuses, or the other way round, is a program
/// deciding what to mount on a list the kernel does not keep.
pub(super) fn filesystems(_: &Kernel) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    for (name, nodev) in [
        (&b"sysfs"[..], true),
        (b"tmpfs", true),
        (b"proc", true),
        (b"cgroup2", true),
        (b"devtmpfs", true),
        (b"btrfs", false),
    ] {
        filesystems::render(&mut out, &Filesystem { name, nodev });
    }
    Ok(out)
}

/// `/proc/loadavg`: the averages (`super::loadavg`), the runnable tasks,
/// the live processes not yet reaped -- Linux counts threads there, and a
/// process is what this kernel keeps a count of -- and the last task number
/// made.
pub(super) fn loadavg(_: &Kernel) -> Result<Vec<u8>> {
    let (running, loads) = super::loadavg::now();
    let total = crate::object::process::listed()
        .map(|live| live.len() as u64)
        .map_err(|_| Errno::ENOMEM)?;
    let mut out = Vec::new();
    loadavg_text::render(
        &mut out,
        &Loadavg {
            loads,
            running,
            total,
            last: sched::tasks_made(),
        },
    );
    Ok(out)
}

/// `/proc/meminfo`.
///
/// `Cached` is every file's pages in the page cache (`user::cache::totals`):
/// a disk file's and a memory filesystem's -- tmpfs, the initramfs, `memfd`
/// -- which Linux counts there too, and shows again under `Shmem`. `Dirty`
/// is the disk pages written and not yet written back. `MemAvailable` is
/// what is free and what reclaim could give back of the cache: a disk file's
/// clean pages, which it drops and fills again. A memory filesystem's pages
/// have nowhere to go, as there is no swap, and are not available. `Buffers`
/// is zero: no block device has a page cache of its own here, and btrfs's
/// metadata cache is kernel heap, which `Slab` counts, the kernel heap's
/// pages being the same thing by another allocator. Of that heap, the clean
/// tree nodes of writable btrfs mounts are what a reclaim of the machine
/// gives back (`fs::btrfs`), so they are `SReclaimable`, and `MemAvailable`
/// counts them as Linux counts reclaimable slab. The cache's figures are
/// counts kept as its objects' pages come and go, summed per processor:
/// a read looks at no file's object (`docs/RSS-COUNTS.md` §9).
pub(super) fn meminfo(_: &Kernel) -> Result<Vec<u8>> {
    let kib = |frames: u64| frames.saturating_mul(PAGE_SIZE / 1024);
    let free = mm::free_frames();
    let cache = crate::user::cache::totals();
    let nodes = fs::btrfs::clean_bytes() / 1024;
    let info = Meminfo {
        total: kib(mm::managed_frames()),
        free: kib(free),
        available: kib(cache.available(free)).saturating_add(nodes),
        buffers: 0,
        cached: kib(cache.cached()),
        swap_cached: 0,
        swap_total: 0,
        swap_free: 0,
        dirty: kib(cache.dirty),
        shmem: kib(cache.memory),
        slab: kib(mm::heap_pages() as u64),
        s_reclaimable: nodes,
    };
    let mut out = Vec::new();
    meminfo::render(&mut out, &info);
    Ok(out)
}

/// `/proc/mounts`, with each mount point as the reader's root sees it.
///
/// The source is the filesystem's own name, which is what Linux shows for a
/// filesystem with no device. The options are the mount's own flags, each of
/// which the kernel enforces (`ferrix_vfs::MountFlags`), and `ro` for a
/// filesystem that takes no writes whatever the mount says.
pub(super) fn mounts(_: &Kernel) -> Result<Vec<u8>> {
    match process::current() {
        Some(caller) => process_mounts(&caller),
        None => {
            let ns = fs::namespace();
            mounts_from(ns, &ns.root())
        }
    }
}

/// `/proc/<pid>/ns/mnt`'s text, `mnt:[N]`: the number of the mount namespace
/// the process is in, which two processes share exactly when they are in
/// the same one, as Linux's nsfs inode number is compared.
pub(super) fn mount_namespace(process: &Process) -> Result<Vec<u8>> {
    let id = fs::namespace_of(&process.fs_context().lock()).id();
    Ok(alloc::format!("mnt:[{id}]").into_bytes())
}

/// `/proc/<pid>/ns/net`'s text, `net:[N]`.
pub(super) fn net_namespace(process: &Process) -> Result<Vec<u8>> {
    Ok(alloc::format!("net:[{}]", process.net_ns().id()).into_bytes())
}

/// `/proc/<pid>/ns/user`.
pub(super) fn user_namespace(process: &Process) -> Result<Vec<u8>> {
    let id = process.with_credentials(|held| held.user_ns.id());
    Ok(alloc::format!("user:[{id}]").into_bytes())
}

/// `/proc/<pid>/ns/pid` and `pid_for_children`, `pid:[N]`: the pid
/// namespace the process is in, or the one its children are made in.
pub(super) fn pid_namespace(process: &Process, for_children: bool) -> Result<Vec<u8>> {
    let namespace = if for_children {
        process.children_namespace()
    } else {
        process
            .numbers()
            .map(|numbers| Arc::clone(numbers.namespace()))
    };
    let id = pidns::id_of(namespace.as_ref());
    Ok(alloc::format!("pid:[{id}]").into_bytes())
}

/// `/proc/<pid>/ns/time` and `ns/time_for_children`.
/// Both read `time:[N]`, as Linux's `timens_for_children_operations` names
/// its namespace `time` too, and as `pid_for_children` reads `pid:[N]`.
pub(super) fn time_namespace(process: &Process, children: bool) -> Result<Vec<u8>> {
    let id = if children {
        process.time_namespace_for_children().id()
    } else {
        process.time_namespace().id()
    };
    Ok(alloc::format!("time:[{id}]").into_bytes())
}

/// A write to `timens_offsets`: the namespace is the target's children's, who
/// opened the file is `opener` and who writes is the running process, and
/// [`timens::write_offsets`] judges both.
pub(super) fn write_time_offsets(
    namespace: &crate::syscall::timens::TimeNamespace,
    opener: Option<&crate::syscall::credentials::Credentials>,
    data: &[u8],
) -> Result<usize> {
    let opener = opener.ok_or(Errno::EPERM)?;
    let writer = userns::acting()
        .ok_or(Errno::EPERM)?
        .with_credentials(|held| held.clone());
    crate::syscall::timens::write_offsets(namespace, opener, &writer, data)
}

/// The user namespace the reading process is in: the first, for the kernel's
/// own reads.
fn reader_namespace() -> Arc<UserNamespace> {
    userns::acting().map_or_else(
        || Arc::clone(userns::first()),
        |reader| reader.with_credentials(|held| Arc::clone(&held.user_ns)),
    )
}

/// `/proc/<pid>/uid_map`, `gid_map` and `setgroups`, as the reader's
/// namespace shows them.
pub(super) fn id_map(process: &Process, file: super::MapFile) -> Vec<u8> {
    let namespace = process.with_credentials(|held| Arc::clone(&held.user_ns));
    match file {
        super::MapFile::Uid => userns::render_map(&namespace, IdKind::User, &reader_namespace()),
        super::MapFile::Gid => userns::render_map(&namespace, IdKind::Group, &reader_namespace()),
        super::MapFile::Setgroups => userns::render_setgroups(&namespace),
    }
}

/// A write to one of them: the namespace is the target process's, who opened
/// the file is `opener` and who writes is the running process, and
/// [`userns`] judges both.
pub(super) fn write_id_map(
    process: &Process,
    file: super::MapFile,
    opener: Option<&crate::syscall::credentials::Credentials>,
    data: &[u8],
) -> Result<usize> {
    let opener = opener.ok_or(Errno::EPERM)?;
    let writer = userns::acting()
        .ok_or(Errno::EPERM)?
        .with_credentials(|held| held.clone());
    let namespace = process.with_credentials(|held| Arc::clone(&held.user_ns));
    match file {
        super::MapFile::Uid => userns::write_map(&namespace, IdKind::User, opener, &writer, data),
        super::MapFile::Gid => userns::write_map(&namespace, IdKind::Group, opener, &writer, data),
        super::MapFile::Setgroups => userns::write_setgroups(&namespace, opener, &writer, data),
    }
}

/// The mount namespace `process` is in, and its root.
fn namespace_and_root(process: &Process) -> (Arc<Namespace>, Location) {
    let context = process.fs_context().lock();
    (fs::namespace_of(&context), context.root.clone())
}

/// `/proc/<pid>/mounts`: [`mounts`], with each mount point as that process's
/// root sees it rather than the reader's, as Linux has it. Programs read
/// `/proc/self/mounts` more often than `/proc/mounts`, which on Linux is a
/// link to it; btop reads nothing else when there is no `/etc/mtab`.
pub(super) fn process_mounts(process: &Process) -> Result<Vec<u8>> {
    let (ns, root) = namespace_and_root(process);
    mounts_from(&ns, &root)
}

/// The mount table, with each mount point as `root` sees it, and without
/// the mounts `root` cannot reach -- the namespace's bottom mount under `/`
/// among them -- as Linux's `show_vfsmnt` skips what `seq_path_root` cannot
/// name.
fn mounts_from(ns: &Namespace, root: &Location) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    for mount in ns.mounts() {
        let at = Location {
            dentry: Arc::clone(mount.root()),
            mount: Arc::clone(&mount),
        };
        let Some(point) = ns.path_within(&at, root) else {
            continue;
        };
        let name = mount.filesystem().name().as_bytes();
        let options = shown_flags(&mount).options();
        mounts::render(
            &mut out,
            &Mount {
                source: name,
                point: &point,
                fstype: name,
                options: &options,
            },
        );
    }
    Ok(out)
}

/// A mount's flags as `/proc/mounts` shows them: its own, and read-only too
/// when its filesystem takes no writes, as Linux's `show_vfsmnt` prints
/// `ro` for either.
fn shown_flags(mount: &ferrix_vfs::Mount) -> MountFlags {
    if mount.filesystem_read_only() {
        mount.flags().union(MountFlags::READ_ONLY)
    } else {
        mount.flags()
    }
}

/// `/proc/<pid>/mountinfo`: every mount the process's root can reach, in the
/// order they were made -- so a mount's parent comes before it -- each with
/// its id, its parent's, its root inside its filesystem and its point from
/// that root. A mount the root cannot reach is left out, as Linux's
/// `seq_path_root` leaves it out; the namespace's root mount, above a root
/// that `/` was switched to, is one.
pub(super) fn mountinfo(process: &Process) -> Result<Vec<u8>> {
    let (ns, root) = namespace_and_root(process);
    let mut all = ns.mounts();
    all.sort_unstable_by_key(|mount| mount.id());
    let mut out = Vec::new();
    for mount in &all {
        let at = Location {
            dentry: Arc::clone(mount.root()),
            mount: Arc::clone(mount),
        };
        let Some(point) = ns.path_within(&at, &root) else {
            continue;
        };
        let parent = mount.parent().map_or(mount.id(), |(above, _)| above.id());
        let inside = Namespace::root_path(mount);
        let options = mount.flags().options();
        let name = mount.filesystem().name().as_bytes();
        let super_options: &[u8] = if mount.filesystem_read_only() {
            b"ro"
        } else {
            b"rw"
        };
        mounts::render_info(
            &mut out,
            &MountInfo {
                id: mount.id(),
                parent,
                device: mount.filesystem().device(),
                root: &inside,
                point: &point,
                options: &options,
                fstype: name,
                source: name,
                super_options,
            },
        );
    }
    Ok(out)
}

/// `/proc/uptime`: seconds on the counter, and the idle time summed over
/// processors, which is what the `idle` field of the `cpuN` lines in
/// `/proc/stat` adds up to.
pub(super) fn uptime(_: &Kernel) -> Result<Vec<u8>> {
    let nanos = crate::syscall::timens::shown_to_reader(
        crate::syscall::timens::Shift::Boottime,
        time::now_nanos(),
    );
    let idle = online_times()?
        .iter()
        .fold(0_u64, |sum, (_, time)| sum.saturating_add(time.idle_ns));
    let mut out = Vec::new();
    put(
        &mut out,
        format_args!(
            "{}.{:02} {}.{:02}\n",
            nanos / NANOS,
            (nanos % NANOS) / (NANOS / 100),
            idle / NANOS,
            (idle % NANOS) / (NANOS / 100)
        ),
    );
    Ok(out)
}

/// Each online processor's time, by logical number.
///
/// With no topology there is one processor, the boot processor, which is
/// what [`online_cpus`] says too.
fn online_times() -> Result<Vec<(u32, sched::CpuTime)>> {
    let topology = smp::topology();
    let times = sched::cpu_times().map_err(|_| Errno::ENOMEM)?;
    Ok(times
        .into_iter()
        .enumerate()
        .filter(|(logical, _)| {
            topology.map_or(*logical == 0, |topology| {
                topology
                    .cpus()
                    .get(*logical)
                    .is_some_and(smp::PerCpu::in_service)
            })
        })
        .map(|(logical, time)| (u32::try_from(logical).unwrap_or(u32::MAX), time))
        .collect())
}

/// `/proc/stat`.
///
/// # Where each number comes from
///
/// * **The processor lines.** A run queue counts the nanoseconds it charged
///   while a task was running and while its idle task was, and the time since
///   its last charge goes to whichever it is doing now, so a line never goes
///   backwards between two reads — `top` and `mpstat` divide by the
///   difference. The kernel has no split between a task's user and kernel
///   time: a task is charged when the scheduler looks, not on each crossing.
///   So all busy time is reported as `user`, the side most of it is on for a
///   program, and `system` is zero; calling it all `system` would be the
///   same guess the other way, and splitting it by some ratio would be a
///   number with no source. `nice` is zero because nothing sets a nice value
///   yet, `iowait` because nothing waits on a block device, `irq` and
///   `softirq` because interrupt time is charged to what it interrupted, and
///   `steal` and the guest times because this kernel runs no guests. The
///   `cpu` line sums nanoseconds before converting, as Linux does, so it can
///   be a tick or so more than its `cpuN` lines added up.
/// * **`intr`**: every interrupt the controller handed to [`irq::dispatch`],
///   claimed or not, timer and inter-processor interrupts included. No count
///   is kept per number, so the list after the total is empty.
/// * **`ctxt`**: switches every run queue has made, idle task included.
/// * **`btime`**: the wall clock less the counter, in whole seconds. That is
///   zero until something sets the clock, and moves when it is set, as
///   Linux's does; less the reader's boot-time offset in a time namespace.
/// * **`processes`**: tasks made since boot.
/// * **`procs_running`**: tasks on the run queues, each running one included
///   and the idle tasks not.
/// * **`procs_blocked`**: zero. Linux counts tasks waiting on block I/O here,
///   and nothing does.
/// * **`softirq`**: zeros, as there are no softirqs.
pub(super) fn kstat(_: &Kernel) -> Result<Vec<u8>> {
    let tick = NANOS / CLOCK_TICKS;
    let times = online_times()?;
    let (mut busy, mut idle) = (0_u64, 0_u64);
    let mut cpus = Vec::with_capacity(times.len());
    for (logical, time) in &times {
        busy = busy.saturating_add(time.busy_ns);
        idle = idle.saturating_add(time.idle_ns);
        cpus.push((
            *logical,
            cpu_times(time.busy_ns / tick, time.idle_ns / tick),
        ));
    }
    // Every queue, not only the online processors': a queue whose processor
    // never joined has made no switch and holds no task.
    let all = sched::cpu_times().map_err(|_| Errno::ENOMEM)?;
    let switches = all
        .iter()
        .fold(0_u64, |sum, time| sum.saturating_add(time.switches));
    let running = all
        .iter()
        .fold(0_u64, |sum, time| sum.saturating_add(time.runnable as u64));
    let stat = Kstat {
        total: cpu_times(busy / tick, idle / tick),
        cpus: &cpus,
        interrupts: irq::delivered().saturating_add(irq::unclaimed()),
        per_interrupt: &[],
        context_switches: switches,
        // Less the reader's boot-time offset, as Linux's `timens_sub_boottime`.
        boot_time: u64::try_from(
            i128::from(time::realtime_offset())
                - i128::from(crate::syscall::timens::reader_offset(
                    crate::syscall::timens::Shift::Boottime,
                )),
        )
        .unwrap_or(0)
            / NANOS,
        processes: sched::tasks_made(),
        running,
        blocked: 0,
        softirqs: 0,
        per_softirq: [0; kstat::SOFTIRQS],
    };
    let mut out = Vec::new();
    kstat::render(&mut out, &stat);
    Ok(out)
}

/// A processor line: busy ticks as `user`, idle as `idle`; see [`kstat`].
fn cpu_times(user: u64, idle: u64) -> CpuTimes {
    CpuTimes {
        user,
        idle,
        ..CpuTimes::default()
    }
}

/// `/proc/cmdline`: the command line the kernel was started with, and a
/// newline, as Linux writes it. What a program reads its own `ferrix.*`
/// settings from, the stat service's among them.
pub(super) fn cmdline_file(_: &Kernel) -> Result<Vec<u8>> {
    let line = super::command_line();
    let mut out = Vec::new();
    out.try_reserve(line.len() + 1).map_err(|_| Errno::ENOMEM)?;
    out.extend_from_slice(line);
    out.push(b'\n');
    Ok(out)
}

/// `/proc/version`: the release and version `uname` reports, in the sentence
/// Linux writes them in, with the compiler it names being the one that built
/// this kernel.
/// `/proc/ferrix-mce`: the machine check's counts per processor
/// (`L.x86_64.230`). Not Linux's; empty where there is no machine check.
pub(super) fn machine_check(_: &Kernel) -> Result<Vec<u8>> {
    struct Sink(Vec<u8>);
    impl fmt::Write for Sink {
        fn write_str(&mut self, text: &str) -> fmt::Result {
            self.0.extend_from_slice(text.as_bytes());
            Ok(())
        }
    }
    let mut out = Sink(Vec::new());
    let _ = arch::render_machine_check(&mut out);
    Ok(out.0)
}

/// `/proc/ferrix-scrub`: the RAM scrubber's counts and its standing
/// (`docs/RAM-SCRUBBER.md` §3.4). No addresses. Not Linux's.
pub(super) fn scrub(_: &Kernel) -> Result<Vec<u8>> {
    let mut out = alloc::string::String::new();
    let _ = mm::scrub::render(&mut out);
    Ok(out.into_bytes())
}

/// `/proc/ferrix-service`: each processor's service (`docs/CORE-QUARANTINE.md`
/// §3) -- in or out, the tasks it drained while parked (expected 0) and the
/// blocked tasks moved off it at their wake -- and the longest one move
/// held its two queue locks. Not Linux's.
pub(super) fn service(_: &Kernel) -> Result<Vec<u8>> {
    use core::fmt::Write as _;
    let mut out = alloc::string::String::new();
    if let Some(topology) = smp::topology() {
        for cpu in topology.cpus() {
            let index = cpu.logical;
            let _ = writeln!(
                out,
                "cpu{index} service {} drained {} rehomed {}",
                if cpu.in_service() { "in" } else { "out" },
                sched::drained(index),
                sched::rehomed(index),
            );
        }
    }
    let _ = writeln!(out, "move-hold-max-ns {}", sched::move_hold_max());
    Ok(out.into_bytes())
}

/// `/proc/interrupts`: per interrupt number with anything delivered, how
/// many on each processor, in Linux's layout -- a header of `CPU<n>`, then
/// `<number>:` and a count per processor. The source column is the
/// kernel's number alone (`docs/CORE-QUARANTINE.md` §7).
pub(super) fn interrupts(_: &Kernel) -> Result<Vec<u8>> {
    use core::fmt::Write as _;
    let mut out = alloc::string::String::new();
    let cpus = smp::count();
    out.push_str("    ");
    for cpu in 0..cpus {
        let _ = write!(out, " {:>10}", alloc::format!("CPU{cpu}"));
    }
    out.push('\n');
    for irq in 0..irq::COUNTED as u32 {
        let counts: Vec<u32> = (0..cpus).map(|cpu| irq::delivered_on(cpu, irq)).collect();
        if counts.iter().all(|&count| count == 0) {
            continue;
        }
        let _ = write!(out, "{irq:>3}:");
        for count in counts {
            let _ = write!(out, " {count:>10}");
        }
        out.push_str("  ferrix\n");
    }
    Ok(out.into_bytes())
}

/// `/proc/ferrix-mce-retired`: the frames retired for a hardware error, one
/// physical address a line (`L.mm.91`). Root's alone: an address is a fact
/// about the machine's memory a program has no use for.
pub(super) fn retired_frames(_: &Kernel) -> Result<Vec<u8>> {
    let mut frames = [0_u64; mm::RETIRED_CAPACITY];
    let count = mm::retired_frames(&mut frames);
    let mut out = Vec::new();
    for frame in frames.iter().take(count) {
        put(&mut out, format_args!("{:#x}\n", frame * PAGE_SIZE));
    }
    Ok(out)
}

/// `/proc/ferrix-seam`: what crosses the seam (`fs::seam`). Not Linux's.
pub(super) fn seam(_: &Kernel) -> Result<Vec<u8>> {
    Ok(fs::seam::render())
}

pub(super) fn version(_: &Kernel) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    put(
        &mut out,
        format_args!("Linux version {RELEASE} (ferrix@ferrix) (rustc) {VERSION}\n"),
    );
    Ok(out)
}

/// `/proc/partitions`: a row per disk registered in `/dev`, in registration
/// order, its size in 1 KiB blocks as Linux counts them — sectors times the
/// sector size over 1024 — and empty, header too, with none. Partitions of a
/// disk are not rows yet: nothing here reads a partition table.
pub(super) fn partitions(_: &Kernel) -> Result<Vec<u8>> {
    let mut disks: Vec<(Vec<u8>, u32, u32, u64)> = Vec::new();
    devfs::for_each_block(|name, major, minor, device| {
        disks.push((
            name.to_vec(),
            major,
            minor,
            block::size_in_bytes(device) / 1024,
        ));
    });
    let rows: Vec<Partition<'_>> = disks
        .iter()
        .map(|(name, major, minor, blocks)| Partition {
            major: *major,
            minor: *minor,
            blocks: *blocks,
            name,
        })
        .collect();
    let mut out = Vec::new();
    partitions::render(&mut out, &rows);
    Ok(out)
}

// -- /proc/sys ------------------------------------------------------------------

/// A string value.
fn string(value: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    sysctl::string(&mut out, value);
    out
}

/// A number value.
fn number(value: u64) -> Vec<u8> {
    let mut out = Vec::new();
    sysctl::number(&mut out, value);
    out
}

/// `kernel/ostype`: `uname -s`.
pub(super) fn ostype(_: &Kernel) -> Result<Vec<u8>> {
    Ok(string(SYSNAME.as_bytes()))
}

/// `kernel/osrelease`: `uname -r`.
pub(super) fn osrelease(_: &Kernel) -> Result<Vec<u8>> {
    Ok(string(RELEASE.as_bytes()))
}

/// `kernel/version`: `uname -v`.
pub(super) fn sys_version(_: &Kernel) -> Result<Vec<u8>> {
    Ok(string(VERSION.as_bytes()))
}

/// `kernel/hostname`: `uname -n`.
pub(super) fn hostname(_: &Kernel) -> Result<Vec<u8>> {
    Ok(string(&nsproxy::acting().uts.hostname()))
}

/// `kernel/domainname`: the domain name `uname` reports.
pub(super) fn domainname(_: &Kernel) -> Result<Vec<u8>> {
    Ok(string(&nsproxy::acting().uts.domainname()))
}

/// `/proc/<pid>/oom_score_adj`: see `Process::oom_score_adj`.
pub(super) fn oom_score_adj(process: &Process) -> Result<Vec<u8>> {
    let mut out = alloc::format!("{}", process.oom_score_adj()).into_bytes();
    out.push(b'\n');
    Ok(out)
}

/// A write to `/proc/<pid>/oom_score_adj`: a decimal from -1000 to 1000,
/// with the newline `echo` gives it, or `EINVAL`, as `oom_score_adj_write`
/// answers.
pub(super) fn set_oom_score_adj(process: &Process, data: &[u8]) -> Result<usize> {
    let value = core::str::from_utf8(data)
        .ok()
        .and_then(|text| text.trim().parse::<i32>().ok())
        .filter(|value| (-1000..=1000).contains(value))
        .ok_or(Errno::EINVAL)?;
    process.set_oom_score_adj(value);
    Ok(data.len())
}

/// The id a namespace shows for one it has no mapping of: Linux's
/// `DEFAULT_OVERFLOWUID` and `DEFAULT_OVERFLOWGID`, nobody and nogroup.
const OVERFLOW_ID: u64 = 65534;

/// `kernel/overflowuid`: the uid shown for one that cannot be shown, which
/// bubblewrap reads before it makes a sandbox and cannot run without
/// (`docs/NAMESPACES.md` §1.2). Read-only here: nothing in the kernel shows
/// another.
pub(super) fn overflowuid(_: &Kernel) -> Result<Vec<u8>> {
    Ok(number(OVERFLOW_ID))
}

/// `kernel/cap_last_cap`: the highest capability number, which libcap reads
/// to size its sets.
pub(super) fn cap_last_cap(_: &Kernel) -> Result<Vec<u8>> {
    Ok(number(u64::from(crate::syscall::credentials::CAP_LAST_CAP)))
}

/// `kernel/ngroups_max`: most supplementary groups a process may have.
pub(super) fn ngroups_max(_: &Kernel) -> Result<Vec<u8>> {
    Ok(number(65_536))
}

/// `user/max_user_namespaces`: most user namespaces alive at once, which
/// [`userns::create`] holds to.
pub(super) fn max_user_namespaces(_: &Kernel) -> Result<Vec<u8>> {
    Ok(number(u64::from(userns::MAX_NAMESPACES)))
}

/// `kernel/overflowgid`: [`overflowuid`]'s group.
pub(super) fn overflowgid(_: &Kernel) -> Result<Vec<u8>> {
    Ok(number(OVERFLOW_ID))
}

/// `kernel/pid_max`: one past the highest pid the registry hands out.
pub(super) fn pid_max(_: &Kernel) -> Result<Vec<u8>> {
    Ok(number(u64::from(PID_MAX)))
}

/// `vm/memfd_noexec`: the scope `memfd_create` obeys in the reader's pid
/// namespace (`syscall::memfd`).
pub(super) fn memfd_noexec(_: &Kernel) -> Result<Vec<u8>> {
    let reader = userns::acting();
    Ok(number(u64::from(memfd::noexec_scope(reader.as_deref()))))
}

/// A write to `vm/memfd_noexec`: the writer's pid namespace's scope, as
/// the run-time setting entry judges it (`crate::setters`). `EPERM` with no
/// process to judge.
pub(super) fn set_memfd_noexec(_: &Kernel, data: &[u8]) -> Result<usize> {
    let writer = userns::acting().ok_or(Errno::EPERM)?;
    crate::setters::sysctl_memfd_noexec(&writer, data)
}

/// A write to `kernel/hostname`, a run-time setting (`crate::setters`).
pub(super) fn set_hostname(kernel: &Kernel, data: &[u8]) -> Result<usize> {
    crate::setters::sysctl_hostname(kernel, data)
}

/// A write to `kernel/domainname`, a run-time setting (`crate::setters`).
pub(super) fn set_domainname(kernel: &Kernel, data: &[u8]) -> Result<usize> {
    crate::setters::sysctl_domainname(kernel, data)
}

/// `vm/overcommit_memory`: 1, Linux's `OVERCOMMIT_ALWAYS`.
///
/// No mapping is refused for want of memory here: an object is a promise of
/// pages that the first touch of each pays for (`Vmo::committed`), and a
/// touch that finds no frame fails then, never the `mmap`. That is mode 1,
/// not Linux's default heuristic 0, which refuses a request plainly too
/// large up front.
///
/// Programs read it to choose how to give memory back. jemalloc, which
/// `rustc` links, does at start: on a system it believes does not
/// overcommit it decommits by mapping `PROT_NONE` over what it frees and
/// maps it back when it needs it, a `MAP_FIXED` pair each time, and with no
/// file to read that is what it believes.
pub(super) fn overcommit_memory(_: &Kernel) -> Result<Vec<u8>> {
    Ok(number(OVERCOMMIT_ALWAYS))
}

/// Linux's `OVERCOMMIT_ALWAYS`, from `include/uapi/linux/mman.h`.
pub(super) const OVERCOMMIT_ALWAYS: u64 = 1;

/// `fs/nr_open`: the most `RLIMIT_NOFILE` may be raised to.
pub(super) fn nr_open(_: &Kernel) -> Result<Vec<u8>> {
    Ok(number(u64::from(MAX_LIMIT)))
}

/// `fs/file-max`: `LONG_MAX`, which is no limit.
///
/// Linux's limit on files open across the system, which it sizes from memory
/// at boot and checks when a file is opened. Nothing here counts files open
/// across the system, so nothing limits them, and the value that says so is
/// the largest the sysctl accepts: `LONG_MAX` of the kernel's word, the number
/// systemd writes into it to mean unlimited.
pub(super) fn file_max(_: &Kernel) -> Result<Vec<u8>> {
    Ok(number(isize::MAX.unsigned_abs() as u64))
}

/// `/proc/sys/fs/mount-max`: the most mounts one namespace holds, its root
/// included, past which a mount, a bind or a copy is `ENOSPC`
/// (`ferrix_vfs::MOUNT_MAX`, Linux's default). Read-only here: a limit to
/// print, not one to raise.
pub(super) fn mount_max(_: &Kernel) -> Result<Vec<u8>> {
    Ok(number(ferrix_vfs::MOUNT_MAX as u64))
}

// -- A process ----------------------------------------------------------------

/// `/proc/<pid>/cmdline`: each argument followed by a NUL.
pub(super) fn cmdline(process: &Process) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    for arg in process.args() {
        out.extend_from_slice(&arg);
        out.push(0);
    }
    Ok(out)
}

/// Who a process that a fault ended was, for the line the kernel log says
/// beside the core's `ended by signal` (`docs/LOGGING.md` §18, crash
/// records): its name, the path it was started from (` (deleted)` as
/// `/proc/<pid>/exe` shows it), the file mapping `pc` is in with `pc`'s
/// offset into that file, and its command line, arguments joined by spaces
/// and cut at 512 bytes, each field with its control bytes as spaces. Read
/// while the faulting thread still runs in the process, so its address
/// space is all there: after the end, nothing is.
pub(super) fn crash_identity(process: &Process, pc: u64) -> Vec<u8> {
    // Every field is said with its control bytes as spaces: a name or a
    // path can hold a newline, and the line must stay one line.
    let clean = |out: &mut Vec<u8>, bytes: &[u8]| {
        out.extend(bytes.iter().map(|&byte| {
            if byte < 0x20 || byte == 0x7f {
                b' '
            } else {
                byte
            }
        }));
    };
    let mut out = Vec::new();
    clean(
        &mut out,
        &attributes::name_bytes(&attributes::name_of(process)),
    );
    out.extend_from_slice(b" exe ");
    clean(
        &mut out,
        &exe(process).unwrap_or_else(|_| Vec::from(&b"?"[..])),
    );
    out.extend_from_slice(b" at ");
    let root = process.fs_context().lock().root.clone();
    let module = process.space().regions().ok().and_then(|regions| {
        let region = regions.into_iter().find(|region| holds(region, pc))?;
        let (id, offset) = region.file?;
        let file = process
            .space()
            .mapped_file(id)?
            .downcast::<OpenFile>()
            .ok()?;
        let mut name = located(file.location(), &root);
        let into = pc.saturating_sub(region.start).saturating_add(offset);
        name.extend_from_slice(alloc::format!("+{into:#x}").as_bytes());
        Some(name)
    });
    clean(&mut out, module.as_deref().unwrap_or(b"?"));
    out.extend_from_slice(b" cmdline ");
    clean(&mut out, &process.args_prefix(512));
    out
}

/// `/proc/<pid>/cgroup`: the one line of the unified hierarchy, `0::/path`,
/// naming the cgroup -- the job -- the process is in, as the reader's cgroup
/// namespace sees it: relative to that namespace's root, and climbing out of
/// it with `/..` for a cgroup that is not beneath it (`docs/NAMESPACES.md`
/// §12).
pub(super) fn cgroup(process: &Process) -> Result<Vec<u8>> {
    let reader = nsproxy::acting().cgroup;
    fs::cgroupfs::proc_cgroup(&process.job(), reader.root())
}

/// `/proc/<pid>/ns/uts`'s text, `uts:[N]`.
pub(super) fn uts_namespace(process: &Process) -> Result<Vec<u8>> {
    Ok(alloc::format!("uts:[{}]", process.nsproxy().uts.id()).into_bytes())
}

/// `/proc/<pid>/ns/ipc`'s text, `ipc:[N]`.
pub(super) fn ipc_namespace(process: &Process) -> Result<Vec<u8>> {
    Ok(alloc::format!("ipc:[{}]", process.nsproxy().ipc.id()).into_bytes())
}

/// `/proc/<pid>/ns/cgroup`'s text, `cgroup:[N]`.
pub(super) fn cgroup_namespace(process: &Process) -> Result<Vec<u8>> {
    Ok(alloc::format!("cgroup:[{}]", process.nsproxy().cgroup.id()).into_bytes())
}

/// `/proc/<pid>/comm`: the name of its first thread, as Linux shows the
/// thread-group leader's.
pub(super) fn comm(process: &Process) -> Result<Vec<u8>> {
    let mut out = attributes::name_bytes(&attributes::name_of(process));
    out.push(b'\n');
    Ok(out)
}

/// A write to `/proc/<pid>/comm`: names the first thread, for a writer in
/// the same process (`attributes::write_comm`).
pub(super) fn set_comm(process: &Process, data: &[u8]) -> Result<usize> {
    let leader = process.thread_by_tid(process.pid()).ok_or(Errno::ESRCH)?;
    let writer = process::current();
    attributes::write_comm(writer.as_deref(), &leader, data)
}

/// `/proc/<pid>/task/<tid>/comm`: the thread's own name.
pub(super) fn thread_comm(of: &ThreadOf) -> Result<Vec<u8>> {
    let mut out = shown_name(&of.process, of.tid);
    out.push(b'\n');
    Ok(out)
}

/// A write to `/proc/<pid>/task/<tid>/comm`: names that thread, for a
/// writer in the same process, as `pthread_setname_np` does for a thread
/// other than its caller (`attributes::write_comm`).
pub(super) fn set_thread_comm(of: &ThreadOf, data: &[u8]) -> Result<usize> {
    let thread = of.process.thread_by_tid(of.tid).ok_or(Errno::ESRCH)?;
    let writer = process::current();
    attributes::write_comm(writer.as_deref(), &thread, data)
}

/// The name thread `tid` of `process` shows in its `comm`, `stat` and
/// `status`: its own, or the process's when no live thread has that id.
fn shown_name(process: &Process, tid: u32) -> Vec<u8> {
    let name = process.thread_by_tid(tid).map_or_else(
        || attributes::name_of(process),
        |thread| attributes::name_of_thread(&thread),
    );
    attributes::name_bytes(&name)
}

/// `/proc/<pid>/exe`: the path of the file it was started from, from its own
/// root, with ` (deleted)` after a file since removed, as Linux reads it; the
/// path it was recorded as for a program from no file; or `ENOENT` for a
/// process nothing was started in.
pub(super) fn exe(process: &Process) -> Result<Vec<u8>> {
    if let Some(at) = process.exe_location() {
        let root = process.fs_context().lock().root.clone();
        return Ok(located(&at, &root));
    }
    let exe = process.exe();
    if exe.is_empty() {
        return Err(Errno::ENOENT);
    }
    Ok(exe)
}

/// `/proc/<pid>/fd/<fd>`: the path the descriptor was opened at, from the
/// process's own root, with ` (deleted)` after a name that has since been
/// removed — which is how a program recovers an unlinked temporary file.
pub(super) fn descriptor(process: &Process, fd: i32) -> Result<Vec<u8>> {
    let file = process
        .files()
        .lock()
        .get(fd)
        .map(Arc::clone)
        .map_err(|_| Errno::ENOENT)?;
    let root = process.fs_context().lock().root.clone();
    Ok(located(file.location(), &root))
}

/// `/proc/<pid>/fdinfo/<fd>`: the open file's position, its access mode, the
/// mount it is on and its inode, as Linux's first lines are; and for an
/// epoll set a line for each registration whose file is still open, as
/// Linux's `ep_show_fdinfo` writes it.
pub(super) fn fdinfo(process: &Process, fd: i32) -> Result<Vec<u8>> {
    let file = process
        .files()
        .lock()
        .get(fd)
        .map(Arc::clone)
        .map_err(|_| Errno::ENOENT)?;
    let access = match (file.readable(), file.writable()) {
        (true, true) => 2,
        (false, true) => 1,
        _ => 0,
    };
    let mount = file.location().mount.id();
    let inode = file.inode().metadata().ino;
    let mut out = Vec::new();
    put(
        &mut out,
        format_args!(
            "pos:\t{}\nflags:\t0{access:o}\nmnt_id:\t{mount}\nino:\t{inode}\n",
            file.offset()
        ),
    );
    if let Some(set) = fs::epoll::of(&file) {
        for shown in set.shown()? {
            let Some(target) = shown.file.upgrade() else {
                continue;
            };
            let device = fs::namespace()
                .stat(target.location())
                .map_or(0, |stat| stat.dev);
            put(
                &mut out,
                format_args!(
                    "tfd: {:8} events: {:8x} data: {:16x}  pos:{} ino:{:x} sdev:{device:x}\n",
                    shown.fd,
                    shown.events,
                    shown.data,
                    target.offset(),
                    target.inode().metadata().ino,
                ),
            );
        }
        // Ferrix's own line, after Linux's: how many registrations every wait
        // looks at, whatever woke (`docs/BLOCK-AND-WAKE.md` §4.3).
        put(
            &mut out,
            format_args!("walked:\t{}\n", set.registrations_walked()),
        );
    }
    Ok(out)
}

/// `/proc/<pid>/cwd`: the working directory, as `getcwd` would give it —
/// with ` (deleted)` after a directory since removed, where `getcwd` answers
/// `ENOENT` instead, as Linux's link and system call differ too.
pub(super) fn cwd(process: &Process) -> Result<Vec<u8>> {
    let (cwd, root) = {
        let context = process.fs_context().lock();
        (context.cwd.clone(), context.root.clone())
    };
    Ok(located(&cwd, &root))
}

/// `/proc/<pid>/root`: the process's root, from itself, which is `/`.
pub(super) fn root(process: &Process) -> Result<Vec<u8>> {
    let root = process.fs_context().lock().root.clone();
    Ok(located(&root, &root))
}

/// Where `at` is, from `root`, marked ` (deleted)` if its name is gone.
///
/// The locations are clones taken under the process's lock and used with it
/// released: the path walks parent dentries, and the last reference to a
/// location may release a chain of them.
fn located(at: &Location, root: &Location) -> Vec<u8> {
    let mut path = fs::namespace().path_of(at, root);
    if at.dentry.is_unhashed() {
        path.extend_from_slice(b" (deleted)");
    }
    path
}

/// `/proc/<pid>/maps`.
///
/// A file mapping is named by its file's path, with the offset, device and
/// inode Linux prints for one, and ` (deleted)` after a file since removed.
/// That includes the program's own image and its linker's, whose pages the
/// loader maps from their files. What the loader copied instead -- the
/// partial pages at a segment's ends, `.bss`, an image from no file -- is
/// anonymous, as is everything else, since a file's offset, device and inode
/// there would describe a mapping that does not exist. So a segment shows as
/// its file's pages with an anonymous page or two either side, where Linux,
/// which maps the partial pages from the file too, shows one run. The
/// anonymous names are the ones the process knows — `[heap]` for the regions
/// `brk` made, `[stack]` for the one holding the stack pointer it was started
/// with, and `[vdso]` and `[vvar]` for the vDSO's image and the data page
/// below it.
///
/// Every allocation is fallible, and none grows with the file: each line is
/// formatted into a buffer reserved for its longest form, then appended to
/// page-sized [`Chunks`]. A process with tens of thousands of regions has a
/// file of several MiB, more than one heap block can hold, and a single
/// buffer grown to it stopped the machine (FX-0008); now its open gets the
/// whole file, or `ENOMEM` when memory or the opener's job limit runs out.
pub(super) fn maps(process: &Process) -> Result<Chunks<JobMeter>> {
    let heap = process.heap_range();
    let stack = start_stack(process);
    let vdso = process.startup().map_or(0, |startup| startup.vdso);
    let vvar = vdso.saturating_sub(PAGE_SIZE);
    let root = process.fs_context().lock().root.clone();
    let mut out = Chunks::metered(JobMeter::new()?);
    let mut line = Vec::new();
    let mut line_charge = Charge::bytes(0).map_err(|_| Errno::ENOMEM)?;
    let regions = process.space().regions().map_err(|_| Errno::ENOMEM)?;
    for region in regions {
        let file = region.file.and_then(|(id, offset)| {
            let file = process
                .space()
                .mapped_file(id)?
                .downcast::<OpenFile>()
                .ok()?;
            Some((file, offset))
        });
        let path;
        let (offset, dev, inode, name): (u64, u64, u64, Option<&[u8]>) = match &file {
            Some((file, offset)) => {
                path = located(file.location(), &root);
                let stat = fs::namespace().stat(file.location()).ok();
                (
                    *offset,
                    stat.map_or(0, |stat| stat.dev),
                    stat.map_or(0, |stat| stat.metadata.ino),
                    Some(path.as_slice()),
                )
            }
            None if heap.is_some_and(|(start, end)| region.start < end && start < region.end) => {
                (0, 0, 0, Some(b"[heap]"))
            }
            None if holds(&region, stack) => (0, 0, 0, Some(b"[stack]")),
            None if vdso != 0 && region.start == vdso => (0, 0, 0, Some(b"[vdso]")),
            None if vdso != 0 && region.start == vvar => (0, 0, 0, Some(b"[vvar]")),
            None => (0, 0, 0, None),
        };
        let mapping = Mapping {
            start: region.start,
            end: region.end,
            read: region.flags.read,
            write: region.flags.write,
            execute: region.flags.execute,
            shared: region.flags.shared,
            offset,
            major: crate::syscall::stat::major(dev),
            minor: crate::syscall::stat::minor(dev),
            inode,
            name,
        };
        line.clear();
        let longest = maps::longest_line(name.map_or(0, <[u8]>::len));
        ferrix_kmem::reserve(&mut line, longest, &mut line_charge).map_err(|_| Errno::ENOMEM)?;
        maps::render(&mut line, &mapping, Width::native()).map_err(|_| Errno::ENOMEM)?;
        out.try_extend_from_slice(&line)
            .map_err(|_| Errno::ENOMEM)?;
    }
    Ok(out)
}

/// The stack pointer the process's program was started with, or zero: what
/// names `[stack]`.
fn start_stack(process: &Process) -> u64 {
    process.startup().map_or(0, |startup| startup.stack)
}

/// Whether a region holds an address, zero never being one.
fn holds(region: &Region, address: u64) -> bool {
    address != 0 && region.start <= address && address < region.end
}

/// What `status` and `stat` say about a process's memory, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Memory {
    /// Everything mapped.
    size: u64,
    /// The `mlock`ed part.
    locked: u64,
    /// Private writable memory that is not the stack.
    data: u64,
    /// The stack.
    stack: u64,
}

impl Memory {
    /// From the totals the region map keeps and the one region holding the
    /// stack pointer (`L.user.238`): no walk of the regions. The stack's
    /// region counts as the stack and not as data, as [`Memory::walked`]
    /// counts it.
    pub(super) fn of(process: &Process) -> Memory {
        let stack_pointer = start_stack(process);
        let (totals, holder) = process.space().region_totals(stack_pointer);
        let stack = holder.filter(|region| holds(region, stack_pointer));
        let bytes = |region: &Region| region.end.saturating_sub(region.start);
        let stack_data = stack
            .filter(|region| region.flags.write && !region.flags.shared)
            .map_or(0, |region| bytes(&region));
        Memory {
            size: totals.mapped,
            locked: totals.locked,
            data: totals.private_writable.saturating_sub(stack_data),
            stack: stack.map_or(0, |region| bytes(&region)),
        }
    }
}

// CHECKS-ONLY: fs/procfs/check.rs
/// [`Memory::of`] by a walk of every region, as every read made it
/// before the map kept the totals: what those are held to.
pub(super) fn walked_memory(process: &Process) -> Memory {
    let stack_pointer = start_stack(process);
    let mut memory = Memory {
        size: 0,
        locked: 0,
        data: 0,
        stack: 0,
    };
    process.space().with_regions(|regions| {
        for region in regions {
            let bytes = region.end.saturating_sub(region.start);
            memory.size = memory.size.saturating_add(bytes);
            if region.flags.locked {
                memory.locked = memory.locked.saturating_add(bytes);
            }
            if holds(&region, stack_pointer) {
                memory.stack = memory.stack.saturating_add(bytes);
            } else if region.flags.write && !region.flags.shared {
                memory.data = memory.data.saturating_add(bytes);
            }
        }
    });
    memory
}

/// What the thread numbered `tid` of `process` is doing, as Linux 7.0's
/// `stat` and `status` report it on the same programs:
///
/// * `Z` once the process has ended and is waiting to be reaped, whether it
///   exited, was killed, or was killed while stopped; and for a leader that
///   has ended while other threads of its process run.
/// * `T` while it is stopped by a signal, whatever its threads were doing.
/// * `t` while a fault of it is held for `/dev/ferrix-crashes`.
/// * `D` while the thread waits in `vfork` for its child to let go.
/// * `R` for a thread that is running or waiting its turn, and `S` for one
///   waiting for something.
///
/// `t` is otherwise a tracer's stop, and nothing traces a process here.
fn state_of(process: &Process, tid: u32) -> State {
    if process.is_released() {
        return State::Zombie;
    }
    if process.is_stopped() {
        return State::Stopped;
    }
    // Held for a crash reader (`fs::crashes`): stopped as a tracer stops
    // it, which no parent is told of.
    if process.is_held() {
        return State::TracingStop;
    }
    // The reader is running, whether or not its process lists it: one the
    // kernel runs for a check lists neither its thread nor its task.
    let reader = crate::syscall::thread::current_of(process);
    if reader.is_some_and(|reader| reader.tid() == tid) {
        return State::Running;
    }
    let threads = process.threads();
    let Some(thread) = threads.iter().find(|thread| thread.tid() == tid) else {
        return if threads.is_empty() {
            State::Sleeping
        } else {
            State::Zombie
        };
    };
    if thread.in_vfork() {
        return State::DiskSleep;
    }
    let task = process
        .tasks()
        .into_iter()
        .find(|task| crate::syscall::thread::of_task(task).is_some_and(|of| of.tid() == tid));
    match task {
        Some(task) if !task.is_blocked() => State::Running,
        _ => State::Sleeping,
    }
}

/// The pids `status` and `stat` tell, as the reading process's namespace
/// numbers them (`docs/PIDNS.md` §6).
struct Shown {
    /// The process's own.
    tgid: u32,
    /// The thread's.
    pid: u32,
    /// Its parent's, or zero.
    ppid: u32,
    /// Its group's and its session's.
    pgrp: u32,
    /// See `pgrp`.
    session: u32,
    /// The `NS*` lines' numbers, empty for a process in the first namespace
    /// read from it.
    nstgid: Vec<u32>,
    /// See `nstgid`.
    nspid: Vec<u32>,
    /// See `nstgid`.
    nspgid: Vec<u32>,
    /// See `nstgid`.
    nssid: Vec<u32>,
}

/// What the reading process is told of thread `tid` of `process`.
fn pids_shown(process: &Process, tid: u32) -> Shown {
    let Some(reader) = userns::acting() else {
        return Shown {
            tgid: process.pid(),
            pid: tid,
            ppid: process.parent().map_or(0, |parent| parent.pid()),
            pgrp: process.pgid(),
            session: process.sid(),
            nstgid: Vec::new(),
            nspid: Vec::new(),
            nspgid: Vec::new(),
            nssid: Vec::new(),
        };
    };
    let level = reader
        .numbers()
        .map_or(0, |numbers| numbers.namespace().level());
    let nested = level > 0 || process.numbers().is_some();
    let thread = process.thread_by_tid(tid);
    let thread_numbers = thread.as_ref().and_then(|thread| thread.numbers());
    let tgid = pidns::to_user(&reader, process);
    let pid = if tid == process.pid() {
        tgid
    } else {
        thread
            .as_ref()
            .map_or(0, |thread| pidns::tid_to_user(&reader, thread))
    };
    let chain = |numbers: Option<&Arc<pidns::Numbers>>| {
        if nested {
            pidns::status_chain(numbers, level)
        } else {
            Vec::new()
        }
    };
    Shown {
        tgid,
        pid,
        ppid: process.parent_pid_in(&reader),
        pgrp: process.pgid_in(&reader),
        session: process.sid_in(&reader),
        nstgid: chain(process.numbers()),
        nspid: chain(thread_numbers.as_ref().or(process.numbers())),
        nspgid: chain(process.group_record().as_ref()),
        nssid: chain(process.session_record().as_ref()),
    }
}

/// Processors online, which every process may run on.
fn online_cpus() -> u32 {
    smp::topology().map_or(1, |topology| {
        u32::try_from(topology.online()).unwrap_or(u32::MAX)
    })
}

/// Its threads that have not begun to end, and never fewer than one: a
/// process the kernel made for a check runs a task without listing a thread,
/// and every process Linux shows has at least its main thread.
pub(super) fn thread_count(process: &Process) -> u32 {
    u32::try_from(process.threads().len())
        .unwrap_or(u32::MAX)
        .max(1)
}

/// `/proc/<pid>/status`.
///
/// `Umask` is the mask the process keeps and `umask` changes. `Uid` and `Gid`
/// are its real, effective, saved and filesystem ids, in that order.
pub(super) fn status(process: &Process) -> Result<Vec<u8>> {
    status_of(process, process.pid())
}

/// `/proc/<pid>/task/<tid>/status`: the process's, with the thread's own id
/// in `Pid`.
pub(super) fn thread_status(of: &ThreadOf) -> Result<Vec<u8>> {
    status_of(&of.process, of.tid)
}

/// A status file, for the thread numbered `tid` of `process`.
fn status_of(process: &Process, tid: u32) -> Result<Vec<u8>> {
    let reader = reader_namespace();
    let shown = |kind: IdKind, id: u32| userns::from_kid_munged(&reader, kind, id);
    let (uid, gid, caps) = process.with_credentials(|ids| {
        (
            [
                shown(IdKind::User, ids.user.real),
                shown(IdKind::User, ids.user.effective),
                shown(IdKind::User, ids.user.saved),
                shown(IdKind::User, ids.user.filesystem),
            ],
            [
                shown(IdKind::Group, ids.group.real),
                shown(IdKind::Group, ids.group.effective),
                shown(IdKind::Group, ids.group.saved),
                shown(IdKind::Group, ids.group.filesystem),
            ],
            capability_lines(ids),
        )
    });
    let memory = Memory::of(process);
    let resident = process.space().resident();
    let seen = pids_shown(process, tid);
    let name = shown_name(process, tid);
    // The thread's own seccomp mode and filter count, as Linux keeps them per
    // thread: the thread numbered `tid`, or the process's first live one when
    // that has gone, or none for a process that has ended.
    let seccomp = process
        .thread_by_tid(tid)
        .or_else(|| process.threads().into_iter().next())
        .map_or((0, 0), |thread| {
            thread.read_seccomp(|state| (state.mode().number(), state.filters()))
        });
    // Slots in the table as Linux sizes one: a power of two, 64 at least.
    let highest = process.files().lock().iter().map(|(fd, _)| fd).last();
    let fd_size = highest
        .and_then(|fd| u32::try_from(fd).ok())
        .map_or(64, |fd| fd.saturating_add(1).next_power_of_two().max(64));
    let signals = signal_masks(process, tid);
    let status = Status {
        name: &name,
        umask: process.umask(),
        state: state_of(process, tid),
        tgid: seen.tgid,
        pid: seen.pid,
        nstgid: &seen.nstgid,
        nspid: &seen.nspid,
        nspgid: &seen.nspgid,
        nssid: &seen.nssid,
        ppid: seen.ppid,
        uid,
        gid,
        fd_size,
        vm_size: memory.size / 1024,
        vm_locked: memory.locked / 1024,
        vm_rss: resident.total() * (PAGE_SIZE / 1024),
        rss_anon: resident.anon * (PAGE_SIZE / 1024),
        rss_file: resident.file * (PAGE_SIZE / 1024),
        rss_shmem: resident.shmem * (PAGE_SIZE / 1024),
        vm_data: memory.data / 1024,
        vm_stack: memory.stack / 1024,
        threads: thread_count(process),
        no_new_privs: attributes::get(process).no_new_privs,
        seccomp: seccomp.0,
        seccomp_filters: seccomp.1,
        cpus: online_cpus(),
        signals,
    };
    let mut out = Vec::new();
    status::render(&mut out, &status);
    out.extend_from_slice(caps.as_bytes());
    // Last, as Linux prints them: the thread's own switches, the first
    // thread's for `/proc/<pid>/status` as Linux gives the leader's.
    let times = thread_times(process, tid);
    out.extend_from_slice(
        alloc::format!(
            "voluntary_ctxt_switches:\t{}\nnonvoluntary_ctxt_switches:\t{}\n",
            times.voluntary,
            times.involuntary
        )
        .as_bytes(),
    );
    Ok(out)
}

/// `status`'s signal lines for the thread numbered `tid` of `process`, or
/// its first live one when that has gone: what is pending for the thread
/// and for the process, what the thread blocks, and the dispositions. A
/// process with no thread left shows its dispositions and shared queue only.
fn signal_masks(process: &Process, tid: u32) -> SignalMasks {
    const RLIMIT_SIGPENDING: u32 = 11;
    let queue_limit = crate::syscall::limits::limit_of(process, RLIMIT_SIGPENDING)
        .map_or(u64::MAX, |limit| limit.soft);
    let thread = process
        .thread_by_tid(tid)
        .or_else(|| process.threads().into_iter().next());
    let (pending, shared_pending, blocked, (ignored, caught)) = match thread {
        Some(thread) => thread.with_signals(|shared, own| {
            (
                own.pending(),
                shared.pending(),
                own.blocked(),
                shared.ignored_and_caught(),
            )
        }),
        None => {
            process.with_signals(|shared| (0, shared.pending(), 0, shared.ignored_and_caught()))
        }
    };
    SignalMasks {
        queued: u64::from((pending | shared_pending).count_ones()),
        queue_limit,
        pending,
        shared_pending,
        blocked,
        ignored,
        caught,
    }
}

/// The `Cap*` lines of `status`. In the first namespace an effective uid of 0
/// stands for every capability and the sets are not enforced, so they read as
/// `capget` reports them; in a child they are the real ones.
fn capability_lines(
    credentials: &crate::syscall::credentials::Credentials,
) -> alloc::string::String {
    let [effective, permitted, inheritable] = if !credentials.user_ns.is_first() {
        [
            credentials.caps.effective,
            credentials.caps.permitted,
            credentials.caps.inheritable,
        ]
    } else if credentials.privileged() {
        [userns::FULL, userns::FULL, 0]
    } else {
        [0, 0, 0]
    };
    alloc::format!(
        "CapInh:\t{inheritable:016x}\nCapPrm:\t{permitted:016x}\nCapEff:\t{effective:016x}\n\
         CapBnd:\t{:016x}\nCapAmb:\t{:016x}\n",
        credentials.caps.bounding,
        0_u64
    )
}

/// `/proc/<pid>/stat`.
///
/// Its times are the whole process's: every thread's, as Linux's
/// `/proc/<pid>/stat` sums the thread group. Until they were counted here,
/// `top` and `ps` said every process was idle.
pub(super) fn stat(process: &Process) -> Result<Vec<u8>> {
    let _ = sched::current_runtime();
    // Every processor's running task charged up to now as well: one alone
    // on its processor gets no tick and is charged only when something
    // happens there, so without this a thread spinning alone read as
    // having run nothing, and then, at its next charge, as having run the
    // whole gap at once -- more than 100% of a window in `top`.
    sched::charge_running();
    stat_of(process, process.pid(), Times::of(process.tasks().iter()))
}

/// `/proc/<pid>/task/<tid>/stat`: the process's, with the thread's own id
/// first and the thread's own times, as Linux's per-thread `stat` has them.
///
/// The first thread's too. Its id is the process's, and until 2026-10-10 a
/// `stat` asked for under that id was given the process's sum wherever it
/// was read, so `/proc/<pid>/task/<pid>/stat` counted every other thread's
/// time as the first thread's: `top -H` and a sampler reading a thread at a
/// time charged a program's main thread with what its workers had used.
pub(super) fn thread_stat(of: &ThreadOf) -> Result<Vec<u8>> {
    stat_of(&of.process, of.tid, thread_times(&of.process, of.tid))
}

/// What thread `tid` of `process` has run for, and how often it was
/// switched away from: what its task was charged, up to now if it is the
/// thread asking and up to its processor's last charge otherwise, as
/// [`time::process_runtime`] counts each.
fn thread_times(process: &Process, tid: u32) -> Times {
    let _ = sched::current_runtime();
    // Every processor's running task charged up to now as well: one alone
    // on its processor gets no tick and is charged only when something
    // happens there, so without this a thread spinning alone read as
    // having run nothing, and then, at its next charge, as having run the
    // whole gap at once -- more than 100% of a window in `top`.
    sched::charge_running();
    let tasks = process.tasks();
    Times::of(tasks.iter().filter(|task| {
        crate::syscall::thread::of_task(task).is_some_and(|thread| thread.tid() == tid)
    }))
}

/// Processor time and switches, summed over some tasks: `stat`'s `utime`
/// and `stime` (the runtime less its kernel time, and the kernel time,
/// `sched::vtime`), and `status`'s two switch counts.
#[derive(Clone, Copy, Default)]
struct Times {
    /// Nanoseconds run.
    runtime: u64,
    /// Nanoseconds of `runtime` spent in the kernel.
    kernel: u64,
    /// Switches away while blocked, asleep or dead.
    voluntary: u64,
    /// Switches away while still runnable.
    involuntary: u64,
}

impl Times {
    /// The sums over `tasks`.
    fn of<'a>(tasks: impl Iterator<Item = &'a Arc<sched::Task>>) -> Times {
        tasks.fold(Times::default(), |sum, task| Times {
            runtime: sum.runtime.saturating_add(task.runtime()),
            kernel: sum.kernel.saturating_add(task.kernel_time()),
            voluntary: sum.voluntary.saturating_add(task.voluntary_switches()),
            involuntary: sum.involuntary.saturating_add(task.involuntary_switches()),
        })
    }
}

/// The console's device, 5:1, as `stat`'s `tty_nr` encodes a device:
/// `new_encode_dev`, the minor's low byte, then the major.
const CONSOLE_TTY_NR: u32 = 5 << 8 | 1;

/// `stat`'s `tty_nr` and `tpgid` for a process in `session`: the console
/// and its foreground group when the console is that session's controlling
/// terminal, and Linux's "none", 0 and -1, otherwise.
///
/// A pseudo-terminal's session has one too, but nothing maps a session to
/// its pty, so such a process reads as having none, as every process did
/// before `setsid` was answered.
fn controlling_terminal(session: u32) -> (u32, i32) {
    let (holder, foreground) = fs::terminal::with(|t| (t.session, t.foreground));
    if session == 0 || holder != session {
        return (0, -1);
    }
    let tpgid = match foreground {
        0 => -1,
        group => i32::try_from(group).unwrap_or(-1),
    };
    (CONSOLE_TTY_NR, tpgid)
}

/// A stat file, for the thread numbered `tid` of `process`, reporting the
/// processor time of `times`.
fn stat_of(process: &Process, tid: u32, times: Times) -> Result<Vec<u8>> {
    let memory = Memory::of(process);
    let comm = shown_name(process, tid);
    let seen = pids_shown(process, tid);
    let (tty_nr, tpgid) = controlling_terminal(process.sid());
    // The terminal keeps a kernel group number; the reader's namespace names it.
    let tpgid = match (userns::acting(), u32::try_from(tpgid)) {
        (Some(reader), Ok(group)) if group != 0 => {
            i32::try_from(pidns::pgrp_to_user(&reader, group)).unwrap_or(-1)
        }
        _ => tpgid,
    };
    let stat = Stat {
        pid: seen.pid,
        comm: &comm,
        state: state_of(process, tid),
        ppid: seen.ppid,
        pgrp: seen.pgrp,
        session: seen.session,
        tty_nr,
        tpgid,
        // No `PF_*` flag applies: in particular `PF_RANDOMIZE` is clear,
        // because nothing randomizes the layout.
        flags: 0,
        // The kernel time counted from each entry from user mode to the next
        // return (`sched::vtime`), and the rest of the runtime as user time,
        // taken from the runtime in ticks so that the two add up to it, as
        // Linux's `cputime_adjust` makes them. Where kernel time is not
        // counted (an HPET clock), all of it is user time.
        utime: (times.runtime / (NANOS / CLOCK_TICKS))
            .saturating_sub(times.kernel / (NANOS / CLOCK_TICKS)),
        stime: times.kernel / (NANOS / CLOCK_TICKS),
        priority: 20,
        nice: 0,
        threads: thread_count(process),
        start_time: crate::syscall::timens::shown_to_reader(
            crate::syscall::timens::Shift::Boottime,
            process.started(),
        ) / (NANOS / CLOCK_TICKS),
        vsize: memory.size,
        // Kept as the pages come and go (`user::rss`): three loads.
        rss: process.space().resident().total(),
        // `RLIM_INFINITY`, as an `unsigned long`.
        rss_limit: usize::MAX as u64,
        // A copying loader keeps no record of where the text was put.
        start_code: 0,
        end_code: 0,
        start_stack: start_stack(process),
        // The signal state belongs to `syscall::signal`, which has no way to
        // read it from outside a handler yet; zero is "none", which is true
        // of pending signals and may not be of the rest.
        pending: 0,
        blocked: 0,
        ignored: 0,
        caught: 0,
        exit_signal: SIGCHLD,
        processor: smp::this_cpu().map_or(0, |cpu| u32::try_from(cpu.logical).unwrap_or(0)),
        start_brk: process.heap_range().map_or(0, |(start, _)| start),
        // The startup image's addresses are `src/lib/kernel/ustack`'s, and not kept.
        arg_start: 0,
        arg_end: 0,
        env_start: 0,
        env_end: 0,
    };
    let mut out = Vec::new();
    stat::render(&mut out, &stat);
    Ok(out)
}

// ---------------------------------------------------------------------------
// /proc/net
//
// Every one of these asks the net core for what it knows and hands it to
// `src/lib/fs/common/procfs`, which is where the formats are pinned. Nothing here decides a
// column.
// ---------------------------------------------------------------------------

/// `/proc/net/dev`.
pub(super) fn net_dev(_: &Kernel) -> Result<Vec<u8>> {
    let devices: Vec<(Vec<u8>, procfs_net::DeviceCounters)> =
        crate::net::acting().core().with(|stack, _| {
            stack
                .interfaces()
                .iter()
                .map(|interface| {
                    let counters = interface.counters;
                    (
                        interface.name.as_bytes().to_vec(),
                        procfs_net::DeviceCounters {
                            received_bytes: counters.received_bytes,
                            received: counters.received,
                            received_errors: counters.received_errors,
                            received_dropped: counters.received_dropped,
                            multicast: 0,
                            sent_bytes: counters.sent_bytes,
                            sent: counters.sent,
                            sent_errors: counters.sent_errors,
                            sent_dropped: counters.sent_dropped,
                        },
                    )
                })
                .collect()
        });
    let rows: Vec<procfs_net::Device<'_>> = devices
        .iter()
        .map(|(name, counters)| procfs_net::Device {
            name,
            counters: *counters,
        })
        .collect();
    let mut out = Vec::new();
    procfs_net::dev(&mut out, &rows);
    Ok(out)
}

/// `/proc/net/route`, which is IPv4 only, as it is on Linux.
pub(super) fn net_route(_: &Kernel) -> Result<Vec<u8>> {
    let rows: Vec<(Vec<u8>, procfs_net::Route<'static>)> =
        crate::net::acting().core().with(|stack, _| {
            stack
                .routes()
                .entries()
                .iter()
                .filter_map(|route| {
                    let IpAddress::V4(destination) = route.destination.address() else {
                        return None;
                    };
                    let interface = stack.interface(route.interface)?;
                    let gateway = match route.gateway {
                        Some(IpAddress::V4(address)) => address.octets(),
                        _ => [0; 4],
                    };
                    // RTF_UP is 1 and RTF_GATEWAY 2, which is what `route` prints
                    // as `U` and `UG`.
                    let flags = 1 | u16::from(route.gateway.is_some()) << 1;
                    Some((
                        interface.name.as_bytes().to_vec(),
                        procfs_net::Route {
                            interface: b"",
                            destination: destination.octets(),
                            gateway,
                            flags,
                            metric: route.metric,
                            mask: mask_of(route.destination.prefix_len()),
                            mtu: interface.mtu,
                        },
                    ))
                })
                .collect()
        });
    let rows: Vec<procfs_net::Route<'_>> = rows
        .iter()
        .map(|(name, route)| procfs_net::Route {
            interface: name,
            ..*route
        })
        .collect();
    let mut out = Vec::new();
    procfs_net::route(&mut out, &rows);
    Ok(out)
}

/// The netmask a prefix length names, in network order.
fn mask_of(prefix_len: u8) -> [u8; 4] {
    let bits = u32::from(prefix_len).min(32);
    let mask = if bits == 0 {
        0
    } else {
        u32::MAX << (32 - bits)
    };
    mask.to_be_bytes()
}

/// `/proc/net/tcp`.
pub(super) fn net_tcp(_: &Kernel) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    procfs_net::tcp(&mut out, &inet_sockets(true, false));
    Ok(out)
}

/// `/proc/net/tcp6`.
pub(super) fn net_tcp6(_: &Kernel) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    procfs_net::tcp(&mut out, &inet_sockets(true, true));
    Ok(out)
}

/// `/proc/net/udp`.
pub(super) fn net_udp(_: &Kernel) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    procfs_net::udp(&mut out, &inet_sockets(false, false));
    Ok(out)
}

/// `/proc/net/udp6`.
pub(super) fn net_udp6(_: &Kernel) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    procfs_net::udp(&mut out, &inet_sockets(false, true));
    Ok(out)
}

/// The sockets of one protocol and one family, as rows.
///
/// A row names the socket's file, as `/proc/<pid>/fd` does, and the user that
/// owns it; both are looked up after the net core is let go.
fn inet_sockets(stream: bool, six: bool) -> Vec<procfs_net::Socket> {
    let reader = crate::net::acting();
    let mut rows: Vec<(ferrix_net::SocketId, procfs_net::Socket)> =
        reader.core().with(|stack, _| {
            stack
                .sockets()
                .filter(|(_, socket)| {
                    let is_stream = matches!(
                        socket,
                        ferrix_net::Socket::Stream(_) | ferrix_net::Socket::Listen(_)
                    );
                    let is_six = matches!(socket.family(), ferrix_net::Family::V6);
                    // A raw socket is neither TCP's nor UDP's: Linux lists it in
                    // `/proc/net/raw`, which this file tree does not have yet.
                    let is_raw = matches!(socket, ferrix_net::Socket::Raw(_));
                    !is_raw && is_stream == stream && is_six == six
                })
                .enumerate()
                .map(|(slot, (id, socket))| (id, socket_row(slot, socket)))
                .collect()
        });
    for (id, row) in &mut rows {
        if let Some(file) = crate::net::socket::file_of(reader.id(), *id) {
            row.inode = file.ino;
            row.uid = file.uid;
        }
    }
    rows.into_iter().map(|(_, row)| row).collect()
}

/// One socket as a row.
fn socket_row(slot: usize, socket: &ferrix_net::Socket) -> procfs_net::Socket {
    let remote = socket.remote().unwrap_or(ferrix_net::Endpoint::new(
        socket.local().address.unspecified(),
        0,
    ));
    let (state, transmit, receive) = match socket {
        ferrix_net::Socket::Stream(stream) => (
            stream.connection.state().procfs_code(),
            stream.connection.send_queued() as u32,
            stream.connection.receive_queued() as u32,
        ),
        // Linux reports a listening TCP socket as `TCP_LISTEN` and an
        // unconnected UDP one as `TCP_CLOSE`, which is 7 -- the same number a
        // closed stream has.
        ferrix_net::Socket::Listen(listener) if listener.backlog > 0 => (10, 0, 0),
        ferrix_net::Socket::Listen(_) => (7, 0, 0),
        ferrix_net::Socket::Udp(datagram) | ferrix_net::Socket::Icmp(datagram) => {
            (7, 0, datagram.queued() as u32)
        }
        ferrix_net::Socket::Raw(raw) => (7, 0, raw.datagram.queued() as u32),
    };
    procfs_net::Socket {
        slot,
        local: endpoint_row(socket.local()),
        remote: endpoint_row(remote),
        state,
        transmit_queue: transmit,
        receive_queue: receive,
        uid: 0,
        inode: 0,
    }
}

/// An endpoint as the file spells it.
fn endpoint_row(endpoint: ferrix_net::Endpoint) -> procfs_net::Endpoint {
    match endpoint.address {
        IpAddress::V4(address) => procfs_net::Endpoint::V4(address.octets(), endpoint.port),
        IpAddress::V6(address) => procfs_net::Endpoint::V6(address.octets(), endpoint.port),
    }
}

/// `/proc/net/arp`.
pub(super) fn net_arp(_: &Kernel) -> Result<Vec<u8>> {
    let rows: Vec<(Vec<u8>, procfs_net::Neighbour<'static>)> =
        crate::net::acting().core().with(|stack, _| {
            stack
                .neighbors()
                .entries()
                .iter()
                .filter_map(|entry| {
                    let IpAddress::V4(address) = entry.address else {
                        return None;
                    };
                    let mac = entry.mac?;
                    let interface = stack.interface(entry.interface)?;
                    Some((
                        interface.name.as_bytes().to_vec(),
                        procfs_net::Neighbour {
                            address: address.octets(),
                            flags: u32::from(entry.state.nud()),
                            hardware: mac,
                            interface: b"",
                        },
                    ))
                })
                .collect()
        });
    let rows: Vec<procfs_net::Neighbour<'_>> = rows
        .iter()
        .map(|(name, entry)| procfs_net::Neighbour {
            interface: name,
            ..*entry
        })
        .collect();
    let mut out = Vec::new();
    procfs_net::arp(&mut out, &rows);
    Ok(out)
}

/// Whether a driver serves NVIDIA's nodes through the chardev core.
fn nvidia_served() -> Result<()> {
    if crate::interfaces::chardev::published(ferrix_chardevctl::node::CONTROL_MINOR).is_some() {
        Ok(())
    } else {
        Err(Errno::ENOENT)
    }
}

/// `/proc/driver/nvidia/params`: NVIDIA's module parameters as `nvrm` runs
/// RM, in NVIDIA's format. `ModifyDeviceFiles: 0` tells NVIDIA's userspace
/// that the device files are made for it, so it never runs
/// `nvidia-modprobe`; the nodes are the chardev core's, mode 0666, root's.
pub(super) fn nvidia_params(_: &Kernel) -> Result<Vec<u8>> {
    nvidia_served()?;
    let mut out = Vec::new();
    out.extend_from_slice(
        b"ResmanDebugLevel: 4294967295\n\
RmLogonRC: 1\n\
ModifyDeviceFiles: 0\n\
DeviceFileUID: 0\n\
DeviceFileGID: 0\n\
DeviceFileMode: 438\n\
InitializeSystemMemoryAllocations: 1\n\
UsePageAttributeTable: 4294967295\n\
EnableMSI: 1\n\
EnablePCIeGen3: 0\n\
MemoryPoolSize: 0\n\
KMallocHeapMaxSize: 0\n\
VMallocHeapMaxSize: 0\n\
IgnoreMMIOCheck: 0\n\
EnableStreamMemOPs: 0\n\
EnableUserNUMAManagement: 1\n\
NvLinkDisable: 0\n\
RmProfilingAdminOnly: 1\n\
PreserveVideoMemoryAllocations: 0\n\
EnableS0ixPowerManagement: 0\n\
DynamicPowerManagement: 3\n\
RegisterPCIDriver: 1\n\
EnablePCIERelaxedOrderingMode: 0\n\
EnableResizableBar: 0\n\
EnableGpuFirmware: 18\n\
EnableGpuFirmwareLogs: 2\n\
EnableDbgBreakpoint: 0\n\
OpenRmEnableUnsupportedGpus: 1\n\
DmaRemapPeerMmio: 1\n\
RegistryDwords: \"\"\n\
RegistryDwordsPerDevice: \"\"\n\
RmMsg: \"\"\n\
GpuBlacklist: \"\"\n\
TemporaryFilePath: \"\"\n\
ExcludedGpus: \"\"\n",
    );
    Ok(out)
}

/// `/proc/driver/nvidia/version`: the release `nvrm` runs, in NVIDIA's
/// format.
pub(super) fn nvidia_version(_: &Kernel) -> Result<Vec<u8>> {
    nvidia_served()?;
    let mut out = Vec::new();
    out.extend_from_slice(
        b"NVRM version: NVIDIA UNIX Open Kernel Module for x86_64  580.173.02  Release Build  (ferrix nvrm)\n\
GCC version:  (Ferrix: nvrm runs RM in ring 3)\n",
    );
    Ok(out)
}
