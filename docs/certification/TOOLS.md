# Tool qualification register

Every tool that builds, generates or verifies the item in
[ITEM.md](ITEM.md), classified by what a defect in it could do.

Three standards ask nearly the same question in different words. EN 50716 §6.7
classifies tools **T1** (cannot affect the product), **T2** (can fail to detect
a defect), **T3** (can introduce a defect into the product undetected).
DO-178C defers to DO-330, whose TQL-1..5 turn on the same distinction plus the
software level. IEC 62304 has no tool clause but §5.1.4 expects development
tools to be identified and controlled.

This register classifies. It does not qualify anything: no tool here has a
qualification package, which is findings F-17, F-18 and F-19.

---

## 1. The compiler and linker

| Tool | Version | Class | Note |
|---|---|---|---|
| `rustc` | 1.99.1, pinned in `rust-toolchain.toml` (1.97.1 until 2026-11-06) | **T3** | Generates the product. |
| `rust-lld` | bundled with the toolchain | **T3** | Links the product. |
| `cargo` | bundled | T2 | Selects what is compiled; a wrong selection is visible in the artifact. |

**T3 and unqualified — finding F-17.** Good practice is in place and is not
qualification evidence: the channel is pinned exactly rather than floating,
`src/kernel/` and `src/boot/common/uefi/` use no `#![feature]`, and the assembly budget keeps 303
lines across 19 sites outside the compiler's remit where hand analysis is
cheap.

The concrete route is **Ferrocene**, a qualified Rust toolchain with evidence
packages for IEC 62304 Class C, IEC 61508 SIL 4 and ISO 26262 ASIL D. Adopting
it means pinning a Ferrocene-released `rustc` in place of 1.99.1 and checking
the qualified target list. By the vendor's list for its 1.95 release (read
on 2026-12-08 and 2026-12-09; finding F-136 gives the file and its sha256)
every target the kernel and the loader are built for falls outside it: its
qualified table has `aarch64-unknown-none`, and the AArch64 kernel is built
for `aarch64-unknown-none-softfloat`, which the list does not name at any
level; `x86_64-unknown-none` and `armv7a-none-eabi` are not in it either, and
it names no UEFI target. (Until 2026-12-09 this paragraph said
`armv7a-none-eabi` and the three UEFI targets were "the ones expected to
fall outside it", which read as if the other two kernel targets were
inside.) The reference configuration would have to say so, and what stands
in the qualified target's place is not decided (F-136).

**Ferrocene's language level is held already** (2026-10-14, M0 E):
`cargo xtask check` type-checks the kernel and the item's library crates for
every kernel target with Rust 1.95.0, the upstream Rust of Ferrocene 26.05.0,
with `RUSTC_BOOTSTRAP` cleared and every `#![feature]` refused
(`tools/common/check/check-ferrocene-rust.py`). It is upstream's compiler, not
Ferrocene's qualified binary, which comes with a paid subscription; it says
only that nothing newer than Ferrocene's Rust is used, and is no
qualification evidence.

---

## 2. Generators that emit product code

Each writes Rust that is committed and compiled into the artifact, so each is
**T3**. Each also has a `--check` mode that fails the build when its output and
its input disagree — which is not qualification, but is the difference between
a generator whose output is verified on every run and one whose output is
trusted.

| Generator | Emits | In the item? | Class |
|---|---|---|---|
| `gen-panic-catalog.py` | the panic explanation catalogue | **yes** | T3 |
| `gen-font.py` | the panic screen's font | **yes** | T3 |
| the term app's `tools/gen-font.py`, in the apps component's repository and not in this tree (xtask's `terminal_font` finds it through `apps::folder("term")`; was `gen-term-font.py`) | the terminal's font | no — compositor | T3 |
| `gen-wayland-protocol.py` | compositor interface tables | no — compositor | T3 |
| `gen-xkb-tables.py` | keymap tables | no — compositor | T3 |
| `gen-btrfs-fixtures.py` | test fixtures | no — verification only | T2 |

**Only two touch the item** (finding F-18). That is the useful result of doing
this classification against a boundary rather than against the repository: four
of the six are out of scope at the present item definition, and would come into
scope only if the boundary widened to the compositor, which it will not.

**Five more generators, given rows on 2026-12-09 (finding F-135).** They were
in the tree and in no row of this register. None writes a file of the item's
rings; each writes what an image holds, so each is T3 by this section's rule.
The classes are proposed by the rows' author (agent d08f) from each script's
own text and are the certification review's to confirm.

| Generator | Emits | In the item? | Class |
|---|---|---|---|
| `gen-anchors.py` (`tools/common/gen/`) | the UEFI loader's four trust-policy blocks (`src/boot/common/uefi/anchors/*.bin`, 512 bytes each, from `signing-anchors.toml`), one of which the loader's build takes by `FERRIX_ANCHORS` (`docs/SIGNING.md` §10.6). `--check` re-derives the blocks and holds the profiles' `slot_signing` and `slot_families`; `--self-test` plants a stale block and a `required` profile with an empty release table; a host test of `ferrix-boot` parses each block with separate code | no ring of the manifest: the loader's (its place is stated two ways, SOUP.md §1 and SAFETY-MANUAL's A.FIRMWARE) | T3 |
| `gen-partitions.py` (`tools/common/gen/`) | `.ferrix/partitions`, the partitions' description an image carries, from a TOML (`docs/microkernel/BOOT-AUTHORITY.md` §5); run by xtask for the images of `test-first-processes` and of the rows that describe a server (`kernel_shape.rs`'s `described`). Not committed. Its bytes are judged by `check-partitions.py`, separate code, and by the kernel's boot again | no — data the item reads and may refuse | T3 |
| `gen-init-syscall-tables.py` (`tools/common/gen/`) | init's system call, errno and group tables (`src/lib/init/svc/src/filter/tables.rs`) from Linux's UAPI headers and systemd's listing committed beside it; `--check` on every `check` | no — init, ring 3 | T3 |
| `gen-cpuinfo-names.py` (`tools/common/gen/`) | the feature names `/proc/cpuinfo` prints (`src/lib/fs/common/procfs/src/cpuinfo/names.rs`, crate `ferrix-procfs`) from a Linux source tree given by `--linux`. It has a `--check`, which needs that tree, so **no step of `check` runs it**: the committed file is held to its generator by nobody | no — the load ring's Linux personality links `ferrix-procfs`, so it is in ring 0 under `present` and outside the item | T3 |
| `gen-intel-xelp.py` (`tools/common/gen/`) | the Intel GPU driver's forcewake, context-image and MOCS tables (`ferrix-intel-xelp`'s `src/generated/`) from i915's files vendored beside them (`docs/INTEL-GPU.md` §3.6); stops on a C shape it does not know; `--check` on every `check` | no — a ring-3 driver | T3 |

---

## 3. Verification tools

A defect here cannot put a fault into the product; it can fail to reveal one.
**T2** throughout, and DO-330 would ask for qualification only of those whose
output is used to *satisfy* an objective rather than to find defects.

