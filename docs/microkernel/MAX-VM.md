# Max virtual memory callers and regression tests

Measured on `codex/max-dedup` at `ca8a8979e`, 2026-12-21. The smallest
split tested removes **165 product lines** from the AArch64 max kernel
count. The [Cut 3](TINY-KERNEL.md) estimate assumes a different mapping
interface. The later [placed-space prototype](#placed-space-prototype-2026-12-21)
includes the earlier extraction and measures the full cost of the split.

## Who calls what

The max profile builds the Linux personality into linuxd. Its lifted code
uses the hybrid shape even when ring 0 uses micro (see
`src/kernel/build.rs`). A call through linuxd can use a second copy of the
same Rust source. The table follows source calls in the kernel and linuxd
dep-info, with selected symbols checked in the AArch64 development ELFs.
Inlining makes missing symbols inconclusive.

Paths in the second column start at `src/kernel/extensions/personality/linux/src/`
and those in the third at `src/kernel/src/`.

| Operation | Linux callers | Ring 0 dependencies |
|---|---|---|
| Placement and protection | `syscall/memory.rs` chooses placement and protection. `syscall/process.rs` grows the break. | `syscall/native.rs` implements space map, allocate, protect, read, write and unmap plus VMO map. `first_image.rs` builds anonymous mappings and protects them. `linuxd_start.rs` maps server objects. |
| Clone and copy-on-write | `syscall/process.rs` forks the address space. | `syscall/native.rs::space_clone` reaches `object/space.rs::SpaceRef::clone_space`, charges the job and calls `AddressSpace::fork`. This protects copied pages and forks VMOs and private shadows. |
| File mappings | `syscall/{memory,load,shm}.rs` map files. The loader fills a page alone. Memory, shared memory and `fs/procfs/render.rs` look up backing objects. | `user/space.rs` resolves faults, consults the pager, fills pages and copies private shadows. Native pager writeback and clean decommit in `syscall/native.rs` still use VMOs. |
| Remap and advice | `syscall/memory.rs` calls `remap` and `advise`. | Direct calls found in core were boot checks. Remap also updates backing, counts and rollback state. Discard must preserve held pages. |
| Executable helper pages | `syscall/sigpage.rs` and `syscall/vdso.rs` map and replace shared code. `syscall/exec.rs` checks `raises_refused`. | Keep native execute rights, sealing and grant checks. `object/grant_check.rs` reads `tainted` in ring-0 personality builds. |
| Unmap and reclamation | Linux unmap, remap and process exit release mappings. | Native unmap and `oom.rs` also need retirement. Follow `take_down`, `give_back`, `forget_in`, `unmap_range` and shootdowns in `user/space.rs`. `user/vmo.rs` tracks holds, pins, dirty state and clean extraction. Cache and RSS accounting span these paths. |

Do not count lift-only fault-around and write-ahead work a second time.
Check architecture callers separately, including `arch/x86_64/mce.rs`
for frame lookup.

### Compile-time control

In a separate AArch64 max checkout, hiding just the four public methods
below from micro produced 54 missing-method diagnostics in the core crate.
These are call sites seen before compilation stopped. Later crates can
have additional callers. Boot checks stayed enabled.

| Method | Native | Boot checks under `user/` (call sites) |
|---|---:|---|
| `fork` | 1 | anon_merge_check (1), check (5), dirty_check (1), rehome_check (4), rss_check (1) |
| `map_file` | 0 | check (1), dirty_check (1), edge_check (2), rehome_cache_check (3), rehome_check (18) |
| `remap` | 0 | anon_merge_check (1), edge_check (8), rehome_check (6) |
| `advise` | 0 | rss_check (1) |

### Paired build

In a fresh copy of the same revision, move these methods into a child
module compiled under `#[cfg(not(ferrix_shape = "micro"))]` only.

* `Layout::map_anywhere_beside`
* `AddressSpace::{raises_refused, fill_file_page_alone, tainted, mapped_file}`
* `AddressSpace::{map_code_page, shared_code_at, map_shared_code, map_shared_code_near, replace_shared_code}`

Build `ferrix-kernel` before and after with max flags, checks on, the
development profile, `CARGO_INCREMENTAL=0` and `aarch64-unknown-none-softfloat`.
Count distinct Rust paths from the three kernel crates' dep-info, excluding
blank and line-comment lines. Separate check files as in
[MAX-REDUCTION](MAX-REDUCTION.md). The child module falls outside the
micro file set. A cfg on an individual function in a retained file would
still count its source.

| AArch64 max | Kernel B | Checks | Kernel ELF text bytes |
|---|---:|---:|---:|
| Original | 62,318 | 21,166 | 2,128,396 |
| Trial | 62,153 | 21,166 | 2,126,060 |

This is a 0.26% reduction in B. Compiler layout can also affect text size.
The trial passed `cargo check` for x86_64 max and AArch64 present. Only
the original kernel ran the guest below. No release or proof result is
implied.

### What would a larger change buy?

Of the 7,491 lines in space, VMO, cache and RSS, the remap region
(`user/space.rs` lines 4429–4928) contains 340 product lines, advice
(6140–6439) 201 and file mapping (5813–5920) 95. Even removing those
three entire ranges would yield only 636 lines before replacement code.
They include shared helpers and checks depend on their behavior.

For a larger cut, first design how linuxd would supply placement and
backing decisions to a bounded kernel operation. Trace native clone and
pager users through that design. Keep authority, quota, page-table edits,
pin lifetime and shootdown completion in ring 0. Require design review,
native clone and quota refusal checks, and races between faults, unmap,
reclaim and remote CPU access before counting any further savings.

## Run the regression tests

Install the matching Rust musl targets and the usual Ferrix boot tools.
Run each command from the workspace root.

```text
cargo xtask test-vm-max --arch x86_64 --kernel-profile max --memory 1024 --accel tcg
cargo xtask test-vm-max --arch aarch64 --kernel-profile max --memory 1024 --accel tcg
```

The [guest](../../tools/common/check/vm-max.rs) runs through linuxd.
It checks private anonymous and private file isolation across fork,
shared visibility, page-selective discard and file refault, a refused
copy into read-only memory and successful retry, overlapping move
rejection, fixed replacement with zero-filled growth, retirement of
the old address and unmapping. The runner requires ordered markers and
clean guest and linuxd exits.

Both development boots passed locally. The x86_64 QEMU build reported
missing VT-d trace support, so that run cannot account for DMA faults.
The guest checks observable Linux behavior. It does not force concurrent
shootdowns, allocation failures or native handle operations.

## Placed-space prototype, 2026-12-21

The baseline for this comparison is `01f68643e` with the added tests.
The experiment on `codex/placed-vm-trial` covers restricted Linux
processes. They already use `SPACE_WINDOW` and `SPACE_PLACE`. The prototype
makes successful window conversion a prerequisite for binding a process.
It keeps native and shared-region mappings on their existing paths.

### Regressions covered before the split

* In `user/rehome_cache_check.rs`, map a clean cached page twice. After
  reclaim selects it and before it takes it, replace one view with private
  memory and write a sentinel. Require one page stolen, no stale leaf in
  the other view, the sentinel still present without a fault and the
  correct byte on refault. This uses the real reclaim hook to fix the
  interleaving. The boot line now reports 14 page-cache cases.
* The Linux guest races `MADV_DONTNEED` against `pread` into the same page
  in two threads for 64 barrier-synchronized rounds. Check both legal
  outcomes, adjacent sentinels, and zero after the final discard. This
  allows either syscall to win. It cannot force a particular CPU schedule.
* In `lift/core/calls_check.rs`, use native handles to clone three private
  pages. Write through each side, check inherited read-only protection,
  unmap the first source page, close the source and verify the clone.
  Require `NOT_SUPPORTED` for cloning the placed window and close both
  handles for that never-started process. Linux fork alone exercises a
  different implementation.

### Prototype boundary

The [window implementation](../../src/kernel/src/user/space/placed.rs)
groups window state and keeps VMO references until after table teardown.
Ring 0 still checks rights and bounds, commits frames, edits leaves and
completes shootdowns. The [Linux policy module](../../src/kernel/src/user/space/linux_policy.rs)
holds layout, helper-page placement, backing lookup and shadow fault
methods. The extracted method bodies match the original source.

In linuxd, `sys::process_new` used to log a window refusal and continue.
It now returns an error while the handles are owned. Only success produces
the non-owning `PlacedSpace` used by the root binding, process record, fill,
place and unmap paths. The token records successful conversion. It grants
no rights and says nothing about whether a handle is still live.

A temporary AArch64 control passed a process handle to `SPACE_WINDOW`
on the first program launch. It observed `WrongType`, then `BadHandle`
for both handles after automatic cleanup. The failed launch returned
the stack's task reference, left the root unbound and the bound-process
field zero. The test retried normally and completed the guest. The
injection and retry are absent from the prototype.

### Paired AArch64 max measurements

Both sides use the same max flags with checks on. The development pair
uses the two `test-vm-max` builds. The release pair builds the kernel
alone in one fresh copy, first from the baseline and then with only the
kernel split and manifest applied. Use the three kernel dep-info files
and nonzero library debug lines as in [the reduction report](MAX-REDUCTION.md).
ELF text is from `llvm-size`. Compare within rows of the same build kind.

| Build | Kernel B | Checks | Libraries | Total A | Text bytes |
|---|---:|---:|---:|---:|---:|
| Development baseline | 62,318 | 21,246 | 29,424 | 91,742 | 2,210,568 |
| Development prototype | 62,065 | 21,246 | 29,424 | 91,489 | 2,211,060 |
| Release baseline | 62,318 | 21,246 | 28,355 | 90,673 | 2,023,749 |
| Release prototype | 62,065 | 21,246 | 28,355 | 90,420 | 2,024,113 |

The 253-line drop in B includes 95 lines behind the existing lift-only
guard on `fault_around` and `write_ahead`. The other moved pieces cover
168 lines. The net cost of the new structure in retained files is 10
lines. That leaves **158 lines** after discounting the lift-only block,
about 0.25% of kernel B. This is a source inventory. Dead-code elimination
may already have removed more of these functions from the image.

AArch64 max passed before and after the split. x86_64 max passed with
the split, with the same DMA tracing limitation as above. These are local
TCG development boots. The release
kernel text grew by 364 bytes. The paired release builds were not booted.
The hybrid AArch64 present profile passed a compile check. The local
coverage carry dropped no anchors and the traceability check passed.
Its recorded image is still `e9db64e13417`, so it establishes no new
coverage for this prototype.

### Remaining design work

The native ABI still permits clone, read, write, allocation and protection
on ordinary spaces. A placed window refuses several of these operations.
The linuxd arena still needs lazy commitment above `SHARED_BASE`.
A full Cut 3 would have to provide equivalent native semantics, design a
bounded shared-region fault path, and cover measured execution, quota
refusal, pin lifetime and retirement on both architectures. Nothing here
establishes the historical 6,618-line estimate or completes formal proof.
