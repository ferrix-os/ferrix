# AArch64 max kernel reduction, 2026-12-21

This pass revisits [TINY-KERNEL](TINY-KERNEL.md) on develop at `c65acf92f`. The branch implements the shared code and the first two structural changes below.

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
| After both structural changes, release | 62,318 | 28,355 | 90,673 | 21,166 |
| After both structural changes, opt-level 1 | 62,318 | 29,424 | 91,742 | 21,166 |

The release file set stayed constant during deduplication. The 115-line saving reduced llvm-size's text figure from 2,154,521 to 2,154,365 bytes. The two structural changes then saved 4,543 release lines and 9,350 development lines. The final release text measured 2,012,245 bytes. The 36,000-line target uses opt-level 1. File counts include inactive branches and data. A proof inventory must also account for checks in the image, assembly, board support and toolchain code.

## Structural work in priority order

### 1. Separate IOMMU backends at build time

The original AArch64 release ELF contained VT-d, AMD-Vi and RISC-V symbols. The micro shape now builds only SMMUv3 on AArch64 and only VT-d and AMD-Vi on x86_64. This applies to fast as well as max. Hybrid, lift and other targets retain the previous backend set. The table gives the original inventory.

| Candidate source on AArch64 | Product lines inspected |
|---|---:|
| vtd.rs, amdvi.rs, ivrs.rs, riscv.rs | 2,625 |
| remapping.rs | 500 |
| Paging VT-d and AMD-Vi files | 925 |
| ACPI DMAR and IVRS parsers | 733 |
| Total under consideration | 4,783 |

The bring-up check stops with FX-1003 before programming any unit on a readable DMAR or IVRS on AArch64, any readable IORT on x86_64 (even one without an SMMUv3), or a foreign unit enumerated by the device-tree readers. A supported table alongside a foreign table does not override this refusal. Unreadable ACPI entries remain outside the check. The supported paths keep register reservations, the existing off switches and the no-unit path. The failed attachment check still requires no domain under L.iommu.110. The new firmware refusal needs its own requirement and gate review before landing.

### 2. Remove the VFS dependency from the micro build

The core uses ferrix_errno for ENOMEM. The item compiles the program file reader and depends on ferrix-vfs only for the kernel and none personalities. The lift keeps its own manifests. Cargo trees for both targets excluded ferrix-vfs from max and retained it in present. The AArch64 release line table contained no VFS files. The ELF had SMMUv3 symbols and no symbols from the excluded kernel backends or ferrix_vfs. The earlier opt-level 1 experiment in the table measured the VFS change alone.

### Local smoke tests

Run `python tools/common/check/smoke-max.py --arch aarch64 --boot-only --dep-info target/aarch64-unknown-none-softfloat/debug/ferrix-kernel.d` with the default Cargo target directory. Replace `--boot-only` with `--init PATH` for the extra linuxd and btrfsd rows with a matching static BusyBox. The dependency check is for the changed build only.

AArch64 max TCG passed before the structural changes, after the IOMMU split and after the VFS change. The micro boot explicitly omits Linux-in-kernel checks. The smoke test requires translation, aperture protection, a clean fault audit, refusal of a failed attachment, 20 lift refusals, linuxd startup and Btrfs fill, sync, rewrite, remount and readback. The test rejects 32 altered transcripts and 10 invalid dependency lists.

A local host harness exercised bring_up with mock table lookup and programming callbacks on both backend selections. All 18 cases passed. Disabling the DMAR or IORT guard failed its respective test. AArch64 QEMU refused -acpitable, so the Arm refusal remains host-tested only. The internal review was conditional on the refusal control, requirement mapping, coverage carry and reference gates. The carry dropped 112 anchors as unmeasured. Remaining anchors and generated justification passed local checks. The gate host and review ledger were unavailable.

#### x86_64 max under TCG

Run these in order, before another xtask replaces the test-boot image. Supply the firmware paths for the QEMU installation in use.

