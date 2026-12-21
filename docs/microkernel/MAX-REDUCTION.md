# AArch64 max kernel reduction, 2026-12-21

This pass revisits [TINY-KERNEL](TINY-KERNEL.md) on develop at `c65acf92f`. The branch implements the shared code below. The filesystem experiment and other structural proposals are separate from that patch.

## What changed

* Address placement and device mapping share the existing range validator and a single insertion path (57 product lines saved). The caller validates the physical memory and takes the hold. The helper owns the keeper before locking the space. On error the guard drops first. The mapping ID still advances after successful placement and before reservation.
* Both VMO holds prepare the page span and frame list before locking. Both extraction modes skip held pages and resume at the first eligible page without room in the output. Reclaim also skips dirty and awaiting-clean pages. Only ordinary removal clears state (22 lines saved).
* The VMO lookup without returned rights delegates to the lookup that returns them. It keeps invalid handle, type and rights checks in that order (7 lines saved).
* The scheduler shares AVL insertion and removal. Virtual deadlines still wrap. Window scheduling compares the entire word and then the ID (29 lines saved). Both specializations are present in the release image. The test that orders 0, repeated 5, the high bit and the maximum word failed when both comparisons were changed to wrapping in a scratch build.

## Measurements

Local Windows builds used Rust 1.99.1 and the max profile flags, with checks on. The three kernel crates' dep-info supplies Count B after check files are separated. Count A adds whole local library files named by nonzero debug line entries. These are local observations using the counting rules in §1, outside the reference gate. No budget baseline was changed.

| Build | Kernel B | Libraries | Total A | Check lines separate |
|---|---:|---:|---:|---:|
| Original release | 65,342 | 29,989 | 95,331 | 21,416 |
| Refactored release | 65,256 | 29,960 | 95,216 | 21,416 |
| Refactored development, opt-level 1 | 65,256 | 35,836 | 101,092 | 21,416 |
| Development experiment without direct VFS dependencies | 65,166 | 30,971 | 96,137 | 21,416 |

The release file set stayed constant. The 115-line saving reduced llvm-size's text figure from 2,154,521 to 2,154,365 bytes. The 36,000-line target uses opt-level 1. File counts include inactive branches and data. A proof inventory must also account for checks in the image, assembly, board support and toolchain code.

## Structural work in priority order

### 1. Separate IOMMU backends at build time

This is the strongest candidate for reducing executable behavior. In `src/kernel/src/iommu.rs`, `units` (162) and `bring_up` (2091) select multiple families from firmware. The AArch64 release ELF contains symbols for VT-d, AMD-Vi and RISC-V, including AMD-Vi enablement. This goes beyond unused source in a file.

| Candidate source on AArch64 | Product lines inspected |
|---|---:|
| vtd.rs, amdvi.rs, ivrs.rs, riscv.rs | 2,625 |
| remapping.rs | 500 |
| Paging VT-d and AMD-Vi files | 925 |
| ACPI DMAR and IVRS parsers | 733 |
| Total under consideration | 4,783 |

Start with the 2,625 lines of backend files. Keep shared domain, pin, unwind and fault handling, and select the supported backend in one place. Audit every caller of remapping and the firmware parsers before counting those savings. Preserve SMMUv3 and existing device-tree behavior. Today even an unprogrammed unit's registers are kept out of driver apertures. Reject an unsupported topology safely before handing out DMA or MMIO. Silently treating an unknown unit as absent would change isolation. Test mixed and malformed firmware, missing translation, driver refusals and fault reporting. Require absence of excluded symbols and dep-info plus positive tests on the architectures that retain each backend. The gross inventory excludes new guards and glue.

### 2. Remove the VFS dependency from the micro build

A throwaway opt-level 1 build changed `user/space.rs` to use `ferrix_errno::Errno` directly, excluded `syscall::program` under the micro shape and removed the core and item manifests' direct VFS dependency in that copy. The program reader uses OpenFile and its init consumer is already hybrid-only. The build succeeded. It dropped 11 VFS source files (4,865 lines) and 90 net kernel lines. The check count stayed constant. The experiment increased llvm-size text by 2,464 bytes. It establishes a dependency reduction only.

For production, retain the dependencies for hybrid builds and lift, check each profile's manifest selection, run all boot checks, and verify that neither the ring-0 dependency graph nor the line table includes VFS. Preserve Linux program loading in linuxd. The experimental manifest deletion was unconditional and must not be applied to all builds.

### 3. Narrow the address-space interface

The refactored space and VMO files together contain 6,524 lines. With cache and RSS the four files contain 7,491. This is a review area. The historical Cut 3 estimate in §7 needs a new measurement. Begin with a caller inventory for fork, private file faults, remap, advice, copy-on-write and retirement. Separate calls from linuxd, native processes and boot checks. Keep owner and permission checks, sealed execute, bounded commit, page-table writes, quota charging and shootdowns in the kernel. A move requires the placed-space invariants in §3.3, tests for races with unmap and reclamation, and a design review before changing the interface.

### 4. Separate diagnostics and ABI tables from executable proof work

The 4,332-line panic catalog has 171 explanation records. About 1,712 lines are already behind non-micro cfgs. Keep stable codes and required numeric context on the serial line and resolve prose against the matching host catalog as D4 specifies. Verify code uniqueness, version pairing and panic output. This mainly removes data. Similarly, the 2,687-line Linux syscall number file mixes architecture tables. Keep AArch64 decoding, signal return, restart handling and the existing index clamp. Count cross-architecture table splits separately from behavioral simplifications.

Do not add these inventories together as a prediction. Rebuild and compare one change at a time. For each, record Count A and B, surviving symbols, check coverage, new proof obligations, and the behavior retained in other profiles.

## Verification status

Local scheduler tests passed (144). A host comparison of the two extracted page-removal implementations using standard collections matched 373,248 cases across held pages, page states, ranges and output capacities. This does not exercise concurrent kernel code. The max release and development kernels built. Kernel and lift Clippy, development stack depth, release frame probes, seal tags and the fallible allocation check passed. The coverage carry dropped the old Vmo::hold offset 21 from residual and argued evidence on three architectures. Its replacement remains unmeasured.

The optional optimized stack walk could not locate the same six paths on both builds. The Windows boundary checker reported the same 156 removable-crate problems on both trees. Reference gates, boots, final coverage carry and a recorded review are outstanding. No formal proof is claimed.
