//! Explanations for features outside the micro shape.

use super::Explanation;

/// For `check_allocation_failure` in `stages_check.rs`.
pub static STAGE9_ALLOCATION: Explanation = Explanation {
    code: "FX-0902",
    title: "an allocation failure was not survived",
    meaning: "`object::alloc_check::run` makes allocations fail on purpose and requires the \
              kernel to carry on (finding F-23). An `Arc` and a map insert must complete on \
              the reserve their section filled when the heap refuses inside it, and must \
              fail before they start when the reserve cannot be filled. Then one process \
              drives rounds of native calls that allocate while every `n`th fallible \
              allocation of its task fails: each call must succeed or answer `NO_MEMORY`, \
              some must do each, no frame may leak, and a round with nothing failing must \
              succeed whole. Last, a decommit of a mapped object with every allocation \
              failing must give back every page and leave no translation to one. A kernel \
              failing this has an allocation failure that corrupts state, leaks, or is \
              reported as something it is not.",
    causes: &[
        "A caller of `crate::fallible` turned an `AllocError` into a status other than \
         `NO_MEMORY`, or dropped it and carried on with state half changed.",
        "An error path freed nothing it had taken, so the frame window saw a leak.",
        "The reserve in `mm/reserve.rs` was not drawn on when the heap refused inside a \
         section, or a section went ahead with its reserve unfilled.",
        "Taking pages out of an object needed memory it could not get, and kept a page, \
         lost one, or left a space still translating it (`user/vmo.rs`'s chunked and \
         one-at-a-time fallbacks).",
    ],
    see: "src/kernel/src/object/alloc_check.rs; src/kernel/src/fallible.rs; src/kernel/src/mm/reserve.rs; \
          docs/certification/MEMORY-AND-TIMING.md",
};

/// For `check_native_refusals` in `stages_check.rs`.
pub static STAGE9_REFUSALS: Explanation = Explanation {
    code: "FX-0903",
    title: "a native call accepted what the ABI says it refuses",
    meaning: "`syscall::native_check::run` drives the native calls from a process of its \
              own with what each must refuse: a handle of another kind (`WRONG_TYPE`), one \
              without the right the call needs (`ACCESS_DENIED`), one named twice in a \
              message (`INVALID_ARGS`), a send whose cycle check would walk past its bound \
              (`TOO_BIG`), a copy through a VMO a device reads past the caches \
              (`BAD_STATE`), a clock asked for with an unknown option or zero hertz, and a \
              handle table with no room (`NO_HANDLES`) from a duplicate, a create and a \
              read. A refused call must leave what it was given where it was: the handle \
              named twice still open, the endpoint a refused send carried still the \
              sender's, a packet whose buffer faulted and a message a full table could not \
              take still queued for the next attempt.",
    causes: &[
        "A handler checked rights before the object's kind, or not at all, or turned a \
         handle table's refusal into another status.",
        "A refused call took a handle, a packet or a message it then had nowhere to put.",
        "The cycle check's walk bound in `object/channel.rs` changed without the check.",
    ],
    see: "src/kernel/src/syscall/native_check.rs; src/kernel/src/syscall/native.rs; \
          src/kernel/src/object/channel.rs; src/lib/kernel/objects",
};

/// For `check_services` in `stages_check.rs`.
pub static SERVICES: Explanation = Explanation {
    code: "FX-0904",
    title: "a service the item leans on failed its self-check",
    meaning: "`service_check::run` drives the small services the rest of the item leans on \
              in the shapes a passing boot does not: a registration list past its bound, a \
              device's claim while its driver lives and after it has gone, the lowest free \
              node number, a boot-mode word on a machine that keeps none, `devmgr` asked to \
              bind a device that does not exist and one that already has its driver, the \
              IOMMU gate's waits past their deadline and past their patience, and the \
              sentences the interrupt table, init, the copy layer and the DMA fault audit \
              report failures with.",
    causes: &[
        "A list took a registration past its bound, or gave them back out of order.",
        "A quiesce went ahead under a live driver, or a cancelled one was not told so.",
        "`devmgr` answered a request it should refuse, or answered with the wrong error.",
        "A failure's wording changed without its documentation.",
    ],
    see: "src/kernel/src/service_check.rs; src/kernel/src/hooks.rs; src/kernel/src/claim.rs; \
          src/kernel/src/discovery/devmgr.rs; src/kernel/src/iommu/check.rs; src/kernel/src/iommu/gate.rs",
};

/// For `check_quotas` in `stages_check.rs`.
pub static STAGE9_QUOTAS: Explanation = Explanation {
    code: "FX-0905",
    title: "a job quota did not bound what it claims to",
    meaning: "`object::quota_check::run` drives the quotas the Security Target claims as \
              FRU_RSA.1 through the paths a program's use takes: a fork loop in a job with a \
              task limit, a user space faulted in as a task of a job with a memory limit, \
              objects made in a job with an object limit, and spinning tasks in two jobs on \
              one processor. Each limit must refuse at exactly its value, anywhere above the \
              job, while a sibling job goes on; one task alone in its job must keep about \
              half a processor against eight in another; and every counter must read zero \
              and every quota slot be given back once the jobs are empty and gone. A kernel \
              failing this lets one job take memory, tasks, objects or processor time from \
              the rest (T.EXHAUST).",
    causes: &[
        "A charge site stopped charging, or a free path stopped uncharging: a frame, a task \
         or an object freed without `object::quota` hearing of it.",
        "A charge walked up the tree wrongly, so a limit above the job did not refuse, or a \
         refused charge left part of itself counted.",
        "A task's weight stopped following its job's share (`quota::effective`, \
         `CpuQueue::follow_group_share`), or its job's load was not kept as it came and went.",
        "A slot was not given back as its last hold went, or was freed while still held.",
    ],
    see: "src/kernel/src/object/quota.rs; src/kernel/src/object/quota_check.rs; src/kernel/src/mm.rs; \
          docs/certification/IMPLEMENTATION.md",
};

// CHECKS-ONLY: stages_check.rs
/// For `check_pager` in `stages_check.rs`, when `object::pager_check::run`
/// fails.
#[doc(hidden)]
pub static STAGE9_PAGER: Explanation = Explanation {
    code: "FX-0915",
    title: "a pager-backed VMO's fault, wait or dirty tracking was not as K3 states",
    meaning: "`object::pager_check::run` (docs/microkernel/K3.md section 6) serves pagers from \
              a check process and faults their VMOs from threads of client processes in two \
              jobs: a fault on an absent page must send one page request, shared by threads of \
              one job and not across jobs, and be resumed by a supply with the bytes supplied; \
              a failed, timed-out, closed or killed wait must end without its page and never \
              before the pager's bound, the first three audited; a kernel copy must wait, or \
              fail at once for a NO_COPY_WAIT VMO; a Clean page must never be mapped writable, \
              a write-back must take the write right away before it returns, and only Clean \
              pages may be cleaned or decommitted; and the calls must refuse as specified. A \
              kernel failing this lets a pager stall a process for ever, hand it zeros for a \
              file's page, or lose a write from the dirty set (H.MEM.22, H.MEM.23).",
    causes: &[
        "An absent page of a pager-backed VMO was committed as zeros: `Vmo::sourced` or \
         `commit_page` no longer treats it as the pager's.",
        "A request's wait ignores its deadline, the pager's close, or the process's end \
         (`object::pager`'s `PagerLink::wait`, `PagerCore::close`).",
        "Requests are coalesced across jobs, or `PAGER_OP_FAIL` fails requests it was not \
         named for.",
        "A Clean page is installed writable, or `writeback_begin` leaves a translation \
         writable, so a write marks nothing (`user/space.rs`'s `resolve`, `Vmo::writeback_begin`).",
        "A supply moved a page it must refuse (held, shared, uncommitted) or took one from a \
         VMO that is not anonymous.",
    ],
    see: "src/kernel/src/object/pager.rs; src/kernel/src/object/pager_check.rs; \
          src/kernel/src/user/vmo.rs; src/kernel/src/user/space.rs; docs/microkernel/K3.md",
};

/// For `check_kernel_memory` in `stages_check.rs`, when `fs::kmem_check::run` fails.
pub static STAGE9_KMEM: Explanation = Explanation {
    code: "FX-0906",
    title: "the kernel heap a job drove through the Linux calls was not bounded by its job",
    meaning: "`fs::kmem_check::run` fills a job with a small memory limit with each kind of \
              object a program can make and keep through the Linux calls -- files in a \
              tmpfs, pipes, socket pairs, descriptors in flight, epoll registrations, \
              eventfds, regions of an address space, record locks, semaphore sets, and mount \
              namespaces copied from one of 64 mounts -- until one is refused. Each must be \
              refused with ENOMEM by the job's limit and not by something else, with the \
              job's memory never past its limit and its kernel-memory count above zero; a \
              sibling job must still make one; and once the objects are gone every byte \
              charged must have come back. A kernel failing this lets one job take the \
              kernel heap from the rest through a path its memory limit does not see \
              (certification finding F-37, T.EXHAUST).",
    causes: &[
        "An allocation site stopped carrying a `ferrix_kmem::Charge`, or made the object \
         before charging it, so a refusal left something behind.",
        "A charge was made to the wrong job: a buffer's growth to the running task where it \
         belongs to the object's maker, or the other way round.",
        "An object outlived what held it -- a cached dentry, a weak reference, a queue that \
         kept its room -- so its charge never came back.",
        "The kernel's account was not installed as the first job was made \
         (`quota::install_kernel_heap`), so nothing was charged at all.",
    ],
    see: "src/kernel/extensions/personality/linux/src/fs/kmem_check.rs; src/lib/kernel/kmem/src/lib.rs; src/kernel/src/object/quota.rs; \
          docs/certification/IMPLEMENTATION.md W-15",
};

/// For `check_allocators_and_traps` in `stages_check.rs`, when `mm::check::memory_check` fails.
pub static STAGE2_ALLOCATORS: Explanation = Explanation {
    code: "FX-0203",
    title: "the memory allocators failed their self-check",
    meaning: "`memory_check` exercises what every later subsystem assumes about memory without \
              checking. The frame allocator must hand out distinct, aligned blocks and get \
              back exactly the frames it gave; the heap must hold what a `Box`, a `Vec` and a \
              `BTreeMap` put in it, give everything back, and keep at most one slab page per \
              size class. The vmap arena must hand out distinct, zeroed, guard-paged ranges, \
              change their permissions in the page tables, map device windows at the right \
              offset within the page and refuse one over the kernel's own image, and free all \
              of it without leaking a frame, and a \
              kernel stack must be aligned, writable at both ends and guarded at both ends. \
              A broken property here would otherwise show up as corruption in whichever \
              subsystem first relied on it.",
    causes: &[
        "The frame allocator was given too little memory for the check: `no frame \
         available`, `no sixteen-frame block available` and `handed out nothing` mean it \
         ran out, not that it is wrong.",
        "A change to `src/lib/kernel/frame` or `src/lib/kernel/heap` broke their bookkeeping, so the free frame \
         count or the heap's balance does not return to where it started.",
        "A change to the page table code left a mapping behind on unmap, or made a \
         permission change the descriptors do not show.",
        "`vmap::map_device` mapped a range touching the kernel image (`a device window over \
         the kernel image was mapped`): the refusal `mm::overlaps_image` makes is gone, or \
         memory bring-up did not record where the image is.",
    ],
    see: "src/kernel/src/mm/check.rs memory_check; src/lib/kernel/frame; src/lib/kernel/heap; \
          src/lib/kernel/paging; src/kernel/src/vmap.rs; docs/ROADMAP.md stage 2",
};

/// For `kmain` in `main.rs`, when `trap_check` fails.
pub static STAGE3_TRAPS: Explanation = Explanation {
    code: "FX-0301",
    title: "a deliberate trap did not come back correctly",
    meaning: "`trap_check` raises two breakpoints and requires both to reach the handler and \
              return to the next instruction with a canary register intact, which proves the \
              entry path restores what it saved. It then writes to three unmapped pages in \
              the on-demand window, requiring the fault handler to map each faulting page, \
              the write to retry and read back, the rest of each page to be zero, and the \
              frames consumed to be one per page plus at most one per table level. Every \
              fault the kernel resolves rather than reports goes through this path, which is \
              how demand paging works from stage 6. On x86-64, `check_exception_entry` runs \
              after stage 7's checks and requires three more traps to come back: an NMI sent \
              to the processor itself, hardware breakpoints on the `SYSCALL` trampoline's \
              first instruction and its `sysretq` while a program makes calls, and a \
              breakpoint on code the `#DB` handler runs, which must not fire inside it.",
    causes: &[
        "The architecture's trap entry or exit does not save or restore a register the frame \
         carries, or `arch::advance_past_breakpoint` returns to the wrong instruction.",
        "On x86-64, a paranoid entry that decides `swapgs` from the saved CS rather than from \
         `GS_BASE`, so a breakpoint in the trampoline runs its handler with the program's GS \
         (the message says so), or one that does not clear `DR7`, so the nesting check \
         stops with FX-9006.",
        "On x86-64 under an accelerator or emulator that does not deliver an NMI sent through \
         the local APIC, or does not implement debug registers, the check says the NMI never \
         arrived or a breakpoint did not fire.",
        "Something mapped an address inside `mm::DEMAND_WINDOW` before the check ran, so the \
         window was already mapped.",
        "Mapping a page in a region that already had its tables cost more than one frame, \
         which points at the page table code allocating a table it already had.",
    ],
    see: "src/kernel/src/main.rs trap_check; src/kernel/src/trap.rs handle_page_fault; \
          docs/ROADMAP.md stage 3",
};

/// For `kmain` in `main.rs`, when `console::output::check` fails.
pub static CONSOLE_OUTPUT: Explanation = Explanation {
    code: "FX-0504",
    title: "console output did not go out by interrupt",
    meaning: "Once the scheduler runs, `console::output::check` writes one line to the console \
              from a task, as a program's `write(2)` does, and requires the writer to have left \
              the port's transmit interrupt everything past the first burst it put into the \
              port itself, the ring to have emptied within two seconds, and no writer to have \
              found the port stalled and polled the ring out. A failure means program output \
              is again being polled out of the port with interrupts masked, or the interrupt \
              stopped coming partway. One failure does not stop the boot: a task's write left \
              in the ring while the transmit interrupt sends nothing for 50 ms, or still there \
              two seconds later, the interrupt never having come (the N150 box's COM1), makes \
              the port polled from then on with an `output   WARNING` line, and \
              `cargo xtask test-boot` fails every reference boot that prints that line.",
    causes: &[
        "The transmit interrupt is never raised or never reaches the handler: the port's \
         enable bit in `arch::console::transmit_interrupt` is wrong for the port (on an \
         STM32 USART it depends on whether firmware enabled the FIFO), or the interrupt the \
         receive side installed is not the one the port raises.",
        "`console::emit` stopped choosing `output::write_waiting` for a task that may sleep, \
         so a task's write is polled out under the port's lock again.",
        "The check ran from a context that cannot sleep, which `sched::may_block` reports; \
         `kmain` calls it straight after the scheduler is started.",
    ],
    see: "src/kernel/src/console/output.rs check; src/kernel/src/console.rs emit",
};

