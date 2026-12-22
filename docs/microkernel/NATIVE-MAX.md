# `native`: `max` without its Linux partition, in 8 MiB and without floating point

**Design for review, 2026-12-20, on develop 88c8a27e2.** No kernel code, flag or profile file is
changed by this document. The customer asked for "a more minimal max profile, that boots from 8MiB
and does not require floating point while still staying on the same security level as the original
max or even more secure (due to no linuxd exploit entry point)". Every figure says **measured** or
**estimate**. Boots were by hand on nazuna, `cargo xtask test-boot --arch riscv64`, no gate, no
evidence; logs in `~/.local/share/ferrix/logs/mxn/` there.

## The answer

**Not as a set of flag values today, and not "at max's level" by assertion.** The shape is right
and much of the machinery exists: under `max` the kernel already starts its safety partitions as
native programs (the partition manager's sealed, measured images, BOOT-AUTHORITY §1), and `linuxd`
is the QM partition beside them. Removing `linuxd` removes the largest unmeasured, unsealed program
the kernel starts (BOOT-AUTHORITY, owed Y.2: it "builds its programs' code at run time on
purpose"), the Linux ABI's surface, the restricted exit and the lift. But four things stand in the
way, each named below with its price:

1. **Max's isolation values are keyed on `linuxd`.** `kernel_memory=retyped` and `schedule=windows`
   declare `requires = ["personality=user"]` (`build-flags.toml`), and the boot authority that seals
   the frame, starts the manager and devmgr, and seals memory is `#[cfg(ferrix_personality =
   "user")]` (BA.1). The seal itself is called from `linuxd`'s start (`linuxd_start.rs:423-427`),
   once `linuxd`'s process is made and before it runs (`mm/seal.rs`: "`linuxd` has not run"), with
   `linuxd`'s partition as its payer. Without `linuxd` today those fall back to `heap` (present, sc2
   and none: not sc4) and `fair` (present and none): a profile weaker than `max`, not equal.
   Further: `personality=none` builds the hybrid shape (`ferrix_shape="hybrid"`, since `build.rs`
   gives `micro` to `personality=user` alone), so it compiles code `max` cuts (158 shape sites:
   init and its check, x86-64's signal frames, the hybrid's panic entries); and `linux_abi=off`
   compiles `discovery/appliance.rs`, a second starter of native first processes that reads no
   measurement or seal (ledger 12636, W4 and W5).
2. **The values that remove Linux allow `none` alone.** `personality=none`, `linux_abi=off`,
   `fs=none` and `board_glue=off` allow only level `none` (ledger 3257 (1), 3208 (6)(g)) "until a
   profile carries them with its own evidence". This document is that profile's design; the evidence
   is its §6's last steps.
3. **The checks that borrow a Linux program are not built under `linux_abi=off`** (22 modules plus
   `stages_check` and `service_check`, LINUX-ABI-SEPARATION §11.11, row 13). A requirement `max`
   verifies with them is unverified here until a native harness runs it. "The same level" means the
   same requirements verified, or each one argued not applicable.
4. **The RV64 kernel touches the FP unit on every user switch.** `ferrix_user_save` sets
   `sstatus.FS` and runs `fsd`/`fld` for all 32 registers (`arch/riscv64/switch.rs`). On a core
   without F and D that is an illegal instruction in S-mode, so a soft-float machine stops in the
   kernel at the first switch between two user programs.

**8 MiB is plausible for the kernel itself** (§3): measured on RV64, a native-only release kernel
loads 2.74 MiB and uses 0.91 MiB more by the end of boot. What does not fit today are the fixed
promises sized for a large machine (the kernel pool's 16 MiB, devmgr's 16 MiB, the drivers'
promises) and the UEFI firmware the RV64 port boots through (EDK2 needs 128 MiB, SMALL-MEMORY §2).

**No floating point is easy apart from (4).** The kernel and every native program are built for
`riscv64imac-unknown-none-elf`, soft-float, already. The Linux programs are hard-float
(`riscv64gc-unknown-linux-musl`), and this profile has none. The UEFI loader is built for
`riscv64gc-unknown-none-elf` (`tools/common/xtask/src/paths.rs`), hard-float too; a board without
UEFI boots without it (N5), and one with UEFI needs a soft-float loader.

**Estimate: about 100 points (75 to 145) to a profile that builds, boots and carries its own
evidence at level `none` with `target_level = "sc4"`, as `max` does today**, about 25 to 75 hours at
20 to 30 minutes a point. The Tang Nano 20K's hardware (§7) is a separate track.

## 1. What the profile is

Only the kernel in ring 0, as in `max`. In user space: the partition manager and its safety
partitions, devmgr and its drivers, every one a native program, measured and sealed. No `linuxd`,
no `btrfsd`, no Linux program anywhere in the image.

| Flag | `max` | `native` | Why |
|---|---|---|---|
| `personality` | `user` | `none` | no Linux personality |
| `linux_abi` | `on` | `off` | the kernel offers the native ABI alone |
| `fs` | `server` | `none` | no filesystem server; the partitions' images come from the sealed archive |
| `kernel_memory` | `retyped` | `retyped` | **kept**: needs §6's N0 and N1 |
| `schedule` | `windows` | `windows` | **kept**: needs N0 and N1 |
| `frame` | `default` | `default` | |
| `mitigations`, `ssbd`, `program_barrier`, `smt`, `checks` | `on`, `always`, `switch`, `off`, `on` | the same | |
| `ipc_fastpath`, `runtime_trades`, `runtime_settings` | `off`, `none`, `fixed` | the same | |
| `partition_speculation`, `restricted_fastpath`, `fault_ahead`, `restricted_window` | `exit`, `off`, `off`, `off` | `not_applicable` | each guards `linuxd`'s restricted mode, which is not built; `not_applicable` already allows sc4 |
| `board_glue`, `board_watchdog`, `board_uart` | `on`, `gs201`, `stm32` | per board (§7) | `max`'s are the Pixel 7's and the DK1's |
| image keys | `driver_updates=absent`, `settings_writer=absent`, `slot_signing=off`, `bad_frames=persist` | the same | |
| new: FP use by programs | (always) | `none` on RV64 | N4 |

**What leaves the trusted path:** `linuxd` and every Linux program, the restricted exit and entry
(`arch/*/restricted.rs`, K1), the lift, seccomp, `btrfsd`, and the boot options that only name them
(`ferrix.root`, `ferrix.init`). **What stays:** the native ABI, channels, jobs, the partition
manager, devmgr and the drivers, the IOMMU, retyped memory, the window frame, the boot checks.

**Also out:** `discovery/appliance.rs` and `arch::bios`'s diagnostic and web path, with their boot
options (`ferrix.web`, `ferrix.diagnostic`, `ferrix.unisolated`), by `cfg`, and those options
refused (NM5): one starter of first processes, the boot authority, never two. And the hybrid
shape's code: `native` builds `ferrix_shape="micro"`, as `max` does (NM1).

**Is it more secure?** Not as a claim (ledger 12636: NOT YET). Stated soundly: `native`'s TSF
interface is `max`'s native interface, less the Linux ABI, K1's restricted exit, seccomp and the
lift, plus what N2 adds. That is smaller only if it holds as a set, which needs the shape and the
appliance path above, the `off`-only lint allow's removal, and N2's additions reviewed one by one
(NM8 (c)). For the safety standards it removes no obligation. Two things are weaker unless §6
replaces them: the checks that borrow a Linux program (3 above), and the audit-read handle, which no
first process holds under `max` either (BA.7, BACKLOG 534): `native` names its holder, or carries
that gap openly with a native alternative, and the ST says which (NM13). Persistent audit is
outside the TOE, so the review needs none without `btrfsd` (ledger 12636, D5).

## 2. Where the boot changes

Today, under `personality=user` (`boot_authority::run`): the frame seals, the manager starts with
its partitions, devmgr starts detached, then `linuxd_start::run_with` makes `linuxd`'s partition job
and promise and its process, calls `boot_authority::seal()` with that partition as the payer, and
only then starts it (`linuxd_start.rs:423-428`). K16's *Where it stands* says "after `linuxd`'s
start", which is the same mistake this document first made (ledger 12636, W1): a docs batch fixes it.

Under `native`: the same order without `linuxd`. The seal is called from `boot_authority::run`
itself, after devmgr's start and the manager's READY. What the seal leans on in `linuxd_start`
today, each needing a home or an argument that it does not apply (NM6):

* `seal()` calls `linuxd_start::watch_refuses_after_the_seal` (`boot_authority.rs:205`);
* the seal's payer is `linuxd`'s partition (`note_payer`): `native` names another, the kernel pool's
  job or the manager's;
* further partitions start only through `linuxd_start::start_further`;
* `run()` hands the reserved table, the files end and netd's ends to `linuxd_start`: under `native`
  devmgr's ends meant for `linuxd` are dropped, with a boot line.

The rows (`Rows::judge`) judge the manager and devmgr as today, and the boot ends at
`FERRIX-BOOT-OK`, never `UNCHECKED` (NM10). A retyped boot that leaves the boot authority unsealed
stops by name, with its control FIRED (NM3). Nothing new is started, so `MICROKERNEL.md` §5's handle
table loses `linuxd`'s row and gains none, except an audit-read holder if NM13 names one.

## 3. Memory: measured, and the 8 MiB budget

Measured on nazuna, QEMU `virt`, 509 MiB, OpenSBI and EDK2, develop 88c8a27e2, `--set
personality=none --set fs=none --set linux_abi=off --set board_glue=off --set board_watchdog=none
--set board_uart=none`, every other flag at its ad-hoc default (`kernel_memory=heap`,
`schedule=fair`): stages 1 to 12 come up and the boot ends at `FERRIX-BOOT-UNCHECKED`. No process is
started (§6's N2).

| | debug, `checks=off` | release, `checks=on` |
|---|---:|---:|
| Kernel loaded (ELF `LOAD` segments' memory sizes) | 3.19 MiB | 2.74 MiB |
| of which writable, mostly zeroed | 1.16 MiB | 1.15 MiB |
| Used of managed memory at the end of boot | 776 KiB | 932 KiB |
| Watermark kept from programs | 3,360 KiB | 3,140 KiB |

The watermark is managed memory divided by 128, never under 256 frames (`mm.rs`, `WATERMARK_*`), so
at 8 MiB it is 1 MiB. Some of the 932 KiB scales with the machine (frame metadata); it was not
measured at a smaller machine, because EDK2 refuses to start below 128 MiB.

**The budget at 8 MiB, an estimate:** kernel 2.75, its own use at boot 0.9 or less, watermark 1.0,
firmware's resident part (an SBI implementation, no UEFI) 0.25 to 0.5: about 5 MiB, leaving about 3
for the first processes, their stacks and channels and the partitions' work. Owed before this
budget means anything: the first processes' images measured (the manager, devmgr, one driver, one
partition program), and the fixed promises sized for the machine (N5).

## 4. Floating point

Native programs never use the FP unit; the kernel never does. The only dependence is the save and
restore. **Proposal, as reviewed (NM11):** a flag `user_fp = full | none`, set explicitly by every
profile. `full` allows every level and is today's code, and under `full` a hart without F or D
stops the boot by name. `none` is built on riscv64 alone and allows `none` until its check lands;
`native.toml` keeps `full` until then, and the Nano's image is an ad-hoc build. `none` compiles out
the FS enable, `fsd`/`fld`, `SSTATUS_FS_INITIAL` in `USER_SSTATUS` and the floats in thread state,
so `sstatus.FS` stays off and a program's FP instruction traps. That the trap then ends the program
rather than the kernel depends on N2d's fault row: today a native program's fault under
`personality=none` stops the kernel (`trap.rs:807`, W7). The check comes after that row and runs on
QEMU rv64 *with* F and D: one FP instruction ends the program and the trapped FS reads zero; its
control puts `SSTATUS_FS_INITIAL` back and FIRES. A positive boot on QEMU rv64 without F and D
(`-cpu rv64,f=false,d=false`) beside it. x86-64 and AArch64 are not offered `none`, because no
claim needs it.

## 5. Programs: one source, the ABI chosen at build time

The customer (2026-12-20): "ideally we should replace the current entry points that are required by
programs using the linux endpoints with compile time traits so that we can replace them on the fly
with ferrix's own native ones, so that the switch works seamlessly". This is the userland half of
TINY-KERNEL D9's rule ("compile time traits ... which keeps duplicated code to the absolute
minimum") and of LINUX-ABI-SEPARATION §11.8 ("the switch is its inclusion").

**What programs call today.** Native programs reach the kernel's native ABI through one trait
already: `ferrix_native::Syscall`, which `ferrix_rt::Kernel` implements with the trap and the
tests with a mock. Their Linux calls bypass it, through `ferrix_rt::linux`'s free functions. Counted
at 88c8a27e2 over `src/user/system/native` outside `ferrix-rt` itself (`linux::<name>`
occurrences, checked by the consultant, ledger 12659 C1): `monotonic_nanos` 66, `linux::call` 29,
`close` 20, `read` 11, `write` 9, `munmap` 10, `reboot_restart` 2, the Unix-socket set (`socket`,
`bind`, `listen`, `accept4`, `peer_uid`, `sockaddr_un*`, `receive_timeout`, `unlink`) 30; and 51
bare raw calls more in lode (38), memkeep (8) and memscrub (5), which import `call` by name. The
directory also holds Linux-side programs (linuxd, linuxd-dies, btrfsd, restricted-check), counted
apart from a native image's. `ferrix-std`'s platform layer (`std/src/sys/ferrix.rs`) takes its clock and
`getrandom` the same way. `ferrix_rt::exit` decides at run time: the native `thread_exit`, and
`exit_group` if that is refused.

**What the kernel answers today (ledger 12659 B1, read at `main.rs:202-237`).** Ring 0 answers a
native process's Linux call only when `ferrix_load_built="ring0"`, that is `personality=kernel`
(`present`, `desktop`). Under `personality=user` and `none` it registers `NoLinux`, which answers
every Linux number `ENOSYS`: under `max` and `fast` every native program already gets `ENOSYS` from
each Linux call, and works only because `ferrix-rt` falls back at run time to the native call. So
the native backend is already the only one that works under `max`.

**The design.**

1. **A trait per concern, in one `no_std` crate under `src/lib/proto/`** (`ferrix-sys`, a name for
   the review): `Clock` (monotonic time), `Exit`, `Random` (fill), `Log` (a line at a level),
   `Memory` (unmap, protect), `Power` (restart), and `Endpoint`, a named service endpoint with
   listen, accept, connect, read, write, close and the peer's identity. `System` bundles them, with
   `Endpoint` as an associated type. The crate holds traits and types only: no call, no `cfg`.
2. **Two implementations in `ferrix-rt`, each holding its own ABI's calls alone** (ledger 12659
   B2): `Linux`, the Linux calls `rt::linux` makes (`clock_gettime`, `exit_group`, `getrandom`,
   ...), with no native call in it; `Native`, over the native calls the kernel serves under
   `personality=user` and `none`: `thread_exit` and the timers always; `clock_read` and
   `random_fill` (at most 4096 bytes a call, `BAD_STATE` until the generator is ready: the backend
   loops and fails closed) under `personality=user` by the `served` module
   (`syscall/native/lift.rs`), whatever `linux_abi` says, and under `personality=none` only with
   `linux_abi=off`; under `personality=kernel` they answer `ENOSYS` (ledger 12674 S1); and what N2d
   adds. `debug_write` is `ENOSYS`
   there and its handle is given only by `linuxd`'s start, so `Log` has no native backing until N2d
   serves it with a new handle row in §2's table, an authority to review (C3). For `Memory`, N2d
   asks first whether a program's own space handle serves `SPACE_UNMAP` and `SPACE_PROTECT`, which
   exist (C4). **A third, `Transitional`, is today's run-time fallback named**: native first, then
   Linux (`monotonic_nanos`, `exit`). It is the default while xtask passes no selector, so moving
   the call sites changes no behaviour (the programs' bytes and digests do change); it goes when
   (4) lands. **It is a dated debt** (12674 S2): once the selector lands, xtask refuses an unset
   `FERRIX_PROGRAM_ABI` for any image built for a profile, and (6) refuses `Transitional`'s note in
   every native image and every profile with a level or a `target_level`. Until then an image's
   ring 3 carries both ABIs' code, so (3)'s rule-1 claim is not yet true, and N6 has "no
   `Transitional` in the image" as a precondition.
3. **One of them is `ferrix_rt::System`, chosen when `ferrix-rt` is compiled.** Program code names
   `ferrix_rt::System`, or is generic over `S: System` where its tests want a mock, as code over
   `Syscall` is today. Static dispatch: no `dyn`, no run-time fallback, and the code of the other
   ABI is not in the program, which is BUILD-FLAGS rule 1's property brought to ring 3.
   `ferrix_rt::exit`'s run-time choice goes.
4. **The selector is a `cfg` xtask gives rustc, not a Cargo feature**, derived from what the
   image's kernel answers (B1): `Linux` where `load_built="ring0"` (`present`, `desktop`), `Native`
   everywhere else, `max` and `fast` included. A native program inside `linuxd`'s restricted mode
   would take `Linux`; none does today (restricted-check is a Linux-side test). Native programs are
   built once today and shared by every profile; with a selector they are built per backend, into
   a target directory per backend, so a profile switch does not rebuild them twice. A feature would be unified across one Cargo
   build: one program asking for the Linux backend would give it to every program built with it.
   The `cfg` is read in `ferrix-rt` alone; no crate under `src/lib` names it, as rule 2 (b) asks of
   the kernel's flags.
5. **No program reaches Linux past the traits.** A check (`check-program-abi.py`, with a TOOLS.md
   row) refuses, outside the Linux backend: `ferrix_rt::linux` paths and `use` imports, `numbers`
   and `crate::linux`, raw trap instructions in program code, and `ferrix-std`'s layer reaching
   Linux past the traits (C5). It is a ratchet while programs move, and a debt register as
   F-76's list is (ledger 1588 Q1.3; 12674 S4): a recorded count per file, which shrinks freely
   and grows only with a ledger line. At N2a's end a native image's programs stand at zero. Its control plants a bare imported `call`, the shape the first
   count missed, and FIRES. Each raw call becomes a trait method, or its program is found to be
   Linux-only and stays out of a `native` image (lode is a filesystem program no trait covers, C2).
6. **A wrong build is refused when the image is built** (B3). `ferrix-rt` writes the backend into
   an ELF note, inside the bytes K14 digests; xtask refuses an image any of whose ELFs, in the sealed
   archive or the initramfs, names a backend the image's kernel does not answer, or none: a check
   with a TOOLS.md row (T2) and a control FIRED through `gate.sh`. Spelled out (12674 S3): the note's
   name and type defined once; its three values (`native`, `linux`, `transitional`) and which each
   image accepts written down; a missing, duplicated or malformed note refused. Not a run-time refusal: the kernel's first-image loader
   loads only devmgr and the partition manager, every other program is mapped by its creator
   through `ferrix-process-builder`, and the hazard is already fail-closed by `ENOSYS`. So this
   section makes no item change.
7. **Peer identity differs and is decided, not hidden.** Linux's `SO_PEERCRED` gives a uid; a
   native channel's sender is attested by the kernel (K6). `Endpoint`'s peer is that attested
   sender, never a uid carried in data; each program's rule sits in one table per backend with the
   same meaning (drvupdated's `ROOT`, vport's `PEER_UID`, `log/watch`'s 0, lode's), and a backend
   that cannot attest refuses (C6). The socket users are drvupdated, vport, usbdev, devmgr-events,
   lode and `ferrix-rt`'s own `log/watch.rs` (C2); `Endpoint`'s design goes to review before their
   code (N2b).

**Not in scope: Linux programs.** init, authd, hyprix and the rest are built on musl's `std` and
are not in a `native` image. Their seam is `std`'s own platform layer (`target_os = "ferrix"`,
`docs/roadmap/native-std.md`), which can sit on these traits later. `ferrix-std`'s
`sys/ferrix.rs` moves onto them now, since native programs use it.

## 6. Steps

Each lands dark behind the profile or under `personality=none`, with `test-kernel-symbols` showing
`max`, `fast`, `desktop` and `present` unchanged, and its own review.

| # | Step | Points (estimate) |
|---|---|---:|
| N0 | The flag file and the shape, **one joint design with N1** (NM14): the boot authority and `ferrix_shape="micro"` keyed on one derived `cfg` defined once in `build.rs`, never on `load_built="none"` or scattered `not(kernel)` (NM1); `linuxd_start`, the restricted region, the promise check and the lift stay on `personality=user`; a table classifying the 247 `personality="user"` sites in 40 files and the 158 shape sites, `in_ring0_when` for partition-desc and cpio included (NM2, W9); `retyped` and `windows` as `conflicts = ["personality=kernel"]`, with the resolver's tests and a control, and check-item-boundary refusing `personality=none` at target sc4 until N6 (NM7); `max`, `fast`, `desktop` and `present` shown unchanged (NM4) | 8 |
| N1 | The boot authority under `personality=none`, landing with N0 or N0 fail-closed (NM3): the manager and devmgr without `linuxd`, the seal from `boot_authority::run` with its own payer, §2's four items homed (NM6), the unsealed-retyped stop and its control, the appliance and bios path cut and its options refused (NM5), the end at `FERRIX-BOOT-OK` (NM10) | 10 |
| N2a | §5's traits: the crate, both backends over the native calls that exist, `ferrix_rt::System` and its `cfg`, the call sites moved (the 68 clock reads, the 36 raw calls, `ferrix-std`'s layer), `check-program-abi.py` and its control | 14 |
| N2b | `Endpoint` over channels with kernel-attested peers, its own design and review first; drvupdated, vport and usbdev moved onto it | 8 |
| N2c | The ABI note and xtask's image-build check over every ELF (§5, 6): the check, its TOOLS.md row, its control | 3 |
| N2d | The native calls still missing (unmap and protect, restart, the rest of LINUX-ABI-SEPARATION §7 row 11) and a fault that ends a native process instead of the kernel (row 12). October priced rows 8, 11 and 12 at 36; N2a and N2b are row 8, and K15's `PROCESS_MAKE`/`PROCESS_RUN` and NS-11a's clock have landed since | 18 |
| N3 | A native test-program harness and parity (NM9): per requirement id that `max`'s rows verify, a check built into `native`'s own image with its control FIRED, or not applicable because its code is absent, shown by symbols or `cfg`, never by argument over code that is present. Named first, since `off` cuts them and they verify code `native` keeps: native_check, program_check, unmap_check, iommu/domain_check, object/domain_check, write_read_check, quota_check, device/config_check, the user and arch checks, stages_check, service_check. The orphan step with a planted control | 15 |
| N4 | `user_fp = full \| none` (§4, NM11), after N2d's fault row: the flag, the stop under `full` on a hart without F or D, the check and its control, the positive boot without F and D | 4 |
| N5 | Small memory: the kernel pool, devmgr's and the drivers' promises, the audit store and the early pool sized per build; the loader reading only loaded segments; a boot without UEFI (SMALL-MEMORY phases 1 and 3) | 10 |
| N6 | The profile's evidence: `native.toml`, its reference configuration in `certification-item.json`, rows, coverage and traceability per architecture; the four `none`-only values raised with that evidence; `main.rs`'s `off` allow removed (a precondition, LINUX-ABI-SEPARATION §11.11) | 10 |
| | **Total** | **100** (75 to 145) |

