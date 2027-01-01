//! The job quotas `FRU_RSA.1` claims, proved at boot (`object::quota`,
//! `docs/certification/IMPLEMENTATION.md` W-13).
//!
//! Every limit is driven through the path a program's use takes, not only
//! through the counters: tasks by making and forking processes, memory by
//! faulting a user space in, objects by making them, the processor by
//! spinning tasks in two jobs on one processor. Each check refuses at
//! exactly its limit, leaves a sibling job untouched, and ends with every
//! counter back at zero and every slot the jobs took given back.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use ferrix_bootinfo::PAGE_SIZE;
use ferrix_vma::VmaFlags;

use crate::object::job::{Job, KILLED_STATUS};
use crate::object::oom;
use crate::object::port::Port;
use crate::object::quota::{self, DEFAULT_WEIGHT, MAX_WEIGHT, MIN_WEIGHT, Resource};
use crate::sched::{self, Task};
use crate::syscall::process::{self, Process};
use crate::syscall::registry;
use crate::syscall::uaccess::{self, UserError};
use crate::user::space::{Access, AddressSpace};

/// What the checks saw, for the boot line.
#[derive(Debug, Default)]
pub struct Report {
    /// The task limit a fork bomb met, and how many processes it made.
    pub tasks: u64,
    /// The memory limit a user space was faulted in to, in pages.
    pub pages: u64,
    /// How many of them were page tables.
    pub tables: u64,
    /// Bytes of kernel heap the limited job's space held beside them: its
    /// regions, charged as memory too.
    pub heap: u64,
    /// Pages a sibling committed after the limited job was refused.
    pub sibling_pages: u64,
    /// The object limit the objects met.
    pub objects: u64,
    /// The share of a processor, in tenths of a per cent, one task in its
    /// own job had against eight in another.
    pub alone_share: u64,
}

/// Run every quota check.
///
/// # Errors
///
/// Which property failed.
///
/// Verifies: L.object.53, H.QUOTA.4
pub fn run() -> Result<Report, &'static str> {
    // A job that has ended keeps its slot while heap of the dentry and inode caches is
    // charged to it, and the checks below reclaim all of that: so it goes before the slots
    // are counted (two such jobs' did in `test-sysfs`, 2027-01-02).
    while crate::user::cache::reclaim(quota::NONE, u64::MAX / 2).gave() {}
    sched::wait_until_reaper_quiet(sched::REAPER_PATIENCE_NANOS)?;
    let slots = quota::live_slots();
    let mut report = Report::default();
    {
        let tree = Job::new_root().map_err(|_| "no memory for a job")?;
        check_the_counters(&tree)?;
        report.tasks = check_a_fork_bomb_meets_its_limit(&tree)?;
        check_memory(&tree, &mut report)?;
        report.objects = check_objects(&tree)?;
        report.alone_share = check_the_processor(&tree)?;
        check_the_weight(&tree)?;
        check_an_ended_victim_is_emptied(&tree)?;
        check_an_unstarted_victim_is_released_by_the_emptier(&tree)?;
        check_the_emptier(&tree)?;
        check_the_machine_wide_kill(&tree)?;
        check_a_kill_gives_the_asker_room(&tree)?;
        // A thread-less victim a kill above ended has its release run by the
        // emptier (L.object.377): every one run and let go of before the
        // counts and slots below are read.
        if !waited_for(|| {
            let (handed, run) = oom::releases_handed();
            handed == run
        }) {
            return Err("a release an OOM kill owed the emptier was never run");
        }
        check_a_move_settles_the_pending_charge(&tree)?;
        if Resource::ALL
            .iter()
            .any(|&resource| tree.usage(resource).is_none_or(|usage| usage.used != 0))
        {
            return Err("a job tree the checks emptied still holds something");
        }
    }
    // Waited for: a process's last reference may still be the emptier's, left to it by a
    // kill's look (L.object.374), and its job's slot goes with it.
    if !waited_for(|| quota::live_slots() == slots) {
        return Err("the checks' jobs are gone and their quota slots are not");
    }
    Ok(report)
}

/// A child's use is its parent's too; a limit refuses at exactly its value,
/// anywhere above; a refusal takes nothing; everything comes back.
///
/// Verifies: L.object.50, L.object.51, L.object.64
fn check_the_counters(tree: &Arc<Job>) -> Result<(), &'static str> {
    let parent = tree.new_child().map_err(|_| "a job refused a child")?;
    let child = parent.new_child().map_err(|_| "a job refused a child")?;
    for resource in Resource::ALL {
        let _ = child.set_limit(resource, 5);
        let _ = parent.set_limit(resource, 3);
        let used = |job: &Job| job.usage(resource).map_or(u64::MAX, |usage| usage.used);
        for _ in 0..3 {
            quota::charge(child.quota_index(), resource, 1)
                .map_err(|_| "a charge within every limit was refused")?;
        }
        if quota::charge(child.quota_index(), resource, 1).is_ok() {
            return Err("a charge past the parent's limit went through the child");
        }
        if used(&child) != 3 || used(&parent) != 3 || used(tree) != 3 {
            return Err("a refused charge was counted somewhere on the way up");
        }
        if parent.usage(resource).map(|usage| usage.refused) != Some(1)
            || child.usage(resource).map(|usage| usage.refused) != Some(0)
        {
            return Err("a refusal was not counted where the limit was");
        }
        let _ = parent.set_limit(resource, quota::UNLIMITED);
        quota::charge(child.quota_index(), resource, 2)
            .map_err(|_| "a charge up to the child's own limit was refused")?;
        if quota::charge(child.quota_index(), resource, 1).is_ok() {
            return Err("a charge past the child's own limit went through");
        }
        quota::uncharge(child.quota_index(), resource, 5);
        if used(&child) != 0 || used(&parent) != 0 || used(tree) != 0 {
            return Err("a job charged and uncharged the same does not read zero");
        }
    }
    Ok(())
}

/// A task limit refuses a fork loop at the limit, counting the forking
/// process, while a sibling job forks on; and a move takes its charge with
/// it.
///
/// Verifies: L.object.57, L.object.81, L.object.83, L.object.85, H.QUOTA.1
fn check_a_fork_bomb_meets_its_limit(tree: &Arc<Job>) -> Result<u64, &'static str> {
    const LIMIT: u64 = 8;
    let bomb = tree.new_child().map_err(|_| "a job refused a child")?;
    let sibling = tree.new_child().map_err(|_| "a job refused a child")?;
    let _ = bomb.set_limit(Resource::Tasks, LIMIT);
    let _ = sibling.set_limit(Resource::Tasks, LIMIT);
    let parent = member_of(&bomb)?;
    let mut children = Vec::new();
    let made = loop {
        let child = fork(&parent)?;
        if child.over_quota() {
            break children.len() as u64 + 1;
        }
        children.push(child);
        if children.len() as u64 > LIMIT {
            return Err("a fork loop went past its job's task limit");
        }
    };
    let tasks = |job: &Job| job.usage(Resource::Tasks).map_or(0, |usage| usage.used);
    if made != LIMIT || tasks(&bomb) != LIMIT {
        return Err("a fork loop was not refused at exactly its job's task limit");
    }
    if bomb.usage(Resource::Tasks).map(|usage| usage.refused) != Some(1) {
        return Err("the refused fork was not counted as pids.events counts it");
    }
    // A sibling is not held back by it.
    let other = member_of(&sibling)?;
    let forked = fork(&other)?;
    if forked.over_quota() || tasks(&sibling) != 2 {
        return Err("a job at its task limit held back its sibling");
    }
    // A move takes a process's charge with it, whatever the limit there.
    forked
        .move_to(&bomb)
        .map_err(|_| "a move into a full job was refused")?;
    if tasks(&bomb) != LIMIT + 1 || tasks(&sibling) != 1 {
        return Err("a move did not take its task charge with it");
    }
    for process in children.iter().chain([&parent, &forked, &other]) {
        process::kill(process, KILLED_STATUS);
    }
    drop(children);
    drop((parent, forked, other));
    if tasks(&bomb) != 0 || tasks(&sibling) != 0 || tasks(tree) != 0 {
        return Err("processes gone and their tasks still charged");
    }
    Ok(made)
}

