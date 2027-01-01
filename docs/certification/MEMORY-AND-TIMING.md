# Memory and timing

The two determinism arguments the safety standards ask for, against the item in
[ITEM.md](ITEM.md): what the item allocates and what happens when it cannot,
and what it promises about time.

Both analyses began by concluding that the property is **not** achieved. That
was the point of writing them: findings F-23 and F-24 were vague statements
that something was missing, and this replaced them with measured statements of
exactly what was missing and what it would cost. Since 2026-09-26 the first
half holds for the item: allocation failure is reported rather than fatal, and
a gate keeps it so (§1). What is still not claimed is a bound on memory, and
the second half, time, is unchanged.

---

## 1. Dynamic memory — F-23

### 1.1 What the item allocates

The item carries four allocators, and in front of the heap one cache per
processor (§1.8):

| Allocator | Role |
|---|---|
| Buddy (`src/lib/kernel/frame`) | physical frames |
| Kernel heap (`src/lib/kernel/heap`) | `GlobalAlloc` behind `Box`, `Vec`, `Arc`, the maps |
| Per-processor heap caches (`mm::CACHES`, `ferrix_heap::CpuCache`) | free heap objects of each size class kept by each processor, in front of the heap's lock; `MAX_CPUS` `IrqSpinLock`s of static storage, about 300 KiB |
| `vmap` arena | kernel virtual address space for device windows and stacks |
| Demand paging / CoW (`user/vmo.rs`) | a program's pages, on first touch |

The frame allocator, the arena and demand paging always reported failure, as
`Option` or an error. The heap did too, and `GlobalAlloc` turned that into a
null pointer that every ordinary container sent to the allocation error
handler. So the question is the heap's callers. On 2026-09-25 they were
**225 sites across 40 files**, measured by hand, and every one was fatal.

They are now counted by `tools/common/check/check-fallible-alloc.py`, the "fallible
allocation" step of `cargo xtask check`. It finds every call to an allocating
standard-library API in the item's product code: the constructors, `vec!` and
`format!`, and every method that can grow a collection; a `Type::default()`
of a type whose `Default` allocates, wherever in the kernel that `Default` is
written; and a derived `Clone` over an owned heap field. It also reads three
load files as it reads the item, the ones the item's own `process_create` and
`process_start` run (§1.3). It fails on a site that is not argued. On
2026-09-26 it reads:

| | Sites |
|---|---:|
| Unmarked in the item: an infallible allocation | **0** |
| Unmarked in the load files the item runs (`syscall/process.rs`) | 14, recorded as debt |
| `NOALLOC:` — cannot allocate: room reserved just before, or a type that only looks like a collection | 36 |
| `FALLIBLE:` — a first-party method named like a standard one, that reports failure | 13 |
| `FATAL-ALLOC:` — bring-up, fatal by design (§1.3) | 73 |

Everything else in the item allocates through `src/kernel/core/fallible.rs`, and
the gate does not flag it. Its ratchet baseline,
`tools/common/data/fallible-alloc-baseline.json`, records `process.rs`'s 14 and nothing
else: a count may fall and not rise, and a new unmarked site fails the build.

**Pid 1's inputs allocate nothing (2026-10-04).** The program init starts,
its `sh -c` script and the list of commands come from the boot initramfs
under `.ferrix/init/` (`init::set_inputs`, ITEM.md §2). They are not copied:
each is a `&'static` slice of the archive `fs::init` keeps for the whole boot
(`fs::ARCHIVE`), and `init.rs` keeps three such slices in a `Once`. Judging the
entries is a three-slot array on the stack and a pass over an iterator, so
an archive with any number of entries under `.ferrix/` costs time in
proportion to them and no memory; each refusal is one console line.

**`msync(MS_SYNC)` (2026-11-05, F-106).** Over k regions it is k lookups, each a walk of up to the space's region count under its lock, and no lock is held across an fsync.

**A kernel stack's address space and the emergency stacks (2026-11-05, F-100, F-103).** AArch64's kernel stack is 24 KiB since F-101, 8 KiB a task more than it was, two frames mapped and zeroed at each task's start; the price is argued, not measured, as `bench-rows` does not link for AArch64 here (BACKLOG). Each processor holds one emergency stack, `STACK_PAGES` long, six pages on AArch64 and five on ARMv7-A (four until F-107), on x86-64's pattern of `IST`, from bring-up for good, on both Arm architectures. On ARMv7-A a kernel stack takes three pages of the 512 MiB `vmap` arena below it rather than one, 8 KiB of address space a task and no memory: the arena's room for tasks falls from 512 MiB / 24 KiB to 512 MiB / 32 KiB, about 21,800 to about 16,400, before anything else it holds, and since F-107's fifth page to 512 MiB / 36 KiB, about 14,560.

**Five pages on x86-64 and ARMv7-A (2026-11-12, F-107; ledger 8953).** `check-stack-depth` wants 4,096 bytes left on every line it walks, on all three architectures since F-110. With the frames on its deepest chains trimmed (a fork's tail, its child's thread and the captured user state off the fork's frame, the user state on the heap from its capture to its task, a process's core made before the `Process` is, a network namespace built out of `create`'s frame, a TCP segment's payload on the heap, x86-64's 64-bit signal frame apart from the i386 one), and with the way out of a system call (a signal's frame, a thread's end) among the rows, four pages still left x86-64 short on three lines and ARMv7-A 56 bytes short on a fork, so both have five, AArch64 keeps six: the customer's choice, relayed by the product owner on 2026-11-12 (trim first, then pages only as far as the trimmed figures need, AArch64 at six, a per-processor interrupt stack later). What it costs: 4 KiB more of mapped and zeroed frames for every task on x86-64 and ARMv7-A; on x86-64 16 KiB more of `.bss` for the boot processor's four `IST` stacks (`gdt::IST_STACK_SIZE`, 20 KiB, asserted equal to a `vmap` stack), and a secondary processor's from the `vmap` arena as before; the Arm emergency stacks follow `STACK_PAGES`. `check-frames`' ARMv7-A guard (`STACK_LOWER_GUARD_PAGES`, three pages) is unchanged: it is what lies below a stack, not its length.

**Six pages on x86-64 (2026-12-30).** The walk had ended at a reclaim's first `dyn` call, so no line held what lies below it, and an allocation the heap refuses asks for a reclaim wherever it stands. With those calls named by hand (`check-stack-depth`'s `HIDDEN_CALLS`) a reclaim read 7,048 bytes on x86-64, and three lines there, two on AArch64 and one on ARMv7-A kept less than 4,096: 19,376 of 20,480 at most, so no line passed its stack. A fault on a file's page goes through another, `Filler::fill`, and that is followed since the same day (below). `Vmo::retire_runs` was trimmed first (`forget_together` and `forget_one_at_a_time` out of its frame, 1,384 to 520 bytes), which answers both Arm architectures; x86-64 was still 2,304 short and has six pages, as AArch64 has. What it costs: 4 KiB more of mapped and zeroed frames for every task on x86-64, 16 KiB more of `.bss` for the boot processor's `IST` stacks, and 20 KiB more of the `vmap` arena for each other processor, its own stack and its four. The per-processor interrupt stack stays the later improvement it was.

**A fault on a file's page (2026-12-30, F-168).** It reads the disk on the stack of whoever touched the page: a program's own fault, or a system call's or a signal frame's copy that met one. `check-stack-depth` follows it to the disk's request now, and every line that copies to or from a program holds one. What it must not do there is kept off it: a page-in deletes no file and reads no aborted volume again (L.btrfs.154, L.btrfs.155), and below the volume's own code nothing asks the heap where a reclaim could begin. The deepest lines, of the stack less the timer's interrupt they all end in: x86-64 19,240 of 24,576 (a signal's frame), AArch64 20,400 of 24,576 (a clone's copy), ARMv7-A 16,016 of 20,480 (a thread's end). A reload that ran out of memory is tried again by the disks' committer every quarter of a second while one is owed; it sleeps to its next commit otherwise, as before. Until one works a page-in answers `ENOMEM`, and the fault's own answer to that is a reclaim and then, at most four times a second, the end of the process that holds most, whatever frames are free. That is as long as before in the usual case, the pause of a quarter of a second, and longer in two: while the committer is in the commit of one volume, which it is not asked in the middle of (it looks between `/`, `/data` and `/home`), and where it could not be started for want of memory, when only another use of the volume reads it again and a program that does nothing but fault on it fails its fault after 1,024 answers, about a second. The read-only mount's node cache copies the node it keeps under its spin lock, with preemption off: one allocation and copy of a node, at most 64 KiB (16 KiB as `mkfs.btrfs` makes them), and, where the heap refuses, one drain of every processor's heap cache, after which it keeps nothing.

**A process's last reference is not let go inside the OOM kill's look (2027-01-01, ledger 12902 S2, 12905, 12914).** The look takes a reference to each living process in turn, on the stack of whoever asked for memory. What goes with a process's last one -- its files, namespaces and job -- runs, from `Process`'s drop on, into a cycle of 255 functions (260 on AArch64), which `check-stack-depth` bounds nowhere. Where the look finds itself left with the last one it hands it to the emptier, a task of its own (`oom::let_go_of`, L.object.374). Three cases stay on the asker's stack: a reference another processor lets go of between the look's count and its drop; a second last one before the emptier has taken the first; and the job the look began with, whose own drop unwinds its parents in a loop. `oom::throttle`'s walk, which looks for a job's `memory.events` after a fault was served, is not this look: it lets go where it stands, as before. For those a measurement stands, a run and no bound: on debug builds a process never started, with 603 pages in two mappings and no file, socket or pipe, took 1,736 bytes on x86-64 and 1,600 on AArch64, one that had released what it held 912 on both, where `kill_in` is judged to reach 4,144 and 3,872.

**A native call's process make on the kernel stack (2026-11-04, F-101, ledger 6623).** PROCESS_MAKE stands at 10,016 bytes on AArch64's dev profile when it enters `Process::with_context`, by frame sizes measured from the binary, on a 16 KiB stack; its callees add 1,392 and a timer's interrupt from entry 3,680, with no last reference dropped in it, 15,088 together, indirect calls not followed. Measured, not a check; the check is owed in BACKLOG.

**devmgr's DEVICES buffer is on the kernel stack (2026-10-17, F-82).**
`discovery/devmgr.rs::write_devices` encodes each DEVICES message into one
array on the calling task's kernel stack before copying it to the heap
`Vec` the channel takes. It runs at bring-up (`start`) and, under
`ferrix.devmgr=init`, from `devmgr_start`'s system call (`start_in`). Its
size is `DEVICES_HEADER_BYTES + MAX_DRIVERS x NAME_BYTES`, 24 + 32 x 32 =
1,048 bytes at `MAX_DRIVERS` 32 (536 at 16), on a 20 KiB kernel stack
or more (`vmap::STACK_PAGES`: 5 on ARMv7-A, 6 on AArch64 and x86-64). It is not nested or recursive, and
`write_devices` holds no lock of its own while it is live. All three
constants are `ferrix-devmgr-proto`'s, a crate the item does not classify
(F-76's class), so a review of `MAX_DRIVERS` or `NAME_BYTES` is a review of
this frame. A const assertion in `devmgr.rs` holds the buffer at 1,048
bytes, so that growing it is a diff to the core file as well.

**The kernel log's size, `log_buf_len=` (2026-10-23, ledger 3366).** The
log starts as two static arrays, 128 KiB of bytes and 4,096 line slots of
16 bytes (`console::log::LOG`, `LOG_LINES`). With `log_buf_len=` asking for
more, `console::log::size_from` takes at most 4 MiB of bytes and 2 MiB of
line slots from the heap, fallibly, once at boot (`main.rs::size_log`,
before the second processor, interrupts masked), and never frees them:
they are the log for the rest of the boot. A size that is no size, or no
memory for it, is one console line, and the 128 KiB log is kept.

**The kernel's heap with no clean cache left (2026-11-08, L.mm.138; ledger 8015).** A
heap allocation that may block, refused after the drain and after
L.mm.136's reclaims, with fewer frames free than the watermark, asks the
machine-wide OOM kill (`object::oom::for_kernel_heap`) and tries again
while it answers retry and the free count stays under the watermark, at
most `KERNEL_HEAP_ANSWERS` (1024) answers. Each answer is one survey of the
live processes (a `Vec` of them, fallible: no list, refused) and, while a
victim ends or within the 250 ms grace after a kill, a 1 ms sleep: about a
second at most beyond L.mm.136's bound. At most one kill per 250 ms
grace, and no second kill for the heap while the space of the last
process killed for it is held and the kill still waits for it
(`KERNEL_VICTIM`, a `Weak` and a done flag behind a leaf spin lock taken
for one load or one store, never across a call, never with `EMPTYING`'s):
the hold ends when the emptier has emptied the space, when its emptying is
given up (below), or when its last strong reference goes. A victim that
never closes everything is never handed, so for it the hold is as
unbounded as before: a victim stuck on a sleep lock keeps every later kill
for the heap from being made. That fails closed -- the refusal stands as
before L.mm.138 -- and is the half of the BACKLOG row left open (ledger
8043 MK.2, narrowed by 8784 C4).

**The OOM kill's emptier (2026-11-12, F-107's B, L.object.103 and
L.object.374-376; ledger 8784, 8814; `docs/OOM-REAPER.md`).** No OOM kill
empties a space where it was asked: the look hands an ended victim's space
to `oom-emptier`, a task of its own, inside a reclaim for its life and
served from its processor's reserve (L.mm.139). The hand-off is a `Weak`
put in one slot (`EMPTYING`, a leaf spin lock, never taken in interrupt
context, nothing taken under it), a store of the progress clock, a flag
and a wake, allocating nothing; the asker then sleeps 1 ms and looks again.
*Its wait is an upper bound, unchanged:* at most `KERNEL_HEAP_ANSWERS` (1024)
answers for the heap's allocation and `MOST_ANSWERS` (1024) for a fault,
each a look and a 1 ms sleep, about a second; then the refusal stands. *The
way on:* a hand-off with no chunk emptied for `EMPTY_PATIENCE_NANOS`
(500 ms), counted from the hand-off or the last chunk, is given up: marked
on the space, said once, passed over by every later look, holding back no
kill. An emptier kept off the processors by load for the whole patience
makes no progress and is given up the same way: bounded, at the cost of a
second kill. An emptying whose chunks keep coming is never given up.
*Holds:* a chunk is the highest region's top 128 pages (512 KiB), so the
space's spin lock is held for at most 128 leaves' take-down at a time,
where the old whole-range unmap held it for the whole space; a 6 GB victim
is about 12,000 chunks, each with its own (usually empty) shootdown. *What
a chunk allocates:* one `Unmapping`, a one-entry `Vec<Freeing>`, the
touched ids, `give_back`'s list, and `Vmo::take_range`'s list of the
chunk's frames, at most 2,048 bytes, the heap's largest class: each within
a class the reserve holds. A chunk whose allocations the reserve too
refuses keeps its pages with their objects (`RANGES_KEPT`) until the
space's drop, as any unmap does. *One slot for the machine:* a job's fault
may wait behind another scope's emptying, within the bounds above. *A displaced space:* a stalled space given up while
another takes the slot is marked at its own next look or the emptier's next
wake; until then no second space takes the slot and the look waits, within
the same bound (argued, not run).
*The injection guard has no control* (ledger 8043 MK.3): under L.mm.98's
check three guards answer in series -- `injection_refused`, then the floor
test (the free count is far above the watermark there), then
`for_kernel_heap`'s own `injecting_here` -- so removing any one alone
cannot make the check fire. *Allocations on the kill path:*
`process::live`'s list (fallible); `kill_victim`'s console line and audit
record (the static log and audit ring); `Host::kill` and the end of the
process, the same calls the fault path's machine-wide kill makes, held to
the fallible-allocation gate where they are item code. *Locks:* it runs only
where `may_block` holds, so no spin lock is held; the allocating task may
hold sleep locks (a btrfs volume's), and the kill path takes none (TABLE
and the space's inner lock are spin locks; `resident_pages` takes no
`layout`). Two exposures it shares with the fault path: `Process::end`
releases a victim with no live thread inline, closing its handles in the
killer; and dropping the list may drop a reaped process's last reference.
A victim blocked on a sleep lock the allocating task holds cannot end: the
answers run out, about a second in which that lock's other users wait, and
the refusal stands as before. *Recursion:* the kill runs marked inside a
reclaim, so an allocation it makes is answered as it stands, never by a
reclaim, a refill or a kill; an infallible one there would be FX-0008, and
none is on the path. Not for the failure injection's refusal (L.mm.98
unchanged). The order of a refusal is now drain, reclaim, kill, reserve.
Victim choice is the fault path's (§1.6), unchanged; a refusal with frames
free above the watermark kills nobody.

### 1.2 How failure is reported

The obvious fix is unavailable. `#[alloc_error_handler]` is an unstable
library feature (rust-lang #51540), and so are `Box::try_new`, `Arc::try_new`
and `BTreeMap::try_insert`, verified against the pinned 1.97.1 and again
against 1.99.1 (2026-11-06). `src/kernel/` and
`src/boot/common/uefi/` use no unstable features by policy, and `TOOLS.md` leans on that.
Only `Vec::try_reserve` is stable. So fallible construction is built from
stable parts, in two kinds:

* **What can be made fallible directly.** `src/lib/kernel/fallible` (`ferrix-fallible`)
  gives `Box`, `Vec`, `VecDeque` and `String` fallible constructors.
  `try_box` allocates `Layout::new::<T>()` through the global allocator and
  makes the box with `Box::from_raw`: `Box`'s documentation makes that
  conversion part of its contract. `try_boxed_slice` and `try_boxed_str`
  allocate exactly once. The collection helpers reserve with `try_reserve`
  before they grow. Room already there is not an allocation, so it is never
  failed, even under injection. The crate is host-tested against a recording
  and refusing global allocator, and run under Miri in CI.
* **What cannot.** `Arc::new`, `Arc::new_cyclic` and a map insert allocate
  inside `alloc`, with layouts it does not publish. They run in a *reserved
  section* (`src/kernel/core/mm/reserve.rs`). Entering the section masks this
  processor's interrupts, then fills its reserve to 16 objects of every heap
  size class, plus one block for an `Arc` too large for a class. It fails
  with `AllocError` if the heap cannot supply them even after the
  processors' heap caches are drained into it (§1.8), and that failure is
  the one the caller reports; that drain runs with this processor's
  interrupts masked across every cache (§1.8). Inside the section, an
  allocation the heap refuses -- after a drain of its own -- is served from
  the reserve. Outside a section (which masks interrupts, so never
  reclaims), the order of a refusal is drain, then reclaim where the
  allocation may block (L.mm.136), then the reserve. So the operation either never starts, or it
  runs to the end on memory set aside for it. The depth argument: an `Arc` is
  one allocation of `arc_layout::<T>()`, and a B-tree insert is at most height
  + 2 nodes of at most `btree_node_bound`. The host tests measure both against
  the pinned standard library, and `fallible.rs` checks each map's node size
  against the largest class at compile time. A tree of height 14 has more
  than 10^11 entries. Soundness does not rest on the bound: a reserve block is
  handed out only for a request of its own class, so a wrong bound would let
  the allocation fail as it did before (a stop, FX-0008), and would corrupt
  nothing.

Each caller turns `AllocError` into the answer its interface has:
`NO_MEMORY` from a native call, `ENOMEM` from a Linux one (`mmap`, `mremap`,
`fork`, a page fault that must copy), `EAGAIN` from `madvise`, and a refused
step at bring-up. Where a change has several steps, each takes its room
before the first changes anything, or undoes what went before. Mapping an
object inserts into the table, attaches, and places the region, and takes all
three back when the last one fails. `fork` copies every table fallibly before
it marks the parent's pages copy-on-write. A child it then cannot finish is
let go, and the parent keeps the marks, which only make it copy what it
writes. `mremap` reserves room in the map for both removals and the region's
return before it takes anything out.

Three paths were rebuilt so that they need no memory at all:

* **The scheduler.** It used to allocate a tree node on every enqueue, and so
  allocated with the run queue locked and from interrupt context. Every task
  now lends the run queue and the sleepers' timeline a node of its own, made
  when the task is made. `src/lib/kernel/sched/tests/no_allocation.rs` counts the
  allocations of a queue and a timeline at work under a counting global
  allocator, and requires none.
* **An unmap's look at the objects it may have let go.** It sorts the k ids
  its removed regions named before it takes the space's lock, then holds the
  lock for one pass of the n regions with a binary search per region, n log k.
  The sort is a heapsort (`ferrix_fallible::sort_flat_by_key`, L.user.245):
  k log k comparisons, no allocation and no recursion, so its stack is the
  same at any k; core's recursive sort ran an exit of tens of thousands of
  regions into the kernel stack's guard (F-112). An exit's whole-space unmap
  of 60,000 regions took 3.1 to 4.0 s to `waitpid`'s return on the branch
  and 3.4 to 3.5 s on develop (release, KVM, `test-exit-regions`, three
  runs each), the teardown's own cost, which is not this look's. It
  replaces no bound, and with no memory for the list the unmap walks the
  tables as before, n log n. The room for counting the removed regions out
  (`room_to_count_out`, under the lock) sorts one entry per region the same
  way, and so does `Named::of` when an object has left.
* **An exit's emptying** (`AddressSpace::empty_for_exit`, L.user.247,
  `docs/EXIT-TEARDOWN.md` 4.2). A process's end no longer reaches the
  unmap above, nor its sort. It takes the space's layout lock (a sleeping
  lock, before any spin lock), then holds the space's spin lock for the
  whole space in one hold, as the whole-range unmap at the exit held it
  before: the map's vector moved out; each region's translations taken down
  into the shootdown's page list, which past its batch becomes a whole flush;
  the tables no region emptied unlinked into the same list, the prune walking
  every present table below the space's top (the user half's end, or
  `SHARED_BASE` for a bound space) in the same hold; every object's
  and shadow's views forgotten, each object's lock taken under the space's
  in the documented order (the space's, then the object's, as `forget_views`
  always takes them); the counts stored 0; the four object tables moved out;
  the shootdown counted pending. Nothing in the hold allocates, so no refusal
  can stop or postpone it (F-114). The hold grows with the regions, the
  leaves mapped and the objects, with no sort, no list and no count-out; it
  is not stepped, and D3 (ET.6) steps it. After the shootdown, with no lock
  held, each object is detached, which compacts its mapper list (a fallible
  allocation that survives a refusal), and dropped: an object only this space
  maps releases its frames there, and one another space maps keeps them.
  An OOM kill whose victim has no thread live does not run that release on
  its own stack (L.object.377): the victim is put in `OWED_RELEASE`, a leaf
  lock never taken with `EMPTYING`'s and with nothing dropped under it, and
  the emptier runs the release, which may sleep on the victim's layout lock
  while the asker holds it, bounded by the asker's own retries
  (`MOST_ANSWERS`, `KERNEL_HEAP_ANSWERS`); while a release is owed every kill
  answers retry. Before the emptier has named itself at boot, a kill's
  release runs at once, as before.
* **Taking pages out of an object** (munmap, madvise, truncation, mremap,
  copy-on-write). The frames go into a list whose room is had before the
  first frame leaves the object, so a frame is never out of one list and not
  in the other. A decommit that cannot be refused, and so cannot fail, falls
  back to 32 pages at a time on the stack. With no memory to list the spaces
  that map the object, it asks them one at a time, in the order of a key that
  does not move, each with a shootdown of its own.
* **Closing an object.** A drop that would recurse is queued. When the queue
  cannot grow, the object is dropped in place, at most four deep, and only
  past that is it given up and counted.

Where a path cannot report failure and cannot avoid allocating, it keeps what
it held rather than allocate: an unmap that cannot note a range leaves its
pages with an object that no region shows them through. Each such path is
counted, and every counter stays zero while memory lasts: `RANGES_KEPT`,
`SPANS_KEPT`, `LOST_TO_UNMAPS`, `ZOMBIES_LOST`, `MISSING_SLOTS`, `ABANDONED`
and `UNRECORDED`.

**The negative control.** Every boot runs `object/alloc_check.rs` at stage 9
(FX-0902). With the heap made to refuse every allocation inside a section, an
`Arc`, a large `Arc` and 200 map inserts must complete on the reserve alone.
With the reserve refused its filling, they must fail before they start. Then
one process drives rounds of native calls that allocate, while every *n*th
allocation of its task fails, for six prime periods. Every call must succeed
or answer `NO_MEMORY`, and no port may lose a promised packet. A clean round
must then succeed, and no frame may have leaked. Last, a decommit of 80 pages
of a mapped object must give every page back with every allocation failing,
through both fallbacks above, and leave no translation. It reads the same on
all three architectures: *"486 native calls with 162 allocations failed under
them: 150 answered NO_MEMORY, the rest succeeded, nothing leaked; 35
allocations served from a reserve; 80 pages decommitted with none"*.

### 1.3 What stays fatal

**Bring-up**, by design. 73 sites run before the first program or while a
processor comes up, where there is nothing to return an error to. Each is
marked `FATAL-ALLOC:` and listed by the gate's `--report`:

| File | Sites | What |
|---|---:|---|
| `device.rs` | 17 | the device registry, from the firmware's tables |
| `devmgr.rs` | 12 | the device manager's start: driver list and arguments |
| `sched/mod.rs` | 11 | per-processor run queues and idle tasks |
| `iommu.rs` | 10 | translation units and their domains |
| `pci.rs` | 9 | bus enumeration |
| `smp.rs`, `arch/*/smp.rs` | 12 | per-processor data and secondary start-up |
| `init.rs`, `vmap.rs` | 2 | the first program's arguments; the arena |

A failure there stops the machine, and the panic handler names it. It knows
std's *"memory allocation of N bytes failed"* message, when the heap has
refused, and reports **FX-0007** before the boot completes.

**The load.** The uncertified load's allocations are still infallible, and it
shares the heap. One that fails after boot stops the machine with **FX-0008**.
That is an application condition, AoU-5, not a property of the item.

