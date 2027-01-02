# Recovery under `max`: what happens after an error is decided before the machine runs

**Status: 2027-01-02, a design. Built: RC-b0 (§10).** The customer, 2027-01-02, on a restart rule that had just landed for every profile
(86c637dff): *"but max should be more in the level of high assurance like aircraft software"*, and *"yes write the design for max"*;
on its questions Q1 to Q3: *"yes to all three"* (§11).
Read against `develop` 86c637dff. Everything here is by reading; figures marked *estimate* are guesses.

**Review (ledger 12940, on 7d289c746; internal, not independent verification, F-27; by reading): the form is sound.** RC-b0 OK IF B5; RC-a OK
IF A1 to A5; **RC-b NOT YET** (B1 to B4); **RC-c NOT YET** (C1 to C4); RC-d OK IF D1 to D5; RC-e OK IF E1. T1 to T4 and those
conditions are folded into the text below. **This form has not been looked at again.**

## 1. What is missing

The partition manager answers errors with one figure a row, `restarts`, and with rules that are in its code. An integrator of a
safety-related machine has to decide more than that, and has to be able to show what was decided.

| | Today (`partmgr/src/main.rs`, `services.rs`) |
|---|---|
| A safety partition ends | started again `restarts` times in the machine's life, whatever ended it, in the job it had; then it stays down, which a line says, and the machine runs on |
| A native service's unit ends | the same for its whole service, in new jobs, within 300 s, a constant of the manager; then again after them, without end |
| A start that fails | an end like any other since RC-b0, 2027-01-02: counted once, tried again a second later while a restart is left. Before it, a line, and a partition or a unit could be down for good |
| **What ended a program** | **not told.** The kernel records no signal for a native process (`Bare::end` passes 0), so a fault reads as an exit with 128 and the signal's number, a kill as an exit with 137, and a program that exits with 137 reads the same |
| A program that hangs | nobody notices |
| A service's job that does not empty | the service stays down. The manager, which has one thread, waits up to 5 s for it, and **a safety partition's restart waits behind that** |
| A device whose domain could not be bound | its partition is not started and stays down, which a line says, since RC-b0 |
| The manager ends | the safe state, `FX-0954` |
| The manager hangs | nobody notices |
| What happened | lines on the debug log, in words |

**Nobody has chosen these answers:** that a machine runs on without a safety partition, and that a hang is no error.

## 2. What aircraft systems do

This is **after the pattern of** ARINC 653's Health Monitor (part 1), the model `POSTMORTEM.md` §0.2 already names, and claims no conformance to
it. **The standard itself was not at hand.** What a published formalisation says of it (Zhao et al., arXiv 1508.06479) is marked *paper*; the
rest is from secondary sources and memory, and is to be checked against the standard before anything cites it.

| ARINC 653 | Here |
|---|---|
| Tables made with the configuration say what follows an error: one for the module, one for several partitions, one for each partition (*paper*) | one record in each row of the description (§4). One table and not three, since there is one module and the manager is the one that acts |
| An action can depend on the state the system is in (*paper*) | not taken. One action an error; a start and a running partition differ only in `first-alive` |
| A process-level error goes to an error handler inside the partition, and to the partition's table where there is none or the handler itself failed (*paper*) | **no handler.** A fault in a native process is its death (the customer, 2026-11-05, `TINY-KERNEL.md` D8: no exception channels in `fast` and `max`). What a program can handle it handles itself, before it is an error here. So it is always the partition's table that answers |
| A process's missed deadline is an error (*paper*) | the partition's sign of life (§5), one a partition |
| Partition level: ignore, stop, cold start, warm start | `restart` and `stop`, and `report` for one error. **No warm start**: every start is from the sealed image, with nothing kept. Keeping memory over a fault keeps what the fault did to it |
| Module level: shut down or reset | the safe state alone. A reset is the integrator's, outside (AoU-2, AoU-32): `max` allows `ferrix.panic=halt` and nothing else |

