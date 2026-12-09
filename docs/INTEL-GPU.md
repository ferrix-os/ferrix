# The N150's Intel GPU: a render driver so Mesa's anv and iris run on Ferrix

Version 3, 2026-10-18: the consultant's design review folded in (§4.4, §5.1).
Version 2, 2026-10-18: version 1 plus the customer's D1 and D2 and §3.6.
Version 1, 2026-10-18, a design with no code. Asked for by the customer on
2026-10-18. The N150 box (`docs/N150.md`) draws every frame with Mesa's
lavapipe today. That keeps its four cores busy (load about 10) and may be
what breaks Endfield's Qt user interface. On Linux the same box uses
Intel's i915 driver with Mesa's anv (Vulkan) and iris (GL). This document
decides how Ferrix gets the same, and sizes the work. `docs/N150.md` §7 had
deferred it as "i915/xe uAPI for Mesa ANV, ~150-250 points render-only,
first guess". This design replaces that guess.

**What the design recommends, in one paragraph.** Write a **new ring-3
driver in Rust** for the Xe-LP (Gen12.0) GT. Render only: execlist
submission on the render engine, with **no GuC and no firmware**. The
driver serves the **i915 uAPI**, not xe, as a forwarded render node through
the chardev core that NVIDIA's `nvrm` already uses (`docs/NVIDIA.md` §4.4).
It serves only the subset that Mesa 25/26's anv and iris call on Gen12:
softpin, no relocations, a VM per context, timeline fences and syncobjs.
Debian 13's Mesa 25.0.7 already carries the anv and iris binaries in the
packages the volumes pin. The kernel needs five changes in the certified
item, each small and each reviewed. About **82 points** to Endfield's
renderer on anv, 93 with the screen (§7), against 200 or more for porting i915.

**No certification claim.** The N150 box lies outside the reference
configuration (`docs/N150.md`, "No certification claim"). The driver is a
ring-3 program and outside the item, as every driver is. The kernel changes
of §5 are inside the item and go to the consultant one by one.

---

## 1. The device

| What | Value | From |
|---|---|---|
| Function | `00:02.0`, `8086:46d4`, "Alder Lake-N [Intel Graphics]", class 0300 | the box's `lspci -nn`, 2026-10-16 (`~/.local/share/ferrix/n150-linux/box-2026-10-16/lspci.txt`) |
| BAR0 (GTTMMADR) | 16 MiB at `0x6000000000`, 64-bit, non-prefetchable: registers in the lower half, the GGTT's page table entries in the upper 8 MiB | same, `lspci-vvv.txt`; i915 `gt/intel_ggtt.c` |
| BAR2 (GMADR) | 256 MiB at `0x4000000000`, prefetchable: the aperture through the GGTT. **The firmware's framebuffer, which `ferrix.efifb` lends to hyprix, is in it** | same; `docs/N150.md` §1 |
| Interrupts | one MSI, maskable, **32-bit address**, no MSI-X | `lspci-vvv.txt` (`MSI: Count=1/1 Maskable+ 64bit-`) |
| IOMMU | behind `dmar0` (0xfed90000, VER 4.0), the unit that serves only the iGPU. An RMRR covers `0x7c000000-0x803fffff` (stolen memory and the GGTT's backing) | `vtd-design.md` §1, §3.9 |
| GT | Xe-LP, Gen12.0 (IP 12.0), 24 EUs. One render engine (RCS0), one copy engine (BCS0), video engines. No compute engine, no local memory, LLC shared with the cores | Intel's specification; i915 `i915_pci.c` |
| Linux's view | i915 binds the device as **Alder Lake-P, subplatform N** (`INTEL_ADLN_IDS` → `adl_p_info`, `i915_pci.c:862`). xe lists it (`adl_n_desc`, `xe_pci.c:238`) but with `require_force_probe = true`, so xe does not bind it by default | Linux 7.0 source |

What i915 does on this device by default (Linux 7.0, `gt/uc/intel_uc.c`
`uc_expand_default_options`): it turns on **GuC submission and HuC**, since
only Tiger Lake, Rocket Lake and Alder Lake-S are excluded. ADL-N loads
ADL-S's GuC blob, `tgl_guc_70.bin`, because "ADL-N does not support
HWConfig" (`intel_uc_fw.c:290-300`), and HuC `tgl_huc.bin`. The display
needs DMC firmware (`adlp_dmc.bin`). With `i915.enable_guc=0`, i915 runs
ADL-P/N on **execlists**. That path still exists in i915 for every Gen12.0
part, and Genode runs Alder Lake on it (§3.3). Only Gen12.55 and later
need GuC.

## 2. Which uAPI: i915, not xe

Mesa chooses its back end from the name that `DRM_IOCTL_VERSION` returns:
`"i915"` gives `INTEL_KMD_TYPE_I915` and `"xe"` gives `INTEL_KMD_TYPE_XE`
(`src/intel/dev/intel_kmd.c:44-47`). anv and iris each carry both back ends
(`src/intel/vulkan/{i915,xe}/`, `src/gallium/drivers/iris/{i915,xe}/`). So
Ferrix's driver picks the uAPI, and Mesa follows it. (Checked in Mesa
26.1.0-devel, `~/aosp17/external/mesa3d`. Debian's 25.0.7 has the same
split.)

| | i915 uAPI | xe uAPI |
|---|---|---|
| What Mesa thinks of it on ADL-N | the supported path | `intel_device_info.c`: for `verx10 < 200`, "Support for this platform is experimental with Xe KMD, bug reports may be ignored." |
| What Linux runs on this box | i915 | xe only with `force_probe` |
| GPU address space | userspace picks addresses (softpin). The kernel binds the objects that each execbuffer lists | userspace binds explicitly (`VM_BIND`) |
| Sync | syncobj fence arrays, plus implicit sync through objects' write flags and dma-buf sync files | syncobjs only, explicit |
| Ioctls Mesa uses | 25 i915 ioctls plus the common ones (§2.1) | about 10 xe ioctls plus the common ones |
| Sparse resources | through TR-TT on Gen12 (`anv_physical_device.c:2813`), which DXVK at feature level 11 does not need | through `VM_BIND` |

xe is the cleaner interface. It is still the wrong choice here. Mesa
upstream calls xe on this generation experimental and may ignore bugs found
on it, and Linux does not run it on this hardware. Every DXVK, Unity or Qt
failure would then be on a path nobody else runs. i915's larger surface
costs about 4 points more in the front end (§7, M3), and it is the path
that Mesa's CI, Debian and every ADL-N laptop exercise. If the front end is
kept apart from the GT code (§4), an xe front end could be added later at
the same cost.

**crocus is not involved.** It is Mesa's GL driver for Gen4 to Gen7.5. GL
on Gen12 is iris, and Vulkan is anv (not hasvk, which is Gen7/8).

### 2.1 The surface anv and iris need

The ioctls below are those that `src/intel/{vulkan,common,dev}` and
`src/gallium/drivers/iris` call, from a grep of Mesa 26.1-devel. The
numbers were printed from Linux 7.0's UAPI headers
(`/usr/src/linux-headers-7.0.0-29/include/uapi/drm/`, byte-identical to the
v7.0 tag's `include/uapi/drm/i915_drm.h` and `xe_drm.h`) by a throwaway
probe (Appendix A). They are not written from memory.

**Common DRM**, served by the driver through the forwarded node:

| Ioctl | Number | What the driver does |
|---|---|---|
| `VERSION` | `0xc0406400` | name `i915`. This is what selects Mesa's back end |
| `GET_CAP` | `0xc010640c` | `SYNCOBJ`, `SYNCOBJ_TIMELINE`, `PRIME` (import and export) |
| `SET_CLIENT_CAP` | `0x4010640d` | accepted, no effect on a render node |
| `GEM_CLOSE` | `0x40086409` | drops a handle |
| `PRIME_HANDLE_TO_FD` / `PRIME_FD_TO_HANDLE` | `0xc00c642d` / `0xc00c642e` | a VMO dmabuf through `chardev_dmabuf_install` and its resolve (`docs/NVIDIA.md` §4.4) |
| `SYNCOBJ_CREATE`, `DESTROY`, `HANDLE_TO_FD`, `FD_TO_HANDLE`, `WAIT`, `RESET`, `SIGNAL`, `TIMELINE_WAIT`, `QUERY`, `TRANSFER`, `TIMELINE_SIGNAL` | `0xc00864bf` … `0xc01864cd` | syncobjs are the driver's own objects, per file. A sync-file export or import goes through `chardev_sync_install` and `resolve` (`chardev/sync.rs`). A wait is a request answered when its fence signals or its deadline passes |
| `GEM_FLINK`, `GEM_OPEN` | `0xc008640a`, `0xc010640b` | `EPERM` on a render node, as on Linux |

**i915**:

| Ioctl | Number | Subset served |
|---|---|---|
| `I915_GETPARAM` | `0xc0106446` | the parameters anv refuses to start without (`vulkan/i915/anv_device.c:69-128`): `HAS_WAIT_TIMEOUT`, `HAS_EXECBUF2`, `MMAP_VERSION` ≥ 1, `HAS_EXEC_SOFTPIN`, `HAS_EXEC_FENCE_ARRAY`, `HAS_EXEC_ASYNC`, `HAS_EXEC_CAPTURE`, `HAS_EXEC_TIMELINE_FENCES`. Plus `CHIPSET_ID`, `REVISION`, `CS_TIMESTAMP_FREQUENCY`, `EU_TOTAL`, `SUBSLICE_TOTAL`, `SLICE_MASK`, `SUBSLICE_MASK`, `HAS_CONTEXT_ISOLATION`, `HAS_EXEC_NO_RELOC`, `HAS_EXEC_HANDLE_LUT`, `HAS_EXEC_BATCH_FIRST`, `HAS_EXEC_FENCE`, `HAS_LLC` (1), `HAS_USERPTR_PROBE` (0 until K7), `MMAP_GTT_VERSION`, `CMD_PARSER_VERSION` (0), `PXP_STATUS` (`ENODEV`), `PERF_REVISION` (`EINVAL`). Anything else is `EINVAL`, as for an unknown parameter |
| `I915_QUERY` | `0xc0106479` | `TOPOLOGY_INFO`, `GEOMETRY_SUBSLICES`, `ENGINE_INFO` (RCS0, BCS0 later), `MEMORY_REGIONS` (system memory only). `HWCONFIG_BLOB` returns `ENODEV` (ADL-N has no HWConfig, §1), as do `GUC_SUBMISSION_VERSION` and `PERF_CONFIG` |
| `I915_GEM_CREATE` / `_CREATE_EXT` | `0xc010645b` / `0xc018647c` | a VMO, pinned into the device's domain at first use. The extensions are memory regions (system only) and `SET_PAT` (Gen12 PAT index, checked against the table of §3.4). Protected content is refused |
| `I915_GEM_MMAP_OFFSET` | `0xc0206464` | `WB` and `WC` (WC needs K6) by offset, then `mmap` answered with `MapReply::Vmo`. `GTT` and `UC` modes are `ENODEV`, which anv and iris handle |
| `I915_GEM_MMAP` | — | legacy. `ENODEV` makes Mesa use `MMAP_OFFSET` |
| `I915_GEM_EXECBUFFER2_WR` | `0xc0406469` | **softpin only**: every object `EXEC_OBJECT_PINNED` with `SUPPORTS_48B_ADDRESS`, `NO_RELOC` and `HANDLE_LUT` required, a relocation count of 0 required (anything else is `EINVAL`). `BATCH_FIRST`, `FENCE_ARRAY` and the timeline-fences extension, `FENCE_OUT`, and `EXEC_OBJECT_WRITE` / `ASYNC` for implicit sync on shared objects. `CAPTURE` is accepted and ignored. Engines by the context's engine map |
| `I915_GEM_WAIT`, `I915_GEM_BUSY` | `0xc010646c`, `0xc0086457` | from each object's last fences |
| `I915_GEM_SET_TILING`, `GET_TILING` | `0xc0106461`, `0xc0106462` | recorded and answered. Tiling has no kernel meaning on Gen12 with softpin, since there are no fences |
| `I915_GEM_SET_CACHING`, `SET_DOMAIN` | `0x4008646f`, `0x400c645f` | recorded. On an LLC part, domains mean nothing for a WB mapping |
| `I915_GEM_MADVISE` | `0xc00c6466` | recorded. Nothing is purged (no shrinker) |
| `I915_GEM_USERPTR` | `0xc0186473` | `ENODEV` until K7. anv uses it only for `VK_EXT_external_memory_host` |
| `I915_GEM_GET_APERTURE` | `0x80106463` | GGTT and VM sizes |
| `I915_GEM_CONTEXT_CREATE_EXT` (and the legacy `CONTEXT_CREATE`, as one with no extensions), `DESTROY`, `GETPARAM`, `SETPARAM` | `0xc010646d`, `0x4008646e`, `0xc0186474`, `0xc0186475` | parameters: `ENGINES`, `VM`, `GTT_SIZE`, `RECOVERABLE`, `PRIORITY` (low and normal only; higher needs privilege, as on Linux), `BANNABLE`, `PERSISTENCE` (0 only), `NO_ERROR_CAPTURE`, `LOW_LATENCY` (accepted). `SSEU`, `CONTEXT_IMAGE` and `PROTECTED_CONTENT` return `EINVAL`/`ENODEV` |
| `I915_GEM_VM_CREATE`, `VM_DESTROY` | `0xc010647a`, `0x4010647b` | a 48-bit, 4-level PPGTT per VM |
| `I915_GET_RESET_STATS` | `0xc0186472` | per context: hung batches and pending batches. anv turns them into `VK_ERROR_DEVICE_LOST` |
| `I915_REG_READ` | `0xc0106471` | the render ring's `TIMESTAMP` only, as i915's whitelist allows |

**And on the dmabuf**, which the kernel serves (§5, K5):
`DMA_BUF_IOCTL_EXPORT_SYNC_FILE` `0xc0086202` and `IMPORT_SYNC_FILE`
`0x40086203`. **anv refuses the device without the export**
(`i915_gem_supports_dma_buf_sync_file`, `common/i915/intel_gem.c:317`, the
"kernel missing dma-buf sync file import/export" error). Ferrix's dmabuf
today answers `ENOTTY` to every ioctl except `DMA_BUF_IOCTL_SYNC`
(`docs/NVIDIA.md` §4.4, N3b), so this is on M3's path.

That is 25 i915 ioctls, 11 syncobj ioctls, 8 other common ones and 2 on
the dmabuf. The front end is a parser and a table per ioctl, host-tested
against the struct layouts that a probe prints, as
`src/lib/proto/linux-abi` does for virtio-gpu.

## 3. The hardware side, render only

### 3.1 What render-only leaves out

* **The display engine.** The firmware lit the panel, and the plane scans
  out of stolen memory through GGTT entries the firmware wrote. The driver
  never touches the display registers, the DMC, the power wells of the
  display, or the GGTT entries behind the lit plane (§3.3). The screen stays
  the firmware's mode, as with `ferrix.efifb` today (§4.3).
* **GuC, HuC, GSC.** No firmware is loaded (§3.2).
* **Video, compute, OA, PXP.** Not exposed. VDBOX and VEBOX are left in
  reset and their power gates on.

### 3.2 Submission: execlists, not GuC

Two choices exist on this GT. Execlists: the driver writes context
descriptors into the engine's submit queue (`RING_EXECLIST_SQ_CONTENTS`,
`base + 0x510`), loads them with `RING_EXECLIST_CONTROL` (`base + 0x550`),
and reads completions from the context status buffer. GuC: the driver loads
GuC firmware, speaks its CT protocol, and lets the GuC schedule.

Execlists, because:

* **No firmware.** GuC means loading `tgl_guc_70.bin` by DMA through the
  GGTT. It also means the ADS, the CT buffers, and the GuC's ABI, which
  changes with each 70.x release (`intel_guc_submission.c` alone is 6,014
  lines). Execlists need nothing from the volume.
* **It runs on this hardware.** Linux 7.0's i915 keeps execlists for all
  of Gen12.0 (`intel_execlists_submission.c`, 4,176 lines, of which a
  render-only driver needs the core: ELSQ, CSB, preemption off at first).
  Genode's driver submits through `GEN12_EXECLIST_SQ_CONTENTS` on Alder Lake
  (§3.3). M0 shows it on this box under Linux with `i915.enable_guc=0`
  before any Ferrix code is written.
* **Less hidden state.** A hang under execlists is in registers the driver
  can read. A hang under GuC is a firmware log.

What execlists cost: GuC's SLPC frequency control is gone. The driver
requests frequencies itself through `GEN6_RPNSWREQ` (`0xa008`), as i915's
host RPS does, and turns on RC6 (`GEN6_RC_CONTROL`, `0xa090`) itself.
Without RPS the GT stays near its lowest frequency, and M4 is where that is
fixed. If execlists ever turn out not to be enough, GuC submission can be a
later slice behind the same front end.

### 3.3 What a non-Linux kernel does with this GPU

| OS | How | What it shows here |
|---|---|---|
| **FreeBSD** (drm-kmod) | Linux's i915 compiled against `linuxkpi`, an emulation of Linux's kernel interfaces, in ring 0, re-based on Linux releases | a port runs, but the compatibility layer grows with every Linux release, and it is ring 0 |
| **OpenBSD** (inteldrm) | Linux's i915 with OpenBSD's own `drm_linux.c` shims, in ring 0 | as FreeBSD's: a port tracks Linux by hand |
| **Haiku** | `intel_extreme`: modesetting only. 3D is llvmpipe | nothing for render |
| **Fuchsia** | `msd-intel-gen`, a new C++ driver under the Magma interface, written for Gen9.5 and **Gen12**; Mesa's anv on a Magma back end ([source](https://fuchsia.googlesource.com/fuchsia/+/main/src/graphics/drivers/msd-intel-gen/)) | a new driver outside a monolithic kernel carries anv on Gen12 |
| **Genode** | `repos/os/src/driver/gpu/intel`, a **new user-level C++ driver** of about 7,500 lines (`main.cc` 2,638, `mmio.h` 2,167, `context.h` 971, plus GGTT, PPGTT, RC6, reset and workarounds headers). It submits by execlists on Gen8 to Gen12 including Alder Lake (`_submit_execlist_gen12`), and it serves Mesa's iris through a client-side libdrm that maps i915 ioctls onto its session (`repos/libports/src/lib/libdrm/ioctl_iris.cc`). It has done Gen12 since 22.11 ([release notes](https://genode.org/documentation/release-notes/22.11)) | **the nearest precedent**: a microkernel system, the driver in user space, execlists, Mesa unchanged above an i915-shaped interface |

### 3.4 The pieces, and where Linux has each

