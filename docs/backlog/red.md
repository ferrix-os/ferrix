# Backlog detail: Red on `main`

Detail kept out of [`docs/BACKLOG.md`](../BACKLOG.md), which holds a short line per item linking here. Each item's text is as it stood in the backlog when it was split out (2026-10-16); add new findings here, under the item's id, and keep the backlog line short.

### red-001

Done; removed from the backlog on 2026-10-16.

| Item | Owner |
|---|---|
| **Done 2026-10-05, landed as a6116e822 (po6-g3), post-landing KVM boot PASSED:** FX-1012, x86-64 stage 10's checks G3 (0xF5, "a byte the port received while its line was masked was not read by the service after the conversion") and R5 (0xF6) raced the `console` pump thread, which drains the receive ring every 20 ms and echoed the check byte before the check took it from the ring; the echo (not UTF-8) ended xtask's line reader and showed as "QEMU terminating on signal 15" (the xtask half: `po5/sigterm`). On `main` 39e520e31, 3 of 61 x86-64 KVM test-boots four at once (2 G3, 1 R5; `~/.local/share/ferrix/logs/po6-g3/main/runs.txt`). Fix: the receive path, armed by the check (`console::input::arm_check_byte`), takes the check byte once and keeps it out of the ring, and G3 and R5 require that it took it (`disarm_check_byte`), so they observe the service's read rather than the ring and no reader sees the byte. On the fix, 0 of 240 the same way, 240 passed (`logs/po6-g3/fix/runs.txt`). Controls: the conversion's service dropped, G3 fires (`po6-g3-ctl-noservice`); the console's entry not present, R5 fires (`po6-g3-ctl-r5-absent`); R5's wait cut, xtask's positive-line check fires (`po6-g3-ctl-r5-unobs`) | po6-g3 |

### red-002

Done; removed from the backlog on 2026-10-16.

