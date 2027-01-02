# Linux is started again alone, and only what depends on it with it

**Status: 2027-01-01, a design. No code.** The customer, 2027-01-01, on `HANG-WATCH.md`'s Q1, whether a hung
Linux may take the machine with it: *"a restart of the whole machine if linuxd hangs die but sound like a good idea. it
should be recoverable and only restart services that truly depend on Linuxd"*, read as *did not sound*. It answers the
question `FIRST-PROCESS.md` left open ("whether `fast` should let a dead `linuxd` be asked for again"), with yes, and for
`max` too. Read against `develop` b43ab1819. Everything here is by reading; figures marked *estimate* are guesses.

**Review (ledger 12917, on the first form, ebbd96914; internal, not independent verification, F-27; by reading):** that form
had the kernel keep Linux's handles and start it again, and was **not accepted**. This is the form the review proposed
instead, **a starter in Linux's own partition**, with its conditions R0', C1-C7 and D1-D4 folded in. **This form has not
been looked at again.**

**The customer, 2027-01-01, on this document: init and networking become native first.** [NATIVE-BASE.md](NATIVE-BASE.md) goes
before every step here. The starter of §3 becomes the native init of its part 2, and §2's row on the machine's address falls away.

## 1. Today

Any end of `linuxd` is the machine's: after a crash the kernel does what `ferrix.onexit` says, which by default powers the
machine off (`partition_start.rs`, `power::finish`). A hang is noticed by nobody (`HANG-WATCH.md` §1). A native service that
had nothing to do with either goes down with a crash, and is left beside a hang.

## 2. Who truly depends on `linuxd`

| | Needs Linux for | When Linux is started again |
|---|---|---|
| Every Linux program: init, its services, `lode`, the desktop, a login | everything | **ends**, and init starts them again |
| Display, sound, virtio input | their cores are in `linuxd` | they end themselves as their channel closes, and `devmgr` **starts them again** |
| USB keyboard and mouse (`usbhid`) | the input core | **does not end today**: it lets that one channel go and carries on without (`take_control`). `devmgr` has to end it |
| NVIDIA's GPU, generic and board drivers | their cores | are never started again today (`restarted`): gone until the machine boots. Said, not solved here |
| `netd` | one port of its switch is Linux's | **stays**. That port is opened again |
| `btrfsd` | Linux is its one client | **stays**, which it cannot today (§4) |
| Network card and disk drivers | nothing, where `netd` and `btrfsd` hold their rings | stay |
| The TPM's service | nothing | stays |
| **Native services**, `ferrgate` say | **the machine's address**: it is the lease of Linux's DHCP client, and Linux's `eth0` answers ARP for it (`netswitch/src/steer.rs`) | **stay**. Over a short gap their connections should hold, on the lease as it stands and on what the peers' ARP tables remember. **If Linux stays down for good they lose both** |
| `devmgr`, the partition manager, further partitions | nothing | stay |

**What is lost** is what a power cut loses, for Linux alone: its programs' memory, and **everything not committed on a
volume**, what `btrfsd` was given included, since a closed volume goes without a commit (C7). A login starts anew.

**A Linux started again is not a clean one.** Its disks are as the last one left them. This recovers from faults, and is no
remedy for a break-in.

## 3. The starter

The manager asks the kernel for a small program in `linuxd`'s place, and the kernel starts it exactly as it starts `linuxd`
today. The starter holds what Linux is made of and starts Linux.

* **It keeps** the archive, the four channel ends, the debug log and the console. With `/` on a disk the archive is kept in
  memory for the machine's life already and `linuxd`'s image is in it, so this costs no memory.
* **For each start it makes an inner job**, in it a region and `linuxd`, with calls that exist: `JOB_CREATE`,
  `REGION_CREATE`, `PROCESS_CREATE_SHARED`, `PROCESS_START_SHARED`.
* **When `linuxd` ends** it kills the inner job, waits until it is empty, within a bound, and starts again.
* **What is meant for the machine it passes on** as its own status: `reboot(2)`'s three, and init's ordinary end. The kernel
  does with them what it does now.

**Why inside the partition, and not in the kernel or the manager:**

| | |
|---|---|
| A crash ends a job for good | A fault in `linuxd` kills its region's job, and a killed job takes no second process (`object/bare.rs` `fault_signal`, `Job::kill`). With an inner job that is the inner one. The first form of this design had missed it |
| Memory | every start draws on the partition's promise, and gives it back as the inner job empties, also after the seal under `max` |
| The kernel | no new code that starts anything; four requirements of the item speak anew of what the partition is told, and one is new ([NINIT.md](NINIT.md) §6): one partition, whose end is still the machine's, and nothing made by the kernel after the seal |
| Supervision | by end notice, as decided (D8). The manager starts nothing outside its job (H.OBJ.22) and talks to nobody |

**The kernel gives two rights more.** The debug log's and the console's handle in `LINUXD`'s row get `DUPLICATE` and
`TRANSFER`, so that the starter can hand them on. They come to `linuxd` with `TRANSFER` still, and it takes that off first thing,
whoever started it, to `WRITE` and `READ` alone. That is a change to the item's table, with
its review, `BOOT-AUTHORITY.md` §3 and `check-first-rows`.

