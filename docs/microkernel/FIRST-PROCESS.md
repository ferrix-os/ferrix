# FIRST-PROCESS: the kernel starts the partition manager, and makes a partition when asked

**Status: 2027-01-01. Step 1 is built (ledger 12886); so is step 2a, the archive's memory (§3.5); step 2b is built in its fourth form (ledger 12900), and step 2c, the description's row for the machine's partition (§3.6); step 3 is designed in four parts (§9, ledger 12913): 3a and 3b are built, and since 2027-01-02 3c in its second form (§9.4, ledger 12929).** The customer, 2026-12-31, on `max` and `fast`:
"why is the startup code of linuxd in the kernel [...] that does not make any sense"; to starting now instead of last,
"yes"; on the first form: "ideally the manager or someone else should request it as they should know that we need such a
partition from either compile time or run time config". It is `TINY-KERNEL.md` §3.9 and Cut 8 (D6, "yes" 2026-11-05).

**Review (ledger 12881, on the second form, 0ad344961; internal, not independent verification, F-27): the direction OK;
step 1 OK IF S1-S4; step 2 NOT YET, until FP.1-FP.14 are folded and looked at again; step 3 not judged.** This form folds
them, §8 saying where. Every form since was looked at again: 12895 to 12900 on step 2's design, 12898, 12903 and 12906 on its code, 12911 on step 2c's, 12918 and 12925 on step 3a's and 3b's, 12913 and 12929 on step 3c's design, 12930 and 12931 on its code; the open points the
review of step 1 added are in §7. Line figures not marked *measured* are estimates.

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

## 3. The design: the manager asks once, the kernel makes and starts

**The fourth form, 2027-01-01.** The third had the manager fill a partition through a handle, in a conversation of seven
messages (MAKE, START, FILLED, GO and their answers), and was cleared for code (ledger 12896, 12899) with five points open.
Two of them (Y1, a handle that keeps the archive's memory; Y3, memory the manager could go on sharing with `linuxd`) come of the
manager *holding* something of the partition's. This form gives it nothing to hold. What it gives up for that is said in
§3.3.

**The kernel knows of no partition until it is asked for one, and no image by name but the manager's** (and `devmgr`'s, until step 3b, §9.3). Which
partitions there are, what runs in them, what they are told and how much memory they need is the manager's to know, from its
description or its default (§3.4).

### 3.1 Two messages

On the channel between the manager and the kernel, which exists:

1. **OPEN**, kernel to manager, once `devmgr` is started: the machine's facts. Bytes alone, no handle.
2. **ASK**, manager to kernel, once: one to four partitions, each a whole request. Bytes alone, no handle.

Then the kernel makes them all, settles the memory, seals, and starts them all. There is no answer: what could not be made is
said on the console, and there is nothing left for the manager to do about it.

(ASK is version 2 since step 3b, which put `devmgr`'s path at 80 and the partitions at 144. OPEN is version 3 since step 3c: the ports' table is gone and the command line begins at 32.)

| OPEN, at | | ASK, at | |
|---:|---|---:|---|
| 0 | `FXPO`, version u32 = 1 | 0 | `FXPA`, version u32 = 1, count u32, flags u32: 1, the archive is let go |
| 8 | wall clock u64 | 16 | the file the archive begins behind, 64 bytes, NUL-padded; empty: the whole |
| 16 | processors u32, device facts u32 | 80 + i x 4168: | partition i |
| 24 | command line bytes u32, zero u32 | +0 | its image's path in the archive, 64 bytes, NUL-padded |
| 32 | the reserved ports' table, 128 bytes (L.object.398) | +64 | frames u64, 0: the rest |
| 160 | the command line, then the facts, 20 bytes each | +72 | its start page, 4096 bytes |

**The first partition is the machine's:** its end is the machine's, it has the machine's console, `devmgr`'s ends and the file
server's, and it alone may ask for the rest. **There is one archive, for all of them** (Z2): a file named that is not in it
stops the boot, and so does an archive that begins no page, fills none whole, or has a whole page the frame allocator does
not describe (`initrd_cut::take_from`): every loader puts the initramfs at a page's start, and the
builder ends that file at one. "Let go" charges the archive to its partition, and may be said
only where there is one partition, since another would go on holding it.

