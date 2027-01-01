# FIRST-PROCESS: the kernel starts the partition manager, and makes a partition when asked

**Status: 2027-01-01. Step 1 is built (ledger 12886); so is step 2a, the archive's memory (§3.5); step 2b is a design cleared for code (ledger 12896), with none yet; step 3 is not judged.** The customer, 2026-12-31, on `max` and `fast`:
"why is the startup code of linuxd in the kernel [...] that does not make any sense"; to starting now instead of last,
"yes"; on the first form: "ideally the manager or someone else should request it as they should know that we need such a
partition from either compile time or run time config". It is `TINY-KERNEL.md` §3.9 and Cut 8 (D6, "yes" 2026-11-05).

**Review (ledger 12881, on the second form, 0ad344961; internal, not independent verification, F-27): the direction OK;
step 1 OK IF S1-S4; step 2 NOT YET, until FP.1-FP.14 are folded and looked at again; step 3 not judged.** This form folds
them, §8 saying where. It has not been looked at again; the open points the review of step 1 added are in §7. Line figures not marked *measured* are estimates.

## 1. Today, and what is wrong with it

Under `personality=user` the kernel starts three programs by path: `partmgr`, `devmgr`, `linuxd` (`BOOT-AUTHORITY.md`
§1). For `linuxd` it also filters the archive by a list of program names, loads the ELF image, lays out the boot page,
copies the command line, lists the PCI functions for sysfs, and hands over seven kinds of handle. *Measured*, no
blanks or comments: `linuxd_start.rs` 591 lines, `linuxd_move.rs` 203, `boot_authority.rs` 703, `first_rows.rs` 42.

None of that needs ring 0. It is there because M5 moved the Linux personality out of ring 0 and the kernel was the one
thing running that could start it.

## 2. What stops the simple move

"`partmgr` starts `linuxd` with `PROCESS_MAKE`" does not work, and should not:

* **The manager's job is sealed**, and H.OBJ.22 says a process in a sealed job "shall start no process outside it".
  `linuxd`'s job is the manager's sibling, under the kernel's root.
* **It cannot be the manager's child instead.** A child of the `partitions` job is measured and draws on that job's
  promise, and `linuxd` must be neither: it builds its programs' code at run time (Y.2), and its promise is what is left
  once everyone else has theirs.

**What the second form of this design got wrong**, found by the review and confirmed in the code: it had the manager start
`linuxd` with `PROCESS_START_SHARED`, which breaks H.OBJ.22's words and passes only because that call never asks
`may_start_in`; and it said a space's handle is good "until its process starts", when a change by handle is refused only
once the space was *granted*, and a start makes it a mark (`AddressSpace::reached`). The manager could have read and
rewritten `linuxd` for the machine's life.

## 3. The design: the manager asks and fills, the kernel makes and starts

**The kernel knows of no partition until it is asked for one, and starts nothing it did not make.** Which there are, what
is in them and how much memory they need is the manager's to know, from its description or its default (§3.4).

### 3.1 The conversation

On the channel between the manager and the kernel, which exists; each request answered, all of it over at the seal:

| Message | The kernel |
|---|---|
| **OPEN**, kernel to manager, after `devmgr` started | gives the archive, to read and no more, and the machine's facts |
| **MAKE** `(frames or the rest, frames the filling takes, its end is the machine's, domain)` | asks first whether the filling fits in what is nobody's, and refuses by name if not (X3). Then makes a job beside the manager's with a first promise of the filling, a region in it and one process that has not started, and puts what the row gives into **the region's own table**. Answers the numbers and one space handle |
| **START** `(which, entry, stack, argument)` | notes it. Nothing starts yet |
| **FILLED** `(the archive from this byte on)` | takes the archive's pages before that byte back, settles every promise, *the rest* last, puts the archive into the region's table, and answers each arena's size and the archive's number; refuses by name what does not fit |
| **GO** | **seals; then starts them all** |

§3.6 has them byte by byte.

* **H.OBJ.22 stands in letter and purpose (FP.1):** the kernel starts what it made. No member of a sealed job starts anything
  outside it, and **nothing asked for can run before the seal**. That is stricter than today, where further Linux partitions
  already run before it.
* **The manager's hold ends at the start (FP.2):** the kernel closes the space to changes by handle as it starts it, refused
  and not marked. This is new behaviour of a made partition's space, with its own check and control. **It never reads (X5):**
  the handle has `MAP`, `WRITE` and `EXECUTE` and no `READ`, as the process builder's always had, so `space_read` is refused
  before the start and after; and it can be neither duplicated nor passed on.