/// For `kmain` in `main.rs`, when `logctl::check::run` fails.
pub static LOG_CONTROL: Explanation = Explanation {
    code: "FX-1008",
    title: "the log core did not serve the kernel log to a driver",
    meaning: "A driver whose device may carry the kernel log off the machine -- the Pixel 7's \
              USB serial port -- reads it over a log control channel (`src/lib/proto/logctl`). The check \
              claims the log as `log_control_create` does and plays the driver: a READ must be \
              answered with DATA holding the log's oldest bytes, the next READ with the bytes \
              after them, a second reader must be refused while the first holds the log, a \
              driver that sends DATA must be refused and its claim ended, and a claim must end \
              when its channel closes. A failure means the driver on the phone would get \
              nothing, get the log out of order, or keep the log from the next driver after it \
              went.",
    causes: &[
        "The log core's task does not answer: it waits for the console to wake it, which the \
         console never does, instead of looking again every `logctl::POLL_NANOS`.",
        "The reader's cursor does not start at the log's beginning, or `Ring::read` does not \
         move it past what it copied.",
        "The claim is not let go when the task ends, so `CLAIMED` stays set and every later \
         `log_control_create` answers `ALREADY_BOUND`.",
    ],
    see: "src/kernel/extensions/device/logctl/src/interfaces/logctl/check.rs; src/kernel/extensions/device/logctl/src/interfaces/logctl/mod.rs; src/lib/proto/logctl",
};

/// For `check_speculation` in `stages_check.rs`, when `arch::check_speculation` fails.
pub static SPECULATION_DEFENCES: Explanation = Explanation {
    code: "FX-0307",
    title: "the side-channel defences did not hold",
    meaning: "`arch::check_speculation` runs after stage 7's programs and requires the clamp \
              that bounds a program-chosen index to return an index inside its bound unchanged \
              and one outside it as zero (unchanged in a build made with `--mitigations off`), \
              every running processor to have recorded what it applied, nothing written to a \
              processor -- `IA32_SPEC_CTRL`, `EFER`, `SCTLR_EL1` -- to have failed to read back, \
              a switch barrier to have been issued where any processor's plan has one, since \
              programs in different address spaces have run by then, and none by a processor \
              whose plan has none. The defences stand between a \
              program and a speculative read of another's memory or the kernel's.",
    causes: &[
        "A hypervisor that advertises a speculation control in `CPUID` and drops writes to it, \
         which is what a read-back failure on one processor usually is.",
        "A secondary start path that stopped calling the architecture's `apply_this_cpu`, so \
         a processor runs programs without the boot processor's defences.",
        "On `AArch64`, a switch barrier issued from another processor's decision: each core \
         decides for itself, and the barrier is read from the switching core's own bit.",
        "A change to `install_user_root` that stopped calling `speculation::entered_space`, \
         which is where every switch barrier is issued.",
        "A change to an architecture's `clamp_index` that lets an out-of-bound index through.",
    ],
    see: "src/kernel/src/arch/speculation.rs; src/kernel/src/arch/speculation_check.rs; \
          docs/certification/SPECULATION.md",
};

/// For `check_user_memory` in `stages_check.rs`, when `user::check::run` fails.
pub static STAGE6_USER_MEMORY: Explanation = Explanation {
    code: "FX-0601",
    title: "the memory a process is built from failed its self-check",
    meaning: "`user::check::run` tests the objects stage 6 builds processes from. A VMO must cost \
              nothing until a page is committed, commit each page once and zeroed, and give \
              every frame back when dropped; an address space must refuse mappings outside the \
              user half, resolve faults inside its regions and refuse the rest; the processor, \
              with the space installed, must write through a user address into the frame the \
              tables name; fork must share pages and a write must copy exactly one; and two \
              tasks in two address spaces must each read their own page at one address. \
              Across all of it the free frame count must end where it started.",
    causes: &[
        "A frame reference taken by a VMO's page list or by fork's sharing was not released, \
         so the free frame count did not come back (the `leaked` messages).",
        "`arch::install_user_root` wrote the root without re-enabling the lower-half \
         translation regime, which on AArch64 and ARMv7-A passes the first installation and \
         fails the second.",
        "The scheduler did not swap address spaces when it switched tasks, so a task read \
         another task's page.",
        "The copy-on-write path let a write through to a frame still shared with the other \
         address space.",
    ],
    see: "src/kernel/src/user/check.rs run; src/kernel/src/user/space.rs; src/kernel/src/user/vmo.rs; \
          docs/ROADMAP.md stage 6",
};

/// For `check_reverse_map` in `stages_check.rs`, when `user::rmap_check::run` fails.
pub static STAGE6_REVERSE_MAP: Explanation = Explanation {
    code: "FX-0602",
    title: "a page taken from a mapped object stayed reachable, or was not taken as it should be",
    meaning: "`user::rmap_check::run` maps one shared anonymous object in two processes pinned to \
              two processors and has them touch its page from user mode. The kernel then \
              decommits the page, replaces it, and holds it for a device. After a decommit or a \
              replace both address spaces' tables must have lost the translation, and the \
              process on the other processor must fault in the new page: it must never read the \
              poison the kernel wrote into the frame it gave back, and its write must never land \
              there. A held page must keep its frame and its mappings through both. Across the \
              measured run every frame must come back.",
    causes: &[
        "A VMO change released a frame without asking every address space attached to the \
         object to forget its pages first (`Vmo::retire`, `AddressSpace::forget_pages`), or \
         an address space inserted an object id without attaching to it.",
        "The scoped shootdown missed a processor holding a stale entry: a processor joined an \
         address space's set after loading its root, left before the root write that flushed \
         it, or answered a shootdown for a processor it was no longer running on.",
        "The page-scoped invalidation is wrong for the architecture: `invlpg` not reaching the \
         entry, or `TLBI VAAE1IS` / `TLBIMVAAIS` given the wrong page number.",
        "A decommit, replace or move touched a held page, or backed off after already \
         invalidating it.",
    ],
    see: "src/kernel/src/user/rmap_check.rs run; src/kernel/src/user/vmo.rs retire; \
          src/kernel/src/user/space.rs forget_pages; src/kernel/src/smp.rs flush_tlb_pages; \
          docs/ROADMAP.md stage 6",
};

/// For `check_btrfs_disk` in `stages_check.rs`, when `fs::btrfs_check::run` fails.
pub static STAGE11_MOUNT: Explanation = Explanation {
    code: "FX-1101",
    title: "the btrfs disk did not mount and read back as the host wrote it",
    meaning: "Stage 11's exit: xtask attaches the `none` fixture, an image made by real \
              mkfs.btrfs, as the second virtio-blk disk; the boot check's second driver serves \
              it as vdb; `fs::btrfs_check::run` mounts it read-only at /mnt through the kernel's \
              own mount path and reads every file, directory and link of the fixture's manifest \
              back, comparing each file's size and CRC-32C with what the host computed from the \
              bytes it gave mkfs.btrfs. The failing manifest line is printed before the report.",
    causes: &[
        "The mount failed: the disk is not a btrfs volume this reader reads (a log tree, an \
         unknown feature, a checksum type other than CRC-32C), or its superblock could not be \
         read through the ring.",
        "A file's size or CRC-32C differs: a byte was wrong somewhere in the stack, from the \
         driver's request layout and the pin's device addresses through the ring's data copy \
         to the volume reader and the page source, or the fixture and the manifest disagree.",
        "A directory or a link is missing or of the wrong kind: lookup, readdir or readlink \
         in src/lib/fs/btrfs/vfs changed what it answers.",
    ],
    see: "src/kernel/extensions/personality/linux/src/fs/btrfs_check.rs; src/kernel/extensions/personality/linux/src/fs/btrfs.rs; src/lib/fs/btrfs/vfs; \
          tools/common/xtask/src/btrfs_disk.rs; docs/ROADMAP.md stage 11",
};

/// For `check_cgroupfs` in `stages_check.rs`, when `fs::cgroupfs::check` fails.
pub static STAGE13_CGROUPFS: Explanation = Explanation {
    code: "FX-1301",
    title: "cgroupfs did not show the job tree as cgroup v2",
    meaning: "Stage 13's landing G2 (docs/CGROUPS.md): `fs::cgroupfs::check` mounts cgroup2 at \
              /tmp/cgroup-check. The root must list a new process in cgroup.procs and have no \
              cgroup.kill. mkdir must make a job whose cgroup.events says `populated 0`, and \
              mkdir over it or over an interface file must be EEXIST. A pid written to \
              cgroup.procs must move that process: the cgroup lists it, /proc/<pid>/cgroup says \
              `0::/check-a`, cgroup.events says `populated 1`, and rmdir is EBUSY. cgroup.kill \
              must refuse 0 with ERANGE and, given 1, end the process and leave the cgroup empty \
              and removable. cgroup.max.descendants 1 must allow one child and refuse a second \
              with EAGAIN, and cgroup.stat must count it. A controller not built, a negative \
              depth, `threaded` and a negative pid are refused as Linux refuses them. Landing \
              G3: an epoll set asking EPOLLPRI of a two-member cgroup's cgroup.events must keep \
              a waiting task asleep through the first member's release and wake it, by the \
              job's event queue and with its cookie, at the last; the file must then poll \
              POLLPRI and POLLERR and be in select's exception set until read again from its \
              start, and not after. Landing G4: a program's child started by clone3 with \
              CLONE_INTO_CGROUP must read `0::/check-g` from /proc/self/cgroup first thing, and \
              the call must be EBADF for a descriptor not open and for one of /tmp; chown of a \
              cgroup directory and its cgroup.procs must last to the next lookup; uid 1000 must \
              be able to mkdir in the cgroup it was given and not in root's, open its own \
              cgroup.procs for writing and not root's, move a process within its subtree and \
              back, and be refused EACCES moving it out, even to a cgroup.procs it owns; a \
              cgroup rmdir removed must refuse a move and a mkdir with ENODEV. Landing G5: \
              native job_for_cgroup must answer the job behind a cgroup directory, with every \
              right a job carries for root and WAIT without MANAGE for uid 1000, and refuse a \
              descriptor not open, one of /tmp and an unknown right; the job must assert EMPTY \
              while nothing is in it and not while it has members, and a port registration for \
              EMPTY must stay quiet through the first member's release and fire at the last, \
              at once, with cgroup.events saying `populated 0`; one made on an empty job fires \
              as it is made; a native job made inside shows as `job-<id>`, keeps the cgroup \
              from rmdir, and goes when its handle closes. docs/AUTH.md §7, P0: a process \
              running as uid 1000, given MANAGE on /check-p's job because the cgroup and its \
              cgroup.procs were chowned to it, must be able to make a native process there with \
              process_create, and that process must have every id its creator has before it \
              starts, and started, exit with 232, the low byte of what getuid answered it; a \
              child made as root would exit 0. docs/CGROUPS.md §5: a cgroup /check-l \
              delegated to uid 1000 by chown, under a 16 MiB memory.max root set, must give \
              its delegatee MANAGE without SET_LIMIT through job_for_cgroup; refuse with \
              ACCESS_DENIED a request for SET_LIMIT, job_set_limit for memory, tasks and \
              processor weight, a duplicate asking for SET_LIMIT, and job_set_limit through a \
              plain duplicate; refuse EACCES on opening its own memory.max, pids.max and \
              cpu.weight for writing; still read 16 MiB; and accept a limit on a job the \
              delegatee made with job_create.",
    causes: &[
        "`job_set_limit` in src/kernel/src/syscall/native.rs asks for MANAGE rather than \
         SET_LIMIT, or `job_for_cgroup` in src/kernel/extensions/personality/linux/src/fs/cgroupfs.rs grants SET_LIMIT without \
         judging the limit files' write permission (`limit_metadata`), so whoever may fill a \
         delegated cgroup may also lift its limits.",
        "`load_native` in src/kernel/extensions/personality/linux/src/syscall/launch.rs did not take the creator's \
         credentials, or `process_create` in src/kernel/src/syscall/native.rs did not pass the \
         caller as the creator, so a native process started as root \
         (`Credentials::root()`, what `Process::new` gives) whoever made it.",
        "`forked_into` in src/kernel/extensions/personality/linux/src/syscall/process.rs or `clone_with`/`cgroup_target` in \
         src/kernel/extensions/personality/linux/src/syscall/family.rs put the child in its parent's job, or \
         `cgroupfs::clone_target` did not recognise a cgroupfs directory.",
        "`attach_permissions` in src/kernel/extensions/personality/linux/src/fs/cgroupfs.rs did not find the common ancestor, \
         or judged the move as someone other than the file's opener; or `set_node`/`node` \
         lost an owner, so a lookup reports root's.",
        "`Job::remove_named_child` did not mark the job removed, or `count_in_checked` and \
         `new_named_child` did not look.",
        "`EventsFile` in src/kernel/extensions/personality/linux/src/fs/cgroupfs.rs does not name the job's `events` queue in \
         `poll_queues`, or does not compare the queue's wake count with the one it last \
         rendered at; or `job::notify` did not wake the queue at the flip.",
        "`poll::revents`, `poll::select_sets` or epoll's `bits` lost `Readiness::priority`.",
        "`Job::new_named_child`, `remove_named_child` or `children` in src/kernel/src/object/job.rs \
         lost a named child, or `room_for_a_child` reads the limits wrongly.",
        "`Process::move_to` did not move the process, or its job's counts, so cgroup.procs or \
         cgroup.events disagree with where the process is.",
        "`Job::kill_members` did not find the member through the registry, or sealed the job.",
        "`job::notify` did not fire the job's EMPTY registrations at the flip, `Job::observe` \
         did not fire one on an empty job at once, or `Job::signals` does not report EMPTY; or \
         `job_for_cgroup` in src/kernel/src/syscall/native.rs judged the rights by someone other \
         than the caller, or `cgroupfs::directory_job` did not recognise a cgroup directory.",
        "A write's text is parsed differently from Linux's: src/lib/fs/common/cgroupfs, whose host tests \
         pin each parse.",
    ],
    see: "src/kernel/extensions/personality/linux/src/fs/cgroupfs.rs; src/kernel/src/object/job.rs; src/lib/fs/common/cgroupfs; \
          docs/CGROUPS.md",
};

/// For `check_seccomp` in `stages_check.rs`, when `syscall::seccomp_check::run`
/// fails.
pub static STAGE13_SECCOMP: Explanation = Explanation {
    code: "FX-1302",
    title: "seccomp's filter was not asked first at every entry, or not as the entry's own",
    meaning: "Stage 13's seccomp landing S2 (docs/SECCOMP.md §3.3): the core's system call \
              entries ask a registered filter about every call before anything else answers \
              it. `syscall::seccomp_check::run` drives each entry this architecture has -- \
              SYSCALL and `int $0x80` on x86-64, `svc` on the Arm pair -- with frames of its \
              own and a test-only rule in the filter's place. Every call an entry keeps for \
              itself (`arch_prctl`, `set_tls`, `sigreturn`, `rt_sigreturn`) must reach the \
              rule once and be answered with the rule's value, with the number, the \
              instruction pointer and the first argument as the frame held them. A call must \
              carry its entry's `arch` token: an `int $0x80` call is i386's and not x86-64's, \
              whatever the image. A number with bits above the 32nd set must be judged as its \
              low half and dispatched as no call. A call in the native range must carry a \
              token of its own, so that a filter refusing every foreign `arch` refuses it and \
              one allowing that token by name does not.",
    causes: &[
        "An entry in src/kernel/src/arch calls `trap::filter_system_call` after one of its \
         early answers, or not at all, so a filter that denies `arch_prctl` or \
         `rt_sigreturn` is not obeyed.",
        "`arch::audit_arch` answers the image's token and not the entry's, or \
         `syscall::seccomp::data` takes the token from the process.",
        "`syscall::seccomp::data` cuts the number at another width than the filter's 32 \
         bits, or judges the native range under a Linux token.",
        "The entry builds `SyscallArgs::ip` from another register than the saved program \
         counter.",
    ],
    see: "src/kernel/extensions/personality/linux/src/syscall/seccomp_check.rs; src/kernel/extensions/personality/linux/src/syscall/seccomp.rs; \
          src/kernel/src/trap.rs filter_system_call; docs/SECCOMP.md §3.2, §3.3",
};