| Piece | What the driver does | Linux reference (7.0) |
|---|---|---|
| **Forcewake** | Takes the render and GT domains before touching their registers: `FORCEWAKE_RENDER_GEN9` `0xa278` with its ack `0xd84`, and `FORCEWAKE_GT_GEN9` `0xa188` with its ack `0x130044`. Masked writes, waits on the acks with a bound, and the shadowed-register list (writes that need no wake) | `intel_uncore.c` (Gen12 ranges), `gt/intel_gt_regs.h` |
| **Identity** | Device and revision from config space. Slices and DSS from `GEN12_GT_GEOMETRY_DSS_ENABLE` `0x913c`, EUs from `GEN11_EU_DISABLE` `0x9134`. CS timestamp frequency from `RPM_CONFIG0`, and RP0/RP1/RPn from `GEN6_RP_STATE_CAP` | `gt/intel_sseu.c`, `gt/intel_gt_clock_utils.c`, `gt/intel_rps.c` |
| **GGTT** | The 8 MiB of PTEs in BAR0's upper half: 4 GiB of global space. The driver owns one range for its rings, context images and status pages. **It never rewrites the PTEs that back the lit plane or the firmware framebuffer's aperture window** (found at M1 by reading the plane's surface address and walking the PTEs read-only) | `gt/intel_ggtt.c` (gen8 PTE format, `GEN8_GTT_ADDR`), stolen-memory base from config `0x5c` (`INTEL_BSM`) |
| **PPGTT** | A 4-level, 48-bit table per VM. PTEs carry the pinned pages' device addresses and a PAT index | `gt/gen8_ppgtt.c` (1,085 lines) |
| **PAT and MOCS** | The Gen12 PAT table (`GEN12_PAT_INDEX(i)` at `0x4800 + 4i`). MOCS is the TGL/ADL table, written into every context's image and the global registers. anv's `SET_PAT` indices are checked against it | `gt/intel_gtt.c` (`tgl_setup_private_ppat`), `gt/intel_mocs.c` |
| **Workarounds** | Gen12 and ADL-P's GT, context, engine and whitelist lists: about 50 entries (`gen12_ctx_workarounds_init` 17 `Wa_` lines, plus the GT, engine and `tgl_whitelist_build` lists that cover ADL-P). Each is applied and read back. The whitelist (`RING_FORCE_TO_NONPRIV`) is what user batches may write, and anv relies on it | `gt/intel_workarounds.c` (3,129 lines in all) |
| **Rings and LRC** | One ring and one context image per context per engine. The image's register state comes from the Gen12 offsets table, and its PDPs point at the context's VM. The **default image** is recorded as i915 records it: the first context is run, then its saved image is copied for every new one (`intel_gt.c:603`). Gen12 needs no golden render-state batch (`intel_renderstate.c` stops at Gen9) | `gt/intel_lrc.c` (1,978 lines), `gt/gen8_engine_cs.c` (flushes; on Gen12 including the **AUX-table invalidation** anv's compression needs, `gen12_get_aux_inv_reg`) |
| **Submission** | Execlist submit queue, context status buffer, the per-context seqno in the hardware status page. A user interrupt on each batch's end | `gt/intel_execlists_submission.c` |
| **Interrupts** | Gen11+ layout: `GEN11_GFX_MSTR_IRQ` `0x190010`, `GEN11_GT_INTR_DW(x)` `0x190018`, then the identity registers (`GEN11_IIR_REG_SELECTOR` `0x190070`, `GEN11_INTR_IDENTITY_REG` `0x190060`). One MSI. **MSI never arrived on this box under Ferrix so far** (`docs/N150.md` §13; the cause is in the drivers, `vtd-design.md` §0), so the driver also polls the status page at a bounded rate until a first interrupt is seen, as `usbhid` does | `gt/intel_gt_irq.c`, `i915_irq.c` (`gen11_irq_handler`) |
| **Hang and reset** | A per-engine heartbeat. On a hang the engine is reset (`GEN11_GRDOM` domains, not a full-GT or function-level reset, §4.3), the guilty context is banned, and its fences complete with an error. Never an FLR while the firmware's plane is the screen | `gt/intel_reset.c` |
| **Power** | RC6 and RPS by host requests. RC6 needs no DMC (DMC is the display's) | `gt/intel_rc6.c`, `gt/intel_rps.c` |

Linux's sizes, to calibrate: i915 without display, GVT, selftests, PXP and
perf is 142,421 lines of C. Its display alone is 198,986. xe without
display and tests is 123,363. The pieces above come to roughly 15,000 lines
of i915's code, and a Rust driver that leaves out what Ferrix does not need
(shmem backing, the shrinker, relocations, the command parser, GVT, PMU,
sysfs, debugfs) should come to about 12,000 to 18,000 lines, the uAPI front
end included.

### 3.5 Port i915, or write a driver: write one

**Porting** means running i915's GT and GEM code, about 140,000 lines, in a
ring-3 process over a compatibility layer. The host's `i915.ko` (Linux 7.0)
imports **1,252 kernel symbols**, 546 of them from DRM, dma-fence,
dma-resv and TTM. It depends on `drm_display_helper`, `ttm`, `drm_buddy`,
`cec` and `i2c-algo-bit`. xe imports the same count, and needs `drm_gpuvm`,
`drm_exec`, `gpu-sched` and `drm_gpusvm_helper` on top, plus GuC (xe has
execlists only as a debugging mode, `force_execlist`). Three things make
this worse than NVIDIA's port, which worked:

1. **No OS seam.** NVIDIA's RM is written OS-agnostic over about 260
   functions (`docs/NVIDIA.md` §2.2), so `nvrm` implemented those. i915 is
   written against Linux's internals: `shmem` page-cache backing for GEM
   objects, page-fault handlers for its mmaps, MMU notifiers for userptr,
   the shrinker, RCU, `ww_mutex`, `dma_resv`, and runtime PM. FreeBSD's
   linuxkpi, which hosts it, has grown over a decade.
2. **Faults a ring-3 driver cannot serve.** i915's `mmap_offset` fills
   pages from a fault handler. In Ferrix no page fault is served by a
   ring-3 driver (`interfaces/chardev/mod.rs`, N5: the fault windows of
   `docs/NVIDIA.md` §11.4 are not built). A port would need them, which is
   a large item change.
3. **It tracks Linux.** Every i915 fix comes with Linux's internal
   interfaces as they change. A Rust driver that answers a stable uAPI
   changes only when Mesa's use of it does.

A port's size: the compatibility layer, plus the DRM core pieces (GEM,
syncobj, prime, dma-fence, dma-resv, `drm_mm`), plus bring-up. **200 to
300 points**, most of them in code that is neither Ferrix's nor the
driver's.

**A new driver** does the twelve pieces of §3.4 and the front end of §2.1.
Genode shows the GT part at about 7,500 lines of C++. Fuchsia shows a new
driver carrying anv on Gen12. The new driver follows i915 file by file
(§3.6). Intel's public PRMs for Tiger Lake and Alder Lake (volumes 2 and 8)
are the second source. **About 82 points** (§7). This is the
recommendation.

### 3.6 Following i915 file by file (the customer, 2026-10-18)

The customer decided on 2026-10-18 to write the new Rust driver with the
i915 uAPI, staying as close to Linux's i915 as possible to save time. That
means mirroring its structure, its init sequence, its register definitions,
its workaround lists, its PAT and MOCS tables, its LRC layout and its
execlist submission. Each is translated file by file, with the source cited
for every function. Nothing that i915 already gets right is redesigned.
What Ferrix changes is only the layer underneath i915: how memory, MMIO,
interrupts and requests reach the driver.

**The license.** Every i915 file this driver translates is MIT, by SPDX tag
(`gt/*`, `gem/*`, `i915_query.c`) or by the full MIT text (`intel_uncore.c`,
`i915_reg.h`, `uapi/drm/i915_drm.h`). This was checked file by file in the
v7.0 tree, and the only GPL headers are in selftests. Ferrix is MIT too.
The terms are the MIT notice's:

* each translated Rust file starts with the i915 file's copyright lines
  (`Copyright © 2014 Intel Corporation`, and so on) and the MIT permission
  notice as that file carries it, then `Translated from Linux v7.0,
  drivers/gpu/drm/i915/<path>`;
* each function, table and register block names its origin
  (`/// i915: gt/intel_workarounds.c, gen12_ctx_workarounds_init`);
* tables are carried as data with i915's names and order, so a diff
  against a later Linux release is readable;
* the crate's README lists every file translated with its copyright
  holders. The crate is `license = "MIT"`, which `deny.toml` already
  permits.

The mapping. Here `xelp` is `src/lib/drivers/gpu/intel-xelp/src` (pure,
host-tested, no I/O) and `drv` is `src/user/system/native/drivers/gpu/intel/src`
(the process):

| i915 (v7.0) | Rust module | What is kept |
|---|---|---|
| `include/drm/intel/pciids.h` | `xelp::pciids` | `INTEL_ADLN_IDS`, and the ADL-P/RPL ids for later |
| `i915_pci.c`, `intel_device_info.c` | `xelp::device_info` | `adl_p_info` and the N subplatform as data |
| `i915_reg.h` (subset), `gt/intel_gt_regs.h`, `gt/intel_engine_regs.h`, `gt/intel_lrc_reg.h` | `xelp::regs::{i915_reg, gt, engine, lrc}` | names, offsets and bitfields as i915 spells them (`_MMIO`, `REG_BIT`, `REG_GENMASK`, masked-bit helpers) |
| `gt/intel_gpu_commands.h` | `xelp::commands` | the `MI_*`, `PIPE_CONTROL` and `XY_*` encoders |
| `intel_uncore.c` | `xelp::uncore` (tables) + `drv::uncore` (MMIO) | Gen12's forcewake domain ranges and shadowed list, `fw_domain_get`/`put` with acks, unclaimed-access checks |
| `gt/intel_sseu.c`, `gt/intel_gt_clock_utils.c` | `xelp::sseu`, `xelp::clock` | `gen12_sseu_info_init`, the topology query encoding, `RPM_CONFIG0` decoding |
| `gt/intel_ggtt.c`, `gt/intel_gtt.c` | `xelp::ggtt`, `xelp::gtt` | `gen8_ggtt_pte_encode`, the GGMS and stolen-memory probe, `tgl_setup_private_ppat` and the PAT table |
| `gt/gen8_ppgtt.c` | `xelp::ppgtt` | `gen8_pte_encode`, the 4-level walk, the scratch page |
| `gt/intel_mocs.c` | `xelp::mocs` | `tgl_mocs_table`, `init_global_mocs`, the per-context MOCS |
| `gt/intel_workarounds.c` | `xelp::workarounds` | the `i915_wa_list` builder, `wa_masked_en`/`wa_write_clr_set` and the rest, the Gen12 and ADL-P lists (GT, context, engine, whitelist), and the verify pass |
| `gt/intel_lrc.c` | `xelp::lrc` | `gen12_rcs_offsets`/`gen12_xcs_offsets`, `set_offsets`, `init_common_regs`, the PPGTT and ring state in the image |
| `gt/gen8_engine_cs.c` | `xelp::engine_cs` | `gen12_emit_flush_rcs`/`xcs` with the AUX invalidation, `gen8_emit_bb_start`, the fini breadcrumbs |
| `gt/intel_engine_cs.c`, `gt/intel_ring.c` | `xelp::engine` + `drv::engine` | engine table, `RING_MODE`, the status page, the ring |
| `gt/intel_execlists_submission.c` | `xelp::execlists` (descriptor, CSB parse) + `drv::execlists` | `lrc_descriptor`, `execlists_submit_ports` for the Gen12 ELSQ, `process_csb` and its Gen12 decoding. Its virtual engines and preemption come later |
| `gt/intel_timeline.c`, `gt/intel_breadcrumbs.c` | `drv::timeline` | per-context seqno in the status page, completion by the user interrupt |
| `gt/intel_gt_irq.c`, `i915_irq.c` (Gen11 part) | `xelp::irq` + `drv::irq` | `gen11_gt_irq_handler`, the identity-register dance, the master control |
| `gt/intel_reset.c`, `gt/intel_engine_heartbeat.c` | `drv::reset` | engine reset by `GEN11_GRDOM` domains, the heartbeat |
| `gt/intel_rps.c`, `gt/intel_rc6.c` | `drv::rps`, `drv::rc6` | host RPS (`gen6_rps_set`), RC6 enable for Gen11+ |
| `include/uapi/drm/i915_drm.h` | `xelp::uapi` | every struct of §2.1 with its layout pinned by the probe |
| `i915_getparam.c`, `i915_query.c` | `xelp::getparam`, `xelp::query` | the answers, in i915's order and with its errors |
| `gem/i915_gem_create.c`, `gem/i915_gem_mman.c`, `gem/i915_gem_context.c`, `gem/i915_gem_execbuffer.c`, `gem/i915_gem_wait.c`, `gem/i915_gem_tiling.c` | `xelp::gem::*` (parsing, checking) + `drv::gem` | argument checks and errors as i915 gives them. execbuffer is the softpin path of `eb_lookup_vmas`/`eb_validate_vma` with relocations refused |
| `drm_syncobj.c`, `drm_prime.c`, `drm_ioctl.c` (in `drivers/gpu/drm`, MIT) | `xelp::drm` + `drv::syncobj` | the common ioctls' checks and errors |

**Left out**, each by name:

* `display/` (199k lines), the DMC, the power wells;
* `gt/uc/` (GuC, HuC, GSC, SLPC) until §8 R1 needs it;
* `gvt/`, `pxp/`, `i915_perf.c` and OA, `i915_pmu.c`, `i915_hwmon.c`;
* `i915_cmd_parser.c` (Gen12 has none);
* the GEM backing stores (`i915_gem_shmem.c`, `_userptr.c`, `_ttm*.c`,
  `_lmem.c`, `_stolen.c`, `_region.c`) and the shrinker. A GEM object is a
  pinned VMO;
* relocations, the GTT mmap and its fence registers (`i915_gem_fence_reg.c`);
* `i915_request.c`, `i915_scheduler.c`, `i915_active.c` and `i915_sw_fence.c`,
  the dma-fence machinery. Their semantics (in-order per timeline,
  completion by seqno, a hang that marks the guilty request) are kept in
  `drv::timeline`, which is smaller and has no Linux fence callbacks;
* runtime PM, suspend and resume, sysfs, debugfs, the error-capture dumps
  (`i915_gpu_error.c`; a hang prints the ring and engine registers
  instead);
* every platform but ADL-P/N. The tables are translated with their other
  platforms' branches dropped and the condition named, so that adding TGL
  or RPL later is a lookup.

Kept differences, the only redesigns: memory is VMOs and pins rather than
`sg_table`; MMIO is an `IoMapping`; the interrupt is a port packet;
requests come from the chardev core; and waits are deferred replies rather
than sleeping threads (§4.1).

## 4. Where it lives in Ferrix

### 4.1 The driver

* `src/lib/drivers/gpu/intel-xelp`: the host-tested logic, its modules
  named after the i915 files they translate (§3.6). It holds the register
  maps and masked-write helpers, the GGTT and PPGTT entry encoders, the LRC
  image builder from the Gen12 offset table, the ELSQ and CSB state
  machine, the workaround lists with their verify pass, the PAT and MOCS
  tables, and the uAPI front end (one parser per ioctl, its layouts pinned
  against a probe's output). A model of the submission port, like the
  GC400's front-end model (`docs/GPU.md` §6.3), runs execlist traces
  through it.
* `src/user/system/native/drivers/gpu/intel`: the process. It is a
  **native** program on `ferrix-rt` with one event loop on a port:
  chardev requests, the interrupt packet, and deadlines through
  `port_wait`'s deadline. It does not need `nvrm`'s Linux personality,
  because nothing in it sleeps inside foreign code. A request that must
  wait (`GEM_WAIT`, `SYNCOBJ_WAIT`, a full ring) is answered later, when
  its fence signals or its deadline passes. Whether the chardev core takes
  replies out of order is to be confirmed in its code before M3 (its table
  is keyed by request id).
* **devmgr**: a match for `8086:46d4` (the ADL-N ids, `INTEL_ADLN_IDS`)
  with class 03 to the `Gpu` kind, under a kernel option of its own
  (`ferrix.intelgpu`) at first. The kind brings the pin budget of N0f, set
  much larger for an integrated GPU that has no memory of its own (§8, R5),
  and the isolated-interrupts mark (§4.4).

### 4.2 The node, and how Mesa finds it

The driver asks for a chardev control and lists only `RENDER_MINOR`. It
then serves `/dev/dri/renderD<N>`, numbered by the kernel, every request
forwarded undecoded as `nvrm`'s are (`interfaces/chardev`,
`ferrix_chardevctl::node`). The core today names major 195's minors after
NVIDIA's nodes, and a HELLO needs only to be non-empty, so a render-only
HELLO fits as built. That is checked in code under K3 before it is relied
on. libdrm finds the PCI identity through `/sys/dev/char/226:<N>/device`
(`docs/SYSFS.md`), which the render node already gets. Mesa's userspace
is Debian 13's `mesa-vulkan-drivers` (anv: `libvulkan_intel.so`,
`intel_icd.x86_64.json`) and `mesa-libgallium` (iris) at 25.0.7, which
`fetch-yserver.sh` already pins. Today only lavapipe is extracted from
them, so no Mesa build is needed. GEM objects are VMOs, and their mmaps are
`MapReply::Vmo`. Dmabufs are VMO dmabufs, so hyprix's
`zwp_linux_dmabuf_v1` path (`compositor/hyprix/src/dmabuf.rs`) can map
them. Under a user kernel the core is `linuxd`'s and the calls are
messages (§16).

### 4.3 The screen

`ferrix.efifb` **yields** the function that holds the framebuffer: every
call needing `MANAGE` on `00:02.0` answers `BAD_STATE`, and devmgr cannot
start a driver for it (`docs/DISPLAY.md` §8, step 4). That rule is right,
since a driver could reset or remap the memory under the screen, and this
design keeps its intent. Under `ferrix.intelgpu`:

* the framebuffer is not lent to efifb; the Intel driver holds the
  function;
* the Intel driver serves `card0` itself, as a **copying card**: the same
  `copies` contract efifb and `nvrm` have (`docs/DISPLAY.md` §2.1). It
  copies flushed rectangles into the lit plane's surface through a
  write-combining BAR2 window, and later with a BCS blit;
* it keeps the GGTT entries behind that surface and never resets the
  display or the function (engine resets only, §3.4). The kernel's panic
  screen keeps its write-combining hold on the same pages (`DISPLAY.md` §8
  step 3).

**Modes (2026-10-22, `docs/DISPLAY.md` §9.4).** The pipe stays the
firmware's: the driver lists the plane's mode, preferred, and every smaller
standard size, and shows a smaller one by scaling each frame into the plane
in its copy, aspect kept and centred with black bars, as Linux's panel fitter
would (the hardware pipe scaler is a later step; it means writing the
display engine). The connector is named from what drives pipe A:
`TRANS_DDI_FUNC_CTL_A`'s mode select (HDMI, DVI, DisplayPort), DisplayPort
taken as eDP when the PCH panel power sequencer's `PP_STATUS` says a panel
is on. Both registers are only read, and only while the firmware has pipe A
lit, which is when its power well is on (the consultant's lesser point 3,
ledger 3117); nothing reads the monitor's EDID yet (GMBUS or DP AUX).

Before K4 lands, M1 to M3 run with neither option. The boot console stays
the screen's (`ferrix.fbcon`), the driver touches no GGTT entry it did not
allocate, and the box is reached over ssh (`fx.sh`).

### 4.4 Isolation and DMA

* **Device to memory.** Every GEM object is a VMO pinned into the device's
  IOMMU domain (`vmo_pin`, addresses identity-mapped, `iommu.rs`), so the
  GPU reaches only pinned pages. That holds only when `dmar0` translates.
  On the box when this was written neither unit was driven (degraded trusted
  mode, `n150-linux/FINDINGS.md` item 3). `vtd-n150` (on `main` since
  2026-10-17, 16e113583) brings `dmar0` up
  for interrupt remapping with translation **off**, because of the RMRR
  (`vtd-design.md` §3.9(a)). Its slice 2, an identity-mapped RMRR domain
  for `00:02.0` with the driver's pins added to it, is this design's K2.
  The rule, as the consultant approved it (ledger 2352, D4 OK IF (a) to
  (d)): **M1 and M2 may run on the box untranslated; no client reaches the
  GPU until `dmar0` translates.** The GPU executes what programs hand it,
  and without translation one bad PPGTT entry is DMA anywhere. The rule is
  the kernel's, not the driver's promise:
  * (a) while the unit behind a function does not translate, the chardev
    core **refuses a HELLO listing any client minor** (`RENDER_MINOR`
    included) for that function, so no `renderD<N>` exists before K2. This
    is a chardev check with a negative control (with the refusal removed,
    the check fires);
  * (b) M1 and M2 run only under `ferrix.intelgpu`, which is off by default
    and refused in a release image's default command line. DEGRADED is
    announced at boot as today, and the boot line names `00:02.0` as
    untranslated DMA;
  * (c) `VULNERABILITY-ANALYSIS.md` V-03 states that under
    `ferrix.intelgpu` without K2, a ring-3 driver with `MANAGE` on
    `00:02.0` can DMA anywhere. The driver is trusted like the kernel in
    that mode, and no isolation claim covers the box;
  * (d) "the driver's own command streams only" is a property of the
    driver, recorded as such, and never cited as evidence.

  **Under K2** (`intel-k2`, `vtd-design.md` §3.9(b), ledger 2388):
  dmar0 translates, and 00:02.0's domain is the kernel's identity domain of
  the RMRR, 0x7C000000-0x803FFFFF. By the iGPU's own GGC and BDSM that is
  its stolen memory exactly: GSM (8 MiB, the GGTT) and DSM (60 MiB, the
  scan-out and whatever else firmware put there), where the kernel keeps
  nothing. By design the GPU then reaches the driver's pins and that
  region, nothing else -- shown on QEMU for the kernel's tables; on the box
  a boot of 2026-11-12 (headless, `ferrix.checks=skip`, a later develop
  image, not made for this purpose) printed dmar0 `translating (four-level)`
  and the RMRR identity-mapped for 00:02.0, 0 faults at the end of boot,
  before the driver started, and Endfield drew through the driver from about
  160 s to 950 s; no plane was lit, so nothing scanned out of the RMRR and no
  fault record was read after the driver started. A second boot of that image the same day with a monitor (BACKLOG P1, intel-k2; ef-30fps's deploy at 17:59, `relaunch-1/deploy-538.log`, tied to the running command line by its nonce) printed the same two lines, `0 faults` at 24.13 s, and the driver's `pipe A plane 1 lit ... (page 0x7c800000)` at 24.21 s with card0 published: a plane lit inside the RMRR by its first entry, taken to be firmware's and lit since before TE at 17.35 s (inferred, not logged), with no fault recorded up to the reading.
 The customer photographed the screen lit at 1153 s of a third boot that day (image main-a44359365, develop 1aea9a223 with one unlanded commit, the boot splash's, no kernel or driver file; its own log has the same lines, BACKLOG P1, intel-k2).
  The loader-map region of the RMRR is still owed (BACKLOG P1, intel-k2;
  ledger 2392 (5)) -- and counts as
  translated, so (a) lets the chardev core accept its
  client minors under `ferrix.intelgpu`. The framebuffer the display
  engine scans out, and the GGTT entries that map it, are in the RMRR
  (K4 condition (5)); CPU access through BAR 2 is not DMA. A pin over the
  RMRR is refused and no unpin takes an RMRR page out; the domain is never
  detached, across driver restarts too, and the pin quarantine applies to
  the driver's other pins as in any domain. After a dead driver's
  quarantine is released at the next HELLO, a plane still scanning a
  released buffer faults on every frame until the new driver reprograms
  it: refused DMA, not a leak (ledger 2388 C2). With K2 refused the box is
  as (a) to (c) say.
* **Large pages** (§14, since 2026-10-30). A PPGTT entry may map 2 MiB or
  64 KiB of a pin whose frames the kernel gave as aligned blocks
  (`PIN_BLOCKS`). Under K2 an entry over pages the driver did not pin is
  refused DMA as a 4 KiB one is; untranslated it is the same trusted-driver
  fault as before, over more memory.
* **Client to client.** Each VM is its own PPGTT, and batches run
  non-privileged from it (`MI_BATCH_BUFFER_START` with the PPGTT address
  space). The hardware itself refuses privileged commands and register
  writes outside the whitelist in such batches. This is the driver's
  property, and the hardware's, outside the item, as it is i915's on Linux.
  Gen12 has no command parser (`CMD_PARSER_VERSION` 0), and Linux relies on
  the same hardware rule.
* **Driver to clients.** As for `nvrm`: copies only within a waiting
  request, dmabufs and sync files through the core's calls, no reach into a
  process that is not waiting (V-10 in `VULNERABILITY-ANALYSIS.md`). The
  node is 0666 like NVIDIA's, so V-11's parser-surface argument applies to
  this driver's front end too, and its parsers are fuzzed by `intel_uapi`
  (CI's fuzz job): the target in `src/tests/fuzz` sends the front end
  sequences of calls from several files in two processes against a model
  GPU that checks the back end's promises (§6).
* **Interrupts.** The `Gpu` kind's isolated-interrupts mark requires every
  unit to remap (`L.device.27`). That needs `vtd-n150` slice 1 on the box,
  so the driver's first boots poll (§3.4) until it lands.

## 5. What the certified item must review

| # | Change | Ring | Points |
|---|---|---|---|
| K1 | `vtd-n150` on the box (designed, reviewed OK IF; on `main` since 2026-10-17, 16e113583) | core | not counted: its own row |
| K2 | `dmar0` translating: an RMRR identity domain for `00:02.0`, refused when it overlaps usable RAM, never detached; the driver's pins added to it (`vtd-design.md` §3.9(b)) | core | 5 |
| K3 | A render-only chardev driver: devmgr's `Gpu` kind for Intel, the ADL-N match under `ferrix.intelgpu`, a HELLO of `RENDER_MINOR` alone, the budget sized for an iGPU | load (chardev), devmgr outside | 3 |
| K4 | The screen's hand-over: under `ferrix.intelgpu`, the function is not yielded, the Intel node may be a copying card (`display::check`'s rule), and the lent range's GGTT entries and the panic screen's hold are argued | load (display) and item (device yield) | 5 |
| K5 | `DMA_BUF_IOCTL_EXPORT_SYNC_FILE` and `IMPORT_SYNC_FILE` on chardev dmabufs: one fence slot per dmabuf that the serving driver sets with a sync file of its own, and an export that hands out a `sync_file` | load (chardev dmabuf, sync) | 5 |
| K6 | Write-combining VMO mappings for a chardev mmap reply (`MAP_VMO` with `MAP_WRITE_COMBINING`, refused today) | item (user memory types) | 2 |
| K7 | Client-page pins for `I915_GEM_USERPTR` (`request_pin`, not built; designed in `docs/NVIDIA.md` §4.3) | load | 3, only if a gate needs it |

The driver itself, Mesa, and the uAPI front end are ring 3 and outside the
item. `check-item-boundary.py` gains a line refusing any path under
`src/kernel` that names `i915`/`xe`/`intel-xelp`, as it does for `nvidia`.
It lands with K3 or before. Their review asks for what CONVENTIONS.md
lists: negative controls that fire, traced `unsafe`, coverage carried.

### 5.1 The consultant's design review (2026-10-18, ledger line 2352)

The certification consultant reviewed version 2's K2 to K7 and D4. The
verdicts, with their conditions, are binding on the code that follows:

* **D4, the isolation rule: OK IF (a) to (d)**, folded into §4.4. K2
  before M2 is not required.
* **K2 (core): OK IF (1) to (7), to be built only after K1 (`vtd-n150`)
  lands.**
  1. Its own design note in `vtd-design.md` §3.9(b), reviewed at code
     review, with ids reserved first.
  2. The identity domain maps exactly the RMRR's pages. It is refused
     (function left untranslated, DEGRADED, said) when the RMRR overlaps
     usable RAM by the memory map or is not page-aligned. Host-tested on
     `box-2026-10-17/DMAR.bin` and on malformed tables.
  3. The RMRR's frames are reserved from the frame allocator for the
     boot's life.
  4. A driver pin that overlaps the RMRR is refused, and an unpin can never
     remove an RMRR entry. Each is a check with a control.
  5. Never detached means across driver restarts too. The pin quarantine
     (a3f23da4) applies to the driver's pins in this domain, and a restart
     re-attaches nothing.
  6. A boot check under QEMU's intel-iommu with an RMRR (by the patch route
     if needed). If that cannot be built, host tests plus a BACKLOG row for
     the box run.
  7. Coverage carried, and `unsafe` traced.
* **K3 (load: chardev; devmgr outside): OK IF**
  1. A render-only HELLO is checked in the chardev core's code, with minor
     numbering not keyed to NVIDIA's 195 layout (render minors as Linux's
     128 and up), and a check that no `card0` is made.
  2. The budget may vary with the GPU kind, provided the kind is decided
     by the kernel-visible match (vendor and class of the published node),
     never by what the driver says.
  3. The bound is kernel-side and does not rely on devmgr: a stated
     fraction of usable RAM with an absolute cap, at most one half of
     usable RAM above the watermark. Pinned frames are charged to the
     driver's job, refusal fails closed (`EDQUOT`), there is a check at
     the cap with a control, and MEMORY-AND-TIMING states the formula.
  4. The `check-item-boundary.py` line lands with K3 or before.
* **K4 (load: display; item: the device yield): OK IF**
  1. The yield exception is keyed to the kernel option and the node's
     identity (Intel, class 03, the function holding the framebuffer),
     never to a driver's request.
  2. The kernel **refuses FLR and any device-reset call** on that function
     while it holds the framebuffer: enforced, with a check and a control,
     not only the driver's promise of engine resets.
  3. `display::check`'s copying-card rule widens to that node alone, by
     identity, with a control.
  4. This document and `DISPLAY.md` state that the panic screen's
     visibility under `ferrix.intelgpu` depends on the driver keeping the
     lit plane's GGTT entries, so the kernel does not claim it. The
     kernel's write-combining hold on the framebuffer pages is unchanged.
  5. Under K2 the framebuffer's pages are inside the RMRR identity domain,
     or the design says how the plane's scan-out is reached.
* **K5 (load: chardev dmabuf and sync): OK IF**
  1. Ledger 647's S-rules apply unchanged: only the serving driver
     signals, a dead driver's fences signal with an error, and nothing
     reaches a process that is not waiting.
  2. Only the dmabuf's serving driver sets its fence slot. A client's
     `IMPORT_SYNC_FILE` is passed to the serving driver as data, and never
     makes the kernel or another client wait on it.
  3. `EXPORT` installs a `sync_file` that snapshots the slot at the call,
     as Linux does.
  4. The slot's lock is a stated leaf, bounded, in MEMORY-AND-TIMING.
  5. chardev checks for export, import, a dead driver, and a foreign
     driver's attempt to set the slot, each with a control.
* **K6 (item: user memory types): OK IF**
  1. WC only for a VMO in the serving driver's own table, and only on
     x86-64 at first. Other architectures refuse, as today, until each
     one's attribute (Normal-NC) is argued.
  2. The memory-type aliasing argument is written into the requirement's
     rationale. The frames stay write-back in the direct map while a user
     mapping is WC (the SDM's aliasing rules and i915's own practice on LLC
     parts). The kernel never relies on a coherent read through the alias.
     WC buffers are drained (an `sfence` or a named serialising step)
     before frames of a WC-mapped VMO are unmapped and reused.
  3. A check that a non-driver VMO, or a non-x86 boot, refuses
     `MAP_WRITE_COMBINING`, with a control.
* **K7: NOT YET, by design.** Deferred until a gate needs it, and then
  reviewed on its own against `NVIDIA.md` §4.3.
* **Ids.** Reserved per K item (K2 core `L.iommu`; K3 and K5 `L.object` or
  chardev rows as each requirement lands; K4 item; K6 item) in **one
  docs-only reservation landing before any code**. None for K7 now.
* **C1, answered (the kernel side, K3, landed caf25c0d5).** The chardev
  core takes replies in any order: `chardev_reply` looks a request up by
  its id, so any outstanding request may be answered at any time, once.
  A second reply to an id, or a reply to an abandoned request, is
  `BAD_STATE`. A signal to a client whose request the driver has is told
  to the driver by an `INTERRUPT` (HELLO version 2, 2026-10-24, ledger
  3471): the driver answers a held wait `-ERESTARTSYS`, so the client's
  handler runs and the call is made again, and lets running work finish,
  whose answer the client waits for. A request still queued, for a
  driver of either version, is taken back and the call made again after
  the handler (`ERESTARTSYS`, 2026-10-25, ledger 4304), as Linux restarts
  a call that changed nothing; `EINTR` stays for a request a version-1
  driver has read and for a process that is ending. At most 256
  requests are outstanding per control, deferred `GEM_WAIT` and
  `SYNCOBJ_WAIT` replies included, and the 257th is `EBUSY` to the client.
  So the driver's waits are deferred replies within that bound (§4.1), and
  a long wait on a busy node costs other clients room.
* **C2.** The fake back end of `test-intel-uapi` exercises the core
  changes but not the GPU's DMA, so no K2 claim may cite it.

**The order of work** (the coordinator, 2026-10-18): the `intel-xelp` lib
crate and its host tests now; then the reservation landing; then K3, which
M1 needs under `ferrix.intelgpu`; then M0 and M1 on the box.

## 6. What can be tested without the hardware

QEMU emulates no Intel GPU, and nazuna has none (two NVIDIA cards and an
AMD iGPU). So:

* **Host tests** (`cargo test`, CI): every encoder and table above,
  pinned against i915's numbers. The LRC image's offsets, the PTE formats,
  the workaround list with masks, MOCS and PAT. The ELSQ/CSB state machine
  through the submission model, with traces of the CSB events that M2
  records on the box replayed. Every uAPI parser, its layout pinned against
  Appendix A's probe, fuzzed by `intel_uapi` (CI's fuzz job): every
  ioctl, mmap, release and dmabuf event, in sequences, with each file's
  names kept from the others and everything freed with the last client.