* **No handle is widened (FP.8):** `linuxd`'s console and debug log cannot be passed on today and still cannot, because the
  manager never holds them. Rows stay judged by the kernel, and `linuxd`'s first lines do not change. The job is given
  without `SUPERVISE`.
* **A partition's end (FP.9):** the request says "its end is the machine's", and the kernel then does what
  `linuxd_start.rs` does now with its status. So a reboot works with a hung manager, the audit names the partition that
  ended, and any end of the manager itself is still FX-0954.
* **It is a new interface into the item (FP.10)** and is written as one: its own high-level requirement; low-level ones for
  who (the sender attested by the kernel, since the channel's end can be duplicated and passed on), when, how many and in
  what form; a parser with host tests and a fuzz target. Words nothing asks for yet (window, measured, sealed, a limit of
  processes) are not in it (FP.11).

### 3.2 Who does what

| Step | Today | Then |
|---|---|---|
| Which programs, by path | kernel, three constants | kernel: `sbin/partmgr`. `linuxd`: the manager |
| That there is a Linux partition | kernel | **manager** |
| Its job, region and process | kernel, unasked | kernel, **on request** |
| ELF image, boot page, command line, device facts | kernel | manager; the facts from a read-only *machine page* the kernel fills |
| How much memory | kernel, by a rule for `linuxd` | manager asks; the kernel promises or refuses |
| The seal, and the start after it | kernel, inside `linuxd`'s start | kernel, at FILLED |
| What its end means | kernel, by name | kernel, **by the request's word** |

### 3.3 The order

The second form sealed before READY, which cannot run: `devmgr` starts after READY, reads its drivers from the archive,
holds a promise and sizes tables the seal counts (FP.5). So:

1. The manager starts the safety partitions and says READY, as today.
2. The kernel starts `devmgr`, as today, and **keeps** the ends that are for `linuxd` (W1). What the kernel itself attests on
   such a channel (L.object.396-398, 413) it writes itself, as today (FP.6).
3. MAKE, the filling, START; then FILLED: promises, seal, start.
4. A partition that cannot be filled is not started and is said, as today's further ones are; it does not end the manager
   (FP.13). An image whose machine's partition could not be started stops by name.

`fast` has no seal and no promise (`kernel_memory=heap`): the same conversation, FILLED starting what was asked for. Its
arena stays the kernel's to work out (W2): `Reservations::arena_unpromised` is a linked service of the kernel already, FILLED
is the first moment the free frames are final, and nothing starts between the sum and the start. So L.object.431 stands as it
is, and the manager does no such arithmetic.

**Who holds what until then (W1).** The manager never holds a handle that is for `linuxd`. The request's word "its end is the
machine's" marks the one partition that has the machine's devices, and for it the kernel puts `devmgr`'s three ends and the
file server's into the region's table at MAKE, beside the region, job, log and console, and answers their numbers; the row
is judged on the whole table, as today. The archive goes in last, at FILLED: only then has the manager let the programs in
front of the cut go (§3.5).

**Where the kernel waits (W3).** `boot_authority::run` does not return once a partition whose end is the machine's was started:
the boot task waits for that process's end and does what `linuxd_start.rs` does with its status, then `power::finish`. A
FILLED that started no such partition, or none by a deadline of its own, stops the boot by name. So no path leads from a
missing partition into `power::finish`.

### 3.4 Where the manager knows it from

* **Run time:** `etc/ferrix/partitions`. Every `fs=server` image has one today, and so every ordinary `fast` and `max`
  image, with `btrfsd`'s row alone. **Such a description says nothing of a first Linux partition**, and a `linux` row
  means a *further* one whose memory may not be 0. So the format gains a version with a row for it (FP.7).
* **Compile time:** the default, for a description of the old version or none: one Linux partition, the rest of the memory,
  `sbin/linuxd`. It is said in a boot line, so nobody has to guess which it was.
* The description is measured into PCR 9: a server image with sealed keys needs a new approval when its description changes.

### 3.5 The archive's memory: its own pages, handed on (FP.3, FP.4; step 2a, built 2027-01-01)

On a small machine the archive must not be held twice (K16 §4.7). The second form of this design lent the archive to the
manager and freed it in stretches, which was unsafe: freeing frames the manager still has mapped would show it another
job's memory. What was to be tried first works, and is simpler than what it replaces:

* **The archive linuxd is given is the initramfs's own pages** (`linuxd_archive`, L.object.427). They are taken out
  of every reader's reach, made allocated frames where they lie, and put into a VMO. Nothing is copied but the last page,
  which the archive may share with what the loader put behind it, and nothing is freed while anyone can read it.
* **The kernel knows no program by name for this.** The image's builder puts the programs only the kernel or the manager
  starts first, and an empty-looking file behind them that ends the page (`sbin/.native-end`, xtask's `natives_first`).
  What follows is an archive of its own. A root kept in memory is given that, and the rest of the initramfs goes back to
  the allocator. Any other root is given all of it, and so is one whose archive has no such file.
* **Who pays** is as before: a root in memory lets the archive go, so its partition pays; any other keeps it mapped, and it is
  nobody's. Charged to the partition there, the arena counted memory it never has (seen on the sketch: 3,225 frames).
* **A machine too small is still refused by name and first.** linuxd's image is now loaded in one step while the archive is
  held, which ended the servers beside it at 14 and 15 MiB. So the kernel asks before it loads whether the image and the
  first promise fit in what is nobody's.

*Measured* (x86-64 KVM, one processor, a BIOS loader, one boot a size; before is 352ca8631):

| | starts at | refused by name at |
|---|---|---|
| `build --minimal`, before and after | 16 MiB | 12, 13, 14, 15 |
| `--disk-root`, before and after | 72, 80, 96 MiB, on the btrfs root | 56, 60, 64 |

At 68 MiB the disk root's image reaches its init, before and after, but with `/` in memory: the disk's driver ends before it
publishes the disk. The arenas differ by 7 frames at most, but for 63 at 56 MiB.

`fast` still copies: it never had the move this replaces, and would have grown by 118 lines for one step. Step 2b gives both
kernels the one object below.

What leaves ring 0 of `max` with it, 164 lines of count A (`hf-ring0`): `linuxd_move.rs`, `discovery/image_steps.rs` and `ferrix-cpio`'s `without`, for
`linuxd_archive.rs` and `Frames::adopt`.

**For step 2b it gets simpler still (X1, X2).** There is one VMO, of the whole archive, in every boot. The kernel keeps it, and
gives the manager a handle with `READ` alone at OPEN: no `MAP`, so nothing but copies leave it, and none to duplicate or pass
on. The manager reads the programs out of it and finds the cut. At FILLED it names the byte from which the archive is
`linuxd`'s: 0 for a root that is not kept in memory. The kernel takes the pages before that byte out of the VMO, where no
mapping can name them, and hands the rest on. So `ferrix.root` and `.native-end` are no longer ring 0's to know, and a
disk root and a root in memory take one path. A further partition is given the same VMO, so its copy goes too.

### 3.6 The messages (X4)

All on the channel the kernel made for the manager, little-endian, 64 bytes each, what is not named zero and refused
otherwise. The sender of each request is the kernel's own record of who wrote (`CHANNEL_READ_ATTESTED`'s), and one that is not
the manager's process is refused like a malformed one.

| At | OPEN | MAKE | its answer | START | FILLED | its answer | GO |
|---:|---|---|---|---|---|---|---|
| 0 | `FXPO` | `FXPM` | `FXPN` | `FXPS` | `FXPF` | `FXPG` | `FXPR` |
| 4 | version = 1 | index u32 | index u32 | index u32 | 0 | status i32 | 0 |
| 8 | archive bytes u64 | frames u64, 0: the rest | status i32, space handle's place u32 | entry u64 | from u64 | archive's number u32, 0 | |
| 16 | wall clock u64 | filling u64, frames | region, job u32 | stack u64 | | archive bytes u64 | |
| 24 | processors u32, devices u32 | flags u32: 1 machine's, 2 domain | log, console u32 | argument u64 | | arena 0 u64 | |
| 32 | command line bytes u32 | | devmgr, cores u32 | | | arena 1 u64 | |
| 40 | | | files, net cores u32 | | | arena 2, 3 u64 | |
| handles | the archive; a page of device facts, as the boot page's table has them; the command line | | the space | | | | |

* **At most four partitions**, as `MAX_PARTITIONS`' Linux rows allow today; MAKE's indexes are 0, 1, 2, 3 in order, and 0 alone
  may be the machine's and take the rest. START once for each made. FILLED once; GO once, and only after it.
* **No address of the manager's is written to (X4).** What FILLED settles comes back in a message, and the manager writes it
  into the boot page it is filling. The kernel judges of a START only that entry and stack are in the region and the argument
  below the user half's end, which `region::entry_is_good` does today.
* **Status** is a native call's: `NO_MEMORY`, `INVALID_ARGS`, `BAD_STATE`. A refused MAKE leaves the manager to go on without that
  partition. Any request out of order, of other bytes, of another sender or after GO stops the boot by name, FX-0952: the
  manager is in the trusted base, and a wrong word from it is a fault and not a case.
* **The deadline** is READY's, `ready_millis` or 20 s, begun again at OPEN and held to GO. Past it: FX-0952. Filling is a copy of
  a few MiB, and the longest READY seen is under a second.
* **A machine too small** ends at MAKE or FILLED with FX-0955 in the kernel, as today: it is the machine's partition that does
  not fit, and there is nobody to go on for.

**The description, version 3 (FP.7).** Version 2's bytes with `version` 3, and one more role, `ROLE_MACHINE` = 6, in at most one row:
image its path in the archive, digest zero (it runs measured by nobody, Y.2), `reserve_pages` 0 for the rest or a figure,
`limit_bytes`, devices, restarts and the service part zero. A version 1 or 2 file means what it meant, and for it or for no
description at all the manager's default holds: `ROLE_MACHINE`, `sbin/linuxd`, the rest. It says in a line which of the
two it was. `gen-partitions.py`, `check-partitions.py` and the crate's fuzz target learn it together.

### 3.7 The requirements (X6)

| Id | Says | Was |
|---|---|---|
| new, H.OBJ | The kernel makes and starts a partition for the manager alone, before one seal, in one order, and nothing asked for runs before it | |
| L.object.438 | who asks: the attested sender, on that channel; how many, in what order, in what bytes; anything else stops the boot | |
| L.object.439 | MAKE makes job, region and process outside the manager's job and starts nothing; its refusal before anything is loaded | part of 345 |
| L.object.440 | the row goes into the region's table and is judged whole; no handle of it is ever the manager's | 321 |
| L.object.441 | the space handle cannot read, be duplicated or passed on, and changes nothing once the process started | |
| L.object.442 | FILLED's order: pages back, the others' promises, the rest last, the archive | 343, 427 |
| L.object.443 | GO seals, then starts; a request after it stops the machine | |
| L.object.444 | the end of the partition that is the machine's is the machine's, by the request's word; none started stops the boot | 327 |
| L.object.445 | version 3 and the default, and that the manager says which it used | |
| changed | H.DEV.12, H.DEV.13, L.object.320, 321, 326, 327, 334, 343, 345, 427, 431 (the unit alone), 437 | |
| changed | **L.object.398:** the reserved ports are worked out by the kernel from the description as today, and given to the manager beside the command line; `linuxd`'s page is the manager's to write, so that `linuxd` is told them rests on `partmgr`, which the requirement then names | |
| gone | the further partitions' start in the kernel (`start_further`), with the table it was watched in (K16.9's B3) | |

