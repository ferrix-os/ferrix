# A hang under `fast` and `max`: a program that is stuck ends itself

**Status: 2027-01-01, a design. No code.** The customer, 2027-01-01, on an arbitrator for stuck programs, and
"continue" to this, its next step. It is `WATCHDOG-STAGES.md` for the kernels whose Linux runs in `linuxd`.
Read against `develop` 3a8f3b16e. Figures marked *estimate* are guesses.

**Review (ledger 12912, on f2bcfaccf; internal, not independent verification, F-27; by reading, nothing built):** the
approach accepted; **step 1 OK IF S1-S8; step 2a OK IF W1-W6; step 2b NOT YET, B1-B3.** Folded in, and looked at again (ledger 12917):
**1a OK; 1b OK IF H1-H3; 2a OK IF H4**, which this form folds in.

**The customer, 2027-01-01, on Q1: no.** A hung Linux does not restart the machine; Linux is started again alone, with what
truly depends on it. That is [LINUX-RESTART.md](LINUX-RESTART.md). Until its last step `linuxd`'s watch **says it and ends
nothing**.

## 1. What is missing

Under `personality=user` nothing notices a hang. All of this is by reading:

| Who hangs | Today |
|---|---|
| `linuxd`, or all of Linux in it | Nothing. `linuxd` serves no `/dev/watchdog` (`lift/core/watchdog.rs`), so init's feeder finds no device, and the kernel's own is compiled out (`kernel_core.rs`) |
| `btrfsd` | Each file call fails with `EIO` after 120 s (`fs/served.rs`, `CALL_PATIENCE_NANOS`) |
| `netd`, a driver | Nothing. `devmgr` starts one again when it **ends** |
| a native service's unit | Nothing. The manager starts its service again when it **ends** |
| `devmgr`, the partition manager | Nothing once they are up. Their start is bounded: 20 s for the manager's READY, and `linuxd` says so when `devmgr` has not reported within 20 s. Their **end** is handled (`BOOT-AUTHORITY.md` §4) |

Every one of them has an answer to its end. None has an answer to its hang. So what is needed is not a new
supervisor but a way from the second to the first.

## 2. The rule: it ends itself, and its end is handled as today

**A program that must not hang watches itself from a thread of its own, says what it is stuck in, and ends. Whoever
handles its end today handles this one.**

It is Fuchsia's `async-watchdog` (a second loop checks that the first still turns, prints every thread and aborts) and
Android's `Watchdog.java`, joined to the restart rules Ferrix has. It fits what is decided:

* **Supervision is by end notice** (D8, the customer, 2026-11-05). No ping, no reply, no protocol.
* **The manager "speaks no protocol to Linux or to devmgr at all"** (`BOOT-AUTHORITY.md` §8). It still does not.
* **Ring 0 does not grow.** No code of steps 1 and 2 is counted by the ring-0 budget. FX-9008's text is: the catalog is in
  every user kernel, and each line of a string counts. It takes no more lines than today (S6).

**Rejected:**

| Instead | Why not |
|---|---|
| The manager pings `linuxd` and the servers | The one certified supervisor would read messages from programs that are not. It needs a channel the kernel does not hand out, so ring-0 lines too |
| The kernel's watchdog brought back into ring 0 | It was left out to keep ring 0 small, and Linux's device node is not ring 0's any more |
| A counter in shared memory that the supervisor reads | It cannot tell idle from stuck without asking |

**What it cannot do, and what may not rest on it (S7).** A program that is compromised can leave its watch out: this is
for faults, not for attacks. **No claim of security, safety or availability may rest on it**, and step 1 has
`AoU-48` say so beside this document. On a machine with a safety partition the watchdog is not armed, or the integrator accepts that a hang of
the QM partition ends the safety partitions too. And its thread needs to be scheduled, which is §5's.

## 3. Step 1: Linux, in `linuxd`