* **A fake back end in QEMU** (`test-intel-uapi`, x86-64 KVM): the same
  driver with its GT replaced by a back end that completes every batch at
  once and runs nothing. It answers as `8086:46d4` on a fake node and
  publishes `renderD<N>`. Mesa's anv runs against it with `INTEL_NO_HW=1`,
  so `vulkaninfo` and an offscreen `vkcube` exercise every ioctl of M3:
  objects, mmaps, contexts, VMs, execbuffer, syncobjs, sync files and
  dmabufs, with garbage pixels. That is the gate for the front end, K3, K5
  and K6 on every architecture's runner that can boot it.
* **The kernel changes**: K3 to K6 have QEMU checks as the chardev core's
  have now (`chardev/check.rs`). K2's RMRR domain is host-tested on the
  box's DMAR (`box-2026-10-17/DMAR.bin`). Its boot check needs QEMU's
  intel-iommu with an RMRR, which may need the patch route of
  `vtd-design.md`.
* **On the box only**: M0 to M5's exits. Forcewake, the fuses, the GGTT,
  every command executed, interrupts, resets, RPS, and every picture.

## 7. Milestones and points

| Slice | What | Points |
|---|---|---|
| **M0** | Linux reference on the box (needs a BOX-HOLDER slot): the inspection Linux with `i915.ko` and `tgl_guc_70`/`tgl_huc`/`adlp_dmc`. Record dmesg, `i915_engine_info`, `i915_gpu_info`, the fuses, RP0/RPn, and the plane's surface and its GGTT entries. Then boot with `i915.enable_guc=0` and run `vulkaninfo` and `vkcube` on anv, to show execlists work on ADL-N | 2 |
| **M1** | **The device answers.** devmgr starts the driver (K3's match). BAR0 mapped, forcewake taken with acks, the identity read: 24 EUs and the DSS mask, CS timestamp frequency, RP0/RPn. The GGTT walked read-only, with the plane's entries found. One `intel:` line on the box's log per fact, compared with M0 | 5 |
| **M2** | **A GPU command executes.** The driver's GGTT range, a 4-level PPGTT, PAT and MOCS, the workaround lists read back, RCS0's ring and LRC with the recorded default image, an execlist submission and its CSB. Then `MI_STORE_DWORD_IMM` into a pinned page, a `XY_FAST_COPY_BLT` on BCS0, and a batch from a PPGTT. Completion by MSI, or by the bounded poll, both counted. A deliberately hung batch is reset and banned | 16 |
| **M3** | **anv's `vulkaninfo`.** The front end of §2.1, syncobjs and sync files, `renderD<N>`, the fake back end and `test-intel-uapi` (§6), anv and iris extracted from the pinned debs. Exit: on the box, `vulkaninfo` names "Intel(R) Graphics (ADL-N)" through anv, and `eglinfo` names iris. Needs K2, K3, K5 (K6 if anv maps WC) | 18 |
| **M4** | **`vkcube`.** Several contexts and VMs, implicit sync on shared objects, dmabufs to hyprix (`zwp_linux_dmabuf_v1`) or the WSI's copy path (`MESA_VK_WSI_DEBUG=sw`), RPS and RC6, recovery under `GET_RESET_STATS`. Exit: `vkcube` turning in a hyprix window on the box, `glmark2-es2-wayland` on iris, and an offscreen frame's hash within range | 12 |
| **M5** | **Endfield's renderer.** DXVK on anv in Wine, presenting through yserver by the WSI's copy path (no DRI3 yet, `docs/STEAM.md`), the pin budget for a game's working set, and Mesa's shader cache on `/data`. Unity's *Spaceship Demo* (`test-unity`) first, then the GRYPHLINK launcher's Qt UI and the game. Exit: frames per second against lavapipe's on the same scene, and the load average | 14 |
| **M6** | **The screen.** K4: `card0` from the Intel driver over the lit plane, efifb's role taken, flushes by BCS blit | 6 |

* **Kernel (§5):** K2 5, K3 3, K4 5, K5 5, K6 2: **20 points**, plus K7's
  3 if a gate needs userptr. K4 belongs to M6; the rest are on M3's path.
* **Driver and gates:** M0 to M5 come to **67 points**, and M6 to 6.
* **In all, to Endfield on anv: about 82 points** (M0 to M5, 67, and K2,
  K3, K5 and K6, 15). With the screen (M6 and K4) about 93, and about 96
  with K7. That is against
  the 150 to 250 first guessed, and 200 to 300 for a port (§3.5).

M2 is the widest estimate. A wrong context image or a missing workaround
shows up as a GPU that does nothing, and the first signal is an empty CSB.
M0's register dumps are what M2 is compared against. M5 is the next widest:
it is where Mesa's real use of the uAPI meets corners the fake back end
never reached.

**Order.** M0 first, because it decides execlists on real hardware for 2
points. M1 and M2 can run on the box before VT-d translates (§4.4). M3
waits on K2, so `vtd-n150` and its slice 2 are on this path's critical line
and should be started with M1. K5 and the fake back end can be built beside
M1 and M2, without the box.

## 8. Risks

1. **Execlists on ADL-N** have a defect i915 hides because it uses GuC by
   default. M0 tests that first. If it holds, GuC submission becomes a
   slice of about 10 points (firmware load through the GGTT, CT, ADS).
2. **VT-d on the box** (K1, K2). Translation for `00:02.0` is the item's
   hardest change here. If the RMRR identity domain breaks the firmware's
   scan-out, the box's screen goes dark. `ferrix.vtd=off` (`vtd-design.md`
   §3.10) is the way back.
3. **MSI on the box** has never arrived for any driver (`docs/N150.md`
   §13). The driver polls, at a bounded rate, until it does. Frames still
   work, at some cost in latency and power. Corrected 2026-11-11: the
   GPU's MSI did arrive, about 18 times a boot, and then never again. The
   master interrupt is a level and the vector takes a message as it rises;
   the handler's master off and on is what makes it rise again. The driver
   ran the handler and then acknowledged the vector, so a message the
   master-on sent before the acknowledgement was folded into the delivery
   being answered (`object/interrupt.rs`), and the master stood raised for
   the rest of the boot. Every completion and every refill of the ports
   then waited for the 1 ms poll: with Endfield the engine stood still
   about 50 times a second for 0.8 ms each, 4 % of its time (`ran` 96 %
   where Linux's is 99 %). `XelpBackend::service` now runs the handler,
   acknowledges, and runs the handler again, and runs it at every deadline
   too; the box then takes about 100 interrupts a second under the game
   and `ran` reads 99.9 % in a steady second.
4. **Mesa's corners.** anv on i915 may use an ioctl path no grep found:
   `CONTEXT_IMAGE`, TR-TT register writes for sparse, OA. Each one meets a
   loud refusal that names the ioctl and parameter (`intel: unserved …`).
   Missing ones are added as M3 to M5 find them. `ANV_DEBUG=no-sparse` and
   `INTEL_DEBUG=noccs` are the fallbacks when sparse or compression turns
   out to be the cause.
5. **Memory.** The iGPU has no memory of its own: every buffer is pinned
   RAM, with no shrinker. N0f's budget (an eighth of RAM, at least 1 GiB,
   sized for `nvrm`) is too small for a game on 16 GB. The `Gpu` kind
   needs a larger budget for an integrated part, and the 16 GB box has no
   swap (`docs/N150.md` §6).
6. **Speed.** 24 EUs at up to about 1 GHz are well under Endfield's
   minimum (a GTX 1060). The goal is to take the load off the cores and
   keep Qt's UI responsive, not to make the game playable. M5 records
   frame rates against lavapipe's.
7. **The anti-cheat.** A GPU driver changes nothing ACE is shown beyond a
   real Intel device's identity through Vulkan. Nothing in this design is
   built to disguise anything (`docs/N150.md` §8).

## 9. Decisions for the customer

* **D1**: a new Rust driver, not a port of i915 (§3.5). **Decided** by the
  customer on 2026-10-18, with the i915 uAPI (D2), following i915 file by
  file (§3.6).
* **D2**: the i915 uAPI, not xe (§2). **Decided** 2026-10-18.
* **D3**: execlists, no GuC, decided again after M0 (§3.2).
* **D4**: the order M0, then M1 and M2 on the box untranslated, with M3
  waiting on `dmar0` translating (§4.4). This is subject to the
  consultant's verdict.

## 10. Where it stands

**A game's frame shown from its own buffer (2026-10-22, branch
`scanout`).** A fullscreen game's frame still cost two processor copies
after the one below: hyprix's of the client's buffer into its dumb buffer
(the frame line's `surface`, about 5 ms on the box) and this driver's card
copy into the lit plane's window (`flip`, about 5 ms). Now hyprix hands
`card0` the client's dmabuf itself (`PRIME_FD_TO_HANDLE`, `ADDFB2`,
`PAGE_FLIP`) when it is the only thing on the screen, and this driver's
card copies straight from it: one copy a frame (`docs/DISPLAY.md` §8.2;
the consultant's verdict, ledger line 3108). The card also no longer
copies a flipped frame twice (SCANOUT then FLUSH). hyprix says `hyprix:
Virtual-1: scanning out client <pid>'s surface <id> (1920x1080)
directly` when it starts, and why when it does not. `gem::SCANOUT` stays
`false`: the buffer is read by the processor through the LLC and no plane
scans it. Pointing the plane at the object itself is the next step.

**A game's frame composited from its own buffer (2026-10-22, branch
`zc-intel`).** With DRI3 on, a frame still took four CPU passes after anv
drew it: yserver filled its pixmap from the client's buffer, copied the
pixmap into the window's backing, read the backing back into `wl_shm` and
hashed its rows, and hyprix composited the `wl_shm` copy. Now a
whole-window `PresentPixmap` of a LINEAR DRI3 buffer is not copied: the
window's backing is owed it (yserver's `kms/render/wl_direct.rs`, settled
the moment anything reads the window or a present that cannot go direct
writes it), and yserver attaches the client's buffer to the window's
surface as a `zwp_linux_dmabuf_v1` buffer (`wayland/direct.rs`). hyprix,
drawing in software, offers that global beside an Intel render node as it
did beside NVIDIA's and composites straight from the mapped buffer
(`dmabuf.rs`); its once-a-second line `hyprix: zero-copy frames N of the
last M` and yserver's `yserver: zero-copy frames N` say it happened.
`YSERVER_WAYLAND_DIRECT=0` turns it off. `gem::SCANOUT` stays `false`:
hyprix reads the buffer with the CPU through the LLC, and nothing scans it
out.

**DRI3 and Present through yserver, and an empty slot's fence imported
(2026-10-21).** yserver's card-less Wayland server gives X clients DRI3 on
the render node `YSERVER_DRI_RENDER_NODE` names, while it renders on
lavapipe, so anv presents with Mesa's DRI3 WSI rather than the software
copy (`MESA_VK_WSI_DEBUG=sw`), and Present's completion events move the
present ids: `d3d11-triangle` through DXVK on anv over the fake back end
presented 2250 frames in 30 s at the Present clock's 75 Hz with neither
`MESA_VK_WSI_DEBUG=sw` nor `dxgi.syncInterval = 0`, and `vkcube` its 300.
Its first `vkAcquireNextImageKHR` had failed `VK_ERROR_UNKNOWN`: Mesa
imports each image's implicit fence, `EXPORT_SYNC_FILE` of its dmabuf, into
the acquire semaphore (`wsi_create_sync_for_dma_buf_wait`), and an empty
slot exports the kernel's signalled fence, which `chardev_sync_resolve`
refused as no fence of the driver's, so `SYNCOBJ_FD_TO_HANDLE` answered
`EINVAL`. Resolve now answers that fence, and only it, as signalled with
cookie 0 (`interfaces/chardev/sync.rs`, checked at boot in S9).
`gem::SCANOUT` stays `false`: yserver copies a client's buffer into its own
image, by lavapipe's import where the pitches agree and from a read-only
mapping where they do not, and hands hyprix `wl_shm`, so no client buffer
reaches a plane. It turns `true` when a buffer is handed to a plane, by
hyprix's direct scan-out or by a Present flip.

**M5's box run prepared: the launcher on lavapipe, only the game on anv
(2026-10-21, `tools/common/n150/endfield/`).** On the box the GRYPHLINK
launcher froze after its first frame on anv and works on lavapipe, so the
first GPU run keeps it there and puts only `Endfield.exe` on the Intel GPU.
Environment cannot split them: Proton's `WINEDLLOVERRIDES` beat the
registry's AppDefaults, every Wine child inherits the launcher's environment,
and the Vulkan loader's per-application settings key on the Unix executable,
which is Wine's for all of them. DXVK's configuration file can (DXVK 3.1.1,
`util/config/config.cpp`): it is `$DXVK_CONFIG_FILE`, else `dxvk.conf` in the
current directory, not the exe's; a line `[Endfield.exe]` makes the lines
after it apply only to the program of that file name, exact and
case-sensitive; and `dxvk.deviceFilter` is the file's form of
`DXVK_FILTER_DEVICE_NAME`, a substring of the Vulkan device name, which the
environment variable overrides. So `ef-player-anv.sh` lists both ICDs and
writes `dxvk.deviceFilter = llvmpipe` for every program, then
`[Endfield.exe]` with `dxvk.deviceFilter = Intel`, `dxgi.syncInterval = 0`
(the present-wait hang) and DXVK's HUD. `$DXVK_CONFIG` is parsed after the
file with its section reset, so what Proton appends there stays global.
Wine's fps channel is turned on for the game alone with a per-process
`WINEDEBUG` (`-all,Endfield.exe:+fps`, which this Wine honours: one
`win32u_vkQueuePresentKHR ... @ approx N fps` line about every 1.5 s).
`ef-gpu-run.sh start` sets the game to 1280 by 800 and Unity quality 0
(`ef-settings.sh`, backup first), starts `ef-fullscreen.sh` and the
launcher, and every 15 s says the game's process, whether it holds the
render node, its window, the device DXVK chose in each program's log, and
the last fps line. In QEMU over the fake back end (`test-dxvk`'s window
boot with the scripts carried, scratch, not landed), two copies of
`d3d11-triangle.exe` named `Games.exe` and `Endfield.exe` ran at once:
Games chose llvmpipe and skipped anv by the filter, Endfield chose
"Intel(R) Graphics (ADL-N)" and skipped llvmpipe, only Endfield's fps lines
were written, both `Z:/...` and Unix paths worked for `DXVK_CONFIG_FILE`,
and the watcher made one window full-screen and then left it. Every DXVK
process holds `renderD128` open in the split, because anv enumerates its
device in each; only the game draws on it.