| Item | Owner |
|---|---|
| **Done 2026-10-05, landed as 39e520e31 (po5-gw's branch, landed by po6):** `a_lost_segment_is_sent_again_alone` passed on CI's first run on 39e520e31 (37331100176); that run's one red test was another, timing-dependent one, now a P1 flake row. Was: CI's `Test (windows-latest)` was red on `main` since at least 67efb9fb1 (2026-10-04): `gateway::tests::a_lost_segment_is_sent_again_alone` (`tools/common/xtask/src/gateway/tests.rs`) failed with "268436529+536 came again (sent up to 268448857)" on most runs (37234989867 and six more) and "the segment sent again is the one asked for" (left 268448321, segment 24, on 37229234877 and 37231319281). Not Windows-only and not the gateway: the test raced the gateway's 20 ms retransmission timer, which starts at the gateway's last send or ACK, before the test's window began. The test drained for 5 ms of quiet after its first ACK (a 15.6 ms tick on Windows); with any scheduling delay on top the timer ran out before the third duplicate reached the gateway, which then, correctly, sent everything in flight again. Reproduced on nazuna with the receive timeout rounded to Windows' tick (an `LD_PRELOAD` shim) and ten busy loops on two CPUs: the old test failed 16 of 100, and an instrumented build printed the timer's rewind 20 to 28 ms after the ACK and before the third duplicate in every failure. The fix gives the gateway a per-instance timer (`Gateway::start_retransmitting`, `tcp::RETRANSMIT` for every caller but this test) and runs the test with it never firing, which makes it stricter: every segment is accounted for, and only the lost one may come twice. New: 200 of 200 under the same load, 100 of 100 alone; a gateway resending everything on three duplicates fails it with the CI message, one ignoring them fails "the lost segment comes again". Shim, loop script and logs: `~/.local/share/ferrix/logs/po5-gw/` | po5-gw |

### red-003

| Item | Owner |
|---|---|
| `test-init --arch all` failed on `main` three ways, and a fourth on the fix's own first tip, read as load in the batches of 2026-10-04 and 2026-10-05; each is the test's or xtask's, root-caused 2026-10-05 by po5-red. (1) AArch64, "the revoke stage's reader was not waiting (state R)" (`~/.local/share/ferrix/logs/queue/batch-20261004T190141Z-b0-2.log`, cb872a732): the guest's wait looked at the reader's `stat` until it said `S`, then looked again for the line it echoed. A console read sleeps 2 ms at a time between looks for a keystroke (`fs::terminal::POLL_NANOS`), so a reader waiting in it reads `R` while it waits its turn after each one: 4 looks in 300 at load 6 (`po5-red-diag-rlooks-a64.log`), more under load. The same stage missed a real revoke when the new shell's prompt came first on the line holding `cat`'s EIO. (2) AArch64, "`login plain` did not log plain in", then `/dev/tty` and "revoke reader never started" after it (`batch-20261004T190141Z-5.log`, 99c5166cd; the consultant's ledger line 339 saw it too): the answers were typed blind 2 s apart, and the password prompt flushes typed-ahead input (`TCSAFLUSH`), so one was lost and the next prompt took the gate's next command. (3) x86-64, QEMU stopped 7.5 s into a boot (`batch-20261005T114127Z-b0-3.log`, main 3c08d5657; its "Login incorrect" is the stage's own wrong guess on AArch64): xtask's serial reader ended at the first byte that was not UTF-8, and the watch took that for the guest closing the port. **Fixed on `po6/red` (from `po5/red-main`):** the reader judged on the one look that ended the wait, bounded at 500; the EIO looked for anywhere in a line; the reader decodes lossily (a host test and its control). (4) x86-64 only, on po5/red-main's first tip ac6701e56, "su with ferrix's password did not give root in every id" (`po5-red-tip-init-all-1.log`): that tip typed each answer after a marker line and again every 3 s, before the prompt; QEMU's serial ports take 16 bytes at a time, so `chosen at the console` came in two, `su`'s `TCSAFLUSH` threw away the first 13 bytes (the echo shows `chosen at the` before `Password: `) and `su` read ` console` as the password. **Fixed on `po6/red` (po6-red):** an answer is typed once, when its prompt is the console's unfinished line (xtask now keeps the line the guest has not ended, `Watching::unfinished_line`, host test `a_prompt_with_no_newline_is_the_unfinished_line`), and `ferrix-auth-client` turns the echo off and flushes before it shows the prompt, as `getpass` does, so what is typed after the prompt is all read. Why the guest printed a byte that is not UTF-8 there is open: on a good boot the next line is the conversion of the console's own interrupt line to remapping (6df835956) | po5-red |

### red-004

| Item | Owner |
|---|---|
| Stage 5's moving lock check panicked "the moving lock check's tasks never moved between processors" in `test-foot --arch x86_64` under KVM on main 77783565a (`~/.local/share/ferrix/logs/queue/batch-20261004T194624Z-b0-1.log`, slot 1, load 10 to 13), "8 tasks x 100000 lock pairs, 0 moves, 52 ms"; one in about 9,900 recorded runs, every other with 17 or more moves. **The scheduler, root-caused 2026-10-05 by po5-red.** An idle processor stole the only waiting task of another idle processor that had been handed it and kicked but not yet woken: the checker's processor, idle as soon as the checker slept after spawning, took all seven tasks placed elsewhere within 0.1 ms, before any had run; the robbed processors woke to empty queues, halted, and nothing woke them again; eight tasks that sleep 50 us in every 60 are less than one processor's work, so neither balancing rule saw anything to move. Reproduced by starving virtual processors 0 and 3 of host time (two vCPU threads on one host core beside two busy loops) with the check run 400 times a boot: 7 rounds of 400 with no move, every task first run on processor 0. **Fixed on `po6/red` (from `po5/red-main`):** an idle victim keeps its last waiting task (`sched::steal_from`): 0 rounds in about 370 the same way. The check is unchanged. **Seen again 2026-10-06** in `test-ipc-equiv --arch x86_64` under KVM on step 4's 27837766b (`~/.local/share/ferrix/logs/queue/po7-ipc4-f-equiv-x86.log`, "8 tasks x 100000 lock pairs, 0 moves, 61 ms"); two repeats on the same commit (`po8-s4-equiv-r1`, `-r2`) did not show it | po5-red |

### red-005

| Item | Owner |
|---|---|
| **Open (2026-10-15, bs-a).** Stage 5's moving lock check stopped a boot with "FERRIX-PANIC stage 5 self-check failed: a task of the moving lock check never finished" (FX-0502, `sched/preempt_check.rs`): the ARMv7-A boot of `test-container --arch all` on `bs-a-coverage-profile` dbe733179 (the dev profile without LTO), host load about 20, four processors under TCG; the checker waited its whole 60 s after stage 4 (gate tag `bsa-lo-container`, log `~/.local/share/ferrix/logs/queue/bsa-lo-container.log` on nazuna). The first time this sentence appears in the pool's logs (about 14,000 runs of the check); the same row passed on rerun (`bsa-lo-container2`). In 49 ARMv7-A boots alternated between main 7f34c2366 and that branch at loads 20 to 45, the branch failed 1 of 22 and main 2 of 27, all three stage 13's wall-clock checks of the rows below, none this one (`bsa-ctl-st-a32-*`, `bsa-ctl2-a32-*`). Cause 1 of FX-0502's list (a runnable task whose processor was not woken) is the shape; the row above fixed one such path. Next: the check's own per-task state printed when it gives up (which task, which processor's queue, whether that processor was idle), so the next sighting names the path. | open |