/// For `check_seccomp_filters` in `stages_check.rs`, when
/// `syscall::seccomp_filters_check::run` fails.
pub static STAGE13_SECCOMP_FILTERS: Explanation = Explanation {
    code: "FX-1303",
    title: "a seccomp filter was not installed, judged, inherited, ordered or released as specified",
    meaning: "Stage 13's seccomp landing S3 (docs/SECCOMP.md §3.4, §3.5, §3.5a, §8.1): \
              `syscall::seccomp_filters_check::run` installs filters through `seccomp(2)` and \
              `prctl` as a program does, in a task that is a real thread of a check process, \
              and makes the calls they judge through the core's own entry. `seccomp(2)` must \
              answer Chromium's probes as Linux answers them (a NULL program is EFAULT, a flag \
              not built or not known is EINVAL before the program is read), an unprivileged \
              process may install a filter only with no-new-privs, a filter that fails a call \
              must fail it with its errno and leave the calls it does not name alone, the \
              strictest answer of a chain must win and on a tie the newest filter's data, a \
              forked child, a thread and a native child of a filtered thread must hold its \
              chain and show it in /proc/<pid>/status, an ERRNO of 512 must reach the program \
              as -512 and one past 4095 as -4095, a thread killed by its filter must end its \
              process by SIGSYS and one in strict mode by SIGKILL, and the longest chain Linux \
              allows must be made and released without running the kernel stack out. Once its \
              filtered threads have gone, the count of filtered threads the entry reads first \
              must be back where it was, and two threads that kept a chain must still be \
              looked for at a call once the thread it was installed on has gone.",
    causes: &[
        "`syscall::seccomp::set_filter` reads the program before the flags, or skips the \
         privilege rule, or does not bound the chain as Linux does.",
        "`syscall::seccomp::check` is not asked, or its flag that a thread holds a filter is \
         not set, so a filtered thread's calls run.",
        "A thread is not counted in `seccomp::FILTERED_THREADS` as it is made filtered or as \
         its flag is raised (`Thread::with`, `Thread::with_seccomp`), or not given back as its \
         flag is lowered or it is dropped; or a scenario of the check holds a reference to its \
         thread across the call its filter ends, whose frames are never returned to.",
        "`syscall::seccomp::run_chain` keeps another filter's answer than the strictest, or \
         the oldest filter's data on a tie.",
        "`Thread::forked`, `Thread::sibling` or `launch::load_native` does not give the \
         creator's chain to the child.",
        "A filter's errno passes through the dispatcher's restart handling, or the chain's \
         release is recursive.",
        "`syscall::seccomp::attach` or `set_strict` changes a thread's state without its \
         process's thread-list lock, or `TSYNC` (`attach_sync`) changes a thread it did not \
         confirm under that lock after its test, or puts a thread its filter killed back in \
         filter mode (the consultant's B1 on S5, docs/SECCOMP.md §3.7).",
    ],
    see: "src/kernel/extensions/personality/linux/src/syscall/seccomp_filters_check.rs; src/kernel/extensions/personality/linux/src/syscall/seccomp.rs; \
         src/kernel/extensions/personality/linux/src/syscall/thread.rs; docs/SECCOMP.md §3.4 to §3.7",
};

/// For `check_user_dispatch` in `stages_check.rs`, when
/// `syscall::seccomp::user_dispatch_check::run` fails.
pub static STAGE13_USER_DISPATCH: Explanation = Explanation {
    code: "FX-1304",
    title: "Syscall User Dispatch did not judge, dispatch or refuse a call as Linux does",
    meaning: "`prctl(PR_SET_SYSCALL_USER_DISPATCH)` (docs/SECCOMP.md §13, the consultant's \
              ledger line 2323) lets a program, Proton's Wine, take back the system calls its \
              own code makes from outside a range it names. \
              `syscall::seccomp::user_dispatch_check::run` asks prctl's rows of the module and \
              makes a dispatching thread's calls through the core's own entry, in a task that \
              is a real thread of a check process. A call from inside the range must run; one \
              from outside must run when the selector byte says ALLOW and be handed back with \
              a SIGSYS of si_code SYS_USER_DISPATCH, its registers as they were, when it says \
              BLOCK or there is none; a selector of any other value must end the process with \
              SIGSYS and one that cannot be read with SIGSEGV; dispatch must be judged before \
              seccomp's filters, and never for a thread a filter is ending; no thread, fork \
              child or native child may start with it; and the count of watched threads the \
              entry reads first must be back where it was. On AArch64 and ARMv7-A every mode \
              must be refused with EINVAL, as Linux refuses it there.",
    causes: &[
        "`seccomp::user_dispatch::judge` tests the range against another address than the one \
         after the call, or reads the selector where it should not.",
        "`Thread::with_dispatch` does not raise or lower the thread's WATCH_DISPATCH bit, or \
         `seccomp::FILTERED_THREADS` is not counted with it, so the entry never looks.",
        "`seccomp::check` asks seccomp's chain before dispatch, or dispatches a thread whose \
         seccomp state is Dead.",
        "`Thread::with` copies its creator's dispatch settings, or `execve` keeps them.",
        "`Origin::Sys` carries another si_code than SYS_USER_DISPATCH for a dispatch, or the \
         verdict is not `Verdict::Trap`, so the call's number is lost from its registers.",
    ],
    see: "src/kernel/extensions/personality/linux/src/syscall/seccomp/user_dispatch.rs; \
          src/kernel/extensions/personality/linux/src/syscall/seccomp/user_dispatch_check.rs; \
          src/kernel/extensions/personality/linux/src/syscall/seccomp.rs check; docs/SECCOMP.md §13",
};

// CHECKS-ONLY: stages_check.rs
/// For `check_address_waits` in `stages_check.rs`, when
/// `user::address_wait_check::run` fails.
#[doc(hidden)]
pub static STAGE9_ADDRESS_WAIT: Explanation = Explanation {
    code: "FX-0911",
    title: "the waits on a user address failed their self-check",
    meaning: "`user::address_wait_check::run` (docs/microkernel/K5.md §6) drives the native \
              calls `address_wait`, `address_wake`, `address_requeue` and `address_wait_any` \
              between processes it builds. A wait must sleep while its word holds the value \
              given and be woken by a wake of the same word, through a private key in its own \
              space or a shared key by VMO and offset, whichever process and address or handle \
              names it; a wake must rouse at most its count, oldest first, by bitset; a requeue \
              must move waiters to a word in another bucket; a wait on many words must answer \
              which; a deadline must end a wait and never early; an ending process must end its \
              waits; a wait must be charged to its job and refused at its limit; and a bucket \
              must give its room back. Without these, a program's locks and condition variables \
              lose wakes or sleep for ever.",
    causes: &[
        "`user::address_wait::list` stopped reading the word under its bucket's lock, so a \
         wake that came between the read and the listing was lost.",
        "`Key::new` or `Key::in_object` keyed a shared word by its address rather than by its \
         VMO and offset.",
        "A wake, requeue or leaving in `user::address_wait` stopped looking in the bucket an \
         entry is recorded in.",
        "The waiter's charge was dropped or the deadline not passed to the sleep.",
    ],
    see: "src/kernel/src/user/address_wait.rs; src/kernel/src/user/address_wait_check.rs; \
          src/kernel/src/syscall/native.rs address_wait; docs/microkernel/K5.md",
};

// CHECKS-ONLY: stages_check.rs
/// For `check_exceptions` in `stages_check.rs`, when `object::exception_check::run`
/// fails (`docs/microkernel/K4.md` §5).
#[doc(hidden)]
pub static STAGE9_EXCEPTIONS: Explanation = Explanation {
    code: "FX-0917",
    title: "an exception channel was attached where it must be refused, or refused where it \
            must be attached",
    meaning: "`object::exception_check::run` attaches exception channels to a job and to a \
              process it made, through `exception_channel_create` as a program would: one \
              each is attached, a second is `ALREADY_BOUND`, closing the read end detaches, a \
              process that has ended is `BAD_STATE` and its supervisor saw `PEER_CLOSED`, a \
              handle without `SUPERVISE` is `ACCESS_DENIED`, a bad timeout or option is \
              `INVALID_ARGS`, the read end cannot be written, and the channel pair is charged \
              to the caller's job and refused at its limit. A failure means a supervisor -- \
              which may come to control how the faults beneath it end -- could be attached \
              without the right, twice, or past a limit.",
    causes: &[
        "`exception_channel_create` in src/kernel/src/syscall/native.rs stopped checking \
         `SUPERVISE`, the timeout or the options.",
        "`Supervisor::attach` in src/kernel/src/object/exception.rs replaced a live channel, or \
         a process's slot was not closed as it ended.",
        "`process_create` or `job_create` stopped answering `Rights::PROCESS_CREATED` or \
         `Rights::JOB_CREATED`.",
    ],
    see: "src/kernel/src/object/exception.rs; src/kernel/src/object/exception_check.rs; \
          docs/microkernel/K4.md",
};

/// For `check_net_ring` in `stages_check.rs`, when the net ring's self-check fails.
pub static NET_RING: Explanation = Explanation {
    code: "FX-1151",
    title: "the net ring did not carry a frame between the kernel and a driver",
    meaning: "`docs/NET-RING.md` is the memory the kernel shares with a ring-3 network driver. \
              The check plays the driver: it makes the two VMOs and the port a driver makes, \
              writes the ring header, sends HELLO, and answers submissions by hand, so the whole \
              kernel side is exercised on a machine with no network adapter. It requires a HELLO \
              whose handles carry the wrong rights to be refused, one as specified to be answered \
              with READY and its completion port, the interface to appear in the net core with \
              the name, address and MTU the HELLO gave it, every free slot to be posted for the \
              driver to fill, an ARP request written into a slot to be answered with an ARP \
              reply in a slot the kernel submits, and the interface to go when the driver does.",
    causes: &[
        "A HELLO with duplicable VMO handles was accepted: the exact-rights check in \
         `net_ring::decode_hello` was loosened, and the kernel's handle to a driver's memory \
         can now be copied.",
        "No slot was posted: `Serving::post_receives` stopped filling the ring, which is a \
         driver with no buffers and an interface that silently drops every packet.",
        "The ARP request was not answered: it never reached `src/lib/network/net`'s input path, the \
         interface has no address, or the reply was queued for an interface nobody drains.",
        "The interface outlived its driver: `Serving::finish` no longer takes it out of the net \
         core, so a route can still point at a device that is gone.",
        "The ring's task did not stop when the control channel closed, which a frame count \
         taken after the check would then see as a leak.",
    ],
    see: "src/kernel/extensions/device/net-ring/src/interfaces/net_ring/check.rs; src/kernel/extensions/device/net-ring/src/interfaces/net_ring/mod.rs; src/lib/proto/netring; \
          docs/NET-RING.md",
};

/// For `check_netlink` in `stages_check.rs`, when the netlink self-check fails.
pub static NETLINK: Explanation = Explanation {
    code: "FX-1152",
    title: "AF_NETLINK did not answer the requests `ip` makes",
    meaning: "`AF_NETLINK` is how a program configures an interface: `ip` uses nothing else, and \
              `ifconfig`, `route`, `udhcpc` and `getifaddrs` all end at the same socket. The \
              check opens one, binds it, and requires a dump of the links to hold the loopback \
              with its name and its up and loopback flags, an address and a route added through \
              it to appear in the next dump and to be gone after they are removed, a request \
              nothing answers to earn NLMSG_ERROR with EOPNOTSUPP, and a message too short for \
              its fixed header to earn EINVAL -- with every reply addressed to the port \
              getsockname reported, which is what libnetlink checks before it believes any of \
              it.",
    causes: &[
        "A reply could not be walked back: `src/lib/network/netlink`'s builder and its walk disagree about \
         a length or the padding between messages, which no host test covers if the two changed \
         together.",
        "A dump answered with nothing, or without the loopback: `RTM_GETLINK` no longer reaches \
         the net core's interface list, or `Stack::new` stopped adding the loopback.",
        "An address or a route was accepted and did not appear, or was removed and stayed: the \
         handler read the wrong attribute, or acted on a different interface from the one the \
         message named.",
        "A refusal came back as something else: the order of the checks in `src/kernel/extensions/personality/linux/src/net/\
         netlink/route.rs` changed, so an unknown type is answered before it is refused.",
        "A reply was addressed to another port or another sequence number: the socket's port \
         identifier is not what `getsockname` reports, or a reply no longer echoes the request's \
         sequence number -- which is silent breakage, because a program filters those replies \
         out and then waits for ever.",
    ],
    see: "src/kernel/extensions/personality/linux/src/net/netlink/check.rs; src/kernel/extensions/personality/linux/src/net/netlink/route.rs; src/lib/network/netlink; \
          docs/ROADMAP.md",
};

/// For `fs::root_disk`'s switch under `ferrix.devmgr=init`, when pid 1 did
/// not move onto the volume with it.
pub static ROOT_PID1: Explanation = Explanation {
    code: "FX-1202",
    title: "pid 1 did not move onto the root volume with the switch",
    meaning: "Under ferrix.devmgr=init pid 1 starts on the tmpfs, since the root disk's driver \
              comes from the devmgr it starts. When devmgr has reported, the kernel switches / \
              to the btrfs root volume and, in the same step, moves pid 1's root and working \
              directory onto it, under pid 1's filesystem lock. After the switch pid 1's root \
              and working directory must be the volume's, and a fork of pid 1 must see the \
              volume as /.",
    causes: &[
        "`switch_to` in src/kernel/extensions/personality/linux/src/fs/root_disk.rs published the root without moving pid 1, \
         or moved another process.",
        "A fork does not copy its parent's root (`Process::forked` in \
         src/kernel/extensions/personality/linux/src/syscall/process.rs).",
    ],
    see: "src/kernel/extensions/personality/linux/src/fs/root_disk.rs; docs/INIT.md §7.3; docs/certification/ITEM.md",
};