**The box hangs under `ferrix.intelgpu` (2026-10-19, branch `igpu-hang`).**
Booting the box with `ferrix.intelgpu` hard-hung it twice, with no panic and
no timed reset, and the RAM log was lost to the power cycle: on 2026-10-18 on
the box's own older M1, and on 2026-10-19 on checkpoint 1 of `ef8325d2f`. The
driver now says each step before it takes it (`intel: step N (Name): what`,
numbered in `drivers/gpu/intel/src/steps.rs`, 1 to 9 M1 and 10 to 22 M2), and
two command-line words, read from `/proc/cmdline`, find the step on the box:
`ferrix.intelgpu.stop=N` stops before step N and stays (`stop=1` starts the
driver and touches nothing, which splits the kernel's part from the
driver's), and `ferrix.intelgpu.trace` says every register access and every
GGTT entry written before it is made. The kernel draws a program's console
lines under `ferrix.fbcon` before the write returns, with the
write-combining buffers drained, so a photograph of a hung box shows the last
access asked for. Three changes found by reading, each to do as i915 does:
the `WOPCM` registers (GT domain) are read under forcewake, not before it;
`TIMESTAMP_OVERRIDE` (0x44074) is read only when `CTC_MODE` names the divide
logic; and the driver no longer exits after a failure once it has the device,
since devmgr's quiesce would then turn 00:02.0's bus mastering off under the
plane the firmware lit (i915 turns the display off before
`pci_disable_device`). Whether a hang can starve the timed reset: it can.
The reset is `/etc/reset-after.sh` exiting, so it needs the scheduler, the
root's disk driver for the commit before the reset (`power::finish`), and
init itself. One processor stalled on an unanswered read stops only itself
until another waits on it; a TLB shootdown then panics with FX-0001 within
ten seconds, and `ferrix.panic=reset` resets ten seconds later, with no lock
taken (`panic/reset.rs`). That no reset came at all means more than one
processor stopped, no shootdown came, or the reset's own port writes could
not leave the processor. The box runs are a `docs/BACKLOG.md` row.

2026-10-20: the first cause is confirmed on the box. `/etc/reset-after.sh`
exists only on the drive (`/sysroot/etc/reset-after.sh`), not in the tmpfs
root main's image boots, so `ferrix.init=` fell back to `/sbin/init`: the
desktop, without a card under `ferrix.intelgpu`, so no network and no reset.
The driver now also takes `ferrix.intelgpu.reset=S`: S seconds after boot,
whatever step it is in, it says so and calls `reboot(2)` `RESTART`, which
commits the disks first, as usbdev's restart does. The words are parsed in
`intel-xelp`'s `options`, host-tested. One gap stays in the kernel:
`reboot(2)`'s restart does not write the pstore region back from the caches
before `arch::reset`, as `power::finish` and the panic path do, so the
newest lines of a log it leaves may be lost to the warm reset.

**M2 on the box, and M3's driver wired (2026-10-20, branch `xelp-serve`).**
The box ran main 976e7d9ef under `ferrix.intelgpu`: M1 ("the device
answers", 1,397 ms), then M2's bring-up (PAT read [3,1,2,0,3,3,3,3], GT
workarounds and MOCS none lost, RCS0 and BCS0 resumed with ESR 0 and
RING_EMR 0xfffffffe, a PPGTT walked back), then the first GPU commands on
Ferrix: both default images, the context workarounds read back by SRM,
`MI_STORE_DWORD_IMM` "as written" and the 8 KiB `XY_FAST_COPY_BLT` exact by
hash. Every completion came by the 1 ms poll, none by the MSI. Two faults,
both fixed: forcewake of every domain asked again for the render and GT
domains M1 already held, whose acks cannot clear (`AckNotCleared { domain:
1 }`; only the other domains are asked now), and the screen blit mapped none
of its 32 pages (an eight-entry array in `ppgtt_object`), so it read and
wrote the scratch page. The driver now goes on from M1 to M3: the GT under
`intel-xelp`'s `backend::XelpBackend` on the real platform (`platform.rs`),
and the render node served through `serve.rs` with the MSI on
`serve::KEY_INTERRUPT`; M2's checks run first only under
`ferrix.intelgpu.m2`. The box checkpoint is
`tools/common/n150/intel-m3-checkpoint.sh`, which needs K2 (and K4 for the
box's sshd).

**The GT's frequency and idle power by the host (2026-10-20, branch
`xelp-rps`).** Nothing had written `GEN6_RPNSWREQ`, so the GT sat near RPn
(200 MHz). `intel-xelp`'s `power` now does what i915 does without SLPC:
`gen6_rps_enable` (down timeout, idle hysteresis), `rps_set_power`'s
evaluation intervals and thresholds (95 % up, 85 % down) with
`GEN6_RP_CONTROL`, the first request at RP1, and `gen11_rc6_enable` with the
enable in `GEN6_RC_CONTROL`. The driver reads three more words:
`ferrix.intelgpu.freq=MHz` pins the request (clamped to RPn..RP0),
`ferrix.intelgpu.freqlog` says each second the request, the actual
frequency (`GEN12_RPSTAT1`'s CAGF), the RC6 share and the package's power
from the MCHBAR mirror of RAPL (`PCU_PACKAGE_ENERGY_STATUS`, unverified on
this part until the box shows it moving; the GT's own RAPL plane has no
MCHBAR mirror i915 reads), and `ferrix.intelgpu.freqtest` holds RP1, then
RP0, sampling each, then goes back. The box checkpoint is `intelgpu-m2.sh
BOX freq NAME`.

**RP0 under load (2026-10-21).** The box's first freq checkpoint ran RP1 at
300 MHz, as asked, but with RP0 asked it ran at 350 MHz (`RPSTAT1`
0x0150a86c, CAGF 21). The GT was idle while it was sampled. freqtest now
keeps RCS0 busy during each hold, through the back end, with a spinning
batch (`igt_spinner`: `MI_ARB_CHECK` and a PPGTT jump back to itself, in
a VM and context of its own). The spinner is ended by `MI_BATCH_BUFFER_END`
over its first dword and says whether it ran until then. Each request now
also writes `GEN6_RP_INTERRUPT_LIMITS` as `intel_rps_set` does
(`rps_limits`: the soft maximum, `RP0`, in bits 31:23; the soft minimum,
`RPn`, in bits 22:14 once the request is at or below it). If RP0 still
lands near 350 MHz with the GT busy, what is left is a power or current
limit outside RPS.

**The box's first frequency checkpoint, and what followed (2026-10-21,
branch `intel-rps2`).** Main d9f175677 on the box: pinned at RP1 the GT ran
at 300 MHz, pinned at RP0 (1000) only at 350 MHz (`RPSTAT1` 0x0150a86c),
both with the GT idle, forcewake held and RC6's count standing still; the
package drew about 6 W meanwhile. No freqlog line came, because a
`FX-1006` panic (stage 10's check: devmgr reported nothing within its
20 s patience; not yet read, and not seen on the earlier boots of that
day) reset the box right after the checkpoint. Off-screen `peglgears` on iris went from 11,088 to 13,522 fps
with the request at RP1. Three causes for the 350 MHz were open, and the
checkpoint now tells them apart: the PCU holding an idle GT low (its
requests are written "until it determines the GPU is awake",
`intel_rps_park`), a power or thermal limit (the N150's PL1 is 6 W), or
the PCU's ring frequency table, which i915 writes on every LLC part
(`intel_llc_enable` right after `intel_rps_enable`) and Ferrix did not.
What changed:

* **The ring frequency table** (`intel-xelp`'s new `pcode`:
  `__snb_pcode_rw`, `gen7_check_mailbox_status`, `gen6_update_ring_freq`
  with Gen9+'s ring ratio = GT ratio and no IA ratio) is written after RPS
  comes up, RP0 down to RPn; under `freqtest` it is read back before and
  after as `i915_ring_freq_table` reads it.
* **i915's policy for Gen12 without SLPC** (`power::Rps::evaluate`,
  `park`, `unpark`): `rps_timer` over each engine's time in the ports
  (counted by the back end as i915's busy statistics count it, the context
  going in and out), the busiest in full and the next two by a half and a
  quarter, against 95 % up and 85 % down; `rps_work`'s doubling steps; the
  interval 1 ms after a step and doubling to 20 ms. Idle for 20 ms (one
  longest interval; i915 parks when the GT's last wakeref goes), RPS parks
  at RPn and the next request unparks it at the last request less a step.
  `ferrix.intelgpu.freq=MHz` pins the request, no policy and no park. Not
  here: the client boost to RP0 when a program waits (`intel_rps_boost`),
  which the front end would have to ask for. (The media forcewake i915
  takes around the park's write is no request on Gen12, where no domain is
  `FORCEWAKE_MEDIA`, so the park writes `RPNSWREQ`, a shadowed register,
  alone, as i915 does.)
* **Forcewake per access** (`uncore::AutoForcewake`, i915's
  `__force_wake_auto` and `intel_uncore_fw_release_timer`): once RPS, the
  ring table and RC6 are programmed under the bring-up's hold, the driver
  hands render and GT over to a table-driven wake before each register
  access that needs a domain (a shadowed write needs none), released a
  millisecond after its last use, so the GT can enter RC6 while the driver
  does not touch it. `ferrix.intelgpu.fwhold` keeps the old hold, for a
  box where this misbehaves.
* **The checkpoint samples under load.** `freqtest` runs after the hand-over:
  a line of what may hold the GT low (`GEN6_RP_STATE_CAP` and `_LIMITS`,
  the package's PL1 and TDP from the MCHBAR mirror, its temperature, and
  `RPNSWREQ`, `RP_INTERRUPT_LIMITS` and `RP_CONTROL` read back); then RP1
  and RP0, each pinned and sampled three times idle and five times under
  the driver's own load (the spinner of the paragraph above, moved into
  the back end as `backend::Load`: privileged from the GGTT in a context
  and VM of its own, ended by writing `MI_BATCH_BUFFER_END` over it and
  serviced until it completes, its completion kept from the front end);
  then the
  policy under that load, and idle after it. Each sample says the request,
  CAGF, `GT0_PERF_LIMIT_REASONS` by i915's names (`pl1`, `thermal`, `ratl`
  ...), RCS0's busy share, the PM unit's own busy count, RC6's share and the
  package's watts since the last sample.
* **freqlog** now also says the limit reasons, the busiest engine's share
  and whether the request is pinned or parked.
* **freqlog** since 2026-11-10 also says `ran`, RCS0's share of the second
  on the hardware by its contexts' `CTX_TIMESTAMP` (a game's frame costs
  `ran` x 1000 / fps milliseconds of GPU); `in N runs`, how often RCS0's
  ports emptied; `N interrupts`, the GT's interrupts the driver was woken
  by; the bytes bound so far by GPU page size; and the GEM objects alive
  and pinned.

How to read the next box run: if RP0 under load reaches well above 350 MHz
with `limits none`, the idle GT was the cause, and the policy is what a
game needs; if it stays near 350 MHz with `pl1` (or `pl2`, `ratl`,
`thermal`) set, the package's limit is, which the firmware sets and the
driver does not move; if the ring table read back "before" lacks the
higher rows and RP0 moves only "after", it was the table. RC6 above zero
in the idle samples shows the per-access forcewake working.

**A render-node call that never completes (2026-10-21).** On the box the
GRYPHLINK launcher (DXVK 3.1.1 on anv, immediate present, no present wait)
froze after its first frame. Its main thread spun at full speed, 40 % of
it in the kernel, while DXVK's submit and queue threads, wineserver and
this driver were idle. That is a DXVK resource wait yielding while its
submit thread sleeps in a fence or timeline wait the front end holds. No
present wait is involved. `ferrix.intelgpu.uapitrace` finds that call
without `trace`'s every register access. It says each wait the front
end holds and its answer, each ioctl that fails (a poll's `ETIME`
aside: a success says nothing, so a frame's ioctls do not flood the
console), and, once a wait has gone 2 s unanswered (`fence::STUCK_NS`;
the front end asks to be serviced then), what it waits on: each
syncobj's point, fence and status, the timeline's head and the point
reached, and the requests not yet done with their dependencies.

**What anv's software WSI gets from the mmap path.** Our front end serves
`MMAP_OFFSET_WB` as a cached mapping and `MMAP_OFFSET_WC` as K6's
write-combining one, as asked. anv (Mesa, `anv_bo_get_mmap_mode` on i915
without `set_pat_uapi`, which is ADL-N's case) asks WB for its host-visible
memory on an LLC part, except for memory allocated as `ANV_BO_ALLOC_SCANOUT`
or `_EXTERNAL`, which it maps WC. The software WSI's linear staging buffer
(`wsi_create_buffer_blit_context`) is allocated with
`wsi_memory_allocate_info` chained, which anv marks SCANOUT, so it is mapped
WC, and the WSI's CPU read of each frame (8.7 MB at 1920x1200x4) goes
through WC. That is the research agent's warning, confirmed in Mesa's code.
The fix belongs to the front end (serve a WC request for an object that is
never scanned out on this box, whose GPU access is LLC-coherent at PAT 0,
as cached) or to the WSI's path (the `alloc_shm` host-pointer import, which
needs K7's userptr).

**The front end's fix (2026-10-20): a WC request served cached where the
two cannot be told apart.** `gem::wc_served_cached` answers a
`MMAP_OFFSET_WC` mmap with a write-back mapping when all of these hold: the
part has an LLC the GPU snoops (`gem::HAS_LLC`, which `GETPARAM`'s
`HAS_LLC` reports; every Gen12 integrated part), the object is at the LLC's
PAT index (`I915_CACHE_LLC`, index 0, a new object's), nothing can take an
object to a display plane (`gem::SCANOUT` is `false`: the node is
render-only, yserver's DRI3 copies client buffers and never flips them
(§10, 2026-10-21), the N150's plane scans the firmware's framebuffer), and the object was never exported as a dmabuf. An object set
to `CACHING_NONE` or `CACHING_DISPLAY`, or exported, is mapped WC as asked,
and K6's rule (one mode per object, the first) holds for it. An object
served so keeps its PAT index: a later `SET_CACHING` to another level is
`EBUSY`. When DRI3 or direct scan-out lands, `SCANOUT` turns `true` (or
becomes per object), and an object that may reach a plane keeps WC: the
display engine does not snoop the CPU's caches. The unit tests
`wc_is_served_cached_on_an_llc_part` and `wc_stays_wc_off_the_llc_or_exported`
hold both sides.

**`card0` from the Intel driver (2026-10-20, branch `xelp-card`).** On the
box, M3 passed under `ferrix.efifb ferrix.intelgpu` on main 05b8105c8: the
back end up in 2 ms, `renderD128` published, anv naming "Intel(R) Graphics
(ADL-N)" with Mesa's driver id, iris GL 4.6 and GLES 3.2, and off-screen
`peglgears` at 11,088 fps on iris against llvmpipe's 1,382, with no unserved
call and no hang. But K4 lends the framebuffer to 00:02.0, so efifb's
`card0` is gone and no compositor could start. The Intel driver now serves
`card0` itself, M6's first step and ring 3 only: the lent window (the one
aperture of 00:02.0 that is no BAR, checked to be BAR 2 at the lit plane's
GGTT offset) mapped write-combining, HELLO for one scanout at the plane's
size with `copies` set (the display core's `may_copy_lent`, L.device.48),
and each flushed rectangle copied by the processor, as efifb copies. The
plane, its GGTT entries and the mode stay the firmware's. It is served
beside the render node on the same port (`display::KEY_DISPLAY`, 3), or
alone if the kernel refuses the render node. A blit by BCS0 and flips are
next. The box check is `tools/common/n150/intel-card-checkpoint.sh`.

**M3's hardware-independent part (branch `intel-uapi`, 2026-10-18).**

* **The front end** is `intel-xelp`'s `frontend` module: every ioctl of
  §2.1, the opens, mmaps and releases, and the chardev core's dmabuf events,
  answered as Linux v7.0's DRM core and i915 answer them on Gen12 (each
  function names the one it follows). Waits are deferred replies, at most 64
  at once (C1). A signal is told to the driver (`Frontend::interrupt`),
  which answers a held wait `-ERESTARTSYS` (2026-10-24: before, the core
  abandoned the request without telling it, and an execbuffer it was
  running had its copies refused after its batch was queued, which hung
  Endfield's present thread and, since ec379d638, submitted the batch
  twice). A request abandoned all the same -- its program ending -- leaves
  its wait, so a full table first drops the waits whose requests are dead,
  which a one-byte copy-in from each wait's argument finds (2026-10-21; a table full of
  abandoned waits had answered the next one `ENOMEM`, which Mesa reports as
  `VK_ERROR_UNKNOWN`). An execbuffer that reads or writes a shared object sets its
  dmabuf's slot (ledger 2360). No memory is allocated, so every table has a
  fixed size (`frontend::limits`). The uAPI's numbers and layouts are now
  printed by `probe/i915.c` from the v7.0 headers, and two tests hold
  `uapi.rs` to every line, both ways.
* **The back end interface** (`frontend::Backend`) was agreed with M2
  through main on 2026-10-18: Ok, Hung and Cancelled completions;
  `service`, `next_deadline` and `completed`; `ContextParams`; `bind`
  refusing a PAT index past 3. The front end submits a request only once its
  fences have signalled, in order per hardware context, and unbinds only
  after completion. The serving loop is
  `src/user/system/native/drivers/gpu/intel/src/serve.rs`, which M2's
  `intel` adds to its module tree. Its interrupt goes to the loop's port
  under `KEY_INTERRUPT`.
* **Departures from i915**, each said where it is made: relocations and
  unpinned objects are refused (i915 refuses relocations on Gen12 past TGL
  too). A syncobj cannot be exported as an opaque descriptor, because the
  chardev core has no object for one; that would be a kernel interface, so
  it answers `EOPNOTSUPP` and says so once. A binding over one still in use
  holds the execbuffer, as i915 sleeps, until that one's request finishes,
  then runs it again (until 2026-10-24 it answered `EAGAIN`, which Mesa
  retried at once). Userptr (K7), the legacy mmap,
  pread, pwrite and perf answer `ENODEV`. Every unserved call is said once a
  boot, by name.
* **`cargo xtask test-intel-uapi`** boots `intel-fake`
  (`drivers/gpu/intel-fake`) as `intel`, on a QEMU `pci-testdev` that answers
  as 8086:46d4, class 030000, at 00:02.0 (QEMU patch 0006), under
  `ferrix.intelgpu` with VT-d translating. The volume is
  `fetch-intel-uapi.sh`'s: Debian 13's Mesa 25.0.7 with anv and iris kept.
  In its first passing run the kernel published `renderD128` (K3).
  `vulkaninfo --summary` named "Intel(R) Graphics (ADL-N)" with
  `DRIVER_ID_INTEL_OPEN_SOURCE_MESA` and exited 0, after anv's
  dmabuf-sync-file probe (K5). `vk-offscreen` made a device, an image and a
  mapped buffer, submitted a clear, waited on its fence and read back. Its
  pixels were wrong, as they must be on a back end that runs nothing.
  `eglinfo -B -p surfaceless` named "Mesa Intel(R) Graphics (ADL-N)" for GL
  core, compatibility and ES, and exited 0. The run said no `unserved`
  line. Only that gate's image may carry the fake: xtask refuses an `intel`
  that is `intel-fake` in every other image. It is never cited for K2 (C2).
* **GBM** on the render node fails, because GBM wants a card node. That is
  M4's business, through the WSI.
* **The box checkpoint** is `tools/common/n150/intel-checkpoint.sh
  [BOX]`. It runs anv's `vulkaninfo` and iris's `eglinfo` on the box's
  running Ferrix, from the same Mesa copied to `/tmp`, and keeps the output in
  `~/.local/share/ferrix/n150-linux/evidence/`. Until K2 translates 00:02.0
  and M2's `intel` serves the node, it records the kernel's refusal.
* **Left for M3's exit**: M2's back end behind `serve.rs`, K2, and a box run.

2026-10-18, later: the customer decided D1 and D2, and §3.6 was added (the
i915 file to Rust module mapping and what is left out). The consultant's
design review is in (§5.1, ledger 2352). The lib crate `intel-xelp`
(tables, encoders, parsers and their host tests, no I/O, no item change) is
started on branch `intel-xelp`. Its tables are generated from i915 files
vendored under the crate's `i915/` by `tools/common/gen/gen-intel-xelp.py`.

**M0 is done (2026-10-18, on the box's inspection Linux, Linux 7.0.0-29 and
Mesa 26.0.8; raw output in `~/.local/share/ferrix/n150-linux/intelgpu-m0/results/`).**

* **Default i915 on ADL-N is GuC.** GuC 70.49.4 (`tgl_guc_70.bin`), HuC 7.9.3
  authenticated, "GUC: submission enabled", SLPC and RC by GuC. Linux drives
  the iGPU's VT-d unit ("VT-d active for gfx access").
* **Execlists work.** After an FLR, i915 with `enable_guc=0` initialised with
  "GuC disabled" and no hang. anv's `vulkaninfo` named "Intel(R) Graphics
  (ADL-N)", and `vkcube --wsi display` drew 600 frames in 13.6 s, the same as
  under GuC. Both are bound by the panel, not the GPU. D3 stands.
* **The WOPCM lock.** Once GuC has run, the GuC WOPCM registers stay locked
  until the device resets. i915 then refuses execlists (`__uc_check_hw`,
  "Enabling uc failed (-5)", the GT wedged), and a PCI FLR clears it. So
  the driver checks `uc_is_wopcm_locked` first ([`uc`](../src/lib/drivers/gpu/intel-xelp/src/uc.rs)).
  On a warm boot after an OS that ran GuC (the inspection Linux does), it
  needs an FLR. That is fine for M1 to M3, which run without `ferrix.efifb`.
  Under K4, where the kernel refuses FLR while the plane is the screen, a
  locked WOPCM means the driver must say so and stop, and the screen stays
  the firmware's. The consultant's K4 (2) is to be read with this case in
  mind.
* **The GT.** 1 slice and 2 dual-subslices (mask 0x3), each with 12 EUs
  (mask 0x3f3f, EU pairs 3 and 7 fused off), so 24 EUs. Slice power gating
  only. RPn 200 MHz, RP1/RPe 300 MHz, RP0 1000 MHz. The engines are rcs0,
  bcs0, vcs0 and vecs0: **vcs2 is fused off** on ADL-N, so the driver
  applies `engine_mask_apply_media_fuses` and does not assume `adl_p_info`'s
  list.

**M2's code is built, not yet run on the box (2026-10-18, branch `xelp-m2`).**
`intel-xelp` holds the 4-level PPGTT (`ppgtt`, `gen8_ppgtt.c`), binds into
the driver's own GGTT window with each entry read back, the PAT and MOCS
read back, execlists' ports and CSB (`process_csb`, `wa_csb_read`), contexts
from a recorded default image (`submission`, `lrc_init_state`), the context
workarounds read back by SRM, and one engine's reset with the hung context
skipped, banned and replayed (`reset`, `intel_reset.c`). They run on a model
of the engine's execlist port in host tests (51). The driver goes on from
M1's lines to M2 under `ferrix.intelgpu`, in four checkpoints the box runs
one at a time (`m2::CHECKPOINT`, built by
`~/.local/share/ferrix/n150-linux/intelgpu-m2-build.sh` and run by
`intelgpu-m2.sh BOX_ADDR cpN`, which prints what each proves): 1 the PAT,
MOCS, workarounds, engines and a PPGTT read back; 2 the default images and
`MI_STORE_DWORD_IMM`; 3 the blits (one onto the lit plane, hashed, left on
the screen for a photograph) and a PPGTT batch; 4 a hung batch reset and
banned. Every completion is counted as seen by interrupt or by the 1 ms poll.