**This design's own, and nobody's precedent:** a count within a time, what follows when it is spent, and that a start is told the error and the
count.

## 3. The errors

The list is closed. Whatever fits none of them, a status that cannot be read among it, is `fault`.

| Error | Seen as |
|---|---|
| `ended` | an exit with status 0: a partition is not meant to end |
| `failed` | an exit with another status: the program's own word, a panic of its language among them |
| `fault` | a signal other than `SIGKILL`: memory it does not have, an undefined instruction, a stack's guard page, arithmetic. **Also** a page the kernel had no memory for, which can arrive as `SIGSEGV`, and a hardware error in the program's memory, `SIGBUS` (AoU-36) |
| `killed` | `SIGKILL`: in practice the kernel's kill for memory. Who sent it the status does not say |
| `late` | no sign of life in time, at the start or later, or a channel used for anything else (§5) |
| `not-started` | a start that failed at any step: no memory, no handle, a device's domain not bound |
| `not-genuine` | an image, a handed file or a process's record that is not the description's. Apart from `not-started`, since trying again cannot help |
| `left-over` | a job that could not be killed, or is not empty within its time: something of the last start may still run |

**`failed`, `fault` and `killed` cannot be told apart before the kernel records what signal ended a native process** (§1). That is a few lines of
the core, step RC-b1, and goes first.

**What the manager cannot see, and what therefore stays open:**

* **a partition that answers wrongly, and in time.** No monitor of this kind finds it. It is the partition's own checks' or a second channel's;
* the end of a further process that a unit started itself: the manager hears of the one it started;
* an error inside the kernel (the safe state, `SAFETY-MANUAL.md` §3), Linux's end (`ferrix.onexit`, later the native init's, `NINIT.md`), a driver's or
  `devmgr`'s (`DEVMGR.md` §4, `BOOT-AUTHORITY.md` §4). None of those runs in a safety partition. A `ROLE_LINUX` or `ROLE_MACHINE` row has no
  record, and one in it is refused.

## 4. The table

### 4.1 One record a row

**A safety partition is a row of `ROLE_PLAIN`.** Each row the manager starts has a recovery record. A service is recovered whole, so the rows of
one app carry the same record.

```toml
[[partition]]
name = "brake"
image = "sbin/brake"

[partition.recovery]
ended = "restart"
failed = "restart"
fault = "restart"
killed = "restart"
late = "restart"
not-started = "restart"     # tried again
not-genuine = "halt"
left-over = "halt"
restarts = 2                # this many, whatever the errors were...
within = "1h"               # ...in this time; "life" for the machine's life
pause = "100ms"             # before each start again
spent = "halt"              # and when none is left
alive = "200ms"             # a sign of life at least this often; "none" has to be written
first-alive = "2s"          # and the first one this soon after a start
```

The figures are an example and a recommendation for nothing. They follow from how long the machine may be without the part (Q4).

| Action | What is done |
|---|---|
| `restart` | the partition is ended whole, its job is seen empty, and it is started from its sealed image in a new job with new channels, if a restart is left |
| `stop` | it is ended whole and stays down until the machine starts again. The rest runs on |
| `halt` | the machine's safe state (§6) |
| `report` | said and counted, nothing else. **For `late` alone**: of every other error the partition is gone already, and "do nothing" would be a `stop` nobody called one |

`spent` is `stop`, `halt`, or `wait`: down until the time is over, then started again. **`wait` is refused in a safety partition's
row.** It is today's rule for a service, right for a web server: it means trying without end. Between `stop` and `halt` the integrator
chooses, row by row (Q3).

**How restarts are counted.** One count for all the errors of a row. `ferrix-restart`'s `Budget` counts in a fixed window, so that around a window's
end up to twice `restarts` can fall within one `within`. For a service that is good enough and is said. **A safety partition's row keeps the
times of its last `restarts` starts**, at most 16, and a restart is left only if the oldest of them is `within` ago. So no more than that many
ever fall within one.