/// For `check_block_ring` in `main.rs`, when `block_ring::check::run` fails.
pub static STAGE10_RING: Explanation = Explanation {
    code: "FX-1004",
    title: "the block ring's control plane answered a driver wrongly",
    meaning: "A ring-3 block driver is given its device and asks the kernel for a ring with \
              `block_ring_create`, then introduces its disk over the ring's control channel with \
              HELLO, and the kernel answers READY with a completion port or REFUSED with the \
              reason `docs/BLOCK-RING.md` fixes. `block_ring::check::run` drives that from a \
              process the way a driver will, every call through the native dispatcher, and \
              requires each refusal the protocol specifies, an accepted HELLO's disk to appear \
              in the registry under the name and numbers HELLO's name gives it, and the disk to \
              be gone once the driver's end of the channel closes. The kernel serves nothing \
              here; a request on the ring is the ring-3 driver's check.",
    causes: &[
        "`block_ring_create` accepted a handle without `MANAGE`, a handle to something other \
         than a device, or a device that already has a ring.",
        "The ring's task answered a HELLO with the wrong refusal, or none: the order of checks \
         in `block_ring::check_hello` and `take_up` no longer matches BLOCK-RING.md section 6.2, \
         or `ferrix-blkring`'s validation changed.",
        "An accepted HELLO published no disk, or one with another geometry or name: the \
         registration in `take_up`, or `DiskName::minor`, disagrees with section 6.1.",
        "The disk stayed published after the control channel closed: the ring's task did not \
         see `PEER_CLOSED`, or `Serving::finish` did not drop the registration.",
        "A quiesce the instant the driver's channel closed was refused as still served: \
         `object::dispose` queued the closed end behind a drain on another processor instead \
         of closing it at once, so the close returned with the channel open. The message says \
         which of `BAD_STATE` and `TIMED_OUT` came back.",
        "The second round did not give every frame back: the ring's VMO holds, its task's \
         stack or the registry leak.",
    ],
    see: "src/kernel/extensions/personality/linux/src/interfaces/block_ring/mod.rs; src/kernel/extensions/personality/linux/src/interfaces/block_ring/check.rs; docs/BLOCK-RING.md; \
          docs/ROADMAP.md stage 10",
};

/// For `check_chardev` in `stages_check.rs`, when `chardev::check::run`
/// fails.
pub static STAGE10_CHARDEV: Explanation = Explanation {
    code: "FX-1013",
    title: "the chardev core answered a driver or a program wrongly",
    meaning: "The chardev core forwards open, ioctl and release on major 195's nodes to a \
              ring-3 driver undecoded (`docs/NVIDIA.md` section 4.4). `chardev::check::run` \
              plays the driver from a process given a PCI function and the programs from kernel \
              tasks, and requires each HELLO the session refuses refused, the driver's end \
              impossible to duplicate, a request there and back with copies each way, copies \
              refused once the request is answered or abandoned or named through another \
              driver's control, every call waiting out a copy in flight, the 257th request \
              refused, the queue to a driver that reads nothing bounded (F-63), and a program \
              woken with ENODEV when its driver goes.",
    causes: &[
        "A refusal, or its absence: `ferrix_chardevctl::session::judge` or `publish` no longer \
         refuses what the message names.",
        "The driver's end was made with `DUPLICATE` or `TRANSFER`: `DRIVER_RIGHTS` changed.",
        "A copy reached a request it must not: `control_of` stopped matching the driver's end, \
         or `copy` stopped checking that the request is alive and unanswered.",
        "A call returned while a copy was in flight: `drain` is no longer called on the \
         answered or the abandoned path (N4, L1).",
        "The queue to the driver outgrew its room: `abandon` left a request queued, or `admit` \
         stopped counting queued requests against `MAX_OUTSTANDING` (F-63).",
        "A program never woke when its driver went: `finish` did not answer the table.",
    ],
    see: "src/kernel/extensions/personality/linux/src/interfaces/chardev/mod.rs; src/kernel/extensions/personality/linux/src/interfaces/chardev/check.rs; \
          docs/NVIDIA.md section 4.4; docs/certification/FINDINGS.md F-63",
};

/// For `check_display_copies` in `stages_check.rs`, when
/// `display::check::modes` fails.
pub static STAGE10_DISPLAY_MODES: Explanation = Explanation {
    code: "FX-1015",
    title: "the display core would set a mode its driver did not list",
    meaning: "A display driver lists every mode it can show in MODE_LIST, and `SETCRTC` may set \
              only one of them; the core tells the driver the listed timing in SET_MODE \
              (`docs/DISPLAY.md` section 9). `display::check::modes` requires the match to take a \
              mode exactly as listed and the listed timing of a listed size and refresh, to refuse \
              a listed size at a refresh nobody listed and a size nobody listed, a list sent in two \
              pages to be taken, and a list with two preferred modes to be refused.",
    causes: &[
        "`ferrix_displayctl::listed::listed_match` was widened to take a size or refresh no \
         entry has.",
        "The session's page checks (`Session::receive` of MODE_LIST) stopped counting \
         preferred entries or tracking the page order.",
    ],
    see: "src/kernel/extensions/personality/linux/src/interfaces/display/check.rs; src/lib/proto/displayctl/src/listed.rs; \
          src/lib/proto/displayctl/src/session.rs; docs/DISPLAY.md section 9",
};

/// For `check_display_copies` in `stages_check.rs`, when
/// `display::check::run` fails.
pub static STAGE10_DISPLAY_COPIES: Explanation = Explanation {
    code: "FX-1014",
    title: "the display core would let the wrong driver copy",
    meaning: "A display driver whose HELLO says it copies is handed each buffer's VMO with \
              `MAP`, so it can read every frame. The core allows that only for a device the chardev \
              core serves (NVIDIA's) and for the firmware framebuffer's node under \
              `ferrix.efifb` (`docs/DISPLAY.md` section 8). `display::check::run` requires a \
              made-up device tree node and every other published node refused, the firmware \
              framebuffer's node allowed, and the copying card handed with `READ` and `MAP` and \
              never `WRITE`.",
    causes: &[
        "`display::may_copy` was widened: it allows a node by its location or binding rather \
         than by its firmware framebuffer mode or the chardev core's publication.",
        "`Ready::card_rights` gained `WRITE`, or lost `MAP` for a driver that copies.",
    ],
    see: "src/kernel/extensions/personality/linux/src/interfaces/display/mod.rs may_copy; \
          src/kernel/extensions/personality/linux/src/interfaces/display/check.rs; docs/DISPLAY.md section 8",
};

/// For `check_path_calls` in `stages_check.rs`, when `syscall::check::run_paths` fails.
pub static STAGE8_PATH_CALLS: Explanation = Explanation {
    code: "FX-0820",
    title: "the system calls that take a path failed their self-check",
    meaning: "`syscall::check::run_paths` makes the calls a shell makes on files -- mkdirat, \
              mknodat, symlinkat, readlinkat, renameat2, the stat family and statx, getdents64, \
              chdir, fchdir and getcwd, faccessat, chmod, chown, utimensat and unlinkat -- by \
              their numbers, through the dispatch table, against the real namespace under /tmp, \
              and decodes every stat record back out of the user buffer in this architecture's \
              layout. It also makes device nodes with mknodat and opens them, expecting 1:3 and \
              1:5 to act as /dev/null and /dev/zero and a number devfs lacks, or a block device, \
              to be ENXIO. A failure means a program would be told something false about a file: \
              a size read out of padding, a listing that skips or repeats a name, a working \
              directory that is not where chdir put it, or a device node reaching the wrong \
              device. Then `syscall::check::run_seam_count` pins a caller to each processor \
              to make 64 Linux calls through the whole dispatch, and the system call count, \
              which each processor keeps in its own record, must rise by exactly that many \
              times the processors.",
    causes: &[
        "The system call count missed a processor (`fs::seam::syscalls_except` does not sum \
         every record), lost an add to a migration between finding the slot and adding, or \
         counted a call twice; or another Linux caller ran in the check's window, where at \
         that point of stage 8 nothing should (`run_seam_count` says why).",
        "`arch::STAT_LAYOUT` names the wrong `struct stat` for this architecture, or a layout in \
         `src/lib/proto/linux-abi` moved a field.",
        "An arm of `syscall::path::dispatch` reads its arguments in the wrong order or at the \
         wrong width.",
        "The namespace in `src/lib/fs/common/vfs` changed what a walk, a rename or a directory cursor does.",
        "/tmp is not mounted, or a previous run left /tmp/pathcheck behind.",
        "`fs::devfs::attach_device` is not called from `openat`, or `devfs::open_char_device` \
         matches numbers in a different encoding from the one `mknodat` stores.",
    ],
    see: "src/kernel/extensions/personality/linux/src/syscall/check.rs run_paths; src/kernel/extensions/personality/linux/src/syscall/path.rs; \
          src/kernel/extensions/personality/linux/src/fs/devfs.rs; \
          src/kernel/extensions/personality/linux/src/syscall/stat.rs; src/lib/fs/common/vfs; docs/ROADMAP.md stage 8",
};

// CHECKS-ONLY: stages_check.rs
/// For `check_spaces` in `stages_check.rs`, when `object::space_check::run`
/// fails.
#[doc(hidden)]
pub static STAGE9_SPACES: Explanation = Explanation {
    code: "FX-0916",
    title: "an address space reached by handle was not held to the handle's rights",
    meaning: "`object::space_check::run` (docs/microkernel/K2.md) drives the native calls \
              that act on an address space by handle from a thread of a check's process, \
              through the architecture's system call entry: `space_create`, `space_map`, \
              `space_protect`, `space_unmap`, `space_read`, `process_space`, `vmo_executable`, \
              `space_allocate`, `space_write` and `space_clone`. Each must be refused without \
              its right, an executable mapping must need EXECUTE on the space handle and on \
              the VMO handle, no mapping by handle may be writable and executable (ASR-2), a \
              protection must stay within what the region's handle allowed, a process's space \
              must be reachable only by its creator before it starts, what a by-handle copy \
              commits must be charged to the space's owner and never to the caller, the W^X \
              sweep of every user root the check reached must find no leaf writable and \
              executable, and a copy-on-write clone must never see a write its source makes \
              after the clone, nor the source one the clone makes, F-41's page included. The \
              message names the case.",
    causes: &[
        "`space_protection` in src/kernel/src/syscall/native.rs took a protection word it \
         should refuse, or a call stopped asking for a right.",
        "`Ceiling::admits` in src/kernel/src/user/space.rs stopped refusing writable and \
         executable, or a ceiling recorded more than the handle carried.",
        "`process_space` answered without `Control`, without `MANAGE`, or after the start.",
        "`quota::charging_to` no longer moves the target-side half of a by-handle copy to \
         the space's owner.",
        "`AddressSpace::fork` no longer takes the source's writable translations down \
         before it answers, or `ferrix_vma`'s `protect` no longer marks a private region \
         made writable copy-on-write (F-41).",
    ],
    see: "src/kernel/src/object/space_check.rs; src/kernel/src/object/space.rs; \
          src/kernel/src/user/space.rs; src/kernel/src/syscall/native.rs; \
          docs/microkernel/K2.md",
};

/// For `check_native_objects` in `stages_check.rs`, when `object::check::run` fails.
pub static STAGE9_OBJECTS: Explanation = Explanation {
    code: "FX-0901",
    title: "the native ABI's objects failed their self-check",
    meaning: "`object::check::run` builds two processes and drives the native system call \
              handlers between them, before any program can make a native call. A channel must \
              carry bytes and a VMO handle from one process's table to the other's, removing it \
              from the sender, and the handle that arrives must name the same object. A read \
              that does not fit must report the sizes and leave the message queued; rights must \
              only shrink; a closed handle must be refused; a refused send must leave every \
              handle with its sender; a send closing a cycle of channels must be refused; and closing a channel must free \
              what was queued in it. A wait must be woken by what it waits for rather than \
              by its deadline, and a job kill must end every process in and beneath the job \
              and none above it. `object::check::run_devices`, once the device nodes are \
              published, requires an I/O mapping of a device's own aperture to translate to \
              its physical pages, in a forked child too, and nothing past it to be granted, \
              and an interrupt to be held pending from delivery to acknowledgement; \
              `object::device_copy_check::run` then requires a writev from and a readv into a \
              page of a device's mapping each to be EFAULT before the page is faulted in \
              (F-55). Two \
              programs in user mode must exchange a message and a VMO handle over a channel \
              and both exit 0. A \
              port must give back what was queued, a registration must fire once when its \
              signal comes true or at once if it already is, and a port wait must be woken \
              by the message a registration watched. A bound interrupt must queue exactly one \
              packet on its port per delivery before acknowledgement. A \
              kernel failing any of these would give userspace drivers a capability system that \
              confines nothing.",
    causes: &[
        "The handle table in `src/lib/kernel/objects` or the rights rule in `src/lib/proto/native-abi` changed, so \
         a closed handle resolves again or a duplicate gains a right.",
        "`Endpoint::write` took the sender's handles before the peer's queue had accepted the \
         message, so a refused send lost them.",
        "`channel::check_carry` missed an edge, or a send carrying an endpoint skipped the \
         topology lock, so two channels were queued in each other and the VMO riding in one \
         was never freed.",
        "A channel end, or a job, was not woken when its signals changed, so a wait slept \
         until its deadline; or `Job::kill` missed a process added to a job beneath the \
         one killed.",
        "`AddressSpace::map_device` or the device branch of `fault` translated a device \
         region to the wrong physical page, or `fork` copied one; or `gicv2::disable` \
         cleared the wrong enable bit, so an interrupt stayed masked after its \
         acknowledgement.",
        "A copy to or from user memory in `syscall::native` used the wrong length or width.",
        "`object::dispose` stopped draining, or an object was dropped under a lock its drop \
         needs, so the frames behind a VMO queued in a closed channel were never freed.",
    ],
    see: "src/kernel/src/object/check.rs run; src/kernel/src/syscall/native.rs; \
          src/kernel/src/object/channel.rs; docs/ROADMAP.md stage 9",
};

// CHECKS-ONLY: stages_check.rs
/// K14: sealing, measured spaces and the digest record.
#[doc(hidden)]
pub static STAGE9_SEALING: Explanation = Explanation {
    code: "FX-0951",
    title: "the sealing self-check failed",
    meaning: "`object::sealing_check::run` holds K14's rules (`docs/microkernel/K14.md`): a \
              sealed VMO's bytes and length never change, its digest is the kernel's over \
              its length and frames, a measured space runs only sealed images, and what it \
              was given to run stays on its record. A kernel failing one could run code its \
              digests do not name.",
    causes: &[
        "A path in `user/vmo.rs` that changes a page stopped testing `Pages::sealed`.",
        "`AddressSpace::map_by_handle` lost its test of the digest, or a clone its state.",
        "`Vmo::seal` hashed something other than the frames in page order.",
    ],
    see: "src/kernel/src/object/sealing_check.rs run; src/kernel/src/user/vmo.rs seal; \
          docs/microkernel/K14.md",
};

// CHECKS-ONLY: stages_check.rs
/// For `check_timers` in `stages_check.rs`, when `object::timer_check::run`
/// fails.
#[doc(hidden)]
pub static STAGE9_TIMERS: Explanation = Explanation {
    code: "FX-0913",
    title: "the timer objects failed their self-check",
    meaning: "`object::timer_check::run` drives `timer_create`, `timer_set` and \
              `timer_cancel` through the native dispatch from a check process \
              (`docs/microkernel/K10.md` §5). A timer must be heard on its port no earlier \
              than its deadline; a deadline past 2^32 ns must reach it whole; a cancelled \
              timer must stay quiet; an arm superseded while in flight must signal nothing, \
              and the newer arm fire once; a timer whose window is open must fire in the same \
              interrupt pass as the one due beside it; a past deadline must fire in the call; \
              no pass may fire more than a batch, and none may be lost; a closed timer must \
              never fire; a timer must be charged to its job; the calls must refuse what they \
              specify; and a sleeping task woken early must take out its own sleeper-set \
              entry and nothing else. A kernel failing any of these would give the Linux \
              personality timers that fire early, late, twice or after they were cancelled.",
    causes: &[
        "`TimerCore::set` or `cancel` stopped moving the timer to a new generation, or \
         `fire` stopped comparing it, so a superseded arm signals.",
        "`CpuQueue::wake_sleepers` lost a timer arm when the fired buffer was full, or \
         stopped taking an arm whose window had opened.",
        "`CpuQueue::remove_sleeper` took out an entry by the wrong key, or the task's \
         filed key was not kept where it was filed.",
        "`Timer::new` stopped charging its job, or its drop stopped cancelling.",
    ],
    see: "src/kernel/src/object/timer_check.rs run; src/kernel/src/object/timer.rs; \
          src/kernel/src/sched/queue.rs; docs/microkernel/K10.md",
};

