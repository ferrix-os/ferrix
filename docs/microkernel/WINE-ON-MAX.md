# Wine and Proton under `max`: K11's address ceiling, and the rest of the way to Endfield

**Design, 2026-12-09 (agent d09b, branch `d09b/wine-design`, on develop e62618ece). Not reviewed;
no code; nothing here is built.** The customer asked for a design for running Wine and Proton
under the `max` profile, that is under a user kernel (`personality=user`, `fs=server`,
`kernel_memory=retyped`, `schedule=windows`; `tools/common/data/profiles/max.toml`), with
Arknights: Endfield (DXVK 3.1.1 on dwproton-11.0-14, Wine 11, on the N150) as the goal.

What each line rests on is said where it stands: **read** (in the tree, a document, or Wine's
source, with file and line), **shown** (a gate row through `gate.sh`, by tag, logs in
`~/.local/share/ferrix/logs/queue/`), or **from memory** (neither; to be checked before anyone
builds on it). Nothing here is a claim of a certified level. `max` builds on x86-64 only as a
development build since e62618ece: its `claim_architectures` is AArch64 alone, so **an Endfield
run on the N150 under `max` carries none of `max`'s claim, whatever this design does**; that is
the customer's to change, not this document's.

## 0. In short

1. K11's ceiling is not what stops Proton. GE-Proton 11's Wine runs its 64-bit and its 32-bit
   (WoW64) programs under a user kernel below it (`d09b-sync-user-nofs` PASSED). What it stops is
   Debian's Wine 10 in `test-wine`: its first WoW64 process dies on its first allocation above
   4 GiB, so the prefix has no `syswow64` and the 32-bit `cmd` cannot start (§1.4).
2. Every Wine on a user kernel believes its address space ends at 0x7fffffff0000, 16 TiB above
   the real end (§1.3). Windows programs are told so too. Today Wine gets by because each failed
   `mmap` sends it lower; that is luck, not a design.
3. **Recommendation: keep K11's ceiling, reviewed in ledger 5806, and do not move linuxd's region
   now.** Configure Proton to stay below the ceiling (`PROTON_LIMIT_ADDRESS_SPACE=1`, which both
   Protons we use carry), state the ceiling as a difference of the Linux ABI under a user kernel,
   and measure what Endfield itself maps above 0x7000_0000_0000 before any core change. If the
   measurement finds the game needs the top, option (b), moving the region into a hole lower in
   the space, is the design to take (§2.2), with the consultant first.
