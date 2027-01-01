# What a program that does not answer waits for

**The customer (2027-01-01):** "Ferrix should have an arbitrator for stuck or
unresponsive programs", and then: "how can we get a more precise detection if
a program is stuck vs if it is just number crunching". Of the parts proposed,
this is the first: the chain from a program to the one it really hangs on,
and the deadlock nothing can end.

[WATCHDOG-STAGES.md](WATCHDOG-STAGES.md) is who acts on a hang, and when:
init restarts a service that misses its heartbeat, and a person closes a
window. This is how either knows *which* program to act on. If the file
server stops, every window stops with it; closing the windows loses work and
frees nobody.

## 1. Four answers instead of "not responding"

| Answer | It means | To do |
|---|---|---|
| **working** | it uses a processor | wait; whether its work will end cannot be told from outside (§4) |
| **waiting** | what it waits for can still come; the chain names the thread everything hangs on | look at that one |
| **stuck** | every thread that could wake it is itself stuck: only a signal ends it. The *knot* names the processes that wait for each other | end one in the knot |
| **partly stuck** | so for some of its threads | as above |

```
$ waitchain 812
make (812): waiting
  make/812: waits for a child, sh (813)
  => it hangs on cc1/820, which works, 98 % of a processor
$ waitchain
editor (900): stuck
  editor/900: waits to read pipe 4711, held by helper (901)
  => editor (900) and helper (901) wait for each other: only a signal can end it
```

`waitchain` with process ids tells of those; without, it lists what is stuck.
Its status is 0 for nothing stuck, 1 for something, 2 for a failure. It looks
four times over a second (`-t`).

## 2. How a deadlock is told from a wait

No lock's owner is needed, which is as well: a futex has none the kernel
knows. What is asked is who *could* end each wait.

| A thread blocked in | Can be woken by |
|---|---|
| `read` or `write` of a pipe | any thread of a process that holds the other end (`fd`, `fdinfo`) |
| `wait4`, `waitid`, `vfork` | the child it names; for any child, all its descendants, since an orphan may be handed up to it |
| a futex with no timeout, private or in a private mapping | any other thread of its own process, and no other process |
| anything else | something outside: it may always still come |

Every thread that runs, or moved, or waits for something outside can go on.
A thread can go on if any that could wake it can. Add those until nothing
changes; who is left waits only for others who are left. It is the classic
search for a knot in a wait-for graph where one of several may answer.

**It errs one way.** A socket, a shared lock, a pipe a process with unreadable
descriptors might hold, a timeout: each counts as a way on. So it can miss a
deadlock, and it calls a program stuck only with every way on it knows of
closed. Two it does not see: a pipe's end on its way through a socket
(`SCM_RIGHTS`), which is in nobody's descriptor table, and another process
that shares the memory (`CLONE_VM`), which could let a private lock go. Both
are rare, and both must be settled before anything acts on a verdict by itself
(the certification consultant, ledger 12904).
Signals are the one way on it does not count, and it says so: a program that
parks all its threads until `SIGTERM` is called stuck, truly in the sense
given and harmlessly to a reader, and is why no verdict here kills anything.

**Several looks, because one is not an instant.** Two programs that pass a
turn to and fro can each be read in the other's turn. A thread counts as still
only if every look found it in the same wait and its count of sleeps did not
move: on a pipe not at all; on a lock by no more than the recheck Ferrix makes
by itself once a second (`user/address_wait.rs`, `TRUSTED_RECHECK_NANOS`);
waiting for a child by any number, since that wait looks again every 5 ms
(`sched/wait.rs`, `RECHECK_NANOS`) and ends only when a child changes, which
are themselves counted. The lock's allowance is the one place where this is
very likely and not certain: a turn passed less than once a second would have
to be read in mid-turn by all four looks.

## 3. Where it lives

* `src/user/system/linux/waitchain/`: the library -- `parse` and `judge` take
  text and looks, so they are tested without a kernel; `read` takes a look --
  and `/bin/waitchain`, in every image a person logs in to.
* `src/tests/waitchain/`, `cargo xtask test-waitchain`: real deadlocks beside
  programs that only look like one, and two controls.
* **No kernel change.** It reads `/proc/<pid>/task/<tid>/syscall`, `wchan`,
  `stat` and `status`, and `fd`, `fdinfo` and `maps` (`docs/DEBUG.md` §1),
  which take no lock the program holds and read no disk. So it works under
  every profile whose kernel shows a blocked thread's call: a user kernel
  (`fast`, `max`) everywhere, `present` on x86-64 alone. It works on Linux.

Who may look is `/proc`'s rule. Root sees everything. A user sees their own
programs' waits, but no other's descriptors, so a pipe is never certain for
them and only locks and children can be called stuck.

## 4. What it cannot tell

* **A loop that will never end from one that will.** Both are *working*. Only
  the program knows; the next step is a counter it raises as it finishes work.
* **Two threads that want each other's lock while a third goes on.** The third
  could let one go as far as anyone outside can see. That needs the lock's
  owner, out of the program's own memory, which `/proc` does not give yet
  (`docs/DEBUG.md` §4).
* **Who is at a socket's other end.** `/proc` does not say. Wayland clients,
  D-Bus and every local server are behind one, so this is the next thing worth
  adding: until then a window's chain ends at *a socket*.
* **Past `linuxd`.** A native service's channels, and so `btrfsd` behind a
  file, are not in `/proc`. A program waiting for the disk reads as waiting
  for the file.

## 5. Next

| # | What | Where | Points, a guess |
|---|---|---|---:|
| 1 | A local socket's other end, so a chain crosses D-Bus and Wayland | linuxd's `/proc`, no core change | 3 |
| 2 | init's watchdog report (`WATCHDOG-STAGES.md` §5.4) says the chain, and does not restart a service that waits for another | init | 2 |
| 3 | hyprix's "not responding" (`WATCHDOG-STAGES.md` §3) shows the answer beside *Wait* and *Close* | hyprix | with its row |
| 4 | The progress counter of §4 | a small ABI between a program and its supervisor; needs a design | 3 |
| 5 | The native side: who waits on which channel | core; the consultant's design review first | 5 |
