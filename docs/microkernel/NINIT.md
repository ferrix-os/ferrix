# NINIT, stage one: a native init over Linux

**Status: 2027-01-02, a design. No code but a trial's.** It is step B6 of [NATIVE-BASE.md](NATIVE-BASE.md) §3 and the starter of
[LINUX-RESTART.md](LINUX-RESTART.md) §3, which the customer's decision for one native init made one thing. Read against `develop`
7bf9064ba. Not reviewed yet.

## 1. What it is

A small native program in `linuxd`'s place. The manager asks the kernel for it as the machine's own partition, and it starts Linux.
When this stage has landed, **nothing a user sees has changed**: Linux runs under it, and every end of Linux is the machine's as
today. It is the place from which Linux is started again (`LINUX-RESTART.md` R3, R4) and which becomes the one init (B7, B8).

It decides nothing else yet, reads no file, has no heap and no unit of its own: `ferrix-svc` comes with B8. What it needs of a
policy is `ferrix-restart`, which allocates nothing and is what `devmgr` counts with.

## 2. What the trial showed (R0', branch `trial/ninit` 6a3def37c)

On x86_64 under KVM, `fast` and `max`, `/` in memory: a starter ran `linuxd` twice on one boot. Each built its root, ran its init
and ended, and each inner job was empty within 10 ms.

| Found | So |
|---|---|
| `linuxd` finds its handles by numbers the kernel writes into its start page, and they are numbers of its region's table alone | a Linux in another region is given the page and the handles over its start channel (§3.3) |
| a job made in the partition's job is in **no speculation domain**: `new_child_in(0)`, and a process is born in its job's | §3.5 |
| what the first Linux held, 114 MiB, came back while the second started and not before | R3's to find out, before Linux is started twice |
| the second waits 20 s for `devmgr`, which reports once | R3's |
| `linuxd` returns from a failed bring-up and lives on, doing nothing | §3.6 |

**Not shown:** `/` on a disk, AArch64, a small machine, a Linux that crashed and did not end.

## 3. The change

### 3.1 Who starts it

The machine's row in the description names `sbin/ninit` in place of `sbin/linuxd` (L.object.445 lets a row name any image). The
manager's default, where no row names one, stays `sbin/linuxd`: the manager's code does not change. Linux started by the kernel
itself stays a supported form, for

* the 16 MiB image (`--minimal`), which has no room to spare;
* an image with further Linux partitions, and those partitions (§3.5);
* an image with no description.

### 3.2 What it does

1. Takes the start page from the kernel, as `linuxd` does.
2. Makes an inner job and in it a region; loads `sbin/linuxd` from the archive into the region by address, as the kernel does.
3. Starts it with one end of a channel, on which it has written the page and the handles.
4. Waits for its end, kills the inner job, and ends with **Linux's own status**. The kernel does with it what it does now:
   `reboot(2)`'s three, or `ferrix.onexit`.

A step that fails is said on the log and is the end of the partition, as `linuxd`'s own failures to start are today.

### 3.3 The hand-over

One message: the start page's bytes with its numbers cleared, and the handles in a fixed order. The numbers of a Linux's handles
are what its own read of the message answers, so nothing has to be patched in by someone who cannot know them. `linuxd` tells the
two forms apart by its first argument: an address from the kernel, a handle's number from `ninit`, which is under 2^32, where no
start page is. The reader is bounded: one message, exactly the page's length, exactly the handles, or Linux ends with a status.

**Moved or copied.** In this stage the channel ends are moved, so that a neighbour still sees Linux's end as the closing of its
channel, which `btrfsd` and the drivers' cores go by. What R3 does instead is R3's.

### 3.4 The kernel's two rights

| In `LINUXD`'s row | Today | Needed |
|---|---|---|
| the debug log | `WRITE` | and `DUPLICATE`, `TRANSFER`: both programs write lines |
| the console | `READ` | and `DUPLICATE`, `TRANSFER`: moved to Linux, and given again to the next one (R3) |

