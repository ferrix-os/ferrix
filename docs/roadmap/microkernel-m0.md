# Microkernel M0 — the build flags, the baselines, the checks  ·  *≈ 45–60 points*

The first stage of the switch to a certifiable microkernel
(`docs/MICROKERNEL.md`, §8). M0 moves no code out of ring 0. It builds what
every later stage stands on: one source that builds three kernels by
compile-time flags, the performance baselines the switch is gated against,
and the certification groundwork that must be true before anything larger is
sized or bought.

**Exit:** `cargo xtask check` builds the `present` and `desktop` profiles on
all three architectures and validates `max` and `fast` statically; every
kernel prints its flag set on its boot line, computed from its own `cfg`s,
and the gate compares it with its profile; §7's performance rows have a
method, a frozen baseline on a named commit and a negative control each; and
the standards' clause table and the research of 2026-10-13 are checked
against their sources and corrected, with no later stream sized before that.

**Size:** `MICROKERNEL.md` §8 gives M0 15 points for its records, rows and
checks; the configuration system adds about 30 to 45 of §12.3's 40 to 80.
Both are *guesses*.

**Reviews:** the configuration system's design passed the certification
consultant's review (ledger lines 914, 925, 931 and 941, all conditions
folded into `docs/BUILD-FLAGS.md`), so its code may start. Two pieces get an
item review of their own before code: the fast path's move from a boot
option to a flag (`BUILD-FLAGS.md` §3, BF6), and moving Zenbleed's and GDS's
fixes out of the `mitigations` flag (§3.1, DF6). Every landing that touches
the item goes through the consultant as `docs/CONVENTIONS.md` says.

## The three kernels M0 sets up

| Profile | Shape | Claim | Buildable after M0 |
|---|---|---|---|
| `present` | hybrid: today's tree | today's targets (EAL5+, DAL C, Class C, EN 50716 SIL 2), until M5's flip | **yes**: today's reference configuration |
| `desktop` | hybrid: the Linux layer and btrfs in ring 0 | none | **yes**: the customer's machines |
| `fast` | microkernel | IEC 61508-3 SC 2 / ISO 26262 ASIL B | AArch64 since 2026-11-05 (4d8242298); x86-64 refused by `personality=user`; written for M0 as: validated statically, refused by `lands` until M5 |
| `max` | microkernel | IEC 61508-3 SC 4 / ISO 26262 ASIL D | AArch64 since 2026-11-26 (dc3160b29, ledger 10916, 10927), at level none held to sc4; x86-64 refused by `built_on` (`schedule=windows` and `kernel_memory=retyped` are built on AArch64 alone) |

## The work

### A. The build-flag system (`BUILD-FLAGS.md` §6)

1. The flag file `tools/common/data/build-flags.toml`: thirteen flags, each
   value's allowed levels (standard by standard), `requires` and
   `conflicts`, the `lands` stage of each value, the levels as full target
   sets, and the boot-option registry with the values each profile permits.
2. The four profile files in `tools/common/data/profiles/`, every flag set
   explicitly, with the build settings that change code without a `cfg`
   (Cargo profile, toolchain, RUSTFLAGS and codegen, the link mode per
   architecture).
3. The resolver in xtask: `--kernel-profile`, `--set` (an ad-hoc build, no
   claim), `cargo xtask flags`; rustc's `--check-cfg` generated from the flag
   file and `unexpected_cfgs` denied.
4. `mitigations` moved onto the new scheme (`ferrix_mitigations="off"` in
   place of `ferrix_mitigations_off`), `build.rs`'s link-mode choice with
   it; **byte-identical images** are its check.
5. The kernel's boot line, computed from `cfg!` constants, which is also
   the start-up configuration audit record (FAU_GEN.1 b); the gate compares
   it with the profile file and ties the image's hash to the run.
6. The profile rule in `check-item-boundary.py`, with
   `certification-item.json` gaining the levels, the flags' and components'
   levels and `present` as the reference configuration.
7. The checks, each with a planted negative control: no `ferrix_` cfg in any
   crate but the kernel's; no read of an undeclared boot option; a `--set`
   build refused; a below-level value refused in a certified profile
   (`program_barrier=session` in `max`, `runtime_trades=game_mode` in
   `fast`); the `present`/`sc2` pair incomparable; `desktop`'s boot line
   naming its light values.