**Refused by the checker and by the manager's parser, each by its name:** an action the error does not allow (`not-genuine` and
`left-over` take `stop` or `halt` only, since a second start beside what is left of the first is what ledger 11581 R1 forbids; for a safety partition
under `max`, `not-genuine` takes `halt` only: its image was sealed and has changed, or the description is not this image's); `restart`
anywhere with `restarts = 0`; `restarts` with no time; `wait` with `life`, which would never come; **`restart` in the file server's or the TPM
service's row**, which both lose their channels or their grants by one today; a sign of life in a row that is no safety partition's, or under 100 ms,
ten of `schedule=windows`'s frames; `first-alive` shorter than `alive`; rows of one app that differ.

**Said by the rendering, not refused:** a service with a network link and a `halt` in its row. Whoever can end that service from outside can
then stop the machine.

### 4.2 Nothing by default in `max`

* **The generator fills nothing in for a safety partition**, under any profile: a field left out is an error that names it.
* **Under `max` that holds for every row.** `check-partitions.py --policy` takes the profile's word, and a build of `max` stops.
* **The other profiles** keep a default for native services that is today's rule: `restart` for the first six, `stop` for
  `not-genuine` and `left-over`, `up-to N` within 300 s, `wait`, a pause of 1 s before a start that had failed is tried again and none before
  another. An `app.toml` goes on saying `restart = "up-to 16"`, and says more in a `[service.recovery]` if it wants to. What the default
  became is in the rendering (`services.txt`), in words, so that a reviewer reads what the machine will do and not what was left out.

### 4.3 What a start is told