N0 and N1 come first, as one design back to review before any code (NM14): they are what makes
"max's level" possible at all, and they can be built and booted on QEMU before any native program
changes, since the manager and devmgr already run natively. Before any code, too: the ids for the
unsealed-retyped stop, the `user_fp` checks, the end marker and N3's checks reserved (NM14).

## 7. The Tang Nano 20K (a separate track)

Measured 2026-12-20 (Gowin place and route, the 4-pin wrapper, 50 MHz, 2 KiB caches): VexiiRiscv
RV64IMAC with supervisor mode and **Sv48** fits in 47% of the GW2AR-18's logic at 50.1 MHz, on a
two-commit local patch adding Sv48 (not simulated, not upstream). With F and D it does not route,
at Sv39 or Sv48. So this profile's "no floating point" is what lets the port's Sv48 layout run on
the board. Still to build there: the SoC around the core (SDRAM, UART, timer, interrupt
controller), M-mode firmware giving the SBI calls the port uses (timer, IPI, HSM, SRST, console),
and the board's description. A soft core on an FPGA is not certified hardware: any claim on it is
an assumption of use, and the board joins no claim without the customer's decision (D3). As
reviewed (NM12): a test bench only; nothing run there is evidence until D3; the core, its patch, the
gateware and the M-mode firmware are tools outside the item; a defect seen there is filed as a
finding.