8. `checks=off` as an ad-hoc build, built by `xtask check` on every
   architecture so it cannot rot.

### B. The flags whose second value lands in M0

BF6's and DF6's item-review notes, and the plans for `smt=off`,
`ssbd=on_request` and `program_barrier=session`, are in
`docs/microkernel/M0-B-PROPOSALS.md` (2026-10-14, for the consultant).

* **`ipc_fastpath`** replaces the boot option `ferrix.fastpath`, under the
  customer's rule of 2026-10-02 (`max` off until a coverage run has measured
  the fast path and its vulnerability-analysis entry exists; `fast` and
  `desktop` on). Its own item review first (BF6): L.x86_64.159 and .161
  restated, the composition-root hook, stage 9's line, the gate rows that
  pass `--kernel-option ferrix.fastpath=on`, the controls fired again,
  coverage per profile.
* **`smt=off`**: the kernel parks each core's sibling threads itself, after
  the setup a parked thread needs (CR4.MCE on Intel), found from CPUID's
  topology leaves; a boot check counts one running thread per core, with a
  control that starts a sibling.
* **`ssbd=on_request`** (`desktop`): SSBD per thread, written at a switch
  only when it changes; `PR_GET_SPECULATION_CTRL` truthful in every profile.
* **`program_barrier=session`** (`desktop`): barriers between login
  sessions' domains only, under `BUILD-FLAGS.md` §3.1's rules. F-64, which
  it waited on, is fixed on `main` (505c5aa1b, 2026-10-21).
* **Zenbleed's and GDS's fixes** leave the `mitigations` flag and stay on in
  every profile (its own small review, DF6).

### C. The performance baselines (`MICROKERNEL.md` §7)

Each row with its method written first, five boots a side, the matched CPU
model and mitigations, a fail rule and a negative control (an injected delay
of known size). Measured on nazuna (AMD Zen 5, no PCID) under the gate's KVM,
with the gate's CPU model passing through IBPB_BRTYPE, ERAPS, SRSO_NO,
SRSO_USER_KERNEL_NO and BTC_NO:

* the bare Linux call (`getppid`), re-measured on a named commit and
  **frozen** as the baseline for the restricted-mode rows (357 ns on
  2026-10-10);
* `fork` + `exec` + `wait`, `mmap`/`munmap` churn, a page-cache miss end to
  end, signal delivery, `futex` wake;
* the 4 KiB block read, re-measured (300 to 844 us on 2026-09-27; target
  under Redox's 80 us);
* warm `rustc hello.rs`, the cold `test-rustc` run and its call count, the
  self-host build;
* Chrome's network bench, the compositor's frame time, `test-unity`.

Each row's method, command, baseline, control and what is still owed:
[Microkernel M0's performance baselines](microkernel-m0-baselines.md).

### D. The load ratchet

A check in `xtask check` that reports the `load` ring's size per landing,
so the lift's size stays visible while feature work keeps landing in it (the
customer: allowed as now). It reports growth and does not fail on it; a
planted file is its control.

### E. The certification groundwork

* **The clause table** of `MICROKERNEL.md` §6.5 checked against the
  purchased standards' texts (IEC 61508-3, ISO 26262-6 and -8, EN 50716,
  DO-178C with DO-330 and DO-333, CC:2022 parts 2 and 3), each row's clause,
  table, grade and level confirmed or corrected. **No later stream (V1, V2,
  T1, F1, F2) is sized before it.**
* **Done 2026-10-13** (`docs/microkernel/RESEARCH-CHECK.md`: 56 claims, 42
  confirmed, 9 corrected, 5 unverified; corrections folded into
  `MICROKERNEL.md`). **The research of 2026-10-13** checked against its sources
  (`MICROKERNEL.md`, *Sources*): CC:2022's ADV_SPM.1 "entire TSF" reading,
  Arm's Lock-mode ratings and the A78AE manual's facts, seL4's AArch64
  proofs, Ferrocene's qualifications and targets, Verus's compiler pin.
