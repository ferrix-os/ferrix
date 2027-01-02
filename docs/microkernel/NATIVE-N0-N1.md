# NATIVE-N0-N1: the flag file and the boot authority without `linuxd`, as one design

**Status: reviewed OK IF J1-J11 (ledger 12683, 2026-12-20), folded below; no code** (2026-12-20).
`NATIVE-MAX.md`'s N0 and N1, brought back as one design, as ledger 12636 asks (NM14), with NM1-NM7
folded in. Read with `NATIVE-MAX.md` §1, §2 and §6, and `BOOT-AUTHORITY.md`. **J1 is decided**: the
customer keeps the BIOS appliance separate (NATIVE-MAX D8, 2026-12-20), designed in §6 and
reviewed **OK IF A1-A6 (ledger 12699)**, folded there.

## 1. One derived `cfg` (NM1)

`src/kernel/build.rs` derives two values from `personality` today, in `load_built`:
`ferrix_load_built` (`ring0` for `kernel`, `none` for `user` and `none`, `lift` for the lift's
crates) and `ferrix_shape` (`micro` for `personality=user` outside the lift, `hybrid` for every
other). **Proposal: `ferrix_shape="micro"` for `personality=user` and `none`, outside the lift**,
one line of `load_built`:

```text
let shape = if matches!(personality, "user" | "none") && built != "lift" && appliance != "on" {
    "micro"
} else {
    "hybrid"
};
```

`appliance` is §6's flag: `on` keeps a `personality=none` kernel hybrid, so it builds the BIOS
appliance as it does today.

`micro` then means what the boot authority needs: ring 0 starts the first processes from the sealed
archive, and the hybrid's own code (init and its check, x86-64's signal frames, the hybrid's panic
entries: the 158 shape sites in 8 files) is not built. That closes W4 by the value, not by a site
list. Every boot-authority site is keyed on `ferrix_shape="micro"`; nothing is keyed on
`load_built="none"` or on a `not(ferrix_personality="kernel")` written per site.