/// For `check_syscalls` in `stages_check.rs`, when `syscall::check::run` fails.
pub static STAGE7_SYSCALLS: Explanation = Explanation {
    code: "FX-0701",
    title: "the system call dispatch path failed its self-check",
    meaning: "`syscall::check::run` proves the kernel decodes system calls with its own \
              architecture's table before any program can make one. Exactly one of the three \
              architectures' `getpid` numbers must decode to getpid on this build and answer; \
              the credential calls must report root, and getpid and gettid must agree; an \
              unknown number must be refused with ENOSYS, encoded as -38; and every number \
              from 0 to 600 must return a value. A build using another architecture's table \
              would pass every host test and answer a program's `write` with a different call.",
    causes: &[
        "The kernel was built with another architecture's number table behind \
         `arch::decode_syscall`.",
        "The number tables or the errno encoding in `src/lib/proto/linux-abi` changed, so a \
         credential call has no number on this architecture or ENOSYS no longer encodes \
         as -38.",
        "A handler added to the dispatch table returns `Outcome::Enter` for an ordinary call \
         or answers a credential call with something other than root.",
        "Two spinning programs on one processor were never both preempted twice in three \
         attempts, a preemption being a switch out of a still-runnable program at the exit of \
         an interrupt that arrived in user mode. One attempt can be the host: a stall while one \
         program runs is charged to it as service, and the scheduler then lets the other run \
         its whole loop. Each attempt prints both preemption and switch counts, the processor's \
         worst overrun and its preemption-lock count. Being switched to twice is not evidence: \
         a program never preempted shows that too, from its start and its first write; nor is \
         every switch away while runnable, since a lock released inside a system call with a \
         reschedule pending switches too.",
        "A program's task, process or address space outlives it: a reference to one is left \
         on a frame that never returns, in a table nothing empties, or in a cycle, so the \
         frames of programs that exited never come back (the `give every frame back` \
         messages).",
        "An orphan is handed to nobody, to the wrong process, or to a list it is not in: \
         `Process::end` no longer looks for a reaping ancestor or init, changes the orphan's \
         parent before the new parent's list holds it, or keeps a reaper that has ended \
         (the `orphan` messages).",
    ],
    see: "src/kernel/extensions/personality/linux/src/syscall/check.rs run; src/kernel/src/syscall/mod.rs dispatch; src/lib/proto/linux-abi; \
          docs/ROADMAP.md stage 7",
};

/// For `standard_streams` in `syscall/fd.rs`, when a new process cannot be
/// given the console.
pub static CONSOLE_DESCRIPTORS: Explanation = Explanation {
    code: "FX-0810",
    title: "a new process could not be given the console as descriptors 0, 1 and 2",
    meaning: "Every process starts with one open description of the console installed at \
              descriptors 0, 1 and 2, opened through `/dev/console` when the namespace has \
              the console there and through a namespace of its own otherwise. Neither route \
              touches anything a program controls, so a failure is a kernel bug rather than \
              a condition to report to one: a process created without them would have its \
              first `open` land on descriptor 0 and its output written into that file. \
              Running out of memory for the table is not this: it is reported, and \
              process_create answers NO_MEMORY.",
    causes: &[
        "The console inode in `src/kernel/extensions/personality/linux/src/fs/console.rs` started refusing to be opened, or \
         `OpenFile::new` gained a check the console does not pass.",
        "A new descriptor table no longer starts empty or with room for three descriptors, \
         so installing them failed with EMFILE.",
    ],
    see: "src/kernel/extensions/personality/linux/src/syscall/fd.rs standard_streams; src/kernel/extensions/personality/linux/src/fs/console.rs open_console; \
          src/lib/fs/common/vfs/src/fd.rs; docs/ROADMAP.md stage 8",
};

/// For `sysrq_trigger` in `fs/procfs.rs`, when a program writes `c` to
/// /proc/sysrq-trigger.
pub static SYSRQ_CRASH: Explanation = Explanation {
    code: "FX-0850",
    title: "a panic was requested through /proc/sysrq-trigger",
    meaning: "Nothing is wrong. Writing `c` to /proc/sysrq-trigger stops the kernel on purpose, \
              as it does on Linux, so the failure path -- the report, the backtrace, stopping \
              the other processors, the screen and its QR code -- can be reached from a shell \
              without building a kernel with a fault in it. The trace runs through the write \
              system call that carried the request.",
    causes: &[
        "A program wrote `c` to /proc/sysrq-trigger: from the shell, `echo c > \
         /proc/sysrq-trigger`.",
    ],
    see: "src/kernel/extensions/personality/linux/src/fs/procfs.rs sysrq_trigger; docs/RELIABILITY.md",
};

/// For `check_filesystems` in `main.rs`, when the memfd check fails.
pub static STAGE8_MEMFD: Explanation = Explanation {
    code: "FX-0880",
    title: "memfd_create or its seals failed their self-check",
    meaning: "`fs::memfd_check::run` builds a process and makes memfds. An unknown flag and a \
              250-byte name must be EINVAL; a memfd made without MFD_ALLOW_SEALING must carry \
              F_SEAL_SEAL and refuse a seal with EPERM. A sealable memfd takes F_SEAL_SHRINK and \
              then refuses a truncation downwards, and F_SEAL_GROW and then refuses growing by \
              truncation or write, all with EPERM. F_SEAL_WRITE must be EBUSY while a shared \
              mapping may write the file, a fork child's copy of one included, and succeed once \
              none may; after it, a write and a shared writable mapping are EPERM, mprotect of a \
              shared read-only mapping to writable is EACCES, and a private mapping still maps \
              and keeps its writes from the file. An unknown seal is EINVAL, and any seal after \
              F_SEAL_SEAL is EPERM. A shared read-only mapping of a file opened read-only must \
              not become writable through mprotect. MFD_NOEXEC_SEAL must make a mode 0666 file \
              carrying F_SEAL_EXEC alone, which execveat refuses with EACCES and no fchmod gives \
              an execute bit; F_SEAL_EXEC on an MFD_EXEC file must bring the write seals with \
              it; vm.memfd_noexec 1 must make a memfd naming neither exec flag MFD_NOEXEC_SEAL, \
              2 must refuse MFD_EXEC with EACCES, a value outside 0 to 2 is EINVAL, and a pid \
              namespace keeps the scope it was made under. The whole run is done twice and \
              must leave no frame behind.",
    causes: &[
        "`map_file` does not raise the file object's may-write count for a shared mapping of a \
         writable file, or `give_back`, `Drop` or a fork child's attach does not balance it, so \
         F_SEAL_WRITE is granted beside a writable mapping or refused forever.",
        "`add_seals` reads the may-write count before it stores the seal, or `sys_mmap` reads \
         the seals before the mapping counts itself, which lets a race leave both standing.",
        "`AddressSpace::protect` does not look at a shared file region's may_write before it \
         makes the range writable.",
        "tmpfs's write_at, set_len or grow_to does not consult the node's seals under its lock.",
        "`sys_memfd_create`'s `sanitize_flags` does not apply vm.memfd_noexec, or tmpfs's \
         set_attributes or add_seals does not honour F_SEAL_EXEC.",
    ],
    see: "src/kernel/extensions/personality/linux/src/fs/memfd_check.rs; src/kernel/extensions/personality/linux/src/syscall/memfd.rs; src/kernel/extensions/personality/linux/src/syscall/fd.rs \
          sys_fcntl; src/kernel/extensions/personality/linux/src/syscall/memory.rs map_file; src/kernel/src/user/space.rs map_file, \
          protect; src/lib/fs/common/vfs/src/tmpfs.rs add_seals, set_attributes; \
          src/kernel/extensions/personality/linux/src/syscall/pidns.rs memfd_noexec",
};

/// For `check_epoll` in `stages_check.rs`, when the epoll check fails.
pub static STAGE8_EPOLL: Explanation = Explanation {
    code: "FX-0881",
    title: "epoll failed its self-check",
    meaning: "`fs::epoll_check::run` builds a process, makes epoll sets by number and watches \
              pipes with them. A level-triggered registration must report an unread pipe at every \
              wait, with the cookie it was added with and only the events it asked for; an \
              edge-triggered one must report once, not again until more is written, and again \
              after the pipe was drained and written; a one-shot one must report once and not \
              again until EPOLL_CTL_MOD. With room for one event, two ready pipes must come by \
              turns. A registration must outlive its number while a dup keeps the file open and go \
              with the file. A set holding a set must poll readable and report the inner set's \
              cookie when the inner set has something; a set added to itself is EINVAL, to a set \
              it holds ELOOP, and a sixth set in a chain ELOOP. The refusals are Linux's, in \
              Linux's order, and the run is done twice and must leave no frame behind. And the \
              ready list: a wait on 64 pipes with one written looks at no more than two files, a \
              wait asleep on 64 is ended by the write's wake, a unix socket registered before its \
              connect is looked at again after it, a file written between a wait's hook and its \
              look is reported, a registration whose hook is refused is looked at by every \
              wait with its set no longer trusted, a wait with no memory to gather what to \
              hook distrusts what it could not, and a mark that found its ready list full still \
              wakes a wait afterwards.",
    causes: &[
        "A wait looks at registrations nothing woke (the rescan taken every time), a \
         registration's queues are not hooked before its file is looked at, or a refused hook \
         leaves the registration trusted: `Epoll::ready` and `Epoll::hook_named`.",
        "A file changes what it reports, or which queues it names, without waking a queue it \
         named (the `Inode::poll_queues` contract): a connect that wakes only the listener.",
        "An inode's `poll_changes` does not move when its readiness changes, or a queue it reads \
         is woken without `WaitQueue::wake_all`, so an edge-triggered registration misses the data \
         written after a drain.",
        "`Epoll::delivered` does not clear `due`, disarm a one-shot registration or move a \
         level-triggered one behind the others.",
        "`Epoll::check_nesting` misses a loop through a set's registrations, or counts the depth \
         above or below one set too many or too few.",
        "`sys_epoll_ctl` or the wait checks in a different order from Linux's.",
    ],
    see: "src/kernel/extensions/personality/linux/src/fs/epoll_check.rs; src/kernel/extensions/personality/linux/src/fs/epoll.rs; src/kernel/extensions/personality/linux/src/fs/anon.rs; \
          src/kernel/extensions/personality/linux/src/syscall/epoll.rs; src/kernel/src/sched/wait.rs; src/lib/fs/common/vfs/src/node.rs \
          poll_changes",
};

/// For `check_mount_flags` in `stages_check.rs`, when `fs::mount_check::run`
/// fails.
pub static STAGE8_MOUNT_FLAGS: Explanation = Explanation {
    code: "FX-0885",
    title: "A mount's flags failed their self-check",
    meaning: "`fs::mount_check::run` mounts a tmpfs under /tmp by number, fills it and \
              remounts it ro,nosuid,nodev,noexec. Every change through a path or a descriptor \
              must then be EROFS -- open for writing, create, mkdir, symlink, unlink (of a \
              missing name too), rename, chmod, chown, utimensat, truncate, setxattr -- a device \
              on it EACCES, its program EACCES, an executable mapping of its file EPERM and \
              mprotect to executable EACCES, and a file opened for writing before the remount \
              must still write. nosuid alone must leave the program runnable without its \
              set-user-id bit; read-only alone must open the device for writing and answer \
              EEXIST for a name that exists. A remount inside a mount is EINVAL and one by uid \
              1000 EPERM. mountinfo, /proc/<pid>/mounts and statfs's f_flags must show the flags \
              after each remount, an access-time flag the remount did not name must be kept, \
              and mountinfo must name the mount as the O_PATH descriptor's /proc link does.",
    causes: &[
        "A `Namespace` method or a call in `syscall/` changes a file without asking \
         `Location::require_writable` first, or asks after a permission check.",
        "`Namespace::open` no longer refuses a device on a nodev mount, or refuses a device \
         or a pipe opened for writing on a read-only one.",
        "`fs::open_program` does not ask `Mount::no_exec` or `set_ids_on`, or `map_file` and \
         `maps_noexec_file` in `syscall/memory.rs` do not ask `no_exec`.",
        "`remount_at` in `syscall/fsctl.rs` drops the access-time flags, or accepts a place \
         that is not a mount's root.",
        "`render::mountinfo` prints the mount point from a different root than \
         `/proc/<pid>/fd` does, or `MountFlags::options` misorders the options.",
    ],
    see: "src/kernel/extensions/personality/linux/src/fs/mount_check.rs; src/kernel/extensions/personality/linux/src/syscall/fsctl.rs; \
          src/lib/fs/common/vfs/src/namespace.rs; src/kernel/extensions/personality/linux/src/fs/procfs/render.rs",
};

/// For `check_binds` in `stages_check.rs`, when `fs::bind_check::run` fails.
pub static STAGE8_BINDS: Explanation = Explanation {
    code: "FX-0886",
    title: "A bind mount failed its self-check",
    meaning: "`fs::bind_check::run` mounts a tmpfs under /tmp by number, with a file, a \
              directory holding a second tmpfs and a listening Unix socket, and binds them: a \
              directory without MS_REC must not show the submount, nor let its mount point be \
              removed or renamed (EBUSY), and with it must show it; a \
              subdirectory, a file, the socket (which connect must reach through the bind) and a \
              directory onto itself must bind, and a file onto a directory or the reverse be \
              ENOTDIR. mountinfo must name each bind as its O_PATH descriptor's /proc link does, \
              with its root inside the filesystem. MS_REMOUNT|MS_BIND|MS_RDONLY must make one \
              bind read-only and no other; a plain MS_REMOUNT|MS_RDONLY every mount of the \
              filesystem and none of another. MS_PRIVATE, MS_SLAVE and MS_UNBINDABLE must be \
              accepted on a mount's root; MS_SHARED, two types, a place inside a mount and \
              MS_MOVE EINVAL. umount2 of a mount with one inside must be EBUSY, and with \
              MNT_DETACH take both, leave `..` from inside the submount where it is, and make a \
              bind from it EINVAL.",
    causes: &[
        "`Namespace::bind` copies the wrong mounts for MS_REC, or roots the bind at the \
         filesystem's root rather than the source's dentry.",
        "`Namespace::remount` and `remount_filesystem` act on the wrong scope, or \
         `remount_at` in `syscall/fsctl.rs` calls the one for the other.",
        "`Namespace::unmount_with` leaves a mount inside the detached one in the table, or \
         leaves a detached mount its parent.",
        "`Namespace::owns` accepts a mount that is no longer in the tree.",
        "`sys_mount` in `syscall/fsctl.rs` takes the operations in another order than \
         Linux's `path_mount`.",
    ],
    see: "src/kernel/extensions/personality/linux/src/fs/bind_check.rs; src/kernel/extensions/personality/linux/src/syscall/fsctl.rs; \
          src/lib/fs/common/vfs/src/namespace.rs",
};