* **A CI build of `core` and `item` with Ferrocene's compiler**, so no Rust
  feature newer than Ferrocene's creeps into the code to be certified.
  **Built 2026-10-14 against upstream Rust 1.95.0, not yet with Ferrocene's
  binary**: `cargo xtask check` (alone: `cargo xtask check-ferrocene`) runs
  `tools/common/check/check-ferrocene-rust.py`, which type-checks
  `ferrix-kernel` and the item's library crates (ferrix-btrfs,
  ferrix-btrfs-write, ferrix-fallible, ferrix-sync) for the three kernel
  targets with Rust 1.95.0, the upstream release Ferrocene 26.05.0, the
  newest, is built from (its `release/1.95` branch's `src/version`; 26.08 is
  still "upcoming" in its release notes), with `RUSTC_BOOTSTRAP` cleared and
  every `#![feature]` refused, and names each error's ring. Ferrocene's own
  binaries need a login at `customers.ferrocene.dev` (`releases.ferrocene.dev`
  answered HTTP 302 to it on 2026-10-14), so **the real Ferrocene compiler is
  owed by the customer's subscription** (the Individual seat is enough for
  this build; `RESEARCH-CHECK.md` §9, route A); the script then runs it
  through criticalup in place of `rustup run`. The kernel is one crate, so a
  load file's newer feature fails the step too. Its control, a 1.97 API
  (`u64::bit_width`) planted in the item file `random.rs`, fails it.
* **The Pixel 7's cores**: read MIDR_EL1 on the device to confirm Cortex-A78,
  for early barrier, CSV2 and timing measurements. **Not read yet**: on
  2026-10-14 no phone was attached, `adb devices` listing none on the
  Windows PC (the Android SDK's platform-tools) or on nazuna. The read is
  `adb shell cat /sys/devices/system/cpu/cpu*/regs/identification/midr_el1`
  and `/proc/cpuinfo` (no root), filed as a measurement in the mode
  "Android host, not Ferrix" (ledger 959).
* **The boards** (the customer: about €200; a used Orin Nano was €450):
  **the Pixel 7**, already owned, for the A78 family's measurements, and
  **no board bought in M0**: a CIX P1 board (Orange Pi 6 Plus 16 GB,
  or a Radxa Orion O6 or O6N) at M3 if one costs about €200 to €230 then,
  for AArch64 bring-up with a real SMMUv3 and UEFI, and QEMU's SMMUv3 until
  then (`MICROKERNEL.md` §6.5; the O6 costs €353 and up in Europe). The Lock-mode evidence platform (the VEK385 or another) is deferred
  until funded; its open facts stay as RC4 left them (ledger 957). On the
  boards only ad-hoc or `desktop` builds run, the boot line says, where Ferrix does not drive the board's IOMMU (the Pixel 7's; a CIX P1 board's SMMUv3 is driven), that it is not driven, and says `profile=none level=none` (or `desktop`),
  and their logs are filed as measurements, never as gate rows or FIRED
  controls (OB4, ledger 958). Figures from the Pixel 7 are taken with Ferrix on the phone itself, not as a crosvm guest, and each log names its mode (ledger 959).

## What the customer does in M0

* **Send the first two contact messages** (drafts in
  `~/.local/share/ferrix/microkernel/contacts/`): an accredited
  certification body for the pre-assessment, and Ferrous Systems for
  Ferrocene. Proofcraft follows in M0 to M1.
* **Buy the standards' texts** that E's clause check needs; they are not in
  the tree.

## Order

```
records (done on the branch)
  └─ A. flag system ──┬─ B. ipc_fastpath (own review)
                      ├─ B. smt, ssbd, Zenbleed/GDS (own review)
                      └─ B. program_barrier=session (after F-64)
C. baselines   ── in parallel, on an idle host
D. ratchet     ── in parallel, small
E. groundwork  ── in parallel; the clause check waits on the texts
```

A, C, D and E can run as parallel streams split by file ownership
(`docs/CONVENTIONS.md`, *Splitting one piece of work across several
agents*); B waits on A.

## Where it stands

Planned, 2026-10-13, on branch `microkernel-plan`, with nothing built
then. The plan (`docs/MICROKERNEL.md`) and the flag design
(`docs/BUILD-FLAGS.md`) passed the certification consultant's reviews with
every condition folded in (ledger lines 812 to 941, and 950 for landing);
each kernel mechanism, the `ipc_fastpath` move and the Zenbleed/GDS change
still get their own reviews before code. The customer, 2026-10-13: "ok go
with m0".

A and D done (branch `m0-flags`, 2026-10-13 and 14): the flag system and
the load ratchet, as `docs/BUILD-FLAGS.md`'s "Where it stands" lists,
passed by the certification consultant's landing review (ledger 1039, its
five conditions met). B's values are declared and build as stand-ins in
`desktop` until their own landings.

