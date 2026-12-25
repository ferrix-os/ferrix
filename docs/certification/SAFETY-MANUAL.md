# Safety manual

The certified item in [ITEM.md](ITEM.md) is developed as a **safety element out
of context**: a component with no application of its own, certified against
*assumed* safety requirements and shipped with the conditions an integrator
must discharge to use the result.

This is how a general-purpose kernel is certified at all. QNX, PikeOS and
VxWorks 653 all ship a manual of this shape, because none of them knows what
their customers are building either. Every standard has a name for the route:

| Standard | Name |
|---|---|
| ISO 26262 | Safety Element out of Context (Part 10) |
| EN 50716 / EN 50128 | Generic software, with exported application conditions |
| DO-178C | Reusable Software Component (§12.1.4, FAA AC 20-148) |
| IEC 61508 | Certified element with a safety manual |
| IEC 62304 | Supplied component evidence; the device manufacturer still owns §7 |

**The obligation is not removed, it is relocated.** A system hazard analysis
still has to happen. It happens at the integrator, and this item's certificate
— were one ever issued — would be valid only inside the assumptions in §4.

---

## 1. What the element is

| | |
|---|---|
| Element | Ferrix certified item, `core` + `item` rings |
| Size | 79,079 lines of product code: 64,788 in the kernel, 56,644 of it in `core`, and 14,291 in the two btrfs crates ([ITEM.md](ITEM.md) §2, 2026-10-02) |
| Scope | memory protection, scheduling, capability objects, trap and syscall entry, IOMMU, SMP, device enumeration; since 2026-10-02 the btrfs reader and write path (`ferrix-btrfs`, `ferrix-btrfs-write`) |
| Not in scope | VFS, the btrfs glue on it (`ferrix-btrfs-vfs`, `src/kernel/extensions/personality/linux/fs/btrfs*.rs`), network stack, Linux personality, ring-3 drivers — 64,036 lines of uncertified load in the kernel |
| Reference configuration | x86-64, AArch64, ARMv7-A; release profile; rustc 1.99.1; zero Cargo features; built `--mitigations on`, the default |

The boundary is enforced on every build by `tools/common/check/check-item-boundary.py`, so
what this manual describes and what ships cannot drift apart silently. The
manual's own claims are held the same way: every requirement and failure mode
below names its evidence in `tools/common/data/safety-requirements.json`, and
`tools/common/check/check-safety-requirements.py` fails the build when a citation stops
resolving or when the manual and the register disagree about which ids exist.
It caught a wrong citation the first time it ran.

---

## 2. Assumed safety requirements

What the element assumes a safety application will need of an isolation kernel.
These are *assumed*, not derived — that is what out-of-context means. An
integrator whose system needs something else must say so (§4, AoU-1).

| Id | Assumed requirement | Implemented by | Evidence |
|---|---|---|---|
| ASR-1 | A partition shall not read or write memory belonging to another partition or to the element. | per-process page tables, `user/space.rs` | `spaces` check on every boot; SMEP+SMAP (x86-64), PAN (AArch64) |
| ASR-2 | No mapping shall be simultaneously writable and executable. | map-time enforcement; for a mapping made by handle (K2, `docs/microkernel/K2.md`), refused at decoding and again under the space's lock | every boot sweeps all mappings: *1,874 swept, 387 executable, none writable*; stage 9's `space` line sweeps every user root it mapped by handle. **Per mapping, not per frame**: two handles to one VMO, one kept with `WRITE` and one made `EXECUTE` by `vmo_executable`, give a writable and an executable view of the same frames, which no native program could have before K2. K14's seal closes that for certified items; until then it is a residual (VA, T.MEMORY path 9) |
| ASR-3 | A partition shall reach a resource only through a capability it holds. | `object/`, handle tables | `object/check.rs`, 135 refusal assertions |
| ASR-4 | A device shall not access memory outside the region its driver was granted, and, where the machine's interrupts are isolated, shall raise only the interrupt vectors minted for it (H.DMA.9). | VT-d, SMMUv3; VT-d interrupt remapping | *12 PCI functions behind one unit on x86-64, two of them below PCIe root ports, 0 bypassing, 0 unresolved; a function whose DMA arrives under a bridge's alias gets no domain, never one of its own (L.iommu.45, L.iommu.46); on x86-64 a forged compatibility-format message and one naming another device's entry refused, the console's line delivered only through its entry (checks R1 to R5, L.x86_64.129, L.x86_64.130); not claimed on AArch64 under GICv2m nor on ARMv7-A* |
| ASR-5 | Memory released by one partition shall not be readable by the next. | `mm::zero_frame` on allocation | called at three sites in `user/vmo.rs` |
| ASR-6 | On detecting an inconsistent internal state, the element shall enter its safe state rather than continue. | `panic.rs` with a catalogued explanation | `check-panic-audit.py`; the safe state is defined in §3 |
| ASR-7 | Data supplied by a partition shall be validated before use. | `syscall/uaccess.rs` | 427 refusal assertions in `syscall/check.rs` |
| ASR-8 | Admission of a real-time workload shall be refused when the set is unschedulable. | EDF with CBS admission | **partially met** — see AoU-4 |
| ASR-9 | Data the element has stored on a volume shall be returned as it was stored or refused with an error, never returned altered, and what a commit has reported durable shall survive a loss of power. | the btrfs crates: checksums on every node and data sector, copy-on-write, a flush before the superblock | host tests of both crates, with 100 power cuts rebuilt from a device's record of its writes — see AoU-15, AoU-16 |

ASR-1 to ASR-7 are met on the reference configuration, with the architecture
exceptions in §4. **ASR-8 is partially met** and is the one an integrator must
read most carefully. **ASR-9 is met at the btrfs crates' interface**,
`Volume` and `WriteVolume`, for a single-device volume of `SINGLE` or `DUP`
chunks with CRC-32C checksums, under AoU-15 and AoU-16. *Altered* means
changed by accident -- a flipped bit, a torn or misdirected write, a stale
block: CRC-32C is not a cryptographic check, and a volume written by an
attacker can carry checksums that match (AoU-15). When a program's write
becomes a commit is the VFS's choice, which is load (AoU-3): ASR-9 promises
what `WriteVolume::commit` and `commit_log` keep, not what `fsync` through a
mount does.

### Why the element uses `unsafe`

A kernel cannot be written without `unsafe`: storing to a page table or a
device register is the program. So every `unsafe` block, `unsafe impl` and
`unsafe fn` in the element says which of the obligations below it discharges,
and through it which requirement, failure mode or assumption of use above it
serves (finding F-26). The set is closed and was derived from what the
element's unsafe sites do, not written first: a site that fits none of them is
a reason to look at the site before it is a reason to add an id.

The id opens the site's `SAFETY:` comment, `// SAFETY: (DEVICE) ...`, or an
`unsafe fn`'s `# Safety` section, `/// (TRANSLATE) The caller ...`.
`tools/common/check/check-unsafe-audit.py` refuses an id that is not in this table
and holds the untagged remainder to a baseline that may only shrink; this table
and `unsafe_obligations` in `tools/common/data/safety-requirements.json` are held
to each other by `check-safety-requirements.py`.