**What stays on `personality=user`** (`linuxd`'s, absent under `none`): `linuxd_start`, the
restricted region and `region_check`, the promise check (`check_linuxd_promise`), the lift and its
`lift_core.rs`, seccomp, the restricted entry and exit (`arch/*/restricted.rs`), and the four
restricted-mode flags' `conflicts`.

## 2. The 247 sites (NM2)

`ferrix_personality = "user"` appears 247 times in 40 files at 88c8a27e2. Each is one of:

* **A, the boot authority's**: moves to `ferrix_shape="micro"`;
* **L, `linuxd`'s**: stays on `personality=user`;
* **K, the kernel personality's** (`not(personality="user")` guarding what only the hybrid has,
  such as the framebuffer window and the firmware framebuffer's finder): becomes
  `not(ferrix_shape="micro")`, or stays where `personality=none` should keep the hybrid's behaviour,
  argued per site.

The table is per site, generated from the tree (file, line, the item it gates, its class, the
reason), and its generator's `--check` fails on a site with no class, so a site added later is
classified when it lands. The generator's `--check` runs in `cargo xtask check`, with a T2 row and
a planted self-test, and the table lands in N0's first commit, before any site moves (J11). The
per-file count below is where the reading starts; **the per-site
classes are N0's first work and are not done here**:

| File | Sites | Expected classes |
|---|---:|---|
| `syscall/native.rs` | 22 | A (native calls the boot authority's programs make), L (the lift's) |
| `object/process.rs` | 21 | A, L |
| `user/vmo.rs`, `user/space.rs` | 18, 17 | A (spaces of native partitions), L (`linuxd`'s region) |
| `main.rs` | 17 | A (`first_processes`, `check_user_shape`, `register_load`), K (the framebuffer window, the finders), L |
| `discovery/devmgr.rs`, `discovery/tree.rs` | 15, 11 | A |
| `arch/x86_64/mod.rs`, `arch/mod.rs` | 12, 8 | A, K |
| `first_rows.rs` | 11 | A (the rows judging the first processes) |
| `device.rs`, `early.rs`, `kernel_item.rs`, `discovery/*` | 8, 7, 5, 13 | A |
| `syscall/region_check.rs`, `rehome_check.rs`s, `native_side_check.rs` | 6, 5, 2 | L, A |
| the Linux personality's own (`extensions/personality/linux`) | 10 | L (not built under `none`) |
| the rest (16 files, 1 to 4 each) | 39 | per site |

**And the 9 `ferrix_personality = "none"` sites** (12699 A1), in the same table: `arch/bios.rs`
33, 83, 114, 124 and 141 build the diagnostic and web path whenever `personality=none`, so under
`appliance=off` they would reach `native`; they move to `ferrix_appliance = "on"`. The other four
are the build line's and the composition's (`x86_64/mod.rs:25`, `build_flags.rs:55`,
`kernel_core.rs:54`, `lift_core.rs:42`), classified per site.

`in_ring0_when` for `ferrix-partition-desc` and `ferrix-cpio` (`certification-item.json`) becomes
`["personality=user", "personality=none"]`, since the boot authority reads both in ring 0 under
`none` too (since 2027-01-02 `ferrix-partition-held`, the device table's reader, in the first's place); `kernel_item.rs`'s `use ... as _` lines for them move to `not(ferrix_shape="micro")`.

## 3. The flag file (NM7)

```text
values.retyped = { ..., conflicts = ["personality=kernel"] }   # was requires = ["personality=user"]
values.windows = { ..., conflicts = ["personality=kernel"] }
```

`edf` keeps `requires = ["personality=user"]`: no profile asks for it under `none` (J9).

`conflicts` is the form `requires`/`conflicts` already take (`build-flags.toml` line 87), so the
resolver needs no new rule, only new tests: `retyped` and `windows` with `personality=none` resolve,
with `personality=kernel` are refused, and a control that plants `requires = ["personality=user"]`
back shows the `none` test FIRE. `check-item-boundary.py` refuses `personality=none` at
`target_level = "sc4"` until N6, so no profile may claim the shape before its evidence.

## 4. The boot under `none` (N1)

`boot_authority::run`, unchanged up to devmgr: the frame seals, the partition manager starts with
its sealed, measured partitions, devmgr starts detached. Then, where `personality=user` calls
`linuxd_start::run_with`, `personality=none` calls `boot_authority::seal_native`. Every behaviour
here is keyed on `personality=none`, so `max` is unchanged by it (J4):

1. **The payer** (`mm::seal::note_payer`) only names the job whose frames each report prints
   (`mm/seal.rs:59-63`); nothing pays through it, and after the seal a task with no job draws on
   the pool already (`route`). So `seal_native` names **no job** (J3; ledger 12713 P7): under
   `personality=user` the one payer named is `linuxd`'s partition job (`linuxd_start.rs:425`),
   and under `none` there is no `linuxd`. The report keeps its pool and promise lines; naming the
   manager's and devmgr's jobs would add lines `max` does not print today. No new job.
2. **The seal**: `boot_authority::seal()`, as today.
3. **`watch_refuses_after_the_seal`** (W3) is a check of the seal, not of `linuxd`: it moves from
   `linuxd_start.rs` into `boot_authority.rs` with its CHECKS-ONLY marker, its `checks=on` cfg and
   its K16.9 ids, and runs under both. The move runs `carry-coverage.py`, shows the rewritten file
   key in the diff, and `gen-coverage-justification --check` exits 0 (J8).
4. **A `linuxd`-only description row** (a further partition, `ROLE_LINUX`, `ROLE_FILES`) under
   `none` stops the boot by name, with a check and a control: not refused and continued (J7). The
   manager's sealed set is the whole of the partitions.
5. **`run()`'s hand-over** of the reserved table, the files end and netd's ends: under `none` the
   reserved table stays the boot authority's, and devmgr's files end and netd's ends, meant for
   `linuxd`, are closed, with one boot line: `  native   no linuxd: devmgr's files end and netd's
   ends closed`.
6. **The end of the boot** (J5). Today, once `linuxd`'s start returns, `finish_boot` runs
   `power::finish` (`main.rs:480-491`); under `none` that would turn the machine off with the
   manager running. Under `none` the kernel waits on the partition manager, and the manager's end
   is the kernel's end: then `finish_boot`, as after `linuxd`'s. A requirement, a check that the
   kernel does not finish while the manager runs, and a control.

## 5. Fail closed (NM3)

N0 and N1 land together, so there is no commit at which `retyped` builds under `none` with no
caller of the seal. And whatever lands: **a retyped boot whose boot authority is not sealed at the
end of `seal_native` stops by name** (`mm::seal::sealed()`, which went with its last caller on 2027-01-01 and which this step brings back; under `personality=none`
and `retyped`, a new catalog entry). Not at the end of `first_processes`, which under `max` comes
only after `linuxd` has ended (J5). Its control is a `gate.sh` control with a planted source patch
that removes the seal call, `--expect` on the stop's message, FIRED; no sabotage variable is
compiled into item code, so no build- or boot-selected path in the kernel may skip the seal (J6).

## 6. One starter (NM5)

`discovery/appliance.rs` (706 lines) and `arch::bios`'s diagnostic and web path are compiled under
`not(ferrix_shape="micro")` only. Alone, that would retire the Linux-free BIOS appliance (J1):
`linux_abi=off` requires `personality=none`, which §1 makes micro. **The customer keeps it, separate**
(NATIVE-MAX D8, 2026-12-20), as one new flag in `build-flags.toml`:

```text
[flags.appliance]
why = "the Linux-free BIOS appliance (discovery/appliance.rs, arch::bios's web and diagnostic path): on keeps a personality=none kernel's shape hybrid so they are built, and its boot authority is not; off, every profile's, builds the boot authority under personality=none"
values.off = { allows = ["sc4", "present", "sc2", "none"], lands = "today", built = "yes" }
values.on  = { allows = ["none"], lands = "today", built = "yes", requires = ["personality=none"], outside_claims = true }
```

**Where `on` builds** (A2): on every architecture, as today's `personality=none` kernel does.
`appliance.rs` compiles on all of them and the bios path on x86-64 alone, so an `on` image on
AArch64, ARMv7-A or RV64 is the hybrid with nothing to start: stages 1 to 12, then the power off
it has today. **Its place** (A3): last in `build-flags.toml`'s order, so no existing place on the
build line or in the audit record moves; `build_flags.rs`'s count of flags and the audit word's
places checked; every profile names `off`; `check-boot-line.py` reads it.

**The options' stop is keyed on `all(ferrix_personality = "none", ferrix_appliance = "off")`**
(12699, question 3): under `on`, `ferrix.web` and `ferrix.diagnostic` are the appliance's own. So
a lab recipe that misses `--set appliance=on` stops by name instead of booting the other starter.
The recipe that changes: `tools/common/test/bios.sh` (line 25's options gain `--set appliance=on`,
and line 212's build-line match gains `appliance=on`). So does `tools/common/test/oracle.py`'s
`SETS`, for the appliance started from UEFI (`docs/ORACLE.md`), which the customer asked for on
develop on 2026-12-22 and which is built under the same flag; `ferrix.oracle` joins the options
the stop below names, and `discovery/appliance/extras.rs` goes with `appliance.rs`.

**Tests and controls** (A4): resolver tests (`on` with `user` or `kernel` refused, `on` with
`none` resolved, `on` on a claim architecture refused, `off` resolved everywhere) and one control,
`requires` removed from `on`, FIRED; a check booting `appliance=off` under `none` with `ferrix.web`
and requiring the stop's line, and its `gate.sh` control, the stop's `cfg` widened to catch `on`
too, which an appliance boot then shows FIRED. Its catalog code is one of §8's three.

**`on` shown unchanged** (A5): today's `personality=none` release kernel against `appliance=on`
after N0, by `compare-kernel-images.py`, the loaded bytes equal, on each architecture; the lab's
appliance boot (`bios.sh`) once on the landing hash, PASSED; and `cargo xtask check`'s
`linux_abi=off` clippy run under both values, so neither shape rots.

**Which evidence moves** (A6): LINUX-ABI-SEPARATION §11.11's `off` figures were measured on the
hybrid `none` kernel, which after N0 is `appliance=on`; §11.11 says so, and `native`'s own figures
are N6's. Removing the `off`-only lint allow (3257 (3)) is a precondition for `native`, not for
`on`: the appliance is no argument against it.

`appliance=on` is today's `personality=none` kernel, unchanged: hybrid, the appliance built, no
boot authority, nothing claimed (`outside_claims` refuses it on every claim architecture, an ad-hoc
build of a claiming profile included). Every profile names `off`; the lab's appliance builds pass
`--set appliance=on`, which their recipes gain. One starter holds per image: the appliance where
`on`, the boot authority where `off`, never both. Under `personality=none`
the boot options that name them, `ferrix.web` and `ferrix.diagnostic`, stop the boot by name (the
consultant's ruling, 12683 J2); keyed on `all(ferrix_personality = "none", ferrix_appliance =
"off")`, as above (12699 question 3; 12713 P7), not on micro, since under `max` they are inert
today and a stop there would change `max`, and not on `none` alone, since under `appliance=on`
they are the appliance's own. `ferrix.unisolated` is devmgr's own option
(L.device.58, claimless, carried by every ARMv7-A image) and is not one of them.

## 7. The other profiles unchanged (NM4)

`max` and `fast` are `personality=user`, `desktop` and `present` `personality=kernel`; none is
`none`. So §1's line changes no profile's shape, and every site moved from `personality=user` to
`ferrix_shape="micro"` is equal for them, with one exception: the lift's crates, built with
`personality=user` and `ferrix_shape="hybrid"`. A site in a file the lift compiles (`lift_reuse`,
`certification-item.json`) stays on `personality=user`, and `check-lift.py` already lists those
files. Shown, not argued: the release kernels and `linuxd` of the four profiles, on each
architecture they build for, byte for byte equal before and after (`compare-kernel-images.py`),
and their rows green. **Per commit** (J4): the `cfg` commit (§1-§3) shows the four profiles equal
by `compare-kernel-images.py`, and each N1 behaviour is keyed on `personality=none` or stated as a
change to `max` with its requirement and `max`'s rows.

## 8. Ids to claim before code (NM14, J10)

**L.object x 5** (BOOT-AUTHORITY's block; no new prefix, and `docs/sysml` has none): the
description row's stop (§4 (4)), the closed ends (§4 (5)), the seal stop (§5), the option stop (§6),
and the end of the boot (§4 (6)). §4 (3) keeps K16.9's ids. **Three panic catalog codes** above
FX-0984 (the highest at 88c8a27e2), checked against develop's catalog when claimed: the seal stop,
the option stop, the description row's stop. Claimed with `check-traceability.py --claim` from a
checkout on `docs/native-profile` with develop current, on nazuna (it needs `fcntl`), and named in
the commit. The end marker under `none` is `FERRIX-BOOT-OK` once the rows judge (NM10): no new one.

## 9. Estimate

N0 and N1 together: **18 points** (13 to 28), the per-site table and its generator the largest
part.
