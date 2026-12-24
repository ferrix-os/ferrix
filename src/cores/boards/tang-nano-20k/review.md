# RV64 boot design review, 2026-12-17

**Not yet.** Internal design review only. The gate-host ledger was unavailable
locally. This note grants no landing approval or independent verification.

The proposed Sv39 kernel can keep the image base 0xffffffff80000000.
It cannot reuse the full LAYOUT_64 in src/lib/proto/bootinfo/src/lib.rs.
The direct map at 0xffff800000000000 and vmap at 0xffffff0000000000
fall outside the upper Sv39 range starting at 0xffffffc000000000.
Define and validate an RV64 layout including user bounds, KASLR and guard
regions, or provide Sv48. Extend Arch and its ELF mapping, and test that
the loader and kernel reject mismatched boot information.

The FPGA currently fetches from ROM and exposes 2 KiB of data RAM.
Demonstrate executable SDRAM, a loader, the compiler's required ISA and
atomics, privileged traps, page permissions, timer delivery and a documented
machine firmware interface. Test the handoff under emulation before hardware.
Measure the full boot footprint against 8 MiB. Obtain the customer's profile
and check decisions in docs/SMALL-MEMORY.md before removing features.

Kernel arch/** is in the core ring. Return for design review with the trust
boundary, requirements and tests for each obligation, including fault and
isolation negative controls, unsafe traceability and existing boot regressions.
Record the accepted design and verdict in the project records before landing.

## RV64 cross-check, 2026-12-17

On e51fc67fd, Rust 1.97.1 and riscv64imac-unknown-none-elf, cargo check
passed for ferrix-bootinfo, ferrix-elf and ferrix-paging. These are type
checks only. The boot protocol still has no RV64 architecture identifier.

Run `python tang-rv64/check-port.py` from the repository root with the
target installed and dependencies cached. This diagnostic supplies the
present profile's flag values directly because xtask cannot select RV64.
It confers no certification claim. Logs go to tang-rv64/build.

The kernel core failed with 378 E0425, 3 E0432 and 18 E0433 diagnostics.
These include repeated references to missing architecture definitions,
including 174 uses of Irq. The binary build script separately rejected
the missing riscv64 relocation model. No boot image was produced.

The current Nano core lacks the M, A and C extensions required by this
Rust target. The separate SPI probe reads only sector zero. An SD loader
must read further sectors and validate the image before transferring
control. The PC card's existing x86-64 kernel must remain in place until
an RV64 replacement is ready.

## Experimental fixed-map stage 1 only, 2026-12-17

**OK if** the following conditions hold for this local experiment. This
separate design omits Sv39. The earlier full-port verdict remains in effect.

* Keep existing profiles intact. Gate Arch::Riscv64 (3), its name and ELF
  machine 243 on riscv64. Validate raw discriminants before creating Rust
  enum values. Reject a valid but mismatched architecture before handoff.
* Use the original self_check and check_early_mapper in src/kernel/core/main.rs.
  Bind translation and write protection to the actual FPGA map. Demonstrate
  correct image translation, rejection of a writable text window for the
  correct reason, and no residual window. Test writes through every alias,
  out-of-range addresses and working stack writes. No unconditional success
  stubs. Report a partial probe if only a subset runs.
* The trusted ROM must verify the exact length and contents of the final
  executable bytes against a ROM-pinned reference and protect them against
  changes before jumping to the fixed entry. Exercise corrupted and truncated
  media and require no entry. Keep the existing card contents intact.
* Check the linked code against implemented RV64I instructions. Document
  single-hart MMIO and handoff safety, valid ranges, alignment, stack bounds
  and alias lifetimes. Capture actual serial output and negative controls.
  Label success as an experimental stage 1 handoff only.

No landing approval, certified configuration change, privilege isolation,
dynamic mapping or full OS boot claim follows from this design review.
The local ledger remains unavailable. This is an internal review.

## Experimental stage 2 allocator bring-up, 2026-12-17

**OK if** the following conditions hold for the local single-hart build.
Keep the stage 1 conditions, normal profiles, ferrix-frame and ferrix-heap
unchanged. This permits implementation, pending evidence.

* Document SDRAM timing and refresh at the routed clock. Check bounded
  completion during refresh, stable requests under stalls and one completion
  per access without repeated stores or MMIO effects. Verify setup and hold.
* Decode only the intended aliases of [0x800000, 0x1000000). Test the first
  and last words, both outside boundaries, independent address bits and byte
  lanes, and retention over multiple refresh intervals under load and idle.
  Inject address aliasing and data corruption in simulation. Fail before
  allocator startup on either error. Keep destructive probes off live data.
  Recheck locked text through every alias and deny execution of heap data.
* Reconcile the boot map and free count. The bank contains 2048 physical
  4 KiB frames before reservations. Round metadata out to whole pages,
  initialize PageEntry records as reserved and release only proven free
  ranges. Exclude all live boot state. Test exhaustion and recovery without
  ever issuing a reserved frame or counting two aliases as two frames.
* Document the unsafe Backing and GlobalAlloc contracts. Use one exclusive
  mapping per allocation, aligned contiguous blocks, valid link accesses and
  one non-reentrant allocator owner. No interrupts or recursive allocation
  during initialization, diagnostics or failures. Return null on exhaustion.
  Check real alloc clients with observed data, over-alignment, non-overlap,
  and page return against a warmed baseline. ferrix-heap retains one slab
  page per active class. Show failing controls for alignment and return.
* Capture simulation controls and hardware serial results. Report only
  experimental memory and allocator bring-up. The fixed map cannot establish
  normal finish_memory in src/kernel/core/main.rs, which requires identity
  map retirement, the W^X sweep and boot memory reclamation.

This internal review grants no landing or configuration approval. The
manifest lists both allocator crates under existing F-76 classification
debt. The local ledger remains unavailable.

## Fixed-map retirement and loader reclaim, 2026-12-17

**OK if** the following conditions hold for this local experimental
extension. The original stage 1 and allocator review conditions still apply.

* Enter Rust with the upper stack, live boot record, region references,
  allocator state and MMIO pointers already high. Validate linker addresses,
  handoff values and lifetimes. Drain outstanding requests before the
  irreversible retirement switch. Verify that only reset can restore low
  access and that neither stale instruction fetches nor low MMIO writes
  survive the switch.
* Use the actual fetch, read and write decoder for the permission query.
  Include ROM fetch, pinned code, the handoff above 64 KiB, MMIO subpage
  offsets, BRAM, SDRAM and the high image. Check permitted accesses as well
  as denials. Group aliases by physical backing so a writable alias of
  executable text fails even if the alias itself cannot execute. Check
  boundaries and unimplemented addresses for truncation and wraparound.
  Demonstrate detection of injected writable aliases and surviving low
  mappings before reclaim. Do not invent a writable executable boot mapping
  to mimic the normal page-table test.
* Split the old 0x4000–0x5fff Loader region. Reserve 0x5000 permanently for
  the manager. After the last loader use and successful retirement checks,
  zero and verify all 4096 scratch bytes through the direct map. Reclaim
  only frame 4 once. Reconcile free counts before and after the increase
  of one. Exercise allocation, write, read and return of the BRAM frame.
* Compute metadata from Frames::entries_needed and size_of::<PageEntry>(),
  round to pages, and check placement. With 16 metadata pages and no other
  SDRAM reservations the initial free supply is 2032 frames. Leave every
  gap and live page reserved. Update SDRAM-only allocator bounds and safety
  comments for the reclaimed BRAM page. Test exhaustion across both banks.

Capture simulation controls and board traces. Describe the result as the
fixed-map counterpart of retirement, W^X and loader reclaim. It does not
execute the original page-table finish_memory path or establish isolation.
No landing approval or standard configuration change follows.

## Experimental stage 3 M/U probe, 2026-12-17

**OK if** the isolated build keeps the stage 1 and 2 protections and meets
these conditions. This is a local design review pending implementation and
evidence. The gate-host ledger was unavailable locally.

* Split the permanently reserved manager page explicitly. Tighten the
  existing Option<Manager> size assertion to 3072 bytes. Bound and align the
  trap frame in the high alias of [0x5c00, 0x6000). Initialize mscratch and
  mtvec before enabling interrupts or entering U. Never trust a user stack
  or address for trap saves. Block nested overwrites and fail closed on a
  fault in the handler. Keep handlers independent of the allocator, its
  references and all interrupted locks. Update the no-interrupt assumptions.
* Restrict U fetch to the locked probe. If all data access is denied,
  describe the window as execute-only. Check both ends, aliases, manager,
  MMIO, machine CSRs and U attempts at MRET. Faulting accesses must have
  no memory, device or register side effects. Keep low mappings retired.
* Compare all writable integer registers with distinct expected values,
  including sp and temporaries. Verify cause, fault address where defined,
  saved PC, previous mode and interrupt-enable restoration. Resume interrupts
  at the unexecuted instruction. Advance only identified synchronous probes.
  Exercise precise delivery around stalled loads and stores without replay.
* Demonstrate masked pending, unmask, acknowledgement, no spurious second
  delivery and rearming for software and one-shot timer interrupts. Bound
  waits independently of the timer under test. Exercise counter carry and
  monotonic reads. Distinguish access faults from page faults, and a known
  input clock from a measured frequency. Capture simulation controls for a
  corrupt restore, privilege leak and missing interrupt, plus board traces.
* Compare tools/common/data/profiles/max.toml with build-flags.toml, including
  built status and dependencies. Record only choices actually enforced.
  The profile lists aarch64 alone, no RV64 link settings and unbuilt choices
  including user personality, server filesystem, retyped memory and window
  scheduling. The heap and a bare probe cannot satisfy those choices. Keep
  this an ad-hoc level-none build. Do not emit a max profile or assurance
  claim, or substitute this probe for normal kernel stage 3 checks.

No landing approval or changes to shared profiles are covered.

## Experimental two-hart stage 4, 2026-12-17

**OK if** the isolated build keeps the earlier protections and meets the
conditions below. This review covers the board experiment before code.
The reference checks are in src/kernel/core/smp/check.rs and main.rs.

* Boot hart 1 once, at a fixed locked entry after publication of its
  claimed frames and initialized record. Verify separate hart IDs and
  matching immutable instruction bytes. A secondary reset must never reopen
  low aliases or unlock code. Bound each private frame, stack and record
  at assembly or link time. Preserve stage 3 saves through offset 304 and
  guard the manager. Keep Rust, the allocator and console exclusive to
  hart 0. Keep shared protocol words outside live Rust references.
* Latch one bus owner, address, data and mask until completion, including
  refresh and stalls. Route responses and faults only to the requester.
  Prove progress under simultaneous requests and no repeated effects.
  Define ordering from stores through CSR signals to peer loads, including
  acknowledgement. Justify any no-op fence from the implemented ordering.
  Restrict control CSRs to the intended machine roles. Check joint reset,
  simultaneous CSR requests, masked pending interrupts and wait-entry races.
* Observe 100 distinct completed work generations on each hart, count real
  interrupt entries, and bound every wait independently. Reject stale or
  duplicate acknowledgement. Prime both cached windows before 20 remaps.
  Alternate owned RW/NX frames with fresh distinct markers. Drain old
  accesses, invalidate locally and remotely, then acknowledge. Verify fresh
  reads on both harts before reuse. Inject a missed invalidation. Describe
  this as a window shootdown, with no general TLB claim.
* For 100 grace periods publish a replacement before collecting fresh
  quiescent acknowledgements. A masked reader must finish its last access
  before acknowledging. Force a reader across publication, count reads,
  poison only after the grace period and detect early poison in a control.
  Do not release any shared frame while either hart can still reference it.
* Serialize simultaneous ticket requests exactly once per retired operation.
  Protect a separate shared read-modify-write counter with ordered handoff.
  Require 25,000 increments per hart, 50,000 total, measured overlap on a
  common time base and observed contention. Exercise a forced unlocked
  lost update separately. Preserve failing results and capture board timing,
  serial counts and simulation controls, including a dropped IPI.

No scheduler migration, full Ferrix SMP, certification or landing approval
is implied. The gate-host ledger is unavailable locally.

## Experimental two-hart scheduler, 2026-12-17

**OK if** this isolated stage 5 build preserves the earlier protections
and meets the conditions below. This supersedes the stage 4 stackless
worker assumption only for the new scheduler. No landing is covered.

* Check the enlarged immutable image against every decoder, high alias,
  linker bound and reserved range. Test overlapping fetches and data requests
  under SDRAM refresh and timer delivery. Each response must reach exactly
  its owner once. Prove progress for both harts and repeat stage 4 controls.
* Account for every frame before launch. A thousand 4 KiB stacks consume
  4,096,000 bytes. Reserve separate bounded, aligned scheduler stacks, trap
  frames and records. Check canaries, saved stack bounds and actual use.
  Reclaim only from another stack after the last reference is gone. Check
  free counts and exclude holes, live aliases and prior test reservations.
* Publish the initialized primary list before secondary claims. Demonstrate
  exclusive ownership and exactly one completion per ID, with nonzero work
  on both harts. Count only successful remote claims as steals. Keep resumed
  tasks on their owner. Check saved state across yield and block, early
  wakeups, no execution while blocked and bounded completion. Reject
  duplicate claims and missing wakes in controls.
* Allocate both RunQueues and all boxed Slots on hart 0 before releasing
  scheduler work. Transfer exclusive queue ownership without live Rust
  aliases. No secondary allocation, deallocation, implicit drop of boxed
  state, logging or allocating error paths. Return ownership after quiescence.
  If the original ferrix-sched queue cannot fit, report the substitute
  separately and omit any claim to have exercised that crate.
* On private timer exit preserve x1–x31, PC, privilege and interrupt state,
  switch to the correct scheduler stack before Rust, mask nested entry and
  rearm without replaying stalled work. Observe genuine preemptions and
  resumption of all six non-yielding tasks, including register canaries.
  Charge actual elapsed task time in the queue's units. Compare independent
  per-hart runtime measurements against weighted shares with a bound set
  before testing. The reference in src/kernel/core/sched/check.rs uses two
  nice 0 and one nice −3 spinner per hart over 150 ms. Report deviations,
  switches, completed tasks and steals. Inject timer loss and bad context
  restore with an independent timeout and capture hardware serial results.

This is an experimental subset. Initial remote claims do not demonstrate
active migration, periodic balancing or the scheduler-dependent shootdown
tests in src/kernel/core/main.rs. No full stage 5 or assurance claim follows.
The gate-host ledger is unavailable locally.

## Experimental stage 6 user entry, 2026-12-17

**OK if** the isolated build meets these conditions. This extends the local
test only. The reference is docs/roadmap/stage-06-user-mode.md.

* Reserve the complete page-rounded SDRAM image before either hart starts.
  Update the handoff, metadata bounds, allocator, permission sweep and
  exhaustion counts. Stage 5 memory.rs writes the last word and every row
  during probe. Exclude the reserved range from all destructive tests.
  Read back the complete image against trusted ROM, including fill bytes,
  drain and disable DMA, seal every alias, then release hart 0. Corruption,
  truncation, timeout or interrupted initialization must prevent entry.
* Invalidate both instruction caches at reset. Enforce fetch permissions
  even on hits. Bind fills to the correct owner and physical line. Drain
  or discard stale responses across traps, redirects and mapping changes.
  Exercise both harts under refresh and contention, with cold misses, line
  boundaries, conflicting tags and stale-cache controls. Repeat prior stages.
* Confirm the peer has parked and cannot touch the user frames. Validate
  RV64 static ELF bounds, sizes, alignment, non-overlap, entry and permissions
  before copying. Zero all padding, stack and uninitialized bytes. Seal RX
  against every writable alias before execution. Invalidate stale instruction
  lines before entry and reuse. Permit U only its RX image and RW/NX data.
* Enter U with clean registers, ABI-aligned stack and a separate trusted
  kernel stack via mscratch. Confirm prior mode and exact cause on each trap.
  Preserve integer context, advance only valid ECALLs and retry the original
  access after zeroing and mapping its owned page. Count actual resolutions
  around execution. Reject wrong addresses, execute faults and repeat faults.
  Identify a fixed-window access fault accurately if no MMU page fault exists.
* For write, bound the count and check overflow and every affected user
  range before UART output. Copy only through validated translations.
  Reject kernel pointers, crossing into a hole, bad descriptors and unknown
  calls. Check the returned byte count and actual user-supplied output.
  Require a U exit_group with status 42 and no further user execution.
  Revoke mappings and verify frame recovery after exit and error paths.
* Capture simulation controls and fresh board traces. Include denied writes
  to sealed code, stack execution, corrupt boot bytes, an invalid ELF, bad
  user pointers and a missing demand fault. A greeting alone proves none
  of these. Report only fixed-map user entry, fault retry, write and exit.

No full MMU, copy-on-write, process scheduling, certification or landing
approval follows. The gate-host ledger is unavailable locally.

## Experimental stage 7 Linux ABI, 2026-12-17

**OK if** the isolated build keeps the previous stage checks and meets
these conditions. This is a local design review pending evidence.

* Preserve the stage 6 single-segment validator for its probe. Use a
  separately bounded static ELF loader for the shell. Validate the RV64I
  instruction and calling convention requirements of all linked code,
  including musl startup, compiler helpers and any atomic operations.
  Record upstream versions, source digests, configuration, local adaptations
  and final image digest. Distinguish toolchain changes from ABI workarounds.
* Receive into owned, non-executable staging frames only after the peer
  parks. Bound the exact length before accepting bytes. Check timeouts,
  overrun, truncation, framing and a digest pinned independently in the
  trusted image. Stop reception and prevent mutation before parsing. Test
  corrupt and oversized transfers with no entry. Keep diagnostics and
  transfer echoes separate from the shell evidence.
* Check every load segment, arithmetic, page-rounded overlap, zero fill,
  alignment, stack guard, entry, program headers, argv, envp and auxv.
  Enforce W^X across aliases. Keep two independent register records and
  private writable frames. Revoke stale fills and translations on switch,
  exec and frame return. Test different contents at identical virtual
  addresses, denied cross-slot access and stale instruction reuse.
* Prove real timer preemption and progress in both slots. Preserve registers,
  PC and privilege on a trusted kernel stack. Serialize process transitions
  with interrupts masked. Implement the supported clone(SIGCHLD) subset
  with distinct parent and child returns, private memory and rejection of
  unsupported flags. Validate exec inputs before replacing the old image.
  Demonstrate failed exec resumes the caller and successful exec never does.
  Exercise wait before and after exit, correct PID and encoded status, one
  reap, ECHILD, and exhaustion without leaks. Check baseline frame recovery.
* Check full user ranges and bounded strings, vectors and output pointers
  before side effects. Include wraparound, cross-page, inaccessible and
  read-only destinations. Return Linux negative errno including ENOSYS
  for unknown calls. Document the subset and avoid invented success.
* Run the original tools/common/xtask/src/shell.rs SCRIPT via static musl
  BusyBox sh -c. Require all seven EXPECTED lines in order after the fresh
  launch marker, including script: printf 42, then actual process exit 7.
  Distinguish the separate clone/exec/wait test from this builtins-only
  script. Capture simulation controls and fresh board output. Without the
  external shell run report partial ABI bring-up only.

No general Linux compatibility, certification or landing approval follows.
The gate-host ledger is unavailable locally.

## Experimental stage 8 UART bootstrap and VFS, 2026-12-17

**OK if** the isolated build keeps stages 1–7 working and meets these
conditions. The trusted computing base now includes the host, JTAG and
UART path. A transfer checksum detects errors but cannot authenticate a
kernel supplied alongside its checksum. No secure boot claim follows.

* Bind the authorized adapter, FPGA image, fixed kernel length, checksum
  and archive digest to the local build. Separate the two receive phases.
  Hold both harts until the full 128 KiB bank, including padding, passes
  SDRAM readback against the local expected checksum. Drain writes, revoke
  bootstrap write access, lock every alias and invalidate instruction
  caches before entry. Fail closed on reset, timeout, malformed framing,
  overrun, wrong length or corruption. Keep flash and SD unchanged.
* For a top-of-bank image reserve [0xfe0000, 0x1000000) in all decoders,
  probes, allocator bounds, handoff and permission checks. Stage 7 reuses
  0xd00000 for staging after scheduler stacks retire. Prove this lifetime,
  ownership and archive capacity before receipt. Disable mutation before
  checking the kernel-pinned SHA-256 over the exact archive and parsing it.
* Validate newc headers, hex fields, checked lengths, padding, terminated
  names, file types and trailer. Bound entries and storage. Reject unsafe
  paths, duplicate names and unsupported links or device nodes. Never
  follow an archive symlink during extraction. Reject malformed input
  without exposing a partial namespace. Test the parser independently of
  digest rejection. Keep executable bytes immutable through ELF loading.
* Bound path walks, symlinks, descriptors, directory cursors and file
  growth. Enforce root confinement, final-link rules and correct errno.
  Check all user ranges before mutation. Keep descriptor flags distinct
  from shared open offsets through dup, fork, exec and close. Test failed
  rename, truncation, unlink with an open handle, resource exhaustion and
  cleanup. Derive proc entries and maps from actual process state. Restrict
  device access to implemented nodes. Preserve previous process isolation.
* Run tools/common/xtask/src/vfs.rs COMMANDS unchanged over one namespace
  with real static musl BusyBox. Require ls -R /proc to list self and reach
  maps, cat /proc/self/maps to produce ordered non-overlapping mappings,
  and the original TMPFS_SCRIPT to print all 14 expected lines in order.
  Require statuses 0, 0 and 8. Capture actual child exec and wait results
  for mkdir, mv, ln, cat, rm and rmdir. Separate kernel diagnostics and
  transfer data from command output. Verify the fresh hardware transcript
  independently. Report the separate APPLETS group only if run.

Keep failing controls for transport, readback, digest, parser, VFS and
command output. This is an internal design review pending evidence, with
no standard profile, certification or landing approval. The gate-host
ledger is unavailable locally.

## RV64 source integration, 2026-12-17

**OK if** the move separates the reusable CPU, board, architecture
interface and experimental kernel composition as follows. No new ring,
classification waiver or change to the reference architecture list is
needed. This is a local design review pending a diff and evidence.

* Put synthesizable processor logic in src/cores/riscv64 and Nano wiring,
  constraints, test benches and board build glue in
  src/cores/boards/tang-nano-20k. Document the new source group and any
  board-specific tool location in docs/LAYOUT.md. Keep generated binaries,
  dependencies and personal device state out of the source tree.
* tools/common/check/check-item-boundary.py walks every Rust file under
  src/kernel/core even behind cfg. The manifest assigns arch/** to core.
  The checker also requires exactly one owning kernel crate by mod edges.
  A second overlapping ring or a standalone Cargo build cannot fix this.
* Place real RV64 entry, trap and context assembly under
  src/kernel/core/arch/riscv64 and its linker script under src/kernel/linker.
  If adding Rust there, use a real target-gated riscv64 module reached by
  src/kernel/core/arch/mod.rs from kernel_core.rs and exercised by the port.
  Keep the core interface independent of the VFS, shell and board harness.
  Without a facade edit, keep assembly there and put the Rust bindings
  with the separate experimental build. Review the assembly manually
  because the Rust classifier does not enumerate it.
* Keep the standalone crate root, allocator integration, process tests and
  VFS glue in src/cores/boards/tang-nano-20k/kernel, outside the standard kernel
  module tree. Keep the opt-in generated build manifest outside src/kernel.
  Avoid new workspace kernel packages, dummy module edges, disguised Rust
  extensions and upward references. A later standard port needs its own
  design review for the composition, load and core split.
* Compare moved bodies and generated inputs, account for changed includes,
  rerun the boundary and layering gates, board build, simulation controls
  and boot checks. Review every shared item change and carry affected
  coverage before any landing. No permission to land or assurance claim
  follows from this internal review. The gate-host ledger is unavailable
  locally.

## KernelEntry and combined UART image, 2026-12-17

**OK if** this local experiment meets these conditions. This replaces
the earlier two-transfer design. The ABI begins at KernelEntry. EFI
services, page tables and firmware security remain outside this review.

* Use ferrix-bootinfo directly and remove the generated source rewrite.
  Gate Arch::Riscv64 = 3 and the ELF 243 and riscv64 name arms together.
  Preserve all existing discriminants and layout. Resolve the explicit
  lib.rs version rule before editing it. One isolated option is RV64
  version 10 with existing targets retaining version 9. Generate both ROM
  and kernel from the same target definition. Test wrong versions, layout
  offsets, unchanged host behavior and the RV64 build.
* Reset with interrupts masked, a 16-byte aligned stack matching the
  record and hart 1 held. The loader supplies a0. Bind _start to
  ferrix_bootinfo::KernelEntry with one pointer and no return. Never
  synthesize the pointer inside the kernel or depend on a1. Check the
  immutable ROM address, alignment and raw architecture tag before
  forming Rust references. Ensure enum values and descriptor pointers
  are valid by construction before validate(). Reject a wrong pointer,
  tag or version without dereferencing invalid data.
* Receive exactly 393216 bytes. Place the first 131072 bytes in
  [0xfe0000, 0x1000000) and the remaining 262144 in [0xfa0000, 0xfe0000).
  Check readback against the trusted build CRC in wire order including
  padding. Inject faults in both banks and at their boundary. Timeout,
  truncation, framing error or mismatch must prevent entry. Retire the
  writer and seal all aliases before release. CRC detects accidental
  errors on a trusted host connection and provides no authentication.
* Allow execution only via the kernel image mapping. Protect the direct
  alias and initrd as RO/NX. Keep both out of destructive probes and free
  lists. The sorted handoff map must describe 64 Initrd and 32 Kernel
  pages, leaving 1936 SDRAM frames after 16 metadata pages. Reconcile all
  reservations. Test denied alias writes and execution from the initrd.
* Obtain the archive via BootView::initrd(), validate its range against
  the map and verify the kernel-pinned SHA-256 over a defined length.
  Cover all padding in the digest or check every remaining byte is zero.
  Reject bad lengths, overflow, wrong digest, invalid trailer and nonzero
  trailing garbage before exposing files. Preserve prior archive controls
  and capture simulation evidence and fresh board output.

No landing approval or standard profile change follows. The gate-host
ledger is unavailable locally.