**FP.14.** The customer decided on 2026-10-13 that the manager and the loader library are required and `rt` certified
(`MICROKERNEL.md` §6.3, `backlog/DECISIONS.md`); F-132 owes the evidence. Step 2b lands with the three in a ring of
`certification-item.json` at level none, and with its own requirements; the rest of that evidence does not wait for it, nor
it for that.

## 4. TK.12's list, answered

| Owed | Answer |
|---|---|
| H.DEV.12, H.DEV.13, L.object.320, 321 | Rewritten: the kernel starts one program by name, and makes and starts a partition when asked. It judges both rows still, since it fills both tables |
| The root job (BA.12) | In nobody's row, as now: a partition's job goes into its own region's table, and the root's nowhere |
| BA.2, §2's filter, BA.13's kernel parser | Step 3. After step 2 the kernel reads the description for devices and the safety partitions' memory alone |
| K16.9's `max_processes` | Neither the kernel nor the manager reads it today; not a word of the request until something does |
| BA.8, `disable_dma` at `devmgr`'s end | Step 3: `devmgr` is asked for too. The kernel made its process, so it can turn DMA off at its end without being told; whether it should, or the manager asks, is step 3's to settle |
| L.init.2 | `linuxd` reads init's inputs from its archive; the kernel reads none of them |
| K14's `grant_starter`, L.object.334 | The kernel's loader is used for `partmgr` alone, so 334's exception narrows to one image. `devmgr` is loaded from a sealed image by the manager, as a safety partition is |
| `partmgr` on every boot | Any end of it is FX-0954, on a Linux-only machine too. The customer was told and said yes |

