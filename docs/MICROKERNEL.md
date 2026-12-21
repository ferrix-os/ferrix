# Ferrix as a certifiable microkernel

**Revision 15, 2026-10-13.** The customer asked for a plan to switch Ferrix
to a microkernel whose ring 0 can be certified whole. This document is that
plan. **The customer answered most of §11 on 2026-10-13** (recorded under
*Decisions* in `docs/BACKLOG.md` on this branch; §11 has the words and the
plan's readings of them apart): route C with the Linux ABI in user space,
maximum performance with both builds gated, a certified `btrfsd`, maximum
certification (the top level of each standard, IEC 61508 at SIL 4, for the
new kernel from M7), a build switch for speculation inside a Linux partition,
ARMv7-A as a native-only safety target, timing claims on AArch64 safety
processors only, feature work allowed with growth reported, user-space disk
checks, the consultant's certified-component set, IEC 61508 SIL 4 as the
first standard, nazuna as the measurement host with seL4's methods to reach
the targets, a proof toolchain and a safety board. §11 lists what is still
open. It reopens three
earlier positions:

* the 2026-09-16 decision (a monolithic core, capability seams, device
  drivers in ring 3);
* the 2026-09-27 shelving of `docs/OPAQUE-KERNEL.md`'s option B;
* `docs/ARCHITECTURE.md` §2, which says the Linux ABI is Ferrix's own and
  "not a compatibility layer over something else". Under this plan it is
  served by a user-space process on top of the native kernel (§2.2, §11 Q2).

It takes as inputs the two decisions `docs/certification/CLAIM.md` leaves
open: the claim's wording (§1 there) and the first standard (§2 there).

Figures marked *guess* are estimates, not measurements. Points are in the
backlog's units, for the product owner to convert.

## 1. Why

Today ring 0 holds the certified item and the uncertified load together
(`docs/certification/ITEM.md` §2). Measured with
`check-item-boundary.py --report` on `main` at 5450ee1fe:

| Ring | Product lines | In-kernel test lines |
|---|---:|---:|
| `core` | 70,158 | 32,432 |
| `item` | 9,382 | 4,274 |
| `load` | 72,228 | 47,319 |

(Since, 2026-12-09: that is still the shape of `present` and `desktop`, which build with `personality=kernel` (`tools/common/data/profiles/present.toml`, `desktop.toml`), and `certification-item.json`'s reference configuration is still `kernel_profile` `present`. `fast` and `max` build with `personality=user`, the load running as `linuxd`, at level none (`profiles/fast.toml`, `max.toml`). The table is not re-measured.)

The item is 52.4% of the kernel's product code. The other 47.6% runs with the
item's privileges, so every claim about the item is argued *around* the load:
28 composition-root edges from `main.rs` into the load, 57 `mod`
declarations of a higher ring, and AoU-3 forbidding a safety function in the
Linux layer. `CLAIM.md` §3.1 names the four arguments this forces and which
are not yet written: (a) memory, held only by safe Rust and an audit of the
load's `unsafe`; (b) resources, since the load's allocations share the item's
heap and are not fallible (FX-0008, AoU-5); (c) time, since load code holds
spin locks with preemption off (FX-0503); (d) failure, since a panic in the
load is a kernel stop.

The shape a certificate wants is the separation kernel's: **all product code
in ring 0 is the certified item, and everything else is a process the item
isolates** (§2.1 says what else stays in ring 0: the item's own boot checks).
Then the safety element's boundary is the privilege boundary (the TOE and
the element's certified user-space items are stated in §6.1), and §3.1's (a) to (d) stop being arguments about code in the same
address space (§6.4 says how far that goes, and where it does not).

## 2. What the switch is

### 2.1 The target

**Ring 0 holds no `load` ring.** The manifest keeps two rings in the kernel:
`core`, with its dependency rule, and `item`. Under the customer's
maximum-certification answer (§6.5) **the targets move from the rings to the
item**: one item, one set of targets. `core` and `item` stay as two
**layers**, and the rule that `core` names nothing in `item` stays checked
(§11 Q11, the consultant's recommendation, ledger 886): a layered kernel with
an enforced dependency direction is the architecture evidence CC ADV_INT.3,
ISO 26262-6 and IEC 61508-3 ask for, `core` is F2's natural proof scope (no
firmware parsing or bring-up), and keeping it costs one manifest field.
Coverage, MC/DC and requirements are reported per item, with per-layer sizes
for information.

Ring 0 also holds the in-kernel boot checks, 84,025 lines of verification
code today (36,706 of them the item's and the core's). Those that test the
kernel stay: they are verification code run in ring 0 by the reference
images (`ferrix.checks`), held to the fallible-allocation, `unsafe`-trace and
panic rules, and argued as executed code, not deactivated code. Those that
test the load leave with it, after the evidence they carry has been re-homed
(§6.2, B5).

**What stays in ring 0**, the kernel:

* trap, system call and exception entry on x86-64, AArch64 and ARMv7-A;
* address spaces, VMOs (anonymous, physical, contiguous, pager-backed),
  mapping into a space named by a handle;
* threads, processes, jobs, quotas, the scheduler with time budgets;
* handles and rights, channels, ports, events, timers;
* interrupts as objects, the IOMMU, I/O mappings, pins and pin quarantine;
* the device registry and its kernel-owned configuration space (§3, K8):
  enumeration, BAR placement, MSI and MSI-X, ATS, PRI and ACS, bus mastering,
  device quiesce, limits and isolation;
* SMP, speculation domains, the speculation defences (`SPECULATION.md`);
* **restricted mode** (§3, K1) and **shared processes** (K11);
* audit (`audit.rs`, `AUDIT_READ`, the FAU claims) for the events the kernel
  still sees (§6.1);
* power-off and reset, and their ordering with the servers that hold disks
  (`power.rs`; the hook list of the bm-nvme-stop review, ledger 792);
* clocks, and the time page that Linux's vDSO reads (FPT_STM);
* the kernel's entropy and an entropy call for user space (`random.rs` serves
  `getrandom` from the load today);
* the loader of the first processes and the initramfs they come from
  (L.init.2, AoU-24; §5);
* a write-only debug log, the panic path (serial only), the gs201 watchdog;
* the firmware tables needed to find memory, processors, interrupt
  controllers, timers, IOMMUs and PCI host bridges. The rest of ACPI or the
  device tree is handed to user space as a read-only VMO.

**What leaves ring 0**: the Linux personality, the VFS and page-cache policy,
every filesystem, the network stack, the device cores (display, render,
audio, input, chardev, block ring, net ring, logctl), the console's screen
and input, the panic screen's drawing, the board glue
(`platform/st/stm32mp1.rs`, `platform/google/gs201/usb.rs`), and the
in-kernel checks of these.

**The core's Linux-specific code** goes one of two ways:

| Code | Where it goes |
|---|---|
| `signal_frame.rs` and the arch signal frames (`setup_signal_frame`, `restore_signal_frame`) | `linuxd`, which writes frames into the program's memory itself; the kernel keeps only K1's check of the context `linuxd` hands back |
| `decode_syscall`, `decode_compat_syscall` | the kernel keeps only "native range or not" (§2.4); the Linux decode goes to `linuxd` |
| `vdso_spec`, `sigpage_code` | the vDSO's code and the ARMv7-A sigpage are `linuxd`'s images; the time page they read stays the kernel's |
| `set_thread_area`, `thread_area`, FS/GS bases, TPIDRURO | stay, as K1's sanitiser: the kernel sets the TLS registers from a context `linuxd` supplies, after checking it |

### 2.2 The shape: option C, with restricted mode

`docs/OPAQUE-KERNEL.md` §1 drew three shapes. B (servers behind an in-kernel
page cache) leaves the VFS, the page cache, the fd table, pipes, epoll and
procfs in ring 0, which keeps a large part of today's load in ring 0. **This
plan is option C**, with the one change that answers §1's objection to C
("the compiler's hot path becomes IPC round trips"):

* A Linux program's threads run in **restricted mode** (K1). A Linux system
  call or a fault leaves restricted mode and resumes the same kernel thread in
  `linuxd`'s code, with no switch of thread, no scheduler decision and no
  channel message. Zircon built this for starnix.
* **Each Linux process is a kernel process** (K11, Zircon's shared
  processes): its own restricted address space, its own handle table, its
  own job (§2.3). `linuxd`'s code and data are one *shared region* mapped
  into each of them. The kernel keeps every Linux process's restricted
  memory apart from every other's, as it does today.
* `linuxd` holds the VFS, the page cache's policy, the fd table, pipes,
  epoll, signals, credentials, procfs, sysfs, cgroupfs, devfs and the pty.
  A cached `read` is a restricted-mode exit, a function call in `linuxd` and a
  copy into the program's restricted memory. It never leaves the process.
* The page cache's **pages** are kernel VMOs with `linuxd` as their pager
  (K3). A file `mmap` maps the VMO, and a fault on a resident page is resolved
  by the kernel without `linuxd`. Only a miss goes to the pager.
* System-wide servers (§2.3) talk to `linuxd` over channels.

The hot path the 2026-09-16 decision protected (warm `open`, `stat`, `read`,
`mmap` on cached files) costs one restricted-mode round trip more than a
system call does today, and no IPC. §7 gates that.

### 2.3 Partitions, and who isolates what

**A Linux partition** is one `linuxd` shared region, the Linux processes that
run on it, and a job above them that carries its quota and time budget.
**cgroups stay kernel jobs**: `linuxd` creates a child job for each cgroup
and puts each Linux process in its cgroup's job, as C8 (2026-09-23) built
them "so a future microkernel keeps working" (`OPAQUE-KERNEL.md` §0). `JOB_FOR_CGROUP`,
`JOB_SET_LIMIT` and `JOB_GET_QUOTA` stay. So within a partition:

| Isolation between Linux processes | Today (the load in ring 0) | After |
|---|---|---|
| Memory (T.MEMORY, ASR-1, FDP_IFC's address-space separation) | the item, by address space | the item, by restricted address space (K11) |
| Memory against a fault in the Linux layer | none: a load bug is a kernel compromise | `linuxd`'s shared region holds every process's fd table, page cache and credentials, so a compromised `linuxd` reaches its own partition's processes, and nothing outside it |
| Quotas (F-35, F-37, F-40) per cgroup | the item, by job | the item, by job; server-held memory charged by K7 |
| The switch barrier between two Linux processes | the item (SPECULATION §3) | §11 Q5: either the item on every restricted exit and entry, or one partition is one speculation domain |
| Audit: cgroup kill, cgroup limit, OOM kill | the item | the item (jobs) |
| Audit: switch of `/` | the load in ring 0 | `linuxd`, outside the TSF (§6.1) |
| Permissions on files, credentials, `setuid` | the load in ring 0, never claimed by the ST | `linuxd`, outside the TSF |

That the kernel no longer sees credentials or files is stated in ST §1.3 and
§3.2, ASR-1 and AoU-3 (§6.1), not left to be inferred.

**System-wide services cannot live in a partition's personality.** The
network stack, the device cores, the console, btrfs and the block and net
rings serve every partition and the native processes. So the lift (§4) has
two outcomes:

* **Until M8 there is exactly one Linux partition.** The lift puts every
  system-wide service inside that one `linuxd`, except `btrfsd`,
  a certified item of its own (§11 Q4). The mixed-criticality claim until then is *native safety partitions
  beside one Linux partition*: it is what `CLAIM.md` §1 proposes, and it is
  true from M5. A safety partition uses devices only through native drivers
  devmgr assigns to it directly, never through `linuxd`'s device cores.
* **Several Linux partitions come after M8**, when `netd`, the device servers To the outside network they are one machine, one address, one DHCP client (customer, 2026-11-04): per-partition addresses are internal only.
  and the console server are their own processes. A claim with more than one
  Linux partition is dated after M8. (Since: further Linux partitions, each its own `linuxd`
  in its own job and domain, are built, partial (d1eae933a, 2026-11-05; `FURTHER` in
  `src/kernel/services/boot-authority/lib.rs`), and `netd`, the wire's switch, is a process of its own in
  test images alone (f687dcd3f, 2026-11-05; `src/user/system/native/netd`). No profile claims
  them.)

### 2.4 Programs that use both ABIs

`ARCHITECTURE.md` §2 lets one process make native calls beside Linux ones.
init does (`DEVMGR_START` under `ferrix.devmgr=init`, the audit handle,
`JOB_FOR_CGROUP`), and so does `nvrm` (`CHARDEV_*`). From restricted mode:

* **A native call goes straight to the kernel**, against the calling Linux
  process's own handle table (K11 gives it one). The kernel tells the two
  ABIs apart by number, as `syscall/mod.rs` does today: 0x1000 to 0x1FFF is
  native. `linuxd` is not on the path, so it never acts with a program's
  authority (no confused deputy). It holds a program's handle only through
  the two deliberate, rights-checked moves of K11: `PORT_FD`'s port (below)
  and the audit-read handle it passes to init at start (§5, §6.1).
* **`PORT_FD` (0x101B)** makes an fd, which is Linux state the kernel no
  longer holds. It exits to `linuxd` like a Linux call; the port moves from
  the program's private handle table to the shared one through K11's
  explicit, rights-checked move. It is listed in the native ABI as such.
* **The chardev calls (0x105A to 0x1064) are retired** (§3, *Retired
  calls*): no native call answers them under any mode. `nvrm`, which serves
  `/dev/nvidia*` through them today, talks to `linuxd`'s `/dev` service over
  a channel instead, and is re-planned for it (§10).
* Every other Linux call exits to `linuxd`.

### 2.5 One program, parts at different levels

The customer asked (2026-10-13): "would it be possible to run different
parts of programs with different security levels?" **Yes, as separate
partitions, and not inside one address space.**

* **The certifiable way: one application, several partitions.** An
  application is split into parts, each a native process in its own
  partition with its own level, its own K9 window or budget and its own K12
  reservation: an ASIL D control loop, an ASIL B supervisor, a QM user
  interface, and a Linux program (QM) beside them. The parts talk over
  channels (the round trip's target is under 400 ns, §7) and share memory
  through VMOs. The partition manager starts the group from its description,
  which names each part's level, image digest (K14) and every channel and
  shared VMO between parts. A Linux program reaches a native safety part the
  same way, through a native call on a channel (§2.4).
* **What the kernel enforces between levels (K17).** Each job carries a
  **criticality level** set by the partition manager at creation and never
  raised afterwards. The kernel refuses any handle transfer that would give a
  lower-level job (a) a handle to a higher-level job's processes, threads,
  jobs or address spaces, (b) a write right to a VMO a higher-level job maps
  other than one the description declares as a channel buffer from lower to
  higher, or (c) a right to change a higher-level job's budget or
  reservation. Further, under K17: (d) a lower level holds no resize,
  decommit or range-operation right on a VMO a higher level maps, and is
  never its pager (K3), so the mapping cannot change or fault under the
  reader; (e) a child job's level is at most its parent's; (f) a speculation
  domain never spans levels, under `partition_speculation=partition` too, with a
  check; (g) every refusal is audited. Freedom from interference between
  levels then rests on the kernel's spatial (ASR-1, K17), temporal (K9) and
  resource (K12, K16) isolation, which F1 models.
* **Communication between levels** (ISO 26262-6 Annex D's faults). The
  kernel covers three: masquerade (K6's attested sender), insertion (only a
  holder of a handle can send, K17) and blocking by flooding (bounded queues
  charged to the sender, K7). **The higher part covers the rest** with
  end-to-end checks, as an assumption of use: corruption, repetition, loss,
  delay and wrong order, by sequence numbers, freshness and timeouts.
* **Waiting and budgets.** No higher part blocks on a lower one without a
  timeout. K9's budget donation never spends a higher client's budget in
  lower-level code unless the description declares a bound for it.
* **The declared lower-to-higher buffer** holds only if: the description
  fixes its size; the writer cannot change the mapping (d); the reader
  **copies before it validates**, so there is no double fetch from memory the
  writer still maps; and validation covers freshness and sequence, not only
  ranges (ASR-7's rule alone is not enough). **A channel message, which the
  kernel copies, is preferred** wherever the size allows.
* **Timing channels between levels** that the kernel mediates are named in
  K9's and T1's designs and bounded or argued there: contention on kernel
  locks, TLB-shootdown IPIs, a lower level's device interrupts, and the shared
  L3. On the A78AE the DSU-AE gives **at most four private cache
  partitions** (groups of four ways), and partitioning restricts allocation
  (eviction), not lookups of shared lines (RC3, ledger 957). So K9, T1 and
  K17(f) map partitions onto them by level: the QM side (every Linux
  partition and every QM native partition) shares one cache partition, and
  each certified level gets one of its own, so a lower level can never evict
  a higher level's lines; partitions within one level share their level's.
  What this bounds is eviction; a higher level reading a line a lower level
  also maps (a shared VMO) can still see its timing, which is argued, not
  closed, and K17's declared buffers are kept as small as their messages.
* **Not inside one address space at high levels.** Compartments within one
  process (x86's protection keys, Arm's MTE or POE, language-level
  boundaries) cannot carry an ASIL D or SC 4 freedom-from-interference
  argument: protection keys are switched by an unprivileged instruction the
  low part can execute itself, MTE is probabilistic, and Rust's type safety
  is not accepted alone as isolation at those levels. They may serve as
  defence in depth inside one level. CHERI (Arm's Morello) is the one
  hardware route to certifiable in-process compartments, and is research
  today.

## 3. Kernel mechanisms the switch needs

Each is a landing with its own design review before code (CONVENTIONS,
*Changes to the certified item go through review*), its ids reserved in a
docs-only landing first, and its checks and negative controls. **Each lands
with a boot check that exercises it in the reference configuration** (for K1
and K11, a native test program running a context in restricted mode), so
none is deactivated code in the reference (`ITEM.md` §5) and each is useful
before any code leaves ring 0.

| # | Mechanism | Today | What is new, and what it must hold |
|---|---|---|---|
| K1 | **Restricted mode**, on x86-64 and AArch64 (ARMv7-A is native-only, §11 Q7): enter a saved user context; return on system call, fault or kick, with the context saved; a kick from another thread, for signals | nothing (since: built on x86-64 and AArch64, cb2672199, 2026-11-04: `arch/x86_64/restricted.rs`, `arch/aarch64/restricted.rs`, the calls 0x1090-0x1096 and 0x109D in `native-abi`'s `nr.rs`, the test program `src/user/system/native/restricted-check`; ARMv7-A has none, as planned) | Every context `linuxd` hands in is checked as sigreturn's is (the I2a/I2b rules, ledger 7, 15, 23): `cs`/`ss` pinned, IOPL, VM, VIF and VIP refused, selectors through `gdt::loadable`, descriptors DPL 3, S=1, L=0; forged contexts as checks with negative controls. It covers the FS and GS bases, the i386 TLS descriptors and ARMv7-A's TPIDRURO (user read-only, so the kernel sets it). It saves the program's whole vector state across an exit: §9.8 3a's contract and AoU-25/27 bind `linuxd`'s own native calls, never a Linux program that made none. **Nothing of the shared region is reachable from restricted mode**, neither readable, writable nor executable: it holds every process's fd table, page cache and credentials, and a readable region would undo §2.3's first row. The restricted context runs on a root that maps none of it; the vDSO, the ARMv7-A sigpage and the time page are VMOs of their own, mapped read and execute (or read only) into the restricted space. The boot's mapping sweep proves it, with a negative control that maps one shared page into a restricted root. **Lazy vector state** (§7) holds only under four rules: (a) the program never sees `linuxd`'s register values: on re-entry, if `linuxd` touched vector state, the program's is restored at once, or the registers are cleared and the program's first use traps and restores; (b) the 3a contract (AoU-25/27) never applies while the program's state is still in the registers: a per-thread "unsaved" mark forces the save before any switch away (a blocking native call by `linuxd`, preemption, migration), with a check and a negative control that another thread never reads the program's values; (c) `SPECULATION.md` gains an entry for LazyFP (CVE-2018-3665), argued, not assumed; (d) "`linuxd`'s call path uses no vector registers" is a compiler-setting rule with a check. **The fastpath** (§7) is valid only when the context the kernel holds is unchanged apart from the result registers; any write by `linuxd` to the context (signals, sigreturn, `exec`, `ptrace`) takes the checked path, and a check with a negative control shows a forged context offered through the fastpath refused |
| K2 | **Address space by handle**: map, unmap, protect in another process's restricted space | `VMO_MAP` into the caller only (since: built, the space calls 0x1079-0x1080, `PROCESS_SPACE` 0x1035 and `VMO_EXECUTABLE` 0x1027 in `nr.rs`, served in `syscall/native.rs`, `object/space.rs`; slice B, `space_allocate`, `space_write` and `space_clone`, 6d7ac4102, 2026-11-04) | ASR-2 (W^X) holds on every space mapped by handle; an executable mapping only through a handle with the EXECUTE right (PO, 2026-09-13). **`fork`, `exec` and `ptrace` need three more operations**: a copy-on-write clone of a restricted space (or copy-on-write child VMOs); reads and writes of another process's space by handle, each with its own right (`ptrace`, `process_vm_readv`, core dumps); and a fresh restricted space for `exec`. A check, with a control, that a copy-on-write child never sees a write its parent makes after the clone (the F-41 lesson, ledger 29 and 31) |
| K3 | **Pager-backed VMOs** | none (`fs/pages.rs` fills from the block ring in ring 0; since: the pager calls 0x1074-0x1078 and `object/pager.rs` are built, and the page cache's exact dirty set runs on K3 while still in ring 0, f487fa8ff, 2026-11-04) | The pager protocol over a port; dirty tracking and write-back requests. The faulting job pays for the page, by K7's token. A fault waiting on a dead or slow pager returns `SIGBUS`/`EIO` to the faulting process after a bounded wait, never the safe state. **One fault-forwarding mechanism**: K3 and `NVIDIA.md` §11.4's fault windows (OK IF 2026-10-02, L.user.111-124 reserved) are reconciled into one design, not built twice. An AoU: a native safety partition maps no pager-backed VMO it did not choose |
| K4 | **Exception channels**: faults of native processes delivered to a supervisor | panic or kill | needed for supervised servers and for `linuxd`'s own faults. **Built** (`docs/microkernel/K4.md`, design OK IF ledger 2871): `SUPERVISE` on process and job handles from their creators only; reports nearest first before the personality's signal; resume with registers checked as sigreturn's, kill or hand on; one 10 s bound per fault, then the unsupervised path; no set-id raise and no cgroup move under a supervisor |
| K5 | **Wait on a user address** | **built** (`docs/microkernel/K5.md`): the core's `user::address_wait`, native calls 0x106B-0x106E (corrected 2026-12-09: `nr.rs` has `ADDRESS_WAIT` 0x106B, `ADDRESS_WAKE` 0x106C, `ADDRESS_REQUEUE` 0x106D, `ADDRESS_WAIT_ANY` 0x106E; 0x1069 and 0x106A are `CPU_SERVICE` and `MEMORY_SCRUB`), stage 9's `addrwait` line; the Linux `futex(2)` decodes over it in the load until M5 | a generic primitive; `linuxd` maps Linux's operations onto it |
| K6 | **Kernel-attested sender identity** on a channel message | built (`docs/microkernel/K6.md`): every write stamped with the writer's never-reused process id and its job; read by `channel_read_attested` (0x1014), matched by `object_id` (0x100A); none on 0x1013 until K7 | `OPAQUE-KERNEL.md` §2 point 4: the job and process written by the kernel, never taken from the body |
| K7 | **Charging that follows the client** | F-35/F-37 charge the caller's job (since: `CHARGE_TICKET` 0x1070 in `nr.rs`, `object/ticket.rs`, built) | `OPAQUE-KERNEL.md` §2 point 5 and ledger 35-36: a token tied to one outstanding request, valid until the reply, so a server never names a job to charge |
| K8 | **Device authority for devmgr**, by handle | the kernel enumerates PCI and claims for devmgr (since: `DEVICE_BIND_DOMAIN` 0x10C0 in `nr.rs`, served in `syscall/native.rs`; f5074c966, 2026-11-04) | devmgr gets the right to bind a function to an IOMMU domain, never an IOMMU unit: **IOMMU registers and tables are never mapped to ring 3.** Configuration writes stay kernel-mediated (`DEVICE_CONFIG_WRITE`'s rule); BAR placement, MSI/MSI-X, ATS/PRI/ACS and bus mastering stay kernel-owned, bus mastering only with a domain attached (AoU-12, AoU-21/22/23, `device.rs`'s `verify_config`, `keep_ats_off`). PCI enumeration stays in the kernel, so `ITEM.md`'s "device enumeration is inside" holds; what changes is that devmgr, not the kernel's own matching, decides which driver gets a function |
| K9 | **Time budgets per job** | `cpu.max` throttling (a cap only); `ferrix-sched` answers `ModeUnavailable` for SoftRt and HardRt (since: still so, `src/lib/kernel/sched/src/domain.rs:57`; the static time-partition schedule is built beside it as `schedule=windows`, `sched/windows.rs` and the `ferrix-sched-windows` crate, `built` on AArch64 only, and `schedule=edf` is `built` on both, `build-flags.toml`; interrupt time charged to its holder not checked) | **Stage 14's HardRt** (`ARCHITECTURE.md` §5: partitioned EDF with CBS admission; `CLAIM.md` M3), not a second model. Plus the two halves stage 14 lacks: a server's time on a client's request is charged to the client's budget (K7's temporal twin, as seL4 MCS donates a scheduling context), and interrupt time is charged to the line's holder or bounded per partition (`MEMORY-AND-TIMING.md` §2.2: today the victim pays). Under maximum certification (§6.5) a **static time-partition schedule** is added beside EDF (fixed windows per partition in a major frame, the ARINC 653 shape avionics integrators expect), and AoU-4/F-24's "no WCET claimed" is replaced by §6.5's timing work |
| K10 | **Timer objects** | the Linux personality's timers in the load | a deadline object signalled to a port, with slack. **Built** (`docs/microkernel/K10.md`, OK IF ledger 2538): `timer_create`/`timer_set`/`timer_cancel` (0x1071-0x1073), one-shot on the monotonic or boot counter, filed on the scheduler's sleeper sets beside sleeping tasks and fired by the timer interrupt; stage 9's `timers` line. Left to `linuxd` at M5: periodic timers, `CLOCK_REALTIME`, overruns, and retiring the `timerfds` and `itimers` threads |
| K11 | **Shared processes**: a process created with another's shared region mapped, and its own restricted space | none (since: built, cb2672199, 2026-11-04: `REGION_CREATE` 0x1097, `PROCESS_CREATE_SHARED` 0x1098, `HANDLE_TO_SHARED` and `HANDLE_TO_PRIVATE` 0x109B-0x109C, `syscall/native/region.rs`, `object/region.rs`) | **Two handle tables per process.** The *shared* table is the partition's (`linuxd`'s server channels, the cgroup jobs, the pager ports) and serves calls made in normal mode, from `linuxd`'s code; the *private* table is the Linux program's and serves calls made from restricted mode. The kernel picks the table from the mode the call came from, never from an argument. A handle moves between the two only through an explicit call that checks its rights (the way `PORT_FD`'s port reaches `linuxd`, §2.4). A check with a negative control shows that neither side can name the other's handles. The creating `linuxd` gets no handle into the new process's restricted space beyond K2's rights on it |
| K12 | **Kernel-memory reservation**: a job's reserved frames and kernel heap, guaranteed, beside its limit | limits only (F-35, F-37); the frame watermark of the endfield-oom review (ledger 797) is the first step. Design `docs/microkernel/K12.md` (OK IF, ledger 2550); K12a, the frames and page tables, on branch `mk/k12`; K12b, the kernel heap, next (since: K12a is on `develop`, 1b8cca8a4, 2026-11-04, `object/reserve_check.rs`; the heap half has a task's heap scope drawing from a reservation, 3a0155b55, 2026-11-08, and `check_the_heap` for L.mm.81 in the same file; whether K12b is complete not checked) | a QM partition cannot take the kernel memory a certified partition was promised |
| K16 | **No shared kernel heap after boot** (customer, 2026-11-04: `max` keeps per-job heaps, the stated, justified deviation; no allocator at all after boot is `max_plus`'s, with PR #38): every kernel object made from memory its job has given the kernel (K12's reservation), never from a shared heap | F-23 made every allocation fallible; F-37 charges them; the heap stays shared (since: the seal, after boot the shared heap serves nobody, is built under `kernel_memory=retyped`, c430f1f39, 2026-11-05, `mm/seal.rs`; that value is `built` on AArch64 alone, `build-flags.toml`) | `CLAIM.md` §2: dynamic memory "justified rather than forbidden" does not survive SIL 3 and above, and ISO 26262-6 highly recommends no dynamic objects from ASIL B (§6.5's table). seL4's untyped memory is the reference. The kernel's own boot-time structures are sized at boot and never grow. This retires AoU-5's dynamic-memory justification. **Evidence**: from M6 no global allocator is linked into the kernel (or the one linked refuses every request after boot), held by a check with a negative control (a planted allocation after boot fails it). The retype and revocation rules, and how F-35, F-37 and K12 map onto them, are for K16's own design review; M6's points are re-sized after it |
| K17 | **Criticality levels on jobs** (§2.5) | jobs and quotas, no level | (since: built, cb2672199, 2026-11-04: `JOB_DECLARE_BUFFER` 0x10E0, `object/level.rs`) a level per job, set once by the partition manager and never raised; §2.5's refusals (a) to (f) on handle transfer, VMO rights, pagers, child jobs and speculation domains, each audited, each with a check and a negative control (a lower-level job offered a write mapping of a higher-level job's private VMO, then refused) |
| K13 | **The rebind contract**: a server's restart without its clients' loss | T0's park and take-up, per kind, in ring 0 (since: `PAGER_KEEP` 0x10A2 and `PAGER_TAKE_UP` 0x10A3 in `nr.rs`, built, b5c6f7334, 2026-11-04) | `OPAQUE-KERNEL.md` §2 point 6, generalised to user space: a pager VMO handed to the next instance of its server, parked state charged to its clients' jobs (ledger 36). `linuxd` itself is not rebound: **a `linuxd` that dies takes its partition's programs with it** |
| K14 | **Image integrity for certified user-space items, by kernel-held measurement** | `A.FIRMWARE` covers the kernel image (since: `VMO_DIGEST` 0x10C1 and `PROCESS_IMAGES` 0x10C2 in `nr.rs`, the seal in `VMO_EXECUTABLE`, the certified list and its grant, f5074c966 and 279e4c591, 2026-11-04) | Whoever starts a certified user-space item (`btrfsd`, a safety partition), with which capabilities, and how its image is shown to be the certified one (ST §9.2; the AoU-26 precedent). Since K15 the creator maps the segments itself, so the kernel measures: **an image VMO is sealed** (immutable from then on) and the kernel computes its digest at sealing; **a process's executable mappings come only from sealed, measured VMOs**, through K2's EXECUTE right; **the process carries the digests of its images**, and a grant that needs a certified driver is checked against the certified list (`A.FIRMWARE` extended over that list and the initramfs). A check with a negative control: an unsealed or unlisted executable mapping, then the grant refused |
| K15 | **The native ELF loader leaves the kernel** | `PROCESS_CREATE`/`PROCESS_START` run the load ring's loader (`syscall/exec.rs`, `syscall/launch.rs`) in ring 0, an untrusted-input parser (since: `PROCESS_MAKE` 0x10A0 and `PROCESS_RUN` 0x10A1 are built, b5c6f7334, 2026-11-04, with the loader library `src/lib/proto/process-builder`; `ProcessCreate` and `ProcessStart` are `#[cfg(not(ferrix_personality = "user"))]` in `syscall/native.rs`) | `PROCESS_RUN` (0x10A1, `docs/microkernel/K15.md`) takes an entry point, a stack and a bootstrap channel, on a process `PROCESS_MAKE` (0x10A0) made empty; the creator maps the image's segments itself through K2, with a user-space loader library (Zircon's process builder is the reference). The native ABI changes, and every native starter (devmgr, `linuxd`, the test programs) moves to the library. `PROCESS_CREATE` and `PROCESS_START` are compiled out of `personality=user`. The kernel keeps one loader only: for the first images of §5, read from the initramfs, which K14 vouches for, held to the item's rules with its own requirements |

### Retired calls

Each retired call's requirements are withdrawn, never reused.

| Number | Call | After the switch |
|---|---|---|
| 0x1048 | `BLOCK_RING_CREATE` | retired: the filesystem server and the block driver share a ring over channels, VMOs and ports, a protocol in user space |
| 0x1049 | `DEVICE_INFO` | stays |
| 0x104A | `DEVICE_QUIESCE` | stays |
| 0x104B | `NET_RING_CREATE` | retired, as 0x1048 |
| 0x104C | `DISPLAY_CONTROL_CREATE` | retired: a channel between the display server and its driver |
| 0x104D | `INPUT_CONTROL_CREATE` | retired, as 0x104C |
| 0x104E | `RENDER_CONTROL_CREATE` | retired, as 0x104C |
| 0x104F | `DEVICE_CLOCK` | stays |
| 0x1050 | `SOUND_CONTROL_CREATE` | retired, as 0x104C |
| 0x1051 | `LOG_CONTROL_CREATE` | retired: drivers log to the log server over a channel, and to the kernel's debug log before it exists |
| 0x1052 | `DEVMGR_START` | retired with `ferrix.devmgr=init`: the kernel starts devmgr (§5), so device authority never passes through init or `linuxd` |
| 0x1053 | `AUDIT_READ` | stays |
| 0x1054 | `DEVICE_APERTURE` | stays |
| 0x1055 | `DEVICE_CONFIG_READ` | stays |
| 0x1056 | `DEVICE_CONFIG_WRITE` | stays, kernel-mediated (K8) |
| 0x1057 | `DEVICE_SET_LIMIT` | stays |
| 0x1058 | `DEVICE_GET_LIMIT` | stays |
| 0x1059 | `DEVICE_ISOLATION` | stays |
| 0x105A | `CHARDEV_CONTROL_CREATE` | retired: `linuxd` serves `/dev` files and talks to the driver over a channel |
| 0x105B to 0x105E | `CHARDEV_REPLY`, `CHARDEV_COPY_IN`, `CHARDEV_COPY_OUT`, `CHARDEV_FILE` | retired: the copies are `linuxd`'s, into restricted memory it can address |
| 0x1060 to 0x1064 | `CHARDEV_DMABUF_INSTALL`, `_RESOLVE`, `CHARDEV_SYNC_INSTALL`, `_SIGNAL`, `_RESOLVE` | retired: dma-bufs and sync files are `linuxd` objects over VMO and event handles |

(Since, 2026-12-09: none is retired yet. Every number above is still in `native-abi`'s `nr.rs`, and `BlockRingCreate` and `ChardevControlCreate` are still served by the load's crate (`extensions/personality/linux/interfaces/block_ring/mod.rs:520`, `.../chardev/mod.rs:284`). M5 removes them with the flip.)

A device server is built from channels, VMOs, interrupts, I/O mappings and
pins, which the kernel already has.

## 4. The move: lift the load out, then split it

`OPAQUE-KERNEL.md` §4 took subsystems out one at a time, each behind an
in-kernel forwarding layer (a served inode, a forwarding socket). Under
option C that layer would be written, gated, certified and deleted when the
VFS itself leaves. This plan does not build it:

1. **Lift.** Build the `load` ring as one user program, `linuxd`, against a
   shim that replaces each core and item interface the load calls with a
   native call or a library. **The shim's size**, measured with the item
   gate's own resolver by `tools/common/gen/microkernel-surface.py surface`
   on 5450ee1fe: 102 load product files reach the core and item through
   1,859 references, to 401 distinct items in 56 modules. By sites, `syscall`
   leads (363: the item's `syscall/mod.rs`, `native` and `program`, and the
   core's `uaccess`), then `object` (307), `sched` (210), `sync` (192),
   `user` (112), `timer` (101), `arch` (99), `trap` (85) and `console` (68).
   K1 to K15 are what the shim needs from the kernel. The `Personality`
   trait (W-5) is a seam only for the item-to-load direction; the
   load-to-core direction is these 401 items. That the rest is "mostly
   mechanical" is a *guess*, and M5's points carry that uncertainty.
2. **Run both.** The in-kernel load and `linuxd` build from one source
   behind `--personality kernel|user`, until `user` passes every gate the
   load passes today (§8, M5). The switch is a `--cfg` that xtask sets, never
   a Cargo feature (`kernel_cargo_features` stays 0). It is recorded in
   `certification-item.json`'s `reference_configuration` as `personality`,
   `personality_settings` and `personality_why` (the devmgr precedent) and in
   `ITEM.md` §5. While both exist, `xtask check` builds both on three
   architectures, and the item's code (`main.rs` included) under the two is
   shown identical or its differences listed.
3. **Flip and delete.** `user` becomes the default and the reference, and the
   in-kernel load is deleted in the same stage. At the flip, coverage, rows
   and boot-line comparisons are **measured afresh** on the new reference,
   not carried, and F-10's residual is re-enumerated.
4. **Split.** Inside user space, `linuxd` is cut along the lines B drew:
   `netd`, the device servers, the console server (M8). These change no kernel
   code, except where a split needs a new mechanism.

Where the load's source lives is a separate matter from where it runs:
[`microkernel/CRATE-SPLIT.md`](microkernel/CRATE-SPLIT.md) (design, OK IF
ledger 7346) moves each optional part out of `src/kernel/` into a crate of
its own under `src/kernel/extensions/`, each built into ring 0 for `desktop` and
`present` and into `linuxd` for `fast` and `max` from the same source, so that
`src/kernel/` holds what ring 0 keeps under `fast` and `max`.
(Since, 2026-12-09: `src/kernel/extensions/` holds `board` (`gs201-usb`, `stm32mp1`), `device` (`logctl`, `net-ring`), `fixture`, `personality/linux` and `settings`, and `linuxd` links their `lift` crates (`src/user/system/native/linuxd/Cargo.toml`), so one source builds both ways; `linuxd` was first built as a program in fa0ead524, 2026-11-04. Step 3, flip and delete, is not done: `present` and `desktop` still build `personality=kernel`. Whether `src/kernel/` holds only what ring 0 keeps is not checked.)

## 5. Boot and authority

init is a Linux program (std on musl, `INIT.md`), so it cannot be the first
process of a kernel without a Linux personality. **The kernel starts three
processes from the initramfs**: the **partition manager** (below), devmgr, with the device authority it holds
today (K8's handles, never through init or `linuxd`: the L12 rulings, ledger
33-34; `OPAQUE-KERNEL.md` §3), and `linuxd`, whose first program is init.
That is the reference configuration's shape today (the kernel starts devmgr;
`ferrix.devmgr=init` is outside it, `ITEM.md` §5, AoU-8, AoU-13), so the
reference does not move to a devmgr the kernel does not start. `btrfsd` and
any certified user-space item are started under K14.
(Since: under `personality=user` the kernel starts the partition manager, devmgr and `linuxd` from the initramfs, each with its own row of handles, 8c2236b92, 2026-11-04: `src/kernel/core/boot_authority.rs`, `src/user/system/native/partmgr`. `btrfsd` is a process, `fs=server`, 2bbd94ddf, 2026-11-04: `src/user/system/native/btrfsd`.)

**The partition manager** (§6.3; the consultant's recommendation, ledger
886, accepted by the customer 2026-10-13) is a small certified native
program. It reads a static description of the safety partitions (their
images by K14 digest, K9 windows and budgets, K12 reservations, handles and
statically assigned devices), starts them, holds their authority and
supervises them through K4's exception channels. So a safety partition's
authority never passes through init, `linuxd` or devmgr. The description is
security-policy data: for Common Criteria the manager is in the TOE and the
description is set by an administrator (A.ADMIN). The tool that generates
the description is classed by how its output is used: **T3 / TQL-1** if its
output is not independently verified, or a qualified independent checker of
the description at **T2 / TQL-5** with the generator then uncertified; the
plan proposes the second. Devices go to safety partitions
statically, from the description; devmgr serves only the Linux side.

**What the kernel hands each at start:**

| To | Handles |
|---|---|
| the partition manager | the safety partitions' devices (K8 handles, statically, as the description names them), their images' sealed VMOs, the K9 windows and K12 reservations to hand out, the debug log's write handle |
| devmgr | the device authority it holds today, less the safety partitions' devices, as K8's handles (the right to bind a function to a domain, apertures, interrupts, I/O mappings, configuration reads and the mediated writes, quiesce, limits, isolation); the debug log's write handle |
| `linuxd` | **init's three inputs as read-only VMOs**, read by the kernel from `.ferrix/init/program`, `.ferrix/init/script` and `.ferrix/init/commands` (`init.rs`), so L.init.2, choosing pid 1's inputs, stays the kernel's; the initramfs as a read-only VMO for the rest of the root; the Linux partition's job; the audit-read handle pid 1 holds today, which `linuxd` moves into init's private table (K11) and holds no use of itself; a channel to devmgr; the time page's VMO; the debug log's write handle |

AoU-24 is about the initramfs unpacker in `ferrix-vfs`, which leaves ring 0
with `linuxd`; it becomes an assumption on `linuxd`, outside the TSF, and
the kernel no longer discharges it.

What does move: the root mount becomes `linuxd`'s, and the kernel's re-root
of pid 1 (`INIT.md` §7.3) goes. Stages 10 to 12's in-kernel disk checks,
which mount and read through ring 0 at boot, become user-space checks. That
loses a property of the reference boot today, a kernel that proves its own
disk path, and §11 Q9 puts it to the customer.

## 6. Certification on the new boundary

### 6.1 The kernel as the item

* `ITEM.md` is rewritten around a kernel with no `load` ring: the
  composition-root edges and the higher-ring `mod` declarations go to zero,
  and `check-item-boundary.py` fails on any load-ring file in the kernel,
  with a planted file as its negative control.
* **The TOE is the kernel plus the partition manager and its loader
  library** (§5, §6.3). **The safety element is the kernel**, with those two
  as certified items of the minimum set the claim names. The Linux personality is already
  a threat agent outside the TSF (ST §3.2). What leaves the TSF with the load
  is stated in ST §1.3 and §3.2: the audit of the switch of `/`; any
  file-level event. The audit records change as follows: FAU_GEN.1 b) loses
  the `ferrix.devmgr` record with the option (§3, 0x1052); in c), the
  cgroup-kill and cgroup-file-limit records become job records whose subject
  is the Linux process the job holds; the OOM-kill record stays the kernel's.
  **Who may read the audit log (FAU_SAR.2):** the audit-read handle reaches
  init through `linuxd`'s shared table (§5), so the authorised reader is the
  Linux partition, `linuxd` and init together, not pid 1 alone. That is
  stated in the ST. It is no wider in practice than today, where the load in
  ring 0 runs pid 1's calls and a compromised `linuxd` runs init's. FDP_ACC is unchanged: it claims capabilities only, and
  file permissions were never in it.
* AoU-3 changes from "the Linux layer is excluded" to "no user-space
  component is part of the safety element unless it is certified as one
  (§6.3)". ASR-1 is restated per §2.3's table. The integrator places safety
  functions in native partitions with K9 budgets and K12 reservations.
* `MEMORY-AND-TIMING.md` gains the temporal half: every system call bounded
  by argument and measured, the kernel's longest non-preemptible section
  stated and measured per architecture, K9's guarantee argued. AoU-4 and F-24
  stay: no WCET is claimed.
* The "no kernel heap" design, out of scope in earlier revisions, is in
  scope since the customer chose maximum certification: K16 and §6.5.

### 6.2 What the kernel's code must meet

The item's existing rules, which today apply to half of ring 0:

* every kernel function traced to a low-level requirement, one check each,
  ids reserved before writing, retired ids never reused;
* 100% of statements covered or individually justified on every architecture
  (F-10's rule), decision coverage as recorded today;
* every allocation fallible (F-23's rule, held by an `xtask check` step);
* every `unsafe` site traced (F-26's rule);
* no panic reachable from a system call except the documented fatal ones;
* static stack depth bounded and checked in the build, per architecture;
* a qualified toolchain for every target the kernel builds for (F-17).

**B5, the evidence the load carries for the item** (`docs/microkernel/B5.md`).
135 of the 745 ids that kernel files verify (2026-11-03; 91 of 531 on 5450ee1fe,
when this was written) are verified *only* by checks in load-ring files
(`tools/common/gen/microkernel-surface.py orphans --list`):
H.DEV.2/4, H.MEM.8/16, H.QUOTA.6/7/10-12, H.SCHED.9, H.TRAP.9/11/12/16, and
L.aarch64, L.armv7a, L.device, L.object, L.quiesce, L.sched, L.syscall,
L.trap, L.user and L.x86_64 ids. The most, on 2026-11-03, are in `syscall/check.rs` (38, which also holds
ASR-7's refusal assertions), the cgroupfs checks (33 together), `fs/mmap_check.rs`
(9), `syscall/seccomp_check.rs` (8), `interfaces/block_ring/check.rs` (6) and
`syscall/vdso_check.rs` (6); `docs/microkernel/B5.md` lists each. In M2 and M3, before M5, each is
re-homed to a check in a core or item file with its negative control fired
again (`gate.sh control --expect`, FIRED). A new `xtask check` step fails when
a core or item id is verified only from a load-ring or user-space check.
It is an evidence gate, so it has a negative control: a planted orphan id
(a `Verifies:` tag for a kernel id moved into a load-ring check) makes it
fail. Its scope is stated where it runs: it counts `Verifies:` tags in
kernel source files only, not host tests or gate-level checks, so an id
whose only check is a host test or an xtask row is outside it and argued
apart. It gets a `TOOLS.md` entry when it joins `xtask check` (F-19).
(Since: the step is `tools/common/check/check-evidence-homes.py`, run with its `--self-test` by `xtask check` (`check.rs:488-489`), landed as afb330155, 2026-11-03. `tools/common/data/evidence-orphans.json` lists 49 ids still verified only from load-ring checks, against the 135 above, and a second ratchet, `raised_only`, 458 ids resting only on checks the load's crate builds.)

**Moves.** Core and item code that leaves or moves in M6 (the console's
screen and input, the panic screen, the board glue) goes through
`carry-coverage.py` then `gen-coverage-justification.py --check`, dropped
anchors listed, with byte-identical bodies and identical boot lines on four
boots for what stays.

### 6.3 Certified user-space components

A user-space component can be certified on its own: a separate item with its
own manifest entry, requirements and coverage, resting on the kernel's
isolation as an assumption. Each adds a document set of its own.

**btrfs.** The 2026-10-02 rule is that btrfs is certified "for as long as it
runs inside the kernel" (`ITEM.md` §2). It does not make a `btrfsd`
certified: that is a new decision (§11 Q4). **This plan proposes** a
certified `btrfsd` split out at the lift, so that btrfs never spends a
release uncertified. If the customer agrees:

* the two crates move byte-identical, so their host tests and L.btrfs
  evidence carry;
* ASR-9, T.MEDIA, O.MEDIA, FPT_TDC's volume refinement, FM-11 and
  AoU-15/16 move to `btrfsd`'s item;
* its runtime and the `Device`/`WriteDevice` glue (load today) are in that
  item or argued;
* BACKLOG row 398 (b), the derived commit reserve, gates it as it gates
  btrfs today;
* it is started under K14.

**The certified set** (the consultant's recommendation, ledger 886; the
customer: "Accept as recommended", 2026-10-13):

| Component | Status | Why |
|---|---|---|
| The partition manager (§5) | **required** | without it a safety partition is started by a Linux program, against the L12 rule; a few thousand lines with the loader (*guess*) |
| K15's loader library, as the partition manager links it | **required** | K14 measures the code, but the layout, relocations and initial data are the loader's |
| The native runtime library (`rt`, 1,166 lines today; since: 1,823 lines in `src/user/system/native/rt/**/*.rs` on 2026-12-09, a different count of the same directory, not like for like), with no heap | **certified** (strongly recommended) | every safety application links it; Ferrocene covers `core`, not `rt` |
| `btrfsd` | certified (decided) | §6.3 above |
| One block driver per safety storage medium | certified, as used | virtio-blk about 1.6k lines, stm32-sdmmc about 2k, NVMe about 3.6k; an NVMe controller's firmware stays an AoU |
| ARMv7-A's DMA-capable drivers | certified, only those a safety configuration uses | X1's rule; none if the safety partitions use no DMA device |
| devmgr | **not certified** | safety devices are assigned statically by the partition manager; devmgr serves the Linux side, confined by the IOMMU and X1's rule. If devices are ever to reach safety partitions at run time, devmgr joins the set |
| The log and audit server, the console server, init, `linuxd`, authd, sessiond | not certified | audit stays the kernel's; an AoU says no safety partition calls any of them |

Each certified component carries the kernel's targets: its requirements,
MC/DC coverage, an FMEA and a safety-manual section.

### 6.4 What it gains, and what it does not

Gains, against `CLAIM.md` §3.1:

* **(a) memory**: held by the hardware, by the privilege boundary and the
  restricted address spaces, instead of by Rust and an audit of the load;
* **(b) resources**: FX-0008 and AoU-5's second case go; a Linux partition
  exhausts its own job (K12);
* **(c) time**: FX-0503's spin locks in load code go; ring-0 time is the
  kernel's, and K9 charges servers' time to their clients;
* **(d) failure**: a Linux-layer panic is a process fault, not a kernel stop.

Not gained:

* **DMA on ARMv7-A, and behind a refused IOMMU unit**, is untranslated (V-03,
  degraded trusted mode). A server that drives a DMA device there stays
  trusted, so "a boundary the hardware enforces" is qualified on those
  configurations. ARMv7-A is native-only (§11 Q7): no Linux programs, and a
  DMA-capable function there goes only to a certified driver (§6.5).
* **The kernel does not shrink much.** K1 to K15 add code; M6 removes the
  console's screen and input, the panic screen and the board glue. *Guess*:
  the kernel's product code ends near today's core plus item, 75,000 to
  90,000 lines across three architectures, against 79,540 today. The gain is
  that it is *all* of ring 0, not that it is small.
* **A second item's document set** for each certified user-space component.
* **The claims that leave the TSF** (§6.1) and the isolation between Linux
  processes that moves to `linuxd` or to a speculation-domain decision
  (§2.3, §11 Q5).
* **The steps outside the repository** still block every target: the
  accredited pre-assessment (`CLAIM.md` M2), a quality management system
  (F-28), independent reviewers (F-27), a position on AI-authored code (F-29)
  and a qualified toolchain (F-17). The consultant's reviews remain internal
  and are not independent verification.

### 6.5 Maximum certification

The customer's words (2026-10-13): "cert level asil d etc so max
certification", and, asked for IEC 61508, "SIL 4". **The plan reads this as**
the whole new kernel argued at the top level of each standard, from M7
(§11 Q8). Until the flip, today's item keeps the four present targets of
2026-10-01 (EAL5+, DAL C, IEC 62304 Class C, EN 50716 SIL 2); `README.md`,
`CLAIM.md` and the manifest's ring targets change in M7.

| Standard | Present (2026-10-01) | From M7, the new kernel |
|---|---|---|
| ISO 26262 | (`core`: ASIL D aspirational) | **ASIL D**, as a SEooC |
| IEC 61508 | (`item`: SIL 2; `core`: SIL 3/4 aspirational) | **SIL 4** (the customer) |
| EN 50716 | SIL 2 | **SIL 4**, aligned with IEC 61508 |
| DO-178C | DAL C | **developed to DAL A objectives**: DO-178C issues no certificate on its own, so the kernel is offered for approval inside an aircraft system (AC 20-148's reusable software component, DO-297's IMA platform) |
| IEC 62304 | Class C | Class C (already the top class) |
| Common Criteria | EAL5+ | **EAL6+**, with EAL7's formal design as a further step |

`CLAIM.md` §2 called SIL 3 and ASIL C/D "not a near target"; that text
changes in M7.

**The first standard is IEC 61508 at SIL 4**, with ISO 26262 ASIL D pursued
alongside (the customer, 2026-10-13: "SIL 4 first"). The first assessment's
reference platform is the AArch64 safety processor class below, because
x86-64 carries no timing claim. **The claim**, for `CLAIM.md` §1, for the
new kernel from M7 (the consultant's draft, ledger 886, fitted to SIL 4
first; until the flip `CLAIM.md`'s present sentence stands):

> Ferrix is a Rust microkernel being developed as a compliant item to IEC
> 61508-3 with systematic capability SC 4, with a safety manual for compliant
> items (IEC 61508-3 Annex D), and as a Safety Element out of Context to ISO
> 26262 ASIL D. Everything that runs in the processor's privileged mode is
> the element. It keeps native safety partitions apart from one another and
> from a partition running unmodified Linux software (QM, carrying no safety
> claim) in memory, devices, failure and processor time on Arm Cortex-A78AE
> processors in Lock-mode. x86-64 and ARMv7-A are outside the first
> assessment. It has not been assessed.

61508 gives SILs to safety functions; a software element is claimed with a
systematic capability, hence SC 4. "Out of context" is ISO 26262's term
(SEooC), used here only for that standard. **x86-64 and ARMv7-A are outside
the first assessment** because no qualified compiler offers their targets
(below; Z1, ledger 902). When x86-64 enters, once the vendor offers
`x86_64-unknown-none` (F-17, §11 Q17), the claim adds "and in memory,
devices and failure on x86-64 with an IOMMU, without a timing claim". When
ARMv7-A enters, it names it as native partitions only, isolation without
timing, user-memory protection by software alone.

Its rules: never "certified", "is compliant", "compliant with", "a SIL 4
kernel" or "safe Linux" before an assessment says so ("being developed as a
compliant item" is allowed); "not assessed" in the same sentence as any
standard named; the Linux software never in a sentence that says "assured"
or "safety"; the hardware assumptions (an IOMMU on x86-64 and AArch64, the
processor class for timing) named wherever the claim is given in full.

**The toolchain falls short of SIL 4 today** (research, 2026-10-13, sources at
the end of this document; F-17): Ferrocene 26.05 (Rust 1.95)
is qualified for ISO 26262 ASIL D, IEC 61508 SIL 3 (it "supports" SIL 4) and
IEC 62304 Class C, and offers no DO-178C (DO-330) qualification; it "supports customer certification efforts toward" DO-178C DAL C, below the DAL A objectives the plan needs. Ferrocene's certified `core` subset is at IEC 61508 SIL 2 / ISO 26262 ASIL B only, and the signed qualification material comes with the Enterprise plan, not the €25-a-month Individual plan. Its target
list for 1.95 qualifies `aarch64-unknown-none`, cross-compiled from
`x86_64-unknown-linux-gnu`, and that is not the target the AArch64 kernel is
built for: the kernel is built for `aarch64-unknown-none-softfloat`, which
keeps compiled kernel code out of the floating-point registers and which
the list does not name at any level. `x86_64-unknown-none` and
`armv7a-none-eabi` are not in it either. So by that list (branch
`release/1.95`, read on 2026-12-08 and again on 2026-12-09; finding F-136
gives the file and its sha256) the vendor qualifies none of the kernel's
three targets today, and nothing stands in the soft-float target's place:
the kernel is built by upstream rustc 1.99.1, which is unqualified (F-17).
Whether the vendor qualifies the soft-float target, or the kernel is built
for the qualified one with its floating-point use shown absent on the image,
is open (F-136). That, a SIL 4 qualification of the compiler for the
reference platform's target, and a route for the other two targets are
items for the vendor (F-17) before any SIL 4 claim. Consequences:

* **The compiler that builds the certified kernel is Ferrocene's**, on the
  reference platform's target, once that target is one the vendor qualifies
  (F-136). Today Ferrocene is at Rust 1.95 (26.05; 26.08, with Rust 1.96 to 1.97, is in preparation), the tree
  pins 1.99.1 and Verus pins 1.98.1. From M0, CI builds `core` and `item`
  with Ferrocene's compiler, so no language feature newer than it creeps in;
  until the customer's subscription brings that binary, `cargo xtask check`
  builds them with upstream Rust 1.95.0, the Rust Ferrocene 26.05 is built
  from (`tools/common/check/check-ferrocene-rust.py`, 2026-10-14).
* **Whether a compiler qualified to SIL 3 suffices for SC 4** is a question
  for the pre-assessment (`CLAIM.md` M2), with V2's object-code verification
  named as the compensating measure.
* **The certified library is narrower than the kernel's use of it** (RC1,
  ledger 957). Ferrocene's certified `core` subset is SIL 2 / ASIL B, and
  `alloc` is not in it. So at SC 4 / ASIL D the kernel's use of `core` beyond
  that subset or above that level, and its use of `alloc` at all, are outside
  the certified library. They are covered by staying within the certified
  subset wherever possible (and with K16, `max` allocates after boot only from a job's own promise,
  its stated deviation, and `max_plus` not at all), and by verifying the rest as the kernel's own code: its
  requirements, V1's MC/DC, V2's object-code check, and F2 where the proofs
  reach. `fast` at ASIL B relies on the subset only for what is in it. Draft
  2 to the vendor asks the subset's level and `alloc`'s scope.
* **x86-64's and ARMv7-A's places in the claim wait on a compiler route**
  for `x86_64-unknown-none` and `armv7a-none-eabi` (F-17, §11 Q17); until
  then both are outside the first assessment (§11 Q7). Both stay built,
  booted and gated as today; only the claim waits.

**What the levels ask, and where.** The standards' texts are not in the
tree. The clauses below are the plan's and the consultant's reading, marked
by the standards' own grades (*required*; *HR* highly recommended; *R*
recommended), and **M0 checks each against the purchased text** and corrects
this table before any stream is sized on it.

| Technique | ISO 26262-6:2018 | IEC 61508-3:2010 | EN 50716 | DO-178C | Common Criteria |
|---|---|---|---|---|---|
| No shared dynamic objects (K16; `max`'s per-job heaps are a justified deviation, `max_plus` has none) | Table 6, 1b: HR from ASIL B | Table B.1, items 2 and 3a: HR from SIL 2, so a justified deviation is needed at every SIL; that SIL 3 and 4 make the justification unrealistic is `CLAIM.md`'s judgement, not the text's | Annex A (as EN 50128's): to check | — | — |
| MC/DC (V1) | Table 9, 1c: HR at ASIL D | Table B.2, item 7c: HR at SIL 4 | Annex A: HR at SIL 3/4, to check | Table A-7, objective 5: required at Level A, with independence | — |
| Object code not traceable to source (V2) | — | — | — | 6.4.4.2b, Table A-7 objective 9: required at Level A | — |
| Formal methods (F1, F2) | Table 2, 1d formal notations and Table 7 formal verification: R at ASIL D; semi-formal notations HR at C and D | Tables A.1, A.2, A.4: formal methods HR at SIL 4 | Annex A: HR at SIL 3/4 | DO-333, as an alternative means | **EAL6 requires** a formal security policy model (ADV_SPM.1); EAL7 adds a formal functional specification (ADV_FSP.6) and a formal high-level design presentation (ADV_TDS.6) |
| Timing analysis (T1) | Table 8 resource-usage analysis: HR at ASIL D | Table A.2/A.5 timing behaviour: HR at SIL 3/4 | Annex A: to check | 6.3.4f, worst-case timing: required; multicore interference: AMC 20-193 / CAST-32A | — |
| Independence | Part 2 confirmation measures: I3 at ASIL D | Part 1 §8, assessment: independent organisation at SIL 3/4 | independent assessor | verification independence at Level A | ALC_DVS.2, ALC_CMC.5, ATE_DPT.3, AVA_VAN.5 at EAL6 |

**What each adds to the plan:**

* **K16**, no shared kernel heap after boot (§3); per-job heaps remain under `max`, its stated deviation.
* **V1, MC/DC** on the whole kernel. A *condition* in Rust is a boolean
  operand of `&&` or `||`, and a *decision* is every `if`, `while`, `match`
  arm and guard, `if let`, `let`-`else` and `?`; V1's design makes this
  definition precise and the consultant reviews it. MC/DC is measured on
  source, with the source-to-object correspondence argued by V2. The tool is
  a verification tool, qualified at DO-330 TQL-5 (F-19); the compiler's
  qualification is F-17. This plan knows of no qualified MC/DC tool for Rust
  on the kernel's targets, so V1 finds or builds one.
* **V2, object-code verification** (DO-178C 6.4.4.2b): what monomorphisation,
  inlining and the compiler's generated code add beyond the source,
  identified and verified. A work item of its own, and **required evidence
  for the DAL A objectives, not optional**: Ferrocene's DO-178C position
  reaches only "toward" DAL C (RC4, ledger 957).
* **F1, the formal model**, an EAL6 deliverable (ADV_SPM.1), not only an
  EAL7 one. **Its scope is every SFR in the Security Target** (RC2, ledger
  957: ADV_SPM.1.3C, "the complete set of SFRs that define the TSF"), so
  besides the isolation properties below it models audit (FAU_GEN, FAU_SAR,
  FAU_STG), failure with preservation of a secure state (FPT_FLS), the
  consistency of data the kernel takes from outside (FPT_TDC), time stamps
  (FPT_STM), resource allocation (FRU_RSA) and security management (FMT).
  The multi-assurance ST route, ADV_SPM.1 on named sub-TSFs only, would
  leave those at lower assurance, and the plan does not take it. F1's size
  is set in M0's clause check with that scope. Its isolation properties,
  each mapped to the ST's policies and the safety requirements: spatial isolation, no partition reads or writes
  another's memory except through a VMO granted by handle (the Address Space
  Separation SFP, ASR-1, ASR-5); authority confinement, a partition reaches a
  resource only through a handle it holds and rights never grow (the
  Capability Access Control SFP, ASR-3); resource isolation, a partition's
  kernel memory and quota are its own (FRU_RSA.1, K12, K16); temporal
  isolation, a partition's budget and its static window are honoured
  (ASR-8, K9). **Speculation and timing channels are outside the model**;
  they are argued in `SPECULATION.md` and by T1, and the model says so.
* **F2, refinement**: proofs that the core's object, handle, IPC and
  address-space code implements F1's model. Kani gives bounded proofs of
  test harnesses, not refinement, so F2 needs Verus, Creusot or a proof
  assistant. F2's design states the proofs' trusted base, the toolchain's
  impact (Verus brings its own compiler driver, which must agree with the
  pinned rustc and with Ferrocene), and lists every proof tool in
  `TOOLS.md`.
* **The proof tools and who does the proofs** (the customer: "find a
  proofer"; research of 2026-10-13, sources at the end of this document):
  * **F1 in Isabelle/HOL.** It has the deepest separation-kernel precedent:
    seL4's integrity and confidentiality proofs (AArch64's completed in
    2026), PikeOS's formal API and its noninterference model, and AWS's
    Nitro Isolation Engine. Its LCF kernel is the easiest to defend to CC
    and DO-333 assessors. Under CC:2022, ADV_SPM.1 requires a formal model of the **entire TSF** (CC:2022 Part 3, ADV_SPM.1.3C: "The formal model shall cover the complete set of SFRs that define the TSF"; JIL's interim sub-TSF reading is limited to IC and Java Card protection profiles; the only other route is a multi-assurance ST with ADV_SPM.1 on named sub-TSFs), so F1 covers every kernel interface, not only
    `core`.
  * **F2 in Verus.** It is the only Rust verifier with an end-to-end verified
    microkernel close to Ferrix's shape (Atmosphere, SOSP 2025: capabilities,
    IPC, address spaces, IOMMU, with refinement and noninterference proofs,
    about 3.3 lines of proof per line of code), it handles the raw pointers
    and interior mutability the core needs, and the verified source builds
    with a plain rustc because ghost code is erased. The alternative is all
    of it in Isabelle with AWS's AutoCorrode (one prover, Nitro's
    precedent), at the price of µRust's lack of traits and dynamic dispatch.
  * **The seam**: Verus's top-level specification is shown equal to F1's
    Isabelle model, by a translation argument or by mirroring under review;
    EAL7's formal correspondence may push toward the all-Isabelle option,
    which F1's first model decides.
  * **Gaps**: no Rust verifier has a DO-330 or ISO 26262-8 qualification or
    has served as certification evidence, so F2 builds a TQL-5 case around a
    frozen Verus and Z3; Verus pins rustc 1.98.1 against Ferrocene's 1.95,
    so the plan argues that the two front ends agree on the verified source;
    Verus's trusted base includes its axioms (about 700 lines: *unverified*, no source found).
  * **Who**: **Proofcraft** (the seL4 proof engineers; they did seL4's AArch64 security proofs (completed August 2026) and do the seL4 verification in DARPA INSPECTA, whose Verus contracts are Kansas State's) for F1,
    the proof architecture and certification-grade proof engineering; for
    F2, the Verus kernel groups (Utah's Atmosphere team, Kansas State with
    Collins Aerospace, who helped write DO-333), or **CertiK** as a
    commercial Verus contractor. None publishes prices; contacting them is
    the customer's.
  * **Effort** (*guess*, from seL4's about 25 person-years (design, implementation and proof) for 8,700 lines of C, 7,500 of them verified and Atmosphere's 1.5 person-years for 6,000 lines): F1 2 to 4
    person-years, F2 6 to 15, so **8 to 20 person-years** before the
    certification paperwork, the same order as seL4. The core's size after
    M6 decides it.
* **T1, timing**, claimed on **AArch64 safety processors only** (the
  customer, 2026-10-13). **The named class: Arm Cortex-A78AE (Armv8.2-A, no
  SMT) in DSU-AE Lock-mode** (CEMODE 0b11, set at cluster cold reset; each
  core pair seen by the OS as one core), which Arm rates ASIL D / SIL 3 for
  hardware metrics. Hybrid mode is outside the claim (Arm rates it ASIL B / SIL 2).
  Software facts from Arm's TRM that the kernel must honour: MPIDR_EL1.MT
  reads 1 although the core is not multithreaded, so SMT is never inferred
  from it; there is no MPAM, so the shared L3 is partitioned only by the DSU-AE's way partitioning (CLUSTERPARTCR_EL1 with the per-core scheme IDs of CLUSTERTHREADSID_EL1: groups of four ways, at most four private partitions), which restricts allocation (victim selection), not lookup; a lockstep mismatch is reported to the SoC, which owns the fault reaction; errors detected in Lock-mode "cannot be contained", and Arm says the fault reaction time cannot be quantified (TRM §2.11.1.6-7), both AoUs for the integrator. Cortex-A720AE and Neoverse V3AE are a later extension.
  **The boards** (the customer, 2026-10-13: "i thought more of a board in
  the range of 200€ max. Ideally something used, not a 15k$ board"). A used
  Jetson Orin Nano (six Cortex-A78AE, split mode only, an SMMUv2 Ferrix does
  not drive) was proposed first.
  The customer then found a used Orin Nano at €450, over budget ("the :
  NVIDIA's Jetson Orin Nano used is 450€!"). So:
  * **The Pixel 7 (already owned, €0)** for the A78 family's measurements:
    two Cortex-A78 cores (Tensor G2, the A78AE's core without split-lock),
    Ferrix already boots on it. It serves the barrier, CSV2 and BHB
    measurements and the timing method's development on the A78 core. Its
    IOMMU is Samsung's own, which Ferrix does not drive, so it carries no
    isolation evidence.
  * **No board is bought now.** A board with the CIX P1 (Arm SMMUv3
    instances described by ACPI's IORT, which Ferrix drives; EDK2 UEFI,
    Arm SystemReady SR; Cortex-A720 and A520 cores, the A720 being the
    non-safety twin of the A720AE, this plan's later extension class) is
    the right kind for AArch64 bring-up on real hardware with device
    isolation, but it is not needed before M3, and in Europe it costs more
    than the customer's budget today (the customer, 2026-10-13: the Radxa
    Orion O6 at "352,99€ - 657,69€"; the Orange Pi 6 Plus 16 GB kit was about
    $224 on AliExpress at launch). Until M3, isolation bring-up runs on
    QEMU's `virt` with SMMUv3; at M3, a CIX P1 board (the Orange Pi 6 Plus
    16 GB, or a Radxa Orion O6 or O6N) is bought if one costs about €200 to
    €230 then, else QEMU carries on. A known quirk to plan for on it: an
    interrupt storm on the PCIe SMMUv3's event queue under Linux. No
    Lock-mode, and not the timing class, so no timing evidence from it.
  * **Later, for the claim's evidence: a Lock-mode A78AE platform** (AMD's
    VEK385, an NXP S32N7 or a production SoC an integrator brings), bought
    only when an assessment or a customer project funds it, once its
    open facts are settled (RC4, ledger 957). Until then the timing claim's
    method is developed and measured on the Pixel 7's A78 cores, which the
    claim does not cite as evidence.
  x86-64 stays certified for isolation, with **no timing claim**; AoU-4 says
  so. A bound is a **measured high-water mark plus a stated margin**, on the
  named processors, with multicore interference channels identified and
  bounded per AMC 20-193 / CAST-32A (shared caches, interconnect, memory
  controller), and static analysis where a qualified tool exists for the
  core. F-24 changes from "no WCET claimed" to these bounds on these
  processors. **T1 is split in two** (OB2, ledger 958): its **method** (the
  harness, the interference workloads, the high-water-mark procedure, the
  barrier, CSV2 and BHB costs) is developed on the Pixel 7's A78 cores, and
  its gate is the method written and its controls fired; its **evidence**,
  every bound, is measured again on the Lock-mode platform once funded, with
  the hardware timing row as its gate, since Lock-mode changes the core
  count, the cluster topology and the comparator's latency and a bound
  belongs to a whole SoC, not a core.
* **What the claim and the first assessment wait for** (OB3, ledger 958).
  The first assessment cannot close without target hardware. Until the
  Lock-mode platform is funded, AArch64 evidence comes from QEMU (`virt` with
  SMMUv3) and counts as development evidence; an assessment before then
  covers the isolation argument on QEMU at most, and the claim then names no
  timing.
* **The boards carry no evidence** (OB4, ledger 958). On the Pixel 7 and the
  CIX P1 board only ad-hoc or `desktop` builds run, so their boot lines say
  `profile=none level=none` (or `desktop`) and no certified profile's rule is
  exercised there; where Ferrix does not drive the board's IOMMU (the Pixel
  7's), the boot line says so (degraded trusted mode, V-03); and every log
  from a board is filed as a measurement, never as a gate row or a FIRED
  control.
* **Independence.** F-27 (independent reviewers), F-28 (a QMS) and F-29 (a
  position on AI-authored code, which ALC_DVS.2 makes pressing) block more at
  these levels, not less. The consultant's reviews stay internal.
* **Hardware assumptions.** ASIL D's hardware metrics, ECC and lockstep
  belong to the integrator's hardware, as AoUs of the SEooC. An IOMMU is
  required for the certified configuration on x86-64 and AArch64.
* **ARMv7-A as a native-only safety target** (P7). Without an IOMMU, an
  assumption of use cannot make an uncertified DMA-capable driver trusted at
  SIL 4 or ASIL D: it would be part of the safety element. So on a
  configuration with no IOMMU (or a refused unit), **the starter may grant a
  DMA-capable function only to a driver whose image digests K14 finds on the
  certified list**; any other grant is refused by the kernel, with a check
  and a negative control. **"DMA-capable" is classified per platform in the
  kernel's device registry**: every bus-mastering function, and on SoCs the
  DMA controllers' MMIO (the STM32MP1's DMA and MDMA among them), since a
  driver that reaches a DMA controller does DMA whatever its own device is.
  **ARMv7-A's claims stay reduced in two ways**, which AoU-6's rewrite, §11
  Q7 and the customer read together: ASR-1 has no hardware backstop on the
  Cortex-A7 (no PAN; LPAE has no domains), so the software check in
  `uaccess` is the only barrier and is argued as such at SIL 4 / ASIL D; and
  by the customer's timing answer (§11 Q8) ARMv7-A carries **isolation
  claims without timing claims**. What AoU-6 no longer reduces is DMA, which
  only certified drivers may do there.
* **The speculation switch** (§11 Q5): the certified reference builds with the
  barrier; the performance build is outside the certified configuration.

## 7. Performance rows

The switch is gated by numbers, as S0 gated B. Every row is a perf row whose
method is written before the work, and every row can fail:

* measured on nazuna under the gate's KVM with the CPU model and the
  mitigations stated, and the same on both sides (the matched rule,
  2026-10-02);
* five boots a side (G8), alternated against the baseline;
* the baseline's hash and its number written into the row before work starts;
* a fail rule (1.10x the target, the round trip's precedent, unless the row
  says otherwise);
* a negative control: an injected delay of known size makes the row fail.

nazuna has no PCID, and no row runs on hardware; both are stated beside each
figure.

**Maximum performance** (the customer, 2026-10-13). Every Linux-facing row's
target is **no slower than today's in-kernel personality** (1.00x of
`--personality kernel` on the same tree), failing above 1.10x; the native
rows keep the customer's existing targets. The means in scope: PCIDs and
ASIDs, ERAPS, batching, and a **cheaper generic restricted-mode exit**. Two
are excluded: global pages for `linuxd`'s text, because a global TLB entry
survives the switch into a restricted root and would let a program read and
run `linuxd`'s text (R1; the consultant ruled global user pages NOT YET
until a design of their own, ledger 413, U10 to U14); and answering any
Linux call in ring 0, which would put Linux personality code back in the
item.

**The measurement host is nazuna** (AMD Ryzen 9 9900X, Zen 5; the customer:
"use amd instead"), which has no PCID (CPUID.1:ECX[17] clear), has INVPCID,
ERAPS, AutoIBRS and SVM with 32,768 ASIDs (the consultant's measurement,
ledger 886). **Tagging restricted mode with SVM ASIDs is rejected**: a
VMRUN world switch is not cheaper than the root switch it removes on Zen,
every Linux call would become an exit, it would put a hypervisor into the
x86-64 item only, its evidence would come from nested SVM under KVM, and it
would buy speed on the platform with no timing claim (ledger 886). K1's
design records it as rejected.

**seL4's methods, to reach seL4's level** (the customer, 2026-10-13: "Use
the same methods seL4 uses, it must be possible to reach the same level,
they did it, so can we"). The targets stay as they are, and the stop rule
stays on the bare-call rows. The evidence that they are in reach is seL4's
own figure on this machine: **440 ns for a round trip with two page-table
switches and no PCID** (`OPAQUE-KERNEL.md` §9.6). A Linux call through
restricted mode has the same shape as a seL4 call and reply: out of the
program, into `linuxd`, and back. The (ii) row's fail line, 1.10 times
today's 357 ns, is 393 ns, which is the customer's existing round-trip goal
of under 400 ns (2026-10-06). The methods, each a design for K1's review:

* **A fastpath** for the common restricted exit and re-entry, as seL4's
  fastpath for Call and ReplyRecv: one hand-tuned path with no scheduler
  decision, no lock, no allocation and no general dispatch, falling back to
  the general path on any unusual state.
* **Lazy vector state**, under K1's four rules, as seL4 switches the FPU
  lazily. Calls that copy data (`read`, `write`) will trap anyway, so the
  saving is for calls like `getppid`: `linuxd`'s call
  path is built to use no vector registers, so an exit saves none; the first
  use traps (CR0.TS, CPACR_EL1) and saves the program's state then. K1's
  rule that the program's whole vector state survives is kept; only when it
  is saved changes.
* **A small, hot path**: the entry, the check of the context (C6), the root
  switch and the return in as few cache lines and TLB entries as possible;
  `linuxd`'s dispatch reached by a direct call.
* **Nothing global**: no global pages (P1), no TLB tricks the R1 rule
  forbids; the root switch is paid, as seL4 pays it.
* **ERAPS** on nazuna in place of the return-stack refill (about 20 ns).

**The certified build under seL4's methods.** seL4 sets no speculation
barrier per call by default; it offers an optional IBPB on every context
switch, and its time-protection research flushes at domain switches. With
IBPB at every switch, seL4's own round trip on nazuna is about 900 ns
(§9.6's figures: 440 ns plus about 230 ns each way). §11 Q5's certified
build (i) has a barrier on every restricted exit and entry, so at seL4's
level it lands near the same 900 ns, over its 714 ns limit (2.00 times
357). That is §11 Q16, for the customer. On the AArch64 class the picture
differs: restricted mode and `linuxd` run under different ASIDs, and
FEAT_CSV2 keeps branch-predictor targets from crossing ASIDs, so the barrier
may cost little there; K1's design measures it on the Pixel 7's A78 cores as development figures, and on the Lock-mode platform as evidence.

**Two builds, both gated** (§11 Q3 and Q5, the customer, 2026-10-13: "gate
both"):

* **(i), the certified reference build** (`max`). It is the reference
  configuration: every gate whose result counts as evidence (coverage, boot
  checks, controls, any row a claim cites) runs on it. **Its restricted row
  is gated at 660 ns, failing above 660 ns: at most 1.5 times seL4's 440 ns**
  on nazuna (the customer, 2026-10-13: "can you optimze max as well with a
  1.5x seL4 difference max"), measured as below with five boots a side and
  the frozen baseline reported beside. This replaces the consultant's 900 ns
  (ledger 926), which priced an IBPB on every restricted exit and entry.
  **How `max` keeps maximum security at that speed** (a design for the
  consultant's review, §7 *The certified build's speculation rule*).
* **(ii), the performance build**, with one Linux partition as one
  speculation domain. Its rows are gated at **1.00x, failing above 1.10x**,
  and labelled as `--mitigations off`'s figures are: measured and gated, not
  evidence. (ii)'s rows compare a weaker build with today's stronger baseline
  and are unmatched in the 2026-10-02 sense; (i)'s are the matched ones.
* The switch is a compile-time `--cfg` recorded in `reference_configuration`,
  so (i)'s image carries no (ii) code, and nothing is deactivated code.
  Under (ii), the partition's job becomes a speculation domain by the
  2026-10-01 rules: marked by its MANAGE holder at creation, with an audit
  record.
* **The stop rule** is driven by (ii)'s restricted row **on nazuna**. A failing (i)
  row blocks the flip (M5) until it passes or the customer decides again.
  The pricing below expects (i) near 900 ns even at seL4's level, because of
  the barrier, over its 714 ns limit: §11 Q16.

| Row | Today (hash, date) | Target (the customer: maximum performance) |
|---|---|---|
| Native channel round trip, `domain-call` p50 | about 820 ns (523fc3d50, 2026-10-07) | under 400 ns (the customer's target, 2026-10-06) |
| Linux `getppid`, `--personality kernel` | 357 ns, `qemu64` with controls; Linux 53 ns (2026-10-10) | **the baseline, frozen**: M0 re-measures it on a named commit and that figure is the baseline for the next row from then on |
| Linux `getppid` through restricted mode, K1's vector-state save included; the performance build gated, the certified build beside | not built (since: restricted mode is built, cb2672199, 2026-11-04; the row's gated measurement not checked) | 1.00x of the frozen baseline above, failing above 1.10x. The baseline does not follow the tree: M4 makes the in-kernel call faster, and a moving baseline would push this target below its floor (two root switches, about 260 ns on nazuna). A target in multiples of Linux would be below today's in-kernel call (3x Linux is 159 ns) and is not used |
| `fork` + `exec` + `wait` of a static program | to measure in M0 | 1.00x of `--personality kernel` |
| `mmap`/`munmap` churn, 4 KiB anonymous | to measure in M0 | 1.00x |
| A page-cache miss end to end (through `linuxd`, `btrfsd` if split, and the ring-3 driver) | to measure in M0 | 1.00x |
| 4 KiB block read, ring and ring-3 driver | 300 to 844 us (2026-09-27; to re-measure in M0) | under Redox's 80 us p50 (the customer's target, 2026-10-03) |
| Signal delivery to a running thread | to measure in M0 | 1.00x |
| `futex` wake to a waiting thread | to measure in M0 | 1.00x |
| Warm `rustc hello.rs` | 0.14 s (to re-measure in M0) | 1.00x |
| Cold `test-rustc` and the self-host build | to measure in M0 | 1.00x |
| Chrome network bench, compositor frame time, `test-unity` | to measure in M0 | 1.00x |

**The certified build's speculation rule** (ledger 941, HR1 to HR6). The
first proposal, `hardened` (retpoline-style `linuxd` code, the return stack
refilled, the IBPB kept only between programs), **was refused**: on nazuna,
SRSO (Inception) still works from user to user (SRSO_NO is clear; only
SRSO_USER_KERNEL_NO is set), so a program can train phantom CALL predictions
that make `linuxd`'s own returns speculate to targets it chooses. Retpolines
remove indirect branches, not returns or phantom predictions; the refill and
ERAPS clear the return predictor at the switch, but the poisoned entries fire
later inside `linuxd`. More generally, it left open whatever IBPB flushes and
a retpoline does not touch (branch-type and phantom predictions without
BTC_NO, SRSO without SRSO_NO, BHI, ITS), and whole-`linuxd` retpolines have
no route on the stable toolchain. **The rule `max` uses instead:**

* **An IBPB on every restricted exit** (program to `linuxd`), **none on
  entry**, with IBPB_BRTYPE's semantics where the processor has them (SBPB is
  not enough while SRSO_NO is clear). The full IBPB stays at every switch
  between different programs and between partitions; the return-stack refill
  or ERAPS stays on exit; `smt=off` and `ssbd=always` stay. **Why the entry
  barrier adds nothing to FDP_IFC between Linux processes**: `linuxd`
  already holds the whole partition's data, and any other program's training
  is flushed at its own exit and again at the switch between programs.
  `SPECULATION.md` §3 and the ST record that argument. A check counts one
  IBPB per exit, with a negative control that removes it and fires.
* **Skipping even the exit IBPB** is allowed only on a processor that reports
  SRSO_NO, BTC_NO, not BHI-affected (`arch/x86_64/speculation.rs`'s `bhi`
  answering not affected, which `BHI_NO` alone never makes it, F-85; or
  BHI_DIS_S set, with `linuxd`'s
  indirect branches retpolined and checked over the binary), not
  ITS-affected, and the return predictor cleared at the root switch; decided
  at boot, printed on the boot line, failing closed to the IBPB if any bit is
  missing, including when a hypervisor hides them; and only with a stable
  toolchain route for whole-`linuxd` retpolines. **nazuna does not qualify.**
* **AArch64**: CSV2 with distinct ASIDs covers branch targets, not branch
  history, so every restricted exit runs Arm's Spectre-BHB clearing sequence
  (CLRBHB, or the loop with Arm's published count for the core) unless the
  core reports history isolation across contexts; SSBS provides SSBD.
  Measured in M3 on the Pixel 7's A78 cores, as development figures; the evidence waits for the Lock-mode platform.
* **A residual both rules share**: no barrier closes Spectre v1 gadgets in
  `linuxd`, which is QM code outside the TSF. `SPECULATION.md` §3, the ST's
  FDP_IFC and an assumption of use say so for Linux processes within one
  partition; v1 clamps in `linuxd` are defence in depth, not claimed
  evidence.
* **The gate measures what the claim needs**: the gate's CPU model passes
  through IBPB_BRTYPE, ERAPS, SRSO_NO, SRSO_USER_KERNEL_NO and BTC_NO, or the
  kernel treats a missing bit as affected; `max`'s row is always measured
  with its real barrier, never a lighter one.

*Measured since, by hand and not gated (2026-11-04, `microkernel/RESTRICTED-EXIT.md`): the IBPB
itself is 150 ns, not 230, and every taken branch after it runs cold at about 3 ns. A straight
`getppid` with two root writes reads 650 ns on boots with an idle core, and a general null call
1,110 to 1,190. The pricing below is kept as written.*

**Is 660 ns reachable on nazuna? Only just.** seL4's round trip without the
refill is 400 to 410 ns (ERAPS clears the return predictor on the page-table
switch); one IBPB costs about 230 ns under KVM; so this rule at seL4's level
is about **630 to 640 ns, a 20 to 30 ns margin** under a limit with no
tolerance. It holds only if `max`'s path matches seL4's own cost. **If it
misses, the customer decides again on the limit; the barrier is not traded
for speed.**

**What the restricted-mode row is expected to cost** (x86-64 on nazuna; M3
measures each). The first estimate, by parts, was 0.7 to 1.2 us for (ii) and
1.2 to 1.7 us for (i), with the root switch priced at 100 to 300 ns each
way. seL4's measured round trip on the same machine, both switches
included, is 440 ns, so the root switch costs much less than that estimate
took (about 130 ns each way, §9.6) and the estimate is replaced by seL4's
figure as the target to reach:

| Build | At seL4's level | Fail line | Expected |
|---|---|---|---|
| (ii), the performance build | about 440 ns | 393 ns (1.10 times 357) | **reachable by beating seL4 by about 11%**, which is the customer's existing goal (under 400 ns) |
| (i), the certified build (`max`), with the per-call IBPB | about 900 ns (seL4's 440 plus the barrier, about 460) | 660 ns (1.5 times seL4's 440) | fails |
| (i), the certified build (`max`), the refused `hardened` rule | about 500 ns | 660 ns | refused (SRSO user to user, ledger 941) |
| (i), the certified build (`max`), IBPB on exit only (the rule above) | about 630 to 640 ns | 660 ns | **within the limit by 20 to 30 ns**, only if the path matches seL4's cost |

A Linux program making 10,000 calls a second (Chrome makes about 8,000)
would spend under 0.1% of a processor more than today at (ii)'s target; a
warm `rustc` compile (4,345 calls, `OPAQUE-KERNEL.md` S0) well under 1 ms
more. The cold run's call count is measured in M0.

**The stop rule.** If the restricted-mode row cannot be met, the plan stops
after M4, with every mechanism landed and nothing lost, and the customer
decides again on the numbers, as on 2026-09-27.

## 8. Stages

Points are *guesses*. A stage's gate passes before the next stage's code
lands; designs may be written and reviewed ahead. **"Unchanged"** in a gate
means: PASSED, the same check counts, on all four boots (x86-64 under KVM and
TCG, AArch64, ARMv7-A; after the flip, ARMv7-A boots native programs only). A consultant's OK on a document is a review, recorded
in the ledger, and not a gate.

| Stage | What | Points | Gate |
|---|---|---|---|
| **M0** | §11's decisions written in BACKLOG; §7's rows with methods, baselines and controls; `--personality` recorded as a reference-configuration setting (C11); a ratchet in `xtask check` on the `load` ring's size, set to §11 Q10's answer (it reports growth if feature work stays allowed as now, and fails on it if not), with a planted file as its control; **§6.5's clause table checked against the purchased standards' texts** and corrected before V1, V2, T1, F1 or F2 is sized; **the research of 2026-10-13 checked with it**, each item against its source in the appendix (CC:2022's ADV_SPM.1 "entire TSF" reading, Arm's Lock-mode ratings and the A78AE manual's facts, seL4's AArch64 proofs, Ferrocene's qualifications and targets, Verus's compiler pin), confirmed or corrected before any stream or purchase is sized on it; the CI build of `core` and `item` with Ferrocene's compiler | 15 | the customer's answers; baselines on `main`; the clause table's check recorded (each row's clause, table, grade and level confirmed or corrected), and no stream's points stated before it |
| **M1** | K5, K6, K7, K10, K12 (small and independent), each with its ids reserved first | 25 | each mechanism's boot check and controls FIRED |
| **M2** | K2, K3, K4, K13, K15; the in-kernel page cache moved onto K3 **while still in ring 0**; B5's re-homing of the 135 ids, first half | 45 | `test-btrfs`, `test-powerfail`, `test-rustc` unchanged; F-37's charging tests; the orphan step of §6.2 passes for the ids re-homed |
| **M3** | K1, K11 on x86-64, then AArch64; K17 (15 points, *guess*); seL4's methods for the restricted exit (fastpath, lazy vector state, a small hot path); ASIDs on AArch64; K9 on stage 14's HardRt with the static time-partition schedule; K14; B5's second half | 75, plus stage 14's own size | the restricted-mode row; a K9 interference row (a QM job at full load does not push a budgeted job past its deadline, with a control that removes the budget); the orphan step passes for all 135 |
| **M4** | §7's rows that are not K-items: the round trip, the bare system call, the block read | on the backlog already | §7's rows |
| **M5** | **The lift**: `linuxd` behind `--personality user`, with one Linux partition and every system-wide service inside it; `btrfsd` split out as a certified item (§11 Q4, yes); devmgr started by the kernel with K8's handles; the retired calls removed | 130 to 200 | every gate of `docs/BACKLOG.md`'s gate table under `--personality user`, unchanged; §7's rows; the Steam and Chrome rows; then the flip, with coverage and rows measured afresh, and the in-kernel load deleted |
| **M6** | **Shrink**: the console's screen and input, the panic screen's drawing and the board glue out; discovery cut to §2.1's list; the retired calls' requirements withdrawn; K16, the kernel heap retired | 70 (a *guess*, re-sized after K16's design) | `check-item-boundary.py` fails on a planted load file; coverage carried (§6.2, *Moves*); boot lines identical on four boots where the code did not change |
| **M7** | **Evidence**: `ITEM.md`, ST, SAFETY-MANUAL, MEMORY-AND-TIMING, TRACEABILITY, VULNERABILITY-ANALYSIS and CLAIM rewritten for the new boundary; the stack-depth check; coverage at 100%-or-justified on the whole kernel; the register recounted | 40 | the stack-depth and coverage checks in `xtask check`, each with a control; the consultant's review of each document recorded |
| **M8** | **Split** `linuxd`: `netd`, the device servers, the console server; then several Linux partitions | 45 | `test-net`, compositor, audio and card rows unchanged; a kill-and-restart row per server on K13; a two-partition row (one partition's `linuxd` killed, the other's programs unaffected) |

*Since, 2026-12-09, against the tree* (no stage's gate is checked here, only what exists):

* **M0**: `build-flags.toml` (18 flags) and four profiles (`present`, `desktop`, `fast`, `max`), the load ratchet (`check-load-ring.py`, `xtask check`, `check.rs:479`), the Ferrocene-Rust check (`check-ferrocene`, `check.rs:121`) and `kernel_cargo_features` 0 (`certification-item.json`) are in. The clause-table and research checks are documents, not checked.
* **M1**: K5, K6, K7, K10 and K12 are built (§3's table).
* **M2**: K2, K3, K4, K13 and K15 are built; the page cache's dirty set is on K3 in ring 0 (f487fa8ff); B5's re-homing is part way, 49 ids left (§6.2).
* **M3**: K1, K11, K17, K14 and AArch64's ASIDs are built (cb2672199, 279e4c591); `schedule=windows` is built on AArch64; HardRt is not (`ModeUnavailable`). The restricted-mode and K9 interference rows are not checked.
* **M4**: not checked.
* **M5**: `linuxd`, the lift, `btrfsd` and the kernel-started devmgr are built (fa0ead524, 2bbd94ddf, 8c2236b92); `fast` builds on AArch64 (4d8242298, 2026-11-05) and x86-64 (b6ce564c8, 2026-11-26), `max` on AArch64 (dc3160b29, 2026-11-26; x86-64 refused by `built_on`), all at level none. **The flip is not done**: `present.toml` is `personality=kernel` "until M5's flip", the reference configuration is `present`, the retired calls are still served, and the in-kernel load is not deleted.
* **M6**: the seal of K16 (c430f1f39) only; the console, panic screen and board glue are crates under `extensions/` (`board`) but not out of ring 0 (not checked beyond that).
* **M7**: not begun in the profiles: `max.toml` says "No claim until M7" and carries `level = "none"` with `target_level = "sc4"`.
* **M8**: `netd` and further partitions exist in test images, partial (f687dcd3f, d1eae933a); the device servers and the console server are not checked.

*M5 and the kernel's crates* (2026-10-15, `docs/KERNEL-CRATES.md`): the
kernel is built as four crates along the rings, and the load is one of
them, `ferrix-kernel-load`, built against the core's and the item's `pub`
items, which `docs/generated/KERNEL-INTERFACE.md` lists. The lift moves what
that crate holds out of ring 0; the interface it calls is the items the list
shows named by `load`, and the 26 checks raised into it (`raised_checks`; since: 43 entries in `certification-item.json` on 2026-12-09) are the
part of the item's self-checks M5 must find another home for.

**Maximum-certification streams** (§6.5), run beside M1 to M8 and finished
before the claim:

| Stream | What | Points | Gate |
|---|---|---|---|
| **V1** | MC/DC: a tool for Rust on the kernel's targets, found or built, qualified (F-17); MC/DC on the whole kernel, 100% or justified | 60 to 120 | an `xtask` MC/DC step with a control (a planted untested condition fails it) |
| **T1** | Timing for Cortex-A78AE in Lock-mode, in two parts: the **method** (high-water mark plus margin, the interference workloads, the multicore interference channels per AMC 20-193) developed on the Pixel 7's A78 cores; the **evidence** (bounds for every system call and non-preemptible section, the static schedule's interference test) on the Lock-mode platform once funded | 60 to 100 | method: the method written and its controls fired; evidence: a timing row per processor on the Lock-mode platform, with an injected-delay control |
| **V2** | Object-code verification (DO-178C 6.4.4.2b) for what the compiler adds beyond the source | 30 to 80 | a check over the image's functions against the source's, with a control |
| **F1** | The formal isolation model of the whole TSF, in Isabelle/HOL, and its proofs (spatial, temporal, resource isolation between partitions) | 150 to 300 (2 to 4 person-years, *guess*) | the proofs checked in `xtask check`; a control that breaks one rule of the model and fails a proof |
| **F2** | Code-level proofs in Verus that the core's object, handle, IPC and address-space code refines F1's model; the TQL-5 case for frozen Verus and Z3 | 300 to 700 (6 to 15 person-years, *guess*) | the same, per module; its scope recorded |

Total *guess*: about 470 to 560 points for M0 to M8, plus stage 14's HardRt,
plus 600 to 1,300 for V1, V2, T1, F1 and F2: **about 1,050 to 1,900 points**,
most of it the formal work. That is many times option B's 117, and the
largest piece of work Ferrix has planned. M1 to M4 and the four streams can
run as parallel streams split by file ownership (CONVENTIONS, *Splitting
one piece of work across several agents*). M5 is one stream with one owner;
its shim is one interface. F2 should start only after M6, on the code that
stays, so it is not proving code the lift moves.

## 9. The alternatives

`CLAIM.md` §3.2 and §3.3 keep other routes on record. Q1 of §11 is a choice
between these, not a yes or no:

| Route | What it gives | Cost (*guess*) | What "Linux software" means |
|---|---|---|---|
| **C, this plan**: the kernel is the item whole; Ferrix's own Linux layer in user space | all four isolations of `CLAIM.md` §3.1 by the privilege boundary; restartable services; SIL 2 within reach, SIL 3 on a further ratchet | 375 to 445, plus stage 14 | Ferrix's own Linux layer, as today |
| **2b**: the item as a separation kernel, real Linux as a guest | all four isolations; SIL 3 with industry precedent | 80 to 150 | a Linux VM; Ferrix's Linux layer becomes unnecessary |
| **5 + 4 + 3 (btrfs)**, `CLAIM.md` §3.3's SIL 2 proposal: software compartments in ring 0, the IPC fast path, btrfs in ring 3 | resources, memory by language, time if the load is made preemptible; isolation by hardware only for btrfs | 90 to 160, plus stage 14 | Ferrix's own Linux layer, as today |

**The customer chose C on 2026-10-13** ("Linux =use space => ok").
C is the only route that both keeps Ferrix's own Linux layer and takes it out
of ring 0. 2b is cheaper and proven, and gives up the Linux layer as a
product. 5 is cheapest and leaves the load in ring 0, with §3.1's arguments
still to write.

## 10. Risks

* **The lift stalls half way** and leaves two personality builds for months.
  Mitigation: M5 starts only after M1 to M4 have landed, and the switch lives
  one stage.
* **Performance.** If restricted mode costs more than §7 allows, Linux
  software gets slower everywhere at once. Mitigation: M3 measures it before
  M5 starts, and the stop rule.
* **Feature work keeps landing in the load** during M1 to M5 (Steam, NVIDIA,
  the desktop, the installer), each adding to what the lift moves and to the
  shim. Mitigation: M0's ratchet makes growth visible; §11 Q10 asks what is
  allowed.
* **The NVIDIA and card work** reaches the chardev core, which M5 retires.
  The card VM protocol and the N stages are re-planned against `linuxd`'s
  `/dev` service before M5, not broken by it.
* **Certification evidence moves under a moving tree.** Mitigation: ids of
  code that does not change keep their checks; B5 re-homes evidence before the
  lift; the boundary documents are rewritten once, in M7.
* **The formal work (F1, F2) is open-ended.** Its size is the least certain
  figure here. Mitigation: F1's model and its first proofs come before F2 is
  sized, and F2 is scoped module by module; the claim's level can be decided
  again on F1's result.
* **Maximum performance and maximum certification pull apart** on the
  barrier, the kernel heap (K16 replaces a fast shared heap with per-job
  memory) and the static schedule. Mitigation: the two builds of §7, and the
  rows that gate both.
* **The plan competes** with NVIDIA, Steam, the installer and the
  certification backlog for the same sessions.

## 11. Decisions for the customer

**Answered 2026-10-13** (the customer's words in quotes; *Decisions* in
`docs/BACKLOG.md` on this branch):

* **Q1, The route**: C, this plan ("Linux =use space => ok"). The 2026-09-16
  decision and the 2026-09-27 shelving are replaced.
* **Q2, `ARCHITECTURE.md` §2**: the plan reads the same answer as yes: the Linux
  ABI served by `linuxd` in user space, and mixed-ABI programs as §2.4 says.
* **Q3, The rows**: "performance: maximum performance", and, asked how to gate
  the two builds, "gate both". The plan reads these as §7's: (ii) at 1.00x,
  failing above 1.10x; (i) within 2.00x, failing if missed (the chosen
  answer's own words); (i) the evidence. §7's pricing expects (i) near 3x
  even on a PCID host, because of the barrier, so this gate is expected to
  hold the flip (M5) until the barrier gets cheaper.
* **Q4, btrfs**: "btrfs server: ok". The plan reads it, with Q8, as `btrfsd` a
  certified user-space item, split out at the lift.
* **Q5, Speculation inside a Linux partition**: the **build switch**. The
  certified reference builds with the barrier on every restricted exit and
  entry (i); a performance build treats one Linux partition as one
  speculation domain (ii) and is outside the certified configuration. The
  switch is a `--cfg` xtask sets, recorded in `reference_configuration` and
  `ITEM.md` §5 like `--personality`; `xtask check` builds both. Under (ii)
  AoU-14, SPECULATION §3, ST FDP_IFC's exception and V-07 are amended for
  that build. The 2026-10-11 game-mode decision (privileged trades of
  protections for frame rate) is a separate mechanism and is not decided by
  this.
* **Q7, ARMv7-A**: a native-only safety target. No restricted mode and no
  `linuxd` there. The plan reads this, under maximum certification, as
  §6.5's rule: a DMA-capable function goes only to a certified driver,
  enforced by the kernel. The ARMv7-A Linux programs' gates retire at the
  flip. ARMv7-A's safety role waits on a qualified compiler for
  `armv7a-none-eabi` (§6.5), so it is outside the first assessment.
* **Q8, Certification level**: "cert level asil d etc so max certification";
  asked for IEC 61508, "SIL 4"; asked when, "new kernel, from M7". The plan
  reads these as §6.5's table, which amends the 2026-10-01 targets for the
  new kernel from M7. Asked which processors the timing claim covers:
  "AArch64 safety chips".
* **Q9, The reference boot's disk path**: proven by user-space checks; every
  certified id keeps a kernel check (§6.2, B5).
* **Q10, Feature work in the load during M1 to M5**: allowed as now; M0's
  ratchet reports growth and does not fail on it.
* **Q6, Certified user-space components**: asked "which other components to
  certify; which one would the cert agent recommend?", then, offered the
  consultant's set, "Accept as recommended". §6.3's table: the partition
  manager, the loader library and `rt` certified; `btrfsd` and block
  drivers as used; devmgr not certified, safety devices static.
* **Q11, `core`**: "whether to keep the core ring as a separate structure; ask
  the cert agent". The consultant recommends keeping it as a layer with
  one set of targets for the item (§2.1); the plan follows it.
* **Q12, The first standard and the claim**: "the SIL D / ASIL D", then, asked,
  "SIL 4 first". IEC 61508 SIL 4 first, ASIL D alongside; the claim's
  wording in §6.5.
* **Q13, The proofs**: "how to do the formal proofs; find a proofer". The plan
  reads this as asking for a recommendation: F1 in Isabelle/HOL, F2 in
  Verus, Proofcraft and the Verus kernel groups or CertiK as providers
  (§6.5).
* **Q14, The measurement host**: "i don't have one, so use amd instead";
  nazuna. Asked what the stop rule should use: "Use the same methods seL4
  uses, it must be possible to reach the same level, they did it, so can
  we". The plan reads this as: the bare-call targets and the stop rule
  stay, reached by seL4's methods (§7).
* **Q19 and Q20, the profiles**: "3 builds sounds good", and "yes desktop
  build is a hybrid kernel, while max and fast are true microkernels". The
  plan reads these as: `max` and `fast` both carry claims, and `desktop`
  keeps the Linux layer and btrfs in ring 0 permanently (§12,
  `BUILD-FLAGS.md`).
* **The IPC fast path's mechanism** (Z10): "Build-time flag" (§12.1).
* **Q15, The AArch64 safety processor class**: "find one". Cortex-A78AE in
  Lock-mode as the timing class; the boards are in §6.5, *The boards* (Q18).

**Still open:**

* **Q16 to Q18: delegated to the consultant** (the customer, 2026-10-13:
  "let the cert agent decide. ideally it shall be almost not realizable on
  desktop, maybe even deactivateable, as it is not certified anyways, and
  max security for max"). Its decisions, ledger line 926, which the customer
  can override:
  * **Q16, the barrier**: `max` on every restricted exit and entry, no SMT on
    x86-64, the row at 900 ns failing above 990 ns (option (a)), **since
    replaced by the customer**: "can you optimze max as well with a 1.5x
    seL4 difference max", so `max`'s row is 660 ns at most, with an IBPB on
    every restricted exit and none on entry (§7, ledger 941; expected 630 to
    640 ns on nazuna); `fast` at
    partition switches with STIBP; `desktop` barriers only between login
    sessions' domains, SSBD on request, game mode's trades compiled in,
    `mitigations=off` by `--set`, and Zenbleed's and GDS's fixes on in every
    profile (`BUILD-FLAGS.md` §3).
  * **Q17, contacts, in this order**: in M0, an accredited IEC 61508 / ISO
    26262 certification body for `CLAIM.md` M2's pre-assessment (its answers
    decide whether SC 4 is reachable before money goes elsewhere), and
    Ferrous Systems for Ferrocene in parallel; in M0 to M1, Proofcraft for
    F1; after F1's first model (about M3), the Verus kernel groups for a
    pilot refinement of one core module, CertiK only if no group can
    contract; a Common Criteria lab after the assessor has answered and F1
    exists. The customer sends the messages; drafts are kept outside the
    repository (`~/.local/share/ferrix/microkernel/contacts/`).
  * **Q18, the board** (revised by the customer, 2026-10-13: "i thought more
    of a board in the range of 200€ max. Ideally something used, not a 15k$
    board", then, of a used Orin Nano: "450€!"): **the Pixel 7 (owned)** for
    A78-family measurements, and **no board bought now**: a CIX P1
    board (Orange Pi 6 Plus 16 GB, or a Radxa Orion O6 or O6N) at M3 if one
    costs about €200 to €230 then, for AArch64 bring-up with a real SMMUv3,
    QEMU's SMMUv3 until then (the O6 was "352,99€ - 657,69€") (§6.5, *The boards*). The Lock-mode
    evidence platform is deferred until an assessment or a customer project
    funds it. The Pixel 7's expected MIDR_EL1: implementer 0x41, part 0xD41
    on the two middle-cluster cores (the A78AE is 0xD42).


## 12. Build profiles: one source, several kernels

The customer asked (2026-10-13): "can we make it so that some features are
compile time flaggable similar to Kconfig, so that we can move certain parts
in and out of the kernel by compile flags and enable or disable certain
parts of security by flags, so that we have one high speed kernel with
minimal certifications e.g. ASIL B and one with the highest possible SIL D".
**Yes, with one rule: only named profiles carry a claim, and nothing below a
profile's level runs in its ring 0.** (The plan reads "SIL D" as the top
level the customer chose earlier: SC 4 / ASIL D.)

### 12.1 The options

**The flags are defined in [`docs/BUILD-FLAGS.md`](BUILD-FLAGS.md)** (the
customer, 2026-10-13: "a good start would then be to define the build time
flags"): `personality`, `fs`, `mitigations`, `partition_speculation`,
`ipc_fastpath`, `restricted_fastpath`, `kernel_memory`, `schedule` and
`checks` (since: 18 flags in `tools/common/data/build-flags.toml` on 2026-12-09, adding `program_barrier`, `ssbd`, `smt`, `fault_ahead`, `restricted_window`, `runtime_trades`, `linux_abi`, `runtime_settings` and `board_glue`; `personality` has a third value, `none`), each a compile-time key-value `--cfg`, never a Cargo feature
(`kernel_cargo_features` stays 0) and never a boot option. Code a profile
does not select is not in its image, so it is neither dead nor deactivated
code in that profile, which is why compile time is the right place for
this, as `ITEM.md` §5 already argues for `--mitigations`.

**The IPC fast path becomes a flag** (the customer, 2026-10-13, asked:
"Build-time flag"). It was a boot option until BF6 (`ferrix.fastpath`, retired;
L.x86_64.159), and the customer's call of 2026-10-02
(`OPAQUE-KERNEL.md` §9.7, *The customer's calls*) keeps its rule with the
mechanism changed: `max` builds with `ipc_fastpath=off` until one coverage
run has measured the fast path and its vulnerability-analysis entry exists,
then with `on`. M0 makes the change, an item change with its own review and
L.x86_64.159 restated (Z10, ledger 913).

Each value declares the **highest level it allows**, and its dependencies
and conflicts, as Kconfig's `depends on` does. A component may be linked
into ring 0 only if it is certified at or above the profile's level: the
item-boundary gate reads the profile and each component's level from
`certification-item.json` and fails a profile that breaks the rule, with a
planted QM component in a certified profile as its negative control.
`fs=kernel` (btrfs in ring 0) needs `personality=kernel`, since only the
hybrid kernel has the glue (Z7).

### 12.2 The profiles

`max` and `fast` build as `level = "none"` with a `target_level`, carrying no claim until M7:
[`microkernel/FLIP.md`](microkernel/FLIP.md) has what still refuses each, and `BUILD-FLAGS.md` §2.1 the three words.

| Profile | Claim | Options |
|---|---|---|
| **`max`** | IEC 61508-3 SC 4 / ISO 26262 ASIL D, the first assessment (§6.5) | `personality=user`, `fs=server`, `partition_speculation` per Q16, `mitigations=on`, `ipc_fastpath=off` until its rule is met, `kernel_memory=retyped`, `schedule=windows`, `checks=on` (`BUILD-FLAGS.md` §3) |
| **`fast`** | IEC 61508-3 SC 2 / ISO 26262 ASIL B; **no timing claim** (measured bounds on named processors may be added later) | `personality=user`, `fs=server` (`btrfsd`), `partition_speculation=partition`, `mitigations=on`, `kernel_memory=heap`, `schedule=edf`, `ipc_fastpath=on` (the 2026-10-02 rule binds `max` only: the customer, 2026-10-13), `restricted_fastpath=on`, `checks=on` |
| **`desktop`** | **none**; a **hybrid kernel** (the customer, 2026-10-13: "desktop build is a hybrid kernel, while max and fast are true microkernels") | `personality=kernel`, `fs=kernel`, the rest per `BUILD-FLAGS.md` §3 |

**`fast`'s justification for a kernel heap.** ISO 26262-6 grades "no
dynamic objects or variables, or else online test during their creation" HR
from ASIL B; `fast` takes the "or else" branch and argues it in its own
right, not by AoU-5 (which was about the load's fatal allocations): every
creation is checked and fallible (F-23), every job's kernel memory is bounded
and charged (F-35, F-37, K12), and the allocator's time under locks and its
fragmentation are bounded or argued in `MEMORY-AND-TIMING.md`. IEC 61508-3
Table B.1's grades at SC 2 go to M0's clause check.

**Why `fast` keeps the Linux layer out of ring 0** (the consultant agrees,
ledger 903). ASIL B still needs
freedom from interference between the kernel and the QM Linux layer, and
with `linuxd` in ring 0 that is `CLAIM.md` §3.1's unwritten argument again.
So moving the Linux layer into the kernel is a `desktop` choice, with no
claim; `fast` gets its speed from the relaxed options instead. The profile
rule holds it: `personality=kernel` declares "no claim", so the gate refuses
it in any certified profile, and the planted-QM control covers that.

### 12.3 What it costs

* **Two certified profiles from one source** are sound against `ITEM.md` §5
  only if: each certified profile is its own reference configuration in
  `certification-item.json`, with §5's "one configuration" and AoU-8
  rewritten; a requirement whose truth depends on an option says so and has
  a check that runs in those profiles; traceability and coverage are kept per
  profile and architecture; every `cfg` in kernel source names a declared
  option and value (`--check-cfg`, unexpected cfgs denied); `xtask check`
  builds every named profile on every architecture; and `fast`'s ASIL B
  evidence stands on its own, never on `max`'s proofs. Compile-time selection
  then leaves no deactivated code in either image.
* **Evidence per certified profile.** Coverage, rows, boot-line comparisons
  and the safety manual's configuration section are produced per profile
  and per architecture. Two certified profiles (`max`, `fast`) roughly
  double M7's evidence work and the gates' run time for the kernel's rows;
  MC/DC (V1), the proofs (F1, F2) and T1 apply to `max` only. *Guess*: 40 to
  80 points for the configuration system and the second profile's evidence.
* **Two memory models and two schedules** in one kernel (`retyped` and
  `heap`, `static+edf` and `edf`) are code that F2 proves in one form only.
  The plan proposes that F2 covers `max`, and `fast`'s other forms carry
  ASIL B's evidence (requirements, statement and branch coverage).
* **`personality=kernel` lives on.** §4 deleted the in-kernel Linux layer at
  the flip; with `desktop` it stays, built from the same source through the
  shim, and `xtask check` builds both forever. That keeps the shim a
  permanent interface and doubles the Linux layer's build and boot rows.
* **The configuration tool is a tool.** xtask turns the configuration into
  `--cfg` flags that select code, so its output is verified independently:
  **the kernel computes its boot line's option set from the same `cfg`
  predicates that select the code** (constants from `cfg!`, never a section
  xtask writes), unknown cfgs are errors, and the gate compares the line with
  the profile's expected set and **ties the shipped image's hash to the boot
  run whose line it compared**. That keeps xtask's resolver at T2 / TQL-5;
  otherwise the boot line would only check xtask against itself.
* **Arbitrary combinations carry no claim.** Any option set that is not a
  named profile builds and boots, and its boot line says "no claim".

### 12.4 Where it lands in the stages

M0 adds the configuration file, the resolver, the boot line and the
profile rule in the item-boundary gate (with today's options:
`mitigations`, `fastpath`, `checks`); each K-row that adds an option adds
its line. M5 keeps `personality=kernel` for `desktop`, the hybrid kernel, instead of deleting
it. M7 produces `max`'s and `fast`'s evidence. §11 Q19 and Q20 ask which
profiles to certify and whether `desktop` keeps the in-kernel Linux layer.

## Where it stands

Draft on branch `microkernel-plan` (since: the plan is on `develop`, see the note below).

(2026-11-03: the plan and the M0 flag system are on `develop`; for what M1
and M2 hold, and which of it is landed, see `docs/roadmap/microkernel-m0.md`.
The list below is the plan's review history. B5's orphan step is on `develop`
(b4a6b3ff9; since: that hash is not an ancestor of `origin/develop`, the same change is afb330155, 2026-11-03); the rest of the run's work is on local branches, unlanded.)

(since, 2026-12-09: K1, K11 and K17 and AArch64's ASIDs are on `develop` (cb2672199, 2026-11-04; `src/kernel/core/arch/x86_64/restricted.rs`, `src/kernel/core/arch/aarch64/restricted.rs`), K16's seal (c430f1f39, 2026-11-05), K14's certified list (279e4c591, 2026-11-05), and `fast` and `max` build on AArch64 (`docs/roadmap/microkernel-m0.md`); `docs/microkernel/K*.md` and `docs/roadmap/microkernel-m0.md` say which part of each K row is built. The "Today" column of §3 and "Draft on branch `microkernel-plan`" above are as of the plan's writing. Checked since, against the tree: each K row's calls in `nr.rs` and their handlers (§3's table now says which are built), the three commits above are ancestors of `origin/develop`. Not checked: §7's measured rows, K9's interrupt time, K12b's completeness.)

* Revision 1 (060d59ce0): the certification consultant's design review,
  **NOT YET** (B1 to B7, C1 to C16), ledger line 812 of
  `~/.local/share/ferrix/cert-consultant/reviews.md`, 2026-10-13. It accepted
  the direction.
* Revision 2 (2ae2d74f1) folded in B1 to B7 and C1 to C16 and added
  `tools/common/gen/microkernel-surface.py`, which reproduces the
  consultant's surface and orphan figures. Second round: **OK IF** R1 to R8,
  ledger line 837.
* Revision 3 (this text) folds in R1 to R8: nothing of the shared region
  reachable from restricted mode (K1), two handle tables (K11), the native
  loader out (K15), `fork`/`exec`/`ptrace` on K2, what the kernel hands
  devmgr and `linuxd` (§5), the restricted row priced (§7), the corrections,
  and the orphan step's control and scope (§6.2).
* Third round: **OK IF** S1 to S4 (text fixes, no further round), ledger
  line 847. Revision 4 folds in S1 (the K2 row's columns), S2 (init's
  `commands` input), S3 (the audit log's reader is the Linux partition;
  `linuxd`'s two handle moves) and S4 (the warm compile's call count). The
  consultant who reviews this document's landing on `main` checks S1 to S4
  against the diff. A note for K1's own review: under Q5 (ii), the restricted
  and shared roots of one partition must count as one domain in
  `speculation::entered_space`, which is keyed on the root, or (ii) pays
  (i)'s barrier.
* Revision 5 (this text): the customer's answers of 2026-10-13 (§11), and
  what maximum certification adds (§6.5, K16, the static schedule in K9, the
  V1, T1, F1 and F2 streams, the points). Sent to the consultant for review.
* Fourth round (revisions 4 and 5): **OK IF** P1 to P9, ledger line 858.
  Revision 6 (this text) folds them in with the customer's answers to P2,
  P4, P5(1) and P6: global pages and ring-0 Linux calls out of §7's means
  (P1); both builds gated, (i) the reference and the evidence, the stop rule
  on the PCID host (P2); the customer's words quoted verbatim and the plan's
  readings apart (P3); the new targets from M7, today's four until then (P4);
  §6.5's clause table, DAL A as objectives, V2, EAL6's ADV_SPM.1, IEC 61508 and
  EN 50716 both SIL 4 (P5); T1 on AArch64 safety processors with interference
  channels (P6); DMA grants on ARMv7-A only to certified drivers (P7); K16's
  evidence (P8); V1, F1 and F2 defined (P9). **The review is still open**:
  sent for a fifth round.
* Fifth round (revision 6, a0349c819): **OK IF** X1 to X5, ledger line 869,
  no sixth round. Revision 7 (this text) folds them in: K14's kernel-held
  measurement (sealed image VMOs, executable mappings only from them, the
  process's digests, a grant checked against the certified list) and
  "DMA-capable" classified per platform, DMA controllers included (X1);
  ARMv7-A's two remaining reductions, no ASR-1 backstop and no timing claim
  (X2); the certified build failing if it misses 2x, as the customer's
  answer read (X3); the duplicated heading, one verbatim quote, K16's
  ISO 26262 grade (X4); M0 owning the clause check (X5). To be checked
  against the diff by the consultant who reviews the docs landing.
* Sixth round (revision 7): **OK**, no conditions, ledger line 886, with
  the consultant's answers to Q6, Q11, Q12 and Q14. Revision 8 (this text)
  writes in the customer's answers to them (§11), the partition manager
  (§5, §6.3), the core layer (§2.1), SIL 4 first and the claim (§6.5), the
  proof tools and providers and the safety processor and board from the
  research of 2026-10-13 (§6.5), nazuna as the host with SVM ASIDs rejected
  and seL4's methods (§7), and three new questions (§11 Q16 to Q18).
* Seventh round (revision 8, fe3aad1fb): **OK IF** Y1 to Y8, ledger line
  892. Revision 9 (this text) folds them in: K1's four rules for lazy vector
  state and the fastpath's rule (Y1, Y2, for K1's own review); the frozen
  baseline and the under-400 ns round-trip target (Y3); Q16 posed in full
  with the consultant's recommended option, seL4 described accurately, the
  AArch64 note (Y4); the claim as SC 4 under 61508-3 Annex D, the usage
  rule narrowed, ARMv7-A outside the first assessment (Y5); the TOE and the
  element stated, the generator's tool class (Y6); the toolchain's
  consequences (Y7); the research in M0's check (Y8). To be checked against
  the diff.
* Eighth round (revision 9): **OK IF** Z1, ledger line 902; with Z1 the
  design review of the plan itself is complete. Revision 10 (this text)
  folds in Z1 (x86-64 outside the first assessment with ARMv7-A) and adds
  the customer's two new requests of 2026-10-13: programs with parts at
  different levels (§2.5, K17) and build profiles (§12, Q19, Q20). Sent to
  the consultant for review of the additions.
* Ninth round (revision 10, bdc7fa93d): **OK IF** Z2 to Z9, ledger line
  903; Z1 met. Revision 11 (this text) folds them in: K17's further rules,
  the communication faults split between kernel and reader, waiting and
  budgets, timing channels, a stage for K17 (Z2); the buffer's four
  conditions and channel messages preferred (Z3); `fast`'s own heap
  justification, `edf` as stage 14's HardRt, `fast`'s timing claim (Z4); the
  conditions for two certified profiles (Z5); the boot line from `cfg!` and
  the image hash tied to the run (Z6); `fs_in_kernel` `desktop`-only (Z7);
  the profile rule holding `personality=kernel` out (Z8); the fast path's
  facts, its decision cited at `OPAQUE-KERNEL.md` §9.7 (the customer's calls
  of 2026-10-02, which do make it off in the certified configuration), and
  M0 turning the boot option into a `cfg` (Z9). To be checked against the
  diff.
* Diff check of revision 11: **OK IF** Z10, ledger line 913 (the
  consultant also corrected its line 903: the customer's 2026-10-02 call on
  the fast path exists). Revision 12 (this text) takes the customer's
  answers: three profiles, `desktop` a hybrid kernel, the fast path a
  build flag under its 2026-10-02 rule (Z10); the flags are defined in
  `docs/BUILD-FLAGS.md`, sent for design review.
* `BUILD-FLAGS.md`'s design review: **OK IF** BF1 to BF9, ledger line 914,
  folded in (BF9 here: `fast`'s row). The interim `present` profile keeps
  today's item its claim until the flip. Diff check OK IF BF10 (ledger 925), folded in;
  M0's code may start.
* The customer delegated Q16 to Q18 to the consultant; its decisions,
  ledger 926, are in §11 and `BUILD-FLAGS.md` §3 (revision 13, this text).
  `max`'s restricted row is 900 ns, failing above 990 (§7).
* Revision 14 (16aa1fd38): the customer's 1.5x-seL4 limit for `max` (660
  ns) and a `hardened` rule without the per-call IBPB. Review, ledger 941:
  **OK IF** HR1 to HR7, `hardened` refused (SRSO user to user on Zen 5).
  Revision 15 (this text) takes the rule the consultant accepted: an IBPB
  on every restricted exit, none on entry, about 630 to 640 ns on nazuna.
* K1 and K11's design review: **OK IF** I1 to I9, N1 to N15, ledger 5806
  (`docs/microkernel/K1.md`, `docs/microkernel/K11.md`, on `feature/mk-restricted`; since: both designs and their code are on `develop`, cb2672199, 2026-11-04).
* Each K-row still needs its own design review before code. This plan
  approves no code. The reviews are internal, not independent verification
  (F-27).

## Sources (research of 2026-10-13)

Read on 2026-10-13; each is the source of a figure or claim in §6.5 or §7.

* **Ferrocene**: [ferrocene.dev](https://ferrocene.dev/) (qualifications),
  [26.05.0](https://ferrous-systems.com/blog/ferrocene-26-05-0/) (Rust 1.95),
  [targets of 26.05](https://github.com/ferrocene/ferrocene/blob/release/1.95/ferrocene/doc/user-manual/src/targets/index.rst), [pricing](https://ferrocene.dev/pricing/).
* **Verus**: [repository](https://github.com/verus-lang/verus),
  [toolchain pin](https://raw.githubusercontent.com/verus-lang/verus/main/rust-toolchain.toml),
  [supported features](https://verus-lang.github.io/verus/guide/features.html);
  **Atmosphere** (SOSP 2025): [paper](https://mars-research.github.io/doc/2025-sosp-atmo.pdf).
* **seL4**: [proof effort](https://trustworthy.systems/projects/OLD/l4.verified/numbers),
  [AArch64 security proofs](https://sel4.discourse.group/t/sel4-security-proofs-now-complete-on-aarch64/1074),
  [certification](https://sel4.systems/Verification/certification.html).
* **Proofcraft**: [proofcraft.systems](https://proofcraft.systems/);
  **Kansas State / Collins (HAMR, DO-333)**: [seL4 Summit 2025](https://sel4.systems/Summit/2025/abstracts2025.html);
  **CertiK on Asterinas**: [LWN](https://lwn.net/Articles/1022920/).
* **AWS Nitro Isolation Engine and AutoCorrode**:
  [Amazon Science](https://www.amazon.science/blog/ec2s-formally-verified-isolation-engine-provides-mathematical-assurance-of-virtual-machine-isolation),
  [AutoCorrode](https://github.com/awslabs/AutoCorrode).
* **CC:2022 ADV_SPM.1 covers the entire TSF**:
  [JIL interpretation](https://www.ipa.go.jp/en/security/jisec/g6ovkg00000067p3-att/5_JIL-SPM-Interpretation-v1.0.pdf); the primary texts, [CC:2022 Part 3](https://www.commoncriteriaportal.org/files/ccfiles/CC2022PART3R1.pdf) and [Part 5](https://www.commoncriteriaportal.org/files/ccfiles/CC2022PART5R1.pdf).
* **DO-330 Criterion 3, TQL-5**:
  [LDRA briefing](https://ldra.com/wp-content/uploads/ldra/DO-330-Test-Tool-Qualification-Technical-Briefing-v2.0.pdf).
* **Cortex-A78AE Lock-mode** (CEMODE, MPIDR_EL1.MT, no MPAM): Arm's
  [TRM 101779_0002_07](https://documentation-service.arm.com/static/62502fb164e3265f7c90b120);
  hybrid mode's rating: Arm's [Cortex-A78AE page](https://www.arm.com/products/silicon-ip-cpu/cortex-a/cortex-a78ae); L3 partitioning: the [DSU-AE TRM](https://documentation-service.arm.com/static/5f73673b1b758617cd959dbc).
* **AMD Versal AI Edge Gen 2 / VEK385**:
  [UG1304](https://docs.amd.com/r/en-US/ug1304-versal-acap-ssdg/Key-Hardware-Components),
  [TRM AM026](https://docs.amd.com/r/en-US/am026-versal-ai-edge-prime-gen2-trm),
  [board](https://www.amd.com/en/products/adaptive-socs-and-fpgas/evaluation-boards/vek385.html),
  [TF-A](https://trustedfirmware-a.readthedocs.io/en/latest/plat/amd-versal2.html); lock-step: Bootgen's partition attributes and the PLM's `xloader_plat.c` (embeddedsw `xlnx_rel_v2026.1`).
* **NVIDIA Orin Lock-mode**:
  [Jetson adaptation guide](https://docs.nvidia.com/jetson/archives/r35.2.1/DeveloperGuide/_sources/text/HR/JetsonModuleAdaptationAndBringUp/JetsonAgxOrinSeries.rst.txt);
  **NXP S32G without an SMMU**: [NXP community](https://community.nxp.com/t5/S32G/S32G274A-SMMU-Support-and-Configuration/m-p/2230972).

Not verified and to be confirmed before relying on them: that AMD's APU
lock-step is Arm's Lock-mode rather than Hybrid; AMD's ASIL D status for the
Versal Gen 2 APU (one ADAS brief says "certified", the Gen 2 briefs say
"targeted" and cite pre-silicon targets; no certificate found); whether a
Versal Gen 2 safety manual is in the Functional Safety Lounge; the silicon's
GIC ITS; Verus's 700 lines of axioms; µRust's lack of traits and dynamic
dispatch; Orin's SMMUv2 and ASIL B rating; the S32G's lack of an SMMU;
whether Cortex-A720AE and Neoverse V3AE lack SMT; ProvenCore's EAL7
certificate; Tensor G2's logical CPU numbering. The full check is
`docs/microkernel/RESEARCH-CHECK.md` (M0, 2026-10-13: 56 claims, 42
confirmed, 9 corrected, 5 unverified).
