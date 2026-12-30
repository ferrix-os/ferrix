# Test and gate run time

The customer's priority one from 2026-09-27: *"we seriously need to bring down
test run time."* This is phase 1's record -- where a landing gate's time goes --
and the cuts it points to. Cut since: the Arm firmware waits (item 4),
the waits on finished guests (item 3, "Cut 2") and the architectures one
after another (item 2, "Cut 3"). Owner: os-98 (was ferrix-90); phase 3,
from 2026-10-01, os-5d.

Targets to argue with (the coordinator's): a standard item gate within 5 min
on a quiet host, each desktop boot within 60 s, CI green within an hour. The
rule: no gate checks less. Where a switch from TCG to KVM loses what TCG
catches, a TCG variant stays in CI.

## Measured, 2026-09-27

On main 11532464, one step at a time in a worktree of its own
(`~/ferrix-logs/gate-time/`: `measure.sh`, `summary.txt`, and a log per step
whose lines `stamp.py` stamped with seconds since the step began). The host
was **not** quiet: the load average at each step's start is given, and the
fleet's other gates ran beside it. So the figures are upper bounds. Their
proportions are what they are for.

**A: a standard item gate after a one-line kernel change** (`touch
src/kernel/core/main.rs`):

| Step | Wall | Load | Where it goes |
|---|---:|---:|---|
| `cargo xtask check` | 193 s | 12 | Clippy, of which 12 cross-target passes (6 whole-kernel), all sequential |
| `build --arch all --release` | 293 s | 14 | Three release kernels, one after another |
| `test-boot --arch x86_64` (TCG) | 37 s | 22 | ~20 s building the debug image, then the guest |
| `test-boot --arch aarch64` | 94 s | 21 | 74 s building, 20 s the guest, 5.3 s of it EDK2's wait |
| `test-boot --arch armv7a` | 58 s | 31 | 40 s building, 17 s the guest, 2.0 s of it U-Boot's countdown |
| `test-boot --arch armv7a --smp 2` | 24 s | 29 | Built already |
| `test-init --arch all` | 129 s | 26 | Three arches, one after another |
| **Total** | **828 s** | | about 14 min |

**B: the same, nothing changed** -- the floor each step pays:

| Step | Wall | Load |
|---|---:|---:|
| `test-boot --arch x86_64`, TCG | 20.5 s | 16 |
| `test-boot --arch x86_64 --accel kvm` | 16.4 s | 16 |
| `test-boot --arch aarch64` | 24.7 s | 17 |
| `test-boot --arch armv7a` | 19.3 s | 16 |
| `build --arch all --release` | 12.5 s | 14 |
| `cargo xtask check` | 154 s | 16 |

A warm x86-64 boot is 4 s faster on KVM than on TCG: the guest is not most of
a boot. `check` with nothing to rebuild still takes two and a half minutes.

**C: gates past the item gate:**

| Step | Wall | Load |
|---|---:|---:|
| `test-shell --arch x86_64` | 31 s | 12 |
| `test-boot --arch x86_64` after it | 12 s | 10 |
| `test-restart --arch x86_64` | 22 s | 9 |
| `test-compositor --arch x86_64` | **> 1,107 s**, stopped for the wind-down after 33 of its boots | 9-15 |
| `cargo xtask coverage --arch x86_64` (TCG, drcov) | about 22 min, 13:59 to 14:21 | 3-24 |

(`test-net` was not measured: it needs `--init`, which the script left out.)

A compositor boot averaged **31.9 s**: 12.6 s from the guest's first serial
line to its last, and **17.9 s** from that last line to the next boot's image.
That gap is the 5 s power-off grace, a 2 s trailing read, the stop and the
next build's cargo invocations. So 56% of test-compositor is not the guest.

## Measured, 2026-09-28: switching the built-in init

On main a0772269, in a worktree and target dir of their own, at load 1.5 to
9 (`~/ferrix-logs/gate-time/tt-cut1/`: `before-summary.txt`,
`switch-builds.txt` and a log per step). The kernel step is cargo's own
"Finished in" for `ferrix-kernel`:

| Build | Kernel step | Load |
|---|---:|---:|
| debug, cold (the crate and every dependency), each arch | 16-18 s | 2-4 |
| debug, init switched, x86_64 (inside test-boot, test-shell, test-vfs) | 1.5-3.3 s | 1.5-5.5 |
| debug, init switched, aarch64 / armv7a (`build`, with and without `--init`) | 1.5-1.9 s / 1.6-2.3 s | 4-9 |
| release, cold, x86_64 | 72 s | 7.5 |
| release, init switched, x86_64 | 69-71 s | 4.5-6 |

A flavour's debug kernel target is 1.2-1.4 GB per arch, 730 MB of it the
kernel's incremental cache.

x86_64, one after another, on a target dir every flavour had been built in:

| Step | Wall | Load |
|---|---:|---:|
| `test-boot` | 12.3 s | 2.0 |
| `test-shell --init` (Alpine's musl busybox) | 45.1 s | 2.0 |
| `test-boot` | 12.4 s | 1.5 |
| `test-vfs --init` (the same) | 15.6 s | 3.3 |

So the gates do not pay what cost 1 below supposed. The image row's gate
(`check`, `build --release`, the four test-boots, test-init) builds only the
kernel with no init and never switches; in the stage 7 and 8 row each
test-shell program and test-vfs is a flavour's first use, which a target
dir per flavour would make a cold build (16-18 s, not 2 s). Keying the dir
by the init's digest had problems of its own: test-net's command list holds
the ports of the host's stub servers, so its digest changes every run and
each run would make a new dir that is never reused; a rebuilt busybox would
start cold; and a digest in `--target-dir` enters `builds.rs`'s build keys,
so test-selfhost's replay would miss whenever the init is an earlier build's
output, whose bytes Ferrix makes differently. The two variants left, dirs
per flavour for `--release` only and the init carried in the image rather
than built into the kernel (a `src/kernel/` change, for the certification
consultant), are sound but not worth it today: neither takes time off a
gate as the gates are.

test-shell's 45 s is not the kernel build (1.5 s). With `--init` it boots
four times: the built-in script, the same shell started by `ferrix.init=`,
`poweroff -f -n` after writing `/data/k7`, and reading it back under
`ferrix.onexit=panic`. Each guest runs about 9.2 s, and the last one's panic
is followed by the 5 s power-off grace before QEMU is stopped (cost 3). The
31 s in C above was test-shell with zinc, which boots twice.

## Where the time goes: the five likely costs

From a read of `tools/common/xtask/src` and `src/kernel/core` (file and line in the survey,
kept in the owner's handover), checked against the timings above:

1. **The kernel crate rebuilds whenever a gate embeds a different init.**
   `FERRIX_INIT`, `FERRIX_INIT_SCRIPT`, `FERRIX_INIT_COMMANDS` and their
   digests are `rerun-if-env-changed` (`src/kernel/build.rs`), and every flavour
   builds into one target dir. **Measured and dropped** (above, *Measured,
   2026-09-28*): in the debug profile, which every test gate boots, the
   rebuild is incremental and costs about 2 s; only a release build pays the whole
   kernel crate again, about 70 s, and no gate switches flavours in release.
   A target dir per flavour would turn each flavour's first build into a
   cold one and win back 2 s only when the same worktree used it again.
   Cut 1 was dropped by the product owner on 2026-09-28. **Closed by
   another route, 2026-10-04 (stage 20):** a test's init is no longer
   compiled in at all. Its program, script and commands go in the image's
   initramfs under `.ferrix/init/` (`init::set_inputs`), so one kernel serves
   every test and `src/kernel/build.rs` reads no `FERRIX_INIT*`. A gate saves
   only the 2 s relink measured above; what it was for is stage 20's
   self-hosted builds, where the plan of the 57-row matrix fell from 66
   kernel builds to 6 (271 builds to 188) and Ferrix no longer writes some
   sixty 125 MB kernel ELFs onto the btrfs volume whose pages it keeps in
   memory.
2. **Every `--arch all` loop is sequential**: `build`, `test-boot`,
   `test-init`, `test-compositor`, `test-audio` and `coverage`. The host has
   24 threads and a boot uses 4. **Cut:** run the three arches' boots at
   once, with output buffered per arch and failures reported per arch.
3. **The power-off grace, 5 s, on every boot whose guest is still running
   when its check returns** (`qemu.rs` `POWER_OFF_GRACE`): every compositor,
   restart, sysfs, audio, display and chrome boot, about 30 per arch in
   test-compositor alone. Add 2 s trailing reads in about 22 compositor
   boots, and settle sleeps of 1.5 to 9 s in jobs, init, auth, sysfs and
   restart. **Cut:** a guest the check is done with is stopped, not waited
   for, and fixed settles become waits on the line they wait for. **Cut**
   by the PO session on 2026-09-28, for the gates below ("Cut 2").
4. **Firmware waits on every Arm boot**: EDK2 5.3 s on aarch64, U-Boot's 2 s
   autoboot on armv7a. **Cut** by ferrix-79 (was ferrix-e4) on 2026-09-27:
   to 0.37 s and 0.18 s (the BACKLOG's done row).
5. **TCG by default everywhere** (`qemu::accelerator`), for reproducibility
   and because CI has no hypervisor. It costs less than expected on a warm
   test-boot (4 s of 20), but more in long guests: chrome's timeouts are
   written for emulation. **Cut:** KVM by default on x86-64 where the host
   has it and nothing checked needs TCG, with CI's TCG boots kept.

Also found, smaller or later:
- **`check` is sequential**: 18 Python gates, five workspaces with target
  dirs of their own, and 12 cross clippies that could be one cargo call with
  several `--target`s.
- **CI**: no job has `timeout-minutes`. Miri is one job of 16 crates one
  after another. The fuzz job spends 30 s on each of 37 targets.
- **The guest's own fixed waits are small**: the boot self-checks sleep
  about 1.5 s in all. The ~6 s of checks on an Arm boot is emulated work.
  test-compositor's boots wait for `hyprix:`, not `FERRIX-BOOT-OK`, so they
  could boot with `ferrix.checks=skip`: the checks are proved by test-boot.

## Cut 2: a finished guest stopped, not waited for (2026-09-28)

xtask only; owner the PO session. Each wait was read for what it protects
(`git log -S` on it) before it was cut; one that protects a check stayed.

- **The power-off grace.** `qemu::finish` gave every guest 5 s to power
  itself off once its hook returned, then asked QEMU to stop. A guest that
  powers off -- `test-boot`, `test-shell`, a hook that types `poweroff` and
  waits for `reboot: Power down` -- is gone in well under a second, so the
  grace cost those nothing; a guest that never powers off paid all of it,
  and every one of `test-compositor`'s 33 boots was ended by SIGTERM after
  the full 5 s. Nothing looked at those 5 s: the transcript ends when the
  hook returns, and `Ended::powered_off` is read only by
  `watch_to_power_off`, whose hook waits for the port to close. A hook now
  says `Watching::stop_when_done()` and QEMU is asked to stop at once --
  still SIGTERM, so a coverage run's drcov table is written as before. Said
  by test-compositor's boots (idle's too), test-restart, test-sysfs and
  test-jobs. Hooks whose guest powers off keep the grace: test-init,
  test-auth, the K7 boots, and test-audio's, whose WAV QEMU's backend is
  still writing.
- **The compositor's trailing 2 s read**, `read_more(|_| false)`, there for
  "whatever else the guest said by now" (1856fd08): now
  `Watching::read_what_was_said`, which reads until the guest has been
  quiet for 0.5 s, 2 s at most. The full 2 s stays where the frame reports
  it lets in are judged, since they come a second or more apart: the
  pointer boot's sweep count, the slide's frame bound, and the cursor
  boot's two reads, which bracket a frame count. The driver-restart boot's
  3 s is now a wait for devmgr's second `was started again and published`,
  which races the compositor's `the card is back` and is what
  `judge_restart` counts, then the same quiet read.
- **30 s waits for answers nothing printed.** Seven boots -- bar, submap,
  taskbar, screenshot, lock, typing and fuzzel -- press SUPER C and SUPER W
  after their pictures
  and wait out `SETTLE`, 30 s, for `hyprctl clients` to answer. Their
  configurations do not bind those keys, and none of them judges the
  answer. `ask_the_sockets` now runs only where the configuration binds
  both to `hyprctl` (a unit test holds the four that do).
- **Settles before the first keystroke**: test-restart and test-sysfs 3 s,
  test-jobs, test-auth and test-init's two boots 1.5 s. Now
  `Watching::wait_for_shell`, which types `echo xtask-shell-$((6 * 7))`
  until a line says `xtask-shell-42`, again every 2 s. A prompt ends no
  line, so the answer is the first thing that shows the shell reads; typed
  early, the line waits in the terminal. Under TCG it came 1.6 s after the
  marker. The 3 s were also for "the drivers to have published": restart
  and sysfs now wait for the kernel's `published` lines they need, which
  come before the marker.
- **test-jobs**: the settle after each `kill %1` is gone; the `jobs` after
  it is typed again every 0.5 s until it says `terminated`. The three before
  a pipeline's kill, Ctrl-Z and Ctrl-C stay: they wait for a job to be
  exec'd and hold the terminal, which nothing on the console says, and the
  shell that could be asked is waiting on that job.
- **test-init**: lazy.service's 1.5 s is now `svc status` asked until its
  `STATUS=` shows, and judged there as before; the grandchild's poll is
  0.5 s apart rather than 1.5 s, for the same 30 s in all.

Measured with `~/ferrix-logs/gate-time/tt2/measure.sh` (the same
`stamp.py`), each step alone, x86_64 under TCG, before on main a0772269 in
a worktree of its own and after on the branch, both warm. The host carried
other sessions' work (a Miri run, Steam's end-to-end): loads as given.

| Step | Before (2 runs) | Load | After (3 or 4 runs) | Load |
|---|---:|---:|---:|---:|
| `test-restart` | 23.2, 24.8 s | 4-12 | 17.0, 15.2, 19.8 s | 2.5-15 |
| `test-sysfs` | 19.4, 27.0 s | 5-15 | 15.2, 13.8, 18.8 s | 3.6-13 |
| `test-jobs` | 26.2, 35.6 s | 4.5-15 | 23.5, 19.6, 25.8 s | 4.3-12 |
| `test-init --arch x86_64` | 19.6, 24.9 s | 3.6-12 | 15.8, 16.7, 15.9 s | 6.2-11 |
| `test-init --arch all`, warm | 55.9 s | 7.3 | 38.6 s | 7.8 |
| `test-auth --arch x86_64` | 47.6, 49.4 s | 3.6-10 | 46.6, 45.6 s (and a boot hang, below) | 6.8-9.3 |
| `test-compositor --arch x86_64` | **900 s**, 33 boots | 5.3 | **512, 549, 616 s** (and two failures, below) | 9-18 |

`test-compositor --arch x86_64` ran to its end for the first time, before
and after. Per boot, the time from the guest's last line to QEMU being
stopped went from 13.2 s to 0.8 s on average (434 s to 27 s over the 33
boots); the guest's own time is 11.2 s either way. What is left of a boot's
15.5 s is the guest and about 4 s of building and starting.

One `test-auth` run hung in the kernel before stage 3, the shape of the
BACKLOG's open row for that hang; nothing this cut changes runs before the
marker. Two full `test-compositor` runs failed in the animation boot at
loads of 20 to 28, with the host saturated by other sessions: once on the
slowest frame (12.3 s, over the 5 s bound) and once on the slide's last
picture, both the shapes the BACKLOG's frame-budget row already records
under load. Run alone, alternating with main, six `--boot animation` runs
at loads of 20 to 36 all passed, three each.

Not cut, since each waits for something checked: fuzzel-user's 5 s and 3 s
(boots of the user's own configuration), idle-user's 3 s linger, the cursor
boot's reads, test-audio's settle and grace. The other gates' hooks
(test-input, test-pty, test-seat, test-display, test-clipboard, test-adb,
test-badapple, test-foot, test-vkgears, test-video, the chrome and bench
boots, `test-compositor --gl`) still take the grace; each can say
`stop_when_done` once it is read for whether its guest powers off, and its
gate is run. The grace's 5 s of an idle guest also ran under drcov; they
checked nothing, but the next coverage re-measure is the one to show
whether they reached a statement nothing else does.

## Cut 3: the architectures at once (2026-09-30)

xtask only; owner os-98. `test-boot`, `test-init` and `test-audio` with
more than one architecture now run one child an architecture, all at once (`tools/common/xtask/src/parallel.rs`): xtask starts
itself again with the same arguments and that one `--arch`, each child's
output goes to `build/<arch>/xtask-<command>.log`, each is said as it ends,
and when the last has ended every log is printed whole, in the
architectures' order, and then each one's verdict; a failure on one hides
none of the others. `FERRIX_ARCHES_IN_TURN=1` keeps the old order.

What the boots wrote in one place is one an architecture now: stage 12's
writable disk, `test-init`'s volumes and the fresh root a test boots are
under `build/<arch>/` (`btrfs_disk`); the read-only images were already
written whole and renamed into place. `run`'s own root, `build/root.img`,
stays where a person's system is. cargo takes its own lock on the target
directory, so the builds queue while the boots overlap.

Measured with `~/ferrix-logs/os98-par-measure.sh` on nazuna, main 70ad8969
against the branch, alternating, each warm, the host carrying other
sessions' work:

| Step | In turn (2 runs) | Load | At once (2 runs) | Load |
|---|---:|---:|---:|---:|
| `test-boot --arch all` | 139.1, 135.9 s | 54-60 | 46.4 s (and one stall, below) | 55 |
| `test-init --arch all` | 181.9, 170.7 s | 52-54 | 86.3, 72.0 s | 34-47 |

`test-compositor` stays in turn. Run at once in the gate (2026-09-30, load
37 to 51) its three suites took 1,200 s where they take about 1,800 s in
turn, but x86-64's failed on the frame budget -- 6.7 s against the 5 s a
frame under emulation is allowed -- while AArch64's and ARMv7-A's passed:
three compositors emulating side by side push a budget the host's load
already decides (its flake row in `docs/BACKLOG.md`) over more often, and a
gate that fails for its neighbours checks less. It can join the others once
its frames are judged in the guest's own time rather than the host's.

The other at-once `test-boot` stopped with both Arm guests silent after
stage 11 for 105 s: nazuna's disk had filled (another session freed 57 GB
at that moment), and QEMU pauses a guest whose disk image cannot grow,
which the stage 12 disk, written by every boot, then had to. The in-turn
`test-init` that failed did so on the semaphore self-check, a row of its
own in `docs/BACKLOG.md`.

## Measured, 2026-10-01: where a verification waits

The customer, 2026-10-01: confirming that a feature works takes too long.
os-5d read the gate logs on nazuna and asked eight sessions what their last
verifications cost (os-79, os-ad, os-c7, os-c8, os-db, os-e8, os-fb and
os-3c). Most of the time is not spent in the guest, whose boot reaches
`FERRIX-BOOT-OK` in 8 to 10 s. It goes to four things around it:

| Cost | Seen | Where |
|---|---|---|
| Waiting for the one gate worktree | 34 of a 40-minute batch of Arm rows waited behind other sessions' gates; 6 ran | `os7c-queue.sh`, `logs/queue/osad-*` |
| Cold builds in a new worktree's target dir | `check` cold about 15 min, warm 3.5 to 4.5 min at load 18-28; each new branch pays it | os-3c, os-db, os-c8 |
| Steps the change does not reach | A docs-only landing runs the whole `check`, 3.5 to 9 min (338 docs-only commits since 2026-09-11); a moved `main` re-runs the whole 5-row cycle, about 7 min, 6 times in one landing | os-db, os-79 |
| Work every boot repeats | `test-compositor` boots about 33 times an architecture and each boot runs the stage 1-12 self-checks, 8 to 10 s, before its scenario: 512-616 s on x86_64, 1,200 s on each Arm (`logs/os98-par-gate/compositor-all.log`) | the gate logs |

Also: a release kernel relinks with fat LTO in 2 to 3 min after a one-line
edit (os-c7); Steam's gates reach sign-in 135 to 155 s into a boot, so each
round of learning one screen costs 5 to 8 min (os-e8); a negative control
re-run because its diff was not logged (os-ad); port scripts that delete
their build dir rebuild git, foot or Mesa from nothing (os-3c, os-c8).
nazuna ran at load 18 to 20 of 24 threads, its disk at 96%.

`check` with a warm target dir, from `os-db-audit-rows/check.log`
(4 min 21 s at load 18-28): cargo's own "Finished" times add to about
150 s and the tests to about 60 s, so about a minute is starting cargo
and the Python audits. The six kernel clippies are 11 to 16 s each, one
after another.

## Phase 3: the plan (os-5d, 2026-10-01)

In the order of the time they take off a verification. A is the gate
host's scripts and touches no code; B and C are xtask, and C2 a kernel
option the checks already have. Each lands as a slice of its own with
before and after from this file's method. The rules above still hold, and
these with them (os-3c, os-ad): a negative control runs in the same build
as its check and shows it fired; a row a change touches runs on every
architecture it builds for; generated docs and coverage are regenerated,
never skipped. C2 and B1's table of paths to rows go to the certification
consultant before they land.

| # | Cut | Takes off | Points |
|---|---|---|---:|
| A1 | **A pool of warm gate slots** (`~/.local/share/ferrix/fleet/gate.sh`): each slot a worktree at a fixed path with a target dir that is kept, a run takes the first free one. Slot 1 is the stage-13 queue's, so `os7c-queue.sh` keeps working | the queue's wait: os-ad's 40 min to about 15 | 3 |
| A2 | **A disk guard**: a run is refused, not started, under 20 GB free; a report of target dirs and worktrees nothing has used for a day, for their owners | gates that fail on a full disk and read as code failures | 1 |
| A3 | **Controls the runner logs**: commit, the diff that ran, the expected text and a FIRED / DID NOT FIRE line | re-runs for evidence that was not kept | 1 |
| A4 | **Builds that are kept**: ports rebuilt only when stale (BACKLOG row, `os-12/ports-autobuild`), and the cost of a cold target dir measured against sccache for a new worktree | 5 to 10 min where a change touches ports or apps; most of a first `check` | 3 |
| B1 | **`xtask gate --since main`**: the changed paths pick the rows of *What a landing runs*, and the rows it chose are printed for the report; `check` skips a workspace the branch does not touch; a docs-only diff runs only the steps that read docs, generated docs still regenerated; after a rebase, only rows whose paths the new commits touched | a docs landing 3.5-9 min to under 1; most of a re-gate | 3 |
| C1 | **`check` at once**: one clippy call with every `--target`, the Python audits beside cargo, a time printed for each step | 154 s to about 70-90 s (to measure) | 2 |
| C2 | **`test-compositor` with `ferrix.checks=skip`**: its boots wait for `hyprix:`; the checks are proved by the gate's `test-boot` | 4 to 5 min an architecture | 1 |
| C3 | **KVM by default on x86-64** (item 5, *Next* below); CI keeps TCG | the long x86 guests: compositor, chrome, steam | 2 |
| C4 | **`--profile iterate`**: release with thin LTO and 16 codegen units, for working on a kernel; gates keep fat LTO | 2-3 min to about 30-45 s a kernel edit | 1 |
| C5 | **A guest saved and resumed at a named point** (QEMU savevm or migrate to file) for gates that boot long, Steam and Chrome first, and `--hold` to keep a guest up after its verdict; a spike first, since the GL devices may refuse migration | a Steam round 8 min to 1-2 | 5 |

A kernel-touching feature, estimated: today 0-34 min waiting, 4-15 min of
`check`, 3-7 min of rows, 10-20 min more with the compositor; after A to C3,
little waiting, about 1.5 min of `check`, 2-4 min of rows, about 5 min of
compositor on x86_64.

### A1-A3 in place (2026-10-01)

`gate.sh run <ref> <tag> <xtask args...>` and `gate.sh control <ref> <tag>
<file> <old> <new> [--all] (--expect TEXT | --expect-line TEXT) -- <xtask
args...>` take the arguments `os7c-queue.sh` takes, and `gate.sh status`
shows the slots, the load and the disk; `gate.sh` alone prints its own
description. A run waits while the load is above 36 and is refused under
20 GB free. Waiting runs are served in the order they queued (a ticket
each in `logs/queue/waiting`, which `status` lists); runs through
`os7c-queue.sh` take slot 1 by its own lock.

The log is `logs/queue/<tag>.log`. Its header has what a reviewer needs to
cite the run: the full commit and tree hashes, the slot and that its
worktree was clean after the checkout (a dirty slot is refused), the UTC
times queued and started, the seconds waited, `uptime`, `rustc -V`, each
QEMU's path and version, and the exact xtask arguments; then `== xtask
output`, the end time and the run's length, a verdict, and `queue: exit N`.
`logs/queue/INDEX` has a line a run (UTC time, tag, full hash, mode,
verdict, log), for the auditor and the consultant, and
`logs/queue/pool-summary` a line a run with the seconds waited and run.

**Verdicts.** `run: PASSED` only when xtask exited 0 and, for `test-boot`,
the output holds `FERRIX-BOOT-OK`. A control's edit is refused when its text
matches nowhere, more than once (unless `--all`), or changes nothing; the
log keeps the matched line numbers and the diff that ran. `--expect TEXT`
ends `control: FIRED (panic): <the line>` only when xtask failed and a line
of its output, never the header, holds both `FERRIX-PANIC` and TEXT.
`--expect-line` drops the panic, for a control whose failure is not a kernel
panic, and then also needs a guest's serial line (`  <seconds> | ...`) in
the output, proof that the build finished and a guest started; it ends
`control: FIRED (line, no panic): <the line>` with a `guest started:` line
above. Anything else is `control: DID NOT FIRE (why)`. The certification
consultant accepts either FIRED line as a control's evidence (os-ad,
2026-10-01). The first version searched the whole log, whose header quotes
TEXT, so any failure read FIRED (finding D1, the same day); fixed before any
control evidence was cited, with these runs on main 204f7214 and ff5e45ef
(`logs/queue/os5d-d1-*.log`), from before the verdict named its mode:

| Run | Edit | Verdict |
|---|---|---|
| fires | the last-message check's comparison turned around | `control: FIRED: 5.55 \| FERRIX-PANIC stage 9 self-check failed: a closed peer's messages were not read back in order` |
| passes | a comment changed | `control: DID NOT FIRE (xtask passed)` |
| nobuild | `compile_error!` carrying the expected text, which the compiler's output quotes four times | `control: DID NOT FIRE (xtask failed with exit 1, but no output line with FERRIX-PANIC holds the expected text)` |
| nochange | old and new the same | `control: REFUSED (the edit changed nothing)` |
| twice | a text that matches more than once | `control: REFUSED (matches more than once; --all not given)` |
| run | `test-boot --arch x86_64 --accel kvm` | `run: PASSED` |

**Slots.** Slot 1 is `os7c-n4` with `target-os7c`, the stage-13 queue's,
whose lock it shares; slot 2 `gate-slot-2` with `target-gate-slot-2`; slot 3
`gate-slot-3` with `target-gate-slot-3`, opened the same afternoon when seven
runs waited for two slots at a load of 7 (113 GB free). `target-gate-slot-2`
held 15 GB after one `check` and one boot, `target-os7c` 31 GB after a day of
stage-13 rows. While free space is under 50 GB a run does not take slot 3,
and once slot 3 is idle `gate.sh` deletes its worktree and target dir by
exact name and says so in `pool-summary`.

First runs, main ac7b1ca0, at load 10 to 17: slot 2's first `check`, from
an empty target dir, 338 s; a warm `check` on the next branch 152 s; a
control through `test-boot --arch x86_64 --accel kvm` 44 s. None waited.

**Deadlock, 2026-10-01 21:15.** A run held to one slot (`GATE_SLOT=3`,
`cs-sshdt`) took a ticket but never waits its turn, and slot 3 is not used
under 50 GB free; holding the oldest ticket, it stopped every run behind it
with all three slots free (20 waiting at 21:28, 43 GB free). The fix, not
installed: such a run's ticket says `(slot N only)` and `head_of_queue`
passes over a live ticket that ends so (eight lines). Until
then, either free space above 50 GB, or end that one run.

The phase's owner keeps the slots. When the pool winds down, the owner
deletes `gate-slot-2` and `gate-slot-3` with their target dirs, by exact
name; slot 1 stays the stage-13 queue's, and its owner keeps or deletes it.

### The Windows host as a gate (2026-10-01, not usable yet)

To take load off nazuna, `check` ran cold on the Windows PC, in fresh
worktrees `win-slot-1` (367047688) and `win-slot-2` (main 020dc9b2). The
compositor's, zinc's and ferrousli's steps run there in WSL's Ubuntu,
whose cargo target dirs are `~/.cache/ferrix/target/<worktree path>`.
Neither run finished:

| Run | Ended | After | Why |
|---|---|---|---|
| win-slot-1 | `compositor: tests`, `rustdoc` for `compositor-anim` | 425 s | `Input/output error (os error 5)` starting the program; the step alone passed afterwards |
| win-slot-2 | `compositor: tests`, two waybar tests | 380 s | `Read-only file system (os error 30)` writing under `/tmp` |

Both were the host, not the code: C: had 0 bytes free. WSL's disk is a
file on C: (`ext4.vhdx`, 366 GB that day, beside Docker's 226 GB) that
grows with every target dir and never shrinks on its own; when it could
not grow, ext4 saw write errors and remounted itself `emergency_ro`.
Recovery: 33 GB of Visual Studio installer leftovers in `%TEMP%` and the
pip and npm caches deleted; Ubuntu stopped; the disk attached bare to
another distribution and `e2fsck -f -n` run on it, which found it clean.
Prepared for the user, not yet confirmed run: deleting the build caches
of 34 worktrees that no longer exist (19 GB), then `diskpart compact
vdisk`.

The steps that did finish, slowest first (win-slot-2, cold): tests
126.9 s, compositor tests 61.7 s, the audits at once 59.2 s (the
architecture document the longest), documentation 33.7 s, doc tests
20.3 s, compositor clippy 15.5 s, host clippy 15.3 s; every other step
under 12 s. Slot 2 on nazuna takes 338 s for the whole of a cold `check`.

Before the Windows host takes gates: a cap on its target dirs, or the
WSL disk moved off C:, and a disk guard as `gate.sh`'s (A2) that refuses
a run with C: under 20 GB; then a cold and a warm `check` measured to
the end. Not done: a retry when WSL fails to start a program, which
would also hide a real failure, so it waits until the disk is ruled out.

## The pool at saturation, 2026-10-14/15 (gate-throughput-1015)

About ten agents queued gates through `gate.sh` overnight. Read from
`logs/queue/pool-summary`, 2026-10-14T22:00:59Z to 2026-10-15T01:00:48Z:
177 runs, each matched to its log (all 177 matched on commit and run length),
whose header gives the tree, the slot, the load and the free space at the
start, and whose output gives the crates compiled. The host was sampled
with `vmstat 5` and `/proc/pressure` for two minutes at 01:03Z. The scripts,
the parsed runs and the sample are in
`~/.local/share/ferrix/logs/gate-throughput-1015/`.

### Where the time goes

| | Runs | Waited | Ran |
|---|---:|---:|---:|
| All | 177 | 283,156 s (78.7 h) | 45,521 s (12.6 h) |
| Median a run | | 1,576 s | 190 s |
| Mean wait, runs ending 22:xx / 23:xx / 00:xx | 57 / 55 / 64 | 929 / 1,842 / 1,983 s | |

86% of a gate was the queue, as on 2026-10-04 (85%). The five slots ran
12.6 of their 15 slot-hours (84% busy), so the queue is set by how much
work there is: an hour of run time cut is an hour or more of waiting cut.

**Per slot.** Slots 1 and 2 are never shed; slots 3 to 5 are shed under
50 GB free.

| Slot | Runs | Ran | Sheds | Cold `check` (900+ crates compiled) |
|---|---:|---:|---:|---:|
| 1 | 47 | 10,102 s | 0 | 0 |
| 2 | 38 | 10,140 s | 0 | 0 |
| 3 | 30 | 8,927 s | 3 | 3 |
| 4 | 32 | 7,993 s | 5 | 3 |
| 5 | 30 | 8,359 s | 2 | 2 |

**Warm is not one thing.** A slot is warm for the tree it last built. The
same command on the tree the slot's previous run had, against a tree new to
the slot (medians, controls left out):

| Command | Same tree | New tree | Cold slot |
|---|---:|---:|---:|
| `check` | 271 s (4) | 332 s (17, warm deps) / 492 s (26, all) | 621 s (8) |
| `test-boot --arch x86_64` | 81 s (13) | 170 s (17) | |
| `test-boot --arch armv7a` | 103 s (7) | 193 s (7) | |
| `test-boot --arch aarch64` | 121 s (3) | 151 s (5) | |
| `test-net --arch x86_64` | 66 s (2) | 156 s (16) | |
| `build --arch all --release` | 201 s (3) | 262 s (5) | |

**The processor, not memory or the disk's speed.** The load at a run's start
had a median of 32 (9 to 43) on 24 threads. A warm `test-boot` on a tree the
slot had already built took 59 to 139 s at load 24 to 36, where a quiet host
takes 12 to 20 s (*Measured, 2026-09-27* and *2026-09-28* above): the load
multiplies a boot by three to seven. In the sample, guest time was 41-77% of
the processor, user 4-54%, idle 0-11%, I/O wait 0-3%; `/proc/pressure/cpu`
some 14-45%, `memory` some 0.00-0.20 (27 GB of swap held, but swapping in
and out near zero), `io` some 4-29% and full 0.4-6% while 15-280 MB/s were
written. A third of the processor went to guests outside the pool: the
Endfield download boot's QEMU at 384% averaged over its 3.8 hours, a second
Endfield guest at 428% (8 processors), a desktop guest at 78%; two `test-net
--smp 4` gate guests ran at 340% each. The load cap counts them all: at
01:12Z the load was 46, so 39 runs waited with slot 3 free.

### Runs no verdict needed

| What | Runs | Ran | Measured on |
|---|---:|---:|---:|
| A tree built again in another slot: rows of one commit queued as separate runs, each taking whichever slot freed | 56 of 151 runs on the 29 trees with more than one run; the 29 trees were built in 94 (tree, slot) pairs, 65 more than one each | about 5,480 s more than in a slot that had the tree (the table above, kind by kind) | the image row as seven runs: `pc2-*` on d4378e691 in all five slots, `vn3-*` and `pm-*` in four, `yt2-*`, `gw2-*`, `ca2-*` in three or four |
| The image row on a change that does not reach the image: only xtask judges or fetch scripts outside `src/`, owed today because `gate-rows` gives every `tools/common/xtask/` path the image row | 10 boots and builds on 5 commits; 2 of them on commits that touch no file the image is built or booted by | 1,176 s; 341 s of it on those 2 | `ca2-*` on 3cc6d1e2d (`claude_code.rs`, and `main.rs`, which also builds the image): five boots and a release build, 623 s; `cd5-boot-kvm` and `nb2-boot-kvm` (`main.rs`, `qemu.rs`); `es-w-boot-x86` on af91b1f87 (`wine.rs` alone) and `po-main-boot-e31` on e31ba0c8e (`frames.rs` alone) |
| Measurement repeats in a saturated pool, where the figure measures the neighbours | 9 (`gw2-meas-*`, `-r2`, `-r3` at three sizes, load 23-35) | 1,331 s | |
| The same tree and arguments passed twice | 1 (`yc-xlat3` after `yc-xlat2`) | 258 s | |
| `check-docs` beside a `check` of the same tree, which runs the same steps | 2 (`cf-docsgen-docs`, `cd5-docs`) | 127 s | |
| A `check` that failed on a Python audit after eight minutes of cargo: the audits run beside the cargo steps and finish in seconds, but `check` reports at its end | 3 | 1,142 s | `vn-check` (device-access allow-list, 506 s), `yt2-check2` (complexity budget, 371 s), `pm-check` (unsafe audit, 265 s) |

Not counted as waste: the 38 controls (8,842 s), each a different edit; and
the other 25 failed runs, which found something. All failed runs together
ran 9,894 s, 22% of the night. One failure was the pool's own: `pc2-check3`
stopped on the incremental ICE (`docs/BACKLOG.md`, 2026-10-15) and its rerun
`pc2-check4` took 1,007 s.

### The shed line thrashes

There were ten sheds between 22:21 and 00:45 (slot 3 three times, slot 4
five, slot 5 twice), 43 more from 18:00 to 22:00, and 210 in the file.
**Each of the ten was followed by a run in the same slot within 2 to 210 s,
eight of them within 50 s**, and that run built from nothing. Shedding a
slot gives back 20-27 GB, which lifts free space over 50 GB at once, so the
next pass of the wait loop takes the empty slot again. The disk gained
nothing it kept, and paid for it in builds: 8 cold `check`s at 621 s against
332 s warm, **2,677 s**, and about 250 GB written to re-warm (ten slots of
about 25 GB) while I/O pressure was 13-29%. The first boots in a re-warmed
slot were not measurably slower than new-tree boots in a warm one at
tonight's load, so the cost is in `check`.

The line sits where the disk is. Free space at a run's start had a median of
58 GB (20 to 94). The kept slots are large: `target-os7c` and
`target-gate-slot-2` hold 52 GB each, 14 GB of slot 2's in rustc's
incremental caches (`debug/incremental`), 9.6 GB in `apps/`; slot 3 held
24 GB 50 minutes after it was made again. Five slots grown to that size do
not fit beside tonight's 66 GB free. A policy that does not thrash needs a
gap between the line where a slot is given back and the line where it is
made again, at least what a cold slot grows to:

- **Make room before giving a slot back:** under the line, an idle slot's
  incremental caches go first (any slot, 1 and 2 too). They only cost the
  next build of a changed crate its incremental reuse, and the slot stays
  warm. A slot above 2 is deleted only if free space is still under the
  line afterwards.
- **Shed under 35 GB, make again at 65** (`GATE_SHED_GB`, `GATE_OPEN_GB`).
  35 GB keeps 15 GB above the refusal at 20 for the warm runs in flight. A
  slot with no target dir is made again only at 65 GB, the line plus the
  25-30 GB it grows to, so a slot given back stays given back until the
  disk can hold it. Tonight, 18 of 177 runs started under 35 GB free (22:00
  to 22:14 and 23:19); the rest started with 35 GB or more, where only the
  incremental trim would have run.

A pool that keeps fewer slots warm, rather than five slots of which three
come and go, is the other answer, and the right one if the disk stays at
97%. Free space on `/` is the customer's (morning questions).

### Cuts, ranked by run time saved on these 177 runs

| # | Cut | Removes | Saved, measured on | Where |
|---|---|---|---:|---|
| T1 | **One tree, one slot.** Each slot remembers the tree it last checked out. A waiting run whose tree a free slot last built takes that slot out of turn, and the head of the queue prefers it. The rows of one commit queued together then run one after another in the slot that built it. Later, in xtask: `gate-rows --since main --run`, the owed rows as one invocation in one slot, one checkout and one build per architecture. | the same tree built again in another slot | up to **5,480 s (1.5 h, 12%)**, the 56 runs above; the slot memory alone about half to three quarters of that, since a commit's queued rows still start in the first two slots that free. At 00:57Z `h6-*` queued 24 runs on one commit at once | `gate.sh` (`gate.sh.proposed`); xtask for `--run` |
| T2 | **No shed thrash**: incremental caches first, shed under 35 GB, made again only at 65 | cold `check`s in re-made slots; ~250 GB of writes a night | **2,677 s (0.7 h)**, the 8 cold checks; and slots that stay warm | `gate.sh` (`gate.sh.proposed`) |
| T3 | **Runs no verdict needs**: measure in a quiet window or with `GATE_SLOT` when the pool is idle, not at load 23-35; a passed tree is not run again; `check` already runs what `check-docs` does | measurements of the neighbours, repeats | **1,716 s (0.5 h)**: `gw2-meas-*` 1,331 s, `yc-xlat3` 258 s, `cf-docsgen-docs` and `cd5-docs` 127 s | the agents' briefs; the product owner declines them |
| T4 | **Audits first**: `check` runs the audits (seconds, no build) before the cargo steps, and stops when one fails; or the agent runs `cargo xtask check-docs`, which runs them, before it queues `check` | eight minutes of cargo before an audit's verdict | **about 1,050 s (0.3 h)**, `vn-check`, `yt2-check2`, `pm-check` | `check.rs` |
| T5 | **`gate-rows` narrower for xtask judges**: a change only to a test's judge (`claude_code.rs`, `wine.rs`, `frames.rs`, `netboot.rs`) or a fetch script owes `check` and its own test, not the five boots and the release build; the files that build, start or read every image (`main.rs`, `qemu.rs`, `cargo.rs`, `paths.rs`, `parallel.rs`, `initramfs.rs`, `builds.rs`) keep the image row | image rows the change does not reach | **341 s** on the 2 commits that touched only judges; up to 1,176 s if `main.rs`'s command table were told apart from its image build, which a path rule cannot do | `gate_rows.rs` and *What a landing runs*; it narrows a gate, so the certification consultant first |
| T6 | **Priority for runs that block a landing** (`GATE_PRIORITY=1`): served before the others, first come first served among themselves | no run time; a landing's wait. `po-main-boot-e31`, the boot of `main` after a landing, waited 1,182 s for 151 s of running | latency | `gate.sh` (`gate.sh.proposed`) |
| T7 | **A load-aware pool**, to measure: guests outside the pool used a third of the processor, the load cap then held 39 runs with a slot free, and a boot ran three to seven times slower than on a quiet host. Measure each slot count's runs an hour at a known load before choosing one; an Endfield guest is the customer's, not the pool's to stop | | not measured | `gate.sh` |
| T8 | **`CARGO_INCREMENTAL=0` in the slots**, to measure: 14 GB a big slot and the ICE of `pc2-check3` against a slower rebuild of a changed crate | | not measured | `gate.sh` |

T1 to T5 together take about 11,260 s, 3.1 of the night's 12.6 run-hours
(25%). With the slots 84% busy, the queue shortens by about as much.

**`gate.sh.proposed`** (`~/.local/share/ferrix/fleet/`, not installed; the
coordinator decides, and installs it with `mv` once no run is waiting,
*Changing the pool* in the product-owner skill) carries T1, T2 and T6. It
keeps every verdict, log and line format the same; a run taken out of turn,
and one with priority, says so in its log's `queued` line.

## Caching and assembly: the baseline, 2026-10-15 (bs-b)

The customer's target (2026-10-15): with warm caches, a rebuild after a
small edit, through to a bootable test image, and `cargo xtask check`, in a
minute or less, and the gold case in seconds. This is the half of that work
that is caching and assembly (branches `bs-b-*`); the compile itself (the
kernel crate, profiles, the linker) is `bs-a-*`'s. Measured in a worktree of
`main` 4605abd72 with a target directory of its own, at a load of 27 to 41 on
24 threads (the pool was full and an Endfield guest was writing to the
disk), so the figures are a loaded host's; the logs and the scripts are in
`~/ferrix-logs/bs-b/`.

### A warm `build --arch x86_64`, and what happens after cargo

| Run | Total | Natives (18 cargo calls) | Kernel compile | Image written |
|---|---:|---:|---:|---:|
| Cold, new target dir (components cloned) | 107 s | | | |
| No-op | 33.0 s | 3.4 s | 0.3 s | **28.8 s** |
| One string in `src/kernel/core/main.rs` changed | 125.1 s | 6.3 s | 53.4 s | **65.1 s** |
| `test-boot --arch x86_64`, no-op, to `FERRIX-BOOT-OK` | 75.1 s | 3.9 s | | **22.6 s**, then 1.5 s copying the writable btrfs disk, then a 46 s boot |

**The image write is the largest cost a warm build has.** `fat.rs` builds
the 512 MiB FAT image in memory and writes it with one `write` of 536,870,912
bytes into a truncated file (`strace`: the one call took 32 s of a 33 s
no-op). 173 MiB of it are data (the 145 MB debug kernel ELF, the 29 MB
initramfs, the loader); the rest are zeros, written out as zeros. On a host
whose disk is busy the kernel throttles the writer to the disk's pace, so a
build that changed nothing waits half a minute for 512 MiB of writeback, and
every image a gate writes pays the same.

**What an edit changes in the image.** Compared in 4 KiB blocks, the image
after the one-string kernel edit above differs from the one before in **4
blocks (16 KiB)** of 131,072; in 64 KiB blocks, 3. Of the 512 MiB, 173 MiB
are not zero. So writing only the blocks that differ from the file already
there turns 512 MiB of writes into kilobytes, and a no-op into none, with
the file afterwards byte for byte the image a fresh build writes.

The natives: each of the 18 programs is one `cargo build` call, about 0.2 s
each when nothing changed (3.4-6.3 s at this load). The test disks
(`test-disk.img`, `btrfs-test.img`, the blank btrfs images) are already
rewritten only when missing or of another version.

### A new worktree or gate slot, cold

A cold `build --arch x86_64` took 107 s here and left 2.6 GB of target
directory. A cold `check` takes 621 s in the pool against 271 s warm on the
same tree (*The pool at saturation* above). A gate slot's target directory
(slot 2, 52 GB) is mostly `debug/` (20 GB: the host workspace, 14 GB of it
rustc's incremental caches), `apps/` (9.6 GB), the three kernel targets (14
GB), `mitigations-off/` (3.6 GB), `check-compositor/` (3.8 GB) and
`xtask-native-test/` (1.6 GB). Nothing is shared between slots or worktrees:
the same commit built in two slots compiles twice, and a slot shed and made
again (eight times on 2026-10-14/15) compiles everything again.

### `check`: what runs in turn, and what an unchanged input runs anyway

From the 119 passed `check` runs in the pool's logs of the last three days,
grouped by how many crates each compiled (a warm slot on the same tree
compiles fewer than 60):

| Step (median s) | < 60 crates (31 runs) | 60-400 (56) | 400 or more (32) |
|---|---:|---:|---:|
| `check` in all | 152 | 304 | 529 |
| the workspaces of their own, beside (`check-side`) | **110** | **273** | **537** |
| of them: compositor tests | 39 | 46 | 94 |
| main workspace: tests | 46 | 71 | 150 |
| main workspace: documentation | 4 | 43 | 134 |
| kernel clippy, both settings | 10 | 29 | 58 |
| the audits, at once (critical: the architecture document) | 31 | 34 | 53 |

* **The side workspaces are the critical path**, and they run one after
  another: loom, compositor, init, auth, pkg, installer, media, adbd, nvos
  and every app, each in its own target directory. Run side by side, their
  time is their longest (the compositor's tests), not their sum.
* **Every step runs whatever changed.** A change to the kernel alone still
  runs the compositor's tests, every app's clippy and tests, the
  architecture document and the Ferrocene type check of crates it did not
  touch. A step whose inputs are unchanged since a passed run gives the
  same verdict; skipping it needs those inputs written down exactly (the
  sources, path dependencies, `Cargo.lock`, toolchain, flags, environment,
  and the files its tests read while they run), which is what a cache keyed
  on them has to prove.
* **xtask's own tests: 148 of the 208 s of `tests`** in `es-check-land2`
  (05:02Z): `native::tests::every_program_builds_and_passes_the_check_on_every_architecture`
  builds all 18 native programs for three architectures, 54 cargo calls in
  turn, into `xtask-native-test/` (the only "has been running for over 60
  seconds" in the pool's recent logs, five times).

### What a loop in seconds needs, and what stands in its way

| Cost today (warm, one-file edit) | What removes it | Who |
|---|---|---|
| Image: 22-65 s writing 512 MiB | write only the blocks that differ (kilobytes for a kernel edit), proven equal to a fresh write | bs-b, first |
| Natives: 18 cargo no-op calls, 3-6 s | one call, or skip them when their inputs' digest is unchanged | bs-b |
| Kernel: one rustc, 53 s at load 34 (debug) | the crate split, the linker | bs-a |
| The kernel ELF is 145 MB (debug info) and is written, read and copied whole | a stripped copy in the image with the full ELF beside it (`--strip-kernel` exists, opt-in) | bs-a / bs-b |
| `check`: every step on every run | steps keyed by the digest of their inputs; side workspaces at once | bs-b |
| New worktree or slot: everything compiled again | a compiler cache shared across target directories, same tree one slot (T1), no shed thrash (T2) | bs-b, gate.sh by the coordinator |
| The boot: 23-46 s for `test-boot`'s stages 1-12 at this load | not caching: a boot is the test | |

### Cut B1: the image's changed blocks only (bs-b-image)

`fat.rs` hands the image to `image_file::write`, which reads the file already
there in 64 KiB blocks, compares, and writes only the blocks that differ; a
new file is made sparse, its zero blocks never written. The image line says
how much was written (`; 192 KiB written`). Same worktree, target directory
and load (31-36) as the baseline:

| Run | Before | After | Image written |
|---|---:|---:|---:|
| No-op `build --arch x86_64` | 33.0 s | **5.2 s** | 0 KiB |
| One string in `src/kernel/core/main.rs` | 125.1 s | **30.3 s** (25.5 s of it the kernel) | 192 KiB |
| No image there yet | | 7.8 s | 177,280 KiB, the 173 MiB of data |

**The same file as a fresh write.** After the kernel edit, the patched image
was moved aside and the same tree built again with no image there, so it
was written fresh: both hash to `d016d739f437...`, byte for byte one file.
The unit tests in `image_file.rs` hold the cases a patch can get wrong (a
block that changed, data where the new image has zeros, a file longer or
shorter than the image, and a block a guest wrote into the image since the
last build); with the comparison made to say every block is the same, four
of the six fail.

### Cut B2: `check`'s units by their inputs (bs-b-stepcache)

`FERRIX_STEP_CACHE=on` makes each of `check`'s workspaces of their own --
the compositor's, init's, auth's, pkg's, the installer's, media's, adbd's,
nvos's and every app's -- a unit that is skipped when a run that passed read
exactly the inputs it would read now (`tools/common/xtask/src/step_cache.rs`
says how, `docs/certification/TOOLS.md` says what it shall and shall not
do). On a miss the unit runs under `strace -ff -ttt` as `cargo xtask
check-unit`; when it passes, the record keeps the contents of every file it
read or looked up, every directory it listed, every other path it looked up
and every program it ran, with xtask's digest, the environment, the
toolchains, the kernel release, the processor and the render devices. A unit
that talks to a process the trace does not see (a network socket, a Unix
socket it did not bind), reads a temporary file it had not made fresh, or
reads another step's outputs is run and not recorded. The log says `ran,
recorded`, `ran, not recorded: <why>` or `cached pass from <time> on
<commit>, <target directory>` for each unit, and counts both. loom (the
kernel's orderings) and every step of the main workspace stay uncached: they
read the certified item (the certification consultant, ledger lines 1447,
1461, 1494 and 1508).

**It is off unless asked for**, and release runs and the baseline keep it
off: a gate turns it on only once its end-to-end control has fired through
`gate.sh`'s host-side control mode (proposed with the pool's T1/T2,
`~/.local/share/ferrix/fleet/gate.sh.proposed-bsb`).

`cargo xtask check-side` in one worktree and target directory, at a load of
about 20 to 30:

| Run | Wall |
|---|---:|
| Warm, unchanged tree, no cache | 65.8 s |
| First run with the cache, recording all 25 units | 223.2 s (load 36-48) |
| Warm, unchanged tree, every unit a cached pass | **7.9 s** |

**The compositor runs with no system bus.** Its GPU tests start
`virgl_test_server --use-egl-surfaceless`, which asked the system D-Bus
something; a host daemon answers from state no record holds, so a unit that
talks to it is not recorded (the consultant, ledger 1508). `check` now sets
`DBUS_SYSTEM_BUS_ADDRESS` to an address with nothing at it for the
compositor's steps, cached or not; its 1,040 tests pass so.

**In the gate, and the control that lets gates use it (2026-10-15).** Through
the installed `gate.sh` (which carries T1/T2 and the host-side control mode),
in slot 2 with `GATE_STEP_CACHE=on`, on e6365c59e: `check-side` recording all
25 units 126 s (`bsb-e2e2-warm`), then every unit a cached pass in 10 s
(`bsb-e2e2-hit`). The end-to-end controls, `gate.sh control --expect-host`:
a same-size edit of `src/lib/init/restart/src/lib.rs` (`Exit` to `Exot`), a
file init's unit only looks up on a warm build, **FIRED** (`bsb-e2e2-ctl-same`:
the compositor a cached pass, init missed, ran and failed with E0425); a
broken assertion in hyprix's `plane.rs` **FIRED** (`bsb-e2e2-ctl-test`: the
compositor missed, ran, and its test failed). With the edits undone, every
unit was a cached pass again (`bsb-e2e2-after`, 8 s). The first attempt found
that `gate.sh`'s `FERRIX_GATE_TAG`, a new name every run, was in the
environment's digest, so no record held from one gate run to the next; it
and gate.sh's `GATE_*` settings are left out now (nothing in the tree reads
them; the tag stays in the record as its origin). Gates may turn the cache
on from here (the certification consultant's conditions, ledger lines 1447,
1461, 1494, 1508, 1516); release runs and the baseline keep it off.

**Controls.** A broken assertion in hyprix's `plane.rs` after a cached pass:
the compositor's unit missed, ran, and failed the run. A same-size edit of
`src/lib/init/restart/src/lib.rs` (a type renamed to a name of its length),
a file init's unit only looks up on a warm build: init missed, ran, and
failed the run with the compile error; with the file restored, every
recorded unit was a cached pass again. Each of the cache's 15 checks
sabotaged in turn fails the unit tests that hold it.

### Cut B3: xtask's native-program test, the architectures at once (bs-b-natives)

`native::tests::every_program_builds_and_passes_the_check_on_every_architecture`
built the 18 native programs for three architectures as 54 cargo calls one
after another (148 s of `tests`' 208 s in a gate slot on a tree new to it,
`es-check-land2`). It now makes one call per program naming the three
kernel targets, which cargo compiles side by side, as `build --arch all`
does (`cargo::build_ahead`), and checks each ELF as before. With the test's
target directory emptied, alternating in one worktree:

| Run | Before | After |
|---|---:|---:|
| 1 (load 36 / 33) | 34.8 s | 13.2 s |
| 2 (load 31 / 31) | 43.2 s | 17.0 s |
| Warm, nothing changed | 6.7 s | 2.8 s |

### The main workspace: the plan (bs-b, design, 2026-10-15)

With the side workspaces cached, `check`'s critical path is its main
workspace, whose steps run one after another. From the gate's logs of
2026-10-15 (`bsb-sc8-check-hit`, slot 2, same tree; `bsb-gt-check`, a tree
new to slot 1 by one commit; `bsb-sc8-check`, new by several):

| Step | Same tree | One commit | Several |
|---|---:|---:|---:|
| formatting, terminal font, btrfs allocation, crate layering | 10.6 s | 7 s | 13 s |
| clippy (host) | 1.1 s | 8.5 s | 19.4 s |
| tests: build | 0.7 s | 11.5 s | |
| tests: the ~90 test binaries, one after another | 49 s | 33 s | 68 s |
| doc tests | 4.6 s | 3.6 s | 4.9 s |
| documentation | 0.2 s | 4.3 s | 317.7 s |
| clippy, cross-target (kernel both settings, loaders, natives) | ~2 s | ~8 s | 44 s |
| beside: the audits (the architecture document 26-41 s) | 39 s | 26 s | 41 s |

Of the tests' running time, `ferrix-btrfs-write` takes 17-20 s, `ferrix-btrfs`
7-13 s, xtask 3-9 s and `ferrix-qr` 1-2 s; the other ~85 binaries are under
a second each, about 10 s together with their start-up. **cargo 1.97 lets two
`cargo test` runs in one target directory overlap** (its build lock is not
held while test binaries run): the two btrfs crates' tests took 30.3 s one
after the other and 17.6 s side by side.

**P1, side by side (no cached result; the same build, binaries and checks).**
`cargo test --workspace` runs with a test runner (`target.'cfg(all())'.runner`,
`cargo xtask test-runner`) that starts each test binary in the background with
exactly the program, arguments, environment and directory cargo gives it,
and returns. While the binaries run, at most a few at once, `check` goes on
with the doc tests, the documentation and the cross-target clippies, which
build under cargo's lock; then it waits for every binary, prints each one's
output whole in the order cargo started them, and fails if any failed (every
binary runs to its end, where cargo stopped at the first failing one).
Expected: the tests' 33-68 s overlap the 10-360 s of what follows them, and
the binaries' own time falls to about the longest one's (`ferrix-btrfs-write`,
20 s).

**P2, a test binary's run keyed by its inputs (needs its own design review:
the item crates' tests are item evidence).** A test binary is a file whose
bytes are all of its compiled code; an edit that does not reach it leaves it
byte for byte the same. Each binary's run would be a step-cache unit: the
binary's SHA-256, the runtime inputs strace records as for the side
workspaces, the environment and the host. A kernel edit, which no host test
binary links, would then run no test binary at all; an edit to one library,
only the binaries that link it.

**P3, the cross-target clippies and the audits as units (needs its own
design review).** The kernel's clippy in both settings (8-25 s on a new
tree) and the audits beside (26-41 s) read the item; both could be units of
the step cache on the same rules.

What stays: the formatting, layering and font checks (10 s, seconds each),
and on a tree new to its slot the documentation's and clippy's rebuild of
what changed, which is cargo's.

### Cut B4: the test binaries side by side (P1, bs-b-mainpar)

`check` gives cargo `xtask test-runner` as the tests' runner
(`tools/common/xtask/src/test_runs.rs`): each binary starts in the background
with cargo's program, arguments, environment and directory, **6 at once**,
and `check` goes on with the doc tests, the documentation and the
cross-target clippies, then waits for every binary and prints each one's
output whole with its path, exit status and time, and a count of binaries
run, passed and failed. It fails closed: a binary that failed, died of a
signal, could not start or never reported, one whose binary or
`CARGO_BIN_EXE_*` files changed while it ran (their SHA-256 at its start and
end), a "Running" line of cargo's without its record or the other way
round, and no binary at all, each fail `check`; a binary whose `check` is
gone is killed. `FERRIX_TESTS_IN_TURN=1` runs them as cargo does, for
diagnosing a test; release runs and the reference configuration's baseline
run them side by side too, since the gate's rows on one hash gave the same
results both ways (`bsb-mp-check` and `bsb-mp-check-turn` on 3ff35caae: 183
binaries, 5,242 tests passed, each binary's result the same), the
certification consultant's design and code reviews, ledger lines 1594 and
1619. The controls through `gate.sh`'s host-side mode fired: a broken test in
an item crate (`bsb-mp-ctl-item`, `ferrix-sync`), five failing binaries all
reported (`bsb-mp-ctl-two`), and binaries that never report
(`bsb-mp-ctl-silent`).

One worktree at a load of about 11-14, warm:

| Run | In turn | Side by side |
|---|---:|---:|
| `cargo xtask host-test` | 33.4 s, 30.4 s | 28.6 s, 18.5 s |
| `cargo xtask check`, unchanged tree, step cache on | 44.0 s | **30.4 s** |

The 84 test binaries' results (passed, failed, ignored, per binary) were the
same both ways.

### Cut B5: the test binaries outside the item, cached (P2, bs-b2-p2)

With `FERRIX_STEP_CACHE=on`, each host test binary of a package the item
does not link is a unit of the step cache (`tools/common/xtask/src/test_cache.rs`):
`check` writes the cache's plan into the test runs' directory before cargo
starts, and `test-wait` keys each such binary's run on the binary's SHA-256,
its arguments, its directory, the `CARGO_BIN_EXE_*` programs it is given (by
digest), its environment, the host and what `strace` saw it read; a record of
a pass on the same key and inputs stands for the run, its line saying
`cached pass <origin>`. On a miss it runs traced and is recorded when it
passes. **Never cached**, each saying why in its line (`ran (never cached:
<why>)`): a package under a path of the item (the kernel, the loader, the item
and core crates of `certification-item.json` and its allow-list) and every
package one of them links, through dependencies or build dependencies on any
target -- which takes in the libraries the kernel links that the
classification does not name yet (F-76); a package any of whose files says
`Verifies:` a requirement (host tests outside the item that are item evidence:
ferrix-native's verifies L.device.24, xtask's carry 28 tags); a package whose
manifest the reader does not take whole, or that names a dependency the
workspace's `[workspace.dependencies]` renames; one depending on a crate that
draws new inputs each run (`proptest`, `quickcheck`, `rand` and the like) or
seeding its tests from entropy or the clock (none outside the item); one an
open flake row names, unless the row is a false fail and the package is listed
with it (both lists empty today; **a new flake row on a cacheable package's
host test adds the package to one of the two lists in the same commit**); a
binary whose package cargo does not name, or names at another place than the
plan. And nothing at all is cached when a `Cargo.toml` under the item's paths
is no workspace member, a package the item links is none, or `Cargo.lock`
holds a randomizing crate (it holds none), since each could cut what the
closure sees. The certification consultant's design review, ledger line 1594
(P2.1-P2.5), and code review, line 1650.

**The residual accepted for these binaries:** a cached pass repeats one sample
of thread scheduling and of std's per-process hash seed, the sample of the run
that passed; it is never item evidence, which is why every package carrying a
`Verifies:` tag or linked by the item runs every time.

Of the workspace's 75 host packages, 24 are cacheable today (25 of the 80 test
binaries): the ring-3 drivers' and protocols' libraries (adb, argon2, the
virtio drivers, usb, nvme, svc, pkg, restart, ...). A passed traced run that
could not be recorded keeps its unit untraced for a day (`unrecordable`), since
tracing made xtask's tests (before their tags kept them out) 3-8 s untraced
into 15-34 s traced, on the tests' critical path; an untraced run is a run as
with the cache off, and never gives a cached pass.

One worktree, warm, unchanged tree, alternating (load 19-34):

| Run | `check` | test binaries after cargo returned | binaries run |
|---|---:|---:|---:|
| cache off (P1 only) | 104.1 s, 115.7 s | 22.4 s, 14.7 s | 80 |
| cache on, every record standing | **45.2 s, 47.4 s** | 18.1 s, 16.9 s | 54 (26 cached passes, xtask and ferrix-native among them before the review's fixes) |
| the same after them (`p2-hit4`) | | 16.1 s | 55 (25 cached passes) |
| cache on, recording (first run after an xtask change) | 408.7 s | 22.1 s | 80 |

(The whole `check` falls mostly by the side workspaces' cache, Cut B2.) **What
P2 itself saves is small:** the 26 cached binaries ran 2.9 s of the 55.1 s the
80 binaries ran in all (`p2-offB`), and the tests' wall time is set by the item's
`ferrix-btrfs-write` (18-23 s), which always runs. P2 removes work, not the
critical path; what remains on it is the item's tests and the audits beside
(*P3*).

**Controls.** Unit tests hold the key (binary, programs, arguments, directory:
each changed is a miss), the closure over what the item links, the plan's
package and place, the manifest reader failing closed, a keyed unit reading
its keyed files only, the not-traced memo, the `Verifies:` tags, the
workspace's renames, an item not held whole, a randomizing crate in the lock,
and no unit reading the item before P3; each of 17 sabotages of those checks
fails a test (`~/ferrix-logs/bs-b2/sabotage/`).

### Cut B6: the audits as units keyed on the whole item (P3a, bs-b2-p3)

With `FERRIX_STEP_CACHE=on`, each of `check`'s audits beside the main
workspace is a unit of the step cache, `audit:<name>`: on a miss it runs as
`cargo xtask check-audit` under `strace` (Python writing no byte-code), and
when it passes the record keeps what it read **and the digest of every file
under the item's paths** (the kernel, the loader, the item and core crates,
the allow-list's), `tools/common/data/`, `docs/sysml/`, `tools/common/check/`
and `tools/common/gen/` (`step_cache::item_digest`), whatever the trace saw: a
hit needs the whole item unchanged, so the units save the audits on an edit
outside it, and never on one inside. They are the only units that may read the
item (`step_cache::item_keyed`, the one place `reads_item` is set; a test holds
it). This amends ruling (b) of ledger line 1447 for these analyses alone,
which are deterministic, so a hit repeats its origin's evidence (the
certification consultant, ledger line 1594, P3.1-P3.6).

The units, one by one: assembly allow-list, device-access allow-list, unsafe
audit, panic audit, certification item boundary, complexity budget, fallible
allocation, safety requirements, traceability (`--check`, its self-test
inside the unit), coverage residual, architecture document (the model's tests
and `gen-arch-doc.py --check`), roadmap index and links, wayland protocol
tables, xkb keymap and tables, init's system call tables, font, panic
catalog. **Left uncached**, each saying why: line endings (it looks at every
file of the tree, among them what the test binaries running beside it write
under `build/`, so it missed on every run, and tracing made its 1.6 s 30 s)
and the SOUP register (it runs cargo, which reads the target directory's
outputs: never recorded). The wayland and xkb generators now format through
rustfmt's standard input instead of a temporary module in the generated
directory, a write into the tree no unit may make (and one the line-endings
walk could trip over: it did, once, `p3-rec1`); their `--check` and a
regeneration give the committed files byte for byte, and a stale file still
fails.

One worktree, warm, unchanged tree (load 22-45):

| Run | the audits, at once | `check` |
|---|---:|---:|
| cache off (`p3-off4`) | 76.4 s (the architecture document; traceability and the item boundary 14 s each) | 89.5 s |
| cache on, recording (`p3-rec4`) | 36.9 s | 90.1 s |
| cache on, every record standing (`p3-hit4`, `p3-hit5`) | **2.0 s, 2.3 s** | **39.9 s, 39.9 s** |

With the audits at 2 s, `check`'s critical path on an unchanged tree is the
test binaries (the item's `ferrix-btrfs-write`, 18-28 s at this load, always
run) and the side workspaces' hit checks beside (35-37 s here, most of it
re-hashing their recorded inputs).

**Controls.** Unit tests: the item digest changes with an item file's bytes, a
new or renamed file in the item, the classification, the model, an audit's or
a generator's script, and not with a file outside them or Python's byte-code;
an unreadable root fails it; a record keyed on one digest misses on another;
only `item_keyed` sets `reads_item`, keying on the digest in the same
expression. Each of 5 sabotages fails a test (`~/ferrix-logs/bs-b2/sabotage/p3.log`).

## The compile: the baseline, 2026-10-15 (bs-a)

The other half of the customer's target above: what a warm rebuild spends
in rustc after a one-line edit in the kernel (branches `bs-a-*`). Measured
on `main` 4605abd72 in a worktree and target directory of its own, at
`nice 10`, loads 13 to 46 on 24 threads. Wall times on nazuna swing by a
factor of three with the other sessions' load and disk writeback, so each
comparison below alternates its two sides edit by edit and also gives the
processor time (`user`) and the bytes written (`/usr/bin/time %O`), which
the load does not move. The edit is `~/ferrix-logs/bs-a/scripts/edit.sh`:
a new `let _ = core::hint::black_box(N_u32);` in `sys_eventfd`
(`src/kernel/extensions/personality/linux/syscall/eventfd.rs`, load ring), clean for rustfmt and
clippy; logs and scripts in `~/ferrix-logs/bs-a/`.

### Where an edit's compile goes (x86-64, debug)

| Kernel rustc | Wall | What |
|---|---:|---|
| cold (`-Z time-passes`, load 40) | 48.4 s | type check 4.5, borrow check 7.8, monomorphization 4.0, codegen 17.1, crate-local ThinLTO 16.2 |
| after the edit (load 40) | 23.9 s | **persisting the incremental dep graph 19.8 s** (178 MB `dep-graph.bin` and 100 MB query cache: the crate is 237k lines), ThinLTO 4.1, codegen 0.8, link 0.35 |
| after the edit, processor time | | 26 CPU-s, 476 MB written; ThinLTO is about 17 CPU-s of it |

* **The kernel is one crate**: whatever file changes, rustc re-hashes,
  re-checks what depends on it and writes the whole crate's incremental
  state again (280 MB). That part grows with the crate, not with the edit.
* **rustc runs ThinLTO inside the crate** in the dev profile (opt-level 1,
  incremental, 256 codegen units): about 17 of an edit's 26 CPU-s.
* **The debug kernel's ELF is 148 MB, 137 MB of it DWARF** (`.debug_info`
  57, `.debug_str` 34, `.debug_loc` 29); objects, ELF and image carry it.
  aarch64 146 MB, armv7a 182 MB.
* The link is 0.35 s (rust-lld); the host crates link with rust-lld too
  (the default for x86_64-unknown-linux-gnu since Rust 1.90). No linker
  change is owed.

`check` after the edit, 118 s at load 35-39 (warm): its compile steps are
the **kernel clippy**, 38 s, six passes (three targets, mitigations on and
off) of 6.3 CPU-s each, 4.5 s of which is clippy's lint pass over the whole
crate and 2.4 s the dep graph again; and **the Ferrocene type check**, 18 s
for three targets (105 s the first time after a cold build). The rest is not
compiling: the host tests' run time, 45 s (`ferrix-btrfs-write` 20 s, xtask
14 s, `ferrix-btrfs` 6 s), and, beside them, the audits (29 s) and the side
workspaces (114 s, the compositor's tests 39 s; bs-b's section above). A
warm `check` after a kernel edit spends about 300 CPU-s in all.

### What a compile in seconds needs

| Cost (one kernel edit) | What removes it | State |
|---|---|---|
| DWARF: 148 MB ELF, 476 MB written an edit | line tables only in the dev profile | **Cut C1**, below |
| crate-local ThinLTO, 17 CPU-s an edit | `lto = "off"` in the dev profile, a `coverage` profile keeping the measured build | **Cut C2**, below |
| one 237k-line crate: dep graph and lint pass grow with it | the crate split along the rings: core (104k lines) <- item (14k) <- load (122k) <- the binary; an edit in load then recompiles about half of today's crate, an edit in core all of it | design OK IF (1)-(12), ledger 1477; four conditions to answer in the design before code |
| six kernel clippy passes, each linting the whole crate | the split (lints only the crates the edit reaches) | with the split |

### Cut C1: line tables only in the dev profile (bs-a-dev-profile)

`[profile.dev] debug = "line-tables-only"` (was `true`), for the whole
workspace; `--gdb` builds the kernel with the full DWARF again
(`--config profile.dev.debug=true`, kept beside the other build). The
release profile, the reference configuration, is unchanged. Nothing reads
more than the line tables: xtask's symbolizer reads the symbol table, and
`coverage-report.py` and `decision-coverage.py` read `objdump
--dwarf=decodedline`.

| | Before | After |
|---|---:|---:|
| Debug kernel ELF, x86-64 / aarch64 / armv7a | 148 / 146 / 182 MB | **49 / 49 / 59 MB** |
| Kernel rustc after the edit: processor time, written | 26 CPU-s, 476 MB | **20 CPU-s, 332 MB** |
| `build --arch x86_64` after the edit (4 rounds alternated, load 18-22, before bs-b's image cut) | 20.9, 23.3, 24.8, 27.4 s; 27 CPU-s; 988 MB written | **5.8, 5.8, 9.1, 14.5 s**; 20.5 CPU-s; 845 MB written |
| `check` after the edit (2 rounds alternated, load 22-28) | 133, 100 s; 299, 295 CPU-s | 150, 160 s; 298, 295 CPU-s |

`check` does not move: clippy and the type checks make no code, so the
debug level does not reach them, and its wall time is the load's.
An image now carries a 47 MB kernel and a 17 MB initramfs (the native
programs' line tables) where it carried 145 and 29 MB.

**The debug coverage build changes slightly.** The code is not byte for
byte the same (x86-64 `.text` 6,608,708 bytes against 6,603,684), so the
statement rows `coverage-report.py` counts in `src/kernel/core` differ in a
few places, at the same source:

| Architecture | Rows, full DWARF | Rows, line tables | Only before | Only after | In the residual |
|---|---:|---:|---:|---:|---|
| x86_64 | 51,137 | 51,145 | 20 | 28 | `mm.rs` 872 (no row of its own with line tables) |
| aarch64 | 48,942 | 48,964 | 8 | 30 | none |
| armv7a | 49,567 | 49,578 | 20 | 31 | none |

`carry-coverage.py` carries by source line and cannot see a change made
only in the generated code, so the coverage figures name the build they
measured: full DWARF until this landing, line tables from the next
re-measure (`docs/certification/VERIFICATION.md` §3.2). The certification
consultant's review: ledger line 1463.

### Cut C2: no LTO in the dev profile, the measured build kept (bs-a-coverage-profile)

`[profile.dev] lto = "off"`: rustc's default for an optimised incremental
build is ThinLTO across the crate's own 256 codegen units, which after a
one-line edit re-optimises the whole kernel. The debug kernel the coverage
figures measured is kept as `[profile.coverage]`, the dev profile with
`lto = false` (rustc's default, crate-local ThinLTO), and xtask builds it
for every boot a TCG plugin traces (`FERRIX_QEMU_PLUGIN`, which `cargo xtask
coverage` sets for each gate it runs), so no traced boot can measure the
other build. This is route B of the certification consultant's ruling
(ledger line 1472); the coverage scripts now name the profile from the
ELF's path, `target/<triple>/<profile>/` or the suite's kept copy
`ferrix-kernel-<profile>-<digest>.elf`, and refuse a path that names none,
where any path without `/release/` used to be reported as debug.

| Kernel rustc after the edit, x86-64, 4 rounds alternated | dev profile, no LTO | `coverage` profile (crate-local ThinLTO) |
|---|---:|---:|
| Processor time | **2.6, 3.1, 3.5, 3.7 CPU-s** | 19.8, 20.0, 21.8, 21.9 CPU-s |
| Written | **301 MB** | 332 MB |
| Wall (load 28-66, the host saturated) | 14.7-91.8 s | 20.0-92.0 s |

The edit's processor time falls by six sevenths; what is left of its wall
time is writing the crate's incremental state, which the crate split
addresses. Code size: the debug kernel's `.text` is 5.75 MB against 6.60 MB
on x86-64 (4.99 against 5.60 on aarch64, 5.84 against 6.66 on armv7a), the
copies of small functions inlined into every caller no longer made.

**The measured build is unchanged.** At one source, the `coverage`
profile's kernel and the dev profile as it was (`--config
profile.dev.lto=false`) are the same ELF file, byte for byte, on all
three architectures (so every loadable section, `.text`, `.rodata`, `.data`
and the relocations, is the same; `cmp` on the whole files). The dev kernel the gates boot now has about ten thousand
more statement rows (functions that were inlined everywhere and dropped
now exist on their own): x86-64 61,046 against 51,145, aarch64 58,737
against 48,964, armv7a 59,147 against 49,578. No coverage figure measures
that build; `docs/certification/VERIFICATION.md` §3.2 says so.

**What boots the `coverage` build.** No gate does: the suite's own run
does, under the plugin. On this branch a traced `test-boot --arch x86_64
--accel tcg` built the `coverage` profile (xtask says `traced: the coverage
profile`), booted to `FERRIX-BOOT-OK` and was reported by both scripts as
`coverage profile` (one boot: certified item 8,398 of 9,971 statements,
84.2%). A whole `cargo xtask coverage --arch all` on nazuna did not get
that far, for the host, not the build: at loads of 30 to 60 its x86-64 boots
ran past the default 120 s under drcov, and the Arm boots could not load
the plugin at all (`libdrcov.so` is built for QEMU 10.2.1's plugin API 5,
the `qemu-system-aarch64` and `-arm` on PATH are 9.2.4 with API 4). The
next full measurement needs a 10.2 Arm QEMU and `--timeout` (both there
since 2026-12-09: `coverage` gives its gates 600 s, and `FERRIX_QEMU` names
the 10.2.1 Arm emulators, `docs/backlog/red.md` red-007 and red-008; the
measurement itself is not made again). Until then the
build it will measure is the one main's gates booted: its `.text` is main's
dev kernel's ELF, byte for byte.

**The rows, and the load.** On dbe733179 `check`, `build --arch all
--release`, `test-boot` on x86-64 (KVM and TCG), AArch64, ARMv7-A and
ARMv7-A with two processors, and `test-threads --arch all` passed (gate
tags `bsa-lo-*`). `test-container --arch all` failed once, on a new
sentence of stage 5's moving lock check on ARMv7-A (a `docs/BACKLOG.md`
row), and passed when run again. A dev kernel without LTO is slower in
the guest (one boot each: ARMv7-A to `FERRIX-BOOT-OK` 25.7 against 42.2
guest seconds, x86-64 under KVM 19.2 against 26.4, at different loads), and
the stage 13 checks that measure a share of the wall clock fail under a
loaded host (their rows in `docs/BACKLOG.md`). So 49 ARMv7-A boots were
alternated between main and the branch, four or five at once at loads 20
to 45: main failed 2 of 27 and the branch 1 of 22, all three on those
stage 13 checks; the boot times overlapped (main 31-60 s, the branch
31-71 s). No rate of failure the change adds could be told from the load's.

## The cold build: the baseline, 2026-10-15 (bs-c)

What everything costs from an empty target directory: a fresh worktree, a
gate slot made again, CI. Measured on `main` 89a7cf74c in a worktree of its
own (`.claude/worktrees/bs-c`), each run in an empty target directory, at
`nice 10`, loads 9 to 30 on 24 threads. cargo was a wrapper (`CARGO=`) that
adds `--timings` to every build, clippy, test and doc call and logs each
call's wall time; logs, timing reports and scripts in `~/ferrix-logs/bs-c/`.
The warm loop is bs-a's and bs-b's (the sections above).

### `build --arch all`, dev and release

| Cold run | Wall | CPU (user) | Of it |
|---|---:|---:|---|
| compiling xtask | 11 s | 55 s | |
| `build --arch all` | 54 s | 299 s | the three kernels, one cargo call: 27 s (each kernel rustc 21-22 s); loaders, natives, images the rest |
| `build --arch all --release` | 132 s | 417 s | the three kernels at once: 112 s (one rustc each, fat LTO, one codegen unit) |

A fresh worktree also clones its five components (ferrousli, zinc, pixel7,
the website, apps): about 2 s here. `build` is not where cold time goes:
`cargo::build_ahead` already compiles the architectures side by side, the
targets' `core` comes with the toolchain (no build-std), and what is left of
a release build is the certified reference configuration's own codegen (one
LTO'd codegen unit a kernel), which this work does not touch.

### `check`, cold

One whole cold `check`, when the disk had room (14:17, loads 22 to 37):
**483 s** (14 s of it compiling xtask), 2,341 CPU-s, 22.4 GB written, a
20 GB target directory (`debug/` 3.9 GB, the apps 6.9 GB, the compositor's
3.2 GB, `mitigations-off/` 1.2 GB, Ferrocene's 0.8 GB). Its steps:

| Step, cold | Wall |
|---|---:|
| **the workspaces of their own, beside (`check-side`)** | **463.7 s** |
| of them: the apps, in turn (waybar 131, hyprlock 32, fuzzel 31, term 26, settings 25, hypridle 17, badapple 17, ferrofetch 6, statd 3) | 288 s |
| of them: the compositor (its tests 104) | 115 s |
| of them: loom, init, auth, pkg, installer, media, adbd, nvos | 60 s |
| main workspace: **documentation** | **188.4 s** |
| main workspace: tests | 93.7 s |
| main workspace: kernel clippy, both settings | 77.2 s |
| main workspace: clippy (host) | 47.6 s |
| main workspace: Ferrocene, crate layering, doc tests, the rest | 55 s |
| beside: the audits, at once (the architecture document) | 80.8 s |

Two earlier attempts were stopped when free space on `/` fell under
29 GB (the rule: keep `/` above 30 GB), so the parts were also measured on
their own, each cold in an empty target directory, alternated where two
settings were compared:

| Part, cold | Wall | CPU (user) | Written | Target dir |
|---|---:|---:|---:|---:|
| clippy (host) | 14 s | 75 s | 1.3 GB | |
| tests (host), build and run | 78-105 s | 351-367 s | 2.9 GB | 2.7 GB |
| doc tests | 5 s | 20 s | | |
| documentation, after the tests | **48-170 s** | **21-25 s** | 0.9 GB | |
| the item with Ferrocene's Rust | 13 s | | | 0.8 GB |
| side: loom / compositor / init / auth / pkg / installer / media / adbd / nvos | 11 / 91 / 6 / 27 / 51 / 10 / 23 / 3 / 13 s, in turn | | | |
| side: the nine apps, in turn | 155-201 s | 821-866 s | 8.0 GB | 6.9 GB |

* **The side workspaces are the critical path cold**: 464 s one after
  another, beside a main workspace of 470 s of which 188 s is the
  documentation; with that cut (D1, below) the main workspace is about 290 s
  and the side workspaces are the whole of the critical path.
* **The documentation waits, it does not compute.** 105 rustdocs spend
  21-25 CPU-s in all, and the step took 48-188 s after the tests (8 s in
  an empty directory with nothing before it). Under `strace -f -c` the
  rustdocs spent 2,413 s in `flock`: each takes a lock on `target/doc` and,
  holding it, rewrites the files the crates share; on this host each of
  those files is pushed toward the disk when closed (`close` 2.2 ms on
  average, 163 s in all), so the crates were documented one at a time. Cut
  D1 below.
* **The apps compile the same crates over and over**: each of the nine is a
  workspace with a target directory of its own, and builds the compositor's
  crates and the resvg stack for the host's clippy, the host's tests and
  three targets' clippy. Summed over the timing reports, `tiny-skia` was
  compiled 32 times, `compositor-xkb` 35, `compositor-toolkit` 30, `libc` 90.
* **The disk is a cost of its own here.** `/` is a 2 TB DRAM-less SSD 98%
  full; `/proc/pressure/io` read 20-25% *some* and 11-17% *full* through
  these runs. Bytes written are time on this host: a cold `check` writes
  more than 20 GB, about 6 GB of it rustc's incremental state, which a
  one-time build never reads back.

**Incremental compilation in a cold run** (`CARGO_INCREMENTAL=0` against
the default, alternated, two rounds each):

| | default | `CARGO_INCREMENTAL=0` |
|---|---:|---:|
| tests (host): wall / CPU / written / target dir | 76-78 s / 344-348 s / 2.9 GB / 2.7 GB | 80-108 s / 325-329 s / **1.3 GB / 0.9 GB** |
| the nine apps | 177-201 s / 860-866 s / 8.0 GB / 6.9 GB | 202-205 s / 806-830 s / **4.7 GB / 3.1 GB** |

Half the bytes and a third to a half of the directory, 4-7% less CPU, no
wall time gained at these loads. It costs a warm edit its incremental
reuse, so it is for one-time builds; gate slots already trim the
incremental caches when the disk is short (`gate.sh`).

**One target directory for the nine apps** (an experiment, not landed:
`~/ferrix-logs/bs-c/apps-shared-experiment.patch`), alternated:

| `check-apps`, cold | own directories | one shared |
|---|---:|---:|
| wall | 155 s | 146, 152 s |
| CPU (user) | 821 s | **438, 447 s** |
| written / directory | 8.0 / 6.9 GB | **4.9 / 4.3 GB** |

Half the processor time and a third less disk; the wall time stays, since
the apps still run one after another. Landed as Cut D3, below, with two
shared directories.

### Cut D1: the documentation written in memory (bs-c-doc)

The documentation step makes `<target>/doc` a link to
`$XDG_RUNTIME_DIR/ferrix-doc/<SHA-256 of the target directory's path>` (a
tmpfs) before `cargo doc` runs; nothing reads the pages, the step wants
rustdoc's verdict. The pages, about 160 MB, stay there, so a warm run
documents only what changed, as before; when the runtime directory is
emptied (log out, reboot), cargo finds them gone and documents everything
once. Pages whose target directory is gone, or no longer links to them,
are removed by the next documentation step; with less than 1 GiB free in
the runtime directory, with none, or off Unix, the pages go to
`<target>/doc` as before (`tools/common/xtask/src/check.rs`,
`documentation_in_memory`). The same rustdoc runs with the same flags; the
verdict is the same.

| `host-doc` after a cold `host-test`, alternated | Before (on disk) | After (in memory) |
|---|---:|---:|
| Wall | 170, 71, 48 s | **8.8, 23.0, 8.6, 8.3 s** |
| CPU (user) | 24.4, 24.6, 25.1 s | 25.0, 35.6, 25.3, 25.0 s |
| Written | 0.9 GB | 0.1 GB |
| Again, nothing changed | 0.20 s | 0.19 s |

Two unit tests hold it (the link replaces a directory of pages or a link
elsewhere and keeps what was written through it; pruning keeps what is
linked and removes what is not; back on disk the link goes; `df`'s free
space read); each of four sabotages (pruning blind to links, an old pages
directory kept, any link taken as ours, `df`'s header read as the figure)
fails them. This is also the 317.7 s of documentation bs-b measured in a
gate slot on a tree new to it by several commits (branch `bs-b-mainpar`).

### Cut D2: the side workspaces at once (bs-c-side)

`check-side` ran its units -- loom, the compositor, init, auth, pkg, the
installer, media, adbd, nvos and every app -- one after another, 464 s on a
cold tree, the whole critical path of a cold `check` once D1 had cut the
documentation. Now the steps that are not units run first as before (auth's
no-sabotage check, the apps' manifests and the directories they share, each
app's search of the tree), and then the units run in lanes,
`FERRIX_SIDE_JOBS` lanes at once (4 by default; 1 runs them in turn in one
process as before). A lane is one unit, or the apps of one shared target
directory (Cut D3) in turn; lanes start heaviest first, by the packages in
their `Cargo.lock`, which a cold tree has no timings to replace. Each unit
runs as a child, `cargo xtask check-unit`, given its name and, for an app,
the directory it builds in (`FERRIX_CHECK_APP_DIR`), under `strace` when
the step cache is on (`step_cache::unit_logged`: the same lookup, made in
the worker, and the same record), with its output in
`<target>/check-side/<unit>.log`. Every unit runs to its end; each log is
printed whole, in the order the units always ran in, with its verdict and
time; the summary names every unit that failed, could not start, died of a
signal, has no recorded end or whose log could not be read back, and the
first of them in that order is the error. `check-side` and every unit child
watch their parent, and once it is gone kill everything they started and
exit; a traced unit's strace dies with the worker that started it
(`setpriv --pdeathsig KILL`) and takes what it traces with it. Left: a
process whose parent in the chain died first, which the walk cannot find;
up to a second before the watch notices; and with no `setpriv`, a traced
unit's strace reached only by `check-side`'s watch. loom is in the step
cache's `NEVER`: never looked up or recorded, at once or in turn.

The step cache gained a guard the certification consultant found owed (R1,
A4): a record keeps the inputs' digests as they are when the run ended, so
an input another process changed while the unit ran would be recorded in
its later state. A unit is no longer recorded when an input kept by its
content (a file or link read, a directory listed, a looked-up path that is
a file) changed (its `ctime`) from 20 ms before its traced run began, or
when a looked-up path is not now as its lookups found it (there, absent, or
found both ways: it came during the run), checked after every state was
taken. Directories looked up are kept by their kind alone, and `$HOME`,
`~/.cargo` and the loader's search path change their entries all the time,
so their change time is not judged; nor is that of a listed directory at
or under `$CARGO_HOME` or `$RUSTUP_HOME` holding an entry under an
excluded root (`~/.cargo`, whose bookkeeping comes and goes with every
cargo run), which its digest alone judges, as before (the first warm row
through the pool, `bsc-d2-cache-warm`, found `~/.cargo` refusing six units;
the consultant's A5, ledger line 1722). The gap was there since the side
workspaces first ran beside the main workspace; running units at once made
it likelier.

`cargo xtask check-side`, cold, each run in an empty target directory,
alternated, loads 33 to 43 (the host saturated; with D3 in both):

| | In turn (`FERRIX_SIDE_JOBS=1`) | At once (default) |
|---|---:|---:|
| Wall | 787, 416 s | **267, 220 s** |
| CPU (user) | 1,163, 1,189 s | 1,212, 1,222 s |
| Written / target dir | 11.4 GB / 10.1 GB | the same |

At once, the critical path is the two apps lanes (about 220-260 s at this
load, fuzzel and ferrofetch first in each, compiling the shared crates),
beside the compositor (180 s, its tests 148 s); in turn, the sum. The
processor time is 3% more: units contending. Running units at once can add
false fails (tests contending for the processor, the GPU or ports), never a
false pass: the compositor's and waybar's flake rows say to run the units in
turn to diagnose (`docs/BACKLOG.md`).

**Release runs and the baseline** run the units at once too: on one hash,
`bsc-d2-check` (at once) and `bsc-d2-check-seq` (`FERRIX_SIDE_JOBS=1`) both
passed with the same 142 test results, 1,516 tests passed in each, and the
certification consultant lifted the in-turn requirement (R3, ledger line
1722, as for the test runner at line 1622). `FERRIX_SIDE_JOBS=1` stays the
switch for diagnosing a flake; the step cache stays off in both.

Twenty sabotages of the new checks (units not reported in the order they always ran in, the change-time guard, a path found
absent and there, a path found there and gone, EEXIST not counted as found
there, lookups kept without whether they followed links, no listing
exempted, every listing exempted, a listing exempted outside cargo's and
rustup's homes, loom looked up by the predicate and
at the call site, a unit with no end not failed, lanes not
put back in order, `CARGO_TARGET_TMPDIR` unseen, placing blind to output
names, an image's build in a check directory, loom not resolvable by
`check-unit`, test targets counted as outputs, a target kind not known
accepted, the lightest lane first) each fail the unit tests.

### Cut D3: the apps' checks in shared target directories (bs-c-side)

Each app's `check` steps built in `<target>/apps/<name>`, so the nine apps
built by cargo compiled the compositor's toolkit and the resvg stack nine
times for each of five purposes (821-866 CPU-s cold). They now share
directories (`crate::apps::check_dirs`, worked out once by `check-side`): at
least two, `apps-check` and `apps-check-2`, the heaviest app first to the
lightest directory, so the apps' two lanes run at once (one directory was a
250 s lane). What cargo's fingerprints do not cover is kept apart (the
consultant's conditions 6 and 7 as amended, ledger lines 1684 and 1715): an
app whose source names `CARGO_TARGET_TMPDIR`, which every app's tests in a
directory would share, is refused; two apps that make an output -- a
binary, an example, a C library -- of one name, which cargo would copy to
one place, are never placed in one directory (fuzzel and hyprlock each have
an example named `probe`); a failing `cargo metadata` or a target kind not
known fails `check` rather than placing an app by guess. An app built by its
script keeps a directory of its own. Each app's unit passes its shared
directory to the step cache as its own target directory. The packages an
image carries are still built in a directory each (`build`,
`cargo_linux`), and a unit test holds that.

| `check-apps`, cold, in turn | A directory each | One shared (experiment) | Two shared (landed) |
|---|---:|---:|---:|
| CPU (user) | 821-866 s | 438-447 s | 646 s |
| Written / target dir | 8.0 / 6.9 GB | 4.9 / 4.3 GB | 6.0 / 5.3 GB |
| Wall | 155-201 s (loads 16-30) | 146-152 s | 183 s (load 32-35) |

The certification consultant's design review of D2 and D3: OK IF (1)-(9),
ledger line 1684; the amendments after the code reviews, lines 1715 and
1722.

### The split: four crates (S3, redone 2026-10-23, `kernel-split-s3`)

The kernel as four crates along the rings (`docs/KERNEL-CRATES.md` §5.1):
an edit recompiles its crate and those above it. Measured against `main`
3a4a45e88, each in a worktree and target directory of its own, turn about
per edit: a one-line `black_box` in a load file (`syscall/eventfd.rs`), an
item file (`random.rs`) and a core file (`smp.rs`), each measured build
followed by an unmeasured one after the edit is undone. Host load 1 to 3
(clippy's second round; its first ran at 10 to 22). User CPU seconds:

| After an edit in | Kernel build (x86-64 dev), main | the split | `cargo clippy` of the kernel (x86-64), main | the split |
|---|---|---|---|---|
| a load file | 2.3-2.4 | **1.6** | 5.6-6.2 | **4.0-4.3** |
| an item file | 2.6-3.4 | **1.5** | 5.6-6.0 | **4.2-4.6** |
| a core file | 2.0-3.0 | 2.2-4.5 | 5.7-6.0 | 5.7-5.8 |

An edit in the load or the item costs about a third less CPU to build and a
quarter less to lint; one in the core costs what it did, since every crate
above it rebuilds. The gates' release builds link the four crates with fat
LTO and gain nothing.

## AArch64 on the Pixel 7's KVM: `phone-boot` (2026-10-23)

`cargo xtask phone-boot --arch aarch64` builds `test-boot`'s image, wraps
its kernel and initramfs in the Pixel 7 loader as crosvm's `Image`, pushes
it and `test-boot`'s three disks (only what changed) to
`/data/local/tmp/ferrix-gate`, boots it in the phone's own crosvm as root,
and judges the serial log with `test-boot`'s `qemu::judge`, less what
crosvm's machine lacks: KASLR's layout (no TRNG for the loader: it must
say so), completions by MSI-X (INTx only), an IOMMU and SMBIOS. It
refuses under 30% battery, over 45 C, or with any crosvm already running,
and the script on the phone kills only its own crosvm, by PID.

Same tree, warm build, 4 processors and 512 MiB each:

| | build | push | boot to `FERRIX-BOOT-OK` | total |
|---|---:|---:|---:|---:|
| `test-boot`, TCG, load 2 | | | 23.4 s | 24.4 s |
| `test-boot`, TCG, load 17-20 | | | 24.5 s | 31.2 s |
| `phone-boot`, KVM | 1.8-4.8 s | 1.6-4.1 s | 22.6-22.7 s | 27.6-31.4 s |

No speedup: the self-check suite waits on the clock, not on the CPU.
cgroups' check alone holds a program to `cpu.max` for about 6 s on both,
and stage 10 starts at about 18 s on both. What the phone saves is the
four host processors TCG keeps busy for those 25 s; it adds about 2.8 s
before the kernel's first line (crosvm's start and the loader's copy of
the payload). The rows to move are those whose guest computes rather than
waits -- the long x86-64-only desktop rows have no Arm twin, so the
candidates are `test-shell`, `test-vfs` and `test-selfhost` on AArch64,
each needing its disks in the same `vda`-`vdd` order.

Two checks fail only here, both real and neither papered over:

1. **FX-0307, L.aarch64.67, intermittent (3 of 5 boots):** `midr_of does
   not answer this processor's own MIDR_EL1`. The Pixel's KVM shows a vCPU
   the `MIDR_EL1` of the physical core it runs on at the moment (0xd05
   A55, 0xd41 A78, 0xd44 X1 seen); one boot recorded cpu0 as 0x411fd411
   and read 0x411fd440 later. The record each processor's speculation
   plan was decided from goes stale when the host moves the vCPU, so a
   vCPU that started on an A55 (no branch-history loop) can later run on
   an X1, which needs one. Fixed on `bugfix/fx0307-midr-plan`: under a
   hypervisor (PSCI through `hvc`) every core takes the most branches any
   listed core needs, and the check holds the loop in force to every
   record and to the core it reads now, not the register to the record
   (`docs/certification/SPECULATION.md` §4).
2. **FX-1011, W3, every boot:** crosvm's `VIRTIO_PCI_CAP_PCI_CFG` (cap
   0x84) ignores the driver's write to `cap.offset`: 0x1230 written, 0
   read back. The virtio specification makes the field driver-writable;
   crosvm does not keep it.

## Can a GPU speed this up? Measured, 2026-11-04 (mk-gpu)

The customer asked whether nazuna's GPUs can speed up CI. **No step gains from
one.** Nothing was moved to a GPU, because nothing measured came near a minute
a row. GitHub's CI runs on `ubuntu-latest`, which has no GPU, so only the local
gates could use one at all.

Everything GPU ran on the RTX 3090 through OpenCL against the driver as bound
(3060 hidden by UUID, no install), at `nice 19`, with utilisation and memory
read before and during; digests were asserted equal to the CPU's. Scripts,
outputs and logs: `~/.local/share/ferrix/mk-gpu-bench/` (`run2.txt`, `tp/`,
`ab-*.txt`, `*sample*.txt`).

**Where the time goes.** Pool rows since 2026-10-20, 622,572 row-seconds:
`check` 23.3%, `test-boot` 21.5%, `test-compositor` 15.6%, `build` 4.3%, then
nothing over 3%. By process, an hour of `/proc` samples at load 20-80 (a window
with several cold builds, 30,186 CPU-s): rustc 63.6%, python3 11.1%,
clippy-driver 9.2%, QEMU 4.1%, xtask 0.4%, no zstd or other compressor. A KVM
guest averaged 0.5 of a core over 24 boots and TCG about 0.8: boots mostly wait.
In the 30 minutes after that, at load 59, the CPU was **37% idle and 14% in
iowait**, with the root NVMe 78% busy at 95 MB/s and 110 ms a write, on a
filesystem 92-96% full. Past a point the pool waits on its disk, not its cores.

| Step | Measured or reason | Verdict |
|---|---|---|
| rustc, clippy (73% of the CPU) | No GPU backend. See *Compiling* below | No |
| QEMU guests | TCG and KVM run on the processor; guests mostly wait | No |
| SHA-256, one stream | One chain, so one work item, which cannot be split. CPU with SHA-NI: 2.75 GB/s. The next row shows what one long file does to a GPU batch | No |
| SHA-256, every tracked file (4,137, 132 MB, largest 32.7 MB) | GPU 5.96 s, one CPU thread 0.05 s. Files under 1 MiB only: GPU 0.19 s, CPU 0.03 s | No: 6-120x slower |
| SHA-256, 1 GiB in 4 KiB or 64 KiB leaves | GPU 11 GB/s (PCIe caps it at 13), 12 CPU processes 5.3-5.6, 1 thread 2.3-2.7. GPU wins 2x, on digests nothing here uses | No: changes the evidence, and there is nothing to hash |
| Hashing in a row | `test-boot`: no call of xtask's SHA-256. `build`: one, 50 MB, 0.18 s of 16.6 s. `check` runs with the step cache off | Nothing to save |
| Screenshot compare | 1024x768: `memcmp` 0.05 ms, GPU with upload 0.97 ms. 4K: 0.8 ms, 7 ms | No: GPU 9-20x slower |
| zstd, compression | No gate path uses it (no samples, no call in xtask) | Nothing to save |
| Host tests that render (`tole_examples`) | Already on a real GPU where there is one. Medians from `check` logs, load under 15: 3090 13.6 s (122 runs), 3060 18.2 s (8). Lavapipe here at load 12: 9.9 s, twice. A GPU is no faster | No |
| Lavapipe in guests | 2 of `test-compositor`'s 73 boots, and what they check is lavapipe (`the_scene_on_lavapipe_is_the_software_picture`). `test-dxvk`: 2 rows in 15 days. A real GPU there checks something else, and a host without one could not pass. Not benched | No |
| Fuzzing | CI only, no GPU there, a fixed 30 s a target, and it runs Rust parsers in process | No |
| Coverage post-processing | No `coverage` row in the pool in 15 days; CI's time is TCG | No |
| Logs, traces | xtask's whole CPU is 0.4% | No |
| Formal tools | xtask runs no solver (no Kani, CBMC, Z3); Miri and loom run on the CPU | No |

Dispatch itself is cheap (13 us for one item and its read-back, polling); what
costs is PCIe at 13 GB/s against a host that hashes and compares in place, and
a GPU work item being slow. The first program build took 0.8 s, 5 ms once cached.

### Compiling

Asked to look properly, not to assume. `-Z time-passes` on all 129 workspace
crates of a cold `xtask build --arch x86_64`, 195.9 crate-seconds in all (passes
nest and LLVM's overlap, so the shares do not add up): LLVM passes 22%, type
check 18%, IR generation 14.5%, serialising queries and dep graph 14%, borrow
check 12%, link 9%, metadata 9%, monomorphization 8%, coherence 6.5%, **parsing
3.5%, macro expansion 2.1%**.

The research that exists is Pareas (Voetter, Huijben, Rietveld, *Compilation on
the GPU?*, CF 2022; [Voetter's thesis](https://theses.liacs.nl/pdf/2020-2021-VoetterRobin.pdf)):
a whole compiler on a GPU, for a small language designed for it, with no macros
or trait solving. The thesis finds linear scaling only "for relatively large
input", up to 20 times the input's size allocated in the lexer, and overhead
from compiling kernels at run time. Our sources are small files, and rustc
expands macros as it parses, so the parse cannot be lifted out whole.

So the ceiling is lexing and parsing at **infinite speed: at most 11
crate-seconds of a cold build**, about 3 s of wall at four rustcs at once, and
next to nothing warm (`ferrix_kernel_load`: parse 3 ms and expansion 0.33 s of
14.9 s). Type checking, borrow checking and LLVM's passes are pointer-chasing
over irregular graphs with no GPU implementation. Query hashing decides what
runs next, one tiny value at a time, so it cannot be batched without rewriting
rustc's query engine. It cannot pay off, so no prototype was built.

### The plain alternatives

| Alternative | Measured | Verdict |
|---|---|---|
| Name table in `sysml` | `sysml/tests.py` 25.8 to 2.9 s, `gen-arch-doc --check` 3.3 to 0.8 s, answers identical. The step's slowest member, so about 14 s of a `check`'s wall until the item boundary (20 s) sets it | **Done**, this landing |
| `-Zthreads=8`, cold `build` | Alternating, 5 rounds each, load 18-38: 88.7 s mean to 52.6 s (83.7, 69.0, 123.1, 92.4, 75.4 against 36.9, 75.9, 44.2, 43.6, 62.5), user CPU +4%, kernel byte-identical | Helps a cold kernel only. Unstable (needs `RUSTC_BOOTSTRAP=1`), so the consultant first. Measured later on a `check` unit, no gain: **not adopted**, see *GPU memory as a gate tier* |
| tmpfs target, cold `build` | Quiet host, load 7: disk 48.2, 45.9 s; tmpfs 48.3, 53.6 s. No gain when the disk is idle; not measured under load. Five slots' targets, 16-18 GB each even trimmed, do not fit 59 GB of RAM | Not worth it quiet |
| A faster or emptier root disk | From the iowait above: the only thing here that lifts the pool at saturation. Not an experiment this host allows | Customer's to weigh |
| `check-item-boundary.py` | 20 s, a Python Rust lexer (`rustlex.py`, `mask` 10,571 calls), now the slowest of the at-once step. A certified checker, so left alone | To mk-ci, with its consultant |
| sccache, a shared target | Not measured. A warm slot already does what they do; cold slots are mk-ci's | Not pursued |

Settled since: the customer's answer of 2026-11-04 is that tests use the RTX 3090
for GPU work, never the 3060 (`docs/backlog/DECISIONS.md`), and `check` pins them.

### GPU memory as a gate tier: measured, adds no slot (2026-11-04)

The customer asked whether the 36 GB of VRAM could add one or two gate slots.
**It adds none, because VRAM is not what limits the slots: free disk space is.**
Freeing space adds two slots without a GPU, and tmpfs beats VRAM as a fast tier.
Everything ran on the 3090. The 3060 was not used, since the idea failed before
it was due. Scripts and logs: `~/.local/share/ferrix/mk-gpu-bench/vram/`.

**What limits a slot.** On 2026-11-04 the pool ran 7 slots from 00:05Z to 04:00Z
and 5 from 05:00Z to 12:00Z. Different rows ran, so this is a guide:

| | Rows/h | Slots busy on average | Median row | Median wait |
|---|---:|---:|---:|---:|
| 7 slots | 158 | 6.0 | 97 s | 274 s |
| 5 slots | 120 | 4.3 | 90 s | 55 s |

Two more slots gave 32% more rows and each row 8% slower, and what ended it was
86 runs refused at 12-19 GB free. A warm slot holds 19-37 GB. In 20 minutes at
load 15, the CPU was 48% idle and 6% in iowait.

**A slot's I/O.** Over 40 busy minutes a slot rewrote 10.7-13.2 GB of its target
dir: incremental 6.1-6.6 GB, `deps` 3.3-4.6, build scripts 0.6-0.7, plus images
under `build/` (`ferrix.img` 512 MiB, `root-test.img` 1 GiB). The disk took
writes at 101 ms each while reads took 0.3 ms, so readers are not what waits. One
512 MiB write with fsync did 924 MB/s at load 21, one of 2 GiB did 105 MB/s at
load 15: the disk is bursty and not broken (40 C, last trimmed 2026-11-02).

**The stores.** `vramfs` was fetched but not run, because the permission
classifier refused building it. The FUSE figures are from a first `vtier` (small,
then not in the tree; the slot's is `tools/common/vtier`, below): blocks in one OpenCL buffer, or in RAM to show
FUSE's own cost, a CRC32C on every block. Unprivileged FUSE works here.

| | Disk | tmpfs | FUSE on RAM | FUSE on 3090 |
|---|---:|---:|---:|---:|
| 2 GiB write + fsync | 105 MB/s | 7,760 | 2,854 | 3,000 |
| 2 GiB read, evicted | 1,371 MB/s | (cached) | 5,119 | 3,405 |
| 4 KiB random read | 72 us | 1 | 49 | 61 |
| 4 KiB write + fsync | 3,913 us | 1 | 39 | 71 |
| Create 20,000 16 KiB files | 0.19 s | 0.12 | 1.10 | 1.27 |
| Read them | 0.08 s | 0.08 | 0.22 | 0.18 |
| Cold `build --arch x86_64`, 2 rounds | 81.4, 59.2 s | 74.0, 50.3 | | 88.7, 71.5 |

The cold builds alternated at unmatched loads of 5-37, so they rank the stores
and no more; the kernel was byte-identical on all three. VRAM's speed is FUSE's:
the 13 GB/s link is not the limit. VRAM wins only against the disk's fsync and
sequential writes, and a build mostly writes into the page cache, so it does not
gain from that. The driver also caps one buffer at 6.3 GB, and the gates' own
GPU tests share the 3090's memory.

**What a fault does**, each run on a real build:

| Fault | Result |
|---|---|
| Store killed mid-build | `ENOTCONN`, cargo fails, xtask exit 1, so the row is FAILED |
| One bit flipped in VRAM | CRC mismatch, `EIO`, SIGBUS in a mapped read, xtask exit 135, so FAILED |
| Driver reset | Not run: provoking one is forbidden here. The code treats a CL error as `EIO` and refuses everything after it |
| Reboot | An empty store, so a cold rebuild |

None gave a false pass, but the first two read as build failures, so a real tier
would need `gate.sh` to tell them apart. The 3090 has no ECC, so without the CRC
a flipped bit would reach the build silently.

**The plain ways.**

| Way | Measured | Verdict |
|---|---|---|
| Free disk space, then `GATE_SLOTS=7` | 7 slots above. Finished agents' `target-mk-*` hold 74 GB; with 57 GB free and shedding at 40, that fits two slots. `GATE_OPEN_GB` already keeps a cold slot from opening without room | **Adds 2.** Owner's decision: the dirs are not this branch's to delete. *Reversed 2026-11-04:* the customer had them deleted and `gate.sh` runs seven slots by default again (ledger line 6694), measured line owed |
| Kernel's incremental dir on tmpfs | Relink after a touch: 2.1-2.3 s; on disk 2.1-7.9 s, worst when the host is busy. A lost dir is only a rebuild | Saves seconds, adds no slot. Not done |
| Whole target on tmpfs | Fastest, but 5 slots at 19-37 GB do not fit 59 GB of RAM | No |
| A bigger or second disk | `/` is 98% full. `aosp17` holds 297 GB and `comfy` 189 GB, both the customer's. `nvme0` is BitLocker and `nvme1` has an NTFS partition and the swap | Customer's call; it would remove the limit |

### GPU memory as a gate slot (customer's order, 2026-11-04)

The section above asked whether VRAM is faster, and its figures stand. The
customer's answer changed the question: "Its not about if it is slower by 10 or
20% its more about we can either run or or we can't. And GPU gives us additional
compute" (`docs/backlog/DECISIONS.md`). So slot 8 is built, as added capacity, with
`tools/common/vtier` in the tree rather than a throwaway.

**The store.** A FUSE file system (raw `/dev/fuse`, no libfuse; `OpenCL` loaded at run
time) over several buffers past the driver's 6.3 GB limit: 18 GiB, so that 4 GiB of
the 3090 stays free. Each 128 KiB block has a CRC32C seeded with its inode, place and
generation, in host memory, checked on every read. The first bad block or device
error, or a device call over 60 s, makes the store dead for good. `vtier verify` is
what a verdict stands on: `syncfs`, a sentinel past the page cache, a barrier, and a
newer status from the same store with every counter nought.

**The slot.** `gate.sh`'s slot 8 exists only if `GATE_SLOTS` reaches it, a 3090 is
there and the store starts; otherwise a run simply has seven slots. Any fault during
a run makes the verdict `run: INFRA` or `control: INFRA`, exit 76, whatever xtask
said, and the run goes once more on a disk slot. Two INFRA in a day close the slot.
A cold `check` with the whole target in 18 GiB hits `ENOSPC`, so whole side-workspace
target dirs stay on the disk in a spill, each with its own fingerprints.
Ledger 6697 and 6714 hold the conditions.

**Stopped, 2026-11-04 22:12 CET.** The customer freed the 3090 for ComfyUI, so
there is no VRAM until the customer says so. `logs/queue/vram-closed` refuses slot 8
and the pool's default is seven slots. The slot is **not qualified and none of its
rows may be cited**. What the unfinished qualification had shown:

| What | Result |
|---|---|
| `check`, slot 8 against a disk slot | Same 403 test results. Warm 99 s at load 28 against 71 s at load 19, loads unmatched; from an empty store 191 s. `test-boot` warm 39 s against 44 s |
| Store at a cold peak | test-boot 2.6 GB, test-init 2.8, release build 2.6, test-compositor 6.3, `check` 11.3 with 12.7 GB spilled to the disk |
| Host control, warm on one store | FIRED, then PASSED on the restored hash |
| Kernel control, warm | **Not shown.** The one tried did not fire on a disk slot either, and the rerun with a firing one was cut off |
| Store killed mid-build, or during a guest with its status still `ok` | INFRA |
| A flipped bit (hook) | `EIO`, INFRA, in 9 s |
| A stalled device call (hook) | INFRA by the 60 s deadline |
| Daemon stopped with 1.7 GB dirty | INFRA by the heartbeat, in 57 s |
| Store too small (`ENOSPC`) | INFRA |

The store itself failed one real row before that: `mkfifo` was `EPERM`, a row failed
by the store and not by the code; fixed. Rows/h with and without the slot, the disk
it spares in use, a neighbour's GPU tests beside a full store, and a kernel built
byte-for-byte beside a disk slot's in that slot's worktree were not measured. A
kernel's sha256 differs between any two slots today, disk ones included, since its
debug info holds the worktree's path.

### A shared store of the slots' builds (2026-11-04, customer's order, not built)

Seven slots held 133 GB. Byte-identical files would save 36 GB (27%: `.rmeta` 15,
`.rlib` 14, `build/` 4), and fixed 128 KiB blocks 47.6%, because most rebuilt files
differ only in the worktree's path. zstd-3 then gets 3.75x on what is left (1.2 GB
sample, 1.5 GB/s on the CPU), so a store could hold them in about 20 GB.

**Plain hard links are unsafe, and not only short of the order's "verified on every
read".** All names of a link share one mtime, and cargo decides a dependent is fresh
by comparing output times. A dependent was left stale on the pinned cargo 1.97.1: edit
a lib, build it alone, move its output's time back, build the bin: nothing compiled,
and the bin printed the old value. Moving times forward hides a newer dependency
instead, so no single time is safe. And 0444 does not stop the owner, so a slot could
change another's file. Rows on such slots would not count (ledger 6859). So the 36 GB
is a comparison figure only; no slot was touched.

The GPU store was not built: the 3090 is taken back, and neither `nvcomp` nor GPU
hashing was tried. It would have to keep per-name times to escape the above. btrfs
deduplicates through `FIDEDUPERANGE` with per-inode times, checksums every read and
compresses by mount option, with no GPU; it needs root and a device, and is
unmeasured. A read-only estimate per 128 KiB block, and the device, are in
`microkernel/OPEN-QUESTIONS.md` §4.

### A source scanner for the Python checkers (2026-11-04, customer's order)

Python was 11% of the host's CPU in the sample above. Lexing was a fair part of that
only because it was repeated: `check-item-boundary.py` asked 11,555 times for 1,062
sources. Remembering within a process took nearly all of it, with stdout and exit
codes of all six users byte-equal over the whole tree (the commit has the figures).

All 2,350 `.rs` files, 43.8 MB, once:

| Lexer | Wall | MB/s |
|---|---:|---:|
| Python (`rustlex.py`) | 1.72 s | 25 |
| Rust port, one thread | 0.077 s | 566 |
| Rust port, 12 threads | 0.012 s | 3,623 |

The port is measurement only, not in the tree, and its mask was byte-identical to
Python's on every file. It shows the ceiling: a shared cache, the port or a GPU lexer
could save at most about 1.7 s a checker, and a GPU would have to beat 12 ms including
PCIe. The GPU lexer was not tried, with the 3090 taken back, and a cached mask in a
certified checker was ruled not worth its risks at this size (ledger 6863). What the
checkers spend now is their own regexes: `check-build-flags.py`'s `cfg_names`, for one.

**The two open leads.** `-Zthreads=8` on `check`'s compositor unit, alternating
in tmpfs: cold 53.7, 53.4, 66.6 s against 52.9, 96.6, 59.8 without, user CPU +4%;
one crate touched, 23.1, 23.6, 22.9 s against 22.7, 26.9, 22.7. So it gains
nothing on a unit, and a warm gate rarely recompiles a kernel crate, the one
place it helped (the cold `build` above). It is unstable as well, so **not
adopted**. A whole `check` was not A/B'd.

**The compositor rows through virgl on the 3090:** `test-compositor --gl
--rendernode /dev/dri/renderD130` did draw there (59 MiB on the card, 0-2%
utilisation). Its one boot took 44.7-48.3 s, against 42.5-54.2 s on QEMU's default
node, with the same screenshot verdict. Rendering is not what that boot waits on.
**It would also change what the rows test:** a GL card's console cannot be
screendumped (`docs/GPU.md` §3.1), so `--gl` replaces all the pixel-judged boots
with one boot judged from inside the guest. The rows stay as they are.

## The microkernel run's night, 2026-11-03/04 (mk-ci)

Five agents and their gates on nazuna, measured from `logs/queue/` and a 30 s
sample of the host (`~/.local/share/ferrix/po-2026-11-03/mk-ci/sample.log`). No
check, row, control or timeout changed. The host was never quiet, so each figure
gives its load. Reviews: ledger lines 5878, 5937, 5939.

**What limited the pool was the disk.** Load reached 100 at 60-80% iowait, on one
NVMe at 100% utilisation writing 66-95 MB/s. Free space fell from 205 GB to 44 GB
in an hour.

### Cut M1: the kernel's clippy settings at once

Each flag setting flips the kernel build script's env-dependent `cfg`s, so in one
target directory every setting relinted the kernel crates on every run. Now each
has a directory of its own, `<target>/kernel-lint-<name>`, and all run at once, as
`mitigations=off` already did: same arguments but `--target-dir`, each to its end,
output whole in the old order, first failure in that order the error.

| `check` in a warm slot | Kernel clippy | Load |
|---|---:|---:|
| in turn (`mk-ci-ab-old-1`, `-old-2`, `-new-1`, `-new-2`) | 188.9, 85.4, 92.2, 629.2 s | 15.8, 23.1, 35.3, 19.7 |
| at once, first run in new directories (`mk-ci-b-base`) | 117.5 s | 35.4 |
| at once, after a control's edit (`mk-ci-b-again`) | 41.4 s | 23.4 |
| at once, one hash again on one slot, nothing changed (`mk-ci-b3-2`) | **0.4 s**, no kernel crate relinted | 35.5 |

The 629 s fell in the hour's worst IO. One sample at once is not a mean. With the
caches trimmed a setting's directory is 80-108 MB. Controls: a lint inside
`cfg(ferrix_linux_abi = "off")` and a `disallowed-types` entry in `.clippy.toml`
with no source edit. Both FIRED, in slot 2 after `mk-ci-b-base` passed there: `mk-ci-b-c1b` with all five settings shown and only `linux_abi=off` failing, `mk-ci-b-c2` with every setting failing. Other runs used slot 2 between them, so its `kernel-lint-*` directories were warm from the base run but not untouched in between. `disallowed-methods` is one
TOML key, in kernel-interface's checked block, so the entry outside it is that
sibling key.

`check` on one hash twice running on slot 2, `mk-ci-b3-1` then `mk-ci-b3-2`: 444 s,
then **66 s** with one crate compiled, at load 35; the same run in turn took 146 to
237 s. The units' test results are equal, 393 lines. The 66 s is the floor for a
repeat of one tree, not for a new one.

### Cut M2: side workspaces without incremental state

`check` starts `check-side` with `CARGO_INCREMENTAL=0` unless the variable is set.
bs-c's alternation above measured what it does: half the bytes and a third to a half
of the directory, no wall time either way. The first run in each target directory
rebuilds the side workspaces once, since the setting is in cargo's fingerprint.
Until it lands everywhere, a slot alternating between trees with and without it also
rebuilds them each way (`mk-ci-b3-1`'s 421 s of side workspaces). One hash, on one
slot, `CARGO_INCREMENTAL=1` against the default (`mk-ci-m2-on`, `-off`): all 27 units'
test results equal, loom's included. The figures for bytes are bs-c's; 26% more was on
offer from `line-tables-only` on the side tests (tole 635 to 469 MB, no wall time), not
taken.

### Cut M3: the kernel's lint directories without incremental state

Only lint runs use them and `gate.sh` trims their caches after each run, so the state was
written to be deleted. On slot 2 with the trim off, the directories emptied first, on
the commit before and on the commit itself (`mk-ci-m3-base`, `-new`): 6,885 MB, of it
6,752 MB incremental state, against 511 MB, of it 1 MB. All 27 units' test results are
equal, 393 lines. Kernel clippy took 72.0 and 31.2 s and the runs 278 and 129 s at
loads 27.5 and 32.6, but the second run also had the slot warm from the first, so the
wall times do not compare; the bytes do. `mk-ci-m3-ctl` FIRED with all six settings
shown and only `linux_abi=off` failing. A local `check` loses incremental reuse in
these lints.

### Component checkouts kept

`gate.sh` deleted every component before each run, and the clones' new mtimes
rebuilt the apps and tole in every `check`. A checkout now stays when the commit does
not track its path, its HEAD is the pin and its files equal the pin's tree through
the mirror. Same tree, slot 1: 80 crates compiled before, 43 after; 237 and 146 s
against 133 s at loads 15.8, 23.1 and 35.3; 393 test results each way. A control in a
tracked app file FIRED and the run after it passed with 393. Four of the six mirrors
(ferrousli, zinc, pixel7, the website) lack their pins, so those stay cloned each run.

lode-viewer reaches this workspace's crates as well as tole's, so cargo found the
root workspace first for tole-compiler and gave it its lints: 88 flags where the other
apps give 32. In their shared directory it flipped, and rebuilt itself and the apps
above it, on every `check`. `exclude` in the root `Cargo.toml` ends that. Four apps in
one directory, `check-unit` twice, `CARGO_INCREMENTAL=0`: 73, 53, 13 and 6 crates the
first pass, none the second, 0.3 to 1.2 s a step; the directory 1.6 GB, where it was
4.0 GB with incremental state.

### The pool's rules

| Rule | Why | Measured |
|---|---|---|
| A slot with no target dir waits up to 180 s for a warm one | three rows of one commit filled two cold slots | 894 and 931 s cold against about 200 s warm (`mk-m2-b5-*`) |
| Under 150 GB free, a slot taken, and one whose run ends, loses rustc's caches but the three kernels' and xtask's (0.5 GB against 25 s rebuilding it from nothing, 2-10 s with it) | they were 23-27 GB of a slot's 34-37 GB | slots 37 to 16, 43 to 18, 34 to 17 GB; free 44 to 94 GB in 3 min, still warm |
| The load ceiling holds only at 3 busy slots or more | all five slots stood free with 51 runs queued, at load 44-60 from local builds | not yet measured: runs already queued keep the old script |

Looked at and not taken, by what is on the critical path: `-Zthreads=8` (mk-ci: mk-gpu
measured 89 to 53 s on a cold `build`, an unstable flag, no use on a saturated CPU,
unmeasured on `check`); `check-item-boundary.py`'s 20 s, an audit beside a longer main
workspace and the side lanes, so it shortens no `check`.

Seven slots did not fit the disk: 25 to 31 GB each while running, on a budget of about
205 GB with the agents' trees. At 04:42Z, 19 GB free, 86 runs in an hour were refused,
and the pool went back to five with the shed line at 40 GB, an idle slot giving way
for any waiting run. Seven remains right for the processor, which sat 50 to 80% idle;
it waits for a disk with room.

**Reversed 2026-11-04, 18:58 CET:** the customer had the finished agents'
`target-mk-*` deleted (74 GB, then 2.6 GB left) and the pool is back to seven slots,
the default in `gate.sh` (sha256 `e182552f6f9decf318b60da5a14d274018ca61fe184b61f946f75ca2e363d4ed`, 133 GB free at install; consultant's
ledger line 6694). The budget is 133 GB free plus 121 GB in targets against seven
times 25 to 31 GB, so 37 to 79 GB stay free with all seven full. Two cold slots can
still open together at 66 GB and reach refusal; a refusal is listed and requeue-able.
The measured line (rows an hour, refusals, lowest free space) is owed after a loaded
stretch.

Local full `check`s were the largest cost: four running cold at once held load at
70-100, and gates fell to about 3 per 10 minutes with 49 queued.

## Boot time, 2026-11-05 (mk-boot-time)

The customer's order: find out why boots are getting slower, and *"the max boot
time should be 10s"*. "Boot" here is QEMU's start to `FERRIX-BOOT-OK` under
`test-boot`: the debug profile with the in-kernel checks on (ledger 7021 T1; the
limit's meaning is in `fleet/morning-questions.md`, default every `IMAGE_ROW` form).
The figures below are the guest's serial stamps. A boot with `ferrix.checks=skip`
reaches its end in 1.43 s under KVM and 2.19, 1.47, 1.72 s on x86-64, AArch64 and
ARMv7-A under TCG: 95 to 98% of a boot is checks. `test-boot --arch x86_64` means
KVM here since 2026-10-01; TCG needs `--accel tcg`. Readings of the old form under
TCG in the history are KVM's, sorted by `qemu: <arch> under <accel>` in the log.

From `logs/queue`, every `test-boot` with no other option that reached the marker:
least / median / most seconds, boots, median load at the start.

| from | x86-64 KVM | x86-64 TCG | AArch64 TCG | ARMv7-A TCG | ARMv7-A `--smp 2` |
|---|---|---|---|---|---|
| 10-01 | 6.9 / 8.2 / 21.7 (9277, 3) | 9.9 / 13.6 / 34.0 (58, 11) | 8.7 / 13.2 / 56.0 (66, 12) | 9.6 / 12.8 / 29.6 (45, 11) | 9.2 / 13.3 / 28.6 (67, 12) |
| 10-07 | 9.4 / 20.2 / 38.8 (109, 20) | 13.9 / 27.6 / 58.9 (74, 18) | 11.1 / 22.0 / 57.3 (89, 19) | 11.4 / 25.8 / 60.4 (88, 18) | 11.9 / 25.8 / 46.7 (100, 19) |
| 10-13 | 17.6 / 19.4 / 62.5 (240, 9) | 26.7 / 30.3 / 89.4 (251, 2) | 19.8 / 25.3 / 78.2 (139, 9) | 22.4 / 32.6 / 107.5 (209, 19) | 22.0 / 26.1 / 72.1 (425, 2) |
| 10-19 | 18.5 / 20.6 / 84.6 (189, 10) | 29.3 / 30.1 / 103.2 (1509, 0) | 21.3 / 27.9 / 81.1 (110, 12) | 25.6 / 31.0 / 95.8 (74, 12) | 25.9 / 31.8 / 102.9 (106, 12) |
| 10-25 | 23.6 / 33.9 / 86.9 (82, 13) | 39.1 / 51.1 / 117.6 (57, 13) | 28.1 / 48.0 / 103.6 (68, 15) | 33.2 / 53.7 / 114.0 (49, 16) | 32.3 / 50.2 / 117.1 (60, 16) |
| 10-31 | 28.1 / 37.8 / 62.2 (21, 9) | 45.7 / 59.9 / 108.6 (19, 10) | 37.9 / 45.5 / 67.4 (19, 17) | 43.7 / 50.2 / 77.2 (15, 15) | 43.9 / 62.3 / 97.9 (19, 10) |
| 11-04 | 28.4 / 37.1 / 70.7 (92, 21) | 50.1 / 62.1 / 105.5 (59, 21) | 40.8 / 53.0 / 110.4 (68, 20) | 42.1 / 61.2 / 110.4 (41, 18) | 41.3 / 61.5 / 110.2 (74, 19) |

The steps, by the time between serial lines in the day's quickest boot under KVM
and AArch64 TCG, seconds:

| when | what | KVM | AArch64 | what it is |
|---|---|---|---|---|
| 10-08 | `cgroups` (stage 13's controllers) | +5.6 | +5.7 | fixed waits, cpu.max windows |
| 10-12 | `chardev` | +1.4 | +1.5 | six negative looks of 200 ms for a dmabuf's release |
| 10-23 | `sched` placement, `idle` | +2.0 | +1.3 | spins and 10,000 resumptions |
| 10-25 | `crashes` | +2.0 | +2.0 | the crash hold's 2 s deadline |
| 10-26 | `io`, `timens` | +7.5 | +7.7 | io.max's spaced reads and two 600 ms races |
| 10-27 | `mmap`'s many regions | +2.0 | +5.7 | a real quadratic in `munmap`, below |
| 11-04, 05 | `addrwait`, timers' arms, `bare`, `pager` | +4.5 | +7 | K5, K10, K3, Bare's harness |

**Load.** A paired look at one boot, idle against load 8: `btrfs-rw` 0.70 against
8.64 s, its `reclaim` 0.51 against 2.90 s, because every flush of stage 12's disk
was a host `fsync`. Most of the spread on the Arm rows (fl-097's 41 to 105 s) and
of the load effect was that one wait: the disk now has `cache=unsafe`, for the
reason at `attach_btrfs_write_disk`. Everything else in the growth is real: a boot
at load 1 today reads what the table's last row reads at its least.

**Where a boot goes.** A sampler on every vCPU's program counter over QMP (2026-11-05,
`info registers -a` at about 50 Hz, kernel symbols with the KASLR slide): under KVM
18.8 s of 33 s has every vCPU idle, and AArch64 TCG shows 75% of its vCPU samples
in the idle wait. So on average about one processor is busy: most of a boot is
waiting, and much of the rest is one processor spinning out a timing check. x86-64
and the Arm TCGs run multi-threaded (7 host threads to 4 vCPUs on AArch64).

**The first cuts**, ledger 7021 P1 to P3: `cpu_check` keeps its reference 20000 of
100000 for 600 ms, and asks the other cases on 15000 of 75000 for 450 ms; `io_check`
keeps rbps=16384, gives the parent's limit forty a second, and races until 120
reads, a count; `bare`'s quota as `cpu_check`'s short form; `idle`'s sleeps 200 us;
a dmabuf's negative look 20 ms, against 1.1 ms for a due one on AArch64 TCG; timers'
arms 200 and 400 ms with the wait ending on the fires. `address_wait_check`'s case 9 spent a second
in the wait's own look, since its waiter's task was on no process's list, so no end
reached it: it is now listed, the end's post wakes it by name, and over 250 ms fails.
`munmap` no longer walks every object when each object it touched is still
named: the many-regions case, the way Wine allocates, was n log n per map.

**Parallel checks, the customer's line** (2026-11-05, ledger 7021 P5, 7044, 7064). A boot
gets 4 processors but one by one is about all it uses, so the checks could overlap.
Two things bound how far, on function-level checks, and the first is the evidence:

* `mm::FrameWindow`, in about 20 check files, holds the machine's free frames
  constant across a check's measured run: H.MEM.9's "0 frames leaked, per check".
  A window overlapped by anything else reads that other thing. Reviewed and refused:
  a stage-wide window (a sum nets +1 against -1, and it spans the warm runs) and a
  job's count (it misses uncharged frames). Allowed and not yet done, for little:
  the warm first run of the checks that run twice may overlap, about 0.5 s.
* Figures: `regions`, `seam` and other lines `bench-rows` reads stay alone, and checks
  reading a share or a placement need the machine as they found it.

So a check is on the boot task unless `stages_check.rs`'s `WORKER_CHECKS` holds it, with
the argument, and `check-boot-workers.py` refuses an entry reaching a machine-wide count
or wait. A worker's stack is the boot stack's size; a `fatal!` there stops the machine with
the same sentence, a worker that does not start or end has FX-0970, and a join means
reaped. Lines come out whole; each check's own order holds, `crashes` moves. One processor
and two (`--smp 1`, ARMv7-A `--smp 2`) use the same table: a waiting check overlaps there
too, which is why the crash hold's 2 s helps all forms. The first entry is the crash
hold, beside cgroupfs's freezer, cpu and io cases, whose programs end by SIGKILL.
Since 2026-12-30 the same worker then runs the epoll check's rescan case, one wait asleep
for the rescan's second (2026-11-13's, 1.0 s of every boot until then).
What would go further is per-check frame accounting, new core work: the customer's call.
The worker's cost, measured once on ARMv7-A `--smp 2` (S5, not a gate): 16 frames of stack
beside what the hold holds, the least free over the overlap 92,985 frames against 93,275 as
it began, of 127,158 managed.

**Before and after**, the seconds of 2026-11-05: base f3ea80a3f, median of 2 or 3 paired
boots run side by side, load 5 to 18; after, 16 boots a form of the same day's tip, load
3 to 8, least / median / most, all passing, and the tip's spread is a second or two where the base's
was tens. Release KVM with the checks on: 29.52 to 20.42. Checks skipped, for information,
1.43 / 2.19 / 1.47 / 1.72 s: no certified profile permits it.

| form | base | now | limit 10 s |
|---|---|---|---|
| x86-64 KVM | 35.0 | 23.0 / 23.2 / 24.0 | NOT MET |
| x86-64 TCG | 55.5 | 40.5 / 41.7 / 42.8 | NOT MET |
| AArch64 TCG | 48-58 | 32.7 / 33.5 / 36.0 | NOT MET |
| ARMv7-A TCG | 48-50 | 32.6 / 33.3 / 34.6 | NOT MET |
| ARMv7-A `--smp 2` | 55-58 | 32.2 / 33.0 / 33.9 | NOT MET |
| ARMv7-A `--smp 1`, AArch64 `nosmp` | | 31.2, 33.1 once each | not limited |

`test-boot` prints the time and holds a plain boot to a ratchet (`boot_ratchet`). What is left
to the limit is the customer's choice, in `fleet/morning-questions.md`: the remaining time
is real checks in series, each with its window or its count.

## CI's run, 2026-11-25 (release-031)

Measured from GitHub's own job and step times. The last green run, 42482894038
(2026-11-08), took 47 minutes; every run after it took six hours, GitHub's limit,
and nothing was promoted from 2026-11-08 to 2026-11-25.

| Job | 42482894038 (green) | 43578295335 (2026-11-14) |
|---|---:|---:|
| Miri, part 1 | 47 min, 25 of them `ferrix-block` | 24 min |
| Miri, parts 2 and 3 | 12 and 17 min | cancelled at 6 h |
| `cargo xtask check` | 23 min | 40 min, failed in `app:waybar` |
| rustc on Ferrix | 16 min | 16 min |
| every other job | under 9 min | under 11 min |

A run is as long as its longest job, so three things set it.

**Two tests never ended under Miri.** The heap's `a_give_back_reads_a_page_not_the_list`
and the page tables' `unmapping_releases_what_a_prune_per_leaf_released` are sized for
`cargo test`; interpreted, neither finished in the 25 and 15 minutes they were given
on nazuna. Both now take a smaller size under `cfg!(miri)`: the heap's crate is 5.5
minutes there and the page tables' 14. No job had a time limit, so each run held two
runners for six hours and the promotion waited for them; the Miri, `check` and
`check-side` jobs now fail at 60 minutes.

**One test was half of the longest job.** `fair_shares::a_group_at_the_ceiling_does_not_flatten_the_others`
runs a million rounds of four calls to show the clock's reach; under Miri that was 25
of part 1's 47 minutes. Ten thousand rounds under `cfg!(miri)`: `ferrix-block` under
Miri is 45 s on nazuna. The parts are five now (since: six, `part: [1, 2, 3, 4, 5, 6]` in `.github/workflows/ci.yml`, after 4d954b671, 2026-11-25), the heap and the page tables each
alone and the VFS with btrfs's reader.

### Cut E1: `check-side` in jobs of its own

`check` runs its side workspaces beside its main workspace, which a 24-thread host
has the cores for (*Cut D2*). GitHub's runner has four. In run 43578295335 the 37
units' own times add up to 5,410 s and the two app lanes, seven apps each in one
target directory, were the critical path at about 1,600 s each, all of it while the
main workspace's clippies, tests and documentation ran on the same four cores.

`FERRIX_SIDE=apart` makes `check` leave the side workspaces out, and
`FERRIX_SIDE_SHARD=K/N` makes `check-side` run the K-th of N shares of its lanes:
lanes are dealt out in turn in the order they start in, heaviest first, so each lane
is in exactly one share and the two app lanes are never in the same one. The steps
that are not units (the sabotage check, each app's "nothing outside its folder names
it") run in share 1. CI's `check` job sets the first, and a `side` job of four shares
the second. Neither variable is set anywhere else: on a desk and in the gate pool
`check` is whole, as before.

Measured, run 45704613173 (2026-11-25, the branch's first run, every cache cold):

| Job | 42482894038 (green) | 45704613173 |
|---|---:|---:|
| Miri, part 1 | 47 min | 16 min |
| Miri, the page tables alone (part 3) | in part 3's 17 min | 28.5 min |
| Miri, the other three parts | 12 min | 12, 14 and 15 min |
| `cargo xtask check` | 23 min | 23.5 min |
| `check-side`, shares 1 to 4 | inside `check` | 6.5, 7.7, 4.9 and 1.9 min |
| rustc on Ferrix (advisory) | 16 min | 22 min, failed at its boot ratchet |
| every other job | under 9 min | under 12 min |

The run was 30 minutes, set by the page tables under Miri. Taking the side
workspaces out of `check` did not shorten it, which is the finding of the next cut.

### Cut E2: traceability asked the roots record a million times

`check`'s own lines in that run: the audits "at once" 1,304 s, and the 1,304 s were
one of them, traceability; the kernel's clippies beside it 362 s, the tests 184 s.
On nazuna the same unit is 250 s when it is not a cache hit, and a hit hides it,
which is why no table above shows it (the 14 s of *P3* is from before the crate
split's roots record, 5399b6e8e).

`Units.module_files` built the module table again for every unit a requirement
names, 5,101 times, and each build asked `kernel_roots.roots()` for each kernel
file: 1,054,046 reads and parses of `certification-item.json` (cProfile: 311 of
315 s). The table depends on the files' names alone, so it is kept and rebuilt only
when `files()` gains a name. `check-traceability.py --check`: **250 s to 2.4 s** on
nazuna, the same output byte for byte, its self-test passing.

### Cut E3: the page tables' walks in parts of their own

Miri runs one test at a time. Of part 3's 28.5 minutes, 25 were the six
`the_walk_behaves_the_same_*` tests, 3.7 to 4.8 minutes each. They are two parts
now, the CPUs' three and the IOMMUs' three, and the crate's other 106 tests ride
in part 5 (part 4 at first, which made that part the longest: the figures below); the three filters partition the crate whatever a test is called
(3 + 3 + 106 of 112, counted with `--list`).

Measured, run 45715983357 (the promotion of these cuts, 2026-11-25): **23 minutes**,
`cargo xtask check` 15.5, the Miri parts 16.6, 15.0, 14.2, 23.2, 10.1 and 16.5, the
QEMU boot 11.8. Part 4's 23 is the page tables' rest beside btrfs and the VFS, so
the rest moved to part 5.

The run ended red all the same: rustc on Ferrix, an advisory job, failed its boot
ratchet (29.92 s against 28 s, at load 2.4 on the runner), `CI result` said success,
and Promote, which also reads the run's conclusion, waited. The job is
`continue-on-error` now, which is what advisory was meant to say.

### What is left, and not done

A promotion's CI runs on a branch `promote/<sha>` that no later run can read a
cache from (a branch's caches are visible to itself and to `main`'s descendants
only, and no CI run is ever on `main`: `gh cache list` shows none there). So every
promotion builds the patched QEMU again, 4.6 minutes in two jobs, and every
dependency. It is not on the critical path after E2 and E3 (the QEMU boot job is
11 minutes), so it is left; a CI run on `main` after each promotion would fix it
at the price of a second run per promotion.

## Next

Phase 2 in the order the numbers give: (3) stop rather than wait for a
finished guest, done for the gates in "Cut 2" above; (2) arches in
parallel, done in "Cut 3" for all but test-compositor; then (5), KVM by
default on x86-64. For (5), read on 2026-09-30 and not started (since: landed, 885c4b2f0, 2026-10-01; `qemu::default_accelerator` picks the accelerator when none is asked for): the choice
is `qemu::accelerator`, whose `None` means `tcg` today. The plan is `kvm`
for an x86-64 guest on an x86-64 Linux host whose QEMU lists it, and `tcg`
otherwise, so CI, which has no `/dev/kvm`, keeps its TCG boots unchanged;
`tcg` whenever `FERRIX_QEMU_PLUGIN` is set, since a coverage plugin sees
only translated blocks; and `seam.rs` passing `tcg` itself, since its
measurement was made under it. The frame budgets of `test-compositor`
are written for emulation and stay as they are, looser than KVM needs. Cut 1 was measured and
dropped (2026-09-28, above). Each lands as its own slice under `land.sh`,
with before and after from this table's method. Still to measure on a
quiet window the coordinator can call: `test-net`.