4. The ceiling is the smallest of the obstacles between Endfield and `max`. F-143 (btrfsd's
   memory under `fs=server`) ends every Wine row first; the Intel driver cannot publish a render
   node under a user kernel at all (`d09b-intel-uapi-user`, §4); `max`'s boot options do not
   permit the GPU; `kernel_memory=retyped` refuses memory where `heap` does not (d09a's runs).
   §4 lists each with what it needs.

## 1. The failure

### 1.1 The limit, and where it is held

K11 §2.1 gives each Linux process a restricted space `[MMAP_MIN_ADDR, SHARED_BASE)` and puts
linuxd's shared region in the 16 TiB above, `[SHARED_BASE, USER_VIRT_END)`, with `SHARED_BASE` =
0x7000_0000_0000 and `USER_VIRT_END` = 0x8000_0000_0000 on x86-64 and AArch64 alike. Read, at
e62618ece:

| Where | What it does |
|---|---|
| `src/lib/proto/native-abi/src/restricted.rs:21` | `SHARED_BASE`, the one constant |
| `src/kernel/src/user/space.rs:791-795` | `PROGRAM_TOP` is `SHARED_BASE` in a lift build, `USER_VIRT_END` otherwise |
| `src/kernel/src/user/space.rs:918` | `set_ceiling` refuses to raise a bound space past `SHARED_BASE` (L.user.181) |
| `src/kernel/src/user/space.rs:1351` | `bind_region` lowers the space's window to `SHARED_BASE`, once |
| `src/kernel/src/user/space.rs:1405` | `route`: below `SHARED_BASE` the restricted space, at or above it the region, in normal mode only (L.user.182) |
| `src/kernel/src/arch/x86_64/restricted.rs:191, 227` | K1 §4's context check: `rip` in the window, `rsp` at most `SHARED_BASE` |
| `src/kernel/src/arch/aarch64/restricted.rs:96-99` | the same for `pc` and `sp` |
| `src/kernel/src/trap.rs:915` | a normal-mode fault at or above `SHARED_BASE` is linuxd's, never the copy window's |
| `src/kernel/src/mm/check.rs:128` | the sweep: no restricted-root entry at or above `SHARED_BASE` |
| `src/kernel/src/linuxd_start.rs:29-31`, `src/user/system/native/linuxd/build.rs:6`, `linuxd/src/main.rs:114` | linuxd's image at +1 TiB (0x7100_0000_0000), its boot page at +3 TiB, its 4 GiB arena at 0x7400_0000_0000 |
| `src/kernel/extensions/personality/linux/src/syscall/memory.rs:152-160` | linuxd answers `mmap` with `MAP_FIXED` or `MAP_FIXED_NOREPLACE` past `PROGRAM_TOP` with `ENOMEM`, "Linux's answer past its task size" (fa0ead524) |
| `.../syscall/load.rs:160-175`, `exec.rs:111` | the stack top, the PIE and interpreter bases, all fractions of `PROGRAM_TOP` |

### 1.2 What the ceiling protects

From K11 §2.3 and §3, K1 §4 and §6, MICROKERNEL.md §2.2-2.3 and ledger 5806 (read):

* **No translation of linuxd's memory exists in restricted mode.** A restricted root never holds a
  root slot of the region (slots 224 to 255): K11 §3, L.user.181, the sweep at every boot with a
  control that plants one. The region holds every process's fd table, credentials and page-cache
  policy (MICROKERNEL.md §2.3's table), so this is the partition's isolation from its own programs,
  and it holds under speculation too, since a load with no translation reads nothing.
* **One comparison tells a program's address from linuxd's.** In normal mode both are in one root,
  and `route`, the copy window (K1 §2.5) and the fault landing decide by `address < SHARED_BASE`
  alone, never by an argument. Two disjoint ranges in one user half are what make that possible.
* **The region's slots never change**, so a normal root copies them once and a region mapping
  reaches every process with no root update and one shootdown set (K11 §3).
* **`SYSRET` never sees a non-canonical `rcx` from restricted mode**: K1 §4, "excluded by the
  `rip` check", and ledger 5806's "SYSRET's rcx canonical since code ends at `SHARED_BASE`". A
  program's last instruction ends 16 TiB below the canonical hole.
* **One constant, the same on both architectures**: ledger 5806 I8 and Q1 ruled it, "One constant,
  0x7000_0000_0000, a const assert that it is `USER_VIRT_END` less 16 TiB", and "K11 Q1: fixed".

The speculation barriers (K1 §6: `exit`'s barrier at every restricted exit, `entered_space` keyed
on the restricted root) do not depend on where the region is; their argument rests on the first
point, that restricted mode has no translation of the region.

The consultant's ruling on this question (ledger 11295, questions 3 and 4): who owns the design
for K11's ceiling against Wine "is the customer's to say", and "nothing tonight decides between
designs". This document is that design; it decides nothing either.

### 1.3 What Wine asks for, from its source

Read in dwproton-11.0-14 (commit b585905e, the box's Wine 11; nazuna's checkout
`~/.local/share/ferrix/gc-trace/wine`, the files cited unmodified there) and, where test-wine's
Wine differs, Wine 10.0's release source (`~/cc-lol-wine/src`; Debian 13's packaging and patches
not read).

| What | Address | Source | Under linuxd |
|---|---|---|---|
| The preloader's reservations, x86-64 | 0x10000-0x110000 (DOS area), 0x110000-0x68000000 (low area), 0x7f000000-0x7fff0000 (32-bit top-down and shared user data), **0x7ffffe000000-0x7fffffff0000** (64-bit top-down allocations and the virtual heap) | `loader/preloader.c:113-127`, mapped `PROT_NONE` with `MAP_FIXED` at 1479-1503 | the last is refused `ENOMEM`; the preloader prints "Warning: failed to reserve range 00007ffffe000000-00007fffffff0000" and drops it (shown: 20 times in `d09b-sync-user-nofs`). Not fatal |
| `KUSER_SHARED_DATA` | 0x7ffe0000 | `dlls/ntdll/unix/virtual.c:333` | below 4 GiB: unaffected |
| The 32-bit (WoW64) program's space | below 2 GiB, or 4 GiB if large-address-aware | `virtual.c:5418-5436` | unaffected |
| The host's top | probed: one page at 2^63, 2^62, ... with `MAP_FIXED_NOREPLACE`, stopping at the first that maps; the limit is twice that, less 64 KiB | `get_host_addr_space_limit`, `virtual.c:3009-3030`, called at 3926 | 2^47 is refused, 2^46 (0x4000_0000_0000) maps, so **0x7fffffff0000**: shown, "trace:virtual:virtual_init host addr space limit: 0x7fffffff0000" (`d09b-p-wine32-trace`). Powers of two cannot see a ceiling at 0x7000_0000_0000 |
| The top Windows programs are told | `user_space_limit` = 0x7fffffff0000, a constant on 64-bit | `virtual.c:317-319`; `HighestUserAddress` at 4031 | 0x7ffffffeffff, 16 TiB too high |
| Where a top-down allocation starts | `min(user_space_limit, host_addr_space_limit)` | `map_view`, `virtual.c:2511-2512, 2559-2560` | 0x7fffffff0000 |
| What a failed try does | `try_map_free_area` steps on only for `EEXIST`; any other error ends the try at that free range | `virtual.c:1730-1760`; Wine 10: 1316-1337 | `ENOMEM` gives up the free range above the topmost view; Wine 11 then tries the next range down; Wine 10's `map_free_area` (1346-1392) has no next range when no view lies inside its range |
| 64-bit DLLs (ASLR) | `[0x6000_0000_0000, 0x7000_0000_0000)`, top down | wineserver, `server/mapping.c:275-302` | below the ceiling: unaffected. Wine on Linux puts them there too, so no Windows program under Wine sees a DLL at 0x7ffX today |
| Proton's own cap | `PROTON_LIMIT_ADDRESS_SPACE` (or two Steam game ids) caps `map_view`'s non-fixed allocations at **0x700000000000** | `virtual.c:2475-2495`; dwproton's `proton` script sets it for three app ids, lines 2431-2437 | exactly `SHARED_BASE`. GE-Proton11-7's `ntdll.so` (the gate's Proton volume) carries the same string; its source not read |
| `WINEPRELOADRESERVE` | one range Wine's allocator avoids and the preloader reserves | `virtual.c:3940-3951`, `alloc_free_area` 2320-2350 | Wine itself sets it afresh for every process it starts, to that process's own image range (`dlls/ntdll/unix/loader.c:650`), so a range set by hand reaches the first process only |

Wine's own source comments call the low limits "Windows limits, you cannot change them"
(`virtual.c:310`); none of them is above 4 GiB but the 64-bit top.

### 1.4 What fails, by row

All on develop e62618ece, x86-64 under KVM, ad hoc (no profile, no claim). Without `fs=server`,
because F-143 ends every Wine row with it first (`d08b-s4-wine`, `-wine-sync`, `-wine-socket` on
e29336d25: "memory allocation of 4096 bytes failed", btrfsd ends).

| Tag | Command | Verdict, and what the log says |
|---|---|---|
| `d09b-wine-present` | `test-wine` (`present`) | PASSED: wineboot, the 64-bit and the 32-bit `cmd` ("wine-gate: cmd32: Microsoft Windows 10.0.19043"), and notepad. No `try_map_free_area` line |
| `d09b-wine-user-nofs` | `test-wine --personality user` | FAILED: "Wine's 64-bit cmd answered and its 32-bit cmd in syswow64 did not print". wineboot and the 64-bit `cmd` exit 0 through 525 lines of "try_map_free_area mmap() error Cannot allocate memory, range 0x7fffffc20000-0x7ffffffec000" and the like; the 32-bit `cmd` exits 53, "failed to open C:\\windows\\syswow64\\cmd.exe: c0000135" |
| `d09b-p-wine32-trace` | the same, a probe (`gate.sh control`; its FIRED verdict matched an unrelated `c0000135` of wineusb and means nothing) with `+module,+loaddll,+process,+virtual` on the 32-bit `cmd` alone | **The cause, at prefix creation**: "00ec:err:environ:init_peb starting L"C:\\windows\\syswow64\\rundll32.exe" in experimental wow64 mode", then "try_map_free_area mmap() error Cannot allocate memory, range 0x7fffffc20000-0x7ffffffec000", "map_free_area couldn't map free area in range 0x100200000-0x7fffffff0000, size 0x3cc000", and "pid 56 ended by signal 11 at 0x318, pc 0x6fffff59d2b8": wineboot's `Wow64Install` dies, so `syswow64` is never filled, and the 32-bit `cmd` later finds no image (`c0000135`, `STATUS_DLL_NOT_FOUND`). The probe also prints "host addr space limit: 0x7fffffff0000" |
| `d09b-sync-user-nofs` | `test-wine-sync --personality user` (GE-Proton11-7) | **PASSED**: the 64-bit and 32-bit `syncbench` each exit 0 with fsync off and on ("sync: on 32: fsync traces 212"); the preloader's warning 20 times, nothing else of the ceiling (the row runs `WINEDEBUG=-all`, so Wine's `err` lines are not printed) |
| `d09b-p-sync-limit` | the same with `PROTON_LIMIT_ADDRESS_SPACE=1` in the script, a probe | the same: DID NOT FIRE (passed), the same figures within noise. It shows the setting harms nothing here, not that it is needed |

So the 32-bit half's cause is the ceiling meeting Wine 10's allocator at one moment, a WoW64
process's first 64-bit allocation above 4 GiB, made before any view lies above it (read: Wine 10's
`map_free_area` tries once when `find_view_inside_range` finds no view). Why Wine 11 does not
meet it is not read; that the 64-bit half survives in both is read (§1.3, the next range down).
**Not shown: an after**, since neither Wine 10 nor the kernel can be changed by configuration
(`WINEPRELOADRESERVE` does not reach the child, §1.3).

