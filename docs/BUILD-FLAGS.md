# Build flags and kernel profiles

**Design for review, 2026-10-13.** This is M0's configuration system from
`docs/MICROKERNEL.md` §12: the flags that select what a Ferrix kernel
contains, and the three profiles built from them. It passed the
certification consultant's design review before any code, as
`MICROKERNEL.md` requires of M0's configuration system; what is built is in
*Where it stands*, at the end.

The customer's words (2026-10-13): "3 builds sounds good, so a good start
would then be to define the build time flags?", and "yes desktop build is a
hybrid kernel, while max and fast are true microkernels". Asked whether the
IPC fast path becomes a build flag: "Build-time flag". Asked whether the
2026-10-02 fast-path rule binds `fast` too: "Only max".

## 1. The three kernels

| Profile | Shape | Claim | For |
|---|---|---|---|
| **`max`** | microkernel | IEC 61508-3 SC 4 / ISO 26262 ASIL D (`MICROKERNEL.md` §6.5) | safety products at the top level |
| **`fast`** | microkernel | IEC 61508-3 SC 2 / ISO 26262 ASIL B, no timing claim | safety products that want speed |
| **`desktop`** | **hybrid**: the Linux layer and btrfs in ring 0 | none | the customer's machines, gaming, development |
| **`present`** (interim, until the flip) | **hybrid**: today's tree | **today's targets** (EAL5+, DAL C, IEC 62304 Class C, EN 50716 SIL 2; the customer, ledger 869) | today's reference configuration, so the gate already runs over the configuration that carries today's claim |

`max` and `fast` have the same shape: only the kernel in ring 0, the Linux
layer in `linuxd`, btrfs in `btrfsd`. They differ in what they relax for
speed (§3). `desktop` is today's Ferrix, kept: the same Linux layer built
into ring 0 through the shim (`MICROKERNEL.md` §4), so it never pays the
restricted-mode round trip.

**`present`** keeps today's item its claim until the switch (BF1, ledger
914): the customer decided that today's kernel keeps its four targets until
then, and `personality=kernel` alone would allow only `none`. So `present`
is today's `reference_configuration` as a profile, at its own level
(`present`, §4), with `personality=kernel` and `fs=kernel` allowed **by a
dated exception that ends at M5's flip**. When the flip lands, `present` is
deleted. **Between the flip and M7's evidence no profile carries a claim**,
as the customer's "new kernel, from M7" implies; `max` and `fast` carry
their claims from M7.

## 2. The rules

These come from `MICROKERNEL.md` §12 and the consultant's conditions on it
(ledger lines 903 and 913):

1. **Every flag is chosen at compile time.** xtask passes it to rustc as a
   key-value `--cfg`. A flag is never a Cargo feature (`kernel_cargo_features`
   stays 0) and never a boot option. Code a profile does not select is not in
   its image, so it is neither dead nor deactivated code there. **A manifest
   may key a dependency table on a flag's `cfg`**
   (`[target.'cfg(ferrix_personality = "kernel")'.dependencies]`) **and on
   nothing else of Cargo's**: no `[features]`, no `optional` dependency in
   any kernel manifest (`check-build-flags.py` counts both and holds the
   count to `kernel_cargo_features`). Cargo decides such a table from the
   `cfg`s on rustc's command line, so xtask gives the flags a manifest keys
   on (`MANIFEST_FLAGS`: `personality`, `linux_abi`, `board_glue`, `board_watchdog` and
   `board_uart`, `dma_queues`) to rustc too, by
   `--config target.<triple>.rustflags`, and `src/kernel/build.rs` refuses a
   build where Cargo saw none, another or two values
   (`docs/microkernel/CORE-WITHOUT-EXTENSIONS.md` §2; ledger 9212 M1, M2).
2. **Every flag and value is declared.** xtask generates rustc's
   `--check-cfg` list from the flag file (§5), and the kernel's workspace
   denies `unexpected_cfgs` (it warns today, `Cargo.toml` line 248). A `cfg`
   naming an undeclared flag or value fails the build.
3. **Every value declares the highest level it allows** (§4's levels). A
   profile may use a value only if the value allows the profile's level, and
   a component may be linked into ring 0 only if it is certified at the
   profile's level or above. The item-boundary gate checks both, with a
   planted QM component in a certified profile as its negative control.
4. **Certified profiles set every flag explicitly.** No defaults apply to
   `max` or `fast`, so adding a flag forces a decision for each of them.
5. **Only named profiles carry a claim.** Any other combination builds and
   boots, and its boot line says `no claim`.
6. **The kernel reports what it is.** A kernel module computes the boot
   line's flag set from the same `cfg!` predicates that select the code,
   never from data xtask writes. The gate compares the line with the
   profile's expected set and ties the shipped image's hash to the run it
   compared. That keeps xtask's resolver at T2 / TQL-5, under four further
   rules (BF3): (a) the gate takes the expected set from the profile file,
   never from xtask's output; (b) **flags are read only in the kernel's
   crates** -- since the kernel split (`docs/KERNEL-CRATES.md`) the four
   `kernel_crates` of `certification-item.json`, each compiled with the
   flags by their one build script, `src/kernel/build.rs`, and the binary
   requiring the four crates' flag words equal at compile time (ledger line
   3282, (K1), (K4)) -- and a check fails if any crate under `src/lib` names a `ferrix_`
   cfg (a crate built without the cfg would silently take the other branch,
   which `--check-cfg` cannot see), with a planted use as its negative
   control. Since a flag a manifest keys on (rule 1) reaches the rustc line
   of every crate built for a kernel target, the libraries under `src/lib`
   included, the check reads manifests too: a table keyed on a `ferrix_`
   `cfg` stands only in a manifest `certification-item.json`'s
   `keyed_dependency_tables` names (the binary's since CORE-WITHOUT-EXTENSIONS
   E1; the core's and the item's from E6), with a key it lists, each key one
   declared flag and value that xtask gives rustc; a table planted in a
   `src/lib` manifest is its control (ledger 9212 M1, M5); (c) a build whose `--set` differs from its profile is refused by
   the gate, as a negative control; (d) the line is also the start-up
   configuration audit record (FAU_GEN.1 b), so the Security Target and
   `AUDIT.md` change with it.
7. **Each certified profile is its own reference configuration** in
   `certification-item.json`, with its own coverage, rows and traceability
   per architecture. A requirement that holds only under some flags says so,
   and its check runs in those profiles.

### 2.1 `built`, the profile builds, and M5's flip (ledger 7011)

Three words, kept apart (`docs/microkernel/FLIP.md`):

* **`built`**, per value and, by `built_on`, per architecture: this value's code is real and its
  rows pass on QEMU, accelerator named, no timing claim. A profile's build is refused by name on
  an architecture its value does not list.
* **The profile builds**: every value `built` there, and the image rules met. It carries no
  claim. As today's rules let it: `level = "none"` with `target_level = "sc2"` or `"sc4"` in
  the profile file. Its values, requirements, stand-ins and boot options are judged against the
  target, so a stand-in or `mitigations=off` refuses as at the level; components below it
  print a note; its line reads `profile=fast level=none ... ; no claim`. A slot-signing
  profile's loader carries `development-required` and its image a slot signed by the soft signer.
* **M5's flip, with M7's evidence**: M7 writes `level` as the target and takes `target_level` out,
  two lines, and rule 3 applies unchanged. Every "before the flip" means this one unless `FLIP.md` moves it.

## 3. The flags