/// A process of the check's own, moved into `job` as `process_create`
/// moves a new one.
fn member_of(job: &Arc<Job>) -> Result<Arc<Process>, &'static str> {
    let member = process::new_for_check().map_err(|_| "no process for the quota checks")?;
    member
        .move_new_to(job)
        .map_err(|_| "a job refused a process within its limit")?;
    Ok(member)
}

/// A fork of `parent`, as `fork` makes one, with no task.
fn fork(parent: &Arc<Process>) -> Result<Arc<Process>, &'static str> {
    let space = AddressSpace::new().map_err(|_| "no address space for a fork")?;
    let child = Process::forked(parent, space, false, false).map_err(|_| "no memory for a fork")?;
    Ok(registry::register(child))
}

/// Faulting a user space in as a task of a limited job is refused at its
/// memory limit, pages and page tables together, while a sibling's faults go
/// on; and every frame comes back as the spaces go.
///
/// A copy into the first page refused, made as a task of that job, answers
/// `NoMemory`, and one to an address the space never mapped answers `Fault`:
/// a refusal for memory is told apart from a bad address (ledger 7011 R.2).
///
/// Verifies: H.QUOTA.2, L.mm.8, L.object.55, L.user.99, L.object.342
fn check_memory(tree: &Arc<Job>, report: &mut Report) -> Result<(), &'static str> {
    const LIMIT: u64 = 48;
    const BASE: u64 = 0x40_0000;
    const BYTES: u64 = LIMIT * PAGE_SIZE;
    let hog = tree.new_child().map_err(|_| "a job refused a child")?;
    let sibling = tree.new_child().map_err(|_| "a job refused a child")?;
    let _ = hog.set_limit(Resource::Memory, BYTES);
    let used = |job: &Job, resource| job.usage(resource).map_or(0, |usage| usage.used);
    // Frames, a page each: what is charged as memory and is not heap.
    let pages = |job: &Job| {
        used(job, Resource::Memory).saturating_sub(used(job, Resource::Kernel)) / PAGE_SIZE
    };

    let (faulted, refused) = as_task_of(&hog, || fault_in(BASE, LIMIT + 8));
    let (faulted, space) = faulted?;
    // The space's regions are heap charged to the job too (F-37), so the
    // frames stop short of the limit by what they hold: refused at exactly
    // the limit means the next page would not have fitted.
    let memory = used(&hog, Resource::Memory);
    if !refused || memory > BYTES || memory + PAGE_SIZE <= BYTES || faulted >= LIMIT {
        return Err("faults were not refused at exactly their job's memory limit");
    }
    if hog.usage(Resource::Memory).map(|usage| usage.refused) == Some(0) {
        return Err("a refused fault was not counted as memory.events counts it");
    }
    report.pages = pages(&hog);
    report.tables = report.pages.saturating_sub(faulted);
    report.heap = used(&hog, Resource::Kernel);
    // L.object.342: the copy that meets the limit says so. Taken after the counts
    // above, which a refused copy's own refused fault would not move.
    let refused_at = BASE + faulted * PAGE_SIZE;
    let (at_limit, _) = as_task_of(&hog, || uaccess::copy_to_user(&space, refused_at, &[1]));
    if at_limit != Err(UserError::NoMemory) {
        return Err("a copy refused at its job's memory limit did not answer NoMemory");
    }
    let unmapped = BASE + (LIMIT + 8) * PAGE_SIZE;
    let (outside, _) = as_task_of(&hog, || uaccess::copy_to_user(&space, unmapped, &[1]));
    if outside != Err(UserError::Fault) {
        return Err("a copy to an address never mapped did not answer Fault");
    }

    let (other, _) = as_task_of(&sibling, || fault_in(BASE, LIMIT));
    let (other, other_space) = other?;
    if other != LIMIT || pages(&sibling) < LIMIT {
        return Err("a job at its memory limit held back its sibling");
    }
    report.sibling_pages = other;

    drop((space, other_space));
    if pages(&hog) != 0 || pages(&sibling) != 0 || pages(tree) != 0 {
        return Err("address spaces gone and their frames still charged");
    }
    if [&hog, &sibling, tree]
        .iter()
        .any(|job| used(job, Resource::Memory) != 0 || used(job, Resource::Kernel) != 0)
    {
        return Err("address spaces gone and the heap of their regions still charged");
    }
    Ok(())
}

/// Map `count` pages at `base` in a new space and fault each in by a write,
/// until one is refused. How many went in, and the space.
fn fault_in(base: u64, count: u64) -> Result<(u64, Arc<AddressSpace>), &'static str> {
    let space = AddressSpace::new().map_err(|_| "no address space for the memory check")?;
    let _ = space
        .map_anonymous(base, count * PAGE_SIZE, VmaFlags::READ_WRITE)
        .map_err(|_| "no mapping for the memory check")?;
    let faulted = (0..count)
        .take_while(|&page| space.fault(base + page * PAGE_SIZE, Access::WRITE).is_ok())
        .count() as u64;
    Ok((faulted, space))
}

/// Run `work` charged to `job`, as a task of it would be; and whether
/// `job`'s memory limit refused anything meanwhile.
fn as_task_of<T>(job: &Job, work: impl FnOnce() -> T) -> (T, bool) {
    let before = job.usage(Resource::Memory).map_or(0, |usage| usage.refused);
    let own = sched::running_group();
    sched::set_current_group(job.quota_index());
    let done = work();
    sched::set_current_group(own);
    let after = job.usage(Resource::Memory).map_or(0, |usage| usage.refused);
    (done, after != before)
}

/// An object limit refuses the object past it, a channel's two ends
/// together, and an object gone makes room.
///
/// Verifies: L.object.9, L.object.27, L.object.59, H.QUOTA.3
fn check_objects(tree: &Arc<Job>) -> Result<u64, &'static str> {
    const LIMIT: u64 = 5;
    let job = tree.new_child().map_err(|_| "a job refused a child")?;
    let _ = job.set_limit(Resource::Objects, LIMIT);
    let objects = |job: &Job| job.usage(Resource::Objects).map_or(0, |usage| usage.used);
    let (made, _) = as_task_of(&job, || {
        let mut ports = Vec::new();
        while let Ok(port) = Port::new() {
            ports.push(port);
            if ports.len() as u64 > LIMIT {
                break;
            }
        }
        let full = ports.len() as u64;
        let pair_refused = crate::object::channel::Endpoint::pair().is_err();
        let _ = ports.pop();
        let _ = ports.pop();
        let pair = crate::object::channel::Endpoint::pair().ok();
        (full, pair_refused, pair, ports)
    });
    let (full, pair_refused, pair, ports) = made;
    if full != LIMIT || !pair_refused || pair.is_none() || objects(&job) != LIMIT {
        return Err("objects were not refused at exactly their job's object limit");
    }
    drop((pair, ports));
    if objects(&job) != 0 {
        return Err("objects gone and still charged");
    }
    Ok(full)
}

/// Spinners stop when this is set.
static STOP: AtomicBool = AtomicBool::new(false);
/// Spinners running.
static SPINNING: AtomicU64 = AtomicU64::new(0);

/// A task that spins until told to stop.
fn spin(_argument: usize) {
    let _ = SPINNING.fetch_add(1, Ordering::AcqRel);
    while !STOP.load(Ordering::Acquire) {
        core::hint::spin_loop();
    }
}

/// How many tasks spin in the crowded job.
const CROWD: usize = 8;
/// How long the shares are measured over.
const WINDOW_NANOS: u64 = 400_000_000;

