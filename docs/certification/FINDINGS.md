# Findings

The audit register for the item defined in [ITEM.md](ITEM.md). One entry per
finding, each naming what was measured, which objective it bears on, and what
would close it.

46 findings are open and 124 are closed, of 170 (derived from the entries' State lines by `check-findings-register.py`; 45 and 169 until F-173 was filed on 2027-01-02, ledger 12941; 123 and 168 until F-172 was filed closed on 2027-01-02; 46 and 122 until F-109 was closed again on 2027-01-02, ledger 12928; 45 and 123 until F-109 was opened again on 2027-01-02, ledger 12921; 122 and 167 until F-171 was filed closed on 2027-01-02, ledger 12922; 121 and 166 until F-170 was filed closed on 2027-01-02, ledger 12919; 46 and 120 until F-109 was closed on 2027-01-01, ledger 12914; 46, 119 and 165 until F-169 was filed closed on 2027-01-01, ledger 12889; 45, 119 and 164 until F-109, reserved since 2026-11-11, was filed open on 2026-12-31, ledger 12880; 46 and 118 until F-168 was closed on 2026-12-30, ledger 12874; 45, 118 and 163 until F-168 was filed open that day, ledger 12871; 45, 117 and 162 until F-167 was filed closed on 2026-12-30, ledger 12809; 46, 115 and 161 until, on 2026-12-24, agent oracle-direct closed F-165 and filed F-166 closed, ledger 12814 to 12817; 46, 114 and 160 until F-164 was filed closed on 2026-12-23 by agent btrfs-faults, ledger 12799, 12803; 45, 114 and 159 until F-165 was filed open on 2026-12-23 by agent oracle-direct, ledger 12801 (F-164 is another branch's); 44, 114 and 158 until F-163 was filed open on 2026-12-23 by agent oracle-direct, ledger 12797; 44, 108 and 152 until F-157 to F-162 were filed closed on 2026-12-23 by agent btrfs-faults, ledger 12793, 12794; 44, 106 and 150 until F-155 and F-156 were filed closed on 2026-12-23 by agent oracle-direct, ledger 12783; 44, 105 and 149 until F-154 was filed closed on 2026-12-22 by agent oracle-direct, ledger 12774; 45 and 103 until F-75 was closed on 2026-12-12 by agent claude-cfa, ledger 12296 A4; 45, 102 and 147 until F-149 was filed closed on 2026-12-11 by agent d11w, ledger 12154; 45, 101 and 146 until F-150 was filed closed on 2026-12-11 by agent d11x, ledger 12089; 45, 100 and 145 until F-148 was filed closed on 2026-12-11 by agent d11x, ledger 12023; 46 and 99 until F-147 was closed on 2026-12-11 by agent d11p, ledger 11874; 45, 99 and 144 until F-147 was filed open on 2026-12-11 by agent d11p, ledger 11820; 45, 98 and 143 until F-146 was filed closed on 2026-12-11 by agent d11t, ledger 11713; 45, 97 and 142 until F-145 was filed closed on 2026-12-09 by agent d10g, ledger 11524; 45, 96 and 141 until F-144 was filed closed on 2026-12-09 by agent d10s, ledger 11422; 46 and 95 until F-133 closed on 2026-12-09; 47 and 94 until F-135 closed on 2026-12-09; 45, 94 and 139 until F-139 and F-143 were filed open on 2026-12-09 by agent d08b, ledger 11295 G1, G3; 45, 92 and 137 until F-138 and F-140 were filed closed that day by agent d08b; 44, 92 and 136 until F-142 was filed on 2026-12-09; 45 and 91 until F-137 closed that day; 44, 91 and 135 until F-141 was filed that day, as d08e recounted them from the headings, and 37, 91 and 128 before that night's seven). F-142, the SysML reader dropping every declaration after a string that is never closed, was filed open, Minor, on 2026-12-09 by agent d08f from its own reproduction, at the certification review's word (ledger 11224 N4). F-141, the kernel image differing between build directories while the README offers byte-identical builds, was filed open, Moderate, on 2026-12-09 by agent d08f with F-131's record (ledger 11139). F-131 to F-137 were filed open on 2026-12-09 by the second DO-178C audit (agent d08e, of `develop` at e29336d25, ledger 11016), which read and built and fixed nothing: F-131 and F-132, Major, and F-133, Moderate, concern `max`'s image (the trace's profile, the item's definition, a stop the safety manual states and no code performs); F-134, F-135 and F-136, Moderate, the gate's records and scripts, TOOLS.md's hold on the tree, and the compiler target; F-137, Minor, this register's own counts. F-130, a region's process made past its job's task limit by `process_create_shared`, was reserved by the certification consultant on 2026-11-26 (ledger 10775, restated 10859), confirmed by its G1 row and filed open, Moderate, by sebastian-27c the same day (ledger 10906), and closed the same day when `process_create_shared` began to refuse at the limit (L.object.81). F-129, under `personality=user` a refused start of a Linux program's process or thread reported to the forking program as a started child, so that fork gave a pid nothing ran under and the parent's wait never ended, was reserved by the certification consultant on 2026-11-26 (ledger 10735) and filed and closed, Moderate, by sebastian-27c the same day, when a refused start began to reach its caller as `EAGAIN` and to leave nothing. F-128, under `kernel_memory=retyped` a holder of `RESERVE` growing or shrinking a promise the kernel made at boot through `job_reserve`, was reserved by the certification consultant on 2026-11-26 (ledger 10673, confirmed 10688) and filed and closed, Moderate, by sebastian-27g the same day, when a reservation the kernel made began to refuse a call's change (L.object.350). F-125, `fast`, claimed built on AArch64, giving a function judged translated an untranslated domain when its unit's attachment found no memory, so that K14's grant failed open (known since ledger 7166 F.3 and recorded in FLIP.md alone), was reserved by the certification consultant on 2026-11-26 (ledger 10291 K9) and filed and closed, Moderate, by sebastian-27e the same day, when a held kernel's refused attachment began to give no domain (L.iommu.110). F-121, a checked user kernel's drivers started beside `drivers.slice` rather than in it, was found and closed by sebastian-27b/drivers-slice the same day (ledgers 10128, 10205, 10349). F-126, a user kernel's bridge that stopped carrying a driver's bells after the first its port refused as full (BACKLOG 603's paced fetch), was traced on 2026-11-06 by mk-net603, found again by sebastian-27c on 2026-11-26, reserved by the certification consultant (ledger 10333 P6), and filed and closed, Moderate, the same day. F-121, a checked user kernel's drivers started beside `drivers.slice` rather than in it, was found and closed by sebastian-27b/drivers-slice the same day (ledgers 10128, 10205, 10349). F-124, `check-stack-depth`'s user-kernel path summing a closure's frame for the region's `process_create_shared` and leaving the frame that holds its body out, so that a 16 KiB plant there moved nothing, was found by sebastian-27c on 2026-11-26 reading FLIP.md's LV.5, reserved by the certification consultant the same day (ledger 10274 L6) and filed and closed, Moderate, the same day, when every function the row sums began to be named as itself. F-123, a device-tree boot under `personality=user` with more devices than the first DEVICES message had room for not starting devmgr, was found by sebastian-27e on 2026-11-26 bringing `test-driver-model` to a user kernel, reserved by the certification consultant the same day (ledger 10162 E2), and filed and closed, Moderate, the same day, when the message's room began to be counted from what it carries (L.device.88). F-122, `test-container`'s fault-ahead walk passing with `write_ahead`'s room ignored, so that 6537 A7's check no longer sees the defect it was written for, was found by sebastian-27c on 2026-11-26 while flipping `max`'s ad-hoc values (its control FIRED on 470b964ac and DID NOT FIRE on 8cb1eced0 under `fault_ahead=on`), reserved by the certification consultant the same day (ledger 10144 X6) and filed open, Moderate; it closed the same day, when the walk began to end at each place among a fault's pages (ledger 10178). An audit of `develop` at aecf83e44 against DO-178C's objectives for level C, table by table, on 2026-11-25 (the customer's order; not a review of any landing) filed three findings no landing's review would have met, because each is about something the tree does not hold rather than something a diff changed: F-118, no analysis of data coupling and control coupling, which table A-7 asks at level C beside statement coverage; F-119, the toolchain's `core`, `alloc` and `compiler_builtins` linked into the item as code nobody here wrote, which SOUP.md's count of zero external crates did not count; and F-120, the review ledger that 840 of `develop`'s 4,540 commit messages name a line of (by `cert-verdict.py`'s own pattern), kept as one unversioned file on the gate host. The same audit reopened F-11: it was closed on one release boot of x86-64, the reference configuration is the release profile on x86-64 and AArch64 (ARMv7-A is outside the claim, ITEM.md §5), and what exists is one whole-suite release run on x86-64 with its residual unargued and none on AArch64. The standards' clause and table numbers in these four entries are from the auditor's memory and are not checked against the texts, which this host does not hold. The customer's word of 2026-11-26, "only max gets do178c" (`docs/backlog/DECISIONS.md`): DO-178C is `max`'s claim alone, from M7's evidence, at level A's objectives, on AArch64; each of the four says what that changes in how it closes. F-117, the object's pages lock and the page store's bound lock taken in both orders, so that a fault beside a fill of the same file could stop two processors for good, was found by the certification consultant on 2026-11-13 by reading (ledger 9881), not reproduced, and filed and closed by ef-30fps the same day, when the bound began to be read without its lock. F-116, a file of a writable btrfs mount that was cut and written again reading zeros once its pages had been written back and reclaimed, so that H.QUOTA.12's "read back as its source has it" did not hold and a write into part of such a page wrote zeros to the disk, was sighted on the N150 box on 2026-11-13 by ef-30fps (Steam's pid file), reproduced in KVM, reserved by the certification consultant the same day (ledger 9881), and filed and closed, Major, the same day, when a truncation began to tell the page store that the volume holds the cut. F-115, a reached anchor of the coverage evidence that `carry-coverage.py` slid onto a new function's closing line, so that a requirement whose checks no coverage run executed read as reached, was found by the certification consultant on 2026-11-13 in D2's code review (ledger 9740 NR.3) and filed open by ef-30fps. F-114, a process's end whose whole-space unmap was refused keeping every page of its space past its parent's `wait4`, was reserved by the certification consultant on 2026-11-13 (ledger 9553, ET.8) and filed and closed by ef-30fps the same day, when an end began to empty its space with nothing allocated (L.user.247). F-113, a process's release run inside the release that killed it, on the sender's stack, with no bound on how many in a row, was found by ef-30fps on 2026-11-13 with `test-release-chain` (two releases nested on x86-64 and ARMv7-A), reserved by the certification consultant the same day (ledger 9414), and filed and closed the same day, when a release reached from another began to be owed to the outermost one on its task. F-112, an exit with tens of thousands of regions that overflowed its kernel stack on x86-64 through a recursive sort below the way out, was sighted on the N150 box on 2026-11-12, reproduced in KVM, reserved by the certification consultant the same day (ledger 9098) and filed open, Moderate, by ef-30fps; its owner silent-reset (ledger 9127) closed it on 2026-11-13, when the unmap path's sorts became a heapsort with no recursion and the recursion row listed no recursive sort (ledger 9327, 9435). F-107, the stack rows reading past the kernel stack, closed on 2026-11-12 (ef-30fps, ledger 8953, 9002), when frames on the deepest chains were trimmed and x86-64 and ARMv7-A were given five pages, AArch64 keeping six; F-111, that `check-stack-depth` judges no release image, was reserved by the certification consultant the same day (ledger 9002) and filed open, Moderate, by ef-30fps. F-110, `check-stack-depth`'s walk reading AArch64's calls alone, so that x86-64's rows, on the smallest stack, and ARMv7-A's judged nothing, was reserved by the certification consultant on 2026-11-12 (ledger 8665) and filed and closed by ef-30fps the same day (ledger 8738), when the walk began to follow both; what x86-64 and ARMv7-A then read, past their four-page stacks, widened F-107 to all three architectures. F-108, a large heap free on x86-64 that returns while another processor may still translate the freed address until the large-request area's purge, was reserved by the certification consultant on 2026-11-09 (ledger 8583) and filed open, Minor, by r6-vmalloc. F-107, AArch64's "clone by every direct call" stack row reading past the kernel stack on develop, was reserved by the certification consultant on 2026-11-08 (ledger 8421) and filed open by r5-teardown. F-106, `msync(MS_SYNC)` that wrote nothing, was found and closed on 2026-11-05. F-100, a frame larger than the stack's guard, closed on `check-frames`; F-103, an exception entry that walked across the guard, and F-104, a task's last reference dropped where sleeping is forbidden, were found and closed on 2026-11-05; F-101, an overflow of the kernel stack on an ordinary native call, closed on the paths walked (2026-11-05). F-99, the write path's clean-node cache cleared between the levels of a walk once it held 4,096 nodes, so that a range scan -- `readdir`, an inode's deletion, the orphan list -- ended early or skipped items on any writable volume, was found by the certification consultant on 2026-10-30 while reviewing `docs/RAM-RELEASE.md`'s R2 (ledger 4988), is pre-existing since the write path's cache, and closed the same day, when a load stopped dropping anything and the cache began to be trimmed only between operations. F-96, a file renamed over another with `mv -f` and never synced reaching the disk as an empty file, because an `fsync` of any other file committed the rename without the moved file's bytes, was found on 2026-10-25 when Wine's `ntdll.so` was 0 bytes on the N150 box after a power cycle, is pre-existing in the writable btrfs mount, and closed the same day, when a rename over a file began to write the moved file back into its own transaction (`test-rename-crash`). F-95, woken ring-3 tasks kept off every processor for 1 to 3 s while one ring-3 program saturated them, because a task waiting for a kernel spin lock waits with preemption off, was found on 2026-10-24 by sleep canaries on the N150 while Endfield started, is pre-existing wherever a kernel spin lock is waited for with preemption off, and is open (ledger line 3822; design `docs/PREEMPTIBLE-WAITS.md`, ledger line 3950). F-94, a program's `int3` on x86-64 raising `#GP` instead of `#BP`, so that it ended with `SIGSEGV` where Linux sends `SIGTRAP` and Wine reported an access violation for a breakpoint, was found on 2026-10-23 by Endfield's crash dumps on the N150, is pre-existing since the x86-64 trap table, and closed the same day (ledger line 3409). F-93, a kernel log reader on more than one processor handed a line cut short or run into the next, and a `/dev/kmsg` record run into the line it cut on the port, was found on 2026-10-23 by lode's test-log row on aarch64 with four processors, is in 4c3087f43 (the kernel log's lines), and closed the same day (ledger line 3391). F-92, root moving any driver out of its devmgr job with one write to `cgroup.procs`, out of reach of the job's kill while the driver kept its never-revoked `IoMapping`, was found on 2026-10-23 by the Intel GPU's opaque crash mode work (`docs/INTEL-GPU.md` §12.11 S1; numbered by its certification consultant, ledger line 3233), is pre-existing on main for every driver since jobs became cgroups, and closed the same day with sealed jobs (`H.OBJ.22`). F-73, the kernel never setting `CR4.MCE` on x86-64, so that the machine check's entry, its interrupt stack and the FX-9005 stop held only where firmware had left the bit set and a machine check elsewhere shut the processor down with no report, was found by the certification consultant m0-b-cert on 2026-10-14 while reading M0's `smt=off` plan, and is pre-existing since the x86-64 bring-up; it closed the same day, when every processor began to set the bit itself once its own IDT and TSS are loaded, with stage 4 reading it set on every processor and `test-mce` requiring an injected machine check to stop the kernel as FX-9005. F-90, the page cache dropped whole on the customer's N150 when `tar` made a few thousand files, was reserved by the certification consultant's review of branch `pagecache-evict` (ledger line 2336) and is filed closed by that landing. F-72, a seccomp `TSYNC`'s two holds of the thread-list lock growing with the process's thread count, so that the stated worst case of one hold passes 10 ms, was reserved by the certification consultant's review of S4 to S6 (ledger line 702) and filed open on 2026-10-14 when S5's boot line measured the holds (ledger line 963, condition 2). F-86 to F-89 were found by the n150 extract session on 2026-10-17 (ledger line 2314) with `test-btrfs-pressure`, the gate written after the launcher's 7-Zip was told "Disk full" with 400 GB free on the customer's N150 (the floor's `ENOSPC`, fixed on branch `btrfs-pressure`). F-86 to F-88 are defects of the `memory.max` path its cgroup boot shows on main and with the fix alike: a program ended by `SIGSEGV` at the limit, a kernel charge refused without a reclaim, and a writer that stops for good. F-89 is the box itself stopping twice while the launcher deleted what it had unpacked, not reproduced in QEMU. All four are open. F-84 and F-85 were found by the N150 session on 2026-10-17 (ledger line 2294) from the box's own Linux, which reports `rfds` and `bhi`: the x86-64 defences modelled neither Register File Data Sampling nor Branch History Injection, so on the customer's N150 no return to ring 3 cleared the register file and no entry cleared the branch history, while the exposure line read covered. Both are fixed on branch `rfds-bhi`, every x86 hazard on Linux's list now named on the boot lines; both stay open until the N150 boot shows the defences. F-83 was found by the N150 session on 2026-10-17 (ledger line 2260) on the hardware run F-80 owed. Stage 10's block ring check took the first PCI function as its subject and required the quiesce to turn its bus mastering off. On the N150 that function is the host bridge, whose bit is fixed at 1. The kernel refused it, as it should, and the boot stopped. It closed the same day, when the check began to pass over a function whose bus mastering will not go off and on. A hardware run is owed. F-82 was found by the N150 session on 2026-10-17 (ledger line 2247) bisecting a red `test-nvrm`: the most drivers one image may carry, sixteen, was stated in no requirement or document and refused only at stage 10, and the one row whose image went over it runs in no landing's row set, so `main` sat red unseen for two days. The capacity half closed the same day (32 drivers, and `xtask` refusing an image with more at build time); the detection half is open. F-80 was found by the N150 session on 2026-10-17 (ledger line 2220) when a checks-on boot of the customer's N150 stopped at stage 10. W7, the breach check, assumed that every PCI function's command bits are writable, which only an emulator guarantees. Its fallback subject there was the host bridge, whose bits are fixed. It closed the same day, when W7 began to pass over a function whose command register does not take the rewrite. A hardware run is owed. F-81 was found in the same review: `ConfigState` records what the kernel wrote to a command register rather than what reads back. So a function with a hard-wired bit could be refused although nothing rewrote it, or refused while it still masters. It is open. F-79, the x86-64 kernel never setting `CR0.NE`, so that on the customer's Intel N150 box, whose AMI firmware hands over with it clear, a program's x87 error was not the `#MF` that `L.x86_64.77`'s `SIGFPE` rests on, was found by the N150 session on 2026-10-17 when stage 3 stopped the box's first boot with self-checks on (ledger line 2098) and closed the same day, when every processor began to set its own x87 controls at its bring-up, with stage 4 reading them back on each. F-78, a task throttled by `cpu.max` waking every millisecond to look for a kill and each look charged to the job whose quota it waited out, so that a throttled job used a quarter more than its quota on an idle host and up to five times it under load, was found by po-fl-cg on 2026-10-16 (ledger line 1938) and closed the same day, when the task began to sleep to its period's end, cut by its own wake; the criterion that would catch its return is a residual. F-75, `carry-coverage.py` re-attaching a moved statement's coverage line to a line of the same text elsewhere, so that a requirement read as reached with no run reaching it while both evidence checks passed, was found by bs-a on 2026-10-15 while moving checks between files for the kernel split (ledger line 1549); it is open, and until it closes a landing that moves functions between files carries their coverage by span and compares the requirement statuses with main's. F-70, a tmpfs read able to sleep in `oom::throttle` while it held its inode's spin lock, so that every `stat` and listing of the file spun behind it, was found by the steam-stall work on 2026-10-10 while Steam's download stood still, and is pre-existing since `memory.high` reached tmpfs reads; it closed on 2026-10-11, when a regular file's data operations began to take a sleeping I/O lock first and the inode's lock to cover only words and maps, held off preemption, with stage 8's fs check requiring the kernel's store to lend the scheduler's parker. F-46, a fault or a reset on the way down passing a power-off gate that read QEMU's exit status alone, was found on 2026-09-27, its fix parked that day, and closed on 2026-10-11 when the fix landed. F-71, the NMI, debug and machine-check entries swapping `GS` on a conditional branch with no `lfence` after it, where `SPECULATION.md` claimed one on interrupt entry, was found by wine-m1's certification consultant on 2026-10-10 while re-reading those entries for `arch_prctl(ARCH_SET_GS)` (ledger line 668, W5) and is pre-existing since the paranoid entries were written; it is open, and what a mispredicted swap there reads through widened that day from an address below 4 GiB to any user address a program chooses. F-69 was found by os07-stall on 2026-10-08 while measuring ipc-bench on ARMv7-A. A wait's last look could be preempted, so that a waiter whose entry a wake had drained while it still ran was left blocked off every queue. It is pre-existing since 5d5b4f960 for a trusting wait, and since 0edd644b2 for the parked block's END. It closed when a wait began to hold preemption off from its BLOCKED to the end of its look, with stage 5's and stage 9's cases requiring it; that closure covered the switch half only, and the drain followed by a failed look is F-77. F-77, a wake that drained a waiter between its listing and its `BLOCKED` mark lost for good when its change did not yet meet the waiter's condition, so that `wget | head` stopped with both asleep, was found by po-pipe on 2026-10-16 (ledger line 1898), is pre-existing since 5d5b4f960, and closed the same day, when the wait began to mark its task blocked under the list's lock, with stage 5's listed-drain case requiring it. F-68, an undefined instruction of a Thumb program on ARMv7-A reported, and resumed, two bytes before itself, because the trap path took the ARM offset from the link register in both states, was found by os07-lazyvfp on 2026-10-08 while designing the lazy VFP switch, whose first use re-executes the instruction, and is pre-existing since the ARMv7-A port; it closed with that switch, when the path began to put the frame's `pc` on the instruction in either state, with stage 9's `lazy` line requiring a `SIGILL` handler to read the instruction's own address. F-66, ARMv7-A's `TPIDRURW` -- the thread ID register a program writes itself -- saved, loaded and reset by nothing, so that one program's value reached the next program on that core and survived `execve`, was found by os07-ustate on 2026-10-08 while porting 3b to ARMv7-A and is pre-existing since the ARMv7-A port; it closed with that port, when the switch began to read it at every switch out and write it at every switch in, `fork` to carry it and `execve` to zero it, with stage 9's `tls` line requiring each. F-65, a caller of the fast path of `channel_write_read` letting go of its end's last reference with interrupts masked, so that the end's close took locks, woke a reader and freed memory inside the span that waits on no lock, was found by os-76's certification consultant on 2026-10-07 (ledger 511), shown reachable by po10-obj the same day and is pre-existing since step 4 landed (98fdf69cc); it closed when the reference began to be let go with interrupts open and a masked close to stop the machine (FX-0535). F-63, the queue from the chardev core to `nvrm` able to grow without bound under a spin lock, because a request abandoned before its turn stayed queued while new ones were admitted, was found by the certification consultant's review of NVIDIA's N10 text on 2026-10-05 and is pre-existing since N1e (2026-10-03); it closed the same day, when abandoned requests began to leave the queue and admission to count the queue against its room, with stage 10's chardev self-check requiring the bound. F-62, coverage evidence two landings left uncarried, so that `TRACEABILITY.md` read four verified requirements as not reached and one unverified one as reached, was found by the C1 work on 2026-10-05 and closed the same day, with the evidence carried again and a gate that fails when the kernel moved a line the evidence names and nobody carried it. F-61, every display driver able to read the pixels of every card buffer through `vmo_read`, which needs only the `READ` the card VMO is handed with, was found by the certification consultant's review of NVIDIA's N6a on 2026-10-03 and is pre-existing since the display core landed; it is open, and `docs/DISPLAY.md` §2.1's promise that a driver cannot see the pixels is false until it closes. F-60, a member leaving its speculation domain whose leave may miss a processor that is installing the member's space at that moment, so that the processor runs it after the leave with no barrier, was found by the certification consultant's review of `docs/OPAQUE-KERNEL.md` §9.8 on 2026-10-02 and is pre-existing since the domain landed (bf9efba95); it was open on x86-64, ARMv7-A and in the Rust memory model, and closed on 2026-10-03, ahead of §9.8's piece 2f, when the leave began to publish the domain before its scan and grace period, and every processor answering that grace period to compare its own last domain with it. F-59, a pin a live driver closed on an untranslated domain kept for good -- an unbounded leak before NVIDIA's N0f gave each device a pin budget, and since then a device that stopped pinning after enough attaches -- was found by the certification consultant's review of N0f's fix-forward on 2026-10-02 and is pre-existing; it closed the same day, when such a pin began to be given back at once and a dead driver's pins there to be quarantined and released at the next HELLO. F-58, VT-d's table writes reaching a unit whose walk does not snoop only through the processor's caches, so that a cleared entry could still be walked after its invalidation, was found by the certification consultant's review of the NVIDIA N0g design on 2026-10-02 and is pre-existing; it closed the same day, when every entry and every fresh table began to be cleaned to memory before it is published on such a unit, and an SMMUv3 without coherent walks began to be refused. F-57, a device a ring-3 driver controls able to raise any interrupt vector on x86-64 -- in any delivery mode, NMI, SMI and INIT among them -- because no interrupt remapping is programmed, was found by the certification consultant's review of `nvidia-n0` on 2026-10-02 and is pre-existing; it closed on 2026-10-03 with NVIDIA's N0g, where the machine's interrupts are isolated: every message remapped through an entry that checks its requester, compatibility format blocked on every unit, on bare metal with VT-d interrupt remapping and on the gates' patched QEMU; a GICv2m frame's residual stays recorded apart, in T.DMA path 6. F-56, the btrfs crates joining the item on 2026-10-02 without its evidence -- no structural coverage, requirements traced in part, 166 allocations still fatal and 19 name matches awaiting their arguments, no overflow lint, and two unsafe infrastructure crates in no ring -- was opened by the certification consultant the same day; its allocation gap closed the same day too, when the write path's allocations were made fallible and the reader's name matches argued. F-55, a system call copying from mapped device memory through the direct map, which stopped the machine when the window lay past the direct map, was found by os-fd on the Venus desktop on 2026-09-30 and closed on 2026-10-01 when the user-copy paths began refusing device memory with `EFAULT` through a checked alias; the render node may be opened to users as far as it is concerned. F-54, a channel read answering that its peer had closed while the peer's last message was still queued, was found by FX-1151's investigation of the net ring's check under WHPX and closed on 2026-09-29 by reading the peer's flag before the queue; the certification consultant recorded it on 2026-09-30, after the fix had landed without review. F-53, `docs/INIT.md` promising that init remounts `/` and `/data` read-only at shutdown when the kernel refused every `MS_REMOUNT`, was found by the certification consultant's review of the namespaces design and closed on 2026-09-28 with the per-mount flags of `docs/NAMESPACES.md` N1. F-48, an ARMv7-A signal handler installed without `SA_RESTORER` killed when it returned, because its return sequence was on a stack no page of which may run, was found by the W-8 reading of arch/armv7a and closed on 2026-09-27. F-50, the GICv2 distributor's read-modify-writes unlocked, so that two cores enabling neighbouring lines could leave a shared interrupt routed nowhere, was found by the W-8 reading of arch/arm_common and closed on 2026-09-27. F-47, the Security Target claiming seventeen SFRs without saying whether their dependencies were met, was found and closed on 2026-09-27 with a dependency table that justifies the three unmet ones; F-52, the conformance claim naming no CC version, was found the same day and waits on the Security Target's owner. F-21b, the TOE claiming no audit, closed on 2026-09-27 when the audit record of the TSF's own decisions was built and claimed (FAU under O.AUDIT) and authentication was the environment's (OE.AUTH). F-44, the barrier of the virtqueue the item drives left empty, so that an Arm core could let the device see an index before what it publishes, was found and closed on 2026-09-27, on an argument no emulator can test. F-45, the virtqueue indices the device shares read and written a byte at a time, was found by the stage 10 seam investigation and closed on 2026-09-27. F-43, O.WXN and ASR-2 claiming W^X for every mapping when a program may map its own pages writable and executable, was found on 2026-09-27 and waits on the customer's choice between enforcing it and narrowing the claim. F-42, a channel write refused for memory closing the handles it carried, was found by the F-10 coverage work and closed on 2026-09-27. F-13 was measured on 2026-09-27 and stays open: 37.5%, 32.6% and 28.7% of the item's object-code decisions, guards left out, took both ways on x86-64, AArch64 and ARMv7-A, and 50.2%, 48.6% and 48.8% counted by source line. F-26 closed on 2026-09-27 when every unsafe site in the item was traced to one of fourteen obligations, each tied to the requirement or hazard it serves, and the gate began refusing an untraced one. F-41, a page `mprotect` made writable after a `fork` writing into the other process's copy, was found and closed on 2026-09-27. F-10 was re-measured on 2026-09-27 over the checks written for it module by module: 89.5% of the certified item's statements on x86-64 (90.1% at its re-measure on e5f3110f, with the F-10 slices of native.rs and object/ in and 97 still needing a test, new code since measured for the first time), 90.2% on AArch64 and 84.8% on ARMv7-A, with 77, 146 and 130 still needing a test and every other unreached statement argued or put down to absent hardware. F-38, F-39 and F-40 were found by other work on 2026-09-26 and recorded by the certification review that work now goes through, and all three closed the same day with their fixes: F-39, a native process any user made running as root; F-38, a device model writing a dead driver's frames after they were given back; and F-40, a delegated job lifting its own limits, closed by a job right of its own for setting limits. F-37 closed when every kind of kernel heap a program can make and keep through the Linux personality was charged to its job against its memory limit -- thirteen kinds, each refused at the limit by a boot check while a sibling goes on -- and five leaks and missing checks the same audit found were fixed (2026-09-26); System V semaphore sets, undo records and blocked `semop` waiters, built on 2026-09-28, are a fourteenth kind, charged the same way, and System V shared memory segments, built on 2026-10-02, a fifteenth. F-35 closed when the job quotas were built -- a job's tasks, its user memory, its native objects and its share of a processor, each refused at its limit by a boot check while a sibling job goes on -- and `FRU_RSA.1` was refined to exactly those; F-37 was opened the same day for what they leave out, the kernel heap a job drives through the Linux personality (2026-09-26). F-36, a user page table freed before the shootdown that another processor's walk caches still needed, was found and closed the same day, and F-23's gate was found blind to a load file the item's own `process_create` runs, and was made to read it (2026-09-26). F-35 was opened when the vulnerability analysis was read against the code: the job quotas the Security Target claims for T.EXHAUST are not built (2026-09-26). F-23 closed when every allocation in the item was made to report failure, with a gate that counts the ones that do not (2026-09-26). F-10 is re-measured at 74.7% on x86-64, 73.7% on AArch64 and 70.9% on ARMv7-A, the 81.9% published before having been wrong, and then at 82.2% on x86-64 once two more defects of the tool were fixed and x86-64's architecture code, `trap` and `smp` were covered or argued statement by statement, F-07, F-09 and F-33 closed, which leaves the boundary with no upward reference, F-31 closed when its layout half, KASLR, was built after its side-channel half, and F-34, a writable alias of the kernel's text in the direct map, was found and closed the same day (2026-09-26). No finding here is closed by argument:
a finding closes when the thing it describes stops being true and something in
the build says so.

**Each entry states its state on the line under its heading (2026-12-09,
F-137):** `*State: open, <severity>.*` or `*State: closed.*`, the severity one
of the five below. `tools/common/check/check-findings-register.py`, a step of
`cargo xtask check` and `check-docs`, derives the counts from those lines and
fails when the sentence above, the severity row, an id list under it or the
[README](README.md)'s line differs, when an open entry stands under
"## Closed", or when a State line and the bold words of the paragraph under
it disagree (a finding opened again says "Reopened" there). Whoever files,
closes or reopens a finding changes its State line with the four counts. The
lines were written on 2026-12-09 by agent d08f from the id lists below, each
read against its entry (44 open, 91 closed, of 135). The same day F-76 moved to
section A, F-75 and F-115 to section B and F-61, F-71 and F-72 to section E,
each entry byte for byte, since all six are open and stood below "## Closed";
and a second "## F. Organisational" heading with its two lines, pasted into
"## Closed" by 6c780c88c on 2026-10-14, was taken out.

**Numbers reserved and not yet filed (2026-09-27).** Each is a defect already
confirmed, whose entry lands with its fix: **F-49**, ARMv7-A's
`psci_system` not declaring `r12` clobbered where `psci_call` does; not yet
fixed. **F-51**, the manifest's `checks.rs` test-file pattern counting the
self-check switch (`src/kernel/core/checks.rs`, product code) as verification;
closes with W-8's boot slice 21b. **F-74** (2026-10-14, Moderate, the
certification consultant's ledger 1057), the kernel writing no
machine-check bank control (`MCG_CTL`, `MCi_CTL`), so whether an
uncorrectable error is signalled as `#MC` at all rests on firmware's bank
enables; closes by build plus argument and a BACKLOG hardware row. F-127, a user kernel's bridge that stops carrying a driver's packets to a core after one refusal at the core's port; a latency cliff while the cores recheck, no sighting in a row; Low; reserved 2026-11-26 (ledger 10451), not filed on 2026-12-09: parked behind WZ.6 and `max`'s own rows (ledger 10479, `docs/BACKLOG.md`), to be filed with its fix. Until they are filed the tally above
does not count them. (F-58, reserved here on 2026-10-02, and F-64, reserved
on 2026-10-05, are filed below.)

**Severity.** *Blocking* — a rating cannot be claimed while it stands.
*Major* — a named objective is unmet. *Moderate* — an objective is partially
met or met without evidence. *Minor* — a defect with no objective attached yet.

**Counting.** The row below counts an open finding once, under the highest
grade it carries for any profile; an entry graded differently by profile
says so in its own text (the certification review's ruling, ledger 11094:
F-13 is Informational for `present` and counted Major for `max`, as F-131
and F-132 are Major on `max` alone).

| | Blocking | Major | Moderate | Minor | Informational |
|---|---:|---:|---:|---:|---:|
| Open | 2 | 21 | 18 | 5 | 0 |

Counted from the open entries on 2026-11-25, by the certification review of
the audit's landing (ledger 10024, K6); the row had summed to 22 of 33 open
before it; F-122 added, Moderate, by its filing on 2026-11-26 (ledger 10144), and taken out at its closing the same day (ledger 10178). F-128, Moderate, filed and closed in one landing on 2026-11-26 (ledger 10673, 10688), never in the row. F-148, Major, filed and closed in one landing on 2026-12-11 (ledger 11843, 12023), never in the row. F-150, Minor, filed and closed in one landing on 2026-12-11 (ledger 12034, 12089), never in the row. F-153, Minor, filed and closed in one landing on 2026-12-20 (ledger 12594, 12623), never in the row. F-154, Major, filed and closed in one landing on 2026-12-22 (ledger 12774), never in the row. F-155 and F-156, Major, filed and closed in one landing on 2026-12-23 (ledger 12779, 12783), never in the row. F-157, F-158 and F-160, Major, F-159 and F-161, Moderate, and F-162, Minor, filed and closed in one landing on 2026-12-23 (ledger 12792, 12793, 12794), never in the row. F-164, Moderate, filed and closed in one landing on 2026-12-23 (ledger 12799, 12803), never in the row. F-165, added as Moderate by its filing on 2026-12-23 (ledger 12801) and taken out at its closing, as Major, on 2026-12-24 (ledger 12814). F-166, Major, filed and closed in one landing the same day (ledger 12815), never in the row. F-129, Moderate, filed and closed in one landing on 2026-11-26 (ledger 10735, 10859), never in the row. F-130 added, Moderate, by its filing on 2026-11-26 (ledger 10906), and taken out at its closing the same day. F-131 and F-132, Major, F-133 to F-136, Moderate, and F-137, Minor, added by their filing on 2026-12-09 (ledger 11016). F-13 moved from Informational to Major on 2026-12-09, graded for `max` as a floor (ledger 11051). F-141 added, Moderate, by its filing on 2026-12-09 (ledger 11139). F-137, Minor, taken out at its closing on 2026-12-09 (ledger 11094). F-138 and F-140, Moderate, filed and closed in one landing on 2026-12-09 (agent d08b), never in the row. F-139 and F-143 added, Moderate, by their filing on 2026-12-09 (agent d08b, ledger 11295). F-144, Major, filed and closed in one landing on 2026-12-09 (agent d10s, ledger 11422), never in the row. F-145, Major, filed and closed in one landing on 2026-12-09 (agent d10g, ledger 11524), never in the row. F-146, Minor, filed and closed in one landing on 2026-12-11 (agent d11t, ledger 11713), never in the row. Blocking: F-27, F-28. Major: F-10, F-11, F-13, F-14, F-15, F-16, F-17,
F-56, F-76, F-84, F-85, F-86, F-87, F-88, F-89, F-95, F-118, F-119, F-131, F-132, F-173. Moderate:
F-18, F-19, F-24, F-29, F-30, F-43, F-52, F-61, F-72, F-111, F-115, F-120, F-134, F-136, F-139, F-141, F-143, F-163.
Minor: F-71, F-81, F-82, F-108, F-142. Informational: none.

Blocking: F-27 and F-28 — independent assessment and a quality management
system. Both need an organisation; neither is a defect in the code.

F-20 and F-22 were on this list until 2026-09-25, when the element was
documented as a *safety element out of context*
([SAFETY-MANUAL.md](SAFETY-MANUAL.md)) and their element-level halves were
written. The system-level halves are exported to the integrator as assumptions
of use, which is how every general-purpose certified kernel handles them.

---

## A. Boundary integrity

Measured by `tools/common/check/check-item-boundary.py`; **no upward references**, from
94 in 28 files when the audit began. The debt register in
`tools/common/data/certification-item.json` is empty since W-5 closed F-07, F-09 and F-33
(2026-09-26), and stays, empty, so that a new upward reference has to be argued
into it against a finding. `main.rs`'s 38 edges into the load are recorded
beside it, not in it: they are the composition root's ([ITEM.md](ITEM.md) §2).

**Every count this section gave before 2026-09-26 was a lower bound** -- the
29, and the 62 the audit started from. The gate matched the text
`crate::a::b` and nothing else, in source whose strings it found with a
pattern that mis-paired quotes after a `\`-newline continuation. Three kinds of
edge were invisible to it:

* **a nested `use` group.** `use crate::syscall::{exec, process}` was read as
  `crate::syscall`, the item's own dispatcher; `devmgr.rs` has exactly that;
* **a path through a name.** `syscall/mod.rs` declares `mod exec;` and calls
  `exec::sys_execveat`, and a file that writes `use crate::syscall::fd;`
  and then `fd::arg(..)` names `fd` either way. The old gate saw the second
  kind only at the `use`, and the first not at all: `syscall/mod.rs` was
  measured as naming one load module, and it names 21;
* **code read as a string.** After the first continuation in a file, the
  string pattern took code for literal text. All five of
  `arch/x86_64/paranoid.rs`'s references were in such a stretch.

The gate now resolves names the way the compiler does, short of type
checking: every `use` tree however nested, `crate`, `self` and `super`, names
bound by `use` or declared by `mod`, and `pub use` re-exports followed to the
module that defines the item. Re-measured on the same tree the register went
from 29 to 56 -- 20 more under F-09, 2 under F-07 and 5 under a new F-33 --
and none of them is new coupling. The audit's own starting tree, re-measured
the same way, has 94, not 62; the 38 paid down since are real, and F-01 to
F-08's closures stand, since each removed edges the old gate could see and the
new one confirms are gone.

### F-01 — the `Process` type is a core concept living in the Linux personality
*State: closed.*

**Closed 2026-09-26** by W-1, as a split rather than a move.

The finding was that the core named `syscall::process` -- 2,229 lines of
`fork`, `wait4` and signal bookkeeping -- because a process *is* the container
the core isolates, and the type lived in the personality. It was 10
references: 2 from the core and 8 from the item ring.

The core half is now `src/kernel/core/object/process.rs`: the address space, the
pid, the start time, the handle table, the job, and how the process ended,
with `ProcessRef`, `Control` and the pid table. The POSIX process contains it
and adds the descriptor table, the filesystem context, the signal state,
`brk`, the credentials, the family and the threads, none of which the core
type can reach. Where the core must hold a process whole it holds a `Host`, a
trait of five methods the personality implements; the scheduler holds a
thread as a one-method `UserThread`. IMPLEMENTATION.md W-1 has the design.

Of the 10 references, 4 are gone: `object/job.rs`, `object/mod.rs` and
`syscall/futex.rs` no longer name the personality, and `syscall/registry.rs`,
whose table moved into the core, went to `load` with the typed lookup it kept.
**The other 6 were not made to point into the core, and this entry does not
claim they were.** They are item-ring files naming the POSIX process for POSIX
state -- `brk`, the fd table, credentials, the dispatcher's `current()`, the
POSIX thread's signals, the Linux loader -- which is not the core-concept
defect this finding described. They are refiled where the register already
describes them: five under F-09 and `syscall/native.rs`'s under F-07.

*Verified by:* no `F-01` entry in `tools/common/data/certification-item.json`, and
nothing under `object/` or `sched/` naming `syscall::` in `check-item-
boundary.py --report`; the full boot gate row, `test-threads` and `test-jobs`.

### F-02 — the trap return path calls signal delivery directly
*State: closed.*

**Closed 2026-09-25.** Six of the seven references are gone. The frame types
`arch/*/signal.rs` needs moved to `src/kernel/core/signal_frame.rs` in the core, and
the three functions the trap return called are now reached through
`crate::trap::ReturnPath` — a struct of three function pointers the personality
registers at boot, held in an `AtomicPtr` rather than a lock because it is read
on every return to user mode.

A kernel whose personality registers nothing now returns to user mode directly,
which is the property that makes the core independently analysable.

Verified by booting all three architectures, since signal frames are
architecture-specific and the change touched every one.

### F-02a — a fault becomes a signal by an upcall from the core
*State: closed.*

**Closed 2026-09-25**, and it did not need F-01 first after all.

`ReturnPath` gained a fourth entry, `fault_signal`, and a core-owned answer
type `FaultOutcome` with three cases — delivered, ended with a pid, or no
process. `Posted` and `Origin` stay on the personality's side of the interface,
which is the whole point: a trap path that had to name them would be back where
F-02 started.

The fault *resolver* needed no interface at all, only a better question. It was
asking the Linux personality for the current process in order to reach its
address space; the scheduler already knows which address space is running, and
sets it from that same process when the task is made. `sched::current()
.address_space()` is both correct and more honest about what the fault path
means.

**`trap.rs` now names nothing above the core.** All three of its references —
`syscall::deliver`, `syscall::signal`, `syscall::process` — are gone, and the
most trusted file in the kernel is clean. Verified by booting all three
architectures with the fault path exercised: the `signal pid N ended by signal
11` lines still print, with the right pids.

### F-03 — architecture modules name the personality's `StatLayout`
*State: closed.*

**Closed 2026-09-25.** The `StatLayout` enum moved to `src/kernel/core/arch/mod.rs`,
beside the other ABI facts the facade carries; its `impl` stayed in
`syscall/stat.rs`, which is legal within a crate. Data in the core, behaviour
in the personality, and the dependency now points downward. 62 upward
references became 59.

### F-04 — the core device registry names STM32MP1 board support
*State: closed.*

**Closed 2026-09-26.** All six of the manifest's F-04 entries are gone: the
three from `device.rs` into `stm32mp1`, `stm32mp1_gpu` and `stm32mp1_usb`, and
the three from the item that reached the same board for its boot mode
(`power.rs`, `syscall/system.rs`) and its pixel clock (`syscall/native.rs`).

The registry now keeps a list of `BoardBinding`s: a binding number, a
`prepare` function that answers with registers, an interrupt, a DMA shape and
a line for the log, and the one clock a driver may set, if there is one. The
list is a `Hooks` (`src/kernel/core/hooks.rs`, core), a handful of `Once` cells
read without a lock, because board support waits on the timer while it
prepares a device. `stm32mp1::install` registers the display, the USB host and
the GPU, in the order their nodes were published before, and hands power the
function that writes U-Boot's boot mode. The registry mints the apertures and
the vector from what `prepare` says under the rules it applies to every node,
so board support still cannot hand a driver memory the kernel owns.
`device_clock` asks `device::board_clock` for the node's binding's clock.

Registration is one explicit call in `main.rs`'s `register_load`, before
enumeration, not a link-time table. The boot prints what was registered and
stops with FX-0006 if anything is missing.

*Not verified on the board.* QEMU's machines carry no STM32MP15 device tree,
so under every gate the three bindings find nothing. The DK1's display, USB
host and GPU were not enumerated again on hardware for this change. The path
is the old one reshaped -- same order, same minting, same log lines -- and the
next board session should confirm that the `display`, `usb` and `gpu` lines
are unchanged.

### F-05 — `claim.rs` names `block_ring`
*State: closed.*

**Closed 2026-09-25.** Only the `StillServed` enum was wanted, and it belongs
to the claim rather than to the ring: a quiesce asks whether anything still
serves a node, and the answer must not depend on which uncertified subsystem
happens to be serving it. Moved to `src/kernel/core/claim.rs`; `block_ring`,
`render`, `display` and `native` now answer with the core's type.

### F-06 — core names two item-ring modules
*State: closed.*

**Closed 2026-09-26** by W-1. The three references were `object/job.rs` to
`syscall::registry`, to find a job's members, and `sched/mod.rs` and `sched/
task.rs` to `syscall::thread`, because a task held the POSIX thread. The pid
table is the core's now, and a task holds a `sched::UserThread` -- the
scheduler's view of a thread, which is the process it runs in and nothing
POSIX. Inner-ring only, so no present rating moved; it is the ratchet's path
to an EAL6+/ASIL D `core`, and `object/` and `sched/` now name nothing above it.

### F-07 — the native ABI dispatcher fans out across the load ring
*State: closed.*

**Closed 2026-09-26** by W-5. All 12 references are gone: 10 from
`syscall/native.rs` into `block_ring`, `net_ring`, `fs::cgroupfs`, `display`,
`render`, `input` and the personality's `exec`, `load`, `fd` and `process`,
and 2 from `devmgr.rs` into `syscall::exec` and `syscall::process`.

The item defines three interfaces and the load registers into them from
`main.rs`'s `register_load`, as F-04 and F-08 did:

* **A table of handlers** for the six calls that are about a subsystem above
  the item -- `block_ring_create`, `net_ring_create`,
  `display_control_create`, `render_control_create`,
  `input_control_create` and `job_for_cgroup` -- keyed by call and
  registered by the subsystem (`native::serve`). The device handle, its
  `MANAGE` right and the driver's handle stay in the item
  (`native::control_channel`); only the channel is the subsystem's to make.
* **`native::Processes`**, which the Linux personality lends from
  `syscall/launch.rs` beside init's `Launcher`: load an image into a new
  process, and claim, prepare and start it with an argument taken between
  the prepare and the run. `process_create`, `process_start` and `devmgr`'s
  own start all use it; the job, the rights and the handle move stay in the
  item.
* **`native::Server`s**, which a quiesce waits out and releases in the order
  registered: the block ring, the net ring, the display, the renderer, input
  and audio, at most eight.

The dispatcher finds its caller through the scheduler's `UserThread` and hands
handlers the core's `Process`, and the table's the caller as a `Host`.

*The guarantee the `match` gave.* It was exhaustive, so an unanswered call did
not compile. It still is, for every call the item answers. The ones it leaves
to the table are checked at boot instead, on every boot: `main.rs` stops with
FX-0006 if any has no handler, and says what it found (*"10 native calls
answered above the item, 6 subsystems a quiesce waits out"*). The table is
searched by the decoded call, never indexed by a program's number, so F-31's
clamp in `decode` is still the only bound a misprediction could cross.

*Verified by:* no `F-07` entry in the manifest, and nothing from `native.rs`
or `devmgr.rs` above the item in `--report`; the full boot gate row, in which
devmgr starts its drivers through `Processes` and the block ring's check
drives the table, and `test-net`, which makes a net ring through it.

### F-08 — bring-up and power name the filesystem
*State: closed.*

**Closed 2026-09-26.** All six entries are gone, from `init.rs`, `power.rs`
and `devmgr.rs` into `fs`, `fs::root_disk`, `fs::data_disk`, `block_ring` and
`syscall::load`. Each consumer in the item now defines what it needs, and the
load ring registers into it from `main.rs` before the first use:

* **Power** keeps a list of `Flush`es -- a mount point and a commit -- and
  commits every one, in the order registered, before the machine stops.
  `fs::install` registers `/` and then `/data`, so a power-off still commits
  both before power goes, in the old order. `test-shell`'s `/data/k7`
  surviving `poweroff -f -n`, and `test-powerfail`, both pass.
* **Init** decides which program runs and says how it ended; how a program is
  opened and started is a `Launcher` that `syscall/launch.rs`, in the load
  ring, registers. That also removed `init.rs`'s use of `syscall::exec`,
  which the gate never reported (below).
* **`devmgr`** reads its program and drivers through a `ReadFile` the
  filesystem registers. `location_of` -- the PCI location devmgr's messages
  and every ring's HELLO name a device by -- moved from `block_ring` into
  `devmgr.rs`, and `block_ring` re-exports it.

`main.rs` checks, on every boot and before anything uses them, that a flush,
the launcher and the reader are registered (FX-0006).

*What the gate did not see.* When this closed, two kinds of edge from the item
into the load ring were invisible to `check-item-boundary.py`, and closing
this finding did not claim them. Both are measured since 2026-09-26. The
`use crate::syscall::{exec, process}` in `devmgr.rs` is F-07's, where its two
edges are now filed. And `main.rs`, the crate root, calls the load ring by
bare module paths (`fs::install`, `syscall::launch::install`,
`stm32mp1::install`, `fs::init`, `fs::root_disk::init`): those are the
composition root's 32 edges, listed in the manifest apart from the debt
register ([ITEM.md](ITEM.md) §2). None of it was F-08's: `init.rs` and
`power.rs` name nothing in the load by any route.

### F-09 — item-ring syscalls reach personality modules
*State: closed.*

**Closed 2026-09-26** by W-5. All 39 references are gone: 3 from the `arch`
trap entries into `syscall`, 21 from the Linux dispatcher `syscall/mod.rs`,
and 15 from `syscall/{futex,limits,memory,system,thread}.rs` into the
personality's state. Each part took a different answer, because each was a
different question.

* **The trap entries** now call `crate::trap::system_call`, which answers
  through a `SyscallEntry` the core holds in a `Once` and `main.rs` registers
  (`syscall::dispatch`), beside the `ReturnPath` the personality registers
  for the way back. `SyscallArgs` and `Outcome`, the trap path's own contract,
  moved into `trap.rs`. With nothing registered a call is `ENOSYS`.
* **The Linux dispatcher** is split where the item's job ends. `syscall/mod.rs`
  keeps the way in, the native range, and the Linux number decoded by
  `arch::decode_syscall` with F-31's clamp in front of the table; it hands the
  decoded call to a `Personality`, a trait the item defines, which
  `syscall/linux.rs` -- the routing through the personality's modules, in the
  load ring -- implements. `main.rs` composes the two at compile time,
  registering `dispatch_with::<Linux>` as the core's entry.
* **The five files** were each asked this entry's question -- does the state it
  wants belong in the core, or is the file the personality's -- and each is
  the personality's: `futex(2)`, the rlimits and `sched_*` calls, `mmap`'s
  argument decoding onto the core's `AddressSpace`, `uname`/`sethostname`/
  `reboot(2)`'s checks over POSIX credentials, and the POSIX thread. Nothing
  in the core or the item calls them once the Linux dispatcher is above the
  item, so they moved to `load` in the manifest with no code change and no new
  edge. [ITEM.md](ITEM.md) §2 argues the move file by file.

*What the item gave up.* The item ring's product code went from 10,578 lines
to 8,002; the five files were 2,330 of it, and the Linux dispatcher's routing
most of the rest. None is
code the Security Target's claims rest on: it names the personality a threat
agent outside the TSF, and its quota is the job's, in the core. The credential
checks in `limits.rs` and `system.rs` are the personality's policy over
identities the ST claims nothing about. What that does mean, and did before, is
that load code runs in ring 0 and shares the kernel heap: `futex.rs`'s waiter
allocations are program-driveable, and since F-23 closed for the item they are
among the load's allocations that still stop the machine when the heap refuses
them (FX-0008, AoU-5).

*Cost.* Each system call now pays one indirect call, through the core's
`Once`, where it paid none. The first shape held the personality in a second
pointer, and that showed: two million `read`/`write` calls under KVM (busybox
`dd bs=1`, 54 runs each, alternating boots) took a median 1.244 s against
1.185 s, +5.0%. Composed at compile time instead, 1.257 s against 1.242 s,
+1.2% (minimum +1.8%), which is inside this host's noise; the commit
"Compose the Linux personality with the dispatcher at compile time" has the
table. No lock and no allocation were added to the path.

*Verified by:* no `F-09` entry in the manifest, and nothing from `arch/` or
the item above its ring in `--report`; the full boot gate row, `test-threads`,
`test-jobs`, `test-net`, and `test-boot --mitigations off`.

### F-33 — a core self-check loads a Linux program
*State: closed.*

**Closed 2026-09-26** by W-5. All 5 references are gone: `arch/x86_64/
paranoid.rs` no longer names `syscall::exec`, `syscall::image`, `syscall::load`,
`syscall::process` or `fs`.

The x86-64 NMI and `#DB` entry's boot check -- which builds an ELF, loads it
with the Linux loader and starts it, to prove a breakpoint in the `SYSCALL`
trampoline fires and returns with the kernel's `GS` -- moved whole into
`arch/x86_64/paranoid/check.rs`. That is the first of the two ways this entry
said it could close: the file matches the manifest's `check.rs` test pattern,
so it is counted as the verification it is, and reaching the load ring for a
fixture is what a check may do. It is a child of the entry's module, so it
reads the entry's counters without the entry exporting them. The entry keeps
only `debug_hook`, which its own handler runs. The boot's lines are unchanged.

**2026-12-09, the trace's half worked, not closed; the image gives a larger
figure than the lists** (agent d08f, who did not write this finding;
ledger 11139). Reproduced: `check-evidence-homes.py` reads 49
and 458, and `nm -C` finds no symbol of `ferrix_kernel_load` or
`ferrix_kernel_raised_checks` in the two images the audit names (copies
with the sha256 it records).

What the landing adds. `tools/common/gen/gen-built-checks.py` reads a
profile's kernel image, by the line table of its loaded text, and records
for every function that carries a `/// Verifies:` tag in a kernel check
file whether the image holds an instruction of it.
`cargo xtask test-built-checks --kernel-profile max --arch aarch64` builds
the profile's kernel and fails when the image and the record differ. The
record is [built-checks-max-aarch64.json](built-checks-max-aarch64.json),
and `check-traceability.py` gives [TRACEABILITY.md](TRACEABILITY.md) a
column for it beside the architecture columns, headed "`max` debug image,
AArch64", with a summary under "What the `max` debug image, AArch64
holds".

Which image. The record says so itself (`measured_on`, `built`), and
TRACEABILITY.md repeats it; read it there, since the record is written
again whenever its form changes. As it landed (d47e2ee55) it was of the
debug kernel built by gate `d08f-t2-rec`
from commit 0accec687, the commit before the one that adds the record, in
the gate's slot 1 (`/home/sebastian/Documents/projects/os/ferrix/.claude/worktrees/os7c-n4`,
which the record's `built` field carried; rustc 1.99.1), sha256
`27637b4d6efe4fe682a60bebcd71819537d399b2c9a6059a5a97797a26d03e50`.
It was written again on 2026-12-09, from another gate build of the same
kernel sources, to carry the digest over the image's loaded bytes (F-141's
note of that day): the lists are the same, 156 held of 761, and the file's
digest is another, since the slot was.
A file digest is of one image and names no source state: the kernel's
digest follows the directory it was built in (F-141, filed with this
landing, has the table of six builds and what differs). The audit's debug
image of e29336d25 (`5b0a470c...`, the one gate `d08a-base-flags-a64`
booted) was built in slot 2 from the same kernel sources, `git diff
e29336d25` over `src/kernel` and `src/lib` being empty at this landing: it
has another digest and the same `held` and `absent` lists, which the
record first written from a build with that digest (gate `d08f-tp2-rec`,
slot 2, a draft of this landing) shows, its `checks` equal to this one's. So `test-built-checks` compares the
architecture, the cargo profile and the two lists of every file, never the
commit or the digest, and prints the digest of the image it read and
whether it is the record's as a line that fails nothing. The stamp says
the tree was not as committed and names `Cargo.lock`: in a gate's slot
cargo rewrites the stale tracked lock (`docs/BACKLOG.md`, "`check-docs`
leaves `Cargo.lock` modified", which agent d08c works this night), and the
matrix repeats that.

What it reads. The image holds 156 of the 761 tagged functions in kernel
check files. Of the 1,778 requirements:

| By `max`'s AArch64 debug image | High | Low | All |
|---|---:|---:|---:|
| a tagged in-kernel check is in the image | 33 | 228 | 261 |
| none in the image; an xtask gate names it | 22 | 97 | 119 |
| none in the image; a host test names it | 21 | 223 | 244 |
| named only by in-kernel checks the image does not hold | 66 | 547 | 613 |
| named by no check (the baseline) | 55 | 218 | 273 |
| not asked: scoped to `personality=kernel` | 1 | 19 | 20 |
| not asked: the unit is another architecture's | 0 | 248 | 248 |

**Two figures, and what each sees.** The lists see tags by the file they
are in: 507 ids whose every tag in `src/kernel/core` is in a file of the two
crates that leave with the load, 476 by every tag in the tree, 408 of
those an AArch64 image's (above). The image sees what was linked: **613**
requirements asked of `max`'s AArch64 kernel are named only by in-kernel
checks it does not hold. Of the 507 on the lists the column reads 410 as
not in the image, 65 as another architecture's, 1 as out of scope, and 31
as an xtask gate's or a host test's (14 and 17; the 31 of the paragraph
above). The other **203 of the 613 are on neither list**, 21 of them
high-level: their checks sit in files that stay in the kernel's own
crates, the build compiles them, and the linker drops them because nothing
in a `personality=user` kernel calls them. `pub mod stages_check;`
(`src/kernel/core/main.rs` line 100) and each call into it are under
`#[cfg(ferrix_load_built = "ring0")]`, and `src/kernel/build.rs`
(`load_built`) sets `none` for `personality=user`. Three of them, from
three files, each with one caller in the tree:

| Check (tags) | Its one caller | `nm -C`, debug and release |
|---|---|---|
| `mm::check::memory_check`, `mm/check.rs` 387 (`H.MEM.14`, `L.mm.13`) | `stages_check.rs` 21, in `check_allocators_and_traps` | 0 and 0 |
| `user::check::run`, `user/check.rs` 57 (`L.user.101`) | `stages_check.rs` 298, in `check_user_memory` | 0 and 0 for `user::check::` |
| `object::reserve_check::run`, `object/reserve_check.rs` 103 (`H.QUOTA.17`, `L.object.222`, `L.object.223`, `L.object.225`, `L.user.145`, `L.mm.81`) | `stages_check.rs` 1773 | 0 and 0 for `object::reserve_check::` |

`nm -C <image> | grep -c stages_check` is 0 in both images. The same
command finds what the image does hold: `mm::check::sweep_w_xor_x` once in
each, `sched::check::` 167 times in the debug image and 73 in the release
one. Those counts are from the audit's two images of e29336d25: debug
`5b0a470c...`, built in the gate's slot 2, and release `04118449...`, built
in slot 4. Neither is the image the record was of when it landed, the
slot-1 build `27637b4d...` of the same kernel sources; on a copy of that one the same
commands give the same counts as on the audit's debug image (0 for
`stages_check` and for the three checks, 1 and 167 for the two controls;
taken 2026-12-09, after the record landed).

What the figures are not. They are by the **debug** image, and the image
offered for a claim is the release one (F-11: coverage measures the debug
profile, the item ships release). The release
image of the same commit holds 151 of the 761, the same less five
(`check_combining` in `device/check.rs`, `require_masked_byte_served` in
`iommu/check.rs`, `check_arena_refusal` in `mm/seal_check.rs`,
`an_underflow_is_refused` in `sched/preempt_check.rs`,
`migrating_shootdown` in `smp/check.rs`); no record of a release image is
committed (the record's file name has no place for the cargo profile;
`docs/BACKLOG.md`), and the requirement counts were not taken for it. **In
the image is not ran**: a function with an instruction in the loaded text
may be called by no boot, and no coverage run of `max` exists (F-132).
**"Held" is the widest reading**: one statement row of the loaded text
inside the function's lines, the function's own or an inlined copy's. It
can credit a remnant of a function and cannot miss a check the image
holds, so 156 is an upper bound and 613 a lower bound. The review read the
image a second way (ledger 11139): of the 649 recorded functions under
`src/kernel/core`, none of the 493 absent has a symbol in the image, 116 of
the 156 held have one, and 40 are held by line rows alone. "An xtask gate
names it" and "a host test names it" say that such a verifier carries the
tag, not which build it stands for, so **the rows are not to be added**:
261, 119 and 244 make no figure "verified for `max`". The requirements
asked of `max` that have no in-kernel check in its image are 613 + 119 +
244 = 976. A requirement counts once, by the strongest of its checks, so
one in the image may also be named by checks that are not.
`test-built-checks` is a row somebody runs through the gate; no step of
`check` builds a kernel, so nothing fails by itself when a change moves a
check out of the image. Until the row stands among `max`'s own gate rows,
the first clause of *Closes when* is not read as met and the record is a
dated record (ledger 11139 U1; `docs/BACKLOG.md`). `check` runs the script's
self-test, reads the record when it writes the matrix, and marks a tagged
check the record does not know as "not recorded".

Against *Closes when*, which this note leaves as written. The trace now
states the profile and a gate derives the column from that profile's
build, for `max` on AArch64 and for "compiles it" alone: "and a `max` boot
runs it" is unmet. The second clause is unmet and larger than its 439 by
the image's count: 613, of which 410 are on the lists. The third is unmet
(49 and 458). Emptying the lists would leave the 203, which no list
holds; the column is where they show. `docs/BACKLOG.md`'s "299" is
corrected in this landing (458 on `raised_only`). What a closing will be
held to, by the review (ledger 11139): 439 is the count of its day, not a
cap; each of the 363 requirements that rest on an xtask gate or a host
test is shown to stand for `max`'s build, or argued apart by name; and "a
`max` boot runs it" needs a coverage run of `max`.

### F-132 — `max` has no item definition: the manifest, the trace, the SOUP register and the coverage evidence describe `present`'s image alone
*State: open, Major.*

**Major**, opened 2026-12-09 (the second DO-178C audit, of `develop` at
e29336d25, agent d08e, ledger 11016). `max` builds on AArch64 since
2026-11-26, at level `none` and with no claim (`tools/common/data/profiles/max.toml`,
`docs/microkernel/FLIP.md`), and it is the one profile that will carry
DO-178C. The evidence for it is planned as M7's (`docs/MICROKERNEL.md` §6,
§8), so this entry records a known state and no new defect: it is filed so
that a row of OBJECTIVES.md can name what is missing and so that the figures
below are on record against a hash.

What the tree says the certified software is: `certification-item.json`
gives the rings `core` and `item` the level `present` and its reference
configuration the kernel profile `present`; [ITEM.md](ITEM.md) says "the
claims here are made of `present` alone"; [SOUP.md](SOUP.md) and
[TRACEABILITY.md](TRACEABILITY.md) do not name `max`; the coverage files are debug,
`coverage` and release builds, none of them of `max`. `docs/MICROKERNEL.md`
§6.3 decides that under the microkernel the certified set also holds the
partition manager, the loader library, the native runtime `rt`, `btrfsd`
and the block driver. No register lists those as item software.

What `max`'s image holds, read from the artifacts of two gates on e29336d25
(2026-12-08; `llvm-nm --print-size` for the text symbols, `llvm-symbolizer`
for the source file of each symbol's first address, so a function is
counted where it starts and inlined code is counted with its caller). The
debug kernel's sha256 is
`5b0a470c5d3abd9701371f63b82883b21884cd0e9c1251a55cd49314edda28ab`, the
release one's
`041184494b6d5e3cdeff234cb8ebbdd4353bfb9ba5604d9a57f1bab1842c12d3`, which
is the digest the release gate's own log prints for the kernel it booted:

| `max`, AArch64 kernel | debug (`d08a-base-flags-a64`) | release (`d08e-max-rel-a64`) |
|---|---:|---:|
| text symbols, bytes | 8,272, 1,711,028 | 2,480, 1,697,796 |
| kernel product files | 751,460 (43.9%) | 923,028 (54.4%) |
| kernel check files | 211,912 (12.4%) | 325,804 (19.2%) |
| first-party libraries | 298,096 (17.4%) | 138,904 (8.2%) |
| toolchain `core`, `alloc`, `compiler_builtins` (F-119) | 449,528 (26.3%) | 310,048 (18.3%) |

A check file here is a kernel source file whose path contains "check" or
"test": 34 files in the debug kernel and 28 in the release one, among them
`src/kernel/core/checks.rs`, the self-check switch (1,256 and 1,344 bytes),
which is product code (F-51). The check files are in the image because
`max` is built `checks=on`: the image that boots is the product and its
self-checks together, in both builds. In the release kernel a check
function holds the product code inlined into it, so its share by first
address is larger than the check source's own. In the debug kernel 183,624 bytes are from 19 libraries the manifest
holds as `unclassified_deps` (F-76's register), 76,484 from the allowlisted
infrastructure libraries and 37,988 from libraries classified into a ring;
no library is in no register at all. `btrfsd` in the same images: debug
2,487 symbols and 639,020 bytes, of which `src/lib/fs/btrfs` 304,212 and the
toolchain's `alloc` and `core` 257,816; release 731 symbols and 552,612
bytes, of which `src/lib/fs/btrfs` 381,128 and the toolchain 93,984. No
external crate is in either.

Coverage: [coverage-aarch64.json](coverage-aarch64.json) is a debug run of
2026-09-27, carried since by `carry-coverage.py`, and records
neither the commit, the compiler, the date nor the kernel profile it was
taken on. Of the 126 product source files with line-table entries in
`max`'s debug kernel (47 check files beside them), 56, holding 21,259 of
their 96,182 source lines, have no entry in it at all: every one was added
after that run. `coverage-owed.json` lists 68 landings unmeasured. There is
no coverage run of `max` and none of any release AArch64 kernel (F-11).

Not measured: the loader (`ferrix-boot.efi` has no ELF symbol table to
walk; its sources are `src/boot/common/uefi` and ten libraries, by its
dep-info), `rt`, the partition manager and the block driver; any x86-64
image, which `max` refuses to build.

DO-178C's planning data and its configuration index name the software the
objectives are shown for (tables A-1, A-8 and A-10). (From memory, not
checked against the text.)

*Closes when* the manifest, or a second one, defines `max`'s item (the
kernel files `max` compiles, the libraries, and the certified set outside
ring 0, each ring at `max`'s level) and a gate holds it to `max`'s built
images the way `check-item-boundary.py` and `check-kernel-shape.py` hold
`present`'s; ITEM.md, SOUP.md and the trace are written for it; and coverage
of `max`'s release image exists, stamped with its commit, compiler and
profile. That the image carries its self-checks is decided and argued, or
the offered image is built without them and the checks' evidence is shown
to hold for it. M7 by plan.

**2026-12-09, the file counts reproduced by another reading; preparation
only, the item definition is M7's** (agent d08f, who did not write this
finding; reviewed with its landing). On a copy of the debug image above
(`5b0a470c...`), by `coverage-report.py`'s line-table reader, which keeps
a row only when its address lies in the image's loaded text:

| Kernel source files of `max`'s AArch64 debug image | product | check | product files with no entry in coverage-aarch64.json |
|---|---:|---:|---|
| with a statement in the loaded text | 121 | 33 | 52, holding 20,833 of 95,372 source lines |
| with a row anywhere in the line table | 125 | 47 | 54, holding 21,152 of 96,109 |

A check file here is one `certification-item.json` classes as verification
code, which makes `src/kernel/core/checks.rs` product (F-51); by the
entry's rule, a path that contains "check" or "test", the first row reads
120 and 34, the 34 of the table above. The entry's 126, 47 and 56 are
close to the second row and not to the first: they count a file by any row
of the line table, and the linker leaves the rows of a function it drops
behind, relocated to a small offset from zero. So 4 product files and 14
check files are named in the image's debug information and have no
instruction in it, and the number of product files a `max` coverage run
would have to measure and today's file does not know is 52, not 56. The
differences between this reading and the entry's (125 against 126, 54
against 56) were not traced; the entry's used `llvm-symbolizer`.
`checks.rs` is counted as known here because the coverage file holds it
under `verification`, where it was classed when the run was taken.

This prepares the list an item definition would start from and decides
nothing: which of the 121 files are item software under `max`, and whether
the 33 check files that are in the image count with it, is the item
definition's to say. The reading is reproduced by
`coverage-report.py`'s `read_line_table` on the image and a count of the
paths under the kernel's roots; no script for it is in the tree.

**2026-12-11, requirements that wait on the item definition** (agent d11p,
at the certification review's word, ledgers 11656 N1 and 11750 N1a;
preparation only). The partition manager, `src/user/system/native/partmgr`,
is in no ring of `certification-item.json`, though BOOT-AUTHORITY §5 calls
the description "certified with the manager". So a low-level requirement
whose unit is the manager's code cannot name it: **L.object.389 and
L.object.391-395 with H.DEV.15** (NS-4a: the `SERVICE` row a unit holds,
handed files compared, the whole-service restart, the restart count, fresh
channels, the file server's kept channel) stand as BOOT-AUTHORITY §7's
tables and in `requirement-reservations.json`, not in the model, until the
item definition this finding asks for classes the manager (or names where
its requirements live instead). This decides nothing of that definition.
**L.object.324** (the kernel's `DEBUG_WRITE`), **L.object.325** (the
description's parser and its bounds, BA.6) and **L.object.386-388 and 390**
(`ferrix-partition-desc`'s version 2, its bounds and links, and the
services' promises the parser bounds and the kernel's
`promise_for_partitions` counts) are item code and do not wait on it: they
are owed into the model by whoever writes NS-6a's L.object.396-399.
Since 2027-01-02 no kernel links that parser (FIRST-PROCESS step 3c, ledger
12929): 386-388 and 390, with 378, 398, 399, 436 and 445, are the manager's
and wait on this finding as L.object.380-383 do; 325 is the device table's
reader, `ferrix-partition-held`.

### F-76 — the core and the item link 25 first-party libraries no ring classifies
*State: open, Major.*

**Found 2026-10-15, open** (found by bs-a writing the manifests of the
kernel split, `docs/KERNEL-CRATES.md` S3; confirmed in the code and
reserved by the certification consultant, ledger line 1585; pre-existing).

**Major**, the certified item, every architecture. Until the split the
kernel was one package whose manifest named every library it links, and
no gate asked which ring a library is in unless a classified crate depended
on it. The split gave the core and the item manifests of their own, and the
dependency rule (ledger 1531, D2) then asked: the core's files name 21
libraries and the item's 16 that `tools/common/data/certification-item.json`
classifies in no ring and does not allowlist -- 25 in all (`ferrix-acpi`,
`ferrix-audit`, `ferrix-blkring`, `ferrix-bootinfo`, `ferrix-cgroupfs`,
`ferrix-crng`, `ferrix-description`, `ferrix-devmgr-proto`, `ferrix-elf`,
`ferrix-fbtext`, `ferrix-fdt`, `ferrix-frame`, `ferrix-heap`,
`ferrix-kmem`, `ferrix-linux-abi`, `ferrix-native-abi`, `ferrix-objects`,
`ferrix-paging`, `ferrix-pci`, `ferrix-qr`, `ferrix-sched`, `ferrix-vdso`,
`ferrix-vfs`, `ferrix-virtio`, `ferrix-vma`), the heap and frame
allocators and the fair scheduler's logic among them. `ferrix-heap` holds the
per-processor heap cache too since 2026-10-30 (`CpuCache`,
docs/HEAP-CACHES.md), safe Rust and run under Miri; which ring it belongs
in is the customer's decision. Their code runs in the
item, and none of the item-scoped gates -- unsafe, panic, complexity,
fallible allocation, traceability, coverage -- reads it. Two of them break
the core ring's own rule that nothing in it depends on a filesystem,
which ITEM.md says `check-item-boundary.py` asserts rather than trusts:
`user/vmo.rs` and
`user/space.rs` use `ferrix_vfs::Errno`, and `object/job.rs` uses
`ferrix_cgroupfs::controllers`; the file-level rule did not see them
because a library in no ring is in no ring's way. ITEM.md §2 named five of
these crates (`ferrix-pci`, `ferrix-acpi`, `ferrix-paging`, and the two
allowlisted ones); F-56 is the btrfs crates' evidence, not this list.

The split does not hide it: each core or item kernel crate lists exactly
these libraries under `unclassified_deps` in `kernel_crates`, a register
of this finding's debt and not an endorsement. The gate fails a library
outside the list, the allowlist and the classified crates, and an entry
the manifest or the crate's files no longer need; the list may shrink
freely and grows only with a ledger line (ledger 1585, Q1).

*Note, 2027-01-02 (hang-watch, ledger 12938):* `arena_needed` and its two
constants went from the core's `mm/seal.rs` to `ferrix-native-abi` (`lift/arena.rs`), one of
these libraries, so that the native init holds what it hands on to the
kernel's own measure. `L.object.345` rests on it. The item's gates no longer
read it; each branch of it is still judged in the kernel, by
`mm::seal_check::check_arena_refusal`.

*Note, 2026-12-23 (oracle-direct, ledger 12786):* the split virtqueue left
`ferrix-virtio` for a crate of its own, `ferrix-virtqueue`, classed in the
item; the kernel ran it already and gains no code. The rest of `ferrix-virtio`
stays here, and part of it matters as much: `ferrix_virtio::pci` (`negotiate`,
`activate_queue`) writes the rings' addresses into the device, and
`L.held.4`, that a held device is opened reset and with the kernel's own
rings, rests on it.

*Note, 2026-11-12 (ef-30fps, ledger 8701 K8):* `L.user.236`, the kept
resident counts, rests on code in `ferrix-vma` (`src/lib/kernel/vma/src/
cover.rs`, the cover a view keeps), one of these libraries, and `L.user.238`
on its region totals; their units are named in the requirements only where
they are the item's own, and `Cover` is verified by its host tests.

*Note, 2026-11-13 (silent-reset, ledger 9717 GB.1):* `L.mm.147`, a free
that empties a slab page taking its objects off its class's list in a
bounded number of link accesses, rests on `ferrix-heap`, one of these
libraries: `Heap::deallocate`, `give_back_if_empty`, `unlink_page`,
`unlink_one`, `push_raw` and `pop` (`src/lib/kernel/heap/src/lib.rs`),
verified by its host tests. The requirement's units are the kernel's glue
(`mm::KernelAllocator::dealloc`, `KernelPages`' and `ReservedPages`'
`links_disagree`); those functions' units, coverage and traceability come
with this finding's close.

*Note, 2026-12-11 (d11p, ledger 11750 A1):* NS-6a's item half rests on
code in `ferrix-native-abi`, one of these libraries: `declared::encode`
and `declared::Declared::parse` (`src/lib/proto/native-abi/src/declared.rs`,
the `FXSP` the kernel writes as a unit's pair's first message and reads
back, L.object.397) and `lift::reserved_table` (`lift.rs`, the spans the
kernel writes into `linuxd`'s boot page, L.object.398), verified by their
host tests and the fuzz target `native_declared`. The requirements' units
are the kernel's glue (`boot_authority::push_unit_nets`,
`boot_authority::the_first_is_the_kernels`, `partition_start::facts` (until 2027-01-01 `linuxd_start::write_reserved`));
since 2027-01-02 the one is `boot_authority::provide` and the spans are the manager's;
those functions' units, coverage and traceability come with this finding's
close.

*Closes when* every one of them is classified in a ring, or moved out of
the core's and the item's dependencies, and `unclassified_deps` is gone --
classifying is the customer's decision, since it decides what the item
is; `docs/BACKLOG.md` has the row that puts it to them through the
product owner.

---

## B. Verification

### F-10 — statement coverage is 84.5–90.1%, not 100%
*State: open, Major.*

**Major**, re-measured 2026-09-26 on main at a6d505a2, with KASLR. Every boot
gate that exercises the item now contributes, on every architecture: the
certified item is 5,103 of 6,828 statements on x86-64 (74.7%), 5,189 of 7,041
on AArch64 (73.7%) and 4,895 of 6,908 on ARMv7-A (70.9%). `cargo xtask coverage` runs the
suite and fails below the floor `coverage-floor.json` records, which is W-7's
ratchet.

**The 81.9% published on 2026-09-25 was wrong**, and not in one direction.
`coverage-report.py` had two defects (VERIFICATION.md §3.4): a search sentinel
below the higher half that skipped every block starting exactly on a
statement, which under-reported x86-64 and AArch64 by about a third, and a
union that read every gate's trace against one kernel although the gates build
different ones, which over-reported by crediting statements nobody ran. The
figure was the two netted against each other. The corrected suite, with eight
more gates in it than the published one had, reads seven points lower.

The four gates that used to write an empty trace -- `test-btrfs`,
`test-shell`, `test-sysfs`, `test-restart` -- ended by killing QEMU, and the
plugin writes its table only when QEMU exits. xtask now asks QEMU to stop
before killing it, and numbers each boot's trace so a gate that boots several
times keeps them all. AArch64 also boots once on a GICv3, the Pixel 7's
interrupt controller, which the default `virt` does not have.

The residual is enumerated per architecture (`coverage-residual-<arch>.json`)
and sorted in [COVERAGE-RESIDUAL.md](COVERAGE-RESIDUAL.md). On x86-64, **146
statements are argued** -- 131 of another architecture's code, 15 reached only
when stopping -- 259 are a statement about which machine was measured, and
**1,320 simply need a test**; AArch64 owes 1,481 and ARMv7-A 1,446.
[COVERAGE-WORKLIST.md](COVERAGE-WORKLIST.md) groups them by module for the
test-writing that closes this.

**x86-64, later the same day** (on main at 195a2e93): 5,533 of 6,735
statements, **82.2%**. Most of the rise is the tool, which had two more
defects (VERIFICATION.md §3.4): lines whose only rows were in function copies
the linker discarded counted as unreached statements, about a quarter of the
residual, and rows after a line-table sequence end were filed under the wrong
file, crediting `uaccess.rs` with other files' statements. The rest is the
first module-by-module pass: `arch/x86_64`, x86-64's share of `arch`, `trap`
and `smp` have **nothing left that needs a test**. Stage 3 on x86-64 runs
programs that end by their own divide error, invalid opcode, unmapped read,
privileged instruction, x87 exception and read past a mapped file's end, and
asks `arch_prctl` both refusals; stage 4 checks shootdown page sets; the suite
boots a PC without an HPET or RDSEED, a reset and a single processor. What
those modules still do not reach, 74 statements, is argued line by line in
`coverage-argued-x86_64.json`: the stopping path, 9 defensive paths, one
statement a test runs but the line table credits elsewhere, and hardware the
TCG machine lacks but gate 6's KVM boot has (the invariant TSC, the speculation
controls). x86-64 still owes **757** statements a test, in the other modules;
the Arm figures above predate the tool's fixes.

**All three, 2026-09-27** (on main at c14846aa, measured on 9076655c and
carried across the kernel relayout, which moved files without changing a
statement of the item): x86-64 **6,902 of 7,664, 90.1%** (re-measured 2026-09-27 on e5f3110f); AArch64 **6,824
of 7,587, 89.9%** and ARMv7-A **6,251 of 7,400, 84.5%** (both re-measured 2026-09-27 at 9e196852). Three passes wrote
the checks, one per part of the item, and the suite measured them together:

* *The memory layer and the objects* (`user/`, `object/`, `mm`, `vmap`,
  `early`): each operation of the memory layer run once per allocation it
  makes with that allocation failed (`fallible::inject_once`), the refusals
  of an address space and of the core objects, the paths no program takes,
  and every core error and object formatted as a diagnostic would. It found
  and fixed three leaks and wrong answers under failure: the page tables a
  fault that ran out of memory left, a forked space's root when the space
  could not be made, and a private file write that could not record its copy.
* *The Arm architectures* (`arch/aarch64`, `arch/armv7a`):
  `arch::check_machine` (FX-0308) decodes a trap frame of every exception
  class and fault status into Linux's signal and masks lines at the
  interrupt controller; programs end by their own exceptions; the
  speculation tables are held to Linux's for cores QEMU does not have; and
  the suite boots AArch64 from its device tree (with a GICv2 and as the
  Pixel 7's GICv3), with `nosmp` and into a reset, and ARMv7-A on a
  Cortex-A15, one processor, 3 GiB and into a reset.
* *The kernel's services* (`sched`, `syscall`, `iommu`, `devmgr`, `claim`,
  `hooks`, `console`): the waits before the scheduler, the reaper under
  failure, the native calls' refusals (FX-0903), the small services the
  item leans on (FX-0904), and a boot with the command-line options no
  other gate gives.

What those reach no further is argued statement by statement in
`coverage-argued-<arch>.json` -- 275, 264 and 329 arguments over 368, 320
and 485 statements -- among them the quarantine F-38 added, whose check
arms are failure paths and whose whole machinery is another architecture's
on ARMv7-A, which programs no IOMMU unit. **77 statements on x86-64, 146 on
AArch64 and 130 on ARMv7-A still need a test**; COVERAGE-WORKLIST.md lists
them by module, `syscall/native.rs`, `user/space.rs`, AArch64's `trap` and
`arch/aarch64` and `object/` the largest. The floors are 88.5, 89.0 and
83.5.

*Closes when:* the *needs-a-test* category is covered or individually
justified on every architecture. The argued categories have their argument
written.

### F-11 — coverage measures the debug profile, the item ships release
*State: open, Major.*

**Major. Reopened 2026-11-25** (the DO-178C audit of `develop` at aecf83e44).
The closure below answered whether the release profile *can* be measured.
The finding's title asks something else, and it is still true: the reference
configuration is the release profile on x86-64 and AArch64, ARMv7-A being
outside the claim ([ITEM.md](ITEM.md) §5), and the structural coverage
offered against table A-7 is the `coverage` profile's on x86-64 and the
debug profile's on the Arm pair (`coverage-<arch>.json`, each naming its
profile). What exists of the
release profile:

* **x86-64, the whole suite, once** (2026-10-23, VERIFICATION.md §3.2):
  7,358 of 8,819 statements of the certified item, 83.4%. Its 1,461
  unreached statements are sorted into nothing: no `coverage-residual` or
  `coverage-argued` file is of the release image, and `coverage-floor.json`
  holds the release run to the debug evidence's floor, which it is below.
* **AArch64: none**, and none of ARMv7-A, which is outside the claim. No
  release image of either has been measured, by one boot or by the suite.
* **Every figure was taken under rustc 1.97.1** and carried by source line
  since the move to 1.99.1 (VERIFICATION.md §3, `docs/BACKLOG.md`'s P1
  row). An optimised image's statements are the compiler's inlining
  decisions, so a release figure cannot be carried across a compiler as a
  debug one's anchors are.

DO-178C §6.4.4.2 wants the analysis made of the code the requirements-based
tests ran. That the tests then have to run on object code built as the
product's is, is the auditor's reading of §6.4 and not a sentence of it; a
debug image is other object code either way. (Clause numbers from memory,
not checked against the text.)

*Closes when* `cargo xtask coverage --release` has run on x86-64 and AArch64
under the pinned compiler; the release image has its own committed
evidence, residual and floor on each, the residual argued or tested as
F-10's is; and VERIFICATION.md says which profile's figure is offered and
why the other is kept. F-10's percentages are then the release image's, or
are named as the debug image's and not offered. ARMv7-A's release run is a
development row, owed when the architecture returns to a claim.

*For DO-178C* (the customer, 2026-11-26: only `max` carries it) the image is
`max`'s release kernel on AArch64, its one claimed architecture, at level
A's objectives, so statement coverage is the least of what table A-7 asks
of it (F-13). `max` does not build until its flip
(`docs/microkernel/FLIP.md`), and its evidence is M7's: until then this
finding cannot close for DO-178C, and a release run of `present` closes it
for `present`'s interim claim, DAL C among its targets, which ends at the
flip; it closes nothing for `max`.

*Second audit, 2026-12-09 (agent d08e, of `develop` at e29336d25,
ledger 11016).* `max` builds on AArch64 since 2026-11-26
(`docs/microkernel/FLIP.md`), so "does not build until its flip" above is no
longer true of it; the rest stands. A release `max` kernel was built and
booted on the audited commit (gate `d08e-max-rel-a64`, `test-flags`: PASSED;
the image of F-132), and no coverage was taken of it: the tree's one release
measurement is still x86-64's (`coverage-x86_64-release.json`), an
architecture `max` does not build on. What the AArch64 evidence lacks for
the files `max` compiles is in F-132.

*The closure of 2026-09-25, kept as written:*

**Closed 2026-09-25.** The release profile is now measured:
`coverage-x86_64-release.json`, 75.2% of the item from one boot against the
debug profile's 71.6% on the same gate (re-measured 2026-09-26 with the
corrected tool; the figures first published were 47.6% and 46.6%, F-10 says
why).

The finding's premise was right and its expected consequence was wrong. The
percentage moves a few points; the *denominator* moves by a third, 6,828
statements to 4,462, because optimisation leaves fewer distinct `is_stmt` rows
to reach. So the number survives a change of profile and the population being
counted does not, which is the thing a submission has to state. VERIFICATION.md
§3.2.

### F-12 — coverage is x86-64 only
*State: closed.*

**Closed 2026-09-25.** Every architecture in the reference configuration can be
measured, which is what this finding asked; since 2026-09-26 each has the
whole suite and not one boot: `coverage-aarch64.json` at 73.7% and
`coverage-armv7a.json` at 70.9% of the item.

The gap first recorded between them -- ARMv7-A at 70.8% from one boot against
46.1% for AArch64, put down to x86-64 and AArch64 carrying more arch-specific
code -- was the tool's sentinel defect, which only 64-bit addresses met. The
three agree within four points.

### F-13 — no decision or MC/DC coverage
*State: open, Major.*

**Major for `max`, as a floor; Informational for `present`** (graded for
`max` on 2026-12-09, below). Not required at DAL C. Required at DAL B and DAL A, and the
present method (basic-block granularity) cannot produce MC/DC without
instrumenting conditions. *For `max`* (DAL A's objectives, from M7's
evidence; the customer, 2026-11-26) it is an objective with no evidence at
all: Informational is `present`'s DAL C reading, and whether `max`'s is
more than Major is decided when the objectives are walked for it against
the text (`OBJECTIVES.md`).

**Measured 2026-09-27** (main at 88d9ce39, debug profile, the §3.1 suite):
decision coverage of the item's *object code*, from the drcov traces the
statement figure already uses, by `tools/common/gen/decision-coverage.py`. A
conditional branch has taken both ways when executed blocks began at its
target and at its fall-through. Of the certified item's conditional branches,
leaving out the guards -- the overflow, bounds, `unwrap`, assertion and
precondition checks and `fatal!`s whose other way is a panic, 1,906, 1,814
and 1,775 of them -- **37.5% on x86-64 (3,965 of 10,571), 32.6% on AArch64
(2,994 of 9,192) and 28.7% on ARMv7-A (3,267 of 11,378)** took both ways.
Those are upper bounds; the lower bound, counting a successor only when no
other edge into it ran, is 10.4%, 8.9% and 9.8% of all branches. Counted by
source line instead -- a decision covered when any compiled copy of it took
both ways -- **50.2%, 48.6% and 48.8%**. VERIFICATION.md §3.6 gives the
method and its limits; `decision-coverage-<arch>.json` the rings and files.

Most of the object-code gap is a few source decisions multiplied by inlining
and monomorphisation: `timer::now_nanos`'s `hz == 0`, in more than 400
functions; the deadline tests of the generic waits in `sched/wait.rs`; the
`?`s of `object/quota.rs`'s slot lookup; x86-64's interrupt restore in every
lock guard; the Arm pair's `copy_to_user` results.

*Would be tightened by:* QEMU's `cflow` plugin, which records edges rather
than blocks and would close the gap between the two bounds; a measurement of
the release profile, which drops most guards; an analysis of the
object-to-source correspondence DO-178C §6.4.4.2b asks before object-code
coverage stands in for source coverage. *Stays open* at DAL C, as
Informational; at DAL B it would be Major, and MC/DC at DAL A is out of this
method's reach.

*Second audit, 2026-12-09 (agent d08e, ledger 11016).* `max`'s severity
is still not decided. OBJECTIVES.md could not be walked row by row, because
the standard's text is not held, and this audit did not grade from memory
what the entry's own words put at Major or above for level A. Read the
entry as Informational for `present` and ungraded for `max`; the grading is
put to the customer with the request for the text. Nothing has been measured
since 2026-09-27, and no decision figure exists for `max`'s image.

*Graded for `max`, 2026-12-09 (ledger 11051, its item 2 and Q2; written by
agent d08f at this entry's next touch, as that review asks).* The
certification consultant decided the grade that night in the customer's
stead, and the customer may overrule it: **Major for `max`, as a floor**, by
the register's own words and not from memory of the standard. This entry
says that for `max` "it is an objective with no evidence at all", and the
register's head defines Major as "a named objective is unmet". Whether it is
more than Major is decided when the standard's text is held. Informational
stays `present`'s reading. The register counts an entry once, under the
highest grade it carries for any profile, as it already counts F-131 and
F-132, which are Major on `max` alone: so this entry leaves the
Informational column for the Major one (20 Major, no Informational). Nothing
was measured or fixed by this grading; reversing it costs this entry's State
line and the row.

### F-118 — no analysis of data coupling and control coupling
*State: open, Major.*

**Major**, opened 2026-11-25 (the DO-178C audit of `develop` at aecf83e44;
pre-existing, and in no earlier register because no landing touches it).
DO-178C §6.4.4.2 c asks, at levels A to C, for an analysis confirming that
the requirements-based tests exercised the data coupling and the control
coupling between the code's components (table A-7, the objective after the
three structural coverage measures). It is one of the six objectives of
A-7 that apply at level C, and this directory offers statement coverage
(F-10) against that table and nothing else: no document here names the
objective, and no tool measures it.

It is not covered by what exists. Statement coverage says a line ran, not
that a component was called through each of its interfaces or that a value
one component writes was read by the other in a test. The boundary gate
says which ring may *name* which, and by its own account cannot see a value
that reaches the item through a type (ITEM.md §4). The composition root's
edges, the registered hooks (`hooks.rs`, `native::serve`), the
`Personality` and `Host` traits and the shared statics the unsafe audit
tags `SHARED` are exactly the couplings the analysis is of, and each is
listed somewhere for another purpose.

*Closes when* (1) the components are named -- the kernel's crates and the
classified libraries are the natural ones (`kernel_crates`, `crates`); (2)
a tool lists, from the linked image and the sources, every call that
crosses from one component to another, registered pointers and trait
objects included, and every static or shared structure two components
both touch; (3) each is shown reached by a check that a requirement names,
from the traces `cargo xtask coverage` already keeps, with the unreached
ones argued or tested as F-10's residual is; and (4) the list is committed
and ratcheted, so that a new coupling no test crosses fails the build.
Bears on DO-178C alone among the targets as an objective, and on
`ADV_TDS` and EN 50716's interface testing as evidence. (Clause and table
numbers from memory, not checked against the text.)

*For `max`* (the customer, 2026-11-26: only `max` carries DO-178C): the
analysis is owed of `max`'s image, whose components are `max`'s certified
set as `docs/MICROKERNEL.md` names it: the kernel and the certified servers
and libraries beside it, with the couplings between them, channels among
them. How many couplings that is is not counted. The in-kernel load's edges
go when the flip deletes the load. The tool is worth building on `present`,
where images exist; the evidence that closes this is taken on `max` at M7.

### F-14 — tests are not traced to requirements
*State: open, Major.*

**Advanced 2026-09-27 (W-8 steps 1 and 2).** The trace exists as a gate:
`tools/common/check/check-traceability.py`, in `cargo xtask check`, reads the
`/// Verifies:` tags on check functions, fails on an id no requirement
defines, and holds the unverified requirements in a baseline that may only
shrink; TRACEABILITY.md is generated from it with, per architecture, whether
the verifying check ran (the coverage run records the checks' own statements
from its next run on; until then *not measured*). Of 51 high-level
requirements **1** is named by a check (`H.MEM.7`, by
`smp/check.rs`'s two shootdown checks) and 50 are in the baseline. *Still
open:* the tags, subsystem by subsystem, and the run-time column's evidence.

**Advanced 2026-09-27 (W-8 step 3, the `object/` pilot).** 57 check
functions and host tests name a requirement. Of `object/`'s 103 low-level
requirements **78 are verified** and 25 are in the baseline as checks to
write; of the 63 high-level ones **18** are verified (`H.MEM.7`, `H.MEM.11`,
`H.OBJ.3`, `4`, `7`, `9`, `11`, `13` to `17`, `H.QUOTA.1` to `4`, `6`, `7`),
45 in the baseline. A check names a requirement only if it proves the whole
criterion alone; where checks prove parts, the requirement was split.
*Still open:* the other subsystems' tags, the 70 baselined requirements,
and the run-time column's evidence (the next `cargo xtask coverage`).

**Advanced 2026-09-27 (W-8 step 4, `iommu`).** 65 check functions, host
tests and xtask gates name a requirement. Of `iommu`'s 43 low-level
requirements **16 are verified** and 27 are in the baseline as checks to
write; the quarantine's three `L.object` ones are verified now that their
check is in a check file. Of the 66 high-level ones **22** are verified
(`H.DMA.2`, `3`, `4` and `6` added), 44 in the baseline; 93 baselined in
all. *Still open:* the other subsystems' tags, the 93, and the run-time
column's evidence.

**Advanced 2026-09-27 (W-8 step 4, `mm` and `user`).** 151 check functions,
host tests and xtask gates name a requirement. Of memory's 166 low-level requirements
**111 are verified** (27 of 61 `L.mm`, 84 of 105 `L.user`) and 55 are in the
baseline; of the 74 high-level ones **31** are verified. Stage 2's memory
check and the W^X and sealed sweeps moved from `main.rs` and `mm.rs` into
`mm/check.rs` so a tag could go on them; `H.MEM.7`'s two tags, each on a
check proving one half, became `H.MEM.7` and `H.MEM.12`, one each. *Still
open:* the other subsystems, 147 baselined requirements, the run-time column.

**Advanced 2026-09-27 (W-8 step 4, `smp`).** 158 check functions, host
tests and xtask gates name a requirement. Of smp's 32 low-level
requirements **9 are verified** and 23 are in the baseline, among them the
bound on a wait for a processor that never answers, proved only by a
negative control recorded in a commit message; of the 77 high-level ones
**33** are verified (`H.SCHED.6` and `H.MEM.19` added). *Still open:* the
other subsystems, 171 baselined requirements, the run-time column.

**Advanced 2026-09-27 (W-8 step 4, `console`).** 204 check functions, host
tests and xtask gates name a requirement. Of console's 41 low-level
requirements **12 are verified** -- the log ring's wrap, overrun, partial
read and racing writers, what the console records and keeps out of the log,
the recent-output ring, a failure report's line on the port, and the Arm
ports' console choices -- and 29 are in the baseline, among them a report
written past a lock nobody releases and every case of the transmit ring;
two checks that would verify three more, `console::input::check` and
`console::output::check`, live in product files. Of the 95 high-level ones
**44** are verified (`H.TRAP.13`, a log read, added). *Still open:* the
other subsystems, 275 baselined requirements, the run-time column.

**Major.** The boot gates assert rich properties — 2,387 mappings swept for
W^X, 16 of 16 interrupt deliveries waking their waiter — but nothing links an
assertion to a requirement id. `docs/sysml/` has 33 requirements and 32
`verify`/`objective` links, at system granularity.

Requirements-based testing is the spine of DO-178C, 62304 §5.6-5.7 and
EN 50716; without the trace, the tests are evidence of *something* rather than
evidence *for* something.

### F-57 — on x86-64 a device a driver controls can raise any interrupt vector
*State: closed.*

**Moderate**, opened 2026-10-02 (the certification consultant, at the review
of `nvidia-n0` 0a619332e). Pre-existing: not introduced by that branch.
**Closed 2026-10-03** by NVIDIA's N0g (`docs/NVIDIA.md` §12.3), where the
machine's interrupts are isolated.

An MSI or MSI-X interrupt on x86-64 is a DMA write to the local APICs'
range, 0xFEEx_xxxx, carrying the vector in its data
(`src/kernel/core/arch/x86_64/msi.rs`). VT-d does not translate a write to
that range as DMA; only its interrupt remapping, which the kernel did not
program (`intremap=off` on xtask's machine, and nothing written to the
unit's interrupt remapping table on any), would check it. So a device whose
ring-3 driver programs it -- or whose firmware does, as a GPU's GSP firmware
does -- could raise any vector on any processor: another device's, the
timer's, or the kernel's own IPIs, the TLB shootdown's among them. A
compatibility-format message also chooses its **delivery mode**, not only
its vector: NMI, SMI and INIT as well as fixed, so a device could send an
INIT and stop a processor, or an SMI into firmware. The kernel's handlers
tolerate a spurious delivery of most vectors, but not all of them are
idempotent, and a storm on a vector the kernel owns is bounded by nothing a
driver acknowledges. `VULNERABILITY-ANALYSIS.md`'s T.DMA did not list the
path.

It matters most once a driver holds a device that runs firmware of its own:
NVIDIA's N1 hands the RTX 3060 and its GSP firmware to `nvrm`. On AArch64 a
GICv3 ITS translates messages by device ID; under GICv2m, every device whose
domain maps the frame's doorbell can raise any of the frame's message SPIs,
its siblings' included, though no SGI, PPI or kernel IPI. That is recorded
apart, as T.DMA path 6's GICv2m residual, and is not part of this finding's
closure.

*Closed by* N0g:

* **Interrupt remapping on every VT-d unit that offers it**, with queued
  invalidation (N0g's first slice): an interrupt remapping table per unit
  in xAPIC format, and `IRE` set without `CFI`, with `CFIS` read back clear
  (`L.iommu.50`); a unit that does not block compatibility format counts as
  not isolating.
* **Remappable messages**: every vector minted is an entry, written while
  not present and invalidated before its message is programmed
  (`L.iommu.52`), whose delivery mode is always fixed and which checks the
  requester's whole source ID (`L.iommu.53`, `L.x86_64.129`); a function
  the units cannot tell apart from another gets no vector (`L.device.28`).
* **The console's I/O APIC line** converted to a remappable entry of its own
  at bring-up, masked before it is rewritten (`L.x86_64.130`); no vector in
  compatibility format exists when remapping goes on (check R9).
* **Isolation stated per device** (`device_isolation`, `L.iommu.55`), and a
  device marked for isolated interrupts refused vectors and pins where the
  machine's are not (`L.device.27`): `devmgr` marks every device that runs
  firmware of its own, and starts no driver for one it could not mark.
* **x2APIC** left on by firmware taken back to xAPIC on every processor, or
  the boot stopped by name (`L.x86_64.131`).
* **The reference configuration on QEMU** is the patched QEMU 10.2.1
  (`ferrix-cfi`), whose unit implements `CFI`/`CFIS` and blocks
  compatibility format with fault 0x25: stock QEMU passes it through
  whatever `CFI` says, so without the patch no QEMU configuration isolates
  interrupts. xtask boots x86-64 only on it, with `intremap=on,eim=off` and
  the split interrupt controller under KVM.

Shown on x86-64 under KVM and TCG by checks R1 to R10 (`docs/NVIDIA.md`
§12.3): a compatibility-format message to a vector of the check's own and
one in NMI mode refused with fault 0x25 and delivered nowhere, a message
naming another function's entry refused with 0x26, the console's line
delivered only through its own entry, every invalidation queued, a failed
one releasing nothing, x2APIC handled per processor, the mark's refusal.
Each has a negative control that fired. R2's, and R1's second half -- a
forged 0xFC after the check's window -- cannot be one-file controls, since
with `CFI` kept R1 fires first: they were run by hand as two-file controls,
recorded with commit, tree, cleanliness, diff and the line that fired, as
the consultant's ruling of 2026-10-02 (ledger line 262) asks. INIT is never
forged, since a delivered INIT would stop a processor.

*The `ferrix-3060` domain* runs the same patched QEMU as its emulator, so
the closure covers it, and N1's hand-over is fail-closed: `devmgr` marks the
GPU, and the kernel refuses its vectors and pins unless `device_isolation`'s
bit 1 holds in that guest. The domain's isolation is verified at N1's first
boot by that bit. **Verified 2026-10-03**: the first boot of the RTX 3060 in
`ferrix-3060` (`cargo xtask run-nvidia`, the patched QEMU at
`/usr/local/lib/ferrix/qemu`) printed `nvrm: device_isolation 0x3:
interrupts isolated (bit 1), DMA translated` for the card at guest
`02:00.0`, behind a root port, in a translated VT-d domain.

*Where it stays open:* a machine without VT-d interrupt remapping, or with
a unit that does not block compatibility format, or a PCI function behind
no unit -- there `device_isolation`'s bit 1 is clear and a marked device is
refused; AArch64 under GICv2m (above) and ARMv7-A, as their own residuals.
On AArch64 behind a GICv3 ITS the bit is not yet set either, since that path
is Arm code N0g leaves alone: a device that runs firmware of its own cannot
be driven on AArch64 until the ITS path sets it. That fails closed.

### F-56 — the btrfs crates joined the item without the item's evidence
*State: open, Major.*

**Major**, opened 2026-10-02 (the certification consultant, at the review of
the boundary landing). The customer put `ferrix-btrfs` and
`ferrix-btrfs-write` in the item that day: 14,291 lines of product code
([ITEM.md](ITEM.md) §2), about a sixth of it. The boundary, unsafe, panic,
complexity and fallible-allocation gates read them from that landing on. What
the kernel's part of the item has and they do not:

* **No structural coverage.** Their evidence is 8,278 lines of host tests.
  `coverage-report.py` and `decision-coverage.py` measure the kernel's boots
  only, so F-10's and F-13's figures, and `coverage-floor.json`, say nothing
  about the crates, and nothing has measured what their tests reach.
* **Requirements traced in part.** `H.STORE.1` to `H.STORE.8` and
  `L.btrfs.1` to `L.btrfs.116` are written (parts 13 and 24), each narrow
  enough that one check proves it whole; 113 of the 116 low-level ones and
  all 8 high-level ones are named by a host test or gate that does, and
  `L.btrfs.9`, `L.btrfs.12` and `L.btrfs.23` wait in the baseline
  (TRACEABILITY.md). The write path has no
  fuzzer (V-09).
* **Closed 2026-10-02: allocations that stopped the machine.** The write
  path's 166 were made fallible (branch `btrfs-fallible`): vectors through
  `ferrix-fallible`'s `try_reserve` helpers, map inserts in the kernel's
  reserved section through a dispatch the kernel installs at boot
  (`L.mm.63`), and a refusal answered `OutOfMemory` and `ENOMEM`. The
  reader's 19 name matches are argued `NOALLOC:`. The gate counts 0 in
  either crate and `cargo xtask check` holds them there (`L.btrfs.22`);
  host tests fail every allocation of an open, a read, a log replay and a
  script of operations and a commit in turn (`H.STORE.7`, `L.btrfs.108` to
  `L.btrfs.116`). F-23's "no allocation in the item's source is fatal" now
  holds for the crates too; heap exhaustion still aborts a shared mount's
  transaction for every partition (VULNERABILITY-ANALYSIS.md, T.EXHAUST
  path 6).
* **No overflow lint.** The release kernel builds without overflow checks, so
  an unchecked sum of two values read from a hostile volume wraps silently
  (and panics under `dev` and `iterate`, which keep them); clippy's
  `arithmetic_side_effects` reports 112 sites in the two crates and is not
  denied (`L.btrfs.23`).
* **Infrastructure in no ring.** The crates may depend on `ferrix-fallible`
  and `ferrix-sync` through the manifest's `infrastructure_allowlist`, which
  the core already links. Neither is classified, and the item's unsafe,
  panic and complexity gates do not read them, though both are `unsafe` code
  the core's soundness rests on (9 and 50 lines naming `unsafe`, by grep).
  Since F-112's fix, `ferrix-fallible`'s `sort.rs` (`sort_flat_by_key`,
  `sift_down`, `larger`) is item code on the unmap path (`L.user.245`) in a
  crate the manifest does not list: its units, coverage and traceability
  come with this finding's close (ledger 9327 G2).

*Closes when* the crates' coverage under their tests is measured, committed
and ratcheted with the residual argued (TODO.md §4.7 item 3); every
`L.btrfs.*` and `H.STORE.*` is named by a check and the baseline holds none
of them; the fallible-allocation gate records no site in either crate (met
2026-10-02); the overflow lint is denied for both with no site left; and `ferrix-fallible`
and `ferrix-sync` are classified `core` and read by the gates, or argued out.

### F-131 — the trace does not say which profile's image a requirement is verified on, and by the tags in kernel source 507 ids rest only on checks `max`'s kernel does not compile
*State: open, Major.*

**Major**, opened 2026-12-09 (the second DO-178C audit, of `develop` at
e29336d25, agent d08e, ledger 11016; the state is older, see the count
below). It concerns `max`, the one profile that carries DO-178C. The
standard's text was not held at this audit either, so no objective is quoted.

[TRACEABILITY.md](TRACEABILITY.md) says a requirement is verified "on an
architecture" when a check names it and the check's statements were executed
in that architecture's coverage run. Its columns are per architecture.
Neither it nor `check-traceability.py` names a profile, and the coverage runs
it reads are none of them `max`'s (F-132). Run at e29336d25 on 2026-12-08
the gate reads 198 high-level and 1,580 low-level requirements, 1,443 named by a
check and 335 in the baseline of those named by none.

`tools/common/data/evidence-orphans.json`, held by
`check-evidence-homes.py` (run the same night: 1,096 ids verified in kernel
files, 49 only from load-ring checks, 458 only from raised check files),
lists the ids whose every `Verifies:` tag in kernel source sits in a file
that leaves the kernel with the load: 49 under `ids` and 458 under
`raised_only`, 507 together, none in both. The crates that build those
files, `ferrix-kernel-load` and `ferrix-kernel-raised-checks`, are
dependencies of the kernel under `cfg(ferrix_personality = "kernel")` alone
(`src/kernel/Cargo.toml`), and `max` is `personality=user`. In `max`'s
AArch64 kernel built from e29336d25 that night, debug (gate
`d08a-base-flags-a64`) and release (gate `d08e-max-rel-a64`; the images of
F-132), `llvm-nm -C` shows no symbol of either crate. Of the 507 ids, 68 are `L.x86_64.*` or
`L.armv7a.*`, which no AArch64 image is asked to meet; 439 apply to an
AArch64 image; 49 of the 507 are high-level requirements. Each of them
counts in the 1,443 "named by a check".

507 and 439 are counts by the tags in `src/kernel/core`, which is all
`check-evidence-homes.py` reads, and so upper bounds. By a `grep` of every
`/// Verifies:` line in the tree's Rust files at e29336d25 (2026-12-09, at
the second reader's condition, ledger 11051 P1), 78 of the 507 are also
tagged outside `src/kernel/core`: 51 in
`src/kernel/extensions/personality`, which is `ferrix-kernel-load`'s own
source and no more in `max`'s kernel than the rest of the load (47 of them
nowhere else), and 31 in xtask's source (14 ids) or in a library's (paging
9, acpi 4, btrfs 3, sched 2, pci 2, three protocol crates 1 each), where a
host test or an xtask row names them. All 31 are among the 439, and 4 of
them are high-level. So by every tag in the tree, 476 ids, 408 of them an
AArch64 image's and 45 high-level, are named only by checks that leave the
kernel with the load, and for `max`'s image that name is a check the image does not hold
and no `max` boot runs; for the other 31 the name outside the kernel was
not read for what it verifies or on which build.

The first list only shrinks and has; the second is a ratchet that takes a
new id by a reviewed edit and has grown; together they have grown: 135 and
299 (434) at 654651eb6 on 2026-11-03, 49 and 458 (507) since 39ebe5128. `docs/BACKLOG.md` still carries "Side's 299 raised checks move to
`BareSide` at M5". The debt is known as M5's (`docs/microkernel/B5.md`,
`docs/MICROKERNEL.md` §6.2) and was in no finding, so nothing in this
register or in OBJECTIVES.md said that the trace's figure is not `max`'s.

Not checked: what the 31 tags in xtask and the libraries verify, and
whether on a build that stands for `max`; and which of the remaining 936
named ids have a check that a `max` boot actually runs, since no coverage
run of `max` exists (F-132).

DO-178C's table A-7 asks that the test procedures and results cover the
requirements, and table A-6 that the executable object code, the code of the
image offered, complies with them. (From memory, not checked against the
text: the table numbers and what the tables are said to ask.)

*Closes when* the trace states the profile a requirement is verified on and
a gate derives it from that profile's build (a check counts for `max` only
if `max`'s kernel compiles it and a `max` boot runs it); the 439 ids that
apply to `max`'s image each have a check that does, or are argued apart by
name; and the lists in `evidence-orphans.json` are empty or hold only ids
`max` is not asked to meet. BACKLOG's "299" is corrected with it.

### F-119 — the toolchain's libraries are linked into the item, and no register counts them
*State: open, Major.*

**Major**, opened 2026-11-25 (the DO-178C audit of `develop` at aecf83e44;
pre-existing since the first kernel). Every kernel and loader image links
`core` and `compiler_builtins`, and every kernel image `alloc` (the loader
declares none), from the pinned toolchain. They reach an image two ways.
What is not generic is linked as the toolchain ships it, compiled, for the
target (`lib/rustlib/<target>/lib/lib{core,alloc,compiler_builtins}-*.rlib`;
the tree does not build them, `build-std` is used nowhere). What is generic
-- `Vec<T>`, `BTreeMap<K, V>`, the iterators -- is compiled by this build,
from the toolchain's source, into the item's own crates. In the debug
x86-64 kernel built on 2026-11-25 `llvm-nm -C` gives 9,118 names beginning
`core::` or `alloc::` of 30,218, and in the release one 610 of 3,184; the
counts hold both kinds. That code runs in ring 0 inside the item: every
`Vec`, `BTreeMap`, slice, iterator, formatter and integer helper the item
uses is it. SPECULATION.md is the one document that had named the
precompiled `core` and `alloc`, as a remark on where a defence cannot
reach.

Three statements in this directory did not count it:

* **SOUP.md** said the item holds no software of unknown provenance. Its
  generator reads the Cargo graph, where the standard library is not a
  dependency. From this finding's landing it lists the three beside the
  count of external crates, which stays zero.
* **Structural coverage** leaves out everything outside the kernel's
  source roots, and says so of its branches (VERIFICATION.md §3.6:
  65,658, 75,795 and 69,560 in `core`, `alloc` and `src/lib/`). The
  first-party part of that is F-76's; this is the rest.
* **F-17** is the compiler as a tool. A qualified compiler does not make
  the library it ships verified code in the product: Ferrocene certifies a
  subset of `core` separately, for this reason, and nothing of `alloc`.

It bears on all four targets: previously developed software under DO-178C
§12.1 (and its coverage under table A-7), SOUP in IEC 62304's sense (its
requirements under §5.3 and its anomaly lists under §7.1), pre-existing
software under EN 50716, and part of the TSF's
implementation representation under `ADV_IMP.1`.

*Closes when* the three are in SOUP.md with the toolchain's version and
each archive's digest, held by the gate (met for version and name by this
landing; the digests are not); the functions of them the item's images
actually link are listed from the images, per architecture, the linked
precompiled ones apart from the generic ones this build compiles, and
ratcheted; and for that list either a qualified library stands behind it
or it is measured and argued as the item's own code is.

The qualified route has limits
(`docs/microkernel/RESEARCH-CHECK.md`, `docs/MICROKERNEL.md` §6.5):
Ferrocene's certified `core` subset is certified to IEC 61508 SIL 2 and
ISO 26262 ASIL B, carries no DO-178C qualification, and is Rust 1.95.0's
`core`, not the pin's. So it can stand behind `core` for `fast`'s targets
and for the IEC 61508 and ISO 26262 halves of others, with the item held
to the subset by a gate and SOUP.md then listing the evidence build's
library, not the pin's. For DO-178C, which only `max` carries (the
customer, 2026-11-26) and at level A's objectives, it closes nothing: the
linked functions are measured and argued as the item's own code is, on
`max`'s image. `alloc` has no certified form anywhere: its part closes by
measurement, or by the image no longer linking it. (Clause numbers above
from memory, not checked against the texts.)

*Second audit, 2026-12-09 (agent d08e, ledger 11016).* Measured on `max`'s
AArch64 kernel at e29336d25, by the source file of each text symbol's first
address: the toolchain's three libraries are 449,528 of 1,711,028 bytes of
text in the debug image (26.3%: `alloc` 243,824 in 1,294 functions, `core`
205,068 in 1,852, `compiler_builtins` 636 in 5) and 310,048 of 1,697,796 in
the release image (18.3%: `core` 200,348 in 721, `alloc` 109,064 in 271,
`compiler_builtins` 636 in 5). In `max`'s `btrfsd`, which the microkernel's
certified set holds, they are 258,416 of 639,020 bytes debug and 93,984 of
552,612 release. The method and the images' digests are in F-132. The
figures count the generic code this build compiles from the toolchain's
source and the precompiled functions together; they do not tell the two
apart, which this entry's closing condition asks.

### F-111 — check-stack-depth judges no release image
*State: open, Moderate.*


**Found 2026-11-12, open, Moderate** (reserved by the certification consultant, ledger 9002, filed by ef-30fps; pre-existing since the row's first version).

`cargo xtask check-stack-depth --release` judges nothing on any architecture: the named paths it walks (`syscall::native_call`, `ticket::charging_for_call`, `exec::make_native_in`) are inlined out of the release images, so each line ends "no function holds ...: the path was renamed, walk it again", and x86-64's release image also has 733 calls through the GOT into code no symbol names, which the row refuses as not judged (F-110). F-101's closing recorded the first half. So the depth of the build that ships is unverified by any walk (gate log `f107s6-stackrel.log` on 1673059aa, sha256 0594776ea37abceb5be92e0744751c4170167a1e1fbebc6d924ef86711907750; the same on 52d038a57, `f107s4-stackrel.log`).

*Closes when* a walk reads release images -- its paths found by address from the trap entry, GOT slots into unnamed code resolved -- with its own design line, and its rows hold their 4,096 bytes on all three architectures.

### F-126 — a user kernel's bridge stopped carrying a driver's bells after the first one its port refused as full
*State: closed.*


**Found 2026-11-26, closed 2026-11-26, Moderate** (traced 2026-11-06 by mk-net603, ledger 7576, which filed no finding while no profile built with the code; found again and filed by sebastian-27c, reserved by the certification consultant, ledger 10333 P6; filed and closed by sebastian-27c, branch `sebastian-27c/net603`). Where the code stands: `src/kernel/core/lift/core/bridge.rs`, `ferrix-lift-core`, linked only into `linuxd`, a `personality=user` program; `item-hits.py` reads it unclassified, in no ring of the item. Moderate: `fast` and `personality=user` are claimed built on AArch64 with this code, where one full driver port ends that port's bells for the life of the bridge.

Under a user kernel a device core's bell to its driver crosses linuxd's bridge: the core queues it on a local port and "port out" (`spawn_out`) queues it on the driver's kernel port. `PORT_QUEUE` answers `SHOULD_WAIT` for a full port, and the carrier took any refusal for its end and returned, printing `bridge   a bell refused: ShouldWait`. No bell reached that driver again; virtio-net, which waits with no deadline, was rung only by its device's interrupts, and a connection's SYN sat in the ring (`test-net`'s paced fetch: wget in `SYN_SENT` for 60 s, `paced-fetch 143`; BACKLOG 603). Sightings, all x86-64, none recorded on AArch64: `mkf-s3-net`, `mbl-g5e-net`, `mbl-g7-c1-net`, `mkf3b-net2-x86`, `mkn603-f3`, `n27b-f1-net583`, `n27b-f1-plant4`, `n27c-p-1`, `-2`, `-7`, `-10`, `-12`, `-13`: the bell line in 13 of the 14 paced-fetch failures of 113 logs and in none of the 94 passes.

*Closes when* a bell refused as full is dropped and the carrier goes on, as the hybrid's own rings drop it, with the reason no wake is then lost shown by the drivers' loops, and a plant of the refusal FIRES with the old arm and passes with the new.

*Closed 2026-11-26 (sebastian-27c, ledger 10333):* `spawn_out` drops a bell on `Err(ShouldWait)`, counted and printed at the first and each power of two; any other refusal still ends it. Why no wake is lost: M5-LIFT §11, by each driver's loop. Plant P (each bridge's first bell refused as full): with the old `return`, FIRED on x86-64 KVM (`n27c-f6-pb-x86`) and AArch64 TCG under `fast` (`n27c-f6-pb-a64`); on the fix, `n27c-f6-pa-x86` PASSED with the drop printed. `test-net` under `fast`'s values on x86-64 KVM: 6 of 15 failed before (`n27c-p-*`), 10 of 10 PASSED after, five having dropped bells (`n27c-f6-net-x86-*`). "Port in" (`spawn_in`) stays as it was, a BACKLOG row of its own.

### F-124 — check-stack-depth's user-kernel path summed a closure's frame for the region's process_create_shared, and the frame holding its body was in no figure
*State: closed.*


**Found 2026-11-26, closed 2026-11-26, Moderate** (found by sebastian-27c reading FLIP.md's LV.5, reserved by the certification consultant, ledger 10274 L6; filed and closed by sebastian-27c, branch `sebastian-27c/lv5`; introduced by f2b8e51b6, 2026-11-05, when the user kernel's path entered the tool). Moderate, as F-110 and F-111 were for this row: an objective met on a figure that left part of what it names out.

`check-stack-depth`'s path for a `personality=user` kernel, "a region's process made", named its last function by the shortest symbol holding `syscall::native::region::process_create_shared`. In the development image the function is inlined into `syscall::native::region::answer`, and the only symbol holding its name is a closure's instantiation, `Process::with_handles::<.., process_create_shared::{closure#3}>`: the path summed that closure's frame, and `region::answer`, which holds the inlined body, was on no path. So a plant of 16 KiB, then 8 KiB, in `process_create_shared` moved nothing: `n27c-sd-c-x86_64`, `n27c-sd-c-aarch64`, `n27c-sd-c2-x86_64`, DID NOT FIRE, on 8c46fea0a. The figure read 10,664 of 20,480 on x86-64 and 12,160 of 24,576 on AArch64, 2,576 and 1,680 bytes short; `fast` on AArch64 rested on it (`mkf3b-sd-a64`). Nothing went over: the corrected figures are 13,240 and 13,840, with 4,096 to be left.

*Closes when* every function the row sums or roots a walk at is named as itself, a symbol only a closure or another function's instantiation holds refused by name, and a plant on the user path's region call FIRES on x86-64 and AArch64.

*Closed 2026-11-26 (sebastian-27c, branch `sebastian-27c/lv5`, consultant ledger 10274):* `named_on_path` names a path's function, a subtree's root, the timer and the ways in as the function itself: the text ends the symbol, or is followed by its own generic arguments, balanced, and at most Rust's hash; a symbol only a closure or another instantiation holds is a problem by name. The user path names `region::answer`, and `process_create_shared?` where it is a function of its own, the row saying where it was counted when inlined. Self-test cases for each, and for `f::<T>::{closure#0}` and `f::<T>::inner` refused as `f`. A 12 KiB plant in `process_create_shared` FIRED on both architectures (`n27c-l-c-x86_64`, `-aarch64`); `present`'s figures on all three architectures, and the user path's, before and after, are in the landing's message.

### F-108 — a large heap free returns before every processor has dropped its translation (x86-64)
*State: open, Minor.*


**Found 2026-11-09, open, Minor** (reserved by the certification consultant, ledger 8583, filed by r6-vmalloc; introduced by R6, `docs/ROBUSTNESS.md` §2.6).

H.MEM.12 says that once a change to a kernel mapping returns, every online processor translates the address as changed. A free of a large heap block (`mm::large::free`, L.mm.143) clears its leaves and invalidates this processor's TLB only; on x86-64, whose invalidation is local, another processor may still translate the freed address until the area's next purge makes one shootdown for every lazy block. Meanwhile the address is nobody's and is not handed out again, and its frames stay allocated, kept for the purge (H.MEM.17 holds). Only a kernel access through a dangling pointer could use the stale translation. Both Arm builds meet H.MEM.12 at the free: their per-page invalidation is broadcast and complete at its `dsb ish`.

*Closes when* the customer amends H.MEM.12 for this window, with a VULNERABILITY-ANALYSIS entry, or a variant keeps x86-64's leaves mapped until the purge clears them and shoots them down. The question is with the product owner.

### F-122 — test-container's fault-ahead walk passes with write_ahead's room ignored: 6537 A7's check no longer sees the defect it was written for
*State: closed.*


**Found 2026-11-26, closed 2026-11-26, Moderate** (found by sebastian-27c, reserved and confirmed by the certification consultant, ledger 10144 X6; owner sebastian-27c; filed open at 337ca033e and closed by sebastian-27c, branch `sebastian-27c/f122`, consultant ledger 10178). Introduced by 4120b4def into the check, not the product.

`test-container`'s `walk_to_the_limit` is ledger 6537 A7's walk, holding `fault_ahead=on` to the rule that answered A6: a program walking up through fresh memory to just under `memory.max` is charged for nothing a fault brought along, so `memory.events`' `max` does not move. Its control takes `write_ahead`'s room out (the look at the job's limit before a neighbour is committed). That control FIRED on 470b964ac on 2026-11-04 (`mkm-o-walk`, "a walk that fits under memory.max was refused a charge") and DID NOT FIRE on 8cb1eced0 on 2026-11-26 under `fault_ahead=on` (`n27c-r-walk-on-x86`, x86-64 KVM), nor under `off` on either architecture. So the check passes whether or not the room is looked at. Probes on 8cb1eced0, through `gate.sh`, with the room still read and printed and ignored (`n27c-r-walk-probe-room`, `-probe-take`, `-probe-all`): `write_ahead` does meet no room at the walk's end, a neighbour committed there may succeed or be refused (`resolve` answering an error once `at_limit` names the job), and the walk's `memory.events max moved 0` either way. A refused neighbour is not counted where the check reads, or the charge is taken under the limit; which is the trace's to say. Nothing yet shows the product, with no plant, charging or mapping past a job's limit. `fault_ahead=on` (`fast`) stays `built` meanwhile; `off`'s image holds none of the code (FLIP.md, ledger 10144 X7).

*Closes when* the cause is traced by bisecting the control between 470b964ac and 8cb1eced0 (a156af89a, a charge at `memory.max` reclaiming first, is a suspect and no more), and the check judges something the plant moves, its control FIRED on x86-64 and AArch64. It becomes Major, and `fault_ahead=on` goes back to `adhoc` at once, if the trace shows the product itself charging or mapping past a job's limit.

*Closed 2026-11-26 (sebastian-27c, branch `sebastian-27c/f122`, consultant ledger 10178):* **the trace.** The control, through `gate.sh` on develop's first-parent history from 4d8242298 (`fast`'s flip, where it FIRED as `n27c-b-flip`) to 8cb1eced0 (`n27c-b-tip`, DID NOT FIRE), tags `n27c-b-i*`: it last FIRED on 1aea9a223 and first did not on 4120b4def, "A space's resident counts are kept where its regions and its objects' pages meet", whose views are heap charged to the job. The program's own use before the walk rose from 333,912 to 340,216 bytes and the walk came out two pages shorter, 1,962 to 1,960. Faults come one in eight on a walk, and whether the last fault's seven pages ahead reach past the limit depends on where among them the walk ends: at 1,960 they did not. With the room ignored no neighbour inside the walk was refused (`n27c-r-walk-probe-err`, 8cb1eced0); where one met the limit elsewhere it was refused `Backing(OutOfMemory)`. **No charge or mapping past a job's limit was seen**, with the plant or without it: the defect was the check's, which a change of the program's own charges blinded. **The fix:** the walk runs eight times, each after one more page of ballast touched in a mapping of its own and one page shorter, the room at its end the same, so each of the eight places is an end once whatever the program's own charges are (`src/tests/container/src/main.rs`, `walk_to_the_limit`, 8014efd37). Rows on that hash: `test-container` under `fault_ahead=on` and `off`, eight walks each, PASSED on x86-64 KVM and AArch64 TCG (`n27c-g-on-*`, `-off-*`); the control, `write_ahead`'s room ignored under `on`, FIRED on both, at the third walk (`n27c-g-room-x86`, `-room-a64`: "a walk that fits under memory.max was refused a charge").

### F-75 — carry-coverage re-attaches a moved line to one of the same text elsewhere
*State: closed.*

**Closed 2026-12-12** by landing 1 of COVERAGE-ANCHORS.md (ledger 12296,
A4): the evidence names items, not lines, and `carry-coverage.py` has no
diff walk. An anchor resolves only where its item's kind, path and digest
match; one that no longer resolves in its file carries to another only
where exactly one item in the kernel has all three, and drops otherwise.
`anchors.py --self-test` holds F-75's case (a function moved to another
file carries there, and not where two files have it, nor to an edited copy),
and the negative control that drops the digest from the cross-file carry,
`cfa-l1c-ctl-crossfile` through gate.sh, is cited with its hash in landing 1's
commit message (ledger 12328, K2). The conversion dropped the anchors that earlier carries had
already slid onto lines with no code (COVERAGE-ANCHORS.md §2): residual
9 / 1 / 1, verification 486 / 955 / 944 (x86-64 / AArch64 / ARMv7-A).

**Found 2026-10-15, open** (found by bs-a moving checks between files for
the kernel split, `docs/KERNEL-CRATES.md` S1; the certification
consultant's ledger line 1549; a sibling of F-62).

**Minor**, the evidence tooling. `tools/common/gen/carry-coverage.py`
carries the coverage evidence's line anchors through a diff of each file
on its own. When a change moves a function to another file, the diff of
the file it left sees lines deleted, and where a deleted line has the same
text as one that stays -- a closing `}`, an `Ok(None) => {}` -- the
matcher may keep the anchor on the line that stayed. On S1's tree that
put the residual's closing brace of a moved `check_switch_state` on
`check_machine`'s, and moved `iommu/check.rs` verification lines into
`check_firmware_left_on`, so that `TRACEABILITY.md` read `L.iommu.51` as
reached on three architectures with no run reaching it; `carry-coverage
--check` and `gen-coverage-justification --check` both passed on that
carry. The landing carried the moves by span instead, item by item
(`~/ferrix-logs/bs-a/split/carry_moves.py` on nazuna), and its requirement
statuses equal `main`'s. An older drift of the same kind is why the
argument for `arch/x86_64/mod.rs` 273 named `check_exception_entry` while
its line was `check_switch_state`'s brace.

*Closes when* `carry-coverage.py` refuses to carry an anchor whose
enclosing function changed in the carry (moved, renamed or edited around
it), with a test that fails without that rule. Until then, a landing that
moves functions between files carries their evidence by span and states
the requirement-status comparison with `main` in its commit.
`docs/BACKLOG.md` has the row.

### F-115 — a carried coverage anchor slid onto a new function
*State: open, Moderate.*


**Found 2026-11-13, open, Moderate** (found by the certification consultant in D2's code review, ledger 9740 NR.3; filed by ef-30fps; owner: ef-30fps, set on 2026-11-13 by the session that held the product owner's seat that night).

`carry-coverage.py` carries a reached statement's anchor through a diff by its text. D2 added `check_a_space_emptied_at_its_end_with_every_allocation_refused` to `user/check.rs` just after `check_a_read_of_an_inaccessible_region_is_refused`, and the reached anchor at the old function's closing line (608, a lone `}`) was carried to the new function's closing line (670) in all three `coverage-<arch>.json` files, where it belongs at 609. No coverage run executed the new function, yet `TRACEABILITY.md` read L.user.247 as reached on all three architectures, and `carry-coverage.py --check` and `gen-coverage-justification.py --check` both passed. The same mechanism as F-75, for an insertion rather than a move. D2 put the anchor back by hand and checked every function it adds for a carried anchor inside it.

Seen again on 2026-11-13 (ef-30fps, branch `fix/cut-reclaim`): two functions added after a function whose closing line was reached took that anchor with them on x86-64, in the Linux personality's `fs/check.rs` (line 622 carried to the new function's last line) and `fs/btrfs_write_check/reclaim_check.rs` (303 carried to 434); both put back by hand, and every line the branch adds checked against the three anchor lists. A second sighting of the same kind there: `carry-coverage.py` run twice on one working tree applies the diff twice, since it takes the tree's evidence to be at the base commit's lines, and `--check` passes on the result (the personality's `reclaim_check.rs` went from 151 reached lines to 107). The evidence files must be restored from the base before a second carry.

*Closes when* the carry never places an anchor on a line the diff added, with a self-test case of a new function inserted after one whose closing line was reached; and a carry on a tree already carried changes nothing or is refused, with a self-test case (ledger 9881 C2).

---

## C. Requirements

### F-15 — no low-level requirements
*State: open, Major.*

**Advanced 2026-09-27 (W-8 steps 1 and 2).** The level above them and their
format exist. `docs/sysml/13-item-requirements.sysml` holds **51 high-level
requirements** (`H.MEM`, `H.OBJ`, `H.SCHED`, `H.IRQ`, `H.DMA`, `H.TRAP`,
`H.BOOT`, `H.QUOTA`, `H.FAIL`), decomposed from the eight objectives of
SECURITY-TARGET §8.2 and ASR-1 to ASR-8 so that each of the sixteen has at
least one; and `ItemLowLevel`, whose `unit` the gate resolves to a function
of the item's product code. **0 low-level requirements** are written: the gate
reports all 2,335 product functions as named by none (without failing).
*Still open:* every low-level requirement; W-8 step 3 (`object/`) is next.

**Advanced 2026-09-27 (W-8 step 3).** `object/` is the first subsystem with
its low-level requirements complete: **103** `L.object.*` in
`docs/sysml/14-object-requirements.sysml`, each naming the functions that
carry it. Of its 261 product functions 173 are a requirement's unit, 83 are
accessors (one statement or expression, no branch, no `unsafe`: covered by
the requirement they serve, the gate's rule) and 5 check code awaiting a
move; **0 are named by none**, and the gate fails a new function there that
no requirement names. Item-wide, 1,469 of 2,335 product functions are still
named by none. *Still open:* the other subsystems (W-8 step 4).

**Advanced 2026-09-27 (W-8 step 4, `iommu`).** `iommu` is the second
subsystem complete: **43** `L.iommu.*` in
`docs/sysml/16-iommu-requirements.sysml`. Of its 95 product functions 76 are
a requirement's unit and 19 accessors; **0 are named by none**. Four boot
checks moved out of product files into check files (`check_iommu`,
`check_dma_faults`, `check_domains`, `check_quarantine`), so the item has
2,332 product functions (2,338 before), of which 1,393 are still named by
none. *Still open:* the other subsystems.

**Advanced 2026-09-27 (W-8 step 4, `mm` and `user`).** 166 more:
`L.mm.1` to `L.mm.61` and `L.user.1` to `L.user.105` in
`docs/sysml/17-memory-requirements.sysml`. Of the 297 product functions of
`mm`, `vmap`, `early` and `user`, 236 are a requirement's unit, 49
accessors and 12 check code; **0 are named by none**, and the gate holds the
four as complete. Item-wide, 1,178 of 2,330 product functions are still
named by none. *Still open:* the remaining subsystems.

**Advanced 2026-09-27 (W-8 step 4, `smp`).** 32 more: `L.smp.1` to
`L.smp.32` in `docs/sysml/22-smp-requirements.sysml`. Of smp's 57 product
functions 38 are a requirement's unit, 17 accessors and 2 check code
(`run_everywhere`, `next_job`); **0 are named by none**, and the gate holds
`smp` as complete. Item-wide, 1,145 of 2,345 product functions are still
named by none. *Still open:* the remaining subsystems.

**Advanced 2026-09-27 (W-8 step 4, `console`).** 41 more: `L.console.1` to
`L.console.41` in `docs/sysml/23-console-requirements.sysml`, two of them
on the Arm ports' console choice. Of console's 74 product functions 62 are
a requirement's unit, 10 accessors and 2 check code
(`console::input::check`, `console::output::check`); **0 are named by
none**, and the gate holds `console` as complete. Item-wide, 874 of 2,346
product functions are still named by none. *Still open:* the remaining
subsystems.

**Major.** 33 requirements exist, all at system level (`<'G.1'>` kernel
threads, `<'G.2'>` address-space scale). DO-178C needs high- and low-level
requirements with the design between them; 62304 §5.4 needs detailed design
down to the software *unit*; EN 50716 needs a Software Requirements
Specification traced to components.

49,431 lines of item product code trace to 33 requirements.

### F-16 — requirements are narrative, not verifiable
*State: open, Major.*

**Advanced 2026-09-27 (W-8 steps 1 and 2).** The item's requirements are no
longer prose: each of the 51 high-level ones carries a `statement` with
*shall* about observable behaviour and a pass/fail `criterion`, counted where
there is a count, and the gate refuses one without either. The 33 goal-level
requirements of `01-requirements.sysml` stay rationale, as they should: they
are the parents, not the requirements a test discharges. *Still open:* the
same for every low-level requirement as it is written.

**Advanced 2026-09-27 (W-8 step 3).** The 103 `L.object.*` requirements
carry both, and the pilot tightened the rule: a statement says no more than
its criterion tests. Applying it split or restated eight of step 2's
high-level ones in object/'s areas (63 high-level now) and found four in
other areas to propose (`H.SCHED.3`, `H.OBJ.2`, `H.IRQ.1`, `H.QUOTA.5`;
IMPLEMENTATION.md W-8). *Still open:* the other subsystems' low level.

**Advanced 2026-09-27 (W-8 step 4, `iommu`).** The 43 `L.iommu.*`
requirements carry both, and the same rule split two of step 2's: `H.DMA.2`
into `H.DMA.2`, `6` and `7`, and `H.DMA.3` into `H.DMA.3` and `8`, one
check able to prove each (66 high-level now).

**Advanced 2026-09-27 (W-8 step 4, `mm` and `user`).** The 166 memory
requirements carry both. The rule narrowed `H.MEM.4` to what its sweep walks
-- the kernel's own root and the identity root -- and so found that O.WXN,
as stated, does not cover user mappings, which may be writable and
executable at once as on Linux (`H.MEM.18` says what the kernel does refuse
a program). Splits by the one-check rule: `H.MEM.5` (and `H.MEM.13`),
`H.MEM.7` (`H.MEM.12`, `H.MEM.17`), `H.MEM.8` (`H.MEM.16`), `H.FAIL.2`
(`H.FAIL.3`); new: `H.MEM.14`, `H.MEM.15`. 74 high-level now.

**Advanced 2026-09-27 (W-8 step 4, `smp`).** The 32 `L.smp.*` requirements
carry both. No split was forced; three high-level ones say what smp does
that nothing said -- `H.SCHED.6` (each processor finds its own record),
`H.MEM.19` (grace periods outlast readers), `H.BOOT.5` (every described
processor comes up) -- 77 high-level now. `H.FAIL.1`'s statement promises
the other processors stopped, which its criterion does not test; the split
is proposed in IMPLEMENTATION.md W-8.

**Advanced 2026-09-27 (W-8 step 4, `console`).** The 41 `L.console.*`
requirements carry both. Seven high-level ones say what the console does
that nothing said, 95 high-level now: `H.BOOT.9`, the kernel log holds no
slide and no kernel address (F-31's KASLR half, under O.ISOLATE: proposed,
since no requirement covered it); `H.TRAP.13`, a read of a log ring
(verified); `H.TRAP.14` and `H.TRAP.15`, a program's output and the log as
written; `H.SCHED.10` and `H.SCHED.11`, the console's holds with interrupts
masked and its writers' sleep; `H.FAIL.4`, a report past a held lock. The
port's lines out and bytes in refine the x86-64 slice's `H.BOOT.8`.

**Major.** They are prose doc comments (*"Forces: 1:1 kernel threads, a real
futex, per-thread TLS registers"*) explaining why the system is shaped as it
is. Excellent design rationale; not requirements with pass/fail criteria that a
test can be written against and an assessor can check.

---

## D. Tools

### F-17 — the compiler is unqualified
*State: open, Major.*

**Major.** `rustc 1.99.1` (1.97.1 until 2026-11-06), pinned exactly, no unstable features in `src/kernel/` or
`src/boot/common/uefi/` — good practice, and not qualification evidence.

Ferrocene is the concrete route: a qualified Rust toolchain with evidence
packages for IEC 62304 Class C, IEC 61508 SIL 4 and ISO 26262 ASIL D. Adopting
it means pinning a Ferrocene-released rustc and checking the qualified target
list; `armv7a-none-eabi` and the three UEFI targets are the ones expected to
fall outside it.

**The gap widened on 2026-11-06** (ledger 7667 R.8). The product is now
built by rustc 1.99.1, while Ferrocene's newest release, 26.05, is Rust
1.95: four minor versions behind the pin, where it was two under 1.97.1.
`cargo xtask check-ferrocene` builds the kernel and the item's crates with
upstream 1.95.0 and so shows only that the source compiles there, not that
the object code Ferrocene would make is the product's. The gap's present
cost in the source is three `#[expect(clippy::manual_isolate_lowest_one)]`
(ferrix-pci's BAR sizing and two in `arch/x86_64/powerctl/check.rs`), kept
because `isolate_lowest_one` is newer than 1.95. F-17 stays open.

*Second audit, 2026-12-09 (agent d08e).* The target the Ferrocene route
names is not the target `max`'s kernel is built for: F-136.

### F-18 — six code generators produce product code and are unqualified
*State: open, Moderate.*

**Moderate.** `gen-wayland-protocol.py`, `gen-xkb-tables.py`, `gen-font.py`,
`gen-term-font.py`, `gen-panic-catalog.py` and `gen-btrfs-fixtures.py` emit
committed source. Under EN 50716 §6.7 each is class T3; under DO-330 each needs
qualification or output verification.

Mitigating: each has a `--check` mode that fails the build when its output and
its input disagree, which is the beginning of the argument.

Only `gen-panic-catalog.py` and `gen-font.py` touch the item; the rest generate
load-ring or compositor code and are out of scope at the present boundary.

**Tool operational requirements written 2026-09-25**: [TOOLS.md](TOOLS.md) §6
carries TOR-1 and TOR-2 for those two — what each shall and shall not do, its
failure mode, how it is verified, and the residual that generator and
`--check` share code so the verification is not independent. The documentation
half is done; the finding stands because a shared-code check is not
qualification.

### F-19 — the build driver and gates are unclassified
*State: open, Moderate.*

**Moderate, classified 2026-09-25.** [TOOLS.md](TOOLS.md) §3 gives every gate
and `xtask` a T1/T2/T3 class, and §6's TOR-3 covers `coverage-report.py`, the
one whose failure would be least visible — coverage is offered directly as
evidence against DO-178C table A-7 rather than used to find defects, so a tool
that over-reports produces a number nobody can distinguish from a correct one.

TOR-3 records that it has **no independent verification** and does not pretend
otherwise. Its mitigation is that both biases are declared, the residual is
enumerable, and cross-checking it against raw `objdump` is what found three
measurement defects. Qualification would need a second implementation.

That mitigation was tested on 2026-09-26 and held only partly: two more
defects were found, and the published 81.9% had both (F-10). Neither showed in
the tool's own output. They were found by comparing architectures, which
disagreed on generic code every boot runs -- a cross-check, not a second
implementation, and one the per-architecture evidence now makes routine.

The finding stands on that residual.

*Second audit, 2026-12-09 (agent d08e).* "Every gate" above is no longer
true of TOOLS.md: F-135 names 27 tools without a row, and no check that
would notice one.

*2026-12-09 (agent d08f, at the certification review's request, ledger
11094 Q1).* One tool TOOLS.md classes is not identified at all: the gate
host's AArch64 and ARMv7-A QEMU report `9.2.4 (v9.2.4-dirty)`, and the
tree, the commit and the local changes that built them are recorded
nowhere. TOOLS.md §3 says so since that day; recording them is a row of
`docs/BACKLOG.md` ("the gate host's Arm QEMU is not identified"), owned by
the coordinator. Nothing was measured for this note beyond the version
line every gate log prints.

*2026-12-09 (agent d08f, at the certification review's ruling, ledger
11224 N3).* TOOLS.md section 3 gave `xtask` one class, T2, for the whole
program. Its builder half is T3 by the register's own definition: `build`,
`slot-image`, `signed-slot-image` and the other builders of section 3b
drive cargo with a profile's flags and write the image, so a defect in
them can reach the product undetected. Section 3's row and section 3b now
say so (T2 as the harness, T3 as the build driver). For the T3 half there
are no operational requirements and no qualification argument, and
whether the gates that boot what it builds verify its output is written
nowhere. That is this finding's subject by its title, so no new finding
is filed for it; the grade stays Moderate, as F-18's is for six
unqualified T3 generators.

### F-136 — `max`'s kernel is built for `aarch64-unknown-none-softfloat`, and the qualified-compiler route names `aarch64-unknown-none`
*State: open, Moderate.*

**Moderate**, opened 2026-12-09 (the second DO-178C audit, of `develop` at
e29336d25, agent d08e, ledger 11016). Under F-17's subject and
narrower than it; it concerns `max`.

`docs/MICROKERNEL.md` §6.5, `docs/microkernel/RESEARCH-CHECK.md` and F-17
rest the compiler's qualification on Ferrocene, and §6.5 says "Of the
kernel's targets it qualifies `aarch64-unknown-none` only". That is not one
of the kernel's targets. The AArch64 kernel is built for
`aarch64-unknown-none-softfloat`: the gate's target directory
(`target-gate-slot-4/aarch64-unknown-none-softfloat/release/ferrix-kernel`,
gate `d08e-max-rel-a64`), [SOUP.md](SOUP.md) and
`check-ferrocene-rust.py` all say so. Ferrocene's published target list for
its 1.95 release (`ferrocene/doc/user-manual/src/targets/index.rst`, branch
`release/1.95`, fetched 2026-12-08, sha256 `2bc81321e6ce61be751187d07f882240f53af17d76b7ecb5c156b990b1c0322f`) does
not contain the string `aarch64-unknown-none-softfloat`. Its table of
qualified targets lists `aarch64-unknown-none` ("Only qualified when
cross-compiled from" `x86_64-unknown-linux-gnu`); the only soft-float
AArch64 entries are ARMv8-R's, under "Experimental Targets"; and
`x86_64-unknown-none` and `armv7a-none-eabi` are not in it, as §6.5 says.
So by that list the vendor qualifies none of the kernel's three targets,
where the plan reads as if it qualified one.

Not checked: whether a later Ferrocene release lists the target, whether
the vendor qualifies it on request, and what the two targets differ in
beyond the compiler's use of the floating-point registers. The soft-float
target is what keeps compiled kernel code out of those registers, so moving
to the other target is not a rename.

*Closes when* the vendor's statement for the release the evidence build
will use names the kernel's target as qualified, or the documents say the
target is outside the qualified list and what stands in its place, or the
kernel is built for a qualified target with its floating-point use shown
absent by a check on the image.

**2026-12-09, the plan's sentence corrected, not closed** (agent d08f, who did
not write this finding; reviewed with its landing). Reproduced: the file
fetched again on 2026-12-09 has the sha256 above; it holds no
`aarch64-unknown-none-softfloat`, no `x86_64-unknown-none` and no
`armv7a-none-eabi`, its qualified table lists `aarch64-unknown-none`, and its
only soft-float AArch64 entries are the two ARMv8-R ones under "Experimental
Targets"; `Arch::kernel_target` (`tools/common/xtask/src/paths.rs`) names
`aarch64-unknown-none-softfloat`. `docs/MICROKERNEL.md` §6.5 no longer says
the vendor qualifies one of the kernel's targets: it says the list qualifies
`aarch64-unknown-none`, that the kernel is built for the soft-float target
the list does not name, that by the list none of the three targets is
qualified today, and that nothing stands in the target's place (upstream
rustc builds the kernel, F-17). [TOOLS.md](TOOLS.md) §1 said
"`armv7a-none-eabi` and the three UEFI targets are the ones expected to fall
outside it", which read as if the x86-64 and AArch64 kernel targets were
inside (the landing's review, ledger 11094 E1); it now says what the list
holds, the list naming no UEFI target either. That is the first half of
this entry's second route. The second half is not met, by the review's
ruling and not only by this note's reading: "nothing stands in its place" is
the finding restated, not answered, and choosing between the vendor's
statement and a build for the qualified target is not this note's to make.
`docs/microkernel/RESEARCH-CHECK.md`'s row "`aarch64-unknown-none`
qualified: confirmed, with condition" is left as the dated research record
it is; it is true of the list and does not say the kernel is built for that
target.

---

### F-142 — the SysML reader drops every declaration after a string that is never closed, and reports none of them
*State: open, Minor.*

**Minor**, opened 2026-12-09 (agent d08f, from its own reproduction; the
certification review found it in the reading of F-135's scripts and
confirmed the id, ledger 11224 N4).

What was seen. `tools/common/gen/sysml/parser.py` is the reader of
`docs/sysml/`: `check-traceability.py` takes every requirement
TRACEABILITY.md lists from it, and TOOLS.md section 3a classes it T2,
load-bearing. A string literal that is never closed runs to the end of
the file in both of its scanners (`_end_of_string` returns the file's
length; the declaration scanner's loop stops at the end of the text), so
everything after it is swallowed into the literal. Nothing is reported:
`unparsed`, the list of declarations the reader could not place, stays
empty. Reproduced on develop at 28d0d70f2 with `parse_text` on a package
of three requirement usages written as the model writes them
(`requirement <'P.1'> first : ItemHighLevel { attribute :>> statement =
"..."; ... }`): whole, it returns `first`, `second` and `third` with their
attributes; with the closing quote of the first statement taken out it
returns `first` alone, without its attributes, and an empty `unparsed`;
with the second statement's taken out, `first` and `second`.

Where it stands. No file of `docs/sysml/` has such a string today: a scan
of the 27 files, skipping comments and honouring escapes, ends none of
them inside a string (2026-12-09). What would show one is indirect: a
requirement that leaves the model leaves TRACEABILITY.md and the
generated architecture documents, and `check-traceability.py` and
`gen-arch-doc.py --check` then fail as stale until someone regenerates
both. A regeneration that is not read line by line makes the loss
silent.

Why it is a finding. The trace is evidence against DO-178C's
traceability objectives (tables A-6 and A-7; from memory, not checked
against the text), and the reader is what makes a requirement exist for
it. A reader that loses requirements without a word is a T2 tool failing
to detect what it is there to show.

*Closes when* the reader refuses, or reports as unparsed, a string that
is not closed before the end of its file; a planted model in the reader's
self-test (`tools/common/gen/sysml/tests.py`, a step of `check`) holds
that; and `check-traceability.py` itself refuses a model whose `unparsed`
is not empty, rather than resting on `gen-arch-doc.py --check`.

## E. Safety and security analysis

### F-20 — no hazard analysis and no risk management file
*State: closed.*

**Closed at the element level 2026-09-25** by
[SAFETY-MANUAL.md](SAFETY-MANUAL.md) §5: nine failure modes of the element
(ten since 2026-09-26, FM-10 the shootdown wait),
each with its effect at the element boundary, its detection, its mitigation and
its residual. FM-9 — kernel stack overflow with no guard page and no depth
bound — is named as the least-defended.

The earlier text on this finding was wrong in an instructive way. It said the
analysis needed a device and that a generic hazard list "would be a document,
not evidence". That is not how general-purpose kernels are certified: ISO 26262
Part 10's *safety element out of context*, EN 50716's *generic software* and
DO-178C's *reusable software component* all exist precisely so a component with
no application of its own can be analysed against **assumed** safety
requirements, with the system-level analysis exported to the integrator as an
assumption of use. QNX, PikeOS and VxWorks 653 all ship exactly this.

So the element's half is done and the system's half is exported as AoU-1 rather
than missing. What remains open is the *integrator's* risk file, which by
construction is not ours to write.

### F-21 — no Security Target
*State: closed.*

**Closed 2026-09-25** by [SECURITY-TARGET.md](SECURITY-TARGET.md): TOE
description and scope, assets, threats, assumptions, security objectives, SFRs
drawn from CC Part 2, a TOE summary specification mapping each objective to the
code and the evidence, and rationale. EAL5+ (ALC_FLR.2) claimed.

Superseded by F-21a and F-21b, which are what the ST itself records as the
reasons it would not survive evaluation.

### F-21a — no vulnerability analysis
*State: closed.*

**Closed 2026-09-25** by
[VULNERABILITY-ANALYSIS.md](VULNERABILITY-ANALYSIS.md): all seven ST threats,
attack paths enumerated per threat with the resisting mechanism, the evidence
and a verdict. Five residual vulnerabilities V-01 to V-05, superseded by F-32.

It also corrected an error in the Security Target it was written against, which
is the most useful thing it did. See F-32.

### F-32 — no SMAP, SMEP or PAN; one software check guards kernel memory
*State: closed.*

**Closed 2026-09-25**, with one honest caveat about the emulated CPU.
`CR4.SMEP` and `CR4.SMAP` are set in `init_traps` when CPUID reports them, and
secondary processors inherit them through the `CR4` snapshot
`smp::secondary_start` already copied. The boot says so:
*"cpu   ring 0 kept out of user pages: SMEP on, SMAP on"*.

**Turning it on found three real violations, and all three are in test code.**
`user/check.rs` installs an address space and reaches a user linear address on
purpose — to prove the processor walks an installed space, and to prove a
task's own space is the one installed when it runs. SMAP refused each, loudly:
a page fault at 0x50000000, then 0x30000000. They are bracketed with
`arch::permit_user_access` / `forbid_user_access`, `EFLAGS.AC` via `stac` and
`clac`, with the window kept tight around the access in the case that yields,
since `AC` is part of the context a switch carries.

**No product-code path needed one.** That is the result worth having: the claim
in `uaccess`'s header — that every legitimate access to a program's memory goes
through the direct map and never through a user linear address — is now
enforced by hardware rather than asserted, and it survived `test-boot`,
`test-threads` and `test-vfs`.

**AArch64 has PAN too**, implemented the same way: `PSTATE.PAN` set, and
`SCTLR_EL1.SPAN` *cleared* so an exception entry from user mode does not undo
it — the part that is easy to miss, since leaving SPAN set turns the protection
off for exactly the code that handles system calls. It needed no access windows
beyond the three SMAP already required, which confirms the same invariant holds
there.

Two things about it are worth recording rather than glossing.

The instruction is emitted as a word. `msr pan, #1` needs the ARMv8.1 `pan`
extension the target does not enable; `.arch_extension pan` inside an `asm!`
changes assembler state for the whole translation unit and broke section
emission, failing the link on anonymous constants; and a `const` operand to
`.inst` did the same. `0xd500419f` and `0xd500409f` are written literally, with
the derivation in a comment — the same two words Linux emits.

And the reference configuration's CPU does not have the feature. `cortex-a72`
is ARMv8.0; PAN is 8.1. The boot correctly reports *"PAN unavailable"* and
carries on. Demonstrated on a CPU that has it via `FERRIX_ARM_CPU=max`, which
prints *"PAN on"* and reaches `FERRIX-BOOT-OK`. Whether to move the Arm
reference CPU is a project decision about what every Arm test runs on, not a
certification fix, and it is left open deliberately.

**ARMv7-A cannot have it at all**: the Cortex-A7 is ARMv7-A and PAN is an
ARMv8.1 feature. There the software bound check remains the only barrier, and
V-01 stands. That is a hardware limit, not a gap that work closes.

Original text follows.

**Was:** **Major.** `uaccess.rs` says so in its own header and the code confirms it: no
`CR4.SMAP` or `CR4.SMEP` bit is set on x86-64, no `PAN` on AArch64. The bound
check in `uaccess` is the only thing between a user pointer and a read or write
of kernel memory at kernel privilege (V-01), and it bears on three of the seven
threats.

The mitigation is sound — one chokepoint, checked first, before any arithmetic
that could wrap — and it has no defence in depth. One syscall that ever
dereferences a user pointer without going through `uaccess` is an immediate
compromise; SMAP and PAN exist to make that a fault instead.

Worth recording how it was missed: an early sweep of this tree counted 56
matches for "smap" and concluded the feature was wired up. They are
`smap_base`, `smap_len` and `smap_phys` — the **s**ystem **map**. The Security
Target asserted SMAP/PAN enforcement on that basis until the vulnerability
analysis checked the registers.

*Closes when:* SMEP and SMAP are enabled on x86-64 with `stac`/`clac` around
the copy, and PAN on AArch64.

### F-31 — no side-channel or layout-randomisation defences
*State: closed.*

**Closed 2026-09-26**, both halves built behind the kernel's one build switch,
and checked by every boot. What they do not reach is carried as V-06 and in
[SPECULATION.md](SPECULATION.md) §9, not argued away.

*Was:* no Spectre, Meltdown or cache-timing analysis, and no mitigation — no
retpolines, no KPTI, no IBT or shadow stacks, no ASLR or KASLR.

*Now, the side-channel half:* analysed per architecture and built, behind the
kernel's one build switch. `cargo xtask --mitigations on`, the
default and the reference configuration, gives every program-chosen index at
the system call boundary a clamp a misprediction cannot see past (syscall
numbers, handles, descriptors, user addresses), and applies what each
processor needs and offers: on x86-64 enhanced or automatic IBRS, STIBP, SSBD,
`IBPB` and a return stack refill at each switch of address space, `VERW` on an
MDS-exposed part, a `swapgs` fence and cleared registers on entry; on AArch64
the Spectre-BHB loop, `SSBS` or firmware's workaround 2, and firmware's
workaround 1 at a switch, each decided by every core for itself so that a
machine of mixed cores (a Pixel 7's A55s, A78s and X1s) gets what each kind
needs; on ARMv7-A `BPIALL`/`ICIALLU` for the cores Arm lists
as affected, of which the reference Cortex-A7 is not one. Every processor reads
back what it wrote and the boot check fails otherwise (FX-0307); the boot log
names what is covered and what is not, on AArch64 for each kind of core. `--mitigations off` compiles all of it
out, and `cargo xtask check` builds both settings. Measured cost under KVM: +1.0%
on two million system calls, +2.8% on a thousand fork-exec-waits.

*Now, the layout half* ([SPECULATION.md](SPECULATION.md) §6.1): the loader moves
the kernel image, the direct map and the top of the vmap arena each boot, each
from its own word of `EFI_RNG_PROTOCOL`. That is 18, 16 and 17 bits on x86-64
and AArch64, and 11, 8 and 9 on ARMv7-A. The kernel is linked as a static PIE
on the 64-bit pair. On ARMv7-A, whose prebuilt `core` rules a PIE out, it is
linked with `--emit-relocs`, and the loader applies the fixups
`ferrix_elf::Elf::fixups` reads. Stage 1 refuses a kernel that is not where
the loader says, a claimed move that did not happen, and a kernel built to
move that arrived without its fixups (FX-0101). Every `test-boot` requires the
move on `on` and the fixed image on `off`. `cargo xtask test-kaslr` requires
two boots to get two layouts. x86-64 sets UMIP, without which `SIDT` would
read the IDT's address out of the image. `--mitigations off` links the fixed
static image it always was, and moves nothing.

What a processor needs and the build cannot give it — a Meltdown-affected part,
one with no IBRS form, no `IBPB`, no `SSBD`, or on x86-64 no UMIP — is excluded
by AoU-11 rather than mitigated. Retpolines were evaluated and rejected: the pinned
compiler has them only through a deprecated target feature scheduled to become
an error, and not in the precompiled `core` and `alloc`.

*The criterion, clause by clause.* KASLR exists, on all three architectures,
and the build checks it. IBT and shadow stacks are argued out: both need a
nightly compiler flag (§9). The residuals §9 lists are each built, argued or
carried:

* KPTI is argued, as not needed on the reference processors and excluded by
  AoU-11 on those that need it.
* Cache timing between processes is exported, as partitioning to the
  integrator (AoU-11).
* The libraries' clamps without `csdb`, and the tables below the system call
  boundary, are **carried** as V-06, not argued away.
* So is KASLR's own limit. Without KPTI a program with a timer can find the
  kernel, so KASLR makes an exploit need a disclosure. It does not keep the
  layout from a local timing attacker, and ASR-1 does not rest on it.

At `AVA_VAN.4`'s moderate attack potential the half built first was the half
that mattered more. Without it, isolation between processes held only
against programs that did not time their loads.

### F-34 — the direct map aliased the kernel's text writable
*State: closed.*

**Found and closed 2026-09-26.** Recorded as a finding although it never stood
open over a landing, so that O.WXN's evidence can say what the W^X sweep did
not see and when that stopped.

*Was:* **Major.** The direct map aliases every byte of RAM, the kernel image's
own frames included, and both loaders mapped all of it read-write and never
executable. The image mapping's text was read-execute and its read-only data
read-only, and the W^X sweep passed, since it asks each mapping about itself
and the alias was never executable. But a write through the alias changed the
code the image mapping runs. So O.WXN held for every mapping and the property
it exists for did not: a kernel write primitive (V-01 on Arm, or any
out-of-bounds write) could patch kernel text without making anything
executable writable. It was found by the KASLR work (F-31). KASLR moves the
direct map but not the image's physical placement, so a disclosure of the
direct map's base was enough to find the alias.

*Now:* both loaders (`src/boot/common/uefi/` and the Pixel 7 loader) cut each direct-map run
around the physical span of the image's non-writable segments
(`ferrix_bootinfo::read_only_span` and `split_run`, host-tested) and map that
span `KERNEL_RODATA`. `.data` and `.bss` stay writable in the alias: they are
writable in the image anyway, never executable in either, and the kernel's
early page tables are in `.bss` and are written through the direct map. No
kernel code writes its own text or read-only data. There are no alternatives,
static keys or text pokes, and the KASLR fixups are applied by the loaders
before the switch.

A caller could still have mapped the text writable, since `vmap::map_device`
mapped any physical address it was given, and the stage 2 device-window
checks did exactly that over the image's first page. Every interface that maps
a physical address its caller names now refuses a range touching any part of
the image, before anything is mapped (`mm::overlaps_image`):
`vmap::map_device` with `VmapError::KernelImage`, early boot's device windows
with `EarlyError::KernelImage`, and a user space's device and GPU-window
mappings (`AddressSpace::map_device`, `map_window`) with `SpaceError::Refused`,
whatever aperture or window the caller holds. The whole image, not only its
text: its data is RAM the kernel uses cacheably, and no device has registers
in it. The device-window checks now use a frame they allocate.

*Checked by the build:* after the W^X sweep, every boot walks the kernel's
tables for every mapping of the text's and read-only data's frames. It fails
with FX-0204 if one is writable, or if the direct map does not alias the whole
span (*"sealed 4416 KiB of text and read-only data, 1697 mappings of it,
none writable"* on x86-64). A loader with the cut but without the seal was
refused by name. A write of one byte of text through `mm::direct_map` faults
on all three architectures with FX-9001 (*"page fault at … (kernel write,
protection)"*). Both results are quoted in the commit that added the sweep.
Each boot also asks for the refused windows and requires the refusal: stage 1
an early window over the text, stage 2 `vmap::map_device` over the text's
first bytes, a range running into the image from below, a page in its middle
and its last byte, and stage 6 a user device mapping and a GPU window over it.
With each refusal removed in turn (scratch), x86-64 stops at *"stage 1
self-check failed: an early device window over the kernel's text was
mapped"*, *"stage 2 self-check failed: a device window over the kernel image
was mapped"* and *"stage 6 self-check failed: a user device mapping of the
kernel's image was not refused"*.
The cost is 1022 more 4 KiB leaves on each architecture: the image sits on a
page boundary, so each edge of the span breaks one 2 MiB block. Boot time
under KVM did not change measurably.

*Not reached:* the image's physical placement is still fixed (V-06), so a
disclosure of the direct map's base still gives the alias of the image's data,
which is writable in its own mapping too.

### F-36 — a user page table went back before the shootdown that covered it
*State: closed.*

**Found and closed 2026-09-26.** Recorded as a finding although it never stood
open over a landing after it was seen, so that ASR-1's evidence can say what
the shootdown order did not cover and when that stopped.

*Was:* **Major.** `user/space.rs` states the order a translation comes down
in: out of the tables under the space's lock, the set of processors that may
hold it read, the shootdown sent and every answer waited for, and only then is
anything the translation reached given back. The leaf frames followed it.
The page tables did not: `mm::unmap_in` freed each table the moment an unmap
emptied it, in its unmap callback, which is step one. A processor caches the
walk as well as the leaf -- x86-64's paging-structure caches and the Arm walk
caches keep "the table for this 2 MiB is at frame F" -- and clearing the
parent's descriptor in memory does not reach them; only the invalidation does.
So between the unmap and the shootdown's last answer, another processor running
the same space could walk *through a table already back in the allocator*. A
frame handed out in that window to another thread of the program, as a page
it could fill with descriptors of its own choosing, would be read by that walk
as a table, and translate to any physical memory with the user bit set. An
isolation break in the core, reached by `munmap`, `mprotect`, `mremap`,
`madvise`, `fork`'s copy-on-write takedown and a VMO taking its pages back. The
kernel's own unmaps were never affected: `unmap_kernel_all` held its tables
until after `flush_tlb_everywhere`. IOMMU domains had the same order:
`unmap_io` freed a table before the unit's invalidation, and VT-d's
paging-structure caches and the SMMU's walk cache would walk it for a device.
It was reported by the memory coverage work and confirmed by reading.

*Now:* `mm::unmap_in` takes the shootdown's own `TlbPages` and adds to it the
range and every table it emptied, unlinked but still allocated
(`mm/unlinked.rs`), and `smp::flush_tlb_pages` gives the tables back only after
every processor it reached has answered. The list takes no memory, since an
unmap cannot report running out (F-23): it is threaded through the emptied
tables' own first descriptors, and a page-aligned address has its low bits
clear, which no encoding -- x86-64, VT-d, Arm long or short descriptors, stage
1 or 2 -- reads as valid. A domain's unpin, and a failed pin's rollback,
release the tables after the unit's flush has completed, and keep them if it
never did. A list dropped unreleased keeps its tables for good and counts them.
Trees no processor can walk -- a dropped address space, and the secondaries'
bring-up trees, which each core left with a full TLB flush -- still free at
once, through `mm::unmap_unwalked`. The `mm::prune_in` the memory coverage
work adds, which gives back the empty tables a failed map leaves, runs only
as a space is dropped and is right to free at once for the same reason.

*Checked by the build:* stage 4 maps and unmaps a page in a fresh tree and
requires every table the unmap emptied to be still allocated and not counted
given back when it returns, and the shootdown to give back exactly those.
With the old callback put back (scratch), x86-64 `--smp 2` stops at
*"stage 4 self-check failed: an unmap gave back the tables it emptied before
its shootdown"*. Stage 6 requires that no unmap's tables were ever kept for
want of a shootdown. What the build cannot show is a walk landing in the
window: under TCG QEMU caches no intermediate walk at all, and under KVM the
window is a few microseconds wide and the freed frame must be reused and
filled in it. The fix rests on the ordering rule it restores, which the check
holds.

### F-21b — the TOE claims no audit and no authentication
*State: closed.*

**Closed 2026-09-27**, both halves.

*The FAU half* by [AUDIT.md](AUDIT.md), built in three slices: the store
(two rings of static storage, gapless numbering and a lost count, fairness
per budget, the boot's own records pinned), a record at each decision the
TSF makes, and the reader -- a read-only capability only pid 1 holds,
`audit_read`, init keeping the record on the volume, and nothing before a
power action lost without a line on the console. The Security Target claims
FAU_GEN.1, FAU_GEN.2 (refined to the TSF's own subjects), FAU_SAR.1,
FAU_SAR.2, FAU_STG.1 and FAU_STG.4 (overwrite the oldest, counted and
reported; not .3) under
O.AUDIT, for P.ACCOUNTABILITY, and O.AUDIT's thirteen `H.AUD` requirements
are each verified by a check -- boot checks, `test-init` and a
`ferrix.checks=skip` boot read from outside -- with a negative control for
every recording site. A record costs 21 ns under KVM (MEMORY-AND-TIMING
§1.7). The records once on disk are OE.AUDIT_STORE's, and a DMA fault after
boot is recorded only when something reads the unit, which the ST states.

*The FIA half* by the environment: OE.AUTH and A.AUTH (1cd1806f), `authd`
identifying and authenticating people and keeping the log of it outside the
TOE.

*Was:* **Moderate.** There is no FAU family at all, and FIA lives in the
uncertified load ring. Defensible for an isolation kernel and the reason no
OS Protection Profile can be claimed — but an evaluator would press on
whether a TOE that cannot record a security-relevant event can claim EAL5.

*Would close its FAU half:* the design in [AUDIT.md](AUDIT.md), reviewed by
this review and written 2026-09-27, not built: the TSF's own decisions
recorded at their choke points in two fixed rings -- one for grants, changes,
ends and system events that refusals cannot evict, one for refusals with
per-job fairness -- read only through a capability pid 1 is given, with the
boot's configuration, `ferrix.checks=skip` included, among the records. Open
until it is built with the checks its §6 names. FIA stays the
personality's.

*Advanced 2026-09-27:* the store and the start-up and configuration records
are built and checked ("Keep an audit record of what the kernel decides:
the store"); the event call sites and the ST claims follow. Not claimed.

### F-35 — the job quotas FRU_RSA.1 claims are not built
*State: closed.*

**Closed 2026-09-26** by work order W-13 ([IMPLEMENTATION.md](IMPLEMENTATION.md)),
with `FRU_RSA.1` refined in the Security Target to what the quotas bound.
What they left out was F-37, closed the same day by charging the kernel heap
a job's programs hold to its memory limit.

*Was:* **Major.** The Security Target claimed `FRU_RSA.1`: the TSF enforces
maximum quotas of physical memory, kernel objects and CPU time that a job can
use simultaneously, for O.QUOTA against T.EXHAUST, and the vulnerability
analysis credited "job quotas" with resisting its first two T.EXHAUST paths.
None of the three existed. Nothing charged a job for frames or heap, cgroupfs
built no controller, `object/job.rs` limited only the job tree's depth and
descendants, nothing limited the processes a job made but the global
`PID_MAX`, and EEVDF shared the processor per task, so a job with *n*
runnable tasks took *n* shares. T.EXHAUST was *not resisted* but for CPU per
task.

*Now:* every job below the tree's root has a quota slot in a table of atomics
(`src/kernel/core/object/quota.rs`), charged hierarchically -- a limit anywhere
above refuses, and a refused charge takes nothing -- and set through a job
handle (`job_set_limit`, `job_get_quota`) or cgroupfs:

* **Tasks** (`pids`): a process and each thread beside its first, charged
  as it is made, moved with a process, uncharged at reap. `fork` answers
  `EAGAIN` at the limit, `process_create` `SHOULD_WAIT`.
* **Memory** (`memory`): every frame of a program's memory -- anonymous and
  file pages, copy-on-write copies, the page cache's fill -- and the page
  tables of its address spaces, charged to the job of the task that caused
  it and uncharged wherever the frame is freed, from a slot index the frame
  record keeps. Refused as running out is refused: `ENOMEM`, the fault's
  signal, `NO_MEMORY`.
* **Kernel objects**: VMOs, channel ends, ports and jobs a program made,
  charged for as long as each exists wherever it went. Refused `NO_MEMORY`.
* **Processor**: a weight per job (`cpu.weight`) applied to each task's
  weight, so a job's share of a contended processor no longer grows with its
  task count. A share, not a cap: `FRU_RSA.1` now says so.

The evidence is the `quota` line of every boot, on all three architectures:
a fork loop refused at exactly its job's 8 tasks, faults refused at exactly
48 pages with a sibling job faulting on, objects at 5, one task alone in its
job keeping 50.0% of a processor against eight spinning in another (11.1%
with the job share taken out, the negative control), and every counter and
slot back at zero after. The `cgroups` line and a `test-vfs` command drive
`pids.max`, `memory.max` and `cpu.weight` as a Linux program does. Four
negative controls fail by the checks' own messages (W-13). Charging costs a
fault 848 ns against 832 on main and a fork 79 µs against 77, under KVM,
within the runs' spread.

### F-37 — the kernel heap a job drives through the Linux personality is not bounded
*State: closed.*

**Closed 2026-09-26** by work order W-15 ([IMPLEMENTATION.md](IMPLEMENTATION.md)),
with `FRU_RSA.1`'s memory refined to count the kernel heap a job's programs
hold beside their frames.

*Was:* **Moderate.** Opened 2026-09-26, as F-35 closed. The quotas F-35
built bound a job's user memory and page tables, its native objects, its
tasks and its share of a processor. What a job held of the kernel heap
*through the Linux personality* was charged to no job: the regions of its
address spaces (a shared mapping of a file makes a region and no VMO), the
files and names it made in a memory filesystem, descriptors in flight in a
Unix socket's queue, and the sockets, pipes and event files a descriptor
holds, which `RLIMIT_NOFILE` and the task limit bounded only as a product.
All of it was bounded by the machine's memory, and running out of it was
reported, not fatal (F-23) -- but not bounded per job, and the load's own
allocations, which share the heap, stop the machine when it is gone (V-05).

*Now:* the job's memory counter is in bytes, and the kernel heap its
programs hold is charged to it beside their frames, against the one limit
-- as cgroup v2 folds `kmem` into `memory.max`. A charge is a token from
`src/lib/kernel/kmem` made where the allocation is, to the job of the task whose call
made it, and kept inside what it pays for, so every path that frees the
object frees the charge. A job at its limit is refused the object with
`ENOMEM` before anything changes. An audit of every allocation in the load
ring and its libraries that a program can make and keep found thirteen
kinds, and each is charged:

* open file descriptions; dentries, including cached misses; the location
  and mount of each pipe, socket or event file; mounts;
* tmpfs inodes, names, symbolic links and instances, and a file's page
  store (its pages are frames, charged to whoever writes them, as before);
* pipes and their buffers as they grow; `AF_UNIX` sockets, their backlogs,
  and each message in a queue -- a message carrying descriptors is its
  sender's, as Linux charges it, and each descriptor stays its opener's
  however long it is in flight;
* epoll sets and registrations; eventfds, timerfds and signalfds;
* descriptor tables as they grow, so `dup2` far up is charged to there;
* regions of an address space, to the job that made the space, and each
  name a space gives an object -- what bounds a shared mapping of a file;
* record locks, any number of which one description could set;
* System V semaphore sets, to the job that made them until `IPC_RMID`
  (they outlive their maker, as Linux's charge to the maker's memory
  cgroup does), each process's `SEM_UNDO` records to its job, and each
  blocked `semop`'s record to its caller's job, given back on every way the
  wait ends (added 2026-09-28, the fourteenth kind; `syscall/sem.rs`). The
  set ids are the system's, so a job may also hold at most 32,000 sets
  (Linux's `SEMMNI`, per job) in an id space of 2^24, and a job at that
  bound leaves its siblings free to make theirs;
* System V shared memory segments, each segment's record to the job that
  made it and its memory object to that job's object count, until it is
  taken out -- by `IPC_RMID` with nothing attached, or at its last detach
  after one -- so it outlives its maker as on Linux (added 2026-10-02, the
  fifteenth kind; `syscall/shm.rs`). Its pages are frames, charged to
  whoever touches them. The ids are the namespace's, so a job may hold at
  most 4,096 segments (Linux's `SHMMNI`, per job) in an id space of 2^24;
  and since a segment reserves pages that no limit sees until they are
  touched, a job may reserve at most 4 GiB of them together, a quarter of
  the namespace's 16 GiB `SHMALL`, so a job at either bound leaves its
  siblings free to make theirs (both shown by the boot's `shm` line);
* `/proc`, sysfs and cgroupfs snapshots, rendered at open;
* internet sockets, a TCP connection's queues and reassembly (to the job
  that made it, or its listener's), and datagram, packet and netlink
  queues. What arrives for a job at its limit is dropped, as at a full
  queue.

Five things the audit found were not missing charges but leaks or missing
checks, and were fixed: a closed TCP listener leaked the connections it had
not accepted; a process's task list was never pruned; netlink changed
routes and addresses without privilege; an empty datagram counted nothing
against its socket's capacity; and a btrfs root held changed tree nodes
uncounted until the commit interval.

*Argued rather than charged,* each with what bounds it: one per task and so
bounded by the task limit -- a kernel stack (a futex waiter was argued here
until K5, 2026-10-21, charged to its job since; MEMORY-AND-TIMING.md §2.2ad),
signal state, a
process's recorded program and arguments (at most 256 KiB); fixed by the
machine and shared by every job -- 256 pseudoterminal pairs, the neighbour
and IP reassembly caches, the routing tables (now root's alone), a btrfs
transaction's changed nodes (at most the commit threshold); a few dozen
bytes of bookkeeping per charged 4 KiB frame; and one whole-file lock holder
per charged open description. The dentry cache keeps up to 4,096 dentries
nobody holds, charged to whoever looked them up, and since 2026-10-18 (F-90)
besides them the dentries of files that still hold cached pages, until
reclaim has taken the pages and a lookup's clock passes them; a job whose
limit they take is refused where Linux would reclaim them, which is M1's
rest (`docs/CGROUPS.md`).

*Evidence:* every boot's `kmem` line fills a job at a 32 KiB limit with each
kind in turn until it is refused, sees a sibling at the same limit make one,
and requires every byte back: *"at a 32 KiB memory limit a job made 34
files, 14 pipes, 5 socket pairs, 70 descriptors in flight, 128 epoll
registrations, 31 eventfds, 255 regions of one mapping and 454 record locks,
and was refused one more of each -- ENOMEM, ENOLCK for a lock -- while a
sibling made one; every byte of heap charged came back"* (x86-64,
2026-09-26); FX-0906 otherwise. `test-vfs` command 21 fills `/tmp` from a
shell whose `memory.max` leaves it 256 KiB and reads `memory.current`,
`memory.stat` and `memory.events` as a program would. The libraries' host
tests require the same of each kind against a recording account. Four
negative controls, scratch, each stop the boot by its own message (W-15).
Cost under KVM: an open and close 60 ns (1.5%) dearer in the root job and
136 ns (3.4%) in a limited one; a 64-byte pipe write and read unchanged; a
tmpfs create, 4 KiB write and unlink 4.0% and 4.8% dearer.

### F-38 — a device can write a dead driver's frames after the kernel gave them back
*State: closed.*

**Found and closed 2026-09-26** (found by the audio work, ferrix-90).

*Was:* **Moderate.** `object/pin.rs` gives a pinned buffer's frames back the moment the pin closes.
The order it closes in is right for the hardware the claim names: the domain's
unpin takes the translation out and waits for the unit's invalidation to
*complete* -- VT-d's invalidation-wait descriptor, the SMMUv3's `TLBI` and
`CMD_SYNC` -- before the frames go back, so a device can no longer reach them.
QEMU's device models do not all go through that translation on every access:
virtio-snd takes a host mapping of a buffer when it pops it from the queue and
writes a returned buffer's status through that mapping for up to about 160 ms
after the kernel has unpinned it, and its reset does not stop its streams. So
under the reference machine a sound driver that dies mid-stream has its
device write into frames the allocator has already handed on: the x86-64 TCG
gate's DMA-fault check caught the writes, and a restarted driver on AArch64
died of `SIGILL` in the frames it was given. On ARMv7-A, whose domains are not
translated, pinned frames are kept and the hazard does not arise. This bears
on T.DMA ([VULNERABILITY-ANALYSIS.md](VULNERABILITY-ANALYSIS.md)): the
objective holds on hardware whose devices honour the invalidation and is not
met for this device model under the emulator the reference configuration
names.

*Now:* a pin closed because the process that made it died is not given back:
it stays mapped in its device's domain, its frames held, one reference each,
and moved off the dead job's memory charge to nobody's (`mm::disown_frame`), so
that job's counters come back to zero. What the device writes late lands in the
dead driver's own pages, still mapped, and neither faults nor reaches a frame
anything else holds. The quarantine is released on an event, not a timer: the
device's core accepting the next driver's `HELLO` (`object::pin::
quarantine_release`, called by the audio and display cores), which that driver
sends only after resetting the device and, for virtio-snd, releasing every
stream with no transmit queue enabled. The release unpins as any pin is, the
invalidation completed first, and only then gives the frames to the allocator.
The record a quarantine needs is allocated with the pin, so a close allocates
nothing (F-23). A device no driver takes up again keeps its quarantine, as an
untranslated domain keeps its pins. The kernel bounds the quarantine itself
rather than rely on devmgr to stop restarting: a domain whose quarantine holds
`QUARANTINE_CAP_PAGES` (two drivers' worst case, the display card's 65536
pages and 1024 more, each) refuses the next pin for its device with
`QUARANTINE_FULL` until a release. A frame whose reference cannot be taken is
kept for good, never given back. A pin closed by a live driver is given back
as before. Address translation services are never enabled, and enumeration
switches off any firmware left on (SAFETY-MANUAL AoU-12). With the quarantine
in, devmgr starts a sound driver again as it does a display driver.

*Checked by the build:* a stage 10 boot check drives a translated domain's
quarantine to a cap of one page, requires a dead process's pin to be
quarantined, the next pin to be refused, one to be taken again after the
release, and a live process's pin to be given back at once. `cargo xtask
test-audio`'s restart boot, on all three architectures: `snd` killed twice under a running stream, the card back each
time, and a second played whole on the third driver's card. On x86-64 and
AArch64 it requires each death's pins to be quarantined and released, and the
device to have written at least one quarantined page after its driver died,
which the release counts by the pages' contents: the writes that before
landed in frames handed on. The x86-64 run's DMA-fault check is clean. With the
quarantine switched off the AArch64 restart died of `SIGILL`; the fault check
alone is not a reliable negative control, since QEMU's late status writes go
through the mapping it took at pop and do not fault.

### F-39 — a native process made by any user ran as root
*State: closed.*

**Found and closed 2026-09-26** (f84a8d3c, found by the init work, ferrix-15).

*Was:* **Major.** `process_create` loaded its child through `Process::new`,
which gives a process root's credentials, and nothing replaced them. It asks
for `MANAGE` on the job the child goes into, and `job_for_cgroup` grants
`MANAGE` on a cgroup's job to whoever may write that cgroup's `cgroup.procs` --
which a delegated cgroup's owner may, by design. So a uid-1000 service with
`Delegate=yes` could make a VMO, create a process in its own cgroup's job and
have it run as root: a program gaining authority its creator never held, which
T.FORGE's paths had not considered.

*Now:* the native loader takes the creator, and the child gets a copy of its
credentials, as a fork child does, set before the process is registered, so
nothing ever sees it as root. Only devmgr, which the kernel makes for itself,
has no creator and is root's; a creator of another personality's is refused
rather than given root.

*Checked by the build:* stage 13's cgroup check (FX-1301,
`fs/cgroupfs/creator_check.rs`) delegates a cgroup to uid 1000, has a uid-1000
process take `MANAGE` through `job_for_cgroup` and create a process there, and
requires the child's ids to equal its creator's and the child, run, to answer
`getuid` with 1000. Both negative controls -- the old root credentials, and
the ids comparison skipped to show the `getuid` half alone -- stop the boot,
and are quoted in the commit.

### F-40 — a delegated job can lift its own limits
*State: closed.*

**Found and closed 2026-09-26.** Found by the init work (ferrix-15) while
checking this review's condition on delegation, read from the code, and
closed there with the fix this review designed with it.

*Was:* **Moderate.** The native `job_set_limit` asks only for `MANAGE` on the job
(`syscall/native.rs`). A delegated cgroup's owner gets `MANAGE` on that
cgroup's own job through `job_for_cgroup`, as F-39 describes, so a
`Delegate=yes` unit running as uid 1000 under `MemoryMax=16M` can set its own
job's memory limit to unlimited, and its task limit likewise -- around the
root-owned `memory.max` and `pids.max` files that are how Linux keeps a
delegatee from raising its own limits. Every ancestor's limit still binds,
since a charge walks every ancestor (F-35), so the machine stays bounded by
whatever the delegating job was given; what fails is `FRU_RSA.1` for the
delegated job itself, the bound its unit file asked for.

*Now:* a job right of its own, `SET_LIMIT` (`1 << 7` in
`src/lib/proto/native-abi`), which `job_set_limit` requires instead of `MANAGE`
(`syscall/native.rs`). `Rights::JOB` carries it, so a job `job_create` makes
and the handles root and init hold have it. `job_for_cgroup` grants it only
with `MANAGE`, and only when the caller may also write the cgroup's
`memory.max`, `pids.max` and `cpu.weight` (`fs/cgroupfs.rs`,
`limit_metadata`), which a delegation by `chown` leaves root's. Like every
right it is dropped by duplication or transfer and never regained. A child's
limit may be set above its parent's as a number and binds nothing beyond it,
the charge walking every ancestor (F-35); `docs/CGROUPS.md` §5 says so.

*Checked by the build:* stage 13's `limits` check (`fs/cgroupfs/limits_check.rs`)
delegates `/check-l` to uid 1000 under a 16 MiB `memory.max` and has the
delegatee refused nine ways: `job_for_cgroup` asked for `SET_LIMIT`,
`job_set_limit` on its own job for memory, tasks and processor weight, a
duplicate asked for `SET_LIMIT` and `job_set_limit` through a plain
duplicate, each `ACCESS_DENIED`; and opening its own `memory.max`,
`pids.max` and `cpu.weight` for writing, each `EACCES`. `memory.max` still
reads 16 MiB, and a limit on a job the delegatee made itself is accepted.
Two negative controls (scratch, x86-64): `job_set_limit` on `MANAGE` again
stops the boot at *"a delegatee raised its own cgroup's memory limit with
job_set_limit"*, and `job_for_cgroup` granting `SET_LIMIT` to any writer of
`cgroup.procs` at *"job_for_cgroup gave SET_LIMIT to a delegatee that may not
write the limit files"*.


### F-41 — a page mprotect made writable after a fork wrote into the other process's copy
*State: closed.*

**Found and closed 2026-09-27** (c9661d5c, with its boot check 469bf17c; found
by the Pixel 7 work, ferrix-d4, as a Chromium zygote's "stack smashing
detected").

*Was:* **Major.** A private file mapping's page is copied into an anonymous
frame of its own on its first write (the shadow page), and `fork` leaves that
frame shared by parent and child, read only, to be copied on the next write.
The copy-on-write mark was set only for pages writable at the fork. A page
written before the fork and then made read only -- `ld.so`'s RELRO after
relocation is exactly that -- was shared unmarked, so when one process made it
writable again with `mprotect` its write went into the frame the other still
mapped. One process changed another's memory, a T.MEMORY path the analysis had
not considered: here, the child corrupting the parent's
`__stack_chk_guard`. The file's own page-cache page was never reached: a
private file mapping maps the file's frame read only and copies on the first
write, and the file still read its original bytes when traced.

*Now:* `mprotect` making a private region writable marks it copy-on-write
(`src/lib/kernel/vma`'s `protect`), merging and splitting regions keep the mark,
and the next write gives the writer a copy of its own.

*Checked by the build:* stage 6 (`user/check.rs`) writes a private page, makes
it read only, forks, and has the child make it writable and write through its
own translation: the child must get a copy, the parent's frame must keep its
value, and no frame may leak. With `protect` not marking the region
(scratch, AArch64) the boot stops at *"a write to a page a fork left read-only
and mprotect made writable reached the other process's page"*. A host test in
`src/lib/kernel/vma` holds the mark itself.
### F-42 — a write refused for memory closed the handles it carried
*State: closed.*

**Found and closed 2026-09-27** (found by the F-10 coverage work on
`object/channel.rs`, ferrix-90: the arm `Endpoint::write` called
unreachable was reached).

*Was:* **Minor.** `channel_write` promises that the handles a message
carries leave the process only if the write succeeds. `Endpoint::write`
checked the peer's queue for size and room, took the handles out of the
sender's table, and then pushed the message, and the push grows the queue
fallibly. A queue that had never held a message had no room, so a write into
it with no memory for that growth was refused with `NO_MEMORY` after the
handles had left the sender: the arm said to be unreachable closed them. A
program under memory exhaustion lost the capabilities it had tried to send,
with no way to know, and its handle numbers named nothing afterwards.

*Now:* the queue's room is made (`MessageQueue::reserve`) under the same lock
before the handles are taken, so a write refused for memory has taken
nothing, and the push after it cannot be refused for memory.

*Checked by the build:* the native refusal check (`syscall/native_check.rs`,
`a_write_without_memory_keeps_its_handles`) writes a message carrying a
handle into a fresh channel with each of the write's first allocations
failed in turn, and requires every `NO_MEMORY` to leave the handle in the
sender's table and nothing queued. A host test in `src/lib/kernel/objects`
holds `reserve` itself.


### F-43 — O.WXN and ASR-2 claim every mapping is W^X; a program's own need not be
*State: open, Moderate.*

**Moderate.** Open. Found 2026-09-27 by the W-8 memory slice, writing the
low-level requirements for `user/space.rs`.

O.WXN says *"Ensure no mapping is both writable and executable"*, ASR-2 *"No
mapping shall be simultaneously writable and executable"*, and FM-2's detection
says every boot sweeps all mappings. The kernel keeps that for its own
mappings: every kernel mapping is W^X at map time, the stage 2 sweep walks the
kernel's root and the identity root, and the sealed sweep holds the image's
text read only through every alias (F-34). A program's mappings are another
matter: `mmap` and `mprotect` pass `PROT_WRITE|PROT_EXEC` through
(`syscall/memory.rs::protection`, `user/space.rs::user_page`), as Linux does,
so a program may map a page it can both write and run -- what a JIT that does
not flip permissions relies on. The sweep never walks a user root, so nothing
checks this either way. What the kernel does refuse a program -- an executable
device window, an executable native `vmo_map`, a writable vDSO data page -- is
H.MEM.18, not yet verified by one check.

So the claim is broader than the enforcement. It is not an escalation
(T.ESCALATE is about ring 0 running attacker-chosen code, and a user RWX page
runs at user privilege), but an assessor reading "no mapping" finds the
counter-example in one `mmap` call.

*Would close it* -- the customer's decision, one of:
1. **Enforce W^X for programs too**: refuse `PROT_WRITE|PROT_EXEC` together
   (EACCES, as SELinux's `execmem` denial does), extend the sweep to user
   roots, and accept that a JIT which needs RWX pages must flip permissions.
   Chrome's V8 and most modern JITs already do; some do not.
2. **Narrow the claim**: O.WXN and ASR-2 say "no kernel mapping", FM-2's
   detection says what the sweep walks, and an assumption of use tells the
   integrator that programs may map RWX memory unless a policy forbids it.
3. **Both, switchable**: a build or boot option, with the reference
   configuration naming which one is certified.

A second way a program gets such a mapping, since 2026-10-02: `shmat` with
`SHM_EXEC` and without `SHM_RDONLY` maps a System V segment shared,
writable and executable, as Linux does (`syscall/shm.rs::shmat`); option 1
would refuse that combination too.

*Note, 2026-10-21 (K2, ledger 2845 (5)).* Every mapping made by handle
refuses writable and executable together (`docs/microkernel/K2.md` §2.4), by
the PO's rule of 2026-09-13 that ASR-2 holds on every space mapped by
handle. Once `linuxd` maps a Linux program's memory by handle (MICROKERNEL.md
M5), an RWX JIT mapping is refused there, which is option 1 for Linux
programs, unless the customer decides otherwise before M5. The product owner
puts that on the customer's list.

### F-47 — the Security Target had no SFR dependency rationale
*State: closed.*

**Found and closed 2026-09-27** (found by the certification review of the
audit slice 3b, which claimed FAU_GEN.2 and so FIA_UID.1's absence).

*Was:* **Moderate.** ASE_REQ asks that every dependency of every SFR be met
or its absence justified. The ST claimed seventeen SFRs and said nothing
about their dependencies. Three were unmet and unjustified: FAU_GEN.2's
FIA_UID.1, and FMT_SMR.1 and FMT_SMF.1, which FMT_MSA.1 and FMT_MSA.3 depend
on. An evaluator stops at the first.

*Now:* SECURITY-TARGET.md §8.4 tabulates each SFR's dependencies from CC
Part 2 and marks each met or not. The three unmet ones are justified: people
are identified in the environment (OE.AUTH) and FAU_GEN.2 names the TSF's own
subjects; the TOE has no roles, because authority is a handle's rights. The
management functions FMT_SMF.1 would list are named, and claiming them (and
FMT_MTD.1 for job limits) is left to the ST owner as a backlog row.

*Checked by:* the table, read against CC Part 2's dependency lists; this is a
document finding, and the document is what changed.

*Left open, as F-52:* the conformance claim names no CC version.

### F-52 — the conformance claim names no CC version
*State: open, Moderate.*

**Moderate.** Open. Found 2026-09-27 by the certification review, writing
F-47's dependency table.

SECURITY-TARGET.md §2.1 says *"CC Part 2 conformant, CC Part 3 conformant,
EAL5 augmented with ALC_FLR.2"* and names no version of the Common
Criteria. ASE_CCL asks for one. The SFRs' names, their operations and
§8.4's dependencies are written from CC 3.1 revision 5's Part 2. Under the
CCRA's transition policy for CC:2022, a new evaluation may no longer start
against CC 3.1 R5, and CC:2022 restructured several families this ST uses,
FAU_STG among them.

*Would close it:* §2.1 names the version the evaluation will use (CC:2022
revision 1, unless the scheme says otherwise), and every SFR in §5 and every
row of §8.4 is re-read against that version's Part 2, renamed where it
renumbered a component. This is the ST owner's call; the review can do the
re-reading once the version is chosen.
### F-22 — no safety case
*State: closed.*

**Closed at the element level 2026-09-25** by
[SAFETY-MANUAL.md](SAFETY-MANUAL.md): the argument is §2 (assumed safety
requirements, with the evidence for each), §3 (the safe state, and the
obligation it creates), §4 (eleven assumptions of use) and §5 (the failure
analysis).

The generic application conditions EN 50716 asks for are AoU-1 to AoU-11, and
several of them exist *because* a finding is open — no WCET (F-24), no bound
on memory and a load whose allocation failure is fatal (AoU-5, F-23 closed for
the item itself), reduced claims on ARMv7-A (F-32, V-03), processors the side-channel defences do not cover (F-31). Those stop being embarrassments and become stated conditions the
integrator designs around, which is what an application condition is for.

What remains is assessment by somebody independent, which is F-27 and not
this.

### F-23 — dynamic memory allocation throughout, with no bounded-allocation argument
*State: closed.*

**Closed 2026-09-26** for what it measured: allocation failure in the item is
reported, not fatal. The bound it also names is not claimed, and is exported
as AoU-5. [MEMORY-AND-TIMING.md](MEMORY-AND-TIMING.md) §1 has the design.

*Was:* **Major.** 225 allocation sites across 40 files in the item's product
code, and every one fatal. `KernelAllocator::alloc` returns null on failure,
and there is no `#[alloc_error_handler]` in the tree, so a `Box::new`, `Arc::new`,
`Vec::push` or map insert that met an empty heap reached Rust's default
handler and aborted. `src/lib/kernel/heap` reported `OutOfMemory` properly, and the
`GlobalAlloc` adapter above it threw the distinction away. The obvious fix is
unavailable: `#[alloc_error_handler]`, `Box::try_new`, `Arc::try_new` and
`BTreeMap::try_insert` are unstable, verified against the pinned 1.97.1 and
again against 1.99.1 (2026-11-06), and
`src/kernel/` uses no unstable features. Only `Vec::try_reserve` is stable.

The count also missed the worst of it. The scheduler allocated a tree node on
every enqueue, and so allocated from interrupt context and with the run queue
locked: a wake-up from an interrupt handler could stop the machine.

*Now:* fallible construction built from stable parts, used at every site.

* `src/lib/kernel/fallible` makes `Box`, `Vec`, `VecDeque` and `String` fallible:
  `try_box` allocates through the global allocator and builds the box with
  `Box::from_raw`, which `Box`'s documentation makes part of its contract,
  and the rest reserve with `try_reserve` before they grow. Host-tested
  against a recording allocator, and run under Miri in CI.
* `Arc` and the ordered maps allocate inside `alloc` with layouts it does not
  publish, and cannot be made fallible. They run in a *reserved section*
  (`src/kernel/core/mm/reserve.rs`), which first fills this processor's reserve to
  16 objects of every size class and fails there, before anything starts. A
  heap refusal inside the section is then served from the reserve. The depth
  argument is in the module: one `Arc` is one allocation of a layout
  `ferrix_fallible` computes and tests, and a map insert is at most height + 2
  nodes, which the host tests measure against the pinned standard library.
* Every site in the item uses one or the other, and returns `NO_MEMORY` from a
  native call, `ENOMEM` from a Linux one, `EAGAIN` from `madvise`, or a
  refused step at bring-up. Each task lends the scheduler its own queue nodes,
  so queueing, picking and waking allocate nothing
  (`src/lib/kernel/sched/tests/no_allocation.rs`).
  Taking pages out of an object needs no memory once its list has room. A
  decommit that cannot be refused falls back to 32 pages at a time from the
  stack, and asks the spaces that map the object one at a time when there is
  no memory to list them.
* Bring-up's allocations are fatal by design. 73 sites, all before the first
  program runs or when a processor comes up, are marked `FATAL-ALLOC:`, and
  an allocation failure before the boot completes names itself: FX-0007. One
  after it can only be the load's, whose allocations stay infallible, and it
  is FX-0008.

*Checked by the build:* `tools/common/check/check-fallible-alloc.py`, the "fallible
allocation" step of `cargo xtask check`, finds every call to an allocating
standard-library API in the item's product code and fails on one that is not
argued. `NOALLOC:` says the call cannot allocate: room was reserved, or the
type only looks like a collection. `FALLIBLE:` names a fallible call the
pattern cannot tell apart, and `FATAL-ALLOC:` marks a bring-up site. It
read 0 unmarked, 31 `NOALLOC`, 13 `FALLIBLE` and 73 `FATAL-ALLOC` in the item,
with an empty ratchet baseline, `tools/common/data/fallible-alloc-baseline.json`.

**The hole, found the same day.** `syscall::signal::Signals::default` built
its tables with `vec![..; NSIG]`, and so did the `Queue` under every thread.
A refused frame there stopped the kernel on any `fork` or `clone` -- and on
`process_create` and `process_start`, item calls that make a POSIX process
and its first thread through the load. The gate never saw it: `signal.rs` is
a load file, and the item never names `Signals`; it calls a load hook that
does. Nor could the negative control, whose injection fails only the fallible
calls. The tables are now made by constructors that answer `AllocError`, with
no `Default` or `Clone` that allocates, and stage 7 makes each with every
allocation failing and requires the error (negative control: the old `vec!`
put back stops the boot there). The gate now also reads the load files those
two calls run to make a process and a thread -- `signal.rs`, `thread.rs` and
`process.rs` -- finds a `Default` that allocates in any kernel file and flags
a call of it, flags a derived `Clone` over an owned heap field, and knows the
turbofish and `default`/`make_mut` forms; each in its self-test, and together
they flag the old `signal.rs` at nine sites. It read 14 unmarked, all in
`process.rs` and recorded in the baseline as debt that may only fall: fork's
copies, the task and thread lists, the program name. It reads 13 since
F-37's audit put the task list's two pushes behind one that prunes it. What else those calls
reach in the load, and what still stops the kernel there, is listed in
[MEMORY-AND-TIMING.md](MEMORY-AND-TIMING.md) §1.3. F-23 stays closed for what
it measured, the item's own source; the claim that no allocation a program
can reach stops the machine was wrong by these, and is narrowed. Every boot
runs the negative control (`object/alloc_check.rs`, stage 9, FX-0902), which
fails every *n*th allocation of one process, for six periods, while it drives
the native ABI. Every call must succeed or answer `NO_MEMORY`, and nothing may
leak. A section must complete on the reserve alone with the heap refusing. A
decommit of a mapped object must give back every page with every allocation
failing. It reads *"486 native calls with 162 allocations failed under them:
150 answered NO_MEMORY, the rest succeeded, nothing leaked; 35 allocations
served from a reserve; 80 pages decommitted with none"*, the same on all three
architectures.

*What it does not claim.* No bound on what the item allocates: a program
still drives the kernel heap, and V-05 stood for the paths with no quota,
until F-37 charged them to the job. No
recovery for the load: its allocations still stop the machine (AoU-5).

The gate's docstring lists what it cannot see, and each was checked by other
means:

* **Allocation inside a library the item calls.** `src/lib/kernel/vma`, `src/lib/kernel/objects`,
  `src/lib/kernel/sched` and `src/lib/kernel/sync` were converted with the item. The other
  libraries allocate nothing on the item's paths, except behind the load's
  interfaces, where the allocation is the load's.
* **`.clone()` of a collection.** The item's 18 clones were audited by hand,
  and none allocates.
* **Conversions that allocate.**

Where memory ran out on a path that cannot report it, the item keeps what it
held rather than allocate. Each such path is counted: `RANGES_KEPT`,
`SPANS_KEPT`, `LOST_TO_UNMAPS`, `ZOMBIES_LOST`, `MISSING_SLOTS`, `ABANDONED`,
`UNRECORDED`.

*Cost.* The system call path is unchanged within the host's noise. Under KVM,
busybox `dd` copies a million bytes one at a time, nine times a boot, with
boots alternating between the base and the branch, 54 runs each. The base
took 1.675 s at minimum and 1.723 s at the median; the branch took 1.684 s
and 1.716 s. The item grew by 2,711 lines of product code.

### F-24 — no worst-case execution time analysis
*State: open, Moderate.*

**Moderate, scoped 2026-09-25** in
[MEMORY-AND-TIMING.md](MEMORY-AND-TIMING.md) §2. Not closed, and will not be:
no WCET is claimed.

What the analysis adds is consequences. It lists what the item *does* promise
instead — EDF admission control, partitioned scheduling, bounded RT critical
sections, a preemptible kernel, interrupts that cannot steal unaccounted time —
and what each standard therefore does and does not get. It also notes that DAL
C does not require WCET as such, so this is not what blocks that rating; the
absence of any stated timing requirement to verify is, and that is F-15.

The boundary helps here more than anywhere: a WCET argument over 93,646 lines
including btrfs and a TCP stack is not a project; over the 38,989-line `core`
ring, with no recursion anywhere, it is at least conceivable.

### F-25 — no complexity, unit-size or recursion limits
*State: closed.*

**Closed 2026-09-25** by `tools/common/check/check-complexity.py`, a ratchet over
`tools/common/data/complexity-baseline.json` in the shape the item-boundary gate uses:
47 of the item's 1,887 functions sit above a floor, and the gate fails when one
gets worse, when a new one appears, or when a stale entry is left behind.

The measurement that matters: **no function in the certified item is directly
recursive.** For a kernel with no guard page under its stack that is worth
having as an enforced property rather than a belief.

Getting there needed three corrections, each a real defect in the measurement
rather than in the tree. Matching a bare name called 124 architecture-facade
shims recursive, because `fn flush_tlb` forwarding to `aarch64::flush_tlb`
names itself. `drop(x)` inside a `Drop::drop` body is `core::mem::drop`. And
taking the next `{` after a signature gave every `extern "C"` declaration the
*following* item's body, which is how the assembly symbol `ferrix_switch` came
out recursive with borrowed complexity and length scores.

A fourth was found on 2026-09-26, and it was the largest. The pattern that
stripped string literals could not cross a `\`-newline continuation, so after
the first one in a file it paired every quote with the wrong partner and read
code as string from there on. **It measured 1,559 functions of 1,887: 328
of the item's functions, 17%, were not measured at all** -- 73 of `sched/mod.rs`'s 89
functions and 71 of `main.rs`'s 76 among them. `main.rs::say_booted` scored
102 lines because it had swallowed everything up to the next string that
happened to pair; it has seven. The gate now reads source through
`tools/common/check/rustlex.py`, a lexer shared with the item-boundary gate that knows
nested comments, raw, byte and C strings, continuations, and a char literal
from a lifetime, and every run starts with its self-test. Re-measured, the
baseline went from 34 entries to 47: twelve functions that were always over a
floor and were never seen, two that were scored just under one, three whose
scores were understated (`devmgr.rs::start` by six lines), and `say_booted`
gone. No function in the item became more complex; the
measurement became less wrong, which is the one reason the baseline may rise.
The no-recursion result holds over all 1,887.

Complexity is an approximation — branch tokens, not a control-flow graph — and
the script's docstring says so, along with the two kinds of recursion it cannot
see: mutual, and through a function pointer or trait object.

Since 2026-11-12 `check-stack-depth`'s recursion row lists what this one cannot see on the paths it judges: every strongly connected part with a cycle, mutual ones and a library's (`ferrix_sched`'s tree; `core`'s sorts until F-112's fix took them off the unmap path) among them, each with an argued bound or none (SAFETY-MANUAL.md FM-9; F-112; consultant ledger 9275).

### F-26 — `unsafe` is documented but not traced
*State: closed.*

**Closed 2026-09-27** by W-16.

*Was:* **Moderate.** 662 blocks, every one with a `SAFETY:` comment, one
operation each, counted per crate by `check-unsafe-audit.py`. Best-in-class as
hygiene. For an assurance argument each block in the item also needs to trace
to the requirement or hazard that justifies it.

*Now:* each of the item's 663 unsafe sites -- 523 blocks, 20 `unsafe impl`s
and 120 `unsafe fn`s, in the `core` and `item` rings, self-tests included --
opens its `SAFETY:` comment or its `# Safety` section with an obligation id,
`// SAFETY: (TRANSLATE) ...`. The ids are a closed set of fourteen, derived by
sorting what the sites do, registered in `tools/common/data/safety-requirements.json`
with the ASR, FM or AoU each serves and the code that argues it, and tabled in
[SAFETY-MANUAL.md](SAFETY-MANUAL.md) §2. Measured on the closing tree: 123
`CONTEXT`, 118 `SYSREG`, 87 `SHARED`, 66 `ENTRY`, 60 `TRANSLATE`, 55
`DEVICE`, 29 `FIRMWARE`, 29 `PROTECT`, 28 `KMEM`, 24 `FRAME`, 22 `PROBE`, 11
`DMA`, 7 `BOOT-DATA`, 4 `USER-COPY`.

*What says so in the build:* `check-unsafe-audit.py` refuses an id the register
does not define anywhere in the tree, and holds the item's untagged sites to
`tools/common/data/unsafe-trace-baseline.json`, which is empty -- so a new unsafe
site in the item without an id fails `cargo xtask check`.
`check-safety-requirements.py` holds the manual's table and the register to
each other and resolves every obligation's evidence.

*What it does not do:* an id says which requirement a site's soundness serves,
not that the site is sound; the prose after it is still the argument and still
read by a person. And the classification is itself a judgement a reviewer can
disagree with -- the rule it follows (a call is filed under what *it* does, not
under the primitive it calls) is IMPLEMENTATION.md W-16's.

---

### F-44 — the item's virtqueue barrier was empty
*State: closed.*

**Found and closed 2026-09-27** (found by ferrix-55b while fixing F-45, and
raised by the certification review).

*Was:* **Minor.** `QueueMemory::barrier` must order every access before it
against every one after it as the device sees them, and says an empty one
leaves the ring subtly wrong. The item's own, `Rings` in `pci/virtio.rs`
(the rings of stage 10's translated-domain check), was empty, on the
argument that each access is volatile. That stops the compiler; an Arm core
still reorders, so a device could read `avail.idx` before the descriptor it
published, or the queue read a used entry before the index that counts it.
The doorbell after a publish had the same gap: the index is a store to
memory and the doorbell a store to a register, which Arm does not keep in
order without a barrier either.

*Now:* `arch::dma_barrier` is `dmb osh` on AArch64 and ARMv7-A -- the
outer-shareable domain, where a DMA master sits, both directions, Linux's
`dma_wmb` and `dma_rmb` together -- and a compiler fence on x86-64, whose
stores stay in order with stores and loads with loads and whose DMA snoops
the caches, as Linux's `dma_wmb` and `dma_rmb` are there. That fence does
not order an earlier store before a later load, which TSO lets pass, so on
x86-64 the trait's "every access before it against every one after it" is
met only for what the item's queue does: it rings the doorbell after every
publish and never reads `used.flags` or `avail_event` after one.
Notification suppression or `VIRTIO_F_EVENT_IDX` in the item would need a
full fence there, as Linux's `virtio_mb` is. `Rings::barrier`
is that, and the check rings every doorbell through `ring_doorbell`, which
puts one before the register write.

*The ring-3 drivers' barrier,* `fence(SeqCst)`, is `dmb ish` on Arm. That
is enough toward a virtio device a hypervisor emulates, which is another
processor's thread in the inner-shareable domain -- Linux's virtio uses the
same "weak barriers" unless a device offers `VIRTIO_F_ORDER_PLATFORM` --
and every device those drivers serve today is one. A virtio device in
hardware, or one offering that feature, would need `dmb osh` through the
native runtime; `docs/BACKLOG.md` keeps the row.

*Checked by the build, as far as a build can:* no emulator reorders the way
an Arm core does, so no boot gate can fail without the barrier, and this
closes on the argument. What the build holds: `Rings::barrier` calls
`arch::dma_barrier`; `the_driver_publishes_descriptors_before_the_available_index`
in `src/lib/drivers/virtio` holds that the queue calls its barrier between the
descriptors and the index; and the release kernels put a `dmb osh` there
(the commit that closed it shows where). A run on real Arm is left for when
the hardware may be used, and only the Pixel 7's crosvm can give it: the DK1
has no PCI and no virtio device, so the stage 10 check cannot run there.
That run shows AArch64 only; ARMv7-A's `dmb osh` stays on the argument and
the disassembly.

### F-50 — two cores changing neighbouring GICv2 lines could lose one's setting
*State: closed.*

**Found and closed 2026-09-27** (found by ferrix-b5 reading arch/arm_common
for W-8's ARMv7-A slice).

*Was:* **Major.** A GICv2 distributor keeps four lines' priorities, or four
lines' targets, in one register, and sixteen lines' trigger configuration in
another. `gicv2::enable` changed a line's priority and, for a shared line
with none, its target by reading the word, changing its own byte and writing
the word back, and `set_edge_triggered` did the same with its configuration
bit, with nothing held. `enable` is reached from a system call on any core
(a driver unmasking its `Interrupt`) and `msi_allocate` from any core, so two
cores changing neighbouring lines at once could each write back what the
other had just changed. A lost target byte leaves a shared interrupt
delivered to no core, silently; a lost edge bit leaves an MSI on a
level-sensitive line, where the frame's pulse is never latched and the
interrupt never arrives. That is a driver's device going quiet for good, an
availability failure under O.FAILSAFE. Linux holds `gic_lock` across the
same three changes. AArch64 on a GICv2, QEMU's default `virt`, shares the
driver and had the same defect.

*Now:* every change to part of a distributor word goes through
`gicv2::rmw`, which holds `DISTRIBUTOR_RMW` (interrupt-masking, a leaf)
across its read and its write. Its lock order is written where it is
taken: a device's `minted` lock, then this one. `disable` is a
clear-enable store and takes nothing, so masking from interrupt context
under `irq`'s `BOUND` is unchanged.

*Checked by the build:* `arm_common::gicv2::check::concurrent_enables`, at
stage 10 after the device nodes are published (the `gic` line), picks the
highest sixteen SPIs no device node names, no handler is registered on, the
`GICv2m` frame does not hand out and nothing has enabled. Two tasks pinned to
cores 0 and 1 then make neighbouring lines edge-triggered and enable them at
the same moment, 64 times, held between each read and write by a widening
hook (`WIDEN_SPINS`, zero outside the check) so that the race happens every
round. Both lines must end with the default priority, a target and the edge
bit, and every round is put back as it was and read back. With the lock
removed it fails 64 rounds of 64 on ARMv7-A at `--smp 2` and `--smp 4` and on
AArch64; with it, 0 of 64 on all three. A GICv3 boot, whose distributor is
another driver's, and x86-64 say the check did not run. A confirmation on
the DK1, a two-core GICv2, is a daytime row in `docs/BACKLOG.md`.

### F-48 — an ARMv7-A handler without SA_RESTORER could not return
*State: closed.*

**Found and closed 2026-09-27** (found by ferrix-b5 reading arch/armv7a for
W-8's ARMv7-A slice).

*Was:* **Minor.** A signal handler installed without `SA_RESTORER` returns
wherever the kernel left its link register. Linux's ARM kernel points it at
its `sigpage`, a page of return sequences mapped into every process.
Ferrix's ARMv7-A had no such page and pointed it at the frame's own copy of
the sequence, on the user stack. The stack is mapped read-write and never
executable (every user page not asked to run gets `XN`), so a handler that
returned took a permission fault on its first instruction back and the
program was killed with `SIGSEGV`. musl and glibc install every handler with
a restorer, which is why no program the images carry met it; a program that
calls `rt_sigaction` itself, as Linux's ABI allows, did. The one check of
this frame had its handler exit, so the return was never taken.

*Now:* ARMv7-A has a signal return page (`syscall::sigpage`): Linux's four
sequences, `sigreturn` and `rt_sigreturn` in ARM and in Thumb, laid out as
`sigreturn_codes.S` lays them out, in one page mapped read-and-run, never
writable and shared into every process at exec, where the vDSO goes on the
other architectures. It has no data page and nothing in the auxiliary vector
names it, as Linux's does not: the vDSO image is a 64-bit ELF a 32-bit C
library could not read, so ARMv7-A still has none. A handler without a
restorer returns to the sequence for its frame in its own instruction set,
Thumb ones with the Thumb bit set, as Linux's `setup_return` computes it. A
space the page cannot be mapped into goes on without it, as a space the vDSO
cannot be mapped into does. The frame's own copy is still written, as Linux
writes it, for an unwinder.

*Checked by the build:* `arch::armv7a::trap::check::run` runs `/returning`,
whose handlers -- ARM and Thumb, plain and `SA_SIGINFO`, none with a
restorer -- each zero `r4` and `d8`, which only the return call puts back
from the frame, and return; the program requires both markers after every
`kill` and exits 55. With the old return address it ends with `SIGSEGV`
(status 139); with the page, 55. The same check maps the page into a fresh
space and reads back one read-and-run, unwritable, shared page, and the
allocation sweep maps and unmaps such a page on every architecture.

### F-45 — a virtqueue's shared indices were read and written a byte at a time
*State: closed.*

**Found and closed 2026-09-27** (found by the stage 10 seam investigation,
ferrix-55b, reading `ferrix_virtio::QueueMemory` for a "virtio-blk missing
headers" sighting, which it does not explain).

*Was:* **Minor.** `QueueMemory` provided `read_u16` and `write_u16` in terms
of its byte accessors, and every implementation in the tree took them: the
item's own, `Rings` in `pci/virtio.rs`, and the six ring-3 drivers'. So
`avail.idx` was published as two stores and `used.idx` read as two loads
while the device wrote and read them. `avail.idx` stepping from `0x01FF` to
`0x0200` was `0x0100` between the two stores, and a device that read it then
was told the ring had run backwards and stopped; a `used.idx` read across the
device's store came back with a byte from each side, which the queue refused
as a jump. Neither shows under an emulator that runs one store at a time.

*Now:* the two accessors are required of every implementation, with the
contract that each is one access of a naturally aligned `u16`, and every
implementation makes it one: `Rings` with a volatile 16-bit load and store.
The layout puts every shared `u16` at an even offset in memory that starts
16-byte aligned, so the access is single-copy atomic on every architecture.
An implementation that gives only the byte accessors no longer compiles.

*Checked by the build:* a `compile_fail` doctest on `QueueMemory` (a
byte-only implementation must not compile);
`the_shared_fields_are_touched_whole` in `src/lib/drivers/virtio`, which records
every access over 600 requests, both indices wrapping, and fails on a byte
access to any of the six shared fields; and `every_shared_field_is_even`, over
every queue size. The item's accessors compile to one `movzwl` or `movw` on
x86-64 and one `ldrh` or `strh` on AArch64 and ARMv7-A (the commit that
closed it lists them). Five of the six drivers run under `test-restart --boot
all`; the sixth, `vport`, the clipboard agent's, is exercised by no boot gate
and was checked by building it.

### F-46 — a fault or a reset on the way down passed as a power-off
*State: closed.*

**Found 2026-09-27, closed 2026-10-11** (found reading
`xtask::qemu::watch_to_power_off` for W-8's x86-64 slice, the consultant's
ledger 95; the fix was built that day and parked on branch
`f46-power-off`, and was carried onto `main` and its controls run again when
it landed).

*Was:* **Minor.** `watch_to_power_off`, which `test-shell`'s `ferrix.init=`
boot, its K7 write boot under busybox and `test-selfhost` use to know that
what the guest wrote to `/data` is committed, required the run's marker and
then QEMU exiting by itself with status 0 or 33. Both are what a genuine
power-off gives -- x86-64's debug-exit device (33), or PSCI `SYSTEM_OFF`
(0) -- but a triple fault under `-no-reboot` also ends QEMU by itself with
status 0, and so does a reset there. Status alone cannot tell a power-off
from a fault or a reset on the way down, so a regression that crashed after
the marker instead of shutting down would have passed as a power-off, and
been reported as data safely on disk.

*Now:* every `arch::shutdown` prints `FERRIX-POWER-OFF` as the kernel's last
line (`console::announce_power_off` in `src/kernel/core/console.rs`), after
`power::finish` or `reboot(2)` has committed every registered `Flush`, and
before the console drains and the architecture's own power-off write. The
line is printed from the core rather than from `power.rs`, which is outside
it and may not be depended on from it. A write that returns instead of
stopping the machine -- a firmware without PSCI `SYSTEM_OFF`, a PC without
QEMU's debug-exit device -- is said too: `console::announce_power_off_failed`
waits a second (QEMU 10.2's debug-exit device only asks its main loop to
stop, and the processor runs on until it does) and prints
`FERRIX-POWER-OFF-FAILED` before the processor halts.
`watch_to_power_off` (`power_off_problem` in
`tools/common/xtask/src/qemu.rs`) requires all three together: QEMU exited by
itself, `FERRIX-POWER-OFF` came as a whole line after the run's marker with
no `FERRIX-POWER-OFF-FAILED` after it, and the status is the one the
architecture's power-off gives, 33 on x86-64 and 0 on AArch64 and ARMv7-A.
`L.x86_64.98` and `L.aarch64.47` say so. `test-boot` is not a power-off gate
and is unchanged: it stops a QEMU that has not exited after its grace.

*Checked by the build:* the host test
`only_the_kernels_power_off_is_a_power_off` in
`tools/common/xtask/src/qemu.rs`, over the line missing, the line before the
run's marker, a quoted echo of it rather than the kernel's own line,
`FERRIX-POWER-OFF-FAILED` after it, a status that is not the architecture's,
and a QEMU that had to be stopped. And by five negative controls on
f283aa0b6 (kept as branch `land-f46-controls`), whose kernel and whose
`qemu.rs` are the landing's, each a
`gate.sh control` over `test-shell` that failed on the line meant to catch it
(the logs are `~/.local/share/ferrix/logs/queue/<tag>.log` on nazuna):

- **x86-64's `shutdown` without the line** (`f46-ctl-x86-nomarker`, KVM):
  "QEMU exited by itself with status 33 after `FERRIX-BOOT-OK`, but the
  kernel never printed FERRIX-POWER-OFF: a fault or a reset on the way down,
  not a power-off".
- **x86-64's `shutdown` triple-faulting after the line, in place of the
  debug-exit write** (`f46-ctl-x86-triple`, KVM): "QEMU exited with status 0
  after FERRIX-POWER-OFF, not the 33 x86_64's power-off gives: something else
  ended the run". This is the run the old judge passed.
- **AArch64's `shutdown` without the line** (`f46-ctl-a64-nomarker`, TCG):
  the first sentence, with status 0.
- **AArch64's `shutdown` not asking PSCI for `SYSTEM_OFF`, as a firmware
  without it returns** (`f46-ctl-a64-returned`, TCG): the guest printed
  `FERRIX-POWER-OFF` at 42.47 s and `FERRIX-POWER-OFF-FAILED` at 43.47 s,
  and the gate said "the kernel's power-off returned
  (FERRIX-POWER-OFF-FAILED), and the machine was left running".
- **ARMv7-A's `shutdown` without the line** (`f46-ctl-v7-nomarker-r2`, TCG,
  two processors): the first sentence, with status 0.

Not shown: a board's firmware returning from `SYSTEM_OFF` on ARMv7-A (the
call is the same two lines as AArch64's, and no QEMU machine returns from
it), and the line on the Pixel 7, where `shutdown` resets by watchdog after
it by design and no gate reads the console.

### F-53 — init's read-only remount at shutdown was refused, and the docs said it happened
*State: closed.*

**Found and closed 2026-09-28** (found by the certification consultant's
review of `docs/NAMESPACES.md`, reading `docs/INIT.md` §8.2 against
`src/kernel/extensions/personality/linux/syscall/fsctl.rs`; closed by that design's landing N1).

*Was:* **Minor** (the consultant's "low"). `docs/INIT.md` §8.2, step 2, says
init "calls `sync`, remounts `/` and `/data` read-only" before `reboot(2)`.
The kernel answered every `MS_REMOUNT` with `EINVAL` (`fsctl.rs`'s
`REFUSED_MOUNT_FLAGS`), so the remount never happened; init said so on the
console and went on. What a clean shutdown should have left committed and
read-only could be left for btrfs's recovery instead -- `reboot(2)` commits
both volumes itself (K7), which is why nothing was lost in practice. The
defect is outside the item: `fsctl.rs` and `fs/**` are the load ring, init
is userland, and no Security Target claim rests on a read-only remount.

*Now:* `MS_REMOUNT`, and `MS_REMOUNT | MS_BIND`, give the mount whose root
the target is the flags asked for; a mount going read-only has its
filesystem written out first, as `umount2` writes it, and afterwards every
change through it is `EROFS` (`docs/NAMESPACES.md` §2.3). Init writes a
probe file after each remount and says `/ is read-only` only when the write
was refused with `EROFS`. Since N2 (2026-09-30) a plain `MS_REMOUNT`, the
one init makes, sets the filesystem's read-only state, which every bind of
it shares, so a bind of `/` or `/data` is read-only too; the `binds` boot
line (FX-0886) checks that scope against `MS_REMOUNT | MS_BIND`'s.

*Checked by the build:* `cargo xtask test-init` requires `init     / is
read-only` and `init     /data is read-only` between `going down:
poweroff.target` and the power-off line, and `btrfs check` of the `/data`
volume after it, as before, finds it clean. Negative control, run once on
x86_64 and not committed: `MS_REMOUNT` answered `EINVAL` again (with the
boot's own mount check held back, which otherwise stops the boot first):
init said `remounting / read-only: Invalid argument` and the same for
`/data`, 2 refusals and 0 of the 2 required lines, and `test-init` failed on
F-53's line. The boot's `mounts` line (FX-0885) checks the remount itself
on every boot; its negative control, a read-only mount not refusing, failed
on its first line ("a file on a read-only mount opened for writing").

### F-54 — a channel read reported its peer closed with the peer's last message still queued
*State: closed.*

**Found and closed 2026-09-29** (found by FX-1151's investigation of the
net ring's self-check failing under WHPX; closed by b3bf8fa2; recorded by
the certification consultant's review of that commit after it landed,
2026-09-30).

*Was:* **Minor.** `Endpoint::read` in `object/channel.rs`, the core ring,
popped its inbox under the lock, let the lock go, and only when the queue
was empty asked whether the peer had closed. A peer that wrote its last
message and closed between the two made the read answer `PeerClosed` with
that message queued, and a reader taking `PeerClosed` as the end never saw
it. The net ring's check lost the kernel's `REFUSED` that way and stopped
the boot, in 2 of 3 WHPX boots on 2026-09-29. Nothing was disclosed or
delivered to the wrong reader: the message stayed in the reader's own
queue and was freed with its end. No Security Target claim rests on
delivery at a close, which is why it is Minor; a driver protocol whose
last reply is a refusal is where it would show.

*Now:* the peer's flag is loaded before the queue is popped. A peer's
writes land in the queue before its close stores the flag (`take_unread`,
a Release store under the same inbox lock the writes take), and the read's
load is Acquire, so a peer seen closed has nothing left to land and an
empty queue after the look is the end. A close after the look reads as
`Empty` with `PEER_CLOSED` already raised, and the caller's wait for
`READABLE | PEER_CLOSED` returns at once to read again. The argument needs
no write through an end after it is marked closed, and there is none:
`take_unread`'s two callers, `Endpoint`'s `Drop` and `dispose` after
`Arc::into_inner`, hold the only reference.

*Checked by the build:* the net ring's boot line (`check_net_ring`,
`stages_check.rs`) passed 5 of 5 WHPX boots after the fix, and `test-boot`
on x86_64, aarch64, armv7a and armv7a `--smp 2`. That is evidence for the
race only by repetition: it needs a preemption between two statements,
which no check forces without a hook in core code, and like F-44 it closes
on the ordering argument above. The rule the argument rests on is checked
on every boot since 7c9df826 (2026-09-30): stage 9's
`check_messages_before_the_close_are_read_first` (`object/check.rs`,
L.object.19) writes three messages, drops the writer, and requires all
three back in order and `PeerClosed` only on the fourth read, printing
`lastmsg`. It runs first of the channel checks, so a read that stops
answering from its queue fails there. Negative control, run on x86_64 and
not committed: `read` answering `PeerClosed` whenever its peer has closed,
ignoring the queue, stopped the boot on the first read with "a read told
the peer closed with its messages still queued" (FX-0901). The code before
b3bf8fa2 passes this check; it holds the rule, not the interleaving.
L.object.19 reads "not reached" until the next `cargo xtask coverage`,
which must show it reached on all three architectures.

### F-55 — a system call's copy from mapped device memory went through the direct map
*State: closed.*

**Found 2026-09-30, closed 2026-10-01** (found by os-fd running Chrome with
ANGLE on Vulkan and Mesa's software presentation on the `--venus` desktop,
where the guest stopped as `writev` copied from mapped Venus memory;
recorded by the certification consultant the same day, before the fix;
closed by c5c92781).

*Was:* **Moderate.** `AddressSpace::with_page` and `with_page_if_present`
(`user/space.rs`, the core ring) turned the physical address a program's
own page table held into `mm::direct_map(physical)` for the copy, without
asking what backed the region, and `mm::direct_map` is offset arithmetic
with no bound. A buffer in a mapping of device memory (`Backing::Device`)
therefore had the kernel read or write a direct-map address that was not
RAM. Past the direct map's span that was a kernel page fault, the safe state
reached by a program's own call: physical 0xC002BA0000 in the Venus window,
past an 18 GiB direct map, "page fault at 0xffffbb6502ba0000 (kernel read,
not mapped)" in `memcpy` under `sys_writev_at_width`. Inside the span it
would have been an access to device memory through a cacheable alias; the
loaders turn out to map only the memory map's non-MMIO regions, so a hole
there was unmapped and would have faulted too. A process that could map
device memory reached it: root through the render node, and a ring-3 driver
through its own BARs.

*Now:* both user-copy paths refuse a region whose backing is device memory
with `EFAULT` (`user::space::copyable`), right after the permission check
and before any translation, fault or alias is formed. They form a direct-map
address only through `mm::direct_map_ram`, which answers only for the RAM
runs recorded at `mm::init` from the loaders' own walk of the memory map,
the framebuffer left out, so a mislabelled backing still cannot produce a bad
alias. The panic path's backtrace stops at a frame that is not RAM. More
than 128 RAM runs fails bring-up rather than guessing (Pixel 7 and the DK1
not booted with it). Requirements L.user.107 and L.mm.62. A program that
writes from or reads into a mapped device window now gets `EFAULT` where
Linux would copy through a mapping with the window's own attributes; that
copy, for windows mapped as normal memory, is a later landing with the GPU
work, and is functionality, not this defect.

**As far as F-55 is concerned, the render node may be opened to users from
2026-10-01.** Anything that widens its permissions still comes to the
consultant, for what else a user's GPU access reaches.

*Checked by the build:* stage 9's device-copy check copies 8 times to and
from 3 device windows -- a device's aperture, a cached window past all RAM,
and one in a hole between two runs of RAM -- and requires `EFAULT` each time
before any page is faulted in, on x86_64, aarch64 and armv7a at `--smp 2`
("copies 8 copies to and from 3 device windows EFAULT ..."). Stage 2's check
requires the recorded runs to be whole pages, ascending and apart, an
allocator frame to get a checked alias, and the page past RAM and a hole page
to get none. Negative controls, run on x86_64 and not committed: `copyable`
answering true stopped the boot with "a copy through a device's page faulted
the page in before refusing it" (FX-0901); `direct_map_ram` answering for
everything stopped it with "a page past all RAM has a checked direct-map
alias" (FX-0203); and `space.rs` unfixed reproduced F-55's own fault through
`copy_from_user_through` from `sys_writev_at_width`.

### F-58 — a VT-d unit whose walk does not snoop could read stale table entries
*State: closed.*

**Found 2026-10-02, closed 2026-10-02** (found by the certification
consultant at the review of the NVIDIA N0g design, `nvidia-n0-designs`
adb49fdfe, ruling 1 and condition G8; pre-existing, not introduced by any
NVIDIA branch; closed by branch `f58-coherency`).

*Was:* **Moderate.** `vtd.rs` never read `ECAP.C`, the unit's page-walk
coherency, and nothing in the kernel issued `clflush`. Root and context
entries (`write_entry`), fresh tables (`table()`'s `zero_frame`) and
second-level entries and tables (`mm::map_io`, `mm::unmap_io`) were all
written through the write-back direct map. A unit with `C` clear reads its
tables from memory, past the processors' caches, so on one a cleared entry
could still be read as present after its invalidation -- a device reaching
a frame already given back, against H.DMA.2 and H.DMA.3 -- and a fresh
table over stale memory could be read as present entries. QEMU's unit
reports `C` clear but walks coherently, so no gate could show it. The
same class was confirmed in `smmuv3.rs`: it never checked `IDR0.COHACC`,
never wrote `CR1`, and gave each stream's stage-2 walk non-cacheable,
non-shareable attributes (`S2IR0`, `S2OR0` and `S2SH0` zero), while its
stream table, queues and tables are written through the cached direct
map.

*Now:* a VT-d unit with `C` clear has every write to a table it walks
noted in a record (`ferrix_paging::coherence::Unpublished`), and cleaned
to memory -- `clflush` of each line, then `mfence`
(`arch::clean_for_walker`, its line size read from `CPUID` once) -- before
the change that wrote it is published: before the invalidation that
publishes an attach or a detach, and before a map or an unmap returns,
since outside caching mode no invalidation follows a map. The mapper's own
writes go through the record (`ferrix_paging::coherence::Walked`), and a
fresh table frame is cleaned whole before anything links it (`vtd::table`,
which N0g's interrupt remapping table and invalidation queue use too).
Each change checks its record is empty at its own publish point and is
refused if it is not, failing closed: an attach or a detach before its
invalidation, a map with `MapError::NotCleaned`, so the pin unwinds, the
page it wrote included, and an unmap with the same error, so the frames
are kept as for an invalidation that never finished. That every write to
memory the unit walks is noted rests on construction, not on the check:
`write_entry`, `table` and `Walked` are `vtd.rs`'s only writers of that
memory. A unit with `C` set is written as before, with nothing noted or
cleaned. The register-based invalidations are unchanged; N0g moves the
publish point to its queue. An `SMMUv3` without `COHACC` is now left
alone, with the reason printed, rather than cleaned for: no machine the
kernel runs on has one. One that is brought up gets `CR1` set to
write-back cacheable, inner shareable accesses to its stream table and
queues, read back, and a write-back, inner shareable stage-2 walk in each
stream table entry, as Linux's `arm_smmu_device_reset` and its stage-2
entries have them. Requirements L.iommu.56, L.iommu.57 and L.iommu.58.

**No unit that does not snoop was available.** QEMU's VT-d reports `C`
clear but walks coherently, and its `SMMUv3` reports `COHACC`. So the
closure's evidence is QEMU running the `C`=0 path on every x86-64 boot,
the checks below that each change's writes were cleaned before it was
published, and the guarantees of the Intel SDM (`CLFLUSH` and `MFENCE`)
and of the `SMMUv3` specification (`COHACC`, `CR1`, the STE's walk
attributes). It is not a demonstration on hardware of a stale read
prevented.

*Checked by the build:* stage 10's IOMMU check prints what the VT-d unit
noted and cleaned, and how many changes found their writes cleaned before
their own publish point -- "26 entry writes and 10 fresh tables noted and
cleaned to memory on 1 VT-d units that do not snoop; 11 changes each found
them cleaned before its own publish point" on x86-64, the counts following
the tables the boot's pins add -- and fails the boot (FX-1003) on a change
refused for a write not cleaned, or on a unit that does not snoop and
cleaned nothing; test-boot requires the line on x86-64. The check proves
that each change's noted writes were cleaned; that every write is noted is
the construction above. Host tests in `ferrix-paging` show every entry the
mapper writes, on a map and an unmap, cleaned after it is written, each
table it adds cleaned whole before its link is written, and nothing
cleaned for a walker that snoops. On AArch64 the `SMMUv3` comes up with
`COHACC` checked and `CR1` read back, and faults the out-of-domain write.
Negative controls, run through the fleet's `gate.sh control` and not
committed: the clean before an unmap's return dropped had the unmap
refused ("a VT-d change was refused: a table write was not cleaned to
memory before it was published"), the frames kept, and the x86-64 boot
stopped at stage 10's next pin; the clean before an attach's invalidation
dropped had both attaches refused ("gets no translated domain: a table
write was not cleaned to memory before it was published") and stopped
the boot naming the VT-d changes refused for a table write not cleaned to
memory; and `COHACC`'s test inverted left AArch64's
unit alone ("its table and queue accesses do not snoop the caches"), and
test-boot failed on no write outside a translated domain faulted.

### F-59 — a pin closed on an untranslated domain was kept for good
*State: closed.*

**Found 2026-10-02, closed 2026-10-02** (found by the certification
consultant at the review of NVIDIA N0f's fix-forward, `nvidia-n0f-fix`
355e96190, from the author's report that its premise was false;
pre-existing, made bounded by N0f; closed by branch
`f59-untranslated-pins`).

*Was:* **Moderate.** On an untranslated domain -- every device on ARMv7-A,
the DK1 board's display and sound among them, and any device behind a unit
the kernel refused -- `Pin::drop` gave a closed pin's frames back only on a
translated domain, so every pin a driver closed there, live or dead, was
kept for good. Drivers pin per request as well as at start: `virtio-gpu`
and `stm32-ltdc` pin each buffer attached to a scanout, and `virtio-snd`
each published stream buffer. Before N0f that leaked kernel memory without
bound (T.EXHAUST); after it the pages counted as `kept` against twice the
device's budget, and the device stopped pinning after some 170 attaches of
a 1024x768 framebuffer at the default (availability).

*Now:* a pin a live driver closes on an untranslated domain is given back
at once, as on a translated one, and leaves `live`. Such a domain is the
degraded trusted mode of VULNERABILITY-ANALYSIS V-03: its device can reach
all of memory, so keeping the frames protected nothing it could not reach
anyway. A dead driver's pins there go to the quarantine like a translated
domain's -- the record is made with every pin now -- counted as
quarantined, with nothing to unmap, and released at the next HELLO the
device's core accepts (`DeviceNode::hello_accepted`, after its
configuration is read back). `kept` grows only from an unpin a domain
refuses and the could-not-quarantine fallback. Requirements L.object.126
and L.object.127; L.object.46 and L.object.47 reworded; SAFETY-MANUAL
AoU-12 and T.EXHAUST path 7 state the bound again.

*Checked by the build:* on ARMv7-A, stage 10 opens and closes six 2-page
pins on an untranslated domain at a budget of 2 pages -- three times past
twice it -- requires each taken, the counts back at nothing and each frame
left with only the check's own reference (P7); and closes a 2-page pin of a
dead process, requires it quarantined with its frames held, calls the
node's `hello_accepted`, and requires the counts at nothing and the frames
freed (P8). The line is "untranslated pins: 6 a live driver closed given
back at once, past twice a budget of 2 pages; 2 pages a dead driver left
quarantined and freed at the next HELLO". Negative controls through the
fleet's `gate.sh control`: the live close left as `translated()` stopped
ARMv7-A's boot with "a pin closed by a live driver on an untranslated domain
was kept", and the quarantine record made only on a translated domain
stopped it with "a dead driver's pin on an untranslated domain was not
quarantined".

### F-60 — a leave from a speculation domain can miss a processor installing the member's space
*State: closed.*

**Found 2026-10-02, closed 2026-10-03** (found by the certification
consultant at the review of `docs/OPAQUE-KERNEL.md` §9.8 on
`ipc-step23-design` e809d98f8, from the author's question 5; pre-existing
since the speculation domain landed, bf9efba95, not introduced by §9.8;
closed by branch `f60-domain-leave`).

*Was:* **Moderate.** A member that leaves its domain (§9.3a A1, §9.3b F1) must have every
processor whose last space was in the domain issue the predictor barrier
before the leave returns. `Process::leave_speculation_domain`
(`object/process.rs`) stores `OUT` as its space's domain
(`AddressSpace::leave_domain`, a `Release` store), then
`arch::leaving_domain` (`arch/speculation.rs`) loads each processor's
`LAST_DOMAIN` and asks for the barrier where it equals the domain, then
`smp::synchronize` waits for every processor's grace-period answer, which
serves the request.

The installing side is the mirror image: a processor switching to the
member's space reads the space's domain (`AddressSpace::install`, then
`entering_space`) and later records it in its `LAST_DOMAIN`
(`entered_space`). The leaver's store and its later loads are a
store-buffer pattern against that read and that record. Nothing orders the
`Release` store of `OUT` before the loads of `LAST_DOMAIN`, so the leaver
can read a processor's old `LAST_DOMAIN` while that processor has already
read the domain as it was, and records it a moment later. That processor
then runs the member's space, inside the domain's predictor state, with no
barrier wanted, and the grace period's answer finds nothing to serve.

*Where it is open:* x86-64, whose store buffer lets the later loads pass
the store; ARMv7-A, whose `DMB` placement for a `Release` store does not
order it before later loads; and the Rust memory model, under which the
outcome is allowed whatever the hardware does. AArch64 closes it by its
instructions: a `STLR` is ordered before a later `LDAR`.

Two smaller gaps went with it. The interrupt handler served the scan's
request before it read the generation it answered, so a request made in
between waited for the next interrupt, after the leave had returned. And a
processor waiting in a grace period of its own answered the leave's
without serving the request at all.

*Now:* the local check the consultant accepted, under its conditions (a)
to (d). `leaving_domain` publishes the domain in a free slot of `LEAVING`,
a set of eight, by a `SeqCst` compare-exchange. It does so before the
scan, and so before the grace period's `SeqCst` increment and its
interrupt (b). Two leaves of different domains at once each keep their
own slot, and a ninth yields until one is free (a). The leave now waits
for the grace period inside `leaving_domain` and gives the slot back
after it. Every processor answers a grace period through one function,
`smp::answer_grace_periods`, from the interrupt handler or while waiting,
with interrupts masked and so after any switch in progress. It reads the
generation first, then serves the scan's request, then compares its own
`LAST_DOMAIN` with every slot (`arch::answer_leaving`), and on a match
issues the barrier and clears it (b). An answer that counts for the
leave's grace period read a generation the publish came before, so it
sees the domain. Once it has seen the domain, it reads the space's domain
as `OUT`, so no later install of the leaver's space skips the barrier.
The same order closes the two smaller gaps. L.object.116 names the
mechanism (d). SPECULATION.md §3 and MEMORY-AND-TIMING §2.2a describe the
leave, and `docs/OPAQUE-KERNEL.md` §9.3c records the conditions. One
behaviour changed beside the fix: a kernel built with `--mitigations off`
no longer waits for a grace period when a member leaves, since it has no
barrier to wait for.

*Checked by the build:* the `domain` line's case 11, at two processors or
more on every architecture (c). It runs a kernel task on another processor
and makes that processor's last domain none. It then arms a hook that
`leaving_domain` runs between its scan and its grace period
(`arch::CheckHook`, which records the check that armed it). At the hook
the task installs and leaves a member's space, so its processor records
the domain the scan has just passed. The case requires the hook to have
seen that, and the processor to have decided the barrier before the leave
returned. The line ends "and where its domain was recorded after the
leave's scan". Only stage 9 arms the hook, the case disarms it, and a boot
check before the success marker stops the machine with FX-0908, naming
the check, if a hook is still armed. Negative controls, run by hand in the
branch's worktree and not committed (logs in
`~/.local/share/ferrix/logs/f60/`): `answer_leaving` made a no-op stopped
the x86-64 boot with "case 11: a processor that recorded the domain after
the leave's scan issued no barrier before the leave returned"; and the
case's disarm removed stopped it with FX-0908 ("a check's hook was still
armed after stage 9"). The interleaving the hook forces is one the
store-buffer pattern allows. No emulator can be relied on to produce that
pattern by itself, so the case shows that the local check catches a late
record, not that the pattern occurs.

### F-62 — coverage evidence left uncarried, so traceability read wrong lines
*State: closed.*

**Found 2026-10-05, closed 2026-10-05** (found by po5-c1 working the
certification row C1, "debt after landings", and recorded by its
certification consultant, ledger line 359; F-61 is reserved for land-n6's
review).

*Was:* **Minor**, a process finding. Each `coverage-<arch>.json`'s
`verification` map names the lines a coverage run saw each check reach,
and `TRACEABILITY.md` reads a requirement as reached on an architecture
when its verifier's lines are there. Most of those lines are in load-ring
check files. The devtty landing (5dddc1981, 2026-10-03) put 54 lines into
`src/kernel/extensions/personality/linux/syscall/check.rs`, and console-revoke (0f94a6d1a,
2026-10-04) another 147; both touched no core or item file, and neither
carried the evidence. Netns's carry onto `main` (61135f4ba) then took its
base from a tree after both, which `carry-coverage.py` allowed, so the
stale lines were carried on as if they were right. Every page's check
still passed. From then until 2026-10-05, `TRACEABILITY.md` read
L.x86_64.68 (since 2026-10-03), L.user.62, L.syscall.23 and H.MEM.16 as not
reached on all three architectures, though their checks are reached, and
L.syscall.21 as reached on all three, though no coverage run has reached
its check, which came in after the last measurement.

*Now:* the evidence is carried again from 0498203ca, the last tree whose
`syscall/check.rs` anchors were right (02f8b6d23), and the five rows read as
measured. `carry-coverage.py` carries each of the nine evidence files from
the commit that last wrote that file, by default, and refuses a `--from`
whose kernel is not the one each file was last written on.
`carry-coverage.py --check` carries each file in memory from its own
commit to the tree and fails if any would change. That is, the kernel moved
a line the evidence names and nobody carried it. Each file has its own base
so that a later edit of one file, an argued one say, cannot move another's
base past a kernel change nobody carried (the consultant's D1, ledger 362).
One limit stays: an edit of a `coverage-<arch>.json` by hand resets that
file's own base, and the gate then judges it from the edit.
`gen-coverage-justification.py --check` runs it, so every `cargo xtask
check` and `check-docs` does. A shallow clone, whose oldest commit only
seems to write every file, is not judged. CONVENTIONS.md's review list and
VERIFICATION.md's *Between measurements* say that any landing moving a
line the evidence names carries it, load-ring check files included, and
that the review reads `TRACEABILITY.md`'s reached and not-reached changes.

*Checked by the build:* `--check` in every `check` and `check-docs`.
Controls, run with the new scripts copied onto older trees (logs in
`~/.local/share/ferrix/logs/po5-c1/ctl-carry-*.log` and
`ctl-gcj-check-5dddc1981.log`): on devtty's 5dddc1981 and console-revoke's
0f94a6d1a it fails on all three `coverage-<arch>.json`, "anchors not
carried since 14fafd03c201", where the old scripts passed; through
`gen-coverage-justification.py --check` on 5dddc1981 it fails the same way.
On 0498203ca, 14fafd03c and 3e8b759d3, each a tree as its carry left it,
it passes. Netns's carry replayed on its parent ea62d4e5e with `--from
def906ba2` is refused, "the kernel at def906ba2 is not the one the
evidence was last written on (14fafd03c201)", where the old script
carried. On `main` before the fix (3c08d5657) it passes: once the
laundering carry had written the evidence, the stale lines are what the
latest carry wrote, and only a coverage run or a carry from an earlier
tree, as here, can tell. The gate stops the step that loses the lines,
not lines lost before it. In particular it does not show that the
`verification` maps were carried right before 0498203ca, the tree this
repair started from: the proof of those is the next `cargo xtask coverage`
on all three architectures, the re-measure `docs/BACKLOG.md` already holds
(F-10, its 2026-09-27 row), which writes every map afresh. A further
control, the consultant's (ledger 362): on a scratch tree from `main`, one
commit moving `syscall/check.rs` by a line with nothing carried, then one
editing only `coverage-argued-x86_64.json` by hand; the per-file gate fails
on all three `coverage-<arch>.json`, where de076fe2e's single base passed
(`ctl-d1-two-commits.log`).

### F-63 — the queue to a chardev driver unbounded under a spin lock
*State: closed.*

**Found 2026-10-05, closed 2026-10-05** (found by the certification
consultant's review of NVIDIA's N10 text, `MEMORY-AND-TIMING.md` §2.2k,
ledger line 361, and fixed by po5-c1 and po6-c1 with N12 and N13).

*Was:* **Moderate**, load ring, on the images that run `nvrm`, which is
`run-nvidia`'s alone; pre-existing since N1e (2026-10-03). The chardev
core (`src/kernel/core/interfaces/chardev`) keeps a table of a control's
outstanding requests, at most 256, and a queue of what its task has yet
to write to the driver, reserved when the control is made for 256 requests
and one release per open file. A request abandoned on a signal left the
table but stayed in the queue, and the task writes the queue only while
the driver's channel has room. So with a driver that stops reading, a
program that is signalled and calls again keeps admitting requests while
the abandoned ones pile up in the queue past its room. The queue's
`push_back` in `call` was then an allocation that cannot report failure,
under the control's spin lock, and could run until the kernel stopped on
the allocation-error panic. The nodes are `0666`, so any local user could
drive it.

*Now:* the control counts the requests in its queue (`queued`), and
admission refuses `EBUSY` while the table or the queue holds 256. An
abandoned request still queued is taken out of the queue at once, and the
task skips a request answered or abandoned before its turn, so the queue
holds at most 256 requests and one release per open file, the room it was
given, and its `push_back` never allocates. A release queued while the driver
dies reads that it is gone under the control's lock, so it is never pushed
into the queue `finish` has emptied (the consultant's C1, ledger 373).
The bound and its cost are in
`MEMORY-AND-TIMING.md` §2.2k. The consultant's advisory on the same review
is met as well: `create` and `run` reserve the start and control lists'
room and push under one lock guard, so no other push takes the room
between them.

*Checked by the build:* stage 10's chardev self-check
(`interfaces/chardev/check.rs`, NVIDIA's N12, panic FX-1013) plays the
driver from a process given a PCI function and the programs from kernel
tasks. With the driver reading nothing it takes requests in until `EBUSY`
and abandons them, three rounds of 256, and requires the queue empty after
each and a 257th request refused each round; then the driver answers 256
requests before their turn, and the check requires the queue at most 256
while they wait in it, and empty once the driver reads again. On every
boot with a PCI function it prints, on all three architectures alike,
"chardev  11 HELLOs, copies and requests refused as specified, 3 requests
answered, 768 abandoned with the queue to a driver that reads nothing at
most 256 requests" (`gate.sh` tags `po6-c1-tip-boot-*`). Nine
negative controls (N13 and the fix's own two), each a one-line sabotage
that must stop the boot on its own message, all fired on the landing's
tree, x86-64 under KVM (`gate.sh` tags `po6-c1-ctl-*`, INDEX lines of
2026-10-05T15:41Z to 15:45Z): admission not counting the queue ("the queue to a driver that
reads nothing held more requests than its room"), abandonment leaving the
request queued ("abandoned requests stayed in the queue to a driver that
reads nothing"), abandonment leaving it in the table, the drain skipped on
abandonment and on the answer (L1), the HELLO's name allowlist skipped, a
257th request admitted, `DUPLICATE` left on the driver's end, and the copy
lookup ignoring its control. The same nine fired first on po5-c1's
09e020915 (tags `po5-c1-f63-c8-guard`, `po5-c1-f63-c9-abandon`,
`po5-c1-n13-c1` to `c7`).

### F-64 — a forgotten root could erase the domain a processor had just recorded
*State: closed.*

**Found 2026-10-05, closed 2026-10-14** (found by the certification
consultant at the review of §9.8's step 2f, ledger line 382, in its re-read
of every access to the switch's per-processor words; pre-existing since the
speculation domain landed, bf9efba95, not introduced by 2f; closed by
branch `m0-f64`, which M0's `program_barrier=session` waited on).

*Was:* **Moderate**, every architecture with the mitigations on.
`arch::speculation::forget_root`, which every new address space's root
passes through before it is installed, compared and cleared each
processor's `LAST_ROOT` where it named the root, and then, as a second
access, stored zero to that processor's `LAST_DOMAIN`. A processor whose
last root was the freed one, a member's, could be in the middle of
`entered_space` for another member's space between the two: it loaded its
`LAST_DOMAIN` as the domain, stored the same domain as the incoming one,
found the root changed and skipped the predictor invalidation as a switch
inside the domain; then the remote zero landed. If that member then left
the domain on that processor before its next switch out, `leaving_domain`'s
scan and the processor's own `answer_leaving` both read zero there, and no
barrier separated the leaver's now privileged program from the predictors
its former domain had trained on that processor.

*Now:* `forget_root` clears `LAST_ROOT` alone, so `LAST_DOMAIN` has no
remote writer left. A reused root still inherits nothing: with the root
cleared the next install's root always differs, its incoming domain comes
from `ENTERING_DOMAIN`, and domain numbers are never reused
(`object::job`'s `NEXT_DOMAIN`), so a domain left in `LAST_DOMAIN` can
only match a member of the domain the processor did last run.
L.object.113 now says that `forget_root` leaves the last domain as it is,
and L.object.116's criterion names case 12. `docs/OPAQUE-KERNEL.md` §9.3c
and §9.8 record the fix.

*Checked by the build:* the `domain` line's case 12, at two processors or
more on every architecture. A kernel task on another processor installs a
member's space and takes it off, so that processor last ran it. The check
then forgets that root with a hook armed that `forget_root` runs after each
root it clears (`arch::arm_forget_hook`, its own static under
`docs/OPAQUE-KERNEL.md` §9.7 condition 11's rules, asked by the FX-0908
boot check). The hook starts a task in a second member's space on that
processor and waits until it runs there, so the switch is made inside the
forget, after the clear; the case requires that switch to have skipped the
barrier, which shows the window was reached. The second member then leaves
the domain while its task runs there, and the case requires that processor
to have decided the barrier before the leave returned. The line ends "and
where its space was installed inside a forget of the last root". Case 10's
forgotten-root half, which required the old clear of the domain, now
installs the forgotten space itself again and requires the barrier, which
the root's shortcut would skip without the forget. Negative controls
through `gate.sh control`, each a one-line sabotage, both FIRED under
`test-boot --arch x86_64` (KVM) on 533f20daa, whose kernel source the
landing's equals (INDEX lines of 2026-10-14T18:26:57Z and 18:54:03Z): the
old second store of zero to `LAST_DOMAIN` restored after the hook stopped
the boot with "case 12: a member that left its domain where its space was
installed inside a forget of that processor's root issued no barrier
there" (`m0-f64-ctl-second-store`); and the case's `disarm_forget_hook`
removed stopped it with FX-0908, "a check's hook was still armed after
stage 9: the speculation domain check's case 12, in a forgotten root's
clear" (`m0-f64-ctl-no-disarm`). As with F-60's case 11, the hook forces
an interleaving the code allows; the case shows the fix holds there, not
that the interleaving happens unforced.

### F-65 — a fast path caller closed its end with interrupts masked
*State: closed.*

**Found 2026-10-07, closed 2026-10-07** (found by os-76's certification
consultant, ledger lines 509 and 511; shown reachable and fixed by po10-obj,
design ledger line 520).

*Was:* **Moderate**, the certified item, x86-64 with `ferrix.fastpath=on`;
pre-existing since step 4 landed (98fdf69cc). The fast path of
`channel_write_read` (`syscall::native::fast_write_read`) holds the
caller's `Arc<Endpoint>` from its lookup across its park, with interrupts
masked from the entry, and let it go masked on every return after the
lookup: the frame tail's, the general continuation's (which masks again
before it returns) and a `send_direct` decline's. Another thread of the
caller's process can close the handle while the caller is parked -- or, on
a decline, on another processor between the lookup and the decline -- and
the caller's reference is then the end's last. Its close ran masked: the
survivor's inbox and observer locks, the wake of the reader parked there (a
run-queue lock), `wake_all`, the disposal of what was never read and the
free through the heap lock, all inside the span that §9.7 part 2 says waits
on no lock (G4: a grace period waits at most that span). A diagnostic case
(branch `po10/endpoint-drop` 51629d17f, never landed) made it on x86-64
under KVM through both resumes, the frame tail's and the continuation's,
and the boot passed: nothing looked (`~/.local/share/ferrix/logs/po10-obj/lastdrop-1.log`).

*Now:* the continuation lets go of the reference inside its own unmasked
span, before it masks again; the frame tail's return and the decline go
through `release_unmasked`, which opens interrupts, makes the `may_block`
check (FX-0533), lets go and masks again -- whether or not the reference is
the last, because which one is last is decided inside the release, free
included. `Endpoint::drop` stops the machine with FX-0535 if an end is ever
closed with interrupts masked, in every build. The caller's endpoint is the
only counted reference the fast path lets go in its masked span: the peer
is a borrowed half, and the parked record's task reference moves rather than
drops (the walk of ledger 520's E7). L.object.168 is restated and
L.object.179 is new.

*Checked by the build:* stage 9's case 16 (`object/fast_path_check.rs`
`check_the_last_reference`) parks a caller by the fast path, closes its
handle as another thread of its process would, and resumes it by the frame
tail and by the continuation; each variant must have taken a trip, answer
its message, and its sink must see `PEER_CLOSED`, and no close may stop on
FX-0535; the frame tail's variant counts only when the sink's reply was
handed over directly too. Three negative controls, each FIRED on "a channel
end was closed with interrupts masked" on x86-64 under KVM with the fast
path on (`gate.sh` tags `po10-f65-k1-e`, the frame tail's helper left
masked; `po10-f65-k2-e`, the continuation's release moved after its mask;
`po10-f65-k3-e`, case 16 and the stop on main's own code, without the fix).
Its cost, measured: about 40 to 50 instructions and 20 to 40 cycles a round
trip, the median unchanged (the landing's message).
### F-66 — ARMv7-A's user-writable thread register reaches the next program
*State: closed.*

**Found 2026-10-08, closed 2026-10-08** (found by os07-ustate porting
`docs/OPAQUE-KERNEL.md` §9.8's 3b to ARMv7-A, §9.14 F5; numbered by its
certification consultant, ledger 2026-10-08 line 582; pre-existing since the
ARMv7-A port).

*Was:* **Major**, item ring, ARMv7-A only. `TPIDRURW` (`c13, c0, 2`) is a
thread ID register USR mode reads and writes with no call. Nothing in the
kernel saved, loaded or reset it: `switch.rs` moved `TPIDRURO`, the VFP
registers and the banked `sp` and `lr`, and `execve` reset `TPIDRURO` and the
VFP registers only. So a value one program wrote there was read by whichever
program ran next on that core, in any process, and an image `execve` gave --
a set-user-id one included -- started with the old image's value. That broke
H.SCHED.8 (the user state no trap saves is the running task's own) and
FDP_RIP.2 as the customer widened it on 2026-10-02 (no register state of one
program reaches another at any switch), and with it O.ISOLATE, on the
architecture of the DK1. Linux switches it at every switch out and in, gives
it to a fork child and zeroes it at `execve` (`arch/arm/include/asm/tls.h`).

*Closed by:* the switch reads it at every switch out and writes the incoming
task's at every switch in, never skipped by a comparison with a remembered
value (L.armv7a.11); `UserState::capture` carries it to a fork child and a
thread, and `execve` zeroes it with `TPIDRURO` and the record in one window
with interrupts masked (L.armv7a.12, L.armv7a.10). Stage 9's `tls` line on
ARMv7-A requires two programs trading one core to read their own, a program
whose value equals the one last written to read its own beside one that
changed the register, a fork child its parent's and an `execve`d image zero.
Negative controls on an ARMv7-A TCG boot, each FIRED: the restore's write
removed -- `main`'s switch for this register -- "two programs trading one
core did not each read their own TPIDRURW" (`os07u-ctl-u8`); `execve`'s
zeroing removed, "an execve'd image read the old program's TPIDRURW"
(`os07u-ctl-r3b`); and a "last written" skip, "a program whose TPIDRURW
equals the one last written ran on the value another program left"
(`os07u-ctl-u7`).

### F-68 — a Thumb program's undefined instruction named two bytes early
*State: closed.*

**Found 2026-10-08, closed 2026-10-08** (found by os07-lazyvfp designing
`docs/OPAQUE-KERNEL.md` §9.15, S3; numbered by its certification consultant,
ledger 2026-10-08 line 606, L5; pre-existing since the ARMv7-A port).

*Was:* **Minor**, item ring, ARMv7-A only (H.TRAP.4 asks for the signal, not
its address). `LR_und` is an undefined instruction's address plus 4 in ARM
state and plus 2 in Thumb state, a 32-bit Thumb instruction included (ARM
ARM, the exception return offsets; QEMU's `offset = thumb ? 2 : 4`; Linux's
`__und_usr_thumb`). `ferrix_stub_undefined` subtracted 4 in both, so a Thumb
program's `SIGILL` named, in `si_addr` and the signal frame's `pc`, the
halfword before the instruction, and a handler returning without changing
the `pc` resumed there. Busybox and every hard-float ARMv7-A Linux program
are Thumb.

*Closed by:* `point_at_undefined` adds 2 to the frame's `pc` for an
undefined instruction taken in Thumb state, once, before both the first use
of VFP re-executes the instruction and the `SIGILL` is raised
(L.armv7a.23). Stage 9's `lazy` line on ARMv7-A requires an ARM `udf`, a
16-bit Thumb `udf` and a 32-bit Thumb `udf.w`, each in a program that has
used VFP, to end in a `SIGILL` whose handler reads `si_addr` and the
ucontext `pc` equal to the instruction's address. Negative control on an
ARMv7-A TCG boot, FIRED: the correction removed -- `main`'s stub -- "a Thumb
program's SIGILL named the wrong instruction" (`os07lv-ctl-f68`).

### F-69 — a wait's last look could be preempted and its wake lost
*State: closed.*

**Found 2026-10-08, closed 2026-10-08** (found by os07-stall measuring
ipc-bench on ARMv7-A; numbered by its certification consultant, ledger
2026-10-08 line 614; pre-existing since 5d5b4f960 / 0edd644b2).

*Was:* **Major**, the certified item, every architecture. A wait lists its
task, marks it `BLOCKED`, makes its last look, and then marks it runnable
again or blocks (`WaitQueue::wait_sliced`, `wait_on_any`). The receive
half's park has the same shape (`Endpoint::park`, `direct::block_parked`).
Interrupts are on throughout. `choose_next` takes any current task that
is not runnable off its queue, so a switch anywhere between `BLOCKED` and
the end of the look counted as the task's block.

The wakeup was lost when two things happened in turn:
1. A wake drained the task's entry while the task still ran, and so did
   nothing.
2. A switch then came inside the window: an interrupt's exit, or the
   decision deferred to a `preempt_enable` that `ready` itself reaches when
   it lets go of its lock.

The task was then off its run queue and off every list. On a trusting
wait it had no deadline either, so a `channel_write_read` waiter hung for
good with its message in its inbox (L.object.132, H.OBJ.11). On two
processors the drain needs no preemption at all, because the peer drains
from the other core.

The parked block lost an `END` posted while the reader still ran, until a
message came. Untrusting waits and `wait_on_any` lost only a recheck.

The evidence:
- ipc-bench at `--smp 1` on ARMv7-A under QEMU stalled in 2 of 5 runs on
  main 9ed9e8428. The processor was idle in `wait_then_enable_interrupts`
  under `idle_loop`, with nothing armed (a monitor dump of the stuck
  vCPU).
- A build that spun inside both windows turned the stall into stage 9's
  "wait case 1: a thread blocked in channel_write_read was not woken by a
  message within 10 s", in 3 of 3 boots. The same spin with the window
  masked passed stage 9 and ran the `call` series in 3 of 3 boots.

*Now:* a wait holds preemption off, not interrupts, from before it sets
`BLOCKED` to the end of its last look (`sched::wait::LastLook`, in both
waits and in `park_for_reply`). An interrupt inside the span is taken.
The decision it asks for, or that a lock released inside `ready` would
make, waits for the span to end and is made there:
- if the look found the condition, the task is runnable by then and the
  switch is a preemption;
- if it did not, the task is listed or filed, and the switch is its block.

No task is ever blocked and still queued. The wake that lands inside the
span finds the task `BLOCKED` and current, sets it runnable and does not
insert it (`is_queued`), as before. The direct switch, the steal and
balance candidates and the accounting are unchanged.

Its cost is one raise and one lower of the preemption count per blocking
wait. Since F-69's cheaper hold (os07-hold, ledger 2026-10-08 line 624 and
2026-10-10 line 656), a
blocking wait's lowering is made with interrupts masked inside its own
switch (`block_ending_hold`) and decides nothing: the switch is the
decision. Measured on x86-64 under KVM by the long bench with `perf`
(fast path off), in instructions a round trip:
- f42c1ede0, before F-69: 10,300;
- d884add58, F-69: 10,442 and 10,443;
- F-69 with the hold compiled out: 10,299;
- with the cheaper hold: 10,363 (this landing's kernel code, one boot).

Cycles are inside the layout band. The same base with 64 or 256 bytes of
nops that never run read +131 and -112 cycles a trip. In ns, alternated
over 5 rounds on a quiet host, the cheaper hold reads 1.000 of d884add58
(0.993 to 1.007) and 1.046 of f42c1ede0 (1.038 to 1.061): the 60 ns F-69
cost on x86-64 are not won back, only the instructions. On ARMv7-A, from the
object code (argued, not run), a blocking wait pays about 46 instructions
for the hold where F-69 paid 84, and one `dmb ish` where it paid four.

No `ready` may block, and the audit of every `ready` and every
reachable `poll` found none that does (MEMORY-AND-TIMING §2.2c has the
span's bound). L.sched.71 and L.sched.72 are new.

That closure covered the switch half only: a drain between the listing
and the mark, followed by a look that failed, was still lost with no
switch at all, and is F-77 (2026-10-16).

*Checked by the build:*
- **Stage 5's `a_drained_waiter_survives_its_last_look` (L.sched.71).** A
  waiter, inside its own last look, sets itself runnable, wakes its queue
  (draining itself), sets itself blocked again and meets its condition. It
  then invites a switch two ways: by a lock's release, and by a timer
  interrupt's exit while it spins with interrupts on. It must finish its
  wait, stay queued and unswitched through the look, and have the decision
  made after it.
- **Stage 9's `check_an_end_before_the_park` (L.sched.72).** A reader posts
  `END` to itself through the poster, asks for a decision and parks on an
  empty end, eight times. It must come back woken every time, with at
  least one park made with the decision still pending.

Each negative control FIRED with its case's sentence (`gate.sh` tags):
- **The hold off** (`LAST_LOOK_HOLDS` false): "a wait's last look was cut
  short at a lock's release: a waiter whose entry a wake drained while it
  ran was left blocked on no run queue", on x86-64 under KVM and ARMv7-A
  under TCG (`os07s-c1-kvm`, `os07s-c1-v7`).
- **The same checks on main's code without the fix:** the same sentence
  (`os07s-c4-kvm`, `os07s-c4-v7`).
- **The interrupt case alone, hold off:** "a wait's last look was cut
  short at an interrupt's exit" (`os07s3-c5-kvm`, `os07s3-c5-v7`).
- **`park_for_reply`'s hold moved after the park:** "a kill posted before
  a park was missed: the parked reader's last look at END was cut short at
  its lock's release, and it was left blocked on no run queue"
  (`os07s-c2-kvm`, `os07s-c2-v7`).
- **The hold off with stage 5's case left out:** the same sentence
  (`os07s-c3-kvm`).

### F-81 — the command register's state is what the kernel wrote, not what reads back
*State: open, Minor.*

**Found 2026-10-17, open** (found by the stage10-pci review and numbered by
its certification consultant, ledger 2026-10-17 line 2220, Q2; pre-existing).
The first bullet is confirmed by reading the code, not on hardware. The
second and third were first observed on hardware on the Intel N150
(pstore log `hwp-a06035a72-n150-pstore.txt` lines 348-350; F-83, ledger
line 2260, Q3). There the quiesce's `set_bus_master(false)` recorded bus
mastering off on 00:00.0, whose Bus Master Enable reads 1 whatever is
written. `refuse` then recorded it off on a function that still masters.

**Minor**, the certified item (`device`). `ConfigState` records each
command bit the kernel writes without reading it back. PCI lets a function
that raises no `INTx` hard-wire `INTx` Disable to 0, a function that does
not master hard-wire Bus Master Enable to 0, and a host bridge hold Bus
Master Enable at 1. This has three consequences:

* An MSI mint (`MsiFunction::mint`) records `intx_off` on a function whose
  `INTx` Disable does not take. The next `verify_config`, at a `HELLO` or a
  quiesce, then refuses a conforming node.
* `set_bus_master` does the same in either direction: `enable_dma` on a
  function whose Bus Master Enable is hard-wired 0, and `disable_dma` on one
  that holds it at 1.

These two are false refusals: fail-safe, but the device is lost until
reboot.

* `refuse` records bus mastering off without reading it back. On a function
  whose bit is fixed at 1, the node is refused while it still masters,
  against `L.device.25`'s "have its bus mastering turned off", and every
  later `verify_config` finds it again.

How severe this is depends on whether such a node can reach a driver.

*Closes when* `mint` and `set_bus_master` record what reads back, and a bit
that does not take is said aloud rather than refused. `refuse` must read Bus
Master Enable back and, if it is still on, say that the node is refused but
not contained, keeping it refused under its IOMMU domain where it has one.
The requirement is split if the last case needs a claim of its own. The fix
needs a control for a hard-wired bit (W7's probe mapping masking it, or the
patched QEMU's wmask on edu) and a hardware row. BACKLOG holds the row.

### F-82 — the most drivers an image may carry was stated nowhere and found only at boot
*State: open, Minor.*

**Found 2026-10-17, open** (found by the n150 session bisecting a red
`test-nvrm`, numbered by the certification consultant, ledger 2026-10-17
line 2247, Q2; pre-existing since `MAX_DRIVERS` 16 was chosen, made live by
ee2d5bf0f on 2026-10-15).

**Minor**, verification; the certified item (`discovery/devmgr.rs`) and the
devmgr protocol it links (`ferrix-devmgr-proto`); all architectures.

*Was.* The core's DEVICES writer (`write_devices`) names every driver in
`/lib/drivers` in its first message, at most `MAX_DRIVERS`, then 16. That
capacity was in no requirement or document, and only the kernel refused an
image over it, at stage 10, with FX-1006 ("more drivers than one DEVICES
message names"). The kernel failed closed, as it should: FX-1006 is not the
defect. ee2d5bf0f (ahci) brought the tree's drivers to 15; `test-nvrm` adds
`nvrm` and `nvrm-test`, so its image carried 17 and every boot of it stopped
there. `test-nvrm` runs in no row set a landing or the batch run uses, so
`main` sat red from ee2d5bf0f until this fix with no landing seeing it, and
the VT-d review's condition (9) (ledger line 2174), which rests on it, had no
green run.

*Fix so far* (branch `fx1006`; the capacity half). `MAX_DRIVERS` is 32: the
first message's job and images leave 15 devices in its 64 handles, the rest
going in the later messages the kernel already sends; a host test holds that
a full directory leaves room for a device. `xtask` refuses to build an image
whose `lib/drivers` holds more than `MAX_DRIVERS`, naming FX-1006, with a unit
test; that is the build's early copy of the kernel's refusal, which stays the
enforcement (`docs/DEVMGR.md` §2). The buffer the limit sizes is argued in
[MEMORY-AND-TIMING.md](MEMORY-AND-TIMING.md) §1.1 and held by a const
assertion in `devmgr.rs`.

*Evidence* (gate.sh logs in `~/.local/share/ferrix/logs/queue/`):
`fx1006-main-test-nvrm` on main 95e49aaff (tree d86a7b250): `run: FAILED`,
"FERRIX-PANIC stage 10 devmgr self-check failed: more drivers than one
DEVICES message names"; `fx1006-test-nvrm` on 08194da68 (tree a11969bd6):
`run: PASSED [x86_64:kvm]`, all three boots; the control
`fx1006-control-max16b` on 08194da68, `MAX_DRIVERS` set back to 16:
"control: FIRED (host): xtask: this image carries 17 drivers in lib/drivers,
more than the 16 one DEVICES message names (ferrix_devmgr_proto::MAX_DRIVERS):
the kernel would stop at stage 10 with FX-1006".

*Still open: detection.* It closes when `check` holds every image `xtask`
builds -- each `test-*` image's driver set, `test-nvrm`'s and
`test-restart --update`'s included -- to `MAX_DRIVERS` without booting it, or
when the product owner puts `test-nvrm` in a regular row set. The first costs
no gate time and is preferred. BACKLOG holds the row.

### F-84 — RFDS was not modelled, and an affected part read as covered
*State: open, Major.*

**Found 2026-10-17, open** (found by the N150 session's stalls report,
`STALLS.md` item 5, from the box's Linux capture
`~/.local/share/ferrix/n150-linux/box-2026-10-16/`; confirmed and numbered
by its certification consultant, ledger 2026-10-17 line 2294; pre-existing
since F-31's x86-64 table).

**Major**, safety and security analysis; the certified item
(`arch/x86_64/speculation.rs`, `syscall.rs`, `trap.rs`); x86-64 Intel Atom
cores.

*Was.* `IA32_ARCH_CAPABILITIES` was read, but `RFDS_NO` (bit 27) and
`RFDS_CLEAR` (bit 28) were not decoded, and `VERW` on the way out ran for
MDS alone. The N150's Gracemont (family 6, model 0xbe) says `MDS_NO`, so
nothing cleared the register file on a return to ring 3, and a program could
sample values the kernel or another program left there (CVE-2023-28746,
Intel SA-00898). The exposure line named only the hazards the plan modelled,
so it read "covered" on the customer's own machine, where AoU-11 makes it
the integrator's acceptance test.

*Fix* (branch `rfds-bhi`, `L.x86_64.179`, `L.x86_64.181`). `rfds` decides as
Linux 6.18.54's `vulnerable_to_rfds` does and fails closed where Linux is
open: an Intel model neither of its tables names, and any Intel guest, is
affected unless it says `RFDS_NO`. An affected part saying `RFDS_CLEAR`
gets the `VERW` MDS already had on every return to ring 3 (`SYSRET`, `IRET`
and the paranoid restore); one without is reported "RFDS NOT covered:
microcode without RFDS_CLEAR (AoU-11)". MDS, RFDS and BHI are named on the
first exposure line, and every other hazard on Linux's list on a second
(SPECULATION.md §3).

*Checked by the build.* Every boot's stage 7 check (`rfds_decisions`)
decides the described processors `L.x86_64.179`'s criterion names; the gate.sh controls with the plan's RFDS
arm removed and with the unknown model answered not affected both FIRED
(the review request lists the logs and hashes).

*Still open: the hardware.* It closes on a checks-on boot of the N150 on
the landing image showing "VERW on exit", "RFDS covered (VERW on exit,
RFDS_CLEAR)" and the defences read back on 4 processors, the pstore log
tied to the hash (`docs/BACKLOG.md` holds the row); the ledger's
consultant decides.

### F-85 — BHI was not modelled, and eIBRS was taken for the whole of Spectre v2
*State: open, Major.*

**Found 2026-10-17, open** (found and numbered with F-84, ledger 2026-10-17
line 2294; pre-existing since F-31's x86-64 table).

**Major**, safety and security analysis; the certified item
(`arch/x86_64/speculation.rs`, `syscall.rs`, `trap.rs`); x86-64 Intel parts
with eIBRS, and Intel guests.

*Was.* Neither `BHI_NO` (bit 20) nor `BHI_CTRL` (`CPUID.(7,2):EDX[4]`) was
read, and no entry from ring 3 cleared the branch history. On a part with
eIBRS a program's branch history can still steer the kernel's indirect
branches (CVE-2024-2201), yet the line read "Spectre v2 into ring 0
covered", on the N150 too, which has no `BHI_CTRL`.

*Fix* (branch `rfds-bhi`, `L.x86_64.180`). `bhi` decides as Linux 6.18.54's
`cpu_set_bug_bits` does: every part but AMD's and Hygon's with eIBRS or
under a hypervisor, `BHI_NO` notwithstanding. Where `BHI_CTRL` is offered
the plan sets `BHI_DIS_S` in `IA32_SPEC_CTRL`, read back with its other
bits; elsewhere `ferrix_clear_bhb`, Linux's `clear_bhb_loop` at its counts,
runs on every entry from ring 3 before any indirect branch: `SYSCALL`
through an `LSTAR` pointed at the entry that calls it and read back on
every processor, traps and interrupts behind the SWAPGS fence, NMIs and
machine checks behind a fence of their own.

*Checked by the build.* `bhi_decisions` decides the described processors
`L.x86_64.180`'s criterion names on every boot, every boot runs the loop once and reads `LSTAR`; the control
with the plan's loop arm removed FIRED; an Intel model under TCG (Snowridge)
planned the loop and passed every stage with it on every entry.

*Still open: the hardware.* It closes with F-84's N150 boot showing "BHB
loop on entry" and "BHI covered (BHB loop on entry)" (no `BHI_CTRL` there;
`BHI_DIS_S`'s write is evidence only on a part that has it).

### F-86 — at memory.max a fault the limit refused ends the program with SIGSEGV
*State: open, Major.*

**Found 2026-10-17, open** (found by the n150 extract session with
`test-btrfs-pressure`'s memory.max boot, numbered by the certification
consultant, ledger 2026-10-17 line 2314; pre-existing).

**Major**, the certified item (`object::oom`, `user::space`). With three
writers and two readers in a cgroup at `memory.max` (half of a 768 MiB
machine), a busybox `truncate` or `dd` ended with status 139, `SIGSEGV`,
while the job held hundreds of megabytes of clean cache, and
`memory.events` read `oom 0 oom_kill 0`. The program was neither given its
page after a reclaim nor OOM-killed, against H.QUOTA.12. It was seen on
main f16c98ae7 and with the btrfs-pressure fix alike, in bare xtask
transcripts (`~/.local/share/ferrix/n150-linux/pressure-gate/` run9, run8
and run11) that are the record's narrative, not cited evidence.

*Closes when* the `FERRIX_PRESSURE_BOOTS=cgroup` boot of
`test-btrfs-pressure` passes under `gate.sh` with no step ended by a
signal, and a control restoring the defect fires. BACKLOG holds the row.

### F-87 — a kernel charge at memory.max is refused without a reclaim
*State: open, Major.*

**Found 2026-10-17, open** (the same session and ledger line;
pre-existing).

**Major**, the certified item (`object::quota`, the kernel heap's charge).
In the same boot a writer's `dd` was refused its own buffer ("dd: out of
memory") while its job held hundreds of megabytes of clean cache: a charge
of kernel memory to a job at its `memory.max` -- an anonymous mapping's
object -- is refused `ENOMEM` at once, where H.QUOTA.12 says a charge the
limit refuses shall first take back the job's clean file cache. A fault and
a page-cache write or fill reclaim first; a kernel charge does not. The
evidence is weak: only the gate script's "refused memory of its own
(ENOMEM) n times" notes, which do not name the refused call.

*Closes when* the cgroup boot passes under `gate.sh` with no such note, the
refused call named, and a control that fires. BACKLOG holds the row.

### F-88 — at memory.max a writer can stop for good
*State: open, Major.*

**Found 2026-10-17, open** (the same session and ledger line).

**Major**, the certified item (the job path of reclaim). With the
btrfs-pressure fix, in the memory.max boot, one writer stopped making
progress for good: 5365 MiB on `/data` through seven minutes of the
script's heartbeats, the rest of the machine answering. On main the writers
die of the floor's `ENOSPC` before they get there, so whether main has it
is not known; the fix does not touch the job path. The cause is unknown: a
liveness defect.

*Closes when* the cgroup boot passes under `gate.sh`, with the cause found
and a control that fires. BACKLOG holds the row.

### F-89 — the N150 stopped answering while the launcher deleted 17.5 GB
*State: open, Major.*

**Found 2026-10-17, open** (the n150 extract session, numbered by the
certification consultant, ledger 2026-10-17 line 2314).

**Major** until the box shows otherwise; whether the certified item is at
fault is not known. Twice on the customer's Intel N150 the box stopped
answering after GRYPHLINK's 7-Zip failed with "Disk full" and the launcher
deleted what it had unpacked (17.5 GB the second time): load 12 to 22,
ping from 25 ms to a second, then nothing, and before it went `top` showed
every user task on one processor. Both times it needed a power cycle. It
was not reproduced in QEMU: `test-btrfs-pressure` deletes 7.5 GiB in 1 to
6 s with its 100 ms probe at most 42 cs late, starved or not. It may share
a cause with the floor's `ENOSPC` (`docs/BTRFS-PRESSURE.md`), which the
delete followed; if the box run passes, that is the first thing to argue,
not a reason to skip the capture.

*Closes when* the BACKLOG row's box run of the landing image deletes a
17.5 GB tree with the box answering, and the old hang is either tied to the
floor or given a fix of its own.

### F-95 — one program's lock waits kept every processor from every other program
*State: open, Major.*

**Found 2026-10-24, open** (the os22-takeover PO's N150 run E, numbered by
the certification consultant, ledger 2026-10-24 line 3822; design review
`docs/PREEMPTIBLE-WAITS.md`, ledger line 3950).

**Major.** On the customer's Intel N150, Endfield starting and loading its
map, 10 ms sleepers pinned to each core woke 0.9 s late in the same second
and an unpinned one 3.18 s late; the power driver's loop ran 2.85 s late
and hyprix drew no frame for 6 s, while plain system calls stayed fast.
Reproduced without the game under KVM with four processors
(`cargo xtask test-stall`, and the I1 diagnosis of the design's §1): with
a multi-threaded process faulting, mapping or forking, every processor
waits for that process's address-space lock, a VMO's lock or the
shootdown turn with its preemption count raised, makes no scheduling
decision, and wakes none of its sleepers; Linux 7.0 in the same shape
stays at 3-98 ms. A forking 1 GiB process kept three processors off for
128 to 190 s. Bears on temporal freedom from interference (ISO 26262-6
Annex D, IEC 61508-3 7.4.2.8-9), FM-8 and MEMORY-AND-TIMING §2.2's
"preemptible kernel". F-89's box hang may share the cause; that is not
shown.

**What the second landing closed** (2026-10-24, L.sched.95): the dead are
freed while no processor is idle. They were freed only by idle tasks, so
under the saturating load they piled up, and the object mapper lists every
fork and exit walks under a spin lock grew with them; that, more than the
lock waits, was the multi-second stall `test-stall`'s forkbig phase shows
(every canary late together by 1.4-6.4 s on develop in `row-dev1` and
`row-dev2`, and by 12.6 s with the lock waits made preemptible, gate run
`swl-stall-3` on 36cabb0e2). With this fix and every lock on its ticket
(gate run `f95r-stall` on de7ff1f5c) all canaries but one were within
333 ms -- but the unpinned one waited 4.1 s, and bigunmap's canaries 260 ms
together, both still open: an unpinned task left waiting is the box's own
signature too (3.18 s in run E). The lock waits
themselves (`docs/PREEMPTIBLE-WAITS.md` §3 A) are measured again against
this before anything of them lands.

*Closes when* `test-stall` asserts every phase, fails on develop and passes
with the fix, its controls k1 and k3 read FIRED, MEMORY-AND-TIMING states
the wake-to-run and per-operation hold bounds with FM-8 and AoU-4 checked
against them, and a box run of the landing hash goes into a BACKLOG
hardware row with the canary figures (the consultant's (I4) and (23)).

### F-61 — every display driver can read the pixels of every card buffer
*State: open, Moderate.*

**Found 2026-10-03, open** (found by the certification consultant at the
review of NVIDIA's N6a, ledger 310, on branch `nvidia-n2`; pre-existing since
the display core landed, not introduced by N6a).

**Moderate.** `docs/DISPLAY.md` §2.1 promised that a display driver "can
neither write nor see the pixels": the core hands it each buffer's VMO with
an ATTACH (displayctl v9, 2026-10-17; one card VMO at READY before) with
`CARD_VMO_RIGHTS`, `READ | TRANSFER`, never `WRITE` or `MAP`, for it to pin
read-only. But `vmo_read` (`vmo_copy` in `src/kernel/core/syscall/native.rs`)
needs only `READ`, and refuses only a coherent VMO; a buffer's VMO is made by
`Vmo::new_anonymous` and becomes coherent only after a `PIN_COHERENT` pin,
which no display driver makes on x86-64. So on x86-64 every display driver --
virtio-gpu's, the STM32 LTDC's, and a compromised one -- can read every
client's buffers through `vmo_read`, the lock screen's among them. It writes
none and reaches no other memory.

N6a's copying driver (displayctl v8's `copies` flag, `Refusal::Copies`) maps
each buffer read-only by design; that exposure is recorded in
VULNERABILITY-ANALYSIS V-10, not here. This finding is the one no driver was
meant to have.

*To close:* an authority to pin a VMO without reading it -- `READ` split, or
each buffer's VMO handed with a pin-only right `vmo_read` refuses -- with a
self-check that a display driver's `vmo_read` of a buffer is refused and a
gate.sh control that removes the refusal; DISPLAY.md §2.1 then restated as
"no driver writes the pixels; only a copying driver the kernel qualifies maps
them" (ledger 310, C10).

### F-71 — the paranoid entries' conditional `swapgs` is not fenced
*State: open, Minor.*

**Found 2026-10-10, open** (found by wine-m1's certification consultant
re-reading the entries for `arch_prctl(ARCH_SET_GS)`; ledger 2026-10-10
line 668, W5; pre-existing since the paranoid entries).

**Minor**, the certified item, x86-64. The NMI, `#DB` and `#MC` entries
decide whether to `swapgs` by reading `GS_BASE` and branching on its sign
(`ferrix_paranoid_common`, `arch/x86_64/trap.rs`). Neither way out of
that branch has an `lfence`. The ordinary interrupt stub, which decides
from the saved `CS`, has one after its conditional `swapgs`, and
`SPECULATION.md` §3 said "`lfence` after the conditional `swapgs` on
interrupt entry" of both. A processor that mispredicts the branch runs
the handler's first `GS`-relative loads, speculatively, with the base it
should have swapped away: the SWAPGS variant of Spectre v1
(CVE-2019-1125).

*What bounds it.* The base a mispredicted entry reads through is a
program's: zero or a 32-bit descriptor base until 2026-10-10, and since
`arch_prctl(ARCH_SET_GS)` any user-half address the program chose, never
a kernel one (L.x86_64.60, L.x86_64.172). With SMAP the speculative load
of a user page from ring 0 does not return its data on the processors
that honour SMAP speculatively; on a part without SMAP nothing bounds it.
A program cannot raise an NMI or a machine check, but it raises `#DB`
from ring 3 at will, with the trap flag or `int1`. That entry does not
reach the sign branch: a `#DB` from ring 3 leaves the IST stack for the
ordinary path, and gets there through two conditional branches of its
own, the test of the saved `CS` and the test of the vector ahead of the
count of the stack's occupants, to a `swapgs` (label 4 of
`ferrix_paranoid_common`) with no fence after either. So the program has
a lever it can pull as often as it likes, on a path with the same gap.

*Widened 2026-10-17* (rfds-bhi, consultant ledger 2026-10-17 line 2305,
Q5): `ferrix_paranoid_common` has **two** unfenced branches ahead of
`ferrix_paranoid_entry`, not one: the ring test of the saved `CS`
(`testb $3, 144(%rsp); jz 1f`) and the `GS_BASE` sign test. Since F-85's
fix the ring test also decides whether an NMI or machine check from ring 3
runs the branch-history loop (`ferrix_clear_bhb`, behind its own fenced
test of the BHI plan). Mispredicted to ring 0, that branch skips the loop
and its fence and runs `ferrix_paranoid_entry` speculatively with the
program's branch history, until the frame load resolves (store-forwarded,
a short window). Still **Minor**.

*Closes when* both branches of `ferrix_paranoid_common`, the `CS` ring
test and the `GS_BASE` sign test, are fenced on both ways out before
`ferrix_paranoid_entry`, and the ring-3 `#DB`'s way to its `swapgs` is
fenced too, with
the same evidence the ordinary stub's fence has (`SPECULATION.md` §3 and
the `speculation` self-check's line), and the §3 row is restored. Until
then the row says what is built. `docs/BACKLOG.md` has the row.

### F-72 — a seccomp `TSYNC` holds the thread-list lock for time that grows with the thread count
*State: open, Moderate.*

**Found 2026-10-14, open** (reserved by the certification consultant's
review of seccomp S4 to S6, ledger line 702; filed by s13f-seccomp under
that review's follow-up, ledger line 963, condition 2).

**Moderate**, load ring, every architecture; introduced by the landing
of seccomp S4 to S6 (S5, `TSYNC`, written 2026-10-01 and unlanded until
then). `seccomp(SECCOMP_SET_MODE_FILTER,
SECCOMP_FILTER_FLAG_TSYNC)` confirms and changes every thread of the
process in two holds of its thread-list lock, a `PreemptSpinLock`
(`docs/SECCOMP.md` §3.7). Each hold does a constant amount per thread, so
a hold lasts the thread count times that. Measured on 816efdf58 among 16
threads (`s13fs-*-4`), timing the closures run under the lock and so
leaving out the listing of the threads, lower bounds of each hold: 88 ns a thread on x86-64 under KVM, 55.8 us and
42.4 us on AArch64 and ARMv7-A under TCG; for 512 threads 45 us, 28.6 ms
and 21.7 ms, and for `PID_MAX` (32,768) 2.9 ms, 1.83 s and 1.39 s
(`MEMORY-AND-TIMING.md` §2.2b). While it lasts, preemption is off on the
caller's processor, and anyone else who takes the lock spins with
preemption off on theirs: the process's own threads, and other processes
that signal it, list `/proc/<pid>/task` or `cgroup.threads`, or name its
threads through a pid namespace. A program that makes many threads can so
hold a processor, and make another process's processor spin, for longer
than the 10 ms the consultant set as the line for a hold. No figure on Arm
hardware exists; the emulated ones carry TCG's cost and the gate host's
load.

*Closes when:* a hold is bounded independently of the thread count --
for instance step 3 confirming and changing in batches that drop the lock
between them, with a thread made or changed between batches caught as the
rounds already catch one -- or the time claim states a per-thread bound
and a thread-count bound a deployment sets (`pids.max`), and the boot line
measures it. BACKLOG row: "Seccomp, S5: F-72".

### F-139 — under personality=user a seccomp-filtered process's native-range calls run without its filter being asked
*State: open, Moderate.*

**Moderate**, opened 2026-12-09 (agent d08b, from reading; confirmed a
finding at the certification review, ledger 11295 G3). Scope: every build
with `personality=user`, which `fast` and `max` set; `present` and
`desktop` ask the filter at every entry and are not touched. No row shows
it: `test-seccomp` has no native-range case.

What was read. Under `personality=kernel` every system call entry asks
`trap::filter_system_call` first, a native-range number included
(SECCOMP.md §3.3, SR2, SR3: "every entry is filtered"). Under
`personality=user` the filter lives in linuxd and is asked only at a
restricted exit (`lift/core/restricted.rs`, `call_with_context`). K1
answers a native-range number whose row in `nr::from_restricted` is
`Answered` without leaving restricted mode (`arch/x86_64/restricted.rs`,
`arch/aarch64/restricted.rs`). So a seccomp-filtered Linux process's
native calls are never shown to its filter: `CHANNEL_CREATE`,
`PORT_CREATE`, `VMO_CREATE`, `VMO_MAP` and the rest of the `Answered` rows
run on the program's private table whatever the filter says. A sandbox
that denies everything but `read`, `write` and `exit` still makes them.
What the calls can reach is bounded by the program's private table and
its job's limits (MICROKERNEL.md §2.4), so no way out of the partition was
read in it; it is a filter not obeyed, which SECCOMP.md's wording for the
Security Target does not allow for. Syscall User Dispatch had the same
hole and has K1's remedy, `ENTER_ALL_CALLS_EXIT`: linuxd's half landed in
5db661c9f (ledger 11295), and a native number a dispatch lets through
answers `ENOSYS` there, failing closed. The same answer for a filter
would make every allowed native call of every filtered process `ENOSYS`.
The design note for a remedy, a one-shot `ENTER_ANSWER_CALL`, is in
`~/.local/share/ferrix/mk-handover/d08b/DESIGN-native-calls-under-a-filter.md`;
who owns it is the customer's to say (ledger 11295).

*Closes when:* under `personality=user` a filtered process's native-range
call is shown to its filter (and to Syscall User Dispatch) before it runs
and the verdict is obeyed; a call let through is answered as the kernel's
table would answer it, or refused by a decision recorded in SECCOMP.md;
and `test-seccomp` has a native-range case under `personality=user`, with
a control. BACKLOG row: "A native-range number that a filter or Syscall
User Dispatch lets through, under `personality=user`".

### F-143 — under max's configuration btrfsd's memory ends nine gate rows
*State: open, Moderate.*

**Moderate**, opened 2026-12-09 (agent d08b; ledger 11295 G1). Scope:
every build with `fs=server`, the file server `btrfsd` holding the root
volume; `max.toml` sets `personality = "user"` and `fs = "server"`, so it
is the configuration of the profile that carries SC 4 and DO-178C level
A's objectives as its target. Ledger 7166 P.3 and 6933 BF.3 hold the
causes as a BACKLOG row ("fs=server's btrfsd keeps a written file's pages
until forgotten, and nothing protects it from the OOM killer"); this entry
is the register's.

What was seen, through `gate.sh` on develop e29336d25, x86-64 KVM,
`--personality user --set fs=server` (FLIP.md, "The gate table under
`--personality user --set fs=server`, one hash"). On machines of 376 to
386 MiB the kernel kills btrfsd for memory while the system is unpacked
or committed onto the root volume ("oom pid 26 killed, 46825 pages
resident, for a fault with the machine out of memory", then "/ stays in
memory", "btrfsd stays down: no restart left"): `test-nvme`,
`test-disk-offline`, `test-restart --boot blk`, `test-clipboard`
(`d08b-s4-nvme`, `-disk-offline`, `-restart-blk`, `d08b-s1-clipboard`).
On machines of 6 and 8 GiB btrfsd's heap answers no and an allocation
that cannot fail aborts it ("[26] panic at .../alloc.rs:665: memory
allocation of 4096 bytes failed", "btrfsd ended: ... value: 101"; whether
its own 512 MiB bound or a refused VMO was not read): `test-wine`,
`test-wine-sync`, `test-wine-socket`, `test-dxvk`, `test-selfhost`
(`d08b-s4-wine`, `-wine-sync`, `-wine-socket`, `-dxvk`, `-selfhost`).
Its death takes `/` and `/data` until reboot (`restarts = 0`). Six of the
nine are rows M5-LIFT §12 had held as passing under `personality=user`
with `fs=lift`. `test-nvme` under `--personality user` alone, `fs=lift`,
PASSED (`d08b-s4c-nvme-nofs`).

**Progress, not a closing (2026-12-09, agent d10m, branch
`d10m/max-memory` dbb0ac585).** btrfsd now gives its files' clean pages
and clean tree nodes back once its heap passes a mark (BTRFSD.md,
"Departures"; BACKLOG's row of 7166 P.3, its first remedy). The nine rows
again, as d08b ran them (`d10m-f143-*`): none ends at btrfsd's memory, no
kill and no abort, each with its passes' lines. `test-restart --boot blk`,
`test-wine-sync`, `test-wine-socket` and `test-dxvk` PASSED. Five FAILED
past it, read from their logs: `test-nvme`, one of the two killed drivers
not started again; `test-disk-offline`, no `offline` within 75 s of the
stall; `test-clipboard`, a VT-d fault from 00:09.0 the kernel did not
provoke; `test-wine`, its 32-bit `cmd` (the Endfield effort's D4);
`test-selfhost`, the volume's rustc 1.97.1 under a tree that asks 1.99.
Still owed for the closing: BF.3's allocations that cannot fail, and the
control that starves btrfsd and is answered without an abort.

*Closes when:* btrfsd under `fs=server` is neither killed nor aborts in
those nine rows; the allocations that cannot fail (6933 BF.3) are gone,
so an allocation refused is answered `ENOMEM` on its path; and the rows
PASS on one hash, with a control that starves btrfsd and is answered
without an abort.

### F-109 — the machine-wide kill is made while clean cache is left
*State: closed.*

**Reserved 2026-11-11 (ledger 8613), Major; filed 2026-12-31, Moderate for what was
left (ledger 12880). Ledger 12914 had ended it on 2027-01-01, too early; closed 2027-01-02.** On the N150 box, 2026-11-11 01:31, the kernel
killed Endfield (pid 5519, 1,520,765 pages) for its heap with about 5.7 GB of
clean file cache to give back. H.QUOTA.22's kill is for a machine with no room
left; three places asked for it, or refused, with room to be had.

**(a) A reservation's growth, answered on 2027-01-02.** `mm::reservation_grow` made eight
reclaims, whoever took what they gave, and then only killed. In
test-btrfs-stress it had the disks' five drivers killed in a second. Since
3cdf9eb88 a growth reclaims on and kills once a reclaim falls short (L.mm.146,
ledger 12876, 12878). Most likely the box's kill was this one.

*It was not answered, and the finding was closed too early.* On the N150 with
b43ab1819, 2027-01-01, four writers took 1.3 GB a second into a memory filesystem
beside Endfield, and the kernel killed the game for a growth of btrfs's with 2.9 GB of
clean cache left. 128 rounds are soon made, and in each the programs took what the
reclaim gave at the very free count the growth was short of: how many rounds there
are says nothing of the cache. `test-btrfs-pressure`'s burst boot makes it in every
round, three kills beside up to 2.3 GB. So while a growth waits, the frames it adds are
kept from programs as the promise is (`mm::reservation::Waiting`; L.mm.77, L.mm.146):
what a reclaim gives is the growth's.

**(b) A fault and a refused pin, answered.** `oom::machine_want` and
`oom::reclaim_for` asked for what the free count lacked of the watermark, where
a program's frame is refused at the watermark and the reservations' promise. A
fault more than 512 frames under that floor used up its 16 reclaims and killed;
up to nine were measured, beside 354 to 620 MiB of cache, and no such kill was
seen. Both count to `mm::program_floor` now (L.mm.82).

**(c) The kernel's heap, answered on 2027-01-01.** It did not kill where it should, beside a promise larger than the watermark, with
no cache left either. It asks under `mm::program_floor` now, and the kill chooses
only a process whose end gives the heap frames (F-163 (a); L.mm.138, L.object.102).
And it killed after eight reclaims that each gave all they were asked for, and after
one that gave nothing beside another task's under way, which holds a writable btrfs
file's pages still: by reading, neither seen. `mm::heap_or_reclaim` goes on for 128
rounds while a reclaim gives all, for a second at the most, and where one gives
nothing it waits for another's (`cache::another_reclaims`), as a fault, a growth and
a page of the cache do (L.mm.136, L.mm.146, L.object.102). Stage 5's
`no_kill_while_cache_comes_back` makes both, with a process to end; its controls are
the rounds bounded at eight, and no wait for another's. The kill of 2026-11-11 itself
was never traced: (a) is its likely cause. Nor was that of 2027-01-01 on the box itself: it
was made again in QEMU, and went away with (a)'s cure.

**Shown on the machine it came from, 2027-01-02, with 4c3fc7734.** Endfield in its world,
the test that had it ended the day before with 2.9 GB of clean cache left (b43ab1819) once, and
a like one four times: 5.9 GB taken by four writers in five to seven seconds, out of 3.8 to
4.2 GB of clean cache and 2.0 to 2.5 GB free, until 265 to 275 MB stayed available, and held.
Nothing was ended, and the game ran on at 28.0 frames a second as before. Three more rounds are
not counted: they began with half a gigabyte of cache, their readers having failed. No line
shows that a growth was refused and waited there, since the test makes no names on btrfs: the
box shows the kill gone under the same load, and the burst boot, which forces the growths,
shows why. For `test-btrfs-pressure`'s burst boot, whose ten
writers also take memory by faults, found no kill beside clean cache in sixteen rounds, for
the heap or for a fault (ledger 12926, 12928): a fault still makes 16 reclaims, whoever takes what
they give, and the boot is in the gate to say so if that is ever too few. A kill that is due
is still made: with the game gone a program that asked for 17 GB was ended at 14.9 GB, alone.

### F-168 — the stack check followed no `dyn` call, and a file's fault is deeper than any line it reads
*State: closed.*

**Major until assessed, found and closed 2026-12-30** by the reviews of F-167 and of its
answer (ledger 12868, 12871, 12874). Bears on FM-9, a kernel stack's overflow; H.FAIL.15
is what catches one. `check-stack-depth` calls itself a
lower bound, but its row was read as the margin, and two paths behind a `dyn`
call were in no line.

**(a) A reclaim's.** An allocation the heap refuses asks for a
reclaim wherever it stands, and the pages go back through `dyn Filler` and
`dyn PageSource`. Followed, three lines on x86-64, two on AArch64 and one on
ARMv7-A kept less than the 4,096 bytes asked, 1,104 on x86-64 at the least; none
passed its stack. The calls are named in the tool now, `Vmo::retire_runs` is
trimmed, and x86-64 has six pages.

**(b) A fault's on a file's page.** `Vmo::fill_for_fault` calls `dyn Filler::fill`,
which reads the volume on the faulting task's stack; on a writable btrfs
`Shared::with` first deleted the orphans dropped inodes queued, and
`Shared::lock` read an aborted volume again. By hand, on x86-64's debug image
less the trim of (a), of 24,576 bytes:

| | A program's own fault | A signal's frame written to a file-mapped stack |
|---|---:|---:|
| neither an orphan nor a reload | 18,608 | 21,192 |
| with orphans to delete | 20,736 | 23,320 |
| with an aborted volume to read again | 23,688 | 26,272, over by 1,696 |

That count ended at the volume's `dyn BlockDevice`. Followed below it, a disk's read
asks the heap three times where a reclaim could begin (the ids of a read's requests, the list
of the jobs it is charged to, a misaligned read's buffer) and the read-only mount's node cache a
fourth, all of them deeper than what the table counts. That all of it stood
at once was not shown, nor that a program could drive it there. An overflow meets
the guard page and stops the machine; it corrupts nothing.

*Fixed.* A page-in only reads (L.btrfs.154, L.btrfs.155): the next other operation deletes the
orphans, what aborts a transaction reloads the volume before it lets it go, and a reload
short of memory is tried again by the next other use or by the disks' committer, which a
mount wakes. The disk's read asks the heap for nothing a reclaim would have to find: the
ids stand on the stack, sixteen requests at a time, the jobs are walked and not listed, the
buffer and the node cache take what the heap has as it stands. The block queue's joined
requests are put in order without `core`'s sort, which recurses (F-112).
`check-stack-depth` follows the fill, the read and the disk (`HIDDEN_CALLS`), reads what runs
under a spin lock or in a reserved section without the reclaim that cannot begin there
(`AS_IT_STANDS`, each with its reason), and has a line for a program's own fault. The least
left of any line is 5,336 bytes of 24,576 on x86-64, 4,176 of 24,576 on AArch64 and 4,464 of
20,480 on ARMv7-A. Control: the page-in taking the volume as every other operation does fails
the row.

### F-169 — a file a rename replaced was never deleted, and enough of them kept the volume from mounting
*State: closed.*

**Major, found and closed 2027-01-01** on the N150 (ledger 12889). Bears on FM-11, a volume
that no longer mounts. After ordinary use the box came up with `/` in memory and no
`/data`; `btrfs check` found nothing wrong with the disk, and the image before failed on it
too. Older than both halves' requirements: the rename is of 2026-09-21.

**(a) The leak.** A rename over a file took its name and told nobody: its object did not
learn that it had none left, so its drop queued nothing, and with no object nothing deleted
it. Each replaced file kept its inode, its bytes and its orphan item until the next writable
mount. A program that replaces a state file twice a second left 264,333 in a day and a half.
Besides, a file whose deletion was refused once, for memory or for room, was dropped from the
list with every one behind it.

**(b) The mount.** An open for writing listed the orphans in one piece of heap. The kernel's
heap gives no piece above 4 MiB, so past 65,536 of them it answered `ENOMEM`, whatever memory
was free, and the kernel said that the volume was not one it can mount.

*Fixed.* What a rename replaces is let go as what an unlink removes is, and a refused deletion
is tried again and fails nobody (L.btrfs.156). An open takes the orphans one at a time, at most
1024 in a transaction (L.btrfs.157). Running out of memory in a mount is said as that. Controls:
the rename without it, the list that gives up what was refused, the refusal answered to the
caller, and one transaction for all of them each fail their test.

### F-170 — a slow first partition gave its place on the wire to another
*State: closed.*

**Major, found and closed 2027-01-02** by reading, in the design review of `NATIVE-BASE.md`
(ledger 12919); never seen to happen. Scope: `netd`, which is QM, on a machine with more than one
Linux partition. Bears on the rule that the outside sees one machine (`docs/microkernel/M8.md`
§2, N.2).

`netd` asks each partition for its port in turn, and waits at most 10 s for each answer. It kept the
rings of those that answered in a list, and took a ring's place in that list for its port's
number. Place 0 is the uplink, the one port that meets the wire. So where the first partition
was slow or hung and a further one answered, the further one stood in its place: it was given
the wire's frames for the machine, and what it sent with the wire's MAC as its source went out.
A further partition has no such port, and was meant to reach neither.

*Fixed.* Each ring is kept under its port's number (`ferrix-netswitch`'s `Ports`), and a port
that nobody answered for stays empty. `a_silent_first_partition_leaves_its_place_empty` has two
further partitions answer and the first not; with the place counted among those that
answered, as it was, it fails on "the machine's frame" (`gate.sh control`, `nps2-ctl`: FIRED).

*What remains*, and crosses no partition: a port that stays silent is not asked again in that
`netd`'s life, so the machine then has no network; and the first partition's late answer for
one of its two ports can be taken for the other's. Both are `netd`'s next change to cure
(ledger 12919, B1.2). *Note of the same day:* cured. Nothing is waited for in a turn, a partition
is asked for one port at a time, and its answer is taken whenever it comes.

### F-171 — one partition or one service could end the machine's network for good
*State: closed.*

**Major, found and closed 2027-01-02** by reading, in the code review of `NATIVE-BASE.md`'s B1
(ledger 12922); never seen to happen, and not shown in a boot. Scope: `netd`, which is QM, on any
machine with one, as long as it has existed. Bears on N.4 (`docs/microkernel/M8.md`), that what one
side costs the others is bounded.

A partition or a unit gives `netd` the slots it wants filled, on its ring. `netd` kept them in a
list that grew, and nothing in the ring ties what is given to what was given back. So a side that
gives the same slot for ever made the list grow until an allocation failed, which ends `netd`.
`devmgr` starts it again three times in the machine's life; after the fourth end there is no
network for anyone.

*Fixed.* The list is `ferrix-netswitch`'s `Slots`, which holds no more than the ring has entries,
and no slot the ring does not have: what a side that keeps to the ring can have given.
`slots_given_for_ever_are_kept_to_the_rings_number` gives one 100,000 times; without the bound
it fails (`gate.sh control`, `nrd-slots-ctl`: FIRED).

*What remains*: three ends of `netd` from any cause still take the network for the machine's life.

### F-172 — a boot could run with a timer measured several times too fast
*State: closed.*

**Major, found and closed 2027-01-02** from the log of one failed boot (fl-116). Scope: the
certified item, x86-64 alone, on every profile, for as long as it has had an APIC timer. Bears on
H.SCHED.5: every deadline, a budget's and a partition window's included, is this rate times
something.

`apic::calibrate` let the timer run for 10 ms of the counter and took its count for 10 ms', but
read it once it had *found* 10 ms over. A processor that stops between the two -- a virtual one
its host does not run, or any in firmware's management mode -- reads more, and the timer was
taken for that much faster than it is. Every one-shot then came late by as much, for the whole
of that boot, and nothing said so: stage 3's rate of ticks is a schedule, in which a slow timer
makes each late and none fewer. Of 13,943 rates in nazuna's `logs/queue/*.log`
since 2026-11-01, the serial copies left out, 169 are over 63.5 MHz where 62.5 is right, one in
eighty, 114 of them by a tenth or more, the worst 228. In fl-116's boot it was 76.5,
and a try due after 250 ms of a wait of 300 came after 306. The counter's own rate, the TSC's
against the HPET or the PIT, had the same gap, where at most one and a half parts in a hundred
were seen. AArch64, ARMv7-A and RISC-V are not touched: their counters state their rate, and
none is measured.

*Fixed.* A rate is taken over the time that passed, with the reference read on both sides of each
access of what is measured, the PIT's by the count it stands at and no longer by when it is
found done; where those are together over a two hundredth of the window apart it
is measured again, at most eight times, and the least interrupted is kept
(`ferrix_acpi::hpet::best_measured`; L.x86_64.34, L.x86_64.38). *Checked by the build:* host tests
of the choice, and stage 3 requires a one-shot of 10 ms to be 10 ms within a twentieth, in the
best of twenty; its control is a rate stored a tenth too high. That check is by the same
counter, so it does not show a counter whose own rate is wrong. And made on purpose, with
QEMU stopped for 12 ms of about every 19 while the rates are taken: fifteen boots of sixteen
before the fix were wrong, by 26 to 119 parts in a hundred, and sixteen of sixteen after it were
right to 3 in ten thousand. On the N150, whose TSC runs at 806.4 MHz by its crystal, the
first boot with it read 806.461 and the one before it 805.982.

### F-173 — a service that holds the machine's memory by handle is passed over by the kill, and the file server is taken
*State: open, Major.*

**Major, found 2027-01-02** in a test boot of `partmgr` (`fs5-short`, ledger 12941). Scope: the
kill for a fault with the machine out of memory (H.QUOTA.22), under `fast` and `max`, wherever a
native service or partition may use more than its promise. Bears on AoU-40, F-109 and F-163.

A unit with a limit of 1 GiB and a promise of 1 MiB took 177,390 pages in memory objects it held by
handle and mapped nowhere. The next fault found no frame, and the kill took `btrfsd`, with 2,520
pages resident, a fraction of what it is promised. `btrfsd` is never started again, so `/` is gone until the
machine starts again. By the same rule the partition manager could be the victim, whose end is the
machine's safe state, `FX-0954`.

Two causes, by reading:

* what a process holds is counted as the pages of the objects its space **maps**
  (`user/space.rs`, `resident_pages`). Memory held by handle alone is its job's by the charge and
  nobody's for the kill, so the unit that held the machine read as next to nothing;
* `gives` (`object/oom.rs`) leaves out what a process drew from its promise, so that no server is
  ended for room its end would not make, **but not where the asker draws on the same promise**. The
  manager, every native service and the file server draw on one, so a fault of one of them counts each of the others whole.

*Not known:* which of them asked. The kill's line names the victim and not the asker.

*The requirement is what is wrong, not the code under it.* H.QUOTA.22 has the kill end the process whose end gives the
most memory as its resident pages show it, and the kernel does that. So its statement and criterion change with the
mending, and AoU-40 with them, which also asks the integrator to keep the limits together below the machine's memory: nothing holds
an image to that.

*Closes when* the kill counts what a job is charged for and not what it maps, with a boot check and its control. A promise for each
row (`docs/microkernel/RECOVERY.md` §7, point 4) protects the file server and the manager and lowers this finding; alone it does not close
it, since the kill would still not see who holds the memory and would end, or refuse, another program that does not.
A row for it waits on branch `wip/services-short`: a unit holds the memory and another's starts fail for want of it. It cannot be
relied on before this is mended, since the kill takes `btrfsd`, and then sometimes one of the row's own two units.
*Until then* a limit near the promise keeps a unit from getting there: the demo's are 32 MiB. Nothing
in the policy requires it, which is a BACKLOG row.

## F. Organisational

These cannot be closed by engineering. They are recorded because an audit that
omits them is not an audit.

**A note, not a closure** (2026-10-30, docs/HEAP-CACHES.md, L.mm.93-98):
the kernel heap's lock is one of the spin locks a task waits for with
preemption off. Since the per-processor heap caches, an allocation or free
of a size class takes its processor's cache lock and reaches the heap's
only to refill or give back eight objects at a time, so the heap lock is
taken an eighth as often from a busy processor and its waits are shorter.
Nothing here changes how a spin lock is waited for; F-95 stays open.

### F-27 — no independence
*State: open, Blocking.*

**Blocking** for formal certification at any level. No independent verifier,
validator or assessor. EN 50716 at SIL 2 is permissive — roles may be combined
with justification — but DO-178C DAL C still requires independence for 5 of its
62 objectives, and a CC evaluation requires an accredited laboratory by
definition.

### F-28 — no quality management system
*State: open, Blocking.*

**Blocking** for IEC 62304, which presumes ISO 13485. No documented
configuration management procedure, problem-resolution process (§9) or
maintenance plan (§6) in standard terms. `docs/CONVENTIONS.md` is 135 lines
about commit authorship and agent coordination.

### F-29 — development security is not demonstrable
*State: open, Moderate.*

**Moderate** now; **Blocking** at EAL6+ (`ALC_DVS.2`). Development happens in
ephemeral cloud containers with AI agents as authors. The one-author-per-commit
gate (since ledger line 6775, no tool as author or committer) names the accountable
owner, never who or what made the change, so it is no provenance of authorship; it is not a controlled site with personnel
vetting and need-to-know.

Also genuinely novel: no scheme has settled how to treat AI-authored code in a
certified item. It should be raised with a certification body early rather than
discovered at assessment.

### F-120 — the review record is one unversioned file on one machine
*State: open, Moderate.*

**Moderate**, opened 2026-11-25 (the DO-178C audit of `develop` at
aecf83e44). The certification consultant's verdicts are the only record
that a change to the item was reviewed, and they live in
`~/.local/share/ferrix/cert-consultant/reviews.md` on the gate host: one
file of about 10,000 lines, in no repository, with no history and no copy,
on a disk that stood 99% full on the day of the audit. Commit messages,
this register, `docs/BACKLOG.md` and the manifest's own comments cite it by
line number ("ledger 9881"), and a line number in a file that is edited in
place names nothing once a line above it changes. 840 of `develop`'s 4,540
commit messages name a ledger line, by the pattern `cert-verdict.py` reads
them with.

DO-178C treats review records as life cycle data under configuration
management (§7.2, §11.14; table A-8's identification, change control and
archive objectives; table A-9 rests on them). IEC 62304 §8, and Common
Criteria's configuration list (`ALC_CMS`), ask the same. (Clause numbers
from memory, not checked against the texts.) The reviews being internal
(F-27) is a separate matter: an internal review that cannot be retrieved as
it was written is not a record of either kind.

*Narrowed 2026-11-26 (night run, agent sebastian-27d).* True now: both
`~/.local/share/ferrix/cert-consultant/` and
`~/.local/share/ferrix/mk-handover/` are local git repositories (branch
`main`, one commit each, "Ledger state as found on 2026-11-26"), with no hook
installed, so no session's append is blocked; and
`tools/common/release/ledger-commit.py` commits the ledger's new lines and
refuses when the committed bytes are not a prefix of the file on disk, with
a `--self-test` (run by `cargo xtask check`) that plants six changes and sees
each refused. What stays open: there is no remote and no copy off this host,
so the disk's loss still loses the record (where it is published is the
customer's decision, and it has not been asked tonight), and a local history
with no copy elsewhere can be rewritten by any session on this host, so it
shows an edit only while nobody rewrites it too: the copy off the host is
what makes it a record; the history starts
on 2026-11-26, so an edit made to the ledger before that day cannot be seen;
nothing runs `ledger-commit.py` by itself, so a commit exists only when
someone runs it, and the handovers' later changes (`mk-handover` already
shows one uncommitted) are committed by nobody; the entries have no identifier that does not move (a line
number still names an entry only while no line above it changes, which the
append-only check now guards but the ledger's own text does not carry); and
no gate fails a commit citing an entry the repository does not hold. The
other directories of `cert-consultant/` (`archive`, patches, logs) were
committed as found and are not append-checked.

*Closes when* the ledger has a copy off this host that the customer chose,
pushed as landings are; `ledger-commit.py` (or a hook that cannot reject
another session's append) runs after each entry; an entry has an identifier
that does not move (the ledger's own running numbers, written into the entry,
would do); and a gate fails a commit citing an entry the repository does not
hold; and the handovers beside the ledger are kept the same way. The first
of these is the customer's.

*Second audit, 2026-12-09 (agent d08e).* Re-read: the ledger's
repository has 78 commits, the last of 2026-11-26, and held 11,014 lines
before this audit's entry; it has no remote and no hook. `mk-handover` has
one commit, with changed and untracked files of later nights beside it.
Open for the reasons the narrowing gives. F-134 is the same matter for the
gate's logs and scripts.

### F-134 — the gate's verdicts and the gate itself are in no repository, and the coverage evidence does not say what it was measured on
*State: open, Moderate.*

**Moderate**, opened 2026-12-09 (the second DO-178C audit, of `develop` at
e29336d25, agent d08e, ledger 11016). F-120's sibling: that finding is
the review record, this one the verification results and the tool that
produces them.

Commit messages, this register, the ledger and BACKLOG cite a test result by
its gate tag ("`n27f-s-...`: PASSED"). The result is a log in
`~/.local/share/ferrix/logs/queue/` on the gate host and a line of the
`INDEX` file beside it: on 2026-12-09 35,237 files, 4.0 GB, an `INDEX` of
33,409 lines, in no repository and with no copy, on the disk F-120 names
(93% full that night). Logs the tree cites were found there (the `n27f-s-*`, `n27f-g-t8-*`,
`mkf3b-*` and `f107s6-stackrel` rows were opened; the last carries the
image digest it is cited with, the others were not compared). The gate is `gate.sh`, with `land.sh`
and `batch.sh`, in `~/.local/share/ferrix/fleet/`: no repository, 17
`gate.sh.bak*` copies beside it as its only history, sha256
`03b5cff93e6f35e59a2f2ff32a34a69474a60aec37e0d50c586737cafcd92cce` that night. [TOOLS.md](TOOLS.md) classes it and
says its digest is in each run's log, which is true and means a log names a
script that can no longer be produced once it is edited again. The pool's
build directories are removed by housekeeping (2026-12-07 by the night's
notes, read and not verified), so an image a log names by sha256 exists
only until then.

The coverage files (`coverage-*.json`) carry `arch` and `profile` and
nothing of the commit, the compiler, the date or the kernel profile of the
run; those are in the README's prose and in git history.

DO-178C treats verification results, and the tools and environment that
produced them, as life cycle data under configuration management (the
software verification results, the life cycle environment configuration
index; table A-8). (From memory, not checked against the text.)

*Closes when* the gate's scripts are in the repository, or their digests
are and a run refuses a script that does not match; the results a landed
commit cites are kept where a second machine holds them (the logs, or a
signed digest list of them, written at landing); and each coverage file
names the commit, compiler, date and kernel profile it was measured on,
with `coverage-report.py` refusing to write one that does not. Where the
copy goes is the customer's, as F-120's is.

**2026-12-09, the coverage half worked, not closed** (agent d08f, who did
not write this finding; reviewed with its landing). Reproduced: the three
`coverage-<arch>.json` hold `arch`, `profile`, `traces`,
`blocks_executed`, `blocks_in_image`, `rings`, `files` and `verification`
and nothing of the run; the residual and decision files likewise.
`coverage-report.py` now writes a `measured_on` object into every file it
writes, and `decision-coverage.py` through the same function: commit,
whether the tree was as committed, the one rustc the measured kernels'
debug information names, date, kernel profile (`--kernel-profile`, the
caller's word) and the reference kernel's sha256; it writes nothing when a
part is missing. What holds that: every stamped file is written by one
function, `write_measured`, which refuses a document with no whole stamp,
and `--self-test`, a step of `check`, plants the stamp's nine omissions,
gives that function five unstamped or broken documents and requires that no
file appears, and reads both scripts' source for a file written any other
way or a document handed over without the key (the landing's review found
that the first self-test exercised the stamp alone and passed with the
stamp taken out of `main`, ledger 11094 D1; the same edit fails it now).
The self-test runs no report. Run by hand on `max`'s AArch64 debug kernel
of e29336d25 with a made-up trace of one block, none of it in the image, both scripts stamped all three
files with rustc 1.99.1 and the digest the audit recorded
(5b0a470c...); nothing run by `check` repeats that. **No committed coverage file has the stamp**: they were
measured before it, and a stamp written now would be a guess.
COVERAGE-RESIDUAL.md says so under each architecture. So the coverage
clause of *Closes when* is met for files written from now on and unmet
for the files in the tree until `cargo xtask coverage` runs again (it is
owed on rustc 1.99.1 already, VERIFICATION.md §3). Not touched: the
gate's scripts and the logs' copy, which wait as the entry says. *Added
with F-131's landing the same day:* a stamp whose tree was not as committed
names the files that differed (`source_changed`), because in a gate's slot
cargo rewrites the tracked `Cargo.lock` and every stamp taken there would
otherwise say "changed" without saying what; eleven planted omissions now,
and six documents the writer refuses. *Added with F-131's record (ledger
11139 T5, 11124):* the stamp's `kernel_sha256` is the digest of the one
image a file was measured on, built by the gate row and in the directory
the file's writer ran in, and it names no source state: the same kernel
sources built in three gate slots gave three digests (F-141 has the table
of six builds and what differs; the bytes a boot loads were equal in all
three). Who compares a stamp with a build of his own compares the commit
and the compiler, and the digest only for a build in the same directory.
`test-built-checks` accordingly compares lists and not digests. And of the
self-test's reading of the two scripts' source, the review's remark (ledger
11124): it walks function bodies, so a write at module level would pass
it.

### F-141 — the kernel image is not reproducible across build directories, and the README offers byte-identical builds as in place
*State: open, Moderate.*

**Moderate**, opened 2026-12-09 (agent d08f, while working F-131; ledger
11139 T6). F-134's neighbour: that finding asks that a result say what it
was measured on, and the digest it says it with does not survive a build
somewhere else.

What was seen. The gate builds in slots, worktrees at fixed paths with a
target directory each. `max`'s AArch64 debug kernel, built from six commits
between which `git diff` over `src/kernel` and `src/lib` is empty, has one
sha256 per slot:

| Gate row | Commit | Slot (the build directory's last part) | sha256 of the debug kernel |
|---|---|---|---|
| `d08a-base-flags-a64` | e29336d25 | 2 (`gate-slot-2`) | `5b0a470c5d3abd9701371f63b82883b21884cd0e9c1251a55cd49314edda28ab` |
| `d08f-built-rec-max-a64` | 47def830b | 1 (`os7c-n4`) | `27637b4d6efe4fe682a60bebcd71819537d399b2c9a6059a5a97797a26d03e50` |
| `d08f-built-rec2-max-a64` | 848816ed9 | 3 (`gate-slot-3`) | `d9c1019e1e071bcbbb5268d61c2a2935de6941dbec4e580f2fea5f9223744301` |
| `d08f-tp2-rec` | 9b23c33ee | 2 | `5b0a470c...` |
| `d08f-tp2-held` | 407753f39 | 2 | `5b0a470c...` (hashed by hand in the slot's target directory) |
| `d08f-t2-rec` | 0accec687 | 1 | `27637b4d...` |

Within a slot the digest repeats, across commits and across two hours;
between slots it never does. What those builds were limits what "repeats"
says: the audit's row compiled 187 crates in slot 2; each of the four
record rows after it compiled only the kernel's five crates
(`ferrix-kernel`, `ferrix-kernel-core`, `ferrix-kernel-item` and the two
board crates) and linked the libraries already in its slot's target
directory; the row `d08f-tp2-held` compiled nothing. So the digest is seen
to repeat for a rebuild of the kernel's own crates over one target
directory's libraries, and no build from an empty target directory was
compared with another, in one directory or in two. The first commit is the audit's; the next
four are drafts of F-131's landing, in no landed history; the last is the
commit before the one that files this entry.

What differs. Copies of the three slots' images (slot 2's is the audit's
of e29336d25, slot 3's and slot 1's were taken from the slots' target
directories on 2026-12-09 with the digests above) were compared section by
section, by `readelf -S` and the bytes:

- every section of the three loaded segments is byte-equal in all three
  (`.text`, `.rodata`, `.rela.dyn`, `.dynsym`, `.dynstr`, `.hash`,
  `.gnu.hash`, `.dynamic`, `.data`); the sha256 over the three `PT_LOAD`
  segments' file bytes is `1efbab5145caf4c23738d48bfd7a7b5a3716879f5793ceaa344bc8aaabe8a030`
  in each. The headers and padding outside every section are byte-equal
  between slots 2 and 3 and differ for slot 1 (corrected 2026-12-09, note
  below);
- `.debug_str` differs. It holds 34,883 strings in each image, the same
  but for one, the build directory (`DW_AT_comp_dir` of 601 of the 648
  compilation units; the other 47 are the toolchain's, `/rustc/58cf8f9c...`),
  and holds them at other offsets: between slots 2 and 3, whose paths have
  one length, 3,209,823 of its 5,418,350 bytes differ;
- `.debug_info` differs in 60,004 bytes between slots 2 and 3 and in
  59,715 between slots 2 and 1, and `readelf --debug-dump=info` of the
  three is the same text (1,427,325 lines) once the string offsets and the
  directory's name are taken out;
- `.symtab` differs in 628 bytes: 628 `$d` mapping symbols of `.debug_str`,
  each with another value.

So the build directory's name is in the image once, and the linker's
layout of the merged string section follows it; that is why writing slot
3's digit over slot 2's in a copy gives neither slot's digest (it gave
`8609fe37...`), which was the first test made and left a second difference
unnamed until the sections were read. The build passes no path remapping
to the compiler (no `--remap-path-prefix` in the tree's build files).

Why it is a finding. [README.md](README.md) offers "Reproducible
byte-identical builds" as in place. What the tree holds for that is
narrower: `test-ab-boot-signed` builds the loader three times in one
directory and requires the first and third equal, and `xtask` writes the
FAT image with fixed timestamps. Nothing builds a commit in two
directories. And every digest this register's evidence names a kernel by
is of the whole file: the stamp F-134 added to coverage files, F-131's
record, the `kernel sha256` a boot row prints, the digests the audits
quote. A second builder, or the same gate in another slot, gets another
digest from the same commit and cannot tell that from another kernel.
DO-178C asks that the executable object code can be regenerated
consistently from what is under configuration management (table A-8;
from memory, not checked against the text).

What was not checked. Anything but the kernel: the UEFI loader, the
ring-3 programs and the disk image a gate boots were not compared between
directories at all. The release image, the one offered for a claim (one
copy was at hand, of slot 4; it names its build directory the same way).
A build from an empty target directory (above).
x86-64 and ARMv7-A. A profile other than `max`. Two machines, or two
users, where a path the three slots share would differ too: the
toolchain's install directory under the builder's home is in the debug
image 4,124 times. Whether anything that boots
reads a byte outside the loaded segments. The comparison was made by hand,
once, on three files; no gate makes it.

**2026-12-09, a digest over the loaded bytes, beside the file's; the entry
stays open and its grade stands** (agent d08f, who filed it; reviewed with
its landing). What the tree now holds:

- a second digest in every stamp, `measured_on.kernel_loaded_sha256`: the
  sha256 over the `p_filesz` bytes at `p_offset` of every `PT_LOAD` program
  header, in program-header order, and nothing else
  (`coverage-report.py`'s `loaded_digest`): no address, memory size, entry
  point or segment boundary is in it, so two images of one such digest
  hold the same segment bytes and are not thereby shown to load alike
  (ledger 11206, C1: three plants of the review's that move the entry
  point, a segment's address and memory size, or a boundary between two
  segments keep the digest). It stands beside
  `kernel_sha256` and replaces it nowhere. The committed coverage files
  have no such field until their next run; none was added by hand;
- the comparison above as a script, `tools/common/check/compare-kernel-images.py`,
  with a self-test that is a step of `check` and `check-docs`. It is given
  two files; it builds nothing;
- `cargo xtask test-built-checks` prints both digests of the image it
  built and whether the loaded one is the record's, as a line; with
  `FERRIX_BUILT_CHECKS=loaded` that line is a verdict, and a row that
  PASSED so says equal file bytes of the loadable segments and no more.

A fourth directory. Three gate rows printed the record while this landing
was made: two on drafts of it, in no landed history, and the third on the
commit before the one that writes this note, which is the record in the
tree. The first built in slot 4, where none of the three compared images
came from; the second in slot 3, and its file digest is the one slot 3
gave before; the third in slot 4 again, with slot 4's file digest again:

| Gate row | Commit | Slot | sha256 of the debug kernel | sha256 over its loaded bytes, by the tool in the row |
|---|---|---|---|---|
| `d08f-ld-rec` | a1aa6f84a | 4 (`gate-slot-4`) | `eaa82ca7a82aec0ba29394fd657e285235d3a21381f44f0be1b936760bfdeec9` | `1efbab5145caf4c23738d48bfd7a7b5a3716879f5793ceaa344bc8aaabe8a030` |
| `d08f-ld-rec2` | 070a09a43 | 3 (`gate-slot-3`) | `d9c1019e1e071bcbbb5268d61c2a2935de6941dbec4e580f2fea5f9223744301` | `1efbab5145caf4c23738d48bfd7a7b5a3716879f5793ceaa344bc8aaabe8a030` |
| `d08f-ld5-rec` | 631060bfb | 4 | `eaa82ca7...` | `1efbab51...a030` |

All three compiled the kernel's five crates over their slot's libraries,
as the rows above did. So the loaded bytes' digest is one in the gate's four build
directories, and the file's digest is four. A copy of slot 4's image
(`eaa82ca7...`) was compared by hand with the script against the three
copies: the loaded bytes are the same each time; against slot 2's it
differs in `.debug_info` (20,389 bytes) and `.debug_str` (1,137,338) and
not in `.symtab`; against slot 3's in `.debug_info` (41,418), `.debug_str`
(2,072,556) and `.symtab` (628); against slot 1's in those three and in
the bytes outside every section. So the 628 mapping symbols do not move
between every two directories, and which sections differ is not one list.

A correction to this entry. It said the headers and padding outside every
section were byte-equal in all three images. That holds between slots 2
and 3 (and 4). Slot 1's directory has a shorter name, and against each of
the other three its image differs outside the sections in exactly this:
its `.debug_str` is four bytes shorter (5,418,346 against 5,418,350), so
`.debug_line` begins four bytes lower; the two entries of the section
header table for those sections differ in that size and that offset and in
nothing else; and six bytes of padding stand before `.symtab` where the
others have two. The four files have one length, 18,673,496 bytes. The
script prints all of that for a slot-1 pair as one line, "(in no section
or segment) DIFFERENT, and in size (9513 and 9517 bytes)", which does not
show it. The sentence above is corrected. None of those bytes is in a
loaded segment.

What is equal in all four, which the script does not read: the ELF header,
byte for byte (64 bytes; one entry point, `0xffffffff80000000`; one
program header offset and one section header offset), and the whole
program header table (three `PT_LOAD` entries; offset, virtual and
physical address, file size, memory size, flags and alignment of each).
The section header table is byte-equal between slots 2, 3 and 4. Read
twice, apart: by the review's own reader (ledger 11206) and by d08f with
Python's `struct` over the four copies; neither reader is in the tree, and
no gate repeats the reading.

Read against "Closes when", clause by clause. *A gate builds one commit
in two directories and compares the kernels:* not met. A gate row builds
in one slot; `FERRIX_BUILT_CHECKS=loaded` compares that build's loaded
bytes with the committed record's, which another row built, in whichever
slots the pool handed the two, of two commits. Nothing in the row asks for
two directories, and the four above are four because the pool happened to
hand them out. *The difference is confined to named sections outside the
loaded segments:* as first written, not so: it is not confined to sections
(the correction above), though it is outside the loaded segments. As the
review re-read the clause on 2026-12-09 (ledger 11206; the sentence stands
under "Closes when" below), it holds for this one image in these four
directories, by hand: every place that differs is outside the loaded
segments and is named above, and the ELF header and the program headers
are equal. No tool in the tree compares the entry point or a program
header's fields (11206, X1, owed). *The stamp's digest is taken over what does
not differ:* the stamp carries such a digest; the digest a boot row prints,
and the one every earlier record and audit names a kernel by, is still the
file's. *The second difference is named:* above.

What this does not say. Everything "what was not checked" lists stands:
the release image, x86-64 and ARMv7-A, every profile but `max`, the
loader, the ring-3 programs, the disk image, a build from an empty target
directory, another machine or user. For each of them nobody has looked
whether the loaded bytes repeat.

**2026-12-09, later: a gate row builds one commit in two directories;
the entry stays open and its grade stands** (agent d08f, who filed it;
reviewed with its landing). `cargo xtask test-build-directories` builds
the run's kernel in the gate slot's checkout, over the slot's target
directory, and again in a second checkout of the commit that git makes
under the target directory, into a target directory of its own that the
row empties first; then `compare-kernel-images.py` reads the two images.
The script now also compares the ELF header's entry point and every field
of every program header (ledger 11206, X1), and the row fails when one of
those or a loadable segment's bytes differ. So each row compares a build
over one directory's libraries with a build from an empty target
directory, in a source directory of another name and length.

Its first runs, on drafts of the landing in no landed history (commits
eb856ace6 and 872a1a856; `src/kernel` and `src/lib` as on develop
28d0d70f2), each PASSED:

| Gate row | Image | Loadable segments' file bytes, sha256 | What differs between the two files |
|---|---|---|---|
| `d08f-td1-a64` | `max`, AArch64, debug | `1efbab51...a030`, the record's | `.debug_info` (31,329 bytes), `.debug_str` (16 bytes longer), 7 bytes in no section |
| `d08f-td1-a64-rel` | `max`, AArch64, release | `eff757d7...77a0` | `.debug_info`, `.debug_str`, `.debug_line`, `.symtab` (7 bytes), 8 bytes in no section |
| `d08f-td3-x86` | `present` (the default), x86-64, debug | `be383e36...b2ec` | `.debug_info`, `.debug_str`, the bytes in no section (another length) |
| `d08f-td3-x86-rel` | `present` (the default), x86-64, release | `7f1bfd2c...20fe` | `.debug_info`, `.debug_str`, `.debug_line`, the bytes in no section |
| `d08f-td3-arm` | `present` (the default), ARMv7-A, debug | `76727794...b17a` | `.debug_info`, `.debug_str`, the bytes in no section |
| `d08f-td3-arm-rel` | `present` (the default), ARMv7-A, release | `40357178...` | `.debug_info`, `.debug_str`, `.debug_line`, `.rel.debug_line` (137 bytes), the bytes in no section |

In every row the entry point and the three program headers were equal in
every field. `max` was built for AArch64 alone on 2026-12-09, before x86-64 `max` was built (ledger 11380); the x86-64 and ARMv7-A rows
are of the default profile, `present`. A control, `d08f-td3-ctl-kernel`, changed one
string of the kernel in the slot's checkout only (the second checkout
holds the commit) and the row FIRED: "the loaded bytes DIFFER: in
.rodata".

Read against "Closes when". *A gate builds one commit in two directories
and compares the kernels:* the row does, for the six images above, once
each, on drafts; it is met on develop only when the row is there and has
run on develop's hash, and no gate list holds it as a standing row yet.
*The difference is confined to bytes outside every loaded segment, every
place named, the entry point and every program header equal* (the
reading of ledger 11206): confined and equal in all six; named by section
in all six, and not named where it lies in no section: the script prints
those bytes as one line and a count, and which section header or padding
differs it does not say. *The stamp's digest is taken over what does not
differ:* the stamp carries such a digest beside the file's; a boot row
still prints the file's. *The second difference is named:* the string
section's layout, for the AArch64 debug image (above); not read for the
other five.

What this does not say: the loader, the ring-3 programs and the disk
image are not compared; one machine and one user; each image once.

*Seen once, of one image (ledger 11281, Y2).* `present`'s x86-64 debug
kernel was built by `d08f-td3-x86` (872a1a856) and by `d08f-td8-x86`
(33e668713), both in gate slot 1, of the same kernel sources. Both rows'
files repeat byte for byte: `cad35760...` over the slot's libraries, and
`1b73f5f8...` from an empty target directory at the same path. So two
builds from an empty target directory at one path gave one file, once,
for that image; nothing else was compared that way.

*Closes when* a gate builds one commit in two directories and compares the
kernels; either the bytes are equal, or the difference is confined to named
sections outside the loaded segments, the stamp's digest is taken over what
does not differ, and the second difference is named.

*The second clause as read since 2026-12-09* (the certification review's
reading, ledger 11206, made in the customer's stead that night and on the
customer's list; the words above are kept as they were set in ledger
11139): the difference is confined to bytes outside every loaded segment;
every place that differs is named (a section, an entry of the section
header table, padding between sections); and the ELF header's entry point
and every field of every program header are equal. The last part is new
and stricter: equal loaded bytes at another address, with another memory
size or another entry point, are not one kernel. The first clause, the
third and the fourth are as they were; the first is not met.

### F-30 — no field history
*State: open, Moderate.*

**Moderate.** Every rating here is argued from construction and verification.
The proven-in-use credit that IEC 61508 route 2s and EN 50716's prior-use
provisions offer Linux is unavailable to a kernel this young.

### F-163 — on a small `max` machine the out-of-memory kill ends servers whose memory cannot help, and btrfsd outgrows its promise
*State: open, Moderate.*

**Moderate**, opened 2026-12-23 (agent oracle-direct, while bringing `max` to
128 MiB and below; ledger 12797). Two defects of one situation: a machine
under `kernel_memory=retyped` whose free frames are nearly all promised.

**(a) The victim is chosen by size alone.** `survey` in
`src/kernel/core/object/oom.rs` takes the live process with the most resident
memory. Frames of a job inside its promise go back to that promise when it
ends, so where the asker draws from outside every promise the kill gives it
nothing, and the next look ends the next server. Read on a development boot
at 40 MiB (x86_64 KVM, one processor, before linuxd's first promise was cut to
an eighth): 3899 frames free, 3643 of them promised, the refused request the
boot task's, and btrfsd, `devmgr` and the manager ended one after the other,
each inside its own promise (`d-40.log`). At 64 MiB the same build lost btrfsd and
`devmgr`, its drivers' job with it, and still reached `multi-user.target`
(`d-64.log`). That request no longer meets the case, since the
first promise is an eighth (`partition_start::promise_first`); any other asker with
no room in its own entry still can.

**(b) btrfsd past its promise.** While the cut archive was installed whole onto a
volume at 64, 56 and 52 MiB (one boot each, x86_64 KVM), btrfsd was ended at
2320, 2027 and 1895 resident pages (`f-64.log`, `f-56.log`, `f-52.log`), above the promise its manager holds
there. `/` then stayed in memory: the machine ran on without its disk root.
At 96 MiB the same install held (`f-96.log`).
Its cache keeps to a share of the promise (`ferrix_native_abi::filecache`),
but the rest of its heap is bounded by nothing.

Since K16 §4.7 (2026-12-23) a small machine promises btrfsd less and `max`
admits smaller ones: 2044 KiB at 72 MiB, the least size seen to start with `/`
on a disk, and 1280 KiB at 64 MiB, where an earlier build promised 4608 and
where the disk image is now refused. At 72 to 96 MiB four boots, one a size,
started from a volume that was already installed; no install was tried there
(`~/.local/share/ferrix/logs/max-16-1223/tip-3747a6c31/`). So (b)'s least size
is lower than when it was written, and its promise smaller.

The logs of (a) and (b) are in `~/.local/share/ferrix/logs/max-low-1223/earlier/`, whose
README says what was built: uncommitted trees of 2026-12-23 before 24b9cb112,
the `d` ones with a diagnostic print of the entries.

**(a) is answered (2027-01-01, ledger 12894).** `survey` counts a process by what its
end gives the asker (`oom::gives`): of one whose job draws from a reservation only the
pages past all that is drawn from it, and one with none is not chosen; a fault inside
that reservation counts it whole. Stage 5's `check_a_kill_gives_the_asker_room` makes
the case, and its control counts every process at its resident pages (L.object.102).
It runs on the checked `present` and default boots; under `max`, where (a) was seen, no
quota check runs, and it is mended by reading. Two limits: resident pages take in every
object mapped, whoever paid for it, so a server that maps another's large object can
still be chosen; and what is drawn is the whole job's, so a job far past its promise
through many small processes offers nobody. (b) is as it was, and a btrfsd
past its promise can still be chosen, for what it holds past it.

What is not known: whether either is met at 128 MiB, where the rows pass; no
row makes the case on purpose. The smallest sizes are no supported
configuration, and nothing is claimed for them (`docs/SMALL-MEMORY.md`).

*Closes when* (a) a victim is taken only where its end gives the asker frames
it may draw, with a check that makes the case and a control that fires; and
(b) btrfsd stays inside its promise through a whole install at the least size
`max` admits, or that size is refused by name.

---

## Closed

### F-167 — at the memory floor a reclaim gave nothing back for want of heap of its own
*State: closed.*

**Major, opened and closed 2026-12-30.** Ledger 12809 ordered it on
2026-12-23; until it was filed the BACKLOG alone held it, and TRACEABILITY
called L.mm.136 verified while it was not met.

An allocation the kernel's heap refused asks for a reclaim, and three steps of
that reclaim began by allocating a list: `cache::take_from` its 32 pages
(256 bytes), `Namespace::shrink` its 32 dentries (256 bytes) and
`btrfs::drop_clean` the writable mounts. With no frame free and no free object
of that class each gave up, the first and the last having looked at nothing, the
second having looked only at the dentries kept for their pages. The caller takes that for
"no clean cache": the refusal stood, or the machine-wide kill ended a process,
with the cache full. Seen as "a page of heap refused at the floor, with clean
cache to give back, was not served after a reclaim", which stopped the boot of
the MCE rows of one processor in stage 6: 4 of 6 runs of a round on develop
2b2149c9e, and all six rows on f96dd1837 (`oh33-mce1` to `-mce6`). Whether a boot
met it followed what the size class happened to hold.

**The fix.** The pages' and the dentries' lists stand on the stack, and the
mounts are looked up one at a time. What comes after had a way with no memory
already.

*Checked by the build:* L.mm.136's check takes every free object of every size
class before it asks, so it meets the case on every boot with the checks; its
control, the pages' list had from the heap again, FIRED (`recl4-ctl`).

Since the same day the other two lists have checks as well: the dentries' a host
test whose allocator refuses (`ferrix-vfs`, `tests/shrink_no_heap.rs`), which fails
with the list put back; the mounts' stage 12's clean-node check, every fallible
allocation of its task refused while `btrfs::drop_clean` is asked.

*What it does not give.* The check's file is mapped by nobody and has a source of
its own, so a mapped file's shootdown with no heap is by reading.

### F-166 — `fast` on a full machine: linuxd is refused pages, and btrfsd is ended, while clean cache stands
*State: closed.*

**Major, opened and closed 2026-12-24** (agent oracle-direct; ledger 12814
asked for it, as what F-165 leaves; 12815 to 12817). `test-btrfs-pressure --personality user --set
fs=server`, `fast`'s settings for both, on x86_64 KVM at 768 MiB, with
F-165's two fixes, passes in none of its four boots. In `floor`, 3.5 GiB and
47 s in, the kernel refused linuxd pages of its own arena; the programs that
touched them ended by signal 11, pid 1 among them, and the system with it. In
the `evict`, `commit` and `hog` boots the kernel ended
btrfsd, 19,490 to 20,655 pages resident, "for a fault with the machine out of
memory", at the first about 516 MB of clean cache in linuxd. The volume
was lost to what ran after, and the `hog` boot never ended. The log is
`~/.local/share/ferrix/logs/f166/press-us.log`; before the fixes the same
configuration lost 4 programs (`pp3-40`) and 36 on develop 2b2149c9e
(`ppb-press40`).

Under `kernel_memory=retyped` (`max`) both live inside promises of their own
and the four boots pass. `fast` has none: linuxd's arena and btrfsd draw on
one pool, and nothing asks linuxd for its cache when that pool runs out.
A machine whose `/` that server holds loses its disk.

**The cause.** The arena was seven eighths of what was free, whoever else
served. A frame of it is taken when it is touched, so the figure is a claim and
not a hold: linuxd filled it with file cache, btrfsd grew towards its own bound
(its heap 96 MiB with the dirty pages in it, looked at every 16 MiB more), and
the last eighth was less than that.

**The fix.** Where a file server serves, the arena leaves out what the manager
and that server would be promised on the same machine under `max`: 144 MiB from
512 MiB on, less below (`Reservations::arena_unpromised`, L.object.431). One
rule for both profiles, and the kernel says the figure in the manager's first
message in both, so btrfsd's cache shrinks with it on a small machine. It costs
`fast` that much file cache. It never costs linuxd its root: where the share would
leave less than the root, the kept frames and 64 MiB for the programs, the arena is
that, as far as seven eighths of the free frames hold it. Without this a 512 MiB
machine with a root of 134 MiB did not start (`test-restart --boot blk`,
`oh28-rblk`), nor a development image at 384 MiB. A release image passes the four boots at 384
MiB, and at 256 all but the one whose single commit outgrows btrfsd's share.

*Checked by the build:* the host test
`an_unpromised_arena_leaves_the_file_server_its_share` and
`a_servers_share_never_costs_linuxd_its_root`, and
`test-btrfs-pressure --kernel-profile fast`, a row now, which fails on any
program or server ended for memory and on any page linuxd was refused; its control, the share left out, FIRED.

*What it does not give.* A size and not a promise: a server that grows past
its share still takes what the arena counted, and nothing asked linuxd for its
cache when the pool ran out; since L.object.434 (ledger 12820, 12823) linuxd looks for
itself and gives it back, and only a machine with no clean cache left ends the
server. Where the root's need sizes the arena, btrfsd is
still told its whole share although less may be left, so on a machine whose root
is large for it the server can still be ended (ledger 12817).

### F-165 — under `max`, linuxd ends programs for want of memory while clean file cache stands
*State: closed.*

**Major, opened 2026-12-23, as Moderate until its cause was read, and closed
2026-12-24** (agent oracle-direct; the certification consultant's ledger 12801,
12814). `test-btrfs-pressure
--kernel-profile max`, x86_64 KVM at the row's 768 MiB, failed on develop
7e2f8c533 (`oh19-pressdev`) and on the branch that found it (`oh19-press`), in
all four of its boots. In the first, three writers and two readers over a
32 GiB btrfs volume, linuxd ended one program after another "for a fault with
the machine out of memory", 220 in develop's row over its boots. When the writers
of the branch's row failed (develop's did not get as far as saying) about 270 MiB was cached with none of it dirty, and `MemFree` stood at
16 to 17 MiB, about the lift's floor. The victims are linuxd's own processes,
ended by its own kill inside its arena; btrfsd was not ended in the first
three boots of either tree. So this is not F-163.

The row was never one of `max`'s, and no other profile was run beside it.

**The cause, two parts.** *The cache could not be taken back.* A served file's
pages on a writable mount were not reclaimable. 7d2ec8bcf made them so, and of
the 220 programs ended on 7e2f8c533 one was left (`pp1-press-max`).

*What ended stayed.* `syscall::native_call` held a counted reference to the
running task for the length of the call, and `thread_exit` never comes back
from its call, so the reference stayed with the ended thread: the task, its
process, that process's address space and its page tables, for every native
thread that ended so, in every profile. linuxd runs each Linux program in a
native process, so each one that ended cost linuxd's job about 12 KiB of
tables for good, and a program that starts others could use the job up:
hence Major. Counted under `max` on x86_64 KVM, over a script that starts one
program after another: of 1,714 spaces made 87 were freed, and the job's table
bytes went from 204,800 to 20,115,456 over about 1,600 programs.

**The fix of the second.** The task is lent to the call (`sched::with_current`), not counted.
After it the same count of spaces made and freed stays 3 apart and the table
bytes stay at 204,800 over 1,300 programs.

*Checked by the build:* `syscall::bare_side_check`'s
`an_ended_thread_is_let_go` (L.object.430), on every checked `present` and
`desktop` boot; its control, the counted reference put back, FIRED. And
`test-btrfs-pressure --kernel-profile max`, a row now (`gate-rows`), which
where linuxd serves the programs fails on any program ended for memory. Its
`hog` boot leaves the program 16 MiB more there, the part of linuxd's arena
no program gets: with less, the program filling the machine met that floor
itself and was ended for its own fault, which is no defect.

### F-147 — a restarted netd takes a native service unit's end for a partition's
*State: closed.*

**Major, opened and closed 2026-12-11** (opened by the certification review of
NS-6a's after-items, ledger 11820; filed and closed by agent d11p, ledger 11874). Scope: every `personality=user` image
whose description has a `net` link, a unit's network pair
(NATIVE-SERVICES-NET.md §2, L.object.396-397); test images alone carry one
today.

What was read. The kernel writes each unit's `FXSP` once, at boot, as the
first message on `netd`'s end of the unit's pair (L.object.397), and the
first `netd` reads it (`ferrix-netswitch`'s `unit::first`). `devmgr` keeps
the further ends for a next `netd` (ledger 6226 N.5) but no declaration with
them. A `netd` started again finds no first message on a unit's end, so
`units_apart` keeps it as a partition's, and `netd` writes `CORE_OPEN` on
it as on any partition's core. A unit that answers is given a partition
port on the switch (`int0`), with its own MAC and whatever it sends,
outside the steering table: NET.3's rules (a unit's frame reaches only the
wire, from its own ports and the lease's address) no longer hold for it.
No row restarts `netd`, so none shows it.

*Closes when:* a restarted `netd` opens no partition port on a unit's end,
with a case in which a unit answers `CORE_OPEN` after `netd` is killed and is
given no port, and that case's control FIRED. Deadline: before any image
that is not a test image carries a unit with a `net` link. The preferred
remedy first (ledger 11820): `devmgr`'s kernel-written start message carries
an attested count of the further ends that are partitions' (in the kernel's
order they come before the units'), `devmgr` passes it to every `netd`, and
`netd` takes an end past the count only with a kernel `FXSP`, never as a
partition's; the units then stay unserved after a restart, the accepted MVP
limit. The declaration as an immutable property of the endpoint, which the
kernel attests to every reader, is a later item design.

**Closed 2026-12-11** (agent d11p; the certification review's ledger 11874, OK
IF L1-L4), by the landing of "F-147: a restarted netd never takes a native
service unit's end for a partition's", whose stack carries this entry. The
kernel's word to `devmgr` with `netd`'s further ends says, as its own
message, how many are partitions' cores (L.object.413, ledger 11874 L1);
`devmgr` tags each end `PART` or `UNIT` for every `netd`; `netd` takes only a
`PART` end as a partition's, and a `UNIT` end only with the kernel's `FXSP`,
otherwise as nothing. The case: `test-services --net` boots once more with
`netd` ending after three turns while it serves a unit, and the restarted
`netd` refuses the unit's end and serves the partitions the first served,
no more (`d11p-f147-row-7` PASSED); its control, the refused ends given to
the partitions, FIRED (`d11p-f147-ctl-7`: "took a unit's end for a
partition's: Some(2) partitions after the restart, Some(1) before"); L1's
item control, the kernel's count planted as every end, FIRED
(`d11p-l1-ctl`). **Accepted MVP limit**: the units stay unserved after a
`netd` restart until the machine boots again. The declaration as an
immutable property of the endpoint, which the kernel attests to every
reader, is the later item change.

*Note of 2027-01-02 (ledger 12919):* the limit is gone, and with no item
change. `devmgr` reads the kernel's `FXSP` from each unit's end once, attested,
before the first `netd`, and gives it with the end to every `netd`; an end
without one is still taken for nothing. So a restarted `netd` serves the units
by the same table, over the connections they had, and the row's case asks for
that in place of the refusal (its control, a unit's end given to a `netd`
started again as a partition's: `nrd-f147-ctl`, FIRED); no `CORE_OPEN` on a unit's end, and no partition
more than before, it asks as it did. The property of the endpoint is not
needed for this: `devmgr` holds the card's device and starts `netd`, so a false
word of its own would give it nothing it has not.

### F-133 — the safety manual says `max` stops the boot on a core its Spectre v2 barrier does not cover, and no code does
*State: closed.*

**Moderate**, opened 2026-12-09 (the second DO-178C audit, of `develop` at
e29336d25, agent d08e, ledger 11016). It concerns `max`. **Closed 2026-12-09**
by agent d08a, on the terms the certification review set (ledger 11350):
item 3, the stop in code, is on `develop` as edae3ed57.

[SAFETY-MANUAL.md](SAFETY-MANUAL.md)'s AoU-49 reads: "Under `max` a core
with no `CSV2` and no firmware workaround stops the boot, unless the
firmware answers `NOT_REQUIRED`", and asks the integrator for firmware
whose boot line "unaffected (firmware NOT_REQUIRED, AoU-49)" names the
core. `tools/common/data/profiles/max.toml`'s comment says "`max` stops by
name on a processor that neither issues the exit barrier nor shows itself"
unaffected. Read at e29336d25: the kernel names the profile `max` in four
files and on five lines of `src/kernel/core` (`build_flags.rs` 37 and 251,
`iommu.rs` 2399, which is `HELD_TO_K14`, `kernel_core.rs` 46 and
`lift_core.rs` 34), none of them a stop; `arch/aarch64/speculation.rs` prints
"NOT covered: no CSV2, and firmware offers no ARCH_WORKAROUND_1 (AoU-11)"
and goes on; and the string "AoU-49" is in neither `max` kernel built that
night (`strings`, the two images of F-132). [SPECULATION.md](SPECULATION.md)
§4 says "not built yet", and `docs/BACKLOG.md` holds it as item 3 of what
moved to before M5's flip ("`max`'s stop ... in code"), and records
that every AArch64 row with `max`'s values on QEMU's default Cortex-A72
reads "Spectre v2 NOT covered". Not run tonight: a `max` boot on that
model; the gates of this audit ran `neoverse-n1`, which reads "not affected
(CSV2)".

So the plan knows the stop is owed, and the document an integrator reads
states it as the element's behaviour and words an assumption of use around
a boot line the image cannot print. At level `none` nothing is claimed of
`max`, which is why this is not graded higher; it would be Major on the day
a claim names `max` with the text unchanged.

*Closes when* the stop is in code with its requirement, its boot line and a
control that fires on a model without `CSV2` (BACKLOG's item 3), or, until
then, AoU-49 and `max.toml` say in so many words that the stop is not built
and what a `max` image does today on such a core.

*Note, 2026-12-09 (d08a; not a closing, which is the consultant's):* the commit
that carries this note builds the stop on AArch64: requirement L.aarch64.92,
the stop FX-0015 in `arch/aarch64/speculation.rs` under the `max` profile at
every level, the decision in `ferrix-speculation` with its host tests, the
boot line, and the check of the stop, which a `max` boot runs itself (F-131).
The evidence is in the gate rows BACKLOG's item 3 names (`d08a-msL-*`): a
`max` image on QEMU's Cortex-A72 stops by name (`-c-a72`); with the stop
taken out, the check stops the same boot (`-c-nostop`); and the planted
`NOT_REQUIRED` boot prints "unaffected (firmware NOT_REQUIRED, AoU-49)"
(`-fwnr-a72`). x86-64's half is the host-tested decision alone.

*Closed, 2026-12-09 (d08a, ledger 11350).* The "Closes when" clause, read
against `develop` at edae3ed57 (bc39ba03c the code, 546aed1eb the ring-0
rise, edae3ed57 the record of `max`'s image): the stop is in code
(`arch/aarch64/speculation.rs` `stop_if_uncovered`, FX-0015, under `max` at
every level); with its requirement (L.aarch64.92); its boot line ("max's
exit barrier: 4 x Neoverse N1: unaffected (CSV2)"); and a control that
fires on a model without `CSV2`. In the gate's INDEX, on edae3ed57:
`d08a-msL-check`, `d08a-msL-docs`, `d08a-msL-flags-a64` and
`d08a-msL-boot-a64` PASSED; `d08a-msL-c-a72` (`max.toml`'s processor made
QEMU's Cortex-A72) FIRED, "FERRIX-PANIC max does not start on processor 0, a
Cortex-A72: it neither issues the exit barrier nor shows itself unaffected
..."; `d08a-msL-c-nostop` (the stop taken out) FIRED, "FERRIX-PANIC max's
exit barrier self-check failed: a processor neither issues the exit barrier
nor is unaffected, and ran". AoU-49's boot line is printed by the planted
`NOT_REQUIRED` answer (`d08a-msL-fwnr-a72`, a side commit, not the tree's).

What the closing does not say: x86-64's half is a host test alone (no
x86-64 kernel calls the decision, `max` not building there); QEMU's
Cortex-A72 stands in for a real core without `CSV2`, and no real core was
booted; AoU-49 rests on firmware's word, which the kernel does not check;
and no level is claimed of `max`.

### F-135 — TOOLS.md's classification is held to the tree by nothing: 27 tools that write or judge evidence are not named in it
*State: closed.*

**Moderate**, opened 2026-12-09 (the second DO-178C audit, of `develop` at
e29336d25, agent d08e, ledger 11016). **Closed 2026-12-09** by the
landing on `develop` at 83e52cc63; the closing paragraph is the last of
this entry.

F-19 rests on [TOOLS.md](TOOLS.md): it "gives every gate and `xtask` a
T1/T2/T3 class". At
e29336d25, 132 of the 186 Python and shell files under `tools/common/` are
named nowhere in it (`grep` for each file's stem). Most touch no evidence:
fetchers, game and board measurement, charts. These 27 do, by the auditor's
reading of each file's name and head, 26 of them under `tools/common/` and
`item-hits` among the consultant's scripts
(`.claude/skills/certification-consultant/scripts/`): the checks `check-asid-tlbi`,
`check-boot-line`, `check-kernel-roots`, `check-level-doors`, `check-lift`,
`check-line-endings`, `check-linuxd-binary`, `check-load-ring`,
`check-native-stacks`, `check-no-target-cfg`, `check-removable-symbols`,
`check-safety-requirements`, `check-supply-chain`, `check-value-symbols`,
`check-vmo-seal-tags`, `check-xsave-sites`; the comparers and reporters
`compare-kernel-symbols`, `carry-coverage`, `gen-coverage-justification`,
`cert-verdict`, `item-hits`, `microkernel-surface`; and the generators
`gen-partitions`, `gen-init-syscall-tables`, `gen-anchors`,
`gen-cpuinfo-names`, `gen-intel-xelp`, whose output is built into an image
or its programs (`gen-anchors` writes the UEFI loader's trust-policy blocks,
`gen-partitions` an image's `.ferrix/partitions`). Among them are the tool that carries the coverage figures from one
commit to the next (`carry-coverage`), the one that answers whether every
item commit was reviewed (`cert-verdict`), and the one that holds the build
line this audit's gates compared (`check-boot-line`). Nothing compares the
document with the directory, so a tool added without a row fails nothing.
Not checked: whether each of the 27 runs in `cargo xtask check` or only by
hand, whether xtask's own subcommands are all named, and the other 106
files under `tools/common/` one by one (the fuzz corpus seeders among them).

DO-178C §12.2 and DO-330 ask that each tool whose output is used without
being verified be identified and its qualification need judged (table A-1's
planning of the environment). (From memory, not checked against the texts.)

*Closes when* a check lists the tools under `tools/common/` and xtask's
subcommands against TOOLS.md and fails on one with no row (or on a reviewed
list of those that touch no evidence), and the 27 have their rows and
classes.

**2026-12-09, worked and not closed** (agent d08f, who did not write this
finding; reviewed with its landing). Reproduced on the audit's branch: 132
of 186 by the entry's `grep` for each file's stem. That `grep` counts a
script as named when its stem is any word of the document (`run`, `load`,
`model`, `tests`); by whole file name 146 of the 186 are unnamed, and 166 of
the 206 `.py` and `.sh` files the whole tree tracks (20 are outside
`tools/common/`). What the landing holds: `tools/common/check/check-tools-register.py`,
a step of `cargo xtask check` and `check-docs`, puts every tracked script in
exactly one of three places: a row of TOOLS.md, its file name in the row's
first cell (a mention in another tool's row or in a sentence is no row and
gives no class), the `no_row` list of `tools/common/data/tools-register.json`
with the reason it needs none, or that file's `unread` list; a new script in
none of them fails, and so does a stale entry or a name of a script the tree
does not track. The 27 have rows, with `kernel_roots.py`, the two checks
this night added, and `check-fallible-alloc.py` and `check-ferrocene-rust.py`,
which TOOLS.md had named only inside other rows and in §1's prose (found by
the landing's review, ledger 11094 B1): 32 scripts in 31 rows, five
generators in §2 and 26 rows in §3, their classes proposed from each
script's own text and confirmed by that review as a classification, which
qualifies nothing. 68 of the 208 tracked scripts have a row. `unread` holds
the other 140, which nobody has read against the question yet, three of
them named in TOOLS.md's prose (`fetch-qemu-linux.sh`, `m5-shim-map.py`,
`mount-semantics.py`) and three of them steps of `check`: it is no list of
scripts that touch no evidence, and the check does not hold it to shrinking
by itself, since its count stands in the same file; the review of that
file's diff does. So the "reviewed list of those that touch no evidence" is
not there, and xtask's subcommands are held to nothing: TOOLS.md gives
`xtask` one row. Both keep this finding open.

**2026-12-09, the 140 read and xtask's commands listed; still open until
that is on develop** (agent d08f; reviewed with its landing). The two
things the note above left:

- *The reviewed list of those that touch no evidence.* The 140 scripts on
  `unread` were read whole, in three reading passes d08f delegated; d08f
  read each script's head (ten rendering modules apart) and checked each
  row's stated consumer in the tree. Each was then asked whether a
  document under `docs/` gives anything it printed or wrote, or a rule of
  the repository takes it (ledger 11224 N1: the first answer had asked only
  who runs it, and left thirty such scripts on `no_row`, some with a
  reason that was untrue). 135 have rows in [TOOLS.md](TOOLS.md) section
  3a, with the rule the classes follow, which the review confirmed; 5 are
  on `no_row`, each with its reason and what was asked of it; `unread` is
  empty and `unread_at_most` is 0. Nobody ran a script for the reading.
- *xtask's subcommands.* `tools/common/data/xtask-subcommands.txt` lists
  the 235 commands `cargo xtask` answers. A host test of xtask fails when
  the file and xtask's table differ (in `check`, not in `check-docs`), and
  `check-tools-register.py` fails when a listed command has neither a row
  in TOOLS.md section 3b nor a reason in `xtask_no_row`. 233 are in seven
  rows by kind (the gates; `check` and its parts; the reports, with
  `bench-ipc` and `bench-rows`, whose figures a landing rule takes; the
  builders; two that write patterns; four other benchmarks; the six that
  boot Ferrix for a person), 2 have a reason. The classes are by kind,
  from each command's help line and name: no command was read for them
  one by one; the review took that as enough for this entry's clause.

Against "Closes when": *a check lists the tools under `tools/common/` and
xtask's subcommands against TOOLS.md and fails on one with no row (or on a
reviewed list of those that touch no evidence)*: the scripts since the
landing above, the commands with this one, the list reviewed with this
one; *the 27 have their rows and classes*: since the landing above. So the
clauses are met in the tree this note is written in, by d08f's reading.
The entry is not closed here: its closing is its own request, read on
develop against gate rows on develop's hash (ledger 11224 P1).

What the rows may be cited for (ledger 11224): every tracked script and
every `xtask` command is named, in a row with a class by a stated rule or
on a list with a reason, and a check fails on one that is not. Not for the
qualification of any tool, nor for a script doing what its row says (the
reading was delegated and nobody ran one), nor for what any gate proves.

What the reading found and this entry does not file: three committed
outputs held to their source by no check (the display modes' EDID tables,
the compositor's compiled shaders, the keymap files behind
`gen-xkb-tables.py`); two fetchers that check no digest
(`fetch-qemu-windows.sh`, `fetch-steam-preinstall.sh`); the N150 box's
build, which `esp-files.sh` makes from a commit with the box's desktop
branch merged in. Each is a row of `docs/BACKLOG.md`; none is in the
item's rings. One more was filed: the SysML reader drops what follows a
string that is never closed (F-142).

**2026-12-09, the check reaches programs of other endings; still open**
(agent d08f; reviewed with its landing). The certification review would
not close this entry on 2492bbb30 (ledger 11271): the check read only
names ending `.py` and `.sh`, and seven tracked programs under
`tools/common/` ended otherwise with no row (`release/desktop/run.ps1`,
`n150/card/write-card.ps1` and `write-netboot-card.ps1`,
`steam/_v2-entry-point`, `steam/ferrix_direct/run`, `steam/lsof`,
`steam/logger-0.bash`). `check-tools-register.py` now reads, under
`tools/common/`, every tracked file ending `.bash`, `.ps1` or `.c`, a
`.rs` outside every Cargo package, and any file git records executable
or whose first two bytes are `#!`; its docstring says why that reaches
every program there and what it does not reach. A program of no ending is
named in a first cell by the last two parts of its path, since a bare
`run` there is an xtask command. Fifteen self-test cases hold the rule and
those rows. The seven have rows, and so do the fourteen compiled programs
and sources the rule also reached (the gates' C test programs, the game
rig's, the board benchmarks' self-test, `load-crate.rs`); 226 of 231 have
a row, 5 a reason. The closing is its own request once this is on
develop's hash.

**2026-12-09, closed** (agent d08f, who did not write this finding; the
closing is its own request, ledger 11224 P1; the first attempt was refused
because the check read only `.py` and `.sh`, ledger 11271; reviewed with
this commit). The check as it now reads the tree is on `develop` as
83e52cc63, and on that hash, the hash `develop` holds, in the gate's
INDEX:

    d08f-pg3-docs          run: PASSED
    d08f-pg3-check         run: PASSED
    d08f-pg4-ctl-lsof      control: FIRED (host): tools/common/steam/lsof: no row in docs/certification/TOOLS.md and no entry in tools/common/data
    d08f-pg4-ctl-rule      control: FIRED (host): check-tools-register: self-test: the rule of scripts is wrong for a program of no ending with #!
    d08f-pg4-ctl-table     control: FIRED (host): tools/common/data/xtask-subcommands.txt is not the table of commands: not listed ["symbolise"]; 
    d08f-pg4-ctl-row       control: FIRED (host): cargo xtask stall-probe: no row in docs/certification/TOOLS.md section 3b and no entry in tools/
    d08f-pg4-ctl-reason    control: FIRED (host): cargo xtask symbolize: no row in docs/certification/TOOLS.md section 3b and no entry in tools/co
    d08f-pg4-ctl-script    control: FIRED (host): tools/common/fetch/fetch-steam-preinstall.sh: no row in docs/certification/TOOLS.md and no entry

`d08f-pg3-docs` prints "check-tools-register: 231 tracked scripts: 226
with a row in docs/certification/TOOLS.md, 5 read and needing no row, 0
unread; 236 xtask commands: 234 with a row in section 3b, 2 needing none;
every one is in exactly one place".

Against "Closes when", clause by clause:

* *a check lists the tools under `tools/common/` and xtask's subcommands
  against TOOLS.md and fails on one with no row:* `check-tools-register.py`
  lists every tracked `.py` and `.sh`, and under `tools/common/` every
  tracked file ending `.bash`, `.ps1` or `.c`, a `.rs` outside every Cargo
  package, and any file executable or opening with `#!` (its docstring
  argues why that reaches every program there, and names what it does
  not reach); and every name of `tools/common/data/xtask-subcommands.txt`,
  which a host test of xtask holds to xtask's table. It fails one with
  neither a row nor a reason: `ctl-lsof` (a program of no ending),
  `ctl-script`, `ctl-row`, `ctl-reason`; `ctl-rule` shows the rule itself
  is held by the self-test; `ctl-table` the list.
* *(or on a reviewed list of those that touch no evidence):* `no_row` (5)
  and `xtask_no_row` (2), each reason saying what was asked, reviewed
  (ledger 11224, 11256); `unread` is empty.
* *and the 27 have their rows and classes:* since 7728ca1fa.

What this closing does not say (ledger 11224): that any tool is
qualified; that a script does what its row says (the reading was
delegated, and nobody ran a script); what any gate proves; or that a
class is right beyond the review of the landing that wrote it. The check
reads that a row or a reason is there, never that it is true. Programs of
other endings outside `tools/common/` (the git hooks) are not read.
xtask's builder half is T3 with no operational requirements, which F-19
carries. The verdict lines are in the gate host's `INDEX`, in no
repository (F-134).

### F-137 — this register's counts are held by nothing, and the README has disagreed with it at both audits
*State: closed.*

**Minor**, opened 2026-12-09 (the second DO-178C audit, of `develop` at
e29336d25, agent d08e, ledger 11016). **Closed 2026-12-09** by
`check-findings-register.py`, on `develop` since 7728ca1fa; the closing
paragraph is the last of this entry.

At e29336d25 this file's head says 37 open and 91 closed of 128, which the
headings and the entries bear out (128 `### F-` headings; each of the 37
ids in the severity lists reads open in its own entry). The
[README](README.md) said "37 open findings and 88 closed, of 125". Round
one found the same kind of disagreement (the severity row had summed to 22
of 33 open, ledger 10024 K6). The head sentence, the severity row, its id
lists and the README's line are each written by hand at every filing and
closing; no check reads the headings. Six open findings (F-61, F-71, F-72,
F-75, F-76, F-115) sit below the "## Closed" heading, so the file's own
sections do not give the count either.

*Closes when* a check derives the open and closed counts and the severity
row from the entries (each entry stating its state in a form the check
reads) and fails this file's head or the README's line when they differ,
and the six entries are moved or the heading renamed.

**2026-12-09, worked** (agent d08f, who did not write this finding; reviewed
with its landing). Reproduced: 128 headings and a head of 37, 91 and 128 at
e29336d25 against the README's 37, 88 and 125; on the audit's branch 135
headings and 44 ids in the head's lists, each read against its entry (F-57
says closed in its second bold phrase, not its first; no other entry's head
is unclear). Of the six open entries, F-61, F-71 and F-72 stood directly
under "## Closed" and F-75, F-76 and F-115 under a second
"## F. Organisational" heading that 6c780c88c had pasted into it. What the
landing holds: every entry states its state on the line under its heading,
and `tools/common/check/check-findings-register.py`, a step of
`cargo xtask check` and `check-docs`, derives the counts from those lines
and fails the head's sentence, the severity row, its id lists or the
README's line when one differs, and an open entry under "## Closed"; the
six entries are moved to sections A, B and E and the second heading is
gone. Run on this file as the audit left it, the check gave 148 problems:
135 entries with no State line, and the counts that follow from that.

**Closed 2026-12-09** (agent d08f; the certification review allowed the
closing once the check was on `develop`, ledger 11094; this closing's own
review is named in the message of the commit that made it).
Against *Closes when*, clause by clause, on `develop` at 7728ca1fa, the
hash that landing left:

* *a check derives the open and closed counts and the severity row from the
  entries, each entry stating its state in a form the check reads:*
  `check-findings-register.py` reads the State line under every heading. It
  is a step of `cargo xtask check` and of `check-docs`, and both passed on
  7728ca1fa (gates `d08f-b2-check` and `d08f-b2-docs`).
* *and fails this file's head or the README's line when they differ:* two
  controls on the same hash, each a one-line change the check had to
  refuse by its own message. The README's "44 open findings" made 45:
  `d08f-b2-ctl-readme` FIRED, "README.md: says 45 open findings and 91
  closed, of 135; the register's entries give 44, 91 and 135". The severity
  row's Major count made 19 and Informational 1: `d08f-b2-ctl-row` FIRED,
  "the severity row says 19 open Major; the entries give 20". The check's
  self-test plants sixteen such changes, the head's sentence and an id
  list among them.
* *and the six entries are moved or the heading renamed:* moved, in the
  same landing; the check fails an open entry under "## Closed".

What this closing does not say: that a finding's State line is true. The
check reads what an entry states, not whether the finding is in fact open
(its own docstring says so); that stays with whoever files or closes, and
with the review of that landing. The verdict lines are in the gate host's
`INDEX`, which is in no repository (F-134).

### F-00 — the kernel had no structural coverage measurement
*State: closed.*

**Closed 2026-09-25** by `tools/common/gen/coverage-report.py` and the
`FERRIX_QEMU_PLUGIN` hook. Superseded by F-10 to F-13, which are about the
*level* of coverage rather than its absence.

### F-0A — the certified item's SOUP was unenumerated
*State: closed.*

**Closed 2026-09-25** by `tools/common/gen/gen-soup.py`, which measured it as empty and
now fails the build if that stops being true.

*2026-11-25, the closure kept as written:* what was measured was the Cargo
graph, which is empty of external crates and still is. The toolchain's
libraries are in no graph, so this finding never asked about them and its
closure says nothing of them: they are F-119, a finding of its own and not
this one reopened, because what closed this, an enumeration of crates, is
still true and still gated.

### F-70 — a tmpfs read could sleep holding its inode's spin lock, and every stat and listing of the file convoyed on it
*State: closed.*

**Found 2026-10-10, closed 2026-10-11** (found by the steam-stall work on
Steam's staging stall; numbered by the certification consultant, ledger
2026-10-10 lines 642-643; reviewed at ledger 2026-10-11 line 731; pre-existing since `memory.high` reached tmpfs reads, b97f4db71,
and the plain ticket lock 875b66f3b left on a tmpfs inode).

*Is:* **Major**, the load ring (`ferrix-vfs` tmpfs, `fs/pages.rs`), every
architecture. A tmpfs inode's `state` stayed a plain ticket lock when the
rest of `ferrix-vfs` became preemption-holding on 2026-10-03, because a
truncation cut mappings under it. Every data operation held it across its
pages: `read_at` across `VmoPages::read`, which calls `oom::throttle`,
which sleeps when the reader's job is over `memory.high` and reclaim finds
nothing to take ("must be called with none held"); `write_at` across frame
commits; `set_len` across the decommit and TLB shootdown. A sleeping or
preempted holder, and a waiter preempted as its ticket came up, kept every
other processor spinning in the lock.

The evidence: `cargo xtask test-steam-game` on KVM, Steam's 32-bit client
with about eighty staging threads: its download stood still at 4.8 of
84 MB for as long as it ran, 100% of the guest's time in user mode by
`top`, and 31 of 40 `info registers -a` samples over four vCPUs at one
address, CPL 0, interrupts on: `SpinLock<tmpfs::State>::acquire` inlined
in `tmpfs::Node::metadata`, one more in `read_dir`
(~/ferrix-logs/steam-stall/). A `find` over the directory from another
process never returned (docs/STEAM.md §7).

*Fix (consultant OK IF A1-A7, ledger 642; code review OK IF T1-T6, ledger
731):* a regular file's data
operations take a sleeping I/O lock first (`FileIo::io`, over the
scheduler's parker), and `state` became the crate's preemption-holding
spin lock covering only words and maps (MEMORY-AND-TIMING.md §2.2l). With
it, the same run installed Teeworlds: 84 MB downloaded and 234 MB staged
in 26 s, and the walk over the files returned at once. That run is
supporting evidence; what closes the finding is the build and its controls.

*Closed by the build.* Stage 13's `/check-rt` reads a tmpfs file throttled
at `memory.high`, and stage 8's fs check requires the kernel's store to lend
the scheduler's parker (`check_tmpfs_io_sleeps`). Three `fleet/gate.sh
control --expect` runs, `test-boot --arch x86_64 --accel kvm`, each FIRED:
`stall-f70-ctl2` on 86085f3a4, `pages.read` put back under `state`: FX-0503,
a task tried to block while holding a lock that disables preemption;
`stall-f70-ctl3` on 86085f3a4, `io` taken under `state`: "a sleeping lock
was taken where a task may not block"; and `stall-f70-ctl-t2` on a4770a15d,
the kernel store's `parker` override removed so that the spinning default
lends: stage 8 stopped the machine, "tmpfs's store lends a parker that is
not the scheduler's". a4770a15d's product and check files are the
landing's but for two doc comments in `tmpfs.rs` that no longer link the
private `FileIo` (rustdoc refused the links; no code moved); 86085f3a4's
differ from a4770a15d's by one host test in `ferrix-vfs`'s `tests.rs` only. An earlier control, `stall-f70-ctl1` on a31cb409c, did not
fire and is not cited.

### F-73 — the kernel never set `CR4.MCE`
*State: closed.*

**Found 2026-10-14, closed 2026-10-14** (found by the certification
consultant m0-b-cert reading `docs/microkernel/M0-B-PROPOSALS.md` §3, the
`smt=off` plan, P1; reserved at ledger 2026-10-14; pre-existing since the
x86-64 bring-up).

*Was:* **Moderate**, the certified item, x86-64. Nothing in the kernel set
`CR4.MCE`. The UEFI loader keeps the `CR4` boot services ran with and adds
`PGE` alone (`src/boot/common/uefi/src/arch/x86_64.rs`), and every
secondary took a copy of the boot processor's (`smp.rs`, `CpuStarter::new`
and `secondary_start`). So the bit was whatever firmware had left at
`exit_boot_services`, on every processor alike, and nothing ensured,
checked, recorded or assumed it. The machine-check gate, its interrupt
stack (L.x86_64.83), the paranoid entry's FX-9005 stop and
`COVERAGE-RESIDUAL`'s argument for `paranoid.rs`'s machine-check line held
only where firmware had set it. Where it had not, an uncorrectable error
put the processor into shutdown (Intel SDM: a machine check with `CR4.MCE`
clear), on most platforms a reset with no report, and an Intel
machine-check broadcast takes every processor there at once. The objective
it bore on: the fail-stop on a detected hardware error (H.FAIL.1; IEC
61508-3 7.4.2's defined safe state, IEC 62304's handling of a detected
failure) was met without evidence.

*Closed by:* `cpu::enable_machine_check` sets `CR4.MCE` on every processor
whose `CPUID` offers the exception, in every build and profile
(L.x86_64.175). The boot processor sets it in `init_traps`, after
`gdt::init` has loaded its TSS with the machine check's stack and
`trap::init` its IDT, and its boot line says what firmware had left. A
secondary starts from the boot processor's `CR4` with the bit taken out,
in the trampoline's header and in the copy it adopts, and sets its own after
`gdt::init_secondary` has loaded its TSS and its IDT is in, before
`apic::init_this_cpu` and before any program runs there. Each bring-up that
reads the bit set is counted.

*Checked by the build:*
- **Stage 4's `check_machine_check_enabled` (L.x86_64.175, the `mce`
  line).** After every processor is online, each reads its own `CR4` and
  must find `MCE` set, and the bring-up count must equal the processors. A
  secondary whose bring-up did not set it reads clear whatever firmware
  did, so the check does not rest on the firmware. A processor whose
  `CPUID` hides the machine-check exception fails it too: the stop on a
  hardware error rests on the exception, so a machine or hypervisor
  without it is refused, not run unprotected.
- **`cargo xtask test-mce`.** After stage 4, QEMU's monitor injects an
  uncorrected error into each processor in turn, the last first (`mce
  <cpu>`; QEMU refuses the broadcast, `-b`, on the gates' processor models),
  and the kernel must stop with FERRIX-PANIC and FX-9005; a processor with
  the bit clear would make QEMU take a triple fault instead, under KVM
  (`m0f73-mce-kvm`) and TCG (`m0f73-mce-tcg`).
- **Negative control, FIRED:** `enable_machine_check`'s write of the bit
  removed, so no bring-up sets it: stage 4 stopped the machine, "a
  processor reads CR4.MCE clear: a machine check there would shut it down
  unreported" (`m0f73-ctl-nomce`, x86-64 under KVM).

`COVERAGE-RESIDUAL`'s argument for the machine-check line now names the
bit, the check and the gate; the new code is owed to the next x86-64
coverage run (`coverage-owed.json`).

### F-77 — a wake that drained a waiter as it was listed was lost
*State: closed.*

**Found 2026-10-16, closed 2026-10-16** (found by po-pipe chasing the
BACKLOG row on `wget | head`; numbered by its certification consultant,
ledger 2026-10-16 line 1898; pre-existing since 5d5b4f960, as F-69).

*Was:* **Major**, the certified item, every architecture.
`WaitQueue::wait_sliced` pushed its task on the waiter list, let the list's
lock go, and only then marked it `BLOCKED`. A wake that drained the entry
in between found the task runnable and did nothing. When the change that
wake brought did not yet meet the wait's condition, the last look failed
and the task blocked on no list, and every later wake missed it. A pipe's
waits trust their wakes, so it was for good: a writer of 4 KiB waiting on a
full pipe was drained by its reader's 1 KiB read, found too little room,
and slept on while the reader waited for bytes. `wget -O - URL | head -c
64MiB` stopped so with both asleep under load (Endfield's launcher video
playing, 2026-10-15). F-69 closed the half of this race where a switch
came inside the window; this is the other half, with no switch at all.
`wait_on_any` had the same order and lost only a recheck.

*Now:* the single-queue wait takes the last-look hold first and marks its
task `BLOCKED` under the list's lock, with the listing and the deadline,
so a waker, which drains the list under that lock, finds every entry it
takes blocked and makes it runnable; a failed last look then blocks a
runnable task, which stays current and lists itself again. `wait_on_any`
marks the task before its listings, a latency change: a missed drain there
cost one recheck, which its recheck already bounded.

*Checked by the build:* **stage 5's
`a_waiter_drained_as_it_is_listed_is_woken` (L.sched.73).** A trusting
waiter on another processor is held just after its listing by the wait's
meet (`wait::arm_listed_meet`, one relaxed load a pass when not armed);
the checker wakes its queue there with the condition false, lets it go,
then wakes it again with the condition true, and the waiter must finish.
Every multi-processor boot prints "a wake that drains a waiter as it is
listed: woken again by the next". The negative control, the mark moved
after the list's lock, FIRED on x86-64 under KVM (`pipe-epipe-c1-kvm`):
"control: FIRED (panic): 4.04 | FERRIX-PANIC stage 5 self-check failed: a
wake that drained a waiter as it was listed left it blocked on no list:
the next wake missed it". Supporting only: the `test-net` repro of
`~/ferrix-logs/pipe-epipe/` (KVM, `--release --smp 4`, three spinners)
stuck 1 of 15 times before and 0 of 30 after.

### F-78 — a throttled task's looks were charged to the quota they waited out
*State: closed.*

**Found 2026-10-16, closed 2026-10-16** (found by po-fl-cg chasing stage
13's cgroupfs flakes; numbered by its certification consultant, ledger
2026-10-16 line 1938; introduced by 714f27bef, the millisecond look the
ledger asked for as C2).

*Was:* **Minor**, the certified item (`sched::throttle_current`), every
architecture. A task held by `cpu.max` slept to its period's end in slices
of a millisecond, waking at each to ask whether a kill, a signal or a stop
was for it. Each look ran in the kernel and was charged to the job whose
quota it had used up, so a throttled job went on using the processor past
H.QUOTA.10's "no more than cpu.max allows": two counting threads under
`cpu.max 20000 100000` measured 255 to 286 thousandths of the wall clock on
an idle host (ARMv7-A and x86-64 TCG, three boots each, gate tags
`flcg-xA-*`), and on loaded hosts, where each look takes more of an
emulated processor's clock, 714 to 1050 (the BACKLOG's "was not held to a
fifth of a processor" rows, ARMv7-A, AArch64 and x86-64 KVM).

*Now:* the task sleeps to its period's end on a queue nothing else wakes,
cut only by a wake of the task itself, which every kill, signal and stop
is posted with (`work::notify`), and asks then. The same share measures 209
to 210 thousandths (`flcg-xB-*`): the quota and one tick. The cost: a wake
missed there would hold a task to its period's end, where it held it a
millisecond.

*Checked by the build:* stage 13's `killed_throttled` (L.sched.3) still
requires a `SIGKILL` to end a throttled program within a quarter of a
second, and its negative control, the wait's `leave()` taken out, FIRED on
ARMv7-A (`flcg-ctl-kill-a32`) and x86-64 under KVM (`flcg-ctl-kill-x86`).
*Closed by argued evidence for the charge:* the measured shares above.
**Residual:** H.QUOTA.10's criterion (stage 13's `measured`, at most two
thirds of a processor) passes the old figures too, so no build check fails
if the looks come back; a BACKLOG row asks for a tighter bound that holds
under load.

### F-79 — CR0.NE was firmware's, and the N150's firmware leaves it clear
*State: closed.*

**Found 2026-10-17, closed 2026-10-17** (found by the N150 session when
stage 3 stopped the customer's box with self-checks on; numbered by its
certification consultant, ledger 2026-10-17 line 2098; pre-existing since
the x86-64 port).

*Was:* **Moderate**, the certified item (`arch::x86_64`), x86-64 only.
Nothing in the kernel wrote `CR0`'s x87 controls. The loader keeps the
`CR0` boot services ran with and adds `WP` alone, and every secondary's
trampoline loaded the boot processor's `CR0` as it was, so `NE`, `MP`,
`EM` and `TS` were whatever firmware left. The Intel N150's AMI firmware
(SOYO M4 Pro) hands over with `CR0.NE` clear: an unmasked x87 error there
goes out on the legacy `FERR#` line instead of raising `#MF`, so
`L.x86_64.77` (`#MF` gives `SIGFPE`) was not met on that machine. Stage 3
said so -- "CR0.NE is clear, so an x87 exception is not an exception"
(FX-0301) -- but the box normally boots with `ferrix.checks=skip`, and
QEMU's firmware sets the bit, so no gate saw it. Stage 3's look ran on the
boot processor alone.

*Now:* `cpu::take_x87_controls` sets `NE` and `MP` and clears `EM` and
`TS` on every processor at its bring-up, before it saves or restores a
program's x87 or vector state and before any program runs there: the boot
processor in `init_traps` after its IDT, each secondary in
`secondary_start` before `XCR0`. A secondary's trampoline copies the boot
processor's `CR0` with `NE` taken out, so its reading rests on its own
bring-up (`L.x86_64.178`). The boot line says what firmware left.

*Checked by the build:* **stage 4's `check_x87_controls`
(`L.x86_64.178`)**: every processor reads its own `CR0` with the four
controls as written, and every bring-up was counted, before the first
program runs anywhere (the `x87` line). Stage 3's look at `CR0.NE` stays.
Three negative controls, each clearing `NE` since QEMU's firmware sets it,
FIRED on x86-64 under KVM: A, the write removed and `NE` cleared, the
N150's handover emulated (`cr0ne-ctl-a`, stage 4); B, the secondaries' own
write removed (`cr0ne-ctl-b`, stage 4); C, `NE` cleared just before stage
3's look (`cr0ne-ctl-c`, stage 3). *On hardware:* the N150 booted with
self-checks on, this change's kernel source (test commit 00083338b), said
"CR0.NE set, which firmware had left clear", read the controls on 4 of 4
processors in stage 4, and stage 3's x87 program ended with `SIGFPE`
(`~/.local/share/ferrix/n150-linux/evidence/cr0ne-n150-pstore-2026-10-17.log`
on the gate host).

**Same class, recorded and not fixed.** Two more control bits are still
firmware's. (a) `CR0.AM`: with it set a program's `EFLAGS.AC` raises `#AC`
(`SIGBUS`), with it clear it does nothing; Linux sets it and OVMF leaves it
clear, so what a program sees differs by firmware -- the owner's decision.
(b) `CR4.OSFXSR` and `CR4.OSXMMEXCPT`: `cpu::read_vector_controls` and the
switch assume `OSFXSR`, and with `OSXMMEXCPT` clear a SIMD floating-point
exception is `#UD`, `SIGILL` rather than `SIGFPE`. UEFI requires both on
x64. Each is to be set and checked on every processor as this one is, or
stated as a firmware assumption in SAFETY-MANUAL's hardware assumptions;
a BACKLOG row holds both.

### F-80 — stage 10's breach check assumed every command bit writable
*State: closed.*

**Found 2026-10-17, closed 2026-10-17** (found by the N150 session when
stage 10 stopped the customer's box with self-checks on, pstore log
`cr0ne-n150-pstore-2026-10-17.log` line 335; numbered by its certification
consultant, ledger 2026-10-17 line 2220, Q1; pre-existing since W7's
fallback landed).

*Was:* **Minor**, verification, the certified item
(`device::config_check`, core code that runs in the default
configuration). This affects x86-64 bare metal, and any machine with
neither edu nor virtio. W7 (`L.device.25`) rewrites a function's `INTx`
Disable behind the kernel and requires `verify_config` to find the rewrite
and turn bus mastering off. Its fallback subject, used when there is
neither edu nor virtio, was the first function with configuration space.
On the Intel N150 (Alder Lake-N) that is the host bridge, 00:00.0. Its
command register reads 0x0006 with Interrupt Pin 0: `INTx` Disable is
read-only 0, and memory and Bus Master Enable are read-only 1. The rewrite
never landed and bus mastering could not go off, so the boot stopped at
FX-1011. W7's evidence rested on QEMU's write masks alone, an emulator
property stated nowhere. The box normally boots with `ferrix.checks=skip`,
which hid it.

*Now:* the check's own mapping, never the kernel's paths under test, is
used to probe each candidate. Its command register must take `INTx`
Disable flipped. Only then is Bus Master Enable probed, both ways, and the
register is put back as found. A candidate that fails is passed over and
counted. Beyond edu and virtio, whose command register the kernel minted,
the candidates leave out bridges and display functions and any function
found not mastering. Mass storage and serial bus controllers go last. The
`config` line names the subject and the count.

*Checked by the build:* on x86-64 (edu), AArch64 and ARMv7-A (virtio), W7
found and refused its rewrite. These negative controls FIRED on x86-64
under KVM:
* every candidate refused fails xtask's W7 expectation (`s10pci2-ctl-probe`);
* edu alone refused moves W7 to the next candidate with 1 passed over
  (`s10pci-ctl-skip-edu`);
* `command_breach` never reporting fails W7 (`s10pci2-ctl-cmd`);
* `verify_config` not comparing is caught earlier by `L.device.36`'s check
  (`s10pci-ctl-verify2`).

*On hardware:* owed, in a BACKLOG row: a checks-on N150 boot of this
kernel source, with W7's line naming its subject and stage 10 passing.

*See also* F-83: the same assumption in stage 10's block ring check, which
this fix did not cover.

### F-83 — stage 10's block ring check assumed its subject's bus mastering could be turned off
*State: closed.*

**Found 2026-10-17, closed 2026-10-17** (found by the N150 session on the
hardware run F-80 owed, pstore log `hwp-a06035a72-n150-pstore.txt` lines
348-350, image a06035a72 on main 95e49aaff; numbered by its certification
consultant, ledger 2026-10-17 line 2260, Q2; pre-existing since the block
ring check took the first PCI function as its subject).

*Was:* **Minor**, verification: the stage 10 block ring self-check
(`interfaces/block_ring/check.rs`, run by the item's `stages_check.rs`).
This affects x86-64 bare metal, and any machine whose first PCI function is
a host bridge with Bus Master Enable fixed at 1. The check drives
`device_quiesce` through a driver's life and death (`L.quiesce.*`) and
requires the quiesce to turn the subject's bus mastering off. Its subject
was the first PCI function. On the Intel N150 that is the host bridge,
00:00.0, whose Bus Master Enable reads 1 whatever is written. The quiesce's
`disable_dma` recorded bus mastering off, `verify_config` read the command
register back as 0x6 where 0x2 was minted and refused the node, and the
quiesce answered `BAD_STATE`. That is the kernel's correct answer for a
function whose DMA cannot be turned off, so the boot stopped at FX-1004 on
conforming hardware. The check's evidence rested on QEMU's write masks
alone, the emulator property F-80 found in W7.

*Now:* the check's own mapping, never the kernel's paths under test, is
used to probe each candidate. Its Bus Master Enable must go off and on, and
the register is put back as found. A candidate that fails is passed over
and counted. Host bridges come first, so every QEMU machine keeps 00:00.0.
The other candidates leave out bridges, display functions, the holder of
the lent framebuffer, refused nodes and any function found not mastering.
Mass storage and serial bus controllers go last. With no subject the check
says so and is not run. The `ring` line names the subject, its identifiers
and the count passed over. The subject is left with bus mastering off, and
`ConfigState` agrees. A driver that later claims it turns bus mastering on
through `enable_dma`. `device_quiesce`, `verify_config` and the rest of the
item are unchanged.

*Checked by the build:* on x86-64 under KVM, AArch64 and ARMv7-A the
subject is 00:00.0 with 0 passed over. A control branch,
`blockring-n150-ctl`, makes every host bridge's Bus Master Enable read 1, as
on the N150. These ran on x86-64 under KVM:
* main with that emulation in `set_bus_master` FIRED with the N150's panic,
  "quiescing a device whose driver died failed", after "pci 0000:00:00.0
  refused: COMMAND reads 0x7 where 0x3 was minted"
  (`brn150-ctl-main-hardwired`);
* the fix with the emulation PASSED, with "its rings made for pci
  0000:00:05.0 (1b36:0005, class 00ff00), after 1 function(s)": QEMU's
  `pci-testdev`, which no driver claims (`brn150-ctl-fix-hardwired3`);
* with the probe always answering yes it FIRED with the N150's panic again
  (`brn150-ctl-probe-off`);
* the quiesce not turning bus mastering off FIRED: "a device quiesced after
  its driver died still had bus mastering on"
  (`brn150-ctl-quiesce-keeps-bm`). Making `disable_dma` a no-op instead is
  caught earlier, by "DMA turned off left the function's bus mastering on".

*On hardware:* owed, in a BACKLOG row: a checks-on N150 boot of this
kernel source, with the `ring` line naming its subject with at least 1
passed over and stage 10 passing. That boot also says whether the subject
has a driver in that image and whether it came up.

### F-90 — the page cache's life was tied to the dentry queue's count of names
*State: closed.*

**Found 2026-10-18, closed 2026-10-18** (found by the n150 pagecache-evict
session from the customer's N150, `~/.local/share/ferrix/n150-linux/FINDINGS.md`,
"Page cache evicted whole under a write at the floor"; numbered by its
certification consultant, ledger 2026-10-18 line 2336, Q2; pre-existing since
btrfs files' pages lived in their inodes and the dentry cache was a bounded
queue).

*Was:* **Major**, availability. A disk file's page cache lives in its inode,
and a btrfs inode was held only by its dentries and open files (the mount's
inode map is weak). The VFS's dentry cache keeps at most 4,096 dentries
nobody holds, oldest out first. So every name looked up or made pushed one
old dentry out, and when a cached file's came to the front its inode went,
and with it every cached page of the file. On the N150, with 16 GB of game
files cached, a full-speed `tar` unpack onto `/data` took `Cached` from
15.97 GB to 0.13 GB in about 13 s, and the box answered slowly for 16 to
27 s. The count of names, not memory, decided how much of the cache stayed.

*Now:* the queue hands a dentry it lets go of to a set beside it while its
file holds cached pages (`Inode::holds_cached_pages`; btrfs's read-only and
writable inodes; a writable file with no name is never kept). The set is a
vector each dentry knows its place in. It grows fallibly with no lock held,
and a dentry it has no memory for is dropped as before and counted. Each
lookup that misses looks at two kept dentries again and lets go of those
whose pages are gone. Unlink, `rmdir`, a rename over a name and unmount take
theirs out at once (unmount in one hold over the set, after the queue's
lock is let go). Reclaim's walk of the cache list (`user::cache::reclaim`)
no longer copies the list each call. It takes one entry at a time, and
while it walks the list is never closed up, so each pass still goes once
round (L.object.191).

*Checked by the build:* `test-btrfs-pressure`'s `evict` boot (x86-64, KVM,
768 MiB) fills the cache to the floor and makes 8192 small files, and fails
if `Cached` falls below half.
* With the fix it PASSED: 695880 kB before, 665464 kB at its least, probe
  1 cs (`pce-pressure`).
* With the set never keeping it FIRED: 695884 kB before, 55524 kB after
  (`pce-ctl`).
* Bare transcripts at 4 GiB: main 4010940 to 55508 kB; the fix 4010920 to
  3980204 kB.
* Host tests: ferrix-vfs `dentries_of_files_with_cached_pages_are_kept_until_the_pages_or_the_name_go`;
  ferrix-btrfs-vfs `a_cached_file_outlives_its_dentry_leaving_the_queue`
  (unmount releases the kept dentries) and
  `an_unlinked_kept_file_goes_with_its_last_user`.

*Residual:* kept dentries are let go only by lookups that miss (two each),
never by reclaim, since `user::cache` cannot call up into the VFS. A job's
dentry and inode heap therefore stays charged after reclaim took the pages,
until lookups go round the set; a workload that only hits never trims it.
That heap is memory reclaim cannot give back at `memory.max`. Before, the
queue bounded it at 4,096 dentries machine-wide. A BACKLOG row owes a
reclaim-driven release, such as a hook the VFS registers downward. The box's
16 to 27 s stall is not shown in QEMU; it is argued to follow the drop, and a
BACKLOG row owes the box run.

### F-91 — an ended process's end could be seen before its memory was given back
*State: closed.*

**Found 2026-10-21, closed 2026-11-04** (found by the product owner's bisect
of `test-container` on AArch64, 3 of 3 on 68cc4a702; numbered by the
certification consultant, ledger 2962; pre-existing, reproduced on 336e03bca).
Moderate. FRU_RSA.1, H.QUOTA.6 and H.QUOTA.12; x86-64, AArch64 and ARMv7-A.

`wait4` or `wait_for_exit` could return while a dead process's frames still
counted against its job, because they went with the last reference to its
space: the ending task's own, after its switch, or the zombie's, until the
reap. A parent reaping an OOM-killed child in the same cgroup was then refused
its next charged allocation at the limit the child had filled, so L.object.103's
"emptied at once rather than at its parent's wait" did not hold for the load's
exit path.

*Fix:* `Process::release` unmaps the user half before anything tells a waiter,
as Linux's `exit_mm` runs before `exit_notify`, its allocations charged to
nobody. The item's own OOM path (`kill_within`'s ended-victim branch) stays for
a victim that has not reached release, and the quota check keeps driving it.

*Checked by the build:* stage 13's OOM check requires the held victim's space
to hold no page and the cgroup's `memory.current` under 256 KiB of the 1 MiB it
filled; stage 9's `object::check` requires the same of a native process whose
handle is held, when the watch on it fires. Controls with the unmap removed
FIRED on AArch64 and on x86-64 under KVM: see the landing's message.

### F-92 — root could move a driver out of the job whose kill ends it
*State: closed.*

**Found 2026-10-23, closed 2026-10-23** (found by the gpu-opaque session
while answering its consultant's S1, ledger 3198; numbered by the
certification consultant at ledger line 3233; pre-existing on main for every
driver since devmgr's jobs became cgroups, C8).

*Was:* **Moderate**, all three architectures. The kernel never revokes an
`IoMapping`; what ends a dead driver's register reach is devmgr's kill of
its job, which ends every process holding one. cgroupfs's move rule asked
only for write access to the common ancestor's `cgroup.procs`, which a
privileged writer in the initial cgroup namespace has, and
`Process::move_to` refused only killed or removed jobs. On the gate's image,
as root: `/proc/434/cgroup` read `0::/drivers.slice/job-10244/job-10246`
for the GPU's worker, `echo 434 > /sys/fs/cgroup/cgroup.procs` succeeded,
and it read `0::/` after
(`~/.local/share/ferrix/logs/gpu-opaque-s1-2026-10-23/serial.log`, lines
436-440). The moved process survives the job's kill.

*Now:* sealed jobs (`docs/CGROUPS.md` §3.3). A job made with `JOB_SEALED`,
or inside a sealed job, is sealed before it is listed in its parent and
never unsealed (`L.object.250`); `Process::move_to` refuses a started
process out of, into or within a sealed tree, `EPERM` to every writer
(`L.object.248`); a sealed member starts processes only within its tree and
nobody starts one in a sealed job from outside it but by native
`process_create` (`clone3` `EPERM`, `L.object.249`; `process_create`
`ACCESS_DENIED`, `L.object.251`); the kernel makes `drivers.slice` sealed and
devmgr makes every driver's job with `JOB_SEALED` (`L.device.54`).

*Checked by the build:* stage 13's cgroupfs check (`sealed_check.rs`) and the
sysfs check after devmgr, on all four boots; and `test-restart --boot
intel-keeper`, whose root move of the worker now answers `EPERM`. Negative
controls, each `gate.sh control --expect`, on c664460af: the move refusal
removed (`sealed-ctl-moveto`), the sealed member's start rule removed
(`sealed-ctl-member`), inheritance removed (`sealed-ctl-inherits`),
`drivers.slice` made unsealed (`sealed-ctl-slice3`): each `control: FIRED
(panic)`, the first three at stage 13's cgroupfs check ("root's write
moved a process out of a sealed job", "a sealed member may start a process
outside its tree", "JOB_SEALED, or a job made inside a sealed one, did not
seal exactly") and the fourth at the sysfs check ("a job in drivers.slice
is not sealed"). On 1fb935294, process_create's refusal removed
(`sealed-ctl-pcreate`) FIRED (panic) at the same stage 13 check ("a sealed
member's process_create outside its tree was not ACCESS_DENIED"). The S1
row cannot fire alone: any mutation that would let
the worker out stops the boot at those checks first; on main, before the
fix, the same probe moved the worker.

*Residual:* a driver can still pass its `IoMapping` over a channel to a
process outside its tree; AoU-35 assigns that to the driver.

### F-94 — a program's int3 on x86-64 was a general protection fault
*State: closed.*

**Found 2026-10-23, closed 2026-10-23** (found from Endfield's two crash
dumps under Wine on the N150; numbered by the certification consultant at
ledger line 3409; pre-existing since the x86-64 trap table).

*Was:* **Minor**, x86-64, `H.TRAP.4`, `L.x86_64.81`. `trap::init` gave a
DPL-3 gate to the legacy system call's vector alone. The processor checks
the gate's DPL for `int3` and `into` as for `int n`, so a program's `int3`
raised `#GP` (error code `0x1a`) and ended it with `SIGSEGV` and no
address, where Linux sends `SIGTRAP`; `fault_signal`'s `SIGTRAP` for vector
3 was never reached from ring 3. Wine reads trap 13 and reported
`EXCEPTION_ACCESS_VIOLATION` (0, -1) for Unity's deliberate `int3` at
`UnityPlayer.dll+0x28267b`, so the program's own
`__except(EXCEPTION_BREAKPOINT)` never matched and Endfield crashed. An
i386 program's `into` was `#GP` in the same way. `L.x86_64.81` already
said ring 3 could raise "int $0x80 and the breakpoint": the statement was
false, and no check read the table.

*Now:* `#BP`, `#OF` and `int $0x80` have DPL-3 gates and every other
vector DPL 0, as Linux's system gates (`arch/x86/kernel/idt.c`, `SYSG`);
neither new one uses an interrupt stack, as on Linux, and the kernel's own
`int3` takes its path unchanged. The signals were Linux's already:
`SIGTRAP` and `SIGSEGV` with `SI_KERNEL`, trap 3 and trap 4
(`L.x86_64.209`, `L.x86_64.210`; `L.x86_64.81` restated).

*Checked by the build:* stage 3's `int3` line (a 64-bit handler reads
`SIGTRAP`, `SI_KERNEL`, trap 3 and `rip` past the `0xcc`, and resumes),
`into` line (an i386 handler reads `SIGSEGV`, trap 4 for `into` and
`SIGTRAP`, trap 3 for `int3`) and `gates` line (all 256 gates read, DPL 3 on
3, 4 and `0x80` alone). Negative controls, `gate.sh control --expect`,
x86_64 under KVM, on 9647eb130: both gates back to DPL 0 -- `control: FIRED
(panic): 13.46 | FERRIX-PANIC stage 3 self-check failed: a program's int3
was a general protection fault, not a breakpoint`; `#OF`'s alone --
`control: FIRED (panic): 15.05 | FERRIX-PANIC stage 3 self-check failed: an
i386 program's into was not trap 4, or its int3 not trap 3`; vector 5 also
at DPL 3 -- `control: FIRED (panic): 13.29 | FERRIX-PANIC stage 3
self-check failed: a gate's DPL is not as on Linux: ring 3 raises #BP, #OF,
int $0x80 alone`.

### F-93 — a kernel log reader could be handed a line cut short or run into the next
*State: closed.*

**Found 2026-10-23, closed 2026-10-23** (found by lode's test-log row on
aarch64 with four processors; numbered by the certification consultant at
ledger line 3391; introduced by 4c3087f43, the kernel log's lines, reviewed
at ledger line 3366).

*Was:* **Minor**, all three architectures, `H.TRAP.13`. A line of the log
began (`Lines::note`) only after its first byte was recorded, and
`Lines::line` judged the last line whole by the writers' `open` flag, then
took a log count read earlier as its end. Between the two a writer could
record bytes of a line not yet begun, or the reader see the flag at 0 from
a break or from the newline before. Two symptoms: `/dev/kmsg` handed out
record 807 as `lod` while the port had `lode flood 508` (the line's end
before its own end); and a line a `/dev/kmsg` record followed came out run
together with it, `getty: starting /bin/shlode flood 63` (the end inside
the next line). On the port, too, a record ran into the line it cut, since
nothing ended that line there.

*Now:* (a) `record_lines` begins a line before its first byte is recorded,
so every byte below the log's count belongs to a line that has begun --
required, not only defensive: with the byte first, an open line followed by
a line whose first byte is a newline would read as one line ending in it;
(b) `Lines::line` reads the count first and then the lines begun, ends a
line where the next begins, and takes the last line begun as whole only
when the log's last byte is a newline (`Ring::byte_at`); readers no longer
read the writers' flag; (c) `write_record` sends the port a newline first
when it cuts a line left open, as Linux's console ends a continued line
(`L.console.51`, `L.console.53`).

*Checked by the build:* the console log's boot check on all four boots:
`lines_whole_while_written` (a writer on another processor writes 20,000
rounds of a line cut by a record while a reader requires every line handed
out to be one of the two) and `a_record_is_a_line_of_its_own` (the
recent-output ring holds the cut's newline before the record, and none
before a record with no line open). Negative controls, `gate.sh control
--expect`, aarch64 `--smp 4`, TCG, on 83ef0caf2: the old flag test put back
-- `control: FIRED (panic): 4.11 | FERRIX-PANIC console log self-check
failed: a line was handed out cut short, or run into the line after it,
while a writer on another processor wrote`; the port's newline disabled --
`control: FIRED (panic): 4.13 | FERRIX-PANIC console log self-check failed:
a record that cut a half-written line was not sent a newline before it`.

### F-96 — a file renamed over another could reach the disk empty
*State: closed.*

**Found 2026-10-25, closed 2026-10-25** (found on the customer's N150 box,
image main-fc556f794, by the session running Endfield; reproduced and fixed
by the btrfs-crash session, branch `bugfix/btrfs-rename-flush`; numbered by
its certification consultant; pre-existing since the writable mount's
`fsync` began to commit the tree's shape and write back only its own file).

*Was:* **Major**, integrity. Wine's `ntdll.so` was written under a new name
and moved over the old one with `mv -f`, with no `fsync`, as programs
replace a file. After a cold power cycle the name was on a 0-byte file:
neither the old content nor the new. A writable btrfs mount turns a file's
dirty pages into extents only at a writeback, and the periodic commit
(`root_disk::commit_forever`, every 30 s) writes back every file first. But
an `fsync` or `fdatasync` of *any* file while the tree's shape has changed
since the last commit commits that shape -- the rename among it -- and
writes back only the file it was called on (`ferrix-btrfs-vfs`
`rw.rs`, `Node::fsync`). The rename then reached the disk with the moved
inode as it was at its creation, 0 bytes long, and a crash before the next
periodic commit left it so. Linux's btrfs (`btrfs_rename`'s
`filemap_flush`) and ext4 (`auto_da_alloc`) write a file renamed over
another back early for exactly this pattern.

*Now:* `rename` writes the moved file's dirty pages back into the running
transaction, under the same hold of the volume's lock, before it moves the
name, whenever the name it takes was a regular file's. Whatever commit
carries the rename carries those bytes, so a crash finds the old file or
the new one whole -- unless the volume has no room for them: a writeback
that answers `ENOSPC` keeps its pages dirty and the rename goes ahead, as
before, and that rename can still reach the disk with the file empty
(`rw.rs`, "A file renamed over another takes its bytes along").

*Checked by the build:* `cargo xtask test-rename-crash` (x86-64, KVM), three
boots of one btrfs root: a file replaced by `mv -f` and left to the
periodic commits for 100 s, then the power cut, must read back new and
whole; a second one replaced, another file `sync -d`ed (an `fdatasync`) and
the power cut at once, must read back old or new and whole; host `btrfs
check` passes. With the fix it passed; with the writeback at the rename
taken out the second boot's file was 0 bytes and the gate failed
(`/rc-fsync was 0 bytes ... the rename reached the disk without the file's
bytes`). Host tests, ferrix-btrfs-vfs:
`a_file_renamed_over_another_is_committed_with_its_bytes` (fails without
the fix: 0 bytes), `a_rename_over_a_file_not_yet_committed_leaves_the_old_file`,
`a_file_renamed_over_another_is_whole_after_a_sync_and_reads_back_meanwhile`.

*Residual:* the box's file was still empty seven minutes, about fourteen
periodic commits, after the rename, which an `fsync` alone does not
explain: in QEMU the periodic commits wrote the file back within 30 s
(boot 1 of the gate, passing with and without the fix). So on the box the
periodic commits did not succeed in those minutes. `Shared::sync_all`
returns at the first file whose writeback fails with anything but
`ENOSPC`, before it commits, so one file failing every time stops every
periodic commit while each `fsync` still commits its own; the console
says `the periodic commit of / failed`, and the box's log of that boot is
lost (its journal ends on 2026-10-24, no pstore copy). BACKLOG p1-035,
a commit that goes on past one file's failure, was built the same day
(stage 12's `stuck-check`); p1-033 still owes the box's cause.
A rename over a file on a full volume (above) is the other residual.

### F-97 — opening /proc/<pid>/maps stopped the machine once its text passed the heap's largest block
*State: closed.*

**Found 2026-10-27, closed 2026-10-27** (found on the customer's N150 box,
image main-ab42de2a5, by the session running Endfield, with a probe of its
own: a program of about 86,000 regions that read its own maps; numbered by
its certification consultant, ledger 4606; pre-existing since `maps` was
rendered into one buffer).

*Was:* **Major**, freedom from interference (CLAIM §3; O.QUOTA,
T.EXHAUST). Opening `/proc/<pid>/maps` rendered the whole file at open into
one `Vec<u8>` (`render::maps`, through `ferrix_procfs::text::put`), grown
infallibly. The kernel heap serves at most one buddy block, 4 MiB, per
request, so once the text passed 4 MiB the next doubling asked for 8 MiB
and the allocation error handler stopped the machine with FX-0008, however
much memory was free. The file is private, but every process may read its
own, so any unprivileged program could do it: on the box, about 86,000
anonymous regions (≈4.2 MB of text) did. Job limits did not help (outside
AoU-5's transfer): the snapshot was charged only after the render.

*Now:* each line is formatted into room reserved fallibly for its longest
form (`maps::longest_line`), by a writer that refuses rather than grows
(`maps::render` returns `Full`), and appended to `ferrix_fallible::Chunks`:
page-sized blocks, every one charged to the opener's job through a
caller-supplied `Meter` before it is taken, all given back when the open
file goes. A refusal of the charge or of an allocation ends the open with
`ENOMEM` and no snapshot. Reads fill across block edges; the file's size is
the sum of the blocks.

*Checked by the build:* the stage-8 mmap check
(`mmap_check::check_many_regions_and_their_maps`) maps 2,000 anonymous and
1,400 file pages, the file at a path of nearly 4 KiB, with `MAP_FIXED` into
`PROT_NONE` reservations one page apart, and reads its maps whole: 6,800
lines, one per region, 5,321,400 bytes (the boot's `mmap` line). On the
kernel before the fix the same check stops the boot with
`memory allocation of 6291456 bytes failed`, FX-0007 rather than FX-0008
because stage 8 runs before the boot completes (control f97d-k1). The kmem
check (`H.QUOTA.7`) opens maps of 167,936 bytes in a job limited to 32 KiB,
which is refused `ENOMEM` with nothing left charged, while a sibling reads
it whole. Host tests: ferrix-fallible's `chunks_*` (also under Miri) and
ferrix-procfs's `a_maps_line_never_passes_its_longest_line` and
`a_maps_line_without_room_is_refused_and_nothing_allocated`.

*Residual:* this closes F-97 for `maps` only. mountinfo and mounts (up to
`MOUNT_MAX`, 100,000 mounts a namespace, reachable from a user namespace),
`/proc/net/tcp`, `udp` and `unix` (machine-wide sockets) and the cgroupfs
listings render into one buffer the same way; they are F-98's, as are the
region list copied for the render (`AddressSpace::regions`, fallible and
exact but transient and uncharged) and the region map itself, one
`Vec<Vma>` of 48-byte entries refused its next region at a capacity of
c·2^k past 87,381 (4 MiB / 48).

### F-99 — the write path's clean-node cache cleared under a walk, and range scans ended early
*State: closed.*

**Found 2026-10-30, closed 2026-10-30** (found by the certification
consultant reviewing `docs/RAM-RELEASE.md` §3, ledger 4988; pre-existing
since the write path kept clean nodes).

*Was:* **Major**, the store's integrity (`H.STORE.4`, `H.STORE.5`).
`WriteVolume::load` cleared every clean node when the cache held 4,096
(`CLEAN_NODES`), before inserting the one it read. A search loads its path
root to leaf, one load per level, and keeps the addresses; a lower level's
load could clear the levels above it. `next_item`, climbing that path for
the next leaf, took the missing node (`Inconsistent` from `node`) for the
end of the tree and answered `None`; `prev_item` answered the error. So on
any writable volume once 4,096 clean nodes were held, `readdir` could miss
entries, deleting an inode could leave its items behind, and the orphan
list could come back short.

*Now:* `load` drops nothing. The cache is brought back to its size, oldest
first, only between operations: by the writable mount's `Shared::lock`, the
one place the kernel takes a volume, each time it is taken (the
consultant's F1), and a reclaim takes clean nodes under the same lock, only
when it is free. `next_item`'s climb (`next_leaf`) passes over a level only
at its last pointer; anything else is an error, never the end of the tree.
Within one operation the cache holds `CLEAN_NODES` and what the operation
loads, argued per operation in MEMORY-AND-TIMING §1.8 (F2).

*Checked by the build:* `ferrix-btrfs-write`'s `tests/clean.rs`, with the
cache at 4,096 nodes, the fs tree's root among them and a leaf not:
`next_item` from a gap between two leaves, `prev_item` from slot 0 of a
leaf, and `read_dir` from the gap answer the next item, the previous one,
and every entry after the gap (`L.btrfs.119`). With the old clear put back
in `load`, all three fail: `check`'s host tests read `55 passed; 3 failed`
(control rr-974fb47-f99-ctl on 974fb4746, `control: FIRED (host): test
tests::clean::next_item_crosses_a_leaf_with_the_cache_full ... FAILED`).

*Residual:* the `prev_item` case needs a pointer key below its leaf's first
item, which this writer never makes; the test makes one. A tree another
writer made that way reaches it.

### F-100 — a frame larger than the stack's guard steps over it
*State: closed.*

**Found 2026-11-04, closed 2026-11-05 per architecture** (reserved by the certification consultant, ledger 6475, filed by mk-merge, ledger 6974, rewritten by mk-issues, ledger 7033).

*As filed it holds on ARMv7-A only.* `armv7a-none-eabi` has no stack probes: `render::run` moves the stack
pointer 9,544 bytes with no touch. `x86_64-unknown-none` and `aarch64-unknown-none-softfloat` have inline
probes, so a frame over a page touches every page it crosses, and what walked past the guard on AArch64
in K1 R1 was the entry (F-103), not a frame.

*Fix:* `cargo xtask check-frames`, in the image row, dev and release of `present` and `desktop`, all three
architectures. x86-64 and AArch64: no function moves the stack pointer more than a page with no touch, in
either form LLVM writes; no baseline. ARMv7-A: the guard below a kernel stack is three pages, the largest
product frame on a task's stack being 9,544; a frame over it is refused off the boot stack with no baseline,
and a frame over a page is in `tools/common/data/frame-baseline-armv7a.json` with its figure, a new or a
larger one refused. The boot stack is 64 KiB, unguarded (`BOOT_STACK_SIZE`), against the largest frames on it, `sched::init`'s 12,816 and
`kmain`'s 11,608. The three largest check frames, 17,280, 15,656 and 14,096, are the device checks', run by `kmain`'s
`check_devices` on the adopted boot stack (`sched::adopt_boot_task`), so the baseline's `boot` label is right for them.
Corrected 2026-11-05, ledger 7415 (C): an earlier sentence here said the boot's checks run on 16-page workers since
mk-boot-time and called that a departure (ledger 7172 (iv)); the one worker check is the crash hold
(`stages_check::WORKER_CHECKS`), so no departure existed. `check-frames` now also knows a `worker` label, limited by
the guard as `task` is and self-tested, for a frame on a worker's stack; no entry uses it.

Closed on x86-64 and AArch64 by that check, on ARMv7-A by the three-page guard and the check (ledger 7033 C7). Moving
ARMv7-A's product frames off the stack is a BACKLOG row. ARMv7-A is in no profile's
`claim_architectures`.

### F-103 — an exception entry on a kernel stack walks across the guard
*State: closed.*

**Found 2026-11-05, closed 2026-11-05** (reserved by the certification consultant, ledger 7033, found by mk-issues
reading K1 R1's panic log. Major. Pre-existing).

AArch64's entry is `sub sp, sp, #304`, then a store. On a stack pointer in the guard the store faults, the fault
takes the same entry, 304 bytes lower, and so on until the pointer has left the unmapped pages. The save then writes
the allocation below and runs the kernel there. `evidence-k1-r1/panic-overflow.log`: the fault's return is
`stp x18, x19, [sp, #144]` at 0x...214000, so SP was 0x...213f70, below a page-aligned unmapped page with mapped
memory under it: another allocation's upper guard crossed too. Control `mkix-c-a64`, the fix undone: 165 words of the
allocation below changed. Into ECAM, which ignores writes, it loops silently: K1 R1's stops. ARMv7-A's `srsdb`
aborts leaving the pointer where it was, so the same case loops for ever with no report. x86-64's double fault,
with its own stack, was sound (`mkix-e-x86`, not taken on reading).

*Fix:* `H.FAIL.15`. AArch64's entry for a synchronous exception from the kernel, and ARMv7-A's data abort stub for
an abort from the kernel, ask the MMU first whether the stack pointer translates, ARMv7-A the lowest byte its entry
stores, and if not move to a per-processor emergency stack, once, and stop with FX-9007 (L.aarch64.91, L.armv7a.30).
An interrupt's entry faults into that one, so an interrupt pays nothing; an entry from a program is unchanged. AArch64's `at`
on the stack pointer reads one exactly at a stack's top as a hit: not reached as read, its entry has moved it first, and it fails
closed. ARMv7-A holds r0 in SP_abt: an abort masks A and I, and F is set from `cpsid aif` at bring-up, `enable_interrupts` being `cpsie i`
alone, and in a program's CPSR, so no FIQ comes in the window.

### F-104 — a task's last reference can be dropped where sleeping is forbidden
*State: closed.*

**Found 2026-11-05, closed 2026-11-05** (reserved by the certification consultant, ledger 7033, filed and closed by mk-issues. Major, unmeasured. Pre-existing).

The reaper is not always a task's last holder. 26 functions the timer's interrupt reaches can drop an `Arc<Task>`. The one
named is `wake_all_with`, which keeps its copies until it returns: if the woken task ran elsewhere, ended and was reaped in
between, that drop was last, and it ran the task's fields' drops where it stood: process, job, a channel's held objects, a pin,
a domain's detach, which waits on a gate, a sleep in an interrupt, 8,352 bytes deep by the walk. Ordering the reaper does not
reach it: AArch64's and ARMv7-A's shootdowns are broadcast TLBI, and no wait there is ordered with that copy. A second path
was looked for, a deadline's entry left on another processor's set; it could not be built, every move of a blocked task
passing `asleep_at_home`, which unfiles it.

*Fix:* `Drop for Task`, where `may_block` does not hold, moves those fields to the reaper in a node the task was made with,
allocating nothing (L.sched.171). The reaper is a task, woken at an interrupt's end, a switch's, or the idle loop's look
(L.sched.172); an early timer as the nudge lost an idle processor's next deadline, three boots in three, and is gone. What
is left of the drop is two counts, a release of the group's hold and the allocator's free, whose locks mask and spin
(`check-stack-depth` adds its depth to the timer's and refuses a direct call from it to a wait); the free goes through the heap's cache and at worst the frame allocator, spin locks that mask, no wait. Blocking in an interrupt is FX-0537 on every profile (L.sched.173). Masked alone
is not forbidden: `throttle_current` leaves masked at the end of a trap, holding nothing.

*Closes on the case by construction* (ledger 7103 (9)): the case drops the last reference with interrupts masked. The branch
judges the context and not the path, so any holder runs it; the window on a real timer's path was not forced. Evidence of the
old behaviour: the case with the fix undone (`mkiu-t1`). A boot prints how many there were, `reaper`: 337, 226 and 228 on three
gate boots, so a last drop where sleeping is forbidden is met on every boot, by whichever holder.

*Since (2026-11-12, ef-30fps, ledger 8665):* R6 (0ec0a3931) gave the drop that is left a direct way to a shootdown by the
call graph: its free through `mm::large::retire` and its job's last slot through `mm::reservation_unbind`, each to
`mm::large::purge`. The finding did not come back: `purge` refuses where it may not block, and with that test removed the
boot stops on "a shootdown was requested with interrupts masked" (`ef30-red3-c1`). The row's refusal fired all the same, on
AArch64, and develop was red on it. Neither a free nor an unbind purges now; both ask the reaper, and the next allocation
that may block purges (L.mm.143). With either purge put back the row says "a task's last drop reaches" again
(`ef30-red2-c2`, `ef30-red2-c3`).

### F-101 — an ordinary native call overflowed the kernel stack
*State: closed.*

**Found 2026-11-04, closed 2026-11-05, on the paths walked** (reserved by the certification consultant, ledger 6623, filed and closed by mk-merge, ledger 6974, 6981).

*Was:* *Moderate*: a program-reachable kernel panic, FM-9 realised, the guard page held, so fatal and not silent.
`test-init --arch aarch64` panicked at the bottom of a four-page stack: `PROCESS_MAKE` through
`make_native_in`, then a timer's interrupt and `fire_timers`. Shown on AArch64's dev profile, other profiles
unmeasured. `clone` overflowed the same way at `--smp 2` (mk-restricted).

*Fix:* `Process::new_shared` and `fire_timers` in place, and `cargo xtask check-stack-depth` in the image row, all
three architectures and `desktop`: a process made and `clone` to `Process::new` under a timer's interrupt against
`vmap::STACK_PAGES`. A lower bound. Controls: an 8 KiB frame in `make_native_in` (`mkm-s-big3`), the fix undone
(`mkm-s-undo` 17,728 and, on the landed tool, `mkm-s-undo2` 18,256 of 16,384 on AArch64). Figures as of the close: AArch64 15,488 of
16,384, 896 left, thin.

*Since (2026-11-05, mk-issues, ledger 7033 D1-D6):* AArch64's stack is six pages, the others' four: an interrupt stands on
the task's stack here, where Linux's has its own, and on AArch64 that is about 4 KiB. `clone_thread`'s frame, 3,024
bytes, is out from over the ids it writes to a page that may fault, and the row judges every direct call below `sys_clone`
as possible but what `ShadowCopies::finish` cannot reach, 18,928 of 24,576 with a timer's interrupt, and wants 4,096 left
on AArch64. A release build's names are inlined out of the row's paths: by direct calls from the trap entry, once, 7,520.

*Residual, BACKLOG and FM-9:* the row is a lower bound by direct calls; the user kernel, at the flip.

### F-102 — stage 12's poison check freed two frames its files still held
*State: closed.*

**Found 2026-11-04, closed 2026-11-04** (found by the CI steward's session
mk-gh-ci reading a CI panic, ledger 6899; on main since 2464379ed, 2026-10-31.
Moderate. F-100 and F-101 follow).

`drop_poisoned` retires a frame before it asks whether its page may go. The
check names two pages it expects kept, one held and one dirty, so both stayed in
their objects with their frames retired, and `forget_retired_for_check`
deallocated them. One frame then had two owners, in the item's ring, in check
code, on every boot that runs the check on a third virtio disk; without that disk
it skips with "no third disk is served". `present` and `desktop` reach it.
`max` does not build yet (mkgh5-max: "profile max is not yet buildable"), so no
boot log shows it either way; nor does `fast` build (2026-11-05, "profile fast is not yet
buildable"), so it could not be run. Its call has no fs cfg, so it is owed a look when those
profiles build.

A probe printed it: "clean4 still in its object as frame 0x3493: allocator says
free=true refcount=0", and the same of dirty1. As a reading, not shown: `run()`
then unmounts the volume, which lets the objects go, a second free under whoever
holds the frame by then. FX-9001 in CI 41912394401 fits this and is not closed by
it (`docs/backlog/flakes.md#fl-095`). Candidates to watch, none closed on this:
fl-092 and fl-094, the two rows opened since 2026-10-31 that can fire after the
poison line; the others stop before stage 12.

Closed by the check dropping both pages once they are clean, and holding, before
it forgets, that no page of either file names a retired frame. Controls, one drop
left out each: mkgh5-undrop-clean and mkgh5-undrop-dirty, both FIRED.

### F-106 — `msync(MS_SYNC)` said success and wrote nothing
*State: closed.*

**Found 2026-11-04 as K3b's BACKLOG row, reserved and closed 2026-11-05** (reserved by the certification consultant, ledger 7288, filed and closed by mk-issues. Major. Pre-existing since the writable mount).

`sys_msync` checked its arguments and returned 0. A program that wrote through a shared mapping of a file on a writable btrfs and called `msync(MS_SYNC)` was told its data was safe, and a power cut before the next commit lost it (FM-11, ASR-9). The window is seconds, not measured. It is in the load ring (`syscall/memory.rs`), not the item; the item's H.MEM.28 held. `test-msync`, the fix undone, on develop's own code: `mkim4-c`, `msync: lost 0`.

*Fix:* every shared file mapping in the range goes through its file's fsync, one body with `sys_fsync`, a cursor over the regions with no lock held across the fsync; a first fsync error answers at once (`mkim5-eio`, through stage 8's own case, which msyncs a mapping), a hole or a mapping gone on the way is `ENOMEM` once the rest are done (a line and an argument, the race not forced). `MS_ASYNC` and a private mapping write nothing, as on Linux. A load row, `test-msync`, no requirement of the item. `fs=server` by reading only: `served.rs`'s fsync is the inode's.

### F-105 — a stale "not frozen" outwrote a park in cgroup.events
*State: closed.*


**Minor, load ring, closed on parks and leaves (2026-11-05, mk-boot-time; ledger 7160).**
`fs/cgroupfs.rs`'s `settle_frozen` looked at whether a cgroup is frozen and then wrote it, with no
lock between, so of two threads parking at once the one that looked first could write last, and
`cgroup.events` said `frozen 0` of a frozen cgroup until something else settled it. Found by stage
13's freezer check, "cgroup.events never said frozen 1 for a frozen cgroup", x86-64 under the coverage
plugin at load 20. A 5 ms spin before the write of a "not frozen" fails the check on 343bb5606 every
boot (`mbt-b6c-frozen-old`) and passes with the fix (`mbt-b6c-frozen`): each writer looks again after
its write, and writes again if that changed, at most eight passes.

**Residual.** (a) `live` is one snapshot for all passes: a process moved in after it, its own settle
writing 0, is unseen by the older settler's look, which writes 1 and stays. (b) Eight flips in one
settle end with the last look unwritten. Neither is new; each is stale until the next park, leave or move.

### F-110 — check-stack-depth judged AArch64 alone
*State: closed.*


**Found and closed 2026-11-12, Moderate** (reserved by the certification consultant, ledger 8665, filed and closed by ef-30fps, ledger 8738; pre-existing since the row's first version, 70bad907e).

`check-stack-depth` followed direct calls, and on two of the three architectures it read almost none. x86-64's kernel is position-independent and makes most of its calls through the GOT (`callq *off(%rip)`, about 101,000 against 30,000 direct calls in a dev build, and about 9,000 more through a register loaded from a slot), none of which the walk followed, so its rows printed figures "of 16384, a lower bound" that judged nothing, on the smallest stack of the three. ARMv7-A's objdump ends each call line with its immediate (`bl 0x... <name> @ imm = #...`), which the call pattern's end anchor refused, so its walk reached nothing; the row's own remark put that down to long-branch thunks, of which the image has none. F-104's last-drop line therefore could fire on AArch64 only (ledger 8665).

*Fix (branch `f107/stack-walk`):* each GOT slot is resolved by its `R_X86_64_RELATIVE` relocation (every one called resolves to a function's start), a call through a register the function last loaded from a slot or with a function's address is followed, x86-64's return addresses are counted at 8 bytes a call, and ARMv7-A's calls are read with their immediate. Each architecture prints the calls and jumps through a register or memory it does not follow, and an image with a call through a thunk or an unresolved slot fails the row as not judged. The self-test's cases fail without each part. What x86-64 and ARMv7-A then read, past their stacks, is F-107's. A task's last drop reaches the heap's free on all three, with no way to a wait.

### F-107 — the stack rows read past the kernel stack
*State: closed.*


**Found 2026-11-08, closed 2026-11-12, Moderate** (reserved by the certification consultant, ledger 8421, filed by r5-teardown; pre-existing on develop at 6e9d229ea, not that branch's).

`cargo xtask check-stack-depth` on AArch64 fails on develop. Its rows are lower bounds by direct calls, so each figure here is a path whose static stack is at least that deep:

* At 6e9d229ea with `--arch aarch64` (gate.sh `r5t-stack-develop`), "clone by every direct call" reads 1,840 + 19,776 + 896 + 3,808 = 26,320 of 24,576 bytes. That is past the stack itself, before the 4,096 bytes the row wants left. "A process made" reads 17,664 in the same run.
* With `--arch all`, "a process made" reads 4,320 + 14,400 + 896 + 3,808 = 23,424 at 6e9d229ea (`r5t-stack-dev3`, whose timer term read 9,712 there, 29,328 in all) and at 9b339e738 (`r5t-stack-dev2`), past the 20,480 allowed. The row stops at that first failure.
* So the same commit read 8,640 and 14,400 for the subtree of a process made in two gate builds. That is the walk, not the builds (2026-11-12, ef-30fps, ledger 8665): `deepest` memoises under its cycle cut, and it takes a function's callees in Python's set order over strings, which the hash seed sets for each run. One AArch64 dev kernel (sha256 347248e901d4111b...) read, by `PYTHONHASHSEED`: 0, a process made 4,320 + 14,400 + 896 + 9,712 = 29,328; 1, 4,320 + 14,304 + 896 + 3,808 = 23,328; 7, a process made 4,320 + 8,544 + 896 + 3,808 = 17,568 and then clone by every direct call 26,320.
* The deepest path read from a local build runs from `Process::new`'s allocation through `mm::while_killing`, `oom::kill_in`, `AddressSpace::unmap`, `give_back`, `Vmo::decommit_range`, `retire_runs` and `ShadowCopies::finish` into the B-tree's removal. That is the kill the kernel's heap draws on since L.mm.139.

* 2026-11-12 (ef-30fps, ledger 8665): the row's other line on develop since 0ec0a3931, F-104's "a task's last drop reaches `smp::flush_tlb_everywhere` by way of `mm::large::purge`", is answered (L.mm.143: neither a large free nor a reservation's unbind purges). This finding's lines are what keeps the row red. Two landings put work below every kernel-heap allocation: 414134529, the heap's kill, which empties an ended process's space where it stands (about 4.7 KiB below `oom::kill_in`), and 0ec0a3931, `large::allocate`'s purge with its shootdown's late report and the console's wake (about 2.5 KiB below `alloc`). With `kill_in`'s call of `unmap` taken out of the graph, clone by every direct call still reads 1,840 + 15,104 + 896 + 4,944 = 22,784 against 20,480. The row judges AArch64 alone: F-110, reserved.

* 2026-11-12 (ef-30fps, branch `f107/stack-walk`, ledger 8738): the walk reads one figure a kernel. Below a function it reads the deepest chain in which no function appears twice, over Tarjan's strongly connected parts read callees first, with every chain that repeats no function read inside a part; callees in name order, ties to the first chain by name; the self-test reads one cycle in both orders (the old walk 1,111 and 1,101, the new 1,111 twice). What a timer's interrupt cannot reach is named (`INTERRUPT_CANNOT`): the heap's kill, cut whole, its guard in every caller (`mm::heap_may_reclaim`: `sched::may_block`, and the interrupt test, control `f107-irq-c1`; L.mm.138), and the large area's purge, kept with its own frame and its `may_block` call, its other callees cut (L.mm.145, control `ef30-red3-c1`). And it follows x86-64's and ARMv7-A's calls (F-110, closed), so this finding is all three architectures' since: x86-64 and ARMv7-A have four pages, AArch64 six, and each is asked to leave 4,096 bytes. *Moderate*, as F-101 was: a frame past the stack meets the guard page, a stop with a report (FM-9). The lines, the same under `PYTHONHASHSEED` 0 and 7 (`f107-c2-stack.log`):
  * x86-64, of 16,384: a process made 3,376 + 14,360 + 176 + 3,808 = 21,720; clone to `Process::new` 15,704; clone by every direct call 904 + 19,936 + 176 + 3,808 = 24,824.
  * AArch64, of 24,576: a process made 4,320 + 14,400 + 896 + 3,808 = 23,424; clone to `Process::new` 16,992; clone by every direct call 1,840 + 19,776 + 896 + 3,808 = 26,320.
  * ARMv7-A, of 16,384: a process made 2,928 + 11,912 + 80 + 3,120 = 18,040; clone to `Process::new` 12,584; clone by every direct call 952 + 15,520 + 80 + 3,120 = 19,672.

  The subtrees run through the heap's kill below an allocation (`while_killing`, `for_kernel_heap`, `kill_in`, `AddressSpace::unmap`: 4,552 bytes on x86-64, 4,768 on AArch64, 4,520 on ARMv7-A), and below `sys_clone` through a network namespace's first frames into a B-tree insert. With `kill_in`'s calls of `unmap` and `ended` cut, 17,168 and 20,272 on x86-64, 18,656 and 21,648 on AArch64, 13,520 and 15,552 on ARMv7-A: the kill handed to a task answers AArch64's process made alone. The variance between gate builds named in the first bullets was the walk's, not the builds'. The consultant's opinion (8738): the kill handed to the reaper still, for all three; past it, a per-processor interrupt stack or six pages on x86-64 and ARMv7-A, the customer's to choose.

* 2026-11-12 (ef-30fps, branch `f107/oom-reaper`, ledger 8784, 8814; `docs/OOM-REAPER.md`): B, the OOM kill's emptying handed to a task of its own (`oom-emptier`, L.object.374-376), so that no kill empties a space under the stack that asked. The row on the landing tree (`f107b4-stack.log`), recorded FAILED, the design's column (b) but for 32 bytes develop's 23f896cd6 added below `sys_clone` on the Arm pair: x86-64 a process made 17,168, clone to `Process::new` 11,152, clone by every direct call 20,272 of 16,384; AArch64 18,656, 12,256 and 21,680 of 24,576; ARMv7-A 13,520, 8,096 and 15,584 of 16,384. Lines that now hold: AArch64's process made and every clone to `Process::new`. New: the emptier's own row, 12,952 on x86-64 (over its 12,288, by the allocation's purge below its unmap), 13,488 on AArch64, 10,744 on ARMv7-A; and L.object.374's walk, no way from the kill to an unmap or from its hand-off to the allocator, on all three. What is left is the customer's choice between an interrupt stack and more pages (the design's section 1). The emptier's row is among the lines this finding closes on (ledger 8856 A4).

*Closes when* all three architectures' rows hold their 4,096 bytes on develop's gate builds, in two runs each.

*Closed 2026-11-12 (ef-30fps, branch `f107/stack-pages`; consultant ledger 8953, 9002, 9096):* the customer's choice, relayed by the product owner on 2026-11-12, "the row goes green by trimming and stack pages now; the per-processor interrupt stack is a later improvement, not started". Trimmed first, each a large local taken off the deep path (`docs/OOM-REAPER.md` 1a): a TCP segment's payload on the heap (`ferrix_net`'s `poll_transmit` 2,872 to 840 bytes on x86-64); a fork's last step, its child's thread and the parent's captured registers out of the fork's frame (`sys_clone` 1,368 to 232); the user state boxed from its capture to its task (`sched::BoxedUserState`); a network namespace built out of `create`'s frame; a process's core made before the `Process` is, and `with_context` inlined, so one copy of a `Process` stands under its move to the heap; x86-64's 64-bit signal frame built out of `setup_signal_frame`'s frame. The row gained a line for the way out of a system call (`deliver::return_to_user`: a pending signal's frame, or a thread's end with its process released and its space unmapped), after a real overflow on x86-64's exit with tens of thousands of regions (the product owner, 2026-11-12). Then the fewest pages the trimmed lines need with 4,096 bytes left: x86-64 five, AArch64 six, ARMv7-A five (four left its fork 56 bytes over, its deepest tails in `user/vmo.rs`, a BACKLOG row). `check-stack-depth --arch all` FAILED on develop b7dc1befa (`f107s2-develop-stack.log`) and PASSED here, the same in two runs and on x86-64's desktop profile (gate logs on b4e8b5ca7: `f107s7-stack1.log`, sha256 f3b26eb9be2f2bb27277d29e560d513a670570f4ec79122d17be8d48dc0a3e2e; `f107s7-stack2.log`, 26bbe72fe49710b3adf309f1dcbe1866ab2b933d6e680a61285393eafdba1421; `f107s7-stackdesk.log`, f55152fa9f8435d157bc75c850c69ebdcc5b7499e8df9aaef281db29ca28d76c): x86-64 a process made 15,216, clone to `Process::new` 9,072, clone by every direct call 15,104, the way out 15,304, the emptier 12,984 of 20,480; AArch64 16,704, 10,496, 16,832, 16,640, 13,520 of 24,576; ARMv7-A 11,848, 7,224, 12,480, 12,904, 10,832 of 20,480. The walk counts a recursion once: a sort's or a tree's depth on these lines is not in the figures (BACKLOG, the recursion row), and the real overflow on the way out with tens of thousands of regions, through `give_back`'s sort, is F-112, open. Controls: an 8 KiB frame put on a walked chain fails the row on each architecture (`gate.sh control` on 52d038a57, five pages on x86-64 and ARMv7-A, six on AArch64: x86-64 "a process made under a timer's interrupt reaches 23312 of 20480 bytes", `f107s4-c-x86_64.log`, sha256 dae4a91d62d2c3ce96b58e42ae0df6cf8d32dc5b8249d414573159c8fd984938; AArch64 "24624 of 24576", `f107s4-c-aarch64.log`, 84d380a362dc8a1fbf09ad3e5d48b4964ebf7b3c5331576138894aeff99bd331; ARMv7-A "20000 of 20480 bytes, 4096 to be left", `f107s4-c-armv7a.log`, 221fdfded36f512c1c44fa2981a25800c588cbf50393047b5c2c2ec1a3cab803; and on the way out, x86-64 "the way out of a system call under a timer's interrupt reaches 23496 of 20480 bytes", `f107s4-c-exit.log`, a586d5dafe93b3ee61ae53671dd82e5bf15dae24be76f18a1d65d8c503003c1e). The limit, as F-101's was: the row walks dev builds only; a release image's named paths are inlined out, and x86-64's release image has calls through the GOT into unnamed code (F-111, open).

### F-112 — an exit with tens of thousands of regions overflowed its kernel stack (x86-64)
*State: closed.*


**Found 2026-11-12, closed 2026-11-13, Moderate** (reserved by the certification consultant, ledger 9098, wording 9121 E7; filed by ef-30fps; owner silent-reset, ledger 9127; closed by silent-reset, ledger 9327 and 9435; pre-existing since fc44ecda8, 2026-10-02).

A process's whole-space unmap at its end (`deliver::return_to_user` -> `leave_current` -> `end_thread` -> `Process::release` -> `AddressSpace::unmap` -> `give_back` -> `all_still_named`) sorted one id per region with `core`'s `sort_unstable`, a quicksort recursing about 2 log2 n levels; in the release kernel a sort of 40,000 ids took 10,440 bytes, and at 36,864 regions (a hog program) and 60,000 (`test-exit-regions`, `SIGKILL`) the stack ran into its guard: FX-9004. `room_to_count_out` (since 4120b4def) sorted one 56-byte entry per region on the same path, `Named::of` on a munmap's, and `resident_pages` on the OOM survey's. Sighted 2026-11-12 on the N150 box, reported by the product owner, which reset with no report kept when the lode log reader (about 11 GB in 256 KiB chunks, `SIGPIPE`) and a game (`SIGKILL`) ended; reproduced in KVM by silent-reset. Moderate: the guard stopped it with a report (FM-9), as F-101. Why the box kept no report of the stop is open (ledger 9125 E11).

`check-stack-depth` counts a recursion once, so F-107's close does not show this gone: its way-out line (`deliver::return_to_user`) reads the chain with each sort's frames once.

*Fix (branch `fix/exit-unmap-sort`, ledger 9112):* every sort in `user/space.rs` whose length a program decides -- `give_back`'s of the ids its removed regions named, now made before the space's lock is taken, `room_to_count_out`'s of its countings, `Named::of`'s of the ids the map still names, and `resident_pages`'s of a space's objects -- is `ferrix_fallible::sort_flat_by_key`, a heapsort: no allocation, no recursion, the same frame at any length (L.user.245). Measured by a paint of the stack under the sort (release, KVM): `core`'s sort of 40,000 `(u64, bool)` used 10,440 bytes on 1118eb194; `room_to_count_out`'s of 60,020 countings 5,400 to 5,816 bytes, and the heapsort's no more than the 512 the paint leaves below the stack pointer. `test-exit-regions` ends a process of 60,000 regions (40,000 on the Arm pair, whose guests refuse more: AArch64's region map stops growing at the largest heap request, 4 MiB, at 47,083 regions) by `_exit`, `SIGKILL` and `SIGPIPE`, and requires the kernel up and the status 0; `core`'s sort put back in `give_back` stopped the kernel with FX-9004 on four-page stacks (control `sr2-sort-exit2`, FIRED, on b2a37cffe); on five pages (a6e6add2f) it no longer reaches the guard at 60,000 regions (`sr3-sort-exit`, did not fire), and the paint reads it 11,304 bytes deep with 1,800 bytes of the painted stack untouched below, less than a timer's interrupt takes, against the heapsort's 512 at most.

Why the box kept no report of the stop -- nothing on its screen, in the pstore region or in the log, where the guest prints `FERRIX-PANIC double fault` and writes its region back before it resets -- is `docs/BACKLOG.md`'s row "why the N150 kept no report of the FX-9004 stop" (owner ef-30fps), to be answered by `fix/report-never-silent` and a death on the box on the never-landing image `diag/silent-reset-markers`.

*Closes when* fix/exit-unmap-sort lands the unmap path's sorts without recursion, with a case at that region count and its control, and the recursion row's gate (branch `f107/stack-recursion`) lists no recursive sort on the unmap path, or one with an argued bound.

*Closed 2026-11-13 (silent-reset, branch `fix/exit-unmap-sort`; consultant ledger 9112, 9327, 9435):* the unmap path's sorts are the heapsort above, `test-exit-regions` holds the region count with its control (`sr2-sort-exit2`, FIRED, on four-page stacks; the paint on five), and the recursion row, landed with `f107/stack-recursion` (ledger 9275), lists no recursive sort under a judged line: its four entries for `core`'s quicksort over a space's ids, ids and flags, region counts and objects are taken off (ledger 9275 K4), and `check-stack-depth --arch all` passes without them (`sr6-stack-all`, on the landing tree); `core`'s sort put back for `give_back`'s ids fails it as "recursion on a judged path, not listed" (control `sr6-sort-stack` on 0dfb1abb2, tree 709b9745b5a9, FIRED: "check-stack-depth: x86_64: recursion on a judged path, not listed: `core::slice::sort::shared::pivot::median3_rec::<(u64, bool), ...`", sha256 4b26534c1c23dff5f0dbfe4d76a5284c9044b8d676c4f5a32ca32bd72570cbd7). The stack row judges debug images only (F-111, open): in release builds the fix is shown by `test-exit-regions --release` at 60,000 regions on x86-64 under KVM and by the paint above. Its self-test holds that no entry lists a part of `core`'s quicksort, so one put back under a judged line fails the row as not listed. Why the box kept no report of the stop stays open as its own `docs/BACKLOG.md` row.

### F-113 — a process's release can run inside the release that killed it
*State: closed.*


**Found 2026-11-13, closed 2026-11-13, Moderate** (reserved by the certification consultant, ledger 9414, filed by ef-30fps; pre-existing in the Linux personality's process lifecycle). Moderate as F-112: the guard page stops an overflow with a report (FM-9).

A process's release reaches other processes through the signals its body sends: its parent's exit signal (`kill::tell_parent`), a namespace's init killing every member (`pidns::init_gone`), its orphans' death signals. A fatal signal ends its target (`process::kill` -> `Process::end`), and `end` releases the target at once when it reads no thread of it live (`process.rs`, `end`). The target's own last thread may already have left: it was woken by the same end, and on another processor it brings the live count to 0 before the killer reads it, and `released.swap` lets the killer run the release, on its own stack, inside the release that sent the signal. In a chain each link needs one more such race won, so the depth had no bound in the code: about 1 KB a level (`release`'s frame 744 bytes on x86-64, 768 on AArch64, 632 on ARMv7-A), with the way out already at 15,304 of x86-64's 20,480 bytes. `test-release-chain` (a chain of 256 processes each killed by its child's exit signal, and pid namespaces nested to their limit with the first init killed) measured two releases nested on one stack on x86-64 under KVM (960 bytes below the first, gate log `rc2-x64`) and on ARMv7-A with two processors (776 bytes, `rc3-a32`), none on AArch64 (`rc3-a64`). `check-stack-depth`'s recursion row listed it with no bound (ledger 9275 K3).

*Closes when* no release runs inside another on any task's stack, with a deterministic case and a control.

*Closed 2026-11-13 (ef-30fps, branch `f107/release-chain`; consultant ledger 9414, 9427, 9452):* a release reached while another runs on the same task is owed to the outermost release there and run after it, one at a time, before the outermost returns (`Process::release`, `Process::owe_release`): one release body on a kernel stack. The owed list is intrusive, a leaf lock a link, nothing allocated: a Linux thread keeps it on its `Thread`, a kernel task in one of 16 slots found by the task's address (ledger 9427 R1). The residual: a 17th kernel task inside a release at the same moment, or a process no longer listed (which cannot be met while it is unreleased: reaping waits for `release_finished`), releases at once as before, counted in every build and said once on the console. Evidence, by path (ledger 9452 Q3). A kernel task's, deterministic: the pid namespace check's owed-release case, on the boot check's own kernel task (a never-started child whose exit signal `SIGKILL` releases its never-started parent; a never-started namespace init whose death releases its member), requiring both owed and run, the parent ended by `SIGKILL`, no release nested, unlisted or unslotted, no list left and no slot held; its control, the owing made false, `gate.sh control` on b7118213c, test-boot x86-64 under KVM, FIRED: "pid namespace self-check failed: a release reached from another on the check's own task was not owed to it" (`rc5-c-case2`, sha256 007837a383c951486f7594a3bb1f3a086e8dacab60fa29fdee626e45b142f0bb). A Linux thread's, which no case can drive deterministically (a Linux thread cannot hold a process unstarted): the same `Holder` code, argued, and `test-release-chain`, four rounds of a chain of 256 and pid namespaces to `MAX_LEVEL`, with no nesting line on x86-64 under KVM, AArch64 and ARMv7-A with two processors (`rc6-rcx64` on 739b6f46d, sha256 7bab8f2e1955fe01b37391e03b40ef26273fabd58ab9aa43a49dd49d6bdb95d6; `rc5-a64`, 46c74d12d7b5bbcc84a5be92f40f14c1278662c707b76083273b102c87568f2c, and `rc5-a32`, 8c4072b9d85b84ab69b8ec90a166e5d7ddfce1ee0fa7eabb8a2952cc40e03874, on b7118213c, whose release code differs from the landing tree's only in how the kernel-slot functions are split for the nesting lint); its control, the owing made false, FIRED on its first run, four rounds on x86-64 under KVM: "release: 2 releases ran one inside another on one stack, the last 1072 bytes below the first" (`rc5-c-chain`, sha256 e3a6a522e5360d52e3a059bd0412b6fac10908364001656b976c8ee45f7c7845; the one-round run before it, `rc4-c-x64`, did not fire). The residuals, a 17th kernel task inside a release at once and a process no longer listed: counted in every build (`release_counts`), the first said on the console, and required zero by the case. The line "release: N releases ran one inside another on one stack" stays in every build as the row's reading; it prints only on a nesting, now a defect. `check-stack-depth`'s listing makes the entry bounded.

### F-114 — a process's end whose unmap is refused keeps its memory past its parent's wait
*State: closed.*


**Found 2026-11-13, closed 2026-11-13, Minor** (reserved by the certification consultant, ledger 9553 ET.8, T.EXHAUST; filed and closed by ef-30fps for the owner silent-reset; pre-existing since the release first unmapped the whole space at the end).

A process's release unmapped its whole space through the general unmap (`Process::release` and `Bare::release` -> `AddressSpace::unmap`), which first has room made to count out every region it removes (`room_to_count_out`) and has `map.remove` list them, both on the heap. A program that mapped until it was refused has no such room at its end either: the unmap was refused, the release went on with the pages still mapped, the waiter was told, and every page stayed until the space's last reference dropped after the reap. Measured on AArch64 under TCG with `test-exit-regions`' enomem phase before the fix (`p5-a64-enomem`, ledger 9112 Q5): 824 MiB still out at `waitpid`'s return, 10.6 s to come back. The release's contract is the memory back before the waiter is told. Minor: the memory comes back, late, and a job's limit is not passed.

*Closes when* an end empties its space with no allocation a refusal can stop, with a boot case under the allocation-refusal scope and its control, and the enomem phase on all three architectures with its control.

*Closed 2026-11-13 (ef-30fps, branch `exit/never-refused`; consultant ledger 9543, 9574, 9611):* both releases call `AddressSpace::empty_for_exit` (`docs/EXIT-TEARDOWN.md` 4.2, D2): under the layout lock and one hold of the space's lock the map is taken whole (`ferrix_vma::AddressSpace::take`, which moves its vector out), each region's translations and the tables no region emptied are taken down into the shootdown's list, every view is forgotten and the counts stored 0, and the object tables are moved out, nothing allocated; after the shootdown each object is detached and dropped (L.user.247). The OOM kill never runs such a release on its own stack: a victim with no live thread owes it to the emptier (`oom::owe_release`, L.object.377; ledger 9611 X6, 9740 NR.1); its control, the owing made false, FIRED: "quota self-check failed: an unstarted victim's release ran on its kill's own stack" (`ex10-c-owed` on 043d3e05c, sha256 77b8e49dac8c675537b4ac2a2059ef933853779663590a63297e4f40c825dbd0). The exit no longer reaches the unmap's sort, and L.user.245 is held by `check-stack-depth`'s recursion listing: `core`'s sort put back in `give_back` FIRED: "recursion on a judged path, not listed: `core::slice::sort::shared::pivot::median3_rec`..." (`ex10-c-sort` on 043d3e05c, sha256 4d6aa9f244bb2bb7d64bd827080dde2dd9e19eff4e610ddcc565773f719af861). Evidence: stage 7's `check_an_end_is_never_refused`, every fallible allocation of the ending task refused; its control, the release put back on the general unmap, FIRED: "a process's end left regions or resident pages when its allocations were refused" ("stage 7 self-check failed: a process's end left regions or resident pages when its allocations were refused", `ex10-c-boot` on 043d3e05c, test-boot x86-64 under KVM, sha256 1cd7c644f93714faa958fa43b5e68b0859111ca1c7a49b7ef86ab72106370922). `test-exit-regions`' enomem phase on x86-64 under KVM, AArch64 and ARMv7-A with two processors, release: the zombie's memory and the memory at `waitpid`'s return within the larger of 16 MiB and 2% of MemFree before, the zombie's VmRSS 0; its control, on AArch64, the release put back on the general unmap for a space of more than 4,096 regions only (so that the stage-7 case still passes), FIRED: "exitregions: FAILED enomem: the child's memory was not back before it was reaped: 844048 kB short as a zombie, 844048 kB at waitpid's return, VmRSS 754104 kB" (`ex7-c-xr-a64` on 3d99d59c5, sha256 7261f67a8d3f6f3122d075e8e324a1ddb9d958dbb1cbbadaaf6f37604fdb3908). And stage 6's core case, `check_a_space_emptied_at_its_end_with_every_allocation_refused`, a fork child emptied with every fallible allocation of its task refused; its control, the emptying replaced by the general unmap, FIRED: "stage 6 self-check failed: a space's end left regions or resident pages when its allocations were refused" (`ex6-c-core` on 005c45229, sha256 e51852611566cc94239ac2a0353c936f7513198c507dd1be11c3b8ae36860ea5). Consultant ledger 9740.

### F-116 — a file cut and written again read zeros once its pages were written back and reclaimed
*State: closed.*


**Found 2026-11-13, closed 2026-11-13, Major** (sighted on the N150 box and reproduced in KVM by ef-30fps; reserved by the certification consultant, ledger 9881; filed and closed by ef-30fps. Scope: the load ring, the Linux personality's page store and `ferrix-btrfs-vfs`; the item's L.object.188 held. Pre-existing since a writable mount's clean pages became reclaimable, stage 12). Major: H.QUOTA.12's read-back was unmet, wrong bytes were read, and a write into part of such a page wrote zeros to the disk.

The page store keeps a bound below which an absent page is its source's to fill. A truncation lowered it to the cut (`Pages::discard_from`) and nothing raised it: a source was taken to know the file as it was. The writable btrfs cuts its volume in the same call, and reclaim may drop its clean pages. So a page written past the cut, written back and reclaimed was absent and not the source's, and read as zeros for the life of the inode's object, though the volume held it. A write into part of such a page took a zeroed frame for it, and the writeback put the zeros on the disk around the bytes written.

On the N150 on 2026-11-13: Steam's `~/.steam/steam.pid`, made by `O_TRUNC` and five bytes, read `1840` at each probe for 220 s and five zero bytes from the moment Endfield's load reclaimed the cache, its times unchanged and its writer alive; after a sync and a reboot it read `1840` (`~/.local/share/ferrix/ef-30fps/runs/pidfile1/`). A second `steam steam://rungameid/...` then found no running client and started a whole one, which is why a game relaunched without a reboot made no window.

*Closes when* `cut_then_reclaimed` holds with the `source_cut`-removed control FIRED, stage 8's store check holds with its controls FIRED, and the case of a write into part of a page whose fill a truncation overtook holds with its control (ledger 9881).

*Closed 2026-11-13 (ef-30fps, branch `fix/cut-reclaim`, c4740e3bb; consultant ledger 9881 B1, C1-C8, and 9898):* a truncation tells the store when the volume holds the cut (`Pages::source_cut`, from `RwBtrfs`'s `set_len` after the volume's own truncate, which zeroes the rest of the sector the cut falls in), holding the pages from the cut on still until then. The store counts the cuts made and answered and, with none open, takes absent pages from the source again; until then reclaim leaves every page that reaches past the bound; a fill that began before the last cut or its answer keeps nothing; and a write into part of a page fills it until it is there, at most eight times, and then answers `EIO` rather than write into a zeroed frame (B1; c4740e3bb is the commit reviewed as d8faa0f30 with that loop moved into a method of its own for clippy's nesting bound, the controls run again on it). H.QUOTA.12's criterion names the case. Evidence: `fs/btrfs_write_check/reclaim_check.rs::cut_then_reclaimed` (three files; the `reclaim` line of `test-btrfs`), `fs/check.rs::check_a_store_goes_back_to_its_source` at stage 8 on x86-64, AArch64 and ARMv7-A at two processors, and `ferrix-btrfs-vfs`'s host test `a_truncation_tells_the_store_when_the_volume_holds_the_cut`. Controls, `gate.sh control --expect` on c4740e3bb, x86-64 under KVM, each FIRED (panic), logs in `~/.local/share/ferrix/logs/queue/` with their sha256:

* `cut2-ctl-a-word` (`test-btrfs`; the truncation's word left out): "stage 12 self-check failed: a page written after a cut and written back stayed through a reclaim", 34b9332fae4d1964862c79af85cd2407b041030780651342485e126e3e0c3162;
* `cut2-ctl-b-moves` (`test-boot`; the fill's count of moves ignored): "stage 8 self-check failed: a fill a truncation overtook kept the bytes it read before it", 76eb353e7dd4d77ab4c2e089ef7e8fcf2af5ed1490324d67a94623b1edf86051;
* `cut2-ctl-c-reclaim` (`test-boot`; reclaim's bound left out): "stage 8 self-check failed: reclaim did not leave exactly the pages that reach past an open cut", c00dab3f3127c8724dd399b30babcfaea0e6f7c3a13692daed2274be08c6cd30;
* `cut2-ctl-d-open` (`test-boot`; the count of open cuts ignored): "stage 8 self-check failed: a store went back to its source while one of two cuts was open", 748540c1bc37125fcfefa47b26fbe322aca844eb89708602398a56414e9f9580;
* `cut2-ctl-e-write` (`test-boot`; a write's fill made once): "stage 8 self-check failed: a write whose fill a truncation overtook wrote into a zeroed page", 532382301476e90493dd85a9b120d795d2572cf277a261d5e2e536e2a0900711.

The box, on an image of the first version of the fix (fbd036984, before B1): the game launched, killed in its world and launched again 100 s later without a reboot reached the world; the pid file read the first client's pid at each of 49 probes and no second client was started (`~/.local/share/ferrix/ef-30fps/runs/cb1/`). Not a closing condition: the emulator shows the defect. What is left open beside it: a write and a truncation of one btrfs inode are not ordered against each other (`docs/BACKLOG.md`), and F-117. This is internal review, not independent verification (F-27).

### F-117 — the object's pages lock and the page store's bound lock were taken in both orders
*State: closed.*


**Found 2026-11-13, closed 2026-11-13, Moderate** (found by the certification consultant by reading, ledger 9881, in the review of F-116's fix; not reproduced; filed and closed by ef-30fps. Scope: the item's `Vmo::commit_within` calling into the load's page store. Pre-existing: the lock was `sourced_below`'s before F-116's fix renamed it). Moderate: two processors stopped for good is a loss of service a program can bring about by reading a file under memory pressure, with no report; no wrong data.

A fault through a file mapping commits its page under the object's pages lock, and for an absent page asks its filler whether the page is the source's (`Vmo::commit_within` -> `Vmo::sourced` -> `Filler::is_sourced`). The Linux personality's store answered under its bound's lock (`fs/pages.rs`, `Fill::sourced`). A fill keeps its pages under that same lock and takes the pages lock inside it (`Fill::fill_run` -> `Vmo::insert_absent`). On two processors and one file, a fault whose page went between its fill and its commit, which reclaim does under memory pressure, beside any fill at its keeping, holds one lock each and waits for the other: both stop, with preemption off, and every later task that touches the file behind them.

*Closes when* the question takes no lock a fill holds across the pages lock, with a boot case that asks it while that lock is held, and its control.

*Closed 2026-11-13 (ef-30fps, branch `fix/bound-lock-order`, 258618066; consultant ledger 9909):* the bound is mirrored in an atomic, stored under the bound's lock each time it changes, and `Fill::sourced` reads it without the lock; the answer was never more than the bound at one instant. The lock stays for the writers and for a fill's keeping, so the one order left is bound, then pages. `fs/check.rs::check_a_commit_asks_without_the_bound_lock` asks `Vmo::sourced` with the store's bound lock held, at stage 8 on every boot; a question that took the lock would not fail with a message but stop the boot after the `bound` line, which is what its control shows. Controls, `gate.sh control` on 258618066, `test-boot` on x86-64 under KVM, logs in `~/.local/share/ferrix/logs/queue/` with their sha256:

* `bound2-ctl-f-lock` (the question takes the bound's lock again; `--expect-line`, the boot given 60 s): FIRED (line, no panic), the last line the `bound` line, cb1252f20c25c82c387115a5d6eec9bb58a2d92687568d1b07b52948ef3d22e7;
* `bound2-ctl-g-drop` (ledger 9898 L2; the bound read where the pages are chosen): FIRED (panic), "stage 8 self-check failed: a reclaim that chose its pages before a cut dropped one that reaches past it", 8033e67a8f7d75ef2962013aaba68d7505aabd0915dff96434b22931e50c0beb;
* `bound2-ctl-h-refuse` (ledger 9898 L1; a write goes on after eight fills): FIRED (panic), "stage 8 self-check failed: a write whose every fill a truncation overtook was not refused with EIO", 220c12ea084fb837ad9355a22b94e6049da6a10976ed89e18ff1e57df2360b88.

This is internal review, not independent verification (F-27).

### F-123 — a device-tree boot under personality=user with more devices than the first DEVICES message had room for did not start devmgr
*State: closed.*


**Found 2026-11-26, closed 2026-11-26, Moderate** (found by sebastian-27e while bringing `test-driver-model` to a `personality=user` kernel; reserved and confirmed by the certification consultant, ledger 10162 E2; filed and closed by sebastian-27e. Scope: the item's `discovery::devmgr::write_devices`. In the tree since 2bbd94ddf and f687dcd3f added the block cores' and `netd`'s channels to the first message; `fast` builds it on AArch64). Moderate: no driver starts, so no device is served; it failed closed and said so by name.

Under `personality=user` the kernel's first DEVICES message to devmgr carries the job, the drivers' images, the debug log and up to three cores' channels beside two handles a device. `write_devices` left room for the devices as if the debug log and one channel were all there was beside the job and the images. So with enough devices the message carried more than the 64 handles a channel takes, the write was refused, and the boot said `devmgr   did not start: DEVICES could not be written to devmgr's channel`. An ACPI boot of AArch64 hands devmgr 5 devices and never met it. A device-tree boot of QEMU `virt` (`acpi=off`) hands it 44, and met it every time: `n27e-tdm1` on e712b3356, 84abe0daf61f07e7aa2546e8190e18673f40424413746732bc2a5f2a9bfe13a5.

*Closes when* the first message's room is counted from what it carries, L.device.88 states the rule, and a check that boots that many devices passes with a control that puts the old count back.

*Closed 2026-11-26 (sebastian-27e, branch `mk-e/m5-debts`; consultant ledger 10162):* the room is the handle limit less the protocol's own count of the message with no device in it (`Devices::handles`), so what is counted and what is carried come from one place. `test-driver-model --arch aarch64 --personality user` boots the 44 devices, devmgr starts and serves the test's device (`n27e-r-tdm-user`, aarch64 TCG, ce82c6f579332ec2101fdb4fdd1dd65624f97211455491aca3a95f0fb58df287). Control, `gate.sh control` on a4e14418c, the old count put back: `n27e-c-count2` FIRED (line, no panic), `devmgr   did not start: DEVICES could not be written to devmgr's channel`, 32c787195fae7ffde5044840388e255384a6bfe90930a7aae34005dc7f9aadcd. A host test of the protocol crate that holds the rule without a boot is a BACKLOG row.

This is internal review, not independent verification (F-27).

### F-125 — under fast a refused attachment gave a translated node an untranslated domain: K14's grant failed open at no memory
*State: closed.*


**Found 2026-11-05, filed and closed 2026-11-26, Moderate** (found by the certification consultant by reading, ledger 7166 F.3, and recorded in `docs/microkernel/FLIP.md` alone; reserved by the consultant, ledger 10291 K9; filed and closed by sebastian-27e. Scope: the core's `iommu::domain_placed`, on VT-d, AMD-Vi and SMMUv3 alike; `fast` builds it on AArch64). Moderate: a node judged translated, and so not held to K14's grant by `flag_nodes`, reached all of memory without the grant when its attachment found no memory; it needs the machine short of a frame or a VMID at the driver's start.

`boot_authority::flag_nodes` holds to K14's grant, before any handle exists, every node nothing would translate, and passes over a function a unit would translate. When that unit then refused the function's attachment -- no frame for its tables, no VMID or domain identifier, the MSI doorbell not mapped -- `domain_placed` answered `Domain::untranslated()`, and `DeviceNode::domain` gave the driver a domain whose pins reach every frame.

*Closes when* a kernel held to K14's grant gives such a function no domain, L.iommu.110 states it, and a check that makes the refusal requires it, with a control that puts the untranslated answer back.

*Closed 2026-11-26 (sebastian-27e, branch `mk-e/k14-no-memory`; consultant ledger 10291):* under `iommu::HELD_TO_K14` (`fast`, `max`, or level sc2 or sc4; `flag_nodes` reads the same const) a refused attachment gives no domain, so `DeviceNode::domain` answers `AllocError` and nothing pins; any other kernel keeps the untranslated domain. `iommu::check::check_attach_refused`, on a user kernel before the first processes, fails once the first allocation of an attachment to the first function a unit would translate, and requires no domain in a held kernel and an untranslated one otherwise, and nothing left attached in the unit; a boot of `fast` must print its line. Controls, `gate.sh control`, logs in `~/.local/share/ferrix/logs/queue/`: `n27e-kc2-held-a64` (the held arm made to answer untranslated, `fast`, AArch64 TCG) FIRED (panic), "a refused attachment gave a domain in a profile held to K14's grant"; `n27e-kc2-open-x86` (the open arm made to answer none, `--personality user`, x86-64 KVM, VT-d) FIRED (panic), "a refused attachment gave no untranslated domain". The held arm on x86-64 waits for `fast` or `max` to build there (BACKLOG).

This is internal review, not independent verification (F-27).

### F-121 — on a checked user-kernel boot the drivers ran outside drivers.slice, and L.device.54's check read a slice nothing ran in
*State: closed.*


**Found 2026-11-26, closed 2026-11-26, Moderate** (found by sebastian-27b tracing `Load(Copy(Fault))` under `kernel_memory=retyped`, diagnostic commit 7f86b1c71, log `n27b-diag640c`; confirmed by the certification consultant on `develop` at a06e86da8 and reserved there, ledger 10128 Y4; filed and closed by sebastian-27b/drivers-slice. Scope: `discovery::devmgr::drivers_job` and its two callers that start devmgr, in every image; pre-existing, and built by `fast` on AArch64, which carries checks). Moderate: an objective, L.device.54's, met in evidence on a job nothing ran in; no seal was lost, the anonymous job being sealed and measured as the named one is.

On a user kernel devmgr starts after stage 10 (`devmgr::start_detached`, for linuxd). Stage 10's `syscall::rehome_check::check_drivers_sealed` finds no `drivers.slice` there and no driver bound, and makes it by `make_drivers_job`, which keeps it in `DRIVERS_KEPT`. `drivers_job` did not read what was kept: devmgr's own call then met `JobError::Exists` and made an anonymous job of the root, sealed and measured, and started devmgr and every driver in it. So the check walked a slice with nothing in it, a limit written to `drivers.slice` bound nothing, and under `kernel_memory=retyped` a second 64 MiB promise stood undrawn (jobs 103 and 116 of `n27b-diag640c`, both drawn 0), which left linuxd's arena short.

*Closes when* the job devmgr starts in is `drivers.slice` on both paths that start it, checked on every checked boot with a control.

**Closed** by sebastian-27b/drivers-slice: `drivers_job` answers the slice kept when there is one, and `devmgr_job`, which both start paths now take, holds the job to `drivers.slice` under checks (`check_one_slice`, L.object.344, FX-1006; the retyped build's one drivers' promise is the sizing landing's, with its own requirement); L.device.54's statement and criterion say its four paths. The fallback that remains, an anonymous job or a root of its own when the named child is refused for memory, stops a checked boot by that check and goes on open in an unchecked one: a BACKLOG row. The rows and the control are named in the landing's commit message.

This is internal review, not independent verification (F-27).

### F-128 — under kernel_memory=retyped a holder of RESERVE could grow or shrink a promise the kernel made at boot through job_reserve
*State: closed.*


**Found 2026-11-26, filed and closed 2026-11-26, Moderate** (the ledger's Medium; found by sebastian-27b reading K16.9's fourth global, devmgr's `RESERVE` on `drivers.slice`; reserved by the certification consultant in a wider form (ledger 10655), withdrawn and reserved again in this narrower form (ledger 10673), confirmed by N1's case (ledger 10688); filed and closed by sebastian-27g. Scope: `object::quota::Quota::set_reservation`'s resize branch, reached by `syscall::native::job_reserve`, in every build; only `kernel_memory=retyped` grants a program `RESERVE` on a job the kernel reserved (`first_rows::DRIVERS_JOB`), and no profile builds `retyped`). Moderate: K16's property, that what is promised is decided by the kernel at boot, was left open to a user-mode server the kernel does not trust for it; devmgr never asks, and no sighting.

Under `kernel_memory=retyped` devmgr holds `drivers.slice` with `RESERVE`. `job_reserve` on a job that already reserves went straight to `mm::reservation_resize`, with no test of who made the reservation and none of the seal: its only holds were the job's own memory limit and the admission against the free frames. So a server outside the kernel could grow the promise the kernel made, after the seal, out of the free room a restart, a further partition or the pool would need, or shrink it to what is drawn. B's diagnostic rows, never landed (branch `sebastian-27b/n1-diag`, b2cfe836f and 9ec9b2881), show the reach, not a sighting: the real call through a `RESERVE` handle grew and shrank a reserving job's promise (`n27b-n1-call`, x86-64 KVM), and `drivers.slice`'s promise after the seal was grown from 64 to 80 MiB and put back by the same `set_reservation` the arm calls (`n27b-n1-slice2`), the room taken being the unpromised eighth, the pool's and the kernel's own (K16.md §4.1).

*Closes when* a reservation the kernel made is neither grown nor shrunk through a call, L.object.350 states it, and a case through the real call requires the refusal, with a control that takes the refusal away.

*Closed 2026-11-26 (sebastian-27g, branch `sebastian-27g/fix-a`; consultant ledger 10673 N2-N6, 10688):* fix (a). The kernel's own entry, `Job::set_kernel_reservation`, marks the slot it reserves as the kernel's; `job_reserve` takes the call's entry, `Job::set_reservation_by_call`, refused `BAD_STATE` on a marked slot, grown or shrunk, with nothing changed; a reservation made through the call is resized by it as before. K16.md §4.2 lists every promise the kernel makes and who could reach it, the restart path included. `object::reserve_check` and `syscall::native_check` (the real call through a `RESERVE` handle) require the refusal, L.object.350. Controls, `gate.sh control` on 2926490f1, x86-64 KVM and AArch64 TCG: the mark's test removed, FIRED "a call grew a reservation the kernel made" (`n27g-a2-ctl-x86`, `n27g-a2-ctl-a64`); the arm put back on the kernel's entry, FIRED "a call grew a promise the kernel made" (`n27g-a2-arm-x86`, `n27g-a2-arm-a64`). Option (b), `RESERVE` split, is BACKLOG's row under F-128's number.

This is internal review, not independent verification (F-27).

### F-129 — under personality=user a refused start of a Linux program's process or thread was reported to the forking program as a started child
*State: closed.*


**Found 2026-11-26, filed and closed 2026-11-26, Moderate** (found by sebastian-27c tracing K16.9's small-limit row, candidate K9-1; reserved by the certification consultant, ledger 10735; filed and closed by sebastian-27c. Scope: linuxd's `lift::core::sched` `PreparedTask::launch`, under `personality=user` in every build; ring 0's launch takes nothing and cannot be refused). Moderate: a program's `fork` could answer a pid nothing runs under, and its `wait` never end, on any ring-0 refusal of the child's process (no memory, a pid table at its limit); seen only under K16.9's limit, not on develop's rows.

linuxd starts a Linux program's first task by making a ring-0 process for it (`sys::process_new`, `process_create_shared`), and a later thread by `thread_create`. A refusal there was printed ("linuxd: a process could not be made", "a thread did not start") and dropped: `thread_gone(false)` ended nothing, the task came back as started, `start_forked` answered `Ok`, and `fork` gave the parent the child's pid. Sighting: `test-btrfsd` under `--set kernel_memory=retyped` with `max_processes = 2` hung after `btrfsd-row: started` until its 120 s timeout (`n27c-k9-z5-small2`, on the K16.9 WIP); the same description on develop, which reads no limit, passed (`n27c-k9-s1-small2-dev`).

*Closes when* every start a kernel below may refuse answers its caller (fork and clone `EAGAIN`, a native start refused), nothing of the child is left, and a row through a real refusal requires it, with a control that drops the refusal again.

*Closed 2026-11-26 (sebastian-27c, branch `sebastian-27c/f129`; consultant ledger 10735 H1-H6, 10764 T1-T4, 10775 X1, 10812 Y1-Y4, 10859 K1-K7):* `PreparedTask::try_launch` in both scheds, ring 0's always `Ok`; every product caller of launch takes it (`start_forked`, `start_thread`, `start_on`, `PreparedStart::start`, lift's `spawn_user`), and lift's infallible `launch` is gone. A refused launch gives back the stack it made and the task reference on it, and a ring-0 process made and refused its start, or a thread counted on one, through `fill::kernel_process_thread_gone`; the start's claim stays unspent and `fork` disowns the child. The row `test-refused-fork` boots with the check-only word `ferrix.check_refuse_process=60` (ring 0 under `checks=on` refuses that call of `process_create_shared` once, `NO_MEMORY`): busybox forks children until one fork answers `EAGAIN`, every child it started is running, and its next fork runs (`n27c-f129h-rf-x86`, `n27c-f129h-rf-a64`). Control, `gate.sh control`: the refusal dropped again in lift's `try_launch`, FIRED "a forked child is listed and never ran" on x86-64 KVM and AArch64 TCG (`n27c-f129h-c-x86`, `n27c-f129h-c-a64`).

This is internal review, not independent verification (F-27).

### F-130 — a region's process was made past its job's task limit by process_create_shared
*State: closed.*


**Found 2026-11-26, filed 2026-11-26, closed 2026-11-26, Moderate** (found by sebastian-27c tracing F-129's T1, reserved by the certification consultant, ledger 10775, restated to `process_create_shared` in 10859; confirmed by G1's row and filed by sebastian-27c, ledger 10906; a second maker named at review, 10968. Scope, two makers in every build: `syscall::native::region`'s `process_create_shared`, which makes its process in the job with `Bare::new`; and native `process_make`, whose child `boot_authority::make` builds in the creator's job with `Bare::new` before `new_process_handle` moves it. `move_new_to`'s `move_charged` never reads `over_quota`: it charges the tasks the process charged, none for a refused core, and returns before any charge when the job is the same; so a creator at its own task limit could make a process past it in its own job, or put one uncharged into another. Native `process_create`, whose child is built in the root job, is refused at the target by that charge.) Moderate: a job's task limit does not bound the processes a region's maker puts in it; linuxd's forks are made this way.

`process_create_shared` makes its process with `Bare::new` directly in the job: `Process::new` charges `Resource::Tasks` and, refused, only sets `over_quota`, which nothing in ring 0 reads, and no move follows that would refuse. Row G1, a probe in `syscall::region_check` (branch `sebastian-27c/f130`, 16b44308d, judging nothing): "a job limited to 2 tasks, 3 processes made by process_create_shared, the last answered None (None: made)" (`n27c-f130-g1b-x86`, x86-64 KVM).

*Closes when* (ledger 10775 G2, G3; 10906) `process_create_shared` refuses at the limit with the status `process_create` answers through `move_charged`, nothing made or counted; `over_quota` goes or every maker reads it; G1's case requires the refusal, with a control that takes it away, on x86-64 KVM and AArch64 TCG; linuxd's fork past a job's task limit reads `EAGAIN` and the next after a child ends succeeds (10548 Z5's row for the task limit); the requirement that states the limit is named, corrected if its words leave a native making out; its own landing after a short code review; named in FLIP.md for `fast` until closed.

*Closed 2026-11-26 for a `personality=user` kernel's makers, shown by the two cases and their controls; for a Linux (in-kernel) kernel, stated and not shown: its `process_make` child is built by `exec::make_native_in` through `Process::new_shared` in the root job, which takes no limit, and placed by `new_process_handle`'s `move_new_to`, whose charge at the target job is the refusal (`JobError::Limited`, `SHOULD_WAIT`); its case is BACKLOG F-130 (d), owed before M5's flip (ledger 11003 R3). The creator case runs in a user kernel alone: its first landing ran it on every kernel and the default profile's boot stopped on it (`n27c-f130-post-boot`), corrected by 4e20e14c5 (sebastian-27c, branch `sebastian-27c/f130fix`; consultant ledger 10775 G2, G3, 10906, 10968, 11003):* `Bare::new_within` makes nothing past the job's task limit: `Process::new`'s refused charge marks the core over quota, and the core is dropped before anyone holds it, giving its count and pid back. Who refuses where: `process_create_shared` and `boot_authority::make` (`process_make`) take `new_within` and answer `SHOULD_WAIT`, the status `process_create` answers at its target's limit through `move_new_to`'s charge (`JobError::Limited`); `make` refuses a creator at its own limit even for a child meant for a job with room (fail-closed; building the child in the job it is for is a BACKLOG row); `Bare::new`, the boot makers', refuses as no memory (reworded when K16.9 gives such a job a limit, BACKLOG); Linux's fork reads `over_quota` in `family.rs`. linuxd's fork past the limit reads `EAGAIN` through F-129's path: `family::start_child` answers `EAGAIN` to every `start_forked` refusal whatever the status below (F-129's row ran `NO_MEMORY`, this one is `SHOULD_WAIT`); the limit's own row is 10548 Z5's, owed with K16.9 before M5's flip. L.object.81 states a native making; `syscall::region_check`'s case requires the refusal, the job's count unchanged, and a make once one is gone (`n27c-f130f-x86`, `-a64`); and a second case, a creator in a job limited to 2 tasks, requires `process_make`'s refusal the same way; controls on x86-64 KVM and AArch64 TCG: the refusal removed from `new_within` FIRED on the creator's case, which runs first, "process_make made a process past its creator's task limit" (`n27c-f130i-c-*`), and on the region's case before the creator's existed (`n27c-f130f-c-*`, `n27c-f130g-c-x86`); `make` answering `NO_MEMORY` for the limit FIRED the same sentence (`n27c-f130i-cm-*`).

This is internal review, not independent verification (F-27).

### F-138 — under personality=user no 32-bit program could return from a signal handler
*State: closed.*


**Found 2026-12-08, filed and closed 2026-12-09, Moderate** (found by agent d08b tracing `test-sud`'s i386 half under `--personality user`; reserved in `mk-allot.md`. Scope: linuxd's `lift::core::restricted::call_with_context`, under `personality=user` in every build since the lift (fa0ead524, 2026-11-04); x86-64 alone, the one architecture with a 32-bit ABI here; `present` and `desktop` answer the call in ring 0 and are not touched). Moderate: a 32-bit Linux program that takes a signal did not come back from its handler under a user kernel; M5-LIFT §12 already lists Wine's 32-bit half as failing under `personality=user` for another cause, and no row of the gate table ran a 32-bit handler's return under it.

linuxd answers a signal handler's return itself, ahead of the load's table, because the answer is a whole register frame and not a result: `call_with_context` matched the native `rt_sigreturn` and nothing else. A 32-bit program's `sigreturn` (119) and `rt_sigreturn` (173) went on to the table, which answers neither under the lift: linuxd said "no answer for system call", the program went on past the call with the handler's frame still on its stack, and ended ("pid 1 ended by signal 11 at 0xb, pc 0xb"). Sighting: `test-sud --personality user --set fs=server` on x86-64 KVM, the i386 half, once its two earlier causes were out of the way: "linuxd: no answer for system call 173 (Some(RtSigreturn))" (`d08b-s5-sud-user`, on 6814c1b1f). The same two lines stand in Wine's rows on develop e29336d25 under the same options (`d08b-s4-wine-sync`, `d08b-s4-wine-socket`: 173 and 119), rows that fail there for btrfsd's memory first.

*Closes when* a 32-bit program's two returns are answered as the native one is, each by its own frame layout, and a row under `personality=user` returns from a handler installed with `SA_SIGINFO` and from one without, with a control for each.

*Closed 2026-12-09 (agent d08b, branch `d08b/debts`; reviewed: ledger 11295):* `call_with_context` decodes a 32-bit number with `arch::decode_compat_syscall` and answers `Sigreturn` and `RtSigreturn` through the one `sigreturn(context, rt)` the native call uses. `test-sud`'s i386 half returns from its `SIGSYS` handler (`rt_sigreturn`) and from a handler without `SA_SIGINFO` (`sigreturn`, the step `take_plain_signal`): PASSED `d08b-s9-sud-user` (x86-64 KVM, `--personality user --set fs=server`, on 0c08d5dd7), and under `present` `d08b-s9-sud-present`. Controls, `gate.sh control` on the same hash, each answer taken out again: FIRED "linuxd: no answer for system call 173 (Some(RtSigreturn))" (`d08b-c-compat-rt`) and "linuxd: no answer for system call 119 (Some(Sigreturn))" (`d08b-c-compat-plain`). Not shown: a 32-bit program's return under a seccomp filter that traps the return itself, which no row asks.

This is internal review, not independent verification (F-27).

### F-140 — on AArch64 under personality=user a trapped call's handler read the call's number as its first argument
*State: closed.*


**Found 2026-12-08, filed and closed 2026-12-09, Moderate** (found by agent d08b running `test-seccomp --arch aarch64` under `--personality user`, a row the gate table did not hold; reserved in `mk-allot.md`. Scope: linuxd's `lift::core::trap`, the answer to a seccomp filter's `SECCOMP_RET_TRAP`, on AArch64 under `personality=user`; `fast` and `max` are built there. Ring 0's own trap, `present` and `desktop`, wrote the architecture's value already, and x86-64 was right by coincidence of the two conventions). Moderate: a sandbox that emulates a refused call in its `SIGSYS` handler, as Chromium's does, read a wrong first argument on AArch64 under a user kernel and emulated a different call; the filter's verdict itself was obeyed.

A trapped call is rolled back before `SIGSYS` is raised: the register the call would have answered in is given the value it had at the call, so that the handler's saved context is the call's. On x86-64 that register held the call's number; on AArch64 the result register is x0, which held the first argument. linuxd wrote the number on both. Sighting on develop e29336d25, AArch64 TCG: "seccomp: FAILED emulate: the SIGSYS handler found its context wrong: condition 8 of Chromium's five (2 signal, 3 si_code, 4 si_errno, 5 si_call_addr, 6 si_syscall, 7 si_arch, 8 the first argument)" (`d08b-s1-seccomp-a64-base`).

*Closes when* the rolled-back value is the architecture's, one definition per architecture beside its other call conventions, `test-seccomp` passes on AArch64 under `personality=user`, and a control writes the number again.

*Closed 2026-12-09 (agent d08b, branch `d08b/debts`; reviewed: ledger 11295):* `arch::syscall_rollback_value(abi, number, args)` in the lift's two architecture modules, the number on x86-64 and the first argument on AArch64, and `trap.rs` answers `Verdict::Trap` with it. PASSED `d08b-s9-seccomp-a64` (AArch64 TCG, `--personality user --set fs=server`, on 0c08d5dd7), with x86-64's `d08b-s9-seccomp-user` and `present`'s `d08b-s9-seccomp-present`. Control on the same hash, AArch64's value made the number again: FIRED "seccomp: FAILED emulate: the SIGSYS handler found its context wrong: condition 8 ..." (`d08b-c-rollback-a64`). `test-seccomp` on AArch64 under a user kernel is a row of FLIP.md's sweep from here on. Not shown: a 32-bit ARM program's trap, which no build here runs.

This is internal review, not independent verification (F-27).

### F-144 — on x86-64 a program could map the user half's last page, and a SYSCALL from its last two bytes handed SYSRET a return address that is not canonical
*State: closed.*


**Found 2026-12-09, filed and closed 2026-12-09, Major** (read by agent d09b for WINE-ON-MAX §1.6; reproduced, filed and closed by agent d10s; confirmed by the certification consultant, ledger 11422. Scope: x86-64, every profile, since `SYSRET` first returned to programs: `user::space`'s window, `[MMAP_MIN_ADDR, USER_VIRT_END)`, and the three `sysretq` of `arch::x86_64::syscall` that return to 64-bit code. Major: H.TRAP.6, the kernel's isolation from its programs, was unmet on Intel x86-64 while it stood).

Every space's window reached `USER_VIRT_END` = 0x8000_0000_0000, so `MAP_FIXED` of 0x7fff_ffff_f000 was taken (Linux exec, the first image and ferrix-process-builder even mapped the page themselves, `PROT_NONE`, above the stack, which `MAP_FIXED` replaced and `mprotect` could have opened), and no `sysretq` tested `RCX`. A `SYSCALL` in that page's last two bytes leaves `RCX` = 0x8000_0000_0000. The Intel SDM (Vol. 2B, 253667-093US, SYSRET, Operation and 64-Bit Mode Exceptions) raises `#GP(0)` for an `RCX` that is not canonical before `CPL` becomes 3; here the program's `RSP` was loaded by then and vector 13 has no IST stack, so the processor would push its frame, in ring 0, where the program pointed `RSP`, with the program's `GS`: CVE-2012-0217's class. **That ring-0 fault on Intel is inferred** from the SDM's order of operations and from Linux's own comments (`task_size_max` in `arch/x86/include/asm/page_64.h`, `do_syscall_64` in `arch/x86/entry/syscall_64.c`, 6.18.54); **it is not shown**: the only machines run were an AMD host, KVM and TCG, which take the `#GP` in ring 3. Sighting there, stage 8's mmap check on the unfixed tree (ab5049622, kept by `wip/d10s-repro-unfixed`): "pid 4 ended by signal 11 at 0x0, pc 0x800000000000: Fault { name: "general protection fault" }" (`d10s-repro-kvm`, `d10s-repro-tcg`).

*Closes when* no space maps the user half's last page, every `SYSRET` to 64-bit code loads `RCX` only from the user half, a check from user mode requires the page refused, and controls take each line away in turn.

*Closed 2026-12-09 (agent d10s; reviewed: ledger 11422):* both of Linux's lines. `user::space::MAP_TOP`, the window's top never past `USER_VIRT_END` less a page, for every space, `set_ceiling` and a region's space; the loaders map nothing there; a Linux `MAP_FIXED` past it is `ENOMEM` (L.user.248). `FERRIX_SYSRET_TARGET` before each of the three `sysretq` sets an `RCX` at or past `USER_VIRT_END` to zero and counts it (L.x86_64.287). **A stated difference from Linux:** Linux leaves by `IRET` and its program's fault reports the address it set; here the program faults in ring 3 at zero and its fault reports pc 0, since this kernel's `IRETQ` would fault in ring 0 on that address too. Controls, `gate.sh control`: `d10s-c1f-window` (the window's top put back) FIRED "stage 6 self-check failed: the user half's last page was mapped"; `d10s-c4-enomem` (the `ENOMEM` refusal moved a page up) FIRED "a fixed mapping of the user half's last page was not refused ENOMEM"; on the control bases `wip/d10s-ctl2-no-edge-probe` (e0ad621fd) and `wip/d10s-ctl2-window-off` (34630df74), never to land, `d10s-c2f-guard-fires` FIRED "the user half's last page was mapped, and SYSRET's guard sent the return from a system call at its last two bytes to zero" (the program's fault at 0, user, in ring 3) and `d10s-c3b-no-guard` FIRED "... a system call from its last two bytes ended its program with SIGSEGV" (its own `#GP` at 0x800000000000). Not shown: an Intel machine's fault before or after; L.x86_64.287 stays in the traceability baseline until a core-ring case plants an `RCX` (BACKLOG, owed by ledger 11422).

This is internal review, not independent verification (F-27).

### F-145 — under a user kernel a kernel call could judge the calling task's mode by another task's
*State: closed.*


**Found 2026-12-09, filed and closed 2026-12-09, Major** (found and closed by agent d10g; confirmed by the certification consultant, ledger 11524. Scope: `personality=user`, every profile that builds it (`fast`, `max`, development builds) and both architectures with restricted mode, x86-64 and AArch64, `max`'s claimed AArch64 included; since the per-processor task kind came in with K1 and K11, cb2672199, 2026-11-04. Major: restricted mode's isolation of a program from `linuxd`, a named objective of the user kernel (K11 §2.3's first row; `L.object.274`, `L.object.275`), was unmet while it stood).

`sched::running_restricted()` was `smp::this_cpu().is_some_and(PerCpu::runs_restricted)`, and `running_bare()` the same of the bare bit: find this processor's record, then load its task-kind byte through it. The two steps are preemptible with interrupts on, and a task moved to another processor between them read the byte of the processor it had left, which then described whatever ran there. Two decisions of the item rest on that read for a thread of a shared process: `AddressSpace::route` sends an address at or above `SHARED_BASE` to the region's space in normal mode and to the program's restricted space in restricted mode, and `Process::table_of_mode` and `caller_space` name the shared handle table and space in normal mode and the private ones in restricted mode.

**Observed**, under `--personality user` on QEMU KVM with four processors, in `test-intel-uapi`, whose wine-suspend part sends thousands of signals a second across ten threads: `linuxd`'s own normal-mode calls on a program's thread judged in restricted mode, so routed to the program's restricted space and its private table. Its copies into its own stack and heap answered `Fault` ("the program's context could not be read: Fault", then a handler's return through a zeroed frame, `SIGSEGV`) and its channel calls `BadHandle`, which ended the render node's bridge to its driver: 4 of 6 runs on `wip/d10g-intel-user` (`d10g-uapi-user-10`, `-12`, `-13`, `-15`). A diagnostic build (branch `d10g/copy-diag`, never to land) showed each wrong read: whenever the read said restricted for a task in normal mode, the record had been found on one processor and read after the task moved to another ("the record of cpu 3 said restricted, read on cpu 1"), 4 and 9 times in two runs (`d10g-diag-user-10`, `-11`). **Inferred and not observed:** the same window the other way, a restricted-mode native call of a Linux program judged in normal mode, naming `linuxd`'s shared table and reaching its space, which would be the program reaching `linuxd`'s authority.

*Closes when* the two reads cannot answer for another task than the caller, and the row that showed it passes where it failed, with a control that fires.

*Closed 2026-12-09 (agent d10g; reviewed: ledger 11524, 11539):* `running_restricted()` and `running_bare()` read the running task's own flags through `sched::with_current`, whose task pointer is one read of this processor's record (`sched::borrow`: one `GS`-relative load on x86-64, the field read with interrupts masked on Arm) and so names this task wherever it then runs; the task's mode is written by the task alone, with interrupts masked (`set_running_restricted`, `fast::set_mode`). The record's byte stays for x86-64's K1 fast resume, which holds its record with interrupts masked; `PerCpu::runs_bare`, then unread, goes. **The row's evidence is statistical:** after, the render-node branch with this fix (branch `d10g/copy-combo`, never to land) passed `test-intel-uapi --personality user` three times of three (`d10g-combo-user-1` to `-3`, wine-suspend losing no signal), where four of six had failed. **The control widened the window to make it fire:** the old two-step read planted back with a 4096-turn spin between the record and the byte. On the fix's first base (develop 5329be32e with the render node) `d10g-copy-ctl3` FIRED by the row's own line, "bridge   a write to the driver failed: BadHandle" (two earlier plants failed the row the same way on lines the control did not name, and are not counted). On the landing code the same exact plant failed the row by a hang in a render-node ioctl and printed no bridge line (`d10g-c3-copy-ctl`, DID NOT FIRE); the plant with a line naming the stale read FIRED (`d10g-c3-copy-ctl2`), its recurrence under the plant. Accepted together as the control (ledger 11539). **The reverse direction:** under a planted widened window, a restricted-mode task's mode was read as normal (`d10g-c3-copy-ctl2`: "the record read said restricted false, the task's own mode true"); whether such a read led a call to name `linuxd`'s shared table or space was not shown, and unplanted it was not observed. An in-kernel check that is not statistical is owed before the requirements' units count as verified by a check (BACKLOG, ledger 11524 X1). The same hazard was looked for at every other site of the 140 `this_cpu()` calls in `src/kernel/core` (ledger 11524 W1): its list is in this landing's commit.

This is internal review, not independent verification (F-27).

### F-146 — eight native services together took the debug log's services' share at about a third past its rate
*State: closed.*


**Found 2026-12-11, filed and closed 2026-12-11, Minor** (found by the row written for it and closed by agent d11t; confirmed by the certification consultant, ledger 11713 F1. Scope: `personality=user`, every profile that builds it; on develop from 881467a10 (NS-12, ledger 11694) to this landing; `max` at level none and no image with a claim. Minor: L.object.403's bound, which no objective holds yet, was exceeded by about a third).

`Bucket::refill` (`object/process.rs`), the token bucket of a service's job (L.object.402) and of the services' share (L.object.403), earned bytes for the time since its last refill, and when a write came in with a time older than that refill's it set the bucket's time back to it. A writer reads the clock in `debug_budget_takes` before it takes the bucket's lock, so with writers on several processors one regularly comes in with an older time than the last; setting the time back let the next writer earn the same stretch again.

**Observed**, under `--kernel-profile max` on QEMU KVM, in the row written for L.object.403's control, `test-services-share` (eight services at 2,048 bytes a second, their rates together the share): "every service together took 42710 bytes in 1182 ms" against a bound of 36,421 (the share's 16 KiB burst and 16 KiB a second), `d11t-ns12-share-1` FAILED on 7625f40da. One service, `test-services-flood`, never showed it: one writer brings no older time.

*Closes when* a refill cannot earn the same time twice, and the row that showed it passes where it failed, with a control that removes the share and fires.

*Closed 2026-12-11 (agent d11t; reviewed: ledger 11713):* `Bucket::refill` earns nothing for a time not after its last refill and moves nothing back. `test-services-share` PASSED on the fix ("every service together took 37622 bytes in 1702 ms" against about 44,300, `d11t-ns12-share-2`; `d11t-ns12-share-4` on d7efb353b), and its control, the share removed, FIRED ("every service together past the services' share", `d11t-ns12-ctl403-3`).

This is internal review, not independent verification (F-27).

### F-148 — the windows check read a host's stall of its held processor as a task run outside its window
*State: closed.*

**Found 2026-12-11, filed and closed 2026-12-11, Major** (opened by the certification review, ledger 11843, from d11k-tapp-ctl-2; traced and closed by agent d11x, reviewed: ledger 12023 C1-C3). Scope: `schedule=windows` with `checks=on` (`max`) on x86-64, its boot check's WN.4 case; no product behaviour. Major: an isolation self-check failed a boot with its cause not traced.

**Observed**, under `--kernel-profile max` on QEMU KVM at host load 27-40 (`d11k-tapp-ctl-2`, 74c9eb20c, log `logs/queue/d11k-tapp-ctl-2-windows-panic.log`): "FERRIX-PANIC windows self-check failed: windows: a task woken in partition 0's window ran outside its own", a WN.4 attempt woken at 170.31 ms, its window 171-173 ms, seen running at 192.33 ms in partition 2's window of a later frame. The boot kept no picks of WN.4; its W4 line (one pick of 157 2.31 ms late) is the main case's ring, measured before WN.4 ran.

**Traced** by a diagnostic build that is never landed (`wip/d11x-f148-diag`, 8681139dd and 3abbe751e: WN.4's 200 tries, the held processor's picks kept), booted under host-load bursts: `d11x-f148-diag-2` and `d11x-f148-diag-3` showed seven attempts past their window, each the same: the held processor halted with its timer asked for the frame's or the window's start, its first pick 2.9 to 10.5 ms after that ask, past the whole of partition 2's window, no pick inside it, and the task picked at the start of its window in a later frame. A stall of the host, which x86-64's check (`WINDOW_TIMER_HONEST`) failed as a run outside the window; no task ran outside its partition's window.

*Closes when* the cause is traced and WN.4's stall rule covers it, with a host case from the boot's figures and its control (the rule removed: the case fails) FIRED.

*Closed 2026-12-11 (agent d11x; reviewed: ledger 12023):* the check keeps the held processor's picks through each WN.4 attempt, and `ferrix_sched_windows::stall::late_run` reads a late stamp as a stall only under a hypervisor (`CPUID` leaf 1 `ECX` bit 31, C1), when every missed window of the task has no pick inside it and a first pick after its start asked no later than that start and made more than 2 ms after the ask, and the task was picked in a later window of its own. Such an attempt prints its figures and picks, reads `time NOT JUDGED` (a KVM row is not passed, ledger 10800 W4) and is not counted; the passing line says how many stalled (C2). On bare metal every late stamp fails as before, its picks printed. Host cases: d11k-tapp-ctl-2's figures and the reruns' traces read as stalls, and fail with the hypervisor bit clear (`on_bare_metal_a_measured_stall_still_fails`); the control `d11x-f148-ctl-rule-2`, the rule removed, FIRED on the d11k-tapp-ctl-2 case. Its limit: under a hypervisor a guest that masks interrupts on the held processor for over 2 ms reads the same, as the main case's measure does.

This is internal review, not independent verification (F-27).

### F-150 — the windows check's WN.4 case could wake its thread while it was still runnable and fail it for deciding no kick
*State: closed.*

**Found 2026-12-11, filed and closed 2026-12-11, Minor** (opened by the certification review, ledger 12034, from agent d11x's diagnostic run; traced and closed by agent d11x, reviewed: ledger 12089 L1-L3). Scope: `schedule=windows` with `checks=on` (`max`), the boot check's WN.4 case, every architecture; no product behaviour.

**Observed** once, in a diagnostic build that runs WN.4's attempts on after a judged one (`d11x-f148-diag-1`, 8681139dd, QEMU KVM, host load 27): "FERRIX-PANIC windows self-check failed: windows: a wake in partition 0's window decided no kick, suppressed or sent", the attempt woken at 1300.48 ms and run at 1301.05 ms, inside its window.

**Traced.** A wake decides a kick only for a task that is blocked; for one already runnable it does nothing, rightly, and the task runs when its window opens. The case did not wait for the thread's stamp after an attempt whose wake was stamped outside partition 0's window, so when the check's own processor stalled past partition 2's window after the look (the boot shows one look in 0.69 ms), that wake left the thread queued for the next frame's window, and the next frame's attempt woke it still runnable. The landed loop reaches it the same way: its `missed.2` path, a wake stamped outside partition 0's window, went on to the next attempt without waiting for the stamp. Reproduced by a diagnostic plant, never landed, that makes the thread runnable just before an attempt's wake (`d11x-f150-plant-2`, 860a1791f): the same sentence, the wake's path read as "not blocked" (`0x8a`), the task run 14 us into its window. The other stall the shape allows, a wake that finds the thread blocked but not yet switched off the held processor, was planted too, never landed (`d11x-f150-plant-1`, 4b70765ce: the thread held between marking itself blocked and its switch, interrupts masked, until the next wake) and did not fail: that wake decided a kick and it was counted. The waker is a kernel thread, so no pull applies, and the thread is pinned to the held processor, so no placement elsewhere.

*Closed 2026-12-11 (agent d11x; reviewed: ledger 12089):* each attempt waits, 20 frames at most, for the thread to be asleep (blocked, on no run queue, not running on the held processor; past them the case fails by name) and reads it so again at the wake's instant, where an attempt whose thread is not is not made and is counted in WN.4's NOT JUDGED line. Controls on the landing's hash: `d11x-f150-l-ctl-read`, the read at the wake replaced by a second wake, FIRED with the sentence; `d11x-f150-l-ctl-gate`, a second wake planted before the read, FIRED (no attempt made, "50 with the thread not asleep at the wake", NOT JUDGED). `d11x-f150-l-max`, the `max` row on the landing's hash on a quiet host, PASSED with WN.4 judged (12089 L1); `d11x-f150-max` and `d11x-f150-max-2` before it were W4 stalls of the main case (2.76 and 3.99 ms), not F-150.

This is internal review, not independent verification (F-27).

### F-149 — the N150's first checks-on boot stopped on G3, whose byte loops through a COM1 the box does not have
*State: closed.*

**Found 2026-12-11, filed and closed 2026-12-11, Major** (opened by the certification review, ledger 11890, from agent d11u's step 0b on the N150; remedied and closed by agent d11w, reviewed: ledger 12074 L1-L3, 12154). Scope: x86-64 with `checks=on` (`max`), the interrupt remapping bring-up's check G3 (`L.x86_64.130`), on a machine with no 16550 at 0x3f8.

**Observed** on the N150 (develop b1f9103e8 plus an sshdt line, `max`, checks on; `mk-handover/d11u/box/d11u-step0b-pstore.txt`): "FERRIX-PANIC a byte the port received while its line was masked was not read by the service after the conversion", FX-1012, `iommu/check.rs:216`, after the console's I/O APIC line was converted on VT-d unit 0xfed90000. Every earlier box image ran with checks skipped.

**Traced.** The box has no legacy COM1: its Linux finds no ACPI PnP device ("pnp: PnP ACPI: found 0 devices"), the 8250 driver claims no port at 0x3f8, and its one UART is the LPSS controller at PCI 00:1e.0, memory-mapped and disabled. An I/O read nothing decodes answers 0xFF, so the line status said data was ready and the service read 0xFF, never G3's 0xF5.

*Closed 2026-12-11 (agent d11w, 6f3c2a896; reviewed: ledger 12074, 12154):* before configuring COM1 the kernel writes 0x5A and 0xA5 to its scratch register and reads each back, reads the line status and data registers raw, and says whether a 16550 answers (`L.x86_64.288`). Where none does, G3 and R5 plant nothing and say NOT RUN with those reads, never a pass, and the receive path takes no 0xFF byte as input. `test-no-com1`, a q35 under KVM with no serial port whose log is read from the pstore region over QMP, PASSED on the landing hash (`d11w-land-nocom1`); its controls on 58efa71fd, the same kernel and row before the restack, FIRED: `d11w-ctl-port` (the look said to find a port: G3 runs and the boot stops on FX-1012, as the N150's did) and `d11w-ctl-read` (the receive path's guard removed: the absent port's 0xFF bytes reach the log). On the N150 (main-d11w-g3, develop 6f3c2a896, checks on; `mk-handover/d11w/box/d11w-l3-pstore.txt`) line 35 says "console  no 16550 answers at 0x3f8: its scratch register was written 0x5a and 0xa5 and read back 0xff and 0xff; line status 0xff, data 0xff", line 105 "iommu    G3 NOT RUN: no 16550 answers at 0x3f8: ...; no port can carry the byte it loops back while the console's line is masked", and line 106 "iommu    vt-d unit 0xfed91000: the console's I/O APIC line converted: vector 0x40 retired, 0x41 through interrupt entry 1", with no FX-1012; the box's inspection Linux has no serial entry in `/proc/ioports` (`mk-handover/d11w/box/linux-ioports.txt`). The same boot then stopped at stage 10 on FX-0950, a different check: F-152, whose rerun shows these lines again past stage 10. `L.x86_64.130` is not shown on the N150 (no port).

This is internal review, not independent verification (F-27).

### F-153 — under schedule=windows a Linux program's cpu.weight write was answered as taken though the kernel refused it
*State: closed.*

**Found 2026-12-20, filed and closed 2026-12-20, Minor** (reserved by the certification review, ledger 12594, from agent rv64-max's test-vfs rows; remedied and closed by agent rv64-max, reviewed: ledger 12594, 12623). Scope: `schedule=windows` (`max`), the Linux personality's cgroupfs, every architecture. No isolation is lost: the weight is never applied. But the answer a program reads is false.

**Observed** in `cargo xtask test-vfs --kernel-profile max` on AArch64 (develop a5d727e12) and RV64 (`rv64-vfs`, 04aead506). Command 19's `echo 200 > cpu.weight` succeeded and `cat cpu.weight` read 100: "its output is missing `200`, or it came out of order".

**Traced.** L.sched.169 says a cpu.weight write shall be refused under `windows`, which has no fair class to weigh. `Job::set_cpu_weight` does refuse it: it answers `false` and leaves the weight alone. cgroupfs's `set_weight` (`src/kernel/extensions/personality/linux/fs/cgroupfs.rs`) skipped its audit record on `false` but returned `Ok` either way, so the shell saw the write taken. `object::rehome_check::check_the_weight` held `Job::set_cpu_weight` alone, never the write a program makes.

*Closed 2026-12-20 (agent rv64-max; reviewed: ledger 12623):* `set_weight` answers `EINVAL` when the job takes no weight, as it already did while `cpu.idle` is set. Under `windows` that is every job; otherwise only the tree's root, which has no `cpu.weight` in Linux. test-vfs's cgroup2 quota row now writes the weight with `|| echo "cpu.weight refused"`. Under `windows` it requires that line and a read-back of 100; elsewhere it requires 200, as before. L.sched.169's criterion names the row.

Rows on the fix's commit, all PASSED:
- `f153b-vfs-rv`: RV64 max, 24 of 24.
- `f153b-vfs-a64`: AArch64 max, 24 of 24.
- `f153b-vfs-x86`: x86-64, `schedule=fair`, which still reads 200.

Control `f153b-ctl` (AArch64 max): `set_weight`'s refusal taken out, and the write answered as taken again. FIRED: "command 19 (sh -c): its output is missing `cpu.weight refused`, or it came out of order". docs/backlog/red.md's red-015 is closed.

This is internal review, not independent verification (F-27).

### F-154 — the kernel started drivers on disks the DMA gate had refused
*State: closed.*

**Found 2026-12-22, filed and closed 2026-12-22, Major** (found by agent oracle-direct while testing mediated DMA; number and severity by the certification review, ledger 12774). Scope: kernels with `personality=kernel` (`present`, `desktop`), every architecture, on a machine whose devices the gate refuses. `max` and `fast` do not have the path, and on the reference machines devmgr starts its disks, so it is not taken there.

**Observed** on develop 005433d59's driver check, x86-64 KVM, VT-d's interrupt remapping off, no `ferrix.unisolated`: devmgr refused its four disks by name and reported "0 started, 4 failed"; then "driver   blk serves vda vdb vdc". On an unlanded branch, on a machine with no IOMMU, a hostile block driver started this way copied memory it was never given onto its disk.

**Traced.** `check_block_ring` calls `check_devmgr`, which answers whether devmgr started anything. Where it did not, `driver_check::run` starts `/lib/drivers/blk` on every virtio-blk function itself: the path from before devmgr existed, kept for an image without one. It never read `device_isolation`. `docs/DMA-GATE.md` argued that devmgr's `start` was the only path that hands over a device; it is devmgr's only path, and this one is the kernel's. O.DMA was unmet there, without the opt-out and without a line that said so.

*Closed 2026-12-22 (agent oracle-direct, 7e1233d46; reviewed: ledger 12774):* the driver check asks `admission::admit` of every virtio-blk function first, with the boot's opt-out, and starts none if one is refused (`L.device.95`). `test-dma-refused` boots the machine above and PASSED on that hash (`dma-refused-1`). Control `dma-refused-ctl2` (the refusal ignored): FIRED, "the kernel started a driver on a disk devmgr refused".

This is internal review, not independent verification (F-27).

### F-155 — under fast a program could come back with another moment's vector registers
*State: closed.*

**Found 2026-12-22, filed and closed 2026-12-23, Major** (found by agent oracle-direct while testing mediated DMA; severity by the certification review, ledger 12779). Scope: x86-64 with `restricted_fastpath=on`, which among the profiles is `fast` alone.

**Observed** on develop cc2f6bdb6 under `fast`, x86-64 KVM: `dd | sha256sum` over the same bytes gave a wrong hash 21 times of 120 (`vs-hash-develop`). Nothing else said so: no fault, no refusal, no failed check. It reached any program on that processor, one that never uses restricted mode included.

**Traced.** The fast exit leaves the program's vector registers in the processor and notes that they are not saved yet. If the thread is switched out in that gap, `restricted::before_switch` saves them and tells the thread's record that its next save has nothing to do. It told "the running task's record", and by then the queue already named the incoming task as the running one. So the incoming task's next switch out saved nothing, and it came back with old registers; the outgoing task's were saved over with the program's. The thread's normal-mode record so took its restricted program's registers, MXCSR and the x87 control word included: a flow from the less trusted mode to the more trusted one. No path from one task to another was found, so this is a loss of integrity and not of confidentiality. It stood from 931b6ab5e (2026-11-05), when the lazy vector exit landed. `restricted-check`'s case 174 was written for this gap and missed it: it looked once, before the other thread had ever been switched out.

*Closed 2026-12-23 (agent oracle-direct, 67fe96012; reviewed: ledger 12782, 12783):* the switch hands `fast` the outgoing record (`L.x86_64.273`). The same test gave 0 wrong of 120 (`vs-hash-fixed`, run on 884baa9ec, the same code but for how its `unsafe` blocks are split; 67fe96012's message quotes 30 of 120 before the fix, which another branch's image gave). Case 174 keeps looking now, and case 195 is new: a yield in the gap, and normal mode's own vectors, MXCSR and x87 control word after it. Controls on 2cd5753ae: `vp-ctl-174` (the incoming record noted) FIRED, "case 174 did not hold"; `vp-ctl-195` (none noted) FIRED, "case 195 did not hold", by the control words, which it reads first. Ring 0 grew with this and F-156 by 317 lines of count A on x86-64 and 316 on AArch64; the baseline says so.

This is internal review, not independent verification (F-27).

### F-156 — a virtio device that goes round its IOMMU was called translated and given a driver
*State: closed.*

**Found 2026-12-22, filed and closed 2026-12-23, Major** (found by agent oracle-direct while testing mediated DMA; severity by the certification review, ledger 12779). Scope: every profile and architecture, on a virtual machine with an IOMMU whose virtio devices do not offer `VIRTIO_F_ACCESS_PLATFORM`. QEMU and libvirt leave the bit out unless told to offer it. A physical virtio function without the bit is refused now too, although its unit would have stopped it.

**Observed** on QEMU, x86-64 KVM with VT-d: a virtio disk without the bit was reported behind the unit and started, and its driver's transfers reached memory the unit had never mapped for it.

**Traced.** The kernel placed a function by firmware's tables alone. Those say which unit covers it, and not whether the host sends the device's transfers through that unit; only the bit says that. O.DMA was unmet there, without the opt-out and without a line that said so.

*Closed 2026-12-23 (agent oracle-direct, 2cd5753ae; reviewed: ledger 12782, 12783):* enumeration reads the bit from each virtio function before anything is given it. One not seen to offer it counts as going round its unit, is named with the host's setting that cures it, and is refused by `devmgr` (`L.iommu.112`, AoU-50). `test-iommu-bypass` is the row, and PASSED on that hash for x86-64 (`vp-byp-x86`, `-fast`, `-max`), AArch64 (`vp-byp-a64`, `-max`) and RV64 `max` (`vp-byp-rv-max`). Controls: `vp-ctl-round` (the bit not counted) FIRED, "not exactly one function was said to go round its unit"; `vp-ctl-ones` (a read of all ones taken for an offer) FIRED on the host test. ARMv7-A's virtio devices are all without the bit, for U-Boot, and its boot is held to exactly those going round the SMMU (`vp-boot-arm`).

What remains. A driver that was offered the bit and does not accept it is a second way round. On QEMU 10.2.1 the unit stays in such a driver's way, and it did not get the memory it asked for: `held-queue-trial2`, case `declined`, on a1932b36a (local tag `evidence/f156-held-disk-declines`), a trial tree that is not landed and whose reading and refusing of the bit is this one's. No row in the tree repeats that yet, and vhost's own devices were not shown. The host must keep to what its device offers (A.HOST). The rule sees virtio functions only, and not another emulated device that a host sends round the unit. Coverage of the changed files is unmeasured since this change.

This is internal review, not independent verification (F-27).

### F-157 — a writable btrfs mount returned rotten data as a file's, and a cut made it look sound
*State: closed.*

**Found 2026-12-23, filed and closed 2026-12-23, Major** (found by agent btrfs-faults' failure tests of btrfs; severity by the certification review, ledger 12792). Scope: every writable btrfs mount, `/` among them, on every profile and architecture. The read-only mount was not affected.

**Observed** in host tests on develop 112bc2e50: with one bit of a data sector flipped the read-only mount answered EIO and the writable one the wrong bytes. Of 10,000 volumes with random rot, 5,258 gave wrong bytes. After a cut inside such a sector the independent reader took the damage as sound.

**Traced.** `WriteVolume::read_file` read the first copy and compared nothing with the checksum tree. `truncate` read the sector the cut fell in the same way, wrote it back and summed it anew. FDP_SDI.2 and ASR-9 were claimed and not true there.

*Closed 2026-12-23 (agent btrfs-faults, b96d6ced5; reviewed: ledger 12792, 12793, 12794):* every sector is checked, the other copy taken where there is one, and a damaged one is DataChecksum; a cut inside one is refused with nothing changed (`L.btrfs.137` to `L.btrfs.141`). The same 10,000 volumes: 0. Controls on 834dd1a9c, all FIRED (host): `bf5-ctl-137` to `-141` and `-141v`. Coverage of the changed files is unmeasured since this change.

This is internal review, not independent verification (F-27).

### F-158 — the log the superblock names could be written over by its replay or by the next commit
*State: closed.*

**Found 2026-12-23, filed and closed 2026-12-23, Major** (found by agent btrfs-faults' failure tests of btrfs; severity by the certification review, ledger 12792). Scope: every writable btrfs mount, when the power goes during a replay, or during a commit after an `fsync`.

**Observed** in host tests on develop 112bc2e50: of 7,454 second cuts during a replay 225 lost, 146 of them volumes that would not open; of 224 cuts during the commit after a log, with the allocator about to go round, 7 lost the `fsync`.

**Traced.** A log is never committed, so the committed free space holds its blocks and the replay could allocate them. A commit that dropped a log gave its blocks back at once, as blocks of its own transaction. Either way a node could land on the log before the superblock that ends it was down.

*Closed 2026-12-23 (agent btrfs-faults, b96d6ced5; reviewed: ledger 12792, 12793, 12794):* the log's blocks are pinned until the commit that replaces the superblock is on the disk (`L.btrfs.143`, `L.btrfs.144`). Both sweeps: 0. Controls on 834dd1a9c: `bf5-ctl-143` and `bf5-ctl-144` FIRED (host). Coverage of the changed files is unmeasured since this change.

This is internal review, not independent verification (F-27).

### F-159 — a tree block's good second copy was not always used, and the chunk tree UUID was taken unchecked
*State: closed.*

**Found 2026-12-23, filed and closed 2026-12-23, Moderate** (found by agent btrfs-faults' failure tests of btrfs; severity by the certification review, ledger 12792). Scope: btrfs's write path, on volumes whose metadata is DUP.

**Observed** in host tests on develop 112bc2e50: with the first copy of each tree block in turn damaged four ways, 11 of 48 volumes failed; with the second, none.

**Traced.** The first copy with a good checksum was taken, and only then held to its parent's level and generation, so an old block left by a lost write hid the good copy. The chunk tree UUID, which goes into every new block, was read from one copy with no checksum.

*Closed 2026-12-23 (agent btrfs-faults, b96d6ced5; reviewed: ledger 12792, 12793, 12794):* a copy counts only if it is the one its parent named, and the UUID comes from such a copy (`L.btrfs.142`). Of 60 volumes, damaged five ways, 0 fail for either copy. Controls on 834dd1a9c: `bf5-ctl-142`, `-142f` and `-142u` FIRED (host). Coverage of the changed files is unmeasured since this change.

This is internal review, not independent verification (F-27).

### F-160 — an fsync after a new chunk, then a power cut, left a btrfs volume that did not mount
*State: closed.*

**Found 2026-12-23, filed and closed 2026-12-23, Major** (found by the certification review of F-157 to F-159; severity by the certification review, ledger 12792). Scope: every writable btrfs mount, from an `fsync` in a transaction that made a chunk until the next full commit.

**Observed** by the review through the writable mount on develop 112bc2e50: a file appended to 1 MiB at a time with `fsync`, the disk copied after each. From the 9th MiB, the first past the 8 MiB data chunk, no copy mounted: EIO writable, EINVAL read-only.

**Traced.** A log commit's superblock names the last commit's chunk tree. The log's data, or its own blocks, lay in a chunk that tree does not have.

*Closed 2026-12-23 (agent btrfs-faults, b29cd2b46; reviewed: ledger 12792, 12793, 12794):* `commit_log` commits when the transaction made a chunk (`L.btrfs.145`). The same 15 copies all mount and hold the file. Controls on 834dd1a9c: `bf5-ctl-145` and `bf5-ctl-145v` FIRED (host). Coverage of the changed files is unmeasured since this change.

This is internal review, not independent verification (F-27).

### F-161 — a btrfs log written by Linux was replayed as if it were ours
*State: closed.*

**Found 2026-12-23, filed and closed 2026-12-23, Moderate** (found by the certification review of F-157 to F-159; severity by the certification review, ledger 12792). Scope: a volume Linux left unclean, mounted writable by Ferrix.

**Observed** by the review with an imitation, a root item put into a log: the item landed in the fs tree, the log was cleared and the mount succeeded. No log written by a real Linux was tried.

**Traced.** Linux's log root is a tree of root items, one for each subvolume's log. The replay put items it did not know into the fs tree, so what Linux had promised was lost without a word.

*Closed 2026-12-23 (agent btrfs-faults, b29cd2b46; reviewed: ledger 12792, 12793, 12794):* such a log is refused before any change with `Unsupported::Log`, EROFS (`L.btrfs.146`). The read-only mount refuses an unreplayed log too, whoever wrote it, with EINVAL, as before; so a volume Linux left unclean does not mount until Linux has mounted it once. Control on 834dd1a9c: `bf5-ctl-146` FIRED (host). Coverage of the changed files is unmeasured since this change.

This is internal review, not independent verification (F-27).

### F-162 — an fsync could succeed and the file still have no name after a power cut
*State: closed.*

**Found 2026-12-23, filed and closed 2026-12-23, Minor** (found by the certification review of F-160, ledger 12793; severity by the certification review, ledger 12794). Scope: every writable btrfs mount, when another task syncs the volume or fsyncs a file just as a name is made, moved or removed. No objective of the item is unmet: ASR-9 leaves out what `fsync` does through a mount (AoU-3).

**Observed** by the review in a host test on this branch, with a clock that syncs another file when `create` asks the time: the new file's own `fsync` answered success, and after a power cut the file was gone (ENOENT).

**Traced.** A btrfs log carries no names, so the mount notes that one changed and the next `fsync` commits. `create`, `link`, `rename` and `remove` noted it before they took the volume; a commit in that gap cleared the note without holding the name, and the `fsync` after wrote only a log.

*Closed 2026-12-23 (agent btrfs-faults, 834dd1a9c; reviewed: ledger 12792, 12793, 12794):* the change is noted under the lock it is made under; `L.btrfs.147` says what a log commit does not carry. Controls on 834dd1a9c: `bf5-ctl-147` and `bf5-ctl-147r` FIRED (host). Coverage of the changed files is unmeasured since this change.

This is internal review, not independent verification (F-27).

### F-164 — cutting a file on a full btrfs volume threw away the transaction
*State: closed.*

**Found 2026-12-23, filed and closed 2026-12-23, Moderate** (found by agent btrfs-faults after the stress test; severity by the certification review, ledger 12799). Scope: every writable btrfs mount with no data room left, when a file is cut inside a sector. Against `H.STORE.6`.

**Observed** on develop 7e2f8c533 with `a_cut_with_no_room_for_its_sector_changes_nothing`, which this landing adds: the cut answered `NoSpace` and left the transaction aborted, which a mount answers by going back to its last commit, read-only.

**Traced.** `WriteVolume::truncate` dropped the extents past the cut, then looked for room to write the sector the cut falls in anew. The mount had cut its cache before it asked the volume, too, so a cut refused for want of memory, which aborts nothing, left the cache reading zeros where the volume still had the file; a later write there and an `fsync` put those zeros on the disk.

*Closed 2026-12-23 (agent btrfs-faults, the commit that files this; reviewed: ledger 12799, 12803):* the sector is written before anything is dropped (`L.btrfs.151`), and the mount cuts its cache only once the volume has taken the cut. Controls on 36a1113d7: `bd4-ctl-151v`, `-151m` and `-151d` FIRED (host). Coverage of the changed files is unmeasured since this change.

This is internal review, not independent verification (F-27).