**The start page** is the manager's but for one block, `asked::Numbers`, 56 bytes at byte 8 (Z1): the handles' numbers, the
archive's length and the frames the partition may hold. The kernel writes every field of it, every time, zero where it gives
nothing, into its own copy, and maps that read only before the process runs. `lift::BootPage` embeds the block, so ring 0
knows nothing else of `linuxd`'s page.

* **H.OBJ.22 stands in letter and purpose (FP.1):** the kernel starts what it made, and nothing asked for runs before the seal,
  the further partitions included, which today run before it.
* **The manager holds nothing of a partition's**: no handle to its space, job, region or archive, before the start or after. So
  there is no hold to end (FP.2), none that reads (X5), none that shares (Y3), and none that keeps the archive's memory (Y1).
* **No handle is widened (FP.8):** each goes from the kernel into the region's own table, and the row is judged there whole.
* **A partition's end (FP.9):** by its place in the request and not by a name, the kernel does what it did with the status.
* **The request is an interface into the item (FP.10):** a parser of fixed-width bytes with host tests and a fuzz target. Its
  sender is the kernel's own record of who wrote, and one that is not the manager's process is refused like a malformed one:
  the boot stops by name, FX-0952. So does one that carries a handle, one before OPEN, which the kernel sees by looking
  just before it sends that, and none within the deadline, which is READY's (`ready_millis` or 20 s), begun again at OPEN.
  Nobody reads the channel after ASK, so nothing can be asked of a running machine, a second time included (Z4).

### 3.2 Who does what

| Step | Today | Then |
|---|---|---|
| Which programs, by path | kernel, three constants | kernel: `sbin/partmgr`, `sbin/devmgr`. `linuxd` and any other: the manager |
| That there is a Linux partition, and how many | kernel | **manager** |
| What of the archive is its | kernel, by `ferrix.root` and a file's name | manager, by that file's name in the request |
| Start page: command line, device facts, ports, clock | kernel | manager |
| How much memory | kernel, by a rule for `linuxd` | manager asks; the kernel promises or refuses |
| Job, region, process, handles | kernel, one way for the first and one for the others | kernel, one way for all, **on request** |
| The image's pages | kernel | kernel, by the loader it has for the manager (§3.3) |
| The seal, and the start after it | kernel, inside `linuxd`'s start | kernel, after ASK |
| What its end means | kernel, by name | kernel, **by its place in the request** |
| How large an arena the rest makes, and whether that is enough | kernel, by `linuxd`'s figures | kernel, by the same (L.object.345, 431; Z5) |
| A speculation domain each, where there is more than one | kernel | kernel |
| Whether the image has the description it was built with | nobody | kernel, by `sbin/.native-end`'s first byte (§7 (4)) |

### 3.3 The order, and what stays

1. The manager starts the safety partitions and says READY, as today.
2. The kernel starts `devmgr`, as today, and keeps the ends that are for the machine's partition (W1). What it attests on such a
   channel (L.object.396-398, 413) it writes itself, as today (FP.6). It sends OPEN.
3. ASK. The kernel makes the further partitions, whose frames are fixed, then the machine's. Before it loads any image it asks
   whether that and the partition's first promise fit in what is nobody's (X3, Z3). With every image loaded it hands the
   archive on (§3.5) and settles *the rest*. Then it makes all that a start needs, for every one: table, page, process, and the
   task that watches a further one's end. It seals, and starts them.
4. A further partition that cannot be made is said and left out, as today. The machine's stops the boot by name.

`fast` has no seal and no promise (`kernel_memory=heap`): the same two messages and the same order. Its arena is the sum it is
today (W2, L.object.431), at the moment the free frames are final.

**Where the kernel waits (W3).** The boot task waits for the end of the partition whose end is the machine's, and does with its
status what it does today, then `power::finish`. Every ASK has one: its first.

**What stays in ring 0 that the third form took out: loading the image.** The kernel's loader is there for the manager, and
for `devmgr`, whatever `linuxd` does; it reads the headers of an image the archive vouches for as little as today. Taking it
out would have saved the kernel about 25 lines and cost it a dozen calls' worth of protocol and the manager a second loader.
L.object.334's exception keeps its width until step 3 has looked at `devmgr`.

