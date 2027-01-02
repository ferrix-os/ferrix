# NINIT, stage one: a native init over Linux

**Status: 2027-01-02, NI-a to NI-c built (ledger 12938); no image that is shipped has it before NI-d.** It is step B6 of [NATIVE-BASE.md](NATIVE-BASE.md) §3 and the starter of
[LINUX-RESTART.md](LINUX-RESTART.md) §3, which the customer's decision for one native init made one thing. Read against `develop`
7bf9064ba.

**Review (ledger 12935, internal, not independent verification, F-27; by reading): the form is sound; NI-a OK IF N2, N3, N8, N9; NI-b OK
IF N1, N4 to N8; NI-c OK IF N10; NI-d OK IF N11; the order OK IF N12.** N1 to N7 are folded into the text below, the rest is §7. **The code of NI-a
and NI-b: OK IF Q1-Q10 (ledger 12938), met, and looked at again (12943).**

## 1. What it is

A small native program in `linuxd`'s place. The manager asks the kernel for it as the machine's own partition, and it starts Linux.
When this stage has landed, **nothing a user sees has changed**: Linux runs under it, and every end of Linux is the machine's as
today. It is the place from which Linux is started again (`LINUX-RESTART.md` R3, R4) and which becomes the one init (B7, B8).

It decides nothing else yet, reads no file, has no heap and no unit of its own: `ferrix-svc` comes with B8. What it needs of a
policy is `ferrix-restart`, which allocates nothing and is what `devmgr` counts with.

## 2. What the trial showed (R0', branch `trial/ninit` 6a3def37c)

On x86_64 under KVM, `fast` and `max`, on 4fc332f29, `/` in memory because no disk had one, so with the whole archive (§3.7): a starter
ran `linuxd` twice on one boot. Each built its root, ran its init and ended, and each inner job was empty within 10 ms.

| Found | So |
|---|---|
| `linuxd` finds its handles by numbers the kernel writes into its start page, and they are numbers of its region's table alone | a Linux in another region is given the page and the handles over its start channel (§3.3) |
| what the first Linux held, about 112 MiB, came back while the second started and not before | **settled** (§8): it comes back by itself, in 20 to 120 ms. The trial looked after 10 |
| the second waits 20 s for `devmgr`, which reports once | R3's |

Found by reading, not by the trial: a job made in the partition's job is in no speculation domain (§3.5), and `linuxd` returns from a
failed bring-up and lives on, doing nothing (§3.6).

**Not shown:** `/` on a disk, AArch64, a small machine, a Linux that crashed and did not end.

## 3. The change

### 3.1 Who starts it

The machine's row in the description names `sbin/ninit` in place of `sbin/linuxd` (L.object.445 lets a row name any image). The
manager's default, where no row names one, stays `sbin/linuxd`: the manager's code does not change. Linux started by the kernel
itself stays a supported form, for

* the 16 MiB image (`--minimal`), which has no room to spare;
* an image with further Linux partitions, and those partitions, for their speed (§3.5);
* an image with no description.

### 3.2 What it does

1. Takes the start page from the kernel, as `linuxd` does.
2. Makes an inner job and in it a region; loads `sbin/linuxd` from the archive into the region by address, as the kernel does.
3. Starts it with one end of a channel, on which it has written the page and the handles.
4. Waits for its end, kills the inner job, and ends with **Linux's own status**. The kernel does with it what it does now:
   `reboot(2)`'s three, or `ferrix.onexit`.

A step that fails is said on the log and is the end of the partition, as `linuxd`'s own failures to start are today.

### 3.3 The hand-over

One message: the start page's bytes, in which each handle's number is a mark of whether one comes, since an image may have no `devmgr` or
no file server, and the handles themselves in a fixed order. The archive's length and the frames stay figures; `never` is 0, or Linux
refuses the start. The numbers of a Linux's handles
are what its own read of the message answers, so nothing has to be patched in by someone who cannot know them. `linuxd` tells the
two forms apart by its first argument: an address from the kernel, a handle's number from `ninit`, which is under 2^32, where no
start page is. The reader is bounded: one message, exactly the page's length, exactly the handles, or Linux ends with a status.

**Moved or copied.** In this stage the channel ends are moved (the log and the console are copied), so that a neighbour still sees Linux's end as the closing of its
channel, which `btrfsd` and the drivers' cores go by. The trial copied them, so this is **not shown**: a row crashes a Linux with `btrfsd`
and `netd` beside it. What R3 does instead is R3's.

### 3.4 The kernel's two rights

| In `LINUXD`'s row | Today | Needed |
|---|---|---|
| the debug log | `WRITE` | and `DUPLICATE`, `TRANSFER`: both programs write lines |
| the console | `READ` | and `DUPLICATE`, `TRANSFER`: Linux gets a copy, and `ninit` keeps the first for the next one (R3) |

