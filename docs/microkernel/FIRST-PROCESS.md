# FIRST-PROCESS: the kernel starts the partition manager, and makes a partition when asked

**Status: 2026-12-31. Step 1 is built (ledger 12886); step 2 is a design, NOT YET, with no code; step 3 is not judged.** The customer, 2026-12-31, on `max` and `fast`:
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

| Request | The kernel |
|---|---|
| **MAKE** `(frames or the rest, at least, domain, its end is the machine's, console)` | makes a job beside the manager's, a region in it and one process that has not started. Puts region, job, debug log and console into **the region's own table**, and answers their numbers and one space handle |
| **START** `(which, entry, stack, argument)` | notes it. Nothing starts yet |
| **FILLED** | settles every promise, *the rest* last; writes each arena's size where it was told to; refuses by name what does not fit; **seals; then starts them all** |

* **H.OBJ.22 stands in letter and purpose (FP.1):** the kernel starts what it made. No member of a sealed job starts anything
  outside it, and **nothing asked for can run before the seal**. That is stricter than today, where further Linux partitions
  already run before it.
* **The manager's hold ends at the start (FP.2):** the kernel closes the space to changes by handle as it starts it, refused
  and not marked. This is new behaviour of a made partition's space, with its own check and control.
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
2. The kernel starts `devmgr`, as today, and gives the manager the ends that are for `linuxd`. What the kernel itself
   attests on such a channel (L.object.396-398, 413) it still writes itself, before it gives the end (FP.6).
3. MAKE, the filling, START; then FILLED: promises, seal, start.
4. A partition that cannot be filled is not started and is said, as today's further ones are; it does not end the manager
   (FP.13). An image whose machine's partition could not be started stops by name.

`fast` has no seal and no promise (`kernel_memory=heap`): the same conversation, FILLED starting what was asked for, the
arena by L.object.431's rule, which moves to the manager as arithmetic on the free frames FILLED's answer names (FP.11).

### 3.4 Where the manager knows it from

* **Run time:** `etc/ferrix/partitions`. Every `fs=server` image has one today, and so every ordinary `fast` and `max`
  image, with `btrfsd`'s row alone. **Such a description says nothing of a first Linux partition**, and a `linux` row
  means a *further* one whose memory may not be 0. So the format gains a version with a row for it (FP.7).
* **Compile time:** the default, for a description of the old version or none: one Linux partition, the rest of the memory,
  `sbin/linuxd`. It is said in a boot line, so nobody has to guess which it was.
* The description is measured into PCR 9: a server image with sealed keys needs a new approval when its description changes.

### 3.5 The archive's memory: open, and the hardest part (FP.3, FP.4)

On a small machine the archive must not be held twice (K16 §4.7), which is what `linuxd_move.rs` is for. The second form
lent the archive to the manager and freed it in stretches. **That was unsafe:** nothing maps the initramfs into user space
today, and freeing frames the manager still has mapped would show it another job's memory.

**To try first:** the kernel makes one read-only VMO *of the initramfs's own frames* and gives it to the partition. No copy,
no stretches, no list of names; the frames go back when `linuxd` lets it go, as it does today with its copy. To show before
it is chosen: who is charged for those frames, so that L.object.427 holds; that the refusal of a machine too small still
comes first and by name; that the pages at either end, which the archive may share, are never in it; and what the programs
the kernel starts, held in it as well now, cost a 16 MiB machine.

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
| **2a** | On paper and by a sketch: §3.5's VMO, booted at 16 MiB (`test-minimal`) and at 72 MiB from a disk root, before any of 2b is written (FP.12) | 0 |
| **2b** | **`linuxd` leaves:** §3.1's conversation, the filling in `partmgr`; `linuxd_start.rs` and `linuxd_move.rs` go | -350 to -500 |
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

1. §3.5, the archive. If its VMO fails, copying by the kernel stays in ring 0, and step 2's gain is smaller.
2. Who pays for the image's pages. A made job's *first* promise must be taken while it is empty and can be resized after
   (`Quota::set_reservation`), so the kernel takes a small one with the job; but an object the *manager* makes is charged to
   the manager (FP.4), so it makes none that stay.
3. Whether `fast` should let a dead `linuxd` be asked for again. Not in this design.
4. **Settled in part 2027-01-01: a damaged archive read as "no description"** (ledger 12886 U3, 12888 D1). Damage to the
   archive's structure stops the boot before anything is read by name (L.object.437). **Open, before step 2b:** a `newc`
   header has no checksum, so one changed byte in the description's name or mode leaves an archive that parses whole and
   has no description. Either the loader vouches for the slot, or the image says outside the archive that it has one.
5. **The ends that are for `linuxd`** (W1): §3.3 gives them to the manager and §3.1 says it holds none of `linuxd`'s handles.
   Nothing says yet how they and the archive get into the region's table.
6. **`fast`'s arena** (W2) is to be computed from FILLED's answer, but FILLED starts everything.
7. **`boot_authority::run` may no longer return into `power::finish`** when a partition's end is the machine's (W3, FP.13).

## 8. Where the review's conditions went

| Condition | Where | Condition | Where |
|---|---|---|---|
| S1-S4 | §5 | FP.8 handles | §3.1 |
| FP.1 the kernel starts | §3.1 | FP.9 power | §3.1 |
| FP.2 the hold ends | §3.1 | FP.10 an interface | §3.1 |
| FP.3, FP.4 the archive, who pays | §3.5, §7: **open** | FP.11 the words, `fast` | §3.1, §3.3 |
| FP.5 the order | §3.3 | FP.12 small machines | §5, 2a: **owed** |
| FP.6 attested messages | §3.3 | FP.13 failures | §3.3 |
| FP.7 the format | §3.4 | FP.14 the item | §5: **owed before 2b lands** |