### red-006

Done; removed from the backlog on 2026-10-16.

| Item | Owner |
|---|---|
| **Done 2026-10-16 (po-fl-cg, branch fl-cg): the check's, not the kernel's.** The sentence is `cpu_check::killed_throttled`'s wait for its program, which it started under `cpu.max 1000 1000000`: printed at the give-up, the waiter had been resumed at the right pc with r0 0 and never made its FUTEX_WAIT in ten seconds -- a millisecond a second shared by three threads need not ever be the waiter's (all three runnable, about 300 ms run each). The program is now seen running before the quota is written, and the kill sent once the quota has run out and every thread is asleep. F-77 did not explain it (pipe-epipe3 failed on 80ce4b387 itself). Measured at host loads 1 to 12, ARMv7-A `test-boot --smp 2`: before, 7 of 142 boots that reached stage 13 on main plus diagnostics only (`flcg-d-*`, `flcg-e-*`, `flcg-g-*`, `flcg-h-*`); after, 0 of 39 on the check alone (`flcg-fix-*`) and 0 of 49 on the whole branch (`flcg-t-*`). The ten-second waits for a running program now print what each part read when they give up. Was: **Open (2026-10-15, bs-a).** Stage 13's cgroupfs self-check stopped an ARMv7-A `test-boot --smp 2` (TCG) with "FERRIX-PANIC stage 13 cgroupfs self-check failed: the program never had both counts moving and its waiter waiting" at 16.2 s, host load 12, on `bs-a-s2` a469b1e1d, whose kernel source is `main`'s (S2 changes only tools; gate tag `bsa-s2-a32s2`, log `~/.local/share/ferrix/logs/queue/bsa-s2-a32s2.log` on nazuna). The first time this sentence appears in the pool's logs; the same row passed on rerun (`bsa-s2-a32s2b`). A check that waits for a program and its waiter to be seen at once, on two emulated processors: the shape of the wall-clock rows of stage 13 above. Next: find the check (`fs/cgroupfs/*_check.rs`) and print what each count read when it gave up. | open |

### red-007

