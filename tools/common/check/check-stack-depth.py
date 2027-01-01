#!/usr/bin/env python3
"""A kernel stack's worst paths, against `vmap::STACK_PAGES` (F-100, F-101; ledger 6623; F-107, F-110).

    check-stack-depth.py <kernel ELF> <x86_64|aarch64|armv7a> [--chains] [--self-test]

Reads the frames from the disassembly and adds them along named paths: a system call down to a
process made, under it the deepest of what that calls, and on top of all a timer's interrupt. It
fails when a path passes the stack, or when a name it walks is gone: a path renamed must be walked
again, not skipped. `--chains` prints each row's deepest chain.

It reads the architecture's own `KERNEL_STACK_PAGES` and wants `FLOOR` bytes left. Every direct call
below `sys_clone` counts as possible, a network namespace's first frames among them, but what cannot be
reached from there, said at `CLONE_CANNOT`. What a timer's interrupt cannot reach is said at
`INTERRUPT_CANNOT`, each with the test that refuses it there, its requirement and the control that
fired without the test.

THE WALK (F-107, ledger 8665): below a function, the deepest chain in which no function appears twice.
Callees are taken in name order, and the result does not depend on that order: the graph is cut into
its strongly connected parts, the parts walked callees first, and inside a part every chain that
repeats no function is read, so a cycle counts each of its functions once on the deepest way round.
A part with more than `CYCLE_CHAINS` such chains is refused rather than cut by order. Ties between
chains of one depth go to the first by name. So one kernel reads one figure on every run.

THE CALLS (F-110): a direct call or tail call on every architecture, ARMv7-A's with the immediate
objdump prints after its target (before F-110 that line went unread, so ARMv7-A's walk reached
nothing); and x86-64's calls through the GOT (`callq *off(%rip)`, a position-independent kernel's
calls between crates, most of its calls), followed by the slot's `R_X86_64_RELATIVE` relocation, as
are its calls through a register the function last loaded from a slot or with a function's address
(`movq off(%rip), %reg` / `leaq`, then `callq *%reg`). x86-64's return addresses, 8 bytes a call, are
counted. Each architecture prints how many calls and jumps through a register or memory it does not
follow. An image with a call through a long-branch thunk or through a GOT slot that resolves to no
function is not judged, and the row fails on it.

A RECLAIM (F-167's review, ledger 12868): the deepest thing an allocation can ask, and the pages go back
through a `dyn` twice and a closure twice. Those calls are named by hand at `HIDDEN_CALLS`, each pattern
failing closed when no function matches it, and the reclaim is walked once, by itself: it is never begun
inside itself, but what it allocates it does ask of the allocator that is already below it, so its depth
stands whole wherever a line reaches it (`fold_reclaim`).

A FAULT ON A FILE'S PAGE (F-168) reads the disk on the faulting task's stack, through four more `dyn`s:
the object's filler, the file's source, the volume's disk and the disk below that. They are named at
`HIDDEN_CALLS` too, so every line that copies to or from a program holds a fault, and a program's own
fault has a line. What is asked of the heap below them is asked under a spin lock or in a reserved
section, where the heap refuses rather than reclaim: named at `AS_IT_STANDS`, each with the lock or the
section, and walked without the reclaim (`fold_as_it_stands`).

A LOWER BOUND, and read as one: other calls through a register or memory (a `dyn` or a function pointer)
are not followed; nor failure paths, formatting and drops; `job::notify`'s `Once` is left out below
`with_context` (its first use is at boot). A tail call counts as a call, its caller's frame kept. It
catches a by-value copy back on a path it walks; it does not prove no other path is deeper.
"""
import importlib.util
import re
import shutil
import struct
import subprocess
import sys
from pathlib import Path