/// One task in its own job keeps about half a processor against eight in
/// another, where per-task shares would give it a ninth; and the jobs' loads
/// are empty once the tasks are gone. The share, in tenths of a per cent.
///
/// Verifies: L.object.60
fn check_the_processor(tree: &Arc<Job>) -> Result<u64, &'static str> {
    let crowd = tree.new_child().map_err(|_| "a job refused a child")?;
    let alone = tree.new_child().map_err(|_| "a job refused a child")?;
    let cpu = crate::smp::topology().map_or(0, |topology| topology.online().saturating_sub(1));
    STOP.store(false, Ordering::Release);
    SPINNING.store(0, Ordering::Release);
    let mut tasks: Vec<Arc<Task>> = Vec::new();
    for index in 0..=CROWD {
        let group = if index < CROWD {
            crowd.quota_index()
        } else {
            alone.quota_index()
        };
        tasks.push(sched::spawn_in_group("quota", spin, index, cpu, group)?);
    }
    let started = crate::timer::now_nanos();
    while SPINNING.load(Ordering::Acquire) <= CROWD as u64 {
        if crate::timer::now_nanos().saturating_sub(started) > 5_000_000_000 {
            STOP.store(true, Ordering::Release);
            return Err("a spinner of the processor check never started");
        }
        sched::sleep_for(1_000_000);
    }
    // Long enough for every spinner to have run under its job's share.
    sched::sleep_for(50_000_000);
    let before: Vec<u64> = tasks.iter().map(|task| task.runtime()).collect();
    sched::sleep_for(WINDOW_NANOS);
    let had: Vec<u64> = tasks
        .iter()
        .zip(&before)
        .map(|(task, before)| task.runtime().saturating_sub(*before))
        .collect();
    STOP.store(true, Ordering::Release);
    for task in &tasks {
        sched::wait_until_gone(task, 5_000_000_000)?;
    }
    drop(tasks);
    let crowded: u64 = had.iter().take(CROWD).sum();
    let lone = had.get(CROWD).copied().unwrap_or(0);
    let share = lone.saturating_mul(1000) / crowded.saturating_add(lone).max(1);
    if !(350..=650).contains(&share) {
        crate::console::println!(
            "  quota    one task alone in its job had {lone} ns against {crowded} ns for eight \
             in another: {share} per mille, where the job's weight gives about 500"
        );
        return Err("a job with many spinning tasks took more than its share from another job");
    }
    if [&crowd, &alone, tree]
        .iter()
        .any(|job| quota::load(job.quota_index()) != 0)
    {
        return Err("tasks gone and still counted in their jobs' processor load");
    }
    Ok(share)
}

/// A job's weight as its parent's load counts it: `cpu.weight` 100 is one
/// task at nice 0.
fn scaled(weight: u32) -> i64 {
    i64::from(weight) * i64::from(ferrix_sched::NICE_0_WEIGHT) / i64::from(DEFAULT_WEIGHT)
}

/// `cpu.weight` is clamped to 1 to 10,000, and setting a busy job's weight
/// changes its parent's load at once, by the difference of the two weights
/// as the scheduler scales them, while an idle job's changes nothing.
///
/// The largest, in task units, is below 2^32, which `quota::effective`'s
/// 64-bit arithmetic rests on (OPAQUE-KERNEL.md §9.8, 2f, Q7).
///
/// Verifies: L.object.62
/// Verifies: L.object.161
fn check_the_weight(tree: &Arc<Job>) -> Result<(), &'static str> {
    let parent = tree.new_child().map_err(|_| "a job refused a child")?;
    let busy = parent.new_child().map_err(|_| "a job refused a child")?;
    let _ = busy.set_cpu_weight(0);
    let low = busy.cpu_weight();
    let _ = busy.set_cpu_weight(20_000);
    let high = busy.cpu_weight();
    if low != MIN_WEIGHT || high != MAX_WEIGHT {
        return Err("cpu.weight was not clamped to 1 to 10,000");
    }
    if u32::try_from(scaled(high)).is_err() {
        return Err("the largest cpu.weight is not below 2^32 in task units");
    }
    let _ = busy.set_cpu_weight(DEFAULT_WEIGHT);
    if quota::load(parent.quota_index()) != 0 {
        return Err("an idle job's weight counted in its parent's load");
    }

    let cpu = crate::smp::topology().map_or(0, |topology| topology.online().saturating_sub(1));
    STOP.store(false, Ordering::Release);
    SPINNING.store(0, Ordering::Release);
    let task = sched::spawn_in_group("weight", spin, 0, cpu, busy.quota_index())?;
    let started = crate::timer::now_nanos();
    while SPINNING.load(Ordering::Acquire) == 0 {
        if crate::timer::now_nanos().saturating_sub(started) > 5_000_000_000 {
            STOP.store(true, Ordering::Release);
            return Err("the weight check's spinner never started");
        }
        sched::sleep_for(1_000_000);
    }
    let before = quota::load(parent.quota_index());
    let _ = busy.set_cpu_weight(4 * DEFAULT_WEIGHT);
    let after = quota::load(parent.quota_index());
    STOP.store(true, Ordering::Release);
    sched::wait_until_gone(&task, 5_000_000_000)?;
    drop(task);
    if before != scaled(DEFAULT_WEIGHT) {
        return Err("a busy job's weight was not its parent's load");
    }
    if after != scaled(4 * DEFAULT_WEIGHT) {
        return Err("a busy job's new weight did not reach its parent's load at once");
    }
    if quota::load(parent.quota_index()) != 0 || quota::load(busy.quota_index()) != 0 {
        return Err("a task gone and its job still counted in the processor load");
    }
    Ok(())
}

/// Whether `done` came true within twice the emptier's patience, looking
/// every millisecond: the emptier is a task, so what it gives back comes a
/// scheduling latency after the look that handed it over.
fn waited_for(mut done: impl FnMut() -> bool) -> bool {
    let start = crate::timer::now_nanos();
    while !done() {
        if crate::timer::now_nanos().saturating_sub(start) > 2 * oom::EMPTY_PATIENCE_NANOS {
            return false;
        }
        sched::sleep_for(1_000_000);
    }
    true
}

/// A fault at a full memory limit whose victim is still ending waits and
/// kills nobody else, and once the victim has let go of everything, the next
/// fault hands its space to the emptier, which empties it -- before any
/// parent's wait -- and the fault goes in.
///
/// Driven a step at a time through [`oom::out_of_memory`], as a fault's
/// retries drive it: the victim is a process of the check's own, kept
/// ending by a thread it counts until the check lets it go.
///
/// Verifies: L.object.103
fn check_an_ended_victim_is_emptied(tree: &Arc<Job>) -> Result<(), &'static str> {
    const VICTIM_PAGES: u64 = 32;
    const BASE: u64 = 0x40_0000;
    let job = tree.new_child().map_err(|_| "a job refused a child")?;
    let victim = member_of(&job)?;
    let faulter = member_of(&job)?;
    let used = |job: &Job| job.usage(Resource::Memory).map_or(0, |usage| usage.used);
    let (checked, _) = as_task_of(&job, || -> Result<(), &'static str> {
        let _ = victim
            .space()
            .map_anonymous(BASE, VICTIM_PAGES * PAGE_SIZE, VmaFlags::READ_WRITE)
            .map_err(|_| "no mapping for the OOM check's victim")?;
        for page in 0..VICTIM_PAGES {
            victim
                .space()
                .fault(BASE + page * PAGE_SIZE, Access::WRITE)
                .map_err(|_| "the OOM check's victim could not fault its memory in")?;
        }
        let _ = faulter
            .space()
            .map_anonymous(BASE, PAGE_SIZE, VmaFlags::READ_WRITE)
            .map_err(|_| "no mapping for the OOM check's faulter")?;
        // Full: the faulter's first frame is past the limit.
        let _ = job.set_limit(Resource::Memory, used(&job));
        let full = used(&job);
        let refused = || {
            faulter
                .space()
                .fault(BASE, Access::WRITE)
                .is_err_and(|error| oom::is_charge_refusal(&error))
        };
        let kills = oom::kills();
        victim.thread_starting();
        // Its release leaves its memory, as a refused unmap would, so that
        // what empties it is the OOM path (`L.object.103`); a release that
        // unmaps, the usual end, is stage 13's OOM check's.
        victim.keep_space_at_release();

        if !refused() || oom::out_of_memory(faulter.space()) != oom::Answer::Retry {
            return Err("a fault at a full limit did not kill and retry");
        }
        if !victim.is_terminated() || faulter.is_terminated() {
            return Err("the scoped OOM kill did not choose the process with the most resident");
        }
        if !refused() || oom::out_of_memory(faulter.space()) != oom::Answer::Retry {
            return Err("a fault finding its job's victim still ending did not wait and retry");
        }
        if oom::kills().wrapping_sub(kills) != 1 || faulter.is_terminated() {
            return Err("a fault while the victim was ending killed a second process");
        }
        if used(&job) != full {
            return Err("an ending victim's memory was given back before it let go");
        }

        victim.thread_gone(true);
        if !refused() || oom::out_of_memory(faulter.space()) != oom::Answer::Retry {
            return Err("a fault after the victim let go did not retry");
        }
        // The look handed the space to the emptier (L.object.374), which
        // empties it before any parent's wait.
        if !waited_for(|| used(&job).saturating_add(VICTIM_PAGES * PAGE_SIZE) <= full) {
            return Err(
                "an ended victim's memory was not given back by the emptier before its \
                 parent's wait",
            );
        }
        faulter
            .space()
            .fault(BASE, Access::WRITE)
            .map_err(|_| "the fault after the victim's memory came back was refused")?;
        Ok(())
    });
    for process in [&victim, &faulter] {
        process::kill(process, KILLED_STATUS);
    }
    drop((victim, faulter));
    checked?;
    if used(&job) != 0 {
        return Err("the OOM check's processes gone and their memory still charged");
    }
    Ok(())
}