Done; removed from the backlog on 2026-12-09 (d08c). QEMU 10.2.1's Arm system emulators are built on nazuna with TCG plugins, in the tree the plugin was built in (`~/.local/share/ferrix/qemu-build/qemu-10.2.1/build-arm`; links and a README in `~/.local/share/ferrix/qemu-arm-10.2.1/bin`). They are not on PATH: every other Arm gate keeps `/usr/local/bin`'s 9.2.4, and whether 10.2.1 becomes the host's Arm QEMU is the coordinator's. Coverage names them: `FERRIX_QEMU=$HOME/.local/share/ferrix/qemu-arm-10.2.1/bin FERRIX_DRCOV=$HOME/.local/share/ferrix/qemu-build/qemu-10.2.1/build/contrib/plugins/libdrcov.so cargo xtask coverage --arch all --init <busybox>` (the plugin's path below, under `qemu-nazuna-build`, is not on the host). Seen, one traced `test-boot --accel tcg` an architecture on 3fb3443cd, the traces kept outside the tree: `d08c-cov-a64-base`, PATH's emulator, FAILED on "plugin requires API version 5, but this QEMU supports only up to version 4"; `d08c-cov-a64` PASSED (81 s, a 2.1 MB trace); `d08c-cov-v7` (`--smp 2`) PASSED (73 s). Not done: the evidence is not made again; that run is whoever next measures.

| Item | Owner |
|---|---|
| **Open (2026-10-15, bs-a).** ARM coverage cannot run on nazuna, so the AArch64 and ARMv7-A debug coverage evidence (`coverage-aarch64.json`, `coverage-armv7a.json` and their residual and argued files) cannot be regenerated there until this is fixed: `FERRIX_DRCOV`'s `libdrcov.so` (`~/.local/share/ferrix/qemu-nazuna-build/qemu-10.2.1/build/contrib/plugins/`) is built for QEMU 10.2.1's plugin API 5, and the `qemu-system-aarch64` and `qemu-system-arm` on PATH (`/usr/local/bin`) are 9.2.4, plugin API 4: every Arm boot of `cargo xtask coverage` stops at once with "plugin requires API version 5, but this QEMU supports only up to version 4" (`~/ferrix-logs/bs-a/cov-all.log`). Fix: build the Arm system emulators in the 10.2.1 tree and run coverage with them first on PATH, or build the plugin in a 9.2.4 tree. Certification consultant, ledger line 1517 (3)(i). | coordinator (the host's QEMU) |

### red-008

Done; removed from the backlog on 2026-12-09 (d08c). `coverage` gives each gate of its suite 600 s unless `--timeout` is given, and always passes the figure, so a gate's own default never judges a traced boot (`coverage.rs`, `TRACED_TIMEOUT`; a host test holds it, `d08c-cov-check` on 3fb3443cd). Seen on that hash, a traced `test-boot --arch x86_64 --accel tcg`: `d08c-cov-x86` with `--timeout 600` reached `FERRIX-BOOT-OK` at 146.50 s, load 47.2, past the 120 s it was given before; `d08c-cov-x86-120`, the default, passed at 115.07 s at load 17.8. A whole `cargo xtask coverage` was not run.

| Item | Owner |
|---|---|
| **Open (2026-10-15, bs-a).** x86-64 coverage boots exceed `test-boot`'s default 120 s under drcov on a loaded nazuna (load 30 to 60): in `cargo xtask coverage --arch x86_64` on `bs-a-coverage-profile` the five `test-boot` gates, `test-net`, `test-threads` and most others failed on "never printed `FERRIX-BOOT-OK` within 120s" (`~/ferrix-logs/bs-a/cov-all.log`), so the x86-64 debug coverage evidence cannot be regenerated there until this is fixed. Fix: `coverage` gives its gates a timeout of its own unless `--timeout` is given, or runs on a quiet host. Certification consultant, ledger line 1517 (3)(ii). | bs-a |

### red-009

| Item | Owner |
|---|---|
| **Closed 2026-12-12 (claude-cfa), F-75**, by landing 1 of `docs/certification/COVERAGE-ANCHORS.md` (ledger 12296, A4): the evidence names items, not lines, and `carry-coverage.py` has no diff walk; an anchor carries to another file only where exactly one item has its kind, path and digest. Was: `tools/common/gen/carry-coverage.py` carries anchors through a per-file diff and re-attaches a line of a function moved to another file to a line of the same text that stayed (a `}`, an `Ok(None) => {}`): on the kernel split's S1 tree it put a residual brace on `check_machine` and turned `L.iommu.51` "reached" with no run reaching it, with `--check` and `gen-coverage-justification --check` passing (`docs/certification/FINDINGS.md` F-75; the certification consultant's ledger line 1549). Fix: refuse to carry an anchor whose enclosing function changed in the carry (moved, renamed or edited around it), with a test that fails without that rule; `~/ferrix-logs/bs-a/split/carry_moves.py`, the span carry S1 used, is a starting point. Until it lands, a landing that moves functions between files carries their evidence by span and states the requirement-status comparison with main in its commit. | bs-a |

### red-010

| Item | Owner |
|---|---|
| H.SCHED.1 ("every runnable task runs") now rests on a rule no low-level requirement states: a task put on the queue of a processor running its idle task always kicks it (`enqueue`, `kick_after_wake`, `balance`'s push, `pull`), since po5/red-main's `steal_from` no longer lets a neighbour take an idle processor's last waiting task, which used to cover a lost kick. Write the requirement and its check (the certification consultant's advisory, ledger 366, 2026-10-05) | open |

### red-011

Done; removed from the backlog on 2026-10-16.

| Item | Owner |
|---|---|
| **Done 2026-09-30 (os-98):** `test-compositor --arch x86_64` under KVM failed in its submap boot (709072 of 786432 pixels off after `L`), on `main` and alone, about one run in two. Not the layout: `movefocus l` and `movewindow r` both did their work. hyprix's loop read `animating` before the frame, and the move's animation only starts inside the frame, when `Animations::follow` meets the new place; so the frame drew the window where it started, and the loop slept with no frame owed until some other input woke it. A frame now keeps the loop drawing while an animation it started is busy (`src/user/system/linux/compositor/hyprix/src/state.rs`). Ten runs of `--boot submap` under KVM passed at loads of 6 to 13; the negative control, `main` without it, failed the first run with the row's message. | os-98 |

### red-012

| Item | Owner |
|---|---|
| x86-64 stage 10 panics with FX-1012 in about one x86-64 test-boot in 27 (os7c's night, four at once), 1 in 160 (po5-sig, four at once) and none in 40 run alone, "a byte the port received while its line was masked was not read by the service after the conversion" (`src/kernel/core/iommu/check.rs` G3), on `main` 209f037c4 and every tip since N0g (6df835956). This is the "QEMU terminating on signal 15 from pid N" that failed `test-shell --arch all --init ferrousli` six times (batch 20261004T190141Z b0-1, 20261004T175923Z b1-8 and b2-7, 20261004T194624Z-14, 20261004T135748Z-2), `test-shell --init …/busybox.static --arch x86_64` in batch 20261005T114127Z-b0-2 on 3c08d5657 (6.6 s, same last line, same empty-named sender), and 340 of os7c's 9234 night boots (`~/.local/share/ferrix/logs/os7c-night/SUMMARY.txt`); 330 of the 342 such kills in `logs/queue` stop right after "iommu    no vector minted in compatibility format". **Who sent the SIGTERM: xtask itself** (po5-sig, 2026-10-05). G3 loops 0xF5 into the console's port while its line is masked for the conversion; when the `console` pump thread (`fs/terminal.rs` `run_pump`, every 20 ms once anything has read the console) drains the ring before `require_masked_byte_served` takes the byte, the line discipline echoes 0xF5 to the serial port and the boot panics. 0xF5 is not UTF-8, so xtask's `read_lines` (`BufRead::lines()`) ended one line before the panic; the watcher took the closed channel for QEMU's exit, sent `kill -s TERM` (`qemu.rs` `ask_to_stop`) and reported "QEMU exited (exit status: 0) ... before the guest printed". Evidence in `~/ferrix-logs/po5-sig/`: `direct-3-7.bin`, the raw serial of a plain QEMU boot of 209f037c4's image (one of 160 at four in parallel) holding `...1 I/O APIC inputs converted\r\n\xf5\r\nFERRIX-PANIC a byte the port received...`; and a QEMU wrapper (`wrap.c`, SIGTERM sender by `siginfo`) that, with 0xF5 injected after that line, names the sender `comm [kill]` whose parent is `target-po5-sig/debug/xtask test-boot --arch x86_64` (`inject-main.log`, `sig.log`). **xtask half fixed** on branch `po6/red` (e11e8b2f5's reader, kept by po6-red; `po5/sigterm`'s ee2cd25f3 was the same fix): lines are read as bytes, so the same injection boots to `FERRIX-BOOT-OK` (`inject-fixed.log`) and a real G3 failure now reports its FX-1012 panic. **Next, the kernel half:** G3 (and R5's 0xF6 in `check_console_line`, which takes the same ring) must not race the pump thread -- for example hold the terminal's pump off, or count the check byte in the service instead of looking for it in the ring; a certified-item change, so the consultant's OK first | open (N0g's, interrupt remapping) |

### red-013

| Item | Owner |
|---|---|
| **Fixed 2026-10-22 on branch `red013` (agent E), unlanded:** `cargo xtask test-compositor --arch x86_64 --accel kvm` failed on `main` (2f53c54de, cd3f4a9a1; logs `~/.local/share/ferrix/logs/queue/red-013-compositor-2f53c54de.log`, `tk-compositor-cd3f4a9a1.log`): the restart boot's `/etc/killgpu` (`tools/common/xtask/src/compositor/machine.rs`, `KILL_GPU`) never printed `killgpu: stopping gpu`. Cause: the test's assumption went stale, not the product. The script's `held` took an open of `card0` that failed for the compositor holding it, true while `card0` was one open at a time; e06b456b9 ("display: several opens of card0 and a DRM master that can be dropped", 2026-10-18, the first bad commit; the last green runs are of 2026-10-17) lets up to eight opens in, so the script's own open succeeded and `until held` spun forever. Fix: `held` is now one of the compositor's (the newest `hyprix`) descriptors being the `card0` that is there now (`[[ /proc/<pid>/fd/<fd> -ef /dev/dri/card0 ]]`), so a descriptor still on a card that went away does not count and the second kill still waits for the compositor to hold the new card. Gates on the fix: `test-compositor --arch x86_64 --accel kvm` passed (`~/.local/share/ferrix/logs/queue/red013-compositor.log`), `cargo xtask check` passed (`red013-check.log`) | red013 |

(since: landed on develop as d72f791b7, 2026-10-22; the branch is gone from origin's heads.)

### red-014

| Item | Owner |
|---|---|
| **Fixed 2026-10-22 on branch `red-restart` (agent AB), unlanded:** `cargo xtask test-restart --arch x86_64 --accel kvm` failed on `main` 2e6073005 with "the display driver did not come back: /bin/blank never showed its buffer, so nothing held the card" (`~/.local/share/ferrix/logs/queue/driver-polls-restart-main.log`, `driver-polls-restart*.log`). Cause: the test's assumption went stale, not the product. e06b456b9 ("display: several opens of card0 and a DRM master that can be dropped", 2026-10-18, the first bad commit; 2f53c54de is not involved) made `/bin/blank` run `compositor_drm::master` before it shows anything, and that check says `compositor: master-blank` and reads a line on stdin while test-display reads the blank screen. test-restart starts `/bin/blank &` as a background job of the shell, whose read of the console stops it with `SIGTTIN`, so `compositor: scanout` never came. Fix: `hold_the_card` (`tools/common/xtask/src/restart.rs`) starts it as `/bin/blank </dev/null &`; end of file lets the check go on at once. Gates: test-restart, test-compositor and test-boot x86_64:kvm PASSED on a31f77464 (`red014-restart.log`, `red014-compositor.log`, `red014-boot.log`); rebased onto `main` 683a719de, which holds the port_wait change (699ec9834, landed as e7977992d), test-restart x86_64:kvm PASSED again with every driver kill coming back (`red014-restart-portwait.log`, the run consultant ledger 3069 asked for) and check PASSED (`red014-check2.log`) | red-restart |

(since: landed on develop as b3ff44a7f, 2026-10-22; the branch is gone from origin's heads.)

### red-015

| Item | Owner |
|---|---|
| **Closed 2026-12-20 (rv64-max), F-153 filed closed (ledger 12594, 12623).** `set_weight` answers EINVAL where the job takes no weight; test-vfs requires `cpu.weight refused` and 100 under `windows` (`f153b-vfs-rv`, `f153b-vfs-a64` PASSED; control `f153b-ctl` FIRED). Was: **Open (2026-12-20, rv64-max; F-153 reserved by the consultant, Minor, ledger 12594).** `cargo xtask test-vfs --kernel-profile max` fails command 19 of 24 on AArch64 (develop a5d727e12) and RV64 (`feature/rv64-max`): `echo 200 > cpu.weight` succeeds and `cat cpu.weight` reads 100. Under `schedule=windows`, which `max` builds, L.sched.169 says a cpu.weight write shall be refused, and `Job::set_cpu_weight` refuses it (answers `false`, the weight unchanged); cgroupfs's `set_weight` (`src/kernel/extensions/personality/linux/fs/cgroupfs.rs`) ignores that answer and returns `Ok`, so the shell sees the write taken. `object::rehome_check::check_the_weight` checks `Job::set_cpu_weight` alone, never the cgroupfs write. Closes when the write answers with the refusal and a check of the write itself, with a control that FIRED, holds it; `test-vfs`'s step then expects the refusal under `windows`. | rv64-max |

### red-016

Found while landing the Linux-free appliance (0099ae86f) on b8e474c31. Each
red row was run through `gate.sh` on both commits; the complaints are the
same on both. Likely cause, by reading and not by bisection: 2b487b901,
"Separate max kernel services and consolidate kernel mechanisms", which
moved the code both rows measure.

* **`test-ring0-budget`** (`oracle-base-3`, `oracle-direct4-8`): count A and
  count B fell more than 1% below `tools/common/data/ring0-budget.json` for
  `user`, `fast` and `max` on x86_64 and AArch64 (2.4% to 7.8%). To do: lower
  the baseline by measurement. While it is stale, growth up to the old
  figure goes unseen; 0099ae86f itself added 36 to count A on x86_64 and 37
  on AArch64. **Done 2026-12-22:** the baseline is what `dma-refused-base-17`
  counted on 005433d59, and the row is green (`ring0-base-1` on 30b672fa6).
  There is no headroom left: a line more needs its own `rise.ledger`.
* **`check-fatal-alloc --personality user --set kernel_memory=retyped`**
  (`oracle-base-4`, `oracle-direct4-9`): sites in `iommu.rs` and
  `iommu/ivrs.rs` that no instruction of the image carries, with no reason in
  ABSENT. No site is reached after the seal ("0 problems"). To do: give each
  its reason, or drop it.
  `discovery/pci.rs:509` joined them on 2026-12-23, with the kernel-held queues:
  the host reached through the I/O ports, which a build with `dma_queues=off`
  has no code for, since `off.rs`'s `port_host` answers `None`.
* **A red AArch64 hides x86_64**: the row stops at the first architecture.
  With `--arch x86_64` it is red too (`oracle-base-fatal-x86`,
  `oracle-direct4-10`), for `iommu.rs` sites.
* **`test-boot --kernel-profile max` needs `--memory 1024`**: at the default
  size it panics that the machine is too small, on x86_64 and AArch64
  (`oracle-base-1`, `oracle-base-2`). At 1024 both boot
  (`oracle-direct4-max-x86_64`, `-max-aarch64`) and end in
  `FERRIX-BOOT-UNCHECKED`, as a `personality=user` kernel does by design, so
  `gate.sh` reports FAILED for want of `FERRIX-BOOT-OK`.

For the record: 339547789's message says no image changes. It also edits the
shared driver framework (`src/user/system/native/driver/src/virtio.rs`),
which the shipped VirtIO drivers link. By reading, their behaviour is
unchanged, and the x86_64 boots passed.

### red-017

`test-boot --arch x86_64 --accel kvm --amd-vi` is past its 28 s ratchet on
005433d59: 28.64 and 28.46 s (`dma-refused-base-amdvi1`, `-amdvi2`), and 28.33
to 28.40 s in three runs of F-154's fix, which that boot does not reach. All
else in it passes: devmgr starts 4 drivers and none fails. Found while landing
that fix, 2026-12-22. To do: find what grew, or set the ratchet by measurement.

### red-018

An x86-64 `max` kernel on two processors stops in some boots with
"FERRIX-PANIC stage 5 self-check failed: every thread ran on one processor:
work stealing moved nothing" (FX-0502, `sched/check.rs`, `many_tasks`).
Counted on QEMU with KVM, host load about 5, 2026-12-23: 4 of 8 boots of
develop at c84c0352e with the virtqueue's split on top, and 7 of 8 with the
kernel-held queues as well; with four processors none of 8 of either. Every
`max` row boots four, so none showed it. The logs are
`~/.local/share/ferrix/logs/oracle-direct/base-max-smp2-panic2-*.log`. Found
by `held_queue.py`'s `max_refuses`, which booted four until it was mended. The branch is not
the cause, since develop does it, but whether it does it more often is not
told apart by eight boots.

**Mended 2026-12-23** in the check: the scheduler was right. Measured over 8 boots of
`max`, making a thread took 31 us, and the placer gave 946 to 992 of the
thousand to the other, idle processor, which ended each before the next was
made; the one making them was never free to take any. In 6 of the 8 the first
round's threads so ran on the other processor alone, which the check read as
work that did not move. With two processors it now fails only if they all ran
on the one that made them. `max_refuses` boots two processors again.

### red-019

`test-netd --arch x86_64 --init busybox` fails on develop at c84c0352e with
"no ping summary" (`oh12u-netd-dev`), and the same on the kernel-held queues'
stack at 6941fc709 (`oh12v-netd`, `oh12u-netd`, `oh12u-netd2`): 4 of 4 runs
under KVM, 2026-12-23. The guest takes its DHCP lease and prints `PING
10.0.2.2`, and its serial line says no more. The gateway answered about 94 of
the pings, so the network carried them. To do: find whether the row's
deadline, the kill of `netd` or the ping's own end is what is missing.

### red-020

`test-mce-restart-power --arch x86_64 --accel tcg` fails before it boots: "boot
options outside present's permitted set, in no exception for
test-mce-restart-power on x86_64: ferrix.badframes=off" (`spl4-mce-pow` on
1ecafd5ca, `base-mce-pow` on 3cdf9eb88, 2026-12-31). The row passes that word to
show that a `bad_frames = persist` build ignores it, so it needs a line in
`boot-option-exceptions.toml` for `present`. Until then the way a retired frame is
kept across a power cut is shown by no row: **H.FAIL.13**, whose criterion is this
row on a persist build with the word ignored, has no passing evidence of its own,
and L.mm.110 lacks this part of its. The word stays in the row, since ignoring it is
what the row shows. Owner: session n150-endfield, in its next landing.

It is not to be run on `desktop`, a `bad_frames = choice` build that honours the
word: there "boot 2's loader did not keep the frame out from the table and in the
log" is the right answer to the wrong question, seen on a5a53b844
(`fin-mce-pow-desk2`) and on its base 3cdf9eb88 alike (`base-mce-pow-desk3`), so
the ring-0 split is not its cause (consultant ledger 12882, R1). To do: the
exception, with its reason and what it does not show, then the row on `present`.

**Closed 2026-12-31:** the exception is in `boot-option-exceptions.toml`, and the row
PASSED on `present` at the first attempt (`ow1-mcepow`): the frame kept in the event
log, kept out of a cold boot after a power cut, nothing written after.