*`/proc/<pid>/maps` no longer stops it* (F-97, closed 2026-10-27). Its text
was rendered at open into one `Vec<u8>` grown infallibly, and a single
request past the heap's largest block (4 MiB, order 10) fails however much
memory is free: an unprivileged program with enough regions, or long
enough mapped paths, stopped the machine by reading its own maps, and no job
limit helped, since the snapshot was charged only after the render. Now
each line is formatted into room reserved for its longest form, and the
text is kept in page-sized blocks (`ferrix_fallible::Chunks`), each charged
to the opener's job before it is taken; a refusal answers the open
`ENOMEM`. mountinfo, mounts, `/proc/net/tcp`, `udp` and `unix`, and the
cgroupfs listings still render into one buffer (F-97's residual, F-98).

**The kernel's watermark** (`H.QUOTA.13`, L.mm.71 to 74; since 2026-10-13).
The heap takes its pages from the same frame allocator as a program's
memory, so a program in a job with no limit could take the last free frame,
and the next infallible allocation in the load stopped the machine: an
`epoll_wait` did, with FX-0008, when Wine's own Direct3D used up an 8 GiB
guest (endfield-s3's control, `~/.local/share/ferrix/logs/queue/endfield-s3-ctl-wined3d.log`).
Since then a program's frames, its runs of frames and its page tables are
refused when taking them would leave fewer than the watermark free, decided
in the same hold of the frame allocator's lock as the take
(`mm::allocate_program_frames`); the kernel's own frames and the heap's
pages are not. A refused program frame takes the path a machine out of
frames always took: clean cache reclaimed first, then the fault fails
(`SIGSEGV`, `EFAULT`) or the call answers `ENOMEM`.

* **Its size** is the frames managed at `mm::init` over 128, within 256 and
  8192 frames (1 to 32 MiB); the loader's and ACPI's memory reclaimed after
  `init` is not counted. It is an engineering margin, not a derivation, and
  it is fixed: not a boot option, which would widen the configuration space
  ITEM.md describes. The boot's `memory` line prints it.
* **It is a count, not contiguity.** A kernel allocation of more than one
  frame can still fail with the watermark's frames free, if they are
  scattered.
* **It bounds what programs take; the kernel reclaims for itself where it
  may block** (since 2026-11-08, L.mm.136-137, ledger 7988). Heap-borne
  demand -- the load's lists, a btrfs transaction's tree nodes, a job with
  no limit's descriptors and sockets -- draws on the same frames below the
  watermark. A heap allocation made where it may block (`sched::may_block`:
  no spin lock, interrupts on, not in interrupt context; not inside a
  reclaim; not for a task the failure injection targets) answers a refusal
  after the drain with a machine-wide reclaim and a retry
  (`mm::heap_or_reclaim`), and, once a kernel frame has left fewer than
  half the watermark free beyond the reservations' promise, refills that
  headroom (`mm::refill_headroom`).
  What may not block -- an insert under a spin lock -- lives on the
  refill's headroom, and the load's infallible allocations there still
  stop the machine with FX-0008 once it is gone too (AoU-5). What the
  watermark buys is that page demand alone, a program's memory and tables,
  cannot get there. Without the reclaim the N150 box's writable btrfs ran
  out in the middle of an edit with 5.8 GB of clean cache, aborted its
  transaction and could not read its last commit again
  (`docs/BTRFS-PRESSURE.md`).
* **The kernel heap's reclaims** (L.mm.136-137). A refused allocation makes
  at most `HEAP_RECLAIMS` (8) reclaims that give part of what they are asked for, or
  128 (`GROWTH_RECLAIMS`) while each gives all, each of at most
  `HEAP_RECLAIM_MOST` (16384) pages and the shortfall to the programs' floor
  (the watermark beyond the reservations' promise, where the kernel's own
  frames stop: at most 8193, and what refused growths wait for besides, at most
  16384 a writable mount, L.mm.146). It begins none once a second has passed
  (`HEAP_RECLAIM_NANOS`), so it ends within that and one reclaim. It stops at the first
  that gives nothing back, unless another task's reclaim is under way, which it waits
  for a millisecond at a time, within the same bounds (`cache::another_reclaims`; a
  fault does so in its 16 answers, a growth in its first 8 rounds, a page of the cache in
  its own). A reclaim counts itself under way: two atomic additions. A reclaim needs no heap to give back (F-167): its
  lists of 32 pages and of 8 dentries stand on the stack, the writable mounts
  are looked up one at a time, and where a take cannot have its list it goes 8
  pages at a time (`Vmo::decommit_clean_in_chunks`), a shootdown each. The
  pages' list costs `cache::reclaim` 272 bytes of stack, on a path
  `check-stack-depth` walks to its end. While the headroom is short, each allocation
  that may block and sees the flag makes one reclaim of `HEAP_RECLAIM_LEAST`
  (32) pages and the shortfall, one task at a time (`REFILLING`), and none
  within `REFILL_PAUSE_NANOS` (10 ms) of one that gave nothing back. The
  lock argument: `reclaim` takes only spin locks (the cache list, the hand,
  a file object's pages, a btrfs file's dirty and still sets, the dentry
  cache, the shrinker's slot) and only `try_lock`s a btrfs volume, never a
  sleeping lock the allocating task may hold; `may_block` excludes every
  `crate::sync` and hooked spin lock, which raise the preemption count, and
  every `IrqSpinLock`, which masks interrupts. The guards `may_block` and
  "not inside a reclaim" have no negative control, since their failure is
  a hang or a deadlock, not a fired check; FX-0973 (a reclaim begun inside
  a reclaim) and the preemption check stand behind them. The injection's
  count is global, so another task's injection in the same window can keep
  this task's refusal from its reclaim: that fails closed.
* **Routes left outside it**, each bounded otherwise: an address space's
  root table (one per space, spaces bounded by the job's task limit);
  kernel stacks (one per task, the same limit, and for a moment after a
  worker gives its task charge back as it ends, its own until it is reaped:
  at most `REAP_AHEAD`, 64, and one per online processor); a display client's
  contiguous buffers (`interfaces/display`, at most the card's budget,
  `CARD_BYTES`, per card; a mapping kept past its buffer refaults zeroed
  pages into that buffer's VMO alone, up to its size, charged to the
  faulting job, not to the card; each head's mode list, at most 64
  entries of 28 bytes, twice over while the card's task builds the next,
  and at most 16 heads a card, reserved before any lock is taken,
  `docs/DISPLAY.md` §9.3); and every frame the kernel takes for itself, by `allocate_frames`.
* `/proc/meminfo`'s `MemAvailable` still counts the watermark's frames as
  available, where Linux leaves out its reserve (`totalreserve_pages`).
* **`memory.reclaim`'s rounds** (`user::cache::reclaim_asked`, 2026-10-26,
  L.object.183): each round is one `reclaim` of at most 32 pages, so its
  scan is bounded as every reclaim's is (two passes round the list of file
  objects), and no lock is held across rounds, each `Walk` dropped before
  the next. The rounds end at the count asked for, or after 17 rounds in all
  that gave nothing; a write of 1G is about 8192 rounds. An empty write asks
  for everything (`u64::MAX` pages) and, in a cgroup whose tasks keep
  filling cache again, ends only on a signal to the writer, which is looked
  for before every round: preemptible, and paid for by the writer, since
  the file is 0200 and the root has none.
* **A fault with the machine out of frames, and the machine-wide OOM kill**
  (`object::oom`, since 2026-10-31, `H.QUOTA.22`, `L.object.102`). A fault
  refused with no memory limit full is retried in the kernel, from
  `oom::user_fault` and `oom::fault` alike, its answers counted: at most
  `MACHINE_RECLAIMS` (16) machine-wide reclaims, each of `RECLAIM_PAGES`
  (32) and what the free count lacks of the programs' floor, which is the
  watermark and the reservations' outstanding promise (`L.mm.82`). That is at
  most the watermark (at most 8192) and one: only the kernel's own frames take
  the count under that floor, and they stop at the promise (`L.mm.78`). So at
  most 16 x 8225 pages; then, once a reclaim gave nothing or those are
  spent, the machine-wide kill; and at most `MOST_ANSWERS` (1024) answers
  in all, the waits for an ending victim and while another fault chooses
  each 1 ms (`PAUSE_NANOS`), about a second, after which the fault fails as
  it did before (`SIGSEGV`, `EFAULT`). A process inside a
  reservation the asker does not draw from is no choice but for its pages past
  all that is drawn from it (`oom::gives`, F-163 (a)): three loads and one
  read of the running task's job with interrupts masked, for each process. The choice walks the
  table of processes by number (`process::Walk`), its lock taken for one look-up at a
  time and never while a process is looked at (`CHOOSING` is a flag, not a lock): one
  look-up for each process and thread, at most `PID_MAX` (32,768) however many are made
  meanwhile, a walk before the survey for the faulting
  process's own, and one more for each ended process that still holds pages. No second machine-wide kill is made within
  `KILL_GRACE_NANOS` (250 ms) of one: a victim its parent reaped leaves the
  list before its memory is back.
* **A pin's reclaim** (`syscall::native::hold_reclaiming`, since
  2026-10-31, `L.object.257`). A `vmo_pin` whose commit or hold finds no
  frame reclaims clean cache (`oom::reclaim_for`), in the job whose
  `memory.max` is full or machine-wide, and tries again while a reclaim
  gives back: at most 16 reclaims (`PIN_RECLAIMS`), each of at most
  `RECLAIM_FOR_MOST` (16384) pages and, machine-wide, what the free count
  lacks of the programs' floor (`L.mm.82`; at most the watermark, 8192), so one pin call reclaims at most 16 x 24576 =
  393216 pages, with no lock held across a reclaim. A pin kills nobody: it
  answers `NO_MEMORY`.
* **The kernel's own users of the program routes**, which the watermark
  now refuses earlier than an empty allocator would, and why each is
  handled: a page-cache fill (`fs/pages.rs`, `allocate_reclaiming`), made
  by whichever task reads the file, kernel tasks at boot included,
  reclaims clean cache, in the job whose `memory.max` refused it or
  machine-wide, and tries again, at most 8 times while a reclaim gives
  pages back (since 2026-10-15: one reclaim let another processor take what
  it gave back, and a read answered `ENOMEM` with clean cache to spare), and
  its failure is the read's error. A machine-wide reclaim asks for one run
  and for what the free count lacks of the watermark (since 2026-10-17: at
  the floor the kernel's own allocations held the free count under the
  watermark by more than a run, so eight reclaims of a run each gave pages
  back and no retry found a frame -- a write answered `ENOSPC` with
  hundreds of megabytes of clean cache left, `docs/BTRFS-PRESSURE.md`).
  The bound: the watermark is at most `WATERMARK_MOST` (8192 frames), so one
  machine-wide reclaim steals at most 8192 + `MAX_FILL_RUN` = 8224 pages,
  and a frame takes at most 8 reclaims; the scan stays bounded as before by
  reclaim's two passes round the list of file objects, not by what is asked
  for, and no lock is held across a reclaim (`take_from` holds a pages lock
  per batch only). Since 2026-10-18 a reclaim takes the list's lock for one
  entry at a time, from the hand's place in it (`user::cache::object_at`),
  where it copied the whole list and upgraded every entry first: a reclaim
  that is satisfied in the first objects it looks at costs what it took, not
  one allocation and upgrade per cached file under the list's lock, which
  mattered once the dentry cache stopped bounding how many files are cached
  (below, the dentry cache). Each pass still goes once round the objects the
  list held when the reclaim began, as the copy did: a reclaim holds a
  `Walk`, and while any is held a registration never closes the list up (it
  only pushes at the end, the last walker closing it up as it leaves), so no
  entry changes place under a walk (ledger line 2336 (1)). A job's reclaim at its `memory.max` still asks for one run.
  Evidence: `gate.sh` logs `btp-pressure` (test-btrfs-pressure, x86_64
  KVM, passed) and `btp-ctl` (its control: the shortfall dropped,
  `No space left on device`, fired), ledger line 2314. The fill runs from a read and from a
  fault through a mapping (`Filler::fill`) under that same bound: one
  fill takes at most 32 frames (128 KiB), charged to the reader's job,
  and the 8-reclaim bound applies per frame; since 2026-10-15 a read on a
  sequential stream also waits for a whole run of 32 pages from the
  source, as a fault did, with no lock held while it waits (ledger line
  1700); a fault's
  own retry after it is `oom::out_of_memory_at`'s, whose bound is below
  (the machine-wide OOM kill); a file's write (`fs/pages.rs`,
  `write_reclaiming` over `Vmo::commit_and_write`, since 2026-10-15)
  reclaims the same way, in the job whose `memory.max` refused it or
  machine-wide, at most 8 times while a reclaim gives pages back, and then
  answers `ENOSPC`, as Linux's tmpfs does when it is full -- a memory
  filesystem's write finds nothing to reclaim and answers it at once; `Vmo::commit_run` behind `PIN_CONTIGUOUS`
  (`syscall/native.rs`) is a ring-3 driver's request and answers
  `NO_MEMORY`, and behind `PIN_BLOCKS` (`Vmo::commit_blocks`, since
  2026-10-30, ledger 5088) it is asked once a block, best effort: a refusal
  lowers the order for good and a refused single frame ends the pre-commit,
  which the hold after it then answers as any pin's (`L.object.256`).
  Its cost: for each block one probe of the range under the pages lock and
  `commit_run`'s own probe and insert under it, the frames zeroed with no
  spin lock held; at most `pages + MAX_ORDER + 1` asks of `commit_run`, and
  at most `MAX_ORDER + 1` probes a page (a committed page is probed once
  for each order down to 0), each one pages-lock hold of an O(log n)
  range lookup, so the call's length is a plain hold of the
  same range plus `(MAX_ORDER + 1) * pages` probes and those asks. Each ask
  also takes the `BlockHook`'s leaf spin lock once to read it, as the
  reclaim hook's is read, armed or not. The large blocks it takes are blocks no later `PIN_CONTIGUOUS` or
  high-order kernel allocation gets, bounded by the device's pin budget
  (for the Intel GPU at most a quarter of the usable RAM above the
  watermark, and its cap). Faults, copy-on-write and a fork's copies (`user/space.rs`,
  `user/vmo.rs`) are a program's own demand. `quota::charging_nobody`
  changes whom a frame is charged to, not which route takes it, and its
  one user, the console's descriptor table, takes heap, not frames. Every
  one of these callers already answered an empty allocator with an error,
  so refusing at the watermark adds no new failure path.

Where it stands: the consultant's design review is OK IF W1 to W11 (ledger
2026-10-13, line 797, `~/.local/share/ferrix/cert-consultant/reviews.md`);
the stage-2 check and its four negative controls are in the landing
(a7a32bf19), and the landing was accepted (ledger line 854). The same Wine
run at 8 GiB that stopped the kernel ended without it on 2026-10-13
(`endfield-oom-w2-unity-wined3d`: the game refused at 245 s, the kernel
ran on), so the BACKLOG row now holds only the residual: heap-borne
demand and the load's infallible allocations.

**A job's reservation** (`H.QUOTA.15` to 17, L.mm.76 to 80 and 82,
L.object.221 to 225, L.user.145; K12a, `docs/microkernel/K12.md`). A
reservation promises a job frames: while it holds fewer frames drawn from
its reservation than the reservation's size, its next program frame or page
table is there. `mm::reservation` keeps one number for the machine, the
outstanding promise `O` (the sum over the reservations of size less drawn),
and every frame route makes one decision with the free count `F` in the hold
of the frame allocator's lock that takes the frames: a reserved job's frame
with room is given while one is free, tagged and drawn; any other program's
frame is refused below `W + O`; the kernel's own frames and the heap's pages
below `O`. With no reservation `O` is 0 and every route is as it was. A frame retired for a hardware error costs the promise one
frame, up to the retired set's 256: free may then be below `O`, and take refuses
rather than underflows, failing closed. The scrubber stops at twice the watermark
beyond `O`.

* **What the kernel keeps.** Below the promise the kernel keeps the
  watermark, F-23's per-processor reserve, and what reclaim and writeback
  need to make progress (ledger 2550, Q2): the kernel's own allocations stop
  at `O`, so they never take a promised frame, and they still have `W` that
  no program reaches.
* **Admission.** A reservation, or its growth by `d` frames of promise, is
  admitted only while `F − d >= W + O`, in one hold, so the sum of
  reservations never exceeds the managed frames less the watermark, and
  only frames free at that moment are promised. Before a refusal, one
  machine-wide reclaim of the shortfall runs with no lock held, and the
  test is taken again (`Job::set_kernel_reservation`); its bound is the reclaim's, two
  passes round the list of file objects, above.
* **What each hold K12 adds costs** (ledger 2783 (3)): a take or a free of
  `2^order` frames reads or writes one tag a frame, `2^order` tag
  operations, besides one entry and `O`; the largest a route takes is a
  block of `2^MAX_ORDER` frames (1024), and the free of
  `allocate_frame_run`'s blocks is that per block. A bind scans the 64
  entries once. Every free pays the tag reads, reservation or none, and the
  ABAB of a fault and of a heap allocate/free pair against `main` says
  whether that is visible. The tag array is one byte a managed frame, carved
  beside the page array at `mm::init`.
* **Interrupt context never draws** (ledger 2550 (1)). `irq::in_interrupt`
  is set around the architectures' interrupt service, and read with
  interrupts masked, so a task cannot read another processor's flag (ledger
  2783 (1)); a frame taken there is the kernel's own or a plain program
  frame, whoever is current. Every device, timer and IPI interrupt reaches
  the marked loop through `trap::dispatch` on all three architectures;
  x86-64's paranoid entries (`#DB`, NMI, `#MC`) and its spurious and
  remapping-check vectors are not dispatched and allocate nothing.
  `irq::dispatch` counts any interrupt run unmarked, and stage 9's
  `reserve` line requires none of the interrupts since boot. A
  tagged frame freed in interrupt context gives its promise back under the
  same interrupt-masking lock as any free.
* **Reclaim spares another's reservation.** A reclaim takes a drawn frame
  only for a task drawing from the same reservation (`user::cache::spares`),
  so a machine-wide reclaim's walk grows by at most the drawn frames it
  passes over. A machine-wide reclaim for a frame asks for the shortfall of
  `W + O`, not of `W` (`mm::program_floor`).
* **The kernel heap** (K12b, `L.mm.81`): a reserved job's objects, made in
  task context, come from its reservation's own heap (`mm::HEAPS`), whose
  pages are drawn from that reservation alone, so no other job's object can
  take a slot of a page it grew. Past its size they come from the shared
  heap, under the kernel's floor `O`, where they can take `W` as any
  program's heap can. A free finds its heap by its page's tag, with no
  lock: the tag changes only while the heap takes or gives back the page.
  A bound or unbound entry counts one atomic add on `BOUND`, under the frame
  allocator's lock; with no entry bound an allocation pays one load of `BOUND`.
  Each reservation's heap keeps an empty page a size class while its job
  lives, at most 9 pages, inside its size; they go back to the free frames when
  the entry is bound next, before the new job has anything drawn. Until that
  bind a gone job's kept pages are neither free nor charged to anyone, at most
  9 x 64 pages over the 64 entries; and a bind walks those 64 heaps, under each
  heap's lock alone, a bounded cost of a job setting its reservation.
* **Not guaranteed**: contiguity (the promise is a count, so a run, or a
  heap object larger than a class, can fail on a fragmented machine);
  kernel work for the job outside its own calls (kernel threads, interrupt
  work); objects the job made and another holds, which stay on its pages
  until freed.

Evidence: the `reserve` line of stage 2 (the floors, admission, the tags and
the drain) and of stage 9 (the rules, a reserved job's frames, an
interrupt's, a reclaim's), on the four boots; the consultant's review is
ledger line 2550.

**The load the item runs.** That line is clean for the Linux personality,
which is load from its entry, and not clean for two native calls, which are
item calls that run load code. `process_create` makes a POSIX process through
the `Processes::load` hook (`syscall/launch.rs`), and `process_start` makes
its first thread. F-23 was scoped to the item's source, and on that scope it
holds. But a refused allocation in that load code stops the kernel on an item
path, which the scope does not excuse and the claim of "every site a program can
reach" did not allow for. Found on 2026-09-26: `Signals::default` built the
signal tables with `vec!`, under every process and thread. It is now fallible,
checked at stage 7 with a negative control, and the gate reads `signal.rs`,
`thread.rs` and `process.rs`. Since 2026-11-02 it also reads `process_create`'s
load, `launch.rs`, `exec.rs` and `load.rs` (consultant ledger 5546, answer A),
whose 30 unmarked sites are recorded in its baseline as debt that may only
fall. Each file's count is that file's debt, not the count of the item's
path through it. What those two calls still reach that cannot report failure:

| Where | What |
|---|---|
| `syscall/process.rs` | the program name and arguments recorded (`record_exec`), the thread and task lists a start pushes onto -- among the 11 the gate records |
| `syscall/registry.rs` | the `Arc` the new process is registered in |
| `syscall/fd.rs` | `standard_streams`: the console's open description, whose `Arc` `OpenFile::new` makes. The table grows fallibly (F-37) and a refusal is `NO_MEMORY`, not a stop (2026-09-26; stage 7 checks it with every allocation failing); only a console that cannot be opened at all, a kernel bug, still stops it (`CONSOLE_DESCRIPTORS`) |
| `syscall/load.rs`, `syscall/exec.rs`, `syscall/launch.rs` | the ELF loader's lists, which `load_native_in` reaches through `load_into`: the segments' file runs, their order and the mapping plan (`file_runs`, `place`, `apply_permissions`, `outside`, `without`) and `entry_point` -- 13 of the 16 the gate records in `load.rs`. The other 3 (`interpreter_of`, reached through `linker_for`), the 13 it records in `exec.rs` and the 1 in `launch.rs` are on `execve`'s and the init's paths in the same files (a linker's or a `#!` line's path, `execveat`'s `/dev/fd` name, argument strings copied in, the init's failure text), counted because the gate holds a file whole |
| `syscall/vdso.rs` | `build`'s image buffer (`vdso.rs`:102, a `vec!` of `IMAGE_BYTES`), made the first time either variant is mapped: every load reaches it, `process_create`'s included, through `load_native_in`, `populate` and `map_into` (`exec.rs`:454), and `load_native`'s `retarget` for the shifted variant only. `image()` (`vdso.rs`:239) is the checks' copy. Not gated: its own landing makes `build` fallible first and then adds the file to `REACHED` at 0 |

Each of these is the load's and covered by AoU-5, as it was before; the
difference is that the list is now written down and the six files the item
leans on most are gated. Converting the rest is the load-side work §1.5's
third item declines, done one path at a time as the item comes to depend on
it.

**What the gate cannot see.** It says so in its docstring:

* It matches methods by name, not type, which is what `NOALLOC:` is for.
* `.clone()` is not flagged. The item's 18 were audited by hand on 2026-09-26,
  and none allocates. Each is an `Arc`, a `Weak`, an `Option` of one, an
  `Object` (an enum of `Arc`s) or a `FileMapping` (an `Arc` and a flag).
* It does not see conversions that allocate, `write!` into a `String`, or
  allocation inside a callee. `src/lib/kernel/vma`, `src/lib/kernel/objects`, `src/lib/kernel/sched` and
  `src/lib/kernel/sync` were converted with the item. The other libraries the item calls
  allocate nothing on its paths. The load's callees are the table above.

### 1.4 Against the standards

* **EN 50716 Annex A** discourages dynamic memory at SIL 2 and above. The item
  still uses it, on paths a program can drive. What changed is the failure
  mode: exhaustion is now an error the caller sees. It was a stop of the
  machine.
* **DO-178C** requires an argument that allocation cannot fail in a way that
  defeats a safety requirement: exhaustion, fragmentation and timing.
  Exhaustion is now argued: it is reported, at every site, and checked by the
  build and on every boot. Fragmentation and the time an allocation takes are
  not analysed.
* **IEC 62304 §5.5** wants each unit's failure behaviour stated. It is now
  per interface, and it is an error return, except at bring-up.

### 1.5 What is not claimed

1. **A bound.** Nothing bounds what the item allocates. Measuring the
   pre-user-mode working set would give bring-up a bound. The paths a program
   drives would still be unbounded.
2. **A quota on the whole heap.** Since 2026-09-26 a job is charged for
   the frames of its programs' memory and page tables, the native objects
   they make and their tasks, each against a limit (F-35, §1.6), and for
   the kernel heap the Linux personality holds for its programs -- open
   files, dentries, tmpfs inodes and names, pipe and socket buffers,
   messages and descriptors in flight, epoll registrations, regions, locks
   -- against the same memory limit (F-37, §1.6). What stays charged to no
   job is argued in §1.6: what one task holds, which the task limit bounds
   but for the stacks of ended workers not yet reaped (above),
   and a few tables the machine shares, each with a fixed bound. A job
   without a limit still drives the heap as far as the machine's memory,
   and that is AoU-5's to configure.
3. **The load.** Converting the load ring the same way would take AoU-5's
   second half away. It is outside the item and not attempted.
4. **Preallocation.** What a SIL 4 or DAL A item would do, and incompatible
   with an OS that also hosts a compiler.

**Verdict: F-23 is closed** for what it measured: allocation failure in the
item's own source is reported, not fatal, and the build says so. That was the
kernel's part of the item; the btrfs crates, which joined it on 2026-10-02,
were converted the same way the same day (§1.8). Two item
calls still run load code whose allocations are fatal (§1.3), which the
closure did not claim and the first version of this section implied. The bound it also names is
not claimed, and is exported to the integrator as AoU-5.

### 1.6 Job quotas — F-35 and F-37

What a job's programs hold at once is charged to the job and limited there
(`src/kernel/core/object/quota.rs`; the design is IMPLEMENTATION.md W-13, and
W-15 for the kernel heap). A job below the tree's root has a slot of
atomics -- use, limit and refusals for memory (in bytes), objects and
tasks, and the part of memory that is kernel heap -- and a charge walks the slots from the job up,
with a compare-and-swap at each, so no use passes a limit anywhere above it,
even for an instant, and a refused charge takes nothing.