/// For `check_namespaces` in `stages_check.rs`, when
/// `fs::namespace_check::run` fails.
pub static STAGE13_MOUNT_NAMESPACES: Explanation = Explanation {
    code: "FX-0887",
    title: "A mount namespace failed its self-check",
    meaning: "`fs::namespace_check::run` first opens with openat2 from a descriptor of its \
              directory: an absolute link out of it must stay inside with RESOLVE_IN_ROOT \
              (ENOENT), be ELOOP with RESOLVE_NO_SYMLINKS, `..` EXDEV with RESOLVE_BENEATH, a \
              /proc/<pid>/fd link ELOOP with RESOLVE_NO_MAGICLINKS, and struct open_how's size \
              judged as Linux judges it. It then makes two processes. The second must be refused \
              unshare(CLONE_NEWNS) as uid 1000 (EPERM) and unshare of a pid namespace (EINVAL), \
              and granted it as root; /proc/<pid>/ns/mnt must then name the two apart, and a \
              tmpfs each mounts must show in its own mountinfo and not the other's. Then \
              bubblewrap's calls as root: a tmpfs base, newroot bound onto itself, \
              pivot_root(base, oldroot) (after a pivot_root whose put_old is not below the new \
              root is refused EINVAL), a file, a proc, a tmpfs and the stage 12 btrfs bound or \
              mounted into newroot, the old root detached, pivot_root(\".\", \".\") and \
              umount2(\".\", MNT_DETACH). After it / must be the new tree, `..` must stay in \
              it, nothing of the old tree may be reachable, and mountinfo must list the new \
              tree's mounts alone. A btrfs file written through the old root just before its \
              detach must be on the disk after it, as a second, read-only mount of the disk \
              reads it. A native child the second process makes must be in its namespace and \
              root (docs/NAMESPACES.md §2.5).",
    causes: &[
        "`Namespace::copy` shares a table or a mount with the namespace it copies, or leaves \
         a context's root or working directory on the old mounts.",
        "`Mount::tree` is not the copy's, so a walk crosses the first namespace's mount points.",
        "`Namespace::pivot_root` checks in another order than Linux's, or leaves a parent \
         pointer on the old mount.",
        "`chroot_fs_refs` in `syscall/fsctl.rs` does not move the caller's root.",
        "`sys_umount2` does not act on the mount on top of `.`, or does not write out every \
         filesystem of a detached subtree.",
        "`launch::load_native` starts a native child in the first namespace's root rather \
         than its creator's context, or in the first UTS, IPC and cgroup namespaces rather \
         than its creator's.",
    ],
    see: "src/kernel/extensions/personality/linux/src/fs/namespace_check.rs; src/kernel/extensions/personality/linux/src/syscall/namespace.rs; \
          src/kernel/extensions/personality/linux/src/syscall/fsctl.rs; src/kernel/extensions/personality/linux/src/syscall/launch.rs; \
          src/lib/fs/common/vfs/src/namespace.rs",
};

/// For `check_user_namespaces` in `stages_check.rs`, when
/// `fs::userns_check::run` fails.
pub static STAGE13_USER_NAMESPACES: Explanation = Explanation {
    code: "FX-0888",
    title: "A user namespace failed its self-check",
    meaning: "`fs::userns_check::run` makes a process that is uid 1000 make a user namespace. It must be named apart by /proc/<pid>/ns/user and read its ids as 65534 until mapped; be refused a gid_map before setgroups is denied, a uid_map naming kernel root or two ids, and a second write; be accepted its own id mapped to 0 and then read 0 from getuid and in status, while the first namespace reads 1000; and be refused sethostname, mount, setuid to an unmapped id (EINVAL) and setgroups, while holding every capability in its own namespace. A chrooted process must be refused a user namespace. On Credentials: a map opened by root and written by an unprivileged holder must be refused, a set-user-id bit must be ignored by execve in a child namespace, and the sets must go to the namespace's root alone. A read-only bind of /proc/sys must refuse a write with EROFS (docs/NAMESPACES.md §4, U1 to U9).",
    causes: &[
        "`Credentials::privileged` answers true for a process in a child user namespace.",
        "`userns::write_map` accepts a map the rules of Linux's `new_idmap_permitted` refuse, or judges only the opener or only the writer.",
        "`credentials::kernel_id` or `Credentials::shown` is skipped at an id boundary.",
        "`namespace::make_user_namespace` no longer compares the process's root with the namespace's.",
        "`Credentials::exec` honours a set-id bit, or gives the sets to a process that is not its namespace's root.",
    ],
    see: "src/kernel/extensions/personality/linux/src/fs/userns_check.rs; src/kernel/extensions/personality/linux/src/syscall/userns.rs; src/kernel/extensions/personality/linux/src/syscall/credentials.rs; src/kernel/extensions/personality/linux/src/syscall/namespace.rs",
};

/// For `check_small_namespaces` in `stages_check.rs`, when
/// `fs::smallns_check::run` fails.
pub static STAGE13_SMALL_NAMESPACES: Explanation = Explanation {
    code: "FX-0892",
    title: "A UTS, IPC or cgroup namespace, or setns, failed its self-check",
    meaning: "`fs::smallns_check::run` drives the small namespaces through the system-call layer. A UTS namespace made by clone or unshare starts with its creator's host name and then keeps its own, as uname and /proc/sys/kernel/hostname tell it; uid 1000 is refused one and refused sethostname; a maker of a user namespace may name the UTS namespace it made and never the first's. An IPC namespace shares no semaphore keys with the first, counts only its own sets in SEM_INFO and ends with its last holder. In a cgroup namespace /proc/<pid>/cgroup reads / at the root and `..` for what lies outside it, a cgroupfs mounted there has the root as its own, a writer moves processes only between cgroups inside it, and a clone is rooted at its creator's cgroup. A /proc/<pid>/ns link opens as a namespace file: two opens are one inode, readlink names it, NS_GET_USERNS, NS_GET_PARENT, NS_GET_NSTYPE and NS_GET_OWNER_UID answer, and another person's link is refused. setns refuses a closed descriptor, a file that is not a namespace, a type that is not the file's, an ancestor user namespace, the caller's own, a stranger, and a child user namespace's join of the first's UTS or mount namespace, and joins where it may. Pid and network namespaces, CLONE_NEWIPC with CLONE_SYSVSEM and a thread with a new namespace are EINVAL (docs/NAMESPACES.md §12).",
    causes: &[
        "`nsproxy::make` shares the creator's UTS names or IPC table, or skips its CAP_SYS_ADMIN test.",
        "`system::nameable` judges `privileged()` instead of `CAP_SYS_ADMIN` over the namespace's owner.",
        "`cgroupfs::relative_names` ignores the reader's root or leaves out `..`.",
        "`fsctl::filesystem_named` mounts the whole tree for a process in a cgroup namespace, or `cgroupfs::write_to` drops the move rule or judges the writer's namespace rather than the opener's, or `cgroupfs::clone_target` or `job_for_cgroup` has no namespace test.",
        "`nsfs::ioctl` or `nsfs::related` answers a namespace the caller is not inside of, or `nsfs::may_open` admits another person.",
        "`namespace::sys_setns` skips a capability, type or ownership test, or leaves the caller's root and working directory behind.",
    ],
    see: "src/kernel/extensions/personality/linux/src/fs/smallns_check.rs; src/kernel/extensions/personality/linux/src/syscall/nsproxy.rs; src/kernel/extensions/personality/linux/src/fs/nsfs.rs; src/kernel/extensions/personality/linux/src/syscall/namespace.rs; src/kernel/extensions/personality/linux/src/syscall/system.rs; src/kernel/extensions/personality/linux/src/syscall/sem.rs; src/kernel/extensions/personality/linux/src/fs/cgroupfs.rs",
};

/// For `check_pid_namespaces` in `stages_check.rs`, when
/// `fs::pidns_check::run` fails.
pub static STAGE13_PID_NAMESPACES: Explanation = Explanation {
    code: "FX-0891",
    title: "A pid namespace failed its self-check",
    meaning: "`fs::pidns_check::run` makes a namespace with unshare(CLONE_NEWPID) and forks into it. The first process must be pid 1 there and have another number outside, the next 2, and the caller that unshared must not have moved; kill, wait4, getppid, getpgid, getsid and setsid must speak the caller's numbers, refusing a process the namespace cannot see and reading 0 for a parent or group it cannot; an orphan must go to its namespace's init, and the init's end must end the namespace and shut it to new members; an init must ignore SIGTERM, SIGKILL and SIGSTOP from inside, catch a signal it has a handler for, and take SIGSTOP and SIGKILL from an ancestor namespace; si_pid, ssi_pid and SO_PEERCRED must be told in the reader's numbers and 0 for a sender it cannot see; a procfs mounted in a namespace must list only its processes by its numbers, with self, NSpid and ns/pid to match; cgroup.procs must list and take the reader's numbers; and CLONE_NEWPID must need CAP_SYS_ADMIN unless a user namespace comes with it, be refused with CLONE_THREAD or CLONE_PARENT, and stop at 32 levels, each made from a process in the one above; a native child must be numbered in its creator's namespace; and a namespace whose first fork failed must take no later fork (docs/PIDNS.md, P1 to P14).",
    causes: &[
        "`pidns::from_user` or `pidns::to_user` is skipped at a call that names or reports a pid.",
        "`Local::allocate` hands out a number already in use, or does not start at 1 in a namespace.",
        "`Process::reaper_for_orphans` sends an orphan to the machine's pid 1 instead of its namespace's init.",
        "`pidns::init_gone` does not shut the namespace or does not kill its members.",
        "`pidns::discards` lets a signal through to an init that it should not, or keeps SIGKILL from an ancestor namespace out.",
        "A procfs instance lists or finds processes by their kernel numbers.",
        "`namespaces_asked` or `sys_unshare` skips CAP_SYS_ADMIN, the CLONE_THREAD and CLONE_PARENT refusals, or the depth limit.",
        "`launch::load_native` leaves a native child out of its creator's namespace, or `Numbers::drop` leaves a namespace open after its pid 1 went.",
    ],
    see: "src/kernel/extensions/personality/linux/src/fs/pidns_check.rs; src/kernel/extensions/personality/linux/src/syscall/pidns.rs; src/kernel/extensions/personality/linux/src/syscall/family.rs; src/kernel/extensions/personality/linux/src/syscall/kill.rs; src/kernel/extensions/personality/linux/src/fs/procfs.rs",
};

/// For `check_network_namespaces` in `stages_check.rs`, when
/// `fs::netns_check::run` fails.
pub static STAGE13_NETWORK_NAMESPACES: Explanation = Explanation {
    code: "FX-0893",
    title: "A network namespace failed its self-check",
    meaning: "`fs::netns_check::run` makes network namespaces as root and as uid 1000. An unprivileged process must be refused CLONE_NEWNET until it makes a user namespace with it, which then owns it; a new namespace must hold a loopback that is down with no address and no route, and bring 127.0.0.1 and ::1 up by RTM_NEWLINK and by SIOCSIFFLAGS; two namespaces must share no port, no socket and no view of /proc/net or netlink, and a socket must stay in the namespace it was made in when its maker moves. Changes need CAP_NET_ADMIN and raw sockets CAP_NET_RAW over the user namespace that owns the network namespace: an unprivileged process and fake root are refused the first namespace, the owner is allowed its own. A veth pair made by netlink must carry a datagram and a stream between two namespaces and nothing to a third, come up only when both ends do, be moved only by a caller with authority over both owners, follow an end that moves by descriptor, and go with either end. A physical device must move with its ring and come home when the namespace it went to ends; abstract unix names must be per namespace; /proc/<pid>/ns/net and /proc/net must show the reader's; and the ceilings on interfaces, addresses and routes must hold (docs/NETNS.md section 8, NN1 to NN17).",
    causes: &[
        "`NetNamespace::create` shares a stack or starts the loopback up, or `Stack::set_up` no longer gives a loopback its addresses.",
        "`link::net_admin` or `userns::capable_over` answers for a capability over the wrong user namespace, or `HONOURED` lost `CAP_NET_ADMIN` or `CAP_NET_RAW`.",
        "`veth::forward` or `veth::peer` delivers to the wrong end, or `Drop for NetNamespace` leaves a veth end or a device behind.",
        "`namespace::transfer` does not update the device registry or the pair record.",
        "`sockname` keys abstract names without the network namespace, or `/proc/net` reads the first namespace.",
    ],
    see: "src/kernel/extensions/personality/linux/src/fs/netns_check.rs; src/kernel/extensions/personality/linux/src/net/namespace.rs; src/kernel/extensions/personality/linux/src/net/veth.rs; src/kernel/extensions/personality/linux/src/net/device.rs; src/kernel/extensions/personality/linux/src/net/netlink/link.rs; docs/NETNS.md",
};

/// For `check_task_view` in `stages_check.rs`, when
/// `sched::inspect_check::run` fails.
pub static STAGE5_TASK_VIEW: Explanation = Explanation {
    code: "FX-0536",
    title: "the view of a blocked task read it wrongly",
    meaning: "`sched::inspect` reads a task that is not running from outside it, for /proc/<pid>/task/<tid>/syscall, wchan and stack (docs/DEBUG.md): its entry frame and its frame-pointer chain, each word through mm::read_kernel_word, which translates under the page tables' lock and reads only RAM through the direct map. The check holds a kernel task blocked after it recorded its own chain, and requires the view's chain to end in that chain at link addresses; then reads a freed stack and a device window, which must answer nothing. A wrong view sends a person debugging a frozen program to the wrong place; a read that faults stops the kernel from a /proc read.",
    causes: &[
        "`arch::SWITCH_FRAME` no longer names the frame pointer or return address `ferrix_switch` saves, after a change to the switch's pushes.",
        "`chain_of` does not take `backtrace::slide` off, or reports a word that failed `backtrace::in_image`.",
        "`mm::read_kernel_word` reads an address that is unmapped or not RAM instead of answering None.",
        "`sample` reads a task that has not finished its switch away, or is the queue's current.",
    ],
    see: "src/kernel/src/sched/inspect.rs; src/kernel/src/sched/inspect_check.rs; src/kernel/src/mm.rs; src/kernel/src/arch/inspect.rs; docs/DEBUG.md",
};

/// For `check_proc_access` in `stages_check.rs`, when
/// `fs::procaccess_check::run` fails.
pub static STAGE13_PROC_ACCESS: Explanation = Explanation {
    code: "FX-0894",
    title: "/proc let a process look into another's tree",
    meaning: "`fs::procaccess_check::run` makes a dumpable process of uid 1000, one that cleared PR_SET_DUMPABLE, one of uid 2000 and one of root, and reads their /proc/<pid>/root, cwd, exe, fd, fdinfo, maps, environ, syscall and ns/*, and asks get_robust_list of their threads, as uid 1000, as root and as root inside a user namespace. Linux's ptrace_may_access decides: the same user reads a dumpable process of its own, never a non-dumpable one or another user's; root reads all; root inside a namespace reads nothing of another uid. A refusal is EACCES. get_robust_list of a thread of another uid's process must be refused, and /proc/<pid>/stack is root's alone in the first namespace, as Linux's proc_pid_stack asks CAP_SYS_ADMIN.",
    causes: &[
        "`credentials::may_access` answers true for a caller that is neither the same user nor privileged over the target's user namespace.",
        "`procfs::may_inspect` is skipped on a link, on the `fd` or `fdinfo` directory, or on `maps`, `environ` or `syscall`, or `procfs::may_open` lets a reader that is not root in the first namespace open `stack`.",
        "`credentials::may_access` lets the capability over a target's user namespace stand for the capability over a target that is not dumpable, or reads a process findable before `attributes::inherit` as dumpable.",
        "`attributes::credentials_changed` is not called when a process changes the ids it acts as, so the process stays dumpable.",
    ],
    see: "src/kernel/extensions/personality/linux/src/fs/procaccess_check.rs; src/kernel/extensions/personality/linux/src/fs/procfs.rs; src/kernel/extensions/personality/linux/src/syscall/credentials.rs",
};