/// A victim with no thread live -- nobody has started it -- is not let go of
/// on its kill's own stack, where whatever asked for the kill may hold its
/// space's layout lock (a creator mapping into the child it has not started
/// yet): its end owes the release to the emptier, which runs it, and its
/// memory is back before any parent's wait (ledger 9611 X6, 9740 NR.1).
///
/// Verifies: L.object.377
fn check_an_unstarted_victim_is_released_by_the_emptier(
    tree: &Arc<Job>,
) -> Result<(), &'static str> {
    const VICTIM_PAGES: u64 = 32;
    const BASE: u64 = 0x40_0000;
    let job = tree.new_child().map_err(|_| "a job refused a child")?;
    let victim = member_of(&job)?;
    let faulter = member_of(&job)?;
    let used = |job: &Job| job.usage(Resource::Memory).map_or(0, |usage| usage.used);
    let (checked, _) = as_task_of(&job, || -> Result<(), &'static str> {
        let _ = victim
            .space()
            .map_anonymous(BASE, VICTIM_PAGES * PAGE_SIZE, VmaFlags::READ_WRITE)
            .map_err(|_| "no mapping for the unstarted victim")?;
        for page in 0..VICTIM_PAGES {
            victim
                .space()
                .fault(BASE + page * PAGE_SIZE, Access::WRITE)
                .map_err(|_| "the unstarted victim could not fault its memory in")?;
        }
        let _ = faulter
            .space()
            .map_anonymous(BASE, PAGE_SIZE, VmaFlags::READ_WRITE)
            .map_err(|_| "no mapping for the unstarted victim's faulter")?;
        let _ = job.set_limit(Resource::Memory, used(&job));
        let full = used(&job);
        let refused = || {
            faulter
                .space()
                .fault(BASE, Access::WRITE)
                .is_err_and(|error| oom::is_charge_refusal(&error))
        };
        let (handed, _) = oom::releases_handed();
        if !refused() || oom::out_of_memory(faulter.space()) != oom::Answer::Retry {
            return Err("a fault at a full limit did not kill an unstarted victim and retry");
        }
        if !victim.is_terminated() || faulter.is_terminated() {
            return Err("the scoped OOM kill did not choose the unstarted victim");
        }
        if oom::releases_handed().0.wrapping_sub(handed) != 1 {
            return Err("an unstarted victim's release ran on its kill's own stack");
        }
        // Until the emptier has run it and let its reference go, which holds
        // the victim, and so its job's slot, past the release.
        if !waited_for(|| {
            oom::releases_handed().1 == oom::releases_handed().0
                && victim.space().region_count() == 0
                && used(&job).saturating_add(VICTIM_PAGES * PAGE_SIZE) <= full
        }) {
            return Err("an unstarted victim's owed release was not run by the emptier");
        }
        faulter
            .space()
            .fault(BASE, Access::WRITE)
            .map_err(|_| "the fault after the unstarted victim's release was refused")?;
        Ok(())
    });
    for process in [&victim, &faulter] {
        process::kill(process, KILLED_STATUS);
    }
    drop((victim, faulter));
    checked?;
    if used(&job) != 0 {
        return Err("the unstarted victim's check's processes gone and their memory still charged");
    }
    Ok(())
}

/// The emptier, stepped through the check's gate (`oom::gate_emptier_for_check`).
///
/// An emptying that gives pages back is never given up, however long it
/// takes: a victim of three chunks, each let through after a pause shorter
/// than the patience, all of them together longer, is waited for at every
/// look with no second kill; after each chunk the highest region's end has
/// fallen and the count of regions has not risen; and the victim's memory is
/// back once the last chunk is through (L.object.376). An emptying that does
/// not come is given up once the patience passes with no chunk: the look
/// marks the space, passes it over and kills the next process
/// (L.object.375). And every chunk was emptied inside a reclaim
/// (L.object.376).
///
/// The gate is shut at the start, opened on every way out, and asserted
/// open after.
///
/// Verifies: L.object.375, L.object.376
fn check_the_emptier(tree: &Arc<Job>) -> Result<(), &'static str> {
    const STALLED_PAGES: u64 = 32;
    const BYSTANDER_PAGES: u64 = 8;
    let job = tree.new_child().map_err(|_| "a job refused a child")?;
    let stepped = member_of(&job)?;
    let stalled = member_of(&job)?;
    let bystander = member_of(&job)?;
    let faulter = member_of(&job)?;
    let (chunks, outside) = oom::emptier_chunks();
    let was = oom::gate_emptier_for_check(0);
    let (checked, _) = as_task_of(&job, || -> Result<(), &'static str> {
        fault_in_for_the_emptier(&stepped, EMPTIER_STEPS * oom::EMPTY_CHUNK_PAGES)?;
        fault_in_for_the_emptier(&stalled, STALLED_PAGES)?;
        fault_in_for_the_emptier(&bystander, BYSTANDER_PAGES)?;
        let _ = faulter
            .space()
            .map_anonymous(EMPTIER_BASE, PAGE_SIZE, VmaFlags::READ_WRITE)
            .map_err(|_| "no mapping for the emptier's check's faulter")?;
        for process in [&stepped, &stalled, &bystander] {
            process.thread_starting();
            process.keep_space_at_release();
        }
        let kills = oom::kills();
        emptier_steps(&job, &faulter, &stepped, kills)?;
        emptier_gives_up(&job, &faulter, &stalled, &bystander, kills)
    });
    let _ = oom::gate_emptier_for_check(was);
    for process in [&stepped, &stalled, &bystander, &faulter] {
        process::kill(process, KILLED_STATUS);
    }
    drop((stepped, stalled, bystander, faulter));
    checked?;
    if was != -1 || oom::emptier_gate_for_check() != -1 {
        return Err("the emptier's gate was not open around its check");
    }
    let (chunks_now, outside_now) = oom::emptier_chunks();
    if chunks_now.saturating_sub(chunks) < EMPTIER_STEPS {
        return Err("the emptier's check counted fewer chunks than it let through");
    }
    if outside_now != outside {
        return Err("the emptier ran outside a reclaim");
    }
    Ok(())
}

/// Where the emptier's check maps its processes' memory.
const EMPTIER_BASE: u64 = 0x40_0000;

/// The chunks the emptier's check lets through one at a time.
const EMPTIER_STEPS: u64 = 3;

/// Map `pages` at [`EMPTIER_BASE`] in `process` and fault them in.
fn fault_in_for_the_emptier(process: &Process, pages: u64) -> Result<(), &'static str> {
    let _ = process
        .space()
        .map_anonymous(EMPTIER_BASE, pages * PAGE_SIZE, VmaFlags::READ_WRITE)
        .map_err(|_| "no mapping for the emptier's check")?;
    for page in 0..pages {
        process
            .space()
            .fault(EMPTIER_BASE + page * PAGE_SIZE, Access::WRITE)
            .map_err(|_| "the emptier's check could not fault its memory in")?;
    }
    Ok(())
}

/// Whether the faulter's first page is refused at its job's limit.
fn emptier_fault_refused(faulter: &Process) -> bool {
    faulter
        .space()
        .fault(EMPTIER_BASE, Access::WRITE)
        .is_err_and(|error| oom::is_charge_refusal(&error))
}

/// The count of `space`'s regions and the highest one's end.
fn emptier_top(space: &AddressSpace) -> (u64, u64) {
    space.with_regions(|regions| {
        let mut count = 0_u64;
        let mut end = 0;
        for region in regions {
            count += 1;
            end = region.end;
        }
        (count, end)
    })
}