This corrects M5-LIFT §12's line ("test-wine's 32-bit half: Wine allocates top down from
0x7fffffff0000") and BACKLOG's row: both halves meet the ceiling, the 64-bit half without harm,
the 32-bit half fatally in Wine 10 only, and GE-Proton 11 passes both.

### 1.5 Programs that are not Wine

linuxd's own placement keeps an ordinary Linux program below the ceiling (its stack, `mmap`'s
base and its PIE base are fractions of `PROGRAM_TOP`), so only a program that names a high address
meets it: `test-sud`'s `nt` step did (0x7ff000000000, moved 16 TiB lower by `d08b/debts`,
landed 5db661c9f). Sanitizers with fixed layouts (MSan's and TSan's high application ranges)
would meet it too: from memory, not checked. Linux answers the same `ENOMEM` only past its task
size, so the difference is 16 TiB of address space, stated nowhere a program reads (auxv carries
no `TASK_SIZE`).

### 1.6 An observation outside this design

Reading for option (b) (§2.2): under `present` the program window reaches `USER_VIRT_END`
(`space.rs:871`, `PROGRAM_TOP` = `USER_VIRT_END` at 792), `ferrix_vma`'s window takes its `high`
as given (`src/lib/kernel/vma/src/lib.rs:628`), and the system call stub's way out pops the
program's `rcx` into `sysretq` without a test (`arch/x86_64/syscall.rs:294-320`). Linux keeps the
top page of the 47-bit half unmapped so that a `SYSCALL` in the last bytes cannot hand `SYSRET`
the non-canonical 0x8000_0000_0000, which raises `#GP` in ring 0 on Intel (from memory: Linux's
`TASK_SIZE_MAX` comment). I did not find what keeps a `present` program off the last page, nor did
I run anything that would. **Read, not shown**; for the consultant and the owner of
`user/space.rs`. Option (b) needs the answer before it can give programs the top (§2.2), and
restricted mode does not have the question today (§1.2's fourth point).

## 2. Options

Effort is in the fleet's points, a guess (K1 and K11 were priced 25 and 15). "Rings" are
`certification-item.json`'s: `user/**`, `arch/**`, `mm/**`, `object/**` and `trap.rs` are core;
`syscall/native.rs`, `syscall/native/region.rs`, `syscall/region_check.rs` and `linuxd_start.rs` are
item; the Linux personality is load; linuxd and Wine are in no ring.

### 2.1 (a) Raise the ceiling, or make it per process or per partition

**What it would mean.** A ceiling above 0x7000_0000_0000 for some process needs linuxd's region
somewhere else in that process's normal root: the one user half has room for both only if they
are disjoint (§1.2's second point). So (a) is never "raise" alone: it is (b) or (e) with a base that
varies. Per process is impossible, since one region and one linuxd image serve every process of a
partition (K11 §1, linuxd linked at one base). Per partition means `Region` carries its base, and
`route`, the context check, the copy window, the fault landing and the sweep read it.

**Changes.** Every site of §1.1 reads a per-region value; `REGION_CREATE` takes a base; linuxd is
built position-independent or once per base; K11 §3's fixed slots become a per-region range.

**Certification.** Core (space.rs, both arch `restricted.rs`, trap.rs, mm/check.rs), item
(region.rs, native.rs's `REGION_CREATE`), requirements L.user.180-182, L.x86_64.260-268,
L.aarch64.70-72, H.OBJ.26 restated. **Contradicts ledger 5806 Q1 ("fixed") and I8.** A value read
at run time where a constant was reviewed, in the core's hottest checks.

**Effort** 25-35. **Risk** high: a missed site routes a program pointer into the region. **Cost to
`present`, `fast`:** `present` builds the mechanism (K1 §3: "built in every profile with a boot
check") and pays a load for a compare; `fast` the same as `max`.

**Verdict:** rejected. It buys nothing (b) does not, at more risk, against a ruling.

### 2.2 (b) Move the region into a hole lower in the space

**What.** Keep one constant and one shape, but put the region's 32 root slots below the top, so
that a program owns `[MMAP_MIN_ADDR, 2^47 - page)` less a 16 TiB hole, as on Linux but for the
hole. Criteria for where: not the top (Wine's reservation and top-down start, the stack and
`mmap`'s base as Linux has them); not `[0x6000_0000_0000, 0x7000_0000_0000)` (Wine's DLLs); not
Linux's `ELF_ET_DYN_BASE` at two thirds (0x5555_5555_4000, from memory); not the low 4 GiB; not
ASan's shadow (below about 0x1000_8000_0000, from memory). One candidate is slots 96 to 127,
`[0x3000_0000_0000, 0x4000_0000_0000)`: Wine's host probe then maps its page at
0x4000_0000_0000, just above the hole, and finds the true top. The choice is the review's.

**Changes, by file.**

* `native-abi/src/restricted.rs`: `SHARED_BASE` and a `SHARED_END`; the const assert of 5806 I8
  becomes "16 TiB, 32 whole root slots, below the PIE base and above the interpreter's".
* `user/space.rs`: `PROGRAM_TOP` = `USER_VIRT_END` less one page (Linux's guard, §1.6) under lift;
  `FIRST_SHARED_SLOT`/`END_SHARED_SLOT` from the new pair; `ferrix_vma` gains a reserved span (a
  hole no `mmap` places in and every fixed request into is refused) in place of a lowered ceiling;
  `set_ceiling`, `bind_region` and `route` compare against a range; `keep_top` and `sync_top` are
  unchanged in kind (the restricted slots are 0-95 and 128-255).
* Both `arch/*/restricted.rs`: `in_window` is "a user address, not in the hole, below the guard
  page"; `rsp`'s rule likewise; `SYSRET`'s argument becomes the guard page's, stated and checked.
* `trap.rs:915`, `mm/check.rs` (the sweep by slot range), `syscall/native/region.rs:318, 557`
  (the copy window's bounds), `linuxd_start.rs`, linuxd's image base, arena and boot page.
* `RESTRICTED-EXIT.md`'s window uses slot 255 (`END_SHARED_SLOT`, space.rs 799-803): it moves to
  the region's last slot. Off in every profile, so this is code and its controls only.
* The Linux personality: `user_end`, `pie_base`, `interp_base` and the stack top follow
  `PROGRAM_TOP`; the `ENOMEM` of memory.rs:152-160 becomes "a fixed request into the hole". What
  `/proc/<pid>/maps` shows for the hole (nothing, as now for the region) and what
  `MAP_FIXED_NOREPLACE` answers there (`EEXIST`, so that Wine treats it as a native mapping and steps
  past it, against `ENOMEM`, so that Wine gives up that range) is a decision for the design review:
  `EEXIST` lets Wine 10 walk 16 TiB 64 KiB at a time (memory.rs's own comment), `ENOMEM` loses the
  range above the topmost view in each try, as today but 48 TiB lower.
* `restricted-check`'s cases that name `SHARED_BASE` (`cases.rs:418`, `arch/x86_64.rs:512, 527`,
  `arch/aarch64.rs:241`) and `region_check.rs:57, 290`: a case at each edge of the hole, and one at
  the last user page.
* Documents: K11 §2.1, §3, §7; K1 §2.5, §4; MICROKERNEL.md §2.2; M5-LIFT's layout.

**Certification.** A moved boundary in the core: a design review before code (AGENTS.md), then the
code review. Rings: core and item as listed. Requirements restated, not new: L.user.180, .181
(the sweep by range), .182 (`route`), L.x86_64.260-261 and L.aarch64.70 (`rip`/`pc`, `rsp`/`sp`),
K1's `SYSRET` sentence as a requirement of its own with a check (the last page refused, and a
`SYSCALL` in the last bytes below it returns canonically), H.OBJ.26 unchanged. K11 §8's controls
(a) to (e) and K1 §10's context controls fired again on both architectures; coverage carried
(`carry-coverage.py`, `gen-coverage-justification.py --check`); every user-kernel row of FLIP.md's
table re-run, since every lifted program's layout moves. **Ledger 5806 I8's const assert is
replaced, which needs the consultant's word; Q1's "fixed" is kept.** No finding closes; none opens
unless §1.6 is one.

**Effort** 15-20 (code 8-10, checks and controls 4-6, documents and review rounds 3-4). **Risk**
moderate: the structure is kept and the sweep catches a slot of the region in a restricted root,
but every "at or above `SHARED_BASE`" in the tree becomes "in the hole", and one missed is a program
address routed to linuxd; a `git grep` for `SHARED_BASE` finds 49 sites in Rust today. **Cost to
`present`:** none in behaviour (its programs keep the whole half and never bind a region), its
boot check's cases change. **To `fast`:** as `max`. `route` is two compares where it was one.

**What it gives Wine.** The probe finds the true top; the preloader's reservation and Wine's
top-down start succeed; `HighestUserAddress` is true except for the hole, which Wine believes free.
A Windows program then meets the hole only if it places something at 48-64 TiB by name, where
today it meets the ceiling for anything at 112-128 TiB, which is where Windows itself puts
top-down allocations and system DLLs.

### 2.3 (c) Accommodate on Wine's side

Wine and Proton are ours to configure; the game's files are never touched. Three ways:

* **(c1) `PROTON_LIMIT_ADDRESS_SPACE=1`.** Both Protons we run carry it (§1.3). It caps Wine's own
  non-fixed allocations at 0x700000000000, so a top-down allocation starts below the region instead
  of failing into it. Configuration only: the launcher's environment on a user kernel, and the
  Proton rows' scripts. It does not change the probe, `HighestUserAddress`, the preloader's warning
  or a program's fixed request above the ceiling, and it reaches Debian's Wine 10 not at all. It is
  a Proton hack that has been reverted once upstream (b256c6e6, "Revert \"ntdll: HACK: Add
  PROTON_LIMIT_ADDRESS_SPACE environment variable.\"", 2026-03-17) and is back in a later form in
  dwproton-11.0-14: a dependency to watch at each Proton bump. **Effort** 1-2. **Risk** low.
  **Certification:** none in the item; a stated assumption of use for Windows programs under a user
  kernel.
* **(c2) A Wine patch** to `get_host_addr_space_limit` that finds the true top (a binary search
  below the first power of two that maps), so that `user_space_limit` and `HighestUserAddress`
  follow it, and the region is recorded as a reserved view so that `VirtualQuery` reports it
  occupied. Wine 10 and 11 both; plausibly upstreamable as "probe the real limit", not asked.
  A carried patch, as the box's `gc-suspend` ntdll is (ledger 5432). **Effort** 3-5, plus one
  rebase a Wine release. **Risk** low to moderate (an allocator change in Wine). **Certification:**
  none in the item. Whether a carried patch to Wine is "configuring" Wine is the customer's call.
* **(c3) `WINEPRELOADRESERVE=700000000000-7fffffff0000`.** Would keep Wine 10's and 11's
  allocators off the region, but Wine overwrites it for every child process (§1.3), and wineboot's
  WoW64 child is the one that dies. Rejected.

### 2.4 (d) A larger user half, the region above 2^47

Put the region above the 47-bit line and give programs exactly Linux's default window:

* **x86-64: LA57** (five-level paging). The kernel's paging, its root slot arithmetic
  (`ROOT_SLOT_SHIFT` 39), KASLR's layout and every space change; programs keep a 47-bit default
  window unless they ask above it. Whether the N150 has LA57 is not known to me (the box was not
  touched); nazuna's processor, the gate's KVM host, reports `la57: false`
  (`docs/hotpaths/results/ipc-round-trip/55af03d68d77/20261029T143812Z-2fb731f10281-9bafd33b.json:92`),
  so no gate could run it. **Effort** 40 or more; **risk** high; **certification:** the core's paging
  whole. Rejected for this goal.
* **AArch64: TTBR0 at 48 bits** (`T0SZ` 16), available on every ARMv8 core: the region at
  `[2^47, 2^47 + 16 TiB)` and programs keeping 128 TiB, as today on x86-64 Linux. Much smaller than
  LA57, but Endfield runs on x86-64, so it serves `max`'s claim architecture and not this goal. Noted
  for the AArch64 owner.

### 2.5 (e) Two views of the top 16 TiB

Let the restricted root map the program's pages in slots 224 to 255 as well, while the normal root
keeps the region there: the program has the whole half in restricted mode, and linuxd still sees
its region at the same addresses in normal mode. The kernel's changes are small (the ceiling,
the sweep by frames instead of slots, L.user.180's slot set), but **linuxd can no longer copy to or
from a program address at or above 0x7000_0000_0000 in place**: the same address is its own
memory. Every Linux call whose pointer lands there needs `SPACE_READ`/`SPACE_WRITE` by handle
(K2), and a missed check in linuxd's copy routine writes linuxd's own region with a program's
bytes: a confused deputy the address alone used to make impossible. Wine's heaps would live
exactly there, so the slow path would be the game's file reads. **Effort** 10-15; **risk** high;
**certification:** L.user.180 and .181 weakened from a structural property to a content property.
Rejected.

### 2.6 Also considered

* **The region in the kernel half**, user-accessible pages above the canonical hole: the hardware
  allows it on x86-64, but it breaks the core's "user address" everywhere and is impossible on
  AArch64, whose TTBR1 is shared by every process. Rejected.
* **`EEXIST` instead of `ENOMEM` above the ceiling**, so Wine treats the region as mapped: Wine 10
  steps 64 KiB at a time through 16 TiB (fa0ead524's comment), Wine 11 doubles its step to 1 GiB
  but walks again at each allocation. Rejected, as fa0ead524 did.

### 2.7 F-139, and why it does not stand in the way

F-139 (open, Moderate): under a user kernel a seccomp-filtered process's native-range calls are not
shown to its filter. Wine makes no native-range call; Proton's and Steam's filtered helpers
(Chromium's sandboxed processes in `steamwebhelper`, the runtime's `bwrap` containers) are Linux
programs that make none either, so the gap is never exercised on Endfield's path, and every Linux
call they make still exits to linuxd and its filter. A Windows program's direct system calls under
Syscall User Dispatch exit since 5db661c9f (`ENTER_ALL_CALLS_EXIT`), so Wine's handler gets them.
F-139 stays a defect of `max`'s configuration for the claim, not a blocker for the game.
**Sequencing:** its remedy (`ENTER_ANSWER_CALL`, d08b's proposal, or another) changes K1's
interface, and so would (b). If both are taken, one K1 design review should hold both, so that the
context check and the entry options are reviewed once.

## 3. Recommendation, and the first three steps

**Keep the ceiling; configure Proton below it; measure the game before touching the core.** The
ceiling is a reviewed structural property that the measured Proton rows live with; moving it costs
15-20 points in the core and a re-run of every user-kernel row for a need not yet shown. If step 1
finds the game, its launcher or its middleware needing the top 16 TiB, take (b) as §2.2 has it,
with the consultant's design review first, and (c2) is then unnecessary.

Each step's rows are a control that fails before and passes after; none is run here.

**Step 1: the census (1-2 points, measuring only).** What does Endfield's process tree map, or ask
for, at or above 0x7000_0000_0000 when nothing stops it? On `present` (or on Linux, where the
layout is the same) with `WINEDEBUG=+virtual` on the game's processes, count Wine's views at or
above the ceiling outside Wine's own reservation `[0x7ffffe000000, 0x7fffffff0000)`, and every
fixed request there. One reading exists: two maps of the launcher (Gryphlink's `Games.exe` and
`QtWebEngineProcess.exe`) under Proton on Linux
(`~/.local/share/ferrix/endfield-game/runs/linux-video-rip/rip.txt.maps.3510610`, `.3512040`)
hold, above 0x7000_0000_0000, Wine's reservation, native libraries and native anonymous memory
(3.3 GiB, placed by Linux's `mmap` base, which linuxd puts below the ceiling) and nothing of the
Windows side that I could tell apart; `maps` cannot tell Wine's views from native memory, so this
is a hint, not the census. The game itself has no such capture. **Rows:** a judge on the Proton
rows that fails when a Windows-side view lies above the ceiling. Control: a test program that
`VirtualAlloc`s at 0x7ff000000000 on `present` makes the judge fail (before), and the same row
without it passes (after). On the box, it is the product owner's to authorize (AGENTS.md, hardware).

**Step 2: Proton configured for a user kernel (1-2 points).** Where the kernel is built
`personality=user`, the Proton rows (`test-wine-sync`, `test-wine-socket`, `test-dxvk`) and the
launcher's scripts export `PROTON_LIMIT_ADDRESS_SPACE=1`, and the rows run with Wine's `err`
channel on for `virtual` and require no "try_map_free_area mmap() error" line. **Before:** on
develop under `--personality user` the judge fails (Wine 11's `try_map_free_area` prints the same
`ERR` as Wine 10's, read at `virtual.c:1741-1745`; not yet shown with Proton, since its rows run
`WINEDEBUG=-all`). **After:** passes. Control: the setting dropped from one row's script, the
judge fires. A sentence in the Linux ABI's stated differences under a user kernel (where the
consultant places it: `LINUX-ABI-SEPARATION.md` or the safety manual's assumptions) that programs'
addresses end at 0x7000_0000_0000 and a fixed request above answers `ENOMEM`, with a check that it
does (a requirement change: the consultant's review).

**Step 3: `test-wine`'s 32-bit half under a user kernel (1-3 points, after the customer's choice
of §5's second decision).** Either the row's Wine becomes Proton's (`fetch-wine.sh` to Proton's
volume, as `test-wine-sync` has it), or (c2)'s patch is carried in Debian's Wine 10. **Before:**
`d09b-wine-user-nofs` FAILED, "no 32-bit cmd", the cause in `d09b-p-wine32-trace`. **After:** the
same command PASSES, and `present`'s `d09b-wine-present` still does. If instead the customer
states the half as an expected difference of Wine 10 on a user kernel, the row must not pass by
skipping it: it says so by name, with the cause, as FLIP.md's §12 rows do.

**If step 1 calls for (b),** its first three steps instead: (b1) the guard page on the program's
last page under every personality, with the `SYSRET` check of §2.2 (a `SYSCALL` in the last bytes
below the guard returns, and a request for the last page is refused: before, a program maps
0x7fff_ffff_f000 on `present` if §1.6 holds; after, refused), since (b) cannot give programs the
top without it; (b2) the hole in `ferrix_vma` and `route`, with `restricted-check`'s edge cases and
K11 §8's controls (a)-(e) fired on both architectures; (b3) linuxd and the personality's layout
moved, `test-wine --personality user` PASSED where `d09b-wine-user-nofs` FAILED, and FLIP.md's
user-kernel table re-run.

## 4. What stays out of reach after the ceiling

Endfield under `max` on the N150 needs every line below. Each is what the tree or a row says today,
and what it would need; none is this design's.

| Obstacle | Where it stands | What it needs |
|---|---|---|
| **btrfsd's memory under `fs=server`** (F-143, open, Moderate) | ends every Wine row before Wine meets the ceiling (`d08b-s4-wine*`, `d08b-s4-dxvk`) | its own fix (BACKLOG 7166 P.3, 6933 BF.3): pages evicted after a commit or the job's OOM exemption, the infallible allocations gone; d09a is in btrfsd now and owns the next step |
| **`kernel_memory=retyped`** | d09a's runs (theirs, in progress, read in their notes): `test-n150 --kernel-profile max` fails with btrfsd's channel replies "NoMemory" and passes with `--set kernel_memory=heap` (`d09a-p3-n150max-heap` PASSED) | a game's job promised several GiB under K16's reservations, and the promise's size settled; FLIP.md's F.8 rows |
| **The Intel GPU under a user kernel** | **the driver cannot start**: `d09b-intel-uapi-user` FAILED (this session, `test-intel-uapi --personality user`, the fake back end): "[26] intel: no chardev control (Unsupported)" at each of four starts, then "quarantined after 3 restarts", and "no line showed the render node published". The chardev calls are retired under a user kernel (MICROKERNEL.md §2.4, §3 *Retired calls*); `nvrm` is re-planned to serve `/dev` through linuxd over a channel, the Intel driver is not | the Intel driver re-planned as `nvrm` is: its render node served by linuxd's `/dev` service (linuxd installs `interfaces::chardev`, `linuxd/src/main.rs:265`), its dmabufs and sync files as linuxd objects; then `test-intel-uapi --personality user` as its row |
| **The GPU under `max`'s boot options** | `ferrix.intelgpu` starts the driver (INTEL-GPU.md K3 (b)) and is not in `max.toml`'s `boot_options`, so a `max` image above level `none` refuses it; `ferrix.vtd=on` is permitted, and K2's translated domain (the RMRR identity-mapped) is what lets a client reach the GPU (INTEL-GPU.md, "Under K2") | the customer's word on the GPU in `max`, and its isolation argument as evidence (D1-D9 of INTEL-GPU.md's driver findings are open) |
| **The display stack** | `test-yserver` and `test-xwindow` PASSED under a user kernel (FLIP.md); `test-compositor` FAILS (the driver's second restart never comes); `test-dxvk` without `fs=server` presents its triangle and then fails "Wine never saw the new size" (`d08b-s4c-dxvk-nofs`, not traced) | each traced to a cause, as M5-LIFT §12 does for the rest |
| **`schedule=windows`** | K9 §2: a major frame of fixed windows per processor, each one partition's, idle when its partition has nothing; a sleep lock held across a window's end keeps its waiters to the next window (BACKLOG 682) | a frame sized for a 60 Hz game, with the GPU driver's job, linuxd's partition (game, yserver, hyprix) and btrfsd placed in it; a frame-time row (`test-frames` or the game rig) under `windows`, which no row runs today |
| **Steam's sandbox** | `test-bwrap` PASSED under a user kernel; `test-steam-bootstrap` fails on the hybrid and the lift alike (`steam.sh` exits 0 with no client); F-139 (§2.7) | the bootstrap's own cause, before any user-kernel question |
| **lode** | nothing starts it under a user kernel: no `drivers.slice`, no processor service token for init (BACKLOG, d08b) | BOOT-AUTHORITY §3's row and its design; not on the game's path, but `max`'s logging rows fail without it |
| **The claim** | `max`'s `claim_architectures` is AArch64; x86-64 `max` is a development build (max.toml's head, e62618ece) | the customer's decision if Endfield on the N150 is ever to count as `max`'s evidence |

## 5. Decisions only the customer can make

1. **Whether `max` must give Windows programs the top 16 TiB** (a Windows-faithful address
   space), which is (b) in the core, or whether the stated difference with (c1) suffices until a
   program is shown to need it (this design's recommendation).
2. **`test-wine`'s 32-bit half under a user kernel:** Proton's Wine in the row, a carried patch to
   Debian's Wine 10, or the half stated as an expected difference.
3. **Whether a carried patch to Wine (c2) counts as configuring Wine**, which the brief allows, or
   as modifying it.
4. **Whether Endfield on the N150 under `max` is a development target only**, as max.toml makes it,
   or a claim to be extended to x86-64.
5. **Who owns** the Intel driver's re-plan for a user kernel, and whether the GPU belongs in `max`.

## 6. Not checked

* Why Wine 11's allocator survives the WoW64 start that Wine 10's does not (read only as far as
  §1.4 says); GE-Proton11-7's source (its `ntdll.so` was only searched for the string).
* Endfield's own address use (step 1); whether its anti-cheat or middleware names high addresses.
* Debian 13's patches to Wine 10, and whether Debian's `wine64` runs the preloader (no preloader
  line in `test-wine`'s logs).
* §1.6 beyond reading: no program was run on the last page.
* LA57 on the N150; the box was not touched.
* Option (b)'s slot choice against every sanitizer's and runtime's fixed layout (from memory only).
* AArch64: no Wine row runs there, and none was run.

## Where it stands

* 2026-12-09: written by d09b on develop e62618ece. Rows run for it (this document's evidence, ad
  hoc, no profile): `d09b-wine-present` PASSED, `d09b-wine-user-nofs` FAILED, `d09b-sync-user-nofs`
  PASSED, `d09b-intel-uapi-user` FAILED (§4); probes `d09b-p-wine32-trace`, `d09b-p-sync-limit`. Not
  reviewed; nothing built; nothing reserved. Waits on the customer's decisions of §5.