The log is given where a partition is made (`partition_start.rs` `make`): the machine's own by `LINUXD`'s row, a further one by
`FURTHER`'s. A further partition has no starter and needs nothing, and a log handle it passed to a neighbour would outlive it. One row, and
not two forms by the image asked for: the kernel knows no program by its name (H.DEV.18).

**`linuxd` narrows both, to `WRITE` and to `READ`, as its first act, whoever started it** (N3). L.object.324 says that no Linux program holds
the log, and what ensures it today is that `linuxd` cannot hand its handle on. So between its first instruction and that act this rests
on `linuxd`, which has read nothing of anyone's by then.

### 3.5 Partitions beside it

With further Linux partitions the kernel makes each partition's job a speculation domain, and an inner job is outside it. That is the
**stricter** case: a domain only takes away the barrier between two programs of its own (`arch/speculation.rs`), so nothing is lost but
speed, at each switch between two of Linux's programs. In this stage such an image starts Linux without `ninit` for that reason; today
these are test images alone. With one Linux partition there is no domain, whatever safety partitions or services are beside it, since
the kernel counts the partitions asked for.

`schedule=windows` needs nothing: a job takes its parent's window (`job.rs`).

### 3.6 A Linux that failed to come up

Each early return of `linuxd`'s bring-up becomes an end with a status of its own. Today the machine is then left with a process
that does nothing and a line on the log. Afterwards it ends as it does for a crash. It is a change people can see: where
`ferrix.onexit` powers off, a machine that could not build its root powers off and does not stand still. *Proposed: with R4, where
it is needed, and not here.*

### 3.7 Memory

* **Linux's image** is then paid by the partition's promise and not by the boot task: about 4 MiB. `ninit` takes the pages it
  used, its zeroed ones and Linux's first stack with them, off the figure of frames it hands on, so that the arena never counts on
  memory it does not have. **That is not enough** (N2): the kernel judges the figure before `ninit` takes its part, so a machine in a
  band as wide as the image would pass and give Linux less than it needs. `ninit` therefore holds what it hands on to the same
  measure, `arena_needed`, which moves to where both can read it, and ends with a line that says the machine is too small. Where no
  memory is promised (`kernel_memory=heap`) the kernel refuses no machine, and `ninit` refuses none.
* **The archive under `ferrix.root=tmpfs`** (N1). The manager then asks for the archive from behind `sbin/.native-end` only, and
  `sbin/linuxd` stands before that file: `ninit` would find no Linux. The option is the boot's and not the image's, so one image meets
  both. In an image whose machine row names `ninit`, `linuxd` stands behind that file, and the unpack of a root in memory leaves it
  out, by a parameter of its own. The builder refuses an image whose row names `ninit` and which has it otherwise. The cost is the
  image once more in the archive until the root is built, and a machine refused up to twice that earlier, since the archive's length
  counts as root. *By reading.* That machine's Linux cannot be started again (`LINUX-RESTART.md` §6).
* **An out-of-memory kill** takes the process with the most resident memory of its own space. `ninit`, `linuxd` and Linux's programs all
  read as nothing there, since their memory is their regions'; of equals the oldest goes, and that is **`ninit` before `linuxd`** (N6). In
  this stage either is the machine's end. Before Linux is started again it has to be the other way round: a memory limit on the inner
  job, so that the kill is inside it. **Built, and the kill is where it should be at 40 and 60 MiB** (§8). The product's own figure is what the
  partition is promised, less a mebibyte of `ninit`'s own, and was not run into. With `/` in memory the archive is charged to the partition
  and outside the inner job until the root is built, so until then the promise can be full before that limit is.

## 4. What it may not do

| # | Rule | Shown by |
|---|---|---|
| NI.1 | What Linux holds once it has begun is what the kernel would have given it, and no right more. Until then the log's and the console's handle carry the `TRANSFER` they came with, and that they lose it rests on `linuxd`. Its job's handle is given without `SUPERVISE`; `ninit` keeps none to its region or its space | `linuxd` reads the rights of both back at each start and says so if they are more (`lift/core/calls_check.rs`, one of the 21 refusals); `test-ninit` asks for that line |
| NI.2 | Each end of Linux is the machine's as before: a restart, a power-off, a halt, an init that ended, a crash | an init that ended and a kill for memory: `test-ninit`; a power-off: `test-shell`. **A restart, a halt and a fault by reading so far** (§7) |
| NI.3 | `ninit` holds no device, no channel to a driver, and no handle the partition was not given | by its one source of handles |
| NI.4 | No process of the partition outlives `ninit` | the kernel's kill of the partition's job (L.object.327), unchanged |
| NI.5 | Nothing certified rests on it: it is QM, load, like `linuxd` | the claim's text |

Rules of this document with their tests, and no requirements: the kernel's halves are L.object.327 and 443, unchanged.

## 5. Order