/// For `check_time_namespaces` in `stages_check.rs`, when
/// `fs::timens_check::run` fails.
// CHECKS-ONLY: for `check_time_namespaces` in `stages_check.rs`.
pub static STAGE13_TIME_NAMESPACES: Explanation = Explanation {
    code: "FX-0910",
    title: "A time namespace failed its self-check",
    meaning: "`fs::timens_check::run` has a root process `unshare(CLONE_NEWTIME)`, write the namespace's offsets and fork a child into it. The caller must stay in the first namespace (`ns/time`) and name a new one in `ns/time_for_children`; `timens_offsets` must read in Linux's layout, refuse garbage, a fourth field, a third line, a clock other than monotonic and boottime and nanoseconds past a second (EINVAL), an offset that makes a clock negative or passes KTIME_SEC_MAX (ERANGE), and every write once a process is made in the namespace or for the first namespace (EACCES). The child must read CLOCK_MONOTONIC, CLOCK_MONOTONIC_RAW, CLOCK_MONOTONIC_COARSE and CLOCK_BOOTTIME shifted by their offsets, CLOCK_REALTIME not at all, and `times`, `sysinfo` and /proc/uptime must count the boot-time offset; an absolute clock_nanosleep, timerfd_settime and FUTEX_WAIT_BITSET deadline given in the child's clock must be converted to the host's counter. Creating a namespace needs CAP_SYS_ADMIN, writing its offsets CAP_SYS_TIME over its owner by opener and writer; a namespace made with a user namespace is owned by it; fake root there is not privileged to set the clock. A child forked into another time namespace must map the vDSO variant whose data page says system call, at its parent's address, and leave its parent's mapping alone (docs/NAMESPACES.md §12.1).",
    causes: &[
        "`Held::for_fork` does not freeze the namespace, or gives the child the parent's own namespace rather than its `time_for_children`.",
        "`TimeNamespace::shown` or `host` is skipped, or given the wrong sign, at `sys_clock_gettime`, `sys_clock_nanosleep`, `sys_timerfd_settime`, the futex wait, `sys_times`, `sys_sysinfo` or `/proc/uptime`.",
        "`timens::write_offsets` judges only the opener or only the writer, drops the range test or accepts text Linux refuses.",
        "`sys_unshare` moves the caller's own clocks, or makes a namespace without CAP_SYS_ADMIN.",
        "`family::retarget_vdso` does not swap the view, or swaps a space the child shares.",
    ],
    see: "src/kernel/extensions/personality/linux/src/fs/timens_check.rs; src/kernel/extensions/personality/linux/src/syscall/timens.rs; src/kernel/extensions/personality/linux/src/syscall/time.rs; src/kernel/extensions/personality/linux/src/syscall/vdso.rs; src/kernel/extensions/personality/linux/src/syscall/namespace.rs",
};

/// For `check_mount_permissions` in `stages_check.rs`, when
/// `fs::mountperm_check::run` fails.
// CHECKS-ONLY: for `check_mount_permissions` in `stages_check.rs`.
pub static STAGE13_MOUNT_PERMISSIONS: Explanation = Explanation {
    code: "FX-0900",
    title: "Mount permissions failed their self-check",
    meaning: "`fs::mountperm_check::run` makes a process of uid 1000. Sharing the first namespace's mounts, or in a user namespace of its own that did not copy them, it must be refused mount (EPERM). After unshare(CLONE_NEWUSER | CLONE_NEWNS) it may mount a tmpfs, which comes out nosuid,nodev, and must be refused proc, devtmpfs, sysfs, cgroup2 and btrfs. A mount the first namespace made ro,nosuid,nodev and this copy holds may not have ro or nosuid cleared (EPERM), may be unmounted or detached by no one alone (EINVAL), and a bind of / without MS_REC over it is EINVAL. A plain MS_REMOUNT of the host's filesystem is EPERM and of its own tmpfs is allowed. A directory it mounted over in its own namespace can be removed by the first namespace.",
    causes: &[
        "`namespace::may_mount` answers true for a process that does not hold `CAP_SYS_ADMIN` over the mount namespace's owner.",
        "`fsctl::sys_mount` lets a confined process mount a filesystem other than tmpfs, or leaves out nosuid,nodev.",
        "`Namespace::copy_as` is called without `lock` for a copy its owner does not own, or `Namespace::remount`, `unmount_with`, `bind` or `pivot_root` ignore a lock.",
        "`Namespace::busy` counts a mount of another namespace as a pin, or `detach_elsewhere` leaves it on a name that is gone.",
    ],
    see: "src/kernel/extensions/personality/linux/src/fs/mountperm_check.rs; src/kernel/extensions/personality/linux/src/syscall/fsctl.rs; src/kernel/extensions/personality/linux/src/syscall/namespace.rs; src/lib/fs/common/vfs/src/namespace.rs",
};

/// For `check_semaphores` in `stages_check.rs`, when `syscall::sem_check::run`
/// fails.
pub static STAGE7_SEMAPHORES: Explanation = Explanation {
    code: "FX-0702",
    title: "System V semaphores failed their self-check",
    meaning: "`syscall::sem_check::run` makes semaphore sets through the functions `semget`, \
              `semop`, `semtimedop` and `semctl` reach. A key must find its set, and IPC_EXCL, a \
              missing key, a size past the set's or SEMMSL, and a stranger's access to a set of \
              mode 0600 are refused as Linux refuses them. SETVAL, GETVAL, SETALL, GETALL and \
              GETPID must agree; a call half of whose operations could go must leave none done; \
              IPC_NOWAIT, ERANGE, EFBIG and EACCES as Linux. IPC_STAT must put the mode and \
              sem_nsems where the UAPI headers do in the 32-bit, x86-64 and generic layouts, and \
              IPC_SET must hand the set over. A process that took one with SEM_UNDO and was \
              killed must give it back, and a keyed set it held must be found by its key, read and \
              taken by a new process in another job. A waiter task must be ended by an increment, by SETVAL \
              to zero, by an interruption (EINTR), by its deadline (EAGAIN, not before it) and by \
              IPC_RMID (EIDRM), and the job it ran in must hold no heap after each. A job must be \
              refused ENOSPC at its per-job bound while a sibling makes one, and every set the \
              check made must be gone.",
    causes: &[
        "`attempt` or `revert` leaves an operation of a refused call done, or `run_queue` does \
         not complete a waiter that can go now.",
        "A waiter's `Pending` record is not taken off the queue on the way out, so its charge \
         outlives it and GETNCNT still counts it.",
        "`Ticket::answer` stores the result without waking the task, or `wait` returns before \
         re-reading the ticket under the set's lock.",
        "`Process::release` no longer calls `sem::exit`, or `exit` looks for the undo record \
         under a different owner.",
        "`encode_semid` writes a field at an offset another layout uses.",
        "`create` counts the sets of every job, or of none, against the per-job bound.",
    ],
    see: "src/kernel/extensions/personality/linux/src/syscall/sem_check.rs; src/kernel/extensions/personality/linux/src/syscall/sem.rs; \
          src/kernel/extensions/personality/linux/src/syscall/process.rs Process::release",
};

/// For `check_shared_memory` in `stages_check.rs`, when
/// `syscall::shm_check::run` fails.
pub static STAGE7_SHARED_MEMORY: Explanation = Explanation {
    code: "FX-0703",
    title: "System V shared memory failed its self-check",
    meaning: "`syscall::shm_check::run` makes shared memory segments through the functions \
              `shmget`, `shmat` and `shmctl` reach. A key must find its segment, and IPC_EXCL, a \
              missing key, a size of zero, past SHMMAX or past the segment's, and a stranger's \
              access to a segment of mode 0600 are refused as Linux refuses them. IPC_STAT must \
              put the mode, shm_segsz, shm_cpid and shm_nattch where the UAPI headers do in the \
              32-bit, x86-64 and generic layouts, and IPC_INFO and SHM_INFO must report the \
              limits and the use. An attach must be refused without the mode's permission and \
              allowed to root over a stranger's mode-0600 segment. IPC_RMID while attached must \
              free the key and keep the segment, SHM_DEST, until its last detach, and then take \
              it out. A key and an id of the first IPC namespace must not be found from a new \
              one, whose SHM_INFO counts only its own segment. A job must be refused ENOSPC at \
              its per-job segment bound and at its per-job reserved-page bound while a sibling \
              makes one, and every segment the check made must be gone with its charge.",
    causes: &[
        "`attach` checks the permission after it counts the attach, or not at all.",
        "`Attachment::drop` does not take a removed segment out, or `remove` takes out one \
         still attached.",
        "`encode_shmid` writes a field at an offset another layout uses.",
        "`create` counts the segments or reserved pages of every job, or of none, against \
         the per-job bounds.",
        "A search by key or id looks in another namespace's table than the caller's.",
    ],
    see: "src/kernel/extensions/personality/linux/src/syscall/shm_check.rs; src/kernel/extensions/personality/linux/src/syscall/shm.rs",
};

/// For `check_eventfd` in `stages_check.rs`, when the eventfd check fails.
pub static STAGE8_EVENTFD: Explanation = Explanation {
    code: "FX-0882",
    title: "eventfd failed its self-check",
    meaning: "`fs::eventfd_check::run` builds a process and makes eventfds by number. One made \
              with an initial value must read it back and then be empty, EAGAIN when non-blocking; \
              two writes must add up to one read, and with EFD_SEMAPHORE each read takes one. The \
              counter stops at u64::MAX - 1: the write past it is EAGAIN, and poll stops answering \
              writable there. A blocking read must wait, and a write must end the wait by waking \
              it. Registered edge-triggered in an epoll set, the eventfd must be reported after \
              each write although it stays readable. A flag eventfd2 does not take, a buffer \
              shorter than eight bytes, a write of u64::MAX and lseek are refused as Linux refuses \
              them. A poll and an epoll_wait waiting on an eventfd in tasks of their own must be \
              ended by a write's wake -- the blocking read, the poll and the epoll_wait each on \
              one of three attempts, every miss printed -- and a 120 ms poll on a quiet eventfd \
              must look at most 12 times, sleeping on its queues rather than looking every 5 ms. \
              The run is done twice and must leave no frame behind.",
    causes: &[
        "A pollable inode's `poll_queues` names a queue other than the one its changes wake, or \
         `WaitQueue::wait_on_any` does not put the task on every queue, so a poll or an \
         epoll_wait is ended by its recheck.",
        "`Sources::recheck` does not trust queues every file vouched for, or an inode answers \
         `false` from `poll_queues`, so a quiet wait looks every 5 ms.",
        "`EventFd::write_stream` does not wake the readable queue, or `read_stream` the writable \
         one, so a waiting reader sleeps until its recheck and an edge-triggered registration \
         misses the second write.",
        "`fits` lets the counter reach u64::MAX, or `poll` measures writable against a different \
         limit than a write does.",
        "`sys_eventfd2` takes a flag Linux refuses, or does not pass EFD_NONBLOCK to the open \
         file.",
        "The host stopped the emulator for about the one-second recheck just before the write, \
         in all three attempts: on resuming, the recheck's overdue timer races the write and \
         can end the wait first. One stop spoils one attempt, and the attempt lines say which \
         wait each time.",
    ],
    see: "src/kernel/extensions/personality/linux/src/fs/eventfd_check.rs; src/kernel/extensions/personality/linux/src/fs/eventfd.rs; src/kernel/extensions/personality/linux/src/fs/wake.rs; \
          src/kernel/src/sched/wait.rs; src/kernel/extensions/personality/linux/src/syscall/eventfd.rs; \
          src/kernel/extensions/personality/linux/src/fs/anon.rs",
};

/// For `check_timerfd` in `stages_check.rs`, when the timerfd check fails.
pub static STAGE8_TIMERFD: Explanation = Explanation {
    code: "FX-0883",
    title: "timerfd failed its self-check",
    meaning: "`fs::timerfd_check::run` builds a process and makes timerfds by number. \
              timerfd_create must take TFD_NONBLOCK and TFD_CLOEXEC and refuse other flags and \
              clocks; a disarmed timer reads EAGAIN. A one-shot timer must not be readable before \
              its deadline and must read 1, once, after it. A periodic timer armed at an absolute \
              time in the past must be readable at once and read every interval that passed. \
              timerfd_gettime must report the time left and the interval in both itimerspec \
              layouts, timerfd_settime the setting it replaced, and a zero value must disarm. A \
              set of CLOCK_REALTIME must fire an absolute real-time timer it carried past, make \
              one armed with TFD_TIMER_CANCEL_ON_SET read ECANCELED once, and leave a monotonic \
              one alone. A blocked read, a poll and an epoll_wait, each waiting before the timer \
              is armed, must be ended by the timerfds thread's wake at the deadline and come back \
              within a quarter of the one-second recheck, on one of three attempts each: each \
              attempt that misses prints a line saying how late it was and what ended it. The run \
              is done twice and must leave no frame behind, the thread's stack included.",
    causes: &[
        "The `timerfds` thread did not start when a timer was armed, sleeps past the earliest \
         deadline, or counts an expiration without waking the timer's queue, so a waiter is \
         ended by its recheck a second late.",
        "The host stopped the emulator across a deadline in all three attempts: the guest's \
         clock runs on while it is stopped, so the timer fires as late as the stop was long. \
         One stop spoils one attempt; three in a row is a host too loaded to time anything on, \
         and the attempt lines show the lateness each time.",
        "`State::count` miscounts the intervals that passed, or moves the deadline to the wrong \
         side of now.",
        "`TimerFd::set` keeps the count of the setting it replaced, or keeps no interval when \
         disarming.",
        "`clock_was_set` is not called from `clock_settime` or `settimeofday`, or does not wake \
         the thread, so a real-time deadline does not move with the clock.",
        "The thread does not exit once nothing is armed, or a timer closed does not tell it, so \
         its stack is counted against the frame window.",
    ],
    see: "src/kernel/extensions/personality/linux/src/fs/timerfd_check.rs; src/kernel/extensions/personality/linux/src/fs/timerfd.rs; \
          src/kernel/extensions/personality/linux/src/syscall/timerfd.rs; src/kernel/extensions/personality/linux/src/syscall/time.rs; src/kernel/extensions/personality/linux/src/fs/wake.rs; \
          src/kernel/src/sched/wait.rs",
};

/// For `start_worker` and `join_worker` in `stages_check.rs`, when a check on a
/// worker could not start or did not end.
// CHECKS-ONLY: for `WORKER_CHECKS` in `stages_check.rs`.
pub static BOOT_CHECK_WORKER: Explanation = Explanation {
    code: "FX-0972",
    title: "a boot check on a worker did not run to its end",
    meaning: "Most boot checks run on the boot task; a few run beside it, each on a worker with \
              a stack the boot stack's size (`stages_check`'s table, docs/TEST-TIME.md, boot \
              time). The boot joins each before going on and every check must have finished, \
              reaped, before the success marker. The sentence names the check.",
    causes: &[
        "No memory for the worker's task or stack.",
        "The check is stuck: read its own lines, and what the machine was doing, in the log.",
    ],
    see: "src/kernel/src/stages_check.rs; docs/TEST-TIME.md",
};

