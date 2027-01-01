# What refuses `fast` and `max`

A checklist, with a next step per line and no owners. Reviewed as ledger 7011 (O, S, B, R, LV), internal
review, not independent verification (F-27). No line here claims a certified level: the evidence comes in M7.

## Three words

* **`built`**, per value and architecture: this value's code is real and its rows pass on QEMU, accelerator
  named, no timing claim. `built_on` in `tools/common/data/build-flags.toml` says which architectures.
* **The profile builds**: every value `built` for that architecture, and the profile's image rules met.
* **M5's flip**, with M7's evidence: the in-kernel load's claim moves. Every "before the flip" in BACKLOG
  means this one unless the table below moves it.

`desktop` stays hybrid and `present` stays as it is, whatever happens here.

## What a `fast` row spends (ledger 7126 L1.3)

Its loader starts only a verifying slot, so each image built for it signs one leaf of the development key `dev-slot`, a tree of 2^15, whose log held 84 lines on 2026-11-05. Each sweep leaves the log's line count here. SIGNING's 50% alarm is not in the soft signer yet (BACKLOG). A row of `fast` on CI needs `ci-sign` and its anchor first: `docs/SIGNING.md` §6.5.

## What `cargo xtask flags` refuses today (9ebe69358: `fast` builds on AArch64; on x86-64 too since the x86-64 flip of 2026-11-26; `max` builds on AArch64 since its flip of 2026-11-26, ledger 10916, 10927, 11008, and on x86-64 since 2026-12-09 as a development build outside its claim)