* **Memory** is charged when a frame of a program's memory is allocated
  (`mm::allocate_user_frame`: a fault's commit, a copy-on-write copy, the
  page cache's fill) and when `map_in` builds a page table for a user
  space, to the job of the task that caused it. The frame record keeps the
  slot's index in the link an allocated frame does not use
  (`ferrix_frame::Frames::set_owner`), so `release_frame` and
  `deallocate_frames` take the charge back wherever the frame is freed, with
  no lookup and no lock -- the deferred page-table frees of F-36 included. A
  refusal is an allocation failure, which §1.2 made an answer everywhere.
  Since 2026-10-26 (L.object.182) a program's page table is charged as
  memory and again as `Resource::Tables`, and its frame record carries
  `mm::TABLE_OWNER` beside the slot: its free takes back both, two walks of
  the job chain where a page's free makes one, still with no lookup and no
  lock, under whatever lock the freer holds, F-36's deferred frees
  included.
* **Kernel heap** the Linux personality and its libraries hold for a
  program is charged as memory too, against the same limit, as cgroup v2
  folds `kmem` into `memory.max` (F-37). A token from `src/lib/kernel/kmem` is made
  where the allocation is -- to the job of the task whose call made it, at
  the size class the heap serves it from -- and kept inside the object, so
  every free path uncharges it. A buffer that grows is charged before it
  grows, to its object's job; a message in a socket's queue to its writer;
  a descriptor in flight stays its opener's. A refusal is `ENOMEM` from the
  call, before anything changed. The kinds, and what is argued rather than
  charged, are in FINDINGS.md F-37: a kernel stack and a process's recorded
  arguments are one per task, which the task limit bounds, but for the
  stack of a worker that has ended and is not yet reaped. A waiter on a
  user address (a futex waiter, or a native `address_wait`'s) is charged
  since K5 (§2.2r): its sleeper, one bucket record and one table entry's
  room per word, to the job of the process that waits, refused with
  `ENOMEM` (`NO_MEMORY`) at the limit. Its words' list (128 of 40 bytes at
  most) and the copied vector are the call's own and freed when it returns.
  What a bucket holds beyond its live entries is the machine's, bounded in
  §2.2r. 256 pseudoterminals, the neighbour and IP reassembly caches, the
  routing tables, a btrfs transaction's changed nodes and the dentry cache's
  queue (made whole at boot and never grown) are the machine's, each with a
  fixed bound; the dentries that queue lets go of while their files hold
  cached pages are kept beside it, by id, until reclaim has taken the pages
  or the name goes (since 2026-10-18, `ferrix_vfs::namespace`, `Paged`;
  `docs/BTRFS-PRESSURE.md`, "The page cache dropped whole"): each such
  dentry stays charged to the job that looked it up, as before, and its map
  entry, a few dozen bytes of uncharged heap, is the machine's -- at most one
  per cached file, and so at most one per cached page. The set's vector
  grows only with its lock let go, fallibly; a dentry it has no room for is
  dropped as the queue alone dropped it, and counted. Two of them are looked
  at again on each lookup that misses, and those whose pages are gone are let
  go. A reclaim that gave back fewer pages than asked also lets go of them,
  and of the queue's dentries nothing else holds, charged to its job or
  beneath it (`Namespace::shrink`, through the shrinker `user::cache`
  calls, 2026-10-26, L.object.186): F-90's residual, the release driven by
  reclaim, is done. One shrink holds the queue's lock at most
  `ceil(cache_limit / 32)` times, and in all looks along the queue once --
  up to `cache_limit` (4096) looks, each a walk up the owner's job slots by
  atomics (`takes`, which takes no lock), and up to 32 removals a hold, each
  a move of up to `cache_limit` entries; the set's lock is taken once a look,
  up to the set's size. No dentry is dropped under the queue's or the set's
  lock, and the two are never held together. An unmount holds the set's lock for one look at every kept
  dentry, each with a walk up its parents (`is_ancestor_of`): the kept
  dentries times their depth, with the room for what it takes out had before
  the hold (in holds of 64 when there is no room for all); a VMO's page list is a few dozen bytes per
  charged frame. `memory.stat`'s `kernel` line reads the heap alone.
  System V shared memory's `shmget` scans every slot of its IPC namespace's
  table under the table's spin lock -- for a key, and to count the job's
  segments and reserved pages -- and a table's slots never shrink, as the
  semaphore table's do not: the time is linear in the most segments the
  namespace ever held at once, at most 4,096 a job (`syscall/shm.rs`).
* **Objects** carry a token that uncharges as the object drops.
* **Tasks** are charged as a process is made and a thread's id chosen, and
  given back at reap.

The tree's root has no slot, so a machine with no limits set charges
nothing: under KVM a fault costs 848 ns against 832 without the quotas, and
a fork of 256 resident pages 79 µs against 77, within the spread of the runs.
The heap's charges cost a program in the root job a look at the running
task's job at each site: an open and close 4,104 ns against 4,044 on
`main`, a tmpfs create, 4 KiB write and unlink 12.7 µs against 12.2, and a
64-byte pipe write and read nothing measurable; in a limited job 4,139 ns
against 4,003 and 13.9 µs against 13.2 (best of seven, three boots each,
alternated, under KVM). Every boot's `quota` line drives each limit to its
refusal and back to zero, and its `kmem` line fills a limited job with each
kind of heap in turn until `ENOMEM`, with a sibling unrefused and every
byte given back.

**Charging that follows the client (K7, `docs/microkernel/K7.md`).** A
server thread that adopted a live ticket has the VMO commits and new objects
of its native calls charged to the ticket's job (`quota::charge_target`),
against that job's limits. The ticket is checked at the call's entry, so a
ticket ended while an adopted call runs still pays for **at most the rest
of that one call per adopted thread, charged to the client within its own
limits** (`L.object.210`). A ticket is itself one object of its issuer's,
and at most 64 are live per end of a channel. The cost on every native call
is one load of the task's adoption flag at entry, and on every charge one
load of its per-call target.

### 1.8 The per-processor heap caches (docs/HEAP-CACHES.md)

Each processor keeps up to `CACHE_DEPTH` (16) free objects of each of the 8
size classes in a `CpuCache` behind an `IrqSpinLock` of its own. An
allocation or free of a class takes that lock, not the heap's; an empty cache
refills `REFILL` (8) objects under one hold of the heap's lock, a full one
gives back 8 and the freed one under one hold. Every heap refusal -- a
refill, a large request, a reserve's fill -- drains every cache into the
heap and tries once more before it refuses (L.mm.95); a refusal the failure
injection made is answered as it stands (L.mm.98), so the sweep's runs still
reach their refusals. `heap_allocated()` and the held-memory window count
what callers hold: the heap's allocated bytes less the cached bytes (L.mm.96).

* **Lock order.** A processor's cache lock, then the heap's, then `FRAMES`
  (a refill or a large request reaches the buddy). Never the other way. The
  drain (`mm::drain_caches`) starts with no cache lock held -- one held on
  this processor stops the machine, FX-0012 -- and takes one cache lock at
  a time with the heap's under it.
* **Pages held.** At most 128 objects a processor; in the worst case each
  keeps a slab page of its own from going back: 128 pages, 512 KiB a
  processor, 2 MiB on the N150's four. They are heap pages, as a slab
  page with free objects in it always was, and only a heap refusal drains
  them: a program's frame, a page table or a VMO commit refused at the
  watermark (L.mm.71) does not. So a program can be refused up to 128 pages
  a processor sooner than with no caches -- more than `WATERMARK_LEAST`'s
  256 frames on a machine of four processors or more. That is memory a
  program does not get, never memory the kernel cannot get: the watermark
  keeps frames for the kernel's own allocations, the heap's pages among
  them, and every heap refusal drains the caches before it refuses. On the
  N150 it is under 1 % of the watermark's 8,192 frames.
* **The heap lock's hold.** A refill is up to 8 allocations under one hold:
  each a free-list pop, and when the class's list is empty a page take from
  the buddy under `FRAMES` -- at most 4 page takes for the 2 KiB class, two
  objects a page. A free under the heap's lock is a push (at most three link
  accesses) and the page's count read and written (two holds of `FRAMES`). A
  free that empties a page other than its class's last adds at most
  `objects_per_page` unlinks (256 for the 16 B class, 2 for the 2 KiB) of at
  most `UNLINK_ACCESSES` (6) link accesses each, and one page to the buddy
  under `FRAMES`, whatever the length of the class's list (L.mm.147,
  `docs/HEAP-SLAB-GIVE-BACK.md`): the page's objects come off by index. It
  used to walk the class's whole list from its head, with interrupts
  masked: 4.6 billion links over a 9 GiB exit (`docs/EXIT-TEARDOWN.md`
  section 2). `FRAMES` is taken under the heap's lock as often as before.
  An overflow, 9 frees of one class, does at most 9 x 256 = 2,304 unlinks;
  `release_kept`, at most 510 (the objects of one page of each class).
  Measured beside these bounds, never as them (ledger 9717 GB.6; release,
  `ferrix.checks=skip`, x86-64 KVM, the exit of `test-exit-regions`' shapes):
  the shared heap's longest hold over a 60,000-region exit 22 us and over a
  4 GiB one 85 us; over a 9 GiB one, per call site, at most 21 us at a cache
  overflow (the give-backs' way in) and 2 us at a free no class serves, and
  17-21 us at every site with the guest's memory preallocated on the host.
  Without that, a cache refill's hold read 1.4 to 127 ms while the vCPU
  threads' host run delay grew less than the hold: the refill's new slab
  page was guest memory the host had not yet backed, a host fault the guest
  sees as time (`docs/HEAP-SLAB-GIVE-BACK.md`, "Where it stands").
* **A cache lock's hold.** One push or pop, or a refill or overflow above.
* **The drain's masked time.** `MAX_CPUS` cache locks, one at a time, each
  with interrupts masked for at most 128 frees under the heap's lock, at
  most `CACHE_DEPTH` of each of the 8 classes, which empty at most 16 pages
  a class: at most 16 x 510 = 8,160 unlinks a processor. A drain runs only after a refusal,
  and in the boot and sweep checks. Entering a reserved section masks
  interrupts first (§1.2), so a drain a section's fill or large hold makes
  runs masked from end to end: every processor's share in turn, at most
  `MAX_CPUS` times 128 frees and 8,160 unlinks, before the retry.

### 1.7 The audit record — F-21b

The audit record ([AUDIT.md](AUDIT.md)) allocates nothing: its two rings and
the boot's pinned records are 288 KiB of static storage on every
architecture, and a record is a 64-byte copy and two counters under a leaf
`IrqSpinLock` (§1.1's count is unchanged). A record is made only where the
TSF decides something -- a refusal, a grant, an end, a quiesce, a change --
never on the path of a call that succeeds.

What a record costs, as every boot's `audit` line measures it on a store of
its own, 4,096 records of each kind, 2026-09-27:

| | kept (a grant) | counted past its budget (a refusal flood) |
|---|---:|---:|
| x86-64, KVM | 21 ns | 22 ns |
| x86-64, TCG | 115 ns | 130 ns |
| AArch64, TCG | 277 ns | 1,047 ns |
| ARMv7-A, TCG | 233 ns | 236 ns |

KVM's figure is the one to read: TCG's are emulation, and its AArch64
exclusive-monitor loop makes the refusal's second lock the slow one. A flood
costs no more per refusal than a grant, since past its 64 a second a refusal
is a counter bumped under the ring's lock, not a record written.

### 1.8 btrfs — the reader and the write path

The btrfs crates joined the item on 2026-10-02, and what §1.1 to §1.5 say of
the item's own source holds for both: the fallible-allocation gate counts 0
allocating calls in either that cannot report failure, and `cargo xtask
check` holds them at 0 (`L.btrfs.22`).

**The reader allocates nothing.** `ferrix-btrfs` is `no_std` without
`alloc`: its chunk map's storage, its node buffer and the buffers a file
read expands extents into are lent by its caller (`ChunkStorage`,
`ExtentBuffers`), and a volume with more chunks than the map holds is
refused with `ChunkMapFull`, not grown into. Its memory is what the caller
lends: one node (at most 64 KiB), two extent buffers of 128 KiB and zstd's
workspace, at the size the kernel's glue picks.

**The write path allocates, and reports failure.** `ferrix-btrfs-write`
holds the running transaction in memory -- every node it copied (`dirty`),
the delayed reference changes, each block group's free, pinned and reserved
ranges -- and a cache of nodes read and unchanged (`clean`). Every one of its
allocations goes through its `fallible` module, over `ferrix-fallible`, and a
refusal is `Error::OutOfMemory`, which the VFS glue answers `ENOMEM`:

* a vector is reserved with `try_reserve` before it grows, as in §1.1. One
  piece is at most 4 MiB in the kernel, so a list of all of something is
  bounded by what it lists and not by the memory free: an open takes the
  files without a name one at a time for that reason, 1024 a transaction,
  its clean nodes brought back to 4,096 after each (`L.btrfs.157`, F-169);
* a `BTreeMap` or `BTreeSet` insert runs in a reserved section, as the
  kernel's own do: a library crate cannot name `mm/reserve.rs`, so
  `ferrix-fallible` dispatches to a section the kernel installs at boot
  (`fallible::install_library_sections`, right after the boot processor's
  reserve is filled). One insert per section; a map is copied one insert
  at a time. A map whose nodes are larger than the largest size class is
  refused at run time -- the kernel's own maps are checked at compile time
  -- and a host test holds every map the write path keeps under it
  (`L.btrfs.116`). The boot's allocation check drives the section with the
  heap bypassed, with its reserve refused, and with an over-class map
  (`L.mm.63`, `L.mm.64`).

What a failure does to the transaction: inside an edit -- every tree edit,
and so every commit -- it aborts the transaction, even before the edit's
first change, and the volume reopens at its last commit; in an operation's
own code before its first edit it changes nothing. Nothing allocates after a
commit's primary superblock is written, so a failure is never reported for a
commit that is on the device (`L.btrfs.108`, `L.btrfs.113`; `H.STORE.7`). The
reader still allocates nothing; a device whose read runs out of memory
answers `OutOfMemory`, which the reader and the writer pass on without
reading another copy (`L.btrfs.110`, `L.btrfs.111`). Its 19 calls the gate
counts by name are arguments now (`NOALLOC:`): methods of its own on
caller-supplied buffers. What the heap's exhaustion still does is AoU-5's:
the transaction aborts, so the mount reloads read-only at its last commit,
and every partition's uncommitted writes on it go (VULNERABILITY-ANALYSIS.md,
T.EXHAUST).

**What bounds it, and what does not.**

| What | Bound | Where it is set |
|---|---|---|
| Clean nodes cached | 4,096 nodes between operations (`CLEAN_NODES`): 64 MiB of 16 KiB nodes, before the in-memory form's overhead; within one operation, that and what the operation loads (below) | the item, `volume.rs`, `clean.rs`; trimmed by the load's `rw.rs` |
| Nodes a transaction holds (`dirty`) | none in the item; the glue commits once `dirty_bytes()` or the data written reaches 32 MiB (`COMMIT_THRESHOLD`) | the load, `ferrix-btrfs-vfs` `rw.rs` |
| A writeback's copy buffer | 256 pages, 1 MiB (`WRITEBACK_PAGES`) | the load, `rw.rs` |
| Delayed references, ranges per block group | none: they grow with the transaction's edits and the volume's fragmentation | -- |
| File ranges changed since their inode was last logged (`relog`, `L.btrfs.150`) | none: an entry for each inode in the log and a range for each separate run of its extents changed, until the next log or full commit; adjoining ranges are one | the item, `log.rs`, `volume.rs` |
| A log replayed at mount | none: proportional to the log the last mount left | the item, `log.rs` |
| The commit's settling loop | 64 passes (`SETTLE_PASSES`), then `Inconsistent` | the item, `commit.rs` |

So the write path's memory is bounded only by the load's commit threshold,
and between commits by nothing the item sets; a job driving btrfs writes is
charged for its pages, not for the transaction's nodes (V-05's "a btrfs
transaction's changed nodes").

**A reload short of memory (`L.btrfs.123`, 2026-11-08, ledger 8248).**
After an abort, the load's `Shared::lock` reloads the last commit at the
next use. One that runs out of memory leaves the volume aborted, and from
then on the reload is tried at most once per `RELOAD_PAUSE_NANOS` (250 ms)
per mount (`rw.rs`, `may_reload`); in between, an operation's answer about
itself is `ENOMEM` at once, and one about writes made before the abort is
`EIO`. A page-in answered `ENOMEM` goes to `object::oom::user_fault_own`,
whose answers are at most `MOST_ANSWERS` (1024). Each answer is one fill --
which takes the volume's lock and answers at once, except that at most one
fill per 250 ms runs a reload -- and one of the fault path's own answers: a
machine-wide reclaim, a 1 ms pause, or a kill. A reload is bounded by its
own allocations, each of which the heap answers within L.mm.136-138's
bounds (8 reclaims, then at most 1024 answers of the kill, about a second);
while it runs, the mount's other users wait on its lock. So the worst time
one fault spends in the short state is 1024 fills that answer at once and
1024 fault answers, plus the reloads that start in that time, one per
250 ms, each within its allocations' bounds; then the fault's refusal
stands (SIGSEGV), as any fault's at an empty machine. The short state takes
no more kills than the machine does otherwise: machine-wide kills are at
least `KILL_GRACE_NANOS` (250 ms, `object::oom::in_grace`) apart, the same
as the reload interval, so at most one falls between two reloads, however
many tasks fault. Both bounds are on the mount's clock, the realtime
clock, and hold while nobody sets it: each step back by a privileged
caller lets one more reload through, which is no worse than before the
pause was kept, when every use reloaded (ledger 8268 M1). That no `SIGBUS` comes of it rests on the kernel's
existing code as read (`user/space.rs`, a fill's `ENOMEM` is
`OutOfMemory`, only `EIO` is `Unreadable`), not on a check of its own.

**The clean nodes' bound is per operation (finding F-99, 2026-10-30).**
Until then `load` cleared the whole cache when it held 4,096 nodes, in the
middle of a walk whose path still named the nodes it cleared, and a range
scan ended early or skipped items. Now `load` drops nothing; the cache is
brought back to `CLEAN_NODES`, oldest first, only between operations, by the
load's `Shared::lock` each time it takes the volume (`L.btrfs.119`). Of the
two ways the consultant offered (F2), this is the first: the overshoot is
argued per operation rather than evicting what the operation has not
touched, since an operation's walks are what overshoot, and a range touches
every leaf it returns from either way. Within one operation the cache holds
`CLEAN_NODES` and what that operation loads, and each load is one node of a
walk: a lookup's at most eight; a range's, one path to its first item and
then each leaf it crosses, at least one item of which it copies into the
`Vec` it returns -- so a range holds no more nodes than items it hands back,
plus a path; a commit's, the paths its delayed references reach, which turn
into dirty nodes it has already counted against the commit threshold, and
the nodes it wrote, which join the clean ones at its end. Opening a volume
loads its chunk, root and block-group items and the free-space tree before
the mount's first hold trims them. What overshoots is given back at the
next hold of the lock, and to a reclaim of the machine meanwhile (§2.2d).

**Clean nodes are reclaimable, and counted** (`docs/RAM-RELEASE.md` §3).
The nodes are kernel heap charged to no job: neither btrfs crate makes a
`ferrix_kmem` charge. So the filesystem's shrinker takes them only for a
reclaim whose `takes` admits the kernel's owner, `quota::NONE` -- a reclaim
of the whole machine -- and a job's `memory.max` reclaim never does
(`L.btrfs.120`). Each volume keeps the heap its clean nodes hold as an exact
running count, changed as each node is loaded, copied, dropped or committed
(`L.btrfs.121`), and `/proc/meminfo` reports the mounts' sum as
`SReclaimable` and counts it in `MemAvailable` (`L.user.175`). Nothing in
the kernel reads `MemAvailable` but `/proc/meminfo`'s render: `sysinfo`
reports the free frames, and no policy decides on it.

**Space on the volume** is a separate budget with its own reserves, kept so
that a full volume refuses before it changes anything (`H.STORE.6`): an
operation needs room for its own worst case, 64 nodes (`EDIT_RESERVE`), and
a node per MiB of data it writes (`Need::data`); the commit's, a node per 16
it has changed plus 128 (`commit_reserve`); and, unless it frees space, a
global reserve of 256 nodes (`GLOBAL_RESERVE`) a deletion may use. The
commit's share and the data write's are **estimates**, shown sufficient on
the 128 MiB fixture only: deriving them, and testing a full-size
transaction on full trees, is open (`docs/BACKLOG.md`, TODO.md §4.7 item 5).
The first 1 MiB of the device is never allocated (`DEVICE_RESERVED`), nor is
any superblock copy's stripe (`L.btrfs.16`, `L.btrfs.92`).

---

### 1.9 The initramfs's release (docs/RAM-RELEASE.md §2)

Once the root is final, `mm::give_back_initrd` gives the frame allocator
the frames the initramfs archive fills whole (`L.mm.99`), once a boot: 23,343
on the N150 box's image, 18,794 on `test-restart --boot blk`'s, 9,013 on
`test-boot`'s. It takes the archive out of `INITRD` first, under the
sleeping lock every reader holds (`mm::with_initrd`, `L.mm.100`), so no
reader has the bytes when a frame goes.

* **The hold.** The frames go in batches of at most 1024 (`GIVE_BACK_BATCH`,
  the allocator's largest block, aligned to it), one hold of `FRAMES` each,
  the lock dropped between them: a hold writes the state of at most 1024
  frame entries and pushes at most a handful of free blocks. Measured, the
  longest hold of a boot (the `release` line's "the longest"): 1-2 us
  under KVM on x86-64 (`test-boot`, about 9,000 frames in nine or ten
  holds), and 87-93 us on armv7a under TCG, which emulates every
  instruction. `FRAMES` masks interrupts while held, so this is also the
  masked time. In a build whose checks run, the release check's
  `mm::reserved_in` reads the state of every one of the archive's frames
  in one hold as well -- up to 23,343 on the box's image -- once a boot, as
  a check.
* **The watermark.** Recomputed from the new managed count in the hold that
  inserts the last batch (`L.mm.71`). Between two batches the free count has
  grown and the watermark is still the old one, computed from fewer frames:
  lower by at most 23,343/128 = 182 frames on the box, and only for the few
  microseconds the batches take; a program can take that much more before
  it is refused, never less.
* **The tmpfs.** After a switch the archive's names are removed from the
  tmpfs root (`fs::release`, load ring, carrying no claim: `L.user.173` was
  released unwritten, ledger 5038). Each removal is the namespace's own
  `unlink` or `rmdir`, under the locks those take; a file still open or
  mapped keeps its pages until its last reference goes (`H.MEM.9`).
* **What it leaves.** On the kernel path nothing is kept for `devmgr`. Under
  `ferrix.devmgr=init` the kernel keeps devmgr's program and its drivers'
  images for the boot (`L.user.174`): 398 pages on the box's image, 378 of
  them the driver images a running devmgr holds anyway.

### K3b: a disk file's mapped pages

A sourced object's `states` holds one entry per non-Clean page, on the kernel heap, paid by the job
whose write faulted; a write to a present page of a shared file mapping can so end in the fault's OOM
path, a new case on the file path. `begin_mapped_writes` runs under the volume's sleeping lock and takes
one shootdown over the runs written, so a volume's other waiters can wait for it; with nothing written
it takes none. A write-back's list is allocated first, and with no memory `fsync` answers `ENOMEM`.

### K15: who pays for a process's image

`ferrix-process-builder` maps text and read-only data from the image's VMO. Those frames
stay charged to whoever filled the VMO (devmgr's job, or the kernel for an image it made)
**outside the child's limit**, while any child maps them, and they are bounded by the
image's size, not by anything the child does. Everything else a build commits is the
child's job's by K2's owner slot, as before. Page tables and text faults come at run time,
so a job at its limit may build a process and then lose it at its first fault
(L.object.294). The kernel's `first_image` copies, into anonymous memory charged to the
running task: the kernel, for what it starts itself.

## 2. Worst-case execution time — F-24

### 2.1 What is claimed

Nothing, and deliberately. `docs/ARCHITECTURE.md` §5 states it plainly: the
`HardRt` domain *"does not promise a certified worst-case execution time for
the whole kernel — no OS that also hosts LLVM can offer that, and claiming it
would be the kind of statement that gets believed."*

That sentence is correct and this section exists to give it consequences rather
than leave it as a remark in a design document.

The time figures below make no claim about the processor clock. They were
taken in QEMU, and on hardware with Intel hardware P-states, which the kernel
turns on since 2026-10-17 (L.x86_64.177), a core's clock may lie anywhere
between the Lowest and the Highest performance level it reports, below the
base clock firmware left included.

### 2.2 What the item does promise

Real, and narrower than a WCET:

* **Admission control.** EDF with a CBS test that refuses an unschedulable set
  — a bound on *acceptance*, not on execution.
* **Partitioned scheduling** in `HardRt`, no work stealing, which is what makes
  the admission test valid at all.
* **Bounded critical sections on the RT path**, by construction rather than by
  measurement.
* **A kernel heap allocation may wait for a reclaim** (since 2026-11-08,
  L.mm.136-137): where it may block, a refused allocation waits for up to
  eight reclaims and their shootdowns, and while the kernel's headroom is
  short each allocation that sees the flag pays for one reclaim of 32
  pages and the shortfall (one task at a time; the rest pay one load and a
  failed swap). An allocation that may not block never waits for one.
* **Preemptible kernel**, so a long section delays rather than blocks --
  **except for the tasks that wait for it.** A task waiting for a kernel
  spin lock waits with its preemption count raised, so a long hold stops
  every processor whose task waits for that lock, and those processors make
  no scheduling decision and wake none of their sleepers until it is let go
  (F-95, open; §2.2y).
  Taking and letting go of a kernel spin lock masks no interrupts on x86-64:
  the preemption count it raises is one `GS`-relative `xadd` in the
  processor's record (L.sched.20, since 2026-10-03). On AArch64 and ARMv7-A
  the raise and the lower each mask interrupts for a load and a store of that
  record, a few instructions, where both used to mask for two locked
  operations.
* **Interrupts that cannot steal unaccounted time.** A line the controller
  holds (level-triggered, or of unknown trigger) is masked from each delivery
  to its acknowledgement, so it runs its handler at most once per
  acknowledgement. An edge-triggered MSI-X or MSI vector is no longer masked
  per delivery (L.object.41, since 2026-10-01; MSI since 2026-10-02).
  An MSI vector of a function with no per-vector mask bit is masked by MSI
  Enable, which drops the device's messages until the acknowledgement
  rather than deferring them, as an MSI-X entry's pending bit would
  (AoU-19). It is masked only after
  `STORM_BOUND` = 64 deliveries without an acknowledgement, and stays
  masked until the next one. Acknowledgements come only as fast as the
  holder's task is scheduled. So one MSI-X line's interrupt load is at most
  64 handler runs per scheduling of its holder, where it was 1 before; the
  65th delivery masks the entry and is counted in `Line::storms`.

  Who pays: the handler's time is charged to whichever task the interrupt
  cut. A storming device whose driver acknowledges promptly therefore costs
  other partitions up to that bound. The time is accounted, but in the
  victim's account, not the device holder's. AoU-4 and ASR-8 rest on this
  sentence, and it is the reason the bound is a named constant with its own
  check (the `irq` line) and its negative control.

### 2.2a The one bound the item puts on its own waiting

A processor that interrupts the others and waits for each to answer -- a TLB
shootdown or a grace period, `src/kernel/core/smp.rs` `wait_for` and `take_turn` --
gives up and stops the machine (FX-0001 to FX-0003) if one never answers, and
waits for one that answers late.
That bound is a liveness diagnosis, not a safety property: waiting longer never
frees memory early, so its one job is to report a processor that will never
answer without ever calling a live one stuck.

Until 2026-09-26 it was one second of wall-clock time, and that measured the
host rather than the guest. Under QEMU's coverage plugin, which runs every
translated block through one process-wide lock, `test-compositor` stopped on
FX-0001 with nothing stuck. The bound is now two conditions together: the
wall-clock floor it always had, and a count of the waiter's own polls, which
slows exactly as the machine does and stands still while the waiter is not
running. A processor made to stop answering was then found in 1.8 s under
KVM, 5.1 s under `tcg` and 32 s under the plugin.

The residual was a host that starves one virtual processor while it runs the
waiter, and on 2026-10-07 it was measured (stage 20 S-1, FX-0001): with one
vCPU thread of QEMU made `SCHED_IDLE` beside three busy loops on one host core
of nazuna, a diagnostic kernel that waited on past the bound counted 21 waits
of a `test-boot --accel kvm --smp 4` and 236 of a `test-selfhost --accel kvm
--smp 8` past it, and every one was answered, after 1.0 to 3.6 s; `main`
stopped the same starved build on FX-0001 38 s into the starvation. So each
wait now has two bounds, each a wall-clock floor and a count of polls. Past
the **late** bound -- the old bound, 1 s for a shootdown and 5 s for a grace
period -- the answer is waited for and counted late (`L.smp.33`, the `late`
line), and reported once the shootdown turn is given back, a few lines a boot
and then a summary each time the count doubles (`L.smp.34`). Past the **stuck** bound,
10 s and 167,772,160 polls (about 5.5 s of polls under KVM, so the wall clock
governs there; about 51 s under `tcg`; about 5 min under the plugin), the
machine stops as before (`L.smp.17`); the turn's bound is four times that,
40 s (`L.smp.18`, not yet shown by a control). The consultant's verdict is
ledger line 455 of 2026-10-07.

What the late bound costs is availability, and it is a cost the item now
pays rather than a stop: while a processor answers late, its waiter's
processor runs nothing else, since the shootdown turn is a `SpinLock` and
disables preemption, and every other processor needing a shootdown queues in
`take_turn` for up to the 40 s (ASR-8, AoU-4). Nothing is freed and no
permission relied on before every processor has answered, as before. This
does not make the item tolerate host starvation in general: the same
starvation stopped two boot self-checks whose waits are wall-clock bounds
(FX-1011, FX-0882) and ran one boot past its 120 s timeout, each with a
`docs/BACKLOG.md` row.

A program leaving its speculation domain (`speculation::leaving_domain`,
SPECULATION.md §3) waits for one grace period under this bound, and holds
one of eight slots in the set of domains being left for that long, which
each processor answering compares its own last domain with (F-60). A ninth
leave at once yields until a slot is given back, each slot being held for
one grace period; no order among such waiters is promised, so this is a
bound only on what each holder takes, not on a waiter's place. Leaves are rare -- a move between jobs,
a loss of dumpability -- and each answer of a grace period reads the eight
slots once, with interrupts masked.

### 2.2b The filter a program supplies (seccomp, landing S2)

Every system call of every program now passes a function the personality
registers with the core (`trap::filter_system_call`), and from landing S3 that
function may run a program the user wrote -- classic BPF, in ring 0, on the
call's own path. What a filter can do to a call is bounded by the core: the
call goes on, or it fails with an errno the core cuts to 4,095. It cannot
return another value, start a program or choose registers.

**The bound on time.** Linux's, and the verifier's and the chain's enforce it:
a filter is at most 4,096 instructions, every jump goes forward (so it runs at
most its length), and the filters one thread holds may total 32,768
instructions, each counted with four more (`MAX_INSNS_PER_PATH`,
`ferrix_seccomp::fits_path`). So **one call runs at most 32,768 interpreter
steps**. The crate's constant was `1 << 18` in S1, eight times too large; it is
32,768 from the crate's own correction, the one S3 enforces at install, which
refuses a filter that would pass it with `ENOMEM`.

**What a step costs, measured.** The boot reads it (the second `seccomp` line):
the longest program the verifier admits, 4,095 loads of `seccomp_data` and a
return, run 500 times against a call's data, in the dev profile (then with
rustc's crate-local ThinLTO, which the dev profile has not had since
2026-10-15) in QEMU on the development host.

| Architecture (accelerator) | one hook, no filter | one interpreted instruction | 32,768 steps |
|---|---:|---:|---:|
| x86-64 | 17.1 ns | 27.2 ns | 891 us |
| AArch64 (TCG) | 15.0 ns | 25.8 ns | 845 us |
| ARMv7-A (TCG, two processors) | 37.9 ns | 60.2 ns | 1,972 us |

A virtual machine's clock is not a bound, and these are emulated processors, so
the figures are read and not judged; they say the worst case is below two
milliseconds on the slowest machine measured. Chromium's filters run a few dozen
steps for a call.

**What S3's chains cost, measured.** The boot reads, in the guest and in the
dev profile (with crate-local ThinLTO, as above), the two worst chains the
limits allow: 6,554 filters of one instruction (most runs of the interpreter, each with its loop and `Arc`
deref) walked in 401 us a call, and seven filters of 4,096 instructions
(most steps) in 732 us a call, both on x86-64 where a step is 25 ns; and the
release of the 6,554-filter chain, which is a walk of `Drop`s and runs under
no lock but where the last reference goes, 8.1 ms. A process's chain is
released by its last thread or child, and in production the last drop can fall
to the reaper with preemption off: **that is up to 8 ms of masked-preemption
time in the reaper for the worst chain a program can build**, and is stated
here rather than argued small. Every other release (a chain of a few filters,
which is every program in practice) is microseconds. S3 does not bound it
further; a deferred release by the reaper's own work queue would, and is a
BACKLOG row.

**AoU-4.** A program a user supplies may therefore take up to 32,768 steps on
every call it makes, and the hook is written for it: it allocates nothing, takes
no sleeping lock and reads registers only; a thread with no filter pays one
load of the registration, an indirect call and one load of the boot check's probe
word (and, once any thread has held a filter, one look for the running thread). The hook is entered and left with interrupts masked, as the
core's entry holds them (S2's registered body is a load and a store of a flag,
and runs masked). S3's body, which runs a chain, opens interrupts for exactly
the walk of the chain and closes them before it returns, as the dispatcher does
around the call it serves, so the up to two milliseconds above are preemptible
and are never added to the item's masked time. If a later body ran a chain
masked, that time would be added to AoU-4's budget.

**`TSYNC` (S5, 2026-10-14).** A filter installed with
`SECCOMP_FILTER_FLAG_TSYNC` reaches every thread of the process in rounds
(`docs/SECCOMP.md` §3.7); its costs, measured by the `seccomp` boot line on
816efdf58 (`gate.sh` tags `s13fs-x86-4`, `s13fs-a64-4`, `s13fs-a32-4`):

* *The test, under no lock.* Step 2 tests each other thread's chain against
  the caller's by walking the caller's chain: up to 6,554 comparisons a
  thread, so threads × 6,554 a round, preemptible and paid by the calling
  thread alone. One thread against the longest chain costs 7,875 ns on
  x86-64 under KVM, 46,366 ns on AArch64 under TCG and 45,285 ns on
  ARMv7-A under TCG.
* *The holds.* A round takes the process's thread-list lock twice. Step 1
  costs, per thread, the list's `Weak::upgrade`, its `is_gone` test and a
  push into room made before (all in `with_live_threads`), then one thread
  lock and a reference taken; step 3, per
  thread, one thread lock, a pointer comparison or a binary search of the
  tested heads (at most 15 steps for 32,768 of them) and one chain swap.
  Nothing is allocated or freed under either. The boot check times each
  hold among 16 running threads, from the start of the closure
  `with_live_threads` runs under the lock to its end, so the figures leave
  out the listing above and are lower bounds of each hold: the longest of 2 holds was 1,400 ns on
  x86-64 under KVM, 892,800 ns on AArch64 under TCG and 679,136 ns on
  ARMv7-A under TCG (the whole call 14.2 us, 25.4 ms and 29.5 ms). Per
  thread that is 88 ns, 55.8 us and 42.4 us; for `PID_MAX`, 32,768
  threads, 2.9 ms, 1.83 s and 1.39 s a hold; for 512 threads (no reference
  `pids.max` is fixed for a user's session; 512 is the `TasksMax=` of
  `docs/INIT.md`'s getty unit), 45 us, 28.6 ms and 21.7 ms. The emulated
  figures carry TCG's cost and the gate host's load; no figure on Arm
  hardware exists.
* *Who waits.* The lock is a `PreemptSpinLock`: preemption is off on the
  holder's processor and interrupts stay open. It is waited on by the
  process's own `clone(CLONE_THREAD)`, its threads' `attach` and
  `set_strict` (each an O(1) hold of the same lock), a second `TSYNC`, and
  every caller of `Process::threads`. Among those, another process reaches
  it when it sends the process a signal (`signal_taker`), reads
  `/proc/<pid>/task` or a cgroup's `cgroup.threads` (`thread_ids`), or names one
  of its threads through a pid namespace (`pidns`). Another process can
  therefore be made to spin, preemption off on its processor, for one hold:
  the target's thread count × the per-thread figure above.
* *Rounds.* A round is given up only when a thread changed between the two
  looks; one given up for a thread's own filter or strict mode is followed
  by one that answers that thread's id, and the one change that gives a
  round up and lets the next go on is another thread's completed `TSYNC`,
  which lengthens a chain capped at 6,554 filters. So a call makes at most
  6,554 rounds given up for `TSYNC`s, plus one for each thread that changed
  itself, before it answers.

The stated worst case of one hold passes 10 ms: for 512 threads on the
emulated Arm boots, and for `PID_MAX` threads on both. That is **F-72**
(open, `FINDINGS.md` §E), with a BACKLOG row: bound the hold by the
process's thread count, or confirm in batches that drop the lock between
them.
**Syscall User Dispatch (`docs/SECCOMP.md` §13, ledger line 2323).** A
thread that asks for dispatch is watched as a filtered one is, and a kernel
where no thread is watched makes the same loads at a call as before (the
mask and the count are shared, UD9). For a dispatching thread a call adds:
one leaf lock, `Thread::dispatch` (a `crate::sync::SpinLock`, preemption
off, nothing taken inside it, never held across a fault or a signal),
held for a 32-byte copy; and, for a call from outside its range, a one-byte
`copy_from_user` of the selector. That read is the look's new worst case:
**one user page fault**, which may allocate a frame or wait for a file
page's I/O, taken with interrupts open and no lock held, before
`call_entered` (condition 4). It is on the path only of a thread that asked
for dispatch, never on the path every call of every program takes, which
`trap::SyscallFilter`'s contract binds. The `dispatch` boot line measures
the in-range, ALLOW and dispatched costs in ns.

### 2.2c What the cgroup controllers add to the time claim (2026-10-01)

Five costs the controllers put on paths the claim covers, stated with their
bounds, which are *not* constants, so AoU-4 and ASR-8 do not rest on them:

* `charge_cpu` (every tick) and `throttled_until` / `runtime_left` (the arm of
  the next timer) walk the job's slot and every slot above it, under the
  processor's run-queue lock with interrupts off. The cost is the job tree's
  depth, and nothing bounds that but what a program makes (cgroupfs has no
  `cgroup.max.depth`). A deployment that relies on a bound on the scheduler's
  tick should bound the depth of the cgroups it runs programs in.
  `cpu.max.burst` (2026-10-26, L.object.184) adds a constant per slot to each
  of the three walks (one load of what was carried, in `allowance`) and a
  constant to the one caller that starts a period (`carry_bound` and
  `carry`); the depth bound is unchanged. Between `carry_bound`'s store and
  `carry`'s, a charger compares the new period's use with the most that can be
  carried, so the window lets at most one charge's overrun through -- the same
  bound as the overshoot of any period's last charge -- and never throttles a
  task short of its runtime.
* `io.weight` and `io.latency` (2026-10-26, load ring, `fs::blkio`) put a
  disk's requests in a fair queue while any cgroup sets either, one request in
  flight at a time. With neither set, a request pays one load (`SHAPED`).
  While set:
  * under `SHAPES` then `DEFAULTS` (the module's lock order; `TABLE` is never
    held with either, nor a disk's fair lock with any), a request looks up its
    weight and target at each level of its job's chain: depth x log(shapes);
    every `io.weight` or `io.latency` write and every job's end (`forget`)
    scans every shape under `SHAPES` (`reshape`);
  * under the disk's fair lock, choosing the next request is O(waiting), and
    each completion's `wake_all` has every waiter choose again: O(waiting^2)
    a completion. The waiting list is kernel heap charged to no job, one
    entry per task waiting on the disk, never shrunk;
  * the wait is uninterruptible and its length is bounded only by the weights:
    about 10^4 times a sibling's share at each level against a busy sibling,
    more when nested, and up to 2 ms more while the disk is held for another
    group, or behind up to seven urgent requests; a kill is acted on once the
    request has been served. A hold set after a waiter looked wakes it to take
    the hold's end as its deadline.
* `object::oom::throttle` runs
* `object::oom::throttle` runs after a successful fault and after a read of a
  cached file, and does nothing when the job and its ancestors are under their
  `memory.high`: one walk up. When one is over, it reclaims (a scan of every
  file object in the machine, `user::cache::reclaim`), lists the live processes
  to wake `memory.events`' pollers (`process::live`, an allocation) and may
  sleep a millisecond. That is a bounded pause but not a bounded cost, and it
  can fall under a lock the reader holds: the read of a cached file is made
  under its filesystem's lock, which on a shared writable volume is mount-wide.
* `settle_frozen` lists the live processes and walks the job's ancestors on
  every park, leave and move of a frozen process: O(processes x depth).
* A throttled task sleeps to its period's end, woken before then only by a
  wake of the task itself, which every kill, signal and stop is posted with
  (since F-78, 2026-10-16; until then it slept in slices of a millisecond,
  asking at each whether the way back to user mode had anything to do).
* `sched::charge_running` is reachable at will by any program, not only
  through a read of `cpu.stat`: `CLOCK_PROCESS_CPUTIME_ID`, `times()`,
  `getrusage(RUSAGE_SELF)` and a read of `/proc/<pid>/stat` or
  `/proc/<pid>/task/<tid>/stat` call it (since ef-sys-utime, consultant ledger
  2652), so that another thread's time is current. It masks interrupts on the
  caller for the walk of every run queue, takes each queue's lock in turn --
  lock traffic on every processor, the processor of a channel round trip
  included -- and settles each queue's Pending charge up the job tree. Its
  cost is processors x (one lock + the job tree's depth), unbounded in the
  depth as the first bullet says.

None of the first four is on the path of a task in a job with none of the limits set,
which pays one load (`bandwidth_in_use`) and the `over_high` walk.

### 2.2c A channel round trip, measured, with and without a speculation domain

Measured, not bounded, on branch `os-ipc/zircon-trip`, which carries what
`docs/OPAQUE-KERNEL.md` §9.4 lists beside the domain: its `cargo xtask
bench-ipc` times 20,000 round trips of an eight-byte message between two
native processes, each side making one `channel_write_read` (0x1013), which
that branch adds. The figures below were taken at commit 5658e7c0c of that
branch, the domain's code before the review of §9.3b, on x86-64 under KVM on
nazuna, a Zen 5 host, at host loads of 7 to 15, built `--mitigations on`, at
p50. The benchmark keeps its counts in buckets an eighth of a power of two
wide and reports a bucket's floor, so a percentile is good to about 12% and
can read below the exact minimum it also prints (2,866 ns minimum against a
2,789 ns p50, two processors, in a domain):

| | one processor | two processors |
|---|---|---|
| a write, a wait and a read on each side | 13.0 us | 13.0 us |
| `channel_write_read`, the two in no domain | 6.5 us | 7.4 us |
| `channel_write_read`, the two in one speculation domain | 3.0 us | 2.8 us |

The difference between the last two rows is the predictor invalidation at
the two switches a round trip makes. A domain removes it, and it is the one
part of the switch a domain changes (SPECULATION.md §3). The p99 is three to
four times the p50 on a shared host. These are measurements of one
configuration, not a bound.

**From step 3 on (OPAQUE-KERNEL.md §9.8, 3a and 3b), a figure runs with the
vector-state contract.** A task switched away blocked in `channel_write_read`,
`object_wait_one` or `port_wait` keeps only `MXCSR` and the x87 control word
and is given the initial vector state back, and the switch reads no `FS` base
MSR. Every round-trip figure from that commit on is of that configuration,
and says so beside it. Its first, with the exact `bench-ipc` (sorted samples,
one pinned processor, `--alternate` turn about), x86-64 under KVM on nazuna,
one processor, `--mitigations on`, in one speculation domain: `domain-call`
p50 2,287 ns against 2,427 ns without step 3, the median of five rounds,
ratio 0.942 (`~/.local/share/ferrix/logs/queue/po7-ipcB-s3r-bench-1.log` on
nazuna, on step 2f; OPAQUE-KERNEL.md §9.9).

Two decisions the round trip's wakes defer are bounded, though no check
times them (L.sched.7). A wake made inside a system call asks for no timer:
the decision it wants is made when the call ends (`sched::call_left`), at
the next `preempt_enable` that brings the count to zero, or at the next
interrupt's exit, whichever comes first, and the running task's slice timer
is still armed. A `Wake::Sync` waker that does not block after all shares
its processor with the task it woke until the next decision, which the
woken task's arrival arms the timer for at most one slice away: the woken
task waits at most one slice, inside H.SCHED.2's bound of one slice plus
the timer overruns served.

Since F-69 (L.sched.71, L.sched.72), one more span decides nothing until
it ends: a wait's last look. A wait raises the preemption count before it
sets its task blocked and lowers it once the look is over, so that no
switch can take the task off its run queue inside the look. An interrupt
that asks for a decision inside the span is still taken; only the
decision waits, until the span ends:
* on a look that finds its condition, the decision is made at the
  lowering;
* on a look that blocks, the span ends inside the switch's own interrupt
  mask (`block_ending_hold`, F-69's cheaper hold), and the switch is the
  decision. A request left set reaches this processor's next way out
  (`call_left` at count zero, or an interrupt's exit), as it did across
  `block` before F-69, and is decided there again.

L.sched.7's deferral is unchanged. Since F-77 (2026-10-16) the
single-queue wait raises the count before it lists the task, so the span
also holds the listing: the waiter list's lock, one fallible push and the
deadline's store, with `set_state` made under that lock. The list's lock
masks interrupts, and its masked span now holds `set_state` too: one swap
and `quota::adjust`'s lock-free walk up the job tree, bounded by the tree's
depth, as under the run-queue lock where `wake_at_home` makes it.
`wait_on_any` raises it before `BLOCKED` and its listings, which the span
now holds, one lock and one push a queue.

The span holds:
* the listing, under the list's lock, for the single-queue wait and for
  `wait_on_any`;
* `set_state`;
* the fence, made only for a trusting wait;
* one call of the wait's `ready`;
* for the receive half's park, `Endpoint::park`'s inbox lock and one load
  of the task's `END` bit.

Its worst case is `wait_on_any`'s look for `poll`, `select` and
`epoll_wait`, which asks each watched file once. That is one `poll` per
watched descriptor, each under the file's own spin locks, which already
held the count up for most of the look before this change. The bound is
linear in the number of descriptors a program watches, as that look
always was.

The one `poll` with more in it is the console's. Its line discipline can
echo to the UART synchronously and send a signal to the foreground group
(`fs/terminal.rs` `pump`). Inside the span `console::emit` takes its
synchronous path (`may_block` is false), where before it could wait for
room in the ring, a nested wait inside a wait's look.

No `ready` may block, and the audit of every `ready` and every reachable
`poll` found none that takes a `SleepLock`, waits for memory, touches user
memory or nests a wait (os07-stall's audit of 2026-10-08). A `ready` that
parked would stop the machine with FX-0503.

So the deferral stays inside L.sched.7's bound, delayed by at most one
look.

The timer's skipped arm (`timer::after`, L.sched.5) adds no lateness: what
it keeps is the clock read after the hardware was armed plus the delay, an
upper bound on the interrupt, and a request is skipped only when that bound
is no later than its own deadline. The one lateness left is the hardware's,
a delay shorter than one timer tick armed as one tick, which every arm has.

### 2.2d btrfs

No time bound is claimed for the btrfs crates either, and their time is
spent inside the load's calls, under the load's locks (CLAIM.md §3.1 (c)).
What bounds the work in them:

* **A lookup** descends at most eight levels (`MAX_LEVEL` 7), each a node
  read, a CRC-32C over the node, and a binary search; a damaged copy costs
  one more read per copy the chunk keeps. **A walk** is linear in the keys
  it visits, which ascend strictly. **A compressed extent** expands into at
  most 128 KiB.
* **A commit** settles in at most 64 passes, each linear in what the
  transaction changed, then writes each changed node to each of its copies,
  flushes, and writes the superblocks, the primary made durable by a second
  flush or a FUA write. How long a flush takes is the device's, and nothing
  in the item bounds it.
* **Opening a volume for writing** reads the chunk, root and block-group
  trees and the free-space tree, and replays whatever log the last mount
  left, unmeasured on a full volume (`docs/BACKLOG.md`).
* **Interrupts masked.** Each map insert of the write path runs in a
  reserved section (§1.8), so this processor's interrupts are masked for
  the section's entry -- topping the reserve up to 16 objects of each size
  class when a section before it drew on it -- and for one insert, which
  makes at most height + 2 nodes of at most 2 KiB each. A commit makes many
  such inserts, each its own window, all in task context under the volume's
  sleeping lock; none waits. This adds to the masked windows AoU-4 budgets.
* **Clean nodes given back.** Each hold of a volume's lock by a reclaim
  (`WriteVolume::drop_clean`) drops at most 64 nodes (`DROP_BATCH`), each a
  remove from the map and the frees of its lists, and the lock is taken only
  if it is free: a reclaim never waits for an operation, which may itself be
  allocating. The shrinker asks each writable mount once per reclaim, so one
  reclaim drops at most 64 nodes a mount. The hold is the volume's sleeping
  lock: it can be preempted, and nothing is masked across it but each
  free's own window in the heap, so no worst hold is measured for it
  (the consultant's ruling, ledger line 5011). The trim at each hold
  (`WriteVolume::trim_clean`) drops what the operations since the last
  overshot `CLEAN_NODES` by: at most what they loaded, each node once, paid
  for by the read that loaded it. A place in the queue of loads is skipped
  in O(1) when its node has left; the queue is closed up, with no
  allocation, when it holds more stale places than live ones.
* **A reclaim that frees heap and no frame.** The callers that retry on a
  reclaim that gave anything: `fs::pages`' fill and write, at most
  `RECLAIMS` (8) times each; `memory.reclaim`'s rounds, which count the
  bytes given towards what was asked; and the machine's fault path
  (`oom::out_of_memory`), which retries the fault while a reclaim gave
  anything. A freed node's list larger than 2 KiB gives its pages back at
  once, and a slab page goes when its last object does (stage 12's check
  saw 475 KB of nodes free 124 frames), but a round could free heap and no
  frame; the retries still end, since each gives up at least one node of a
  cache that only operations refill, as the dentry cache's do.

### 2.2e The IOMMU's bridge table (`iommu::BRIDGES`)

A spin lock over the bridges PCI enumeration found, written only at stage
10 (`iommu::learn_bridge`, one push per bridge) and read from then on. It is
a leaf: nothing is taken under it. The longest hold is a function's first
domain (`iommu::pc::vtd_unit_for`, under the device node's domain lock): for
each of the unit's kept DMAR scopes, a path of at most 124 hops each
matched against every bridge, and then up to 256 steps up the bus numbers,
each a pass over the bridges -- at most scopes × (hops + 256) × bridges
comparisons, a few thousand on any machine Ferrix boots, with no
allocation and no wait. Placement at boot (`iommu::discover`) holds it the
same way once per function.

### 2.2e2 Core quarantine's walks (`docs/CORE-QUARANTINE.md`)

Taking a processor out moves its tasks one at a time
(`sched::move_one_off`), each move under the two run queues' locks taken
lower first **with interrupts masked**. One move is not one detach and one
insert: it first looks for a candidate on the parking processor's queue
(`steal_candidate`, a walk of that queue for a task allowed on the
receiver), and failing that for a movable sleeper
(`take_movable_sleeper`, a walk of the sleeper timeline from its latest
entry back), then detaches it and inserts it on the receiver. So one hold
is bounded by one queue walk and one timeline walk of the parking
processor -- both bounded by the tasks homed there, each a task's own slot
-- plus one insert. The walk repeats, one hold at a time, until nothing
moves. Since K10 the sleeper timeline holds timer objects' arms too, and a
move with no task left takes one (`take_timer_arm`, `move_one_off`): so one
hold is **O(tasks + arms)** homed on the parking processor, every entry its
owner's slot, an arm's made with its timer and charged to its job. Stage 9's
`timer` line reports the hold after moving 260 arms, the check's figure at
that count on that boot.

**Measured** (ledger 4932 (B4)): `/proc/ferrix-service`'s `move-hold-max-ns`
is the longest such hold since boot. In `test-quarantine` -- four
CPU-bound loops, 24 readers blocked on pipes, then fifty times processors
1 to 3 out and back -- it read 3.0 to 31.2 µs across fourteen runs under
KVM on nazuna (`-smp 4` and `-smp 2`, negative controls included); one
run with debugging prints inside the hold, since removed, read 1 ms. That is the interval interrupts stay masked on the two
processors for one move; it grows with the number of tasks homed on the
parking processor, which the job quotas bound.

The retarget after the park walks at most the 64 message vectors once,
each a single entry store and an invalidation waited for, with no spin
lock held across the wait (the vectors' routes are copied out first). Both
run in the asking task, under the service's sleeping lock, never in an
interrupt; the park itself runs in the idle task with interrupts on.

### 2.2e3 The RAM scrubber's batch (`docs/RAM-SCRUBBER.md`)

`MEMORY_SCRUB` tests at most 64 free frames a call. One batch runs at a
time machine-wide: a try-flag (`BUSY`, an atomic swap), and a second caller
is answered `SHOULD_WAIT` at once, never made to wait. A call walks the
frames from its cursor and stops at its budget, at the first claim refused
for the watermark, at a full retired set, or when it has **looked at every
managed frame once**: so one call may look at up to every managed frame,
each look one `FRAMES` hold of `O(MAX_ORDER)` -- the free test, the
watermark, the look for another free block of its order (the first two
entries of each list of that order or above), and for a frame taken, the
detach -- and a frame tested is released in one more such hold. No spin lock
is held across a frame's test. One frame's test is four passes, each 512
word stores that read nothing, an eviction of every line (64 lines of 64
bytes on x86-64, `clflush` then `mfence`; `DC CIVAC` then `DSB SY` on
AArch64) and 512 word reads: 2048 stores, 256 evictions and 2048 reads,
twice over for a frame that fails once. On x86-64 interrupts are masked for
one line's eight `movnti`s at a time, never longer. Between those holds the
calling task holds no lock that raises its preemption count, so the timer's
interrupt preempts it on its way out (`sched::preempt_on_irq_exit`, the
kernel's preemption point, `sched/mod.rs` "Where preemption happens"): a
call delays other tasks, it does not block them. So a call's worst case is
64 frames' tests (128 for frames all failing once) plus one look at each
managed frame, and the allocator waits at most one look, one claim or one
release. The pace is `memscrub`'s (`period`, `idle`, `batch` in its unit's
configuration), and it calls only while the machine has been idle the share
it asks.

### 2.2f Device memory types (`user::memory_type::CLAIMS`)

A spin lock over the physical ranges user mappings of device memory hold,
each with its memory type (device, write-combining or cached) and a count
of the mappings holding it, so that no page is mapped with two types
(L.user.109). It is a leaf: taken under an address space's lock by
`map_device` and `map_window`, and on its own when a mapping's hold drops
after its unmap's shootdown; nothing is taken under it.

**The bound, which ring 3 cannot raise.** There is one entry per distinct
range and type, counted, never one per mapping, and the range is not the
program's to choose: an I/O mapping holds its whole aperture, and a
render node's window holds its whole blob whatever part of it an `mmap`
asked for. Live blobs are disjoint whole pages of the device's
host-visible window and stay placed while anything maps them. So the
entries are at most the whole-page apertures stage 10 minted plus the
pages of the host-visible windows -- fixed by the machine's hardware. Any
number of processes mapping any number of times raise counts, not
entries. A hold is one pass over the entries comparing two bounds each,
and at most one fallible push (`fallible::try_push`, `NO_MEMORY` to the
caller); a drop is one pass and, at a count of zero, a `swap_remove`.
There is no wait under it. Stage 9 checks that mapping a window again,
whole or one page of it, adds no entry.

**A residual.** The hold orders translations, not caches: after the last
cached mapping of device pages goes, dirty lines may be written back
after a later write-combining or uncached mapping wrote those pages. No
two types are mapped at once, so the effect is stale data over the
device's own memory, not a machine-wide one (VULNERABILITY-ANALYSIS
T.DMA path 7). A flush when a cached hold is released would close it.

**The lent framebuffer's read-back (`ferrix.efifb` only).** The kernel's
own panic window is write-combining from its first map on x86-64
(L.x86_64.176), so lending the firmware framebuffer
(`discovery::firmware`) changes no type: `window_combining` reads the
window's leaves back, one table walk per page, at most
`FRAMEBUFFER_WINDOW_SIZE` / 4 KiB of them, under no lock -- safe only
because the kernel's upper-half intermediate tables are never freed, so a
walk cannot meet a table given back under it -- and no shootdown follows. It runs once per boot, at stage 10, before
any program, and only under the option; the reference configuration never
reaches it (stage 9's check calls it on every x86-64 boot, twice). Then one
hold, kept for good, adds one entry here. At the window's first map, on
every x86-64 boot with a framebuffer, `flush_window` flushes each cache
line of the window once (8 MiB at 1920x1080 is 131,072 lines), before any
other processor runs.

### 2.2g The pin quarantine's lock (`object::pin::QUARANTINE`)

A spin lock over the list of quarantined pins and the pages raised pin
budgets hold of the ceiling. Since NVIDIA's N0f it is also the lock every
device's pin budget and its three counts -- `live`, `quarantined`, `kept`,
kept on the device's domain -- are read and changed under
(`L.object.118`–`120`). It is a leaf: nothing is mapped, unpinned,
allocated, waited for or locked under it. A pin's reservation
(`object::pin::reserve`) and its give-back, a closed pin's move to `kept`,
a release's count per entry and `device_set_limit`'s test and store are each
a handful of loads and stores under it, with no walk: the pin path no
longer walks the quarantine list to count a device's pages, as the cap did
before. What still walks the list is the release, once, to take a device's
entries off it -- a pass over every quarantined pin on the machine, which
the budgets bound at twice each device's budget in pages, with no
allocation; the unpins and the frames' release come after the lock is
dropped. A quarantined pin's own record is allocated with the pin, outside
the lock (finding F-23), so a death allocates nothing. The close's and the
release's test of each page for a retired frame (`L.object.262`,
`docs/MACHINE-CHECK-DRIVER.md` §2.1) is one hold of the allocator's
`FRAMES` per page, outside this lock, bounded by the pin's pages, beside
the `disown_frame` and `release_frame` holds those paths already make; a
retired page skips the fold's flush and read.

**The Intel integrated GPU's budget** (`L.object.194`-`196`; the
consultant's K3 (3), ledger 2352). Counted at stage 10 with the ceiling,
from the frames the allocator manages, `U`, and the watermark, `W`
(`mm::watermark`, `U / 128` held between 256 and 8192 frames):

    B = min(INTEL_GPU_CAP_PAGES, (U - W) / 4),   INTEL_GPU_CAP_PAGES = 4 GiB / 4 KiB

so the pages its pins hold -- live, quarantined and kept, at most `2B` by
the rules above -- are at most `(U - W) / 2`, half the RAM above the
watermark, and at most 8 GiB. On the N150 box's 16 GB (about 4 M frames
managed, so `W` = 8192) `B` comes to about 3.8 GiB, just under the cap,
by what firmware reserves; on the x86-64 test boot's QEMU guest, whose
allocator manages 110,665 frames with `W` = 864, it is 27,450 pages.
It is set on the GPU's domain under this lock as the domain is made, before
any pin can be counted against another budget, and it also bounds what
`device_set_limit` may set: nothing of the ceiling is held for it. A pin past
`B` is `LIMIT_REACHED` (`ENOSPC`), one past `2B` `QUARANTINE_FULL`
(`EDQUOT`), each with nothing pinned or counted: the same test and store
under the lock as any device's, with no walk.

**Lock order: a node's domain lock, then this one** (ledger 2356 (1)).
`DeviceNode::domain` gives the Intel GPU its budget while it holds the
node's `domain` lock, so that no pin can be counted against another budget
before it: that takes this lock inside the node's. Nothing takes them the
other way. None of the twelve `QUARANTINE.lock()` sites (eleven in
`object/pin.rs`, one in its check) calls `DeviceNode::domain` or
`domain_made`, or takes any lock, while it holds this one:
`budget_of` and `quarantine_release` read `domain_made` before they lock,
and `release` unpins and frees after it drops the lock. This lock stays a
leaf below the node's.

**What its pins are charged to** (ledger 2356, ruling 3). A pin holds a
VMO's frames. Each frame is charged to the job that committed it, at first
touch (`mm::allocate_user_frame`), and the pin does not move the charge. The
driver's own GEM objects are therefore charged to the driver's job. A
dmabuf the driver imports and pins, whose VMO another client or driver
committed, stays charged to that job, and its pages still count against the
GPU's `B` and `2B`. K7 (userptr, client pages pinned by the driver)
reopens this.

### 2.2h A device's configuration lock (`DeviceNode::config`)

One interrupt-masking spin lock per device node, held across every write of
a published PCI function's configuration space (`L.object.117`): bus
mastering's read-modify-write of the command register, an MSI mint's
`INTx` off and its message (`Msi::program`: at most seven accesses), an MSI
vector's mask (one read and one write, from an interrupt handler), MSI-X's
enable and function mask (a read and a write), a driver's
`device_config_write` (one write), `verify_config`'s read-back -- the
command register, at most twelve BAR dwords and, with MSI, five more reads --
and a refusal's (a read and a write of the command register).
It masks interrupts because an MSI vector is masked from interrupt handlers.
It is a leaf: nothing is mapped, allocated, waited for or locked under it.
The function's configuration space is mapped once, before the lock is first
taken, and kept; an MSI mint takes it inside the vector's own `minted` lock,
which is the order (`minted`, then `config`). So the longest hold is about
twenty uncached configuration accesses, a few microseconds on any machine
Ferrix boots, with interrupts masked on the holding processor; it adds to the
masked windows AoU-4 budgets.

What the window keeps per node is made with the node at stage 10 and never
grows: the allowlist, one bit per byte of the 4 KiB (512 bytes, and 128 more
naming up to 32 capabilities), and the record of refusals printed, one bit
per dword (128 bytes), which `device_config_write` reads and sets only under
the lock and prints from after it is dropped. A refused write allocates
nothing.

### 2.2i A VT-d unit's invalidation queue (`iommu::vtd::Unit::submit`)

Since NVIDIA's N0g every VT-d invalidation goes through the unit's
invalidation queue (`L.iommu.47`): one descriptor and a fenced wait
descriptor, written into the unit's queue frame, cleaned to memory on a unit
whose walk does not snoop, then a write of the tail register, and a wait for
the wait descriptor's status word to read this submission's sequence
number. Memory: three 4 KiB kernel frames per unit -- the root table, the
queue (256 descriptors of 16 bytes) and the status word's frame -- taken
once at stage 10's bring-up through `vtd::table` and never given back, and
on a unit that remaps interrupts a fourth, its interrupt remapping table
(256 entries of 16 bytes). No domain maps them. A submission allocates
nothing, nor does writing an interrupt entry: its index is its vector's
slot among the sixty-four the architecture hands out, taken by the existing
compare-and-swap on `TAKEN`, so remapping needs no allocator and no lock of
its own, and an entry, like its vector, is never given back.

Time: a submission is held inside the unit's `commands` gate (`gate.rs`), a
gate and not a lock, entered with interrupts on wherever the caller may
block, so the wait gives up the processor between looks as the register
wait it replaces did. The hold is two descriptor writes, their clean, one
register write, and the wait, bounded by the unit's patience, 100 ms. The
order with a domain's `changing` gate is unchanged: `changing`, then
`commands`, never the reverse. An MSI or MSI-X mint enters `commands` under
its device's `minted` lock, to write the vector's interrupt entry and wait
for its invalidation: there the gate spins with its deadline, the unit's
patience, with interrupts masked on that processor where `minted` is an
`IrqSpinLock` -- a hold bounded by one entry write, its clean and one
invalidation, at stage 10 and when a driver first asks for a vector, never
per interrupt. The console's I/O APIC line takes its `CONSOLE_INPUT` lock
twice at bring-up, once to mask it and once to write its remappable entry,
and the entry and its invalidation are made between the two, never under
it. The check vector 0xFC's handler only counts and acknowledges.

A fault take (`iommu::vtd::Unit::take_fault`, under the unit's `taken`
lock, an `IrqSpinLock`) reads the unit's fault recording registers from the
one `FSTS.FRI` names round all of them (`L.iommu.64`): at most
`CAP.NFR` + 1 = 256 records, four register reads each, with interrupts
masked on that processor; the N150's units and QEMU's have one record, so
the hold is what it was. The end-of-boot audit's 256 takes a unit bound how
often it is entered. Protected memory regions, where a unit has them, are
turned off once at bring-up with a wait bounded by the unit's patience,
100 ms (`L.iommu.68`).

A failed invalidation -- the status not written within the patience, or
`IQE`, `ICE` or `ITE` seen -- answers an error and its caller releases
nothing (`L.iommu.48`), so memory the unit may still reach stays held for
good and counted in the device's `kept`. After `IQE` or `ITE` the unit is
marked failed: every later invalidation on it fails at once, without
entering the gate or touching the queue, so a broken unit costs nothing
more than holding what its domains held, and the boot's fault audit fails
on it (FX-1007). A completion error (`ICE`) is cleared and counted as it is
taken, so it fails one invalidation and never every later one; queue errors
firmware left are cleared at bring-up, or the unit is refused. Check R7 makes
one invalidation fail on purpose with a
patience of its own, 2 ms, rather than spend the unit's 100 ms of every
boot on an answer known in advance.

### 2.2j The way back to user mode and a process's task list (`sched::work`)

Every return to ring 3 makes one masked look at the running task's
pending-work word (`L.sched.30`): the running task's run-queue lock, held for
one load, and, only when a bit is set, one `Acquire` read-modify-write to
clear `STOP` and `SIGNAL`. The personality's `needs_attention`, with its two
references and two locks, runs only after a set bit -- or, with the
self-checks on, at a clear word too (`L.sched.33`), which is the cost every
return paid before 2c. So the way out's span shrinks only in a boot run with
`ferrix.checks=skip`; the default boot keeps the old cost and the check. And
no saving is claimed for 2c until 2a lands: `look` still takes the run
queue's lock to find the running task, which costs about what the two
references it replaced did.

The core's end (`object::process::Process::end_record`, `L.sched.35`) and
every walk that posts a bit to a process's tasks (`post_to_tasks`) allocate
nothing: the tasks are taken out of the list eight at a time onto the
walker's stack, under the list's interrupt-masking lock, posted to there, and
woken and released after it. A walk that finds the list changed since its
last batch starts again from the top, so its length is bounded by the
number of starts the process makes while it is walked. That number is
bounded too: a start lists a task of the ending process itself, made by a
thread of that process, and every such thread has `END` posted by the walk
or, listed after it, by its own start, so it leaves at its next way back to
user mode instead of starting more; and a start that reads the end already
recorded refuses (`start_thread`). Listing a task
(`list_task`) is the one allocation, `fallible::try_push` before the task
can run, and a start whose task cannot be listed fails before anything runs
(F-23).

### 2.2k The chardev core's tables (`interfaces::chardev`, load ring)

NVIDIA's N1e forwarding core (`docs/NVIDIA.md` §4.4) is in the `load`
ring, outside the item; the item gains only its call numbers and their
`SERVED` rows (eleven, the last K5's `chardev_dmabuf_fence`). Its bounds are written here because the consultant made them
a condition of landing it (ledger 294, N10). They hold on every image, and
the core does nothing on any image but `run-nvidia`'s: a control is made only
for a device devmgr has handed over isolated.

Memory. A control is made by `chardev_control_create`, one per device
(`CLAIMS`), and everything it will hold is reserved then: the request table,
a list of at most `MAX_OUTSTANDING`, 256, requests sorted by id, and the
queue of messages for the driver, both `try_reserve_exact` for 256 entries,
and the control itself through `fallible::try_arc`; a refusal is
`NO_MEMORY` with nothing kept. Each open of a node reserves one more queue
slot for its release (`hold_release`, `ENOMEM` on failure), so queuing a
release allocates nothing and cannot fail (N8). A request is one fallible
allocation (`ENOMEM`); the 257th outstanding request is `EBUSY`.

**The queue's bound (F-63, closed 2026-10-05).** A request leaves the
table when it is answered or abandoned, which may be before the control's
task has written it to the driver, so the table's count alone does not
bound the queue. The control counts the requests in its queue (`queued`),
and admission refuses `EBUSY` while either count is at 256. An abandoned
request still queued is taken out of the queue at once (a search of at most
256 requests and the releases held, under the lock), and the task skips a
request answered or abandoned before its turn. So the queue holds at most
256 requests and one release per open file, the room reserved for it, and
its `push_back` never allocates. Stage 10's chardev check drives a driver
that reads nothing through rounds of requests abandoned, and answered
before their turn, and requires the bound; its controls are in F-63.
The global lists are bounded by what they list: `STARTING` and
`CONTROLS` hold one entry per control, at most one per device, and
`PUBLISHED` one per published minor, unique system-wide and at most 256
(minors 0 to 255, at most eight a HELLO). A copy's bounce buffer is one
fallible heap allocation of at most 4 KiB per call, never kernel stack.

Locks and time. Nothing is copied, waited for or mapped under a lock of the
core, and no lock of the core is taken under another. The one lock taken
beneath them is the heap's, an interrupt-masking spin lock, through the
fallible allocations named here: a request's record and an open's
reservation under the control's `state`, and the lists' room under
`PUBLISHED`, `CONTROLS` and `STARTING`.

* A control's `state`: a request's admission (the count, the id, one
  allocation, two pushes into reserved room), a reply's or an
  abandonment's lookup by binary search over at most 256 ids, and its
  removal, which moves at most 255 pointers; an abandonment's search of the
  queue, at most 256 requests and the releases held; a release's push; an
  open's reservation, which may allocate.
* A request's `inner`: a handful of loads and stores (`alive`, `answer`,
  the count of copies in flight).
* `CONTROLS`: a reply's or copy's search for the control whose driver end
  the handle names, one pointer comparison per live control.
* `PUBLISHED`: a HELLO's uniqueness test, at most 8 by 256 comparisons, and
  an open's lookup of its minor, at most 256.

No copy runs under a lock. A copy call moves at most 1 MiB, 256 chunks of
4 KiB, through the bounce buffer; between chunks it takes the request's
lock to read that the request is still alive and unanswered, and drops it
before the next chunk. The copies are plain user accesses: `main` has no
fault a ring-3 driver serves, so a copy cannot wait on `nvrm`. When fault
windows land the copies must switch to the mode that refuses a window
(ledger 294's N5, a `docs/BACKLOG.md` row).

Waiting. A client's open or ioctl sleeps until its driver answers,
with no deadline, as a call to any ring-3 driver does; a signal ends the
wait with `EINTR`, after which the request is dead and its client waits out
at most one chunk of a copy already in flight (N4, the drain), and the same
drain follows an answer (L1). A release does not wait: it is
queued and the client goes on. These are waits on a driver, not work of the
item, and no bound is claimed for them. The driver's HELLO is waited for at
most 10 s by the control's own task, never by a client or the boot.

**A dmabuf's fence slot (K5, `docs/INTEL-GPU.md` §5; the consultant's K5
(4), ledger 2352).** Each dmabuf has one slot, `Dmabuf::fence`: its
serving driver's latest queued GPU access of any kind to the buffer, reads
included, so the driver sets it for reads as well as writes (ledger 2360).
It is an
`Option<Arc<SyncFile>>` under a spin lock of its own. It is a leaf. It is
held for one `replace` (`chardev_dmabuf_fence`) or one `clone` (an export),
a few loads and stores, and no other lock is taken, nothing allocated and
nothing waited for under it. The fence a `replace` gives up is dropped after
the lock is released, because a fence's drop takes its control's `syncs`
table. Its memory is one pointer a dmabuf. The fence it holds is one of the
control's own, made by `sync::make` and counted against `MAX_SYNC_FILES` and
`MAX_WATCHED` as any fence, and freed with the last of the slot and the
descriptors that hold it. An export allocates one descriptor, and an empty
slot's export also makes one signalled fence (two fallible allocations,
`ENOMEM`). An import allocates a request as an ioctl does, and its client
waits for the driver's answer as for an ioctl (above). No wait on the fence
itself is made by the kernel, by the importing program's call, or by any
other program.

### 2.2l A tmpfs inode's locks (`ferrix_vfs::tmpfs::Node`, load ring, F-70)

Two locks per inode since 2026-10-10, taken in one order: a regular file's
`FileIo::io`, a `SleepLock` over the scheduler's parker (`SchedParker`, which
the kernel's `VmoStorage::parker` hands every tmpfs it makes), then the inode's
`state`, the crate's preemption-holding spin lock, then the VMO's own locks
under it. `io` is never taken under `state` or under any spin lock -- the
`SleepLock`'s `may_park` stops a debug kernel that tries -- and nothing a VMO
or a pager does re-enters a tmpfs inode's `state`. `state` covers words and
maps only: the length, seals, times, owner and a directory's names; what
`stat` reads of the store under it, the committed page count, is a VMO's
spin-locked count, never a sleep. A read's fill, a write's frames, a job's
`memory.high` throttle and a truncation's decommit and TLB shootdown all run
under `io` alone, so a holder of `state` never blocks (FX-0503 stops the
machine if one does) and is never switched out, and a waiter for it waits
for a few map operations. The callers of a tmpfs file's `read_at`,
`write_at` and `set_len` -- the system calls, the exec loader, `sendfile`
and `splice`, memfd and System V shared memory -- hold no spin lock when
they call, as they already had to for a file on btrfs.

Before, `state` was a plain ticket lock held across all of that work. A
reader throttled at `memory.high` slept holding it (F-70), and with Steam's
eighty staging threads listing and `stat`-ing one directory the holders and
waiters switched out mid-turn kept all four processors spinning in
`metadata` for as long as Steam ran (docs/STEAM.md §7; the same convoy
875b66f3b took out of the rest of `ferrix-vfs` on 2026-10-03).

**The dmabufs (N3b, ledgers 316 and 726).** A control's `dmabufs` table
holds one entry per live dmabuf it made, at most `MAX_DMABUFS`, 4096; the
4097th install is `LIMIT_REACHED`, and stage 10's check makes 4096 through
the product's `find_or_make` and requires the refusal. Making one reserves
its table entry and its release's queue slot (`hold_release`) before the
object exists, so its drop allocates nothing. Under the table's spin lock:
an install's scan for its cookie and the gone test (at most 4096 entries),
a drop's `retain` (at most 4096), and the self-check's `alive` count (at
most 4096); nothing is copied, waited for or mapped under it, and the one
lock taken beneath it is the control's `state` (an install's
`hold_release`, a drop queueing its release before it lets the table go);
`state` is never held while the table's lock is taken. `finish` takes the table's lock
once, empty-handed, after storing gone. The render numbers a chardev
driver is lent sit in `RENDERS` (one per control, so at most one per
device) and the render core's `LENT` (the same count), each walked under
its own lock at publish, unpublish and `/dev/dri`'s listing; `LENT` is
taken under `RENDERS` and never the other way. A dmabuf's install and
resolve each count as a copy of their request, so a program's call does
not return while one runs (N4).

**The fences (N3b sync, ledgers 647 and 725).** A control's `syncs` table
holds one entry per unsignalled fence it made, at most `MAX_SYNC_FILES`,
4096 (`LIMIT_REACHED` past it; stage 10 makes 4096 through the product's
`make` and requires the refusal). The `syncfiles` thread's `WATCHED` list
holds each fence until it is signalled or dropped, at most `MAX_WATCHED`,
16384, across all controls: an install that would pass it first prunes the
list of signalled and dropped fences, then is refused `LIMIT_REACHED`.
Under `WATCHED`'s spin lock: `watch`'s prune and push (at most 16384, one
push into room reserved under the same lock), and a look of the thread
(`pass`), which walks the list once, at most 16384 entries, keeping the
unsignalled ones, moving at most 32 fences past their deadline into a
fixed array, and allocates nothing; their signals run after the lock is
let go, and a full array has the thread look again at once. A fence whose
last holder went during the walk drops under `WATCHED`, taking its
control's `syncs` lock: `syncs` is never held while `WATCHED` is taken.
Under `syncs`: `make`'s scan (at most 4096) and push into reserved room,
the gone test, a signal's or the thread's take (at most 4096), a drop's
`retain` (at most 4096). `control_gone` takes the table out under the lock
and signals each fence after it, with no allocation. A fence's own lock
guards a status word. A program waits on a fence through `poll` with the
deadline the fence carries, at most `SYNC_DEADLINE_MAX_MS`.

### 2.2m The pid table's lock (`object::process::TABLE`)

A spin lock over the map from number to process. `allocate`, `name`,
`release`, `release_naming` and `find` are one lookup, insert or removal
in the map. Three things walk it whole, each at most `PID_MAX` (32768)
entries: `numbers_naming`; the gathering of `live` and `listed`, whose
list of strong references is collected fallibly under the lock (an
`AllocError` refuses the whole listing) and whose references are dropped
after the lock is let go; and, since 2026-10-12, `unlist`, which a reap
runs once for the reaped process, clearing the `listed` flag of every
entry naming it and allocating nothing (`L.object.181`). Nothing is
waited for or locked under it.

### 2.2n Reclaim of a writable mount and the cache totals (2026-10-15)

Bounds of the locks the writable mount's reclaim adds (`L.object.188-190`):

* `Vmo::commit_and_write` and `Vmo::zero_from` hold an object's pages lock
  for one lookup, at most one frame allocation and zeroing, and one copy of
  at most a page; `Vmo::take_clean_range` adds two atomic loads to
  `take_range` under the same lock.
* `user::vmo`'s `RECLAIM_HOOK` is a leaf spin lock, held to copy one
  `Option` out, once per object chunk a reclaim takes, never while the hook
  runs. Only stage 12's check arms it, and the boot stops (FX-0908) if it is
  still armed after.
* The btrfs glue's `Source::reclaim_clean` (load) runs a `retain` over the
  pages picked (at most `CHUNK`) with `Still::holds`, a linear scan of the
  file's busy ranges, under its `dirty` and then `still` spin locks: O(picked
  x writers of that file at once), each step bounded. It calls the take with
  neither held.
* `user::cache`'s `HAND` (2026-10-15) is a leaf spin lock held to copy or
  replace one `Option` of a `Weak` and a page index, twice a reclaim; the
  hand's object is found in the list of live objects with no lock held,
  O(objects), the cost the list itself already has. The `Weak` it replaces
  is dropped after the lock.
* `user::cache::totals` (2026-11-12, `L.user.239`-`241`, `docs/RSS-COUNTS.md`
  §9) takes no lock and walks no list: it sums four relaxed loads from the
  early counts and from each processor's record, O(processors) per read of
  `/proc/meminfo`, nothing allocated. What moves those counts is a cache
  object's `Share`, settled in `PagesGuard`'s drop with the pages lock still
  held: one comparison, and on a change up to three relaxed `fetch_add`s on
  the running processor's record, O(1), no allocation, never failing. The
  walk it replaced (O(objects), a pages lock each) is check code only now
  (`user::cache_kept_check::walked_totals`).
* `Vmo::dirty_changed` takes the object's pages lock once, for one atomic
  load of its source's dirty count. The btrfs glue's `DirtySet` guard calls
  it as it drops, after storing the set's new length (still under the set's
  lock) and letting the set go: so it runs with none of the file's spin
  locks held -- never under the dirty set's lock or `still` -- though it may
  under the volume's sleeping lock, as `write_runs`' reads of the cache
  already do; and no dirty set's lock is taken under a pages lock, the core
  reading the stored length instead.
* `Shared::give_way` and `Node::hold_still` (load) wait with no lock held:
  parked on the mount's `Parking` when it has one, and spinning without one
  (no memory for it at mount), which then needs the waiting task to be
  preempted in task context for the writeback or reclaim it waits for to run.

### 2.2o The pstore region's write-back and its boot check (`console::pstore`, PM3)

`docs/POSTMORTEM.md` §3. The panic path's write-back (`L.console.44`) runs
once, in the first report, after `console::drain` and before the screen,
with the other processors already asked to stop; it takes no lock and
allocates nothing. Its time is bounded by the hardware:

* **x86-64**: `clflush` by address over the region alone and one `mfence`
  (`clean_for_walker`, the IOMMU's own): 16 448 at the 64-byte line
  `CPUID` reports. Not `wbinvd`, which §3.6 of the design had: it takes no
  address, its time is every cache's size, and it is the one instruction
  here a hypervisor must emulate whole; `clflush` writes the line back from
  every cache in the coherence domain, which is the claim needed.
* **AArch64**: `dc cvac` by address over the region alone, `(4 KiB + 1
  MiB) / line` instructions and one `dsb sy`: 16 448 at 64-byte lines, the
  line size `CTR_EL0` reports on the reference machines.
* **ARMv7-A**: `DCCMVAC` over the region alone: 32 896 at the Cortex-A7's
  32-byte lines (the DK1), 16 448 at 64.

The same write-back runs, through `console::pstore::stop` (`docs/POSTMORTEM.md`
§5), before the reset `ferrix.onexit=reset` asks for and before finish's
power-off, and in each of `reboot(2)`'s four stopping arms (`L.console.47`):
there in a system call after `sync_disks`, with interrupts on, the other
processors running and no lock held, once, on a path that ends the machine.
Each stop adds one atomic update of the stop word before its write-back
(`L.console.46`), a compare-and-exchange that only a stop racing another on
a second processor repeats, at most once per such stop; the first report adds
one store of the panic's word as it begins.
Under `ferrix.panic=reset` (H.FAIL.5) the panic path's bound gains 10 s on
the counter, then `arch::reset`'s bounded tries. Since 2026-11-08 (ledger
7973): the 10 s wait ends early once the counter has read the same 50,000,000
times (`L.panic.3`); a report waits out one failed bound of 10,000,000 tries of
the console port's lock in all, not one per write, and none after it
(`L.console.15`, `L.console.16`); an abridged report on the first report's own
processor adds one write-back of the region and the reset line before the wait
(`L.panic.4`); and on x86-64 `arch::reset` skips the 8042's ten pulses when its
status reads 0xFF and adds two 0xCF9 writes and about 50 ms before the triple
fault (`L.x86_64.286`).
The mirror itself (`L.console.42`) is the log's own lock-free record, once
more per byte: a store and a compare-and-exchange on the region's count.

The boot check that no frame of the region is free (`L.mm.75`) takes the
frame allocator's lock once a frame, 257 times for the region, once a boot
after the reclaim, on the boot processor.

### 2.2p The firmware's SMBIOS tables (2026-10-15)

* **Memory.** The loader's copy is the entry point padded to 32 bytes and
  the table, at most 1 MiB (`ferrix_smbios::TABLE_MAX`), rounded up to
  pages, in `MemKind::Smbios`, resident for the life of the system. The
  kernel copies nothing: it borrows it (`discovery::smbios`).
* **Time.** The kernel checks and walks the table once at boot, O(length),
  under no lock; the result is a write-once `Once`.
* **Reads.** A sysfs read renders one field (at most a page) or returns
  the entry point or the walked table, bounded by the copy's length; it
  takes no lock but the `Once`'s completed check.

### 2.2q A wait queue's marks (`sched::wait`, epoll's ready list, 2026-10-17)

A wait queue's wake tells every mark hooked on it (`L.sched.74`), and that
walk runs with interrupts masked under the queue's hook lock, from whatever
woke the queue, an interrupt handler included. Its bound:

* **Per mark**, an atomic swap and, for a mark not yet listed, the push of
  its number onto its ready list under that list's leaf lock (room reserved
  in advance, so nothing allocates); the list's queue is woken at most once
  between two takes of the list (`L.sched.76`), after the leaf lock is let
  go.
* **Marks on one queue** are bounded by the registrations charged to the
  jobs that made them: a queue many jobs share (the net core's progress
  queue, every netlink registration of a namespace; every inet one until
  2026-12-30) carries all of theirs
  (`VULNERABILITY-ANALYSIS.md`, T.EXHAUST path 11).
* **Sockets that moved together**: a call into a namespace's stack wakes the
  queue of each socket it changed, with preemption off under
  `NetCore::waiters`. One to 16 are named; past 16 every open socket's of the
  namespace is woken, which the jobs' memory limits bound (F-37). A call
  changes one socket, or a listener and its connection, and over the
  loopback those its own frame reaches as well. A frame changes those of its
  connection, and beside them every packet socket that wants it and every raw
  one of its protocol that has room for it: with 17 of these, which take
  CAP_NET_RAW to open and are read as fast as they fill, each such frame
  wakes the whole namespace. Closing a
  listener or a tick with many timers due can change more than 16 too. Not
  measured (`BACKLOG.md`).
* **Nesting**: a list's queue is hooked only by the marks of the epoll sets
  that hold its set, at most `MAX_NESTS` deep, so the chain of hook locks is
  at most `MAX_NESTS + 1` long, and acyclic (`fs::epoll`'s `NESTING` lock
  makes the depth check and the add one step).
* **Measured** (x86_64 under KVM on nazuna, `hookwalk`, a static program run
  as init, 800 registrations of dups of one eventfd): a write whose wake
  finds 800 marks not yet listed costs 13.1 us against 1.0 us with none, a
  12 us walk, 15 ns a mark; with the 800 already listed, 6.9 us; with the
  set nested once in another, 13.2 us. Logs in the landing message.
* **Charged** per registration: the file it pins, its mark, four places in
  each of up to 8 queues' mark lists and one boxed list header for each
  (`fs::epoll::HOOK_ROOM`, an upper bound).
* **Unhook** searches the queue's mark list linearly, under its hook lock,
  so removing every registration of a queue with n marks is O(n^2); the
  list gives half its room back once a quarter full, and is freed with its
  last mark.

Lock order: a queue's hook lock, then a mark's list lock (a leaf, let go),
then the list queue's waiter lock, the run queue's lock in `wake_with`, and
that queue's hook lock, and so on up the nesting. An epoll set's state lock
is taken before a queue's hook and waiter locks (hooking, unhooking) and
before its list's lock (taking), never after either; `NESTING`, a sleeping
lock, before a set's state lock. Nothing takes a hook lock under a waiter
lock or a run queue's lock.

### 2.2r Kernel time and switch counts (`sched::vtime`, 2026-10-18)

A task's kernel time is counted at every entry from user mode and every
return (`L.sched.80`-`82`, `docs/THREAD-TIMES.md`).

* **Memory.** One static array, `vtime::SLOTS`: 256 processors (the bound
  `IN_CALL` has) of one 64-byte line each, 16 KiB, never allocated. Each
  task grows by 24 bytes: its kernel ticks and its voluntary and
  involuntary switch counts. Nothing allocates on any path below.
* **Time.** On every system call entry and every trap taken from user
  mode, with interrupts masked: one counter read (`RDTSC`, `CNTVCT`) and a
  few loads and stores of the processor's own line, no lock, no walk; the
  same at a return that closes a stint an entry opened, and none at one a
  decision opened; none at the entry of x86-64's three blocking native
  calls; at every decision, loads and stores with the decision's own
  reading. A return with no stint open (the fast path's quiet exit) is a
  load and a branch. Under a hypervisor that traps `RDTSC`, each read is a
  VM exit; KVM on nazuna does not trap it. Measured cost on the round
  trip: `docs/THREAD-TIMES.md` §5.
* **Where the counter is the HPET**, nothing is read: every stamp is a
  load of the boot's one flag and a branch.

### 2.2s The check hooks' locks (`arch::speculation::LEAVE_HOOK`, `FORGET_HOOK`)

Two leaf spin locks, each over an `Option<&'static CheckHook>` that only
stage 9 sets (`docs/OPAQUE-KERNEL.md` §9.7 condition 11). Each is held only
to store, clear or copy that `Option`: `leaving_domain`, and
`run_forget_hook` for `forget_root`, copy it out and let the lock go before
the hook runs, so no hook runs under either, and nothing else is locked or
waited for under them. `LEAVE_HOOK` is taken once per leave of a
speculation domain, from a context that may block. `FORGET_HOOK` is taken
by production code on every successful compare-exchange in `forget_root`,
that is once for each processor whose last root was the one being
forgotten, in the contexts `prepare_user_root` is called from on all three
architectures (a new address space's root, before it is ever installed),
which may hold other locks or have interrupts masked; as a leaf, it adds
no ordering to them. Since F-64's fix (2026-10-14).
### 2.2ab Timer objects on the sleeper sets (`object::timer`, `sched::queue`, K10, 2026-10-21)

A timer's arm is filed on its processor's sleeper set beside sleeping
tasks (`docs/microkernel/K10.md`, `L.object.218`), and fired by that
processor's timer interrupt. Its bounds:

A set or cancel that races a processor leaving service looks where the arm was
filed, finds it gone, and looks again where it went (`TimerCore::take_back`): at
most once for each processor that leaves while it runs, each look one run
queue's lock and one descent by the arm's key. An arm moved to an idle processor
is noticed through the move's kick: without one it would wait for that processor's
next interrupt, since an idle queue's timer is stopped.

* **The sleeper set** is an AVL tree keyed by instant and id. Filing,
  taking the first, and removing by the key an entry was filed under are
  each O(log n), n the tasks and timer arms filed on that processor, under
  its run queue's lock, interrupts masked. Nothing walks it: an early wake
  removes a task by the instant it was filed under (`L.sched.84`), where it
  used to walk the set, and a set or cancel removes a timer's arm by its key.
* **A wake pass** (every decision, and the timer interrupt) takes entries
  in key order while the first is due, or is a timer arm whose window has
  opened and the fired buffer has room. Per pass: the tasks it wakes, at
  most `FIRE_BATCH` (16) arms moved into the fired buffer, and at most
  `FIRE_BATCH` arms filed again `MIN_ARM_NS` (20 us) on when the buffer is
  full; past that it stops. Each step O(log n).
* **A fire pass** (`sched::fire_timers`, the timer interrupt) takes the
  timer arms at the head of the set and stops at a sleeping task that is
  due: the interrupt wakes no task, since a wake charges the running task
  and the interrupt does not know whether it cut user mode; the decision it
  asks for wakes it after `account_in`. Arms behind such a task are taken
  by that decision's pass and fired `MIN_ARM_NS` later. It fires at most
  `FIRE_BATCH` arms, with the run queue's lock let go. Each fire takes the
  timer's interrupt-safe lock, triggers at most `TIMER_OBSERVERS` (4)
  registrations, and, with the lock let go, queues each one's packet under
  its port's interrupt-safe lock (room promised when it registered, so
  nothing allocates) and wakes the port's and the timer's wait queues
  (`WaitQueue::wake_all`, whose bound is §2.2q's and the waiters').
* **Lateness, and interference between jobs.** A timer never fires before
  its deadline. It fires by `deadline + slack` plus: the processor's
  interrupt latency; `MIN_ARM_NS` when a decision outside an interrupt took
  it into the fired buffer; and one further interrupt, `MIN_ARM_NS` apart,
  for every `FIRE_BATCH` arms due before it on that processor, whoever's
  they are. So a job that arms many timers due at one instant delays other
  jobs' timers on that processor by one interrupt per `FIRE_BATCH` of its
  own. A sleeping task is delayed by them only past `FIRE_BATCH` re-files
  in one pass: by one interrupt, `MIN_ARM_NS`, per `2 * FIRE_BATCH` arms
  due ahead of it. The number of arms is bounded by each job's object quota
  (one object per timer, F-35). Bounding the interference itself is K9's
  (`docs/MICROKERNEL.md` §3), which owns interrupt time; until it lands,
  that time is charged to the task the interrupt cut, as every
  interrupt's is.
* **Coalescing is a prefix.** An arm whose window is open is taken only
  while it is first: one behind an entry not yet due waits for its own key
  or for that entry, never past `deadline + slack`.
* **Frees in the interrupt.** A fire may hold the last reference to a
  timer closed while its arm was in flight. Its drop then frees heap only
  (its slot's node and three vectors), under the heap's locks, which mask
  interrupts (`mm.rs`); its registrations and the ports it kept were let go
  by the close, in task context, and `TimerCore`'s drop asserts it. A port a
  fire delivered to is kept on the timer and let go by the timer's next
  set, cancel, registration or close, never in the interrupt.
* **A close** waits out a delivery in flight on another processor: at
  most `TIMER_OBSERVERS` packets queued and the wakes after them. It
  spins, and cannot wait on itself: every delivery runs with preemption
  off -- in the timer interrupt, or in a set that fired in the call, which
  turns preemption off for it -- so a delivery on the closing processor has
  finished before the close runs (the K10 code review, ledger 2773, (1)).
* **Charged** per timer to the job that made it: one object (F-35) and
  `object::timer::heap_bytes()` of kernel memory (F-37's rule), both
  before it exists.

Lock order: a timer's lock, then a run queue's (a set and a cancel file
and unfile under both); the fire path lets the run queue's lock go before
it takes a timer's; a port's lock and the wakes only once the timer's is
let go. Nothing takes a timer's lock under a run queue's or a port's.

### 2.2t The view of a task that is not running (`sched::inspect`, 2026-10-21)

What `/proc/<pid>/task/<tid>/syscall`, `wchan` and `stack` read
(`docs/DEBUG.md` §1, `L.sched.86`-`89`; the consultant's design review,
ledger 2831, conditions 1 and 2). Nothing runs on any path the task takes:
the view only reads, at a `/proc` open.

* **Memory.** None allocated in the item: a sample of five words on the
  stack, the chain into the caller's array of `backtrace::MAX_FRAMES` (24)
  words.
* **The run queue's lock.** `inspect::sample` takes the lock of the queue
  that owns the task, with interrupts masked, as `set_weight` takes it,
  and holds it for a pointer comparison and five loads: the state, the
  saved stack pointer, `in_call`, the switch count, and the stack's bounds.
  It retries only when the task moved between its processor's read and the
  lock, as `wake` does. Nothing else is taken while it is held, and it is
  let go before any word of the stack is read.
* **The page tables' lock.** Each word is read by `mm::read_kernel_word`,
  which takes `TABLES` (interrupts masked) for one walk of at most the
  paging depth -- four levels on the 64-bit pair, three on ARMv7-A -- one
  RAM-run test (`direct_map_ram`, at most `RAM_RUNS` comparisons) and one
  word's load, then lets it go. An open reads at most 2 x `MAX_FRAMES` + 2
  words of the chain, or the entry frame's 9 fields, each taking the lock
  on its own. The two locks are never held together.
* **What a reader can cost others.** A reader allowed to open the files
  can take `TABLES` about 50 times per open, back to back, each for one
  walk; a loop of opens contends with `vmap` and every other kernel mapping
  change on the lock, as a loop over `/proc/<pid>/maps` contends with a
  space's lock. `stack` is root's alone; `syscall` the same user's.
### 2.2u A woken task placed on an idle processor (`sched::place_on_idle`, 2026-10-20)

`L.sched.85`; the certification consultant's design review, ledger 2658.

* **Memory.** None allocated: the task moves into the destination's queue
  in its own run slot (`CpuQueue::insert`), as a steal moves it. Two
  counters a queue (`placed_in`, `placed_out`).
* **Time, a wake** (`wake_at_home`, the home queue's lock held, interrupts
  masked): only when the home processor runs a task, the wake is made
  from another processor, not by the task home runs, and the task is not pinned.
  Then one load of `IDLE`, a walk of at most the online processors from the
  one after home, and for each idle one the task may run on a `try_lock` of
  its queue, never a wait, and a read of two words under it. With a queue
  taken, one `insert` (the run queue's EEVDF placement, as a steal's). That
  is O(processors), no allocation, no wait.
* **Time, a sleeper** (`choose_next`, after `wake_sleepers`, the processor's
  own queue lock held, interrupts masked): the same for each sleeper whose
  time came while this processor ran a task, so O(sleepers due x
  processors). Each processor a sleeper was placed on is told with `kick`
  under this lock. `kick` waits for no answer from the target. x86-64 in
  x2APIC mode: one `WRMSR`, nothing waited on. In xAPIC mode the local
  APIC's acceptance is polled, bounded at 1,000,000 reads (`apic::issue`),
  as every kick already is; the target's reply is never waited for.
  AArch64 and ARMv7-A: one SGI to the other processors (`send_ipi_to` there
  is the broadcast), a `DSB` and a register write, nothing waited on.
* **Lock order.** A queue's lock is now taken while another queue's lock is
  held in a second place: `place_on_idle` takes the destination's with
  `try_lock` while the home queue's is held, in either numeric order.
  `steal_from` keeps the lowest-numbered first and waits. The new nesting
  cannot deadlock, because the second lock is only tried: a processor that
  holds it is never waited on, so no cycle of waits can include this step.
  A failed try costs that one candidate and nothing else. No check asserts
  the steal's order for two queue locks.

### 2.2v A woken task pulled onto its waker's processor (`sched::pull_onto_waker`, 2026-10-22)

`L.sched.90` and `L.sched.91`; the certification consultant's design review,
ledger 3062; design in `docs/SCHED-WAKE-AFFINE.md`.

* **Memory.** None allocated. Three words a task (`last_wakee`,
  `wakee_flips`, `flips_halved_at`), written only by the task itself while
  it runs; one counter a processor (`PULLED`). A pulled task moves into the
  waker's queue in its own run slot (`CpuQueue::insert`).
* **Time, a wake from a call** (`wake`, interrupts masked for the
  decision): at most one clock read, three loads and three stores to the
  waker's own words (`record_wakee`, Rule B: no lock; the clock is read
  only when the wakee changed or the flip count is above zero), the domain and
  affinity tests, one load of `IDLE` and a walk of its set bits (at most
  the online processors). When it is tried, the pull is `wake_onto`'s: the
  two run-queue locks, the waker's and the home's, taken lower processor
  first as `steal_from` takes them and as Wake::Sync already took them,
  each waited for; under them one clock read and at most three loads and
  three stores for the wakee's busy share (`Task::busy_share`), two load
  averages compared, `asleep_at_home`, one `insert` and `kick_after_wake`. O(1) under the locks, O(processors)
  before them. The same lock pair and order as the Sync wake on main, so
  no new nesting.
* **The per-task bound.** Placement decides which queue a task waits on,
  not how a queue serves it. The EEVDF bound of H.SCHED.2 is per queue and
  unchanged (`SAFETY-MANUAL.md` FM-8).

### 2.2w The power core (`arch::x86_64::powerctl`, 2026-10-22)

Present only under `ferrix.powerctl` on the N150 (`docs/POWERCTL.md`).
**Memory:** a claim allocates a channel pair and one task, both fallibly
(`NO_MEMORY` to the caller, nothing kept); nothing else. **Locks:**
`STATE`, a spin lock, is held for one call's validation, at most one write
of 0x601 (three reads, two writes of it, each a single `rdmsr`/`wrmsr`) and
one restore, all bounded; the ended claim's kernel end is dropped after it
is let go. No line is printed under it, nor inside the write's or a task
restore's masked section, at most 13 and 6 accesses to atomics and the
MSR. **Work:** the claim's
task wakes once a second and reads at most three MSRs; `power_set` and
`power_read` are the driver's own calls, charged to it, each a bounded
number of MSR accesses (`power_read` eleven). **Lines:** the kernel prints
one line per write taken, per restore and per latch; a write of the value in
force writes and prints nothing, and a raise is taken at most once a second.
**Time to act:** the backstop, the lease and a holder's death are seen at
the task's next look, within one second of the condition plus the boot
processor's scheduling latency, and acted on in that look; the lease itself
is 5 s. Nothing here bounds the time to a restore if the scheduler stops
running the task (V-16).

### 2.2x A record written to the kernel log (`console::write_record`, 2026-10-23)

A `/dev/kmsg` write (`fs::kmsg`, load ring) is one record of at most 1,024
bytes, refused above that. `console::write_record` writes it, and a newline
after it if it has none, under the console `PORT` lock as a kernel line is
written: queued for the transmit interrupt or polled, never waiting for
room, so the lock is held for at most 1,025 bytes' queueing or polling,
the same bound a kernel line of that length has. Recording it in the log
is `log::record`'s, which takes no lock (L.console.35). Ledger 3366.

### 2.2y Waiting for a kernel spin lock, and the holds a program can ask for (F-95, 2026-10-24)

**The wait.** `crate::sync::SpinLock` (`ferrix_sync::PreemptSpinLock`)
raises the processor's preemption count and then waits for its ticket.
Ticket order is arrival order, so each waiter waits out every hold queued
ahead of it, and does so with the count raised: its processor makes no
scheduling decision (`preempt_on_irq_exit` returns at once) and wakes none
of its timed sleepers, which only that processor's own decision wakes
(`choose_next` → `wake_sleepers`). With one multi-threaded program
contending one of its locks, that is every processor at once. The
interrupts still run and the waiting is charged to the waiting task, so
nothing here is unaccounted; it is time every other job loses. No bound is
stated for it today. `cargo xtask test-stall` measures it, reporting and not
asserting (`docs/PREEMPTIBLE-WAITS.md` §5).

**The holds a ring-3 program can make long.** A census, started
2026-10-24 and not yet complete; each is one hold of a spin lock over work
that grows with what the program asked for:

| Hold | Lock | Grows with | Measured (KVM, 1 GiB, loaded host, I1) |
|---|---|---|---|
| `AddressSpace::fork`'s copy | the space's | pages and regions of the parent | 157-391 ms |
| `Vmo::fork`'s page-map copy | the VMO's pages | committed pages | 155-379 ms |
| `give_back` → `Vmo::take_range` | the space's, then the VMO's pages | pages unmapped | 134-459 ms |
| `unmap`'s `take_down` | the space's | pages unmapped | not measured apart |
| `Vmo::detach`'s `retain` | the VMO's mappers | mappers, dead ones included | 128 s seen with zombies unreaped |
| the shootdown turn, held for the answers | `smp::SHOOTING` | the slowest answer (FM-10) | 344-1,107 ms, host-starved processors not ruled out |

Each such hold is a stop of its own processor and, through the wait above,
of every processor whose task waits for the lock.

**R5 step 1 (2026-11-08, `docs/ROBUSTNESS.md` §4.6, ledger 8299).** What
changed in the holds above, measured by `cargo xtask stall-probe` (x86-64,
KVM, 4 processors, a 320 MiB, 40-thread process):

* **Unmap is linear.** `ferrix_paging::Mapper::unmap_range_named` prunes a
  leaf's tables once the walk leaves that table, not after every leaf. The
  old prune read the table from its first entry each time, about 131,000
  reads per full table of 512 pages. That made `unmap`'s `take_down`,
  `fork`'s old unmapping and `Drop`'s `unmap_unwalked` quadratic per table.
  The walk is now a root walk per page mapped plus one read of each
  table's entries to find it empty. The stall-probe's teardown phase
  measured 0.06-29.9 ms over five runs. The ~30 ms has a cause not yet
  named (R5-step2), and the interim budget is 50 ms, a measurement with no
  control that fires: a long hold on one processor does not move a ticker
  on another (ledger 8421 C1). Develop's 400.5 ms in that phase was most
  likely the tail of the fault and shootdown storm after the forks, not the
  teardown itself.
* **Fork's parent write-protect** (`Mapper::write_protect_range`, under the
  space's lock) costs about one descriptor read per page mapped, plus the
  holes' root walks: 3.2-4.6 ms per 320 MiB. It replaces the old unmapping.
* **`Vmo::fork` is still O(resident)** under the space's lock and the
  VMO's pages lock: 31-34 ms per 320 MiB, about 400 ns a page, most of it
  in `fallible::insert`'s reserve per entry. This is step 1's named
  residual, and R5's step 2 (the fork in bounded steps) replaces it with a
  per-chunk hold. Until then the stall-probe's fork budget is an interim
  100 ms (five runs: 68.9-81.6 ms).
* **`FRAMES`** is held with interrupts masked for at most `SHARE_BATCH`
  (128) reference takes per hold in `Vmo::fork` (`mm::share_frames`),
  instead of one hold per page.
* **A copy-on-write write by a page's only holder** is O(1): one walk and
  one descriptor write, with no shootdown (`mm::allow_write_in`,
  L.user.229). Single-page shootdowns over 5 ms after the probe's forks
  went from 2,853 to 415. The rest are true copies, made while a child
  still holds the page.
* **A copy-on-write write to a page with no translation**, held alone, is
  one walk and one map, with no walk of the space's regions and no
  shootdown (L.user.235, ledger 8634, since 2026-11-11). Before, its cost
  grew with the number of regions. On the N150 box, 2026-11-11, with a
  game running beside the test program: 11.2 microseconds a page beside
  4000 other regions and 3.7 beside none (image main-423cc6d75), against
  2.2 to 2.6 and 2.1 to 2.3 with it (image main-bdd07bf88, two runs).

**The dead, freed on a busy machine** (L.sched.95, since 2026-10-24). A dead
task's stack, and the address space and mapper entries its last reference
holds, used to be freed only by an idle task. Under a load that leaves no
processor idle the dead piled up by the thousand, and `Vmo::detach`'s and
`attach`'s `retain` over an object's mapper list -- O(live mappers), with
every unreaped task's space still live -- grew with them: 128 and 190 s of
raised count on two processors under a forking program. Now a task that
ends while more than `REAP_AHEAD` (64) dead wait, and that may block, frees
up to `REAP_BATCH` (16) of them first, under at most one shootdown,
preemptible as `sched::reap` is. The list is the machine's, so the ending
task may free another job's dead, and a reaped task's drop may be the last
reference to another job's process and address space: that teardown, which
grows with the space's pages, then runs in the ending task and is charged to
its job. **A bounded residual:** one exit pays for at most `REAP_BATCH`
other jobs' teardowns (per-job reaping is backlog p2-157). The dead waiting then stay at most `REAP_AHEAD` plus one for each
processor ending a task at once, whether or not any processor is idle, and
`retain`'s length is the live mappers, bounded by the job's task quota
(F-35) and the machine's. The fix, its bounds and
its checks are `docs/PREEMPTIBLE-WAITS.md`'s, under the consultant's
verdict of ledger line 3950.

### 2.2z2 The machine check (`arch::x86_64::mce`, 2026-10-30)

* **On the IST stack** (`on_kernel_stack`, and `from_user` before its
  frame's interrupts open): no lock, no allocation, no print except on the
  way to a halt. Two passes over at most 32 banks, each an `rdmsr` of
  `MCi_STATUS` and, where valid, `MCi_MISC` and `MCi_ADDR`; at most 32
  `wrmsr`s clearing banks and one clearing `MCG_STATUS`; 8 compare-and-swaps
  at most to find a pending slot.
* **The frame allocator's lock** (`FRAMES`): `retire_frame` holds it for one
  look at the frame's state, a scan of at most 256 retired entries and one
  `claim`, which is a walk down at most `MAX_ORDER` splits. The free paths'
  added test is one relaxed load while nothing is retired, and a scan of
  at most 256 entries per frame after; a block freed with a retired frame
  in it is split and freed frame by frame, at most `2^MAX_ORDER` frees.
* **An address space's lock** (`AddressSpace::find_frame`): held across a
  walk of the program half's leaves in address order, stopping at the
  first match, at the half's end or after `FIND_FRAME_LEAVES` (2^18)
  leaves. Run only after a ring-3 machine check, with interrupts open. Its
  worst case is the walk of 2^18 leaves and their tables, measured on no
  hardware yet: a row of `docs/BACKLOG.md`.
* **The poll**: a task per processor, every `ferrix.mce.poll` seconds, at
  most 32 bank reads and 32 lines; no lock while it reads a bank.
* **The bad-frame table** (`docs/MACHINE-CHECK-RESTART.md` §2.3, §2.4): each
  newly retired frame costs one `fetch_add` on the table's count, one store
  and two cache-line write-backs (the entry and the count), no lock; the
  fatal machine check's stop makes the same per uncorrected record before
  its report, on its stack. The pstore attach writes the loader's kept-out
  frames back, at most 64, once per boot. The event log's set (§9, slice 8b)
  costs the kernel nothing: the loader reads one block twice per boot, and
  writes one block twice only on a boot that adds a frame.
* **CMCI** (`docs/MACHINE-CHECK-CMCI.md`): the handler masks the LVT entry
  (one APIC write), counts, sets and swaps one flag and wakes one wait
  queue; it reads no bank and takes no lock but the queue's. The claim
  holds `CLAIM` (preemption off, interrupts open, no handler takes it) for
  at most 3 x 32 MSR accesses, once per processor, at its poll task's
  start. After an unmask the task reads each claimed bank's status once
  more (at most 32 reads). A storm costs at most 16 interrupts and 16
  rounds in its first second and one round a second after.
* **A system call's copy that consumed poison** (`docs/MACHINE-CHECK-COPY.md`,
  H.FAIL.10): the IST path adds one comparison of `rip` with the copy's
  symbol, the RAM test of `rsi` (a scan of at most `MOST_RAM_RUNS` (128)
  runs, atomics only) and two frame writes; still no lock. The copy itself
  is the `rep movsb` the compiler emitted before, so a copy costs what it
  did. The caller's record is one compare-and-swap under whatever lock it
  holds (the space's, or futex's bucket); the retirement and the signal run
  at the call's way out with no lock held, the retirement's `FRAMES` hold
  as above. A call with no poison pays one load of its task's record on its
  way out.
* **Poison in a clean cached page** (`docs/MACHINE-CHECK-PAGECACHE.md`,
  H.FAIL.11): `cache::drop_poisoned` walks the cache list under its walker
  count (one hold of the list's lock per entry) and scans each object's page
  map at most 32 entries a hold of its pages lock, let go between chunks: the
  walk is bounded by the pages the cache holds, and runs only after a
  machine check, with interrupts open and no spin lock held. The take is
  reclaim's: one page out of the object and every space mapping it, one
  shootdown. Every file read now copies a cached page through `copy_mc`'s
  `rep movsb`: the same `rep` instruction class `copy_from_slice` reached
  before, through compiler_builtins' `rep` path in this kernel built without
  SSE (seen in test-mce-copy's TCG `rip` histogram), so no figure is owed
  (ledger 5311 (6)).
* **The resident counts, kept** (`user::rss`, L.user.171, L.user.236,
  L.user.237, since 2026-11-12, `docs/RSS-COUNTS.md`; until then a read of
  `status` or `stat` listed every region under the space's lock and counted
  its object's pages a chunk at a time, 1.9 ms a read over 15,000 regions).
  **A reader** -- `ps`, `top`, a program reading its own `status` -- takes no
  lock and walks nothing: three relaxed loads (`Rss::read`), whatever the
  regions and pages. What it may see is a change in progress partly done,
  never off by more than the pages of the operations in flight, exact once
  they end, never below zero (check builds stop on a decrement below zero),
  as Linux's `task_mem` reads its per-CPU sums ("such snapshots can always be
  inconsistent"). **The writers' holds:**
  * *A page event* (`Frames`, under the object's pages lock, which the event
    held already): one binary search of each view's cover and one atomic add
    per view, a view being one space and id mapping the object, the mapper
    list's length. So every walk that changes pages under one hold --
    `take_range` (an `unmap`'s give-back, the census row above),
    `decommit_in_chunks` (32 pages a hold), reclaim's take, a truncation's,
    `Vmo::fork` (no views: the new object is viewed by nobody yet) -- now
    holds the lock for pages × views such steps. Measured (stage 8's rss
    check, KVM on nazuna, 2026-11-12, host load about 30): 20 ns a view a
    page (4,096 pages written into a memfd, 1.36 µs a page with no mapping,
    2.67 µs with 64). A desktop's libc, mapped by a few hundred processes,
    costs a few µs a page of its cache's events; not measured on a desktop.
  * *A region counted in or out* (`AddressSpace::count_in`, `count_out`,
    under the space's lock, held across): the object's pages lock for at most
    `COUNT_CHUNK` (256) committed pages a hold, let go between, the cover
    changed over the same pages in the same hold. The space's lock is held
    across every chunk, so an `mmap` of a file whose pages are all cached
    holds it for all of them: 196 µs for 4,096 pages (48 ns a page), about
    50 ms for a 4 GiB file. A new row for §2.2y's census: `count_in`'s walk
    under the space's lock, growing with the cached pages of the range
    mapped. A fault of the same space waits behind it, as it waits behind
    `fork`'s copy; a reader no longer does.
  * *The nesting* (L.user.236, K3 of ledger 8701): a shadow's page event
    takes its file's pages lock inside its own (`Vmo::with_frames_nested`)
    for one mask change, one search and one add. No other path holds two
    pages locks, and none takes a shadow's inside a file's: every change to a
    shadow is made with no file's pages lock held -- `insert_absent` at the
    private-file fault (the file's page was read and its lock let go before),
    `copy_shadow_page`'s `take_page` (a replacement, no mask change),
    `give_back`'s and `advise`'s decommits, `cut_shadow` under
    `forget_runs` (the space's lock, no object's), `Vmo::fork` of a shadow
    (one lock, its own, and no link on the copy), and the space's or the
    shadow's drop (no pages lock held; the mask's change takes the file's
    alone). Check builds count each processor's pages locks held and stop
    with FX-0977 on any other pair.
  * *The recount* (`user::rss_check::recount`, check code) keeps the old
    holds: the space's lock for one pass over the regions, each object's
    pages lock for at most 256 entries, never two together.
* **The region figures, kept** (`ferrix_vma::Totals`, L.user.238, since
  2026-11-12): `VmSize`, `VmLck` and `VmData` are totals the region map keeps
  on every insert, removal and protect, in the same hold of the space's lock
  as the change, a few adds; a reader takes the space's lock for one lookup
  of the region holding the start stack pointer (`region_totals`), where it
  walked every region.

### 2.2ac A fault's wait for its supervisors (`object::exception`, K4)

A thread whose user-mode fault reaches a supervisor (`docs/microkernel/K4.md`
§2.4) waits in the kernel, interrupts open and no lock held, for a verdict,
its process's end, or a deadline. Each level waits at most the timeout its
channel was attached with, 1 to 10,000 ms, and every level of one fault
together at most `EXCEPTION_TIMEOUT_MAX_MS`, 10 s, after the first report:
one chain deadline, however deep the job tree (the consultant's answer to
K4's Q2, ledger 2871). Past it the fault takes the path it takes with no
supervisor. The wait is the faulting thread's own; it holds nothing another
task waits for. Walking the levels takes one leaf lock per process or job
slot, held for one read; a report allocates fallibly, charged to the
faulting process's job, before it is written. A supervisor that resumes the
same fault again and again makes each round its own bounded wait; the
kernel bounds no number of rounds, as Linux bounds no `SIGSEGV` handler
that returns, and says the count in the report's `repeat`.
### 2.2ad The address-wait table (`user::address_wait`, K5, 2026-10-21)

The core's one table of waits on a user address, which Linux's `futex`
and the native `address_wait` family share (`docs/microkernel/K5.md`,
`L.user.135`-`144`). It is 256 buckets, each a spin lock over a vector of
entries; a key's bucket is a multiply-fold hash of the key under a 128-bit
key drawn from the boot's random generator before any wait can be listed
(the consultant's condition 3, ledger 2498). §2.2r was taken by the thread
times when this landed, hence §2.2ad, which K5.md calls §2.2r.

* **What runs under a bucket's lock.** Listing: one read of 4 bytes that
  never faults, fills or commits (`copy_from_user_present` or
  `Vmo::read_present`), and one push into room the bucket already has.
  Leaving: a linear search of the bucket for the waiter's entry. A wake:
  a linear walk of the bucket, taking at most 32 entries off per hold of
  the lock (`ROUND`), then letting go to drop them and coming back. A
  requeue: both buckets' locks, a count of the source's matching entries
  and the moves. **Nothing allocates, frees, faults or sleeps under a
  bucket's lock**, and no key's last VMO reference is dropped there:
  growth and shrinking swap in a vector allocated with no lock held and
  free the old one after (`grow`, `shrink`), a wake's entries go to an
  array on the stack, and a requeue reserves its room before it locks.
* **What a bucket's room costs, uncharged** (the consultant's condition 5,
  option (b)). A wait's record is charged to its job; a bucket's vector is not,
  since no one job owns it. A bucket over four times its live entries is shrunk,
  to no less than `MIN_ROOM`, outside its lock, at the end of each wait, wake and
  requeue that took entries out (`shrink`). So what stays uncharged is at most
  `MIN_ROOM` entries a bucket once any was used, plus four times the entries
  listed, each of which a job is paying for: the slack is proportional to what
  the jobs pay, never a pool they could fill and leave.
* **The bound on a walk.** n is the entries of one bucket. **Worst case:**
  every entry listed machine-wide, at most 128 per waiting task (one wait
  at a time per task, of at most 128 words) times the tasks, which
  `PID_MAX` (32,768) and each job's task limit bound: a few million
  entries, reached only if every key hashes to one bucket. **Expected,
  under the boot's key:** n / 256 of the entries listed, since a program
  does not know the key or the kernel addresses of its space and VMOs and
  cannot aim its keys at one bucket. No per-bucket cap: a cap would let one
  job's waits make another's answer `NO_MEMORY` (the consultant's condition
  3). If a hard bound is ever required, a table per partition is for K17 or
  T1 to decide.
* **Measured** by stage 9's case 13 (`addrwait` line), a wake walking 1,024
  dormant entries of one bucket that match none: 6 ns per entry on x86-64
  under KVM on nazuna; the other architectures' figures are in the landing
  message's boot lines (QEMU under TCG measures the emulator, 100 to 200 ns
  per entry).
* **Memory.** Charged to the waiting process's job (§1.6): the sleeper,
  one bucket record per word and one entry's room per word. **Uncharged:**
  a bucket's room beyond its live entries. A bucket doubles when full and
  halves when under a quarter full, never below 4 entries' room, so a
  bucket holds at most four times its live entries' room; the machine
  holds at most 3 x (entries listed) x 48 bytes beyond the charged room,
  plus 256 x 4 x 48 bytes (48 KiB) for the buckets' least room, on a
  64-bit kernel. Case 13 checks that a bucket of 1,024 entries gives its
  room back once they leave. A `BY_VMO` waiter keeps its VMO alive after
  the VMO's last handle and mapping go, until it leaves (the consultant's
  C2, for K12 and K16 to account for).

Lock order: a bucket's lock, then, for a word read through its VMO
(`BY_VMO`), that VMO's page lock as a leaf (`Vmo::read_present` takes it
and nothing under it). A requeue takes the lower-numbered of its two
buckets first. A space's lock is never taken under a bucket's lock: keys
are made before any bucket's lock is taken. A wake takes the run queue's
lock (`sched::wake`) under a bucket's lock, as before K5. A VMO's pages
that need filling (and, after K3, a pager's) are filled with no bucket's
lock held, and the read is done again.

### 2.2ae A copy out of an address space by handle (`space_read`, K2, 2026-10-21)

`space_read` copies at most `SPACE_COPY_MAX`, 64 KiB, per call, a page step
at a time: at most sixteen steps. Each step holds one address space's lock,
the target's while it reads the page into the bounce buffer and then the
caller's while it copies the buffer out, and never two at once, so it adds
no ordering between spaces. A step that must fault the page in does so with
the target's own fault, no lock held, at most four times before it gives
up. The bounce buffer is one page from the kernel heap, a fallible
allocation charged to the caller's job for the length of the call; a
refusal is `NO_MEMORY`. Nothing of it is on the kernel stack.
### 2.2ah A seal's hash, a space's image record (`Vmo::seal`, K14)

`Vmo::seal` commits the object's pages one at a time, as a fault does, and makes
room for the frame list, before any lock. It then holds the mappers' lock and
`pages`' lock once to test the kinds and freeze it, for a walk of its frame list
(at most `SEAL_MAX_PAGES`, 16,384) to test each frame's reference count and
copy the list out; nothing after the freeze can fail. The hash runs after the
locks, with **no lock held and no preempt count**, the freeze nesting the mappers' lock
outside `pages`' (never the other way, as `attach` and `make_combining` take them) and
making at most those 16,384 reference-count reads under both (the check reads the count
there), so a long hash delays only its own caller: the time is the caller's,
charged as a read of that size is.

The stage 9 line `sealed` prints a megabyte's time. Measured (K14.10, ledger 6181
D.8): see `docs/microkernel/K14.md` §2, whose AArch64 and ARMv7-A figures are
emulated and set no bound. **The bound on real processors is not established**: a
BACKLOG row, owed before a profile relies on it. No product path seals until the
boot authority lands.

A space's record of images is one fixed block of 32 digests, boxed before its
lock; the push under the lock walks at most those 32. A writable region's count
is changed under `pages`' lock, one load and one store, nested under the space's
lock as `attach` is.

### 2.2ag A channel's ticket registry (`Channel::tickets`, K7)

A spin lock of its own per channel, never the inbox lock, taken only by
`charge_ticket` (issue, adopt, end) and by an end's close: no read, write or
round trip takes it, so the IPC paths do not wait on it. Under it an issue
pushes into room reserved first, an adoption and an end walk the issuing
side's list, and a close takes both lists out whole: each list holds at most
`MAX_TICKETS` (64), so every walk under it is bounded by 64 entries of a
compare each. Nothing is freed under it: an ended ticket is handed out and
dropped after the lock goes. Lock order: a process's membership lock
(released) before it; a task's adoption lock is never taken under it.

### 2.2ah A VMO's level marks (`Vmo::levels`, K17)

A spin lock of its own per VMO, and a leaf: nothing is taken under it and it
is in no other lock's order, so a handle's landing and a mapping can each hold
whatever they already hold when they take it. It is held for a compare and at
most one store of two small integers: `Vmo::may_write_from`, `may_map_at`,
`declare_for` and the two setters. No walk, no allocation. `level::may_hold` is
O(1) per handle, so a message's delivery spends at most `CHANNEL_MAX_HANDLES`
of these. An object refused at delivery is dropped after the inbox lock goes
(`deliver_some`), so what its drop costs is the reader's, outside the lock.
Between jobs of one level nothing is refused and the marks never move past
the first value, and a kernel whose jobs asked for no level pays the lock alone.

### 2.2ai A root's ASID (`arch::aarch64::asid`, K1)

`asid::install` runs with interrupts masked at every root write and takes no lock: each
processor owns its table. A write scans at most sixteen slots (16 relaxed loads). A hit is one
`msr ttbr0_el1`, a load and test of `TCR_EL1`, and an `isb`. A miss adds two writes of
`TCR_EL1`, two `isb`s, one `tlbi aside1` and one `dsb nsh`, local to the processor, and the walks
its evicted owner has to make again when it comes back: at most one miss in every sixteen new
roots evicts any one root, round robin. No allocation. Nothing here is measured: TCG has no
timing, so the figure is the board row's.

### 2.2ak `clone`'s stack on AArch64 (K1, ledger 6282 R2)

A gate at `--smp 2` overflowed the four-page stack on this branch: `sys_clone` had grown to
4,016 bytes with `clone_thread` inlined in it. With `clone_thread` out of line the deepest path to
`Process::new` is at or under base's by frame sizes, from each build's `sub sp` and pre-indexed
`stp`, this path with a nested timer interrupt in `fire_timers`: 13,120 bytes against 14,112, of
the 16,384, plus two trap frames of about 300 bytes each and `fire_timers`' callees, which are not
counted. So the margin is about 2.6 KiB less whatever those callees take; the block ring's task, whose path to an allocation with a tick in it reached 15,280 bytes on base as well, is now 2,512 of frames before the same allocation (`RingDisk::done` on the heap); and the moves of a by-value
`Process` (4,000 and 2,528 bytes) are what to shrink first (`docs/BACKLOG.md`). Debug build; a release
build's frames differ.

### 2.2al The watchdog's deadline (`watchdog`, H.FAIL.14, 2026-11-08)

Only under `ferrix.watchdog=on` (`docs/POSTMORTEM.md` §6.11); off, nothing
below runs. It allocates nothing after boot but its one task's stack, made
once at `watchdog::start`, and takes no lock: its state is atomics.

* **The task**: once a second, one load of the deadline and one read of the
  clock, then `sched::sleep_for`'s own bound. A passed deadline ends in the
  report, whose bounds are the panic path's (§2.2o; under `ferrix.panic=reset`
  10 s more, above).
* **A feed** (a write, `WDIOC_KEEPALIVE`, a new timeout): one read of the
  clock and one compare-and-swap on the deadline, with one store on success.
  No write-back of the pstore region: no hardware timer resets the machine
  behind it.
* **An open, a release, a disarm**: one compare-and-swap or swap and a
  console line.
* **The report's time after a missed feed**: within the timeout plus the
  task's 1 s look, and the scheduler's latency for a nice-0 task on a loaded
  machine; `test-watchdog` bounds it at the timeout plus 10 s (L.lockup.6).
  A kernel that stops runs no task, so this bound holds only while the
  kernel runs (SAFETY-MANUAL AoU-48).

### 2.3 What is missing, per standard

* **DO-178C DAL C** does not require WCET as such, but does require that
  timing-related requirements be verifiable. The item has no stated timing
  requirements to verify, which is a symptom of F-15.
* **EN 50716 SIL 2** expects timing behaviour to be analysed where a safety
  function depends on it. No safety function is defined (F-20), so there is
  nothing to hang the analysis on.
* **ASIL D / SIL 3-4**, the ratchet's destination, would require it outright,
  and the `core` ring is where it would have to be attempted — the Linux
  personality and the filesystem are the parts that make it impossible, and
  they are outside the item already.

### 2.4 An honest note on the boundary

The item boundary helps here more than anywhere else. A WCET argument over
93,646 lines including btrfs and a TCP stack is not a project anybody would
start. Over the 38,989-line `core` ring, with no dynamic allocation on the RT
path and no recursion anywhere (`tools/common/check/check-complexity.py` establishes the
second), it is at least conceivable. It has not been started.

**Verdict: F-24 stands**, now with its scope stated: no WCET is claimed, the
narrower guarantees that are claimed are listed, and the ring where an attempt
would have to be made is named.

---

### 2.2z3 A task's slice request (`sched::set_request`, F7, 2026-10-30)

`L.sched.107` to `L.sched.109`; the certification consultant's design
review, ledger 5156 ((A5) to (A7), (A10)); design in
`docs/GAME-MODE-SCHED.md` §2.2.

* **Memory.** None allocated. One word a task (`Task::request_ns`), one a
  Linux thread (`Thread::slice_request`), and one an entity on a queue
  (`Entity::request_ns`, carried in `EntityState` between queues). A
  `sched_setattr` reads at most a page of a larger structure's unknown
  tail into a buffer of its size (load ring, `syscall/limits.rs`), as it
  reads every other system call's argument.
* **Time, the setter** (`sched::set_request`, interrupts masked): one
  queue lock, the task's home, found and re-read as `set_weight` finds it,
  retried if the task moved; under it two stores, and for an entity on
  the queue one `Tree::find` walk of that queue's tree (at most that
  queue's entities, as for `set_weight`), then one O(log n) removal and
  insertion. No other lock is taken under it, and no new lock exists: the
  order is `set_weight`'s (ledger 5232 (3)).
* **Time, each new request:** one call of `effective_request`, two
  comparisons, in place of reading the queue's slice. No walk.
* **The bound on decisions** ((A7)). A request is never shorter than
  `MIN_REQUEST_NS` (100 µs, Linux's floor), so a task can make its
  processor decide at most once per `MIN_REQUEST_NS` of its own running
  through its request, beside the decisions the queue makes anyway. That is
  a bound on decisions, not a time claim.
* **The per-task bound.** A request is never longer than the queue's slice
  (L.sched.108), and the lag limit, the placement of an arriving entity and
  the decision interval keep the queue's slice; so H.SCHED.2 and its `fair`
  line are unchanged by any request.

### 2.2z4 A task's mask (`sched::set_affinity`, F3, 2026-10-30)

`L.sched.96` to `L.sched.101` and `L.sched.123`; the certification
consultant's design reviews, ledger 4446 ((D1), (D2), (D6), (D7)) and
5156 ((A1)-(A5), (A10)); design in `docs/GAME-MODE-SCHED.md` §2.1, the
readers and their locks in `sched/affinity.rs`'s module comment.

* **Memory.** None allocated. A task's stored mask is its `CpuSet`'s four
  words, one atomic each, and a sequence word (`task::Affinity`); a Linux
  thread holds the mask its task is made with (`Thread::start_affinity`,
  32 bytes, set once); one flag a processor (`affinity::PUSHING`, 256
  bytes) and one counter. `sched_setaffinity` reads at most the kernel's
  mask size from the caller (load ring).
* **The stored mask** is written only by `set_mask`, under the lock of
  the queue that owns the task, with interrupts masked: four stores
  between two of the sequence word. A reader copies the four words between
  two loads of it and retries when they differ or the first was odd, at
  most once for each write that overlaps it; a write is four stores long
  and writers are serialised. No `unsafe`.
* **The lock order.** The setter takes one queue lock, the task's home,
  found and re-read as `set_request` finds it, and no other lock under it;
  its wait (`wait_until_off`, L.sched.100) holds none, yields between looks
  and ends after at most 100 ms (`SETTER_WAIT_NANOS`), at the target's
  death, or once it is off the excluded processor. The pick push
  (`push_picked`, L.sched.98) holds the picking processor's lock and takes
  a destination's: waited for when it is above, which the lowest-first
  order allows, only tried when below, as `place_on_idle` tries its; one
  push a queued task, then the pick again. The push at a switch's tail
  (`push_off`, L.sched.99) is made after `finish_switch` has let the home
  lock go and takes the two queues' locks lower first, as `steal_from`
  does, waiting, so it cannot fail. No new nesting with any lock outside
  `sched`.
* **The way out** (`keep_inside`, L.sched.99): with `PLACE` posted, one
  look at the mask a way out; outside, one decision (`schedule`, with no
  lock held and the preemption count zero, as FX-0503 asserts), whose
  switch takes the task off its queue and whose tail queues it where its
  mask allows. Repeated only for a mask set again, or a processor leaving
  service, while it moved: one round each. A task whose mask is the whole
  domain carries no bit and pays one load, as before.
* **The walk** is over a mask's `WORDS` (4) words and, for a push's
  destination, the 256 processor numbers a `CpuSet` can name: constant.
* **A return to service walks nothing** (L.sched.123, (A10)): a task whose
  stored mask names the returning processor again is moved at its next
  placement, pick, or way out, which `PLACE` makes it look at.
* **The fallback** (L.sched.123) is one comparison more at each placement:
  the stored mask against the in-service set, the domain when they do not
  meet. `PINNED_PROGRAMS` counts spawn pins only (`Task::spawn_pin`, set
  once at `Task::new`).

### 2.2af A pager's requests and its bounded wait (`object::pager`, K3)

A fault on, or a kernel copy into, an absent page of a pager-backed VMO
(`docs/microkernel/K3.md`) waits for the pager, and the item states the wait:

* **The wait** is bounded by the pager's own bound, set at `pager_create`
  between 1 ms and 30 s (`PAGER_WAIT_MAX_NS`): a thread waits for a pager
  at most 30 s plus one scheduling latency, then the fault is `SIGBUS` or
  the call's copy `FAULT` (H.MEM.22). It is a sleep on the request's wait
  queue with the deadline on the run queue's timeline, so a waiting thread
  holds no processor. The process's end ends it at once; a signal does not.
* **The registry's lock** (`PagerCore::requests`, a spin lock) is held for
  one walk of the pager's outstanding requests: at a fault's listing or
  join, at a supply's, failure's, dirty answer's or detach's ending, and at
  a waiter's leaving. Each task waits in at most one request, so the walk
  is bounded by the tasks faulting on that pager's VMOs. Nothing allocates
  under it: a request's record and its port room are had before, and the
  list keeps room for one more, grown with the lock let go (the consultant's
  2858 (2)). An ending takes at most 16 requests out per hold
  (`END_BATCH`) and wakes them after.
* **A supply** moves at most 256 pages (`SUPPLY_MAX_PAGES`); each object's
  pages lock is held for one pass over the range, never two objects' locks
  at once, and the aux VMO's mappers are shot down with no lock held.
* **A copy under a sleeping lock.** A kernel copy waits for a pager only
  where it may block, never under a spin lock (2858 (3)); where a sleeping
  lock is held across the copy, its other waiters wait up to the pager's
  bound with it, as Linux's `mmap_lock` holders do behind a slow
  `filemap_fault`. Known: a tmpfs or page-cache inode's I/O lock across
  `write(2)`'s copy-in from a buffer that is a pager mapping
  (`ferrix_vfs::tmpfs`, §2.2l); `Process`'s heap lock where a call copies
  under it. A `PAGER_VMO_NO_COPY_WAIT` VMO never makes a copy wait.

### 2.2r An RMRR's identity domain at bring-up (`iommu::pc::bring_up_vtd`, K2)

Before any program runs, once per VT-d unit whose RMRRs are honoured
(`L.iommu.73`), `vtd::Unit::attach_identity` maps each RMRR page at its own
address: at most 2^18 pages an RMRR (`ferrix_paging::vtd::rmrr::MOST_PAGES`,
1 GiB; the N150's is 17,408), and at most as many RMRRs as the DMAR's
length holds (24 bytes and a scope each, the table's length a 32-bit
field), each page one `mm::map_io` whose table writes are
cleaned and published as every domain map's are, then one flush. The
tables take at most one frame per 512 pages plus the levels above them
(35 frames on the N150), from the frame allocator, kept for the boot.
`plan_rmrrs` before it reads each page's frame state once
(`mm::frame_state`, the allocator's lock, a leaf, held per read) and
compares the RMRR with every memory-map region. The unit's `tables` lock
is held only inside `attach` and each map's table walk; the unit's
command gate across the flush and its wait, which is bounded as 2.2i
says. Nothing else runs then, so this is boot time, not a bound any
program waits on. At run time an identity domain adds to `Domain::pin`
and `unpin` one comparison of each page against its RMRRs (one range on
the N150), outside every lock. Since 2026-10-31 (`L.iommu.106`-`108`,
ledger 5366) a run of 512 of a pin's pages on a unit with `CAP.SLLPS` is
one entry write instead of 512, and its take-down one `unmap_range` of
2 MiB clearing at most 512 leaf entries (one, for a block), with the
domain's gate held and no spin lock; the walk's record cleans early every
8 noted writes (`Unpublished`'s `SPANS`), so on a unit that does not snoop
(the N150's `dmar0`, `ECAP.C` 0) a run's take-down costs at most 64 cleans
before the flush. A run is never longer than 512 of its pages mapped one
by one, so the pin's and the unpin's time only shrink.

### 2.2s An AMD-Vi unit (`iommu::amdvi`, 2026-10-24)

Memory, per unit, taken once at stage 10's bring-up and never given back:
the device table, one 2 MiB block (order 9, 65,536 entries of 32 bytes);
one empty table frame every blocked entry of a translating unit points at;
the command buffer's frame (256 commands of 16 bytes), the event log's (256
records) and the completion word's. Per function, at its first vector, one
4 KiB frame for its interrupt table (512 four-byte entries, 2 KiB used),
never given back, as its vectors are not; per domain, its root frame and
the tables below it, as VT-d's. Nothing is allocated per interrupt.

Time: every command batch is held inside the unit's `gate`, entered with
interrupts on wherever the caller may block; the hold is the commands'
writes, one tail register write and the wait for the completion word,
bounded by the unit's patience, 100 ms (2 ms for check R7's wait that
stores nothing). A batch carries at most 252 commands. Bring-up
invalidates every devid the IVHD names, two commands each: on nazuna
(devids 0x0003-0xFFFF) about 131,000 commands in about 520 batches, each
waited for; on QEMU a few dozen. Both halves of a device table entry are
written under the unit's `tables` lock, an `IrqSpinLock` held for the
writes only, never across a wait. A fault take reads one event record
under the `taken` lock. A function's first vector takes the unit's
`remaps` gate across its table's allocation, the entry's write and two
batches.

### 2.2u Generic device-tree publication (`discovery::tree`, 2026-10-26)

`docs/DRIVER-MODEL.md` step 1 (ledger 4475 D9, 4541 (7)). Every walk is
boot-only, inside stage 10's `publish`, before any program runs.

* **The claims lock** (`discovery::tree::CLAIMS`, a `SpinLock`). Held for
  one push per claim (`claim_kernel_use`, `use_window` before the seal),
  for the copy `claims()` makes once at the seal, and after the seal for
  `use_window`'s and `covered`'s scan of the claims, which allocates
  nothing. The claims are bounded by what was claimed before the seal: the
  nodes `claim_tree_uses` finds (at most the tree's nodes), each
  spin-table release address, the reserved ranges that are not the memory
  map's, the device windows mapped then, at most `early::EARLY_WINDOWS`
  (8) early windows, and board support's register windows. Nothing is
  pushed after the seal. A scan after the seal is a board window's map: a
  reboot's boot mode, a pixel clock change.
* **The walks.** `for_each_lineage` visits each node once, none deeper
  than `LINEAGE_DEPTH` (16). `Ownership::derive` walks the tree three
  times and `pages_of` against the claimed ranges, O(nodes x ranges).
  `Ownership::close` looks at each node once and finds it with
  `node_by_id`, a walk of the tree, O(nodes x tree); each reference
  resolves its phandle with another walk, O(references x tree), at most
  `MAX_REFERENCES` (64) a node. `find_generic` publishes at most
  `MAX_GENERIC` (256) nodes, each with a record of at most 4096 bytes
  (1 MiB at most in all). `withhold_shared_pages` compares every aperture
  page with every other, O(apertures squared). None of the walks holds a
  lock.

### 2.2y The crash hold (`fs::crashes`, load ring, 2026-10-24)

Tombstones step 2 (`docs/LOGGING.md` §21.7; the consultant's OK IF, ledger
lines 3501 and 3524). The hold is load-ring code; no core or item line
changes, and nothing here is on a path the item's own bounds name.

Time. **A fatal user fault may delay its process's end by at most 2 s
while `/dev/ferrix-crashes` is armed; at most 16 processes are held at
once.** The deadline is fixed at the fault (`HOLD_NANOS`, from the faulting
thread's own `wait_until_deadline`, no new timer) and no read extends it.
Within it the line waits at most `SETTLE_NANOS`, 200 ms, for the other
threads to park. Unarmed, a fault reads one atomic more (crash-1). A
crashing driver's or service's restart can therefore start up to 2 s later
while a collector runs (`docs/INIT.md` and devmgr's restart, T0's driver
restart); pid 1 is no exception.

Locks. The ring is one `SpinLock` (`RING`) over a fixed array of 16 slots,
held only to take, fill, read or free a slot -- never across a wake: the
reader's close collects the held pids under it and wakes their processes
after. The exclusion scan reads the faulting process's descriptor table
under that table's own lock, bounded by `RLIMIT_NOFILE` entries, with no
other lock held, and only while armed; it fails closed (a table that holds
the reader's description is not held). The faulting thread waits with no
lock held (a debug assertion on the preemption count).

Memory. None on the fault path beyond today's `crash_identity`: the ring is
static, the line is written on the stack (160 bytes). An open allocates its
one small object (`fallible::try_arc`, `ENOMEM` leaves the device unarmed).

### 2.2z Product signing's verifier (`ferrix-sigverify`, item, 2026-10-24)

`docs/SIGNING.md` §2.3 and §8.5. These are the verifier's own bounds,
`L.sigverify.11` (time) and `L.sigverify.12` (stack). No kernel path
reaches the verifier: the loader, init and `devmgr` call it from S4 on.

**Measured under Rust 1.97.1; to be re-taken under 1.99.1** (2026-11-06,
the toolchain move). Both board measurements below were built with Rust
1.97.1, and since then `src/lib/crypto/sha256/src/lib.rs` has changed too:
`finish` and `compress` read their words through `as_chunks` in place of
`chunks_exact`, for clippy 1.99's `chunks_exact_to_as_chunks`, with the
rounds untouched. So neither the build nor the source is the one measured.
The figures stand as measured under 1.97.1 until a DK1 run under 1.99.1
re-takes them; that board run is the product owner's to schedule.

Memory. **No allocation.** Every buffer is one the caller lends, the
largest being the 4 KiB block. The verifier's own state is a few SHA-256
states and 26-byte digit strings on the stack. The stack bound in bytes
comes from the loader's build in S4; until then `L.sigverify.12` stays in
the traceability baseline.

Time. The work is bounded by the type codes. For the product set it is
at most p × (2^w − 1) = 765 Winternitz steps per level, plus the K, Q and
h tree hashes.

**Measured on the DK1 (slice S2, 2026-10-24).** The board is an
STM32MP157D (Cortex-A7), its MPU at 650 MHz as U-Boot reports and the
cycle counter confirms (650,001 kHz against the 24 MHz generic timer).
The program ran from U-Boot's prompt with `go`, so it ran in the state
the UEFI loader runs in: U-Boot's MMU, I-cache on, D-cache write-through.
The verifier was built as the product builds it (`opt-level = 2`, fat
LTO, one codegen unit, frame pointers). PMCCNTR counted every cycle.
Cold means the first call after the program was loaded; warm is the min,
mean and max of the 10 calls after it.

**What was measured, exactly.** This was a manual board run, not a gate
row (board use: the customer's approval of 2026-10-24, "DK1 is plugged in
and can be tested", relayed by the product owner).

* The source was `ferrix-sigverify` and `ferrix-sha256` as landed in
  546080e4b. Their files are byte-identical on this landing.
* The build used Rust 1.97.1 for `armv7a-none-eabi`, with
  `-C relocation-model=static -C force-frame-pointers=yes` and the
  product's release codegen. It was linked at 0xC4000000 and made a raw
  binary of SHA-256
  `8397512cfb9d5a91d92a7ee12b3be807bb0fdaf41a5f68bd6dbc1d6e932aaca3`.
* The figures are the third run in the console log (lines 498-522 of
  `console-2026-10-24.log`). Two earlier runs were not used: one carried
  a placeholder in place of the chosen manifest, so it verified nothing;
  the other ran stale instructions, because `loady` does not invalidate
  the I-cache, and stopped on a data abort that reset the board. The
  cited run invalidated the I-cache first (`icache off; icache on`).
* "Cold" is the first call after the program was loaded over serial. It
  may be warmer than a boot from the card. The board ran on a 500 mA
  supply, which U-Boot warned about; at the confirmed 650 MHz this does
  not change cycle counts.

| Case | Chain steps | Cold | Warm (min / mean / max) |
|---|---|---|---|
| RFC 9858 A.4, `hss_verify` (H20, W4, L = 1) | 435 | 4,971,405 cycles = 7.65 ms | 4,956,373 / 4,956,413 / 4,956,612 cycles = 7.62 ms |
| A full 4 KiB manifest `verify`, H20 W4 L = 1, its body chosen from 2 million as needing the most steps | 555 | 6,214,025 cycles = 9.56 ms | 6,210,449 / 6,210,478 / 6,210,696 cycles = 9.55 ms |

From the two cases, one Winternitz step costs about 10,450 cycles (one
47-byte SHA-256 call measured 9,356 cycles on its own), and the fixed part
(K, Q, the 20 tree hashes and the parse) costs about 0.41 M cycles.

**The upper bound for one level, computed from those two measured points
and not itself measured**, is all 765 steps: about 8.4 M cycles,
**12.9 ms**. It is conservative on two counts:

* the slope includes the manifest body's own hash, which the second case
  has and the first has not;
* the checksum keeps any valid signature below 765 steps.

A two-level key (an HSS option, §4.3) would take about twice that,
25.9 ms. **The bound is 50 ms.** It holds with a margin of 3.9× for the
chosen L = 1, and 1.9× for L = 2. The design's estimate was 7.5 ms at
eBACS's SHA-256 cost. One SHA-256 call here costs 9,356 cycles against
eBACS's 3,044, slightly over the 3× slowdown the budget assumed; the
bound still holds with a 3.9× margin.

`L.sigverify.11` stays in the traceability baseline (ledger 3843 (12)).
This one manual run, with its extrapolated worst case, does not verify
it. It leaves the baseline in a later landing that brings:

* the bench into the tree, with a TOOLS.md row and its load, run and
  parse script;
* the criterion rewritten to "measured at 555 steps or more in the
  loader's cache state, with the 765-step bound computed from the measured
  step cost and fixed part, under 50 ms with a margin of at least 2";
* a run on matching sources.

A backlog row (`docs/backlog/p2.md`) owes that.

**SHA-256 throughput over 32 MiB of DRAM, as landed in S1:** 6.594 s,
127.7 cycles per byte, against eBACS's 28.24. That is 4.5×. It is the cost
of hashing a slot's blobs, not of the signature.

**Why it was slow (investigated 2026-10-24, before S4).** The same bench
program, on the same board in the same state, measured memory, cache and
codegen apart, against references. One raw binary held all the variants
(`shabench2.bin`, SHA-256 `26eb14af6ddff9c7…`); each agreed with the
others' digest. Figures are cycles per byte over 32 MiB of DRAM. The
figure over 4 KiB held in L1 is within 3% of each.

| What | cycles/byte | 32 MiB |
|---|---:|---:|
| Reading 32 MiB (a word XOR loop) | 0.89 | 0.05 s |
| Copying 16 MiB | 1.07 | -- |
| `ferrix-sha256` as landed in S1 | 127.7 | 6.59 s |
| `ferrix-slots`' SHA-256 before S1 | 57.0 | 2.94 s |
| Textbook Rust (64-word schedule) | 52.4 | 2.71 s |
| Unrolled rounds over a 16-word ring | 44.5 | 2.30 s |
| `sha2` 0.10.9, its software backend | 40.4 | 2.08 s |
| CRYPTOGAMS `sha256-armv4` (from `ring` 0.17.14), integer | 30.2 | 1.56 s |
| CRYPTOGAMS `sha256-armv4`, NEON | 28.5 | 1.47 s |
| The 157D's HASH1 peripheral, fed by the CPU, no DMA | 7.4 | 0.38 s |

* **Memory and cache are not the cost.** A read runs at under one cycle
  per byte, and in-cache and DRAM figures agree. U-Boot's DRAM sections
  are write-back (TEX 000, C 1, B 1), although `dcache` prints
  "writethrough". Remapping the region write-back write-allocate changed
  nothing.
* **Codegen settings are not the cost.** `-C target-cpu=cortex-a7`
  changed nothing; `opt-level = 3` gained 2.5%. Thumb-2 was not measured
  (no prebuilt library for `thumbv7a-none-eabi`), and the loader builds
  for ARM mode.
* **The cost was ours.** S1's rewrite shifted the 16-word schedule one
  place every round (48 × 16 moves per block) and copied input byte by
  byte into the block buffer. That made it 2.2× slower than the code it
  replaced.

**The fix (S4).** Whole blocks are compressed straight from the input,
and the 64 rounds are written out over a 16-word ring with constant
indices. It runs at **44.4 cycles per byte, 2.29 s per 32 MiB**, within
10% of `sha2`'s software backend. The CAVP vectors pass unchanged.

The figures below are from the landing source: `src/lib/crypto/sha256/src/lib.rs`
of SHA-256 `c7847ca9be82eeb353aaf9dae7a41320c88f84d1792dba12f9c2022d271214fd`,
built with Rust 1.97.1 into `shabench4.bin` (`b634bda22106631036db48b2…`,
`run4.out`) and `sigbench-s4b.bin`, the S2 program on that source
(`da0434ca500a739c9f9f15edd0a50c18…`, `run-sig-s4b.out`). An earlier build
of the fix, taking `&[u8]` in place of `&[u8; 64]`, measured the same to
within 0.2% (`run3.out`, `run-sig-s4.out`). The verifier is 2.7× faster
than S1's:

| Case | Chain steps | Cold | Warm (min / mean / max) |
|---|---|---|---|
| RFC 9858 A.4, `hss_verify` | 435 | 1,870,902 cycles = 2.88 ms | 1,832,355 / 1,832,445 / 1,833,089 cycles |
| The near-worst 4 KiB manifest `verify` | 555 | 2,316,563 cycles = 3.56 ms | 2,313,030 / 2,313,049 / 2,313,186 cycles |

One step costs about 4,006 cycles (a 47-byte SHA-256 call is 3,370, 1.1×
eBACS), and the fixed part about 0.09 M. **The computed 765-step bound is
about 3.15 M cycles, 4.85 ms**, a margin of 10× against the 50 ms bound
(about 9.7 ms and 5× for L = 2). The S2 figures above stay as the record
of the landed S1 code.

**On x86-64 (slice S4, the signed A/B gate).** The loader prints each
signed start's decision in counter ticks: header decode, policy block
parse and one H15 manifest verify, under KVM on nazuna's Ryzen 9 9900X,
whose invariant TSC runs at its 4.4 GHz base clock. Eight starts of
`test-ab-boot-signed` took 1.73 to 2.59 M ticks, about 0.39 to 0.59 ms
(`~/.local/share/ferrix/signing-bench/s4-signed-local7.log`; the landing's
gate row repeats it). That is a development build of the loader on a
development H15 key; the bound above, from the DK1, stays the worst case.

**Slot hashing in the loader** is then about 2.3 s per 32 MiB of kernel
and initramfs on the DK1, still not AB-BOOT §4's "well under a second".
What closes the rest:

* Assembly (CRYPTOGAMS, 1.5 s) adds a SOUP unit in the item for a 1.5×
  gain, so it is not taken.
* HASH1 (0.38 s) is 6× faster than the fix. It is reachable from the
  normal world at U-Boot time: its clock is RCC_MP_AHB5ENSETR bit 5, its
  registers at 0x54002000, and the DK's OP-TEE does not secure it (ETZPC
  id 8). A peripheral in the trust path needs its own argument, which is
  for the consultant: a fault in it gives a wrong digest, which the
  manifest's signature does not cover. The comparison would fail closed
  on most faults, but a peripheral that returns the expected digest
  regardless would pass any image. S4 uses software and states the cost.

The S2 program and its data, the raw binaries with their SHA-256, and the
board's console log are kept in `~/.local/share/ferrix/signing-bench/dk1-s2/`;
the investigation's bench, its variants, binaries (`SHA256SUMS`), runs and
`FINDINGS.md` in `~/.local/share/ferrix/signing-bench/dk1-sha/` (ledger 3988).
The board was not written: the program went over the serial line with
`loady`, and the board was left booted as it was found.

**The debug log under `personality=user` (L.device.84-85, BA.6).** `DEBUG_WRITE` copies one call's bound in, outside the console lock, and holds that lock for one line's output through the UART, as any kernel line does: its hold is a line's bytes at the port's rate, the same term the console already has, stated against HardRt. A process past its bytes a second is answered `SHOULD_WAIT` before any of that. `DEBUG_READ` (L.object.435) takes no lock and never waits: it copies one line of at most 2,024 bytes from the ring to a buffer of 2 KiB on its own stack frame, at most eight times when writers replace the lines under it, and then out once.

### 2.2aj The block ring's write reserve (`interfaces::block_ring`, load ring, 2026-11-08)

`L.device.86-87`, ledger 8275 (`docs/BTRFS-PRESSURE.md`, "Against Linux's
btrfs", W4). `RingDisk::write` copied each request's bytes into the heap
with an allocation that could not fail -- 128 KiB a request on NVMe, a block
of order 5 -- a candidate for the N150's FX-0008 "memory allocation of
131072 bytes failed" (record #7; the record has no trace, so not shown).

**Memory.** A request carries at most what the device takes at once, as its
HELLO said, and never more than `PAYLOAD_CAP`, 128 KiB, whole blocks
(`request_bytes`): a ring-3 driver cannot make the kernel copy or keep more.
Each disk keeps `RESERVE_ELEMENTS` (2) payloads of that size, made with the
disk at its first HELLO -- no memory for them refuses that HELLO -- and kept
for the disk's life, across its drivers' restarts, since a parked disk is
taken up by the next driver with everything it holds. At most 256 KiB per
disk, kernel memory charged to no job. A request's copy goes to the heap
first, fallibly; only a refusal takes an element.

**The hold.** An element is lent from the writer's copy until its request
leaves the requests map: collected after its answer, abandoned and then
answered, failed by the ring's end or the disk going offline, or refused at
submit (`DiskState::release`, `drop_abandoned`; the check counts lent and
free as always two). Its command is filled into a data region when one is
free, which waits for the device to finish earlier commands, so a hold is
bounded by the ring's own bounds: the device's completion, the read
patience (30 s) and `offline_if_silent`. The writer holding one waits on
nothing else.

**The wait.** A writer that finds the heap and both elements refused sleeps
on the reserve's queue, holding no lock, preemption on, and answers ENOMEM
`RESERVE_WAIT_NANOS` (1 s, on `timer::now_nanos`) after it began, however
often it is woken to find the element taken again; EIO at once if the ring
is over or the disk offline. A kill does not end it: the write is the
filesystem's, for everyone on the mount (`RingDisk::wait`).

**Locks.** `fill` copies a reserved payload into its region under the disk's
lock, with the element's lock taken inside it -- a copy of at most 128 KiB,
as a heap payload's was; a writer takes an element's lock holding no other,
so the disk's lock is never taken under an element's. The requests map's
entry is made inside a reserved section before the request is queued
(`fallible::insert`), so a refusal leaves nothing the ring could dispatch.

### 2.2ak A task's heap scope (`mm::heap_scope`, core, 2026-11-08)

`L.mm.140`, ledger 8337 (`docs/BTRFS-PRESSURE.md`, "Against Linux's btrfs",
W1-a). A guard marks the current task with a bound reservation; while it
lives, the task's task-context kernel-heap allocations are served by that
reservation's heap first (`L.mm.81`'s route, chosen by the mark rather than
the task's job), and past its room by the shared heap, each such counted
(`heap_scope_overruns`). The mark is one byte on the task, swapped in and
back by the guard, never read in interrupt context, and inherited by
nothing.

**Cost.** On every allocation the allocator already asks whether any
reservation is bound (`reservation::any_bound`, one load); only when one is,
it now reads the running task's mark too -- one more load through the
current task -- before it asks the job's reservation as before. A scoped
allocation that falls to the shared heap adds a counter and, for the check,
one load of `REFUSE_SHARED_FOR`; no other allocation reads it.

**What it promises.** Nothing new of the frames: a scope draws on the
promise its reservation already holds (`L.mm.76`-`L.mm.80`), a count of
frames, not runs. Which reservation, and how large, is its user's (W1-b,
W1-c), and so is the bound stated there.

### 2.2am A writable btrfs mount's edit reservation (`fs::btrfs`, `ferrix-btrfs-write`, 2026-11-09)

`L.object.225`, `L.btrfs.124`, `L.btrfs.125`, `L.mm.146`, `L.mm.138`; ledger
8337 (`docs/BTRFS-PRESSURE.md`, "Against Linux's btrfs", W1-b and W1-c),
8470 (CR.1). Each writable mount binds one K12 reservation as it is
mounted (none free: the mount runs as before W1 and says so once). Its
outermost operation or commit grows it, before its first change, to what is
drawn and the operation's bound, runs inside it as a heap scope (§2.2ak),
and gives the promise back when it returns.

**The promise.** At most R_MAX beyond what is drawn: 64 MiB or a 64th of
the frames the allocator manages, whichever is less
(`fs::btrfs::reserve_most`; about 12 MiB on the gates' 768 MiB machine, 64 MiB
from 4 GiB up; `certification-item.json`, `btrfs_edit_reserve_most`). It is
promised only while an operation of that mount runs, and one runs at a time
(the volume's lock), so the worst outstanding promise is R_MAX for each
writable mount with an operation in flight; between operations it is
nothing. Every promised frame raises every unreserved program's floor
(`L.mm.77`) for that time.

**The bound.** An operation is admitted for its need's nodes at
`node_frames(nodesize)` each -- twice the node's pages for its payloads
rounded to their size classes, a page for its list of items or pointers, a
page for its share of the maps that hold it -- and `OPERATION_FRAMES` (32)
besides: an edit's 64 nodes are 288 frames (1.1 MiB) at 4 KiB nodes, 672
(2.6 MiB) at 16 KiB, 2208 (8.6 MiB) at 64 KiB. A commit is admitted for
`commit_reserve` nodes (a sixteenth of the dirty set and 128) the same
way, and the mount commits first (`commit_due`, then `commit_if_heavy`)
once that would pass R_MAX. Measured through a model of the kernel's heap
(`ferrix-btrfs-write`'s `tests/reserve_bound.rs`, the real `ferrix-heap`
size classes and slabs): the worst leaf of one payload size takes 3, 9 and
32 frames against bounds of 4, 10 and 34 at 4, 16 and 64 KiB; 64 worst
16 KiB leaves take 375 frames of an edit's 672; scripts of every kind of
edit run with no allocation past the reservation.

**Where the bound fits (ledger 8544 O2).** The admission asks for
`min(bound, R_MAX)` beyond what is drawn, so "none past the reservation"
holds only for an operation whose bound is at most R_MAX. R_MAX is a 64th
of the frames managed below 4 GiB, so the bound fits from these amounts of
managed memory up:

| Node size | An edit (64 nodes) | From | A commit (at least 128 nodes) | From |
|---|---|---|---|---|
| 4 KiB | 288 frames | 72 MiB | 544 frames | 136 MiB |
| 16 KiB | 672 frames | 168 MiB | 1312 frames | 328 MiB |
| 64 KiB | 2208 frames | 552 MiB | 4384 frames | 1096 MiB |

A commit's bound grows with the dirty set (a sixteenth of it), and the
mount commits before an operation once the commit would pass R_MAX
(`commit_due`), so above these amounts every commit fits too. Below them
the operation is admitted for R_MAX alone: what it takes past that falls to
the shared heap, counted and said ("ran past its memory reservation"), and
a refusal there aborts the transaction as before W1; below the commit's
threshold `commit_due` holds whenever anything is dirty, so a commit comes
before every operation. A 64 KiB-node volume on the gates' 768 MiB machine
is such a case. The reference configuration is 16 KiB nodes (`mkfs.btrfs`'s
default) with at least 328 MiB managed (`certification-item.json`,
`btrfs_edit_reserve_reference`).

**Outside the bound** (`L.mm.140`, CR.1). A request above a page is a run of
frames, which a count of frames cannot promise: in a scope it goes as
outside one, fallible, and its refusal aborts the transaction as before W1.
Named and measured by the same test: a full leaf's item list
(`Vec<LeafItem>`, 48 bytes an item: 7632 bytes at 4 KiB, 31248 at 16 KiB,
125616 at 64 KiB), a full internal node's pointers (`Vec<KeyPtr>`, 40 bytes
each: 4840, 19720, 79280), an item's payload up to the node's body (16258
at 16 KiB, 65410 at 64 KiB; under a page at 4 KiB), and the commit's node
buffer. R6 widens the claim to them (ledger 8472 CR.2). The disk's own
reads, writes and flush suspend the scope (W1.3).

**The kill's margin (ledger 8544 O1).** The growth asks the kill while the
free frames are under the watermark, the outstanding promise and the
growth together, so a program can be killed with up to the growth -- at
most R_MAX -- free above the watermark, for a worst case the operation may
never draw: in the hog boot the kill came at 1679 frames free against a
watermark of 1487 (w1bc-pressure). Linux kills only when a real allocation
has failed. The trade is taken over answering ENOMEM to every btrfs
operation at the floor.

**Time.** The admission is one resize under the frame allocator's lock.
Refused for want of free frames, it is answered in at most 1024 rounds
(`L.mm.146`). A round reclaims clean cache, what the growth is short of and 32
pages more, at most 24577, and tries the growth again. A reclaim that gave all
it was asked for has cache left, whoever took the frames, and one that gave
part may have: no kill in the first 128 rounds of the one and the first eight
of the other. Past them, or once a reclaim gives nothing, the round asks the
machine-wide kill (`L.mm.138`), which waits a millisecond while a victim ends.
So the time has two parts: the kills' waits, about a second in all, and the
reclaims, each a walk of the list of cached files, twice round when it falls
short, and the shrinker's. After one that found nothing the next eight rounds
make none, so of 1024 rounds of a machine with no cache left 114 walk the
list; one whose reclaims give part without end walks it 1024 times, and what
they gave is what bounds it. Until 2026-12-31 the reclaims ended at eight and
the kills went on alone, one each quarter of a second: test-btrfs-stress, one
program of four threads turning from reading to writing on 500 MiB, had the
disks' five drivers killed in a second, in 2 of about 99 boots on record.
All of it is with the volume's sleep lock held, so the mount's
other users wait that long, as they waited for the same reclaims and kill
in the middle of an edit before W1. A refusal after them answers ENOMEM
with nothing changed.
### 2.2am The large-request area (`mm::large`, core, 2026-11-09)

`L.mm.141`-`L.mm.145`, ledger 8481 and 8503 (`docs/ROBUSTNESS.md` §2.6,
R6). A heap request above a page that the buddy refuses as one run is served
from single frames mapped into an area set aside at boot.

**Memory, at boot, never given back.** The area's span: an eighth of RAM
between 64 MiB and 2 GiB on the 64-bit pair, a quarter between 16 MiB and
128 MiB on ARMv7-A, a whole number of 2 MiB. Its page tables: one
page-level table per 2 MiB and the few above them, `area / 512` bytes
(128 KiB for 64 MiB, 4 MiB for 2 GiB). Its side arrays: 16 bytes of buddy
entry and 4 bytes of lazy-list word per 8 KiB unit, `area / 410` bytes. The
boot report's frame figures move by these.

**Address space.** A request of `n` pages takes a block of the smallest power
of two of 8 KiB units holding `n + 1` pages: at most twice its size, guard
included. A full area answers a refusal, which goes on to the next fallback
(today's answer), never a panic.

**Interrupts-masked time.** The large path takes the area's lock (one
O(`MAX_ORDER`) buddy operation, or an O(1) list operation) and the frame
allocator's lock (one order-0 take or free), never nested and never inside
`TABLES` or `HEAP`. Each hold is short; a request makes `n` frame takes and
`n` leaf stores, a free `n` leaf clears with their invalidations. Measured at
stage 9 for the largest request, 4 MiB (`n = 1024`), with interrupts masked
around the whole request:

| Build (gate log, on 35cf4afe6) | Allocation | Free | Purge after it |
|---|---:|---:|---:|
| x86_64, KVM, 4 processors (`r6d-x86`) | 593 us | 418 us | 502 us |
| aarch64, TCG (`r6d-a64b`) | 2,610 us | 4,277 us | 89 us |
| armv7a, TCG (`r6d-v7`) | 3,876 us | 11,021 us | 98 us |
| armv7a, TCG, `--smp 2` (`r6d-v7s2`) | 2,330 us | 4,572 us | 47 us |

The largest seen per build, over these rows and the earlier ones on
beca80825 (`r6c-*`), is the bound to use: x86_64 618 / 440 / 532 us,
aarch64 2,846 / 4,585 / 137 us, armv7a 3,876 / 11,021 / 98 us. TCG is QEMU
and not hardware.

On the Arm pair a masked free issues `n` broadcast invalidations, which is
most of its time under TCG. A request in interrupt context is held to the
same figures, linear in its pages: `n` frame takes and leaf stores to make,
`n` leaf clears and invalidations to free. **Argued assumption, not
checked:** no interrupt handler of the kernel asks the heap for more than a
page today (read 2026-11-09). A new such site is caught by review of any
heap allocation on an interrupt path, and once R13's run-time counter of
allocations with the preemption count raised is built, by its list; until
then this paragraph's figures are the bound such a site would meet.

**The purge.** One at a time, only where the caller may block (interrupts
enabled, preemption count 0, not in an interrupt): the area's lock for the
detach (O(1)), one `smp::flush_tlb_everywhere` with interrupts enabled (its
own bound, §2.2 of the shootdown), and then the area's lock once per block
for its give-back (O(`MAX_ORDER`) each). A free in any context and a
reservation's unbind make no purge: past an eighth of the area's units a
free asks the reaper for one, and an unbind does while frames are kept
(F-104's gate, ledger 8665). An allocation that may block purges first when
one is wanted, at the cost of one load. So the lazy list holds an eighth of
the area's units plus what frees add before the next such allocation or the
reaper's next pass, whichever is first, and its hard bound, and the kept
frames', is the area: an allocation that finds no address space purges
where it may block. `sched::leftovers::nudge` wakes the reaper
at the end of every interrupt, every switch and the idle loop's look; its
pass is then a fair task's turn at `NICE_0_WEIGHT`, not an interrupt's
latency. The reaper's
purge for a masked free was measured at 1.0 ms (x86_64 KVM) and 1.2 to 1.4 ms
(the Arm pair under TCG).

**Frames held by a purge (x86-64 only).** Where the TLB invalidation is
local, a freed block's frames stay allocated until the purge's shootdown has
returned (`H.MEM.17`); they count as used against the watermark meanwhile.
At most they are the pages of the lazy units above, and the boot report
prints the most ever held. A purge runs before a heap reclaim counts a
failure, before the heap's kill, before the program-memory OOM kill and
before a reclaim for a refused charge (R6F.7), so no program is killed for
frames a purge gives back. On the Arm pair the frames go back at the free.

**Cost elsewhere.** The heap's fast paths and size classes are unchanged:
the large path is reached only where the buddy refused. `dealloc` gains one
subtraction and one compare with constants on every free; `take_frames`
gains one load for a run (the check's hook); `nudge` two loads instead of
one. A 32 KiB allocation and free by the large path itself costs 9.7 to
10.5 us on x86_64 KVM against 0.65 us through the buddy (the purges'
shootdowns included; 59 us against 3.0 on aarch64 TCG, 75 to 120 us against
3.4 to 5.4 on armv7a TCG), paid only where the buddy has no run. The stage 9
check takes 14 ms on x86_64 KVM, 76 ms on aarch64, 92 to 153 ms on armv7a.

## 3. Why F-24 is not closed, and F-23 is

A document that says "the property does not hold" is not a closed finding, and
recording it as one would be the exact failure this directory exists to avoid.
F-24 is restated against this analysis rather than struck out.

F-23 closed on 2026-09-26 because what it described stopped being true, and a
gate and a boot check say so: no allocation in the item's product code is
fatal except at bring-up. What it did not describe, a bound, stays unclaimed,
and says so in §1.5.

### 2.2an An anonymous mapping made beside another (`AddressSpace::place_beside`, 2026-11-12)

`docs/ANON-MERGE.md`, `L.user.242`-`244`. A private anonymous `mmap` or `brk`
step, under its space's layout lock and then its space lock, tests that the
new range is free (one binary search) and looks up its two neighbours in the
map (two more, O(log regions)) and, for the one it takes, holds that
object's pages lock once (`Vmo::join_window`): a probe of the held pages and
of the frames over the window and the k pages present there taken out, O(log
pages + k), into a list allocated fallibly (none, the window declined and a
new object made as before), and the object's length raised.
That is a new site of a pages lock under the space lock, the order every
fault already takes. The pages taken are retired after the space lock goes,
as `give_back`'s are. Nothing else is allocated: a reuse saves the object,
its `Objects` charge, its mapper record and its table entry.

What it moves elsewhere: an object now covers what were many objects (Wine's
reserve, a `brk` heap), so a walk of one whole object under its pages lock
(`Vmo::fork`'s copy, the OOM reaper's take) covers more pages at once,
bounded by the same pages as the many walks before it; and a whole-space or
large unmap reaching k regions of that object asks its one cover for 2k + 1
runs in one list (`docs/ANON-MERGE.md` §5.5, about 3 MB at k = 60,000),
which `fix/exit-unmap-sort`'s design (d) owns at the exit. Since D2 the
exit asks for no runs: its emptying forgets the object's views and drops
it, allocating nothing (1.2, "An exit's emptying").

### 2.2ai A processor's reservations (`schedule=edf`, 2026-11-05)

`ferrix-sched-edf`, under the queue's lock, with interrupts masked: a pick, a refill's look and each of the
fair-beside-it answers scan **at most 32 entries**, a bound of the array, with no allocation after construction.
A reservation's `Task` holds its slot as any task does; the table is in `CpuQueue`, about 4 KiB a processor. Refills
are at most one per millisecond per reservation (`LEAST_PERIOD_NS`), so at most 32 timer events a millisecond on one processor.
No timing figure is claimed; `K9.md` §2a names what a hard throttle holds up.

### 2.2aa Parked hardware threads (`smt=off`, 2026-10-21)

A thread `smt=off` parks (`arch::x86_64::smp::park`, `L.x86_64.184`) does
no work after it reports in: its last store is its record's `parked` word,
and then it halts with interrupts masked for good. It holds no lock and
allocates nothing once parked; its bring-up allocates what a processor's
does (a kernel stack and the GDT's interrupt stacks, once, at boot, never
freed). Nothing waits on it after `start_secondaries`, which waits for its
report as it waits for a processor's, at most `START_TIMEOUT_NANOS`. An NMI
it takes counts one and returns to the halt; a machine check stops the
machine as FX-9005 from it, through the report every processor's takes.
Stage 4's `smt` check walks the processors' records twice over
(O(processors squared), at most 256 squared comparisons, once a boot) and
the parked records once.

