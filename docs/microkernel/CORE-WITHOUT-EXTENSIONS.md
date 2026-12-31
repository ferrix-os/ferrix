# The kernel built without its extensions

The customer, 2026-11-12, of `src/kernel/core/Cargo.toml` after the crate
split's S5: "clean up the core/Cargo.toml in the kernel, so that it is clearer
what is actually an extension and what is actually a core component", then "i
wanted actual groups in actual toml syntax", "it still looks like the linux
personality is required", and "your job is to fix that, so that everything in
extensions can be built without".

So the goal is not a comment. **A kernel builds with nothing under
`src/kernel/extensions/` and none of the libraries that exist only for the
Linux personality, and each manifest says which of its dependencies those are,
in a table of its own.** This continues `docs/LINUX-ABI-SEPARATION.md` §11.8
(the customer, 2026-10-23: "only make the include the switch surface") and
`docs/microkernel/CRATE-SPLIT.md`, which moved the parts out of
`src/kernel/core` and left the question of who still needs them.

## 1. Where it stands (measured on develop c29cca330, x86-64)

`linux_abi=off` (with `personality=none`, `fs=none`) is a build today
(LINUX-ABI-SEPARATION §11.11): it compiles the Linux code out by `cfg` and
links no symbol of it. But every crate is still an ordinary dependency, is
still compiled, and three kinds of code still name them:

| Who | What it names | Measured |
|---|---|---|
| The binary, `main.rs` | the parts, through one glob: `use ferrix_kernel_raised_checks::*`, which re-exports the load's, the item's and the core's trees, and the named flag words | With the seven extension packages taken out of `src/kernel/Cargo.toml`, an `off` build fails on 11 errors, all in `main.rs`, all from those two `use` lines |
| The core's product files | `ferrix-linux-abi` (56 names), `ferrix-vdso` (13), `ferrix-vfs` (6), `ferrix-cgroupfs` (2), in 27 files | With the four taken out of `src/kernel/core/Cargo.toml`, an `off` build stops at 47 resolution errors in 21 files, the first pass only |
| The item's product files | `ferrix-linux-abi` (14), `ferrix-vfs` (1), in 10 files | not built apart |
| Check files of both | 77 names in about 55 files | most are cut by `off` already |

What the core and the item name, by kind
(`~/.local/share/ferrix/po-2026-11-03/notes/nolinux/inventory.txt`):

* **`Errno`**, about 30 sites: `trap.rs`, `user/{vmo,space}.rs`,
  `object/pager.rs`, `syscall/uaccess.rs`, `audit.rs`, the two
  `restricted.rs`, `arch/*/mod.rs`, and the item's `boot_authority.rs`,
  `init.rs`, `power.rs`, `discovery/devmgr.rs`, `syscall/{mod,native,program}.rs`,
  `syscall/native/region.rs`, `main.rs`. `ferrix-vfs`'s is a re-export of
  `ferrix-linux-abi`'s, a struct over a number in a crate with no dependency.