`FURTHER`'s row shares the log's constant with `LINUXD`'s (`partition_start.rs` `finish`), so either both change or the constant is
split. *Proposed: split*; a further partition has no starter and needs nothing. **The handles Linux gets are as narrow as today**:
`WRITE` for the log and `READ` for the console, with no `DUPLICATE`, and no `TRANSFER` once they have come.

Does this widen what a broken Linux can do? Not where it runs under `ninit`. Where the kernel starts Linux itself (§3.1), that
`linuxd` holds the wider rights, and could hand the console's input or the log to a process in its partition. Everything in its
partition is its own already. *To be judged by the review.*

### 3.5 Partitions beside it

With further Linux partitions the kernel makes each partition's job a speculation domain. An inner job would be outside it. In this
stage such an image starts Linux without `ninit`: today these are test images alone. To lift that, the manager says in the start
page that there are others, and `ninit` makes the inner job a domain (`JOB_CREATE`'s option). Always making one would cost a barrier
at each switch to `btrfsd`, `netd` and the drivers.

`schedule=windows` needs nothing: a job takes its parent's window (`job.rs`).

### 3.6 A Linux that failed to come up

Each early return of `linuxd`'s bring-up becomes an end with a status of its own. Today the machine is then left with a process
that does nothing and a line on the log. Afterwards it ends as it does for a crash. It is a change people can see: where
`ferrix.onexit` powers off, a machine that could not build its root powers off and does not stand still. *Proposed: with R4, where
it is needed, and not here.*

### 3.7 Memory

* **Linux's image** is then paid by the partition's promise and not by the boot task: about 4 MiB. `ninit` takes the pages it
  used off the figure of frames it hands on, so that the arena never counts on memory it does not have. The kernel's refusal of a
  machine too small (L.object.345) reads the length of the image asked for, which is now `ninit`'s. *To be shown by the 72 MiB
  machine and by a figure under `max`, before landing.*
* **The archive:** with `/` in memory the object goes to Linux as today and `ninit` keeps nothing, so its frames come back once the
  root is built. That machine's Linux cannot be started again (`LINUX-RESTART.md` §6).
* **An out-of-memory kill** takes the process with the most resident memory. `ninit`'s is a few hundred KiB, so it is taken last, and
  nothing is done to protect it. *To be judged.*

## 4. What it may not do

| # | Rule | Shown by |
|---|---|---|
| NI.1 | What Linux is given through `ninit` is what the kernel would have given it, and no right more | the handles' rights read back in a debug build; the row's control |
| NI.2 | Each end of Linux is the machine's as before: a restart, a power-off, a halt, an init that ended, a crash | a boot for each |
| NI.3 | `ninit` holds no device, no channel to a driver, and no handle the partition was not given | by its one source of handles |
| NI.4 | No process of the partition outlives `ninit` | the kernel's kill of the partition's job (L.object.327), unchanged |
| NI.5 | Nothing certified rests on it: it is QM, load, like `linuxd` | the claim's text |

## 5. Order

| Step | What | Points, *estimate* |
|---|---|---:|
| NI-a | the two rights, split from `FURTHER`'s, with their requirement and controls | 1 |
| NI-b | `linuxd` takes its start from either; `ninit`; a row that boots through it, not yet in any shipped image | 4 |
| NI-c | measured: boot time, a 72 MiB machine, AArch64, `/` on a disk | 1 |
| NI-d | the images' machine row names it; the tests that wait for a line of `linuxd`'s start and end | 2 |

NI-d is the one a user could notice, and is undone by one line.

## 6. Questions for the review

1. §3.4: is the wider right acceptable where the kernel starts `linuxd` itself, or should the row have two forms by the image asked for?
2. Is Linux's image, now read from the archive by `ninit` and run from memory it wrote, still covered by what is claimed of first
   images: K14's measuring, `tpm-measured-files.toml`, L.object.320?
3. §3.7: does L.object.345 still say something true, and has its figure to count Linux's image?
4. NI.1 to NI.5: which of them are requirements, and of what ring?