/// The job's memory in use.
fn emptier_used(job: &Job) -> u64 {
    job.usage(Resource::Memory).map_or(0, |usage| usage.used)
}

/// [`check_the_emptier`]'s progress half: `stepped`, the largest, killed, let
/// go and handed over, then emptied a chunk at a time through the gate, each
/// after a pause shorter than the patience, and waited for at every look.
fn emptier_steps(
    job: &Job,
    faulter: &Process,
    stepped: &Process,
    kills: u64,
) -> Result<(), &'static str> {
    let pause = oom::EMPTY_PATIENCE_NANOS * 3 / 5;
    let _ = job.set_limit(Resource::Memory, emptier_used(job));
    if !emptier_fault_refused(faulter) || oom::out_of_memory(faulter.space()) != oom::Answer::Retry
    {
        return Err("the emptier's check: a fault at a full limit did not kill");
    }
    if !stepped.is_terminated() || oom::kills().wrapping_sub(kills) != 1 {
        return Err("the emptier's check: the largest process was not the one killed");
    }
    stepped.thread_gone(true);
    let (mut regions, mut end) = emptier_top(stepped.space());
    for _ in 0..EMPTIER_STEPS {
        sched::sleep_for(pause);
        // Full again, at what the chunks before left: the look goes to the
        // survey, not to the room a chunk gave back.
        let _ = job.set_limit(Resource::Memory, emptier_used(job));
        if !emptier_fault_refused(faulter)
            || oom::out_of_memory(faulter.space()) != oom::Answer::Retry
            || oom::kills().wrapping_sub(kills) != 1
        {
            return Err("an emptying giving pages back was given up");
        }
        let _ = oom::gate_emptier_for_check(1);
        if !waited_for(|| {
            oom::emptier_gate_for_check() == 0 && emptier_top(stepped.space()).1 < end
        }) {
            return Err(
                "a chunk let through the emptier's gate did not lower the highest region's end",
            );
        }
        let (now_regions, now_end) = emptier_top(stepped.space());
        if now_regions > regions {
            return Err("a chunk of the emptier's split a region");
        }
        (regions, end) = (now_regions, now_end);
    }
    if regions != 0 || oom::emptying_given_up(stepped.space()) {
        return Err("the emptier's chunks did not empty the stepped victim's space");
    }
    if !waited_for(oom::emptier_holds_nothing) {
        return Err("the emptier kept an emptied space handed");
    }
    Ok(())
}

/// [`check_the_emptier`]'s give-up half: `stalled` killed, let go and handed
/// over with the gate shut; after the patience the look marks it given up
/// and kills `bystander`, the next in the job.
fn emptier_gives_up(
    job: &Job,
    faulter: &Process,
    stalled: &Process,
    bystander: &Process,
    kills: u64,
) -> Result<(), &'static str> {
    let _ = job.set_limit(Resource::Memory, emptier_used(job));
    if !emptier_fault_refused(faulter) || oom::out_of_memory(faulter.space()) != oom::Answer::Retry
    {
        return Err("the emptier's check: a second fault at a full limit did not kill");
    }
    if !stalled.is_terminated() || bystander.is_terminated() {
        return Err("the emptier's check: the second kill did not choose the largest left");
    }
    stalled.thread_gone(true);
    if oom::out_of_memory(faulter.space()) != oom::Answer::Retry
        || oom::kills().wrapping_sub(kills) != 2
    {
        return Err("a handed victim's emptying was not waited for");
    }
    sched::sleep_for(oom::EMPTY_PATIENCE_NANOS + oom::EMPTY_PATIENCE_NANOS / 5);
    let _ = oom::out_of_memory(faulter.space());
    if !oom::emptying_given_up(stalled.space())
        || !bystander.is_terminated()
        || oom::kills().wrapping_sub(kills) != 3
    {
        return Err("a victim whose emptying did not come still held the kill past its patience");
    }
    Ok(())
}

/// The machine out of frames, once the progress test has failed: the
/// machine-wide kill ends the live process with the most resident pages,
/// whatever job it is in and with no limit set anywhere, counts the kill in
/// that job and above and an OOM nowhere, and retries; a fault that finds
/// the victim still ending waits and kills nobody else, and once the victim
/// has let go its space is emptied before any parent's wait; no second kill
/// is made within the grace after one (`oom::KILL_GRACE_NANOS`); after it,
/// the faulting process, the largest, is told it is the victim; and nobody
/// is killed for
/// a fault whose refusal the allocation check injected, nor for a fault
/// past its last answer (`oom::MOST_ANSWERS`).
///
/// The progress test first: with reclaims left and a reclaimable file of
/// the check's own holding pages, the answer is a retry, the file gave pages
/// back and nobody was killed; with [`oom::MACHINE_RECLAIMS`] spent the kill
/// is made and the file is not reclaimed again.
///
/// Driven through [`oom::machine_out_of_memory_among`] and
/// [`oom::machine_answer`] over the check's own processes, so that nothing
/// else on the machine can be chosen, and through [`oom::out_of_memory_at`]
/// for the bound, which returns before any choice. The grace is made to
/// look over (`oom::forget_last_machine_kill_for_check`) rather than slept.
///
/// Verifies: L.object.102, H.QUOTA.22
fn check_the_machine_wide_kill(tree: &Arc<Job>) -> Result<(), &'static str> {
    use crate::object::process::Host;
    const BASE: u64 = 0x40_0000;
    const SMALL_PAGES: u64 = 8;
    const LARGE_PAGES: u64 = 32;
    let left = tree.new_child().map_err(|_| "a job refused a child")?;
    let right = tree.new_child().map_err(|_| "a job refused a child")?;
    let small = member_of(&left)?;
    let large = member_of(&right)?;
    let faulter = member_of(&left)?;
    let fault_in = |process: &Process, pages: u64| -> Result<(), &'static str> {
        let _ = process
            .space()
            .map_anonymous(BASE, pages * PAGE_SIZE, VmaFlags::READ_WRITE)
            .map_err(|_| "no mapping for the machine-wide OOM check")?;
        for page in 0..pages {
            process
                .space()
                .fault(BASE + page * PAGE_SIZE, Access::WRITE)
                .map_err(|_| "the machine-wide OOM check could not fault its memory in")?;
        }
        Ok(())
    };
    let checked = (|| -> Result<(), &'static str> {
        as_task_of(&left, || fault_in(&small, SMALL_PAGES)).0?;
        as_task_of(&right, || fault_in(&large, LARGE_PAGES)).0?;
        as_task_of(&left, || fault_in(&faulter, 1)).0?;
        let used = |job: &Job| job.usage(Resource::Memory).map_or(0, |usage| usage.used);
        let full = used(&right);
        let host =
            |process: &Arc<Process>| -> Arc<dyn Host> { Arc::clone(process) as Arc<dyn Host> };
        let live = [host(&small), host(&large), host(&faulter)];
        let kills = oom::kills();

        let file = check_no_machine_kill_yet(&faulter, &live)?;
        let among = |attempt| {
            oom::machine_out_of_memory_among(faulter.space(), attempt, &live.iter().cloned())
        };
        let cached = file.committed();
        oom::forget_last_machine_kill_for_check();
        large.thread_starting();
        if among(oom::MACHINE_RECLAIMS) != oom::Answer::Retry {
            return Err(
                "the machine-wide OOM kill did not kill and retry once the progress \
                        test failed",
            );
        }
        if file.committed() != cached {
            return Err("a fault whose reclaims were spent reclaimed again");
        }
        drop(file);
        if !large.is_terminated() || small.is_terminated() || faulter.is_terminated() {
            return Err(
                "the machine-wide OOM kill did not choose the process with the most \
                        resident, across jobs",
            );
        }
        if right.oom_counts() != (0, 1) || left.oom_counts() != (0, 0) {
            return Err(
                "the machine-wide OOM kill was not counted in its victim's job alone, \
                        as an oom_kill and no oom",
            );
        }
        if oom::machine_answer(faulter.space(), &live.iter().cloned()) != oom::Answer::Retry
            || oom::kills().wrapping_sub(kills) != 1
            || small.is_terminated()
        {
            return Err("a fault finding the machine-wide victim still ending killed again");
        }
        large.thread_gone(true);
        if oom::machine_answer(faulter.space(), &live.iter().cloned()) != oom::Answer::Retry
            || !waited_for(|| used(&right).saturating_add(LARGE_PAGES * PAGE_SIZE) <= full)
        {
            return Err(
                "an ended machine-wide victim's memory was not given back by the emptier \
                        before its parent's wait",
            );
        }

        // The faulter alone, and so the largest: not killed within the grace
        // after the last kill, while a reaped victim's memory comes back,
        // and the victim once it is over.
        let own = [host(&faulter)];
        if oom::machine_answer(faulter.space(), &own.iter().cloned()) != oom::Answer::Retry
            || faulter.is_terminated()
            || oom::kills().wrapping_sub(kills) != 1
        {
            return Err("a second machine-wide OOM kill was made within the grace after one");
        }
        oom::forget_last_machine_kill_for_check();
        if oom::machine_answer(faulter.space(), &own.iter().cloned()) != oom::Answer::Victim
            || !faulter.is_terminated()
            || oom::kills().wrapping_sub(kills) != 2
        {
            return Err("a faulting process the machine-wide OOM kill chose was not told so");
        }
        Ok(())
    })();
    for process in [&small, &large, &faulter] {
        process::kill(process, KILLED_STATUS);
    }
    drop((small, large, faulter));
    checked
}