**The kernel items (intel-gpu-kernel).** K3 landed in caf25c0d5 (ledger
2356): `ferrix.intelgpu`, the render-only HELLO, the refusal of every node
while 00:02.0's DMA is untranslated, and the iGPU's own pin budget. Its box
evidence is a `docs/BACKLOG.md` row, owed with M1. K5 is on branch
`intel-k5` and awaits the consultant (its request is
`~/.local/share/ferrix/n150-linux/intel-gpu-k5-review-request.md`). It adds
one fence slot per dmabuf, set only by its own driver with
`chardev_dmabuf_fence` (0x1065). `DMA_BUF_IOCTL_EXPORT_SYNC_FILE`
snapshots the slot. `IMPORT_SYNC_FILE` reaches the driver as
`Op::DmabufImport` (dmabuf cookie in `arg`, flags in `cmd`, the fence's
kind in `pages`, its cookie or status in `file`), and the driver answers it
as an ioctl. **The driver's contract (ledger 2360).** The slot stands for
the driver's latest queued GPU access of any kind to the buffer, reads
included. So the driver sets it with `chardev_dmabuf_fence` for every
execbuffer that reads a shared object, as well as for every one that writes
it. A fence exported for READ or for WRITE then waits for both, which is at
least what Linux's reservation object gives. K6 is on branch `intel-k6`: an
mmap answer of `MAP_VMO | MAP_WRITE_COMBINING` makes the driver's own
anonymous VMO write-combining for every user mapping of it from then on.
This works only on x86-64, only before anything maps the VMO, and only for
a VMO the driver never copies with `vmo_read`/`vmo_write` (both are
`BAD_STATE` for it). Elsewhere the program's mmap is `EIO` (L.user.132-133).
K4 is on branch `intel-k4`. Under `ferrix.efifb ferrix.intelgpu` the
framebuffer is lent to 00:02.0's own node: an aperture of the visible
lines, which the driver maps with `io_mapping_map_combining`. The function
is not yielded, the driver may be given a copying card, and every
configuration write to the function is refused while it holds the
framebuffer (`DISPLAY.md` §8.1, L.device.46-48). Since the kernel refuses
the FLR that M0 found the WOPCM lock needs after a warm boot from a
GuC-running OS, a driver finding the WOPCM locked under K4 must say so and
stop, and the screen stays the firmware's. **Under K2** the lit plane
scans out of stolen memory, `0x7c000000`-`0x803fffff` on the box, which is
the RMRR. The aperture the kernel lends is a GGTT window onto it. So K2's
identity domain covers the plane's own reads, and the lent aperture is a
CPU mapping that no domain needs to cover (the consultant's K4 (5)). K2
waits for vtd-n150.


2026-10-18: this design, on branch `intel-gpu-design`, docs only. Nothing
is built. Nothing has run on the box: it was held by `fxvalidate`, and the
inspection Linux of 2026-10-16 had no `i915.ko` loaded (simpledrm only),
so its dmesg holds no GPU facts beyond `lspci`. The design goes to the
certification consultant for a design review of K2 to K7
(`~/.local/share/ferrix/n150-linux/intel-gpu-review-request.md`). The
references are fetched to `~/.local/share/ferrix/intel-gpu-ref/linux` (the
v7.0 tag, sparse: `drivers/gpu/drm/{i915,xe}`, `include/uapi/drm`,
`include/drm/intel`, 37 MB). Mesa 26.1.0-devel is in
`~/aosp17/external/mesa3d`.

## 11. A driver started again

Version 1, 2026-10-22, asked for by the customer after `kill -9` of `intel`
under Endfield on the N150: "get the driver back up after a crash". The
customer's order (2026-10-22): first the quick fix, at the level Fuchsia's
Magma reaches -- the driver started again, the GPU reset before the new one
takes it, every client told its device was lost, nothing hanging -- built
here (branch `gpu-restart`); then a plan, with no code, for the opaque
crash mode, in which a driver's death is all but invisible and everything
stays out of the kernel (§12, branch `gpu-opaque-design`).

### 11.1 What the box showed, and why

On main 48d0efdc5, `kill -9 4` (pid 4 was `intel`) printed `devmgr   the
driver of 0x00000010 ended with status 137; the device is quiesced` and
nothing after it. Each piece:

* **No restart.** devmgr's table makes the Intel GPU's driver a
  `Kind::Engine`, and `restarted` (`devmgr/src/main.rs`) named only display,
  sound, network, input, disk and a PCI bus host. The policy was
  `Restart=no` and the device stayed quiesced, its bus mastering off.
* **card0 and renderD128 gone.** Both are the driver's: the render node
  through the chardev core, card0 through the display core as a copying
  card (§10, `xelp-card`). Each core unpublishes its nodes when the
  driver's control channel closes, as for every driver.
* **The game's calls.** The chardev core answers every file of a dead
  driver `ENODEV`, for good, and wakes every waiter with it (its N9). Mesa
  turns that into whatever the call returns on failure: a failed
  `GEM_CREATE` is `VK_ERROR_OUT_OF_DEVICE_MEMORY` (the `vk result -2` the
  box printed for image creation), a failed `SYNCOBJ_RESET`
  `VK_ERROR_UNKNOWN`, and a failed execbuffer or wait
  `VK_ERROR_DEVICE_LOST` (`vk_queue_set_lost`). Linux answers an unplugged
  card the same way. Nothing in the kernel hangs: `test-restart --boot
  intel` shows a waiting `vkWaitForFences` woken with `DEVICE_LOST`.
* **sessiond's 105 lines.** hyprix looks for a lost card every 250 ms
  (`backend.rs`, `RETRY`), and under sessiond each look is a request that
  sessiond refused with `ENOENT` and logged. Not a spin, but a log line
  four times a second for as long as the card is gone.
* **The sluggish box and the ssh timeout.** Not reproduced on QEMU. What
  was found: hyprix wakes at the screen's refresh while its card is gone
  (`owed` stays set by `drew.waiting`), which is cheap; the dead driver's
  pins stay quarantined, charged to nobody, until a next HELLO that never
  came, which on the box held Endfield's GPU memory (up to `2B`, half the
  RAM above the watermark, `object::pin`) while the game's own mappings
  held the same frames; and every console line is drawn under
  `ferrix.fbcon` before its write returns (§10), so a client that logs each
  failed call (DXVK does) slows every writer. The box run in §11.3 measures
  which it was.
* **The hardware.** With no driver, 00:02.0's bus mastering stays off
  (devmgr's quiesce), so the display engine stops fetching the plane the
  firmware lit. A new driver must also find the GT as the dead one left
  it: RCS0 and BCS0 pointed at its status pages, perhaps still running its
  contexts, whose pages the kernel gives back at the new HELLO.

### 11.2 The fallback, built: started again, `DEVICE_LOST`, never a hang

* devmgr starts a **PCI engine's driver again** as it does a PCI bus
  host's, with the same budget of eight and no delay (`restarted`), and
  takes it at its word on a restart as at boot. The DK1's GC400 is not,
  until that is tried on the board.
* The new driver **first releases any forcewake it inherits** (M1's step
  4, `uncore::fw_domains_sanitize`): a driver killed while it held render
  and GT forcewake leaves the requests and their acks set, because the
  hardware keeps them and the death's quiesce does not touch them, and the
  next driver's first get waited for an ack that never cleared (the N150,
  2026-10-23: `forcewake failed: AckNotCleared { domain: 1, ack: 1 }`,
  then no render node). As i915's `forcewake_early_sanitize` does at every
  load, every present domain's request bits but bit 12 are cleared
  (`fw_domains_reset`, `WaRsClearFWBitsAtReset`) and each ack must read
  clear, with the fallback kick, before the first get. One found set is
  said: `intel: forcewake 0x… was held by a previous driver; released`.
  **It fails closed**: an ack that never clears stops the driver at
  `Forcewake` before it touches the GT, so no HELLO is sent and the dead
  driver's pins stay quarantined. A cold GT reads every ack clear, and the
  write changes nothing.
* The new driver **resets every engine it inherits**: `XelpBackend::new`
  reads each engine's `RING_HWS_PGA` first, and one that is not 0 was
  brought up by a driver since the last reset, so it is reset by its
  domain alone (`intel_engine_reset`) before anything is written. That is
  i915's `intel_gt_sanitize` by engine, never `GRDOM_FULL`, which keeps the
  display (§4.3, `reset.rs`). A cold boot reads 0 and resets nothing, so
  the first start is unchanged. The driver says `intel: rcs0 was a previous
  driver's (status page 0x…); reset alone before bring-up: done`. Every
  engine is looked at, not only the two this driver runs; a video engine
  has no reset domain here and was never this driver's, which the line
  says. **It fails closed** (the consultant's condition 1, ledger 3148): an
  inherited engine whose reset fails stops the bring-up before anything
  else, the driver says `an engine a dead driver left running could not be
  reset` and exits with status 14 (`Step::Inherited`), so no HELLO is sent,
  the kernel keeps the dead driver's pins quarantined, and devmgr's budget
  counts the try. Otherwise the first pin re-enables bus mastering, the
  HELLOs publish `renderD128` and `card0` again, and the chardev core's
  accepted HELLO gives the dead driver's quarantined pins back.
* **The dead driver's GGTT entries** (condition 2): `GgttSpace` does not
  clear the window, so entries the dead driver wrote and the new one has
  not yet rewritten point at frames given back at that HELLO. Nothing
  reaches them: Gen12 user batches run from their PPGTT and cannot address
  the GGTT, the engines that ran the dead driver's contexts were reset, the
  new driver's own objects are bound at entries it writes before it uses
  them, and the lit plane is the firmware's, outside the window. Under K2
  the IOMMU would stop a late access anyway.
* **Clients** of the old node get `ENODEV` on every call and Mesa reports
  `VK_ERROR_DEVICE_LOST` at the next submit or wait. A program that opens
  the node again gets the new driver. hyprix finds `card0` again as it does
  after any card driver's restart (`test-compositor --boot restart`), and
  now looks for the node before asking sessiond for it; sessiond says a
  repeated refusal once and then its count.
* **The gate** is `cargo xtask test-restart --boot intel`: `test-intel-uapi`'s
  image (the QEMU stand-in for ADL-N, `intel-fake` as `intel`, Debian 13's
  Mesa), an init that kills the driver twice under `vk-survive`
  (`nvrm/test/vk-survive.c`, a submit and wait every 2 ms and a mapped
  buffer checked between them), and a judge that wants DIED, RESTARTED with
  `restart 1` and `restart 2`, the back end up again, `vk-survive` ending on
  `VK_ERROR_DEVICE_LOST` with status 2 (a hang is ended after 60 s and
  named), and a fresh `vk-offscreen` reading back on the new node.
  `gate-rows` asks it, with `test-intel-uapi`, of any change to the driver,
  `intel-xelp`, devmgr or the chardev core.

That is Linux's floor for an unplugged GPU and Windows' for a TDR that
removed the device, and Fuchsia's Magma's, which resets the GPU when its
driver goes: every program learns the device was lost, and the ones written
to recreate their device (DXVK and browsers are) do.

### 11.3 The box run

Under `ferrix.intelgpu` with K2 taken (dmar0's line says it translates)
and the fallback (§11.2), Endfield running:

```
grep -l '^intel$' /proc/[0-9]*/comm     # /proc/<pid>/comm: the driver's pid
kill -9 <that pid>
```

The kernel log wants, in order: `devmgr   the driver of 0x00000010 ended
with status 137; the device is quiesced`; `devmgr   the driver of
0x00000010 was started again and published (restart 1)`; `intel:
forcewake 0x3 was held by a previous driver; released (requests cleared,
acks clear)` (or another mask; never `forcewake failed`); `intel: rcs0 was
a previous driver's (status page 0x…); reset alone before bring-up: done`
(and `bcs0` likewise if it ran; `NOT reset` cannot appear: such an engine
stops the driver with `could not be reset` and status 14, and devmgr tries
again up to eight times); `intel: back end up in … ms`; `intel:
render node published (1 node)`; `display  card0 is gone` and then `intel:
card0 published: copies frames into the lit …`; then hyprix's
`Virtual-1: the card is back; drawing on it again` (the name is the
screen's), and sessiond at most one `refused` line and its count. Endfield is expected to report its device
lost and either recreate it (DXVK does for `DXGI_ERROR_DEVICE_REMOVED` if
the game handles it) or exit. Before the kill and 30 s after it, `cat
/proc/loadavg` and one `top -b -n1` (or `/proc/[0-9]*/stat`'s utime and
stime twice, 5 s apart) say what, if anything, spins (§11.1). No `DMAR`
fault line may follow the restart. What only the box can show: that an
engine reset stops a dead driver's contexts, that the plane comes back once
bus mastering is on again, and how long the stall is.

### 11.4 Where it stands

2026-10-22, branch `gpu-restart`: §11.2 built and gated on QEMU
(`test-restart --boot intel` passed); no kernel line changed. The
consultant's verdict is OK IF (1) to (6), ledger 3148, folded in above.
The per-engine reset has been shown on the host model and on `intel-fake`
only, which has no GT: the box run (§11.3, BACKLOG P1 `intel-restart-box`)
is owed, and must show K2 taken, no DMAR fault after the restart, `done`
for each inherited engine, and the stall measured. The opaque crash mode
is a plan (§12, branch `gpu-opaque-design`), with the consultant's design
verdict (§12.10), for the customer before any code.

## 12. The opaque crash mode: a plan

Version 1, 2026-10-22, a plan with no code (branch `gpu-opaque-design`),
for the customer before anything is built. Asked for on 2026-10-22: "start
all graphical apps from where they left off, without any lost data or info;
they ideally shall not even know that the driver crashed", with "everything
out of the kernel" -- "keep the kernel slim, we need that for
certifications". §11 is the floor it builds on: the driver started again,
its engines reset, every client told its device was lost.

### 12.1 What it promises, and what it does not

| What dies | What a program sees | Built on |
|---|---|---|
| The GT's driver code (a panic, a fault, `kill -9`, a hang of the driver itself) | A stall of the restart's length; every call answered; its memory, mappings, handles, contexts and fences intact; requests in flight run again | §12.3 to §12.5 |
| A batch that hangs the GPU | That context's device lost (`-EIO`, Mesa's `DEVICE_LOST`), as Linux's i915 says of a guilty context; every other program a stall | Today's engine reset (§10), unchanged |
| The keeper (§12.3): a bug in the uAPI's parsers | Its device lost, as in §11 | §11 |
| A GPU the engine reset cannot recover (a reset refused, a bus that hangs) | Its device lost, or the machine stalls (FX-0001) | §11; the box shows which |

The first row is the customer's ask and the one that changes. Nothing makes
the second invisible on any system: a batch that hangs the GPU will hang it
again if run again.

### 12.2 Where others get to

* **Windows (WDDM 2.x).** A GPU that stops answering for two seconds is
  reset by TDR; the kernel-mode driver resets the engine or the adapter,
  and the D3D runtime reports `DXGI_ERROR_DEVICE_REMOVED` or `_RESET` to
  every device on it. Programs recreate their devices; only the display's
  state is restored by the OS.
* **Linux (i915, amdgpu).** An engine reset keeps everything: the guilty
  context's request is completed `-EIO` and the context banned after
  repeated hangs, and every innocent request that had not finished is
  replayed from its head on its context's last saved image
  (`__execlists_reset`, `lrc_update_regs`). Buffers live in the kernel and
  are untouched. An unplug or a wedged GPU is `-ENODEV`/`-EIO` everywhere.
  The driver itself never restarts: it is the kernel.
* **QNX.** Drivers are processes; the High Availability Manager restarts a
  dead one in stages, a client-recovery library re-establishes clients'
  broken connections, and a published QNX Screen automotive design has the
  restarted driver fetch its last state checkpoint from the HA manager
  (qnx.com, `com.qnx.doc.ham`, `intro_SOFTWARE`).
* **MINIX 3.** The reincarnation server restarts a dead or hung driver
  (heartbeats). Disk and network are transparent -- requests resubmitted,
  TCP recovers -- audio and printers are not (Herder et al., ;login: 2010).
* **Fuchsia (Magma).** The GPU's system driver is a process its clients
  reach over IPC; on a GPU fault it kills the offending context's
  connection, and Intel's MSD resets the device when it is destroyed
  because an unclean shutdown can corrupt memory. §11 is this level.
* **seL4 Microkit and sDDF.** Restarting a protection domain from its
  entry point is the designer's per-domain choice; the hardware and the
  channels are reset, and stateful services need their state managed case
  by case (the 2022 dynamic-systems report).

None makes a GPU driver's death invisible to its clients. The closest are
Linux's replay of innocent requests, which needs the objects to outlive the
reset, and QNX's checkpoint held outside the driver plus a reconnect
library. The plan below takes the first two ideas and does without the
third: what clients hold belongs to a process that does not die with the
code that drives the hardware, so no client ever loses its connection.

### 12.3 Two processes: a keeper that holds what clients hold, a worker that drives the GT

* **`intel`, the keeper**, is devmgr's driver for 00:02.0 and the only
  process holding its device handle. It holds the chardev control
  (`renderD128`), the display control (`card0`, the copying card of §10 and
  its write-combining window), the MSI and every pin, and runs
  `ferrix-intel-xelp`'s front end -- the uAPI and every client's handles,
  objects, VMs, contexts, syncobjs, sync files and dmabufs -- over a back
  end that is a **journal** (§12.4), not a GPU. It touches no GT register.
* **`intel-gt`, the worker**, is the GT back end of today's `intel`
  (`XelpBackend`): forcewake, workarounds, the GGTT window, the PPGTTs,
  execlist submission, hang detection and engine reset, RPS and RC6. The
  keeper starts it in a child job of the keeper's own job (a handle to
  which devmgr hands the keeper at START, with the worker's image), so the
  worker lives inside the job devmgr kills and waits out (§12.10 (1)), gives it BAR 0 as an `IoMapping` it makes and transfers
  (minted with `TRANSFER | MAP`), and serves every page it asks for. It
  holds no device handle, no control and no pin.

The seam exists: the front end's `Backend` trait (`frontend/backend.rs`)
is fourteen calls (`facts`, `create_memory`, `vm_create`/`destroy`,
`bind`/`unbind`, `context_create`/`destroy`, `submit`, `service`,
`next_deadline`, `completed`, `timestamp`, and three hints), and the
serving loop (`intel/src/serve.rs`) is generic over it. The keeper's
`RemoteBackend` implements it; the worker serves it over a channel.

**Memory is the keeper's.** `create_memory` is a VMO the keeper makes and
pins, with its pages' device addresses in a second VMO, as `platform.rs`'s
`Memory` is today; the worker gets read-only duplicates of both for a bind.
The worker's own objects -- rings, context images, status pages,
page-table chunks -- are keeper memory too, asked for by size and freed by
name. So a worker's death closes no pin, the kernel quarantines nothing,
and every client mapping, dmabuf and GPU address stays valid.

**When the worker dies** (`TERMINATED` on its process handle), or stops
answering (a ping unanswered for two seconds, or a request in flight past
the hang detection's limit plus a margin -- the keeper's TDR), the keeper:

1. kills the worker's job, and serves on: calls that need no GPU are
   answered as before, submissions are journalled, waits wait;
2. starts a new worker, which resets every engine its predecessor left
   pointed at a status page (§11.2) and brings the GT up on fresh objects;
3. checks its `Facts` are the first worker's, word for word, or gives up;
4. **replays the journal**: each live VM (its keeper id mapped to the new
   worker's), each live binding in order, each live context with the
   register state of its last saved image copied in, then every
   submission that had not completed, in order per context;
5. frees the dead worker's own objects only once the new worker has said
   its engines were reset: the pin quarantine's rule, kept by a live
   driver in ring 3 -- a page goes back only once no engine can reach it.

Clients see a stall: their waits are answered when the replayed requests
complete. hyprix sees nothing: `card0` never went, and the keeper's copies
into the lit plane go on.

**It gives up** -- completes every outstanding request `Hung` and exits,
which is §11 -- after eight worker deaths in one keeper's life (§11's
budget, kept by the keeper for its worker), or when a new worker's `Facts`
differ.

### 12.4 The journal

The keeper answers every `Backend` call at once from its own state and
sends it on, so the front end never waits on a process that may be dead:

| Call | The keeper keeps | Sent to the worker |
|---|---|---|
| `vm_create` | a keeper id, live | `VM_CREATE id` |
| `bind` / `unbind` | each live range: VM, address, memory, bytes, PAT | `BIND` / `UNBIND` |
| `context_create` | a keeper id: VM, engine, ring size; the object holding its image, once the worker names it | `CONTEXT_CREATE id` |
| `submit` | the request until its completion: context, batch, length, id | `SUBMIT` |
| `completed` | each `COMPLETED id how` once: a completion for a request not in flight is dropped | -- |
| `timestamp` | the last read and when, extrapolated while no worker answers | `TIMESTAMP` |
| `service`, `next_deadline` | the keeper's wake for pings and restarts | `SERVICE` on each forwarded interrupt |

One fixed-size message per call, in a new module `ferrix-intel-xelp::remote`,
host-tested: round-trips; a journal that replays a dead worker's state into
a fresh model GT (`model.rs`) and compares the GPU's view (page tables,
images, completions) with a run that never died; completions counted once
across a death; replay order; the give-up rules. Handles travel beside the
bytes: the memory and address VMOs for `BIND`, the `IoMapping` and pages at
start.

**Context state.** A context's image holds its registers as of its last
switch-out. At replay the new worker copies the old image's register state
-- the LRC's state page past the ring registers -- into the new context's
image before its first submission, as `__execlists_reset` restores an
innocent context.

### 12.5 What a death costs a program, honestly

* **Replay runs a batch again.** One that had started runs again from its
  start, as i915 replays an innocent active request. Rendering that
  overwrites is unchanged; a batch whose result accumulates (blending onto
  its own target, atomics, a query not reset in the batch) is applied
  twice. Linux accepts the same for every engine reset.
* **Register state not yet saved is lost**: what batches that completed
  since the context's last switch-out set (lite restores keep a context
  loaded). anv sets its device-wide state once, at device creation, so it
  is in every image after the first switch-out; a batch in flight sets its
  own again when replayed. Linux's replay has the same window.
* **A stall.** The worker's start: the back end came up in 2 ms on the
  fake and must be measured on the box with RPS and the default images;
  the box run (§12.8) measures it. A frame or two at 60 Hz is the aim.