**On `main`, 2026-10-21 (`40996829f`).** A and D landed on 2026-10-17
(d98ab2314, b91a85311), rebased with conflicts and checked again under the
consultant's OK IF (ledger 2208). E's research check (5d680dc51) and the
Ferrocene-version type-check (e56d1a75c, upstream Rust 1.95.0; Ferrocene's
own compiler is still owed by the customer's subscription) are on `main`.
Of B, the two fixes `smt=off` waited on landed on 2026-10-21: F-73, every
x86-64 processor setting `CR4.MCE` (d9c93c7c9, with `test-mce`), and F-64
(505c5aa1b). The plan for `smt=off` is restated for code and reviewed (OK IF,
ledger 2563, parent H.TRAP.19; 044e263d9), and has no code. The move of
`ipc_fastpath` to a flag, `ssbd=on_request`, `program_barrier=session` and
the Zenbleed and GDS change are not built. Of C, the tooling landed on
2026-10-21 (`bench-rows`, 40996829f, [its page](microkernel-m0-baselines.md)):
no baseline is taken on a named commit yet, because the gate host was never
idle. Nothing on `main` records the Pixel 7's cores as read, and no board is bought.

**M1** (`docs/MICROKERNEL.md`): the designs of K5 (wait on a user address),
K6 (kernel-attested sender identity), K7 (charging that follows the client),
K10 (timer objects) and K12 (a job's reserved frames and kernel heap) are on
`main` with the consultant's OK IF (2026-10-19), and their requirement ids,
call numbers and panic codes are reserved (f5c048964). Their code is on the
branches `mk/k5`, `mk/k6`, `mk/k7`, `mk/k10` and `mk/k12`, none of it gated;
about 33 of the program's about 70 points were spent at the wind-down of
2026-10-19 (`docs/BACKLOG.md`).

**The overnight run, 2026-11-03 to 2026-11-04** (the customer's order: work on
everything that makes Ferrix a microkernel until 13:00). The first landing is B5's orphan step (b4a6b3ff9, 2026-11-03,
`docs/microkernel/B5.md`): a `xtask check` step
(`check-evidence-homes.py`) failing a core or item requirement that only checks
leaving with the load verify, 135 ids on its list (70 after class A, bd64fc419; 69 at 1fcd9afb2) and 299 more on a ratchet,
two gated controls. Landed by 02:47 on 2026-11-04: K6 (kernel-attested sender, 671ad76a8), `smt=off` (b8a57534b) and F-91 (an ended process gives its memory back, 95e5e0e1c), each with its derived files; K17's high-level requirement and K9's scheduler ids are reserved (7818d5b82); B5's class A re-homing (3e6bc2f0e, 27ed2c039, 4fb6e5fa3, bd64fc419, 2026-11-04): the orphan list falls from 135 to 70 ids, 65 re-homed to core or item checks and 18 of the 135 moved to class B, with a BACKLOG row for the `linux_abi=off` rows B5's checks owe; mk-ci's cut M3 (05347c1a3, 68b54b00c: the kernel's lint directories without incremental state, 6,885 to 511 MB per check, control fired) and `gate.sh` keeping xtask's incremental cache in its trim (276f2fde8); **K10 (9f99d9cd5), K4 (landings 1 and 2, 694ab07a8 to 50487ef7c), K5 (4472c8239), K2 (slices A and B, 4d0a661ee, 7908891c0) and K3 slice A (pager-backed VMOs, 46fafb730)**, each with its design text and derived files, up to df6a06e6f (2026-11-04, the consultant's rulings at ledger 6355 to 6365); B5's list at 69 ids (`drivers.slice`, 1fcd9afb2); `gate.sh`'s requeue, and why the pool went back to five slots (27f314070); **K8 and K14 §2 to §4** (device authority by handle, sealed and measured images; 28ae06a61 to 40ad1851b, with the consultant's J.3, J.5 and J.6 of ledger 6426), the second id block of mk-authority (K16, M8's kernel half; 1231194d7), the tests' GPU work pinned to the RTX 3090 and a pin that selects nothing failing (6467a26fc, 9f15630d7), and a kept incremental cache going after an hour unwritten (d8928fdc4), up to 40ad1851b; mk-ci's cuts to the check and the gate hosts (clippy settings at once, side workspaces without incremental state, `gate.sh` trimming a slot's caches; e1725720e, a532f7d6e, f7034b37a, 2026-11-04) are in. `develop` is b7338d734. The rest of the M1 and K2 to K4 stack is rebased onto
`develop` on the local `feature/mk-base` (K7, K12a and K12b are still unlanded; K2, K3 slice A, K4, K5, K6, K10 and
`smt=off` have landed), ungated; `feature/mk-reserve` (`bfc8a5f00`) reserves the id blocks of the other
four agents' work (K13, K15, K1, K11, K17, `linuxd`, K8, K14, K16 and the
partition manager). This page is updated as those land.