PAGE = 4096
# What the entry and the interrupt each save before any function runs: `SyscallFrame` and each
# architecture's `TrapFrame`; AArch64's interrupt with its vector state, as ledger 6623's walk.
FRAMES = {
    "x86_64": {"entry": 128, "interrupt": 176, "first": "ferrix_syscall_entry"},
    "aarch64": {"entry": 304, "interrupt": 896, "first": "ferrix_kernel_core::trap::dispatch"},
    "armv7a": {"entry": 80, "interrupt": 80, "first": "ferrix_kernel_core::trap::dispatch"},
}
# What a call itself puts on the stack beyond the callee's frame: x86-64's return address. An Arm
# call's link register is saved by the callee's own frame, which `check-frames`' walk reads.
CALL_BYTES = {"x86_64": 8, "aarch64": 0, "armv7a": 0}
# After the architecture's way in. "system_call" is not on x86-64's way.
COMMON = [
    "ferrix_kernel_item::syscall::native_call",
    "ferrix_kernel_item::syscall::native::dispatch",
    "ticket::charging_for_call",
    "ferrix_kernel_item::syscall::native::answer",
]
NATIVE = COMMON + ["ferrix_kernel_load::syscall::launch::make_native"]
SUBTREE = "ferrix_kernel_load::syscall::exec::make_native_in"
LINUX = ["ferrix_kernel_item::syscall::dispatch_with", "syscall::linux::answer_as", "family::sys_clone"]
LINUX_SUBTREE = "process::Process>::new"
# A kernel with no load in it (`personality=user`, FLIP.md LV.5): no Linux call runs on a kernel
# stack there, as `linuxd`'s are its own, so its deepest named call is a region's process made.
# The region's answer holds `process_create_shared` where it is inlined, as in the development
# image; where it is a function of its own it is counted too (the `?`). Named by the walk before
# 2026-11-26 as `process_create_shared` alone, which matched only a closure's instantiation
# (`Process::with_handles::<.., process_create_shared::{closure#3}>`), so the region's answer and
# the inlined body were in no figure (FLIP.md LV.5, ledger 10274, F-124).
USER_NATIVE = COMMON + [
    "syscall::native::region::answer",
    "syscall::native::region::process_create_shared?",
]
USER_SUBTREE = "ferrix_kernel_core::object::process::Process>::new"
# What this row asks to be left on each architecture's stack, for what a lower bound leaves out
# (ledger 7033 D2 for AArch64; x86-64 and ARMv7-A the same since their walks are judged, F-110).
FLOOR = {"x86_64": 4096, "aarch64": 4096, "armv7a": 4096}
# An architecture whose figures judge nothing, and why, beside what `not_judged` finds in an image.
NOT_JUDGED = {}
# `Vmo::retire` passes `cut` false, and `ShadowCopies` exists only with `cut`, which only `cut_mappings`
# passes, so nothing below `sys_clone` reaches this; a truncation does, not through clone.
CLONE_CANNOT = "ShadowCopies>::finish"
# Giving clean cache back, which an allocation the heap refused asks for: see `RECLAIM_CANNOT`.
RECLAIM = "ferrix_kernel_core::user::cache::reclaim"
# The wait for another task's reclaim, where one's own gave nothing (L.mm.136): a sleep.
ANOTHER = "ferrix_kernel_core::user::cache::another_reclaims"
# What a timer's interrupt cannot reach, though a call leads there: each is begun only behind a test
# that refuses it in an interrupt, which a call graph cannot read (ledger 8665, 8738 C1-C3). Each names
# its guard, the requirement that makes it so and the control that fired when the guard went, and
# says where the guard stands. "callers": in every caller, so the function is cut whole. "inside": in
# the function itself, so its frame and its guard's call stay, and only its other callees are cut;
# the regex names the callees kept. A name is matched whole (`purge`, not `purge_held`). One gone from
# the image cuts nothing, so the walk reads deeper, never less: the line under the timer says which
# were found.
INTERRUPT_CANNOT = {
    "ferrix_kernel_core::mm::large::purge": (
        "inside",
        r"sched::may_block",
        "`large::purge` returns at once where `sched::may_block` says no, as it does in every "
        "interrupt's service, whose interrupts are masked (L.mm.145, L.mm.143): control "
        "ef30-red3-c1, the test removed, a masked request's purge panics",
    ),
    "ferrix_kernel_core::object::oom::for_kernel_heap": (
        "callers",
        None,
        "the kernel heap's kill is asked only where `mm::heap_may_reclaim` says yes (`mm::heap_or_kill`, "
        "`mm::reservation_grow`): its `sched::may_block` says no in an interrupt's service, whose "
        "interrupts are masked, and its `irq::in_interrupt` test says no there too (L.mm.138, "
        "L.mm.136's case): control f107-irq-c1, the interrupt test removed",
    ),
    RECLAIM: (
        "callers",
        None,
        "from a timer's interrupt the calls lead to the reclaim by the kernel's allocator alone "
        "(`mm::heap_or_reclaim`, `mm::reservation_grow`), and both ask `mm::heap_may_reclaim` first, as the "
        "kill does (L.mm.136): the same control. Any other caller there is a problem (`RECLAIM_GUARDED`). "
        "A heap charge asks for one too (`quota::KernelHeap`'s, through a `dyn` no walk follows), behind "
        "`sched::may_block`",
    ),
    ANOTHER: (
        "callers",
        None,
        "waited for only after a reclaim of one's own, by the callers that made it (`mm::heap_or_reclaim`, "
        "`mm::reservation_grow`), so behind the same `mm::heap_may_reclaim` (L.mm.136): the same control. Any "
        "other caller there is a problem (`RECLAIM_GUARDED`)",
    ),
}
# What a reclaim (`RECLAIM`) does not reach though a call leads there. Itself and the heap's kill: it marks
# its task for its length, and `mm::heap_may_reclaim` says no to a marked task, so an allocation it makes is
# refused as it stands (L.mm.136, FX-0973), with no wait for another's. A cut's copies: `Vmo::reclaim_clean` retires with `cut` false,
# and `AddressSpace::forget_runs` takes a shadow's pages, by `Vmo::take_range`, only for the file a cut names.
RECLAIM_CANNOT = re.compile(
    r"^ferrix_kernel_core::(user::cache::(reclaim|another_reclaims)|object::oom::for_kernel_heap)$"
    r"|ShadowCopies>::finish$|^<ferrix_kernel_core::user::vmo::Vmo>::take_range$"
)
# The reclaim's callers that a timer's interrupt reaches, each asking `mm::heap_may_reclaim` itself, the
# allocator where one of them is inlined into it. `mm::reclaim_for_kernel` and
# `mm::another_within` ask nothing: where an image keeps one as a function of its own, its callers are
# judged in its place.
RECLAIM_THROUGH = "ferrix_kernel_core::mm::reclaim_for_kernel"
WAIT_THROUGH = "ferrix_kernel_core::mm::another_within"
RECLAIM_GUARDED = re.compile(
    r"^ferrix_kernel_core::mm::(refill_headroom|heap_or_reclaim|reservation_grow)$"
    r"|^<ferrix_kernel_core::mm::KernelAllocator as core::alloc::global::GlobalAlloc>::(alloc|realloc)$"
)
# Calls on a reclaim's way that go through a `dyn`, a closure handed on or a function pointer, which no
# disassembly names: (the callers, the callees, what the call is). Each pattern is matched against every
# function but a check's (`A_CHECK`), and all of its callers are taken to call all of its callees. In an image
# with the syscall layer a pattern that matches nothing is a problem: the call was renamed, name it again.
A_CHECK = re.compile(r"_check::|::check::|raised_checks|_check>|::check>")
# A disk's read, by every disk a mount may stand on.
DISK_READ = (
    r"^<ferrix_kernel_load::(fs::blkio::Accounted|fs::partitions::Partition|fs::served::ServedDisk"
    r"|interfaces::block_ring::RingDisk) as ferrix_kernel_load::fs::block::BlockDevice>::read$"
)
HIDDEN_CALLS = (
    (
        r"^<ferrix_kernel_core::user::vmo::Vmo>::reclaim_clean$",
        r" as ferrix_kernel_core::user::vmo::Filler>::reclaim_clean$",
        "the object's `dyn Filler`",
    ),
    (
        r" as ferrix_kernel_core::user::vmo::Filler>::reclaim_clean$",
        r" as ferrix_vfs::tmpfs::PageSource>::reclaim_clean$",
        "the file's `dyn PageSource`",
    ),
    (
        r" as ferrix_vfs::tmpfs::PageSource>::reclaim_clean$",
        r" as ferrix_kernel_core::user::vmo::Filler>::reclaim_clean::\{closure#0\}$",
        "`drop`, which the filler hands its source",
    ),
    (
        r" as ferrix_kernel_core::user::vmo::Filler>::reclaim_clean::\{closure#0\}$",
        r"^<ferrix_kernel_core::user::vmo::Vmo>::reclaim_clean::\{closure#0\}$",
        "`drop`, which the object hands its filler",
    ),
    (
        r"^ferrix_kernel_core::user::cache::(shrink|reclaim)$",
        r"^ferrix_kernel_load::fs::shrink_dentries$",
        "the filesystem's shrinker (`cache::install_shrinker`)",
    ),
    (
        r"^<ferrix_kernel_core::user::vmo::Vmo>::(fill_for_fault|fill_one_page)$",
        r" as ferrix_kernel_core::user::vmo::Filler>::fill(_one)?$",
        "a fault's fill, through the object's `dyn Filler`",
    ),
    (
        r"^<ferrix_kernel_load::fs::pages::Fill(>| as ferrix_kernel_core::user::vmo::Filler>)::fill",
        r" as ferrix_vfs::tmpfs::PageSource>::fill_range$",
        "a fill's read, through the file's `dyn PageSource`",
    ),
    (
        r"^<ferrix_kernel_load::fs::btrfs::Disk as ferrix_btrfs::volume::Device>::read_at$",
        DISK_READ,
        "the volume's `dyn BlockDevice`",
    ),
    (
        r"^<ferrix_kernel_load::fs::(blkio::Accounted|partitions::Partition) as .*BlockDevice>::read$"
        r"|^<ferrix_kernel_load::fs::blkio::Accounted>::in_turn::<.* as .*BlockDevice>::read::\{closure#0\}>$",
        DISK_READ,
        "the `dyn BlockDevice` a partition or an accounted disk stands on",
    ),
)
# What runs whole where the heap refuses rather than begin a reclaim or a kill (`mm::heap_may_reclaim`, as
# `sched::may_block` says no: preemption off or interrupts masked, L.mm.136), and `large::purge` returns at
# once. Each: its functions, what keeps it so, and, where that is a lock its callers hold and not itself,
# the callers known to: any other is a problem (`unlocked_callers`). Walked by itself without those, and folded into every
# line (`fold_as_it_stands`). A name gone from the image folds nothing, so a line reads deeper, never less.
AS_IT_STANDS = (
    (
        r"^ferrix_kernel_core::fallible::insert(_into_set)?::<",
        "a map's or a set's insert in a reserved section, interrupts masked until it returns (L.mm.37)",
        None,
    ),
    (
        r"^ferrix_fallible::try_push::<alloc::sync::Arc<ferrix_kernel_core::sched::task::Task>>$",
        "`WaitQueue`'s list of waiters grown, under its lock, which masks interrupts: both of its callers",
        r"^<ferrix_kernel_core::sched::wait::WaitQueue>::(wait_sliced|wait_on_any)::<",
    ),
    (r"^<ferrix_kernel_core::object::port::Port>::queue_user$", "the port's queue grown under its lock", None),
    (
        r"^<ferrix_kernel_load::interfaces::block_ring::RingDisk>::submit$",
        "a disk's request queued under the disk's lock, held for all of it that asks the heap",
        None,
    ),
    (
        r"^<ferrix_block::fair::Fair>::enqueue$",
        "a request put in a disk's fair queue, under that queue's lock, which its caller takes",
        r"^<ferrix_kernel_load::fs::blkio::Accounted>::in_turn::<",
    ),
    (r"^<ferrix_btrfs_vfs::cache::NodeCache>::insert$", "a tree node kept, under the cache's lock", None),
    (
        r"^ferrix_kernel_load::fs::btrfs::bounce_as_it_stands$",
        "a misaligned read's buffer, asked for under a spin lock",
        None,
    ),
)
# A library's insert in a reserved section (L.mm.63): the kernel's section is called through a pointer and
# runs the insert through a `dyn FnMut`. The insert's name is the caller's with this after it.
IN_SECTION = re.compile(r"^ferrix_fallible::in_section::<.*>$")
IN_SECTION_RUNS = "::{closure#0}"
LIBRARY_SECTION = "ferrix_kernel_core::fallible::library_section"
# What `Drop for Task` hands the reaper where it may not sleep, and so does not reach there; and what
# its two slots hold, nothing at a drop (FX-0534's rule): a slot's payload is reached by no last drop.
HANDED_OVER = re.compile(
    r"panic|fmt::|leftovers::hand_over|Leftovers"
    r"|object::process::Process|user::space::AddressSpace|UserThread|UserState|RestrictedState"
    r"|ferrix_sched::tree::Slot<|ferrix_sched::tree::Node<|ferrix_sched::Entity<"
)
# What sleeps, or waits on another processor. A way to any of these from what is left is F-104 again.
MAY_SLEEP = re.compile(r"WaitQueue>::wait|sched::block|sched::schedule|sched::sleep|flush_tlb_everywhere|flush_tlb_pages")
# L.object.374 (F-107's B, docs/OOM-REAPER.md, ledger 8784, 8814): no OOM kill unmaps a space where
# it was asked -- the emptier does, a task of its own -- and the hand-off allocates nothing. An exit's
# emptying (`empty_for_exit`, L.user.247) is an unmap of the whole space and is a target as well; the
# release that reaches it through the victim's `Host::kill`, a call through a vtable the walk does not
# follow, is owed to the emptier by `oom::owe_release` (ledger 9611 X6). Each rule:
# where the walk starts, what it must not reach, and what reaching it would mean.
EMPTIES_NOTHING = (
    (
        "ferrix_kernel_core::object::oom::kill_in",
        re.compile(r"user::space::AddressSpace>::(unmap|empty_for_exit)$"),
        "unmaps a space where it was asked",
    ),
    (
        "ferrix_kernel_core::object::oom::hand_over",
        re.compile(r"^__rustc::__rust_alloc$|^__rustc::__rust_realloc$|GlobalAlloc>::alloc$|GlobalAlloc>::realloc$"),
        "allocates in its hand-off",
    ),
)
# What those walks do not follow, each for its reason (ledger 8856 A5):
# * a failure path (a panic stops the machine);
# * a switch (`schedule`, a block, a wait, a sleep): what runs after a switch belongs to another task;
# * a task's last reference let go (`Arc<Task>`'s `drop_slow`): in the hand-off's wake,
#   `EMPTIER_WAIT`'s only waiter is the emptier, a kernel task that never ends, so its reference is
#   never the last; anywhere else on `kill_in`'s walk, a task's last drop is what `drop_rest`'s row
#   walks and bounds (F-104, L.mm.143).
EMPTIES_NOTHING_STOPS = re.compile(
    r"panic|rust_begin_unwind|unwrap_failed|expect_failed|slice_.*fail|alloc_error"
    r"|sched::schedule$|sched::schedule_from|sched::block|WaitQueue>::wait|sched::sleep"
    r"|Arc<ferrix_kernel_core::sched::task::Task>>::drop_slow"
)
# The emptier's own row: its chunk under a timer's interrupt, on a kernel task's stack (8784 C6).
EMPTIER = "ferrix_kernel_core::object::oom::emptier"
# The way out of a system call (F-107, the PO's 2026-11-12 order after a real overflow on x86-64's
# exit with tens of thousands of regions): `deliver::return_to_user`, which builds a pending
# signal's frame on the user stack, or ends the calling thread (`leave_current`) and with the last
# one releases its process and unmaps the whole space, under the way in and a timer's interrupt.
EXIT = "ferrix_kernel_load::syscall::deliver::return_to_user"
# A program's own fault, and its way in on every architecture (F-168).
FAULT_WAY_IN = ["ferrix_trap_entry", "ferrix_kernel_core::trap::dispatch", "ferrix_kernel_core::trap::resolve_user_fault"]
FAULT = "ferrix_kernel_core::object::oom::user_fault"
# Recursions under a judged line (the product owner, 2026-11-12, after a real overflow on x86-64's
# exit through a sort of tens of thousands of ids, F-112). A walk counts a function met twice on a
# chain once, so no figure holds a recursion's depth. SAFETY-MANUAL.md's FM-9: recursion in the item
# is listed, each with an argued bound or none. So every strongly connected part with a cycle that a
# judged line reaches must be listed here, and the row fails on one that is not; and in an image with
# the syscall layer, on an entry no part matches any more (renamed, or gone: take it off), as the way
# out's line fails closed (ledger 9096 H1).
#
# An entry: its name; its functions, each a pattern; whether the part must be exactly those (every
# pattern matches one of its functions and every function one pattern) or only hold one function the
# first pattern matches (a part whose members vary by architecture and build, or one generic's many
# instances); and its bound, argued from the code, or None, with what owns the work. Reviewed by the
# certification consultant.
RECURSIONS = (
    (
        "the scheduler's tree",
        (r"^ferrix_sched::tree::(walk|find|insert|remove|remove_min)::",),
        False,
        "the run queue's and the timers' tree is AVL (ferrix_sched::tree, rebalanced at every insert "
        "and remove): one level a node, at most 1.44 log2(n + 2) for n entities on one processor's queue; "
        "`Ordered`'s set under schedule=windows uses the same insert and remove with plain "
        "order, rebalanced the same way, and insert and remove have the same answer: n is capped today only "
        "by memory (each entity a task holding at least one frame, so n is at most the machine's frames); "
        "for 2^24 frames (64 GiB, a stand-in above any machine max runs on) at most 35 levels, so "
        "(35 - 1) x 64 = 2,176 bytes for plain removal and 34 x 48 = 1,632 for plain insertion against the "
        "4,096 left on the judged line (ledger 10983 D1; the fixed task count is K16.9's, BACKLOG)",
        None,
    ),
    (
        "the kernel heap's reclaim and its OOM kill",
        (r"^ferrix_kernel_core::(user::cache::reclaim|object::oom::for_kernel_heap)$",),
        False,
        "each begun once: a heap allocation reclaims or kills only while its task is not marked "
        "reclaiming (mm::heap_may_reclaim, which also asks for a current task); cache::reclaim marks it "
        "for its length, and a reclaim begun inside one stops the machine (FX-0973); "
        "oom::for_kernel_heap's only callers, mm::heap_or_kill and mm::reservation_grow, each return "
        "unless heap_may_reclaim() and run it inside mm::while_killing, which marks the task, so an "
        "allocation the kill makes is refused as it stands (or served by the reserve, L.mm.139): "
        "one level of each (ledger 9286)",
        None,
    ),
    (
        "a wake telling the epoll sets above it",
        (r"<ferrix_kernel_core::sched::wait::WaitQueue>::wake_all_with$",
         r"<ferrix_kernel_core::sched::wait::WaitQueue>::tell_marks$"),
        True,
        "a queue's marks are the registrations of epoll sets that watch it, and a mark told of a wake "
        "wakes its own set's queue (Mark::tell), whose marks are the sets that hold that set: one level "
        "a set up a chain, and epoll_ctl refuses a loop and a chain more than MAX_NESTS (4) below its "
        "top with ELOOP, under one lock (epoll.rs, add of a set to a set): at most 5 wakes deep",
        None,
    ),
    (
        "a cut's shadow copies decommitted",
        (r"<ferrix_kernel_core::user::vmo::Vmo>::retire_runs$",
         r"<ferrix_kernel_core::user::vmo::Vmo>::retire$",
         r"<ferrix_kernel_core::user::vmo::Vmo>::decommit_in_chunks$",
         r"<ferrix_kernel_core::user::vmo::Vmo>::forget_one_at_a_time$",
         r"^ferrix_kernel_core::user::vmo::forget_together$",
         r"<ferrix_kernel_core::user::vmo::ShadowCopies>::finish$"),
        True,
        "retire_runs hands back ShadowCopies only with `cut` (a truncation, Vmo::cut_mappings: "
        "AddressSpace::forget_runs finds copies only for the file it cuts), and finish gives them back "
        "through decommit_from or retire, both of which call retire_runs with `cut` false, which finds "
        "no copies: one level more, never two",
        None,
    ),
    (
        "a disk below a disk",
        (r"^<ferrix_kernel_load::fs::blkio::Accounted>::in_turn::<",
         r"^<ferrix_kernel_load::fs::blkio::Accounted as .*BlockDevice>::read$",
         r"^<ferrix_kernel_load::fs::partitions::Partition as .*BlockDevice>::read$"),
        True,
        "a partition stands on a registered whole disk, and that is a driver's or a server's with its "
        "accounting around it (`blkio::account_disk`, called for those two alone; `partitions::scan` reads "
        "whole disks and registers what it makes without accounting): one of each, which is what the walk "
        "counts",
        None,
    ),
    (
        "a neighbour solicitation dispatched",
        (r"<ferrix_net::stack::Stack>::dispatch$", r"<ferrix_net::stack::Stack>::neighbor_solicitation$"),
        True,
        "dispatch solicits a next hop it cannot resolve; the solicitation goes to the target's "
        "solicited-node group, a multicast address, which dispatch's hardware_for answers at its first "
        "test without asking: one level more, never two",
        None,
    ),
    (
        "a process's release telling and killing others",
        (r"<ferrix_kernel_load::syscall::process::Process>::release$",
         r"<ferrix_kernel_load::syscall::process::Process>::let_go$",
         r"<ferrix_kernel_load::syscall::process::Process>::end$",
         r"<ferrix_kernel_load::syscall::process::Process>::leave_stop$",
         r"^ferrix_kernel_load::syscall::kill::send$",
         r"^ferrix_kernel_load::syscall::kill::tell_parent$",
         r"^ferrix_kernel_load::syscall::pidns::init_gone$",
         r"^ferrix_kernel_load::syscall::process::kill$"),
        True,
        "a release reached while another runs on the same task (a fatal signal its body sent ending a "
        "process with no thread live) is owed to the outermost release there and run after it, before "
        "it returns: one release body on a kernel stack (Process::release, F-113, ledger 9414, 9427). "
        "A Linux thread keeps the owed list, a kernel task a slot of 16 by its address; a 17th kernel "
        "task inside a release at once, or a process no longer listed, releases at once, counted and "
        "said (the residual)",
        None,
    ),
)