## 5. Steps, each landing alone and each leaving a working machine

| Step | What | Ring 0, estimate |
|---|---|---:|
| **1** | The manager starts on every `personality=user` boot, one with no description included. **It changes only images without one** (`fs=lift` and hand-made ones), since the ordinary ones have it already, so it measures nothing about small machines (S1) | about 0 |
| **2a** | **Built:** §3.5, the archive's own pages handed on, booted at 16 MiB and at 72 MiB from a disk root before any of 2b is written (FP.12) | -164, *measured* |
| **2b** | **`linuxd` leaves:** §3.1's conversation, the filling in `partmgr`; `linuxd_start.rs` goes | -350 to -500 |
| **3** | `devmgr` the same way; the filter and the parser follow it out of ring 0. Not reviewed | -250 to -350 |

**Step 1's terms (S1-S4):** the kernel *says* in its first message that there is no description, and the manager never infers
it; a malformed one still stops the boot; an image without `sbin/partmgr` stops by name; L.object.320 and 326, H.DEV.12 and
13 and `BOOT-AUTHORITY.md` §§1, 2 and 4 follow; the manager-dies and never-says-READY cases run on such an image.

**The item.** `TINY-KERNEL.md` §3.9 and this document's earlier forms said `partmgr` is in the certified item. **It is in no
ring of `certification-item.json` (BOOT-AUTHORITY, BA.9).** Before 2b lands, `partmgr`, the process builder and `rt` enter it
with requirements, or the customer is told which obligations leave the item with the code (FP.14).