**`linuxd` serves `/dev/watchdog`, and init feeds it as it does on `present`.** Everything above the device is built:
init's feeder thread and its stall bound (`WATCHDOG-STAGES.md` §4), the device's node and calls (`fs/watchdog.rs`), and
the disarm at each of `reboot(2)`'s stops, which already call `linuxd`'s empty `stop_for_shutdown`.

* **One deadline code for both kernels**, `src/kernel/core/watchdog.rs`: it says *what* has expired as a value, and each root
  has its own end for it. `expired` reads four of the file's private statics, so this is a change to a file of the core
  ring, with a full review, and no pure move (S5).
* **Its task is a thread of `linuxd`'s**, started in `linuxd`'s own bring-up, since a thread belongs to the process that
  made it (S1). It sleeps on a word of its own by a kernel call (`sched::sleep_until`, `sys::park`), so no lock of
  `linuxd`'s can hold it.
* **It counts its own looks, not the clock**, and so does `present`'s, by one pure function with host tests (Q3, S4). It
  looks once a second and calls the feed missed after as many looks in a row without one as the timeout has seconds. A
  virtual machine that was paused, or a debugger's stop, costs one look and not the deadline. Late looks add up, so the
  bound on the report moves: L.lockup.6 and `MEMORY-AND-TIMING.md` §2.2al are reworded with it. **This is a change of its
  own and lands first**, since it is `present`'s too.

**When the deadline passes, the thread does three things and touches nothing of `linuxd`'s (S1, S2):**

1. It writes one line, made on its own stack, with the kernel's debug-log call itself: that Linux stopped feeding its
   watchdog, who armed it, the timeout and the age of the last feed. It names `linuxd`, cites FX-9008 and does not take the
   form of the kernel's own report. It uses no `println`, which allocates and takes the log's lock, and neither may the
   error branch of `sys::park`, which does today. Past 1 MiB a second the call answers `SHOULD_WAIT` and the line would be
   lost, so it tries a few times.
2. It goes on to 3 whatever 1 answered.
3. It ends **the whole process** with `ferrix_rt::exit(status)`.

**Not `sys::end_partition_with`, which was this design's first form and would have hung.** That wakes `linuxd`'s first
thread, and it commits every disk before it exits (`power::sync_disks`): the flush list's lock, each volume's, and calls to
`btrfsd` with 120 s of patience each. A Linux stuck in its filesystem, the likeliest hang there is, would have been
reported and never ended. So nothing is committed, as nothing is after `present`'s report, and the next mount recovers as
after a power cut.

**The status matters too.** With an ordinary one the kernel takes the machine's partition's end for the machine's and, by
default, **powers off** (`partition_start.rs` `what_was_asked`, `power::finish`). So it ends with a status of its own for
*stuck*, and not before the kernel answers that by starting Linux again (`LINUX-RESTART.md` R2 to R4). Until then it does 1
and not 3, and says it again at each doubling. A feed that comes back is said too, with how long it was away, and the
deadline runs again from there (H2). The review's S1, S2 and S8 stand for the end when it comes; its Q4, on
`EXIT_RESTART`, falls away.

**Stops on purpose (S3).** `reboot(2)` commits the disks first and disarms the watchdog after
(`syscall/system.rs`, `settings/reboot.rs`). Init's feeder feeds on meanwhile, so a commit that hangs there is seen once
init's loop has been stuck past its stall bound, 300 s, and not before. `linuxd` then commits a second time, disarmed, and a hang there is seen by nobody; that is
said and left. **Init's own end disarms nowhere** and has a commit still to come with its feeder gone, so a slow disk would
be reported as a hang: step 1 disarms before that commit.

**What a feed proves here** is more than on `present`: init's feeder is a Linux program, so each feed went through
`linuxd`'s dispatch, its timers and its scheduler hand-over. What it does not prove is that the disk answers; init's loop
says that (`the loop has not turned ... in 'units'`) and after the stall bound stops feeding.