def recursion_listed(part, entry, calls=None):
    """Whether a cyclic part is `entry`'s: exactly its functions; or, for an anchor entry, one holding
    a function its first pattern matches, that anchor cutting every cycle of the part (its other
    functions, on the calls among them, hold none: ledger 9275 K1), since its bound is argued for
    cycles through the anchor alone."""
    _, patterns, whole, _, _ = entry
    if whole:
        return all(any(re.search(pattern, name) for name in part) for pattern in patterns) and all(
            any(re.search(pattern, name) for pattern in patterns) for name in part
        )
    rest = {name for name in part if not re.search(patterns[0], name)}
    if len(rest) == len(part):
        return False
    edges = {name: [callee for callee in (calls or {}).get(name, ()) if callee in rest] for name in rest}
    # A cycle is left when peeling functions no other remaining one calls never empties the rest.
    called = {name: 0 for name in rest}
    for name in rest:
        for callee in edges[name]:
            called[callee] += 1
    free = [name for name, count in called.items() if count == 0]
    peeled = 0
    while free:
        name = free.pop()
        peeled += 1
        for callee in edges[name]:
            called[callee] -= 1
            if called[callee] == 0:
                free.append(callee)
    return peeled == len(rest)


def judge_recursions(arch, frames, parts, user, lines, problems, listed=RECURSIONS, calls=None):
    """Each cyclic part a judged line reaches, said with its entry's bound or owner, or a problem when
    no entry is its; and, but in a user kernel, a problem for each entry no part is."""
    met = set()
    for part in parts:
        largest = max(part, key=lambda name: (frames.get(name, 0), name))
        about = f"`{largest[:100]}` ({len(part)} functions, its largest frame {frames.get(largest, 0)})"
        entry = next((each for each in listed if recursion_listed(part, each, calls)), None)
        if entry is None:
            problems.append(f"{arch}: recursion on a judged path, not listed: {about}")
            continue
        met.add(entry[0])
        name, _, _, bound, owner = entry
        said = f"bound: {bound}" if bound else f"bound: none; {owner}"
        lines.append(f"stack-depth: {arch}: recursion listed, {name}: {about}; {said}")
    if not user:
        for name, *_ in listed:
            if name not in met:
                problems.append(
                    f"{arch}: listed recursion `{name}` is on no judged path: renamed or gone, "
                    "walk it again or take it off the list"
                )


# The stack `ferrix_stack_stop` says its one line on: `trap::STACK_STOP_SIZE`.
STOP_STACK = 4096
LEAVE_OUT = re.compile(
    r"panic|rust_begin_unwind|unwrap_failed|expect_failed|slice_.*fail|alloc_error|fmt::|drop_slow"
    r"|drop_glue|Drop>::drop|ops::drop|job::notify|Once<"
)
TIMER = "ferrix_kernel_core::sched::fire_timers"
TIMER_ABOVE = "ferrix_kernel_core::sched::timer_expired"
# The most chains with no function twice that one strongly connected part may hold before the walk
# refuses it: a part that large is named and cut, not read by an order.
CYCLE_CHAINS = 1_000_000
# A linker's long-branch thunk or veneer: a call through one is not followed.
THUNK = re.compile(r"Thunk|[Vv]eneer")

HEAD = re.compile(r"^([0-9a-f]+) <(.*)>:")
# A direct call or tail call: x86-64's `callq`/`jmp`, Arm's `bl`/`blx`/`b`. ARMv7-A's objdump ends
# the line with the immediate (`@ imm = #...`).
CALL = re.compile(
    r"\b(callq?|jmpq?|bl|blx|b)\s+(?:0x)?[0-9a-f]+ <(.*?)(\+0x[0-9a-f]+)?>(?:\s+@ imm = #-?(?:0x)?[0-9a-f]+)?$"
)
# x86-64's call or tail call through a GOT slot, with the slot's address objdump works out.
GOT_CALL = re.compile(r"\b(?:callq?|jmpq?)\s+\*-?0x[0-9a-f]+\(%rip\)\s+# 0x([0-9a-f]+)")


def objdump():
    found = shutil.which("llvm-objdump")
    if found:
        return found
    sysroot = subprocess.run(
        ["rustc", "--print", "sysroot"], capture_output=True, text=True, check=True
    ).stdout.strip()
    for candidate in sorted(Path(sysroot).glob("lib/rustlib/*/bin/llvm-objdump")):
        return str(candidate)
    raise SystemExit("check-stack-depth: no llvm-objdump (rustup component llvm-tools)")