* **Signal numbers and frames**: `SIGBUS` in `trap.rs`, `arch/mod.rs`,
  `arch/x86_64/mce.rs` (handed to the personality's `fault_signal` hook);
  the signal frames themselves in `arch/{x86_64,aarch64,armv7a}/signal.rs` and
  `signal/compat.rs`.
* **System call numbers** in the three entries (`Syscall`, `RtSigreturn`,
  `ArchPrctl`, `RESTART_SYSCALL`), **TLS descriptors** (`arch/x86_64/gdt.rs`),
  **hwcap** (`arch/{aarch64,armv7a}/mod.rs`).
* **The vDSO**: `arch/*/vdso.rs` or `mod.rs`, `timer.rs`'s `counter_nanos`.
* **cgroupfs** in `object/job.rs` (`Limit`, `controllers`); `ferrix-vfs` in
  `panic/catalog.rs` (one name) and `syscall/program.rs` (`OpenFile`).

## 2. The mechanism: a table per flag, keyed by the flag's `cfg`

`docs/BUILD-FLAGS.md` rule 1 stands: a flag is a key-value `--cfg`, never a
Cargo feature. Cargo has a table for exactly that:

```toml
[dependencies]
# what this crate is built from under every flag
ferrix-kernel-core.workspace = true

# The Linux personality built into ring 0: only a personality=kernel build.
[target.'cfg(ferrix_personality = "kernel")'.dependencies]
ferrix-kernel-load.workspace = true
ferrix-kernel-raised-checks.workspace = true
```

Cargo decides such a table from the `cfg`s rustc is given on its command
line, not from what a build script prints. Spiked on Cargo 1.99.1: with the
load under that table, `cargo tree -p ferrix-kernel --target
x86_64-unknown-none` lists it when `--config
'target.x86_64-unknown-none.rustflags=["--cfg","ferrix_linux_abi=\"on\""]'`
is given, and does not without. So:

* **xtask also passes the flags a manifest keys on as `--cfg` in the target's
  `rustflags`** (appended with `--config`, which joins the array in
  `.cargo/config.toml`; `RUSTFLAGS` would replace it). Today that is
  `ferrix_linux_abi` alone. `build.rs` stays the one place the kernel's code
  gets its `cfg`s from, and **refuses a build where `CARGO_CFG_FERRIX_LINUX_ABI`
  differs from the flag it was handed**, so the manifest and the code cannot
  be built under two values.
* The workspace declares the `cfg` to Cargo (`[workspace.lints.rust]
  unexpected_cfgs`' `check-cfg`), generated from the flag file as rustc's
  list is.
* A plain `cargo build -p ferrix-kernel` with no flag is then an `off` build
  of the manifest and whatever `build.rs` is handed: `build.rs` refuses it
  as above. Only xtask builds the kernel, as today.

No `cfg(feature = ...)` enters the kernel; `kernel_cargo_features` stays 0.

**Two flags, two keys** (ledger 9361 K1). The parts are keyed on
`ferrix_personality = "kernel"`, not on `linux_abi`: the load is in ring 0
exactly there, which is what `build.rs` derives `ferrix_load_built = "ring0"`
from, so the kernels built without an extension are `personality=user`
(`fast`, `max`) and `personality=none`. The core's and the item's Linux
libraries (E6) are another matter: they are needed wherever `linux_abi=on`,
`personality=user` included, so their tables are keyed on
`ferrix_linux_abi = "on"`. That is why xtask gives both flags to rustc, and
`build.rs` holds both to the flags it was handed.

## 3. The steps

Each is a landing with a design or diff check of its own. E1 is small and
makes the customer's sentence true for the extension crates; E2 to E5 are the
code that makes it true for the libraries; E6 is the manifests.

| Step | What | Touches | Size (guess) |
|---|---|---|---|
| **E1** | The transport (§2). The binary's five Linux parts (`ferrix-kernel-load`, `-raised-checks`, `-settings`, `-logctl`, `-net-ring`) move to the `personality = "kernel"` table; `main.rs`'s glob of the raised checks' crate and the load's flag word go under `cfg(ferrix_load_built = "ring0")`, with the item's glob otherwise. A check: a `personality=user` and a `personality=none` build's `cargo tree` names no package under the parts' place but the board glue, with a control. | xtask, `build.rs`, `src/kernel/Cargo.toml`, `main.rs` (item, the composition root), the workspace manifest | 3 |
| E1b | The board glue (`board/stm32mp1`, `board/gs201-usb`): a flag `board_glue = on | off` (Q1, ruled a flag), the two crates in the binary's table keyed `cfg(ferrix_board_glue = "on")`, `off` conflicting with `personality=kernel`; built on branch `core-ext/e1b-board-glue` (see *Where it stands*). | as E1, the flag file, the four profiles, AUDIT.md, the Security Target | 2 |
| **E2** | `Errno` out of the Linux crate: a crate of its own with no dependency, `ferrix-errno`, holding the struct and its constants as they are; `ferrix-linux-abi::errno` and `ferrix-vfs` re-export it, so no caller's type changes. The core and the item name `ferrix_errno::Errno`. | about 30 `use` sites, no body | 3 |
| **E3** | The architecture's Linux code under the flag: the signal frames, the Linux system call numbers of the three entries, TLS descriptors, hwcap, the vDSO and `counter_nanos`. Where `off` already answers `ENOSYS` (`NoLinux`), the entry needs no Linux number; where the trap path hands a signal number to `fault_signal`, it hands a fault kind and the personality picks the number. | `arch/*`, `trap.rs`, `timer.rs`; core ring, three architectures | 13, the uncertain one |
| E4 | `object/job.rs`'s `Limit` and `controllers` (to `ferrix-cgroup-model`, landed as 3710a973d, see *Where it stands*), `panic/catalog.rs`'s one name; `user/space.rs`'s one `ENOMEM` through `ferrix_vfs` was left to E5 (another session's file that night; E2's `ERRNO_ELSEWHERE`) | core | 2 |
| E5 | The item's remaining names (`Syscall` in `syscall/mod.rs` and `main.rs`, `OpenFile` in `program.rs`), and `main.rs`'s `NoLinux` `ENOSYS` beside its `Syscall`, and `user/space.rs`'s one `ENOMEM` through `ferrix_vfs` if no earlier landing that edits the file takes it (E2's `ERRNO_ELSEWHERE`) | item, core | 3 |
| **E6** | `ferrix-linux-abi`, `-vdso`, `-vfs` move to the `linux_abi = "on"` table in the core's and the item's manifests; the `off`-only `unused_crate_dependencies` allow goes. The check of E1 then refuses every Linux-only library in an `off` tree. Found by that check's first run (2026-11-13): four libraries of an `off` tree depend on `ferrix-linux-abi` themselves and keep it there after E6: `ferrix-blkring` and `ferrix-native-abi` for `Errno` (E2 takes them), `ferrix-native-abi` also for `nr`, `ferrix-ustack` for the auxiliary vector's `AT_*` keys, `ferrix-virtio` for the input event codes; those three are E6b's. E2 took `ferrix-blkring` and `ferrix-native-abi` (whose `nr` turned out to be its tests' alone, now a dev-dependency), so `LINUX_ABI_USERS` holds `ferrix-ustack` and `ferrix-virtio`. `ferrix-linux-abi` leaves the unconditional table only once the check's `LINUX_ABI_USERS` is empty (ledger 9510 V4, amending 9212 O2). | manifests, the allow | 2 |
| E6b | The Linux numbers two libraries name: `ferrix-ustack`'s `AT_*` keys, `ferrix-virtio`'s input event codes (a third, `ferrix-native-abi`'s `nr`, was found by E2 to be its tests' alone and became a dev-dependency, ledger 9784 ruling A). Each moves to a dependency-free crate on Q2.1's terms (the same items by re-export, no conversion, no `cfg`, the crate saying its numbers are Linux's), or the library leaves the `off` tree, decided per library in a design note reviewed before its code (ledger 9510 V4). E2 took `ferrix-blkring`'s and `ferrix-native-abi`'s `Errno`. | two libraries | per library |
| E7 | The screen (`ferrix-fbtext`, `ferrix-qr`): CRATE-SPLIT's P5 | | P5's |