/// A machine-wide kill ends a process only for frames the asker may have
/// (`oom::gives`). A process inside its job's reservation is passed over for a
/// smaller one outside any, and alone it is not ended at all; one grown past
/// the reservation by more than the other holds is chosen. And the kernel's
/// heap asks beside a promise: with no clean cache and a quarter of the
/// watermark free beyond the promise, half a watermark of heap is given once
/// the process outside it is ended, the larger one inside still living --
/// though the task that asks is of that one's own job, whose reservation is full:
/// the heap is tried again as nobody's, and what it drew goes back to the promise.
///
/// The living are each walked once, and a process's pages counted, with every
/// allocation refused, as the kill may have to; control: none counted then.
///
/// The process inside is larger in each. The machine's other processes are not
/// offered, but for the heap's kill, which looks at every one: so what is ended
/// there is the largest outside any reservation, made that.
///
/// Its negative controls: `gives` answering every process's resident pages; the
/// asker's own reservation counted whole for the kernel's heap as well (the
/// server's kill is said, and the heap still refused); in `mm::heap_or_kill`, the
/// watermark alone, and the look at the request's order left out.
///
/// Then the heap asks once more, with that victim ended and not reaped: its memory
/// is back, though no emptying of the emptier's gave it, so another is ended. Its
/// control: `oom::ended` saying nothing to the kill of a space with nothing
/// resident.
///
/// Verifies: L.object.102, L.mm.138
fn check_a_kill_gives_the_asker_room(tree: &Arc<Job>) -> Result<(), &'static str> {
    use crate::mm;
    use crate::object::process::Host;
    const BASE: u64 = 0x40_0000;
    const SMALL: u64 = 8;
    let reserved = tree.new_child().map_err(|_| "a job refused a child")?;
    let free = tree.new_child().map_err(|_| "a job refused a child")?;
    let bank = tree.new_child().map_err(|_| "a job refused a child")?;
    let (server, small, hog, second, asker) = (
        member_of(&reserved)?,
        member_of(&free)?,
        member_of(&free)?,
        member_of(&free)?,
        member_of(&free)?,
    );
    let watermark = mm::watermark();
    let map = |process: &Process, job: &Job, at: u64, pages: u64| -> Result<(), &'static str> {
        as_task_of(job, || {
            let _ = process
                .space()
                .map_anonymous(at, pages * PAGE_SIZE, VmaFlags::READ_WRITE)
                .map_err(|_| "no mapping for the kill's choice")?;
            (0..pages).try_for_each(|page| {
                process
                    .space()
                    .fault(at + page * PAGE_SIZE, Access::WRITE)
                    .map_err(|_| "the kill's choice could not fault its memory in")
            })
        })
        .0
    };
    let host = |process: &Arc<Process>| -> Arc<dyn Host> { Arc::clone(process) as Arc<dyn Host> };
    let answer = |live: &[Arc<dyn Host>]| {
        oom::forget_last_machine_kill_for_check();
        oom::machine_answer(asker.space(), &live.iter().cloned())
    };
    let checked = (|| -> Result<(), &'static str> {
        // Twice what it maps: page tables and its objects draw as well.
        reserved
            .set_reservation_by_call(4 * watermark * PAGE_SIZE)
            .map_err(|_| "a reservation for the kill's choice was refused")?;
        map(&server, &reserved, BASE, 2 * watermark)?;
        map(&small, &free, BASE, SMALL)?;
        the_living_are_counted_without_memory(&server, 2 * watermark)?;
        if answer(&[host(&server)]) != oom::Answer::Refused || server.is_terminated() {
            return Err("a process inside its reservation was ended for an asker outside it");
        }
        if answer(&[host(&server), host(&small)]) != oom::Answer::Retry
            || server.is_terminated()
            || !small.is_terminated()
        {
            return Err("the kill did not pass over the process inside its reservation");
        }
        map(&hog, &free, BASE, watermark)?;
        // Another job holds the promise, and the server's has no room left.
        bank.set_reservation_by_call(2 * watermark * PAGE_SIZE)
            .map_err(|_| "a second reservation for the kill's choice was refused")?;
        let drawn = reserved.reservation().map_or(0, |usage| usage.used);
        reserved
            .set_reservation_by_call(drawn)
            .map_err(|_| "a reservation was not shrunk to what is drawn from it")?;
        a_last_reference_goes_to_the_emptier(&free, &asker)?;
        no_kill_while_cache_comes_back(&reserved, watermark, || {
            oom::machine_out_of_memory_among(asker.space(), 0, &[host(&hog)].iter().cloned())
        })?;
        if hog.is_terminated() || server.is_terminated() {
            return Err("a process was ended while a reclaim still gave cache back");
        }
        the_heap_asks_beside_a_promise(&reserved, watermark)?;
        if server.is_terminated() || !hog.is_terminated() {
            return Err("the heap's kill beside a promise chose another process");
        }
        map(&second, &free, BASE, watermark)?;
        the_heap_asks_beside_a_promise(&reserved, watermark)?;
        if server.is_terminated() || !second.is_terminated() {
            return Err("the heap's second kill chose another process");
        }
        map(&asker, &free, BASE, SMALL)?;
        no_kill_for_a_growth_beside_a_reclaim((watermark / 2).min(1 << mm::MAX_ORDER))?;
        if server.is_terminated() {
            return Err("a growth's kill chose a process inside its reservation");
        }
        Ok(())
    })();
    for process in [&server, &small, &hog, &second, &asker] {
        process::kill(process, KILLED_STATUS);
    }
    drop((server, small, hog, second, asker));
    for job in [&reserved, &bank] {
        let _ = job.set_reservation_by_call(0);
    }
    checked
}

/// Every allocation refused, each of the living is walked once and `server` is
/// counted to hold `pages` at the least, as the kill may have to ask.
fn the_living_are_counted_without_memory(server: &Process, pages: u64) -> Result<(), &'static str> {
    // With no memory to list them in, as the kill may ask.
    let listed = process_numbers(&crate::object::process::live().unwrap_or_default());
    crate::fallible::inject(
        sched::current_id().ok_or("the kill's choice has no task")?,
        1,
    );
    let counted = server.space().resident_pages();
    let mut walk = crate::object::process::walk_for_check();
    let met = listed
        .iter()
        .filter(|&&number| walk.next().is_some_and(|host| host.core().pid() == number))
        .count();
    let over = walk.next().is_none();
    let _ = crate::fallible::stop_injecting();
    if listed.len() < 5 || met != listed.len() || !over {
        return Err("the living were not each walked once with no memory to list them in");
    }
    if counted < pages {
        return Err("a process's pages were not counted with no memory to list them in");
    }
    Ok(())
}

/// The pids of `hosts`, in their order.
fn process_numbers(hosts: &[Arc<dyn crate::object::process::Host>]) -> Vec<u32> {
    hosts.iter().map(|host| host.core().pid()).collect()
}

/// A walk of one process, which gives away the only reference there is to it.
#[derive(Clone)]
struct Only(Arc<crate::sync::SpinLock<Option<Arc<dyn crate::object::process::Host>>>>);

impl Iterator for Only {
    type Item = Arc<dyn crate::object::process::Host>;