The start message of every partition and unit gets three figures: the number of this start, the error that led to it (0: the
machine's start), and the restarts left. A program can then take up its work with more care after a `fault` than after the machine's start.

### 4.4 Where it lies

64 bytes in each row, all figures of fixed width, zero where a row has none; the description's version becomes 5. The kernel reads none
of it, nor does it know a row's length: for it the version's number changes and nothing else (`ferrix-partition-held`, item). It is under the same
protection as the rest of the description: sealed, measured into PCR 9 with it, judged on the built image's bytes by code that is not the
generator's.

## 5. A partition that hangs

Under `fast` and `max` no one notices a hang (`HANG-WATCH.md` §1). That design lets a program watch itself, and says itself that **no
claim may rest on it**, since a broken program can leave its watch out. A safety partition needs somebody else to look.

**The partition says that it is alive, and the manager looks.** One way, no question and no answer. For safety partitions alone.

* The manager keeps its end of each partition's start channel, which it closes today for a plain one. The partition writes a message
  of four fixed bytes on its own end, at least every `alive`.
* **The manager looks by its own clock and is never woken by a partition.** At each look it reads at most eight messages and leaves the rest. One of
  them was right: well. None: one look missed. **Two missed in a row are `late`.** A message that is not the four bytes, one with a handle, and a
  channel whose other end is closed are `late` at once. More than eight are no error: they may have gathered while the manager was held up. **What is
  left over hides nothing for long:** a partition that wrote far ahead and then hangs is found once its messages are used up, at most 256, eight a
  look. An integrator's bound counts that in, or the partition writes no more than one in each half of `alive`, which is an assumption of use.
* **The next look is `alive` after this one**, not after the last one's due time. So a virtual machine that was paused, or a manager
  that was held up, costs one missed look and not a false error (the rule of `HANG-WATCH.md` §3, Q3).
* **The bound:** a hang is an error at most **three times (`alive` and the longest the manager is held up)** after the last sign of life.
  Between two and three times `alive` a hang that ends by itself may be found or not.
* The first sign of life after a start has until `first-alive`. It is also the partition's word that it is ready.

**What a sign of life proves** is what the program makes it wait on. Written from a thread of its own it proves that a thread runs. It is
to be written at the end of the partition's main cycle, when each of its tasks has done its part: an assumption of use, in the
Safety Manual. It says nothing of the order the tasks ran in; a partition that needs that checked checks it itself.

**This changes a decision**, by the customer's word of 2027-01-02. *Supervision is by end notice: no ping, no reply, no protocol* (D8) holds for
every program but a safety partition whose row asks for a sign of life. The reasons `HANG-WATCH.md` §2 rejects a ping are that the
certified manager would read messages of programs that are not, and that it needs a channel the kernel does not hand out. Here the
writer is a safety partition, the message is four bytes compared with a constant, and the channel is the one it was started with. A native
service owes none: it is no certified program.

## 6. The level above

| If | Then |
|---|---|
| a row says `halt` | the manager writes the error's record (§8) and ends with a status that names the row and the error. The kernel answers the manager's end as it does today: `FX-0954`, the safe state, the status in its report. **No kernel code for it** |
| the manager ends for any other reason | the same |
| **the manager hangs** | **nobody notices today.** Every restart and every look rests on it, so under `max` this hole is as wide as the whole table. Below |
| the kernel stops | nobody inside the machine can tell. Outside: a hardware watchdog, a second channel (AoU-2, AoU-48; Q5) |

**A halt is not at once.** The other partitions run on while the manager's exit is torn down and until the kernel's watch task, a thread of partition 0, has
its window. That time is measured and stated. **The record may be refused** by the debug log for its rate: it is tried a few times, and the status says
the same in a byte: 128 and above, three bits for the error and four for the row, which is all 16 a description has. (That it is no signal's number can be
told once RC-b1 has landed.)

**The manager's beat.** The kernel has a task that waits for the manager's end and does nothing else (`watch_manager`). It gets a reference of its own to the
channel the boot task holds to the manager, once the request for partitions is taken, and waits with a bound. A message on it means that the
manager's loop turned.

* **Two looks in a row without a beat stop the machine**, with a code of its own. Looks are counted and not the clock.
* **The manager sends it at the end of a turn that left no due look undone**, and its loop wakes at least once a bound for it.
* **A beat cannot fail for want of memory**: a program without any duty to safety could otherwise stop the machine by using memory up. So it needs
  a message kept for it, or a signal in place of one. To be settled with the code.
* **Nothing can be asked of a running machine, as before.** L.object.439 says "Nothing on that channel shall be read after it", and
  `FIRST-PROCESS.md` Z4 why. The purpose stays and the sentence changes: what comes after the request counts as a beat, whatever it says, is
  not read as anything else and is never answered.
* **A build value, in `max` alone**, as the customer allowed on 2027-01-02: about 25 lines of ring 0 (*estimate*), and one requirement of the item,
  parent H.DEV.13, unit `watch_manager`.

A halt is safe only where stopping is safe. What takes over, a second channel or an interlock, is the integrator's: AoU-2 stands as it is.
`SAFETY-MANUAL.md` §3 says of the element that it "does not restart itself": that stays true of the kernel, and gets a sentence on the partitions the
manager restarts beside it.

## 7. The manager

It is one thread with no heap, and stays so. What changes is that it **never waits for one partition**.

* **Each row, or each service, is in one of five states:** *starting* (until its first sign of life), *running*, *ending* (killed, until its
  job is empty or its time is over), *waiting* (until its time), *stopped*.
* **What is done next is one pure function** of the state, the event, the row's record, the count and the time. It is a crate of its own,
  `ferrix-recovery`: no `unsafe`, no allocation, no call of the kernel. Its host test goes through **every** pair of state and event for every
  action, and a pair without an answer does not compile.
* **Every start has a job of its own, and every packet the start's number in its key.** A killed job takes no second process, and today a plain partition is
  started again in the job it had, with the row alone as its key, so that a late packet of an old start could count against the new one.
* **A kill that fails is asked again**, in the next turns, and is `left-over` when the time is over. Today its answer is thrown away.
* **The job's emptiness becomes a packet on the port** (`object_wait_async` on `EMPTY`), and its limit a deadline. The wait of up to 5 s inside
  the loop goes, and with it a service's hold on a safety partition.
* **One loop:** the earliest deadline of all rows, one packet, one step. Safety partitions' rows first where several are due.
* **Its longest step is a start**: the digests kept with the sealed files compared, the process built, the message. It is measured for the largest image
  and stated in `MEMORY-AND-TIMING.md` as a figure measured, not as a bound proven. The reaction's bound is that step for each row that may be due
  before, and one frame of `schedule=windows`, 10 ms.
* **Two errors at once:** the first decides; what comes of the same start afterwards is dropped by the start's number.

**What has to be shown first, and is not assumed:**

1. **Its place in the schedule.** Under `schedule=windows` the manager shares partition 1's window with Linux and the servers (`K9.md` §4), and the
   kernel starts every native process at one level, so **today a busy server can keep it from looking**. No native call sets a level: this
   is the kernel's to give, and a row must show it.
2. **Its longest step against the shortest `alive`** of the table. The checker then refuses an `alive` under it.
3. **A window for a safety partition.** None has one of its own yet (BACKLOG, *the manager splitting its window*). Without it a sign of life
   can fail because of Linux, and `late` would name the wrong one. `alive` is not usable in a claim before that.
4. **Memory of its own.** No row's `reserve_pages` is its own: all rows draw on one sum, so a leak in one can make another's restart fail, and by its row
   stop the machine.
5. **Its devices.** What an ended safety partition's device still does is not settled: the manager holds the device for the
   machine's life and no row hands one to a partition yet but the TPM's. A device that can reach memory has to be quiesced before the
   partition's memory is used again. Until that is designed a `plain` row with a device is refused a `restart`.

## 8. The record

Every error is one line of fixed form on the debug log, written before the action:

```
partmgr  recovery row=brake start=3 error=late action=restart left=1 within=3600s
```

* The names are §3's and §4's, and the form is one function with a host test, so that a reader needs no words of ours.
* The log's tail outlasts a reset where RAM does (pstore, AoU-30), so the reason of a halt is there afterwards.
* `lode` reads it as it reads the kernel log, counts it by row and error, and **can tell a person**: that is where a message to a phone
  comes from, with a limit on how many. It is QM, and nothing rests on it.
* The kernel's audit has its own record of each end. Whether the manager's decisions belong there too is §9's.

This is the table `POSTMORTEM.md`'s slice S7 asks for, for partitions.

## 9. Rules, tests, controls

Requirements get their ids with the code, under **H.DEV.15** and a new high-level one: *what follows an error of a partition is what its row
says, and nothing else.* All of them are the manager's until it is in the item ring with F-132's evidence, but RC.9 and RC.11, which are the
kernel's.

| # | Rule | Shown by | Control |
|---|---|---|---|
| RC.1 | a safety partition's row with a field of the record left out is refused, and under `max` every row's | the generator's and the checker's self-tests; a `max` build with one field gone | the check removed: it builds |
| RC.2 | each refusal of §4.1, in the checker and in the parser | a plant for each, the fuzz target `partition_desc` | each removed |
| RC.3 | each error is told apart and answered by its row | `test-recovery`: a partition for each error, each with another action | two rows' records exchanged |
| RC.4 | a safety partition: no more than `restarts` in any `within`, then `spent`. A service: no more than `restarts` in a window | the crate's tests; a row with each `spent` | the count ignored; the fixed window in a safety partition's place |
| RC.5 | nothing of a start is left when the next begins | as L.object.392 | as there |
| RC.6 | a hang is `late` within §5's bound, and a paused machine is not | the row, by the guest's clock; QEMU's `stop` and `cont` | the look removed; two clock readings compared |
| RC.7 | a service that does not end delays no safety partition's restart past the stated reaction | a job kept from emptying beside a partition that faults | the wait back in the loop |
| RC.8 | `halt` is `FX-0954` with the row and the error in its status | the row, once with the log's rate used up | the manager going on |
| RC.9 | the manager's loop stopped is the safe state within two bounds, and memory used up is not | a test image of the manager that stops turning; a program that takes all memory | the bound removed: the machine runs on |
| RC.10 | a start says its number, the error and what is left | the test partition reads it | the error left zero |
| RC.11 | the kernel records the signal that ended a native process | a fault, a kill and an exit with 137 told apart | the signal left zero |

**What is lost without evidence:** the manager is at level none until F-132 closes, so none of this is a claim before that.

**What the standards want beyond this, by the review and from memory** (no standard was at hand there either), each to be placed before a claim:

| | |
|---|---|
| IEC 61508, `CLAIM.md`'s first, and ISO 26262 | a fault-tolerant time for each row, from which `alive`, `restarts` and `pause` follow; a watchdog outside that is independent; a test of the monitor at the machine's start, so that it is known to work before it is needed; the other partitions told of a `stop` |
| DO-178C | the table as parameter data with its own verification; the requirements derived here given to the system's safety process; MC/DC for the step function; a worst-case time in place of a measured one |
| Common Criteria | the failures of this table added to FPT_FLS.1; a word on recovery, FPT_RCV; the manager's decisions in the audit |

## 10. Order

| Step | What | Points, *estimate* | Kernel |
|---|---|---:|---|
| **RC-b0, built** | **a start that failed counts as an end**, in the budget of today and after a pause of 1 s, once also where a packet of it comes; the units that did start are ended with it; a link's channel that could not be made is a failed start. A device whose domain cannot be bound keeps its partition down, since asking again would not confine it; bound already is bound. The manager alone: no table, no format. **Closes the gap left by 86c637dff**, for every profile | 2 | none |
| RC-b1 | the kernel records the signal that ended a native process; RC.11. Item, full review | 1 | a few lines |
| RC-b2 | the manager by states, with today's rules: a job and a key for each start, no wait in the loop, a kill asked again; RC.5, RC.7 | 4 | none |
| RC-a | `ferrix-recovery`'s table, the record in the description, its parser, generator, checker and rendering, **with** the actions, the start message and the record line; RC.1 to RC.4, RC.8, RC.10 | 7 | the version's number |
| RC-d | the manager's beat, RC.9. Item, full review | 2 | about 25 lines, *estimate* |
| RC-c | the sign of life, RC.6. After §7's points 1 to 3 | 4, without those | the manager's level |
| RC-e | `lode` counts the records, and a message to a person | 2 | none |

The table does not land before the manager obeys it: one that nobody obeys is worse than none. **PCR 9 changes with every step that changes the
manager or the description**: a key sealed in a TPM needs a new approval each time.

**Beside other work:** `NINIT.md` starts Linux again with a count of its own, and its row stays without a record until the native init is
the one init; `NATIVE-BASE.md` B3 counts `netd`'s ends. Both use `ferrix-restart`, and neither touches this.

## 11. Questions

**Answered by the customer, 2027-01-02 ("yes to all three"):**

* **Q1. May a safety partition owe a sign of life? Yes.** For safety partitions alone.
* **Q2. May ring 0 of `max` grow by about 25 lines, so that a manager that hangs stops the machine? Yes.** What RC-b1 and the manager's level
  need of ring 0 is not in that figure and is said with each.
* **Q3. May a safety partition that used up its restarts `stop`, or only `halt`? Either, chosen in its row.**

**Open, for the customer.** None holds up RC-b0 to RC-a:

* **Q4. Which machine is the first under `max`, and how long may it be without each part?** Every figure of a table follows from it.
* **Q5. Is a watchdog outside the processor a condition of any claim?** *Recommended: yes. Nothing inside sees a kernel that stops.*
* **Q6. Are ARINC 653 part 1 and DO-178C to be bought?** Needed before a claim names them, and not for the code.