| Profile | Value | `built` | On which arch it fails | Next step |
|---|---|---|---|---|
| both | `personality=user` | `yes`, x86-64 and AArch64 (`built_on`) | ARMv7-A: in no claim (7016 B.1) | Flipped at 9ebe69358 (ledger 7363, 7485). BACKLOG 603, the paced fetch, traced and fixed 2026-11-26 (ledger 10333, F-126): linuxd's bridge ended its "port out" carrier on a bell refused as full, and the net driver was never rung again; now the bell is dropped and counted. Under `fast`'s values ad hoc on x86-64 KVM, `test-net` 6 of 15 failed before (`n27c-p-*`, each with the bell line), 10 of 10 PASSED after (`n27c-f6-net-x86-*`, five with bells dropped), AArch64 TCG under `fast` 3 of 3. The four earlier sightings (`mkf-s3-net`, `mbl-g5e-net`, `mbl-g7-c1-net`, `mkf3b-net2-x86`) each printed the bell line. x86-64 joined `built_on` on 2026-11-26 by its own data-and-test commit (ledger 10492): its sweep is the table *`fast`'s x86-64 sweep* below. What it made buildable: `fast` on x86-64; LV.2's `x86_64-uefi-pc` family, already in `fast.toml`'s `slot_families`, now reached, right at level none; above none `check-item-boundary.py`'s profile judge refuses a slot family outside `claim_architectures` (2858-2862, ledger 7011 LV.2), so raising `fast`'s level with `claim_architectures = ["aarch64"]` fails `check` until x86-64 joins the claim; 7485 D.1 (a). K14's held arm on VT-d and AMD-Vi (10291 K10) is due with K14's landing, not on develop yet. The bridge's "port in" (F-127, reserved, parked) costs latency, not a row, there as on AArch64. B.3 on that hash, `mkf3b-*`: `test-flags`, `test-linuxd`, `test-init`, `test-shell`, `test-vfs`, `test-threads --smp 2`, `test-seat`, `test-btrfs` PASSED on x86-64 KVM and AArch64 TCG; `test-net` on x86-64 FAILED 1 of 4 (above); B.3's controls re-FIRED per architecture: `mkf3b-tables-*` (5714 (16), case 52), `mkf3b-r5-*`, the copy-miss row's `mkf3b-copymiss-*`. AArch64's shim and linuxd build and run there (the old 144 errors are gone). `max` is refused by its other values |
| both | `fs=server` | `yes`, x86-64 and AArch64 | ARMv7-A, as `personality=user` | Widened at 9ebe69358 with B.3's rows on its hash: `mkf3b-btrfs-*`, `mkf3b-restart2-*`, `mkf3b-init-*` PASSED |
| `fast` | `partition_speculation=partition` | `yes`, x86-64 and AArch64 | | Flipped at 9ebe69358. Host: `syscall::region_check` on a Bare caller, every image (7184 B4.1). None at an exit: the regions line, held by `regions_problem`, `mkf2j-c-partition` FIRED. One at a partition switch: cases 193, 194, `domains.rs` (ledger 7216 T.1, 7249 N.1), which replace 7011 B.4's `test-netd` for this row; `test-netd`'s second partition stays M8's. No shipped job is marked (`JOB_SPECULATION_DOMAIN`), so every switch between spaces takes the full barrier, safe and stronger than the flag says; partmgr marking is an M5 row |
| `max` | `partition_speculation=exit` | `yes`, x86-64 and AArch64 | | Flipped (ledger 10144), rows ad hoc, below (*`max`'s ad-hoc values*). The regions line says `exit` and 51 barriers on 51 exits, x86-64 KVM; AArch64 TCG reads the same count, of barriers decided and none issued, labelled "(decided: this processor model has no barrier to issue)": TCG measures no speculation, and the real core's row stays BACKLOG's (*AArch64's restricted exit on a real core*). The swap (the exit's barrier skipped) FIRED on both, case 82; the regions line made to say `partition` FIRED `regions_problem`. nm: `partition`'s `switch_barrier_offered` out, by the gate, with its plant FIRED. `exit`'s own barrier is inline at `restricted_left`: no symbol of its own |
| `fast` | `restricted_fastpath=on` | `yes`, x86-64 and AArch64 | AArch64 holds no fast path: the general way, as its `why` says | Flipped at 9ebe69358. Code review given (ledger 7216). 6747 (2b)'s "drops the word term" withdrawn (7275). V.1-V.9, G.1, Z2-Z4 built: K1 §7.1's table, `check-linuxd-binary.py`, `check-kernel-shape.py`'s absent symbol. Rows on the flip's hash: `test-linuxd`, `test-threads --smp 2`, `test-shell`, `test-rustc` (x86-64) PASSED. nm: `ferrix_syscall_fast` and `fast_check` in under `fast` on x86-64, out under `off`, none on AArch64. `L.x86_64.272`-`.275` tagged, out of the baseline, with `.282` split from `.275` (7363 F.4); the anchors are the 20 units of 7363 (7008's "six" was never counted); coverage carried, none dropped; VULNERABILITY-ANALYSIS's entry (7249 (2), 7008 (4)) |
| `max` | `restricted_fastpath=off` | `yes`, x86-64 and AArch64 | | Flipped (ledger 10144), rows ad hoc, below. The general path: `test-linuxd`, `test-threads --smp 2`, `test-shell` PASSED on x86-64 KVM and AArch64 TCG, `test-rustc` on x86-64. nm by the gate (`check-value-symbols.py` in `test-kernel-shape`): `ferrix_syscall_fast` and `fast_check::restricted_fast_counts` out under `off`, development and release, both architectures; in under `on` on x86-64, out on AArch64; the plant (build.rs giving the code `on`) FIRED |
| `fast` | `fault_ahead=on` | `yes`, x86-64 and AArch64 | | Flipped at 9ebe69358. B.6: E1 and E4's W+X built, controls FIRED; E3 on and off (`mkf3c-cont`, `-cont-off`, `mkf3f-threads2`, `mkf3c-threads-off`). E4's foreign half by argument, A6 a BACKLOG row at linuxd's first adoption (7275). nm: `fault_around`, `write_ahead` in `linuxd` under `on`, out under `off`, by the gate since ledger 10144 (`n27c-r-shapein-*`). **F-122, closed (ledger 10178)**: E3's walk control (`write_ahead`'s room ignored) stopped firing at 4120b4def, the walk's end moved among a fault's pages by the program's own charges; no charge past a limit seen. The walk now ends at each of the eight places, and the control FIRED on x86-64 KVM and AArch64 TCG (`n27c-g-room-*`), the walks PASSED under `on` and `off` on both |
| `max` | `fault_ahead=off` | `yes`, x86-64 and AArch64 | | Flipped (ledger 10144 X7), rows ad hoc, below. B.6's off half as amended by 10144 X7, which withdraws "the walk's control silent": `test-threads --smp 2` and `test-container` PASSED under `off` on x86-64 KVM and AArch64 TCG; nm by the gate: `fault_around`, `write_ahead` out of `linuxd` in the development and release builds on both, in under `on`, the plant (build.rs giving linuxd `on`) FIRED on both. The walk control was dead under `on` as well, `on`'s, F-122, closed since |
| `fast` | `schedule=edf` | `yes`, x86-64 and AArch64 | | Flipped at 9ebe69358: `test-flags` both, AArch64's `test-shell`, `test-threads --smp 2` PASSED; `test-kernel-symbols` re-read (`mkf3b-sym-*-present`). The fast path's decline on a channel: case 197, `restricted-check`, with its control. nm: `ferrix_sched_edf` in under `edf`, out under `fair`. `G.1`'s generic set over all three tiers with `windows` |
| `max` | `schedule=windows` | `yes`, AArch64 and x86-64 (`built_on`; x86-64 since 2026-12-09, in no claim of `max`'s, `po-mx86-*` rows) | ARMv7-A: no code (`compile_error!`; `check`'s type-check and lint skip it there by name, NO_CODE_ON, ledger 10948, 10958). Flipped at max's flip (ledger 10916, 11008): T8 on AArch64 TCG `--smp 2` under `--kernel-profile max`, 5 of 5 PASSED and clean in both boots, 3 burst boots PASSED with time NOT JUDGED and the decisions judged (B.8 below); S.6's ad hoc rows on the flip's hash. The scheduler tree's stack bound under windows rests on memory today, 35 levels at 2^24 frames (BACKLOG 562, with K16.9). Before: under a host CPU burst the held processor's timer interrupt arrives late and the class decides right at every pick, so a partition's task executes in another partition's window for as long as the interrupt is late, which QEMU TCG cannot bound (K9 §4, BACKLOG 671). The order is now judged from the class's own picks in every boot and time only in a boot that measured itself clean (K9 §4; a KVM boot that did not is no passed row); `built` carries no timing claim, and the time bound is an M7 objective owed before M5's flip (BACKLOG 678). The check landed on its review (ledger 10878); at the flip the row is run again on the flip's own hash under 10241 T8's rule (5 of 5 on AArch64 TCG `--smp 2`, at least 3 clean in both boots, plus 3 burst boots) on a quiet host (10878 J6); x86-64 under 10241 T9 and 10823 D4, its own data-only commit, which gives `max` nothing | K9 §4, ledger 7460, 7540, 7549, 7562, 7732, 10087, 10101: `ferrix-sched-windows`, the kernel's default frame sealed before any first process (by order, WZ.12), `windows_check` with each id its failure line; the code was in, dark, `--set schedule=windows` ad hoc, until the flip. What was owed for `built`, and what answered it: the order cases judged from the class's own picks on AArch64 with a control that fires on a broken rotation (the windows check, 7eeee0f6a, ledger 10878); the row 5 of 5 on the landing's tree (10101 B4): T8, `n27f-g-t8-1`..`5`; S.6's list on AArch64 (10087 A1): `check` (the crate's host tests), `n27f-s-s6-flags-a64`, `-s6-shell-a64`, `-s6-threads-a64` PASSED ad hoc, `test-kernel-shape` under `max`. The idle-at-end start delay is unjudged under every hypervisor, a halted vCPU's wake being the host's latency (BACKLOG 678, M5's flip, 10087 A8). WZ.6's check-only waits are done (ledger 10222): each check's `yield_now` is answered in K9 §4.1, a spin-wait on another task gives way, `check-yield-sites.py` holds the list. 10361 D3's figure, from the flip's builds (`n27f-s-budget`, `n27f-s-d3-win`, release): a `--personality user` kernel, count A and `.text`, without and with `schedule=windows`: x86-64 96,227 and 1,951,396 bytes to 97,219 and 1,971,668 (+992, +20,272); AArch64 90,322 and 1,674,976 to 91,314 and 1,694,980 (+992, +20,004). `max` claims AArch64 alone |
| `max` | `kernel_memory=retyped` | `yes`, AArch64 and x86-64 (`built_on`; x86-64 since 2026-12-09, in no claim of `max`'s) | Flipped at max's flip (ledger 10916, 11008) after F.8's report (R4, 7a46db882), F-130's fix (R3, 39ebe5128), R5's release boot and the sweep on the flip's hash (B.8 below); K16.5 done (7d834793a), R.4's `platform/` read done (86ce126f4); K16.9, F.8's bound, part B and R.3 moved to before M5's flip by the customer (ledger 10927) | R.2 closed by cause (ledger 10111, 10191); R.5's sizing landed (ledger 10391): the promise after the initramfs's return, one drivers' promise, a machine too small refused by name. **Every retyped row names its machine:** `--memory 640` under `max`'s values (`fs=server`) on x86-64 and AArch64, the default 512 MiB being under that minimum; 480 MiB (x86-64) and 464 MiB (AArch64) without `fs=server` (K16.md §4.1). These are debug images' minimums: a release image is refused by name at 640 MiB under `fs=server` (`n27c-k9-s2-rel-dev`), its minimum not yet found (ledger 10735 M2, M3). Rows of this sizing on both architectures, x86-64 KVM and AArch64 TCG, ad hoc, not `max`. F-128 closed by fix (a): a promise the kernel made is not changed through a call (L.object.350, K16.md §4.2; ledger 10673, 10688, 10787). F.8's report landed (L.object.349's first part: the frames outside every promise counted at the seal, ledger 10892); its two other parts, the kernel's share bounded and a job's share held by its quota, are the hard check's. Moved to before M5's flip by the customer, 2026-11-26 (ledger 10927; *Moved to before M5's flip* below): so "sealed heap, promises and their refusals are real; the kernel's own tables and the frames outside every promise can still grow after the seal, bounded by the pool and the machine, not by a figure decided at boot; a promise is a floor, not a cap; a restart that does not fit is refused piecemeal, not by name" (ledger 10916). Release boots at 768 MiB; its minimum not found (10916 R5) |

### `max` on x86-64 (2026-12-09, ledger 11380): a development build, not swept

`kernel_memory=retyped` and `schedule=windows` list x86-64 in `built_on`; `max`'s claim stays AArch64's (`claim_architectures`). Ran, x86-64 KVM, `--kernel-profile max --memory 768`: `po-mx86-flags` (`test-flags`), `po-mx86-linuxd`, `po-mx86-threads` (`--smp 2`), `po-mx86-shell` PASSED on 31e1f6a62, whose kernel tree equals this landing's; `check` and `check-docs` PASSED on its tree (`po-mx86-check2`, `po-mx86-docs`). Not run, and owed before any x86-64 `max` row or figure is cited: the rest of B.8's sweep on x86-64, `test-built-checks` and `test-build-directories` for x86-64, `check-stack-depth` and `check-fatal-alloc` on the x86-64 `max` image, release builds. Whether x86-64 joins `max`'s claim is the customer's.

**The N150's disk and a game's working set under `max`, x86-64 KVM (2026-12-09, agent d10m; development rows, no
claim, D1 of the Endfield effort).** On develop 690829e1d `test-n150 --kernel-profile max` FAILED at 1, 2 and 4 GiB
(`d10m-qctl-n150max-1g`, `-2g`, `-4g`): the system's unpack onto `vde2` stopped at entry 161 with `EIO`, btrfsd's
channel write refused `NoMemory` because its heap had drawn the partitions' promise to its last frame (K16 §4.4,
`d10m-probe1-n150max`). On dbb0ac585 (btrfsd gives clean pages back; the partitions' promise keeps an eighth for
its kernel objects) the row PASSED at 1 GiB (`d10m-q-n150max-1g`), 2 GiB (`-2g`) and 4 GiB (`-4g-3`); the first two
4 GiB runs (`-4g`, `-4g-2`, host load 17 to 25) installed, kept the marker and passed the power cycle as the others
did, but were not judged: the `schedule=windows` check measured a stall (ledger 10800 W4). With btrfsd giving nothing back (probe
a55620ffb, its heap past 115 MiB) the kernel's share alone carried the install (`d10m-probe2-noevict-1g` PASSED).
`test-game-memory` (8960 MiB taken, written and read back, 16 GiB) PASSED under `max` (`d10m-q-game-max`: "take:
8960 MiB held, every page written and read back, 0 wrong", MemTotal 12467444 KiB) once linuxd's arena became the
size its promise gives (K16 §4.5); before, its four gibibytes ended the take at 3 GiB (`d10m-w3-game-max`). Its
controls: the VMO bound put back to four gibibytes, "linuxd   no arena" (`d10m-qctl-vmo4g` FIRED); a take past
the arena, killed for memory (`d10m-qctl-game-past-2`). `check`, `check-docs` and `test-boot --arch x86_64` (the
default profile) PASSED on dbb0ac585 (`d10m-q-check`, `-docs`, `-boot-x86`).

## What refuses them after every value is `built`

| What | Next step |
|---|---|
| Done (this landing). LV.1: rule 3's second half fails `check`: `core` and `item` are at `present`, fsproto and blkclient at none | `level = "none"`, `target_level = "sc2"`/`"sc4"`; values, requires, stand-ins and boot options judged against the target; `component_problems` at the target printed as a note; line reads `level=none`; hand-editing `level` to the target fails `check`, controls FIRED |
| Done (this landing). LV.2: `fast`'s `slot_signing=required`, families `aarch64-uefi-virt` only | Read the rows' boot path; a development-signed slot at level none; x86_64-uefi-pc joins the list if x86-64 boots `fast`, with a check that a family lies inside `claim_architectures` at level != none |
| LV.3: `flag_nodes` keyed on `ferrix_level` would go dark at level none | Keyed on the profile: done. The certified-list writer and K14.12's framing test: done, development-only, refused above level none (`mkf2k-c-level`). Real nodes by a plant: `mkf2d-k14-pass`, `mkf2d-k14-off` |
| LV.4: `settings_writer=absent` needs lode reload's writer out (3623 R18) | Done: a build value of `lode`, refused in an `absent` image |
| LV.5: `test-flags`, `test-kaslr`, `test-netboot` under the profiles; a row's boot options against a profile's permitted set | Read and run each. `check-stack-depth` on `personality=user`, both architectures: done 2026-11-26 (ledger 10274), read under `max`'s values ad hoc; again on the profile in B.8's sweep: a region's process made, 13,240 of 20,480 on x86-64 and 13,840 of 24,576 on AArch64, a lower bound, 4,096 left on each; the OOM emptier 13,288 and 13,872. The walk named a closure's instantiation for `process_create_shared` and left the region's answer, which holds its inlined body, out of the figure (10,664 and 12,160 before); a judged path now names functions themselves, and the region's answer is on it (F-124); a 12 KiB plant there FIRED on both (`n27c-l-c-*`), where the old walk's did not (`n27c-sd-c-*`). `present`'s paths read the same before and after on all three. A Linux call's paths are linuxd's, on its own stack |
| B.7: `fast_and_max_stay_not_buildable_with_the_lift_in` | Done for `max` at its flip (ledger 11008): the list empty, both controls FIRED (`n27f-s-b7-win`, `-b7-level`). Before, owed at the flip commit: a flag-file copy with one value flipped fails it, control FIRED, and rule 3 on raising `level` FIRED; on empty, both profiles build at level none with their targets |
| B.8: one sweep per profile and architecture on one hash, in this file | Every row PASSED, FAILS with cause and a BACKLOG row, or NOT RUN, never absent; `check-stack-depth` on x86-64 and AArch64 among them, on the profile's own image (LV.5, ledger 10274 L7). Under `kernel_memory=retyped`, `check-fatal-alloc` on both architectures among them (K16.5, ledger 10834 L6). `max`'s AArch64 rows boot on QEMU's `neoverse-n1` (`max.toml`'s `qemu_cpu`, named on each boot's `qemu:` line), which reads CSV2, because `max` stops by name on a processor that neither issues the exit barrier nor shows itself unaffected (ledger 10312 J1-J3, 10522 (D)); the model shows the decision's path, not any hardware's immunity. A `max` AArch64 row is one whose `qemu:` line reads "cpu neoverse-n1 (profile max)" and nothing else; `FERRIX_ARM_CPU_OVERRIDE` is for the stop's own control alone, and its line says "override of profile max". The model follows the base profile, so an ad hoc `--set` row stays on Cortex-A72; once the stop's code is in, an AArch64 row that sets the value carrying it boots on neoverse-n1 through `FERRIX_ARM_CPU` and says so, evidence for the value and never one of `max`'s rows. The Neoverse N1 shows guest features Cortex-A72 does not (PAN among them), so figures found tonight on the default model under `max`'s values (the minimum machine, K16's peaks, timings) are found again in this sweep under `--kernel-profile max`: the sweep pays, not tonight's landings. Tonight's ad hoc rows with `max`'s values on the default Cortex-A72 read "Spectre v2 NOT covered" and stay what they are; no `max` row shows the model yet (ledger 10626) |

## Every "before the flip" in the tree, sorted

| Where | What | Word |
|---|---|---|
| BACKLOG 259 | `restricted_fastpath=on`: Z2-Z4, K1 fast path review, 6093 | `built` of `on` |
| BACKLOG 339 | check-stack-depth on the user kernel | the profile builds (LV.5): done 2026-11-26, both architectures, read ad hoc (ledger 10274) |
| BACKLOG, the lift's debts; BACKLOG 416 | `KERNEL_JOBS`: its row left BACKLOG on 2026-11-05 with no closing line; the forget at `Job::drop` and the kill's printed refusal are in `lift/core/sys.rs` (read 2026-12-09, d08b), the control for the forget is owed (6542, item 7). `DEBUG_WRITE`: the budget is built (L.device.84-85), to be read against 6542's R9 | M5's flip |
| BACKLOG 415 | K14's certified list has no writer | the profile builds (LV.3) |
| BACKLOG 423 | netd's network row, N.7 | netd entering a profile, M5's flip |
| BACKLOG 426 | `Load(Copy(Fault))` under retyped: traced, the arena's sizing, which stays open (ledger 10111) | `built` of `retyped` (R.2 by cause; the sizing R.5) |
| BACKLOG 428 | a real device's write outside its domain, SH.2 | M5's flip |
| BACKLOG 429, 436 | K16.5 | `built` of `retyped` (R.1): done (7d834793a, `check-fatal-alloc`); K16.2 to M7 (R.4) |
| BACKLOG 436 | K16.7 | the rest to M7 (R.3); its refusal by name, below |
| BACKLOG 552 | K16.9's fixed tables from `max_processes` (10548) | M5's flip: moved from `built` of `retyped` by the customer, 2026-11-26 (ledger 10927) |
| BACKLOG 553 | F.8's hard bound, FX-0982, with the cap on overdraw (10701 R2); F.8's report half stays `built`'s (10916 R4) | M5's flip: moved by the customer, 2026-11-26 (ledger 10927) |
| BACKLOG 554 | part B's three driver-table capacities (10655) | M5's flip: moved by the customer, 2026-11-26 (ledger 10927). Built 2026-12-09 (FX-0984), and closed 2027-01-01: no `retyped` kernel has `devmgr`'s tables (ledger 12913 A4) |
| BACKLOG 555 | R.3: a restart that does not fit refused by name (K16.7) | M5's flip: moved by the customer, 2026-11-26 (ledger 10927) |
| BACKLOG 557 | `schedule=windows`: WT.6's eight boots at load 50 and above | M5's flip: moved by the consultant (ledger 10916) |
| BACKLOG 558 | the release minimums under `retyped` (10735 M3); R5's one release boot in its place | M5's flip: moved by the consultant (ledger 10916) |
| BACKLOG 559 | item 3: `max`'s stop on an uncovered processor, in code (10848; text aa6bb4a6e) | M5's flip: moved by the consultant (ledger 10916), the rows on `neoverse-n1` |
| BACKLOG 560 | item 4: a row's boot options against its profile, by a checker (LV.5, 10522 (C)) | M5's flip: moved by the consultant (ledger 10916), the hand table below in its place; the checker built 2026-12-09 (`boot_options.rs`, `boot-option-exceptions.toml`), what it does not read in BACKLOG's row |
| BACKLOG 561 | `test-init` on a command line `max` permits (10963 S6) | M5's flip. Done 2026-12-09: a `personality=user` image's line carries no `ferrix.devmgr=init` (`d08a-tiL-*`) |
| BACKLOG 562 | the scheduler tree's stack bound from a fixed task count, not memory (10983 D4) | M5's flip, with K16.9 |
| BACKLOG 551 | R3 charging, `TRANSFER`, rows with no check, §7's rows | M5's flip |
| BACKLOG 569 | `fault_ahead`'s A7 controls | `built` of `on` (B.6): done 2026-11-26, on develop on both architectures (ledger 10259, `n27c-fa-*`) |
| BACKLOG 577 | the window's W2-W8 | M5's flip |
| BACKLOG 636 | `max` without IBPB | M5's flip |
| BACKLOG 653 | `test-driver-model` on AArch64: done 2026-11-26 on `personality=user`; the run with `fast`'s values carries `ferrix.unisolated`, outside `fast`'s set and never excused there, so it is evidence of the driver model and not a row of `fast` (ledger 10312 M3, `DRIVER-MODEL.md` §12); `max`'s run is translated, or NOT RUN with its cause, in its sweep | M5's flip |
| BACKLOG 678 | `schedule=windows`' idle-at-end start delay, judged on bare metal (ledger 10087 A8, moved from `built`; unjudged under every hypervisor) | M5's flip |
| BACKLOG 679 | `schedule=windows`: a partition-0 worker's wait on a sleep lock held across a window's end, bound owed (ledger 10087 A5, W.3) | M7 |
| BUILD-FLAGS 557 | `linux_abi=off` in a profile | no profile carries it |
| MICROKERNEL 379 | coverage and rows at the flip | M5's flip |
| K16 9, 11, 17, 56 | as BACKLOG 426, 429, 436, 552-555 | `built` of `retyped` for what stays (10916 R4: F.8's report); M5's flip for what moved (ledger 10927) |
| M5-LIFT 466, 498, 563 | flip preconditions, test-powerfail, the window | M5's flip |
| M6 75 | a user kernel's coverage | M7 |

M5's flip and M7 keep all of theirs: nothing here is dropped by being moved off `built`.

## Moved to before M5's flip (the customer, 2026-11-26, ledger 10927; ruling 10916)

The customer, in person, on ledger 10916's packet: "Move them" (ledger 10927). What moved from "owed for `built` of
`kernel_memory=retyped`" (7017 R.1, R.3) to "owed before M5's flip", each a BACKLOG row:

* K16.9's fixed kernel tables, sized from the description's `max_processes` (ledger 10548): BACKLOG 552.
* F.8's hard bound on the frames outside every promise (FX-0982), with the cap on a job overdrawing its promise
  (10701 R2): BACKLOG 553. F.8's report half, the exact count at the seal, stays a condition (10916 R4).
* Part B's three driver-table capacities (ledger 10655): BACKLOG 554. Closed 2027-01-01: no `retyped` kernel has `devmgr`'s tables, and the partition watch is an array (ledger 12913 A4).
* R.3's refusal by name of a restart that does not fit (K16.7), advisory without R2's cap: BACKLOG 555.

So, under `kernel_memory=retyped`, in the consultant's words (10916): "sealed heap, promises and their refusals are
real; the kernel's own tables and the frames outside every promise can still grow after the seal, bounded by the pool
and the machine, not by a figure decided at boot; a promise is a floor, not a cap; a restart that does not fit is
refused piecemeal, not by name". Every refusal on those paths answers (F-125, F-128, F-129, F-130) instead of hanging
or failing open; F-130's fix is the condition the consultant named for signing the move (10916 R3).

Moved by the consultant's own ruling (10916), none a condition of `built` in this file's words:

* `schedule=windows`: WT.6's eight boots at load 50 and above (BACKLOG 557). T8's three burst boots and T7's burst
  control carry the decisions the check judges; time is not `built`'s.
* The release minimums under `retyped` (10735 M3; BACKLOG 558). In their place R5: one release boot of `max`'s image on
  AArch64 in the sweep. Release boots at 768 MiB; its minimum not found.
* Item 3: `max`'s stop on a processor its exit barrier does not cover, in code (10848; the text aa6bb4a6e, AoU-49;
  BACKLOG 559). Every `max` row boots QEMU's `neoverse-n1` and its `qemu:` line reads "cpu neoverse-n1 (profile max)".
  Built on AArch64 2026-12-09 (L.aarch64.92, FX-0015); x86-64's half is the host-tested decision alone.
* Item 4: a row's boot options judged against its profile's permitted set by a checker (BACKLOG 560). In its place
  the hand table below (10522 (C)). Built 2026-12-09: xtask judges the command line of every image it writes
  (*the checker*, under the hand table).

## `max`'s sweep rows' boot options against its permitted set (by hand, ledger 10916, 10522 (C))

`max.toml`'s `[boot_options]` permits `ferrix.checks=run`, `ferrix.root=*`, `ferrix.init=*`, `ferrix.onexit=*`,
`ferrix.panic=halt`, `ferrix.vtd=on`, `ferrix.amdvi=on`, `console=*`. Each row's image command line
(`FERRIX/CMDLINE.TXT`, which the loader hands the kernel) as the kernel prints it, `cmdline <words> (from
/FERRIX/CMDLINE.TXT)`, in the row's log on the flip's hash; a boot with no such line was given none. Read by hand:
item 4's checker is what would read it.

| Row | Its image's command line | Against `max`'s set | What the row then does not show |
|---|---|---|---|
| `test-flags`, and R5's release boot | none (`build_image` → `arch_cmdline`: no `--reset`, `--init-path`, `--kernel-option` given; AArch64 without `FERRIX_ARM_MACHINE`) | inside | |
| `test-linuxd` | none (`main.rs` `test_linuxd`) | inside | |
| `test-shell` | first boot none; second boot `ferrix.init=/etc/shell-test` | inside | |
| `test-threads --smp 2`: T8's five, its three burst boots, x86-64 KVM's ad hoc row | none (`threads.rs`) | inside | |
| `test-init` | `ferrix.init=/sbin/init` (`init.rs` `command_line`; since 2026-12-09 a `personality=user` image carries no `ferrix.devmgr=init`, ledger 10963 S6) | inside | nothing: the row boots on a line `max` permits, devmgr started by the kernel ("devmgr   started: its channels go to linuxd"), `d08a-tiL-init-max-a64`. At the flip's sweep (B.8 below) the image still carried `ferrix.devmgr=init`, outside `max`'s set, and that row was one of `max`'s build values, not of a `max` image's own boot. The stages that need pid 1 to start devmgr print NOT RUN under `personality=user`, as before |
| `test-btrfsd-restart --init busybox` | none (`kernel_shape.rs`: busybox is the kernel's init, no `ferrix.init`) | inside | |
| `test-partitions --init busybox` | none (`kernel_shape.rs`); a further partition's `ferrix.partition=1` is the kernel's line to that partition's linuxd, no boot option | inside | |
| `test-container` | none (`sem.rs` `boot`) | inside | |
| 10958 B4's scrub control (`n27f-*-u4-a64`) | none (a `test-flags` boot) | inside | |
| `check`, `test-kernel-shape`, `check-stack-depth`, `check-fatal-alloc`, `test-ring0-budget`, B.7's controls | no boot | | |

A row added to the sweep enters this table first; one outside the set is named with what it does not show.

**The checker (2026-12-09; ledger 10312 M1-M6, 10522 (C), 10906).** xtask judges the command line of every image it
writes (`FERRIX/CMDLINE.TXT`, then `FERRIX/DEFAULTS.TXT`) against the run's profile as the image is written
(`tools/common/xtask/src/boot_options.rs`), by one rule for every profile: a word outside the set that
`tools/common/data/boot-option-exceptions.toml` names for this test, profile and architecture is printed with its
reason and what the row then does not show; any other word outside the set refuses the image where the profile's level
is above `none` (`present`, today), and at level `none` (`max`, `fast`, `desktop`) is printed with "this row is not
<profile>'s row"; a word on the table's `never` list (`ferrix.unisolated`, `ferrix.vtd`, `ferrix.amdvi` under `fast`
and `max`) is excused by no line. The hand table has no outlier left under `max`: `test-init`'s image carries no
`ferrix.devmgr=init` under `personality=user` (ledger 10963 S6), and the two lines that excepted it under `fast` and
`max` are gone from the table; `present`'s lines stay. A `max` row
with a word nobody reviewed says it is not `max`'s row; a sweep reads FAILS for such a row, never PASSED (M4), by its
log's line. `check-build-flags.py` holds the table to its rules, and that `fast` and `max` permit no test-only word
(10906). What the checker does not read, so that the hand table's column "as the kernel prints it" still stands
beside it: a word a loader adds at boot (the slot loader's `ferrix.slot.*` under `fast`), a slot image's own header,
a card's `CMDLINE.TXT`, `-append` and a device tree's `bootargs`; judging the kernel's printed `cmdline` line in the
boot's watcher is owed (BACKLOG, item 4's row). At level `none` a `max` image whose line carries a test-only word is
said, not refused, and the kernel itself still reads the word (10859 K3): the refusal comes with the level.

## K14 at no memory (ledger 7166 F.3)

`flag_nodes` runs first, so a later `attach` failure gives `Domain::untranslated` with no flag, on all three units: K14 fails open at no memory. Done 2026-11-26 (sebastian-27e, L.iommu.110): under `fast` and `max`, and at a certified level, a refused attachment gives no domain (`iommu::domain_placed`), and any other kernel keeps the untranslated one. A user kernel's boot check makes the refusal (the attachment's first allocation failed once) and requires each answer: under `fast` on AArch64 TCG, that the refused attachment gave no domain; under `--personality user`, the untranslated domain. `flag_nodes` reads the same `iommu::HELD_TO_K14`, so what K14 holds is one list; the check requires nothing left attached in the unit, and a boot of `fast` must print its line (F-125, ledger 10291).

## `test-boot` is `test-flags` here

`gate.sh`'s verdict of `test-boot` requires `FERRIX-BOOT-OK`, which a user kernel never prints, by design (5714 (20)), so B.3's test-boot row is `test-flags`, per accelerator and architecture: it runs `test_boot` whole, and its static checks. Ledger 7184. The sweep's test-boot row names this.

## §12's failing rows

Not owed for `built` (B.8) but each is a row in the sweep, by name, with cause: test-sud, test-wine's 32-bit half,
test-compositor, test-clipboard, test-usb-serial, test-quarantine, test-log-budget, test-log-pstore,
test-log-remote, test-removable, test-mce-driver, test-postmortem, test-selfhost, test-gnome-apps, test-powerfail.

Read through `gate.sh` on 2026-12-09 (d08b; develop e29336d25, x86-64 KVM, `--personality user --set fs=server`
ad hoc; M5-LIFT §12 has the table with each tag and cause): test-powerfail PASSES and leaves this list. test-sud
FAILS on develop and PASSES on `d08b/debts` (not landed). test-quarantine, test-log-budget, test-log-pstore FAIL
for want of lode, with test-log-remote and test-removable NOT RUN for the same cause; test-usb-serial,
test-clipboard, test-mce-driver, test-postmortem FAIL, the last two not traced. A row this list did not hold:
test-seccomp on AArch64 FAILS on develop (F-140, fixed on the same branch).

### The gate table under `--personality user --set fs=server`, one hash (2026-12-09, d08b)

Develop e29336d25, an ad-hoc build (no profile, no claim, no leaf of `fast` or `max` spent), through `gate.sh`
without a pinned slot; x86-64 on KVM (`d08b-s4-*`, `d08b-s1-*`), AArch64 on TCG (`d08b-s4a-*`). The host's load
was 6 to 47: no time is claimed, and `test-flags` ran with `--no-claim`. Every row has a verdict; a cause is
what the log says unless it says "read". M5-LIFT §12 has the failing rows one by one, BACKLOG the open ones.

| Row | x86-64 KVM | AArch64 TCG |
|---|---|---|
| `test-linuxd`, `test-shell`, `test-threads --smp 2`, `test-init`, `test-seat`, `test-btrfs`, `test-container`, `test-first-processes`, `test-pty`, `test-stall` | PASSED | PASSED |
| `test-vfs --init ferrousli`, `test-net --init ferrousli` | PASSED (`-vfs-2`, `-net-2`) | PASSED |
| `test-flags --no-claim`, `test-driver-model`, `test-kernel-shape` | PASSED | PASSED |
| `test-seccomp` | PASSED | FAILED: F-140, "condition 8 ... the first argument" (`d08b-s4a-seccomp`); fixed on `d08b/debts` |
| `test-procfs` | PASSED | FAILED: "procfs: FAILED debug: syscall: not EOPNOTSUPP where calls are not read" (`d08b-s4a-procfs`). Read: the row expects the hybrid's AArch64, which reads no blocked thread's call; linuxd reads it on every architecture (`lift/core/sched/inspect.rs`, `calls_are_visible` is `true`). The row's expectation: fixed on `d08b/debts` (bc1834a61, `d08b-i-procfs-a64-user` PASSED) |
| `test-jobs`, `test-bwrap` | PASSED | NOT RUN: x86-64 only, xtask's own refusal (uutils' `sleep`; Debian's amd64 bubblewrap) |
| `test-sysfs`, `test-input`, `test-auth`, `test-pkg`, `test-sem`, `test-pipewait`, `test-shm`, `test-msync`, `test-mce`, `test-usb`, `test-audio`, `test-video`, `test-rustc`, `test-restart --boot gpu`, `check-stack-depth`, `test-apps`, `test-settings`, `test-frames`, `test-yserver`, `test-xwindow`, `test-steamcmd`, `test-claude-code`, `test-gnome-apps`, `test-powerfail` | PASSED | NOT RUN: not queued that night |
| `test-btrfsd`, `test-btrfsd-restart`, `test-partitions` (each `--init ferrousli`) | PASSED (`-btrfsd-2`, `-btrfsd-restart-2`, `-partitions-2`) | NOT RUN: not queued |
| `test-netd --init ferrousli --timeout 500` | PASSED (`d08b-m-netd`, on 5db661c9f, the same kernel code). Three runs without `--timeout` FAILED "the row did not end" (`d08b-s4-netd-2`, `-netd-3`, `d08b-s4d-netd-nofs`): the row's script runs about 160 s and the default limit is 120 s, as a probe of its rounds showed (`d08b-p-netd-rounds`). The command, not the hash | NOT RUN: not queued |
| `test-nvme`, `test-disk-offline`, `test-restart --boot blk`, `test-clipboard` | FAILED: btrfsd killed for memory while the system goes onto the root volume (`test-nvme` PASSED without `fs=server`, `d08b-s4c-nvme-nofs`); `test-clipboard` also "vdagent: no clipboard port" | NOT RUN |
| `test-wine`, `test-wine-sync`, `test-wine-socket`, `test-dxvk`, `test-selfhost` | FAILED: btrfsd aborted by a failed allocation. `test-wine` also asks for addresses above 0x7000_0000_0000 (K11 §2.1), the two Wine rows beside it also F-138, and `test-dxvk` FAILED without `fs=server` too, otherwise (`d08b-s4c-dxvk-nofs`) | NOT RUN |
| `test-chrome` | FAILED 1 of 2 (`d08b-s4-chrome`, three processes ended by signal 11 at one address; `d08b-s4c-chrome-2` PASSED); PASSED 1 of 1 without `fs=server`. Flaky, not traced | NOT RUN |
| `test-compositor` | FAILED: the driver's second restart, the stall's, did not come | NOT RUN |
| `test-sud` | FAILED (`d08b-s1-sud`); PASSED on `d08b/debts` | NOT RUN: x86-64 only (the row ignores `--arch`) |
| `test-quarantine`, `test-log-budget`, `test-log-pstore` | FAILED: nothing starts lode | NOT RUN |
| `test-log-remote`, `test-removable` | NOT RUN: lode's rows, the same cause, 600 s each | NOT RUN |
| `test-usb-serial` | FAILED: "no /tmp/ttyUSB0" | NOT RUN |
| `test-mce-driver` | FAILED: QMP closed at `stop`; and the row names its victim by a Linux pid (read) | NOT RUN |
| `test-postmortem` | FAILED 4 of 5, each failure at a reset that never reached the loader, PASSED once; `present` PASSED (`d08b-p-postmortem-present`) | NOT RUN |
| `test-kaslr`, `test-netboot` | FAILED by design: "the gate refused the kernel's build line", an ad-hoc build is not its profile's run. Their verdicts under a user kernel are B.8's, on `fast` and `max` | NOT RUN |
| `test-steam-bootstrap`, `test-steam-window` | NOT RUN: the hybrid fails them the same way (M5-LIFT §12) | NOT RUN |

The first runs of the six `--init` rows named the init `busybox`, which xtask reads as a path ("no program at
busybox for x86_64", `d08b-s4-vfs` and its kin, and `d08b-s4-btrfsd` with none): the command, not the hash; run
again as named. What the sweep adds to B.8's two: with `fs=server`, nine rows end at btrfsd's memory (F-143), six of them
rows M5-LIFT §12 held as passing; `test-chrome` is flaky there; two AArch64 rows fail that no
sweep had run.

## Complexity owed

`restricted::run`, +3 from AArch64's per-architecture helpers, joins 6923 (6)'s row of the worst three (ledger 7126 L1.8).

## B.8: `fast`'s sweep on its flip's hash (9ebe69358, ledger 7011 B.8, 7363 F.9, 7485)

Through `gate.sh`, `GATE_PRIORITY=1`, `--kernel-profile fast`, tags `mkf3b-*`, logs in
`~/.local/share/ferrix/logs/queue/`. x86-64 on KVM, AArch64 on TCG. Rows that ran on 146a44cbc, the same
flip before a conflict-free rebase onto b50e88907, carry (2026-10-14's rule). The flip as landed, 4d8242298 on e39ff3dc6 (a clean rebase), differs from 9ebe69358 only by `personality=user`'s `built_on` (`["aarch64"]`), its test's x86-64 assertion and one sentence of VULNERABILITY-ANALYSIS (7485 D.1 (b)): no image's values or code. `check` and B.7's control (b) ran again on it (`mkf3b-check3`, `mkf3b-b2`).

| Row | x86-64 KVM | AArch64 TCG |
|---|---|---|
| `check` | PASSED `mkf3b-check` | (one, host) |
| `test-flags` (test-boot here) | PASSED `-flags-x86` | PASSED `-flags-a64` |
| `test-linuxd` | PASSED | PASSED |
| `test-init` | PASSED | PASSED |
| `test-shell` | PASSED | PASSED |
| `test-vfs --init busybox` | PASSED `-vfs2-x86` | PASSED `-vfs2-a64` |
| `test-threads --smp 2` | PASSED | PASSED |
| `test-seat` | PASSED | PASSED |
| `test-net --init busybox` | FAILED 1 of 4 (on this hash; BACKLOG 603's cause fixed since, ledger 10333, F-126): `-net2-x86`, 1 of 16 programs, the paced fetch; `-net3-x86` to `-net5-x86` PASSED, and `present`'s `-net-present` PASSED, which compares nothing. The four sightings of one signature (`paced-fetch 143`, the restart program's `wget` given no byte in 60 s, at about 76 s), never traced: `mkf-s3-net` 732aa199d, `mbl-g5e-net` 4d06c97ba, `mbl-g7-c1-net` 8b7e9226b, `mkf3b-net2-x86` 9ebe69358. BACKLOG 603. Option (b) of ledger 7485 D.1 taken: `personality=user` is built on AArch64 alone, `fast` refused on x86-64 by that name | NOT RUN: netd's way on AArch64 is B.3's excused row (7016 B.3) |
| `test-btrfs` | PASSED | PASSED |
| `test-btrfsd-restart --init busybox` | PASSED `-restart2-x86` | PASSED `-restart2-a64` |
| `test-kaslr` | PASSED | PASSED |
| `test-netboot` | PASSED | NOT RUN: x86-64 only by design, the stick is an x86-64 UEFI program (`-netboot-a64`'s refusal) |
| `test-rustc` | PASSED | NOT RUN: x86-64 only, the volume holds x86-64 binaries (`-rustc-a64`'s refusal) |
| `test-container` | PASSED | PASSED |
| `test-kernel-shape` | PASSED `-shape-x86` | PASSED `-shape-a64` |
| `check-stack-depth` | PASSED `-sd-x86` | PASSED `-sd-a64` |
| `test-kernel-symbols --release`, `present` | PASSED `-sym-x86_64-present` | PASSED `-sym-aarch64-present` |
| 5714 (16)'s handle control: restricted mode's table made the shared one | FIRED `-tables-x86`, case 52 | FIRED `-tables-a64`, case 52 |
| R5's control: the arena given `DUPLICATE` | FIRED `-r5-x86`, "lift-calls FAILED" | FIRED `-r5-a64` |
| The copy-miss row (BACKLOG L4): `enter_with` made `enter` under `test-init` | FIRED `-copymiss-x86` | FIRED `-copymiss-a64` |
| B.7's controls (`--expect-host`) | FIRED `mkf3b-a` (fault_ahead=on back to adhoc), `-b` (built_on removed), `-c` (level sc2: rule 3, core and item at present) | |

First runs of `test-vfs`, `test-btrfsd-restart` and `test-net` without `--init` ended in xtask's own refusal
(`mkf3b-vfs-*`, `-restart-*`, `-net-x86`): the command, not the hash; re-run with it as named.

**nm, by value: local, not evidence** (6155 (12); debug builds of this hash on this host, outside `gate.sh`, `--kernel-profile fast` against `--personality user`
with `partition_speculation=exit restricted_fastpath=off fault_ahead=off schedule=fair`): `ferrix_syscall_fast`
and `fast_check::restricted_fast_counts` 1 and 1 under `fast` on x86-64, 0 under `off`, 0 on AArch64;
`speculation_check::switch_barrier_offered` 1 under `partition`, 0 under `exit`, on both; `ferrix_sched_edf` 46 (x86-64),
42 (AArch64) under `edf`, 0 under `fair`; `linuxd`'s `fault_around`, `write_ahead` 1 each under `on`, 0 under `off`, on both.
`arch_prctl` 0 everywhere (Z2). The gate's rows for it: `mkf3b-shape-a64` and `-shape-x86` (`check-kernel-shape.py`'s absent symbol on AArch64 and x86-64), and each value's own landing's rows by tag, `mkf3m-fast-part`, `-fast-exit`, `-edf`, `-window` PASSED on 49b859a0f, `mkf3m-edf-decline` FIRED (ledger 7337 RB.1).

**Every other gate row** (`cargo xtask gate-rows`'s list but those above, under `--kernel-profile fast`): NOT RUN on this hash, as B.8 is a sweep of the rows B.3 to B.6 and LV.5 name (6277 L10: named, so none is absent).

**§12's failing rows** (M5-LIFT §12): test-sud, test-wine's 32-bit half, test-compositor, test-clipboard,
test-usb-serial, test-quarantine, test-log-budget, test-log-pstore, test-log-remote, test-removable,
test-mce-driver, test-postmortem, test-selfhost, test-gnome-apps, test-powerfail: NOT RUN on this hash, each for
§12's own cause, which no value of this flip touches; not owed for `built` (B.8). They stay M5's flip's.

The dev-slot log held 216 lines after this sweep (of 2^15).

## `max`'s ad-hoc values: B.2, B.4-B.7 (2026-11-26, ledger 10144)

`max` itself does not build (`windows`, `retyped`), so these rows are **ad hoc, not `max`**: the values set
by hand with `--no-claim --personality user --set fs=server --set partition_speculation=exit --set
restricted_fastpath=off --set fault_ahead=off` (M below), and `fast`'s three for the "in" side (F:
`partition`, `on`, `on`). The rest are `present`'s (`schedule=fair`, `kernel_memory=heap`), as
`feature/mk-flip-trial`'s rows were for `fast`. Through `gate.sh`, `GATE_PRIORITY=1`, tags `n27c-r-*`, logs in
`~/.local/share/ferrix/logs/queue/`, all on 8cb1eced0, the same flip before the review: an ad-hoc row reads no
`built`, and what changed since under `src/` is nothing; the rows carry by the splitting rule (ledger 10144 (a), X4).
x86-64 on KVM, AArch64 on TCG.

| Row | x86-64 KVM | AArch64 TCG |
|---|---|---|
| `test-flags`, M: build line names the values; regions line `under \`exit\``, 51 barriers on 51 exits | PASSED `-flags-x86` | PASSED `-flags-a64`, labelled "(decided: this processor model has no barrier to issue)" |
| `build --release`, M | PASSED `-rel-x86` | PASSED `-rel-a64` |
| `test-kernel-shape`, M: nm, every value's symbols out | PASSED `-shape-x86` | PASSED `-shape-a64` |
| `test-kernel-shape --release`, M: "out" judged on the LTO image | PASSED `-shaperel-x86` | PASSED `-shaperel-a64` |
| `test-kernel-shape`, F: `ferrix_syscall_fast`, `restricted_fast_counts` (x86-64 only), `switch_barrier_offered`, `fault_around`, `write_ahead` in | PASSED `-shapein-x86` | PASSED `-shapein-a64` (no fast path symbol, as `on`'s `why` says) |
| `test-linuxd`, M | PASSED | PASSED |
| `test-threads --smp 2`, M | PASSED | PASSED |
| `test-shell`, M | PASSED | PASSED |
| `test-rustc`, M | PASSED `-rustc2-x86` with `FERRIX_RUSTC_SYSROOT` at the 1.99.1 volume. `-rustc-x86` FAILED first: the default volume `~/.local/share/ferrix/rustc` holds rustc 1.97.1 and xtask wants 1.99.1 ("rustc version false"), the host's volume, not the hash | NOT RUN: x86-64 binaries on the volume |
| `test-container`, M | PASSED `-cont-x86` | PASSED `-cont-a64` |
| B.4's swap: `restricted_left`'s barrier skipped under `exit` | FIRED `-swap-x86`, case 82 | FIRED `-swap-a64`, case 82 |
| B.4's host: the regions line made to say `partition` | FIRED `-says-x86`, `regions_problem` | |
| B.2's plants: build.rs gives the code a value the run's words do not (`--expect-host`, `check-value-symbols`) | FIRED `-plant-fast-x86` (`on`), `-plant-part-x86`, `-plant-fault-x86` | FIRED `-plant-part-a64`, `-plant-fault-a64` (no `on` plant: AArch64 builds no fast path under either) |
| B.6's walk control (`write_ahead`'s room ignored) | DID NOT FIRE under M (`-walk-off-x86`) **and under F** (`-walk-on-x86`): dead, not silent, F-122; probes `-walk-probe-room`, `-walk-probe-take`, `-walk-probe-all`. Withdrawn from `off`'s conditions (10144 X7) | DID NOT FIRE under M (`-walk-off-a64`) |
| B.7: `exit` back to `adhoc` in a copy of the flag file | FIRED `-b7-x86` (`a_profile_is_refused_for_exactly_what_it_waits_on`) | |

First runs that ended in the command, not the hash: `n27c-flags-x86` (no `--no-claim`: the gate refused an ad-hoc
build line as `present`'s run), `n27c-t-flags-x86`, `-a64` (the value set passed as one word, xtask's "unknown
option"); each re-run as named.

On the landing's hash, after ledger 10144's X1-X3 changed `check-value-symbols.py` and `test-kernel-shape` (X3, X4),
tags `n27c-f-*`: `check`; `test-flags` M on x86-64 KVM and AArch64 TCG; `test-kernel-shape --personality user`
as `gate-rows` lists it (x86-64), and under `present`'s own values on x86-64, AArch64 and ARMv7-A; the five plants
and B.7's control again. The swap and the regions-line controls carry: neither file moved.

## `fast`'s x86-64 sweep (2026-11-26, ledger 10492, 10333 P7)

Through `gate.sh`, `GATE_PRIORITY=1`, `--kernel-profile fast`, x86-64 KVM, tags `n27c-x-*`, logs in
`~/.local/share/ferrix/logs/queue/`. The rows ran on 748a5d528, whose tree is the flip's (landed as 01ca70c8b; `git diff --stat`
empty: one commit, two messages). The build line reads `profile=fast`. AArch64's column is the 9ebe69358 sweep's
above: nothing of an AArch64 image changes with a `built_on` word.

| Row | x86-64 KVM |
|---|---|
| `check` | PASSED `-check` |
| `test-flags` (test-boot here) | PASSED `-flags` |
| `test-linuxd` | PASSED |
| `test-init` | PASSED |
| `test-shell` | PASSED |
| `test-vfs --init busybox` | PASSED `-vfs` |
| `test-threads --smp 2` | PASSED |
| `test-seat` | PASSED |
| `test-net --init busybox` | PASSED 10 of 10 (`-net-1` to `-10`), the n of 10333 P4 at BACKLOG 603's before-rate; `-net-5` dropped bells (at least 8) and passed |
| `test-btrfs` | PASSED |
| `test-btrfsd-restart --init busybox` | PASSED `-restart` |
| `test-kaslr` | PASSED |
| `test-netboot` | PASSED |
| `test-rustc` | PASSED, `FERRIX_RUSTC_SYSROOT` at the 1.99.1 volume (the default volume is 1.97.1, on the customer's list) |
| `test-container` | PASSED |
| `test-kernel-shape` | PASSED `-shape` |
| `check-stack-depth` | PASSED `-sd` |
| `test-kernel-symbols --release`, `present` | NOT RUN: a flip of data changes no `present` image |
| 5714 (16)'s handle control | FIRED `-tables`, case 52 |
| R5's control | FIRED `-r5`, "lift-calls FAILED" |
| The copy-miss row's control | FIRED `-copymiss` |
| B.7's controls (`--expect-host`) | FIRED `-b7` (`personality=user`'s `built_on` back to `["aarch64"]`), `-b7-fa` (`fault_ahead=on` back to adhoc), `-b7-level` (`level = "sc2"`: rule 3, core at present), on 3225f7258, the flip's tree under an earlier message |
| K14 at no memory, VT-d (10492 X5; F-125, a420f5ec9 landed first) | PASSED `-k14-x86` on the rebased hash: "pci 0000:00:00.0's refused attachment gave no domain and left nothing attached, as a profile held to K14's grant must"; the held arm made untranslated FIRED `-k14held-x86` (panic, stage 10); AMD-Vi NOT RUN: the gate's x86-64 machine has a VT-d unit, none has AMD-Vi |
| `test-driver-model` | NOT RUN under `fast`: it boots with `ferrix.unisolated`, outside `fast`'s permitted boot options (10312 M3) |
| §12's failing rows | NOT RUN, each for §12's own cause, as in the 9ebe69358 sweep |

## B.8: `max`'s sweep (2026-11-26, ledger 10916 (2), R1-R7; 10963 S1-S6; 11008)

Through `gate.sh`, `GATE_PRIORITY=1`, `--kernel-profile max`, logs in `~/.local/share/ferrix/logs/queue/`. AArch64 on
TCG, every boot on QEMU's `neoverse-n1`, each `qemu:` line "cpu neoverse-n1 (profile max)", `--memory 640` (debug,
`fs=server`) unless the row says otherwise; every boot read "Spectre v2 not affected (CSV2)". TCG judges no time: no
row here is a timing claim. The rows ran on 293c5322a (tags `n27f-s-*`), the flip on develop 7e9c2c5a0 under an
earlier tree; the landing differs from it in `src/` by C's gate fix beneath (ledger 11003: `cfg(ferrix_personality =
"user")` on F-130's creator case and `NativeSide::in_job`, and a comment, in check files), and in tools and data by
`ring0-budget.json` alone (its `max` set's ledger line, 10998), so these rows keep as a named exception to the
same-tree rule (11003, 11008 L2). What ran again on the landing's own hash is the last table (`n27f-t-*`). T8 ran on
b6c205d40, the same commits on 25fcdce7a: what the landing adds over it in `src/` is F-130's fix and C's gate alone
(object/bare.rs, boot_authority.rs's make, syscall/native/region.rs, region_check.rs, native_side_check.rs), none in
sched/, arch/, the timer or interrupt paths or under `cfg` windows, so T8 keeps (10963 S3, 10993).

| Row | AArch64 TCG, `max` | What it read |
|---|---|---|
| `check` | PASSED `n27f-s-check` | `max` resolves, level none held to sc4; Ferrocene's Rust on x86-64 and AArch64, ARMv7-A named not checked (NO_CODE_ON); the kernel lint likewise |
| `test-flags` (test-boot here) | PASSED `-flags-a64` | the build line `profile=max level=none ...; no claim`, the boot line matching the manifest |
| `test-linuxd` | PASSED `-linuxd-a64` | |
| `test-shell` | PASSED `-shell-a64` | two boots; devmgr started by the kernel ("devmgr   started: its channels go to linuxd") |
| `test-threads --smp 2`, 10241 T8 | PASSED `n27f-g-t8-1`..`5` on b6c205d40, each two boots, all five clean in both (no "time NOT JUDGED"); the burst boots `n27f-g-t8-burst-1`..`3` PASSED, 24 un-niced burners for 25 s each (fleet log BURST lines, none left after), each "time NOT JUDGED in this boot" (10, 10, 11 of about 155 picks more than 2 ms after the deadline asked, worst 3.1, 13.3, 27.1 ms) and the class's decisions judged | T8 alone on the host, the other agents' gates held |
| `test-init` | PASSED `-init-a64` | its image's `ferrix.devmgr=init` is outside `max`'s set: a row of `max`'s build values, not of a `max` image's own boot (the hand table above, BACKLOG 561) |
| `test-btrfsd-restart --init busybox` | PASSED `-restart-a64` | |
| `test-partitions --init busybox` | PASSED `-part-a64` | three boots |
| `test-container` | PASSED `-cont-a64` | |
| `check-stack-depth` | PASSED `-sd-a64` | the scheduler tree's entry lists `insert_plain` (frame 48) and `remove_plain` (64), Ordered's set under windows; at 2^24 frames 35 levels, 2,176 bytes of the 4,096 left (BACKLOG 562). Its control: `n27f-e-sd-a64` FAILED on the two "not listed" before the entry took them |
| `check-fatal-alloc` | PASSED `-fa-a64`; x86-64 under `max`'s values ad hoc `-fa-x86` | 83 FATAL-ALLOC sites in the image, 0 problems (x86-64) |
| `test-kernel-shape` | PASSED `-shape-a64` | the value symbols |
| `test-ring0-budget` | FAILED `-budget` on the json's own rules, its figures those committed: two rises named 10983 in a row (the max set's is 10998 since), and `sched/windows_check.rs` read as a check by a windows build and not on `check_files` (on it since); `n27f-t-budget` on 4d9837622 FAILED on the second alone; run again on the landing (`n27f-t-*`) | |
| R5: `test-flags --release --memory 768` | PASSED `-rel768-a64` | release boots at 768 MiB; its minimum not found |
| 10958 B4's scrub control (the retyped frame's zeroing taken out) | FIRED `-u4-a64`: "FERRIX-PANIC the seal: a retyped frame went back with its bytes" | |
| B.7's controls (`--expect-host`) | FIRED `-b7-win` (`schedule=windows` back to adhoc: `a_profile_is_refused_for_exactly_what_it_waits_on` FAILED), `-b7-level` (`level = "sc4"`: "ring core is at level present, below the profile's sc4") | |
| NO_CODE_ON's control (the refusal's sentence changed) | FIRED `-nocode`: "schedule=windows is excused on armv7a-none-eabi for a refusal ... no longer holds" | |
| `test-kaslr` | PASSED `-kaslr-a64` | |
| `test-msync` | PASSED `-msync-a64` | |
| `test-rustc` | NOT RUN: the volume holds x86-64 binaries, and `max` built on AArch64 alone on the sweep's date (as `fast`'s `-rustc-a64`) | |
| `test-net` | NOT RUN: netd's way on AArch64 is B.3's excused row (7016 B.3), as in `fast`'s sweep | |
| `test-netboot` | NOT RUN: x86-64 only by design, the stick is an x86-64 UEFI program; `max` built on AArch64 alone on the sweep's date | |

**Beside them** (10916 (2)): `test-threads --smp 2` on x86-64 KVM under `max`'s values ad hoc (`--no-claim --personality
user --set fs=server --set partition_speculation=exit --set restricted_fastpath=off --set fault_ahead=off --set
kernel_memory=retyped --set schedule=windows --set smt=off --set runtime_settings=fixed --memory 640`): PASSED
`n27f-s-threads-x86`. S.6's list on AArch64 (10087 A1), `--no-claim --personality user --set schedule=windows`:
`-s6-flags-a64`, `-s6-shell-a64`, `-s6-threads-a64` (`--smp 2`) PASSED. 10361 D3's builds: the windows row above.

**The 10 s report** (F.8, 10973 H2): "retyped  N requests, ... frames outside every promise" printed in `test-init` (11
times), `test-btrfsd-restart` (7), `test-shell` (1), `test-partitions` (1); `test-flags`, `test-linuxd` and
`test-container` end before its first period.

**On the landing's tree** (11008 L3, 11013 K1, K2), tags `n27f-t-*`: on 4d9837622, whose tree differs from the
landing's by `ring0-budget.json` (its `check_files`) and this file alone, so its image rows keep (no image reads the
json, 11013 K2): `check-fatal-alloc` AArch64 `-fa-a64` and x86-64 under `max`'s values `-fa-x86`, `test-flags
--kernel-profile max` AArch64 `-flags-a64`, the default profile's `test-boot` on x86-64 KVM `-boot-x86` and AArch64
TCG `-boot-a64`, `test-kernel-symbols --release` of `present` on x86-64 `-sym-present-x86` (10022 and 10022 symbols, 0
differences; 8776 bodies, 0 differ) and of `desktop` on AArch64 `-sym-desktop-a64` (9613 and 9613, 0; 8491, 0) against
196a7b733: all PASSED. On the landing's own hash (11013 K1): `check` `-check4`, `check-docs` `-docs4`,
`test-ring0-budget` `-budget4`, its twelve figures those committed.

**Every other gate row** (`cargo xtask gate-rows`' list but those above, under `--kernel-profile max`): NOT RUN, as B.8
is a sweep of the rows 10916 (2) names. §12's failing rows: NOT RUN, each for §12's own cause; not owed for `built`.

## Where it stands

* 2026-11-26, ledger 10916, 10927, 11008: **`max` builds on AArch64**, at level none held to sc4 (the flip): `schedule=windows` and `kernel_memory=retyped` `built` there, B.7's list empty for `max`, its sweep below. No timing claim and no certified level: under retyped the kernel's own tables and the frames outside every promise can still grow after the seal (*Moved to before M5's flip*); release boots at 768 MiB, its minimum not found. x86-64 refuses `max` by `built_on`. M5's flip and M7 keep all of theirs.

* 2026-11-26, ledger 10906: F-130, `process_create_shared` making a region's process past its job's task limit, was filed open and closed the same day: a native making now refuses at the limit with `SHOULD_WAIT`.

* 2026-11-26, ledger 10859 K3: a `max` image, built `checks=on` as every profile is, reads the test-only boot words compiled in with the checks (`ferrix.check_refuse_process`, F-129's; `ferrix.scrub`) though no profile permits them, until item 4's rule refuses a boot whose line carries a word its profile does not permit. That stands among what refuses `max`. Item 4's checker (2026-12-09) says such a line at level `none` ("this row is not max's row") and refuses it only at a raised level, and `max` and `fast` permit no test-only word by `check-build-flags.py`; the kernel still reads the words, so this stands until the level rises or the words leave `max`'s image. `check-build-flags.py` refuses a profile that permits a `rows_only` word at any level.

* 2026-11-26, ledger 10222: **WZ.6 is done**: every `yield_now` of a check answered in K9 §4.1 (31 calls in 16 files, `check-yield-sites.py` in `check`, its control FIRED), a check's spin-wait on another task gives way under `windows`. `max` is still refused, by `schedule=windows` (the order cases judged from the class's own picks on AArch64 and the row 5 of 5, 10101 B4, 10241; `.text` and count A, 10361 D3) and `kernel_memory=retyped` (K16.5, K16.7, K16.9, F.8, K16.2, the K16 preconditions row), and on x86-64 by `personality=user`'s `built_on` for `max`'s claim, which is AArch64 alone.

* 2026-11-26, ledger 10492: `fast` builds on x86-64 too, `personality=user` built there (`n27c-x-*`), after BACKLOG 603's fix (F-126). `max` gains nothing: it claims AArch64 alone.
* 2026-11-26, ledger 10144: `max`'s `partition_speculation=exit`, `restricted_fastpath=off` and `fault_ahead=off` are `built` on x86-64 and AArch64, on rows ad hoc, not `max` (the section above). `max` is still refused, by `kernel_memory=retyped` and `schedule=windows`, and on x86-64 by `personality=user`'s `built_on` too (BACKLOG 603). F-122, `fault_ahead=on`'s walk control, closed the same night (ledger 10178). M5's flip and M7 keep all of theirs.
* 2026-11-05, ledger 7363, 7485: **`fast` builds on AArch64**, at level none held to sc2 (9ebe69358, the flip): x86-64 is refused by `personality=user` alone until `test-net`'s paced fetch is traced (BACKLOG 603); its six values flipped as data, B.7's list empty, `L.x86_64.272`-`.275` and `.282` tagged, the sweep above. `max` is still refused, by `exit`, `off`, `retyped`, `windows`. M5's flip and M7 keep all of theirs.
* 2026-11-05: `fast` and `max` are still refused, by every line of the first table but `fs=server` on x86-64. Landed: the profiles' target, `built_on`, the signed slot, this file (9b5fa6957); `schedule=edf` dark and `lode`'s reload as a build value (fb32c5f77). AArch64's shim builds and runs Linux programs: `test-linuxd`, `test-shell`, `test-threads --smp 2` read PASSED under `--personality user` (`mkf-5-*`), `test-seat`, `test-init`, `test-btrfs` under `fs=server` (`mkf-s1-*`, older tree). None of it flips a `built`.
* What stood before `fast` (met at 9ebe69358), in order: B.3's rows on the flip's hash; B.4's partition switch row (T.1); B.5's Z2-Z4, G.1, V.1-V.9 (ledger 7216); B.6's E1, E3, E4 and A6; edf's program row on a channel; LV.3's writer and framing test for AArch64; LV.5. Before `max`, beside those: `windows` (ledger 7088 W.1-W.4, S.1-S.3: no code yet, ids reserved), and `retyped`'s R.1-R.5.
* Under `fast`'s values, ad hoc, x86-64 KVM, 732aa199d, through `gate.sh`: `test-btrfs`, `test-seat`, `test-threads --smp 2` PASSED; `test-container` FAILS, its own UTS namespace's `sethostname` (`runtime_settings=fixed`, to read); `test-vfs` FAILS, `dmesg`'s `klogctl` EPERM, 2 of 24 (the same to read); `test-net` FAILS, 1 of 16, the paced fetch's `/tmp/paced` (BACKLOG's `paced` row). Not `fast` itself: an ad-hoc build has neither its loader nor its image. Rows of the profile itself: a side commit that flips the values with no review, `feature/mk-flip-trial`, is the only way to read them today, and is not a flip.
* 2026-11-05, landing of ledger 7166, 7184: under `fast`'s values through `gate.sh`, on the side commit, not `fast` itself: `test-flags` PASSED on x86-64 KVM and AArch64 TCG (`mkf2g-flags-*`), `test-init` PASSED on both (`mkf2g-init-*`), with the OOM read and fixed (authd's cost, `mkf2a-init-x86` against `mkf2g-init-x86`). `fast` and `max` are still refused.
* 2026-11-05: `syscall::region_check` runs on a user kernel, every case held, x86-64 KVM and AArch64 TCG. `test-boot` under a user kernel is `test-flags`. Under `fast`'s values on the side commit also: `test-vfs`, `test-container`, `test-net`, `test-seat`, `test-btrfs`, `test-btrfsd-restart`, `test-kaslr` PASSED as named in the fleet log; `fast` and `max` are still refused.