def frame_reader():
    """`check-frames`' walk: one reader of a frame, its probe loop's size among them (ledger 7275 L3.1)."""
    path = Path(__file__).with_name("check-frames.py")
    spec = importlib.util.spec_from_file_location("check_frames", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module.walk


def got_targets(elf):
    """x86-64: each GOT slot's target address, from the image's `R_X86_64_RELATIVE` relocations, whose
    addend is the address (a static PIE kernel has no other kind). {} for any other image."""
    if elf[:4] != b"\x7fELF" or elf[4] != 2 or elf[5] != 1:
        return {}
    shoff = struct.unpack_from("<Q", elf, 0x28)[0]
    shentsize, shnum = struct.unpack_from("<HH", elf, 0x3A)
    slots = {}
    for index in range(shnum):
        _, kind, _, _, offset, size, _, _, _, _ = struct.unpack_from("<IIQQQQIIQQ", elf, shoff + index * shentsize)
        if kind != 4:  # SHT_RELA
            continue
        for entry in range(offset, offset + size, 24):
            where, info, addend = struct.unpack_from("<QQq", elf, entry)
            if info & 0xFFFFFFFF == 8:  # R_X86_64_RELATIVE
                slots[where] = addend & 0xFFFFFFFFFFFFFFFF
    return slots


# x86-64: a register loaded from a GOT slot (`movq off(%rip), %reg # 0xSLOT`), or with a function's
# own address (`leaq off(%rip), %reg # 0xADDR`), and a call or tail call through a register.
GOT_LOAD = re.compile(r"\bmovq\s+-?0x[0-9a-f]+\(%rip\), %(\w+)\s+# 0x([0-9a-f]+)")
ADDRESS_LOAD = re.compile(r"\bleaq\s+-?0x[0-9a-f]+\(%rip\), %(\w+)\s+# 0x([0-9a-f]+)")
REGISTER_CALL = re.compile(r"\b(?:callq?|jmpq?)\s+\*%(\w+)\s*$")
# A call through a register or memory the walk does not follow: x86-64's through memory (not the GOT)
# or a register it holds no load of; AArch64's `blr`; ARMv7-A's `blx` to a register.
OTHER_INDIRECT = re.compile(
    r"\b(?:callq?|jmpq?)\s+\*-?(?:0x[0-9a-f]+)?\((?!%rip)|\bblr\s+x\d+|\bblx\s+r\d+"
)
# What an x86-64 call leaves undefined: the System V caller-saved registers.
CALLER_SAVED = ("rax", "rcx", "rdx", "rsi", "rdi", "r8", "r9", "r10", "r11")
# Instructions that write registers they do not name.
IMPLICIT = {"cpuid": ("rax", "rbx", "rcx", "rdx"), "rdtsc": ("rax", "rdx"), "rdtscp": ("rax", "rcx", "rdx"),
            "rdmsr": ("rax", "rdx"), "syscall": ("rcx", "r11")}


def register(name):
    """An x86-64 register's 64-bit name: `eax`, `ax`, `al` are `rax`; `r15d` is `r15`."""
    name = name.lower()
    numbered = re.fullmatch(r"(r(?:8|9|1[0-5]))[dwb]?", name)
    if numbered:
        return numbered.group(1)
    for full, parts in (
        ("rax", ("rax", "eax", "ax", "al", "ah")), ("rbx", ("rbx", "ebx", "bx", "bl", "bh")),
        ("rcx", ("rcx", "ecx", "cx", "cl", "ch")), ("rdx", ("rdx", "edx", "dx", "dl", "dh")),
        ("rsi", ("rsi", "esi", "si", "sil")), ("rdi", ("rdi", "edi", "di", "dil")),
        ("rbp", ("rbp", "ebp", "bp", "bpl")), ("rsp", ("rsp", "esp", "sp", "spl")),
    ):
        if name in parts:
            return full
    return name


def read_frames(text, slots=None):
    """Each function's frame in bytes, what it calls, in name order, the calls through a GOT slot that
    resolved to no function, and the calls through a register or memory not followed.

    `slots` maps a GOT slot to its target address (`got_targets`), for x86-64: a call through a slot
    is followed to its target, and so is a call through a register this function last loaded from a
    slot or with a function's address, in the order its instructions are written. A load is dropped
    when an instruction writes the register, and a call drops the caller-saved ones; a register held
    by no load is a call not followed."""
    frames = {name: frame for name, (frame, _) in frame_reader()(text).items()}
    starts = {}
    if slots is not None:
        for line in text.splitlines():
            head = HEAD.match(line)
            if head:
                starts[int(head.group(1), 16)] = head.group(2)
    calls, current, unresolved, unfollowed, held = {}, None, 0, 0, {}
    for line in text.splitlines():
        head = HEAD.match(line)
        if head:
            current = head.group(2)
            calls[current] = set()
            held = {}
            continue
        if current is None:
            continue
        call = CALL.search(line)
        callee = call.group(2) if call else None
        # A branch inside the function is no call; a call (not a jump) to its own start is a
        # recursion, kept as an edge for `Walk.recursions` to name (a walk counts it once).
        if callee == current and call.group(1) in ("call", "callq", "bl", "blx") and not call.group(3):
            calls[current].add(callee)
        called = callee is not None and callee != current
        if callee is None and slots is not None:
            through = GOT_CALL.search(line)
            loaded = GOT_LOAD.search(line)
            address = ADDRESS_LOAD.search(line)
            by_register = REGISTER_CALL.search(line)
            if through:
                called = True
                callee = starts.get(slots.get(int(through.group(1), 16)))
                unresolved += callee is None
            elif by_register:
                called = True
                target = held.get(register(by_register.group(1)), "")
                if target is None:
                    unresolved += 1
                elif target:
                    callee = target
                else:
                    unfollowed += 1
            elif loaded:
                # A slot whose target is no function's start is data: None, a call through it unresolved.
                held[register(loaded.group(1))] = starts.get(slots.get(int(loaded.group(2), 16)))
                continue
            elif address and int(address.group(2), 16) in starts:
                held[register(address.group(1))] = starts[int(address.group(2), 16)]
                continue
            else:
                fields = line.split("#", 1)[0].split("\t")
                mnemonic = fields[1].strip() if len(fields) > 1 else ""
                operands = fields[2].strip() if len(fields) > 2 else ""
                written = [register(r) for r in IMPLICIT.get(mnemonic, ())]
                last = operands.rsplit(",", 1)[-1].strip()
                if last.startswith("%"):
                    written.append(register(last[1:]))
                if mnemonic.startswith(("xchg", "xadd", "cmpxchg")):
                    written += [register(r) for r in re.findall(r"%(\w+)", operands)]
                for name in written:
                    held.pop(name, None)
        if callee is None and not called and OTHER_INDIRECT.search(line):
            unfollowed += 1
            called = True
        if called:
            for name in CALLER_SAVED:
                held.pop(name, None)
        if callee is not None and callee != current:
            calls[current].add(callee)
    return frames, {name: sorted(callees) for name, callees in calls.items()}, unresolved, unfollowed


def itself(name, part):
    """Whether `name` is the function `part` names, not a closure of it or an instantiation of
    another function that takes it as a type argument: `part` ends the name, or is followed by
    its own generic arguments or Rust's hash."""
    at = name.rfind(part)
    if at < 0:
        return False
    rest = name[at + len(part):]
    if rest.startswith("::<"):
        # Its own generic arguments, brackets balanced, and nothing after them but the hash
        # (ledger 10274 L1): `f::<T>::{closure#0}` and `f::<T>::inner` are not `f`.
        depth = 0
        for index, char in enumerate(rest[2:], start=2):
            depth += (char == "<") - (char == ">")
            if depth == 0:
                rest = rest[index + 1:]
                break
        else:
            return False
    return rest == "" or re.fullmatch(r"::h[0-9a-f]{16}", rest) is not None


def named_on_path(frames, part, problems):
    """A judged path's function: the shortest name that is `part` itself (`itself`). A part ending
    in `?` may be inlined into the one before it, and is then None, with no problem. A part that
    only a closure or another function's instantiation holds is a problem: its body is inlined, and
    the path must name the function that holds it, or its frame is in no figure."""
    optional = part.endswith("?")
    part = part.rstrip("?")
    whole = [name for name in frames if itself(name, part)]
    if whole:
        return min(whole, key=lambda name: (len(name), name))
    if optional:
        return None
    held = sorted((name for name in frames if part in name), key=lambda name: (len(name), name))
    if held:
        problems.append(
            f"only a closure or another function's instantiation holds `{part}` ({held[0][:120]}): "
            "it is inlined into its caller, so name the caller on the path"
        )
    else:
        problems.append(f"no function holds `{part}`: the path was renamed, walk it again")
    return None


class CycleTooLarge(Exception):
    pass


class Walk:
    """The deepest chain below a function in which no function appears twice, over the calls whose
    callee has a frame and is not `leave`'s; a function weighs its frame and `call_bytes`.

    Order-free by construction: Tarjan's strongly connected parts come out callees first; a part's
    function reads, for every chain inside the part from it that repeats nothing, the chain's weight
    and the deepest way out of its last function, and keeps the deepest. Out of a part is a part
    already read, which cannot lead back, so its figure holds whatever called it."""

    def __init__(self, frames, calls, leave, call_bytes=0, inside=None):
        self.frames, self.calls, self.leave, self.call_bytes = frames, calls, leave, call_bytes
        # name -> the regex of the only callees it keeps: a guard inside the function (`INTERRUPT_CANNOT`).
        self.inside = inside or {}
        self.best = {}  # name -> (depth, chain)
        # Each strongly connected part with a cycle in it, as a sorted tuple of its functions: a
        # recursion, whose depth this walk does not bound (it counts each function once).
        self.cycles = {}  # name -> its part, for every function in a cyclic part

    def weight(self, name):
        return self.frames[name] + self.call_bytes

    def recursions(self, start):
        """The cyclic parts reachable from `start` by the calls this walk follows, each a sorted
        tuple of its functions, in name order."""
        self.read(start)
        return sorted({self.cycles[name] for name in self.reached(start) if name in self.cycles})

    def reached(self, start):
        """`start` and every function reachable from it by the calls this walk follows."""
        seen, todo = {start}, [start]
        while todo:
            for callee in self.callees(todo.pop()):
                if callee not in seen:
                    seen.add(callee)
                    todo.append(callee)
        return seen

    def callees(self, name):
        kept = self.inside.get(name)
        return [
            c
            for c in self.calls.get(name, ())
            if c in self.frames and c != name and not self.leave(c) and (kept is None or re.search(kept, c))
        ]

    def depth(self, start):
        self.read(start)
        return self.best[start][0]

    def chain(self, start):
        self.read(start)
        return self.best[start][1]

    def read(self, start):
        if start in self.best:
            return
        index, low, on, stack, counter = {}, {}, set(), [], 0
        work = [(start, iter(self.callees(start)))]
        index[start] = low[start] = counter
        counter += 1
        stack.append(start)
        on.add(start)
        while work:
            name, rest = work[-1]
            for callee in rest:
                if callee in self.best:
                    continue
                if callee not in index:
                    index[callee] = low[callee] = counter
                    counter += 1
                    stack.append(callee)
                    on.add(callee)
                    work.append((callee, iter(self.callees(callee))))
                    break
                if callee in on:
                    low[name] = min(low[name], index[callee])
            else:
                work.pop()
                if work:
                    low[work[-1][0]] = min(low[work[-1][0]], low[name])
                if low[name] == index[name]:
                    part = []
                    while True:
                        member = stack.pop()
                        on.discard(member)
                        part.append(member)
                        if member == name:
                            break
                    self.read_part(part)

    def way_out(self, name, inside):
        """The deepest callee outside `inside`, already read: (depth, chain), the first by name on a tie."""
        best = (0, ())
        for callee in self.callees(name):
            if callee in inside:
                continue
            depth, chain = self.best[callee]
            if depth > best[0] or (depth == best[0] and depth and chain < best[1]):
                best = (depth, chain)
        return best

    def read_part(self, part):
        inside = set(part)
        if len(part) > 1 or part[0] in self.calls.get(part[0], ()):
            cycle = tuple(sorted(part))
            for name in part:
                self.cycles[name] = cycle
        out = {name: self.way_out(name, inside) for name in part}
        inner = {name: [c for c in self.callees(name) if c in inside] for name in part}
        chains = 0
        for first in sorted(part):
            best = (-1, ())
            # Every chain inside the part from `first` that repeats no function, as a stack of
            # (function, its callees inside not yet tried); each chain read ends where it stands.
            path, weight, seen = [first], self.weight(first), {first}
            trail = [iter(inner[first])]
            while True:
                chains += 1
                if chains > CYCLE_CHAINS:
                    raise CycleTooLarge(
                        f"a cycle of {len(part)} functions, `{min(part)[:80]}` among them, holds more than "
                        f"{CYCLE_CHAINS} chains with no function twice: name and cut it"
                    )
                depth, chain = out[path[-1]]
                candidate = (weight + depth, tuple(path) + chain)
                if candidate[0] > best[0] or (candidate[0] == best[0] and candidate[1] < best[1]):
                    best = candidate
                step = next((c for c in trail[-1] if c not in seen), None)
                while step is None:
                    trail.pop()
                    if not trail:
                        break
                    gone = path.pop()
                    seen.discard(gone)
                    weight -= self.weight(gone)
                    step = next((c for c in trail[-1] if c not in seen), None)
                if not trail:
                    break
                path.append(step)
                seen.add(step)
                weight += self.weight(step)
                trail.append(iter(inner[step]))
            self.best[first] = best


def drop_rest(frames, calls, problems):
    """What a task's last drop still does where it may not sleep (F-104, ledger 7103 (8)): its deepest
    chain, with the fields it hands the reaper left out, and a refusal of any way from there to a wait
    (no `INTERRUPT_CANNOT` here: a way behind a run-time test is still a way). Answers the depth, or 0
    if the image has no such drop."""
    start = next((name for name in sorted(frames) if "drop_glue::<ferrix_kernel_core::sched::task::Task>" in name), None)
    if start is None:
        return 0
    found, seen, todo = set(), {start}, [start]
    while todo:
        name = todo.pop()
        for callee in calls.get(name, ()):
            if callee not in frames or HANDED_OVER.search(callee):
                continue
            if MAY_SLEEP.search(callee):
                found.add(f"a task's last drop reaches `{callee[:90]}` by way of `{name[:70]}` (F-104)")
            elif callee not in seen:
                seen.add(callee)
                todo.append(callee)
    problems.extend(sorted(found))
    walk = Walk(frames, calls, lambda name: bool(HANDED_OVER.search(name) or MAY_SLEEP.search(name)))
    return walk.depth(start)


def reclaims_in_interrupt(walk, calls, starts, problems):
    """A problem for each function `walk` reaches from an interrupt's `starts` that calls the reclaim, or
    waits for another task's, and is none of `RECLAIM_GUARDED`: the reclaim is cut there whole, for a test its callers make."""
    seen, todo = set(starts), list(starts)
    while todo:
        name = todo.pop()
        asks = {RECLAIM, RECLAIM_THROUGH, ANOTHER, WAIT_THROUGH} & set(calls.get(name, ()))
        if asks and name not in (RECLAIM_THROUGH, WAIT_THROUGH) and not RECLAIM_GUARDED.search(name):
            problems.append(
                f"`{name[:100]}` calls the reclaim, or waits for another's, and is reached from a timer's interrupt: it is not one of "
                "RECLAIM_GUARDED, so say what refuses it there"
            )
        for callee in walk.callees(name):
            if callee not in seen:
                seen.add(callee)
                todo.append(callee)


def hidden_calls(frames, calls, user, problems, hidden=HIDDEN_CALLS):
    """`calls` with `HIDDEN_CALLS`' calls in it, and how many were added; a pattern that matches no
    function is a problem, but in a user kernel, whose files are linuxd's."""
    out, added = dict(calls), 0
    for callers, callees, what in hidden:
        both = [
            sorted(name for name in frames if re.search(pattern, name) and not A_CHECK.search(name))
            for pattern in (callers, callees)
        ]
        for pattern, found in zip((callers, callees), both):
            if not found and not user:
                problems.append(f"no function matches `{pattern}` ({what}): the hidden call was renamed, name it again")
        # The shrinker's caller may be inlined into the reclaim: both patterns' functions then call it.
        for caller in both[0]:
            more = sorted(set(out.get(caller, ())) | set(both[1]))
            added += len(more) - len(out.get(caller, ()))
            out[caller] = more
    return out, added


def fold_as_it_stands(frames, calls, call_bytes):
    """`frames` and `calls` in which each of `AS_IT_STANDS` and each library's insert in a section
    (`IN_SECTION`) is one function of its whole depth, no reclaim, kill or purge below it, that calls
    nothing; with the walk that read them and the functions folded."""
    inside = {name: kept for name, (kind, kept, _) in INTERRUPT_CANNOT.items() if kind == "inside"}
    never = {name for name, (kind, _, _) in INTERRUPT_CANNOT.items() if kind == "callers"}

    def refused(name):
        return bool(LEAVE_OUT.search(name)) or name in never

    linked = dict(calls)
    sections = [name for name in frames if IN_SECTION.search(name) and name + IN_SECTION_RUNS in frames]
    if LIBRARY_SECTION in frames:
        # Each its own way through the section, which one function in a graph would mix.
        for name in sections:
            own = LIBRARY_SECTION + " for " + name
            frames = dict(frames, **{own: frames[LIBRARY_SECTION]})
            linked[own] = [*linked.get(LIBRARY_SECTION, ()), name + IN_SECTION_RUNS]
            linked[name] = [own]
    walk = Walk(frames, linked, refused, call_bytes, inside)
    named = [re.compile(pattern) for pattern, _, _ in AS_IT_STANDS]
    folded = sections + [name for name in frames if any(pattern.search(name) for pattern in named)]
    whole = dict(frames, **{name: walk.depth(name) - call_bytes for name in folded})
    return whole, dict(linked, **{name: [] for name in folded}), walk, sorted(folded)


def unlocked_callers(calls, problems, standing=AS_IT_STANDS):
    """A problem for each caller of a function that stands on its callers' lock which is not known to hold
    it: folded unseen, a reclaim it begins would be in no line. A check's own caller is not the kernel's."""
    for pattern, what, callers in standing:
        if callers is None:
            continue
        for name in sorted(calls):
            if A_CHECK.search(name) or re.search(callers, name):
                continue
            problems.extend(
                f"`{name[:100]}` calls `{callee[:80]}` and is not known to hold its lock ({what}): "
                "say so in AS_IT_STANDS, or the reclaim it may begin is in no line"
                for callee in calls[name]
                if re.search(pattern, callee)
            )


def fold_reclaim(frames, calls, call_bytes):
    """The reclaim walked by itself, and `frames` and `calls` in which it is one function of that depth
    that calls nothing: what it allocates goes through the allocator that called it a second time, which a
    walk that counts a function once would miss. Answers them with the reclaim's walk, or None for it in an
    image with no reclaim."""
    if RECLAIM not in frames:
        return frames, calls, None
    walk = Walk(
        frames,
        calls,
        lambda name: bool(LEAVE_OUT.search(name) or RECLAIM_CANNOT.search(name)),
        call_bytes,
    )
    whole = dict(frames)
    whole[RECLAIM] = walk.depth(RECLAIM) - call_bytes
    return whole, dict(calls, **{RECLAIM: []}), walk


def empties_nothing(frames, calls, problems):
    """L.object.374's walks: from each rule's start by the calls the walk follows, the functions
    reached, and a problem for each way to what it must not reach. Answers a line's text, or None for
    an image with no OOM kill."""
    # A generic's instances each (`kill_in` is one over what it walks).
    instances = {
        start: [name for name in sorted(frames) if name == start or name.startswith(start + "::<")]
        for start, _, _ in EMPTIES_NOTHING
    }
    if not any(instances.values()):
        return None
    counts = []
    for start, target, what in EMPTIES_NOTHING:
        if not instances[start]:
            problems.append(f"no function `{start}`: L.object.374's walk was renamed, walk it again")
            continue
        found, seen, todo = set(), set(instances[start]), list(instances[start])
        while todo:
            name = todo.pop()
            for callee in calls.get(name, ()):
                if callee not in frames or EMPTIES_NOTHING_STOPS.search(callee):
                    continue
                if target.search(callee):
                    found.add(f"the OOM kill {what}: `{callee[:80]}` by way of `{name[:70]}` (L.object.374)")
                elif callee not in seen:
                    seen.add(callee)
                    todo.append(callee)
        problems.extend(sorted(found))
        counts.append(f"`{start.rsplit('::', 1)[-1]}` reaches {len(seen)}")
    return ", ".join(counts)


def not_judged(arch, calls, unresolved):
    """Why this image's figures judge nothing, or None: a call through a thunk or veneer, or through a
    GOT slot that resolved to no function, is a call the walk cannot follow (F-110). The row fails on
    it (ledger 8738 B2): an image the walk cannot read is never passed."""
    thunks = sum(1 for callees in calls.values() for callee in callees if THUNK.search(callee))
    if thunks:
        return f"not judged: {thunks} calls through a long-branch thunk are not followed"
    if unresolved:
        return f"not judged: {unresolved} calls through the GOT resolve to no function"
    return NOT_JUDGED.get(arch)


def rows_named(frames, user, problems):
    """The way out's and the emptier's lines fail closed (ledger 9096 H1): in an image with the
    syscall layer, a start the walk does not find is a problem, as `named` says one, not a line left
    out. A user kernel has no load and is excepted."""
    if user:
        return
    for start, what in ((EXIT, "the way out"), (EMPTIER, "the OOM emptier")):
        if start not in frames:
            problems.append(f"no function `{start}`: {what}'s line was renamed, walk it again")


def judge(frames, calls, arch, stack_bytes, unresolved=0, show_chains=False, unfollowed=0):
    """Lines to print and the problems."""
    problems, lines = [], []
    frame = FRAMES[arch]
    floor = FLOOR.get(arch, 0)
    why_not = not_judged(arch, calls, unresolved)
    remark = f" ({why_not})" if why_not else ""
    if why_not:
        problems.append(f"{arch}: {why_not}")
    each = CALL_BYTES[arch]
    user = not any("ferrix_kernel_load::" in name for name in frames)
    seen_calls, hidden = hidden_calls(frames, calls, user, problems)
    unlocked_callers(calls, problems)
    standing, standing_calls, standing_walk, stood = fold_as_it_stands(frames, seen_calls, each)
    folded, below_reclaim, reclaim_walk = fold_reclaim(standing, standing_calls, each)
    plain = Walk(folded, below_reclaim, LEAVE_OUT.search, each)
    # The emptier is marked inside a reclaim for its whole life (L.object.376), so it begins none.
    marked = Walk(
        frames, calls, lambda name: bool(LEAVE_OUT.search(name)) or name == RECLAIM, each
    )
    whole = {name for name, (kind, _, _) in INTERRUPT_CANNOT.items() if kind == "callers"}
    inside = {name: kept for name, (kind, kept, _) in INTERRUPT_CANNOT.items() if kind == "inside"}
    under_irq = Walk(frames, calls, lambda name: bool(LEAVE_OUT.search(name)) or name in whole, each, inside)
    clone_walk = Walk(folded, below_reclaim, lambda name: bool(LEAVE_OUT.search(name)) or CLONE_CANNOT in name, each)

    def chain_line(label, chain):
        if show_chains:
            lines.append(f"stack-depth: {arch}: {label}'s deepest: " + " > ".join(chain))

    # The dispatcher and the architecture's own function may be one by inlining; one must exist.
    way_in = []
    if arch == "x86_64":
        way_in.append(frame["first"])
    else:
        ways = [frame["first"], f"ferrix_kernel_core::arch::{arch}::trap::system_call"]
        # Text, not a frame: which of the two names this image holds at all; each is then named
        # as a function below (`named_on_path`).
        found = [way for way in ways if any(way in name for name in frames)]
        way_in += found or ways
        way_in.append("ferrix_kernel_core::trap::system_call")
    timer = named_on_path(frames, TIMER, problems)
    above = named_on_path(frames, TIMER_ABOVE + "?", [])
    rest = drop_rest(frames, calls, problems)
    lines.append(f"stack-depth: {arch}: what a task's last drop leaves, under an interrupt: {rest}{remark}")
    kill = empties_nothing(frames, calls, problems)
    if kill:
        lines.append(
            f"stack-depth: {arch}: the OOM kill unmaps nothing where it was asked, and its hand-off "
            f"allocates nothing (L.object.374): {kill}"
        )
    lines.append(
        f"stack-depth: {arch}: calls and jumps through a register or memory not followed: {unfollowed} "
        "(what makes the row a lower bound)"
    )
    cut = sorted(
        f"`{name.rsplit('::', 1)[-1]}`" + (" but its guard" if kind == "inside" else "")
        for name, (kind, _, _) in INTERRUPT_CANNOT.items()
        if name in frames
    )
    lines.append(
        f"stack-depth: {arch}: under a timer's interrupt, not walked (INTERRUPT_CANNOT): "
        + (", ".join(cut) or "none in this image")
    )
    rows_named(frames, user, problems)
    paths = (
        (("a region's process made", way_in + USER_NATIVE, USER_SUBTREE),)
        if user
        else (
            ("a process made", way_in + NATIVE, SUBTREE),
            ("clone to Process::new", way_in + LINUX, LINUX_SUBTREE),
        )
    )
    if user:
        lines.append(f"stack-depth: {arch}: a user kernel: no load, so a Linux call's paths are linuxd's")
    try:
        deep_timer = None
        for label, chain, subtree in paths:
            missing = []
            names = []
            for part in chain:
                name = named_on_path(frames, part, missing)
                if name:
                    names.append(name)
                elif part.endswith("?") and names:
                    lines.append(
                        f"stack-depth: {arch}: {label}: `{part.rstrip('?').rsplit('::', 1)[-1]}` is inlined, "
                        f"counted in `{names[-1].rsplit('::', 1)[-1]}`"
                    )
            below = named_on_path(frames, subtree, missing)
            if missing or timer is None:
                return lines, problems + missing
            if deep_timer is None:
                top = max((timer, above or timer), key=lambda name: (under_irq.depth(name), name))
                deep_timer = under_irq.depth(top) + rest
                reclaims_in_interrupt(under_irq, calls, {name for name in (timer, above) if name}, problems)
                chain_line("a timer's interrupt", under_irq.chain(top))
            total = frame["entry"] + sum(frames[name] + each for name in names)
            depth = plain.depth(below)
            worst = total + depth + frame["interrupt"] + deep_timer
            lines.append(
                f"stack-depth: {arch}: {label}: {total} + {depth} + {frame['interrupt']} + "
                f"{deep_timer} the timer's = {worst} of {stack_bytes}, a lower bound{remark}"
            )
            chain_line(label, plain.chain(below))
            if worst > stack_bytes - floor:
                problems.append(
                    f"{arch}: {label} under a timer's interrupt reaches {worst} of {stack_bytes} bytes, {floor} to be left"
                )
        if reclaim_walk:
            lines.append(
                f"stack-depth: {arch}: a reclaim, wherever a line reaches one: {reclaim_walk.depth(RECLAIM)}, "
                f"{hidden} hidden calls named by hand"
            )
            chain_line("a reclaim", reclaim_walk.chain(RECLAIM))
        # All of what direct calls reach below `sys_clone`, as possible, but what `CLONE_CANNOT` says.
        clone = None if user else named_on_path(frames, "family::sys_clone", problems)
        if clone:
            parts = [named_on_path(frames, part, problems) for part in way_in + LINUX[:-1]]
            chain = sum(frames[name] + each for name in parts if name)
            below = clone_walk.depth(clone)
            worst = frame["entry"] + chain + below + frame["interrupt"] + deep_timer
            lines.append(
                f"stack-depth: {arch}: clone by every direct call: {frame['entry'] + chain} + {below} + "
                f"{frame['interrupt']} + {deep_timer} the timer's = {worst} of {stack_bytes}, a lower bound{remark}"
            )
            chain_line("clone by every direct call", clone_walk.chain(clone))
            if worst > stack_bytes - floor:
                problems.append(
                    f"{arch}: clone by every direct call reaches {worst} of {stack_bytes} bytes, {floor} to be left"
                )
        # A program's own fault: the trap's frame, the dispatcher and the fault, which on a file's page
        # reads the disk (F-168), under a timer's interrupt.
        faults = None if user else named_on_path(frames, FAULT, problems)
        if faults:
            ways = [named_on_path(frames, part, problems) for part in FAULT_WAY_IN]
            total = frame["interrupt"] + sum(frames[name] + each for name in ways if name)
            depth = plain.depth(faults)
            worst = total + depth + frame["interrupt"] + deep_timer
            lines.append(
                f"stack-depth: {arch}: a program's own fault: {total} + {depth} + {frame['interrupt']} + "
                f"{deep_timer} the timer's = {worst} of {stack_bytes}, a lower bound{remark}"
            )
            chain_line("a program's own fault", plain.chain(faults))
            if worst > stack_bytes - floor:
                problems.append(
                    f"{arch}: a program's own fault under a timer's interrupt reaches {worst} of {stack_bytes} "
                    f"bytes, {floor} to be left"
                )
        # The way out of a system call: a signal's frame, or a thread's end with its process
        # released and its space unmapped, under the way in and a timer's interrupt.
        if not user and EXIT in frames:
            ways = [named_on_path(frames, part, problems) for part in way_in]
            total = frame["entry"] + sum(frames[name] + each for name in ways if name)
            depth = plain.depth(EXIT)
            worst = total + depth + frame["interrupt"] + deep_timer
            lines.append(
                f"stack-depth: {arch}: the way out (a signal's frame, a thread's end): {total} + {depth} + {frame['interrupt']} + "
                f"{deep_timer} the timer's = {worst} of {stack_bytes}, a lower bound{remark}"
            )
            chain_line("the way out", plain.chain(EXIT))
            if worst > stack_bytes - floor:
                problems.append(
                    f"{arch}: the way out of a system call under a timer's interrupt reaches {worst} of "
                    f"{stack_bytes} bytes, {floor} to be left"
                )
        # The OOM kill's emptier, a kernel task: its chunk under a timer's interrupt (L.object.376).
        if EMPTIER in frames:
            depth = marked.depth(EMPTIER)
            worst = depth + frame["interrupt"] + deep_timer
            lines.append(
                f"stack-depth: {arch}: the OOM emptier: {depth} + {frame['interrupt']} + {deep_timer} the "
                f"timer's = {worst} of {stack_bytes}, a lower bound{remark}"
            )
            chain_line("the OOM emptier", marked.chain(EMPTIER))
            if worst > stack_bytes - floor:
                problems.append(
                    f"{arch}: the OOM emptier under a timer's interrupt reaches {worst} of {stack_bytes} bytes, "
                    f"{floor} to be left"
                )
        # The report of an overflow, on its emergency stack of the same size, with the machine stopping.
        overflow = next((name for name in sorted(frames) if "trap::stack_overflow" in name), None)
        if overflow:
            depth = plain.depth(overflow)
            lines.append(f"stack-depth: {arch}: an overflow's report: {depth} of {stack_bytes}, a lower bound{remark}")
            if depth > stack_bytes:
                problems.append(f"{arch}: an overflow's report reaches {depth} of its stack's {stack_bytes} bytes")
        stop = next((name for name in sorted(frames) if "trap::stack_stop_report" in name), None)
        if stop:
            depth = plain.depth(stop)
            lines.append(
                f"stack-depth: {arch}: an overflow with no stack left: {depth} of {STOP_STACK}, a lower bound{remark}"
            )
            if depth > STOP_STACK:
                problems.append(f"{arch}: an overflow's last line reaches {depth} of its stack's {STOP_STACK} bytes")
        # Every recursion a judged line reaches: named, and refused unless listed (RECURSIONS).
        roots = [
            (plain, below_name) for below_name in (named_on_path(frames, sub, []) for _, _, sub in paths) if below_name
        ]
        roots += [(clone_walk, clone)] if clone else []
        roots += [(under_irq, name) for name in (timer, above) if name]
        roots += [(plain, EXIT)] if EXIT in frames else []
        roots += [(plain, faults)] if faults else []
        roots += [(marked, EMPTIER)] if EMPTIER in frames else []
        roots += [(reclaim_walk, RECLAIM)] if reclaim_walk else []
        # What was folded calls nothing in those walks: read where it was walked, if a line reaches it.
        reached = set().union(*(walk.reached(start) for walk, start in roots)) if roots else set()
        roots += [(standing_walk, name) for name in stood if name in reached]
        parts = sorted({part for walk, start in roots for part in walk.recursions(start)})
        judge_recursions(arch, frames, parts, user, lines, problems, calls=seen_calls)
    except CycleTooLarge as refused:
        problems.append(f"{arch}: {refused}")
    return lines, problems


def stack_bytes(arch, source=None):
    """`vmap::STACK_PAGES` for this architecture: its module's constant."""
    source = source or Path(f"src/kernel/core/arch/{arch}/mod.rs").read_text(encoding="utf-8")
    return int(re.search(r"const KERNEL_STACK_PAGES: u64 = (\d+);", source).group(1)) * PAGE


def old_deepest(start, frames, calls, memo, stack=()):
    """The walk before F-107, kept for the self-test alone: a memo under a cycle cut, read in the order
    the callees come, so a cycle reads two ways."""
    if start in stack:
        return 0
    if start in memo:
        return memo[start]
    below = [old_deepest(callee, frames, calls, memo, stack + (start,)) for callee in calls.get(start, ())]
    memo[start] = frames.get(start, 0) + max(below, default=0)
    return memo[start]


def self_test():
    text = (
        "0000 <a>:\n  sub sp, sp, #0x10\n  bl 0x20 <b>\n"
        "0020 <b>:\n  stp x29, x30, [sp, #-32]!\n  bl 0x20 <b>\n  bl 0x40 <panic_x>\n"
        "0040 <panic_x>:\n  sub sp, sp, #0x1000\n"
        "0060 <c>:\n  subq $0x18, %rsp\n  pushq %rbx\n  callq 0x70 <d>\n"
        "0070 <d>:\n  push {r4, r5, lr}\n  vpush {d8, d9}\n  bl 0x80 <e> @ imm = #0x8\n"
        "0080 <e>:\n  sub sp, sp, #8\n"
    )
    frames, calls, _, _ = read_frames(text)
    assert frames == {"a": 16, "b": 32, "panic_x": 4096, "c": 32, "d": 28, "e": 8}, frames
    assert calls["d"] == ["e"], "ARMv7-A's call, its immediate after the name, is followed"
    loops = (
        "0000 <x>:\n  movq %rsp, %r11\n  subq $0x8000, %r11\n  subq $0x1000, %rsp\n  movq $0x0, (%rsp)\n"
        "  cmpq %r11, %rsp\n  jne 0x0 <x>\n"
        "0040 <y>:\n  sub x9, sp, #0x8, lsl #12\n  sub sp, sp, #0x1, lsl #12\n  cmp sp, x9\n  str xzr, [sp]\n"
        "  b.ne 0x40 <y>\n"
    )
    sized, _, _, _ = read_frames(loops)
    assert sized["x"] == 0x8000 and sized["y"] == 0x8000, sized
    leave = LEAVE_OUT.search
    assert Walk(frames, calls, leave).depth("a") == 48, "recursion and panics are left out"
    assert Walk(frames, calls, leave).depth("c") == 68
    assert Walk(frames, calls, leave, 8).depth("c") == 92, "a call's return address counted"
    # One cycle read in both orders (F-107): r calls p and q, p and q call each other, q calls z. The
    # deepest chain with no function twice is r > p > q > z, 1 + 10 + 100 + 1000. The walk before
    # read 1111 with p first and 1101 with q first: q's figure, memoised under p's cut, came back as
    # p's callee without p. Both orders now read 1111, and the same chain.
    cycle = {"r": 1, "p": 10, "q": 100, "z": 1000}
    one = {"r": ["p", "q"], "p": ["q"], "q": ["p", "z"], "z": []}
    other = {name: list(reversed(callees)) for name, callees in one.items()}
    assert old_deepest("r", cycle, one, {}) != old_deepest("r", cycle, other, {}), "the old walk read two ways"
    for order in (one, other):
        walk = Walk(cycle, order, lambda name: False)
        assert walk.depth("r") == 1111, walk.depth("r")
        assert walk.chain("r") == ("r", "p", "q", "z"), walk.chain("r")
        assert Walk(cycle, order, lambda name: False).depth("q") == 1100
        assert Walk(cycle, order, lambda name: False).depth("p") == 1110
    # A tie goes to the first chain by name, in either order.
    tie = {"s": 1, "m": 5, "n": 5}
    for order in (["m", "n"], ["n", "m"]):
        assert Walk(tie, {"s": order}, lambda name: False).chain("s") == ("s", "m")
    # A part too large to read is refused, not cut by order.
    global CYCLE_CHAINS
    kept, CYCLE_CHAINS = CYCLE_CHAINS, 3
    try:
        Walk(cycle, one, lambda name: False).depth("r")
        raise AssertionError("a part over CYCLE_CHAINS was read")
    except CycleTooLarge:
        pass
    finally:
        CYCLE_CHAINS = kept
    # x86-64's call through a GOT slot, resolved by the slot's relocation.
    got = "0000 <f>:\n  subq $0x8, %rsp\n  callq *0x10(%rip) # 0x100 <x+0x4>\n0040 <g>:\n  pushq %rbx\n"
    _, through, unresolved, _ = read_frames(got, {0x100: 0x40})
    assert through["f"] == ["g"] and unresolved == 0, through
    _, through, unresolved, _ = read_frames(got, {})
    assert through["f"] == [] and unresolved == 1, "an unresolved slot is counted"
    # And through a register loaded from a slot (ledger 8738 B1): a callee-saved register keeps its
    # load across a call, a caller-saved one does not, a write drops it, a function's own address
    # loaded with `leaq` is followed, and a data slot called through is unresolved.
    held = (
        "0000 <f>:\n"
        "1:  \tmovq\t0x10(%rip), %r15 # 0x100 <x>\n"
        "2:  \tmovq\t0x10(%rip), %rax # 0x108 <x>\n"
        "3:  \tcallq\t*%r15\n"
        "4:  \tcallq\t*%r15\n"
        "5:  \tcallq\t*%rax\n"
        "6:  \tmovq\t0x10(%rip), %rbx # 0x108 <x>\n"
        "7:  \tmovl\t$0x1, %ebx\n"
        "8:  \tcallq\t*%rbx\n"
        "9:  \tleaq\t0x10(%rip), %r12 # 0x60 <h>\n"
        "a:  \tjmpq\t*%r12\n"
        "b:  \tmovq\t0x10(%rip), %r13 # 0x110 <x>\n"
        "c:  \tcallq\t*%r13\n"
        "d:  \tcallq\t*0x8(%rax)\n"
        "0040 <g>:\n\tpushq\t%rbx\n0050 <k>:\n\tpushq\t%rbx\n0060 <h>:\n\tpushq\t%rbx\n"
    )
    _, through, unresolved, unfollowed = read_frames(held, {0x100: 0x40, 0x108: 0x50, 0x110: 0x999})
    assert through["f"] == ["g", "h"], through
    assert unresolved == 1 and unfollowed == 3, (unresolved, unfollowed)
    _, _, _, arm = read_frames("0000 <f>:\n\tblr\tx8\n0040 <g>:\n\tblx\tr3\n\tbx\tlr\n")
    assert arm == 2, "AArch64's blr and ARMv7-A's blx to a register are counted, a return not"
    rela = bytearray(0x40 + 64 * 2 + 24)
    rela[:6] = b"\x7fELF\x02\x01"
    struct.pack_into("<Q", rela, 0x28, 0x40)
    struct.pack_into("<HH", rela, 0x3A, 64, 2)
    struct.pack_into("<IIQQQQIIQQ", rela, 0x40 + 64, 0, 4, 0, 0, 0xC0, 24, 0, 0, 8, 24)
    struct.pack_into("<QQq", rela, 0xC0, 0x100, 8, -0x80000000)
    assert got_targets(bytes(rela)) == {0x100: 0xFFFFFFFF80000000}, got_targets(bytes(rela))
    # An exclusion under the interrupt is a name, not a part of one: `purge` is cut, `purge_held` not.
    assert "ferrix_kernel_core::mm::large::purge_held" not in INTERRUPT_CANNOT
    assert all(kind in ("callers", "inside") for kind, _, _ in INTERRUPT_CANNOT.values())
    # A guard in every caller cuts the function whole; a guard inside keeps the function's frame and
    # its guard's call, and cuts its other callees (ledger 8738 C2).
    guarded = {"t": 1, "kill": 10, "purge": 20, "may_block": 2, "flush": 500, "victim": 300}
    edges = {"t": ["kill", "purge"], "kill": ["victim"], "purge": ["flush", "may_block"]}
    whole = Walk(guarded, edges, lambda name: name == "kill", 0, {"purge": "may_block"})
    assert whole.depth("t") == 23 and whole.chain("t") == ("t", "purge", "may_block"), whole.chain("t")
    assert Walk(guarded, edges, lambda name: False).depth("t") == 521
    # An image the walk cannot read fails the row, whatever its figures (ledger 8738 B2).
    assert not_judged("aarch64", {"f": ["__AArch64AbsLongThunk_g"]}, 0)
    assert not_judged("x86_64", {"f": []}, 1)
    assert not_judged("x86_64", {"f": []}, 0) is None
    _, refused = judge({"f": 8}, {"f": ["__ARMv7ABSLongThunk_g"]}, "armv7a", 16384)
    assert any("not judged" in problem for problem in refused), refused
    # A reclaim's hidden calls (F-167's review): named, each is followed, a check's function is not taken
    # for the kernel's, and a pattern nothing matches is a problem but in a user kernel. The reclaim is then
    # one function of its own whole depth, the allocator below it counted again; what its mark refuses is not
    # below it.
    top, alloc_name, source = "top", "alloc", "<fs::Disk as k::Source>::give"
    sizes = {top: 8, alloc_name: 16, RECLAIM: 100, "give": 4, source: 200, "<x_check::S as k::Source>::give": 900}
    edges = {top: [alloc_name], alloc_name: [RECLAIM], RECLAIM: ["give"], source: [alloc_name]}
    named = ((r"^give$", r" as k::Source>::give$", "a dyn"),)
    found = []
    linked, added = hidden_calls(sizes, edges, False, found, named)
    assert linked["give"] == [source] and added == 1 and not found and "give" not in edges, linked
    whole_sizes, whole_edges, alone = fold_reclaim(sizes, linked, 8)
    assert alone.depth(RECLAIM) == 100 + 4 + 200 + 16 + 4 * 8, alone.chain(RECLAIM)
    assert Walk(whole_sizes, whole_edges, lambda name: False, 8).depth(top) == 8 + 16 + 320 + 6 * 8
    assert fold_reclaim({"f": 8}, {}, 0) == ({"f": 8}, {}, None), "an image with no reclaim"
    for pattern in ((r"^gone$", r" as k::Source>::give$", "x"), (r"^give$", r"^gone$", "x")):
        found = []
        hidden_calls(sizes, edges, False, found, (pattern,))
        assert len(found) == 1 and "renamed" in found[0], found
        found = []
        hidden_calls(sizes, edges, True, found, (pattern,))
        assert not found, "a user kernel is excepted"
    # What runs where the heap refuses (F-168): folded whole without the reclaim, the kill or what `purge`
    # does past its guard, and a library's insert each through the section of its own, so one's insert is
    # not under another's. A name that is not there folds nothing.
    kept, purge = "ferrix_kernel_core::fallible::insert::<u8, u8>", "ferrix_kernel_core::mm::large::purge"
    small, large = (f"ferrix_fallible::in_section::<{which}, x>" for which in ("small", "large"))
    may, killer = "ferrix_kernel_core::sched::may_block", "ferrix_kernel_core::object::oom::for_kernel_heap"
    sizes = {kept: 8, alloc_name: 16, RECLAIM: 1000, killer: 2000, purge: 4, may: 2, "flush": 500, "other": 1}
    sizes |= {small: 10, small + IN_SECTION_RUNS: 20, large: 10, large + IN_SECTION_RUNS: 300, LIBRARY_SECTION: 40}
    edges = {
        "other": [kept, small, alloc_name],
        kept: [alloc_name],
        small: [small + IN_SECTION_RUNS],
        small + IN_SECTION_RUNS: [alloc_name],
        alloc_name: [RECLAIM, killer, purge],
        purge: [may, "flush"],
    }
    whole_sizes, whole_edges, alone, stood = fold_as_it_stands(sizes, edges, 0)
    assert stood == sorted((kept, small, large)), stood
    assert whole_sizes[kept] == 8 + 16 + 4 + 2 and whole_edges[kept] == [], whole_sizes[kept]
    assert whole_sizes[small] == 10 + 40 + 20 + 16 + 4 + 2, alone.chain(small)
    assert whole_sizes[large] == 10 + 40 + 300, alone.chain(large)
    assert whole_sizes[alloc_name] == 16 and whole_edges[alloc_name] == edges[alloc_name], "elsewhere it may"
    assert Walk(whole_sizes, whole_edges, lambda name: False).depth("other") == 1 + 16 + 2000
    # What stands on its callers' lock: a caller known to hold it, a check's, and one that is neither.
    locked = ((r"^push$", "the list's lock", r"^wait$"), (r"^own$", "its own lock", None))
    found = []
    unlocked_callers({"wait": ["push"], "x_check::run": ["push"], "any": ["own"]}, found, locked)
    assert not found, found
    unlocked_callers({"wait": ["push"], "newcomer": ["push", "own"]}, found, locked)
    assert len(found) == 1 and "`newcomer`" in found[0], found
    assert fold_as_it_stands({"f": 8}, {}, 0)[::3] == ({"f": 8}, []), "an image with none of them"
    # A caller of the reclaim that an interrupt reaches is one of the guarded ones, or a problem.
    guarded_name = "<ferrix_kernel_core::mm::KernelAllocator as core::alloc::global::GlobalAlloc>::alloc"
    beats = {"tick": 8, guarded_name: 8, "other": 8, RECLAIM: 100}
    ways = {"tick": [guarded_name], guarded_name: [RECLAIM], "other": [RECLAIM]}
    found = []
    reclaims_in_interrupt(Walk(beats, ways, lambda name: name == RECLAIM), ways, {"tick"}, found)
    assert not found, found
    ways["tick"] = [guarded_name, "other"]
    reclaims_in_interrupt(Walk(beats, ways, lambda name: name == RECLAIM), ways, {"tick"}, found)
    assert len(found) == 1 and "`other`" in found[0], found
    # The one that asks nothing: not a problem itself, and an unguarded caller of it is.
    beats[RECLAIM_THROUGH] = 8
    ways[RECLAIM_THROUGH], ways[guarded_name], ways["tick"] = [RECLAIM], [RECLAIM_THROUGH], [guarded_name]
    found = []
    reclaims_in_interrupt(Walk(beats, ways, lambda name: name == RECLAIM), ways, {"tick"}, found)
    assert not found, found
    ways["tick"], ways["other"] = [guarded_name, "other"], [RECLAIM_THROUGH]
    reclaims_in_interrupt(Walk(beats, ways, lambda name: name == RECLAIM), ways, {"tick"}, found)
    assert len(found) == 1 and "`other`" in found[0], found
    # A wait for another task's reclaim asks for the same guard.
    beats[ANOTHER] = 8
    ways["tick"], ways["other"], ways[guarded_name] = [guarded_name, "other"], [ANOTHER], [ANOTHER]
    found = []
    reclaims_in_interrupt(Walk(beats, ways, lambda name: name in (RECLAIM, ANOTHER)), ways, {"tick"}, found)
    assert len(found) == 1 and "`other`" in found[0], found
    # And so through the function that only makes it: its caller is judged, not itself.
    beats[WAIT_THROUGH] = 8
    ways[WAIT_THROUGH], ways["other"], ways[guarded_name] = [ANOTHER], [WAIT_THROUGH], [WAIT_THROUGH]
    found = []
    reclaims_in_interrupt(Walk(beats, ways, lambda name: name in (RECLAIM, ANOTHER)), ways, {"tick"}, found)
    assert len(found) == 1 and "`other`" in found[0], found
    # L.object.374: the kill reaching an unmap, or its hand-off the allocator, is a problem; a way
    # through a switch or a task's last drop in a wake is not followed.
    kill, hand = EMPTIES_NOTHING[0][0], EMPTIES_NOTHING[1][0]
    unmap = "<ferrix_kernel_core::user::space::AddressSpace>::unmap"
    alloc = "__rustc::__rust_alloc"
    switch, last = "ferrix_kernel_core::sched::schedule", "<alloc::sync::Arc<ferrix_kernel_core::sched::task::Task>>::drop_slow"
    weights = {name: 8 for name in (kill, hand, unmap, alloc, switch, last, "ended", "wake")}
    clean = {kill: ["ended"], "ended": [hand], hand: ["wake"], "wake": [switch, last], switch: [alloc], last: [alloc, unmap]}
    found = []
    assert empties_nothing(weights, clean, found) and not found, found
    dirty = dict(clean, ended=[hand, unmap], wake=[switch, last, alloc])
    found = []
    empties_nothing(weights, dirty, found)
    assert len(found) == 2 and any("unmaps a space" in f for f in found) and any("allocates" in f for f in found), found
    # Each instance of a generic start is walked, not its plain name alone.
    found, walked = [], kill + "::<ferrix_kernel_core::object::process::Walk>"
    instance = {walked if name == kill else name: callees for name, callees in dirty.items()}
    empties_nothing(dict(weights, **{walked: 8}) | {kill: 8}, dict(instance, **{kill: []}), found)
    assert len(found) == 2, found
    found = []
    empties_nothing({hand: 8}, {hand: []}, found)
    assert len(found) == 1 and "was renamed" in found[0], found
    # An exit's emptying is an unmap of the whole space (L.user.247, ledger 9611 X6).
    empty = "<ferrix_kernel_core::user::space::AddressSpace>::empty_for_exit"
    found = []
    empties_nothing(dict(weights, **{empty: 8}), dict(clean, ended=[hand, empty]), found)
    assert len(found) == 1 and "empty_for_exit" in found[0], found
    assert empties_nothing({"x": 8}, {}, []) is None, "an image with no OOM kill has no such line"
    # A recursion is recorded as a cyclic part, a function calling its own start (not a branch inside
    # it, nor a jump to its start, a loop) included, and found below a root.
    recursive = (
        "0000 <top>:\n\tcallq\t0x40 <sorter>\n"
        "0040 <sorter>:\n\tsubq\t$0x40, %rsp\n\tcallq\t0x40 <sorter>\n\tjmp\t0x48 <sorter+0x8>\n"
        "0080 <looper>:\n\tsubq\t$0x10, %rsp\n\tjmp\t0x80 <looper>\n"
    )
    rframes, rcalls, _, _ = read_frames(recursive)
    assert "sorter" in rcalls["sorter"] and "looper" not in rcalls["looper"], rcalls
    rwalk = Walk(rframes, rcalls, lambda name: False)
    assert rwalk.depth("top") == 64 and rwalk.recursions("top") == [("sorter",)], rwalk.recursions("top")
    assert Walk(rframes, rcalls, lambda name: False).recursions("looper") == []
    # The list (FM-9): a part listed is said with its bound or owner; one not listed fails; a listed
    # part that loses or gains a function is not its entry; an entry no part is fails, but in a user
    # kernel.
    listed = (
        ("one", (r"^one$",), False, "argued", None),
        ("pair", (r"^p$", r"^q$"), True, None, "BACKLOG"),
    )
    weights = {"one": 8, "p": 16, "q": 24, "r": 4}
    lines, found = [], []
    judge_recursions("x86_64", weights, [("one",), ("p", "q")], False, lines, found, listed)
    assert not found and len(lines) == 2 and "bound: argued" in lines[0] and "none; BACKLOG" in lines[1], lines
    lines, found = [], []
    judge_recursions("x86_64", weights, [("one",), ("p", "q", "r")], False, lines, found, listed)
    assert len(found) == 2 and "not listed" in found[0] and "`pair` is on no judged path" in found[1], found
    lines, found = [], []
    judge_recursions("x86_64", weights, [("one",)], True, lines, found, listed)
    assert not found, "a user kernel lacks the load's recursions"
    lines, found = [], []
    judge_recursions("x86_64", weights, [], False, lines, found, listed)
    assert len(found) == 2, found
    # An anchor entry's bound covers cycles through its anchor alone (ledger 9275 K1): a part whose
    # other functions hold a cycle of their own is not its.
    anchored = (("anchor", (r"^a$",), False, "argued", None),)
    through = {"a": ["b"], "b": ["c"], "c": ["a"]}
    beside = dict(through, b=["c"], c=["a", "b"])
    lines, found = [], []
    judge_recursions("x86_64", {}, [("a", "b", "c")], False, lines, found, anchored, through)
    assert not found, found
    lines, found = [], []
    judge_recursions("x86_64", {}, [("a", "b", "c")], False, lines, found, anchored, beside)
    assert len(found) == 2 and "not listed" in found[0], found
    selfish = dict(through, b=["b", "c"])
    assert not recursion_listed(("a", "b", "c"), anchored[0], selfish), "a self-call beside the anchor"
    tree = next(each for each in RECURSIONS if each[0] == "the scheduler's tree")
    assert recursion_listed(("ferrix_sched::tree::insert::<x>",), tree)
    for operation in ("insert", "remove"):
        for order in ("order", "plain_order"):
            assert recursion_listed((f"ferrix_sched::tree::{operation}::<x, <ferrix_sched::tree::Key>::{order}>",), tree)
        assert not recursion_listed((f"ferrix_sched::tree::{operation}_plain::<x>",), tree)
    # core's recursive sort is listed by no entry: its four entries left with F-112's fix
    # (ledger 9275 K4), so a part of it on a judged line fails the row as not listed.
    assert not any(
        recursion_listed(("core::slice::sort::unstable::quicksort::quicksort::<(u64, bool), x>",), each)
        for each in RECURSIONS
    )
    assert all(len(each) == 5 and (each[3] is None) != (each[4] is None) for each in RECURSIONS), "a bound or an owner"
    problems = []
    assert named_on_path(frames, "nothing", problems) is None and problems
    # A judged path's function is the function itself (ledger 10274, F-124): a closure's instantiation
    # does not stand for it, an optional part inlined is skipped, an instantiation of its own counts.
    held = {
        "<k::object::process::Process>::with_handles::<r, k::syscall::native::region::process_create_shared::{closure#3}>": 64,
        "k::syscall::native::region::answer": 4096,
        "k::exec::make_native_in::<k::A>": 32,
    }
    found = []
    assert named_on_path(held, "syscall::native::region::process_create_shared", found) is None
    assert found and "only a closure" in found[0], found
    found = []
    assert named_on_path(held, "syscall::native::region::process_create_shared?", found) is None and not found
    assert named_on_path(held, "syscall::native::region::answer", found) == "k::syscall::native::region::answer"
    assert named_on_path(held, "exec::make_native_in", found) == "k::exec::make_native_in::<k::A>" and not found
    # L1: after its own generic arguments, nothing but the hash.
    assert itself("k::f::<k::A<u8>>", "k::f") and itself("k::f::<k::A>::h0123456789abcdef", "k::f")
    assert not itself("k::f::<k::A>::{closure#0}", "k::f") and not itself("k::f::<k::A>::inner", "k::f")
    assert not itself("k::f::<k::A", "k::f")
    # The way out and the emptier fail closed in an image with the syscall layer (ledger 9096 H1).
    load = {"ferrix_kernel_load::x": 8, EXIT: 8, EMPTIER: 8}
    problems = []
    rows_named(load, False, problems)
    assert not problems, problems
    for gone in (EXIT, EMPTIER):
        problems = []
        rows_named({name: 8 for name in load if name != gone}, False, problems)
        assert len(problems) == 1 and gone in problems[0] and "renamed" in problems[0], problems
    problems = []
    rows_named({"x": 8}, True, problems)
    assert not problems, "a user kernel is excepted"
    _, refused = judge({"ferrix_kernel_load::x": 8}, {}, "x86_64", 20480)
    assert any(EXIT in problem for problem in refused) and any(EMPTIER in problem for problem in refused), refused
    assert stack_bytes("aarch64", "pub(crate) const KERNEL_STACK_PAGES: u64 = 6;") == 6 * PAGE, "read"


def main():
    self_test()
    if "--self-test" in sys.argv:
        print("check-stack-depth: self-test passed")
        return 0
    elf, arch = sys.argv[1], sys.argv[2]
    text = subprocess.run(
        [objdump(), "-d", "-C", "--no-show-raw-insn", elf], capture_output=True, text=True, check=True
    ).stdout
    slots = got_targets(Path(elf).read_bytes()) if arch == "x86_64" else None
    frames, calls, unresolved, unfollowed = read_frames(text, slots)
    lines, problems = judge(frames, calls, arch, stack_bytes(arch), unresolved, "--chains" in sys.argv, unfollowed)
    print("\n".join(lines))
    for problem in problems:
        print(f"check-stack-depth: {problem}")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