### 3.4 Where the manager knows it from

* **Run time:** `etc/ferrix/partitions`. Every `fs=server` image has one, and so every ordinary `fast` and `max`
  image, with a row for the machine's own partition and `btrfsd`'s. Before step 2c it had `btrfsd`'s alone and said nothing
  of a first Linux partition, and a `linux` row means a *further* one whose memory may not be 0; so the format gained a
  version with a row for it (FP.7, §3.6).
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

**For step 2b:** the request names the file the archive begins behind, or none, so that `ferrix.root` is no longer
the kernel's to know, and `.native-end` only for what it says of the description (§7 (4)). Every `personality=user` kernel hands the pages on, and with every image loaded first a further
partition is given the same object, so no kernel copies the archive.
* **Where `ninit` starts Linux** ([NINIT.md](NINIT.md) §3.7) `sbin/linuxd` stands behind `.native-end` with what Linux unpacks, since
  `ninit` reads it from what the partition is handed. The unpack of a root in memory passes over it. The kernel knows neither.

### 3.6 The requirements (X6)

| Id | Says | Was |
|---|---|---|
| H.DEV.18 | The kernel makes and starts a partition for the manager alone, from one request, and nothing asked for runs before the seal | |
| L.object.438 | OPEN's bytes, and that it carries no handle | |
| L.object.439 | ASK: whose, when, how many, in what bytes; anything else stops the boot | |
| L.object.440 | making: job, region and process outside the manager's job, one way for all; refused before anything is loaded where it cannot fit | part of 345 |
| L.object.441 | the row goes into the region's table and is judged whole, and nothing of it is ever the manager's | 321 |
| L.object.442 | the order: images, archive, the others' promises, the rest, pages, seal, starts | 343, 427 |
| L.object.443 | the first's end is the machine's | 327 |
| L.object.444 | the start page: what is the kernel's in it, and that the rest is the manager's | |
| L.object.445 | description version 3, its row for the machine's own partition, and the default without one (step 2c) | 386, 387 |
| changed | H.DEV.12, H.DEV.13, L.object.320, 321, 326, 327, 343, 345, 427, 431 (the units alone), 437; H.MEM.6, whose exception for the archive's own pages is now every `personality=user` kernel's | |
| changed | **L.object.398:** the kernel works the reserved ports out of the description as today and says them in OPEN; that `linuxd` is told them rests on `partmgr`, which the requirement then names (until step 3c, §9.4: the manager's whole) | |
| L.object.447 | every listed device withheld from `devmgr` before the manager runs, and nothing said takes one off the list (step 3c) | 322, 325 |
| L.object.448 | NEEDS: what the manager asks for before READY, once, and the kernel's answer (step 3c) | 325, 386-390, 396, 397, 431 |
| unchanged | L.object.334, 396, 397, 413, L.sched.161, 162, H.MEM.26, 27 | |

**The description, version 3 (FP.7): step 2c, built; since step 3c the row is version 4's, the one version (§9.4).** Version 2's bytes with `version` 3, and one more role, `ROLE_MACHINE` = 6, in at most one row:
image its path in the archive, digest zero (it runs measured by nobody, Y.2), `reserve_pages` 0 for the rest or a figure,
budget, window, devices, restarts and the service part zero. At most three `ROLE_LINUX` rows beside it, in any version; the
parser holds that now and the kernel's own test of it is gone. A version 1 or 2 file means what it meant, and for it, for a
version-3 file without the row, or for no description at all the manager's default holds: `sbin/linuxd`, the rest. It says in a
line which of the two it was. `gen-partitions.py`, `check-partitions.py` and the crate's fuzz target know it.

* **Who writes it:** every description a build writes for an image begins with the platform's rows, the machine's own
  partition and under `fs=server` the file server (`xtask`'s `services::platform_rows`). So `fast`, `max` and every image with
  a native service name `linuxd` in their description. An `fs=lift` image without a service has no description, and its
  partition is the default; so is a test's whose own rows leave it out.
* **No image of it for the manager:** the kernel seals each other row's image for the manager and hands it a handle. For this
  row it would be a second copy of `linuxd` in memory for nobody, so there is none, and the manager's count of images leaves
  it out.
* **A digest of zero** is not a hole in the measured boot that was not there: the description is measured and now names the
  file, and the file itself is measured by nobody, as before (Y.2). Since the description is in PCR 9, a machine with keys sealed
  to it needs its approval again, as at any update of it. A builder that strips programs strips this one, since there is no
  digest to hold.
* **A row with a figure under `kernel_memory=retyped`** (ledger 12911, X1; closed 2027-01-02). The figure is the promise, and the arena
  seven eighths of it, as of the rest: the eighth is for what the kernel makes at the partition's expense. An arena that would not hold
  the root and its programs stops the boot by name, FX-0955 (L.object.345). `test-partitions` under `max` boots a figure that holds and one that does not.

**FP.14.** The customer decided on 2026-10-13 that the manager and the loader library are required and `rt` certified
(`MICROKERNEL.md` §6.3, `backlog/DECISIONS.md`); F-132 owes the evidence. Step 2b enters the manager in `certification-item.json`, at level none, and
with its own requirements. `rt` is not entered: it chooses its architecture's file by `#[path]`, which the manifest's check
does not follow, so it stays F-132's with the rest of that evidence, as the process builder does, which this form does not
use.

## 4. TK.12's list, answered

| Owed | Answer |
|---|---|
| H.DEV.12, H.DEV.13, L.object.320, 321 | Rewritten: the kernel starts two programs by name until step 3, the manager and `devmgr`, and makes and starts a partition when asked. It judges both rows still, since it fills both tables |
| The root job (BA.12) | In nobody's row, as now: a partition's job goes into its own region's table, and the root's nowhere |
| BA.2, §2's filter, BA.13's kernel parser | Step 3c (§9.4): the kernel reads the header and the device table, and the filter stays its own |
| K16.9's `max_processes` | Neither the kernel nor the manager reads it today; not a word of the request until something does |
| BA.8, `disable_dma` at `devmgr`'s end | Step 3: `devmgr` is asked for too. The kernel made its process, so it can turn DMA off at its end without being told; whether it should, or the manager asks, is step 3's to settle |
| L.init.2 | `linuxd` reads init's inputs from its archive; the kernel reads none of them |
| K14's `grant_starter`, L.object.334 | Unchanged by step 2: the kernel's loader still takes the manager's image, `devmgr`'s and a partition's (§3.3). Step 3 looks at it again |
| `partmgr` on every boot | Any end of it is FX-0954, on a Linux-only machine too. The customer was told and said yes |

## 5. Steps, each landing alone and each leaving a working machine

| Step | What | Ring 0, estimate |
|---|---|---:|
| **1** | The manager starts on every `personality=user` boot, one with no description included. **It changes only images without one** (`fs=lift` and hand-made ones), since the ordinary ones have it already, so it measures nothing about small machines (S1) | about 0 |
| **2a** | **Built:** §3.5, the archive's own pages handed on, booted at 16 MiB and at 72 MiB from a disk root before any of 2b is written (FP.12) | -164, *measured* |
| **2b** | **`linuxd` leaves:** §3.1's request, composed in `partmgr`; `linuxd_start.rs` goes, one way to make a partition comes | -142 in `max`, +11 in `user` and `fast`, *measured*; -150 to -250 was expected |
| **2c** | **Built:** §3.6, the description's row for the machine's own partition | -2, *measured* |
| **3a** | **Built, §9.2:** what only a kernel with a load does for `devmgr` leaves the `personality=user` files | -331 in `user` and `fast`, -334 in `max`, *measured*; -250 to -290 was expected |
| **3b** | **Built, §9.3:** the manager asks for `devmgr` too | +14, *measured* |
| **3c** | **Built, §9.4, second form:** the kernel reads the device list alone, the manager the rest | -853, *measured*; -780 to -830 was expected |
| **Cut 7** | Not this document's: who composes DEVICES, `TINY-KERNEL.md` §3.6 | §3.6's |

**Step 1's terms (S1-S4):** the kernel *says* in its first message that there is no description, and the manager never infers
it; a malformed one still stops the boot; an image without `sbin/partmgr` stops by name; L.object.320 and 326, H.DEV.12 and
13 and `BOOT-AUTHORITY.md` §§1, 2 and 4 follow; the manager-dies and never-says-READY cases run on such an image.

**The item.** `TINY-KERNEL.md` §3.9 and this document's earlier forms said `partmgr` is in the certified item. **It is in no
ring of `certification-item.json` (BOOT-AUTHORITY, BA.9).** Step 2b enters `partmgr` (FP.14, §3.6).

## 6. How it is shown

* **Same machine as before:** `test-boot`, `test-first-processes`, `test-services --net`, `test-btrfsd`, `test-netd`,
  `test-partitions` under `fast` and `max` on x86-64 and AArch64; `test-kernel-shape`; the ring-0 budget lowered in step.
* **Small machines:** 16 MiB and 72 MiB, before 2b and after it. The likeliest thing to get worse.
* **Boot time**, before and after.
* **Controls, each to fire:** a partition running before the seal; an ASK before OPEN; an ASK from another process, by a
  duplicate of the channel's end; two partitions that ask for the rest; a path, a flag or a count outside what §3.1 says; a manager
  that never asks; a machine too small.
* **`present` and `desktop` build none of it:** `test-kernel-symbols` equal on both.

## 7. Open

1. **Settled 2027-01-01:** §3.5, the archive.
2. **Settled:** the image's pages are the boot task's, as today (K16 §4.6), and come from outside every promise; the kernel asks
   first whether they fit.
3. Whether `fast` should let a dead `linuxd` be asked for again. Not in this design.
4. **Settled 2027-01-01: a damaged archive read as "no description"** (ledger 12886 U3, 12888 D1). Damage to the
   archive's structure stops the boot before anything is read by name (L.object.437). That was not all: a `newc`
   header has no checksum, so one changed byte in the description's name or mode leaves an archive that parses whole and
   has no description. So the builder says in `sbin/.native-end`'s first byte whether the image was built with one, and the
   kernel stops by name where the two disagree, either way (`as_it_was_built`; built with step 2b). Either file's damage alone
   is then seen. An image without the file is read as before, and that is said in a line. Nothing measures the file, and its
   class in `tpm-measured-files.toml` says so: whoever can change the archive at will can change both, and is the loader's
   signature's to stop; this is for damage, which does not change two places to match.
5. **Answered 2027-01-01** (ledger 12896): W1, W2 and W3, in §3.3; X1 to X6, in §3.1 and §3.5 to §3.6; Y1 and Y3 have no object left, Y2, Y4 and Y5 are folded in (12899).

## 8. Where the review's conditions went

| Condition | Where | Condition | Where |
|---|---|---|---|
| S1-S4 | §5 | FP.8 handles | §3.1 |
| FP.1 the kernel starts | §3.1 | FP.9 power | §3.1 |
| FP.2 the hold ends | §3.1 | FP.10 an interface | §3.1 |
| FP.3, FP.4 the archive, who pays | §3.5; the image's pages §7 (2) | FP.11 the words, `fast` | §3.1, §3.3 |
| FP.5 the order | §3.3 | FP.12 small machines | §3.5; again after 2b |
| FP.6 attested messages | §3.3 | FP.13 failures | §3.3 |
| FP.7 the format | §3.4 | FP.14 the item | §3.6 |

## 9. Step 3: `devmgr` (2027-01-01)

**Review (ledger 12913; internal, not independent verification, F-27): 3a OK IF A1-A7, 3b OK IF B1-B6, 3c NO as proposed, a
narrower form may come under C1-C6, the order OK.** Its corrections of fact are made below; its conditions stand at the end of each part.

"`devmgr` the same way; the filter and the parser follow it out of ring 0" was one line and one figure, -250 to -350. Read
in the code it is four things that do not depend on each other, of very different worth and risk.

### 9.1 What ring 0 did for `devmgr` before step 3a

Counted without blanks and comments at 3a8f3b16e. `discovery/devmgr.rs` is 810 lines, `boot_authority.rs` 737,
`ferrix-partition-desc`'s `lib.rs` 800.

| What | Lines | Goes with |
|---|---:|---|
| **Bookkeeping nobody reads under `personality=user`:** `BINDINGS` and `record` (what `devmgr` reports), `PENDING`, `ANSWERED`, `DriverName`, `driver_of`, `KEPT` and its fingerprint (a second start), `DRIVER_ENDINGS` with `note_driver` (how a driver ended), the room taken for those tables, their capacities held since the seal and the check of that, `CHANNEL`, `ferrix.devmgr=init` | about 280, all of it counted in every set, since a file is counted whole | 3a |
| Starting it: reading its image, its process, its row's judging, the two channels to `linuxd`, its watch | about 170 | 3b |
| Driver images by the manifest's names, each sealed in a VMO | about 80 | Cut 7 |
| DEVICES: each node twice, in as many messages as it takes | about 145 | Cut 7 |
| The filter: the description's devices found (`node_of`), kept (`HELD`), left out | about 75 | 3c |
| The description's other uses in ring 0: images sealed for the manager, its units' network pairs, a file server's channels, the promises | about 250, and the parser's 800 | 3c |

**Nobody reads it:** under `personality=user` the kernel writes DEVICES and hears nothing further (`start_detached`). `record` is
called by its own check alone. `driver_ending` is not built there, while `note_driver` fills its table once for each mapping or interrupt a driver
makes. `driver_of` has one reader, `rehome_check::check_drivers_sealed`, which runs before `devmgr` starts and so always reads none. `KEPT` is filled
only under `ferrix.devmgr=init`, for a second start that the one call never makes.
`CHANNEL` keeps a clone of what is `linuxd`'s end, so the kernel holds open a channel it says it does not hear. That hides a
fault of `devmgr`'s (A6 below). With `ferrix.devmgr=init` the kernel says that pid 1 starts `devmgr`, and starts it itself.

### 9.2 Step 3a, built: the bookkeeping goes where it is read

The items of the first row moved, as they were, into `discovery/devmgr/hybrid.rs`, which a `personality=user` build does not compile. There the start (`start_detached` then,
`make_detached` since step 3b) took what `read_set` read and handed its names to `write_devices` itself. No authority moved, no message changed, `devmgr` is sent the same bytes.

* **K16.9** loses these tables because a `retyped` kernel has none of them any more: `hold_the_tables`, `TABLES_AT_SEAL`, the capacities, both checks and
  `seal::sealed`, which only they asked, are gone, and FX-0984 is withdrawn (A4). K16.9 stays open for the process table, the address waits
  and the slot chunks.
* **That they are gone** is held by `check-kernel-shape.py`: `hybrid.rs` is on the list of files no such build may read, and no symbol of it may be in the image (A3).
* **`present` and `desktop`** have the same code under other paths: `test-kernel-symbols --release` on x86-64 and AArch64, with one rename for each
  item moved (`FERRIX_SYMBOLS_RENAME`, which takes single items since). What of their coverage was dropped is in `coverage-owed.json`.
* **`ferrix.devmgr=init`** is "not understood" by these kernels, which start `devmgr` themselves, and their audit record no longer says that pid 1 does (A5). Only a hand-made image has the word.
* **`devmgr` stops listening to a channel whose other end is closed** (A6). The kernel's clone had kept `linuxd`'s end open past `linuxd`; without it `devmgr` sees the
  end, and had it gone on waiting for more, the wait would have answered at once each time until the machine stopped.
* `check_drivers_sealed` asks for a bound driver only where the kernel hears of one (A2, L.device.54).

### 9.3 Step 3b, built: the manager asks for `devmgr`

ASK (§3.1) is version 2: at 80, before the partitions, which begin at 144, 64 bytes hold the path of the image that starts the
drivers, NUL-padded; empty for none. The manager's default is `sbin/devmgr`, which it says. So the kernel's one program by name is the manager.

* **What it is for is who decides, and the order.** Only the manager and what it started runs before the seal now. Before, `devmgr`, a
  QM program, ran before the machine's partition had its promise, and could have promised the memory away.
* **The kernel still makes everything of it:** the `drivers` job, DEVICES, the channels, its row, its watch. The manager gets no
  handle of it, as with a partition, and H.OBJ.22 stands for the same reason (§3.1).
* **The name is authority (B1).** Whoever is named is given every device that is not held back, so the image is the archive's, sealed and measured, and its
  digest is said in a line (K14's, not `sha256sum`'s). What is held back is held back by device, whoever is named (H.DEV.12).
* **Made before the seal, started after it (B2):** `devmgr::make_detached` first of all, so that its two jobs have their promises before the rest is the machine's
  partition's; `Waiting::start` after the seal, before the partitions (L.object.442).
* **Without it the machine goes on (B3, B6, L.object.446):** none named, a file that is not in the archive, and one that cannot be made or started have a line each.
  One that fails at its start, when `linuxd`'s page names its channels already, is ended, so that they close.
* **Its end stays the kernel's to answer** (BA.8): turning DMA off does not wait for a word from ring 3.

*Measured* (B4, B5; x86-64 KVM, `max`, 64a791f0a against this; development builds that print each job's draw): the least image starts in 16 MiB and is
refused at 15, a disk root in 72 and at 64, as before. `devmgr` draws 42 of the 64 frames promised it at 16 MiB and 45 of 64 at 72, its drivers 5 of 128 and 197 of
219, the same before and after. From READY, six boots each with two processors and 512 MiB, the medians: `linuxd` starts after 240 ms (before, 235), the
drivers are up after 345 (275), `multi-user.target` after 394 (310); a build's boots spread by about 150 ms.

**The conditions as they were (12913).** B1: whoever is named gets every device that is not held, so H.DEV.12 and H.DEV.18 say that the manager names it, and its image is from
the archive, sealed, measured and its digest said; the filter and the TPM rule stay by device, whatever is named. B2: everything is made before the seal and only
the start comes after: both jobs and their promises before `the_rest`, the images before `hand_on`, DEVICES, the bootstrap handle and the watch's
task before the seal; L.object.438 and 442 rewritten. B3: a start that fails after the seal ends the process, so that its channels close, and the boot goes on; a
case for it. B4: 16 and 72 MiB again, with both draws against their promises. B5: a timed pair of boots. B6: lines of their own for empty,
absent and refused; version 2 in the host tests and the fuzz target, and a control of the order.

### 9.4 Step 3c, second form, built: the description leaves ring 0, the filter stays

The first form moved the filter to the manager and was refused (ledger 12913): `ferrix-partmgr` is at level none, and a rule about the order does
not keep the choice. This is the narrower form that ledger line allows (C1-C6), looked at as a design (ledger 12929, OK IF E1-E8) and as code (12930 and 12931, OK IF F1-F5).

**What ring 0 reads (C1).** The description is version 4, its one version: a header of 32 bytes, then **the device table**, every safety partition's devices in the
rows' order, 112 bytes each, then the rows, each saying how many of the table's next are its, then the links. The kernel reads the header and the table
with a crate of its own, `ferrix-partition-held`, and looks at nothing behind them; the parser, `ferrix-partition-desc`, is linked by no such kernel, which `check-kernel-shape.py` holds (E1). `node_of`, its tests and FX-0953 stay. A device listed twice stops the boot too (E3). Every listed device is withheld from
`devmgr` by the kernel before the manager runs, and the manager's first message carries them, in the table's order.

Versions 1 to 3 go, and stop the boot like any other: an image carries its description with the kernel and the manager that read it, and each had the devices in the rows.
**A machine with keys sealed to PCR 9 needs its approval again**, as at any change of the description (2c was one).

**What the manager asks for (C2-C5).** It reads the description whole, by the parser the kernel had. Before READY it may send one message, NEEDS, bytes alone:

| NEEDS, at | | GIVEN, the kernel's answer | |
|---:|---|---:|---|
| 0 | `FXPN`, version u32 = 1 | 0 | `FXPG`, the share promised, in pages, u32 |
| 8 | promise a small machine gives a part of, bytes u64 | handles | each file sealed, in the order asked |
| 16 | promise it gives whole, bytes u64 | | a file server's two ends: the cores', the clients' |
| 24 | files u32, nets u32 | | each unit's network end, in the order asked |
| 32 | a file server u32, further Linux partitions u32 | | |
| 40 | files x 72: path, 64 bytes; kind u32: image, handed image, data; zero u32 | | |
| | nets x 112: what a unit declares to `netd`, as `FXSP` has it | | |

* **No handle is asked with (C3).** The kernel makes each pair and hands out both ends, the manager's in GIVEN and the others to `devmgr` and the partitions, as before.
  A unit's declaration is still the first message on its pair and written by the kernel; it is the manager's word relayed, and L.object.397 says so. The kernel relays nothing but a declaration
  within its bounds (E4), and `netd` judges it whole, as before. Nobody reads it back: the pair is made, written and handed on in one function, with no other holder of an end.
* **The manager's own promise, 16 MiB fitted to the machine, is made before it runs (C4).** NEEDS sets it once to that and what was asked for, as far as the machine
  has it, or the boot stops by name; then it stays. In every build, one that promises nothing included, the kernel refuses a figure past the machine's memory (E5). The kernel does not know what the figures are for. `linuxd`'s arena leaves out the scaled part, as it left out the file server's (L.object.431).
* **One NEEDS, before READY, within READY's patience (C5).** Anything else on the channel before READY stops the boot with FX-0952: another sender, a handle, a second NEEDS, a
  malformed one, a file that is not in the archive, a figure past the memory. FX-0953 is what fails before the manager runs: the device table, the builder's word on the description, no memory, a manager that does not load; nothing the manager says (E6). None at all is a manager that needs nothing, as on an image without a description.
* **No file server beside a safety device (BD.3, E2):** still the kernel's. It holds both facts, and refuses a server asked for where a listed device is not the TPM's.
* **Each message is judged by itself** against the manager's row: the first carries the job, the log, the description and devices, GIVEN images, handed files, data and channels, so no kind is in both, and GIVEN comes once.
* **The ports `linuxd` leaves alone** go from the description into its start page by the manager, which writes that page; OPEN has them no longer.

**Measured:** -853 by count A in `user`, `fast` and `max`, on x86-64 and AArch64 alike: 108 of the kernel's crates and 745 of library files. 600 to 750 was expected at first, 780 to 830 by the review.

**What changes hands (C6).** Each requirement whose unit leaves ring 0, and who shows it then:

| Requirement | Was the kernel's | Is then |
|---|---|---|
| L.object.325, 323 | a malformed description stops the boot, FX-0953 | the header and the table: the kernel's, as before. The rest: the manager says which rule it breaks and ends, and the machine with it, FX-0954 (L.object.326) |
| L.object.320 | each partition's image is the one its row names | the one the manager asks for; its digest is its row's by the manager's comparison, as before |
| L.object.386-388, 390, 399, 400's bounds, 436, 378, 379's record, 445 | the parser in ring 0 | the same parser with the same host tests, fuzz target and plants, in the manager; the kernel keeps 379's half that a TPM's record names no place |
| L.object.391, handed files | the kernel seals what a row names | the kernel seals what the manager asks for; the manager compares the digest with the row's, as before |
| L.object.396, 397, 413 | the kernel makes the pairs by the description's links | by NEEDS's records; 397's word is relayed |
| L.object.398, 438 | the kernel says the ports in OPEN | the manager works them out and puts them into the start page; OPEN has none |
| L.object.431 | the share by the rows' roles | by NEEDS's two figures |

**What is lost by it, for now:** the rules the manager has now are held by a program at level none, where the item held them. So L.object.378, 386-388, 390, 398, 399, 436 and 445 are in the model no
longer: they are reserved, and written in `BOOT-AUTHORITY.md` §7, on the terms L.object.380-383 have there, until the manager is an item (E8).

In no profile with a claim before `ferrix-partmgr` is in the item ring with F-132's evidence: `in_ring0_when` refuses `personality=user` above level none until then, as now.

### 9.5 The order proposed

3a, then 3b, each alone (3b may also wait for Cut 7); 3c only in the narrower form, after a design of its own is cleared: all three are built. DEVICES and the driver images stay until Cut 7, which takes them out by a
different road (a table and a handle on the bus, reviewed OK IF TR.14-TR.18); moving them to the manager first would be work done twice.