**A further Linux partition** has its own `linuxd` and its own init, so its own watch. Its end is its own: its job is
killed, the rest goes on, and nothing starts it again, since partitions are made before the seal.

**Off unless asked**, by the options `present` has: `ferrix.watchdog=on` and `ferrix.init.watchdog=<seconds>`.

## 4. Step 2: the native servers

A crate of its own, `watch`, for a program with one main loop. Not in `ferrix-rt`: the manager links that, and it is, with
`btrfsd` and the block driver, in M7's certified set (W1).

* The loop marks each turn: *waiting* before it waits on its port, *turning* after. Two stores to one word.
* A thread started before the loop looks a few times an interval. A turn that has lasted the whole interval **by its own
  looks** is stuck: it says which program, for how long and, where the loop named it, in which step; once, and again at
  each doubling (W6).
* **Idle is never stuck**, since a loop that waits for work is *waiting*. A wait inside a turn, on another server say,
  is not, which is right: nobody else is served meanwhile.
* **The thread shares nothing with the program (W2).** `netd`'s and `btrfsd`'s heaps and tables are `Sync` only because
  there is one thread, and their SAFETY comments say so. The watch allocates nothing, has a static stack and touches its
  one word alone, and each of those comments is changed to say that.
* **A lost wake** leaves a loop *waiting* with work to do, and the marks miss it. Once an interval the thread sends the
  loop a message on a channel the process holds both ends of. Taken, it shows that the port wakes the loop, and **not**
  that each source is armed; and its wake can cure a lost wake and hide it, so a loop that finds other work waiting when it
  takes this message says so (W4).
* Its stack and thread are charged to each server's job, so under `max` they have to fit its promise: `test-minimal` and
  the pressure rows (W5).

**Step 2a: it says, and ends nothing.** The figures below are for one ring or one request and not for a turn: five rings in one
turn of `netd` were 100 s, before 4fc332f29. So each such step is marked, and the interval is a step's and not the turn's (H4). The intervals have to lie over the bounded waits a turn already holds, which the
first form of this table did not (W3):

| Program | Bounded waits in one turn today | Interval | What is left open |
|---|---|---|---|
| `netd` | none since 4fc332f29 (2027-01-02); 10 s, twice for each ring, before it | 60 s | |
| `btrfsd` | 30 s and 30 s | 120 s, its clients' own patience | |
| `devmgr` | 30 s, and several with no bound | 120 s | the unbounded ones are listed first, and bounded or marked |

The partition manager takes none: its end is the machine's safe state, it has one thread and no heap, and stays so. The
Intel GPU's worker has a watch of its own already (`INTEL-GPU.md` §12.3).

**Step 2b: `netd`, then drivers, end themselves. Not yet (B1-B3).**

* **B1. A `netd` started again serves no native service unit until the machine boots again** (`units_of`, F-147), so a
  false alarm costs `ferrgate`, say, its network for good. That limit goes first. **Gone 2027-01-02** (4fc332f29, ledger
  12922): a service keeps its connections over it.
* **B2. `netd` waits for `linuxd` inside a turn.** A hung Linux would make `netd` end itself, cut off the other partitions
  and spend its three starts, which are for the machine's life and not for a time. The victim would end for the culprit,
  which is what `WAIT-CHAIN.md` is against. That wait leaves the turn first. **It has, in the same landing.** The three
  starts for the machine's life are as they were.
* **B3. No honest turn has been measured.** Step 2a does that.

`btrfsd` and `devmgr` go on only saying it. `btrfsd` is never started again (`restarts = 0`) and `/` goes with it, and
`devmgr`'s end kills every driver while they all still work. Ending `btrfsd` would owe a requirement (Q5). Starting it again
with its volumes is the more useful piece of work, and a row of its own.

## 5. Step 3, not proposed yet: that ring 3 runs at all