**To be shown, not assumed:** `REGION_CREATE` has no caller outside the kernel's checks yet; the starter's own memory under
`max`. **The out-of-memory kill takes the starter before `linuxd`** as the kernel chooses now (ledger 12935, N6), and has to be kept
to the inner job first. An inner job is outside the outer's speculation domain, which costs speed and no safety. The 16 MiB image has no starter and runs `linuxd` as now.

## 4. What each neighbour has to learn

None can serve a second Linux today. **Each start gets fresh channels (C1):** the starter makes the pairs, gives the near ends
to the new `linuxd`, and hands the far ends to the neighbour over the end it kept. So the last conversation closes as any
does, and nothing of it reaches the next one. **That word comes from the starter alone**, which the neighbour tells by the
sender the kernel stamps on a message, and never from `linuxd` (C2): a broken Linux could otherwise announce new ones at will.

| | Has to |
|---|---|
| `devmgr` (C3) | start none of Linux's drivers while Linux is away: a start that fails is quarantine at once today; stop listening on a closed channel; end `usbhid`; report again what there is, and open its demand channel again. An end a new Linux caused counts neither against a driver's eight restarts nor as one of the quick deaths that lead to quarantine |
| `btrfsd` (C4) | not end with its client; let go of everything it holds for one outside its volumes: the slot, which disks it has been told of, the events channel, the clock; read the partition tables again, which Linux may have rewritten. What it once withheld stays withheld |
| `netd` (C5) | open one partition's ring again; wait for no Linux inside a turn, which is also `HANG-WATCH.md`'s B2; unmap the old ring. Since 4fc332f29 (2027-01-02) it waits for nobody in a turn, and its heap frees |
| a further Linux partition (C6) | the same, by a starter of its own, or it stays down as now and the text says so. *Proposed: it stays down* |

## 5. When, and how often

| `linuxd` ends with | Then |
|---|---|
| `reboot(2)`'s restart, power-off or halt; init's ordinary end | as now |
| **anything else: a crash, a bring-up that failed, or its watch's *stuck*** | **Linux is started again** |

* **Three times in the machine's life** unless the command line says otherwise, after 1, 2 and 4 seconds. Given back after a
  quiet time only once E7 shows that no neighbour grows with each start (D3).
* **Then Linux stays down.** Native services go on, and lose the machine's address in time (§2). That is said on the log. On a
  machine with none, the starter ends and the kernel does what it does now.
* **A bring-up that fails has to end `linuxd`** (D2). Today its early returns leave a process that lives and does nothing.

## 6. Where it does not work

* **`/` in memory** (`ferrix.root=tmpfs`): the root goes with Linux, and the archive was given back. It stays down.
* **`btrfsd` hung or dead:** a new Linux meets the same wall, uses up its starts and stays down.
* **A kernel that does not run** is not helped by any of it. No claim of security, safety or availability rests on it.

## 7. Order

| Step | What | Points, *estimate* | Kernel |
|---|---|---:|---|
| R0' | **The trial, thrown away. Done 2027-01-02 with `/` in memory, `fast` and `max`** ([NINIT.md](NINIT.md) §2): a starter in a test image runs `linuxd` twice from one archive. Not with `/` on a disk, which needs R3 | 4 | the two rights, on the trial's branch |
| R1 | `HANG-WATCH.md` 1a and 1b: Linux's watch, **saying it only** | 7 | 1a: `present`'s watchdog |
| R3 | `devmgr`, `btrfsd` and `netd` take a new Linux (§4) | 13 | none |
| R2 | the starter | 5 | two rights |
| R4 | the watch ends `linuxd`, and crash and hang both start it again | 2 | none |

`FIRST-PROCESS.md` 3a, which mends `devmgr`, goes before R3 and R0'; this collides with none of that document's step 3.
Until R4 a hang is reported and nothing ended for it.

## 8. Tests

Under `fast` and `max`, all of them before R4 lands (D1).

| # | Row | Passes when | Control |
|---|---|---|---|
| E1 | `linuxd` killed by a debug build's word, and once by a fault in it | init runs again and a login answers, the kernel's uptime going on | the starter starts none: Linux stays down |
| E2 | **a native service through it** | a client that asks ten times a second over one connection is answered each time, **also with the peer's ARP entry emptied meanwhile** (D4) | `netd` made to end with Linux: the connection breaks |
| E3 | a filesystem lock held for good | the watch's line, then E1 | the watch off: nothing |
| E4 | a file written and synced before, and one not | the first is whole, the volume clean | |
| E5 | the desktop | display, input **from a USB keyboard too** and sound again, hyprix on the screen, no driver's count used up | the count charged: a driver is quarantined |
| E6 | four ends in a row | Linux down after the third start; the service still answers a peer that knows its address | no limit: a fifth start |
| E7 | memory after ten restarts as after one: the partition's, `btrfsd`'s, `netd`'s, `devmgr`'s | flat | the old region kept: it grows |