| Tool | Role | Class |
|---|---|---|
| `xtask` | build driver and boot-test harness; 242 own tests. Section 3b lists its commands by kind | **T2** as the harness (the gates, `check` and the reports); **T3** as the build driver (the builders of section 3b: it drives cargo with a profile's flags and writes the image). For the T3 half there are no operational requirements and no qualification argument, and whether the gates that boot what it builds verify its output is unwritten (finding F-19, note of 2026-12-09) |
| `check-item-boundary.py` | the item boundary — this scheme's own scope | T2 |
| `check-item-boundary.py`'s loader rule | K15: `Elf::parse` and `ferrix_elf::Elf` in kernel product files only where `loader_callers.elf_parse` names, `first_image::load` only where `first_image_load` does; `--self-test` plants one of each | T2 |
| `check-complexity.py` | complexity, length and recursion in the item | T2 |
| `kernel-interface.py` | the kernel crates' interface: every `pub` of a core or item file listed in `docs/generated/KERNEL-INTERFACE.md`, a `pub` no crate above names and a checks-only type reachable from product API refused, and the checks-only methods written into `.clippy.toml`'s `disallowed-methods` (ledger lines 1531 D5, D6, 1630 F2.2); self-tested on every run | T2 |
| `check-stack-depth.py` | a kernel stack's named worst paths, frames from the disassembly, against `vmap::STACK_PAGES`; self-tested on every run; a lower bound (F-100, F-101). The deepest chain with no function twice, the same whatever order its callees come in (F-107: the self-test reads one cycle in both orders); x86-64's calls through the GOT and through registers loaded from it, and ARMv7-A's calls, followed, so all three architectures are judged, and an image it cannot read fails (F-110); what a timer's interrupt cannot reach named in `INTERRUPT_CANNOT`, cut whole where the guard is in every caller or but for the guard where it is inside, with its guard's control (the kill: `f107-irq-c1`; the purge: `ef30-red3-c1`). Control `mkm-s-big` A path's function, a subtree's root and the timer are each named as the function itself (`named_on_path`): the text ends the symbol, or is followed by the function's own generic arguments, balanced, and at most Rust's hash; a symbol only a closure or another function's instantiation holds is refused by name, since its body is inlined and its frame would be in no figure (F-124). A path part ending in `?` may be inlined into the part before it, and the row says so when it is. | T2 |
| `check-frames.py` | every kernel function's frame and its longest move with no touch: probes on x86-64 and AArch64, on ARMv7-A a baseline and the guard; self-test, controls `mkiy-*` (F-100, ledger 7033) | a tool in the image row; a miss would let an unprobed frame stand, which the guard's own boot check would not see |
| `check-partitions.py` | the partitions' description as an image will carry it: parses the file itself, and refuses a digest that is not its image's (`BOOT-AUTHORITY.md`, BA.2); the kernel's boot refuses a bad one again. Control `bd12` (a wrong digest) | T2 |
| `check-boot-workers.py` | `stages_check.rs`'s `WORKER_CHECKS`: no check on a worker reaches a machine-wide count or wait (ledger 7044 Q2), through its helpers, by name; self-tested on a helper's window and another file's count, every run | T2 |
| `test-boot`'s boot-time ratchet (`qemu.rs`, `boot_ratchet`) | A plain boot's time by the host's clock against the worst judged figure of 2026-11-05 and 15%, on the way to the customer's 10 s limit; NOT JUDGED over load 8; control `mbt-b3c-ratchet`, a unit test for the rest | T2 |
| `check-fatal-alloc-boot.py` (`cargo xtask check-fatal-alloc`) | K16.5: no FATAL-ALLOC site reached after the seal, from a release image's call graph under `kernel_memory=retyped`, every address-taken function a root, five exemptions each resting on a guard it holds unreached, absent sites passed only by architecture or by ABSENT. A verification tool whose failure could leave an error undetected (DO-330 criterion 3, TQL-5 for level A's objectives): NOT QUALIFIED, used at level none. Operational requirements: its docstring's SITES, ROOTS, CALLS and LIMITS. Validation so far: its self-test (in `check`) and the gate controls `n27e-k165-c*`. It trusts `llvm-objdump` and `addr2line` (the pinned toolchain's llvm-tools; binutils' addr2line on the gate host) and the compiler's line table. Its own gate row, owed by every landing that touches `src/kernel`, the tool or EXEMPT (`gate-rows`); qualification data is M7's (ledger 10834 L6, L7) | T2 |
| `check-first-rows.py` | `first_rows.rs`'s const tables against `BOOT-AUTHORITY.md`'s table; self-tested on every run. Control `bd14` | T2 |
| `check-traceability.py` | the item's requirements against their parents, units and checks; writes TRACEABILITY.md; self-tested on every run | **T2, and load-bearing** |
| `rustlex.py` | tells code from comments and literals for `check-item-boundary.py`, `check-complexity.py`, `check-fallible-alloc.py`, `check-build-flags.py`, `check-traceability.py` and `kernel-interface.py`; remembers `mask` and `tokens` by their text within one process, and nothing is shared between processes; self-tested on every run | T2 |
| `check-evidence-homes.py` | no kernel requirement verified only from load-ring `Verifies:` tags but those on `evidence-orphans.json`'s `ids`, and none only from check files the load's crate or the composition root builds but those on its `raised_only`; on either list a stale entry fails, and so does an id with no tag left (lost its check). `--self-test`, which `xtask check` also runs, holds the planted cases. Adding an id to either list is an edit under review, whose commit names the ledger line: "only shrinks" holds by review, not by mechanism (`MICROKERNEL.md` §6.2, B5; ledger 5782, 5866). Kernel source tags only: an id whose only check is a host test or an xtask row is outside it and argued apart | T2 |
| `check-unsafe-audit.py` | every `unsafe` block documented, one operation; every unsafe site in the item names an obligation id the register defines, the untagged remainder ratcheted (F-26) | T2 |
| `check-panic-audit.py` | every panic-lint exemption justified | T2 |
| `check-asm-budget.py` | the assembly allow-list and budget | T2 |
| `check-device-access.py` | the kernel-enumerates-drivers-drive seam | T2 |
| `check-crate-layering.sh` | layering; `src/lib/` depends on nothing above; reads every target's table (`--target all`), the binary's keyed one included | T2 |
| `ledger-commit.py` (`tools/common/release`) | commits the consultant's ledger (`~/.local/share/ferrix/cert-consultant/reviews.md`, a local git repository since 2026-11-26) only when the committed bytes are a prefix of the file on disk, so no line already cited can change after it; refuses an edited, cut or inserted line and an unfinished last line, naming the first differing line. Its `--self-test` plants six changes and each is refused. It checks nothing about *what* an entry says, and it pushes nothing (F-120) | T2 |
| `gen-soup.py` | the item links no external crate; the kernel's graph read with the reference configuration's flags given to rustc. It names the toolchain's libraries from the pin, and `alloc`'s images from the sources' `extern crate alloc`, and measures nothing of them (F-119) | T2 |
| `check-core-without-extensions.py` | a kernel built without the Linux personality compiles no extension: per kernel target, `cargo tree` of the binary under `personality=user` and `=none` names no package under the parts' place but, with `board_glue=on`, the board glue (with `board_glue=off`, none at all), and under `kernel` every package of the binary's keyed tables; the Linux-only libraries an `off` tree still names, and the libraries that depend on `ferrix-linux-abi` there, held as data that only shrinks (CORE-WITHOUT-EXTENSIONS E1, ledger 9212 M7 (d)); `ferrix-errno` and `ferrix-cgroup-model` with no dependency (E2, E4; ledger 9824 E4.1), and the kernel's files (src/kernel/src but linuxd's shim: lift/, lift_core.rs, lift_item.rs) naming the error numbers through it, not through `ferrix-linux-abi` or `ferrix-vfs`, but the files `ERRNO_ELSEWHERE` lists, a list that only shrinks (E2, ledger 9212 Q2.1); self-tested on every run; controls `e1d-c9-load-plain`, `e1b-c1-board-plain`, `e2-c1-errno-dep`, `e2-c2-errno-through`, `e4-c2-model-dep` | T2 |
| `check-build-flags.py`'s manifest rule | rules 1 and 6 b over every tracked manifest: no `[features]` or `optional` dependency in a kernel manifest (`kernel_cargo_features`), a table keyed on a flag only where `keyed_dependency_tables` names it, each key a declared flag and value xtask gives rustc, the three `MANIFEST_FLAGS` lists equal (ledger 9212 M1, M5); self-tested on every run; controls `e1d-c8-lib-keyed`, `e1d-c11-undeclared` | T2 |
| `coverage-report.py` | statement coverage | **T2, and load-bearing** |
| `decision-coverage.py` | decision (branch) coverage of object code, from the same traces; not yet offered against an objective (F-13) | T2 |
| `llvm-objdump`, `llvm-nm` (the pinned toolchain's `llvm-tools`) | disassembly and symbols for `decision-coverage.py` | T2 |
| `clippy` | the kernel in six settings (`present`, `desktop`, `checks=off`, `linux_abi=off`, `smt=off`, `mitigations=off`, each on every architecture), one target directory each and all at once, the five with directories of their own without rustc's incremental state (ledger line 6313), each to its end, the first failure in the old order being the error; a setting whose inputs are unchanged is answered fresh by cargo. Also the loader, the native runtime and the host. Denies `unwrap`, `panic`, indexing. *Residual:* a `check` killed outright leaves the cargo children running; five at once can fail falsely under load, never pass falsely. Ledger line 5878 | T2 |
| `gate.sh` (`~/.local/share/ferrix/fleet/gate.sh`, a host script outside the repository; its sha256 is in each run's log) | picks a slot, checks out the commit, runs one row or control and says its verdict. Decides what a row ran on: a component checkout stays only if the commit does not track its path, its HEAD is the commit's pin and its files equal the pin's tree through the mirror (`component <path> kept at <pin>`, or `dropped: <reason>`, in the log), else it is cloned again. While free space is under `GATE_TRIM_GB` (150), a slot taken, and a slot whose run ends with its lock still held, loses all rustc `incremental` caches but the three kernel targets' and xtask's (ledger lines 5937, 6266); in those kept, a crate's directory nothing wrote to for 60 minutes goes too, xtask's included (ledger line 6367): no fingerprint or artefact goes, so nothing rebuilds that would not have. `GATE_FRESH=1`, for release and baseline rows, keeps no component and removes `kernel-lint-*` and `mitigations-off`, so that their lint runs. The load ceiling (36) holds only at `GATE_MIN_BUSY` (3) busy slots or more; under that a run starts at any load (ledger line 5939), and `batch.sh`'s `flakes.log` gives a flake's first load, since no flake row is closed on load alone. Under the shed line (40 GB, since ledger line 6353) an idle slot above 2 gives way for any waiting run, one shedder at a time (ledger line 6331). The default is seven slots again since 2026-11-04 18:58 (ledger line 6694; `gate.sh` sha256 `e182552f6f9decf318b60da5a14d274018ca61fe184b61f946f75ca2e363d4ed`, 133 GB free at install; `SHED_GB` and `OPEN_GB` unchanged); the disk's 65 GB opening line is checked slot by slot against the free space at that moment, so slots 6 and 7 can both open cold at 66 GB and reach about 16 GB before shedding helps, which ends in a refusal, listed by `gate.sh refused` and requeue-able (ledger line 6694). A run refused for disk writes its command, its resolved commit and its `GATE_*` and `FERRIX_*` to `logs/queue/refused/<tag>`; `gate.sh refused` lists them and `gate.sh requeue <tag>` runs them again; such a tag's log holds a refusal then a run, its last verdict and last header being the row (ledger line 6353). *Residuals:* a keeping gate no longer shows the pin what a finished run left in a shed slot's target or tree (images, traces, `check-side.log`) can go sooner, only `logs/queue` being evidence; a test bounded by time does fewer rounds on a loaded host, so it passes on less; a figure from a run over the ceiling is not timing evidence unless labelled so; memory is not looked at, so a pool started at load 60 can run the host short; is still on origin, CI's clone does; nothing under `.git` beyond HEAD is compared; a component's too-narrow `rerun-if` or incomplete dep-info is no longer hidden by rebuilding every gate. *Verification:* the sandbox harness `fleet/test-gate-sh-keepcomp.sh`, seven evasions failing against the checkout's own `git status`; a control in a tracked component FIRED, then a run on one slot passing with the same 393 results. Ledger lines 5878, 5937, 5939 Slot 8 (`vtier`, the row below) adds a verdict: `run: INFRA (store: ...)` or `control: INFRA`, exit 76, whatever xtask said, then one more try on a disk slot; `GATE_NO_VRAM=1`, `GATE_FRESH=1`, `GATE_STEP_CACHE=on` and rows it does not fit never run there; a row there carries `[store vram:<instance>]` (ledger 6697). | **T2, and load-bearing** |
| `vtier` (`tools/common/vtier`; the installed copy `~/.local/share/ferrix/fleet/vtier`, its sha256 in each slot 8 run's log) | a FUSE file system in the RTX 3090's memory, holding slot 8's hot target directories (customer, 2026-11-04, `docs/backlog/DECISIONS.md`). **Shall:** keep each block's CRC32C, seeded with its inode, place and generation, in host memory and check it on every read; on a bad block or a device error, or a device call over 60 s, say dead in the status file before the reply, refuse everything after and abort the kernel's connection. **Shall not:** answer a read other than from the block last written there. **Failure mode:** a row's build sees an error; `vtier verify`, under a deadline, makes `gate.sh` call the run INFRA whatever xtask said, and the run goes again on a disk slot. **Verification:** unit tests (`cargo test -p ferrix-vtier`, no FUSE or GPU), `tests/mount-semantics.py` on a real mount, the controls of `docs/TEST-TIME.md`. Not in use: slot 8 is closed and unqualified since 2026-11-04, when the customer took the card back, and none of its rows may be cited. Were it reopened and qualified, it is T2 and load-bearing, and a certificate's rows run with `GATE_NO_VRAM=1`. **Residuals:** the RAM page cache above it is unchecked, as on every slot; CRC32C's limit; a driver reset was never exercised, only a stalled call; no ECC on the card, so only a read sees a flip. Ledger 6697, 6714, 6758, 6858.| **T2, and load-bearing** |
| `miri` | UB detection over 19 crates (`MIRI_PACKAGES` in `tools/common/xtask/src/check.rs`, which a host test holds to CI's Miri job) | T2 |
| `cargo fuzz` | 30 targets with committed corpora | T2 |
| `loom` 0.7.2 | permutation testing of the orderings the kernel's lock-free looks, and step 4's park protocol, rest on: 15 models in `src/tests/loom` (`cargo xtask loom`, a step of `check`), its own workspace, with the crate set pinned in `src/tests/loom/Cargo.lock`. It checks the protocol restated in the models, not the kernel's code: each model's match to the kernel sites it names (`tests/models.rs`, *Kernel sites*) is by review, and the park models (`tests/park.rs`) name the design's steps, to become kernel sites when the fast path lands | T2 |
| `cargo deny` | RUSTSEC advisories, licences, bans | T2 |
| `xtask`'s step cache (`step_cache.rs`, `FERRIX_STEP_CACHE=on`; off unless set) | lets a record of a passed `check` unit stand for running it again. *Shall:* record a unit only when it passed, under `strace -ff -ttt`, with every file it read and every regular file it looked up kept by the SHA-256 of its contents (never by size: cargo stats a warm build's sources without opening them), every directory it listed, every other path it looked up (absent, its kind) and every program it ran with its interpreter, plus xtask's digest, the environment (the path-naming XDG variables included), the toolchains' versions and components, the kernel release, the processor and the render devices; answer from a record only when every one of those is unchanged, the record names the same unit, and it is under seven days old; name the run that passed on every cached line. *Shall not:* cache a unit that reads the item or makes item evidence (the Ferrocene check, kernel and item clippy and tests, coverage, Miri, loom and fuzz over item code, and the boundary, traceability and audit checkers and every `gen --check` but as the item-keyed units named below: only the side workspaces, the apps and the host test binaries of packages the item does not link are units; a test binary is keyed besides on its own SHA-256, its programs' digests, its arguments and directory, and a binary of a package under the item's paths or linked by one, through dependencies or build dependencies, of a package with a `Verifies:` tag in any of its files (or a file there that cannot be read), of a package whose manifest is not read whole or names a dependency the workspace renames, of one depending on a randomizing crate or seeding from entropy, of one an open flake row names unless listed as a false fail, or whose package cargo does not name as the plan does, always runs; nothing is cached when a manifest under the item's paths or a package the item links is no workspace member, or Cargo.lock holds a randomizing crate; a unit whose passed traced run could not be recorded runs untraced for a day, and an untraced run never gives a pass; a unit's `reads_item`, which lifts the refusal of item reads, is set only by `step_cache::item_keyed`, for the audits named below, in the expression that keys on the whole item's digest (a test holds it; ledger line 1671); test_cache.rs, ledger lines 1594 P2 and 1650; and the audits beside `check`'s main workspace, one unit each (assembly allow-list, device-access allow-list, unsafe and panic audits, certification item boundary, complexity budget, fallible allocation, ring-0 allocation, safety requirements, traceability with its self-test, coverage residual, architecture document, roadmap index, wayland and xkb tables, init's system call tables, font, panic catalog; line endings and the SOUP register stay uncached), which may read the item because each is keyed besides on the digest of every file under the item's paths, `tools/common/data/`, `docs/sysml/`, `tools/common/check/` and `tools/common/gen/`, so a hit needs the whole item unchanged: ruling (a) of line 1447 holds for them as amended by line 1594 P3, a cached pass of one of these deterministic analyses repeating its origin run's evidence, and no other item step is cached: kernel and item clippy stay uncached until their own review (P3b, with 1594's P3.2)), the item's paths read from `certification-item.json`, failing when a crate's path is not found; record a unit that opens a network socket, talks over a Unix socket to an address it did not bind or make in the run, calls `io_uring_setup` or `pidfd_getfd`, holds a traced call without its time stamp, writes outside the target directory and the temporary directories, reads a temporary file (`/tmp`, `/var/tmp`, `/dev/shm`, `$XDG_RUNTIME_DIR`) before the run made it fresh (`O_EXCL`, `O_TMPFILE`, `O_TRUNC`, `mkdir`, or the target of a rename, link, symlink or mknod), or reads another step's outputs in the target directory (only the unit's own target directory and what the run wrote are not inputs); run in a release or baseline run. *Failure mode:* a false cached pass. *Verification:* a unit test per invalidation and refusal (content, a looked-up file's bytes at the same size, a new file in a listed directory, an absent path appearing, an unreadable input, the environment, xtask, the kernel or processor, a toolchain's version and components, another unit's record, the item, an unbound socket, `io_uring_setup` and `pidfd_getfd`, a temporary file not made fresh or read before it was made, another step's outputs, the item list failing closed), a call without a time stamp, each failing when its check is sabotaged (16 sabotages, every one caught; for the test binaries, the key, the closure over what the item links, the plan's package and place, the manifest reader, the keyed reads, the memo, the `Verifies:` tags, the renames, an item not held whole, the lock and `reads_item`, 17 sabotages, every one caught; for the audits, the item digest (an item file's bytes, a new or renamed file, the classification, the model, a script) and the one setter of `reads_item`, 5 sabotages, every one caught; end-to-end, a SAFETY comment removed in a core kernel file on a warm store made every audit unit miss and the unsafe audit fail, and an edit outside the item on a warm store gave cached passes to the audits that do not read it); end-to-end controls: a cached compositor pass, then an edit breaking one of its tests, and a same-size edit of a path dependency's source the unit only looks up: each a miss, and the failure reported. *Residual:* the item digest walks the file system, so untracked files count and a symbolic link to a directory is digested by its target's name only (its reads are still traced); files read through a descriptor the unit inherited or memory-mapped before it started; on a warm build, Cargo.lock and the version strings are the only cover for registry and toolchain sources cargo does not open; outputs cargo judges fresh by their times are cargo's own hazard, which the cache inherits; the excluded roots, each listed with its reason in every record (the unit's target directory, `/proc`, `/sys`, `/dev` but `/dev/shm`, `/run`, the toolchain directories, cargo's index, packed-crate cache, git object stores and bookkeeping, the GPU drivers' shader caches). *Side by side (Cut D2/D3, ledger lines 1684, 1715 and 1722):* `check-side`'s units run at once (`FERRIX_SIDE_JOBS`, default 4; 1 runs them in turn in one process as before, for diagnosis; release runs and the baseline run them at once, the in-turn requirement lifted on one hash's two rows with the same 142 test results, line 1722): each unit a child (`cargo xtask check-unit` with `FERRIX_CHECK_UNIT` and, for an app, `FERRIX_CHECK_APP_DIR`, the shared directory `check-side` placed it in; traced as above when the cache is on, the lookup made in the worker) with its output in a log of its own, printed whole in the order the units always ran in with its verdict and time; every unit runs to its end, and a unit that could not start, died of a signal, has no recorded end (its worker panicked) or whose log cannot be read back fails `check` by name, the first in that order being the error; loom is in `NEVER`, never looked up or recorded. Killing: `check-side` and every unit child watch their parent and, once reparented, kill every process descended from them and exit; a traced unit's strace runs under `setpriv --pdeathsig KILL` with `--kill-on-exit`. Residuals: a process whose parent in the chain died first is reparented and not found by the walk; the watch looks once a second; with no `setpriv` a traced unit's strace is started as it is, untied to its worker, and only `check-side`'s watch reaches it (nothing is printed of it). A unit is not recorded when an input recorded by its content (a file or link read, a directory listed, a looked-up path that is a file) changed (`ctime`) at or after 20 ms before its traced run began, or when a looked-up path is not now as its lookups found it (found absent and then there or there now: it came during the run; found there and gone now: it went away; a failure only a path that is there gives, EEXIST and the like, counting as found there; each lookup kept with whether it followed links), checked after every state is taken (R1, A4). Residual: a listed directory at or under `$CARGO_HOME` or `$RUSTUP_HOME` that holds an entry under an excluded root (`~/.cargo`, whose bookkeeping comes and goes with every cargo run) is judged by its digest alone, so an entry outside the excluded roots added or removed there while the unit ran is recorded in its later state; no other directory, in the worktree or anywhere else, is exempted (A5, A5.1, line 1722). The apps' check steps share target directories (`apps::check_dirs`: at least two, heaviest app first to the lightest directory where no app makes an output, binary, example or C library, of a name it makes, a new directory when none; two apps making an output of one name are never in one directory; an app whose source names `CARGO_TARGET_TMPDIR` is refused, condition 6 (b), the literal searched for in the app's own `.rs` and `.toml` files (residual: a path dependency outside its folder, or a name built from pieces, is not seen); a failing `cargo metadata` or a target kind not known fails `check`; an app built by its script keeps `apps/<name>`); each app unit passes its shared directory as its own target directory and the apps of one directory are one lane, in turn; the packages images carry are still built in a directory each. Running units at once can add false fails (tests contending for the processor, the GPU or ports), never a false pass. The certification consultant's design review, ledger lines 1447 and 1461, and code reviews, lines 1494 and 1508. `check` starts `check-side` with `CARGO_INCREMENTAL=0` unless the variable is set (ledger line 6024). On a host with an RTX 3090 it also pins the GPU tests to it (`TOLE_GPU_DEVICE`, `FERRIX_VTEST_RENDERNODE`), says so in the log, and fails when a pinned server does not start, when tole's tests name no 3090 or when they name a 3060 (customer 2026-11-04, ledger line 6368); a host without one is as before. *Residuals:* no drawing on the 3060 was measured, but the server still opens its render node and `/dev/nvidia0`; only `check` is pinned, not `check-side` run directly or other rows; `--use-egl-surfaceless` no longer runs on nazuna, so a fault in it shows only on a host with a server and no 3090; a 3090 off the bus falls open to the default device, which the log line names; virgl's GPU is shown by `nvidia-smi` samples only, no test naming it; under `FERRIX_STEP_CACHE=on` a cached tole unit prints no device line, so the check fails falsely, closed. cargo's own freshness, which answers a kernel lint whose inputs are unchanged, is not this cache (ledger line 5878) | **T2, and load-bearing** |
| `xtask`'s test runner (`test_runs.rs`; `FERRIX_TESTS_IN_TURN=1` runs the binaries in turn, for diagnosis; release runs and the baseline run them side by side, ledger line 1619) | runs `check`'s host test binaries side by side, 6 at once, while `check` goes on. *Shall:* start each binary with exactly the program, arguments, environment (less its own two variables) and directory cargo gives it; run every binary to its end; print each one's output whole with its path, exit status and time; fail `check` on a binary that failed, died of a signal, could not start, never reported, or whose binary or `CARGO_BIN_EXE_*` files (the paths its waiter recorded) changed while it ran, on a disagreement between cargo's "Running" lines and its records, and on no binary at all; kill a binary whose `check` is gone. *Shall not:* cache or skip a binary. *Failure mode:* a failing binary not reported. *Verification:* unit tests for each failure kind, the environment, directory and arguments, and the owner's death, each failing when its check is sabotaged and the files compared being the ones the waiter recorded, and a waiter that cannot start (9 sabotages); gate.sh host-side controls (a broken item-crate test, five failing binaries, binaries that never report), and the two ways' results the same on one hash. The certification consultant's design and code reviews, ledger lines 1594 and 1619 | **T2, and load-bearing** |
| QEMU 9.2.4 + `libdrcov.so` | executes the item; records coverage. On the gate host the AArch64 and ARMv7-A binaries are `/usr/local/bin/qemu-system-aarch64` and `qemu-system-arm`, which report `9.2.4 (v9.2.4-dirty)` in every gate log's header (read 2026-12-09): built from a tree with local changes, and what those are is recorded nowhere in this repository | **T2, and load-bearing** |
| `host-coverage.py` (`tools/common/gen/`), with the nightly toolchain's `llvm-tools` (`llvm-profdata`, `llvm-cov`) and rustc's `-C instrument-coverage -Zcoverage-options=branch` | statement and branch-outcome coverage of the host-tested item crates `ferrix-sha256` and `ferrix-sigverify` under their host tests (finding F-56's gap for these crates), written to `docs/certification/host-coverage.json`; `--check` in `check` refuses a source that changed since it was measured and an unreached line or outcome not argued, with `--self-test` as its control. Measured with nightly instrumentation of the same source the pinned toolchain builds; condition coverage of `if`/`while`/guards and `&&`/`||` operands, not MC/DC (not owed before M7, ledger 3738 S1-e) | **T2, and load-bearing** |
| `check-signing-anchors.py` (`tools/common/check/`) | product signing's anchors (`signing-anchors.toml`: release ids 0-1, development ids 0x8000 and up, every key 52 bytes of the product set, none in both), the hardware-family registry (`hardware-families.toml`), and the dependency rules (no package depends on the soft signer but for tests; no path in any kernel package's normal or build dependency closure, from `cargo metadata`, to the verifier or the signer); `--scan` refuses files holding a development key's root `T`; `--self-test` plants each fault (docs/SIGNING.md S3, the consultant's D1) | T2 |
| `xtask`'s `signing.rs` | refuses every kernel xtask builds that holds the verifier's or the soft signer's name, and, in a claimed profile, the UEFI loader and every initramfs that holds a development key's root `T`, checked where every image's loader and uncompressed initramfs are final (`fat::write_image_carrying`, `flash`) and as the loader is built; unit tests for each (docs/SIGNING.md §5.2, §6.4) | T2 |
| `check-commit-authors.py` (`tools/common/check/`) and the `commit-msg` and `pre-push` hooks | commit records only: no Co-authored-by trailer, no author or committer matching claude or anthropic, over the range a push or pull request adds (`--hooks` in `check` checks only that the hooks are armed). **T1 here, against this section's "T2 throughout"**: it cannot affect the product and judges no product defect; no qualification is sought. Ledger line 6775 | T1 |
| `check-kernel-alloc-audit.py` (`tools/common/check/`) | K16's audit of kernel allocation against the source, and with `--built` against what rustc read (`docs/microkernel/K16.md` §3): a map, with no claim on it; `--self-test` | T2 |
| `check-ring0-alloc.py` (`tools/common/check/`) | a ratchet on unmarked allocating calls in ring 0 outside the item: the load ring's kernel files that `check-fallible-alloc.py` does not scan, and the product files of every workspace crate the kernel links, the item's crates and `ferrix-fallible` left out; `check-fallible-alloc.py`'s patterns and markers, a per-file baseline (`ring0-alloc-baseline.json`) whose `--record` only lowers (`docs/ROBUSTNESS.md` §2.5, ledger 8202). Not item evidence, and it supports no requirement. Blind to what that script is blind to, and to a removal plus an addition in one file between records; `--self-test`; controls: a planted `Box::new` in `fs/pipe.rs` and a planted `vec!` in `ferrix-btrfs-vfs`'s `rw.rs`, each FIRED through `gate.sh control` | T2 |
| `check-fallible-alloc.py` (`tools/common/check/`) | the item's allocations can fail without stopping the machine (finding F-23): finds calls to the standard library's allocating constructors, macros and growing methods in the product files of the `core` and `item` rings and of the item's library crates, comments and literals blanked by `rustlex.py`, and fails on one that carries no `NOALLOC:`, `FALLIBLE:` or `FATAL-ALLOC:` marker and is not in `tools/common/data/fallible-alloc-baseline.json`, a ratchet that only falls. The step "fallible allocation" of `check`; `xtask` reads its counts again to hold the two btrfs crates at zero (`L.btrfs.22`). By its own account it matches names, not types: it does not flag `.clone()`, `.into()`, a `?` into a boxed error, or an allocating callee outside the scanned files; self-tested on every run. Row added 2026-12-09 (F-135): until then it was named here only in other tools' rows | **T2, and load-bearing**: a miss lets an allocation that stops the machine stand in the item as if argued |
| `check-ferrocene-rust.py` (`tools/common/check/`) | type-checks the kernel and the item's library crates with upstream Rust 1.95.0, the release Ferrocene 26.05.0 is built from, for the three kernel targets and each profile that builds, and refuses any `#![feature]` or `RUSTC_BOOTSTRAP` in them (§1). It is not Ferrocene's compiler and shows only that the source compiles at that language level; it does not fail on warnings. A step of `check`, and alone as `cargo xtask check-ferrocene`; `--self-test` (the targets a profile is excused from, with plants) on every `check`. It calls cargo. Row added 2026-12-09 (F-135): until then it was named here only in §1's prose | T2: a miss lets a newer language feature into the item unnoticed; it judges no object code |
| `check-kernel-shape.py` (`tools/common/check/`) | what a `personality=user` kernel holds, from rustc's dep-info and `nm` against M6.md §2's list (M.5); the size report is a ratchet, not evidence of a claim: `fast` and `max` build at level `none` and carry no claim (M.6; `max` since 2026-11-26). With `--budget`, `cargo xtask test-ring0-budget`'s ratchet: count A and B of six release images against `tools/common/data/ring0-budget.json`, a rise or a fall past 1% fails, the baseline rises only with a new ledger line, files read as checks against a reviewed list, the image's `.debug_line` against rustc's dep-info; count C is printed, never held (`docs/microkernel/TINY-KERNEL.md` §7, ledger 7256 TK.3, TK.4). Its controls are gate.sh's, listed there | T2 |
| `check-yield-sites.py` (`tools/common/check/`) | every `yield_now` of the kernel's source roots, product and check, answered by `docs/microkernel/K9.md` §4.1 (ledger 7562 WZ.5, WZ.6, 10087 A2): it holds each file's count of calls to a list, failing an unlisted call, one too many, one too few, and a renaming `use ... as`, by name. It reads counts by file, not what a site waits for: that each answer is true is K9 §4.1's review. `--self-test` plants each failure, a step of `check`; control `n27c-w2-c-site` (a converted site put back to `yield_now`) FIRED | T2 |
| `check-no-dev-keys.py` (`tools/common/check/`) | no development signing key's private state in the tree (docs/SIGNING.md §6.4, D5); `--self-test` plants one | T2 |
| `ferrix-softsign` (`tools/common/release/softsign`) | the development soft signer: LMS keys in files behind the PKCS #11 3.1 HSS subset, signing gate and development manifests only, **never a release** (docs/SIGNING.md §6.4; the consultant's D1-D5, ledger 3731). Its output is checked by the device's own verifier, `ferrix-sigverify` (TD1); its state rule (the next leaf committed before a signature is released, a restored state refused against its log) is tested so that the custody protocol is exercised before any HSM exists. No qualification beyond this row (D4) | T2 |
| `hbs-lms` 0.1.1 (Fraunhofer AISEC, Apache-2.0), a dev-dependency of `ferrix-sigverify` only | an independent LMS/HSS implementation whose SHA-256/192 signatures, with its type codes mapped to RFC 9858's, `ferrix-sigverify`'s host tests verify: a cross-check, never in an image | T2 |
| `check-findings-register.py` (`tools/common/check/`) | the findings register's four hand-written counts against its entries (F-137): each entry's State line (`*State: open, <severity>.*` or `*State: closed.*`) against the head's sentence, the severity row and its id lists, and the README's line; refuses an open entry under "## Closed", a "## " heading twice, a heading that is no entry's, and a State line the bold words of the entry's first paragraph contradict. It does not judge whether a finding is open or closed. `--self-test` plants 16 changes, on every `check` | T2: a miss lets a false count stand in the register and the README's verdict; it judges no product defect |
| `check-tools-register.py` (`tools/common/check/`) | this register against the tree (F-135): every tracked `.py` and `.sh` has a row here, its file name in a row's first cell (a mention in another tool's row or in a sentence is no row), or is listed in `tools/common/data/tools-register.json` as read and needing no row (`no_row`, with the reason) or as not yet read (`unread`); a stale entry, a name anywhere here of a script the tree does not track that is not on `outside_the_tree`, and a new script in none of the three fail. And `cargo xtask`'s commands, since 2026-12-09: every name of `tools/common/data/xtask-subcommands.txt` has a row in section 3b (the name in backticks in the row's first cell) or a reason in `xtask_no_row`, and one in neither, in both or in two rows fails, as does a row or a reason for a name the list lacks. That the list is xtask's table is not this script's to say: a host test of xtask holds the file to the table (`task.rs`), in `check` and not in `check-docs`. It does not check a row's class or a reason, a tool with another ending, or which of two scripts of one file name a row means. `unread` is empty since the 140 scripts on it were read (section 3a); the check does not hold it empty by itself: `unread_at_most` stands in the same file, so one edit raising both passes; what holds it is the review of that file's diff. `--self-test` plants 14 changes to the scripts' half and 10 to the commands', on every `check` | T2: a miss leaves a tool unclassified; it judges no product defect |
| `check-asid-tlbi.py` (`tools/common/check/`) | no TLB invalidation on AArch64 narrowed to an ASID but the slot's own (`docs/microkernel/K1.md` §8.1, L.aarch64.80): QEMU's TCG drops a page under every ASID, so a narrowed shootdown boots clean there and this reading of the source is what sees it; `--self-test` | T2 |
| `check-boot-line.py` (`tools/common/check/`) | a kernel's `build` boot line against the profile file it was built from, word for word (`docs/BUILD-FLAGS.md` rule 6): reads the profile with Python's TOML parser, never what xtask resolved; a `--set` build passes only as `--no-claim`; prints the kernel's sha256 on a match. Run by xtask on a boot's serial output (`qemu.rs`); `--self-test` on every `check` | **T2, and load-bearing**: it is what ties a row's image to the profile a claim names |
| `check-kernel-roots.py` and `kernel_roots.py` (`tools/common/check/`) | `kernel_roots.py` reads the kernel's source roots from `certification-item.json` for every tool that walks kernel files and logs what each walked; `check-kernel-roots.py` holds every file that names a root literally to `kernel-path-literals.json`, and runs each registered walker twice, as the tree is and with a fixture part added, requiring every file it counts itself (`git ls-files`) in the walk and the fixture's planted allocation and architecture conditional reported (`docs/microkernel/CRATE-SPLIT.md` S0, ledger 7346, 7429); `--self-test` | T2: a wrong root list would let every walker pass over a part's files, which the parity run is there to see |
| `check-level-doors.py` (`tools/common/check/`) | K17's door: a native-ABI function that puts a handle into another job's table asks `object::level::may_hold` or is listed with why not (`docs/microkernel/K17.md` §3). Scans two native-call files alone; a door written elsewhere is a review's to catch. `--self-test` | T2 |
| `check-lift.py` (`tools/common/check/`) | the lift's one source built twice (`docs/microkernel/M5-LIFT.md` §1, §10): the files the shim compiles by position equal `lift_reuse`'s list, none holds `asm!`, `global_asm!` or `#[no_mangle]`, the `ferrix_load_built` cfg sites per load file do not exceed their counts, and the lift's packages and the kernel's crates do not name each other; `--plant KIND` for its controls (`mkl-l-asm`) | T2 |
| `check-line-endings.py` (`tools/common/check/`) | every text file LF, no lone CR (a CRLF made a script's `#!` line unparseable, a lone CR made GitHub reject a workflow). Also CI's own step. Its `--fix` rewrites tracked text files in place, Rust sources among them (CRLF to LF only), so it can change what is compiled; `check` runs it without `--fix` | T2: as a check it judges no product defect and no evidence, but `--fix` writes product source, and its output is then not verified by anything but the diff's review |
| `check-linuxd-binary.py` (`tools/common/check/`) | linuxd's x86-64 binary holds no `%fs:` load and no x87, MMX, SSE or AVX state, by `objdump -d` of every executable section, which K1's fast path promises of normal mode's code (ledger 6464 Z3, 7216, 7249 N.2); run by `test-kernel-shape`; `--self-test` | T2 |
| `check-load-ring.py` (`tools/common/check/`) | the load ring's size in lines, here and at the merge base, and the files that grew most (`docs/roadmap/microkernel-m0.md`, D). It reports and never fails; `--fail-on-growth` is for its negative control alone | T1: a report, offered against no objective |
| `check-native-stacks.py` (`tools/common/check/`) | a native program's deepest call chain from `_start` and `main` against a budget of its stack, with `check-stack-depth.py`'s reader and walk; a lower bound, read as one (calls through a pointer are not followed). `cargo xtask check-native-stacks`, a gate row; `--self-test` on every `check` | T2 |
| `check-no-target-cfg.py` (`tools/common/check/`) | no `cfg(target_...)` in the product files of the host-measured item crates `ferrix-sigverify` and `ferrix-sha256`, so that host tests and host coverage stand for every target (`docs/SIGNING.md` §8.5, ledger 3738, 3803 (4)); `--self-test` plants one | T2 |
| `check-removable-symbols.py` (`tools/common/check/`) | whether a removable crate is in a linked kernel, by `nm` on the release ELF of each architecture: none of its symbols nor of the mechanisms only it calls under any other value of its flag, at least one under its own (`docs/KERNEL-CRATES.md` §6, ledger 3558 (11), 3623 R1); `cargo xtask test-removable`; `--self-test` | T2 |
| `check-safety-requirements.py` (`tools/common/check/`) | the safety manual against `safety-requirements.json`: the same ASR, FM and AoU ids in both, none headed twice, every cited file and `path::symbol` resolving, no requirement without evidence, and the unsafe obligations' table likewise (F-26). It does not check that the evidence supports the claim | **T2, and load-bearing**: the manual is offered to an integrator, and a miss leaves a claim citing nothing |
| `check-supply-chain.py` (`tools/common/check/`) | lists, for an outside pull request's reviewer, where smuggled code usually hides in the diff: build-time files, new crates and near-names, binaries, bidirectional and invisible characters, long lines and encoded runs, lines that reach the network or start a process (`docs/REPO-FLOW.md`, the outside lane). It reads the diff as data, decides nothing, and exits 0 unless `--strict`; run by `flow.yml`, not by `check` | T2: a miss leaves the reviewer unwarned |
| `check-value-symbols.py` (`tools/common/check/`) | each flag value's own code in the binary built with it and out of one built with another, by `nm` on the kernel and linuxd (ledger 7016 B.2, B.4-B.6); a release build is judged for "out" alone; run by `test-kernel-shape`; `--self-test` on every `check` | T2 |
| `check-vmo-seal-tags.py` (`tools/common/check/`) | every `pages.lock()` in `vmo.rs` carries a `// SEAL:` tag (`refused`, `read`, `sourced`), and a `refused` site names `sealed` within twelve lines (`docs/microkernel/K14.md`, ledger 5745). A tag is its author's claim; the check holds that one is there. `--self-test` | T2 |
| `check-xsave-sites.py` (`tools/common/check/`) | no `XSAVE`-class instruction in ring 0 outside `arch/x86_64/switch.rs`, which K1's lazy vector state needs (`docs/microkernel/K1.md` §7.1 (8)); `--self-test` | T2 |
| `compare-kernel-symbols.py` (`tools/common/check/`) | two kernels' symbol names and sizes, for a change said to leave `present` and `desktop` unchanged (`docs/microkernel/M6.md` §4, ledger 5942 M.8); under a recorded crate move, the bodies as a multiset with every number masked, so it sees a changed instruction or register and never a changed constant (ledger 7184 Q.3). A report for a reader with the four boots beside it; run by `test-kernel-symbols`; `--self-test` on every `check` | T2 |
| `carry-coverage.py` (`tools/common/gen/`) | carries the coverage evidence's file-and-line anchors (`coverage-<arch>.json`'s `verification` map, the residual and the argued files) across a change through a diff: an untouched line keeps its place, an edited or removed one is dropped and printed. It carries and does not measure. Its known defects are findings F-75 and F-115 (an anchor re-attached to a line of the same text, or slid onto a new function) | **T2, and load-bearing**: it rewrites evidence, and a wrong carry reads as measured coverage |
| `gen-coverage-justification.py` (`tools/common/gen/`) | sorts each architecture's uncovered statements into other-architecture, failure-path, absent-hardware and needs-a-test, and by `coverage-argued-<arch>.json` into argued lines whose `match` text must still be on the line; writes COVERAGE-RESIDUAL.md; `--check` on every `check`, which also runs `carry-coverage.py --check` | **T2, and load-bearing**: a statement wrongly sorted leaves the gap it reports too small |
| `gen-built-checks.py` (`tools/common/gen/`) | which functions carrying a `Verifies:` tag in a kernel check file one profile's kernel image holds an instruction of, by the image's line table as `coverage-report.py` reads it (`objdump`, `readelf`); writes `built-checks-<profile>-<arch>.json`, stamped with the commit, compiler, date, kernel profile and the image's sha256 or not written, and saying where that one image was built (`built`: the directory its compilation units name, and the gate row), from which `check-traceability.py` writes TRACEABILITY.md's profile column (finding F-131). `cargo xtask test-built-checks` builds the profile's kernel and runs it with `--check`, which compares the architecture, the cargo profile and the lists of held and absent functions, and never the commit or the digest: the kernel's digest follows its build directory (finding F-141), so the check prints the digest of the image it read and whether it is the record's, as a line that fails nothing, and a second line for the sha256 over the image's loaded bytes (`kernel_loaded_sha256`, TOR-3) and whether that is the record's; with `FERRIX_BUILT_CHECKS=loaded` (`--same-loaded`) the second line is a verdict, for a row that asks whether a build's loadable segments hold the record's bytes; no address, memory size, entry point or segment boundary is compared, so a PASSED row of that kind says equal file bytes of the loadable segments and no more. It refuses a record whose stamp is not whole. No step of `check` runs it, since it needs a kernel build. Self-tested by `--self-test`, a step of `check-docs` | **T2, and load-bearing**: a function wrongly read as held credits a requirement with a check the profile's image lacks. "Held" is the widest reading (one statement row inside the function's lines, its own or an inlined copy's), so it can credit a remnant and cannot miss a held check: a count of held checks is an upper bound. Shares TOR-3's dependence on the line table. The kernel profile is the caller's word, and "held" is not "ran" |
| `compare-kernel-images.py` (`tools/common/check/`) | two kernel images, section by section: whether the bytes a loader takes are the same (the `p_filesz` bytes of every `PT_LOAD` program header, in order, by `coverage-report.py`'s `loaded_digest`), and which sections differ outside them. Exit 1 when the loaded bytes differ, 0 when they are the same, the differing sections named. It answers finding F-141's question for two files it is given; it builds nothing, and no gate runs it on two builds: it was run by hand on builds of `max`'s AArch64 debug kernel in the gate's four build directories on 2026-12-09 (F-141 lists them), and on nothing else. It reads no address and no entry point, which are in the headers it reports as "in no section or segment" and does not fail on. Self-tested by `--self-test`, a step of `check` and `check-docs`: 19 crafted pairs and files on ELF64 and ELF32 | **T2**: read as "the same kernel" where the loaded bytes differ, it would let a digest stand for a build it is not. Its digest is TOR-3's, so the two err together |
| `microkernel-surface.py` (`tools/common/gen/`) | two figures for `docs/MICROKERNEL.md`'s lift, with `check-item-boundary.py`'s classifier and resolver: what the load ring's product files name in the core and item rings, and the requirement ids verified only from load-ring files. Run by hand and by `m5-shim-map.py`; the gate of the second figure is `check-evidence-homes.py` | T1: a report for a plan, offered against no objective |
| `cert-verdict.py` (`tools/common/release/`) | works out or posts the commit status `certification/verdict` that the rulesets on `main` and `develop` require (`docs/REPO-FLOW.md`): in the owner lane every commit of the range that touches the item (by `item-hits.py`) must name its review (`ledger <line>`, a standing pattern's list, or a `Certification:` line), else pending; the outside lane is always pending until `--verdict`. Run by `promote.yml` and `flow.yml`; `--self-test` on every `check` | T2: a miss lets an unreviewed change of the item reach `main`. It reads that a review is named, never that one happened |
| `item-hits.py` (`.claude/skills/certification-consultant/scripts/`) | lists the commits of a range that touch the item's rings, a classified crate, a load-ring file whose diff adds `unsafe`, or the evidence (`docs/certification/`, `docs/sysml/`, `tools/common/data/`), with `check-item-boundary.py`'s own ring resolution; read by `cert-verdict.py` and by the consultant watching the landing branch | T2 |

**`coverage-report.py` and QEMU deserve the emphasis** (finding F-19). Coverage
is not a defect-finding activity whose failures are self-revealing — it is
evidence offered directly against DO-178C table A-7. A tool that over-reports
coverage produces a number nobody can distinguish from a correct one. Its two
known biases are documented in its own docstring and in F-11: it measures the
profile actually booted, and a basic block credits every statement inside it,
which errs optimistically.

The two ratchets share the failure mode. A boundary or complexity gate that
under-reports passes, and a pass is indistinguishable from a correct one. Both
did until 2026-09-26: `check-item-boundary.py` saw 29 of 56 upward references
and `check-complexity.py` measured 1,559 of 1,887 functions, because they
found strings with a pattern that mis-paired quotes and the boundary gate read
only the literal text `crate::a::b` (FINDINGS.md §A, F-25). Both now read code
through `rustlex.py` and run their own self-tests before every measurement,
so a lexer or resolver regression fails the build instead of shrinking a count.

`check-traceability.py` (W-8, since 2026-09-27) is load-bearing for the same
reason: the matrix it writes is offered against DO-178C's requirements-based
testing objectives and 62304 §5.4, not used to find defects. Its failure mode
is to *credit* a requirement: a `/// Verifies:` tag is a claim by whoever wrote
it that a check discharges a requirement, and the gate checks that the claim
is well formed, names a requirement that exists and sits on a check -- not that
the check actually tests what the requirement says. That judgement is review,
recorded by the negative control in the commit that adds the tag. Its
run-time column reads the `verification` map `coverage-report.py` writes (the
checks' own reached statements, kept apart from the item's coverage), so it
inherits TOR-3's biases, and until a coverage run has written that map it says
*not measured* rather than guessing. Every run starts with its self-test over
crafted model, Rust and coverage fragments, as the two ratchets above do.
Its profile column (since 2026-12-09, finding F-131) reads the records
`gen-built-checks.py` writes, one per profile and architecture, and says of a
requirement only that a tagged in-kernel check is or is not in that profile's
image; it inherits that script's dependence on the line table, and a record
goes stale silently between runs of `cargo xtask test-built-checks`, except
that a check tagged since reads *not recorded*. It reads a record only when
its stamp is whole by `coverage-report.py`'s reading and it names its cargo
profile, which the column's header carries; a record that does not say which
image it was read from fails the gate and gets no column (four plants in the
self-test). It compares nothing of the stamp with a build: it builds none.

QEMU is also the *execution platform* for all boot evidence, not merely an
observer of it. Every claim in [VERIFICATION.md](VERIFICATION.md) except the
host unit tests is a claim about the item's behaviour under emulation, and the
STM32MP157D-DK1 is the only hardware any of it has run on.

**x86-64's QEMU is a patched build** since NVIDIA's N0g: QEMU 10.2.1 with
`tools/common/data/qemu/0002-intel_iommu-honour-CFI-and-block-compatibility-format.patch`,
built by `tools/common/fetch/fetch-qemu-linux.sh` and reporting `(ferrix-cfi)`
in its version, which xtask requires for an x86-64 boot on Linux. Stock QEMU's
VT-d ignores `GCMD.CFI` and passes a compatibility-format interrupt through
with remapping on, so on it no configuration isolates interrupts and finding
F-57's closure, and checks R1 and R2, would show nothing. The patch makes
`GSTS.CFIS` follow `CFI` and refuses such a message with fault 0x25; its qtest
fails with either half removed. It is offered upstream, and the pin moves to
the first release that carries it. It is test infrastructure of the reference
configuration, T2 as QEMU is. Patch 0008 (`0008-target-i386-CMCI-under-TCG.patch`)
adds CMCI under TCG behind `-cpu ...,cmci=on`, off by default so no other
boot changes: `MCG_CMCI_P`, `MCi_CTL2` and the LVT CMCI entry, for
test-mce-cmci (`docs/MACHINE-CHECK-CMCI.md` §5). No other machine here offers
CMCI, so that evidence rests on this patch alone: it is reviewed (ledger
5348), not qualified (F-17 stays open), and the N150 run is owed. The
landing's CMCI rows and controls ran on `~/.local/share/ferrix/qemu-new`
(sha256 `69f364ab8f856d0bd0ad5ca0d432aa43c3433cdb535905dba43dc37b61c88640`,
series-10.2.1 with 0008, through `FERRIX_QEMU_DIR`, each row's log naming
the path and hash), while the shared xtask QEMU stayed the stock series
(`e1b5062d1056e507e21a6178b9ad9986bd2f8de99b9198ada3b1e3ef53597126`): its
swap waits for the customer (ledger 5392 (g)), with 5392 (d)-(f) owed then. The reference machine's x86-64 CPU model
carries `+x2apic` under TCG as well as KVM (`qemu::x86_cpu`), so that check
R8 can put a processor in x2APIC mode and see it switched back; the kernel
runs xAPIC either way. The unit is `intel-iommu,intremap=on,eim=off,aw-bits=39`
on every standing row: a 39-bit guest width offers three-level tables alone,
which the kernel walks. QEMU 10.2's default is `aw-bits=48`, which offers four
levels beside three, and the kernel takes the widest (`L.iommu.60`), so the
rows name 39 to keep walking what their evidence was gathered on; the
`--vtd-aw48` row boots `aw-bits=48`, where the kernel walks four levels, the
N150's only walk (`qemu::INTEL_IOMMU`, `qemu::INTEL_IOMMU_AW48`).

---

## 3a. The scripts finding F-135 found without a row

On 2026-12-09 the tree held 140 tracked scripts that no row of this register
named, listed as unread in `tools/common/data/tools-register.json`. They
have been read since, every one whole, in three reading passes agent d08f
delegated; d08f then read each script's head (the ten rendering modules
under `tools/common/gen/sysml/` apart), and checked every row below against
the tree: who names the script, and where the file it writes is read.
Nobody ran a script for this reading. The rule applied, which the
certification review confirmed as the register's own (ledger 11224) and
which is wider than the item, as section 2's is:

- **T3**: it writes something an image, a release or a committed source
  file carries;
- **T2**: it gives a verdict a gate, a CI job or a written procedure takes,
  or it writes what such a verdict is read against: an oracle file, a test
  input, a corpus, the workload a `test-*` command runs;
- **T1**: neither, and a rule of the repository or a published text rests
  on it;
- **no row**: it prints or drives a machine for a person, no gate reads
  what it writes, no document gives it and no rule takes it. Five are in
  the register's `no_row` list, each with its reason and with what was
  asked of it. Thirty that stood there first have rows in the table of
  measurements below.

**What these rows may be cited for, and what not** (ledger 11224). For
this: every tracked script and every `xtask` command is named, in a row
with a class by a stated rule or on a list with a reason, and a check
fails on one that is not. Not for: the qualification of any tool; that a
script does what its row says (the rows rest on a delegated reading
that their author's reading of each script's head and a `git grep` for
its consumer stand behind; the review checked the stated consumer of
nine rows; nobody ran a script); or what
any gate proves (section 3b classes commands by their kind).

What the reading found that a class does not say, in the rows below:
three committed outputs held to their source by nobody (the EDID tables,
the compositor's compiled shaders, and the keymap files behind
`gen-xkb-tables.py`); two fetchers that check no digest; and the N150
box's build, which can be a commit plus a merge. None of them is filed as
a finding here; they are BACKLOG rows.

### Writers of what an image, a release or a committed file carries

| Script | Writes | In the item? | Class |
|---|---|---|---|
| `mkbootimg.py` (`src/boot/vendor/google/pixel7/`) | wraps the Pixel 7's second-stage loader in the version 4 Android boot image the phone's bootloader starts; run by hand (the directory's `HANDOVER.md`). Nothing checks its output but the phone's boot | no — the Pixel 7 loader | T3 |
| `gen-display-modes-edid-tables.py` (`tools/common/gen/`) | prints the established, DMT and CTA-861 mode tables of `src/lib/drivers/display/modes/src/edid_tables.rs` from a Linux tree's `drm_edid.c` (v6.18 was used); the output is committed by hand. It has no `--check` and no step runs it: **the committed file is held to its generator by nobody** | no — the display drivers' mode library, which `certification-item.json` does not name | T3 |
| `gen-brand-images.py` (`tools/common/gen/`) | writes the logo's SVG files, the icons, the banners and the desktop's wallpaper (`docs/brand/`), drawn by a headless Chrome; `release.yml` publishes the wallpaper and xtask's desktop images are held to it (`compositor/drawn_here.rs`). Pictures, no code | no | T3, as image content; the review may call it T1 |
| `regenerate.sh` (two scripts of this name: `src/user/system/linux/compositor/virgl/tools/`, `src/user/system/linux/hyprix-gpu/tools/`) | compile the compositor's GLSL on a Linux host into what the tree commits: virgl's TGSI text (`src/tgsi/*.tgsi`, taken by `include_str!` in `shaders.rs`) and hyprix-gpu's SPIR-V (`src/spirv/*.spv`, by `include_bytes!` in `vulkan.rs`). Neither has a check that regenerates and compares: **the committed shaders are held to their sources by nobody** | no — the compositor, ring 3 | T3 |
| `keymap.sh` (`src/user/system/linux/compositor/xkb/probe/`) | prints libxkbcommon's own keymap for every layout the compositor ships (`keymap-<layout>.txt`, the input of `gen-xkb-tables.py`, which has a row above) and its answers for the multi-group combinations (`reference-<combination>.txt`, which the crate's tests read). Run by hand on a Linux host; the generator's `--check` holds the tables to these files and nothing holds the files to libxkbcommon | no — the compositor, ring 3 | T3 through the generator; T2 for the reference files |
| `core-link.py` (`src/user/system/linux/drivers/nvrm/core/`) | writes the three files that join `nvrm` and `nvrm-core`, RM's core linked on its own: the call stubs and their header, and the linker scripts that bind the core's imports to nvrm's addresses (`nvrm`'s Makefile runs it). Its `check-*` subcommands judge the link | no — a ring-3 driver | T3 |
| `licences.py`, `cpio.py`, `pinned.py` (`tools/common/release/`) | a release's licence inventory (`THIRD-PARTY-LICENSES.md`, `licences.json`) from the image's initramfs and the build scripts' pinned downloads, and a refusal of a release it cannot account for (`release.yml`; `compositor/live.rs` names it). `cpio.py` is its reader of the initramfs, `pinned.py` its reader of the build scripts' pins; `package-sources.py` imports both | no — what a release says it is made of | T3 for the inventory a release carries; T2 for the refusal |
| `package-desktop.py` (`tools/common/release/`) | builds and packs the x86-64 desktop a release carries (`release.yml`): fetches the shell trees, runs `cargo xtask release-image` unless given an image, and writes the archive with its run scripts | no — packs the image, whose kernel xtask built | T3 |
| `package-sources.py` (`tools/common/release/`) | packs the corresponding source of the GPL and LGPL programs a release ships, from the tarballs the builds fetched (`release.yml`) | no | T3: a release carries the archive |
| `run.sh` (two scripts of this name: `tools/common/release/desktop/`, `tools/common/steam/`) | the release's is shipped verbatim in the desktop archive (`package-desktop.py` writes it in) and boots the image in QEMU on a user's machine. Steam's is the guest's start of `run-steam` and `test-steam-window`, carried into the image by `include_bytes!` (`compositor/steam_window.rs`), and prints the `steam-window:` lines the gate reads | no | T3 (the release's: release content); T2 (Steam's: half of a gate) |
| `move-kernel-part.py` (`tools/common/move/`) | moves kernel files out of `src/kernel/src` into an optional part: `git mv`, the paths rewritten in the tracked records that name them, and a check that every move is a pure rename (R100) (`docs/microkernel/CRATE-SPLIT.md` §4.1). Run by hand at a landing | **yes** — it moves the item's files and rewrites the records that classify them | T3, with its own rename check; the item's gates then read the moved tree |
| `debian-closure.py` (`tools/common/gen/`) | resolves a Debian package's dependency closure into pinned download lines (name, URL, SHA-256 from Debian's `Packages` indexes), printed; pasted by hand into `fetch-chromium-arm64.sh` and `fetch-chromium-armhf.sh`. The fetcher checks each download against the digest its line gives, so a wrong line pins a wrong package and nothing says so | no | T3 through `fetch-chromium-arm64.sh`, whose volume a release carries |
| `esp-files.py`, `esp-files.sh` (`tools/common/n150/`); `box-esp.sh`, `box-go.sh`, `make-card.sh`, `to-card.sh` (`tools/common/n150/card/`) | put a build on the N150 box: `esp-files.sh` pushes a commit to the gate host, **merges the box's desktop branch into it when that is not an ancestor**, runs `cargo xtask n150-install` and copies the ESP's files out with `esp-files.py`, which writes `SHA256SUMS`; the card scripts write those files to the box's ESP, its drive or a boot card. Machine-specific by their own first lines (addresses, paths and a drive size of the customer's machines) | the box boots the kernel they carry; they do not build it | T3 for what the box boots: a box run's evidence must name its image by what the box prints, since the tree it was built from can be a commit plus a merge |