## 6. How it is shown

* **Same machine as before:** `test-boot`, `test-first-processes`, `test-services --net`, `test-btrfsd`, `test-netd`,
  `test-partitions` under `fast` and `max` on x86-64 and AArch64; `test-kernel-shape`; the ring-0 budget lowered in step.
* **Small machines:** 16 MiB and 72 MiB, before 2b and after it. The likeliest thing to get worse.
* **Boot time**, before and after: the image is copied through a call, and the kernel's loop on the manager's channel sleeps
  10 ms whenever it is empty.
* **Controls, each to fire:** a partition running before the seal; a request after it; a request by a duplicate of the
  channel's end in another process; two requests for *the rest*; a change by the manager's space handle after the start;
  FILLED with nothing filled; a manager that hangs in the middle; a machine too small.
* **`present` and `desktop` build none of it:** `test-kernel-symbols` equal on both.

## 7. Open

1. **Settled 2027-01-01:** §3.5, the archive.
2. Who pays for the image's pages. A made job's *first* promise must be taken while it is empty and can be resized after
   (`Quota::set_reservation`), so the kernel takes a small one with the job; but an object the *manager* makes is charged to
   the manager (FP.4), so it makes none that stay.
3. Whether `fast` should let a dead `linuxd` be asked for again. Not in this design.
4. **Settled in part 2027-01-01: a damaged archive read as "no description"** (ledger 12886 U3, 12888 D1). Damage to the
   archive's structure stops the boot before anything is read by name (L.object.437). **Open, before step 2b:** a `newc`
   header has no checksum, so one changed byte in the description's name or mode leaves an archive that parses whole and
   has no description. *Proposed:* the builder says in `sbin/.native-end` whether the image was built with one, and the
   kernel stops by name where the two disagree, either way. Either file's damage alone is then seen. An image without the
   file is read as today, and that is said in a line. Nothing measures the file (its class in `tpm-measured-files.toml` says so
   then, and is not "isolated"): whoever can change the archive at will can change both, and is the loader's signature's to
   stop; this is for damage, which does not change two places to match. It has a case and a control.
5. **Answered 2027-01-01** (ledger 12896): W1, W2 and W3, in §3.3; X1 to X6, in §3.1 and §3.5 to §3.7.

## 8. Where the review's conditions went

| Condition | Where | Condition | Where |
|---|---|---|---|
| S1-S4 | §5 | FP.8 handles | §3.1 |
| FP.1 the kernel starts | §3.1 | FP.9 power | §3.1 |
| FP.2 the hold ends | §3.1 | FP.10 an interface | §3.1 |
| FP.3, FP.4 the archive, who pays | §3.5; the image's pages §7 (2) | FP.11 the words, `fast` | §3.1, §3.3 |
| FP.5 the order | §3.3 | FP.12 small machines | §3.5; again after 2b |
| FP.6 attested messages | §3.3 | FP.13 failures | §3.3 |
| FP.7 the format | §3.4 | FP.14 the item | §5: **owed before 2b lands** |