## 8. Decisions only the customer can make

| # | Decision | Recommendation |
|---|---|---|
| D1 | The profile's name: `native`, or another | `native`: it says what it offers |
| D2 | Whether it is a named profile carrying `target_level = "sc4"` beside `max`, or `max` itself loses `linuxd` | **Beside `max`**: `max` keeps its Linux partition for products that need one |
| D3 | Whether RV64 joins any claim, and the Nano as a test bench or a platform | **Test bench**, until a certified RISC-V part is chosen |
| D4 | Which services it has: no filesystem, no network, or `netd` as a native partition | **None at first**; add by row |
| D5 | **Answered by the review (ledger 12636):** persistence is outside the TOE, so no persistent audit is required; the audit-read holder is NM13's | |
| D6 | Whether §5's traits land for every native program now, before `native` exists | **Yes, in two steps**: first under `Transitional`, today's behaviour, so no behaviour changes (bytes and digests do); then the selector, which moves `max`'s and `fast`'s native programs to `Native` (what already answers them) and `present`'s and `desktop`'s to `Linux`, each shown by its rows |
| D7 | The claim itself, once NM8 is met (3208 (7)) | the customer's, on the evidence |
| D8 | **The Linux-free BIOS appliance** (`discovery/appliance.rs`, `arch::bios`'s web and diagnostic path, the 2026-12-16 lab work). N0 makes `personality=none` micro, and `linux_abi=off` requires `personality=none`, so the appliance would be built nowhere (ledger 12683 J1): retire it as its own reviewed change, or keep it as an explicit build value that allows `none` alone and sits outside every claim | **Decided 2026-12-20, the customer: keep it separate**, as its own build value outside every claim (`NATIVE-N0-N1.md` §6). **2026-12-22, the customer: bring the Oracle overlay's patches into develop**, so it also starts from UEFI, with a disk (`docs/ORACLE.md`) |

## 9. What I did not verify

* No step is prototyped. The boots ran with `kernel_memory=heap` and `schedule=fair`, since
  `retyped` and `windows` refuse `personality=none` today; their cost at boot is not measured here.
* The first processes' sizes, and `max`'s own ring-0 image against this profile's, are not
  measured. October's `off` against `on` figures (6.75 to 1.18 MiB of text on AArch64) compare with
  `personality=kernel`, not with `max`'s `personality=user`, so they overstate the gain.
* N2's rows are re-priced from October's 36 for rows 8, 11 and 12, less a guess for what landed
  since. The 36 raw `linux::call` uses are counted, not read one by one: some may name calls no
  trait covers.
* The Sv48 patch to VexiiRiscv has not been simulated; the FP finding was read in code, not booted.

## 10. Review

**OK IF NM1-NM14 as a design direction; the "more secure" claim NOT YET (ledger 12636, 2026-12-20,
entry lines 12634-12656).** Internal review, not independent verification (F-27). No step may start
code on it: N0 and N1 come back as one design. §5 (the compile-time traits) was added after it
and had its own: **NOT YET for B1 and B2, N2c NOT YET for B3 (ledger 12659, entry lines
12657-12671)**; the direction holds (traits without calls or `cfg`, static dispatch, a `cfg` not a
feature, the check and its control, `Endpoint`'s design first). B1-B3 and C1-C7 are folded into §5;
it goes back once, as text.

| Part | Verdict | Status here |
|---|---|---|
| The shape, and BA.1 reopened | OK IF NM1-NM6 | Folded as owed: §1, §2, N0, N1 |
| N0 in `build-flags.toml` | OK IF NM1-NM4, NM7 | Folded as owed: N0 |
| "More secure" | NOT YET as a claim; NM8 before the four values allow sc4 | §1 restated |
| N3 parity | ruling; NM9, NM10 | Folded: N3, §2 |
| N4 `user_fp` | OK IF NM11 | Folded: §4, N4 |
| The Tang Nano | OK as a test bench, IF NM12 | Folded: §7 |
| D5 audit | answered; NM13 | Folded: §1, §8 |
| Before any code | NM14 | Owed: ids, the joint N0/N1 design |
| W1-W9 (the document against the tree) | corrections | Folded: W1 (§2, the answer), W2, W4, W5, W6, W7, W8, W3 (§2), W9 (N0) |
| §5 reworked (12674) | OK IF S1-S4 | Folded: §5 (2), (5), (6), D6. The code built needs its own review before take: `check` at the landing hash, the self-test's FIRED lines through `gate.sh control --expect`, `max`'s boots (AArch64, x86-64 dev) with devmgr and its drivers up and `present`'s four, PASSED through `gate.sh` |
| N0 and N1 joint design (12683, `NATIVE-N0-N1.md`) | OK IF J1-J11 | Folded into `NATIVE-N0-N1.md`; J1 is D8 here |
| The `appliance` flag, after D8 (12699) | OK IF A1-A6 | Folded: `NATIVE-N0-N1.md` §2, §6 |
| The traits' code (12713) | OK IF P1-P7 | P1: the Intel tag kept on Linux's `getrandom`. P2, P3: texts. P4: aliases counted, two plants, the record re-made (298 to 325). P5: the evidence, on the landing hash. P6: the `Native` and `Linux` backends are not compiled by `check` while `FERRIX_PROGRAM_ABI` is unset; clippy under `=native` and `=linux` on the four kernel targets, and `=bogus` refused, join `check` in the selector's commit (§5 (4)), the commit that first builds an image with either. P7 folded: N0-N1 §4 (1) names no job, §6's last paragraph gives the stop's key as `all(none, appliance=off)` |
| §5, the traits (12659) | NOT YET: B1 (keyed on `load_built`, not `linux_abi`), B2 (one ABI per backend), B3 (N2c is an image-build check, no item change) | Folded: §5 (2), (4), (5), (6), (7), N2c, D6; C1-C7 in §5 |

## Where it stands

2026-12-20: design on `docs/native-profile`, unlanded. **Reviewed OK IF NM1-NM14, ledger 12636**;
W1-W9 folded. §5 reviewed NOT YET (ledger 12659), B1-B3 and C1-C7 folded, back to review as text; **reworked §5 OK IF S1-S4 (ledger 12674)**, S1-S4 folded. **N0 and N1
as one design (`NATIVE-N0-N1.md`) OK IF J1-J11 (ledger 12683)**, folded; D8 decided (keep the appliance, separate), its `appliance` flag OK IF A1-A6 (ledger
12699), folded. The ids
(L.object x 5, 3 catalog codes above FX-0984) are to be claimed with `check-traceability.py
--claim` from this branch on nazuna, develop current.

**Built, outside the item and changing no behaviour** (N2a's first part, unlanded): `ferrix-sys`
(`src/lib/proto/sys`: `Clock`, `Exit`, `Random`, `Memory`, `Power`, `System`); `ferrix-rt`'s
`Native`, `Linux` and `Transitional` backends (`rt/src/system.rs`), `ferrix_rt::System` chosen by
`ferrix_program_abi` from `FERRIX_PROGRAM_ABI` and `Transitional` while it is unset; the 66 clock
reads and `ferrix-std`'s clock and random moved onto it; `rt::linux::monotonic_nanos` kept as a
forwarder to the `System`'s clock for the apps beside the tree, which call it there; `rt::exit`
through `Exit`. The Intel driver's random tag stays on Linux's `getrandom` (ledger 12713 P1): under
`max` and `fast` that is `ENOSYS`, so no object is tagged there, and the `System`'s generator would
tag objects of 1 MiB and more, a change of the display path that needs an Intel GPU to show.
`check-program-abi.py` and its record: 298 ways to Linux past the traits in 29 files as first
counted, 325 once the module and functions imported under other names are counted as well (lode +25)
and the Intel tag kept (+2), both allowed by ledger 12713 (P1, P4); `--self-test` FIRED on each of
its six plants. Not yet: xtask passing the selector (§5 (4), after the review), `munmap` and
`reboot_restart` onto `Memory` and `Power` (N2d), `Log` and `Endpoint`. Owed before any code: the ids reserved and N0 and N1 as one
design (NM14). K16's *Where it stands* carries W1's wording too, for a docs batch. No flag,
profile, id or kernel code exists.