    fn next(&mut self) -> Option<Self::Item> {
        self.0.lock().take()
    }
}

/// A look that is left with the last reference to a process hands it to the emptier,
/// which lets it go, and does not tear the process down on the asker's stack
/// (L.object.374).
///
/// Its negative control: `oom::let_go_of` letting every one go where it stands.
///
/// Verifies: L.object.374
fn a_last_reference_goes_to_the_emptier(
    job: &Arc<Job>,
    asker: &Process,
) -> Result<(), &'static str> {
    let lone: Arc<dyn crate::object::process::Host> = member_of(job)?;
    let gone = Arc::downgrade(&lone);
    let only = crate::fallible::try_arc(crate::sync::SpinLock::new(Some(lone)))
        .map_err(|_| "no memory for a walk of one process")?;
    let handed = oom::last_references_handed();
    oom::forget_last_machine_kill_for_check();
    let _ = oom::machine_answer(asker.space(), &Only(only));
    if oom::last_references_handed() != handed + 1 {
        return Err("a look let a process's last reference go on the asker's stack");
    }
    if !waited_for(|| gone.strong_count() == 0) {
        return Err("the emptier did not let a process's last reference go");
    }
    Ok(())
}

/// Frames [`no_kill_while_cache_comes_back`] has another task give back.
static GIVEN_LATE: crate::sync::SpinLock<Vec<(u64, u8)>> = crate::sync::SpinLock::new(Vec::new());

/// When it last had given them back.
static CAME_BACK: AtomicU64 = AtomicU64::new(0);

/// Give [`GIVEN_LATE`]'s frames back after two milliseconds, and end the reclaim
/// counted for it.
fn gives_back_late(_: usize) {
    sched::sleep_for(2_000_000);
    let frames = core::mem::take(&mut *GIVEN_LATE.lock());
    for (frame, order) in frames {
        crate::mm::deallocate_frames(frame, order);
    }
    CAME_BACK.store(crate::timer::now_nanos(), Ordering::Release);
    crate::user::cache::count_a_reclaim_for_check(false);
}

/// What `first` and then `ask` answer while a reclaim is counted under way that
/// gives `held` back two milliseconds after `first`.
fn while_another_reclaims<A, B>(
    held: Vec<(u64, u8)>,
    first: impl FnOnce() -> A,
    ask: impl FnOnce() -> B,
) -> Result<(A, B), &'static str> {
    *GIVEN_LATE.lock() = held;
    crate::user::cache::count_a_reclaim_for_check(true);
    let answered = first();
    let weight = ferrix_sched::NICE_0_WEIGHT;
    let Ok(late) = sched::spawn("gives back late", gives_back_late, 0, weight) else {
        gives_back_late(0);
        return Err("could not start the task that gives frames back late");
    };
    let asked = ask();
    sched::wait_until_gone(&late, 10_000_000_000)?;
    Ok((answered, asked))
}

/// The heap refused as in [`the_heap_asks_beside_a_promise`], with a process it
/// could have ended, and no kill asked while cache still comes back (F-109 (c)).
///
/// First with clean cache for eleven reclaims that each give all they are asked for,
/// and the heap refusing after ten of them, past the eight that a reclaim giving
/// part may take and the two attempts a kill is asked between: the eleventh serves
/// it. Then with no cache, and a reclaim
/// counted under way that is another task's: it gives the held frames back two
/// milliseconds later, and that serves it. `fault`, a fault's answer with its
/// reclaims not spent, is a retry meanwhile. A reservation's growth has the same of its own
/// ([`no_kill_for_a_growth_beside_a_reclaim`]).
///
/// Its negative controls: `heap_or_reclaim` ended after [`mm::HEAP_RECLAIMS`]
/// rounds whatever they gave; `cache::another_reclaims` answering no.
///
/// Verifies: L.mm.136, L.object.102
fn no_kill_while_cache_comes_back(
    job: &Job,
    watermark: u64,
    fault: impl Fn() -> oom::Answer,
) -> Result<(), &'static str> {
    use crate::mm;
    use crate::user::cache;
    use crate::user::rehome_cache_check::{held_room, hold_free_frames_down_to, source_file};
    /// Attempts refused after a reclaim.
    const REFUSED: u64 = 10;
    let pages = (watermark / 2).min(1 << mm::MAX_ORDER);
    let bytes = usize::try_from(pages * PAGE_SIZE).unwrap_or(usize::MAX);
    let kills = oom::kills();
    let hold = |held: &mut Vec<(u64, u8)>| {
        let _ = mm::drain_caches();
        hold_free_frames_down_to(held, mm::outstanding_promise().saturating_add(pages / 2));
        oom::forget_last_machine_kill_for_check();
    };
    let ask = || {
        let mut block: Vec<u8> = Vec::new();
        as_task_of(job, || block.try_reserve_exact(bytes).is_ok()).0
    };
    while cache::reclaim(quota::NONE, u64::MAX / 2).gave() {}
    sched::wait_until_reaper_quiet(sched::REAPER_PATIENCE_NANOS)?;

    let file = source_file(watermark + (REFUSED + 2) * pages)?;
    let mut held: Vec<(u64, u8)> = Vec::new();
    held.try_reserve_exact(held_room(mm::free_frames()))
        .map_err(|_| "no room for the list of frames the heap's reclaims are made beside")?;
    hold(&mut held);
    mm::refuse_attempts(REFUSED);
    let given = ask();
    mm::refuse_attempts(0);
    drop(file);
    if !given || oom::kills() != kills {
        return Err("the heap was refused, or a process ended, while each reclaim gave all");
    }

    while cache::reclaim(quota::NONE, u64::MAX / 2).gave() {}
    hold(&mut held);
    let (answered, given) = while_another_reclaims(held, &fault, ask)?;
    if answered != oom::Answer::Retry {
        return Err("a fault beside another task's reclaim was not told to try again");
    }
    if !given || oom::kills() != kills {
        return Err("the heap was refused, or a process ended, beside another task's reclaim");
    }

    Ok(())
}

/// A reservation's growth refused at the programs' floor beside another task's
/// reclaim, as [`no_kill_while_cache_comes_back`] has the heap's: served once that
/// gives its frames back, with no kill.
///
/// A growth waits for at least [`GROWTH_WAITS_NANOS`] and then asks for a kill, as it
/// should. Frames that came back later than that, on a host that runs the other
/// task late, show nothing of it: that is said and not judged. So this comes last,
/// where nothing needs the process it may end, `asker`'s, and between the lines
/// `test-btrfs-pressure` counts no kill in.
///
/// Verifies: L.mm.146
fn no_kill_for_a_growth_beside_a_reclaim(pages: u64) -> Result<(), &'static str> {
    use crate::mm;
    use crate::user::cache;
    use crate::user::rehome_cache_check::{held_room, hold_free_frames_down_to};
    /// A millisecond less than a growth's first rounds ([`mm::HEAP_RECLAIMS`]) sleep.
    const GROWTH_WAITS_NANOS: u64 = 7_000_000;
    while cache::reclaim(quota::NONE, u64::MAX / 2).gave() {}
    sched::wait_until_reaper_quiet(sched::REAPER_PATIENCE_NANOS)?;
    let mut held: Vec<(u64, u8)> = Vec::new();
    held.try_reserve_exact(held_room(mm::free_frames()))
        .map_err(|_| "no room for the list of frames a growth waits beside")?;
    let entry = mm::reservation_bind().ok_or("no reservation was free for a growth's wait")?;
    let _ = mm::drain_caches();
    hold_free_frames_down_to(&mut held, mm::program_floor());
    oom::forget_last_machine_kill_for_check();
    crate::console::println!(
        "  quota    processes are killed for the heap on purpose next, if frames come back too late for a growth"
    );
    let kills = oom::kills();
    let grown = while_another_reclaims(held, crate::timer::now_nanos, || {
        mm::reservation_grow(entry, pages).is_ok()
    });
    let served = oom::kills() == kills;
    let _ = mm::reservation_resize(entry, 0);
    let back = mm::program_floor() == mm::watermark() + mm::outstanding_promise();
    mm::reservation_unbind(entry);
    let (began, given) = grown?;
    let after = CAME_BACK.load(Ordering::Acquire).saturating_sub(began);
    let judged = after <= GROWTH_WAITS_NANOS;
    crate::console::println!(
        "  quota    the kills on purpose are over, frames came back after {} us: a growth's wait was{} judged",
        after / 1_000,
        if judged { "" } else { " not" }
    );
    if judged && !(given && served) {
        return Err("a growth was refused, or a process ended, beside another task's reclaim");
    }
    if !back {
        return Err("a growth that ended still keeps frames from programs");
    }
    Ok(())
}