## 4. What each landing shows

* **An `on` kernel is the kernel it was.** E1, E2 and E6 change no body: the
  symbol comparison of S1 (release, `present` and `desktop`, x86-64 and
  AArch64) against the base, no differing body unexplained. E3 to E5 change
  core and item bodies and are reviewed as code, with their requirements.
* **An `off` kernel builds, on three architectures**, as `check` builds it
  today, and after E1 its tree holds no extension package (the new check),
  after E6 no Linux-only library.
* The rows a kernel change owes; `check-item-boundary`, `check-lift`,
  `check-crate-layering` unchanged in what they refuse.

## 5. Questions

1. **The board glue under `off`** (E1b). *Default:* key the two by a new flag
   `board_glue = on | off`, `on` in every profile, so nothing changes until a
   profile says `off`.
2. **`Errno` as a crate of its own** (E2) rather than a core-owned error type
   translated at the personality's edge. The first changes no type and no
   body; the second is the cleaner end and touches every signature. *Default:*
   the first now.

## Where it stands

Design reviewed **OK IF, ledger 9212** (M1-M7, E1.1-E1.8; Q1: a flag
`board_glue`; Q2: `ferrix-errno` re-exported; E3 needs a design note, N1-N12,
and five landings; E6 goes library by library).

**E1 is on develop ahead of its review** (49bd1ae9e, 2026-11-12): the customer
ordered it there at once. It made `check` and `test-ring0-budget` red, and was
fixed forward the same evening on the consultant's ruling (ledger 9361: the
key on personality accepted, K1; 3623 (R1) amended, S1-S3; the budget's rise,
B1-B3). What is built: the transport, the binary's five Linux parts in the
keyed table, `main.rs`'s globs. What is owed is 9212's conditions as 9361 K1
reads them and the diff check (BACKLOG); nothing further of §3 lands before
that verdict.