Steps 1 and 2 need their threads scheduled. If the kernel schedules nobody, or every processor is held in it, they are
silent, and only ring 0 or a timer outside can tell. Two pieces would close that:

* **S4a**, the parked lockup detector (`POSTMORTEM.md` §6.2): processors watch each other. In ring 0.
* **The manager's beat:** a message to the kernel every few seconds, and the kernel's existing task that waits for the
  manager's end waiting with a bound. About 25 lines of ring 0 (*estimate*), and a requirement.

The second would also go against `FIRST-PROCESS.md`, where nobody reads the manager's channel once it has asked.

Neither is asked for here. Both grow ring 0 against the customer's target, and steps 1 and 2 may show they are not needed.

## 6. Tests

T1 to T4 run under `fast` and `max` on x86-64, and T1 once on AArch64. The kept log is read for the line (S8).
L.object.443's restart and halt stay held by inspection: nothing ends here any more (ledger 12917 H1).

| # | Row | Passes when | Control |
|---|---|---|---|
| T1 | `test-watchdog`, which its boot-option rows bind to `present` today | pid 1 stopped, and init's loop held past its bound, each give the line from `linuxd`, and nothing is ended; init feeding for four timeouts gives none | the deadline's task not started: no line |
| T2 | moved: what the kernel does then is `LINUX-RESTART.md`'s E1 to E7 | | |
| T3 | **the filesystem held**, its locks taken and never let go | the line; with `LINUX-RESTART.md`'s R4 the end too | now: the line made with `println`, which waits for the lock that is held: no line (H3). With R4: `end_partition_with` in place of the exit: no end |
| T4 | a stop on purpose, with a watchdog **nobody feeds** and a commit held past its timeout, by init's end | no report | the disarm before the commit left out: the report |
| T5 | the look rule, host tests: a feed in time, none, a pause of three timeouts, late looks | as §3 says | two clock readings compared: the pause expires it |
| T6 | `watch`, host tests: a stuck turn, a lost wake, an idle loop, a long honest turn | told apart | each mark removed |
| T7 | `test-ring0-budget` on the tip | no rise | |

A guest paused by QEMU's monitor was the first form of T5. Init's feeder races the watchdog's first look on resume, so its
control might not fire.

## 7. What it costs, and the order

| Step | What | Points, *estimate* | Ring 0's count |
|---|---|---:|---:|
| 1a | `present`'s watchdog counts looks; what expired is a value; T5. Item, full review | 2 | 0, a few lines moved |
| 1b | Linux's watchdog in `linuxd`; T1 to T4, T7. Full review of the code | 5 | 0 |
| 2a | `watch`, with `netd`, `btrfsd` and `devmgr` reporting; T6. Item for `btrfsd` | 4 | 0 |
| 2b | not yet: B1 and B2 are met (4fc332f29), B3 is open; then `netd`, then drivers one at a time | 5, then 1 each | 0 |
| 3 | not proposed | | |

**Papers of step 1:** the core list and `lift_reuse` in `certification-item.json`, L.lockup.6's traces and the coverage
anchors (S5); H.FAIL.14 and L.lockup.6 to 9 said to be the kernel's, for kernels that hold the personality; no requirement
for `linuxd`'s, which is QM; AoU-48's paragraph; what the option does under `user` in `build-flags.toml` and ITEM's row (S7).

## 8. Questions

**For the customer:**

* **Q1. May a hung Linux take the machine with it? No** (2027-01-01): `LINUX-RESTART.md`.
* **Q2. Is it switched on for the demo and the N150 box?** While it only says it, a false alarm costs a line. *Recommended:
  on both as soon as it has landed, so that what it says is known before R4 acts on it.*

**From the review (12912):** Q3, `present` counts looks too: yes, first and alone. Q4 falls away with Q1's answer. Q5, a server's self-watch needs no requirement while it only says so.