### Verdicts, oracles and the halves of gates

| Script | Role | Class |
|---|---|---|
| `__init__.py`, `model.py`, `parser.py` (`tools/common/gen/sysml/`) | the reader of `docs/sysml/`: `check-traceability.py` imports `load`, `parse_text` and `split_top_level` from it, so every requirement TRACEABILITY.md lists was read by this parser, a hand-written one for the subset the model uses. A declaration it cannot parse goes to `model.unparsed`; `check-traceability.py` looks at that list in its self-test's model and not in the real one, and what refuses an unparsed declaration of the real model is another step of the same `check`, `gen-arch-doc.py --check` | **T2, and load-bearing**: a requirement the reader drops or misreads is missing or wrong in the trace, and the trace is what A-3 to A-7 are read from |
| `tests.py` (`tools/common/gen/sysml/`) | the reader's and the renderers' unit tests; the first script of `check`'s "architecture document" step | T2 |
| `gen-arch-doc.py` (`tools/common/gen/`); `document.py`, `sections.py`, `figure.py`, `diagrams.py`, `layout.py`, `render_markdown.py`, `render_html.py`, `render_mermaid.py`, `render_svg.py`, `emit_json.py` (`tools/common/gen/sysml/`) | write `docs/generated/ARCHITECTURE.md`, `architecture.html`, `model.json` and the diagrams from the model; `--check`, a step of `check`, fails when they are stale and when the model has a declaration the reader did not parse. The generated document restates the item's requirements and is offered as evidence of nothing; if it ever is, these modules are T2 for it as the reader is | T2 for the `--check`; T1 for the document while no objective cites it |
| `split-roadmap.py` (`tools/common/gen/`) | keeps `docs/roadmap/` (its index, the overview's stage list, the `docs/ROADMAP.md` stub) and judges every link into it: `check`'s "roadmap index and links" step. Its `split` and `reapply` rewrite links in tracked documents under `docs/`, `docs/certification/` among them | T1: documents only. A wrong rewrite of a link in a certification document is the one way it reaches evidence |
| `m5-shim-map.py` (`tools/common/gen/`) | writes `docs/microkernel/M5-SHIM-MAP.md` from `microkernel-surface.py`'s resolver; `check-lift.py` runs its `--check`, which fails on an item the load names and no rule places | T2, for a plan and not for the item as built |
| `seed-fuzz-corpus.py`, `seed-btrfs-fuzz-corpus.py`, `seed-cpio-fuzz-corpus.py`, `seed-acpi-fuzz-corpus.py`, `seed-fdt-fuzz-corpus.py`, `seed-intel-uapi-fuzz-corpus.py` (`tools/common/gen/`) | write the committed seed corpora of six fuzz targets (`src/tests/fuzz/corpus/<target>/`), the ELF, cpio and btrfs readers' among them. CI's fuzz job replays the committed corpus; no step of `check` reads it, and nothing compares a corpus with what its seeder writes today | T2: a seed that no longer reaches a shape is a replay that passes without it |
| `drm.sh`, `input.sh`, `sound.sh`, `virtgpu.sh` (`src/lib/proto/linux-abi/probe/`); `i915.sh` (`src/lib/drivers/gpu/intel-xelp/probe/`) | print Linux's UAPI numbers and layouts, compiled from the kernel's headers on a Linux host at both widths, into the `*-64.txt` and `*-32.txt` files beside them, which the crates' tests take by `include_str!` as what Linux says. Run by hand; the header version is recorded in the commit that changes a file and nowhere a check reads | T2: the oracle the ABI tests are read against |
| `extract.py` (`src/lib/kernel/seccomp/tests/`) | extracts the seccomp filters Chrome installed from an `strace` of it into `data/chrome-<n>.bpf`, which the crate's tests take by `include_bytes!` | T2: a test input |
| `interfaces.sh` (`src/user/system/linux/compositor/protocol/probe/`), `roundtrip.sh` (`src/user/system/linux/compositor/server/probe/`), `wire.sh` (`src/user/system/linux/compositor/wire/probe/`), `real-client.sh`, `hyprctl.sh`, `frame-summary.py` (`src/user/system/linux/compositor/hyprix/probe/`) | record what the real libwayland, a real client (`foot`) and Hyprland's own `hyprctl` say, into the text files beside them that the compositor crates' tests take by `include_str!`; `frame-summary.py` is `real-client.sh`'s description of a frame. Run by hand on a Linux host | T2: oracles of ring-3 tests |
| `load.sh`, `measure.sh` (`tools/common/game/`) | the game rig's background load and its check inside a guest; `test-game-rig` carries both into its image (`game_rig.rs`, `CARRIED`) and its verdict needs `measure.sh` to reach its end | T2: half of a gate |
| `client.sh`, `desktop.sh`, `store-watch.sh`, `game-watch.sh` (`tools/common/steam/`) | the guest's halves of `run-steam`, `test-steam-window`, `test-steam-store` and `test-steam-game`, carried into the image by `include_bytes!`; the watchers print the lines those gates read | T2: half of a gate |
| `lsp.py` (`tools/common/xtask/src/devloop/`) | `test-devloop`'s language-server session, carried into the image by `include_str!`; its `lsp:` lines and exit status are the gate's verdict on rust-analyzer | T2: half of a gate |
| `btrfs-check-writer.sh` (`tools/common/test/`) | runs the host's `btrfs check` over every volume the btrfs write path's tests and `ferrix-btrfs-mkfs` write (the ignored test `btrfs_check_images` writes them out): the one oracle of the item's write path that is btrfs's own. Run by hand; no gate runs it | T2, for an item crate (`ferrix-btrfs-write`); evidence only when a run is recorded |
| `mount-semantics.py` (`tools/common/vtier/tests/`) | what a build asks of a file system, case by case, against a real `vtier` mount; the qualification run of a store (`vtier`'s row above) | T2, for a tool of the gate and not for the item |
| `selfhost-matrix.sh` (`tools/common/test/`) | stage 20's exit: records the plan of every test's builds, has `test-selfhost` make them on Ferrix, and replays the matrix from that store, tabulating each gate's exit | T2: it reports gates' verdicts |
| `intel-checkpoint.sh`, `intel-m3-checkpoint.sh`, `intel-card-checkpoint.sh` (`tools/common/n150/`); `zero-copy-soak.sh` (`tools/common/n150/endfield/`) | run on or against the N150 box by hand and judge what it says, a `PROVED` or `NOT` line a fact (the Intel GPU's checkpoints of `docs/INTEL-GPU.md`; a soak of the zero-copy presentation path). No gate runs them: the box is not on the gate host | T2: the verdict of a box run |
| `flow-lane.py` (`tools/common/release/`) | decides a pull request's lane and posts it as the status `flow/lane` (`flow.yml`, on `pull_request_target`, the pull request's code never run) | T2: a wrong lane lets a change take the lighter path |
| `release-notes.py` (`tools/common/gen/`); `github-flow-setup.sh`, `github-setup.sh` (`tools/common/release/`) | the notes and title a release is published with (`release.yml`); and the repository's settings on GitHub, set by hand (the rules, the variable that switches the promotion flow on) | T1: they shape what a release says and which rules a merge meets, and touch no file of the tree |

### Measurements, pictures and hand procedures a document rests on

Asked of every script and command that had no row, on 2026-12-09 (ledger
11224, N1): does a document in the tree give anything it printed or
wrote, or does a rule of the repository take it? The first answer to
F-135 had asked only who runs a script, and so left thirty of these on
the list of scripts needing no row, some with a reason that was not true
of them (`ef-gpu-run.sh` "starts or configures" a game, and also reports
the frame rate two documents quote). By this section's rule a thing a
published text rests on is T1. A row here claims nothing for the figure:
none of these gives a verdict, no gate reads what they print, and a
figure a document takes from one is that run's, on that machine. How the
question was answered: `git grep` for each name over `docs/` and
`AGENTS.md`, and the passage read; a figure a document gives without
naming its tool was not looked for.

| Script | What it does | What rests on it | Class |
|---|---|---|---|
| `vncbench.py` (`src/user/system/linux/compositor/hyprix/probe/`) | a VNC viewer that keeps one update request outstanding while it moves the pointer, and reports the frames that arrived; run by hand against a running desktop | `docs/GPU.md` gives its figures for the served desktop | T1 |
| `ferrix-postmortem.sh`, `ferrix-slots-decode.py` (`tools/common/debug/`) | read a Ferrix disk or dumps of it read-only after a failed boot and print the loader's and kernel's logs, the A/B record and the slot headers. No gate runs either: no xtask source names them, and the decoder's docstring, which said `test-postmortem` checks it, is corrected with this landing | `docs/POSTMORTEM.md`'s procedure PM1 has a person run them | T1 |
| `linux-guest.sh`, `thread-times.sh`, `summarize.sh` (`tools/common/game/`); `cpusnap.sh`, `measure-tw.sh`, `twrun.sh` (two scripts of each name: `ferrix-side/`, `linux-side/`); `twrun-nv.sh`, `twsrv.sh` (`ferrix-side/`); `chrome.sh`, `frames.sh`, `measure-frames.sh` (`linux-side/`) | the game path's measurements on a Ferrix guest and on a Linux guest beside it: they start a program or a load, sample processors, threads or frames, and print figures. `docs/GAME-PATH.md`, `docs/THREAD-TIMES.md` and stage 24 of the roadmap name `linux-guest.sh`, `cpusnap.sh`, `frames.sh`, `measure-frames.sh` and `thread-times.sh`. No document names the others: `measure-tw.sh` names `twrun.sh`, `cpusnap.sh` and `summarize.sh` in its own text; `twrun-nv.sh`, `twsrv.sh` and `linux-side/chrome.sh` are named by no document and no other script, and stand in this row by where they lie and what their heads say | `docs/GAME-PATH.md` and `docs/THREAD-TIMES.md` give figures measured with them, as the baseline a Ferrix figure is set beside | T1 |
| `latency-sway.sh` (`tools/common/test/`) | times pointer motion to scan-out on a Linux host under headless sway, the Linux figure beside `test-xlatency`'s | `docs/GAME-PATH.md` and stage 24 give its figures (24.3 ms median) | T1 |
| `ef-gpu-run.sh`, `ef-settings.sh`, `ef-fullscreen.sh`, `ef-player-anv.sh`, `ef-start-anv.sh` (`tools/common/n150/endfield/`) | start a third-party game on the N150 box's desktop and report on it: `ef-settings.sh` sets the resolution and quality the game runs at, `ef-player-anv.sh` and `ef-start-anv.sh` choose the driver and DXVK's settings, and `ef-gpu-run.sh` starts the run and prints, every 15 s, the game's process, device and the last line of Wine's fps channel. A frame rate from it is the game's own count at the settings `ef-settings.sh` wrote, on whatever build `esp-files.sh` put on the box (which can be a commit plus a merge, by that script's row) | `docs/INTEL-GPU.md` section 10 and stage 23 of the roadmap give frame rates read from it | T1 |
| `debt-report.py` (`tools/common/gen/`) | prints where the tree's technical debt is, from git and the tree | `docs/TECH-DEBT.md` gives its measures | T1 |
| `gen-ipc-chart.py`, `gen-roadmap-charts.py` (`tools/common/gen/`) | draw the charts under `docs/img/` from points they hold in their own source (the roadmap's status, the IPC round trip's history, the per-day figures of `docs/backlog/VELOCITY.md`); committed pictures, held to their source by no check | the roadmap's pages and `docs/backlog/VELOCITY.md` show them | T1 |
| `install-shots.py`, `record-demo.py` (`tools/common/gen/`) | label and shrink the install guide's screenshots; record and cut the demo video into a directory it is given | `docs/brand/screenshots/CAPTIONS.md` is written around their output | T1 |
| `build-roadmap-book.sh` (`tools/common/gen/`) | builds the roadmap into a website with mdBook, into a directory git ignores | `docs/ROADMAP.md` offers the site it builds | T1 |

### Fetched and built inputs (`tools/common/fetch/`)

Each downloads or builds something third-party into
`~/.local/share/ferrix/`, outside the tree. None writes a tracked file.
The digest column is by `grep`, not by a reading of what each digest pins:
whether the script runs `sha256sum`, and how many of its lines carry a
digest of exactly 64 hexadecimal digits (a first count took a 128-digit
SHA-512 for one of them, ledger 11224 N2; only `fetch-proton.sh` has one).

| Script | Fetches or builds | Read by | Digest check, by grep | Class |
|---|---|---|---|---|
| `fetch-qemu-linux.sh` | builds the x86-64 QEMU every x86-64 gate boots on, release 10.2.1 with the patches of `tools/common/data/qemu/` (this section's QEMU row) | xtask's `paths.rs` and `qemu.rs`; `ci.yml` | `sha256sum` against 1 line with a SHA-256 | T2, as QEMU is |
| `fetch-qemu-windows.sh` | builds QEMU for Windows with the same fixes, for a developer's Windows machine; the gate host does not use it | xtask's `paths.rs` | **none** | T2; **it checks no digest**: a `git clone` of a tag and packages as the package manager gives them |
| `fetch-shell-trees.sh` | oh-my-zsh at a pinned commit and zsh's function tree, which images and releases carry | `compositor/live.rs`, `omz.rs`; `release.yml` | `sha256sum` against 2 lines with a SHA-256 | T3: image content |
| `fetch-chromium-arm64.sh` | Debian's Chromium for arm64 and its libraries on a btrfs volume, which a release publishes | `chrome.rs`; `release.yml` | `sha256sum` against 124 lines with a SHA-256 | T3: a release's volume |
| `fetch-nvidia.sh` | NVIDIA's driver at the pinned release: builds its two cores as freestanding objects, which `nvrm`'s Makefile links into the ring-3 driver, and puts its userspace and firmware on a volume | `nvrm`'s Makefile; `nvrm.rs`, `uvm.rs`, `sem.rs` | `sha256sum` against 25 lines with a SHA-256 | T3 for a ring-3 driver: it compiles what is linked |
| `fetch-virgl-server.sh` | builds virglrenderer's test server with Ferrix's patches | the compositor's host tests (`render/tests/imports.rs`, `virgl/tests/host.rs`), when it is there | `sha256sum` against 15 lines with a SHA-256 | T2 |
| `fetch-seccomp-selftest.sh` | Linux's seccomp selftest, built static against musl with `zig cc` (Zig from PyPI, by version) | `seccomp_selftest.rs` (`test-seccomp-selftest`) | `sha256sum` against 4 lines with a SHA-256 | T2 |
| `fetch-debian-busybox.sh` | Debian's dynamically linked busybox and its glibc | by hand, `test-shell` on it (`docs/roadmap/dynamic-linking.md`, `docs/I386.md`) | `sha256sum` against 8 lines with a SHA-256 | T2 |
| `fetch-alpine-i386-busybox.sh` | Alpine's static i386 busybox | by hand (`docs/I386.md`, I3) | `sha256sum` against 1 line with a SHA-256 | T2 |
| `fetch-yserver.sh` | builds yserver from source and puts it with its Debian libraries on a volume | `yserver.rs` (`test-yserver`) and the desktop's rows | `sha256sum` against 163 lines with a SHA-256 | T2 |
| `fetch-intel-uapi.sh` | Debian's Mesa with the Intel drivers, the Vulkan loader, `vulkaninfo` and `eglinfo` on a volume | `intel_uapi.rs` (`test-intel-uapi`), `hyprix_gpu.rs` | `sha256sum` against 63 lines with a SHA-256 | T2 |
| `fetch-rustc-sysroot.sh` | the upstream Rust compiler, Cargo and the Debian userland they need on a volume | `rustc.rs`, `selfhost.rs`, `devloop.rs`; `ci.yml` | `sha256sum` against 168 lines with a SHA-256 | T2 |
| `rustc-sysroot-arm64.sh` | the arm64 package lists of `fetch-rustc-sysroot.sh`, which sources it | `fetch-rustc-sysroot.sh` | 165 lines with a SHA-256; the script that sources it runs the check | T2 |
| `fetch-gnome-apps.sh` | GTK 4, libadwaita and their demonstration apps from Debian on a volume | `compositor/gnome_apps.rs` (`test-gnome-apps`); VULNERABILITY-ANALYSIS.md cites the script's own checks | `sha256sum` against 171 lines with a SHA-256 | T2 |
| `fetch-bwrap.sh` | Debian's bubblewrap and its libraries | `bwrap.rs` (`test-bwrap`) | `sha256sum` against 5 lines with a SHA-256 | T2 |
| `fetch-dxvk.sh` | DXVK's release, and builds the Direct3D 11 test program `d3d11-triangle.c` | `dxvk.rs` (`test-dxvk`), `compositor/unity.rs` | `sha256sum` against 1 line with a SHA-256 | T2 |
| `fetch-claude-code.sh` | Anthropic's Claude Code and the Debian programs it runs, on a volume | `claude_code.rs` (`test-claude-code`, which TRACEABILITY.md names) | `sha256sum` against 14 lines with a SHA-256 | T2 |
| `fetch-claude-desktop.sh` | Anthropic's Claude desktop app and its libraries | `compositor/claude_desktop.rs` (`test-claude-desktop`) | `sha256sum` against 22 lines with a SHA-256 | T2 |
| `fetch-badapple.sh` | the Bad Apple!! video | `badapple.rs` (`test-badapple`), which checks the digest again | `sha256sum` against 1 line with a SHA-256 | T2 |
| `fetch-ipxe.sh` | iPXE's source tarball | `netboot.rs` (`netboot-stick`, `test-netboot`), which checks the digest again | `sha256sum` against 1 line with a SHA-256 | T2 |
| `fetch-chrome.sh` | Chrome for Testing and its libraries on a volume | `chrome.rs` (`test-chrome`) and the desktop's rows | `sha256sum` against 157 lines with a SHA-256 | T2 |
| `fetch-chromium-armhf.sh` | Debian's Chromium for armhf, for the board | `chrome.rs` | `sha256sum` against 124 lines with a SHA-256 | T2 |
| `fetch-wine.sh` | Debian's Wine and its libraries on a volume | `wine.rs` (`test-wine`), `dxvk.rs`, `yserver.rs` | `sha256sum` against 38 lines with a SHA-256 | T2 |
| `fetch-proton.sh` | GE-Proton beside Debian's Wine on a volume | `compositor/endfield.rs`, `wine_dispatch.rs`, `wine_socket.rs`, `wine_sync.rs`, `shader_cache.rs` | `sha256sum` against 34 lines with a SHA-256, and `sha512sum` against the one line with a SHA-512 (GE-Proton's tarball) | T2 |
| `fetch-endfield-launcher.sh` | the game launcher the Endfield rows run | `compositor/endfield.rs`, `n150.rs` | `sha256sum` against 2 lines with a SHA-256 | T2 |
| `fetch-unity.sh` | the Unity program `test-unity` runs | `compositor/unity.rs` | `sha256sum` against 1 line with a SHA-256 | T2 |
| `fetch-steam.sh` | Valve's Steam bootstrap and its libraries | `steam.rs`, `steamcmd.rs`, `compositor/steam_window.rs` | `sha256sum` against 25 lines with a SHA-256 | T2 |
| `fetch-steamcmd.sh` | Valve's steamcmd | `steamcmd.rs` (`test-steamcmd`) | `sha256sum` against 4 lines with a SHA-256 | T2 |
| `fetch-steam-window.sh` | what the Steam client's window needs beside the bootstrap | `compositor/steam_window.rs` (`test-steam-window`), which also takes the script by `include_str!` | `sha256sum` against 61 lines with a SHA-256 | T2 |
| `fetch-linux-reference.sh` | the stock Linux kernel (Debian 13's cloud kernel) `bench-seam` times a read on beside Ferrix's | `seam.rs` (`bench-seam`) | `sha256sum` against 1 line with a SHA-256 | T1: the reference half of a figure `docs/roadmap/stage-11-block-core-btrfs-read.md` gives; no gate, no verdict |
| `fetch-steam-preinstall.sh` | Steam apps installed on the host with steamcmd, merged into a volume | `everything.rs` (`run-compositor --steam-preinstall`, `test-steam-game --steam-preinstall`) | **none** | T2; **it checks no digest**: what steamcmd downloads is what Valve serves that day |

---

## 3b. `xtask`'s commands

Section 3 gives `xtask` one row. `cargo xtask` answers 235 commands
(`tools/common/xtask/src/task.rs`, the table `TASKS`), and until 2026-12-09
nothing held a list of them to this register (finding F-135). Now
`tools/common/data/xtask-subcommands.txt` lists them, a host test of xtask
fails when that file and the table differ, and
`check-tools-register.py` fails when a name of the file has neither a row
here nor a reason in `tools-register.json`'s `xtask_no_row`
(two have a reason, `box-log` and `symbolize`). So a new command fails `check` until it is listed, and fails
`check` and `check-docs` until it is classed.

The classes are by kind, from each command's line in `--help` and its
name; the certification review took classes by kind as enough for finding
F-135 (ledger 11224). No command was read one by one for this table and
none was run for it; a gate's place in the first row says nothing of what
it proves. Section 3's `xtask` row and this table say the same of the
program: its harness is T2 and its builders are T3.

| Commands | What they are | Class |
|---|---|---|
| `test-ab-boot`, `test-ab-boot-signed`, `test-adb`, `test-apps`, `test-audio`, `test-auth`, `test-badapple`, `test-boot`, `test-btrfs`, `test-btrfs-pressure`, `test-btrfsd`, `test-btrfsd-restart`, `test-built-checks`, `test-bwrap`, `test-chrome`, `test-chrome-audio`, `test-chrome-window`, `test-claude-code`, `test-claude-desktop`, `test-clipboard`, `test-compositor`, `test-container`, `test-devloop`, `test-disk-offline`, `test-display`, `test-driver-model`, `test-dxvk`, `test-endfield-launcher`, `test-endfield-proton`, `test-exit-regions`, `test-first-processes`, `test-flags`, `test-foot`, `test-frames`, `test-ft232h`, `test-game-rig`, `test-gnome-apps`, `test-init`, `test-input`, `test-install`, `test-intel-uapi`, `test-ipc-equiv`, `test-iso`, `test-iso-install`, `test-jobs`, `test-kaslr`, `test-kernel-shape`, `test-kernel-symbols`, `test-linuxd`, `test-log`, `test-log-budget`, `test-log-pstore`, `test-log-remote`, `test-mce`, `test-mce-amd-corrected`, `test-mce-amd-deferred`, `test-mce-amd-eipv`, `test-mce-amd-kill`, `test-mce-amd-nosuccor`, `test-mce-amd-over`, `test-mce-amd-pcc`, `test-mce-amd-recover-off`, `test-mce-amd-ring0`, `test-mce-amd-srar`, `test-mce-amd-tcc`, `test-mce-broadcast`, `test-mce-cmci`, `test-mce-cmci-off`, `test-mce-cmci-parked`, `test-mce-cmci-storm`, `test-mce-cmci-ucna`, `test-mce-cmci-unoffered`, `test-mce-cmci-window`, `test-mce-copy`, `test-mce-copy-environ`, `test-mce-copy-file`, `test-mce-copy-intel`, `test-mce-copy-kill`, `test-mce-copy-off`, `test-mce-copy-outside`, `test-mce-copy-page`, `test-mce-copy-tcc`, `test-mce-corrected`, `test-mce-driver`, `test-mce-driver-bystander`, `test-mce-driver-copy`, `test-mce-driver-kill`, `test-mce-kill`, `test-mce-left`, `test-mce-pagecache`, `test-mce-pagecache-dirty`, `test-mce-pagecache-mapped`, `test-mce-pagecache-poll`, `test-mce-recover-off`, `test-mce-restart`, `test-mce-restart-off`, `test-mce-restart-power`, `test-mce-restart-reset`, `test-mce-restart-retired`, `test-mce-srao`, `test-mce-srar`, `test-memkeep`, `test-msync`, `test-n150`, `test-n150*`, `test-n150-desktop`, `test-n150-sata`, `test-net`, `test-netboot`, `test-netd`, `test-nvme`, `test-nvrm`, `test-nvrm-link`, `test-partitions`, `test-pipewait`, `test-pkg`, `test-postmortem`, `test-power`, `test-powerfail`, `test-procfs`, `test-pty`, `test-quarantine`, `test-quarantine-smp2`, `test-quarantine-unremapped`, `test-refused-fork`, `test-release-chain`, `test-removable`, `test-rename-crash`, `test-reserve`, `test-restart`, `test-ring0-budget`, `test-rustc`, `test-scrub`, `test-seat`, `test-seccomp`, `test-seccomp-selftest`, `test-selfhost`, `test-sem`, `test-settings`, `test-shader-cache`, `test-shell`, `test-shm`, `test-stall`, `test-steam-bootstrap`, `test-steam-game`, `test-steam-store`, `test-steam-window`, `test-steamcmd`, `test-sud`, `test-sysfs`, `test-threads`, `test-unity`, `test-usb`, `test-usb-serial`, `test-uvm`, `test-vfs`, `test-video`, `test-vkgears`, `test-watchdog`, `test-wine`, `test-wine-dispatch`, `test-wine-socket`, `test-wine-sync`, `test-xlatency`, `test-xwindow`, `test-yserver`, `phone-boot`, `stall-probe` | the gates, 168 of them: each builds what it needs, boots or runs it, and exits non-zero unless what it asks for was seen; `gate.sh` records that as the row's verdict. `phone-boot` is `test-boot`'s boot on the Pixel 7's own KVM and `stall-probe` a pass-or-fail probe of a sleep's overrun; `test-n150*` is the table's own entry for every `test-n150-` name it does not list. Which gate is evidence for which requirement is TRACEABILITY.md's and VERIFICATION.md's to say, and whether a gate can fail is shown by its control rows where it has them: a name here says only that the command is a gate | T2 |
| `check`, `check-docs`, `check-side`, `check-unit`, `check-audit`, `check-apps`, `check-ferrousli`, `check-ferrocene`, `check-stack-depth`, `check-frames`, `check-fatal-alloc`, `check-native-stacks`, `miri`, `loom`, `host-clippy`, `host-test`, `host-doctest`, `host-doc`, `native-clippy` | `check`, the quality gate of every landing, and its parts run alone: the commit hooks, the audits of section 3, the generated documents' checks, formatting, clippy, the host tests, the doc tests, Miri, the loom models, the side workspaces, and the checks that need a kernel build (`check-ferrocene`, `check-stack-depth`, `check-frames`, `check-fatal-alloc`, `check-native-stacks`). `check-unit` and `check-audit` are one unit each, as the step cache runs them | T2 |
| `coverage`, `compare`, `flags`, `gate-rows`, `hw-fingerprint`, `components`, `apps`, `verify-signed-slot`, `frames`, `watch-serial`, `bench-ipc`, `bench-rows` | reports a decision or a document rests on. `coverage` runs the boot gates under QEMU's drcov plugin and has TOR-3's and TOR-4's scripts write the coverage files; `flags` prints the build flags and the build line a profile resolves to; `compare` builds every profile and reports ring 0's lines and the kernel's size; `gate-rows` says which gate rows BACKLOG.md asks of a change; `components` holds each component's checkout to its pin and `apps` each app to its `app.toml`; `verify-signed-slot` decides a slot image as the signing gate's loader would; `watch-serial` reads a real board's boot report; `frames` builds the frame recorder and summarises a record; `hw-fingerprint` prints the key hot-path results are filed by; `bench-ipc` and `bench-rows` are measurements with no verdict of their own, and stand here because a written rule for a landing takes their figures (`docs/microkernel/TINY-KERNEL.md`, rule 4: the A/B of the merge base against the landing hash) and `docs/certification/MEMORY-AND-TIMING.md` and `SPECULATION.md` give `bench-ipc`'s as measured | T2; `coverage` is load-bearing as TOR-3 is |
| `build`, `slot-image`, `signed-slot-image`, `release-image`, `iso`, `live`, `n150-install`, `netboot`, `netboot-stick`, `flash`, `deploy`, `build-apps`, `install-app`, `busybox`, `uutils`, `ports`, `omz`, `zsh-functions`, `everything-volume`, `builds-execute`, `wallpapers`, `pin-components` | the builders: they write what a machine boots or an image carries. `build`, `slot-image` and `signed-slot-image` compile the loader and the kernel through cargo and write the image; `release-image`, `iso`, `live`, `n150-install`, `netboot` and `netboot-stick` write a release's or a machine's medium; `flash` and `deploy` copy the loader and kernel onto a board; `build-apps`, `install-app`, `busybox`, `uutils` and `ports` build the programs an image carries; `omz` and `zsh-functions` install the shell trees it carries; `everything-volume` and `wallpapers` make a desktop's volume and pictures; `builds-execute` makes a recorded plan's builds on Ferrix; `pin-components` writes `components.toml`'s pins, which select the source a component is built from | T3, as section 3's `xtask` row now says: a program that drives cargo with a profile's flags and writes the image can put a defect into the product undetected. It has no operational requirements and no qualification argument (finding F-19) |
| `model-doc`, `new-app` | `model-doc` regenerates `docs/generated/` from the model (`gen-arch-doc.py`'s row in section 3a); `new-app` writes a new app's folder from a pattern | T1 |
| `bench-chrome`, `bench-chrome-video`, `bench-pipe`, `bench-seam` | measurements: each boots Ferrix, times one thing and prints figures, with no verdict. Documents outside `docs/certification/` give their figures (`docs/CHROME.md`, the roadmap's pages on Chrome, the IPC round trip and stage 11); no document under `docs/certification/` and no rule for a landing names one of them, by `git grep` on 2026-12-09 | T1 |
| `run`, `run-compositor`, `run-steam`, `run-badapple`, `run-nvidia`, `remote-desktop` | boot Ferrix for a person to use or to watch; they give no verdict and write nothing tracked. A rule of the repository rests on them: `AGENTS.md` has a role keep the customer's own commands, `run-compositor --everything` and `remote-desktop` by name and "the commands each design document tells a person to run", and run them again after a landing; the person judges, not the command | T1 |

---

## 4. Host crates

The 39 external crates in `Cargo.lock` are tools by this register's definition,
since none is in the item — see [SOUP.md](SOUP.md) §2 for the list with
versions and licences. They build, test and package; `syn`, `quote` and
`proc-macro2` are T3 by the strict reading, since a procedural macro emits
code, though none is used in `src/kernel/` or `src/boot/common/uefi/`.

All are watched by `cargo deny check` with an empty `advisories.ignore` list
and `yanked = "deny"`.

---

## 5. What qualification would actually require

For the two T3 tools that reach the item — `rustc` and the two generators —
DO-330 offers two routes, and the cheaper one is available here.

* **Qualify the tool.** For `rustc` this means Ferrocene, and buying it rather
  than building it.
* **Verify the output instead.** The generators already do this: `--check`
  re-derives the output from the input on every build, so a generator defect
  that changed its output would fail the gate. Extending that argument into a
  DO-330 tool operational requirements document is a page of writing, not a
  project.

For `rustc` the output-verification route is the DAL A source-to-object
analysis, and it is not proportionate at DAL C. Ferrocene is the answer.

---

## 6. Tool operational requirements

DO-330 asks, for each tool whose output is relied on, what the tool must do,
what it must not do, and how that is verified. For the three T3 tools inside
the item boundary the output-verification route applies, and this is that
argument written down. It closes the *documentation* half of F-18 and F-19; the
qualification of `rustc` (F-17) is untouched and is the reason neither finding
is struck out.

### TOR-1 — `gen-panic-catalog.py`

| | |
|---|---|
| Output in the item | the panic explanation catalogue compiled into `src/kernel/src/panic/catalog.rs` |
| **Shall** | derive every entry from the catalogue source, deterministically |
| **Shall not** | emit an entry that its input does not contain, or omit one it does |
| Failure mode | a panic prints the wrong explanation; the kernel's behaviour is unchanged |
| Verification | `--check` re-derives the output and fails the build on any difference, on every run of `cargo xtask check` |
| Residual | a defect present in *both* the generator and its `--check` path would not be caught. The two share code, so this is not independent verification. |

### TOR-2 — `gen-font.py`

| | |
|---|---|
| Output in the item | the panic screen's glyph table |
| **Shall** | rasterise from the committed BDF, byte-identically on any host |
| **Shall not** | depend on a font library installed on the build machine |
| Failure mode | the panic screen is unreadable. It cannot affect any other behaviour: the table is read only by the panic path, after the serial report has already been written. |
| Verification | `--check`, as TOR-1 |
| Residual | as TOR-1, plus: nothing verifies the glyphs are *legible*, only that they match the input |

### TOR-3 — `coverage-report.py`

The one whose failure is least visible, and the only one whose output is
offered directly as evidence against an objective rather than used to find
defects.

| | |
|---|---|
| Output | the statement-coverage figure in [VERIFICATION.md](VERIFICATION.md) |
| **Shall** | count as reached only statements whose address lies in a basic block the run executed |
| **Shall not** | over-report; where it cannot be exact it must err low, or declare the direction |
| **Shall**, since 2026-12-09 (F-134) | write into every file it writes (`--json`, `--residual`; `decision-coverage.py`'s `--json` through the same function) what the file was measured on: the commit and whether the tree was as committed (and, when not, which files differed), the one rustc the measured kernels' debug information names, the date, the kernel profile given by `--kernel-profile`, the reference kernel's sha256 and, beside it and never in its place (since the landing that worked F-141 the same day), `kernel_loaded_sha256`: the sha256 over the `p_filesz` bytes at `p_offset` of every `PT_LOAD` program header of that kernel, in program-header order, and nothing else, so no address, memory size, entry point or segment boundary (`loaded_digest`); and write no file when one of them cannot be had. The file's digest follows the build directory (finding F-141); the loaded bytes' digest was seen equal across the gate's four build directories on 2026-12-09, for `max`'s AArch64 debug kernel and for nothing else (F-141 lists the builds). A stamp read back from a file written before the field existed lacks it and is still whole; a file written now without it is not written. Every such file is written by one function, `write_measured`, which writes none when the document it is given has no whole stamp. Verified by `--self-test`, a step of `check`, in four parts: the stamp's twelve refusals, planted; `write_measured` given seven documents with no stamp or a broken one (one of them a stamp without the loaded bytes' digest), each leaving no file; the loaded bytes' digest on crafted ELF64 and ELF32 images (the segments in order, bytes outside them changed, a segment changed, seven files with no loaded bytes refused); and the two scripts' own source read, failing when a file is written anywhere but through that function (`decision-coverage.py`'s `--branches` work list apart) or when a document handed to it has no `measured_on` key. The self-test does not run a report: that the three files of a real run carry the stamp was shown by hand on 2026-12-09, on a copy of `max`'s AArch64 debug kernel with a made-up trace of one block, none of it in the image, and by nothing since. The kernel profile is the caller's statement, not read from the image |
| Failure mode | **a coverage figure nobody can distinguish from a correct one** |
| Verification | none independent. This is the gap. |
| Known biases | two, both optimistic and both declared in the tool's docstring and in F-11: a basic block credits every statement inside it even when a trap left it early, and optimised builds map one address to several source lines |
| Evidence it is not wildly wrong | three measurement defects were found and fixed by cross-checking its output against raw `objdump` and against the source — the bare-name recursion match, the `Drop::drop` case, and `extern "C"` declarations taking the following item's body. Two more on 2026-09-26, found by comparing architectures: a search sentinel below the higher half that dropped every block starting on a statement (under-reported x86-64 and AArch64 by about a third), and a union that read every gate's trace against one kernel although the gates build different ones (over-reported). The published 81.9% had both; VERIFICATION.md §3.4. A third the same day, found walking AArch64's residual line by line: line-table rows the linker had left behind for functions it discarded (every caller inlined them) were counted as statements, at addresses a few bytes above zero that no run can execute. They were about 30% of every architecture's residual and under-reported; rows outside the image's loadable span are now not statements. And a fourth: objdump prints a file header only when the file changes, and after a sequence ends the line program returns to the unit's first file without printing it again, so those rows were filed under whichever header came last -- `core`'s `map.rs` as lines of `arch/arm_common/gicv2.rs`, other files' 210 as `syscall/uaccess.rs`'s. Both directions, about 700 rows on AArch64; the parser now reads objdump's wide output, which names each unit's first file |

**TOR-3 has no independent verification and should not pretend to.** The
honest mitigation is that its biases are documented, its residual output is
enumerable (`coverage-residual-<arch>.json`), and a reviewer can spot-check any
file against the source. Measuring three architectures is itself a cross-check:
generic code every boot runs must read alike on all three, and the two defects
of 2026-09-26 were found because it did not. A qualification effort would need a second
implementation to compare against.

### TOR-4 — `decision-coverage.py`

Classified with `coverage-report.py` and read the same way, one step further
from an objective: DAL C asks no decision coverage, so its figure is offered
as a measurement of the distance to DAL B (F-13), not as evidence meeting one.
It becomes load-bearing the day it is.

| | |
|---|---|
| Output | the decision-coverage figures in [VERIFICATION.md](VERIFICATION.md) §3.6 and `decision-coverage-<arch>.json` |
| **Shall** | count a direct conditional branch as taken both ways only when executed blocks began at both its target and its fall-through; count every such branch in the item's code, guards included, in the denominator |
| **Shall not** | count a conditional call or conditional indirect branch as covered; count an outcome as *sure* while another instruction with a known edge into that successor ran |
| Failure mode | as TOR-3: a figure nobody can tell from a correct one |
| Verification | none independent. Its own check is the branch that ran and left no outcome, which correct successors make impossible; it reads 0 on every architecture |
| Known biases | the upper bound credits a successor another edge entered; the lower bound can be fooled by an indirect jump or an interrupt or exception return; the object-code unit counts each inlined or monomorphised copy of a decision; branchless code (`cmov`, `csel`, ARM predication) is not counted. All in its docstring and VERIFICATION.md §3.6 |
| Evidence it is not wildly wrong | two defects found before the first figure was published, both by its own checks. `tbz w8, #0x0, <target>` was read as a branch to the bit it tests, leaving 185 AArch64 branches that ran with no outcome; the target is now the operand objdump annotates. And the guard walk ran on past an ARM `pop {..., pc}` return and past a call that does not return (`idle_loop`), into the next block's panic, making 192 ARMv7-A branches and 3 AArch64 ones look like guards that had panicked; it now stops at a return, a function's start and the first call. Every executed block of an x86-64 boot starts on an instruction boundary of the disassembly, which checks the slide and the reconstruction it shares with TOR-3 |