**`fast` and `max`, what still refuses them:** [`FLIP.md`](../microkernel/FLIP.md), a plain checklist. Landed 2026-11-05: level none held to a target, `built_on`, a signed slot at level none, linuxd on AArch64 (9b5fa6957); `schedule=edf` dark, `lode`'s reload a build value (fb32c5f77). **Since 2026-11-05 `fast` builds on AArch64** (4d8242298: its six values are `built`, at level none held to sc2); since 2026-11-26 on x86-64 too (FLIP.md, ledger 10492); `max` builds on AArch64 since 2026-11-26 (dc3160b29, ledger 10916, 10927: `schedule=windows` and `kernel_memory=retyped` are `built` there, at level none held to sc4, no timing claim) and is refused on x86-64 by those two values' `built_on` (FLIP.md, *Where it stands*).

**Landed 2026-11-05, on the lift (14ccf6a64):** K16's audit (153b65ce4), K14 §5's grant (cf83b1791), `btrfsd` under `fs=server` and `netd` (c4d607c44), further Linux partitions, partial (bfb1026a0), M6's cuts and gate (6a8c566f7), K16's seal under `kernel_memory=retyped`, no claim (dc87e598a), and the virtio self-check out of a user kernel (d787152e7). All are dark in `present` and `desktop`, and neither `fast` nor `max` builds yet. Ring 0's size under `personality=user`, x86_64, a debug figure: 63,046 product lines in the files rustc reads, 60,586 by a brace walk of what no cfg rules out, which is no evidence; neither is M.7's release figure. Open: an unexplained fault under `retyped` (BACKLOG, ledger 6956 SX.2), `fs=server` on AArch64, L.object.329-333 to M7, `desktop`'s symbol comparison, a user-kernel row for a real device's out-of-domain write, and K8.4's restart row.

