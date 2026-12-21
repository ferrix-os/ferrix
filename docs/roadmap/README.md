# Ferrix — roadmap

Ferrix is an operating system in Rust for x86-64, AArch64 and ARMv7-A, and,
under QEMU only, RV64 (`docs/riscv64.md`). Its
first goal, compiling Rust on Ferrix, is met; the goal since is a
Hyprland-shaped desktop, then Steam, and after Steam a Windows game,
*Arknights: Endfield* (stage 23, 2026-10-10). This page is the short version; each
stage has its own page, and the details are linked at the end.

The sidebar marks each stage: ✓ done, ◐ in progress, ○ not started.

## Where it stands (2026-12-21)

**Done**

- Stages 0–12 run in every boot test on all three architectures; ARMv7-A also
  boots on an STM32MP157D-DK1 board. RV64 boots them too under QEMU's `virt`,
  `max` included, reached by `--arch riscv64` and not yet in `--arch all`
  (2026-12-20, `docs/riscv64.md`).
- The first goal is met: `rustc` compiles and runs a program on Ferrix
  (stage 16).
- Display, input and the compositor (stages 17 and 18), networking, dynamic
  linking and sysfs.
- **Stage 13**, namespaces, cgroups and seccomp, as built: the
  mount, user, UTS, IPC, cgroup, pid and network namespaces, the cgroup
  controllers (`pids`, `memory` with reclaim and `memory.high`, `cpu`
  with `cpu.max`, `io` with `io.max`, freezing), seccomp's filters, `TRAP`
  and `TSYNC`, and Syscall User Dispatch. `test-container`, an unprivileged
  user namespace with a pid 1 under a memory limit and a seccomp filter,
  passes on all three architectures (2026-10-14). What the stage was first
  written to hold beyond that (time namespaces, unprivileged mounting,
  reclaim of the dentry and inode caches and the rest) is the
  [follow-ons](follow-ons.md), all built and on `main` since 2026-10-26 (the
  gate host's runs each commit named as owed are not recorded in the tree).

**In progress**

- **Stage 15:** the init is done (L1 to L13), its sandboxing keys all in:
  L13a (`NoNewPrivileges=`, `PrivateTmp=`, `ProtectSystem=`), L13b
  (`PrivateNetwork=`, 2026-10-05) and L13c (`SystemCallFilter=`, 2026-10-08).
  `/sbin/init` boots every image, starts `devmgr` and runs the
  desktop as a service; logins go through `authd` (`docs/AUTH.md` phases 1 and
  2 but for K-C), hyprlock's lock over it included.
- **Stage 19:** the desktop composites on the GPU, and yserver, an X server
  in Rust, shows X windows on it; client pages as texture backing are left (the
  second-pass effects, `xray` and `no_screen_share`, landed on 2026-10-07, and
  `zwp_linux_dmabuf_v1` with a GBM-shaped allocator on 2026-10-08). waybar, fuzzel, hypridle and hyprlock,
  rewritten in Rust, run the customer's own config on `run-compositor
  --everything` (its X11 link landed on 2026-10-05).
- **Stage 20:** Ferrix builds its own x86-64 image, and since 2026-10-03 its
  own AArch64 image on Arm hardware: inside Ferrix on a Pixel 7, in crosvm.
  Its matrix's plan mode is complete since 2026-10-05 (S-2).
- **Stage 22 (Steam):** sound plays through `/dev/snd` and a PulseAudio-protocol
  server, Chrome plays video with sound, 32-bit x86 programs run, and Valve's
  `steamcmd` logs in to Steam. The Steam client draws its sign-in window
  through yserver (2026-09-29), with launch-side workarounds
  (`docs/STEAM.md`).
- **The channel round trip, toward seL4 (440 ns):** 2,556 ns at the
  2026-10-05 wind-down, from 37 us; step 1, step 2, step 3, step 4's fast path
  (in a build with `ipc_fastpath=on`, x86-64) and step 5's ERAPS and vector reset
  are in, and so are the cuts of 2026-10-07 and 2026-10-08 (the FS and GS
  skip, user-side inlining, a live count of filtered threads): about 1,048 ns
  on 4066f41dd in the faster of a boot's two modes, 873 ns after the FS and GS
  skip in one quiet window, and the later figures were taken on other bases and
  are not summed ([the page](ipc-round-trip.md)); the rest of step 5 is left
  (`docs/OPAQUE-KERNEL.md` §9.11). Two landings of 2026-10-08 evening are not
  cuts: `cpu.stat`'s charge is kept back per run queue (the controllers had
  made it a walk up the job tree at every direction; about 237 instructions
  fewer a round trip, preliminary), and a wait holds preemption off through its
  last look (F-69, a lost wake that stalled `bench-ipc` on ARMv7-A), which costs
  about 60 ns on the general path until a cheaper hold is written. On
  ARMv7-A a switch between two programs that never used VFP moves none
  (lazy VFP, §9.15), not yet timed.
- **The installer:** an MVP installs Ferrix on a VM's disk (2026-09-28); the
  root volume is made to its partition's size (I3, 2026-10-19); A/B system
  slots give an update a trial boot and a way back (2026-10-11); NVMe, AHCI and
  a PC's xHCI have drivers (the NVMe driver has driven a real WD SN720 through
  VFIO and installed Ferrix onto it); a netboot stick boots a bare-metal PC
  (2026-10-15). The first release, v0.1.0, was tagged on 2026-10-20 and built
  none of its assets; v0.1.1 (2026-10-21) carries the x86-64 desktop as a zip
  that plain QEMU boots (`docs/RELEASES.md`). v0.2.0 (2026-10-29) is the
  first live ISO: Yoru from memory and the graphical installer, checked on
  QEMU machines and not yet booted on a real PC. `test-install` failed in the
  live medium's boot; its stated cause is fixed (0d9f41949) and no passing run
  is recorded (a BACKLOG row).
- **The customer's N150 box (stage 21):** Ferrix booted on it on 2026-10-15
  to a desktop on the firmware framebuffer, `/` on its SATA drive and the
  network up, on a branch; its drivers (AHCI, the YT6801's network, the
  framebuffer, VT-d, SMBIOS, an event log for panics) and an Intel GPU render
  driver, whose first GPU commands ran on the box on 2026-10-20, are on
  `main`, and since then its large GPU pages, 2 MiB VT-d entries, a second
  HDMI port's modeset and a ring-3 power driver. The kernel bring-up is
  evidenced on QEMU only so far, and several box runs are BACKLOG rows.
- **The switch to a microkernel (M0, `docs/MICROKERNEL.md`):** ordered by the
  customer on 2026-10-13. The build-flag system with its four kernel
  profiles, the load ratchet and a Ferrocene-version type-check are on
  `main`; so are the two fixes `smt=off` waited on (F-73, F-64) and the
  tooling for the performance baselines, which are not measured yet; M1's
  designs (K5, K6, K7, K10, K12) are reviewed ([its page](microkernel-m0.md));
  the overnight run of 2026-11-03 landed B5's orphan step and, by 2026-11-05,
  most of its other work (K1 to K7, K10 to K17, `linuxd` booting
  Linux programs, K8, K14, `btrfsd`, M6). `fast` builds on AArch64 since
  2026-11-05 and on x86-64 since 2026-11-26; `max` builds on AArch64 since
  2026-11-26 (level none held to sc4, no timing claim) and on x86-64 since
  2026-12-09 as a development build outside its claim (`docs/microkernel/FLIP.md`), and on RV64
  under QEMU since 2026-12-20. Under `max` an app can run as a native service since
  2026-12-11, started by the partition manager from its manifest, with steered ports, a TPM-sealed key
  and a debug-log budget (`docs/microkernel/NATIVE-SERVICES.md`, the MVP's platform; Ferrgate is the
  first such app). A `native` profile, `max` without `linuxd` from 8 MiB, is designed
  (`docs/microkernel/NATIVE-MAX.md`, 2026-12-20). The kernel's optional parts are crates under
  `src/kernel/extensions/` (the crate split's S0 to S5b, 2026-11-06 to -12),
  and a kernel with none of them builds with `board_glue=off` (`docs/microkernel/CORE-WITHOUT-EXTENSIONS.md` E1 to E4; E3, E5
  and E6 are not built).
- **Stage 14 (real-time):** one scheduler class, partitioned EDF with a hard
  CBS behind `schedule=edf`, is on `develop` since 2026-11-05 (`THREAD_RESERVE`,
  `test-reserve`); `schedule=windows`, static time windows with fixed priorities for `max`, is `built` on AArch64 since 2026-11-26 (`docs/microkernel/K9.md` §4, dc3160b29); the other classes were on pull requests #38 and #40, closed unmerged on 2026-11-08 and replaced by #51 (open, a draft), and `HardRt` and the
  stage's exit test are not built.
- **Chrome** runs headless and in a window, on glibc and on ferrousli, Ferrix's
  own C library. On ARMv7-A, Debian's armhf Chromium runs headless in 512 MiB
  under QEMU, and the DK1's SD card has a driver; neither has run on the board.
- **Live driver updates:** `devmgr` replaces the display driver with a new
  image while the machine runs, and goes back to the old one if the new one
  does not publish (2026-10-08, test images only: `docs/DEVMGR.md` §4.1).
- **Pixel 7:** boots natively on all eight cores, runs the desktop in a VM,
  and streams its log over USB.
- **Stage 23 (Arknights: Endfield):** the road from Steam to a Windows game
  through Wine with DXVK on NVIDIA's Vulkan, put on the roadmap by the
  customer on 2026-10-10; about 205 points as a first guess. Step 0 answered
  on 2026-10-13: the game's anti-cheat refuses to run in a virtual machine,
  so steps 4 to 6 wait for Ferrix on the machine. Wine starts on Ferrix,
  Direct3D 11 draws through DXVK and a Unity game starts in it, with no card,
  and Endfield's launcher draws its install dialog in Debian's Wine and in
  GE-Proton11-7's (2026-10-14); the game's download stopped on ENOSPC from
  Ferrix's btrfs, whose cause (a writable mount's page cache was never
  reclaimed) is fixed on `main` since 2026-10-15.
  Syscall User Dispatch and seccomp's `TRAP`, which Proton's Wine and the
  anti-cheat's direct calls need, landed on 2026-10-18. Since 2026-10-23
  Endfield, started from Steam, has run on the N150 box on its Intel GPU's
  driver and reaches its world on about half its starts (5 of 11 on
  2026-10-24), at about 25 frames a second at 720p, limited by the GPU
  (`docs/GAME-MODE.md`); the page's steps 4 to 6 are not yet brought up to
  the box's runs ([its page](stage-23-arknights-endfield.md)).
- **Stage 24 (the game path):** where a fullscreen game can be faster on
  Ferrix than on a stock Linux desktop: input to scan-out, and even frames
  under a background load. A design (`docs/GAME-PATH.md`) the customer made a
  stage on 2026-10-10; its rig's R1 to R3 (the frame recorder, the latency
  probe, the load and the pinned guests) landed on 2026-10-14, I1 (input's
  time and thread) on 2026-10-15, and nothing is measured on the card yet. About
  68 points before the game domain; the game domain (52) is stage 14's
  ground and an open decision, as eight more are. It stands on stage 21's
  unlanded zero-copy work ([its page](stage-24-game-path.md)).
- **Stage 25 (Yoru, the main UI):** the customer's design "Yoru WM" as the
  desktop's look and shell on hyprix (`docs/DESKTOP.md` §6, 2026-10-24).
  Built: the tokens, the dock and its stash, the launcher's look, the
  sidebars with the weather and the quick settings, the wallpaper picker and
  the theme engine, Files (`shelf`), Nocturne for GTK and `portald`, and
  Chrome's GTK volumes; to do: the palette, snapping beyond halves, the
  helpers, and the lock, notifications and switcher in the tokens
  ([its page](stage-25-yoru.md)).
- **Since 2026-10-21, besides the stages (details in [Where it stands](where-it-stands.md)):**
  the repository flow (landings on `develop`, `main` moved by a fast-forward
  promotion); `lode`, a log manager, and tole, a UI framework in a repository
  of its own, with Settings and the log viewer drawn by it and a settings
  writer behind a trusted prompt; the GNOME-like desktop on hyprix (floating
  windows, hot-plugged screens, notifications) and a Vulkan helper process
  that draws its frames; the machine check and memory failures handled at
  eight points (the log, AMD, CMCI, a system call's copy, a clean cached
  page, a ring-3 driver, a quarantined core, a RAM scrubber) with the bad
  frames kept out of the next boot; per-processor heap caches, the
  initramfs's memory given back and PCIDs; suspending one program; and the
  first four slices of product signing (the loader verifies a slot's signed
  manifest; `present` keeps it off until a release key exists).

- **Since 2026-11-05** (details in [Where it stands](where-it-stands.md)):
  v0.3.0 (tagged 2026-11-08), v0.3.1 (2026-11-25) and Rust 1.99.1; memory under pressure (the heap
  reclaims at the floor and asks the OOM kill for room, a btrfs abort no longer
  poisons reads, `memkeep` keeps free memory above a mark), a hung program
  restarted rather than the machine reset, kernel stacks of five, six and five
  pages with a check that holds the deepest path, an exit that is never refused,
  `/proc/meminfo` and resident counts kept rather than walked, a futex wait on
  no queue and an epoll wait that does not walk its registrations, fixes and a
  fuzz target for the Intel GPU's front end, and the boot splash. The
  page-fault path of 2026-11-07 was reverted on 2026-11-08 (Endfield exited
  after its first fork). `origin/main` was at 9b339e738 on 2026-11-08 and has stood at
  e29336d25 (2026-11-26, then `develop`'s tip) since.

- **Since 2026-11-13** (details in [Where it stands](where-it-stands.md)):
  `max` builds on AArch64 (`schedule=windows` and `kernel_memory=retyped`
  built there) and `fast` on x86-64 as well; F-121 to F-130 filed and closed
  in one day; package updates (a signed repository index, `pkg update`,
  `pkg newer`, `pkg upgrade`, `docs/UPDATES.md`); `mlock` and its kin
  accepted; v0.3.1 (2026-11-25); CI's six-hour Miri runs cut. No commit reached
  `develop` from 2026-11-27 to 2026-12-08.

- **Since 2026-12-09** (details in [Where it stands](where-it-stands.md)):
  the RV64 port, from its first boot to `max` on QEMU (2026-12-17 to -20), and
  an RV64 softcore for the Tang Nano 20K FPGA board beside it; native services
  under `max` (the MVP's platform, NS-4a to NS-14 but NS-7b's later steps);
  a Linux-free web appliance serving the website's live host; `ferrix-std` on
  the stable compiler; the native profile's design and `ferrix-sys`'s traits;
  findings F-131 to F-153; coverage evidence by item anchors; `docs/generated`
  no longer committed. `origin/main` was promoted to 567cacaf0 on 2026-12-13.

**Next:** cutting test and gate run time, the customer's priority one
(`docs/TEST-TIME.md`), then Steam's workarounds and the namespaces under
them; what is red, parked and waiting is in
[Where it stands](where-it-stands.md).

**Not started**

- Stage 14's `HardRt` and exit test are the nearest to it among the stages.
- [Rust's `std` for native programs](native-std.md) (2026-12-12): a plain
  `fn main()` and `std` for programs outside `linuxd`. The crate route's first
  step is built (`ferrix-std` on the pinned stable compiler, 2026-12-13); the
  toolchain route waits on the customer.
- [Large files for native services](large-files.md) (2026-12-12): a native
  service serving files from a `btrfsd` grant instead of in-memory data images,
  on NS-7b's design.
- [Native web apps behind a native web server](native-upstreams.md)
  (2026-12-12): dynamic content from a native app over a granted link between
  two apps' services, which the platform refuses today.
- [The first native web app: private shares](first-native-app.md) (2026-12-12): the
  plan that orders the cross-app link, storage and the clock towards one useful app.

**Under way, but outside the list above:** stage 21, NVIDIA's own driver on the
RTX 3060 (`docs/NVIDIA.md`): N0, the kernel prerequisites, and N1, the GSP
booting with `nvidia-smi`, are on `main`, and so are N2 to N4, the desktop on
the card's monitor and the kernel half of N3b's dmabufs.

## Forecast

- About **3,072 points** were left on 2026-11-03, the last count, at the
  forecast rate of 20 a day: they end on 2027-04-06 (2026-12-31 at 53 a day,
  what landed from 10-06 to 10-31). The scope was 442 on 2026-09-26 and 518 on
  2026-10-08; on 2026-11-03 every row outside it was estimated and added, 2,554
  points, many of them guesses. The recount and each row's basis are in
  [Status](status.md).

## Details

- [Where it stands, in full](where-it-stands.md): every stage's state, one
  paragraph each.
- [Status, estimates and forecast](status.md): the status table, velocity,
  burndown and Gantt charts.
- [The native channel round trip](ipc-round-trip.md): domain-call p50 against
  seL4's 440 ns, a chart and a table of every point.
- [How this roadmap works](about.md): the two rules that order the stages, and
  how sizes are given.
- [How to edit the roadmap](HOW-TO-EDIT.md).

<!-- The stage index below is generated from the headings by `python3 tools/common/gen/split-roadmap.py index`; do not edit it by hand. -->

## The stages

One file a section, in the roadmap's order. The status is the heading's
✅ or `done`, and otherwise the status table's rows for that stage;
the size is what the heading says. [HOW-TO-EDIT.md](HOW-TO-EDIT.md) says
how to change a stage, add one, or carry a branch's edits of the old
single file across.

| Stage | Section | Status | Size, as the heading gives it |
|---|---|---|---|
| 0 | [Foundation](stage-00-foundation.md) | ✓ done |  |
| 1 | [Boot, both architectures](stage-01-boot-both-architectures.md) | ✓ done |  |
| 2 | [Physical and virtual memory](stage-02-physical-virtual-memory.md) | ✓ done |  |
| 3 | [Traps, interrupts, time](stage-03-traps-interrupts-time.md) | ✓ done |  |
| 4 | [SMP](stage-04-smp.md) | ✓ done |  |
|  | [ARMv7-A — a third architecture](armv7a.md) | ✓ done |  |
| 5 | [Tasks and the scheduler](stage-05-tasks-scheduler.md) | ✓ done |  |
| 6 | [User mode](stage-06-user-mode.md) | ✓ done |  |
| 7 | [The Linux syscall ABI](stage-07-linux-syscall-abi.md) | ✓ done |  |
| 8 | [VFS, initramfs, the pseudo-filesystems](stage-08-vfs-initramfs-pseudo-filesystems.md) | ✓ done |  |
| 9 | [The native ABI: handles, channels, ports, VMOs](stage-09-native-abi.md) | ✓ done |  |
| 10 | [Userspace drivers](stage-10-userspace-drivers.md) | ✓ done |  |
| 11 | [Block core and btrfs, read](stage-11-block-core-btrfs-read.md) | ✓ done |  |
|  | [Networking — sockets, a net core, virtio-net](networking.md) | ✓ done |  |
|  | [Dynamic linking — PIE, `PT_INTERP`, a loader](dynamic-linking.md) | ✓ done | done 2026-09-23: 39 points, and ferrousli's port at ≈ 34 |
| 12 | [btrfs, write](stage-12-btrfs-write.md) | ✓ done | ≈ 60 points, spent |
|  | [sysfs — the device tree, fed by the services that own it](sysfs.md) | ✓ done | 26 points, spent |
|  | [Chrome — a browser on Ferrix](chrome.md) | ◐ in progress | headless and in a window, 2026-09-24; the DK1 ≈ 45–55 points |
|  | [Claude Code — Anthropic's coding agent on Ferrix](claude-code.md) | ◐ in progress | the command line, 2026-09-30; the desktop app assessed, 2026-10-14 |
| 13 | [Namespaces, cgroups v2, seccomp](stage-13-namespaces-cgroups-v2-seccomp.md) | ✓ done | month |
|  | [Namespace and cgroup follow-ons](follow-ons.md) | ✓ done | unsized; built and landed 2026-10-26 |
| 14 | [Real-time domains](stage-14-real-time-domains.md) | ◐ in progress | month |
| 15 | [A real userland](stage-15-real-userland.md) | ◐ in progress | week |
| 16 | [`rustc`](stage-16-rustc.md) | ✓ done | the goal; ≈ 40 guessed, 8 spent |
| 17 | [Display and input](stage-17-display-input.md) | ✓ done | 74 points, spent |
| 18 | [The compositor](stage-18-compositor.md) | ✓ done | 96 points, spent |
| 19 | [Hyprland fidelity, and the GPU](stage-19-hyprland-fidelity-gpu.md) | ◐ in progress | 178 points, about 8 left |
| 20 | [Self-hosting](stage-20-self-hosting.md) | ◐ in progress |  |
| 21 | [Bare metal, and a GPU of Ferrix's own](stage-21-bare-metal-gpu-ferrix.md) | ◐ in progress | unsized, over 100 points |
| 22 | [Steam](stage-22-steam.md) | ◐ in progress | unsized, over 300 points |
| 23 | [Arknights: Endfield](stage-23-arknights-endfield.md) | ◐ in progress | ≈ 205 points as a first guess, step 5 unknown |
| 24 | [The game path](stage-24-game-path.md) | ◐ in progress | ≈ 68 points before the game domain, about 190 with it and the later rows |
| 25 | [Yoru, the main UI](stage-25-yoru.md) | ◐ in progress | 63 points estimated; about 30 built |
|  | [Microkernel M0 — the build flags, the baselines, the checks](microkernel-m0.md) | ◐ in progress | ≈ 45–60 points |
|  | [Rust's `std` for native programs](native-std.md) |  | ≈ 30 points, a first guess; the toolchain route unsized |
|  | [Large files for native services](large-files.md) | ○ not started | ≈ 40 points, a first guess; NS-7b's 18 of them designed |
|  | [Native web apps behind a native web server](native-upstreams.md) | ○ not started | ≈ 38 points, a first guess; the cross-app link's design first |
|  | [The first native web app: private shares](first-native-app.md) | ○ not started | ≈ 67 points, a first guess |
|  | [Written ahead of their stage](written-ahead.md) |  |  |
|  | [Continuously, from stage 1](continuously.md) |  |  |

<!-- End of the generated stage index. -->