/// For `check_crash_hold` in `stages_check.rs`, when the crash hold's check
/// fails.
// CHECKS-ONLY: for `check_crash_hold` in `stages_check.rs`.
pub static STAGE8_CRASH_HOLD: Explanation = Explanation {
    code: "FX-0895",
    title: "the crash hold failed its self-check",
    meaning: "`syscall::deliver::check_the_crash_hold` arms /dev/ferrix-crashes from a check \
              process and makes faults through the fault path's own entry. Unarmed, a fault must \
              end its process at once. Armed, a fatal fault must be held: its line read, its \
              process shown as t (tracing stop), its other thread parked, not stopped, and not \
              released by SIGCONT; done, SIGKILL, another thread's exit_group and the reader's \
              close must each release it at once, and with no done the 2 s deadline must, \
              every end by the fault's signal. Sixteen are held at once and a seventeenth is \
              not, and counted; the reader's own process and one holding its description are \
              never held (docs/LOGGING.md §21, crash-1 to crash-4, load-ring statements).",
    causes: &[
        "`fs::crashes::hold` waits without its deadline, or `CrashFile`'s drop does not \
         release the held slots: the check's wait for an end times out.",
        "`Process::end` does not take the held fault's signal, so a SIGKILL or an exit_group \
         ends a held process by its own status.",
        "`Process::must_park` does not count the hold, or `return_to_user` parks a held thread \
         as a stop, which SIGCONT undoes.",
        "The host stopped the emulator for longer than the check's one-second margin.",
    ],
    see: "src/kernel/extensions/personality/linux/src/fs/crashes.rs; src/kernel/extensions/personality/linux/src/syscall/deliver/hold_check.rs; \
          src/kernel/extensions/personality/linux/src/syscall/deliver.rs; src/kernel/extensions/personality/linux/src/syscall/process.rs",
};

/// For `check_signalfd` in `stages_check.rs`, when the signalfd check fails.
pub static STAGE8_SIGNALFD: Explanation = Explanation {
    code: "FX-0884",
    title: "signalfd failed its self-check",
    meaning: "`fs::signalfd_check::run` builds a process, gives SIGUSR1, SIGUSR2 and SIGALRM \
              handlers so a signal sent to it stays pending, and makes signalfds by number. \
              signalfd4 must take SFD_NONBLOCK and SFD_CLOEXEC, refuse other flags, a mask that \
              is not eight bytes, a mask it cannot read and a descriptor that is not a signalfd, \
              and never keep SIGKILL or SIGSTOP in a mask. With nothing pending a read is EAGAIN \
              and poll is not readable. A signal sent and pending must poll readable and read \
              back as a signalfd_siginfo naming it, SI_USER and its sender, and be pending no \
              longer; two come back in one read, lowest first; one outside the mask stays \
              pending until signalfd4 gives the descriptor a mask holding it. A blocked read, a \
              poll and an epoll_wait, each waiting before the signal is sent, must be ended by \
              the wake its arrival makes and come back within a quarter of the one-second \
              recheck, on one of three attempts each: each attempt that misses prints a line \
              saying how late it was and what ended it. The run is done twice and must leave no \
              frame behind.",
    causes: &[
        "`Process::notify_signal` or `notify_signal_to` does not wake `signal_arrived`, so a \
         waiter on a signal it blocks is ended by its recheck a second late.",
        "`SignalFd::take` reads the thread's queue or the process's but not both, or takes a \
         signal outside the mask.",
        "`Origin::encode_signalfd` puts a field at the wrong offset of `signalfd_siginfo`.",
        "`sys_signalfd4` checks the flags before it reads the mask, or makes a new descriptor \
         when it was handed one to change.",
        "The host stopped the emulator between the send and the waiter's return in all three \
         attempts: the guest's clock runs on while it is stopped, so the waiter comes back as \
         late as the stop was long. One stop spoils one attempt, and the attempt lines show the \
         lateness each time.",
    ],
    see: "src/kernel/extensions/personality/linux/src/fs/signalfd_check.rs; src/kernel/extensions/personality/linux/src/fs/signalfd.rs; \
          src/kernel/extensions/personality/linux/src/syscall/signalfd.rs; src/kernel/extensions/personality/linux/src/syscall/signal.rs; \
          src/kernel/extensions/personality/linux/src/syscall/process.rs notify_signal; src/kernel/extensions/personality/linux/src/fs/wake.rs",
};

/// For `check_madvise` in `stages_check.rs`, when the madvise check fails.
pub static STAGE8_MADVISE: Explanation = Explanation {
    code: "FX-0872",
    title: "madvise failed its self-check",
    meaning: "`user::madvise_check::run` builds a process and calls madvise by number. Eight \
              written pages of private anonymous memory dropped with MADV_DONTNEED, and again \
              with MADV_FREE, must come back as exactly eight frames in a frame window, leave \
              the resident count eight lower, and read as zeros, while the page on either side \
              keeps what it held. A page a fork child shares copy-on-write must keep the child's \
              contents when its parent drops it. A private mapping of a memfd must give back the \
              two pages it copied and show the file there again; a shared one must still show \
              what it wrote; the file must keep every page. MADV_REMOVE must punch a hole in \
              shared anonymous memory that a fork child sees too, giving back two frames. Every \
              hint must be accepted and drop nothing, and madvise must refuse as Linux does: an \
              unaligned address, unknown advice, MADV_WIPEONFORK and MADV_MERGEABLE, a length \
              that wraps, MADV_FREE and MADV_REMOVE where they do not apply, and a hole, which \
              is ENOMEM once the mapped part is advised. The run is done twice and must leave \
              no frame behind.",
    causes: &[
        "`AddressSpace::advise_region` takes the translations down but not the pages out of \
         the region's object, or of a private file mapping's shadow, so no frame goes back \
         and the next touch shows the old contents.",
        "`advise` releases the frames before its shootdown, or holds its lock across it.",
        "A shared mapping's pages are taken out of its object, which loses what every other \
         mapping of it wrote.",
        "`sys_madvise` rounds the length in 64 bits on a 32-bit build, or checks it before the \
         advice and the alignment.",
    ],
    see: "src/kernel/src/user/madvise_check.rs; src/kernel/src/user/space.rs advise; \
          src/kernel/extensions/personality/linux/src/syscall/memory.rs sys_madvise; src/kernel/src/user/vmo.rs take_range, retire",
};

// CHECKS-ONLY: stages_check.rs
/// For `check_resident_counts` in `stages_check.rs`, when
/// `user::rss_kept_check::run` fails.
pub static STAGE8_RSS_KEPT: Explanation = Explanation {
    code: "FX-0976",
    title: "the kept resident counts failed their self-check",
    meaning: "`user::rss_kept_check::run` builds a process and, by system call, makes each kind \
              of change that moves a space's resident pages: a first touch, an mprotect split \
              and merge, an munmap of a middle, madvise(DONTNEED), a fork with copy-on-write \
              writes in both spaces and shared memory both see, the child's exit, a memfd \
              mapped shared twice and private once and written, a fork writing the private \
              mapping's copies, a truncation under them, an mremap move, and 4,000 regions in \
              Wine's pattern. After each, the kept counts procfs reads must equal a recount of \
              every region's object (`user::rss_check::recount`), no object may still count for \
              a space that went, and a read of the counts over 4,000 regions must take no more \
              than four times one over a single region and a millisecond (`L.user.236`, \
              `L.user.237`).",
    causes: &[
        "A path changed an object's pages without going through `user::rss::Frames`, or a \
         space's regions without moving their objects' covers (`user::space`'s `count_in`, \
         `count_out`).",
        "A shadow's page change did not move its file's mask, so a private file mapping's copy \
         is counted as its file's page too, or neither.",
        "A space's drop left its views on an object, which goes on counting for nobody.",
        "The read walks the regions again.",
    ],
    see: "src/kernel/src/user/rss_kept_check.rs; src/kernel/src/user/rss.rs; \
          src/kernel/src/user/rss_check.rs; docs/RSS-COUNTS.md",
};

/// For `check_program_files` in `stages_check.rs`, when the check of programs mapped
/// from their files fails.
pub static STAGE8_PROGRAM_FILES: Explanation = Explanation {
    code: "FX-0871",
    title: "a program mapped from its file failed its self-check",
    meaning: "`fs::exec_check::run` loads a 72 MiB program -- past the 64 MiB `fs::read_file` \
              reads -- from a file whose pages a counting page source fills, as btrfs fills \
              its page cache. Loading it must read at most four of its pages, and the large \
              segment's whole pages must be one private mapping of the file. A read 40 MiB in \
              must be the file's byte and fill one run of pages; a write 50 MiB in must read \
              back and leave the file's page as it was; the bytes past the segment's file \
              contents must be zero although the file's are not. The program must then run to \
              its status. Second, the same program as a sparse 72 MiB file under /tmp is opened \
              as execve opens one, and a fork of its process, with the file's name removed, \
              must execve /proc/self/exe, which leads to the program's file, and run it to its \
              status; /proc/<pid>/exe must read as the path with (deleted) after it.",
    causes: &[
        "`load::place` copies a segment rather than mapping it, or `ProgramFile::open` reads \
         more than the headers, so loading reads the whole file.",
        "`load::map_runs` maps a writable segment shared, or `writable_in_place` lets a write \
         through the file's page, so a write reaches the file.",
        "The page a segment's file contents end on is mapped from the file rather than \
         copied, so `.bss` shows the file's bytes.",
        "`Process::forked` does not copy the parent's identity, so a fork child's \
         /proc/self/exe is ENOENT; or procfs's `link_location` is not answered, so the link \
         is followed as text to a name that is gone.",
    ],
    see: "src/kernel/extensions/personality/linux/src/fs/exec_check.rs; src/kernel/extensions/personality/linux/src/syscall/load.rs; src/kernel/src/syscall/program.rs; \
          src/kernel/extensions/personality/linux/src/syscall/exec.rs; src/kernel/extensions/personality/linux/src/fs/procfs.rs; src/lib/fs/common/vfs/src/walk.rs; \
          docs/CHROME.md",
};

/// For `check_init_inputs` in `stages_check.rs`, when `init::check` fails.
pub static INIT_INPUTS: Explanation = Explanation {
    code: "FX-1503",
    title: "init took or refused an input other than set_inputs says",
    meaning: "`init::check` judges sets of entries under `.ferrix/init/` made up as an \
              initramfs could carry them, as `fs::init` hands the boot archive's to \
              `init::set_inputs`: the program, the script and the commands are each taken \
              when one regular file with one link carries them, and refused -- the input \
              taken as absent -- for a second entry of the name, a directory, a second link, \
              a script with a NUL and a command list that does not end in two NULs; any \
              other name, and a file where the inputs' directory belongs, are refused and \
              change nothing else. A second `set_inputs` must be refused and leave pid 1's \
              inputs as they were.",
    causes: &[
        "`init::judge` lost a refusal, or refuses an entry it should take.",
        "`init::set_inputs` took a second call, so what pid 1 runs could change after the \
         boot archive was read.",
    ],
    see: "src/kernel/src/init.rs set_inputs; src/kernel/src/init.rs check; \
          src/kernel/extensions/personality/linux/src/fs/mod.rs init; docs/certification/ITEM.md section 2",
};

/// For `check_init_calls` in `stages_check.rs`, when `syscall::init_calls_check::run`
/// fails.
pub static INIT_CALLS: Explanation = Explanation {
    code: "FX-1502",
    title: "a kernel call init needs did not do what docs/INIT.md §11 says",
    meaning: "`syscall::init_calls_check::run` checks the kernel items of init's landing L8 \
              (docs/INIT.md §11). K2: the channel `init::bootstrap_channel` makes for pid \
              1, given as `exec::run_init` gives it, must hold exactly one message for \
              `process_bootstrap` to find -- the 8-byte hello `FXIN` version 1 with no \
              handle -- with the kernel's end open, and a program given it must take it by \
              number, close it and exit 0, the kernel's end hearing the close. K6: \
              `process_status` (0x1034) must read a process nothing ended as running, one a \
              SIGTERM ended as killed by 15, one its job's kill ended as killed by 9, and a \
              program that exited 42 as exited with 42; and refuse a handle without WAIT \
              (ACCESS_DENIED), a channel (WRONG_TYPE) and an unmapped answer (FAULT). K4: \
              `port_fd` (0x101B) must give a descriptor, close-on-exec when asked, that \
              polls readable only while the port has a packet; an epoll_wait of five \
              seconds on it must be woken, by the port's queue and within 900 ms, by a \
              packet a kernel task queues 50 ms in, and report EPOLLIN with its cookie; it \
              must go quiet once port_wait takes the packet, read as EINVAL, keep the port \
              after the handle is closed, and refuse an unknown flag, a channel and a handle \
              without WAIT. K3: \
              `process_give` (0x1032) must move a handle out of the \
              caller's table into its own child's bootstrap slot, and `process_bootstrap` \
              (0x1033) must answer that handle once, with its rights, and zero after and in a \
              process given nothing. A give must be refused with NOT_CHILD into another's \
              child, NO_PROCESS for a pid naming nothing, ACCESS_DENIED without TRANSFER, \
              BAD_HANDLE for handle zero, ALREADY_BOUND a second time, and BAD_STATE to a \
              child that completed an execve with nothing given or that has ended, each \
              leaving the handle with the caller. A handle given before an execve must be \
              there after it, and one never taken must be closed when the child ends. Then a \
              fork of a loaded program, given a channel end, must execve /tmp/k3-exec, take \
              its bootstrap by number, close it and exit 0, the kept end hearing the close; \
              its parent, given nothing, must exit with the close's EBADF (247).",
    causes: &[
        "`fs/portfd.rs` offers `poll` a queue the port does not wake, or none, so a wait \
         ends only at its own next look; or a way of queueing a packet in \
         `object/port.rs` no longer wakes the port's queue.",
        "`process_status` (`syscall/native.rs`) read the status without the signal the \
         personality records beside it (`Exit::record`), so a killed process reads as \
         exited with 128 plus the signal, or it reads an exit before the process ended.",
        "`init::bootstrap_channel` no longer writes the hello from `src/lib/proto/native-abi`'s \
         `bootstrap` module, or writes more than one message, or `exec::give_bootstrap` \
         does not put the program's end in the new process's slot.",
        "`process_give` (`syscall/launch.rs`) judged the parent by something other than the \
         child's own parent pointer, or `give_bootstrap` (`syscall/native.rs`) copied the \
         handle rather than removing it, or moved it before checking the slot.",
        "`execve` did not seal the slot (`Process::mark_execed` calling `seal_bootstrap`), \
         or sealed a slot already holding a handle, which the new program then cannot take.",
        "A process's release does not dispose of an untaken bootstrap \
         (`close_bootstrap`), so the peer never hears PEER_CLOSED.",
        "The program's machine code (`arch::USER_BOOTSTRAP_PROGRAM`) does not make the calls \
         by the numbers `src/lib/proto/native-abi` gives, or the dispatcher does not route a native \
         number from a Linux program.",
    ],
    see: "src/kernel/extensions/personality/linux/src/syscall/init_calls_check.rs; src/kernel/src/init.rs; \
          src/kernel/src/syscall/native.rs; src/kernel/extensions/personality/linux/src/syscall/launch.rs; \
          src/kernel/src/object/process.rs; src/lib/proto/native-abi/src/nr.rs; \
          src/kernel/extensions/personality/linux/src/fs/portfd.rs; src/lib/proto/native-abi/src/bootstrap.rs; \
          docs/INIT.md §6, §9, §11, §16",
};