| Id | Obligation | What it covers | Serves |
|---|---|---|---|
| `(TRANSLATE)` | address translation | installing or removing a translation root, TLB invalidation, dropping the identity map, a page-table descriptor read or written in its frame | ASR-1, ASR-2, FM-1, FM-2 |
| `(PROTECT)` | protection and speculation controls | SMEP, SMAP, UMIP, PAN, the user-access window; speculation-control registers, predictor and buffer flushes, return-stack filling, SSBS | ASR-1, FM-1, AoU-11 |
| `(USER-COPY)` | a partition's memory | a system call's copy to or from a partition, through the frame its own tables name, with its space's lock held (V-01) | ASR-1, ASR-7, FM-1 |
| `(FRAME)` | frame contents through the direct map | a memory object's pages; a frame cleared before it is handed out; a copy-on-write copy; a start block or trampoline another processor starts from | ASR-1, ASR-5, FM-1, FM-5 |
| `(DMA)` | memory a device reads or writes | IOMMU tables and queues, interrupt translation tables, virtqueue rings and buffers, a pinned or quarantined frame | ASR-4, FM-4, AoU-12 |
| `(DEVICE)` | device registers | a register window or I/O port of a device the element drives itself -- console, timer, interrupt controller, IOMMU unit, framebuffer -- claimed by it alone | ASR-4, ASR-6, FM-4, FM-6 |
| `(CONTEXT)` | execution context | preparing and switching kernel stacks; saving and restoring a program's registers, floating-point, thread-pointer, segment and TLS state; entering and resuming user mode, a signal frame included | ASR-1, FM-1, FM-9 |
| `(ENTRY)` | trap and system-call entry | the GDT, IDT and TSS, the vector base, the system-call registers, the privilege and interrupt stacks | ASR-6, ASR-7, FM-6, FM-9 |
| `(SYSREG)` | processor registers | the running processor's own state that is neither translation nor protection: interrupt masks, barriers, cache maintenance, idle hints, identification, counter, timer, debug and scratch registers, the interrupt controller's CPU interface | ASR-6, FM-6 |
| `(FIRMWARE)` | firmware and platform calls | PSCI and SMCCC through `hvc` or `smc` -- power, reset, starting a processor, workarounds, the TRNG -- a reset port, the triple fault, the emulator's exit port | ASR-6, AoU-2 |
| `(SHARED)` | shared kernel state | an `UnsafeCell`, raw pointer or `Sync` claim whose exclusion or lifetime is argued: single-threaded early boot, masked interrupts, a lock taken or released by hand, a processor's own record, a `'static` published once, the interrupt and preemption controls the locks rest on | ASR-6, FM-6 |
| `(KMEM)` | kernel memory ownership | the global allocator and the heap's pages, the page array, vmap buffers, kernel stacks and their release, a box taken back from a raw pointer, the loader's memory given back | FM-6, FM-7, FM-9 |
| `(BOOT-DATA)` | what the loader and the image hand over | the boot information, the ACPI tables and the device tree, the kernel's own text, the vDSO's bytes | AoU-8, FM-6 |
| `(PROBE)` | deliberate faults in self-checks | a breakpoint, a debug-register trap, a write that must fault and be mapped on demand, an access through a space under test | ASR-1, ASR-6 |
| `(LINK)` | link-time hooks | a call the core declares in an `unsafe extern "Rust"` block and the composition root defines as one forwarding call, its type tied to one alias on both sides; `check-item-boundary.py` holds both ends to `composition_root.hooks` | ASR-6, FM-6 |

Measured 2026-09-27: all 663 of the element's unsafe sites carry an id -- 123
`CONTEXT`, 118 `SYSREG`, 87 `SHARED`, 66 `ENTRY`, 60 `TRANSLATE`, 55 `DEVICE`,
29 `FIRMWARE`, 29 `PROTECT`, 28 `KMEM`, 24 `FRAME`, 22 `PROBE`, 11 `DMA`, 7
`BOOT-DATA`, 4 `USER-COPY` -- and the gate prints the current counts on every
run.

The obligation says what a site must get right, not that it does: the prose
after the id is the argument, and a reviewer reads it. What the id adds is
the direction an assessor needs -- from a requirement to every site whose
soundness it rests on, `grep 'SAFETY: (TRANSLATE)'` -- which the prose alone
could not give.

---

## 3. Safe state

**The element's safe state is a halted processor with a diagnostic on the
serial console and, where firmware left a framebuffer, on the screen.**

It is entered on any detected internal inconsistency: a failed boot self-check,
a failed invariant, an allocation failure at bring-up or in the uncertified
load (§4, AoU-5), or an unhandled kernel fault. The report names the condition
and carries a catalogued explanation.

One class of hardware error does not enter it (H.FAIL.8, AoU-36): on x86-64,
a machine check whose records leave the kernel's own state intact -- a
corrected error, an uncorrected one nothing has consumed, or one a ring-3
program consumed -- is logged, the frame is retired, and the program is
ended or signalled; so is one a system call's copy of a program's memory
consumed at the copy's one recoverable instruction, whose call then fails
(H.FAIL.10); every other machine check halts as before.

**AoU-2 below is the obligation this creates.** A halt is only a *safe* state in
a system where stopping is safe. In a system where the controlled process must
keep being controlled — a moving train, an infusion in progress — the
integrator must provide an external mechanism: a watchdog, a hardware
interlock, a redundant channel. The element does not fail over, does not
restart itself, and does not degrade gracefully.

---

## 4. Assumptions of use

Every one of these is an obligation on the integrator. A certificate over this
element would be void outside them.

### AoU-1 — the system hazard analysis is the integrator's
The element assumes the requirements in §2. The integrator shall perform the
system-level hazard analysis (ISO 14971, EN 50126, ARP4761 as applicable),
apportion safety requirements to software, and **verify that the apportioned
requirements are a subset of §2**. Where they are not, the element does not
cover the difference.

### AoU-2 — halt must be safe, or be made safe
See §3. The integrator shall ensure that a halted processor is a safe outcome
in the system, or provide external means to reach a safe outcome from it.

### AoU-3 — the uncertified load is untrusted
The VFS, the network stack, the Linux personality and all ring-3 drivers are
outside the element and carry no assurance claim. So is the btrfs glue the
VFS calls -- `ferrix-btrfs-vfs` and `src/kernel/extensions/personality/linux/fs/btrfs*.rs`, its page
cache, its commit interval and when an `fsync` commits -- though the btrfs
reader and write path beneath it are in the element since 2026-10-02 (ASR-9).
The integrator shall not place a safety function in the load, and shall treat
its output as untrusted input. The element's own enforcement is what bounds
their failure.

### AoU-4 — no worst-case execution time is provided
The element provides admission control, partitioned scheduling, bounded
critical sections on the real-time path and interrupts that cannot steal
unaccounted time. It does **not** provide a certified WCET, and
`docs/ARCHITECTURE.md` §5 is explicit that no OS which also hosts a compiler
can. An integrator whose safety requirement depends on a proven response time
shall establish it by measurement on their own configuration and workload, and
shall treat ASR-8 as unmet until they have. (Finding F-24.) Nor does it
yet bound how long one job can keep a woken task of another job off every
processor: a task waiting for a kernel spin lock waits with preemption off,
so a multi-threaded program contending one of its own locks held the
N150's every core from every other program for 1 to 3 s, and a forking
1 GiB process kept QEMU's processors off for minutes (finding F-95, open;
[MEMORY-AND-TIMING.md](MEMORY-AND-TIMING.md) §2.2y).

### AoU-5 — the heap is not bounded per partition, and exhaustion outside the element is fatal

*Amended by K16 (`docs/microkernel/K16.md`), for a build of `kernel_memory=retyped` only, which no claim's profile builds yet:* after the seal no shared heap serves anyone; a job allocates on its own promise, and exhaustion is that job's `ENOMEM`. Dynamic objects remain, per job: `max`'s stated, justified deviation (customer, 2026-11-04). Page tables, stacks and IOMMU tables are not sealed. For every other build this AoU stands as written:
The element allocates dynamically, and reports allocation failure at every
site in its own source. A native call answers `NO_MEMORY`, a Linux call
`ENOMEM` (`EAGAIN` from `madvise`), and the element carries on. The btrfs
crates do the same since 2026-10-02 (`H.STORE.7`): a refusal in the write
path answers `ENOMEM` and aborts the transaction it was in, so a mount that
partitions share reloads read-only at its last commit and every partition's
uncommitted writes to it go. Integrate accordingly: limit every job that
writes to a shared btrfs mount, or give each partition its own
(VULNERABILITY-ANALYSIS.md, T.EXHAUST path 6).
`tools/common/check/check-fallible-alloc.py` fails the build on an allocation that does
not report failure, and every boot proves the handling by failing allocations
under the native calls ([MEMORY-AND-TIMING.md](MEMORY-AND-TIMING.md) §1). Two
cases still reach the safe state of §3. An allocation failure during bring-up,
before the first program runs, stops the element with FX-0007. One in the
uncertified load after boot, whose allocations are not fallible and which
shares the element's heap, stops it with FX-0008 -- including the load code
two native calls run, `process_create` and `process_start`, to make a
process and its first thread (MEMORY-AND-TIMING.md §1.3 lists it).
Since 2026-10-13 the element keeps a watermark of frames that a program's
memory and page tables cannot take (`H.QUOTA.13`), so a program in no
limited job that runs the machine out of memory is refused and the element
carries on, unless the load's heap-borne demand uses up the watermark's
frames as well, which still stops it with FX-0008; the job limits below
remain the integrator's to set. Job limits did not cover one case before
2026-10-27 (F-97): opening `/proc/<pid>/maps` rendered its text into one
buffer, charged only after the render, and a request past the heap's 4 MiB
block stopped the element with FX-0008 whatever the limits and however much
memory was free. Its text is now kept in page-sized blocks charged before
each is taken, and an open over the limit answers `ENOMEM`; the other
generated files that still render into one buffer are F-98's.
Since K12a a job may also hold a
reservation (`H.QUOTA.15` to 17, `docs/microkernel/K12.md`): frames for its
programs' memory and page tables that no other job, and none of the
element's own allocations, may take. A certified partition's job is to be
reserved for, by whoever holds the `RESERVE` right, before QM jobs have taken
the frames, since only frames free at that moment are promised. Since K12b
the reservation covers the kernel objects its programs make too, on pages
drawn from it alone; objects it gives away stay on its pages until freed,
which the partition's own design bounds.
A frame retired for a hardware error while drawn, or while free, costs the promise
that frame: at most the retired set's capacity, 256 frames, is the machine's lost
memory, and a holder within its size may then be refused (ledger 5841 R1).

A process's memory is given back before its end can be seen (F-91): its
release, in the load, unmaps its user half before a parent's `wait4` or a
handle's `TERMINATED` can tell of it, so a parent in the same limited job is
not refused at the limit its ended child filled. The scoped kill
(`H.QUOTA.6`) leans on that, and stage 13's OOM check is its evidence.

Since 2026-09-26 the element bounds what a partition's programs hold, when
the partition is a job with limits set: the frames of their memory and their
page tables, the kernel heap the Linux personality holds for them (counted
against the same memory limit since F-37), the native objects they make and
their tasks, each refused at its limit while the other partitions go on
(F-35, F-37, `FRU_RSA.1`). It does not bound its own working set, kernel
memory held once per task beyond what the task limit implies, nor a few
machine-wide tables with fixed bounds of their own (V-05, low). The
integrator shall put each partition in a job of its own, with memory,
object and task limits whose sum -- heap and frames together, with the
per-task kernel stacks the task limits imply -- the machine can hold, shall
provision the heap so that exhaustion does not occur in
normal operation, and shall treat FX-0007 and FX-0008 as transitions to the
safe state. An application that runs on the element shall handle `NO_MEMORY`
and `ENOMEM` as an outcome of any call that allocates, and of a job at its
limit, not as an impossibility. (Finding F-23, closed for the element's own
allocations; F-35; F-37; V-05.)

### AoU-6 — ARMv7-A carries reduced claims
On ARMv7-A the element provides **no ASR-4** (the reference board has no IOMMU)
and no hardware backstop for ASR-1 (PAN is an ARMv8.1 feature; the Cortex-A7 is
ARMv7-A, so the software bound check in `uaccess` is the only barrier). An
integrator requiring either on that architecture shall not use it.

### AoU-7 — no authentication, and an audit of the element's own decisions only
The element provides no identification or authentication; POSIX credentials
live in the uncertified load. It records its own security decisions
([AUDIT.md](AUDIT.md)) against its processes and jobs, not people, and keeps
them only where its reader, pid 1, writes them. An integrator needing
authentication, or an audit of what people did, shall provide it above the
element. (Finding F-21b.)

### AoU-8 — the configuration is the one in §1
The claims hold for the reference configuration and no other. Changing the
toolchain, enabling a Cargo feature, building with `--mitigations off` (which takes every speed-trade defence out, not
Zenbleed's and GDS's covers),
booting with `ferrix.devmgr=init` (AoU-13), `ferrix.efifb` (AoU-31) or
`ferrix.vtd=off` or `ferrix.amdvi=off` or `ferrix.unisolated`, or moving a
file between rings changes what is claimed. `ferrix.unisolated` lets devmgr
start the drivers of bus masters that are not isolated -- their DMA not
translated, or (but on AArch64) their interrupts not isolated -- each said on
an `UNISOLATED` line, after the kernel's stage 10 line and the audit
record's `Unisolated` 1; such a driver is trusted with all of memory
(`L.device.58`, `L.device.59`, `docs/DMA-GATE.md`). No certified profile
permits it. Every ARMv7-A image carries it, ARMv7-A being outside the claim
until an SMMU is driven there (the customer's G4, CLAIM.md). With every
unit left alone, `ferrix.vtd=off` and `ferrix.amdvi=off` leave no bus master
isolated, so devmgr starts no driver, and the kernel starts none itself
(`L.device.95`): a recovery boot carries
`ferrix.unisolated` as well (ledger 4153 (3)). `ferrix.amdvi=off` does to every AMD-Vi unit what
`ferrix.vtd=off` does to VT-d's, and its boot line says it was taken
(`L.iommu.98`). `ferrix.vtd=off` leaves every VT-d unit alone, so
no DMA is translated and no interrupt remapped and the isolated-interrupts
mark is refused: it is for recovering a machine whose units break its boot,
never an evaluated configuration; the boot line and the audit record's
`Vtd` 0 say it was taken (`L.iommu.71`). The boundary gate makes
the last of these visible, and the boot log says which build it is — *"speculation
defences off: built with --mitigations off"* — so the third is visible on the
running system; the first two are the integrator's to control.

### AoU-9 — no independent assessment has been performed
No accredited laboratory, notified body or independent assessor has examined
this element. Every analysis in `docs/certification` was produced by the same
process that wrote the code. **This is the assumption most likely to be
unacceptable to an integrator**, and it is stated first among the residuals for
that reason. (Finding F-27.)

### AoU-10 — no field history
The element has no operational history. Proven-in-use and prior-use credit
(IEC 61508 route 2s, EN 50716's equivalent) are unavailable. (Finding F-30.)

### AoU-11 — the processor is one the side-channel defences cover
ASR-1's separation holds against speculative reads only on a processor that
offers what [SPECULATION.md](SPECULATION.md) builds on, and the element cannot
supply what the processor lacks. The integrator shall run the element, built
`--mitigations on`, only on processors whose boot log lines
`cpu      speculation exposure:` (on AArch64, one for each kind of core the
machine has) name nothing **NOT covered** and nothing **EXPOSED** — which on x86-64 means an IBRS form (enhanced, automatic, or
always-on), `IBPB`, `SSBD` unless the part says `SSB_NO`, a part not
affected by Meltdown, `MD_CLEAR` on a part MDS affects, `RFDS_CLEAR` on one
RFDS affects, `BHI_DIS_S` or the branch-history loop on one BHI affects
(the first line names MDS, RFDS and BHI each, the second ITS, MMIO stale
data, SRBDS, TAA, Retbleed, SRSO, TSA and VMSCAPE, any of which NOT covered
excludes the part; SPECULATION.md §3), and the vendor's current
microcode, since `VERW` clears the buffers and the register file only where
microcode says so; on AArch64, for every core, `CSV2`, a core Arm lists
as unaffected by Spectre v2 (Cortex-A35, A53, A55), or firmware implementing
SMCCC `ARCH_WORKAROUND_1`, `SSBS` or `ARCH_WORKAROUND_2`, and a core Arm lists as
unaffected by Meltdown or reporting `CSV3`; on ARMv7-A, a core Arm lists as
unaffected, or firmware that set `ACTLR.IBE` on one that is not. On an
MDS-affected x86-64 part the integrator shall disable SMT, in firmware or by
building `smt=off`, under which the boot line `smt      off:` must say the
siblings are parked by the kernel with `CR4.MCE` set, or that firmware runs
one thread per core. Partitions that
must not learn each other's cache access patterns shall not share a cache: no
cache is partitioned (V-06). QEMU's TCG, on which CI's gates and every Arm gate run, offers no
speculation controls and executes no speculation, so its log lines are not a
counter-example; the gate under KVM is where the controls are exercised.
On x86-64, in every build, `mitigations=off` included, the boot line `cpu      program
register state:` must not name Zenbleed or GDS as holding AVX back unless the integrator
accepts programs without AVX; and in a guest, whose verdict rests on the CPU model and
`IA32_ARCH_CAPABILITIES` the hypervisor presents, the integrator shall run
the element only on a host that mitigates Zenbleed and GDS itself, and the
hazards of the second exposure line the guest's model hides (SRSO, TSA,
Retbleed, ITS), and that sets `BHI_DIS_S` for the guest where it hides
`BHI_CTRL` on a part newer than Alder Lake
([SPECULATION.md](SPECULATION.md) §9).
For KASLR the integrator shall provide firmware offering `EFI_RNG_PROTOCOL`,
or on x86-64 a processor with `RDRAND`. The boot line `kaslr    image, direct
map and arena moved` must name one of the two, not the cycle counter. On
x86-64 the processor shall offer UMIP (`UMIP on`), without which `SIDT` reads
the image's slide. The integrator shall not rely on KASLR for separation: without
KPTI a program with a timer can locate the kernel, and no ASR rests on it; and
shall treat a program that can read the framebuffer the boot console drew on
as able to read the slide the log printed there -- under `ferrix.efifb` that
is `efifb`, which maps the framebuffer before it draws over the console's
lines (AoU-31). (Finding F-31.)

### AoU-12 — no device translates for itself
An unpin takes a page out of its device's domain and waits for the IOMMU's
invalidation to complete before the frame goes back (`object/pin.rs`), which
stops a device that asks the IOMMU on every access. A device with address
translation services (PCIe ATS) keeps translations of its own, which that
invalidation does not reach. The element never enables ATS: VT-d context
entries are written with `TT=00`, SMMUv3 stream table entries with `EATS=0`,
AMD-Vi device table entries with `I`=0 (no IOTLB, so a translated request
is refused) and every pass bit clear, and PCI enumeration switches off any ATS capability firmware left on, and
refuses to boot a function that keeps it on (`pci.rs`, `keep_ats_off`). The
integrator shall not enable ATS on any device, nor configure its IOMMU to
accept translated requests, nor add a device-TLB invalidation path without
the element's.

A dead driver's pins on a translated domain are not given back until its
device's next driver has reset it and been accepted; until then they stay
mapped, their frames held and charged to no job. For the Intel integrated
GPU (`00:02.0` under `ferrix.intelgpu`), whose display must not be reset,
"reset it" means that the next driver resets by its domain alone each
engine a predecessor left pointed at a status page (`RING_HWS_PGA` not 0),
never the GT (`GRDOM_FULL`) and never the function (FLR, which the kernel
refuses there, K4), and sends no HELLO if any such reset fails
(`docs/INTEL-GPU.md` §11.2); that is the driver's property, outside the
element. devmgr starts a driver that keeps dying at its start (before it is
up, or within 10 s of it) at most three times more -- two restarts, then one
on the device quiesced again -- and then quarantines the device: it starts
nothing on it again until an explicit bind, and none at all once the
device's restart budget is spent (`docs/DEVMGR.md` §4). So a device keeps at
most four drivers' pins that way, together never more than `2B` (below): a
later driver whose pin would pass it is refused `QUARANTINE_FULL`, and devmgr
counts that driver's death as one more failed start. A quarantined device
keeps those pages, mapped and charged to no job, until a reboot or an
explicit rebind whose driver is accepted. An explicit rebind
of a device whose drivers die before publishing keeps one more driver's pins
each time, up to the element's own bound: each device has a pin budget `B`
(`object/pin.rs`, `docs/NVIDIA.md` §12.2), 66560 pages (260 MiB, one driver's
worst case) unless devmgr sets another, and a new pin is refused with
`LIMIT_REACHED` when the device's live pins would pass `B`, and with
`QUARANTINE_FULL` when its quarantined, kept and live pages would pass `2B`.
The device then stops working until a driver of it is accepted or the element
restarts. Where a device's DMA is untranslated -- every device on ARMv7-A, and any
device behind a unit the element refused -- the same bound holds with the
same counts (finding F-59): a pin a live driver closes is given back at once,
since such a device reaches all of memory anyway and its driver is trusted
with it (degraded trusted mode, VULNERABILITY-ANALYSIS V-03), and a dead
driver's pins are quarantined, with nothing to unmap, until its device's
next driver is accepted. `kept` grows only from an unpin the domain refuses
and a pin that could not be quarantined, so attaches and restarts do not use
the budget up. Only devmgr holds `SET_LIMIT` on a device, and a budget raised above
the default counts against the element's ceiling of a quarter of RAM. The
integrator shall not rebind such a device in a loop, and shall treat
`QUARANTINE_FULL` as a device that has failed. (Findings F-38 and F-59; NVIDIA N0f.)

---


`vmo_pin`'s `PIN_BLOCKS` (ledger 5088) commits a pin's absent pages in
naturally aligned blocks where the frame allocator has them, and is best
effort: a pin with it is an ordinary pin, its pages wherever they ended
up. No driver may rely on getting a block -- the Intel driver reads its
pages' addresses and maps a large GPU page only where it finds one -- and
an integrator's driver that needs one run asks `PIN_CONTIGUOUS`, which
refuses rather than pin anything else.
### AoU-13 — the disk checks of stages 10 to 12 run only when the kernel starts devmgr
Under `ferrix.devmgr=init` pid 1 starts `devmgr` (`docs/INIT.md` §7.3), so
the kernel has no driver to read a disk through before pid 1 runs, and the
boot checks of stages 10 to 12 that do -- `devmgr`'s own REPORT at bring-up,
the block driver, btrfs read and btrfs write -- are not run; the kernel says
so on the console (*"left to pid 1: the disk checks of stages 10 to 12 are
the kernel path's"*). The evidence for those stages comes from boots with the
reference setting, `ferrix.devmgr=kernel`. The integrator shall use the
reference setting, or accept that a boot with `init` does not prove those
stages itself.

### AoU-14 — one speculation domain holds only programs that may read each other
A job made with `JOB_SPECULATION_DOMAIN` is one speculation domain
(`docs/OPAQUE-KERNEL.md` §9). Between two programs born in it, a switch
leaves out the predictor invalidation, so either program may read the
other's memory speculatively (VULNERABILITY-ANALYSIS V-07). ASR-1's
separation holds against speculative reads only *between* domains, and
between a domain and every program outside one, the default for every job.

The integrator shall place in one domain only programs that may read each
other's memory: a driver and the client it serves, two halves of one service.
MANAGE on a marked job is the authority to start programs in it, and the
integrator shall hand that right only to a program trusted to place others
there. A program that moves between jobs, or stops being dumpable (a set-id
`execve`, a change of credentials, `PR_SET_DUMPABLE`), leaves its domain for
good, so a privileged program is never in one by accident. Partitions of
different criticality shall not share a domain. A marking is recorded as a
`DOMAIN` audit event, which is how an assessor finds every domain on a
running system.

### AoU-15 — a volume is untrusted input, and only as authentic as its medium
The element parses a btrfs volume as hostile input in ring 0: whatever its
bytes, the reader and writer answer an error rather than read or write
outside a buffer, panic or loop without bound (`H.STORE.1`), and a block or
sector whose checksum is wrong, or a node whose address or generation is
not what its parent named, is refused or read from its other copy
(`L.btrfs.31`, `L.btrfs.32`, `L.btrfs.70`, `L.btrfs.84`); the node's level
and filesystem id are checked against its parent too, which no test
verifies yet. A damaged volume is not an internal
inconsistency: it is answered with an error, and a failed write turns the
mount read-only at its last commit, never the safe state of §3. Two limits
follow, and the integrator shall design for both. CRC-32C detects accident,
not intent: whoever can write the medium, or a ring-3 block driver
answering reads, can supply a volume whose checksums match and whose
contents are false. The integrator shall not rely on stored data for a
safety function unless the medium is protected against deliberate change by
means of its own, and shall treat an I/O error from the volume as an outcome
of any read. And only volumes the writer maintains are written: one device,
`SINGLE` or `DUP` chunks, CRC-32C, skinny metadata, the free-space tree,
`NO_HOLES`, no subvolumes, quotas or shared blocks; any other is read only,
or refused.

### AoU-16 — the storage device keeps its flush and FUA promises
ASR-9's half about power loss rests on one property of the device below the
element's `WriteDevice` interface: every write that returned before a flush
is durable when the flush returns, and a write with FUA is durable when it
returns. The commit writes its nodes, flushes, and only then writes the
superblock (`L.btrfs.13`, `H.STORE.3`). The superblock's own 4 KiB write is
assumed to land whole or not at all: one torn part-way fails its checksum, and
the volume is refused at mount, as Linux refuses it, though the mirror at
64 MiB is whole (`docs/BACKLOG.md`). A device, controller, emulator or host cache mode
that acknowledges a flush it has not done can make the superblock durable
before a node it names, and the volume may then not mount after a power cut.
The integrator shall use storage, and a virtual disk configuration, that
honours flush and FUA, and shall not run the element over a write cache
that is volatile and claims otherwise.

### AoU-19 — a driver of a non-maskable MSI function acknowledges before it drains
A PCI function with MSI and no per-vector mask bit is masked by turning MSI
off (`L.device.22`, `L.device.23`): what it raises meanwhile is dropped, not
held pending as an MSI-X entry's pending bit would hold it. The kernel masks
such a vector only past `STORM_BOUND` unacknowledged deliveries, before a
driver claims it, and when its holder lets go. A driver that drains its
device's interrupt status and only then acknowledges can miss an event raised
in between, and wait until the device's next message -- forever, for a
device that raises nothing more. The integrator shall use drivers that, for
such a function, acknowledge the `Interrupt` before draining the device's
status, and service the device as soon as they claim the interrupt. An
NVIDIA GPU's re-arm write, in particular, comes after the acknowledgement.

### AoU-21 — devmgr marks every device that runs firmware of its own
A device that runs firmware of its own -- a GPU running NVIDIA's GSP is the
first -- can raise any interrupt vector on a machine whose interrupts are
not isolated, whatever its driver does. The element refuses a device marked
for isolated interrupts its vectors and its pins there (`L.device.27`), and
the mark is set-once; it does not decide which devices need it. The
integrator shall use a `devmgr` whose match table marks, through
`device_set_limit`'s `DEVICE_LIMIT_ISOLATED_INTERRUPTS`, every device that
runs firmware of its own before its driver starts, and starts no driver for
one it could not mark; and shall accept that on a machine whose interrupts
are not isolated -- no VT-d interrupt remapping, a unit that lets
compatibility format through, a PCI function behind no unit, AArch64 under
GICv2m, ARMv7-A, and AArch64 behind a GICv3 ITS until that path sets the
bit -- such a device is not started. There is no boot option that
accepts the residual (the customer's decision, 2026-10-02). The element
remaps in xAPIC format only (`IRTA.EIME` = 0): on a platform that locks the
local APIC in x2APIC mode it stops the boot by name.

### AoU-22 — a driver writes no kernel-owned register or structure through a BAR
A driver writes its PCI function's configuration space only through
`device_config_write`, which makes a write only inside the function's
vendor-specific capabilities and refuses any other whole (`L.device.25`,
`L.device.26`). It cannot refuse what a driver writes through a BAR: some
devices mirror their own configuration space in a BAR -- NVIDIA GPUs at BAR0
+ 0x88000 (`NV_PCFG`) -- and virtio's `VIRTIO_PCI_CAP_PCI_CFG` is the reverse
path. Through such a mirror a driver can move a BAR, so the device decodes
an address range it was not given and may answer another device's driver's
accesses; rewrite its MSI message; or turn bus mastering on, which the IOMMU
still confines (H.DMA.1-3). The MSI-X table and its pending-bit array are
kernel-owned structures in a BAR too, withheld from every aperture -- except
for a function in the build's MSI-preferred list (`L.device.35`, today only
the Motorcomm YT6801), whose MSI-X the kernel holds disabled for good and
whose table page it grants: there this assumption extends to the device,
which shall ignore its MSI-X table while MSI-X Enable is clear, as PCIe
requires; a device that honoured its table anyway would send messages its
driver wrote. Enable reading 1 on such a function is refused as a breach
(`L.device.36`). The
integrator shall use drivers that write no kernel-owned register or
structure -- the command register, the BARs, the MSI and MSI-X
capabilities, the MSI-X table and pending-bit array -- through any BAR path:
for NVIDIA's driver, `nvrm`'s OS layer routes `NV_PCFG` writes to the
configuration window, where they are refused. The device's own firmware can
rewrite its configuration without the driver, so this rests on the device as
much as on the driver.

The element detects a breach rather than preventing it: at each accepted
`HELLO` and each quiesce `DeviceNode::verify_config` reads the command
register's decoding, bus-mastering and `INTx` bits, every assigned memory BAR,
and the MSI or MSI-X registers and table entries it programmed back against
what it made them, and on a mismatch turns bus mastering off and refuses the
node in one hold of the node's configuration lock -- after which no request,
a driver's pin or the kernel's own, turns bus mastering on again -- until the
element restarts (every call that needs `MANAGE` answers
`BAD_STATE`, the quiesce too, so devmgr starts no driver on it again), and
prints the register. What a breach does between two read-backs is not
detected.

### AoU-23 — every PCI function that needs interrupts is behind a unit that remaps
While any VT-d unit remaps interrupts, a PCI function no remapping unit
places as its own requester -- behind no unit, behind one that does not
remap, or below a PCIe-to-PCI bridge whose alias it shares -- gets no
message vector at all (`L.device.28`): its messages could not be told from
another function's, so it is refused rather than given a compatibility
vector that would undo the isolation. That is fail-closed for isolation and
an availability loss: its driver gets no interrupt. The boot names each such
function ("gets no message vector: no unit that remaps interrupts places it
as its own requester"). The integrator shall use a platform whose DMAR
places every function that needs interrupts behind a unit that remaps, as
its own requester, or accept that those functions run without interrupts.

### AoU-24 — the initramfs unpacker reads pid 1's inputs and creates none of them
Pid 1's program, its `sh -c` script and the list of commands come from the
boot initramfs, under `.ferrix/init/` (`L.init.2`, ITEM.md §2). The item takes
them from the archive itself, so which program runs as pid 1 does not depend
on the unpacker; what does is that no writable copy of them sits beside it in
a filesystem a program can open. `ferrix-vfs`'s `initramfs::unpack`, which is
in no ring of the item, creates nothing named `.ferrix` or beneath it in any
root it unpacks an archive into -- the tmpfs root and a persistent volume's
alike -- and `initramfs::init_entries` lists exactly those entries, parsed as
`unpack` parses every other. Its host test
(`pid_1s_inputs_are_read_from_the_archive_and_never_unpacked`) and two gate
controls, the unpacker made to create the entries on a tmpfs-root boot
(`test-shell`) and on a root-disk boot (`test-init`), are the evidence. The
integrator shall use `ferrix-vfs` as this tree builds it, or show the same of
the unpacker it uses.

### AoU-25 — a native program keeps no vector register live across a blocking native call (x86-64)
On x86-64, `channel_write_read`, `object_wait_one` and `port_wait` made with
`SYSCALL` destroy every vector register the System V AMD64 ABI makes
caller-saved, keeping `MXCSR` and the x87 control word (H.SCHED.12;
`ferrix_native_abi::nr`, *The vector-state contract*). A program resumed from
one finds those registers in their initial state, never another program's
values. The native runtime (`ferrix_rt`) declares the loss on its trap, so
code built on it keeps no value there; a program that issues these calls by
other means shall declare the same clobbers, or it loses the values it kept,
which harms only itself. No Linux call is affected.

### AoU-26 — a claimed configuration carries no driver update helper
`drvupdated` lets root put a new driver image on a device while the machine
runs (`docs/DEVMGR.md` §4.1). A driver is outside the element either way, and
a replaced one is held by the same IOMMU domain, quiesce and quarantine as
any other. But until the update's verification lands (D3: a signature
`devmgr` checks under a key fixed when the image is composed, and a
downgrade rule), an image put on a device after boot is not authenticated,
and the element's audit trail records the kill, the quiesce and the process
made, not which image ran. The integrator shall not put `drvupdated` in
`/lib/drivers` of any configuration a claim is made of. This tree carries it
only in `cargo xtask test-restart --update`'s images, and xtask refuses any
other image that does (`native::refuse_updater`; the certification
consultant's C1, 2026-10-07).

### AoU-51 — a claimed configuration carries no package manager
`pkg` (`docs/PACKAGES.md`, `docs/APPS.md` §7) lets root put new programs and
files on a running machine: from a repository, checked against a signed
index under a development key only, and from a local `.fxpkg` file, checked
against nothing but its own record. It cannot replace a file that is there,
but it can add one, and some places are read at every boot (`init` runs what
is in `/lib/ferrix/generators`). `pkg` is in no ring of the element, and
what it installs is not the configuration a claim is made of. The integrator
shall not put `/bin/pkg` in any configuration a claim is made of, and a row
taken after a `pkg` install is a development row, not evidence for a claim.
This tree carries it only in images of a profile whose image key `packages`
is `development` (fast and desktop, both at level `none`); `max` and
`present` say `absent`, and xtask refuses an image of theirs that holds it
(`initramfs::refuse_package_manager`; the certification consultant's ledger
12854 P1 and P2, 12855; the customer, 2026-12-25, for `max`). When M7 claims
sc2 for fast, its `packages` becomes `absent` with the claim: `held` allows
`development` at sc2 only as an unclaimed target (`docs/BUILD-FLAGS.md`
§3.1). An `absent` image leaves `/bin/pkg` out of what it writes, but does
not take away one an earlier development image put on the same persistent
disk, nor what that `pkg` installed there: the integrator shall not reuse a
development machine's disk for a configuration a claim is made of (ledger
12856 R3).

### AoU-27 — a program keeps no caller-saved VFP register live across a blocking native call (ARMv7-A)
On ARMv7-A, `channel_write_read`, `object_wait_one` and `port_wait` made with
`svc` -- by any program, native or Linux, since every program enters through
the one `svc` -- lose `d0`-`d7` and `d16`-`d31`, the VFP registers the AAPCS
makes caller-saved, and keep `d8`-`d15` and `FPSCR` (H.SCHED.12;
`ferrix_native_abi::nr`; `docs/OPAQUE-KERNEL.md` §9.14). A program resumed
from one finds zero there, never another program's values. A C program that
makes them through `syscall()` loses nothing it may keep across a call. The
native runtime declares no clobber, because a native program is built soft
float, where the compiler holds no value in a VFP register; it refuses to
build hard float until the clobbers are declared. The integrator shall build
native programs as `xtask` does, with no `-C target-feature` that enables VFP
code on the soft-float ABI; a program that keeps a caller-saved VFP value
across one of these calls by other means loses it, which harms only itself.
AArch64 keeps the whole state.

### AoU-28 — a guest whose clock KVM vouches for keeps the host's TSC rate (x86-64)
A boot whose log reads `clock TSC, vouched for and rated by KVM's
paravirtual clock` runs on a processor model without the invariant-TSC bit
and took the TSC for its counter on KVM's word, at the rate KVM's time page
stated at boot (L.x86_64.166 to L.x86_64.171; `docs/CLOCK.md` §2 and §3).
The rate is read once: neither the kernel nor the vDSO's data page can
change it afterwards. The integrator shall not live-migrate such a guest to
a host without TSC scaling, and shall not start it with a TSC rate other
than the host's (`tsc-frequency=`, libvirt's `<timer name='tsc'
frequency=...>`) on a host without TSC scaling; on either, the clock runs
fast or slow by the ratio of the two rates and nothing reports it. A host
that loses its own TSC while such a guest runs is a fault of the platform
beneath the element, which the element does not detect. A guest that must be migrated freely is given no such line: without
KVM's paravirtual clock it runs on the HPET and says so, at the cost
`docs/CLOCK.md` §1 measures; a guest that is never migrated is better given
`invtsc`, whose boot line is `clock TSC, calibrated against the HPET`.

### AoU-29 — A/B slots bring a system back at the next reset, and no sooner
On a disk with A/B system slots (`docs/AB-BOOT.md`) the UEFI loader, which is
outside the element (SECURITY-TARGET A.FIRMWARE), is specified to:

* **P1** start a trial slot only after the boot control record with one try
  fewer was written, flushed and read back;
* **P2** with no try left, start the good slot, and never a failed trial
  before the ESP's rescue files;
* **P3** start a slot only if its header and every blob verify;
* **P4** write only the control record's two blocks, inside a partition that
  overlaps no other GPT entry, and, on the ESP through firmware's FAT, the
  previous kernel's log as `FERRIX/LASTKERNEL.TXT` and `.PRV`
  (`docs/POSTMORTEM.md` §3.5);
* **P5** begin a slot boot's command line with its slot words, and never
  truncate it.

`cargo xtask test-ab-boot` shows each, with its negative controls. So a
kernel or system that fails a trial boot is not started again once its tries
are spent, and the machine boots the good slot -- **on the next reset**. The
integrator shall provide that reset: the element halts on a panic (§3), and
nothing resets a machine whose trial halted or hung. Not covered: a trial
that hangs with no reset; damage a trial does to the root volume, which both
slots share; a storage device that acknowledges a flush, returns the written
block and then loses it (AoU-16); and the loader itself, which is not in a
slot and is replaced only by an install. The reference configuration's
options apply to a slot's command line as they do to the ESP's
`CMDLINE.TXT` (§1, AoU-8), and a slot is only as authentic as whoever wrote
it (AoU-15's argument: root, through the raw device).

### AoU-30 — the previous boot's log is reported only when RAM survived
With `ferrix.pstore=on`, the reference, the kernel mirrors its log into a
region of RAM the loader gives and writes it back from the caches at the
end of a panic report and before every other stop it makes on purpose,
recording how it stopped in the header's stop word (`docs/POSTMORTEM.md`
§5);
the next boot's loader, outside the element, reports what it finds
(`docs/POSTMORTEM.md` §3). The claim is only **when the region survived the
reset, its text is reported**: never that it survives. A cold boot, a power
cycle, a full reset that drops refresh, memory training, or firmware that
uses the region's RAM on its way up loses or damages it; the loader then
says there was nothing, or quotes text it calls unchecked. A hang, or a
watchdog's reset, writes nothing back, and loses what was still in a cache.
The integrator shall not rely on the record for any safety function: it is
a diagnostic, and the safe state (§3) does not depend on it.

### AoU-31 — no claim is made of a boot that lends the firmware framebuffer
Under `ferrix.efifb` on x86-64 the element lends the boot framebuffer's
visible lines to a ring-3 driver, `efifb`, as the one aperture of a node of
its own (`docs/DISPLAY.md` §8; L.device.38 to L.device.43). The pages are
the memory of a PCI function -- a PC's integrated GPU, QEMU's VGA -- which
the element then leaves undriven, and they are the pages its panic screen
draws on. A panic is drawn over the driver's last frame, with the other
processors stopped; the driver can read what the boot console drew there
before it stopped, the log's KASLR slide among it (F-31); and the window is
mapped write-combining, by the kernel and the driver alike, once every
processor has programmed its PAT, so a panic's last stores are drained with
`sfence` before the processor halts -- which no emulator can show, and which
a board run is to show (`docs/BACKLOG.md`). The reference configuration
leaves the option off, and the boots that carry the evidence never give it,
but for `test-compositor --boot firmware-screen`'s. The integrator shall not
give `ferrix.efifb` on a configuration a claim is made of; the audit store's
configuration record (`Config::Efifb`) says whether a boot did.

### AoU-32 — a reset after a panic is the integrator's choice, with its limits
`ferrix.panic=reset` (H.FAIL.5, `src/kernel/core/panic/reset.rs`) makes the
first panic report end in a reset 10 seconds after its last line, instead of
the halt of §3: a stop-gap for a machine with no console and nobody at it,
so that a warm reset keeps the pstore record (AoU-30) for the next boot's
loader. No loader writes the option and the reference configuration does not
give it; an integrator who sets it on a command line accepts that a lasting
fault then resets the machine in a loop, bounded only by whatever counts boots
outside the element (on the N150 box, systemd-boot's boot counter); that on
x86-64 a panic between stage 1's check and stage 3's counter calibration
resets with no wait; that a fault inside the report on another processor, or
before a processor's per-CPU register is installed, halts instead; and that
whether the record survives depends on the platform's reset keeping DRAM (a
FADT reset value of `0xCF9 = 0x0E` may be a full reset; the N150 box was
measured warm). No claim is made of a boot that gives it.

### AoU-33 — power limits and thermal protection are the platform's
On an Intel processor with hardware P-states each core asks for its whole
performance range with the energy and performance preference `ferrix.epp`
chooses, performance (0) unless the command line names another
(L.x86_64.177, L.x86_64.182). The element writes no power-limit, RAPL,
`IA32_PERF_CTL` or `IA32_HWP_REQUEST_PKG` register -- save the one
exception below, which no certified configuration sets: the package's power
limits and its thermal protection are the platform firmware's, and the
integrator's to set, and the processor keeps within them whatever the
preference. The integrator shall not rely on the element to hold a power or
thermal budget, and shall rely on no time figure that assumes a processor
clock (MEMORY-AND-TIMING).

The exception is the power core (`docs/POWERCTL.md`, L.x86_64.194-207,
L.device.51-53), present only under the boot word `ferrix.powerctl`, on
the N150 alone (Intel family 6 model 0xBE, one package). Its driver may set
`MSR_VR_CURRENT_CONFIG`'s current limit, through typed calls, between
firmware's own value and the model table's ceiling: 48 A, at most 23 A above
firmware's, constants of the source that no word, driver or call can widen.
More current through the voltage regulator is more heat than firmware
allowed, and the hazard is a processor or regulator run past what its
cooling and board were sized for. The kernel writes firmware's value back
when the driver dies or closes its claim, when the driver makes no call for
5 s (a hung driver), at 90 C or a thermal, PROCHOT or critical bit or a
failed read of them (its backstop, independent of the driver), when a write
does not read back, and on power-off, reset and both ends of a panic; a
backstop trip, a failed write or restore, or eight ended claims latch it off
until reboot, and a value firmware changed is never written over. The
backstop, the lease and the death watch run only while the scheduler runs
the core's task; an unorderly reset (a watchdog, a triple fault, the reset
button) writes nothing back (VULNERABILITY-ANALYSIS V-16). The integrator
shall not set `ferrix.powerctl` on a system of which a claim is made.

### AoU-45 — a safety partition's device stands on hardware that keeps root ports apart

A description holds a device for a safety partition only directly below a root port, on a bus of its own, with a translation domain of its own (`boot_authority::node_of`, BA.3). The kernel turns on the access control services (ACS) of every PCI function that has them and reads them back; it holds the device only where its root port, and every port above any other device, sends requests up to the root complex (L.iommu.121). What is left to the integrator is the root complex itself, of which no register speaks: whether it routes between root ports that offer no redirection, or from a function of its own to one. The integrator states that it does not, or holds no such device on it; that the ports do what their registers say; and that firmware gives no two ports bus ranges that overlap, since a port's source validation compares with its range. The kernel answers for the functions it enumerated: a machine whose boot reports unfollowed bridges holds no such device unless the integrator accounts for what is behind them.

### AoU-43 — a supervisor that keeps a server's channel end tells its clients what the server lost

K13 (`docs/microkernel/K13.md`): a supervisor that holds a duplicate of a server's channel end keeps
the peer from closing when the server dies, so a message the dead server had already read is gone and
its client hears nothing. The integrator's supervisor tells such a client after a restart, or the
protocol carries a deadline. A client with neither waits on. The kernel's part stops at the channel,
which it keeps open as asked.

### AoU-46 — no safety partition's traffic crosses `netd`

`netd` is QM and in no claim's item (`docs/microkernel/M8.md` §2, N.6). A safety partition uses devices only through native drivers devmgr assigns to it, never `netd` or a Linux partition's device cores. The integrator keeps it so.


### AoU-47 — with no serial, a panic says only what pstore keeps

A `personality=user` kernel has no screen and draws no panic there (`docs/microkernel/M6.md`, M.9). On a
machine with no serial line a panic's report reaches nobody until the next boot reads pstore. The integrator
provides the line, or relies on pstore and says so.


### AoU-48 — the watchdog reports a starved feeder, and the feeder is the integrator's

`ferrix.watchdog=on` (H.FAIL.14, `src/kernel/core/watchdog.rs`, `docs/POSTMORTEM.md` §6.11) serves
`/dev/watchdog`: a privileged program's open arms a deadline, each write or `WDIOC_KEEPALIVE` moves it,
and a timeout that passes with no feed ends in a failure report under FX-9008. The reference configuration
does not give it. An integrator who does accepts that:

* **the integrator chooses the feeder**, and a feed proves only that the feeder's own loop turned: nothing
  else the machine runs is watched unless the feeder makes its feed wait on it. Init's
  `ferrix.init.watchdog=` feeds from a thread of pid 1 that does nothing else
  (`docs/WATCHDOG-STAGES.md` §4): its feed proves that a thread of pid 1 was scheduled and its clock sleep
  woke, and that init's event loop has not been stuck in one call for longer than
  `ferrix.init.watchdog.stall=` (300 s by default, at least three timeouts; 0 reports a stuck loop
  without stopping the feed). It does not prove that the rest of user space makes progress: a root
  filesystem that stops can stop every other program while the thread feeds on. Unlike a kernel timer it
  needs ring 3 to be scheduled and pid 1 not stopped: `kill -STOP 1` ends in FX-9008
  (`test-watchdog`'s *user* case). On every image xtask builds, init's program is a file of the boot archive unpacked into the
  tmpfs that is `/` at boot; tmpfs pages have no backing store (there is no swap), and after a
  `ferrix.devmgr=init` switch the tmpfs's release leaves the pages pid 1 maps
  (`docs/RAM-RELEASE.md` §2), so a stopped disk cannot stop the thread through a page fault on init's
  text. An integrator who runs init from a disk-backed file accepts that it can;
* **the magic close and `WDIOS_DISABLECARD` disarm it** on purpose, and a feeder that does either before
  it stops leaves nothing watched;
* **a report resets the machine only under `ferrix.panic=reset`** (AoU-32, with its limits); otherwise it
  halts as every report does;
* **a kernel that stops is not detected**: the deadline is looked at by a kernel task, so every processor
  masked, a scheduler that no longer runs, or a report that never ends stops the watchdog too. The lockup
  detector and the chipset's TCO timer that would close that gap are not part of the element (§6.11:
  parked).


### AoU-49 — firmware's word that a core needs no Spectre v2 workaround is true

Under `max` a core with no `CSV2` and no firmware workaround stops the boot, unless the
firmware answers `NOT_REQUIRED` for `SMCCC_ARCH_WORKAROUND_1` about that core
([SPECULATION.md](SPECULATION.md) §4, ledger 10312 J2). The element cannot check that
answer: the integrator shall run `max` only on firmware whose `NOT_REQUIRED` is true of
the core it is asked about, and whose boot line "unaffected (firmware NOT_REQUIRED,
AoU-49)" names it. A core unaffected by its own `CSV2` needs no such assumption.

### AoU-50 — in a virtual machine, virtio devices go through the IOMMU and the host is honest

The integrator shall give the machine an IOMMU that translates and remaps, and every
virtio device `VIRTIO_F_ACCESS_PLATFORM`: QEMU's `disable-legacy=on,iommu_platform=on`,
libvirt's `<driver iommu='on'/>`. Neither is the default. The element checks what the
device offers (`L.iommu.112`): the boot line counts "0 bypassing", and names each device
that goes round its unit, which then gets no driver. On x86-64 and RV64 one such device
leaves no interrupt isolated, so no driver starts at all. The element cannot check that
the host keeps to the offer; a host reads its guest's memory in any case. The behaviour is
shown on QEMU's own device models and not on a `vhost` back end.

### AoU-41 — a safety partition maps no pager-backed VMO it did not choose
A pager-backed VMO (`docs/microkernel/K3.md`) has absent pages its pager
supplies: a fault on one waits for that pager, up to the pager's bound of at
most 30 s, and ends in `SIGBUS` if the pager fails, times out or closes
(H.MEM.22). A native safety partition shall map no pager-backed VMO it did not
choose: its description names every VMO it maps; it maps every VMO it was
handed with `MAP_NO_PAGER` (L.object.231), which refuses a pager-backed one,
unless the description names that VMO's pager as part of the same or a
higher-level partition; and no pager it relies on is below its own
criticality level (K17 (d) will make the last a kernel refusal). The bound
keeps a pager from hanging a partition; a `SIGBUS` in a safety function is
still a failure the partition must not accept from a component it did not
choose.

### AoU-34 — a task's user and kernel time are accounting, not enforcement
`/proc/<pid>/stat`'s `utime` and `stime` and `status`'s two switch counts
(H.SCHED.14, L.sched.80-83, `docs/THREAD-TIMES.md`) are for profiling and
accounting. No budget, quota or timing guarantee of the element rests on
the split, and the integrator shall build none on it: `cpu.max` and the
fair class charge the whole runtime. The split is counted only where the
clock's counter is one register read (the invariant TSC, `CNTVCT`); with the
HPET as the clock `stime` is 0. In a build with `ipc_fastpath=on`, outside the
reference configuration, a `channel_write_read` answered by the fast path
counts its time in the kernel as user time, so `stime` under-counts; so do,
in every configuration, the span from a call's or a trap's last scheduling
decision (any decision on its processor during it, one that kept the task
running and the task's own read of its CPU time included) to its return, and on x86-64 the native calls that block
(`channel_write_read`, `object_wait_one`, `port_wait`) up to their decision.
`stime` is therefore a lower bound of a task's time in the kernel, and
`utime` an upper bound of its time in user mode. A
reading taken from another processor counts kernel time up to the task's
last return to user mode or its processor's last decision, which a task
alone on a processor with no tick may not make for as long as it runs.

### AoU-36 — recovery from a hardware error is the integrator's choice (x86-64)
With recovery on, the default (customer, 2026-10-30), the kernel goes on
after the machine checks H.FAIL.8 names: a corrected or no-action error is
logged and counted, an action-optional one's frame retired, and a ring-3
program that consumed poison receives `SIGBUS` (`BUS_MCEERR_AR`) or is
ended (`docs/MACHINE-CHECK.md`). The integrator shall decide, in the
system hazard analysis, whether a program losing a page and going on, or
being ended, is acceptable for every program the system runs; where it is
not, the integrator shall boot with `ferrix.mce.recover=off`, under which
every machine check halts (L.x86_64.231). Either way:

* a retired frame stays mapped in every process that maps it and has not
  touched it (late kill, as Linux's default) -- but for a clean page of a
  file on a disk, which is dropped from the cache and from every mapping and
  read again from the disk when next touched (`docs/MACHINE-CHECK-PAGECACHE.md`,
  H.FAIL.11): a read of it is refilled and answered, a program whose
  restartable load consumed it is not signalled, and the poll drops it when
  it finds the record first. A page with no other copy -- written and not
  written back, a memory filesystem's -- is kept, and so is a clean one that
  a write, a truncation, a writeback or a reclaim of its file holds still at
  that moment: its read fails `EIO`, its mapper gets `SIGBUS`, and a dirty
  page's data is lost. btrfs writeback reads a kept dirty page through the
  same recoverable copy: it recovers, fails that round with `EIO`, and the
  page stays dirty, so every later round consumes the poison again (one
  recovered machine check and one `EIO` each; a BACKLOG row asks writeback
  to skip a retired frame). A writeback read that did not go through that
  copy would halt, and a device's DMA of such a page could put the poison on
  the disk; no writeback in btrfs reads otherwise today. The kernel consuming
  anything else -- a copy-on-write copy at `fork` or a write fault, a
  device's DMA, any read of kernel memory -- is a machine check in ring 0,
  which halts;
* a system call's read of a program's memory that consumes poison fails the
  call with `EFAULT` (a native call with its fault status), retires the
  frame and, where the memory is the caller's own, raises `SIGBUS`
  `BUS_MCEERR_AR` at the page as a ring-3 consumption does
  (`docs/MACHINE-CHECK-COPY.md`, H.FAIL.10); a read of another process's
  memory (`/proc/<pid>/environ`) ends short and signals nobody. This holds
  only under `ferrix.mce.recover`, only on x86-64, and only where the record
  names the very page the copy was loading with both `RIPV` and `EIPV`
  (on AMD with `SUCCOR` and `TCC` clear); anything else halts. Under QEMU the
  injected record is believed and no real poison is loaded, so the gate shows
  the decision and the fixup, not a real load (a BACKLOG row asks for a
  hardware run);
* the corrected-error lines are a symptom log, not a guarantee: the kernel
  applies no threshold; lode's quarantine policy may take a core out of
  service on them (AoU-37), and a machine whose corrected counts grow is
  still the integrator's to take out of service;
* a ring-3 driver that consumes poison in its own memory, or whose system
  call's copy consumes it, is a program like any other: it ends with status
  135 (`SIGBUS`), its frame is retired, and devmgr quiesces the device and
  starts it again by the kind's policy (`docs/MACHINE-CHECK-DRIVER.md`,
  DEVMGR §4). The pin quarantine never reads a retired frame of a dead
  driver's pins, at their close or their release (`L.object.262`). The
  residual is the ring cores' own ring-0 reads of memory a live driver
  shares with them -- `interfaces/block_ring`, `net_ring`, `display`,
  `audio` -- which stop the machine on poison as any ring-0 consumption
  outside a copy does (a BACKLOG row);
* corrected errors are found by a poll every `ferrix.mce.poll` seconds (5
  by default), and at once by CMCI where an Intel processor reports
  `MCG_CMCI_P` (`docs/MACHINE-CHECK-CMCI.md`); a record a bank overwrites
  before a round reads it is counted once with `OVER` set. A bank whose
  `CMCI_EN` firmware already set is left to firmware and polled only. More
  than 15 interrupt-driven rounds in a second mask the CMCI entry and the
  poll goes on once a second until a round finds nothing. A CMCI on a
  processor out of service is held until its return. `ferrix.mce.cmci=off`
  leaves the poll alone. CMCI is shown on a patched emulator only, not on
  hardware;
* AArch64 and ARMv7-A make no such claim: their external aborts and
  SErrors halt as before;
* the vendor decides the rules (`docs/MACHINE-CHECK-AMD.md`): Intel's for
  Intel and Zhaoxin, AMD's for AMD and Hygon, and none for any other
  vendor, whose every uncorrected error halts. AMD recovery needs the
  processor's `SUCCOR`; it is shown under KVM on an AMD host, never on AMD
  bare metal, and the SMCA address path (`PhysAddrV`, the address cut,
  `MCA_CONFIG`) by argument and stage-3 tables only, since no emulator has
  SMCA. On an SMCA processor the kernel sets `MCA_CONFIG.McaX` on every
  bank, which AMD requires before an uncorrectable error can be survived;
  `ferrix.mce.recover=off` halts on AMD as on Intel.

Under `smt=off` a machine check taken on a parked thread stops the machine: such a
thread has no bring-up record to recover with, and the kernel has no local machine
check. So on hardware that broadcasts a machine check to every thread, a recoverable
one stops the machine under `smt=off` even with recovery on, where `stibp` would
recover. That fails safe, and `max` accepts it (ledger 6135, S1). Nobody polls a
parked thread's thread-scoped banks either.

### AoU-37 — core quarantine is an availability aid, not a safety mechanism (x86-64)
lode takes a physical core out of service once it has reported enough
corrected errors of its own (`docs/CORE-QUARANTINE.md`; `action =
quarantine` by default, the customer's choice of 2026-10-30), and root
can take a processor out or bring it back with `cpuN/online`. The
integrator shall not count on it to prevent a failure: it acts on
corrected errors after the fact, an uncorrected error still stops or
recovers as H.FAIL.8 says, a quarantined core is never brought back
automatically, and a machine left with fewer processors runs slower.
The integrator shall decide whether the policy's defaults (ten records in
ten minutes, at most half the processors, at least one kept) suit the
system, set `action = warn` or `off` where they do not, and treat a
quarantined core as a hardware fault to be serviced. AArch64 and ARMv7-A
take no processor out of service.

### AoU-38 — the RAM scrubber is a detection aid for memory without ECC, not a guarantee
`memscrub` tests free frames while the machine is idle and retires the
ones that fail (`docs/RAM-SCRUBBER.md`, H.FAIL.9). The integrator shall
not count on it to keep a program's data correct, and shall provide
memory that corrects errors where that matters. In particular:

* it tests only free memory: a program's pages, the heap, page tables,
  the page cache and DMA buffers are never tested, and memory held for
  the whole boot is never tested at all; `/proc/ferrix-scrub` shows how
  much was tested (`tested-this-sweep` against `managed`);
* detection stops at the point of coherency: a fault in a cache past it,
  or one that only shows under a pattern the four do not make, is missed;
* it stands down where the firmware's SMBIOS type 16 says the memory
  corrects errors (parity, single-bit or multi-bit ECC, CRC), under a
  hypervisor, on AArch64 with `DC ZVA` prohibited, and always on ARMv7-A.
  A machine whose memory corrects errors but whose table says Other or
  Unknown, or has no type 16, is scrubbed; on x86-64 an SMI or NMI that
  splits one line's eight non-temporal stores lets such a memory
  controller read the old line, and an uncorrectable error found there is
  a machine check in ring 0 (AoU-36, H.FAIL.8). The integrator of such a
  machine shall turn `memscrub.service` off;
* a guest none of the tests betrays (x86-64's hypervisor bit, AArch64's
  `hvc` PSCI conduit or `/hypervisor` node) is scrubbed, which makes its
  host back every free frame;
* while a frame is under test it is not free: two requests of the same
  order made at once while exactly two blocks of it are free can see the
  second fail for one frame's test (MEMORY-AND-TIMING §2.2e3); the
  allocator does not retry;
* a bad frame is retired and stays out until the next boot, at most 192
  of the 256 retired places taken by the scrubber; past that it stops and
  says so. A frame that fails is a hardware fault to be serviced.
* `ferrix.scrub=test` is a test-only boot option for the gate: it is
  honoured only where a hypervisor is positively seen, a certified
  profile's command line may not carry it, and the integrator shall not
  pass it;
* a boot with the checks on runs stage 2's scrubber check only where the
  scrubber itself would run, and says `scrub    check skipped: ...` with
  the reason elsewhere.

### AoU-39 — a bad frame stays out across a reset or a power cycle only on the loader's word

H.FAIL.12 (`docs/MACHINE-CHECK-RESTART.md`, slice 8a): after a warm reset
the kernel hands out no frame the boot before retired, nor the page of an
uncorrected record a fatal machine check named, **where the loader marked
it left out**. H.FAIL.13 (§9, slice 8b): after a power cycle the kernel
hands out no frame of the boot disk's event-log bad-frame set, **where the
loader marked it left out**. The loader is outside the item (A.FIRMWARE), and the kernel
trusts its `BadFrame` pages only to leave memory out -- the risk is RAM
lost, never wrong data. The integrator:

* uses an image whose manifest says `bad_frames=persist`
  (`docs/MACHINE-CHECK-RESTART.md` §10, ledger 5579), every certified
  profile's: its loader compiles no read of `ferrix.badframes`. A
  `bad_frames = choice` image (`desktop`, no claim) set to `reset` keeps
  out no frame the event log's set alone names, and set to `off` keeps out
  none: then the loader hands the kernel a page a bank's uncorrected record
  named, and only the kernel's poll at bring-up retires it, possibly after
  the allocator gave it out, and the loader's own later allocations may
  land on that page and be read before the kernel's poll;
* uses the `persist` loader that marks exactly the frames the pstore header's
  version-3 table, the machine-check banks and the event log's bad-frame
  set name, never one more and never dropping one, that never removes a
  frame from the set, that writes the set durably before it renews the
  pstore header, and that reads no pstore page a bank names; a loader and
  kernel of different header versions fail closed (no region that boot);
* ships the inspection tool (`ferrix-eventlog`) with the loader: a loader
  or tool from before slice 8b drops the set on its first header write
  (the records survive); and clears the set (`ferrix-eventlog
  clear-bad-frames`, root on a host) only after replacing the memory;
* knows that a frame retired in a run that ended by a power cut or a
  power-off before any warm reset is not in the set (only a loader writes
  the disk, and only a warm reset carries the table to one); that another
  boot disk or a reinstall starts with an empty set; that a log which keeps
  refusing writes keeps the pstore region off every boot, said; and that a
  fatal machine check resets only under `ferrix.panic=reset`, after its 10 s
  hold (the customer's R1);
* knows that a frame the table could not take (past 64 in one boot) or the
  retired set had no room for is not kept out after a reset, which the
  kernel says once;
* knows the residual of the order (ledger 5487 (3)): the loader reads the
  table inside its pstore step, after it has allocated the boot info area,
  since the command line there can turn pstore off; a retired frame that
  area or firmware now holds is not kept out, which its line says (`is in
  use (firmware or the loader's earlier allocation)`); from slice 8b the
  same holds for the event log's set, read before the boot info area but
  after firmware's own allocations (boot 3 onward). A page firmware holds
  may stay held on every boot of a given machine and disk (ledger 5564):
  then the residual is a retired frame firmware goes on using, not only RAM
  lost -- "RAM lost, never wrong data" holds for the frames the loader
  marked. The banks' pages are kept out first, before any allocation;
* knows that the loader reads only the boot processor's banks; another
  processor's record is kept out through the table, which its stop writes.

### AoU-42 — a measured job's images are sealed by whoever starts it

A process in a measured job (`docs/microkernel/K14.md`) runs only sealed, measured
images and the kernel's own code pages. The digest says which bytes, not that they
are certified: until the grant of K14 §5 lands the integrator compares
`process_images` with the digests its configuration names. K2's alias, one VMO
mapped writable by one handle and executable by another, is closed for measured
jobs; it stays open outside them.

### AoU-40 — a partition that must not be killed is in a limited job

H.QUOTA.22 (since 2026-10-31): a fault with the machine out of frames and
no memory limit full ends the process with the most resident memory
anywhere, never pid 1, as Linux's global OOM killer does; it is not scoped
to the faulting partition. The integrator:

* puts every partition that must never be ended by another's demand in a
  job with a `memory.max`, and keeps the sum of those limits below the
  machine's memory less the watermark (`mm::watermark`), so that no limited
  job's demand reaches the machine's floor;
* knows that even then demand on the kernel heap (V-05) is not charged to
  every job and can still bring the machine to its floor, where the
  machine-wide kill chooses among all partitions;
* knows that a ring-3 driver can be the victim (the Intel GPU driver's pins
  make it large) and is restarted by `devmgr` (T0), its clients' work lost.

## 5. Element failure analysis

The hazard analysis the element *can* do: not what harm the system causes —
that is AoU-1 — but how the element itself can fail to deliver §2. This is the
safety counterpart to [VULNERABILITY-ANALYSIS.md](VULNERABILITY-ANALYSIS.md),
which asks the same questions with an attacker rather than a fault as the
cause.

| Id | Failure mode | Effect at the element boundary | Detection | Mitigation | Residual |
|---|---|---|---|---|---|
| FM-1 | Separation lost: one partition reaches another's memory | ASR-1 violated silently | boot-time sweep; SMEP/SMAP/PAN fault on the wrong access; stage 4 checks that a page table an unmap empties is freed only by its shootdown (F-36) | per-process tables; hardware backstop; nothing a translation reached -- frame or table -- is given back until every processor that may cache it has flushed | ARMv7-A has no backstop (AoU-6); a walk through a freed table cannot be provoked under emulation, so the table order rests on the check and the rule |
| FM-2 | A mapping becomes writable and executable | ASR-2 violated | every boot sweeps all mappings and fails | enforced at map time | detection is per boot, not continuous |
| FM-3 | A capability is honoured that was never granted | ASR-3 violated | 135 refusal assertions | per-process handle tables, unforgeable | none identified |
| FM-4 | A device writes outside its granted region | ASR-4 violated, arbitrary corruption | IOMMU fault | VT-d / SMMUv3 domains; a domain's emptied tables are freed only after the unit's invalidation completes (F-36) | no IOMMU on ARMv7-A (AoU-6) |
| FM-5 | A frame is reused without being cleared | ASR-5 violated, data disclosure | none at runtime | zeroed on allocation | zeroing is on allocation, not free (V-04) |
| FM-6 | The element continues in a corrupt state | any ASR may be violated silently | invariant checks | safe state on detection | detection is not exhaustive |
| FM-7 | A partition exhausts memory | calls that allocate fail with `NO_MEMORY` or `ENOMEM` for every partition; the safe state if the load's allocation fails | allocation failure, reported at every site in the element (gate and boot check) | a job's memory, object and task limits, refused at the limit while other jobs go on (`quota` boot line), the Linux personality's heap within the memory limit (`kmem` boot line, F-37); job limits on depth and descendants; capped queues | a partition in no limited job, whose page demand is refused at the kernel's watermark (`H.QUOTA.13`, `watermark` boot line) but whose heap-borne demand is not; a reserved partition's frames, page tables and kernel heap pages are kept from every other partition and from the element's own allocations (`H.QUOTA.15`, `reserve` boot lines); per-task kernel memory and machine-wide tables with fixed bounds (V-05, low); the load's allocations are fatal (AoU-5) once heap-borne demand has used up the watermark's frames too; until 2026-10-27, an open of `/proc/<pid>/maps` whose text passed 4 MiB, whatever the job's limit (F-97, closed; the other single-buffer generated files are F-98's); a kernel allocation of more than one frame on a fragmented machine; a shared btrfs mount's transaction aborts for every partition (T.EXHAUST path 6); with no limit full, the machine-wide OOM kill (`H.QUOTA.22`) may end the largest process of any partition, a ring-3 driver included (restarted, T0), AoU-40 |
| FM-8 | A partition is starved of processor time | ASR-8 violated | none at runtime; the `quota` boot line checks one job's share against another's; `test-stall` reports woken tasks against a saturating load (reporting, not asserted) | EEVDF eligibility, EDF admission; a job's share of a contended processor is its weight's, whatever its task count, **except while its tasks wait for a kernel spin lock**: they wait with preemption off and every other job loses those processors for as long (F-95, open) An ending task may also pay for up to 16 dead tasks of other jobs, their teardowns included (L.sched.95, MEMORY-AND-TIMING §2.2y). | no WCET, so no bound is provable (AoU-4); F-95 holds the share claim false under lock contention until its fix lands |
| FM-9 | Kernel stack overflow | a stop with a report from another stack: FX-9004 on x86-64 (double fault, `IST`), FX-9007 on both Arm (`H.FAIL.15`) | **guard page below every kernel stack**, a boot check that the guard is unmapped, and an entry that does not push on a stack pointer in it | `vmap` reserves an unmapped page on each side of every allocation; recursion in the element is listed, each with an argued bound or none, by check-stack-depth's recursion row (BACKLOG; f107/stack-recursion); a process's whole-space unmap is unbounded until F-112 closes | the loader-provided boot stack is not guarded (early boot only); depth: `check-frames` for ARMv7-A's unprobed frames (F-100), `check-stack-depth` a lower bound by direct calls (F-101) |
| FM-10 | A processor stops answering a TLB shootdown (x86-64) or a grace period (every architecture) | none while the wait lasts: nothing is freed and no narrowed permission relied on until every processor answers; then the safe state (FX-0001, FX-0002, FX-0003) | `smp::wait_for` and `take_turn`: two bounds, each a wall-clock floor **and** a count of the waiter's own polls, which stretches with the emulator's slowness: past the late bound (1 s for a shootdown, 5 s for a grace period) the answer is waited for and counted late (the `late` line, `L.smp.33`); past the stuck bound (10 s, 40 s for the turn) the safe state | the count is in guest units, so a slow machine is not called stuck; a processor a host stops running answers late and is waited for (2026-10-07: 257 late answers of 1.0 to 3.6 s, every one answered); a stuck processor answers no count and is still found | availability: while a processor answers late its waiter's processor runs nothing else, since the shootdown turn disables preemption, and other shootdowns queue for the turn for up to 40 s (ASR-8, AoU-4); a host that starves a virtual processor for more than 10 s still ends the wait: availability lost, never integrity |
| FM-12 | A thread blocked by a pager it maps: a pager that never supplies, or fails | the faulting thread waits, then `SIGBUS` (a program) or an error (a call); never the safe state | stage 9's `pager` line: a failed, a timed-out and a closed pager's fault each end, the bound held from below (H.MEM.22) | every wait bounded by its pager's bound, at most 30 s; a kill and the pager's close end it at once; the request's record and port room charged to the faulting job; a failure named by request ends that job's fault alone | a pager chooses its own bound up to 30 s; a mapping cannot lower it (K17's to ask); a kernel copy into a pager-backed page holding a sleeping lock holds that lock's waiters up to the bound (MEMORY-AND-TIMING §2.2af); AoU-41 |
| FM-11 | Stored data is altered or lost: a torn commit, a write the device reordered, damage on the medium, a hostile image | ASR-9 violated: wrong bytes returned as a file's, or a volume that no longer mounts | a CRC-32C on every node and data sector, and each node's address and generation checked against its parent (`L.btrfs.31`, `L.btrfs.32`, `L.btrfs.70`, `L.btrfs.84`), its level and filesystem too, the filesystem tested for the write path (`L.btrfs.142`) and the level not yet; the same of the data a writable mount reads (`L.btrfs.137` to `L.btrfs.141`); the second copy read where the chunk keeps one | copy-on-write: nothing the last commit reaches is overwritten, and the superblock is written after a flush; a failed transaction is aborted and the volume reloaded read only at its last commit | deliberate alteration with matching checksums (AoU-15); a device that does not honour flush (AoU-16); log replay and orphan cleanup at mount are not measured against a full volume, and can still fail the mount there (`docs/BACKLOG.md`) |

**FM-9 was recorded as the worst entry in this table and that was wrong.**
Every kernel stack is guard-paged at both ends: `crate::vmap` reserves an
unmapped page on each side of every allocation, *inside* the range the arena
hands out so the guard cannot be handed to anybody else, and the module's own
documentation says the guard below a stack is why it exists. `check_stacks`
asserts it on every boot — it writes the first and last usable words, then
requires that `stack.base - PAGE_SIZE` and `stack.top` translate to nothing,
failing with *"a kernel stack has no guard page below it, so an overflow would
be silent"*. So an overflow is a page fault at the instruction that caused it,
not silent corruption, and that is verified rather than intended.

The narrow residual: the **boot stack the loader allocates**
(`MemKind::BootStack`) is an ordinary pool allocation with no guard. It carries
early boot, before the arena the guarded stacks come from exists. An overflow
there would be silent, and the window is bounded by bring-up rather than open
for the life of the system.

With FM-9 corrected, the least-defended modes are **FM-5** (a frame is zeroed
on allocation rather than on free, so contents persist until reuse) and
**FM-8** (no bound on scheduling latency is provable, because no WCET is
claimed — AoU-4).

---

## 6. What an integrator receives

| Artifact | Purpose |
|---|---|
| This manual | assumed requirements, safe state, assumptions of use, failure analysis |
| [ITEM.md](ITEM.md) | exactly what is and is not in the element |
| [SECURITY-TARGET.md](SECURITY-TARGET.md) | the security counterpart, CC EAL5+ |
| [VULNERABILITY-ANALYSIS.md](VULNERABILITY-ANALYSIS.md) | AVA_VAN.4, six residual vulnerabilities |
| [SPECULATION.md](SPECULATION.md) | the side-channel defences behind AoU-11, per architecture, and what they cost |
| [VERIFICATION.md](VERIFICATION.md) | what exercises the element; 74.7% statement coverage on x86-64, 73.7% AArch64, 70.9% ARMv7-A |
| [MEMORY-AND-TIMING.md](MEMORY-AND-TIMING.md) | the determinism arguments behind AoU-4 and AoU-5 |
| [TOOLS.md](TOOLS.md) | tool classification and operational requirements |
| [SOUP.md](SOUP.md) | generated; the element links no external crate, and lists the toolchain's libraries it does link (F-119) |
| [FINDINGS.md](FINDINGS.md) | every open finding, including the ones this manual exports as assumptions |

**The findings register is shipped deliberately.** An integrator who is told
only what works cannot judge the element. Several assumptions above exist
precisely because a finding is open, and each says which.

---

## 7. What this manual does not make true

It does not make the element certified. Nobody has assessed it (AoU-9).

It does not let an integrator skip their hazard analysis (AoU-1) — it tells
them what to check theirs against.

And it does not raise any of the four target ratings by itself. What it changes
is that [FINDINGS.md](FINDINGS.md) F-20 and F-22 are no longer blocked on a
device that does not exist: the element-level analysis is §5, the element-level
safety argument is §2 to §4, and what remains is the integrator's half, which
is exported rather than missing.

### AoU-44 — a partition's programs share its `linuxd`, and what it can be made to leak

A region's `linuxd` (`docs/microkernel/K11.md`) holds every process of the region's memory and
credentials in one shared region, and is not part of the certified item. The kernel keeps
each program's memory apart from the others' and from every other region's, and issues a predictor
barrier at each exit from restricted mode (`docs/microkernel/K1.md` §6), but no barrier closes a
Spectre v1 gadget in `linuxd`'s own code. An integrator who needs programs kept apart from one
another against that puts them in separate regions, once M8 allows more than one, or in native
partitions. Clamps in `linuxd` are defence in depth and are not claimed.

### AoU-35 — a driver that hands out its `IoMapping` keeps the receiver inside its job
A driver's `IoMapping` is never revoked by the kernel; the reach it gives
ends when devmgr's kill of the driver's job has ended every process that
holds it (`H.OBJ.22`: a process leaves a sealed job's tree only by ending,
and every driver's job is sealed). The element holds the job; the driver
shall hold the handle: a driver that passes an `IoMapping`, or a mapping of
one, to another process shall pass it only to a process it started in its
own job or beneath it, and over no channel a process outside that tree
holds. The Intel GPU's keeper does so for its worker (`docs/INTEL-GPU.md`
§12.3).