**E1's debt** (landed 2026-11-13 as 9f98c414f; branch `core-ext/e1-debt`): BUILD-FLAGS rules 1
and 6 b written and checked over the manifests (`check-build-flags.py`:
features and `optional` dependencies counted, keyed tables only where
`certification-item.json`'s `keyed_dependency_tables` names them, each key
held to the flag file), `build.rs` refusing none, another or two values of
each flag, the transport's paths listed (BUILD-FLAGS §5), the graph readers
reading the reference configuration's graph, and
`check-core-without-extensions.py` (§4's check), with eleven controls and
E1's evidence: its kernels' bodies equal to the base's in nine builds,
the boot lines equal, the `off` images equal. **Diff check OK IF V1-V7,
ledger 9510**: no blocker, E1 stands; 9341 D2 lifted when this branch landed (9f98c414f).
E1b and E2 may be coded (each its own diff or code review before the take,
after this branch has landed); E3 starts as a design note (N1-N12).

**E1b, the board glue's flag** (landed 2026-11-13 as f1b316fc1; branch
`core-ext/e1b-board-glue`, on 9510's terms): `board_glue = on | off`, last in the flag
file, `on` in every profile, `off` allowing `none` alone and conflicting with
`personality=kernel`, since the load in ring 0 requires the boards'
registrations (Q1.1, Q1.3). The two board crates are dependencies of the
binary only in its table keyed `cfg(ferrix_board_glue = "on")` (since
2026-12-31 `cfg(all(ferrix_board_glue = "on", not(ferrix_personality = "user")))`,
because a `personality=user` kernel registers no board); an `off`
kernel without the Linux ABI has a `register_load` of its own, which
requires no board registration and says on its `hooks` line that the kernel
has no board glue: a board's own peripherals are never published and no boot
mode is kept (Q1.3). That is argued from the code (`discovery::board::Boards::find`
publishes only registered bindings, which only the glue registers;
`power::request_boot_mode` answers "this machine keeps no boot mode") and shown
only on QEMU machines that have neither board; a boot on the DK1 is owed before
any profile carries `board_glue=off` (docs/BACKLOG.md, ledger 9647 G2). The build line and audit record gain `board_glue`
(Q1.2: AUDIT.md, the Security Target; `on` is its first value, so a word with
the glue reads as before). `check-core-without-extensions.py` reads every
combination of `personality`, `linux_abi` and `board_glue` the flag file
allows: with `board_glue=off` no package under the parts' place at all
(Q1.4); `check` lints the kernel with no extension on every architecture.
Its diff check is ledger 9647, OK IF G1-G8; the ring-0 rise (+17, textual)
ledger 9665.

**E2, the error numbers' crate** (landed 2026-11-13 as f905979de; branch
`core-ext/e2-errno`, on 9212 Q2.1-Q2.5 and 9510 V4): `ferrix-errno` (`src/lib/proto/errno`)
holds `Errno`, its constants, `is_restart`, `as_return_value`, `encode` and
`MAX_ERRNO` as they were in
`ferrix-linux-abi`'s `errno` module, and their tests, with no dependency;
`ferrix_linux_abi::errno` is that crate re-exported and `ferrix_vfs::Errno`
its `Errno`, so no caller's type changes and nothing converts. It is a `core`
crate in `certification-item.json` (Q2.2). The kernel's files name it
directly, check files included (Q2.5), but two that `check-core-without-
extensions.py` lists in `ERRNO_ELSEWHERE`: `main.rs`'s `NoLinux` (E5 takes it
with the `Syscall` beside it) and `user/space.rs`'s one `ENOMEM` through
`ferrix_vfs` (another session's file that night; the next landing that edits
it, at the latest E5). linuxd's shim (`lift/`, `lift_core.rs`, `lift_item.rs`)
keeps its own paths; it is the personality's. `ferrix-blkring` and `ferrix-native-abi` name it too and leave
`LINUX_ABI_USERS`; `LINUX_ONLY` is unchanged, since `ferrix-linux-abi` and
`ferrix-vfs` are still named by the core and the item for other things. The
check gains two rules: `ferrix-errno` has no dependency, and the kernel's
files name the numbers through it. The core-owned error type (Q2.4) is a
BACKLOG row. Its code review is ledger 9784, OK IF K1-K9; the ring-0 rise
(+4 on count A, library lines) ledger 9784.