| Step | What | Points, *estimate* |
|---|---|---:|
| NI-a | the two rights, split from `FURTHER`'s, with their requirement and controls | 1 |
| NI-b | `linuxd` takes its start from either; `ninit`; a row that boots through it, not yet in any shipped image | 4 |
| NI-c | measured: boot time, a 72 MiB machine, AArch64, `/` on a disk | 1 |
| NI-d | the images' machine row names it; the tests that wait for a line of `linuxd`'s start and end | 2 |

**a, b and c are built on the branch; a and b land together, as two commits, once c is measured; then d** (N12). NI-a alone would give a
right nobody uses, and what c finds may change it. NI-d is the one a user could notice. It changes the description and with it PCR 9:
a key sealed in a TPM needs a new approval, and another if NI-d is undone (N11).

## 6. The review's answers (ledger 12935)

1. The wider right is acceptable, in one row, with N3.
2. Nothing claimed is lost: `linuxd`'s image is measured by nobody today (`BOOT-AUTHORITY.md` Y.2). `tpm-measured-files.toml` needs no
   entry for `ninit`.
3. L.object.345's second refusal stays true and need not count the image; the first does not, and N2 is its cure.
4. NI.1, NI.3 and `ninit`'s half of NI.2 are QM rules with their tests.

**The item's requirements that change, in their statements:** L.object.324, which names a LINUX row that does not exist, and 343, 345 and
431, which speak of `linuxd`'s arena and have to speak of the figure the machine's own partition is told. New: L.object.450, that this
partition alone is given the log and the console so that it may hand them on.

## 7. Conditions still to be met, by step

| Step | Condition |
|---|---|
| NI-a | *Built, reviewed:* N2's measure in one place (`ferrix_native_abi::lift::arena_needed`); N3; the records; N9: `check-first-rows.py` sees every `give(`, with a plant for each way it was blind; the two questions of §8 |
| NI-b | *Built, reviewed:* N1, `test-ninit` booting one image with and without the option; N4; N7; no status of `ninit`'s own is 81, 82 or 83, and a killed Linux is 128 and the signal (N8) |
| NI-c | *Measured in part, §8; what is open is owed before NI-d, below.* N10: a crash and a failed start, each to the machine's end; `btrfsd` and `netd` beside it; `test-btrfs-pressure` under `fast` and `max`; 72 MiB with a disk root, and a size on either side of the refusal; AArch64; boot time; fork and fault, since each charge walks one job more |
| NI-d | N11: the TPM rows; about fifteen lines of the tests that wait for `linuxd`'s name |

**Owed before NI-d** (ledger 12938): a fault in `linuxd` with `btrfsd` and `netd` beside it, and both seen to hear it; a restart and a
halt through `ninit`; 72 MiB with a disk root, and `test-refused-fork`'s count; Linux out of memory at the product's own limit, with `/`
in memory too; a machine row with a figure of frames, which the kernel holds to the measure since ledger 12932; the TPM rows.

For R3: the start page's `wall_clock` is the boot's, so a second start needs it moved on.

## 8. Measured (2027-01-02, x86_64 under KVM unless said, one host that was not quiet; runs of the author's on trees before the landed one, and no gates)

`FERRIX_NINIT=1` has every image that carries a description start Linux by `ninit`, until NI-d.

| What | Found |
|---|---|
| When an ended Linux's memory is back | all 112 MiB, to nothing: 20 ms after its end under `fast`, 120 ms under `max`, where most of it is given back in the last 30. No start is needed for it, and nothing keeps it |
| Who is ended for want of memory (N6) | with Linux's job limited to 60 MiB, `linuxd` with 137; `ninit` says so and ends. Kept in `test-ninit`, at 40 |
| A machine just too small (N2), `test-ninit`'s image under `max`, 46,094 frames needed | 448 MiB: an arena of 45,766, refused by the kernel. 454: 46,690, past it, and refused by `ninit`, with 45,516 left. 460: 47,607, and Linux runs |
| Linux's first stack | was the library's 8 MiB, which counted 2,048 frames that are never touched against such a machine; it is 512 KiB |
| Speed, `bench-rows --release`, `fast`, three boots each way in turn | fork and exit +0.3 %, fork and exec +0.6 %, a page mapped and touched +0.7 %, a signal +0.5 %, a futex +1.0 %; `getppid`, which no job is asked for, +2 %, a step of the clock |
| Boot | `linuxd` starts within 20 ms of `ninit`; no difference past the spread of 0.4 s |
| The suites through it | `test-shell` with its power-off, `test-init`, `test-btrfs-pressure` under `fast` and `max`, `test-btrfsd` under `max`; AArch64: `test-ninit` under `fast`, TCG |
| `/` on a disk | `test-disk-offline`'s first boot installs it on an empty disk, and its second has it from there. That row fails after that, and `test-install` at its start, under `fast`, **with and without `ninit` alike**: both are `present`'s |

**Not shown:** a fault in `linuxd` itself, where the kernel kills its job for it, as against a kill for memory; a 72 MiB machine, whose
image is another; the TPM rows (NI-d); `netd` beside it.