```sh
python tools/common/check/smoke-max.py --arch x86_64 --boot-only --dep-info target/x86_64-unknown-none/debug/ferrix-kernel.d
python tools/common/check/smoke-iommu-x86.py --code "$EDK2_CODE" --vars "$EDK2_VARS"
```

The full boot placed all 15 PCI functions behind VT-d. Interrupt remapping blocked compatibility-format messages and a forged source ID, while the device's own message arrived. The Btrfs rewrite and remount check read back eight files and two directories. The dependency check found the PC backends and no VFS. The additional test-linuxd and test-btrfsd runs with BusyBox passed a static program's write and exit, fork, exec, pipes, signals, tmpfs writes and a served Btrfs volume read and written by a program. The host volume check with data checksums passed.

The second script boots the same kernel on a smaller q35 machine with snapshot drives. It observes only early bring-up. QEMU supplies the ACPI header and checksum. The count below starts at the kernel build line and ends at the bring-up report or panic code.

| Firmware | Expected and observed | QEMU vtd_reg_write events |
|---|---|---:|
| VT-d | One translating unit | 33 |
| VT-d plus IORT with SMMUv3 | FX-1003 naming IORT | 0 |
| IORT with SMMUv3 alone | FX-1003 naming IORT | 0 |
| VT-d plus IORT without nodes | FX-1003 naming IORT | 0 |
| Neither | Zero units, no refusal at bring-up | 0 |

An earlier VT-d control stopped in the WN.4 scheduler check (FX-0971) before bring-up. The five rows passed together on a fresh run. [FX-0971](../backlog/FX-0971.md) tracks the same failure reproduced on the develop baseline and this branch. The refusal result covers readable IORT tables on x86_64. It says nothing about unreadable entries or device-tree injection.

### 3. Narrow the address-space interface

The refactored space and VMO files together contain 6,524 lines. With cache and RSS the four files contain 7,491. This is a review area. The historical Cut 3 estimate in §7 needs a new measurement. The [caller inventory and regression tests](MAX-VM.md) measured a 253-line drop in the placed-space prototype, including 95 already excluded from ring 0. Release text grew by 364 bytes. Native clone and boot checks still use the larger operations. Keep owner and permission checks, sealed execute, bounded commit, page-table writes, quota charging and shootdowns in the kernel. A move requires the placed-space invariants in §3.3, tests for races with unmap and reclamation, and a design review before changing the interface.

### 4. Separate diagnostics and ABI tables from executable proof work

The 4,332-line panic catalog has 171 explanation records. About 1,712 lines are already behind non-micro cfgs. Keep stable codes and required numeric context on the serial line and resolve prose against the matching host catalog as D4 specifies. Verify code uniqueness, version pairing and panic output. This mainly removes data. Similarly, the 2,687-line Linux syscall number file mixes architecture tables. Keep AArch64 decoding, signal return, restart handling and the existing index clamp. Count cross-architecture table splits separately from behavioral simplifications.

Do not add these inventories together as a prediction. Rebuild and compare one change at a time. For each, record Count A and B, surviving symbols, check coverage, new proof obligations, and the behavior retained in other profiles.

## Verification status

Local scheduler tests passed (144). A host comparison of the two extracted page-removal implementations using standard collections matched 373,248 cases across held pages, page states, ranges and output capacities. This does not exercise concurrent kernel code. The max release and development kernels built. Kernel and lift Clippy, development stack depth, release frame probes, seal tags and the fallible allocation check passed. The coverage carry dropped the old Vmo::hold offset 21 from residual and argued evidence on three architectures. Its replacement remains unmeasured.

The optional optimized stack walk could not locate the same six paths on both builds. The Windows boundary checker reported the same 156 removable-crate problems on both trees. Reference gates, the remaining boots, coverage carry after rebase and a recorded review are outstanding. No formal proof is claimed.