**E4, the job tree's cgroup rules** (landed 2026-11-13 as 3710a973d; branch
`core-ext/e4-cgroupfs`, on Q2.1's terms as E2): `ferrix-cgroup-model`
(`src/lib/kernel/cgroup-model`) holds what `object/job.rs` named of
`ferrix-cgroupfs`: the controllers (`Controller`, `ALL`, `Set`, `Change`,
`Standing`, `vet_enable`, `vet_destination`), `Limit` and `Refusal`, as they
were, with their three tests, and no dependency.
`ferrix_cgroupfs::controllers`, `ferrix_cgroupfs::write::Limit` and
`ferrix_cgroupfs::Refusal` re-export them; cgroupfs keeps the text (printing
a set, parsing a write). It is a `core` crate in `certification-item.json`.
`panic/catalog.rs`'s one name was a cause's text, ``ferrix_vfs::initramfs::remove``,
now "the VFS's `initramfs::remove`". With them the core names
`ferrix-cgroupfs` nowhere and its manifest drops it (9212 O2: the library
leaves in the landing that removes its last name; E6's row no longer names it),
with the F-76 entry, so
an `off` tree no longer holds it and `LINUX_ONLY` loses it. The raised
checks' `object/edge_check.rs` keeps its `ferrix_cgroupfs` paths, the same
types, built only with the load. And `compare-kernel-symbols.py` learns a
crate move (`FERRIX_SYMBOLS_CRATE_MOVE`, ledger 9784 C4): the bodies judged
as a multiset under a stronger mask, names a report, as E2's local
comparison did. Its code review is ledger 9824, OK IF E4.1-E4.10; the
ring-0 figures fall (count A -209, whole files leaving the line table), and
the crate-move mode is the standing method for a commit that changes no body
(9824 ruling S, S1-S5). Rule 5 holds ferrix-cgroup-model to no dependency
too (E4.1).

The comment-only grouping of the core's manifest landed as c29cca330 and is
replaced by E6's tables.