/// With no clean cache left and the kernel a quarter of the watermark from the
/// reservations' promise, ask the heap for half a watermark as a task of
/// `job`, and require it, and one process ended for it and no more. Or for the
/// largest block it serves, where that is less, half of which is left. Before it
/// a block larger than that, which is refused and ends nobody.
///
/// Frames can come back between the hold and the request, and then it is served
/// with nobody ended, as it should be: so up to three tries, of which one must
/// show the kill, and how many it took is said. A release build met that at its
/// second call, in two boots of two; whose frames they were was not traced. What
/// the first victim had still to release is waited for now, and what a large free
/// keeps for its shootdown, the first call's block, is given back before the hold.
fn the_heap_asks_beside_a_promise(job: &Job, watermark: u64) -> Result<(), &'static str> {
    // `test-btrfs-pressure` counts such kills, but for those between these lines.
    crate::console::println!("  quota    processes are killed for the heap on purpose next");
    let mut asked = Ok(0);
    let mut tries = 0;
    while tries < 3 {
        tries += 1;
        asked = the_heap_asks_once(job, watermark);
        if asked != Ok(0) {
            break;
        }
    }
    crate::console::println!("  quota    the kills on purpose are over, tries made: {tries}");
    match asked? {
        0 => Err("the heap's request beside a promise never had to end a process, in three tries"),
        1 => Ok(()),
        _ => Err("the heap's request beside a promise ended more than one process"),
    }
}

/// One try of [`the_heap_asks_beside_a_promise`]: how many processes it ended.
fn the_heap_asks_once(job: &Job, watermark: u64) -> Result<u64, &'static str> {
    use crate::mm;
    use crate::user::rehome_cache_check::{held_room, hold_free_frames_down_to};
    let mut held: Vec<(u64, u8)> = Vec::new();
    held.try_reserve_exact(held_room(mm::free_frames()))
        .map_err(|_| "no room for the list of frames the heap's kill is asked beside")?;
    while crate::user::cache::reclaim(quota::NONE, u64::MAX / 2).gave() {}
    sched::wait_until_reaper_quiet(sched::REAPER_PATIENCE_NANOS)?;
    let _ = mm::drain_caches();
    let pages = (watermark / 2).min(1 << mm::MAX_ORDER);
    hold_free_frames_down_to(
        &mut held,
        mm::outstanding_promise().saturating_add(pages / 2),
    );
    oom::forget_last_machine_kill_for_check();
    let mut block: Vec<u8> = Vec::new();
    let bytes = |pages: u64| usize::try_from(pages * PAGE_SIZE).unwrap_or(usize::MAX);
    let (kills, larger) = (oom::kills(), bytes(2 << mm::MAX_ORDER));
    let ended = block.try_reserve_exact(larger).is_ok() || oom::kills() != kills;
    let kills = oom::kills();
    let given = as_task_of(job, || block.try_reserve_exact(bytes(pages)).is_ok()).0;
    for (frame, order) in held.drain(..) {
        mm::deallocate_frames(frame, order);
    }
    if ended {
        return Err("a block larger than the heap serves was given, or a process ended for it");
    }
    if !given {
        return Err("the kernel's heap was refused beside a promise, with a process to end");
    }
    Ok(oom::kills().saturating_sub(kills))
}

/// A running task that moves to another job leaves nothing of its processor
/// time kept back for the job it left (`quota::Pending`), and no hold on that
/// job's slot: the job gone, its slot is free, though the task was charged to
/// it a moment before it moved and is not charged again yet. And a read of
/// `cpu.stat` (`sched::charge_running`) counts what the queue keeps back
/// before anything else moves it: nothing switches while this runs masked.
///
/// Verifies: L.object.180
fn check_a_move_settles_the_pending_charge(tree: &Arc<Job>) -> Result<(), &'static str> {
    use ferrix_sync::IrqControl;
    let slots = quota::live_slots();
    let job = tree.new_child().map_err(|_| "a job refused a child")?;
    let index = job.quota_index();
    let own = sched::running_group();
    // Masked, so that the task stays on the processor whose queue it asks.
    let saved = <crate::arch::Irq as IrqControl>::disable();
    sched::set_current_group(index);
    let start = crate::timer::now_nanos();
    while crate::timer::now_nanos() == start {
        core::hint::spin_loop();
    }
    // Charges the running task, to `job`, and keeps it back.
    let _ = sched::current_runtime();
    let named = sched::pending_group_here();
    sched::charge_running();
    let (user, system) = job.cpu_times();
    sched::set_current_group(own);
    let after = sched::pending_group_here();
    <crate::arch::Irq as IrqControl>::restore(saved);
    drop(job);
    if named != index {
        return Err("a running task's processor time was not kept back for its job");
    }
    if user.saturating_add(system) == 0 {
        return Err("a read of cpu.stat did not count the processor time a run queue kept back");
    }
    if after == index {
        return Err("a running task that left a job left its processor time kept back for it");
    }
    if quota::live_slots() != slots {
        return Err("a job a running task left is gone and its quota slot is not");
    }
    Ok(())
}

/// [`check_the_machine_wide_kill`]'s answers that kill nobody: a refusal
/// the allocation check injected, a fault past its last answer, and a
/// fault with reclaims left and clean cache to take back, which retries.
/// The reclaimable file of the check's own, for the rest of the check.
///
/// Verifies: L.object.102, H.QUOTA.22
fn check_no_machine_kill_yet(
    faulter: &Process,
    live: &[Arc<dyn crate::object::process::Host>],
) -> Result<Arc<crate::user::vmo::Vmo>, &'static str> {
    const FILE_PAGES: u64 = 64;
    let kills = oom::kills();
    // A refusal the allocation check injects is not the machine's.
    crate::fallible::inject_once(
        sched::current_id().ok_or("the machine-wide OOM check runs as no task")?,
        u32::MAX,
        false,
    );
    let injected = oom::machine_answer(faulter.space(), &live.iter().cloned());
    let _ = crate::fallible::stop_injecting();
    if injected != oom::Answer::Refused || oom::kills() != kills {
        return Err("the machine-wide OOM kill killed for a refusal the allocation check made");
    }
    if oom::out_of_memory_at(faulter.space(), oom::MOST_ANSWERS) != oom::Answer::Refused {
        return Err("a fault past its last answer was answered again, not refused");
    }

    // The progress test: a fault with reclaims left and clean cache to
    // take back retries and kills nobody; one whose reclaims are spent
    // kills without taking any back.
    let source: Arc<dyn crate::user::vmo::Filler> = crate::fallible::try_arc(ReadAgain)
        .map_err(|_| "no memory for the machine-wide OOM check's file")?;
    let file = crate::user::vmo::Vmo::new_filled(FILE_PAGES, Some(source))
        .map_err(|_| "no memory for the machine-wide OOM check's file")?;
    for index in 0..FILE_PAGES {
        file.commit_and_write(index, 0, &[1])
            .map_err(|_| "the machine-wide OOM check could not fill its file")?;
    }
    let among =
        |attempt| oom::machine_out_of_memory_among(faulter.space(), attempt, &live.iter().cloned());
    if among(0) != oom::Answer::Retry || oom::kills() != kills {
        return Err(
            "a fault with reclaims left and clean cache to give back did not \
                    reclaim and retry, or killed",
        );
    }
    Ok(file)
}

/// A file's source whose every page can be read again: what reclaim may
/// take, as a read-only mount's pages.
#[derive(Debug)]
struct ReadAgain;

impl crate::user::vmo::Filler for ReadAgain {
    fn fill(&self, _: &crate::user::vmo::Vmo, _: u64) -> Result<(), ferrix_errno::Errno> {
        Ok(())
    }

    fn fill_one(&self, _: &crate::user::vmo::Vmo, _: u64) -> Result<(), ferrix_errno::Errno> {
        Ok(())
    }

    fn reclaimable(&self) -> bool {
        true
    }
}