* **The keeper is the front end.** A parser bug kills the keeper and every
  client's device with it (§11). The parsers are host-tested and fuzzed
  by `intel_uapi` (CI's fuzz job, §4.4), and the keeper has no GT code.

### 12.6 Why no reconnect library in the client

QNX reconnects clients because its driver held their connections. Here the
keeper holds them -- the render node's files, card0's -- and does not die
when the GT's code does, so a client has nothing to reconnect. A library in
Mesa or in a libdrm shim would be needed only to survive the keeper's own
death, and it would have to rebuild what anv keeps by handle and address
(GEM handles, VM addresses, syncobjs, contexts) on a new file with the
contents of every object recovered: in effect a second keeper inside every
client, against Mesa's internals and on every Mesa update. Not proposed. If
the keeper's death must be survived later, the step is to move the front
end into the worker and keep only objects and a checkpoint of the handle
tables in the keeper (QNX Screen's checkpoint), still ring 3.

### 12.7 What the kernel gains: nothing

| Need | How, with what the kernel has |
|---|---|
| Client objects outlive the code that drives the GPU | The keeper owns them and is the only process the kernel sees as the driver |
| The worker reaches the registers | An `IoMapping` of BAR 0 (`Rights::IO_MAPPING`, `TRANSFER` included) |
| The worker reaches memory | VMOs and their address VMOs, duplicated by the keeper |
| Interrupts | The keeper's MSI, forwarded as a channel message; the worker's 1 ms poll stays |
| A process for the worker | `process_create` in a child of the keeper's own job, from an image devmgr hands it at START |
| A dead worker's pages | Kept by the keeper until the new worker reset its engines (§12.3, 5) |
| A dead keeper | Unchanged: §11 |

**Kernel lines added: 0, GPU-specific or not.** devmgr (ring 3) hands the
keeper two more handles at START for this one driver, its own job and the
worker's image, and waits until every process of the keeper's job tree has
ended before it starts the next keeper (§12.10 (1)). If the box shows an engine reset does not stop a dead
worker's DMA, the next step is a GT reset (`GRDOM_FULL`): still ring 3 and
still no kernel line, but it touches the display, so it is the customer's
to decide.

### 12.8 Tests, size and order

* **Host**: the `remote` module and the journal against the model GT
  (§12.4).
* **QEMU**: `test-restart --boot intel` runs the product keeper over a fake
  worker (`intel-fake`'s back end as `intel-gt`); `vk-survive` killed under
  twice must end `survived`, every round answered and its buffer intact
  (the judge's `Expect::Survived`, already written and tested); a control
  that kills the keeper instead must end `DEVICE_LOST`. `test-intel-uapi`
  keeps Mesa's start-up; `test-compositor`'s direct-scanout boot keeps the
  card.
* **The box**: Endfield running, `kill -9` of `intel-gt`: the game goes on,
  hyprix says nothing, the keeper says the stall's length; then a GPU hang
  (M2's hanging batch) under the game: only that context lost.

| Step | Points |
|---|---|
| `remote`: the protocol and the journal, host-tested against the model GT | 8 |
| The keeper: `serve.rs` over `RemoteBackend`, memory service, worker start and watch, card0 moved in | 8 |
| The worker: `XelpBackend` over keeper memory, the command loop, interrupts forwarded | 8 |
| Context state copied at replay, host-tested | 4 |
| devmgr: the job and image at START for `intel`, and the wait for the job tree to end | 2 |
| The gate as `Expect::Survived`, its control, the fake worker | 3 |
| The box run and what it finds | 4 |
| **Total** | **37** |

### 12.9 For the customer to decide

1. The split of §12.3, keeper and worker, over a front end in the worker
   with a checkpoint (§12.6): the plan proposes the split.
2. Whether a hang the engine reset cannot clear may use a GT reset, which
   blanks the display for a moment (§12.7).
3. Whether the keeper's TDR waits two seconds, as Windows', or less.

**Decided (the customer, 2026-10-23, "start with GPU restart phase 2"):**
(1) the keeper and worker split as §12.3 proposes; (2) a GT reset is
allowed as the last resort when an engine reset cannot clear a hang --
which, by §12.10 (6), comes back to the consultant for review against K4
before any code; (3) the keeper's TDR waits two seconds
(`remote::keeper::TDR_NS`). `docs/backlog/DECISIONS.md` has the entry.

### 12.10 The consultant's design verdict (2026-10-22, ledger line 3156)

**OK IF (1) to (9), at code review.** "0 kernel lines" holds:
`Rights::IO_MAPPING` is `TRANSFER | MAP` and `io_mapping_map` needs only
`MAP`, so a worker maps BAR 0 with today's rights; pins are made and held
by the keeper, which has `MANAGE`; the kernel's "driver" stays one process,
the keeper -- the one that maps the registers, whose death the quarantine
runs on, and whose HELLOs are accepted. The conditions, binding on the code:

1. **The worker's lifetime.** The kernel does not revoke an `IoMapping`
   when a driver dies or at a quiesce, so a worker that outlived its keeper
   would keep BAR 0 after the next keeper's HELLO released the quarantine.
   The worker's job is a child of the keeper's devmgr job, not a job devmgr
   hands over; devmgr waits until every process of that job tree has ended
   before it starts the next keeper (`launch_again` kills and does not wait
   today); a gate check kills the keeper while a worker runs, with its
   negative control through `gate.sh --expect`. (§12.3 and §12.7 now say so.)
2. **The ring-3 quarantine fails closed.** The keeper unpins nothing of a
   dead worker's until the new worker reports every engine reset `done`; if
   any is not, the keeper exits, so the kernel quarantines every pin. Host
   test and negative control.
3. **Budget headroom.** The keeper keeps room under the pin budget `B` for
   two workers' objects at once, or this plan says that a replay refused
   for the budget gives up to §11.
4. **Least rights for the worker.** BAR 0's `IoMapping`, the address VMOs
   read-only, its own objects read-write; client memory VMOs never reach
   it; no device handle, interrupt or control channel. A check states the
   worker's handle table.
5. **Docs.** V-03's Intel paragraph and D4 (c), (d) name keeper and worker
   together as "the driver"; `DEVMGR.md` says START carries an image (and
   the job tree of (1)) for this one driver; the worker's image comes from
   the same initramfs set, and the driver updater replaces keeper and worker
   together or refuses; `SAFETY-MANUAL.md` gains the assumption that a
   driver which hands out its `IoMapping` keeps the receiver inside its job.
6. A GT reset (`GRDOM_FULL`, §12.9 question 2), if the customer chooses
   it, comes back for review against K4 before any code.
7. If the code needs any kernel line or item file after all, it stops and
   comes back for a design review first.
8. **Gates.** `test-restart --boot intel` with `Expect::Survived` and its
   keeper-kill control; the check row with the `remote` and journal host
   tests; `test-intel-uapi`; `test-compositor`'s direct-scanout boot; a
   BACKLOG row for the box run.
9. `gpu-restart`'s conditions (1) to (4) (ledger 3148) are met first, so
   the worker starts with the same fail-closed engine reset. They are, on
   that branch.

No finding was filed. The kernel never revoking an `IoMapping` exists on
`main` today and is contained by devmgr killing a driver's job before a
restart; the consultant took it as a docs item (`next-batch.md`), with F-92
the next free id should it be revisited.


2026-10-23: the first box run (headless, no game) stopped the restarted
driver at `Forcewake`, the dead driver's render and GT forcewake still
acknowledged. Branch `intel-fw-reset` releases it first, as i915 does
(§11.2), shown on the host model only: neither QEMU stand-in has the
forcewake registers (`intel-fake` touches none). The box run is owed
again, and must show the `was held by a previous driver; released` line.

### 12.11 Where it stands

2026-10-23, branch `gpu-opaque`, step 1 of §12.8's order. **Kernel lines
added: 0, removed: 0** (§12.7 holds; no file under `src/kernel` changed).

Built:

* **`remote`** (`ferrix-intel-xelp::remote`): the records (`wire`, one
  96-byte record per call, up to 128 to a channel message, a bind's
  address VMO beside it), the keeper's journal and back end (`keeper`),
  and the worker's side (`worker`). The keeper gives up after eight
  deaths, on a worker whose facts differ, or on one whose READY says an
  inherited engine was not reset (§12.10 (2): it then exits and frees
  nothing of the dead worker's). A ping unanswered for two seconds, a
  refused call, a death or a worker not READY in 10 s replaces it. A
  destroyed VM takes its bindings out of the journal. Host-tested against
  the engine model: a worker killed with three requests in flight and a
  new one given the journal complete every request once, each store where
  a run nothing interrupted put it, and the new page tables map every
  binding to the same pages; plus the give-up rules, the TDR, a refused
  call, Full queued in the worker in order, the timestamp never going
  back, and the bindings table through removals (16 tests).
* **The keeper** (`intel/src/keeper/main.rs` and `link.rs`, binary
  `intel-keeper`): START with the device, its own job and the worker's
  image; the render node served over the journal; memory pinned at its
  first bind, its address VMO handed to the worker read-only for each
  bind (§12.10 (4): never a client's memory VMO, the device, the
  interrupt or a control); the MSI forwarded; the worker started in a
  child of its own job, and a dead one's job waited out (5 s) before the
  next starts. The journal is a `static` of about a megabyte.
* **devmgr**: when the initramfs carries `intel-gt`, `intel` is started
  as a keeper with two more START handles (its job, `TRANSFER | WAIT |
  MANAGE`; a copy of the worker's image, `READ | TRANSFER`); when it dies
  its job tree is killed and waited for (`EMPTY`, 5 s) before the quiesce
  and before the next keeper (§12.10 (1)), said as `devmgr   the driver
  of 0x… and every process in its job have ended`; an update of `intel`
  alone is refused (§12.10 (5)). Without `intel-gt` nothing changes.
* **The fake worker** (`intel-fake-gt`, `intel-gt` in the gate's image).
  When its keeper's end closes it parks rather than exits, so only its
  job's kill ends it and `--boot intel-keeper`'s check that no dead
  keeper's worker outlives it judges devmgr's kill and wait (ledger 3198
  (1)).
* **The gates**: `test-restart --boot intel` kills `intel-gt` twice under
  `vk-survive`, which must end `survived` (exit 0), the keeper saying each
  replacement and the new worker up with what it replayed (1 ms after its
  start on QEMU), and devmgr never seeing a death; `test-restart --boot
  intel-keeper` kills the keeper twice and wants §11: DIED, the job tree
  ended, the restart, a new keeper and worker, `DEVICE_LOST`.

**The consultant's code review of step 1** (2026-10-23, ledger line 3198):
OK IF (1) the fake worker parks (done above), (2) two negative controls
on `--boot intel-keeper` fire -- the worker started outside the dying
tree, and `end_job_tree` doing nothing --, (3) the rows pass on the
landing hash, (4) this section records it. Against 3156: (6) and (7) met
(no GT reset code, no item file or kernel line); (1) met by devmgr's kill
and `EMPTY` wait with (2)'s controls; (5) met for step 1 (the lone update
refused, DEVMGR.md's keeper paragraph); (4) accepted for step 1 (the
worker's address VMOs carry `READ | MAP | TRANSFER`, what mapping and
receiving them need); (2), (3), (4)'s BAR 0 and handle-table check, (5)'s
V-03, D4 and SAFETY-MANUAL paragraphs, (8)'s box run and (9) deferred to
step 2, which no product image reaches yet. Step 2 comes back for code
review before any `IoMapping` leaves the keeper, and must first state,
with a check or a kernel citation, that a process in a devmgr driver job
cannot leave it (a `cgroup.procs` move), since `EMPTY` on the keeper's
job proves nothing about a process moved out (3198 S1).

**S1, answered (2026-10-23).** It could: as root in the gate's image,
`echo <worker pid> > /sys/fs/cgroup/cgroup.procs` moved `intel-gt` from
`drivers.slice/job-…/job-…` to `/` (F-92, on main for every driver). The
customer chose a small kernel fix ("do a small kernel fix", then "full fix
pls"; consultant OK IF (1)-(9), ledger 3233): sealed jobs (`docs/CGROUPS.md`
§3.3, `H.OBJ.22`, `L.object.248`-`251`, `L.device.54`). Every driver's job
is sealed, so a process leaves it only by ending and starts nothing outside
it, and `test-restart --boot intel-keeper` now has root try that move and
requires `EPERM` (the S1 row). The S1 row's control is `sealed-ctl-moveto`
(the move refusal removed, FIRED at stage 13's check): the probe cannot
fire alone, since any change that would free the worker stops the boot at
the kernel's own checks first (ledger 3269). The worker handing its `IoMapping` over a
channel to a process outside its tree is not covered by `H.OBJ.22`; step 2
shows the worker holds no channel but the keeper's (AoU-35, ledger 3233).

Not yet, in §12.8's order:

* **Step 2, the product worker.** `intel` is still one process on every
  product image (no image carries `intel-gt`). Left: `XelpBackend` over
  keeper memory (its rings, images, status pages and page-table chunks
  asked of the keeper by size; Platform over a channel), M1's bring-up
  and BAR 0 (an `IoMapping` the keeper mints per worker) in the worker,
  card0 (`display.rs`) moved into the keeper, the ring-3 quarantine of a
  dead worker's objects (§12.10 (2), the protocol bit is there), the
  budget headroom (§12.10 (3)), and §12.10 (5)'s V-03, D4 and
  SAFETY-MANUAL paragraphs, which name an `IoMapping` handed to a worker.
* **Step 3, context state copied at replay** (§12.4): replayed contexts
  start from the default image today.
* **The box run** (§12.8): needs step 2.

## 13. What the ring-3 driver's ioctls cost (2026-10-24)

Every ioctl a program makes on `/dev/dri/renderD128` goes to the kernel's
chardev core, which forwards it undecoded to the driver process as a REQUEST
on its control channel (§4.2). The driver copies the argument in and out
with `chardev::copy_in` and `copy_out`, and answers with `chardev::reply`.
This section measures what that costs while Endfield runs in the world on
the N150 (1024x600, FSR3 frame generation on, about 42 frames shown a second
from about 21 rendered).

### 13.1 The counter

`ferrix.intelgpu.ioctlstat` turns on `serve::IoctlStats`. It is a driver
word, ring 3 only, and adds no kernel lines. Every 10 s the driver logs:

* one line with the totals: ioctls a second, the driver's time inside them
  as a share of a core, the loop's busy share (time not in `port_wait`),
  and the copies, their bytes and the replies;
* one line per ioctl number: calls, calls held to answer later, the average
  time from reading the request to the end of the call, the part of that
  time before the reply went, and the longest call;
* a warning whenever one pass of the loop stays awake for 100 ms or more,
  naming what woke it (requests, the interrupt, card0, a deadline) and the
  last ioctl.

Off, it costs one branch per ioctl. On, it costs two `clock_gettime` calls
per ioctl and two per loop pass.

### 13.2 What the game asks for

Endfield in the world, develop c48da44c0 plus the counter
(main-e415b6957). These are seven 10 s windows. The driver process's own
CPU, from `/proc/4/stat` over 62 s, was 26.3 % of one core (6.6 % of the
machine); 78 % of that is user time.

| ioctl | calls/s | held/s | driver µs per call | of it before the reply | longest µs | share of the driver's ioctl time |
|---|---:|---:|---:|---:|---:|---:|
| `SYNCOBJ_TIMELINE_WAIT` (0xca) | 361 | 192 | 52.0 | 5.1 | 965 | 27 % |
| `I915_GET_RESET_STATS` (0x72) | 236 | 0 | 55.0 | 6.9 | 1276 | 18 % |
| `SYNCOBJ_RESET` (0xc4) | 167 | 0 | 52.1 | 8.3 | 1216 | 12 % |
| `SYNCOBJ_WAIT` (0xc3) | 125 | 5 | 48.7 | 8.7 | 830 | 9 % |
| `I915_GEM_EXECBUFFER2` (0x69) | 104 | 0 | 118.3 | 66.8 | 876 | 17 % |
| `SYNCOBJ_CREATE` (0xbf) | 42 | 0 | 91.2 | 9.2 | 799 | 5 % |
| `SYNCOBJ_FD_TO_HANDLE` (0xc2) | 42 | 0 | 59.6 | 11.1 | 864 | 4 % |
| `SYNCOBJ_DESTROY` (0xc0) | 42 | 0 | 48.1 | 6.5 | 1393 | 3 % |
| `SYNCOBJ_HANDLE_TO_FD` (0xc1) | 42 | 0 | 86.2 | 39.7 | 859 | 5 % |
| **all** | **1161** | | | | | 7.1 % of a core in calls; loop busy 27.9 % |

That is about 28 ioctls per frame shown and about 56 per frame rendered:
five execbuffers and some 17 syncobj waits per rendered frame. The 1.3 ms
longest calls are the driver being preempted while 4 busy cores run the
game. The morning image (ca955ad6a plus the counter) gave the same picture:
1255 ioctls/s, 8.1 % of a core in calls, 22.8 % of a core for the process.

### 13.3 One call, end to end

The box tools' `tk/ioctl/rt.py` (`~/.local/share/ferrix/n150-linux/box`) runs Python's `fcntl.ioctl` in a loop and takes
the best of 5 runs of 20,000 calls. It compares `DRM_IOCTL_GET_CAP` on
renderD128, which is forwarded to the driver, with `FIONREAD` on a socket,
which the kernel answers. The caller's time is a perf_counter mean per
call. The driver's own figures come from the counter, over the same calls.

| | caller, per call | driver, to the reply | driver, after the reply |
|---|---:|---:|---:|
| box idle | 23.4 µs (socket ioctl 1.5) | 2.9 µs | 18.6 µs |
| game running (cutscene, ~29 fps) | 66-78 µs (socket ioctl 1.7-1.9) | | 40 µs in all |

The driver's span (21.4 µs at idle) is close to the caller's (23.4 µs), and
it is not inside it: `Frontend::ioctl` answers and then runs `fence::settle`.
The program is already woken while the driver settles, and its next call
waits behind the settle. So a stream of trivial ioctls costs:

* the forwarding: the kernel's enqueue, the driver's wake, the copies and
  the reply, about 23.4 - 18.6 - 2.9 = **about 2 µs**, which matches the
  native round trip measured on 2026-10-01 (2.6-6.5 µs);
* the driver's work before the reply: 3-9 µs;
* **the settle after the previous call: about 19 µs at idle and 40-45 µs
  with the game running**, the largest part.

`fence::settle` runs after every ioctl and walks the front end's fixed
tables whole: `Slab::iter` visits all N slots, 1024 requests and 2048
kernel fences among them, several times per settle. A settle only after
the calls and interrupts that can change a fence, or slabs that skip empty
ranges, should take most of it away. That has not been tried yet.

### 13.4 The estimate, corrected

The estimate before this measurement was "a few dozen ioctls a frame and
1-3 % of a core". The count holds: 28 per frame shown, 56 per frame
rendered. The cost does not:

* the driver process takes 23-26 % of a core;
* 7-8 % of a core is inside the ioctls themselves;
* the rest is the loop's other work (settles, interrupts, card0's copies and
  vblank waits).

The IPC itself is a small part. At 2 µs a call and 1161 calls a second it
is about 0.25 % of a core. The per-call settle is most of it.

### 13.5 Linux i915 on the same box

Not measured. It would need Steam, Proton and the game installed on the
box's inspection Linux, plus bpftrace or perf there, and the inspection
Linux carries none of them. That costs hours of setup and a 120 GB game
copy. A microbench of `GET_CAP` alone would be cheap, but it says nothing
about i915's settle, because i915 has none per ioctl.

## 14. Large GPU pages: 64 KiB and 2 MiB PPGTT entries (2026-10-30)

### 14.1 Why

Measured on the N150 with one Vulkan probe (`~/.local/share/ferrix/gpu-probe`,
compute shaders over 256 MiB buffers, GPU timestamps, 1000 MHz) and the same
Mesa 25.0.7 anv under both kernels:

| test | Linux i915, shmem THP | Linux i915, THP denied | Ferrix |
|---|---|---|---|
| FMA GFLOPS | 340 | - | 340 |
| shader read GB/s | 20.7 | 18.2 | 17.7 |
| shader copy GB/s | 21.7 | 19.7 | 16.4 |

ALU is equal; the gap is in memory reach. i915 on Gen12 backs a large
object from shmem with transparent huge pages and maps it with 2 MiB PDEs
(`gen8_ppgtt_insert_huge`), or with 64 KiB pages (`GEN8_PDE_IPS_64K`) where
the backing is 64 KiB-contiguous but not 2 MiB. Ferrix maps every page with
a 4 KiB PTE (`ppgtt.rs`: "64 KiB and 2 MiB pages left out"), so the GPU's
TLB covers 1/512 of what it covers on Linux. anv already asks for the
layout: every BO of 1 MiB or more gets a 2 MiB-aligned GPU address on ICL+
(`anv_allocator.c`, "Opportunistically align addresses to 2Mb ... for the
kernel to use Transparent Huge Pages"). Endfield runs GPU-bound at 99.9 %;
the expected gain is the memory-bound share of its frame, about 5-15 %.

### 14.2 What i915 does, and what this driver will do

`gen8_ppgtt_insert_huge`, for each 2 MiB-aligned GPU address of a binding:

* **2 MiB**: the backing's next 2 MiB are one run from a 2 MiB-aligned
  device address. The level-1 entry (PDE) itself maps them:
  `pte_encode(addr, pat) | GEN8_PDE_PS_2M` (bit 7). No leaf table.
* **64 KiB**: otherwise, the binding covers the whole 2 MiB and every 64 KiB
  of it is one run from a 64 KiB-aligned address. All 512 4 KiB PTEs are
  written as for 4 KiB pages, then `GEN8_PDE_IPS_64K` (bit 11) is set in the
  PDE; the hardware then reads every 16th PTE as a 64 KiB page. i915 below
  12.50 has no 64 KiB scratch, so it sets IPS only for a full table
  (`index == I915_PDES`); the same here.
* **4 KiB**: anything else, as today.

The driver decides from the device addresses alone (runs in the pin's
address list), so it is right whatever memory it gets: a dmabuf imported
from elsewhere, a pin the kernel could not give large blocks, a VMO a
client touched before the pin. Large pages are an optimisation, never a
requirement; correctness is the 4 KiB path's.

Tree rules (`ppgtt.rs`, whose own record is the hardware entries):

* a level-1 entry with PS is a leaf: walks (`leaf`, `translate`,
  `alloc_level`, `clear_level`) never descend into it. Allocating over it
  is refused (`Range`, as an overlapping bind is); clearing it writes the
  level's scratch entry and frees no table. A clear that reaches any part
  of a 2 MiB page clears all of it: one binding alone ever covers it, and
  an unbind is a whole binding;
* clearing any entry of a leaf table whose PDE has IPS first clears IPS, so
  the hardware reads the remaining PTEs as 4 KiB pages again. Every PTE of
  such a table is a correct 4 KiB entry, so dropping IPS never exposes a
  wrong page; keeping IPS over a scratch PTE would make it a 64 KiB page
  past the 4 KiB scratch page, so it is never kept;
* a 2 MiB entry goes in only where its PDE is scratch or a leaf table that
  holds scratch entries alone (freed then). Binding never overwrites a live
  mapping, as today.

PAT: Gen12.0's `max_pat_index` is 3, so `GEN12_PPGTT_PTE_PAT2` (bit 7, the
same bit as PS) is never set, and a PS entry's PAT bits are bits 3-4 as in
a PTE (i915 does the same).

### 14.3 Where the backing comes from: one kernel option

Today a GEM object is an anonymous VMO the driver pins at its first bind;
its frames are committed one at a time (at the pin, or earlier at a
client's page fault through its mmap), so they are contiguous only by
chance. Large pages need naturally aligned blocks from the buddy
allocator. The kernel already gives one block to `PIN_CONTIGUOUS`
(`Vmo::commit_run`, `docs/NVIDIA.md` §4.3), but only one per pin, and a pin
per 2 MiB would pass the 4096-handle limit (`object::HANDLE_LIMIT`) with a
game's 2-3 GiB of objects.

**`PIN_BLOCKS`** (bit 3, value 8), a `vmo_pin` option whose bits 8-11 name
the largest block order the caller wants (`PIN_BLOCKS | order << 8`, order
1 to `MAX_ORDER`, 10). An order without `PIN_BLOCKS`, `PIN_BLOCKS` with
order 0 or above 10, `PIN_BLOCKS` with `PIN_CONTIGUOUS`, and any other bit
are `INVALID_ARGS` (`L.object.254`); the device's pin budget is checked
before any frame is taken (`L.object.257`). Before the ordinary hold and pin, the kernel commits the
range's **absent** pages with naturally aligned blocks, best effort:

* at page `i` of the VMO, the order tried is the largest `o <= order` with
  `i` a multiple of `2^o` and `i..i + 2^o` inside the range and wholly
  absent; then `commit_run(i, 2^o)`, as `PIN_CONTIGUOUS` uses it (fresh
  zeroed frames, each charged to the caller's job, the program watermark
  kept, inserted under the pages lock or not at all);
* the probe and `commit_run` look at the same range under the same lock,
  so a page committed between them can only shrink the order, never grow
  it;
* on `OutOfMemory` the next lower order is tried, and no order above a
  failed one is tried again in this call (no retry storm once the allocator
  has no more large blocks); at order 0 a failure ends the pre-commit and
  the hold that follows reports the shortage as today;
* a committed page is skipped; `Committed` from a race is a smaller order,
  down to the page being skipped; a file's VMO (`NotAnonymous`) is not
  pre-committed at all;
* then `vmo.hold` and `pin_through` exactly as a plain pin. Whether the
  frames are blocks changes nothing the pin promises: one address per page,
  the same budget, quarantine and rights.

What the kernel does **not** do: decide sizes (the order is the driver's),
compact or move memory, reserve blocks, or promise any block at all. A
failed pin leaves its pre-committed pages committed in the VMO, as a hold
that fails leaves the pages it committed (`Vmo::hold`'s errors).
`L.object.257` states and checks this for a refusal at the job's memory
limit only. For the hold's other refusals and the pin's own
(`QUARANTINE_FULL`, which the budget check before the pre-commit does not
read) the same holds by structure, unchecked: nothing after the
pre-commit gives a committed page back or changes its charge, whatever
refuses (ledger 5335 (1)).

Cost to the rest of the machine: large blocks taken from the buddy
allocator are not available to a later `PIN_CONTIGUOUS` or kernel
allocation of that order. That is what i915's THP use costs Linux too; the
watermark still holds, and the driver asks only for objects of 2 MiB or
more (anv's 2 MiB alignment threshold is 1 MiB, but a smaller object can
never take a 2 MiB page).

### 14.4 The driver's side (ring 3, outside the item)

* `Platform::pin` asks `PIN_BLOCKS` with order 9 for an object of 2 MiB or
  more, plain pin otherwise.
* The pin is made at the first of: bind, mmap answer, dmabuf export
  (`Backend::populate`, a new call the front end makes before it hands the
  VMO out), so a client's page faults do not commit the pages one by one
  first. That is i915's `get_pages` on first use; the pin budget counts the
  object from then on rather than from its first execbuffer.
* `XelpBackend::bind` passes the whole address list to a new
  `Ppgtt::insert_huge`, which follows §14.2.
* Unit tests on `PtModel`: a 2 MiB run maps with PS, a 64 KiB-only run with
  IPS, a mixed object with all three, translate and clear for each, a clear
  of an IPS table dropping IPS, an alloc over a PS entry refused, the PT
  pool's count back to its start after unbind.

### 14.5 Tests for the kernel option

* `object/check.rs`: `PIN_BLOCKS` on an absent 4 MiB range gives
  addresses in 2 MiB-aligned runs of 512 (when the allocator has them);
  on a range with committed pages keeps those frames; with an order past
  `MAX_ORDER` or bits outside the option refused `INVALID_ARGS`; with the
  job's limit below the range fails as a plain pin does, its charge
  balanced; and with the allocator's large blocks taken (the check takes
  them) falls back and still pins every page.
* Negative control: with the order loop removed, the run check fails.
* Done on the box when the probe reads ≈ 20.7 / 21.7 GB/s.

Written as `object/blocks_check.rs` (stage 10, `L.object.254`-`258`): the
option word, the budget first, the blocks over 1024 pages with page 3
committed first, the fallback with one frame in every 32 of free memory
held (so no block of 32 can form and the free count stays above the
watermark), the race through the `BlockHook` (`user::vmo`, armed only by
the check, FX-0908 if left armed), the failure rule under a job limited to
half the range, and a file's object.

### 14.6 Where it stands

The consultant's design verdict: **OK IF (1)-(9)**, ledger line 5088
(`~/.local/share/ferrix/cert-consultant/reviews.md`, 2026-10-30). The
2 MiB/64 KiB tree rules of §14.2 are the driver's property, outside the
item, and never cited as evidence (C1). The box probe's figure is product
evidence only (`docs/BACKLOG.md`).

The code verdict on fc1d5ccad: **OK IF (1)-(5)**, ledger line 5102: the
fallback case asserts a refusal and no aligned block of 32, `L.object.258`
covers a file's VMO only, M&T bounds the probes, the rows and controls on
the landing hash, and coverage carried again after the final rebase.

The landing verdict on the rebased stack (56586c895, b2ce8185e,
defb45ad5 on 2464379ed): **OK IF (1)-(4)**, ledger line 5335:
`L.object.257` narrowed to the job-limit refusal its case proves, the
other refusals argued above; M&T's probes each one pages-lock hold of an
O(log n) range lookup; a fresh `check` row on the landing hash; the
commit citing the rows, the controls and the rebase. Rows: ilp5-check,
-build-all, -boot-kvm, -boot-tcg, -boot-a64, -boot-v7 and -boot-v7-smp2
PASSED on 5219d5929; controls ilp5-ctl-order, -align, -budget and
-contig FIRED there. On the box, PIN_BLOCKS and the PPGTT pages alone
read 18.3 / 19.2 GB/s against develop's 18.2 / 18.9 at a pinned 1000 MHz:
no gain by themselves, since dmar0's 4 KiB entries still bound every
walk (§14.7). The figures are product evidence, never cited for the
item.

### 14.7 The IOMMU's half: 2 MiB VT-d entries for a pin's aligned runs (design, 2026-10-31)

**What the box showed.** With `PIN_BLOCKS` and the 2 MiB PPGTT pages in,
the probe read no faster than develop: at a pinned 1000 MHz, 18.3 / 19.2
GB/s read / copy against develop's 18.2 / 18.9 (main-5c14350f7 against
main-18f63a9bd). A never-land diagnostic logged that every 2 MiB window of
the probe's 256 MiB buffers was one 2 MiB-aligned run of frames, so the
PPGTT did take 2 MiB pages. The GPU's DMA is translated by `dmar0` (K2,
an RMRR identity domain), and `Domain::pin` maps every page with a 4 KiB
second-level entry (`iommu.rs` `map_all`, `mm::map_io`'s `pages_only`),
so each GPU TLB miss still ends in a walk to a 4 KiB IOMMU translation. A
second diagnostic (`diag/ilp-pin-runs` aed12e018), mapping each such run
as one VT-d 2 MiB entry, read 20.0 / 21.05 GB/s against Linux i915's
20.7 / 21.7. Endfield under that diagnostic left the game in the world:
its unpin took the pages down one at a time, `unmap_range` refuses to cut
a block (`BlockInTheWay`), so every unpin of a blocked pin failed with
`Tables` and the domain kept the pin and its frames for good -- the
`AlreadyPinned` and exhausted budget that followed are the crash. The
design below takes blocks down whole.

**The box's unit.** `dmar0` reads `ver 4:0 cap 0x1c0000c40660462 ecap
0x29a00f0505e` (the inspection Linux's `dmesg`): `SLLPS` (bits 37:34)
0b0011, 2 MiB and 1 GiB pages; `SAGAW` 0b00100, the four-level walk; `CM`
0, `RWBF` 0, `PSI` (bit 39) 0, so the unit offers no page-selective IOTLB
invalidation at all. QEMU's intel-iommu sets `SLLPS` 2 MiB too.

**Proposed.** `Domain::pin` maps, on a VT-d domain whose unit's
`CAP.SLLPS` bit 34 says it walks 2 MiB pages, each run of 512 of its
pin's addresses consecutive from a 2 MiB-aligned address with one 2 MiB
second-level entry (the paging library's `MEGABYTE` block, which
`VtdSecondLevel` and `VtdFourLevel` already encode); every other page with
a 4 KiB entry, as today. The rule is the kernel's, read from the pin's own
addresses alone: nothing is asked of the driver or promised to it
(`PIN_BLOCKS` is best effort, SAFETY-MANUAL), and a block maps only pages
that are all in that pin. 1 GiB entries are not used.

* **The unit's bit (consultant note 3).** `ferrix_paging::vtd::unit::accept`
  reads `CAP.SLLPS` bit 34 into `Accepted::blocks`; `Unit` keeps it, and
  `map_all` is handed it: `false` maps every page at 4 KiB, which is
  today's code path exactly. The arm without the bit is checked twice:
  `accept`'s host test with bit 34 clear and set, and stage 10 calling the
  domain's map with `blocks` false on a pin whose runs would be blocks,
  every page then found at 4 KiB (`mapping_level`). The check does not
  depend on QEMU's cap, which always offers the bit.
* **Reach unchanged.** A block maps exactly the 512 frames the pin holds,
  at their own addresses in an identity domain, as the 512 4 KiB entries
  would. The RMRR check runs over every address first, as today; a run
  fills its whole 2 MiB window with the pin's own frames, so no RMRR page
  can share a block's window. AMD-Vi and SMMUv3 keep 4 KiB entries.
* **A block that meets a table (consultant note 1).** `map_one` refuses a
  block whose slot holds a table (`AlreadyMapped` at the 2 MiB level),
  whether that table maps something or is empty -- the leftover of a map
  that ran out of memory part-way. Then that run is mapped as 512 pages
  instead, and only a page refused there refuses the pin. Under identity
  every address of the window is one of the pin's own frames, so a page
  mapped there is the same frame pinned again (`AlreadyPinned`, as today);
  an empty table is reused. A pin is refused only where its pages mapped
  one by one would be.
* **Take-down: unpin and unwind.** The same predicate over the same
  addresses finds the same runs. Each run is taken down with one 2 MiB
  `unmap_range`, which removes a block or 512 pages alike (so a run that
  fell back is taken down the same way), and every other page by itself.
  The tables it empties are held until the flush has completed (F-36).
  The unwind after a refused map does the same over what was mapped,
  counting a block refused for a write not cleaned (F-58) as written. A
  pin is unpinned whole; there is no partial unpin.
* **Flush (consultant note 2).** The invalidation after a take-down stays
  domain-selective (`IotlbScope::Domain`), which drops every IOTLB entry of
  the domain whatever its size. `queue::iotlb` builds only global and
  domain-selective descriptors -- the scope has no page-selective arm, and
  the box's unit has none to offer -- so no flush can miss a block. That
  is stated as a requirement and held by a host test on the descriptor's
  granularity field, so that a page-selective scope added later must carry
  `AM` >= 9 for a block.
* **Cost.** A run is one entry write instead of 512, and one 2 MiB unmap
  instead of 512 walks: the pin's and the unpin's time only shrink
  (MEMORY-AND-TIMING's `Domain::pin` line says so).
* **Certification.** An item change in `iommu.rs` (`map_all`,
  `unpin_waiting`, the predicate), `iommu/vtd.rs` (`Unit::map_run`,
  `Unit::unmap_run`, the kept bit), `mm.rs` (`map_io_run`,
  `unmap_io_run`) and `ferrix_paging::vtd::unit::accept` (the cap bit),
  plus a new stage 10 check file `iommu/blocks_check.rs`. Requirements
  reserved first, `L.iommu.105-109`:
  * 105: `accept` reports 2 MiB entries exactly where `CAP.SLLPS` bit 34 is
    set (host test, both arms).
  * 106: the predicate and the map: on a unit that takes them, each aligned
    run of 512 of the pin's consecutive addresses is one 2 MiB entry and
    every other page a 4 KiB one; on a unit that does not, every page is
    4 KiB; every page resolves to its frame either way (stage 10: a pin of
    1024 contiguous pages from a 2 MiB boundary has two 2 MiB entries; a
    pin with one page of a window missing has none in that window; the
    same pin with `blocks` false has none).
  * 107: the fallback: a run whose 2 MiB slot holds a table is mapped as
    512 pages, and the pin is refused only for a page refused there (stage
    10: a checks-only helper links an empty leaf table into a window's
    2 MiB slot, as a map that ran out of memory leaves one, and a run
    pinned over it maps whole at 4 KiB; a window holding a pinned page refuses the run's pin
    with `AlreadyPinned` and nothing else left mapped).
  * 108: the take-down: an unpin and an unwind take each run down whole,
    whichever way it was mapped, and after an unpin no page of the pin
    resolves and every table it emptied is given back after the flush
    (stage 10: device tables counted before and after; the unwind of a
    pin refused after a block).
  * 109: every IOTLB invalidation the item submits is global or
    domain-selective (host test on `queue::iotlb`'s granularity field;
    the scope type has no other arm).
  Negative controls: the predicate's alignment test removed (stage 10's
  106 case fires), the run's take-down done page by page (the 108 case
  fires with the unpin refused, the diagnostic's failure), the fallback
  removed (the 107 case fires), `accept`'s bit read as always set (105's
  host test fails).

**Verdict.** The consultant's design review: **OK IF (1)-(10)**, ledger
line 5366: the unwind takes down only what this pin mapped (a run whole
only where its entry was written or all 512 fallback pages were); the
fallback only over a table, a slot holding a block refusing the run
`AlreadyPinned`; the window's exclusivity stated as the argument for a
2 MiB take-down; the five requirement texts no broader than their checks;
a stage 10 assertion that the unit's kept bit is `CAP` bit 34; seven
controls; 2 MiB-aligned frames for the 1024-page case, failing rather
than skipping; the docs, rows and a code review before landing. A
leftover empty table in a run's slot keeps that window at 4 KiB for
good (C1).

**Built (2026-10-31).** `accept` keeps `CAP.SLLPS` bit 34 as
`Accepted::blocks`, and the unit keeps it; `Domain::pin` hands it to
`map_all` (`Domain::pin_runs` takes it as an argument, for stage 10's
`blocks` false case). A run is mapped by `vtd::Unit::map_run`
(`mm::map_io_run`); a run refused `AlreadyMapped` is looked at
(`vtd::Unit::entry_span`): a 2 MiB entry there refuses the pin
`AlreadyPinned` with nothing of the run mapped, a table there maps the
run page by page. A 4 KiB map that meets a block is `AlreadyPinned` too.
Unpin and unwind share `take_down`: each run a 2 MiB `unmap_io_run`, other
pages one by one; the unwind passes only the addresses this pin mapped,
so a run refused part-way is taken out page by page. Stage 10's
`iommu/blocks_check.rs` holds 105's wiring and 106-108 on QEMU's VT-d,
and test-boot requires its line on every x86-64 VT-d boot. The fallback
over a table is reached there twice: by a window holding another pin's
page, refused at that page; and by a window whose leaf table is empty,
mapped whole at 4 KiB. No product path leaves an empty leaf table (an
unmap prunes the tables it empties, and a map that runs out of memory
never links one), so the case makes one with a checks-only helper
(`mm::link_empty_io_table`, which maps a page and clears its leaf alone).
The consultant's code review: **OK IF (1)-(5)**, ledger line 5404: the
rows on the landing hash (an AMD-Vi boot among them, since `take_down`
serves every translation) and the seven controls FIRED, the rebase's
reservation conflict resolved to the removal alone, and this line.

## 15. Hardening the driver: a plan (2026-11-12)

Asked for by the customer on 2026-11-12. The plan came first, with no
code; H1 and H2 were then built the same day and land with it (§15.6).
The consultant's design review (2026-11-12, ledger lines 8936 and 8946):
this section **OK IF T1-T14**, folded in here; H5 **OK IF H5.1-H5.12**; H6
with the customer's door **OK IF H6.1'-H6.9'**; the node's mode **OK IF
N1-N6**, as a design of its own before code; H7 **OK IF H7.1-H7.7**, after
H5. An internal review, not independent verification (F-27).

### 15.1 What the driver is trusted with, and by whom

The node is mode 0666 (§4.4), so every local program reaches the front
end. A program that breaks the driver gains one ring-3 process holding
`MANAGE` on `00:02.0`: every client's buffers and frames, and the GPU, and, through the chardev core, the
memory of a program waiting in a call on its node (V-10). With dmar0
translating (K2) it does not, by design, gain the kernel or other devices
(shown on QEMU for the kernel's tables; the box run R1 is owed). So the
plan has three aims, in this order: one client must not reach another's
memory through the driver; one client must not stop the others; and a
broken driver must hold as little as it can.

### 15.2 The audit (2026-11-12, `origin/develop` 1aea9a223, read only)

A code reading by an agent, sixteen questions, nothing run. Three of its
findings (D1, D3, D4) were read again in the code by the session that
wrote this; the rest stand on the audit alone. None is demonstrated by a
program, and how often a freed frame is pinned again for another client is
not measured.

**Reported by the audit as shown by the code (not read again):**

* A new object's memory is zero: the kernel zeroes each frame when a VMO
  page is committed (H.MEM.6, `L.user.2`). The driver keeps no pool of
  freed objects or pages for clients, and a page-table page is refilled
  with scratch entries before it is used again.
* Unmapped PPGTT ranges point at a scratch page of the VM's own.
* Every handle lookup checks the owning file. Global names (`FLINK`,
  `OPEN`) are refused. A dmabuf or sync file is imported only from a
  descriptor the caller holds.
* Client batches always start in the PPGTT address space; `EXEC_SECURE`
  is refused; rings, context images and status pages are mapped in the
  driver's GGTT window only.
* No wait in the driver's thread is unbounded on client input.
* All 51 `unsafe` uses in the process carry a SAFETY comment (19 MMIO, 7
  cache flushes, 16 over the driver's own mappings, 6 over card0 buffers
  shared with a client, 2 syscalls, 1 `static mut`). The library has none.

**Defects and gaps, most serious first:**

| # | What | Where | In the item |
|---|---|---|---|
| D1 | **A bind that fails part-way leaves its page-table entries.** `bind` maps one 2 MiB window at a time and returns the error without clearing the windows already written; the front end records no binding, so the entries outlive the object. Device addresses are physical addresses, so a frame pinned later for another client is reachable from the stale VM. D4 lets a client force the failure | `intel-xelp` `backend.rs` (`bind`), `frontend/exec.rs` | no |
| D2 | **No GPU TLB invalidation before an unbound object's pages go back.** An unbind waits only for requests that listed the object; a softpin batch still running in the same VM may hold a TLB entry for an address it did not list. The class of Linux's CVE-2022-4139 | `frontend/backend.rs`, `gem.rs` (`free_idle`), `exec.rs` | no |
| D3 | **execbuffer reads the client's object array four times and checks it once.** A second thread of the client can change a handle, offset or pad size between the checked read and the bind. A wrapped binding range then overlaps another VM's keys (release builds do not check overflow) | `frontend/exec.rs`, `objects.rs` | no |
| D4 | **Destroying a VM leaks its page tables.** The bindings are dropped without an unbind, and the PPGTT's destroy frees only the top table and the scratch pages. One client can empty the page-table pool for all | `frontend/vm.rs`, `ppgtt.rs` | no |
| D5 | **No limit is per client.** Objects, handles, VMs, contexts, held waits, requests, kernel fences, the pin budget and the driver's 4096 kernel handles are counted for the device only; about 4,000 objects from one client starve the rest | `frontend/limits.rs`, `objects.rs` | no |
| D6 | **No timeslice and no ban of a client.** A context keeps its engine while it has work. A hang costs every client 2 s, a recoverable context (the default) is not banned in the front end, and a new context is not limited | `backend.rs`, `frontend/fence.rs` | no |
| D7 | **VT-d faults are not seen after boot.** The fault event is masked and the records are read once, at the end of boot; the boot's one line is printed before the driver starts (ledger 8913) | `iommu.rs`, `iommu/vtd.rs` | **yes** |
| D8 | **The kernel itself does not refuse an untranslated GPU under `ferrix.intelgpu`.** devmgr's admission refuses the engine unless the boot also carries `ferrix.unisolated` (and a `personality=user` kernel's bind refuses the same, `L.device.72`); in other personalities the kernel relies on devmgr, which is not certified (V-20). The engine's start does not pass the GPU hand-over's rule, which has no opt-out (`L.device.56`) | `syscall/native.rs`, `device.rs` | **yes** |
| D9 | **The driver runs as root** and opens `/proc/cmdline` and `/proc/meminfo`; a debug option calls `reboot`. No syscall policy bounds a driver's job | devmgr's start, `steps.rs` | no |

**Not settled:** whether each whitelisted register is saved in the context
image (`HAS_CONTEXT_ISOLATION` is answered 1 and only that constant is
tested); that the hardware refuses GGTT addressing from a non-privileged
batch (relied on, as Linux does); how long a first bind of a budget-sized
object holds the driver's thread; whether the driver can fork or open a
socket; whether a client can shrink a card0 buffer's VMO after attach,
which would fault the driver's read. That last one is the kernel's to
answer, in the load ring's display interface, and is read in the code
before H2 (ledger 8936).

### 15.3 The work, in order

Outside the item, no box needed:

* **H1. Fuzz the front end.** One target driving sequences of ioctls from
  several clients against the model back end, with the invariants "no
  handle of one client resolves for another" and "nothing is left when
  the last client closes". §4.4, §6 and §12.5 said the parsers were fuzzed
  before any target did so; they now name the target, `intel_uapi`, which
  CI's fuzz job runs (§15.6).
* **H2. D1 to D4**, one branch after H1 so that its target is the
  regression. D1: clear what was written on a failed bind. D2: keep the
  object's memory until every request of that VM in flight at the unbind
  has completed, or invalidate and wait. D3: read the object array once
  into the driver's memory. D4: unbind every binding of a destroyed VM.
  Each with a host test that fails before the fix.
* **H3. D5 and D6.** Per-file counters for every table and for pinned
  pages; a client whose contexts hang repeatedly waits before its next
  context runs. A timeslice between contexts is a larger change to the
  submission and is sized apart.
* **H4. D9 and the unsettled questions.** The options and the memory size
  handed over in START instead of read from `/proc`; the driver started
  without root if devmgr can give it another identity; the `reboot`
  option removed from product images. A test of context isolation that
  writes each whitelisted register in one context and reads it in
  another. Where `discovery/devmgr.rs` writes START, the change is
  the item's and has its own review.

Inside the item, each a design to the consultant first:

* **H5. A reader of the fault records while the system runs (D7).** A
  timer drains (polled: the fault event stays masked, `L.iommu.70`; a
  call on request would be a new interface and its own design) the
  records through the path
  `audit_faults` already uses and prints one rate-limited line a fault
  with the function and the page. The checks' own provoked faults stay
  theirs (`L.iommu.43`, `.54`, `.64`, `.65`, `.70`, `.72` sit around the
  code). The backlog carries it as a wish (ledger 8913). Conditions:
  ledger 8936, H5.1-H5.12.
* **H6. No hand-over without translation (D8).** The kernel refuses
  every call needing `MANAGE` on the Intel GPU while its domain does not
  translate, in every personality, unless the boot also says
  `ferrix.unisolated` (`L.device.72`'s rule). `L.object.192` and its
  chardev check stay as they are. devmgr's admission is unchanged.
  Conditions: ledger 8946, H6.1'-H6.9'. §4.4's rule that M1 and M2 may run
  untranslated under `ferrix.intelgpu` alone goes.

After H5:

* **H7. A negative step.** A new M2 step after the hang: the driver
  writes a PPGTT entry over the address of a page of its own that it
  pinned once to learn the address and then unpinned, and runs a store
  through it; first, as a control, the same store with the page pinned
  changes it. Passed means the kernel's H5 line for `00:02.0` at that
  address, a write, within two periods; the driver's "unchanged" line
  supports it. Conditions: ledger 8936, H7.1-H7.7. Off unless its option is said, and not
  in a release image's command line.

Already planned, and the largest:

* **H8. The keeper and the worker (§12).** Step 1 is on develop; the
  product is still one process. Step 2 is ten unlanded commits on
  `gpu-opaque-2`, which come to the consultant before any take. With it the process that drives the GT holds no client
  memory, and D9's rights fall to the keeper alone.

### 15.4 What needs the N150 box

| Run | Needs first | With a monitor | About |
|---|---|---|---|
| R1. K2's owed boot: the lit screen photographed after TE, that boot's fault line, the loader-map region of the RMRR (BACKLOG, intel-k2; ledger 8913) | nothing (required, ledger 8914); with H5 in the image its totals are recorded too | **yes** | 15 min |
| R2. H7's negative step: the fault line and the unchanged page | H5, H7 landed | no | 20 min |
| R3. H2 and H3 under Endfield: frames a second and GPU time a frame against develop's, since D2's wait and D3's copy are on the execbuffer path (§13); Steam's runtime keeping the node's group (N5). Product evidence, never cited for the item | H2, H3 gated | no | 30 min |
| R4. The keeper and worker's run (§12.8, BACKLOG gpu-opaque) | H8 | no | as its row says |
| The screen hand-over's run (BACKLOG, intel-k4; ledger 2352 K4), open before this plan | as its row says | yes | as its row says |
| The three paths QEMU cannot reach (BACKLOG, intel-k3; ledger 2356), open before this plan; its (b) is reworded to `ferrix.intelgpu ferrix.unisolated` with H6 | as its row says | no | as its row says |

The consultant requires R1 and R2 (ledger 8936); they can be one visit
once H5 and H7 are landed. R3 and R4 are not the consultant's.

### 15.5 For the customer to decide

1. **H6**: may the untranslated mode go, now that the box translates?
   It removes the one mode in which the driver is trusted like the kernel
   (V-03), and with it the way to bring the driver up on a machine whose
   firmware's RMRR the kernel refuses.
2. **The node's mode**: 0666 lets every local program reach the front
   end (V-11's argument, which VULNERABILITY-ANALYSIS states for NVIDIA's
   nodes only; its extension to this node is owed, ledger 8936 V1). A
   group for the seat's user would
   narrow it; Mesa needs nothing else.
3. **H8's place**: before or after H2 to H4. This plan puts it after,
   since D1 to D4 are reachable today and small.

**Decided (the customer, 2026-11-12): "the most secure ones, while keeping
hardware support to all platforms open".** Read as follows; the consultant's
ruling on the kernel's half of 1 is ledger line 8946.

1. **H6 is built, with a door kept.** Under `ferrix.intelgpu` alone the
   kernel refuses the hand-over while the GPU's unit does not translate.
   A machine with no VT-d, or whose RMRR the kernel refuses, can still be
   brought up by saying `ferrix.unisolated` as well, the switch an
   explicit bind already asks for: DEGRADED is announced, a release
   image's command line does not carry it, and client nodes stay refused
   as §4.4 (a) has them. No machine loses what it has today: devmgr's
   admission already asks for `ferrix.unisolated`; what changes is that
   the kernel itself refuses, in every personality.
2. **The node is narrowed to a group**, mode 0660, the seat's user in the
   group. It is no platform's concern: Mesa opens the node as that user.
   What runs a game in a container (Steam's runtime) must keep the group;
   that is checked on the box in R3. It is a change to the chardev core,
   which sets the mode, with its own design to the consultant (N1-N6).
   NVIDIA's nodes get the same (the customer, 2026-11-12: "same for
   all"), in that one design; N3 is answered.
3. **The order stands**: H2 to H4, then H8. Both are done.

### 15.6 Where it stands (2026-11-12)

**H1, built.** The target `intel_uapi` (`src/tests/fuzz/fuzz_targets/`,
28 seeds written by `tools/common/gen/seed-intel-uapi-fuzz-corpus.py`)
sends the front end programs of calls from several files in two
processes: every ioctl the driver serves, raw command numbers and bytes,
mmap, release, descriptors passed and closed. A model back end maps
bindings through the real PPGTT code and can fail a bind part-way, fail a
table's allocation, hang, and rewrite the client's object list between
the driver's reads. After every call it checks that no name of one file
resolves for another, that bindings never overlap and are never unbound
under a running batch, that no memory is freed while a request of its VM
may reach it, and at the end that nothing is left. CI's `fuzz` job builds
it, replays the corpus and searches 30 s; that job is in the needs of the
required "CI result" check and runs on a promotion and nightly, not on
each landing. Its first run with the target is CI run 43342415207
(2026-11-13 01:07 UTC, the Promote workflow's dispatch of ci.yml on
`promote/9f98c414f`, develop at 9f98c414f): the fuzz job (job
131613654085) green in 8 min 48 s, `intel_uapi`'s 28 seeds
replayed (39 runs, cov 4899) and searched 30 s, nothing found (the job's
log kept as `~/.local/share/ferrix/logs/intel-followups/ci-43342415207-fuzz.log`,
sha256 06415a1d465dbf99...; ledger 9079 P7, 9577). About 26 minutes of local search in all, one job. Not
covered: the keeper and worker's protocol (`remote`), the real GT back
end, the contents of batches, and table limits one input of 3000 calls
cannot reach.

**H2, built**, each with a host test that fails before the fix:

| | What was wrong | Now |
|---|---|---|
| D1 | a bind failing part-way left entries and tables | `Ppgtt::bind_range` is all or nothing |
| D2 | memory freed under a batch that could hold a TLB entry | an unbound object's memory waits for the newest request of its VM at the unbind; one 8-byte store an execbuffer, no invalidation |
| D3 | the object list read four times, checked once | read once into the tables (16 bytes an entry); 56N bytes copied where 224N were; a range that wraps is refused |
| D4 | a destroyed VM's tables leaked | `Ppgtt::destroy` frees the tree |
| D10 | a held syncobj wait kept raw slot numbers, and could read another file's syncobj in a reused slot (found reading) | a removed syncobj is marked gone in every held wait |
| D11 | a pointer plus an offset could wrap (`set_engines`; found reading) | every such sum is checked, EFAULT |
| D12 | a release freed 64 contexts and 64 VMs and left the rest (the target's first finding) | it loops |
| D13 | objects of one execbuffer evicted each other and the batch ran unbound (the target) | ENOSPC, as i915's pinned vma |
| D14 | a batch was bounded by its padded size (the target) | by its object, as i915's `eb_add_vma` |

D12 to D14 were on develop before this work. `limits::EXEC_OBJECTS` went
from 16384 to 8192, the object table's size, so that the copy of D3 fits
the tables' 3 MiB (3,132,800 bytes now): a longer list must name a handle
twice, which neither anv nor iris does. A handle listed twice is left as
it was and pinned by a test; i915 no longer refuses it either.

**R3, the box run (2026-11-12 to 13, ef-30fps; product evidence, not cited
for the certified item):** Endfield on the N150, headless, 150 s from world
entry, on `main-341c3f721` (develop 65fd81d68 with the stack fix below, so
with D1 to D4) against `main-a6e6add2f` (develop before the fixes) at the
same place in the game. The fixes show no cost. The driver's own processor
time is 3.35 and 2.91 ms a frame with them and 3.25 ms without (2.93 to 3.14
in the morning's three runs before them): the same within the spread, so
D3's smaller copy and D2's store do not show either way. Frames: 29.0 and
29.1 a second with the fixes, 26.2 without; the place is bound by the GPU
(97.6 to 99.9 % busy at 1000 MHz) and its picture costs 33 to 38 ms of GPU
a frame from one entry to the next whichever image runs, which is what
moves the frame rate. Objects and pinned: 618/615 and 620/617 against
615/612; bound 9,088 to 9,904 MiB in 2M pages and 483 to 507 MiB in 4K
against 9,340 and 479. Lines with `uapi refused`, ENOSPC or ENOMEM: 133
and 133 against 141, the count the game makes at start on either image;
none new. memkeep's lines: 10 and 8 against 8. A second launch without a
boot was not tried: it makes no window on Ferrix with or without the fixes
(BACKLOG). One run without the fixes did not reach the world (first launch
gone, the second stalled), so "without" is one entry. Runs `r3-1`, `r3-2`,
`r3b-1` under `~/.local/share/ferrix/ef-30fps/runs/`. Linux 7.0 at the same
place, the same way: 24.7 and 23.6 frames a second (`r3lx-1`, `r3lx-2`).

**Open:** H3 to H8. R1 is recorded but for the loader-map region (BACKLOG, intel-k2;
ledger 9053). Consultant: OK IF P1-P8 (ledger 9079); an internal review,
not independent verification.

**H2 broke the driver on the box, for 50 minutes of develop (2920d7b5c,
21:35, to this landing).** On the N150 the real `intel` died at step 23
with signal 11 in `Tables::new`'s stack probe, four starts, then
quarantined: no card0, the desktop did not start
(`~/.local/share/ferrix/logs/ih1/dmesg-stuck.txt`). A native program's
stack is 8 MiB. The release driver's deepest chain, `serve_gpu` holding
the front end by value and `Tables::new` under it, was 8,304,056 bytes
before H2, 84,552 to spare; D3's list copy took it to 8,435,128 and D2's
fields to 8,635,832. Nothing caught it: the host test measured the
tables' size and no frame; QEMU has no Intel GPU, so `test-intel-uapi`
and both restart rows run `intel-fake` and the keeper, which stayed
under 8 MiB; and the rows boot dev builds, whose frames are smaller.

Fixed by `serve::Placed`: the front end is built in pages of its own, the
empty tables copied there from a constant, never through a stack frame.
The release driver's deepest chain is 888,248 bytes, the keeper's
112,616. On the box an image of the fix (341c3f721, 2026-11-12 22:24,
`logs/ih1/fix-dmesg.txt`) printed `intel: front end placed: 3512 KiB of
its own, off the stack`, card0 and the render node published, no signal,
hyprix on the monitor. The check that was missing is
`tools/common/check/check-native-stacks.py`: the deepest chain of
`intel`, the keeper and both fakes against a quarter of the stack, read
from the binaries' own probes; `cargo xtask check-native-stacks
[--release]`, its self-test in `check`, and the three Intel boot rows now
run it on the real `intel` their image was built with before they boot.
It fails on 2920d7b5c's binaries (controls in `logs/queue/`,
`intel-stack-control-*.log`). Still true: under QEMU the real driver
never reaches step 23; its start is judged from the binary, and on the
box.

## 16. Under a user kernel: the render node through `linuxd` (2026-12-09)

Asked for by the coordinator of the Endfield-on-`max` effort (decision D3:
the GPU belongs in `max`'s x86-64 development build). Design and build by
d10g, not landed; where it stands is §16.6.

### 16.1 Why the driver stopped

A `personality=user` kernel has retired `chardev_control_create` and the
ten calls a driver answers its requests with (`docs/MICROKERNEL.md` §3,
*Retired calls*): the chardev core is `linuxd`'s, which serves `/dev`.
`intel` asked the kernel for its control itself (`serve::publish`), got
`Unsupported`, and devmgr quarantined it after three restarts
(`d09b-intel-uapi-user`, e62618ece). The other cores were re-planned when
`linuxd` took them (`docs/microkernel/M5-LIFT.md` §11): devmgr asks
`linuxd` for a driver's control (`CORE_OPEN` on the cores channel) and a
bridge carries the channel across. Two things kept the chardev core out:
devmgr opened nothing for a GPU engine, and the core's driver calls name
the driver's handle table and memory, which `linuxd` cannot reach, since
the driver is a native process of devmgr's job and not `linuxd`'s. In the
lift the core was dead besides: its device facts were shims (`create`
refused every control, `describe` and `apertures` panicked, the HELLO was
refused `Untranslated` for every device). `nvrm` was never re-planned
either; the path below would serve it too, through the same messages.

### 16.2 The path

1. **devmgr opens the control.** For `Plan::Engine("intel")`, where the
   kernel has no cores (`CORES` set), devmgr sends `CORE_OPEN` for
   `CHARDEV_CONTROL_CREATE` with the device's location, and with it a
   duplicate of the device handle holding `TRANSFER` alone, as
   `ferrix_devmgr_proto::CORE_OPEN` has always described and never sent.
   It hands the control to the driver after START under
   `CHARDEV_CONTROL_MARK` (`ferrix_native_abi::types`), as a USB host's input
   controls are handed. The driver takes it when the kernel answers
   `Unsupported`, and only then.
2. **`linuxd` judges as the kernel did.** The core keeps the shown handle
   per place (`lift/core/device.rs`, `keep_seen`) and asks the kernel on it,
   with no right needed: `device_get_limit(ISOLATED_INTERRUPTS)` and
   `device_isolation` for the control's own rule
   (`may_take_vectors_and_pins`), and `device_isolation`'s
   `DMA_TRANSLATED` for §4.4 (a): the Intel integrated GPU's HELLO is
   refused `Untranslated` while its domain does not translate, every other
   device's is judged as before. A place devmgr never showed answers no.
   The node is `renderD<N>` in `linuxd`'s devfs, numbered by its render
   core.
3. **READY hands a calls channel.** Under the lift READY carries one
   handle: a second channel, on which each retired call is one CALL and one
   ANSWER, in order (`ferrix_chardevctl::calls`). A CALL holds the native
   call's number and its six registers; register 0 is not read (the
   channel is the control's), a VMO register says `HANDED` for the one VMO
   the CALL carries, and a register naming the driver's memory is an offset
   into the CALL's data (what the core reads) or the ANSWER's (what it
   writes). The ANSWER holds the word the native call returns. One thread
   per control in `linuxd` serves them through the same functions the native
   calls run: the core's calls take a `Driver` (`chardev/mod.rs`), whose
   native form is today's caller and whose lifted form is the CALL
   (`chardev/lift_calls.rs`). A copy longer than a message (64 KiB) is
   several CALLs, each within the request's life as before.
4. **Memory crosses as the other cores' does.** A VMO the driver answers an
   mmap with, or makes a dmabuf of, crosses the bridge (M5-LIFT §11): its
   pages become a local VMO's frames above `linuxd`'s arena, and a
   program's mapping is filled from it. The driver keeps its own handle;
   the CALL moves a duplicate.

On `present` nothing of this runs: the kernel keeps the native calls, the
core's functions are the same ones reached through the native `Driver`,
and READY is said alone. `chardev/mod.rs` learns of the lift at three
places: the module `lift_calls` and its `ready`, and the hybrid's `ready`
beside them (`lift_cfg_sites` in `certification-item.json`, 1 to 4: a
reviewed line).

### 16.3 Isolation

* **The GPU's DMA** is the kernel's, as in §4.4: the function's IOMMU
  domain, and on the N150 under K2 the translated identity domain of the
  RMRR (0x7C000000-0x803FFFFF, the GPU's stolen memory) with the driver's
  pins added. Under a user kernel the kernel's own bind refuses an
  untranslated GPU unless the boot says `ferrix.unisolated`
  (`L.device.72`, §15 D8), which `max` never permits
  (`boot-option-exceptions.toml`, `never`). `linuxd`'s HELLO rule above is
  defence in depth and `linuxd`'s property, not the item's: under the user
  kernel `L.object.192` is compiled out (`docs/microkernel/B5-class-c.md`).
* **The driver toward programs** reaches what it did (V-10): a waiting
  request's memory, while it waits, now copied by `linuxd`; dmabufs and sync
  files are `linuxd`'s objects. It holds no handle to `linuxd`'s memory; its
  calls channel names only its own control.
* **`linuxd` toward the device**: none. It holds a `TRANSFER`-only handle
  that answers two questions and drives nothing; a driver's answer naming a
  device aperture is refused (`linuxd` maps no device memory), where the shim
  used to panic `linuxd`.
* **Clients toward each other**: unchanged, each VM its own PPGTT (§4.4).

### 16.4 What it costs

* **`present`**: no behaviour; the refactor of the core's calls onto
  `Driver` (one more indirect call per driver call).
* **Under a user kernel**, per driver call: a message to `linuxd` and its
  answer through the bridge's two threads and the calls thread, where the
  hybrid takes one system call; a copy passes through the message's bytes
  twice. Each REQUEST also crosses the bridge, as every core's does. Not
  measured yet: `ferrix.intelgpu.ioctlstat` on the box gives the driver's
  side of each ioctl (§13), and nothing has timed a bridge hop on its own.
  Against `present`'s 29.2 fps it is the number to read first on the box.
* **Memory**: a VMO that crosses stays mapped in `linuxd`'s window for
  `linuxd`'s life, at most 16 GiB of address space, past which a driver's
  object cannot be made (M5-LIFT §11, a flip precondition, ledger 6268 C).
  Mesa maps each object once, but Endfield makes and frees objects for
  hours: risk **R-16.1**, a long run ending in `ENOMEM` on mmap, until the
  window is unmapped at the last reference (accepted as a stated risk,
  ledger 11467; its row in `docs/BACKLOG.md`, owner d10g).

### 16.5 Not done

* **`card0`.** `DISPLAY_CONTROL_CREATE` is retired too: under a user kernel
  the driver's copying card is not published, so on the N150 under `max`
  the render node comes up without a screen of its own. devmgr would open
  the display core for the engine as `start_display` does; `linuxd`'s
  display core then needs the copying card's facts (`may_copy_lent`, a
  shim). With the display stack's owner (d10d).
* The real GT path (`intel`, the keeper and its worker) is built on the
  same `serve.rs` and not yet booted under a user kernel: QEMU has no GPU
  (§6); it waits for a box run.
* `nvrm`'s bindings of the same messages.

Two defects of the lift's own, found on the way and fixed here:

* **The bridge lost a channel's end and a full queue.** `carry_out` took no
  message that carries a channel's end (`NeedsTopology`, never met before:
  no core had handed a driver a channel), and ended at the first write a
  driver's full queue refused, so every later message of that core was lost.
  It now takes such a message under the topology lock, as a native read does,
  and waits for room (`lift/core/bridge.rs`).
* **A return from a handler did not look at the signals** its restored mask
  lets through (`lift/core/restricted.rs`, `sigreturn`): a signal that came
  while the handler ran waited for the program's next call or kick, and a
  thread that makes neither never took it. The kernel's exit looks after
  every call; the lift now looks after `rt_sigreturn` too. `test-threads`'
  step **handler-return** holds it on every personality: a handler sends its
  own thread a second signal and the thread spins with no call until it is
  delivered.

### 16.6 Where it stands

Branch `d10g/intel-user` (`origin/wip/d10g-intel-user`), not landed. Gates on
QEMU, x86-64 KVM, with the fake back end; tags in `logs/queue/` of the gate
host, the rows and their trees in `mk-handover/d10g/STATE.md`:

* **Control**: `d09b-intel-uapi-user` (e62618ece, develop): FAILED, "no
  chardev control (Unsupported)", the driver quarantined.
* **`present`**: `test-intel-uapi` PASSED (`d10g-uapi-present-1`): the core's
  refactor leaves the hybrid's row as it was.
* **`--kernel-profile max`** (level none: `personality=user`, `fs=server`,
  `kernel_memory=retyped`, `schedule=windows`): PASSED (`d10g-uapi-max-1`,
  `d10g-uapi-max-g3`). `max`'s permitted boot options do not hold
  `ferrix.intelgpu` (ledger 11467 G3: the set is the claimed profile's, on
  every architecture), so the checker prints the word with "this row is not
  max's row" (ledger 11350) and the row goes on:
  the node published with "its calls on a channel", `vulkaninfo` and
  `eglinfo` on anv and iris, `vk-submit-signals` PASS, wine-suspend PASS.
* **`--personality user`**: every part of the row the driver serves passes
  (`d10g-uapi-user-6`, `-7`, `-10`, `-12`, `-14`: anv's `vulkaninfo` 0, the shader
  cache 32 hits of 32 in its second program, `vk-submit-signals` PASS, iris's
  `eglinfo` 0), and the row FAILS on wine-suspend, whose workers no render
  node call of theirs holds up, on defects of the lift's signals and memory
  that this branch does not fix: a signal lost to a worker in `pselect6`
  (`-11`), and a kernel copy of `linuxd`'s own memory answering `Fault`
  (`-10`, `-12`: "the program's context could not be read: Fault", then a
  handler's return through a zeroed frame; `-13`: "the bridge  a write to
  the driver failed: Fault"). The last is seen with and without the
  `sigreturn` change (`-13` is without it). Owner: the lift's (WINE-ON-MAX).
* **Not yet**: the real GT path under a user kernel on the N150 (a box run),
  and `card0` (§16.5).

## Appendix A: the probe that printed the numbers

Compiled on nazuna against Linux 7.0's UAPI headers, run once, and kept out
of the tree:

```
gcc -w -D__user= -I/usr/src/linux-headers-7.0.0-29/include/uapi \
    -I/usr/src/linux-headers-7.0.0-29-generic/arch/x86/include/generated/uapi \
    -I/usr/src/linux-headers-7.0.0-29/arch/x86/include/uapi -o ioctls ioctls.c
```

`ioctls.c` includes `<drm/drm.h>`, `<drm/i915_drm.h>`, `<drm/xe_drm.h>`,
`<linux/dma-buf.h>` and `<linux/sync_file.h>`, and prints each
`DRM_IOCTL_*` value of §2.1. The struct sizes it printed:
`drm_i915_gem_execbuffer2` 64 bytes, `drm_i915_gem_exec_object2` 56. For
comparison, the xe ioctls: `XE_DEVICE_QUERY` `0xc0286440`, `XE_GEM_CREATE`
`0xc0386441`, `XE_GEM_MMAP_OFFSET` `0xc0286442`, `XE_VM_CREATE`
`0xc0206443`, `XE_VM_DESTROY` `0x40186444`, `XE_VM_BIND` `0x40886445`,
`XE_EXEC_QUEUE_CREATE` `0xc0306446`, `XE_EXEC_QUEUE_DESTROY` `0x40186447`,
`XE_EXEC_QUEUE_GET_PROPERTY` `0xc0286448`, `XE_EXEC` `0x40386449`,
`XE_WAIT_USER_FENCE` `0xc048644a`. Before the front end is written, the
probe becomes `src/lib/proto/linux-abi`'s `probe/i915.c`, claimed line by
line as `virtgpu.c` is.