Branch-only milestones in the agents' notes (02:00 on 2026-11-04; unlanded, ungated
unless said): on the local run branches, unlanded and ungated (the agents' notes of 2026-11-04 10:15, not `develop`): `feature/mk-land2` (develop plus K7, the compare command and K3B, joined as `mkb2-k7` and `mkb2-k3b`; K12a/b, DF6 and BF6 are to be rebased on top; BF6 is NOT YET W1 to W9); `feature/mk-m2` (K15 and K13 joined as batch `mk-m2-kk-b1` at 31a6d3bcf on the consultant's OK IF, ledger 6438; being rebased onto the K8/K14 stack with a measured `process_make`; K3b on `feature/mk-m2-k3b`); `feature/mk-restricted-land` (953a72373, K1, K11 and K17 on `develop` without K7, checks and 73 controls queued; K9 §1 on `feature/mk-restricted-land-k7`; ledger 6282 held K1 and K11 at NOT YET R1 to R8); `feature/mk-lift` (`linuxd`: `test-shell`, `test-btrfs`, `test-net`, `test-vfs`, `test-threads` through `gate.sh`, and by hand `test-chrome`, `test-yserver`, `test-settings`, `test-apps` and `test-steamcmd`; Wine 32 is blocked by K11's layout; `test-selfhost` needs a longer limit); `feature/mk-boot` (boot authority, the partition manager, `btrfsd`, M6 cuts and `netd`, current with `mk-lift`, landing inside `mk-lift`'s as its own commit, ledger 6343; `PROCESS_CREATE` and `PROCESS_START` are out of the micro kernel there) and `feature/mk-k8b-devel` (K8b, the consultant's K.1 to K.6 met, `k8cd-check` running); and `feature/mk-perf` (the restricted-exit levers: CPUID, wake under the lock, unmap skip, a window unmap that names its leaves; ledger 6421 OK IF U1 to U6, U4 to U6 owed; its paired Linux-program figures, five boots on a loaded host (load 22 to 44), minimum ratios against the hybrid kernel: `getppid` 630 against 120 ns (5.25x), `mmap`+`munmap` 2,030 against 1,250 ns (1.62x), a touch 2.36x, a signal 2.28x, `futex` 3.07x, fork+exit 1.35x, fork+exec 1.38x, a miss 1.19x; **branch-only and noisy, a busy SMT sibling makes `getppid` bimodal at 630 and 830 ns, and none is a baseline**; the lazy fault exit is parked on `feature/mk-perf-fault-lazy`, ledger 6458, and removing the TS flag work is NOT YET, ledger 6464). The id blocks of the run (`feature/mk-reserve`) are on `develop`. Landed since, 2026-11-04 (776b56a6e, rows through gate.sh): K15 and K13 (d89c2b59f), K7 (5cfea606c), `cargo xtask compare` (e450fe51a, no clean full run yet), K3 slice B (9a5745c01), hyprix's busy cgroup, test-init on ARMv7-A, FX-0916's ended case (fl-087), a native process built in its `Arc` and `fire_timers` in place (F-101, mitigated). Then, on the night of 2026-11-04 to 05, each with its rows and controls through gate.sh: K1, K11, K17 and the ASIDs (cb2672199), K3b and K13's ticket case (f487fa8ff), SUD (fb568b5ba), the copy miss (1744cbb53), K12a and K12b (d121827e1), DF6 (68e6d48ad), BF6 (feb49e695, `desktop` on the fast path), M5's lift with boot authority (14ccf6a64: linuxd built from the load's one source; accepted dark at level `none` with no flip, ledger 6923: dark but for `.route` in `copy_to_user_through`'s present path, in `present` and `desktop` too), K16's audit (153b65ce4), K14 section 5 (cf83b1791), btrfsd and netd (c4d607c44), further partitions (bfb1026a0), and Bare's harness, B5's check host (1aa9bffbb: 23 ids home in the item, for `present` and `desktop` only until a caller is built in a user image). M6's cuts and K16's seal are still being landed; the flip of `fast` and `max` is not on this list and owes BACKLOG's rows.

**Landed 2026-11-06 to -13, on `develop` 2e54146d5:** the crate split's S0 to S5b (`docs/microkernel/CRATE-SPLIT.md`: the optional parts are crates under `src/kernel/extensions/`, the Linux personality among them since 7c8b87c99), and the core without its extensions (`docs/microkernel/CORE-WITHOUT-EXTENSIONS.md`): E1 (49bd1ae9e, a9751d012, its debt 9f98c414f), E1b `board_glue` (f1b316fc1), E2 `ferrix-errno` (f905979de) and E4 `ferrix-cgroup-model` (3710a973d); E3, E5, E6, E6b and E7 are not built. The branch list above is the agents' notes of 2026-11-04 and was not rechecked on 2026-11-13: K7, K12a/b, K13, K15, K1, K11, K17, K3b, DF6, BF6 and the lift are on `develop` since 2026-11-04 and -05 (the status row's list).

**Landed 2026-11-13 to -26, on `develop` e29336d25** (the first section of [where it stands](where-it-stands.md), and `FLIP.md`'s *Where it stands* for each row and ledger line): `max` builds on AArch64 (dc3160b29: `schedule=windows` and `kernel_memory=retyped` built there), `fast` on x86-64 as well (b6ce564c8), WZ.6 (5d2f9aa34), K16.5's `check-fatal-alloc` (7d834793a), and F-121 to F-130, found and closed on 2026-11-26. What still refuses `max` on x86-64 and what is owed before M5's flip is `FLIP.md`'s list.