`cfg` names take the form `ferrix_<flag>="<value>"`. "Today" says where the
flag's choice lives now; "Lands" is the `MICROKERNEL.md` stage that builds
the second value. **"Allows" lists, for each value, the levels it allows**,
explicitly (§4: levels compare standard by standard, so `sc4` covers
`present` but `sc2` does not; DF1, ledger 931). "All" means `sc4`,
`present`, `sc2` and `none`.

| Flag | Values | What it selects | `max` | `fast` | `desktop` | `present` | Allows | Today | Lands |
|---|---|---|---|---|---|---|---|---|---|
| `personality` | `user`, `kernel`, `none` | where the Linux ABI runs (its placement flag, `LINUX-ABI-SEPARATION.md` §11.7): as `linuxd` in user space, built into ring 0, or nowhere. `none` requires `linux_abi=off`, and `off` requires `none` | `user` | `user` | `kernel` | `kernel` (dated exception, ends at M5's flip) | `user`: all; `kernel`: `none`; `none`: `none` (until a profile carries it, ledger 3257 (1)) | in ring 0, or `none` | M5 |
| `fs` | `server`, `kernel`, `none` | btrfs as `btrfsd`, the btrfs crates in ring 0 with today's glue, or no filesystem (the VFS is the Linux ABI's). `kernel` requires `personality=kernel`, `none` requires `personality=none` | `server` | `server` | `kernel` | `kernel` (the same exception) | `server`: all; `kernel`: `none`; `none`: `none` (the same) | in ring 0, or `none` | M5 |
| `mitigations` | `on`, `off` | F-31's speculation defences (Zenbleed's and GDS's fixes are outside it, below) | `on` | `on` | `on` | `on` | `on`: all; `off`: `none` | `--cfg ferrix_mitigations_off`, renamed | M0 |
| `partition_speculation` | `exit`, `partition` | `exit`: an IBPB (with IBPB_BRTYPE's semantics) on every restricted exit, none on entry, the full IBPB at every switch between programs and partitions; on a processor reporting SRSO_NO, BTC_NO, no BHI (`speculation::bhi` answering not affected, never `BHI_NO` alone; F-85) and no ITS, with the return predictor cleared at the root switch, the exit IBPB may be skipped, decided at boot, printed, failing closed (`MICROKERNEL.md` §7, ledger 941; nazuna does not qualify); on AArch64 the Spectre-BHB clearing sequence on every exit. `partition`: barriers only at partition switches. Requires `personality=user` | `exit` (the customer: 1.5x seL4 for `max`, 660 ns) | `partition` | not applicable | not applicable | `exit`: all; `partition`: `sc2`, `none` | — | M3 |
| `ipc_fastpath` | `off`, `on` | the fast path for `channel_write_read` (0x1013) | `off` until the 2026-10-02 rule is met, then `on` | `on` (the rule binds `max` only) | `on` | `off` (today's certified default) | `off`: all; `on`: `sc2`, `none`, and `sc4` and `present` once the rule is met | the boot option `ferrix.fastpath` until BF6; the flag since (L.x86_64.159) | M0, built |
| `restricted_fastpath` | `off`, `on` | K1's fastpath for the restricted exit and re-entry. Requires `personality=user` | per K1's review | `on` | not applicable | not applicable | per K1's review | — | M3 |
| `restricted_window` | `off`, `on` | An armed call answered by a kernel-written stub with no root write, while no other processor is in the space (`microkernel/RESTRICTED-EXIT.md`, ledger 6787, 6998). `on` requires `restricted_fastpath=on`, and is built on x86-64 only | `off` | `off` | not applicable | not applicable | `off` | — | M3 |
| `fault_ahead` | `off`, `on` | linuxd: a read fault brings the file pages its object holds in the aligned 16-page group, and a write fault on a walk through plain private anonymous memory commits the next seven with it. Under `on`, up to seven pages a walking region are charged before they are touched, a stated residual as Linux's THP is. `fast` on; `max` off, since a job there is charged for what it touched (ledger 6537, A6). Requires `personality=user` |
| `kernel_memory` | `retyped`, `heap` | K16's memory from the job's own reservation, or today's fallible, charged shared heap | `retyped` | `heap` | `heap` | `heap` | `retyped`: all; `heap`: `present` (AoU-5), `sc2` (under `fast`'s justification), `none` | `heap` only | M6 |
| `schedule` | `windows`, `edf`, `fair` | K9's static windows with fixed priorities inside them (C6) and no fair class (C3); partitioned EDF with a hard CBS above the fair class (`ferrix-sched-edf`, K9 §2a), stage 14's HardRt in its first form; or today's fair scheduler | `windows` | `edf` | `fair` | `fair` | `windows`: all; `edf`: `sc2`, `present`, `none`; `fair`: `present` (with AoU-4: no timing claim), `none` | `windows` ad hoc (K9 §4), `edf` ad hoc, `fair` | M3 |
| `checks` | `on`, `off` | the in-kernel boot checks compiled in. With `on`, the boot option `ferrix.checks` still chooses whether they run, as today; a certified profile permits it only with the checks running. `off` is for ad-hoc builds only, and `xtask check` builds an `off` variant on every architecture so it cannot rot (BF7) | `on` | `on` | `on` | `on` | `on`: all; `off`: `none` | always compiled in | M0 |
| `program_barrier` | `switch`, `session` | `switch`: the barrier at every switch between programs not in one marked speculation domain (today's rule, SPECULATION §3). `session`: §3.1 below | `switch` | `switch` | `session` | `switch` | `switch`: all; `session`: `none` | `switch` | M0 |
| `ssbd` | `always`, `on_request` | Speculative Store Bypass Disable for every program (today), or per thread for programs that ask (§3.1) | `always` | `always` | `on_request` | `always` | `always`: all; `on_request`: `none` | `always` | M0 |
| `smt` | `off`, `stibp` | `off`: the kernel runs one hardware thread per core (§3.1); `stibp`: sibling threads run, with STIBP or eIBRS/AutoIBRS's own cover | `off` | `stibp` | `stibp` | `stibp` | `off`: all; `stibp`: `sc2`, `present`, `none` | `stibp` (SMT runs today; AoU-11 asks the integrator to disable it only on MDS-affected parts) | M0 |
| `runtime_trades` | `none`, `game_mode` | whether the image contains game mode's privileged, per-application run-time trades (§3.1); with `none` their code is absent | `none` | `none` | `game_mode` | `none` | `none`: all; `game_mode`: `none` | not built | with game mode's design |
| `runtime_settings` | `fixed`, `live` | whether the kernel contains the entries by which a program changes a system setting at run time (`KERNEL-CRATES.md` §6.2: `sethostname`, `setdomainname`, `/proc/sys` writes, `clock_settime`, `settimeofday`, `syslog`'s clears, `/proc/sysrq-trigger`, sysfs `bind`/`unbind`, `reboot(RESTART2)`). `fixed`: the removable crate `ferrix-kernel-settings` is not linked and each entry answers `EPERM` at its dispatch, before any argument check; `live`: it is, and they act as today. **Not removed by `fixed` today**: powerctl (still in the kernel, deactivated by `ferrix.powerctl`, which no profile permits; step 2 moves it, with native entries answering `NOT_SUPPORTED`), and cgroupfs's budget writes (a residual: a claimed fixed profile reaching the kernel's cgroupfs needs a budget-sealing design review first). A `fixed` kernel is link-only until a fixed profile builds. With `personality=user` the Linux entries are linuxd's, which binds its own the same way (M5). Ledger 3558 (5), (9)-(11), 3623 | `fixed` | `fixed` | `live` | `live` | `fixed`: all; `live`: `present`, `none` | `live` (today's tree) | this landing |
| `linux_abi` | `on`, `off` | whether the kernel offers the Linux ABI beside the native one (`LINUX-ABI-SEPARATION.md` §11.6-11.8); its levels are its placement's, `personality`. `off` compiles the Linux layer (`syscall`'s personality modules, `fs`, `net`, `interfaces`), `stages_check` and the check modules that run a Linux program out; it is build-only and boots nothing useful until that document's §7 rows land (§11.11), and `xtask check` builds it on every architecture | `on` | `on` | `on` | `on` | `on`: all, its level carried by `personality`; `off`: `none`, until a profile carries it with its own evidence, the board glue then classified or cut (cut by `board_glue=off`, E1b) (ledger 3257 (1), 3208 (6)(g)) | `on` | §11.11 (build-only) |
| `board_glue` | `on`, `off` | whether the kernel contains the board glue, the two parts that tell the item about a board's own peripherals and boot mode (`ferrix-kernel-board-stm32mp1`, the DK1's display, USB host, GPU and SD card and its boot mode; `ferrix-kernel-board-gs201-usb`, the Pixel 7's USB device controller), dependencies of the binary only in its table keyed `cfg(ferrix_board_glue = "on")` (`microkernel/CORE-WITHOUT-EXTENSIONS.md` E1b). `off` compiles neither: such a kernel publishes none of those boards' own peripherals, so no driver is handed one half prepared, keeps no boot mode (reboot's word answers "this machine keeps no boot mode"), names `board_glue=off` on its `build` line and, without the Linux ABI, says at its `hooks` line that it has no board glue. The load in ring 0 requires the boards' registrations, so `off` conflicts with `personality=kernel`; under `personality=user` no glue is installed in either value (M5-LIFT §2), and `off` leaves it uncompiled: that combination resolves at level `none`, but no step of `check` compiles it, only its graph is read (`check-core-without-extensions.py`), and it differs from `fast`'s by two dependencies no user build names in code. What `off` does on the DK1 and the Pixel 7 is argued from the code (`discovery::board::Boards::find`, `power::request_boot_mode`) and shown only on QEMU machines that have neither board (ledger 9647 G2; docs/BACKLOG.md) | `on` | `on` | `on` | `on` | `on`: all; `off`: `none` (ledger 9212 Q1.1) | `on` | E1b |
| `frame` | `default`, `staggered` | `schedule=windows`' frame (`microkernel/K9.md` §4, §5): `default` is WN.2's, partition 0 for 1 ms at the start of every 10 ms on every processor at once, the frame every image counted for a claim keeps; `staggered` gives processor *k* of *n* partition 0 for the seal's 500 us floor at *k* · 10 ms / *n*, partition 1 before and after, so *n* - 1 of *n* processors serve partition 1 at every instant (K9 §5.3, a 60 Hz game). `staggered` is marked `outside_claims`: refused on every architecture its build's profile names in `claim_architectures`, an ad-hoc build of that profile included, and allowing `none` alone (xtask's `flags::built_for`, its host test `the_staggered_frame_is_outside_every_claim`); so it builds for x86-64 `max`'s development build (`--kernel-profile max --set frame=staggered`) and for no claimed architecture of any profile. Without `schedule=windows` no frame is built and `default` selects nothing. Ledger 11394 K1 (the consultant in the customer's stead, reversible): making `staggered` `max`'s default everywhere waits for the customer | `default` | `default` | `default` | `default` | `default`: all; `staggered`: `none`, `outside_claims` | `default`, `staggered` on x86-64 | K9 §5 |
| `board_watchdog` | `gs201`, `none` | which board's hardware watchdog the kernel contains support for. The core keeps a list of them (`src/kernel/core/hw_watchdog.rs`) and names no board; the composition root registers what the profile builds in, before `power::init` has the architecture look for watchdogs. `gs201`: `ferrix-kernel-board-gs201-watchdog`, the Pixel 7's two watchdogs that ABL leaves running, fed while the kernel runs and fired to reset it so its `ramoops` log survives, a no-op on a machine without them (AArch64 serves them today). `none`: no watchdog support; on a Pixel 7 such a kernel is reset about half a minute after boot | `gs201` | `gs201` | `gs201` | `gs201` | all | `gs201` | today |
| `board_uart` | `stm32`, `none` | which board's own console port the kernel contains, beside each architecture's own (the PL011 on the Arm pair). The core keeps one slot for it (`src/kernel/core/board_uart.rs`) and names no board; the composition root registers what the profile builds in before the console is brought up, and the ARMv7-A console offers it by the tree's `compatible` and by `console=`. `stm32`: `ferrix-kernel-board-stm32-usart`, ST's USART on the DK1's STM32MP157. `none`: no board port; such a kernel has no console on a DK1, and the ARMv7-A boot check counts three console trees, not four | `stm32` | `stm32` | `stm32` | `stm32` | all | `stm32` | today |
| `dma_queues` | `off`, `kernel` | what a machine with no IOMMU gets. `off`: a device that reaches memory needs an IOMMU, or its driver is refused. `kernel`: in a virtual machine shown to have none, the kernel writes a virtio device's queue itself and its driver is never told an address; an IOMMU comes first under both (`docs/DMA-MEDIATION.md` §11, ledger 12776, 12778). `sc4` and `present` do not allow `kernel`: O.DMA is met by an IOMMU alone. Built for x86-64, ad hoc and with no claim, and in builds of `fast` alone (`only_in`: xtask refuses it in every other profile's, an ad-hoc one included) | `off` | `off` | `off` | `off` | all | `off` | today |

**`restricted_window=on`, as the resolver takes it (ledger 7224):** with `restricted_fastpath=off`, or `max`'s values:
refused, "requires restricted_fastpath=on". With any other personality: refused, "requires personality=user". With
`--kernel-profile fast`: **not refused**, it reads `profile=none level=none`, buildable. For AArch64: **not refused by
the resolver**, as `built_for` answers at judged none and every building profile is none, so `built_on` and `allows`
hold nothing here today; what stops it is a compile error, `arch/mod.rs` naming `x86_64`. So it is in no profile's
file, and an ad hoc command on x86-64 can build it, as this branch's own figures did.

### 3.1 The speculation flags' mechanisms (ledger 931)

* **`program_barrier=session`** (DF2) is a **desktop-only departure** from
  the 2026-10-01 domain rules, at level `none`; those rules stay unchanged
  for every certified value. (a) Under `session` a domain is a marked job
  **and its whole subtree**, since a session's applications run in child
  cgroup jobs; a move within the subtree stays in the domain, a move out
  leaves it. (b) A program outside every domain keeps the barrier to and
  from everything: "barriers only between domains" never means "none for
  unmarked programs". (c) A program that asks by
  `prctl(PR_SPEC_INDIRECT_BRANCH)`, or runs under a seccomp filter, leaves
  the session's domain, so a browser's sandboxed renderer, running a
  website's code, keeps the barrier against the rest of the session. (d)
  **F-64 is fixed before `session`'s code lands**: `session` makes domain
  leaves common (every `su`, `sudo`, `login`, `pkexec`, and (c)). (e)
  `SPECULATION.md` gains a desktop section naming `session`'s exposure.
* **`ssbd=on_request`** (DF3): SSBD is a per-thread setting, written at a
  context switch only when the next thread's setting differs (`SPEC_CTRL`,
  or `VIRT_SPEC_CTRL` under AMD's KVM). The kernel runs with the current
  thread's setting, as Linux does, and that exposure is named in
  `SPECULATION.md`. `PR_GET_SPECULATION_CTRL` answers truthfully in every
  profile, and inheritance across `fork` and `exec` follows Linux.
* **`smt=off`** (DF4) is done by the kernel, not left to firmware. (a)
  x86-64: siblings are found from CPUID's topology leaves (0x1F, 0xB); only
  each core's first thread is started for work, and the others are parked by
  the kernel after the setup a parked thread needs (on Intel, `CR4.MCE` set:
  a machine-check broadcast reaching a sibling left in wait-for-SIPI with
  `CR4.MCE` clear shuts the machine down, which is why Linux brings siblings
  up once under `nosmt`). Firmware with SMT off is accepted as equivalent and
  named on the boot line. (b) AArch64: a check only, since the A78AE has no
  SMT; `MPIDR_EL1.MT` reads 1 there, so topology comes from the firmware
  tables' CPU map. (c) A boot check counts the threads running per core and
  requires 1 under `smt=off`, with a negative control that starts one
  sibling and fires it.
* **Game mode's trades** (DF5), under `runtime_trades=game_mode`: per
  application and audited, and only from the relaxable set around the game's
  job: the program barrier, SSBD and STIBP. They never trade `desktop`'s
  always-on list, since the kernel's entry defences protect the whole machine
  from the game. Turning everything off is `mitigations=off`, a build, never
  a run-time trade.
* **Moving Zenbleed's and GDS's fixes out of the `mitigations` flag** (DF6, built
  2026-11-04, `L.x86_64.123` holds in every build) was a core code change (`speculation::vector_leak` and the
  `mitigations=off` build), and it changes `SPECULATION.md` §1's "off
  compiles out every side-channel defence". It gets its own small review
  with M0's flag work, and AoU-11's Zenbleed and GDS sentence is restated.
* **The light values show on every desktop boot** (DF8): a check that
  `desktop`'s boot line names `session`, `on_request` and `game_mode`,
  besides the planted controls (`program_barrier=session` in `max`,
  `runtime_trades=game_mode` in `fast`, both refused) and (c)'s sibling
  count.

Not flags, and why:

* **`qemu_cpu`** (a profile's QEMU processor model per architecture; ledger 10312 J3,
  10626) is test-harness data, not kernel code: it changes no image, only which model a
  row boots on. `max` names `neoverse-n1` for AArch64, which reads CSV2, because `max`
  stops on a processor that neither issues its exit barrier nor shows itself unaffected;
  every other profile names none and boots on xtask's default. An architecture name xtask
  does not know fails the profile's load. `FERRIX_ARM_CPU_OVERRIDE` is the one way past it,
  for one lawful use, the stop's own control (a `max` image on a processor without CSV2
  stopping by name), and the boot's `qemu:` line then says "(override of profile max)".
* **The architecture** is a build axis, not a flag: every profile builds for
  x86-64, AArch64 and ARMv7-A, and each profile names the architectures its
  claim covers (`max` and `fast`: AArch64 for now, `MICROKERNEL.md` §6.5).
* **`ferrix.devmgr=kernel|init`** retires with `DEVMGR_START` at M5
  (`MICROKERNEL.md` §3). Until then it stays the boot option it is.
* **`driver_updates`** (whether the image carries `drvupdated`) is image
  content, not kernel code. It stays in `reference_configuration` and each
  profile names its value: `absent` in `max` and `fast`. The product
  signing design (`docs/SIGNING.md` §10.1, 2026-10-24, for review) makes
  drvupdated's D3 buildable without changing that value. It proposes two
  more image keys, `slot_signing` and `rollback`, each to come here with its
  own review. Nothing in this document changes until then.
* **`settings_writer`** (`absent` | `present`; ledger 3558 (6), (13), 3595
  (C3)) is image content beside it: whether the image carries `settingsd`,
  `settingsctl`, the `settings.*` authd policies and lode reload's writer
  (`SETTINGS-WRITER.md`). `absent` in `max` and `fast` (not read-only, not
  refusing: absent, (13)), `present` in `present` and `desktop`. A profile
  with `present` requires `runtime_settings=live`, and xtask refuses an
  image with `absent` that carries any of those programs, as it refuses
  `drvupdated` (`native::refuse_updater`); lode reload is a build value of `lode`, off in an `absent` image, and xtask refuses an image whose `lode` still holds it (3623 (R18), ledger 7011 LV.4). `check-build-flags.py` refuses `present` without `runtime_settings=live` and any key a profile leaves unset (3623 (R17)). `lode-crashd` is not in it; it
  is `crash_collector`'s (3595 (C3)). Each value allows: `absent` all,
  `present` `present` and `none`. `config_updates` (3564 (S11)) is a later
  key of the same kind, not built.
* **`packages`** (`absent` | `development`; ledger 12854 P1, 12855) is
  image content: whether the image carries the package manager, `/bin/pkg`
  (`docs/PACKAGES.md`). `development` in `fast` and `desktop`; `absent` in
  `present` and, by the customer's decision of 2026-12-25, in `max`, which
  is never to carry one. `pkg::carried` leaves it out of an `absent` image,
  and xtask refuses an `absent` image that holds it
  (`initramfs::refuse_package_manager`); `test-pkg` runs only under a
  `development` profile (`--kernel-profile fast`; on ARMv7-A, which fast
  is not built for, `desktop`). Which keys a carried
  `pkg` trusts stays the level's to decide (`pkg::image_anchors`: the
  development package anchors at level `none` alone). `absent` allows every
  level; `development` allows `none`, and is **held** at `sc2`: a value's
  `held` levels allow it at one of them only while a profile holds that
  level as its `target_level` with `level = "none"`, never once `level`
  claims it. So fast, held to sc2 until M7, may carry `development`, and
  M7, writing `level = "sc2"`, must set fast's `packages` to `absent` with
  the claim, which `check-build-flags.py` then forces. `held` relaxes the
  rule that holds an unclaimed profile to its target (ledger 7011 LV.1), so
  only this key may carry it and no flag value may (12855 H2); another use
  goes to the consultant first (SAFETY-MANUAL AoU-51).
* **`bad_frames`** (`persist` | `choice`; ledger 5579) is loader content:
  whether the UEFI loader's bad-frame mode is fixed at build time
  (`persist`: `max`, `fast`, `present`; its loader compiles no read of
  `ferrix.badframes`) or chosen by that boot word (`choice`: `desktop`
  alone). `loader_env` passes it as `FERRIX_BAD_FRAMES`, read from the
  resolved base profile, so an ad-hoc build keeps its base profile's value
  and the manifest agrees (`docs/MACHINE-CHECK-RESTART.md` §10). Each value
  allows: `persist` all, `choice` `none` alone.
* **Criticality levels** (K17) are set per job at run time by the partition
  manager, not per build.
* **Game mode** (the customer, 2026-10-11) is a privileged run-time trade on
  `desktop`; it is designed apart. Whether its code is in an image at all is
  the `runtime_trades` flag.
* **Zenbleed's and Gather Data Sampling's fixes leave the `mitigations`
  flag** and stay on in every profile, `mitigations=off` included: they stop
  real register leaks at no measurable cost, so they are not a speed trade
  (ledger 926).
* **What stays on in `desktop`'s default** (ledger 926): eIBRS or AutoIBRS,
  the Spectre v1 clamps, the SWAPGS fence and register clearing on entry,
  the return-stack refill or ERAPS at switches, VERW on MDS- and
  RFDS-affected processors, BHI_DIS_S or the branch-history loop on
  BHI-affected ones (F-84, F-85: under `mitigations=on`, no boot option, in
  every profile; a desktop-only opt-out of the VERW would be a new flag
  value through a design review, not a switch), SMEP, SMAP, PAN, W^X and KASLR. **`desktop` is deactivatable**:
  `--set mitigations=off` builds a desktop with none of the speed-trade
  defences and no claim, as today, and game mode's privileged run-time
  trades act when `runtime_trades=game_mode`.
* **Nothing of `desktop`'s leaks into a certified profile**: every lighter
  value above has level `none`, so the profile rule refuses it in `max`,
  `fast` or `present` (planted controls: `program_barrier=session` in `max`,
  `runtime_trades=game_mode` in `fast`, both refused); no certified image
  contains a run-time relaxation path, since the code is absent, not
  switched off; and the boot line and its audit record name every value.
* **Stand-ins until each value's own landing** (ledger 1039, condition 2).
  `desktop` names `ipc_fastpath=on`, `program_barrier=session`,
  `ssbd=on_request` and `runtime_trades=game_mode`, whose code is not built
  yet; `build-flags.toml` marks each `built = "stand-in"` with the value it
  `stands_in`. **Desktop's `build` line and its `FAU_GEN.1` b) record
  (`Config::Build`, `docs/certification/AUDIT.md`) name the declared value
  while the image runs the stand-in, today's stricter code**: `off`,
  `switch`, `always` and `none`. A stand-in is allowed only at level `none`,
  so no certified profile carries one, and the line overstates what the
  image relaxes, never understates it. Each value's own landing replaces its
  stand-in and this sentence's entry; DF8's check that desktop's line names
  `session`, `on_request` and `game_mode` stays throughout.
* **The boot options that stay** are a **registry** in `build-flags.toml`
  (BF4): `ferrix.checks`, `ferrix.root`, `ferrix.init`, `ferrix.onexit`,
  `ferrix.fbcon`, `ferrix.btrfs` and `ferrix.btrfs.seed` (test-only),
  `console=` (ARMv7-A, `arch/armv7a/console.rs`), `drm.edid_firmware`
  (`interfaces/display/edid.rs`), `nokaslr`, `nosmp`, and `ferrix.devmgr`
  until M5; and, read since the design, `ferrix.fbcon.small`,
  `ferrix.pstore` (read by the loader, through
  `ferrix_bootinfo::pstore::switch`), `ferrix.splash` (read by the loader
  alone, `desktop` only; `docs/SPLASH.md`), `ferrix.efifb`, `ferrix.apic`
  (x86-64), `ferrix.epp` (x86-64, the four names in `present`, any value
  in `desktop`; L.x86_64.182) and `ferrix.panic` (`halt` in every certified profile; `reset`,
  SAFETY-MANUAL AoU-32's stop-gap, in `desktop` alone). Beside the scan of
  reads, `check-build-flags.py` scans every `"ferrix.` string literal in
  `src/lib` and `src/boot` outside their tests: each is a declared option,
  in a file its `LIBRARY_READERS` names, or on its `NOT_OPTIONS` list with
  a reason (the loader's `ferrix.slot` words for `bootctl`,
  `ferrix.devmgr.update`, `ferrix.test`). **What the scan cannot see** is an
  option a library reads whose name does not start with `ferrix.` and is
  not yet a registry key, such as a new Linux-style word like `console=`;
  such an option is found only by a reviewer, or by the scan of reads once
  the reading file is in `LIBRARY_READERS`. Each profile names the **values** of each it permits, not only
  the names: a certified profile permits `ferrix.checks` only with the
  checks running, and never `ferrix.btrfs.seed`. A check fails on any read
  of an option the registry does not declare, with a planted reader as its
  negative control. `ITEM.md` §5 counts them per profile.
  **What an image then carries** is judged as xtask writes it
  (`tools/common/xtask/src/boot_options.rs`; ledger 10312 M1-M6, 10522 (C)),
  by one rule for every profile: a word of `CMDLINE.TXT` or `DEFAULTS.TXT`
  outside the run's profile's set stands only where
  `tools/common/data/boot-option-exceptions.toml` names it for that test,
  profile and architecture, with its reason and what the row then does not
  show, and the build prints that line; any other word refuses the image
  where the profile's level is above `none`, and at level `none` is printed
  as "this row is not <profile>'s row". The table's `never` list holds what
  no line excuses (`ferrix.unisolated`, `ferrix.vtd`, `ferrix.amdvi` under
  `fast` and `max`), and `check-build-flags.py` holds the table to its rules
  and `fast` and `max` to no test-only word (ledger 10906). A `--set` or
  `--personality` build has no profile and is not judged. Not read: a word a
  loader adds at boot, a slot image's header, a card's `CMDLINE.TXT`,
  `-append` and a device tree's `bootargs` (BACKLOG, item 4's row).
* **Build settings that change code without a cfg** are recorded in each
  profile and compared like the flags: the Cargo profile, the toolchain,
  the RUSTFLAGS and codegen options xtask passes, and the link mode
  (`build.rs` chooses it from `CARGO_CFG_FERRIX_MITIGATIONS_OFF` today).

**The fast path's rule** (the customer's call of 2026-10-02,
`OPAQUE-KERNEL.md` §9.7, kept with the mechanism changed from a boot option
to this flag): `max` builds with `ipc_fastpath=off` until one coverage run
has measured the fast path and its vulnerability-analysis entry exists; then
`max`'s value becomes `on`, recorded as a dated change to the profile. The
rule binds `max` only (the customer, 2026-10-13: "Only max"), so `fast`
builds with `on` from M0, and `fast`'s own ASIL B evidence covers the fast
path: its coverage measured in `fast`'s image and its
vulnerability-analysis entry written for `fast`.

Moving the switch from boot time to build time is an item change with its
own design note and review (BF6). The note lists: L.x86_64.159 and
L.x86_64.161 restated; the composition-root hook entry in
`certification-item.json` and `ITEM.md` §2's link-time hooks; whether the
system-call entry's flag test compiles out (a core and architecture change);
stage 9's boot line; FAU_GEN.1 b); the gate rows that pass
`--kernel-option ferrix.fastpath=on` until BF6 (`--set ipc_fastpath=on --no-claim` since) (BACKLOG row 436 among them),
moved to profile builds; the fast path's negative controls fired again under
the flag; coverage per profile, since the code is absent from `max`'s image
while the flag is off; and `ITEM.md` §5's count of boot options.

## 4. Levels

**Each level is defined once, in the flag file, as its full set of targets**
(BF2), and the level names are labels only. **"Allows" means per-standard
dominance** (BF10, ledger 925): a value allows a level only if, for every
standard in that level's set, the value's own set reaches at least that
target. So `present` and `sc2` are incomparable (`present` has DAL C and
EAL5+, which `sc2` lacks; `sc2` has ASIL B, which `present` lacks), and a
value that allows `sc2` does not thereby allow `present`. The gate has a test
for exactly that pair.

| Level | IEC 61508-3 | ISO 26262 | EN 50716 | DO-178C | IEC 62304 | Common Criteria (the TOE) |
|---|---|---|---|---|---|---|
| `none` | — | — | — | — | — | — |
| `present` (interim, today's item) | SC 2 | — | SIL 2 | DAL C | Class C | EAL5+ |
| `sc2` (`fast`) | SC 2 | ASIL B | SIL 2 | — | Class C | as `fast`'s ST says |
| `sc4` (`max`) | SC 4 | ASIL D | SIL 4 | DAL A objectives | Class C | EAL6+ |

A profile's claim must be allowed by every one of its values, standard by
standard; the gate fails a profile with any value that does not reach the
claim's target in some standard.

## 5. Files and commands

**The flag file**, `tools/common/data/build-flags.toml`, declares each flag:
its values, each value's highest level, and its `requires` and
`conflicts`, as Kconfig's `depends on` does:

```toml
[flags.personality]
values = { user = "sc4", kernel = "none" }
why = "the Linux layer in linuxd, or built into ring 0 (MICROKERNEL.md §4)"

[flags.fs]
values = { server = "sc4", kernel = "none" }
requires = { kernel = ["personality=kernel"] }
```

**The profile files**, `tools/common/data/profiles/{max,fast,desktop}.toml`,
set every flag (rule 4), the level, the architectures the claim covers, the
image content and the boot options the certified configuration permits:

```toml
level = "none"        # until M7, which writes "sc2" here and takes target_level out
target_level = "sc2"
claim_architectures = ["aarch64"]
image = { driver_updates = "absent" }
boot_options = { "ferrix.checks" = ["run"], "ferrix.root" = ["*"], "ferrix.onexit" = ["*"] }
build = { cargo_profile = "release", toolchain = "1.99.1" }
link = { x86_64 = "static PIE, PIC code model", aarch64 = "static PIE", armv7a = "fixed address with relocations" }

[flags]
personality = "user"
fs = "server"
mitigations = "on"
partition_speculation = "partition"
program_barrier = "switch"
ssbd = "always"
smt = "stibp"
runtime_trades = "none"
ipc_fastpath = "on"
restricted_fastpath = "on"
kernel_memory = "heap"
schedule = "edf"
checks = "on"
```

**The commands.** `cargo xtask build --kernel-profile fast` builds a profile
(`--profile` is already Cargo's release or debug profile, so the new option
has its own name). `--set flag=value` changes one flag for an ad-hoc build,
which then carries no claim. `cargo xtask check` builds every named profile
on every architecture. `cargo xtask flags` prints the resolved set for a
profile.

**The menu.** `cargo xtask menuconfig` shows every flag, boot option and
profile of these files in the terminal, as Linux's `make menuconfig` does. A
value chosen brings what it requires with the fewest other flags changed, and
the menu names them. The choice is kept in `build/kernel.toml`, or the file
`--kernel-config` names: the profile, and only what differs from it.
`cargo xtask build --kernel-config FILE` (`run`, `test-boot`, any command that
builds a kernel) reads it as if its words were given on the command line, so
it meets the same resolver and refusals, and a kernel with any flag changed
says `profile=none level=none`. No command reads the file unless it is named:
one left behind changes no gate's build. The options only a check may give
(`test_only`) are not in the menu, and the image keys are shown but not
changed, since a profile alone sets them.

**The boot line**, printed early by every kernel:

```
build profile=fast level=none personality=user fs=server mitigations=on partition_speculation=partition ipc_fastpath=on restricted_fastpath=on kernel_memory=heap schedule=edf checks=on
```

The kernel computes every word of it from `cfg!` (rule 6). An ad-hoc build
prints `profile=none level=none`.

**How the flags reach the build** (since CORE-WITHOUT-EXTENSIONS E1). xtask
hands `src/kernel/build.rs` the chosen words in `FERRIX_BUILD_FLAGS` and the
declared ones in `FERRIX_FLAG_VALUES`; the script makes them each kernel
crate's `cfg`s and `--check-cfg`s, as before. The flags a manifest keys a
dependency table on (`MANIFEST_FLAGS`: `personality`, `linux_abi`, `board_glue`,
`board_watchdog`, `board_uart`, `dma_queues`) also
go to rustc for every crate of each kernel target, as `--config
target.<triple>.rustflags=["--cfg","ferrix_<flag>=\"<value>\"",...]`, which
joins `.cargo/config.toml`'s array (`RUSTFLAGS` would replace it and stays
refused). Every path that builds, lints or measures a kernel crate goes
through `cargo.rs`'s `kernel`, `build_ahead` or `build_native` (linuxd's
crates), or `check.rs`'s two lint paths, all of which add them: the
builds, the boots, coverage, `test-removable`, `check-stack-depth`,
`check-frames`, `test-kernel-shape` and `test-ring0-budget` take the
kernel from `build_kernel`; clippy's `on`, `off`, `checks=off`,
`mitigations=off`, `smt=off`, `linux_abi=off` and `board_glue=off` lints; the Ferrocene step
(`check-ferrocene-rust.py`, its own `--config`). No host build, test, doc
or Miri run builds a kernel crate (`workspace::Members::excludes`); one
that did would be refused by the script for want of `FERRIX_BUILD_FLAGS`.
The tools that read Cargo's graph read the reference configuration's:
`check-crate-layering.sh` with `--target all`, `gen-soup.py` and xtask's
`gate_rows` with the flags given as above, `check-lift.py`,
`check-item-boundary.py` and `check-ring0-alloc.py` reading every target
table of a manifest, and `check-item-boundary.py`'s linked crates from
`cargo metadata`, which carries every platform's edge.
`check-core-without-extensions.py` reads the graph under
`personality=user` and `=none` on each target: no extension but the board
glue.

### 5.1 The image manifest

Every image carries `/etc/ferrix/image-manifest`, written by xtask from the
resolved build (the same `Resolved` that sets the kernel's cfgs) and the
profile's `image` table, mode 0644, root's. It is what a ring-3 program
reads to know what the image is, without the privilege `/dev/kmsg` needs
(the Settings app, 3558 (14): "fixed by this build (profile max)").
Lines of `key=value`, one per line, in this order, nothing else:

```
format=1
profile=present
level=present
claim=yes
runtime_settings=live
driver_updates=absent
settings_writer=present
```

`profile` and `level` are the build line's (`none` for an ad-hoc build,
whose `claim` is `no`); then every flag the Settings app shows a page for
(`runtime_settings` now, `crash_capture` with its crate), then every image
key in the profile file's order. A reader ignores a key it does not know and treats a missing file or
a `format` it does not know as "unknown", shown read-only, never as `live` (3623 (R19)). The file is a
statement for ring 3, not evidence: the kernel's build line (rule 6) is
what the gate compares and the audit record keeps, and `check-boot-line.py`
also compares the manifest an image carries with the profile on every
gated boot, so the two cannot disagree in a gated image: xtask reads the
entry back out of the initramfs the image was given
(`initramfs::keep_image_manifest`, into `build/<arch>/image-manifest`) and
hands it to the check (`--manifest`). The Settings backend's reader is ring 3
and reads only this file; the format changes only with `format`'s number.

## 6. What M0 builds

Until M3 to M6 build the second values, most flags have one value only. M0
builds:

1. The flag file (flags, levels, the boot-option registry, `lands`) and the
   four profile files: `present`, `desktop`, `max` and `fast`.
2. The resolver in xtask, the `--check-cfg` generation, and `unexpected_cfgs`
   denied.
3. `mitigations` moved onto the new scheme (`ferrix_mitigations="off"` in
   place of `ferrix_mitigations_off`), `build.rs`'s link-mode choice with it,
   and **byte-identical images** as its check.
4. `ipc_fastpath` moved from the boot option to the flag (the item change
   of §3, under its own review).
5. `checks=off` as a build choice for ad-hoc builds, built by `xtask check`.
6. The kernel's boot line from `cfg!`, the gate's comparison of it, and the
   audit record it becomes.
7. The profile rule in `check-item-boundary.py`, with
   `certification-item.json` gaining the levels, the flags' levels and the
   components' levels, and `present` as today's reference configuration.
8. The checks of §2 and §3: no `ferrix_` cfg outside the kernel's crates, no
   undeclared boot option read, a `--set` build refused, each with its
   negative control.
9. `xtask check` building `present` and `desktop` on three architectures.

**`max` and `fast` before M5** (BF8): their files exist from M0 with their
true values, never with placeholders. The gate validates them statically
(every flag set, levels consistent, the profile rule), with a negative
control that a profile with an undeclared or below-level value fails. xtask
refuses to build them by `lands`, with a clear message naming the stage, and
`xtask check` reports them as "not yet buildable", not as red. So rule 4
forces a decision for both of them for every flag added from M0 on.

## 7. The consultant's answers (ledger 914)

1. **Levels**: an ordered scale for the gate, each level defined as its full
   set of targets (§4).
2. **Rule 6**: enough independence, with BF3's four additions (§2).
3. **`checks=off`**: right, for ad-hoc builds only, built by `xtask check`
   (§3).
4. **`max` and `fast` before M5**: files from M0 with true values, checked
   statically, refused by `lands` (§6).

## Where it stands

Design on branch `microkernel-plan`, 2026-10-13; the flag system, the
resolver and the boot line have been on `develop` since 2026-10-17 (see
`docs/roadmap/microkernel-m0.md`). On the run's unlanded branches `fast` and `max`
are still validated, not built; `--personality user` is `feature/mk-lift`'s. (Since: `personality=user` landed with M5's lift, fa0ead524, 2026-11-04; `fast` builds on AArch64, 4d8242298, 2026-11-05; `max` builds on AArch64 since its flip of 2026-11-26 and x86-64 refuses it by `built_on`, `tools/common/data/profiles/max.toml`.)

* First design review before code: **OK IF** BF1 to BF9, ledger line 914 of
  `~/.local/share/ferrix/cert-consultant/reviews.md`. This text folds them
  in: the interim `present` profile (BF1); levels as target sets (BF2); the
  resolver's four rules (BF3); the boot-option registry and the build
  settings (BF4); `ipc_fastpath` in `fast` per the customer's "Only max"
  (BF5); the fast-path move's design note (BF6); `checks=off` (BF7); `max`
  and `fast` before M5 (BF8). To be checked against the diff.
* The four new flags' design review: **OK IF** DF1 to DF8, ledger line 931,
  folded in (the `present` column and explicit levels; §3.1's mechanisms;
  the contact drafts corrected outside the repository). The 1.5x-seL4 rule
  for `max`: `hardened` refused, `exit` redefined as an IBPB on exit only
  (ledger 941, HR1 to HR7).
* Diff check: **OK IF** BF10, ledger line 925, and **M0's code may start**.
  BF10 is folded in: per-standard dominance with the scale as labels and a
  test for the incomparable `present`/`sc2` pair (§4); no claim between the
  flip and M7 (§1); the link mode per architecture (§5).
* **The customer delegated the barrier, the contacts and the board to the
  consultant** (2026-10-13: "let the cert agent decide. ideally it shall be
  almost not realizable on desktop, maybe even deactivateable, as it is not
  certified anyways, and max security for max"). Its decisions, ledger line
  926: `max` with `partition_speculation=exit`, `smt=off`; `fast` with
  `partition`, `smt=stibp`; `desktop` with `program_barrier=session`,
  `ssbd=on_request`, `runtime_trades=game_mode`, and Zenbleed's and GDS's
  fixes out of the `mitigations` flag. **The four new flags need this
  document's design review before any code** (sent).
* M0's code may start (the consultant: BF1 to BF4 written in). The
  fast-path move gets its own item review (BF6).
* **M0's parts A and D, built** (branch `m0-flags`, 2026-10-13, for the
  consultant's review before landing): the flag file and the four profiles
  (§5); the resolver, `--kernel-profile`, `--set` and `cargo xtask flags`;
  the flags reach the kernel crate alone, as `cargo::rustc-cfg` from its
  build script, with `--check-cfg` from the flag file and `unexpected_cfgs`
  denied; `mitigations` moved, with byte-identical kernels for `present` and
  `desktop` on all three architectures; the `build` boot line and its audit
  record (`Config::Build`); the gate, `tools/common/check/check-boot-line.py`,
  which reads the profile with its own parser; the profile rule in
  `check-item-boundary.py`, with each ring's and crate's `level` in
  `certification-item.json`; the source checks (`check-build-flags.py`);
  `checks=off`; `cargo xtask test-flags`; the load ratchet
  (`check-load-ring.py`). Decided where this document is silent, and open
  to review: (1) a value `desktop` names whose code is not built yet
  (`ipc_fastpath=on`, `program_barrier=session`, `ssbd=on_request`,
  `runtime_trades=game_mode`) builds as a *stand-in* for today's stricter
  value, only at level `none`, and the line still names it, which
  overstates what the image relaxes and never understates it; (2) the
  registry also declares `noactlr` (ARMv7-A, read today) and
  `ferrix.fastpath` (until BF6 moved it; retired since); (3) `ferrix-sync`'s clamp reads no
  cfg any more (rule 6 b), so `mitigations=off` keeps the two library
  clamps; (4) `max` has `restricted_fastpath=off` until K1's review; (5) a
  `--set` boot is refused by the gate unless `--no-claim` names it ad hoc.
* Landing review: **OK IF** (1) to (5), ledger line 1039, each of those
  decisions accepted. Met on the landing commit: (1) `xtask check`'s
  Ferrocene step (`check-ferrocene-rust.py`, M0 E) type-checks the kernel
  with the flags xtask resolves for each certified profile that builds,
  `present` today; (2) the stand-ins are said in words, in §3.1's list and
  in `AUDIT.md`; (3) `ITEM.md` §5 and `certification-item.json` say
  "type-checks (clippy)" and name the boots that link those builds; (4) the
  profile rule's self-test fails a buildable profile whose components sit
  below its level, so the note becomes a failure by `lands` alone; (5) the
  rows on the landing commit, named in its message. Owed: one L id for
  `build_flags::report` and `audit_words` before part B's first landing
  (`docs/BACKLOG.md`).
* Conditions check: **OK** on 9c22baf4a, ledger line 1051, transferring to
  a rebase under its R1 to R4. The branch was rebased twice more without
  conflict (onto 42e7bd521 and 17ebb8a4e, cited in the commit message).
* **Rebased onto main bf33c4cf9 (2026-10-17), with conflicts**, so R1 does
  not hold and the rows and the changed checks' controls run again. What
  main brought that the branch had to take in: xtask's command registry
  (`flags` and `test-flags` are now `Task`s), the kernel's lint over every
  package under `src/kernel`, the coverage profile and `--gdb`; the core's
  `boot_checks` (the `checks=off` constant moved there, so the core's own
  checks, the APIC's and the IOMMU's, compile out with the rest); the audit
  store's `Config::Pstore` and `Config::Efifb`, so `Config::Build` is 7,
  bring-up records seven configuration items, and the pinned boot records
  grow from eight to nine (`audit::BOOT_RECORDS`, H.AUD.2 restated), since
  the start-up record and seven items would otherwise push "the boot brought
  up" out of them; and four boot options read
  since the design, declared in the registry (above). `present` permits
  `ferrix.fbcon.small`, `ferrix.pstore=on` (the reference) and
  `ferrix.apic`, not `ferrix.efifb` (SAFETY-MANUAL AoU-31); `desktop` permits
  all four; `fast` and `max` none of them. Then rebased onto main 3a29477a7
  (panic-reboot): `ferrix.panic` declared, `halt` permitted in `present`,
  `max` and `fast`, `halt` and `reset` in `desktop`.
* Diff check of that rebase: **OK IF** (1) to (5), ledger line 2208 (on
  90084bf64). Accepted: `BOOT_RECORDS` 9 with H.AUD.2 restated (this branch,
  landing first, keeps `Config::Build` = 7; vtd-n150 renumbers to 8 and 10,
  ledger 2179 (4)); the permits as proposed; `checks=off`'s constant in the
  core's `boot_checks.rs`. Owed and done on the landing commit: (1) rebased
  onto main 241b704d5, conflicts in derived files alone, regenerated; (2)
  the general `"ferrix.` literal scan in `check-build-flags.py`, with its
  `NOT_OPTIONS` list, a self-test case and a control; (3) a boot control
  for H.AUD.2 with `BOOT_RECORDS` left at 8; (4) `coverage-owed.json`
  names `pinned()`'s edited lines and the new units for the next coverage
  run; (5) this entry. The landing hash and the rows' tags are in the
  landing commit's message. `check-build-flags.py` now
  follows `module::CONST` to the reader file of that module, and reads the
  library files named in its `LIBRARY_READERS` (`ferrix_bootinfo::pstore`),
  each with a self-test case. For the consultant's diff check before
  landing.
* **`linux_abi` (2026-10-23)**, the flag of `docs/LINUX-ABI-SEPARATION.md`
  §11.6-11.8, its first step built: `on | off`, last in the flag file's
  order, `personality` and `fs` each gaining `none`, every profile `on`, and
  `off` build-only with no claim (that document's §11.11). The design's
  reviews are ledger lines 3208, 3218, 3219 and 3220; this step's code
  review is ledger line 3257, OK IF (1) to (7). `off`, `personality=none`
  and `fs=none` allow `none` alone for now. Under `off` alone the kernel
  crate allows dead code and unused dependencies: removing that allow is a
  precondition of any profile carrying `linux_abi=off`, it shrinks as the
  checks that run a Linux program are re-homed, and any allow not
  predicated on `ferrix_linux_abi="off"`, or any widening of it, is a new
  review.
* **The kernel split (2026-10-23, branch `kernel-split-s3`)**: the flags now
  reach four crates, the binary and the core, item and load libraries, so
  rule 6 b reads "the kernel's crates" (ledger line 3282, (K3)). All four
  build with the one build script `src/kernel/build.rs` (a library names it
  as `build = "../build.rs"`; it refuses any other package and links only
  the binary), which `check-item-boundary.py` holds (K1); the core's
  `build_flag_word!` names every declared value, `check-build-flags.py`
  holds it to the flag file, each crate expands it into a word of its own,
  and the binary const-asserts the four words equal (K4).
* **`runtime_settings`, `settings_writer` and the removable crate
  (2026-10-24, branch `feature/settings-crate`)**: the consultant's rulings
  3558 (5)-(14), amended by 3595 (the crash hold and `lode-crashd` leave
  them for `crash_capture`/`crash_collector`); 3564's `config_updates` not
  built. The flag's row (§3), the image key and its manifest (§3.1, §5.1),
  and the crate (`KERNEL-CRATES.md` §6). Design review before code: **OK IF
  (R1)-(R21), ledger line 3623**, each condition answered in
  `KERNEL-CRATES.md` §6 and the landing message. Built: the flag (last in
  the flag file's order, so `audit_words` packs 15 flags in bits 0 to 29
  and the earlier flags keep their bits), every profile setting it and
  both image keys, the image manifest, xtask's writer refusal,
  `cargo xtask test-removable`, and the checks of §6.1.

* **Dependency tables keyed on a flag (2026-11-12/13, CORE-WITHOUT-EXTENSIONS
  E1, `docs/microkernel/CORE-WITHOUT-EXTENSIONS.md`)**: the binary's five
  Linux parts in `[target.'cfg(ferrix_personality = "kernel")'.dependencies]`
  (49bd1ae9e, landed ahead of its review on the customer's order, fixed
  forward by a9751d012, ledger 9361), so a `personality=user` or `=none`
  kernel compiles none of them. Design review ledger 9212 (M1-M7), the key
  ruled at 9361 (K1, K2). E1's debt (branch `core-ext/e1-debt`): rule 1's
  sentence and its count of features and `optional` dependencies; rule 6
  b's manifest half, the record's `keyed_dependency_tables` and its control;
  `build.rs` refusing none, another or two values, with three controls per
  flag and one for two values; the transport's paths listed in §5;
  `check-core-without-extensions.py` with its control; the graph readers
  made to read the reference configuration's graph. Diff check OK IF V1-V7,
  ledger 9510. Not built, as ruled there (M5 met in substance): a `check-cfg` declaration in the workspace manifest, since
  Cargo 1.99.1 reads none for a target table (a key naming an undeclared
  flag resolves without a word) and rustc lints no `--cfg` on its command
  line; `check-build-flags.py` holds every key to the flag file instead.
* **`dma_queues` (2026-12-22, `docs/DMA-MEDIATION.md` §11; ledger 12778 K3)**: the last flag, so
  the `build` line ends in `dma_queues=off` on every profile's boot. The flag word holds 61 of its
  64 bits with it: the next flag of more than three values, or the second of two, needs a wider word.
* **`board_watchdog` and `board_uart` (2026-12-18, branch `kernel/board-split`; the
  customer's)**: board support out of the core. The gs201 watchdog
  (`platform/google/gs201/watchdog.rs`) and the STM32 USART
  (`arch/arm_common/stm32_usart.rs`) move unchanged into
  `src/kernel/extensions/board/{gs201-watchdog,stm32-usart}/`, core ring as they were; the core
  keeps only the interfaces they register with, `hw_watchdog` and `board_uart`, which name no
  board. Both flags come after `frame` in the flag file, so the flag word gains four bits at its
  end and the `build` line ends in `board_watchdog=gs201 board_uart=stm32` on every profile's
  boot; every profile keeps today's behaviour. Both are the fourth and fifth of `MANIFEST_FLAGS`.
  Owed before landing: the consultant's review (both crates are core ring), the ring-0 budget's
  new figures, and the boots.
* **`frame` (2026-12-09, d10w, K9 §5; ledger 11394 OK IF K1-K5 on the design)**: the last flag,
  so the `build` line ends in `frame=default` on every profile's boot and the flag word gains two
  bits at its end. `staggered` is the first value marked `outside_claims` (the flag file's key, the
  resolver's rule in `flags::built_for`, before its level-`none` exception). The code's own review
  is owed (K2-K5).
* **`board_glue` (2026-11-13, CORE-WITHOUT-EXTENSIONS E1b, branch
  `core-ext/e1b-board-glue`; ledger 9212 Q1.1-Q1.4, 9510)**: `on | off`,
  last in the flag file's order, `on` in every profile, `off` allowing
  `none` alone and conflicting with `personality=kernel` (§3's row). The two
  board crates are in the binary's table keyed `cfg(ferrix_board_glue =
  "on")`, `board_glue` the third of `MANIFEST_FLAGS`. The `build` line ends
  in `board_glue=on` on every profile's boot, its only change; the audit
  record's word reads as before for `on` (AUDIT.md §1). `check` lints the
  kernel with no extension (`linux_abi=off`, `board_glue=off`) on every
  architecture. Its diff check is ledger 9647, OK IF G1-G8; the ring-0 rise
  +17, ledger 9665.
