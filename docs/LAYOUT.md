# Layout

Where everything in this repository lives, and where a new thing goes. The
top level has four directories: the source of everything that runs on
Ferrix and the tests around it, the host tools that build and drive it, the
documents, and the data files the image ships.

```
src/         everything that runs on Ferrix, and its tests
  boot/        loaders: what runs before the kernel
  kernel/      the kernel
  lib/         host-testable logic, grouped by layer
  user/        programs that run in ring 3
    system/      first party: what Ferrix needs to be useful
      native/      on Ferrix's own ABI: runtime, devmgr, drivers
      linux/       on the Linux ABI, each its own cargo workspace
    apps/        optional programs, each a folder of its own that xtask finds
  tests/       test programs and fuzzing that live outside any one crate
tools/       everything that runs on the host
  common/      the build driver, gates, generators, fetchers
  vendor/      host tools for one vendor's hardware
docs/        design documents, the roadmap, the SysML model, certification,
             the brand, the website
assets/      data files that ship in the image
```

Hardware-specific parts go under `vendor/<vendor>/<device>/` wherever a
directory has them (`src/boot/`, `tools/`, `docs/`), and everything else
under `common/` beside it. The vendor is the prefix of the chip's
device-tree `compatible` (`google`, `st`). Drivers are the exception: they
are grouped by what they drive, as in Linux's `drivers/`, whoever made the
chip.

The root `Cargo.toml` is one workspace: `src/boot/`, `src/kernel/`,
`src/lib/`, `src/user/system/native/` and `tools/common/xtask/`. Everything under
`src/user/system/linux/`, `src/tests/` and `tools/vendor/` is a workspace of its own,
built by xtask from inside its directory.

## `src/boot/`

| Path | What |
|---|---|
| `src/boot/common/bios/` | Experimental x86-64 GRUB Multiboot2 bridge for local QEMU. Built separately by `tools/common/test/bios.sh`. |
| `src/boot/common/uefi/` | The UEFI loader (`ferrix-boot`) for x86-64, AArch64, ARMv7-A and RV64. Reads the kernel, builds the address space, leaves firmware. |
| `src/boot/vendor/google/pixel7/` | The second-stage loader the Pixel 7's Android bootloader starts, and `mkbootimg.py`. |

Only `src/boot/*` and `src/kernel/` are freestanding;
`tools/common/xtask/src/workspace.rs` holds that list.

## `src/cores/`

Hardware: processor logic and the boards it is wired into, with no Ferrix
kernel source (`src/cores/boards/tang-nano-20k/review.md`, 2026-12-17).

| Path | What |
|---|---|
| `src/cores/riscv64/` | The synthesizable RV64 softcore (Verilog). |
| `src/cores/boards/tang-nano-20k/` | The Tang Nano 20K's wiring, constraints, test benches and build glue (`kernel.py`, `verify.py`, the shell scripts), and in `kernel/` the fixed-map experimental RV64 kernel `kernel.py` builds: a crate of its own, outside `src/kernel/` and so outside every kernel walker, since it is no part of Ferrix's kernel. Ferrix's own RV64 port is `src/kernel/core/arch/riscv64/` (`docs/riscv64.md`). |

## `src/kernel/`

The kernel, as four crates along the certified item's rings
(`docs/KERNEL-CRATES.md`): `ferrix-kernel-core` and `ferrix-kernel-item`,
whose manifests are in `core/` and `item/` and whose roots are
`src/kernel_core.rs` and `src/kernel_item.rs`, beside the binary's
`src/main.rs`, and `ferrix-kernel-load`, the Linux personality, a part of its
own in `extensions/personality/linux/` since S5 of the crate split; `src/`
holds the core's and the item's files, the shim and the crate roots. `checks/` is `ferrix-kernel-raised-checks`'s
manifest, root `src/kernel_raised.rs`: the core and item check files that need
the load, which only the binary links (`docs/microkernel/CRATE-SPLIT.md` S5). Its source paths are load-bearing: the certification
evidence (`docs/certification/coverage-*.json`) and the baselines in
`tools/common/data/` anchor to `src/kernel/core/**` by file and line, so a file moved
inside `src/kernel/core` means regenerating that evidence, and every file has a
ring in `tools/common/data/certification-item.json`.

| Directory | Holds |
|---|---|
| `src/kernel/core/arch/<isa>/` | What one instruction set architecture defines: entry and traps, context switch, signal frames, bringing up the other processors, speculation defences, the architected timer, and the interrupt controller a core reaches through system registers (`aarch64/gic/`, x86's APIC). How well each is supported: `src/kernel/core/arch/README.md` |
| `src/kernel/core/arch/arm_common/` | Drivers for Arm peripherals both Arm architectures can have: the GICv2, the PL011 and the STM32MP1's USART |
| `src/kernel/core/platform/<vendor>/<soc>/` | The kernel's part in one system on chip's devices, found in the device tree at boot: `google/gs201` (the Pixel 7's watchdog, core ring); the load ring's board glue, `st/stm32mp1` (the DK1) and `google/gs201/usb`, is in the parts `src/kernel/extensions/board/{stm32mp1,gs201-usb}/` since S2, the vendor being the prefix of the chip's device-tree `compatible`. Declared inline in the root of the crate that holds each file (`kernel_core.rs`, `kernel_load.rs`), and each file has its own ring |
| `src/kernel/core/discovery/` | Finding what the machine has and handing it to ring 3: `acpi` and `fdt` reach the firmware's description of the machine, `pci` walks the buses it describes, and `devmgr` starts `devmgr` with what was found. The parsers are the host-testable crates in `src/lib/platform/`; what the kernel does for a running driver (device nodes, IOMMU domains, interrupts) stays outside |
| `src/kernel/extensions/personality/linux/interfaces/` | The kernel's end (in the Linux personality since S5b, 2026-11-12; at `src/kernel/core/interfaces/` before) of each ring-3 driver's protocol, not a driver: `block_ring`, `display`, `render`, `input`, `audio` (and `logctl` and `net_ring`, parts since S3 and S4). Each checks its channel against the protocol crate in `src/lib/proto/` and publishes what the driver serves (a disk, a card, an event node). The drivers themselves are processes under `src/user/system/native/drivers/` |
| `src/kernel/core/` otherwise | Everything the architecture does not change: memory, scheduling, objects and the system-call core; the filesystems, sockets and Linux system calls are the Linux personality's, in `src/kernel/extensions/personality/linux/` |
| `src/kernel/extensions/<group>/<name>/` | The optional parts (`docs/microkernel/CRATE-SPLIT.md`): each a crate with its own `Cargo.toml`, `src/lib.rs` and its files under `src/` at the module path they had in `src/kernel/core`, its lift twin (if linuxd builds it) in `lift/`. A part that is its own group sits at `<name>/`: `settings/` (`ferrix-kernel-settings`, S1); `board/stm32mp1/` and `board/gs201-usb/` (`ferrix-kernel-board-*`, S2) hold the board glue, `device/logctl/` (`ferrix-kernel-logctl`, S3) the log's control channel, `device/net-ring/` (`ferrix-kernel-net-ring`, S4, the first part on the load) a network driver's ring. Each part's `src/` is a root in `kernel_source_roots`, its files in the `load` ring by one line |

`#[cfg(target_arch)]` appears only under `src/kernel/core/arch/`
(`tools/common/check/check-crate-layering.sh`, rule 4). So a driver that only one
architecture can compile lives under that architecture, and one under
`platform/` compiles everywhere and does nothing on a machine without its
chip. `#[path]` is not used: a module lives where its `mod` line says.

## `src/lib/`

Architecture-neutral, host-testable logic — the only code `cargo test`, Miri
and the fuzzers can reach, which is why it is kept out of `src/kernel/`.
`tools/common/check/check-crate-layering.sh` enforces that no lib depends on the
kernel or a loader. Each crate sits in exactly one group:

| Group | Holds | Crates |
|---|---|---|
| `src/lib/proto/` | The interfaces between components: the ABIs the kernel offers, the rings and control protocols it shares with ring-3 drivers, the loader hand-off | `linux-abi` `errno` `native-abi` `native` `bootinfo` `devmgr-proto` `drvupdate-proto` `blkring` `netring` `displayctl` `renderctl` `inputctl` `sndctl` `logctl` `auth-proto` `pkg` `splash` |
| `src/lib/kernel/` | Kernel-internal cores: memory, scheduling, synchronisation, objects, randomness, the process stack image, the vDSO, the panic screen | `frame` `heap` `kmem` `paging` `vma` `sched` `sync` `objects` `cgroup-model` `fallible` `crng` `seccomp` `ustack` `vdso` `qr` `fbtext` |
| `src/lib/platform/` | Parsers for what firmware and the boot medium hand over, and which of the two descriptions a machine is read by | `acpi` `fdt` `description` `pci` `elf` |
| `src/lib/fs/` | Storage and filesystems, including the text of the pseudo-filesystems, grouped: one directory per on-disk filesystem, and `common/` for what serves them all (see below) | `btrfs/` `common/` |
| `src/lib/network/` | The network stack | `net` `netwire` `nettcp` `netlink` |
| `src/lib/drivers/` | Device logic over an abstract transport, and the serve loops ring-3 drivers run, grouped by function (see below) | `virtio` and one directory per function |
| `src/lib/init/` | The service manager's pure core, the restart policy it shares with `devmgr`, and its wire formats | `svc` `restart` `svc-proto` |
| `src/lib/log/` | The log manager's pure core: records, the segment format, the kernel log's records read, the filter language, the output formats (`docs/LOGGING.md`). The program is `src/user/system/native/lode` | `lode` (`ferrix-lode-core`) |
| `src/lib/crypto/` | Cryptography user space checks secrets with: the password hash `authd` stores credentials under (`docs/AUTH.md` §5.1). The kernel's random number generator is not here but in `src/lib/kernel/` | `argon2` |

**Drivers by function.** A driver is two crates: its logic in
`src/lib/drivers/<function>/<name>/` and its process in
`src/user/system/native/drivers/<function>/<name>/`, under the same function and,
where there is one of each, the same name. `virtio/` is the virtqueue core
every virtio driver shares.

| Function | Logic (`src/lib/drivers/…`) | Process (`src/user/system/native/drivers/…`) |
|---|---|---|
| `block/` | `virtio-blk`, `blkserve`, `stm32-sdmmc`, `nvme` | `virtio-blk`, `stm32-sdmmc`, `nvme` |
| `net/` | `virtio-net`, `netserve`, `dwmac`, `yt6801`, `rtl8169` | `virtio-net`, `yt6801`, `rtl8169` |
| `display/` | `virtio-gpu`, `stm32-display` | `virtio-gpu`, `stm32-ltdc` |
| `gpu/` | `gc400` | `gc400` |
| `input/` | `virtio-input` | `virtio-input` |
| `usb/` | `usb-host`, `usb-device`, `dwc3` | `usbhid`, `usbdev` |
| `sound/` | `virtio-snd` | `virtio-snd` |
| `console/` | `virtio-console`, `vdagent` | `vport` |
| `security/` | `tpm2` (the TPM 2.0 command subset a TPM service sends, `docs/microkernel/TPM-SEALED-KEYS.md`) | none: its process, `tpmd`, is a platform service the partition manager starts (`src/user/system/native/tpmd`; in no image until the description has a TPM row) |
| `test/` | none | `seconds` (`testseconds`, `cargo xtask test-driver-model`'s driver, docs/DRIVER-MODEL.md §8), `model-examples` (the driver model page's two examples, linted, never in an image) |

`display/` puts pixels on a screen (`displayctl`), `gpu/` renders
(`renderctl`), as the protocols split them.

**Filesystems by format.** Each on-disk filesystem has a directory of its
own under `src/lib/fs/`, holding one crate per part, so a filesystem added
later (ext4, NTFS) sits beside btrfs with the same parts. What is not one
format's is in `common/`. The crates keep their names (`ferrix-btrfs`,
`ferrix-vfs`, ...); only the directories group them.

| Directory | Crates |
|---|---|
| `btrfs/` | `format` (the on-disk format and the read path, `ferrix-btrfs`, and the test images in its `testdata/`), `write` (`ferrix-btrfs-write`), `vfs` (`ferrix-btrfs-vfs`, mounted into the VFS), `mkfs` (`ferrix-btrfs-mkfs`) |
| `common/` | `vfs`, `block` (the block core), `partition`, `cpio`, and the text of the pseudo-filesystems: `procfs`, `sysfs`, `cgroupfs` |

**Choosing a group for a new lib.** Ask what the crate *is*, not who uses it
first. A format two components agree on is `proto`, even if only the kernel
reads it today. Logic that drives a device is `drivers`. Something the
kernel alone needs and that is not storage, network or a device is `kernel`.
Add the crate to the root `Cargo.toml`'s `members` and
`[workspace.dependencies]`, and to the table above.

## `src/user/system/native/`

Programs that run in ring 3 on Ferrix's native ABI, built into the
initramfs by xtask:

| Path | What |
|---|---|
| `src/user/system/native/rt/` | The runtime every native program links: entry, the system-call instruction, exit, panic. |
| `src/user/system/native/driver/` | `ferrix-driver`, what every driver process shares: START, register blocks, DMA memory freed only after a reset, a bus's transport (`virtio`), and the protocol a subsystem speaks to its kernel interface (`input`, `block`). A driver implements its subsystem's trait and nothing else. virtio-input and virtio-blk are on it; the other drivers move as they are touched. Its driver model (`model`, `registers`, `class`, `bus`; `docs/DRIVER-MODEL.md`) is what a generic device-tree node's driver is written against: `Driver`, `#[derive(Resources)]` with its embedded requirement table, `register_map!`, `bitfields!`, `run::<D>()`; the derives and macros are `src/lib/drivers/model-derive` (`ferrix-driver-derive`), and the register types, host-tested, `src/lib/drivers/registers` (`ferrix-registers`). |
| `src/user/system/native/platform/` | `ferrix-platform`: the clients of the shared platform resources providers serve -- clocks, resets, regulators (`docs/DRIVER-MODEL.md` §4.1) -- resolved from a node's references; their operations wait for step 2's providers. |
| `src/user/system/native/devmgr/` | Matches devices to drivers and starts each in a job of its own. |
| `src/user/system/native/drvupdated/` | Takes a new driver image from root over an abstract socket and hands it to `devmgr` (`docs/DEVMGR.md` §4.1). Only the images `test-restart --update` boots carry it. |
| `src/user/system/native/drivers/<function>/<name>/` | One process per driver, grouped by function as in the table above. The logic lives in `src/lib/drivers/`; the program is the thin shell around it. |
| `src/user/system/native/lode/` | lode, the log manager: the service init starts in a sealed job, and the reader `/bin/lode` and `/bin/journalctl` link to (`docs/LOGGING.md`). |
| `src/user/system/native/pong/`, `src/user/system/native/channel-echo/` | Small native test programs the boot gates start. |

`tools/common/xtask/src/native.rs` lists which of these go into the image.

## `src/user/system/linux/`

Programs that run on Ferrix's Linux ABI. Each is a separate cargo workspace
with its own `Cargo.lock` and lints, built by xtask from inside its
directory:

| Path | What |
|---|---|
| `src/user/system/linux/compositor/` | hyprix, the terminal and every Wayland piece; and `splash`, the boot splash on card0 until hyprix starts (`docs/SPLASH.md`). |
| `src/user/system/linux/init/` | `/sbin/init`, getty and the unit files. |
| `src/user/system/linux/installer/` | `/sbin/ferrix-install`, which puts the live system on a disk (`docs/INSTALLER.md`), and `/sbin/bootctl`, which writes the idle system slot and arms a trial boot (`docs/AB-BOOT.md`); a library of what both share: GPT reading, the A/B layout, the control record's and a slot's file I/O over `ferrix-slots`. |
| `src/user/system/linux/dhcp/` | `/bin/dhcpc`, the DHCPv4 client, and with `-6` the DHCPv6 one: a lease over an `AF_PACKET` socket, applied itself over rtnetlink (address, default route, `/etc/resolv.conf`), renewed at T1 and rebound at T2. In place of busybox's `udhcpc` and its lease script; `udhcpc`'s command line as far as Ferrix's callers use it. |
| `src/user/system/linux/settingsd/` | `/sbin/settingsd`, the settings writer: the root helper that makes the typed system-wide changes a Settings app asks for once `authd` allows them (`docs/SETTINGS-WRITER.md`); `/bin/settingsctl`; the records they speak (`proto`) and the client crate the Settings app reaches by path (`client`). |
| `src/user/system/linux/dmesg/` | `/bin/dmesg`, the kernel log as util-linux's `dmesg` shows it -- `[    1.234567] text`, `-T`, `-x`, `-l`, `-f`, `-k`, `-u`, `-w`, `-H`, `-c`, `-C` -- from `/dev/kmsg`, or `syslog(2)` where there is none. In place of busybox's applet. |
| `src/user/system/linux/waitchain/` | `/bin/waitchain`: what a program waits for, through every program it waits on, and whether anything can still wake it, from `/proc` alone (`docs/WAIT-CHAIN.md`). A library and the command over it. |
| `src/user/system/linux/pkg/` | `/bin/pkg`, the package manager: lists, installs and removes the apps' packages (`docs/APPS.md` §7). |
| `src/user/system/linux/tole/` | tole, the UI framework (`docs/UI-FRAMEWORK.md`): its runtime and its markup compiler, a workspace reaching the compositor's `text` and `toolkit` by path. Its own repository, ferrix-os/tole, checked out here at its pin (`components.toml`); apps that draw with it reach it by path. |
| `src/user/system/linux/hyprix-gpu/` | `hyprix-gpu`, the compositor's frames drawn by Vulkan in a glibc process of its own, which hyprix hands each frame's display list (`docs/GPU-COMPOSITOR.md` (only on the branch `land/hyprix-gpu-backend`, not on `develop`)): the GPU painter's shapes (`compositor/render`'s `gpu::Renderer`) on the device tole picks. A workspace of its own, built for `x86_64-unknown-linux-gnu`. |
| `src/user/system/linux/zinc/` | The zsh-compatible shell. Its own repository, ferrix-os/zinc, checked out here at its pin (`components.toml`). |
| `src/user/system/linux/media/` | The resampler and the playback through `/dev/snd` that the sound server and the `badapple` app share (`docs/MEDIA.md`), and the PulseAudio-protocol server and its client (`docs/AUDIO.md`, U2). ferrix-90's since 2026-09-27. Bad Apple!!'s player and its video format are the `badapple` app since 2026-10-01. |
| `src/user/system/linux/ferrousli/` | The C library written in Rust, its dynamic linker, and the toolkit programs are ported against it with (`tools/ports/`), with the libraries they link; the ported programs themselves are apps (`src/user/apps/` below). Its own repository, ferrix-os/ferrousli, checked out here at its pin (`components.toml`). Linux-hosted xtask static Rust guest builds for x86-64 and AArch64 use `Build::guest` and `tools/common/xtask/src/ferrousli-std.sh`. The Rust linux-musl target supplies std, its ABI and libunwind. Ferrousli supplies crt1 and libc. Install the Rust target and llvm-tools component or target binutils (nm and objcopy), Bash and GNU coreutils. The helper weakens only the standalone panic handler in a private copy of the archive. ARMv7, non-Linux hosts, standalone test programs and external build scripts keep their prior link paths. |
| `src/user/system/linux/drivers/nvrm/` | NVIDIA's driver host (`docs/NVIDIA.md`). `src/` is `nvrm` itself, so far N1b's skeleton: a static ferrousli program, in C, that devmgr starts as its `Gpu` kind's driver, with a native entry (`src/start.c`) that builds the stack ferrousli starts from, and the native calls it makes (`src/native.h`). `test/hold.c` is the init `cargo xtask test-nvrm` boots beside it. `uvm-kpi/` is the Linux-compatible headers and runtime, in C, that NVIDIA's `nvidia-uvm` is built against from a fetched tree, and `uvm-selftest`, which runs UVM's own tests on it with no GPU (§11.3, C0a). Both are C and a Makefile, not a cargo workspace; `cargo xtask test-nvrm` and `test-uvm` build them against ferrousli and boot them on Ferrix. |

## `src/user/apps/`

Optional programs, native or Linux, one folder each: its `app.toml`, a
cargo workspace of its own and its README. The directory is the ferrix-os/apps
repository, checked out here at its pin (`components.toml`). xtask finds every
folder here and builds, gates, packages and installs it by what its `app.toml` says, so an
app is added by adding its folder and nothing else. No file outside a folder
names it, which `cargo xtask check` holds to, and this table has no row per
app: `cargo xtask apps` lists them. `docs/APPS.md` is the design.

## `src/tests/`

| Path | What |
|---|---|
| `src/tests/fuzz/` | `cargo fuzz` targets over `src/lib/`, and their committed corpus. |
| `src/tests/loom/` | `loom` models of the orderings the kernel's lock-free looks rest on (`docs/OPAQUE-KERNEL.md` §9.8), each with a control that must fail; `cargo xtask loom`, and a step of `check`. loom is a dev-dependency here only (the customer's decision, 2026-10-03). |
| `src/tests/threads/` | Stage 7's threads exit test: a static musl program using `std::thread`. |
| `src/tests/sem/`, `src/tests/shm/`, `src/tests/procfs/`, `src/tests/waitchain/`, `src/tests/container/` | Static programs `test-sem`, `test-shm`, `test-procfs`, `test-waitchain` and `test-container` run inside Ferrix. |

A crate's own tests and test data stay beside it (`src/lib/fs/btrfs/format/testdata/`,
`src/user/system/linux/compositor/render/tests/data/`). `src/tests/` is for programs
that exercise the system from outside any one crate.

## `assets/`

| Path | What |
|---|---|
| `assets/fonts/` | Inter, Liberation and Noto Sans CJK, with their licences, and `fonts.conf`. xtask puts them into the image under `/usr/share/ferrix/fonts`. |
| `assets/start/` | The page Chrome opens on a desktop. xtask fills in the boot's keys and facts and puts it under `/usr/share/ferrix/start`. |

## `tools/`

Everything that runs on the host. A script is a tool; there is no separate
`scripts/`.

| Path | What |
|---|---|
| `tools/common/xtask/` | The host build driver (`cargo xtask …`); `src/netboot.rs` is the network boot of a bare-metal machine (`docs/NETBOOT.md`); `src/n150.rs` writes the N150 box's whole disk and boots it under QEMU (`docs/N150.md`). |
| `tools/common/check/` | The quality gates `cargo xtask check` and CI run: layering, assembly budget, unsafe and panic audits, the certification item boundary, complexity, commit authors; `check-supply-chain.py` lists what a reviewer of an outside pull request reads twice (`docs/REPO-FLOW.md`). `rustlex.py` is their shared Rust lexer. |
| `tools/common/gen/` | Generators and their `--check` modes: brand images and release notes, the architecture document (with its `sysml/` reader), the panic catalogue, fonts, Wayland protocol tables, XKB tables, SOUP, coverage justification, fuzz corpus seeds, `/proc/cpuinfo`'s feature names from Linux's tables; `record-demo.py` records and cuts the demo video, and `install-shots.py` labels the install guide's captures (`docs/brand/screenshots/CAPTIONS.md`). |
| `tools/common/fetch/` | Fetch pinned downloads: the rustc sysroot, busybox, Chrome, Bad Apple!!, Steam's volumes, NVIDIA's driver, iPXE for the netboot stick (`docs/NETBOOT.md`), the shell trees a release image carries (`fetch-shell-trees.sh`). |
| `tools/common/debug/` | Post-mortem tools run on the host after a failed boot: `ferrix-postmortem.sh` reads a Ferrix disk read-only and prints the loader's and the kernel's logs, the A/B record and `/var/log` (`docs/POSTMORTEM.md`). |
| `tools/common/test/` | Test drivers run by hand: the self-host matrix, the host `btrfs check` oracle. |
| `tools/common/bench/` | Benches for kernels other than Ferrix: `board/` holds Linux's and seL4's sides of the DK1 comparison and the timing contract all three follow (`docs/BOARD-BENCH.md`). |
| `tools/common/game/` | Stage 24's rig (`docs/GAME-PATH.md` §2.4), the same on Ferrix and on the Linux baseline guest. R1: the frame recorder `framerec.c`, an `LD_PRELOAD` library, and its paced test client `framegl.c`, which `cargo xtask frames` builds and summarises and `test-frames` gates; and the baseline's measuring scripts, `ferrix-side/` and `linux-side/`. R3: `rig.c`, one static program for the load's writer and holder, the timed sleep's overshoot, processors' busy shares and the launch timer; `load.sh`, the background load, and `load-crate.rs`, the crate it compiles; `measure.sh`, R3's check inside either guest; `linux-guest.sh`, which runs it in the Linux guest without the card; `linux-3060.xml`, the Linux guest's domain. `cargo xtask test-game-rig` runs it on Ferrix. `thread-times.sh`, a per-thread sample of a running program's user and kernel time and switches from `/proc`, the same on both (`docs/THREAD-TIMES.md`). |
| `tools/common/steam/` | What `cargo xtask run-steam`, `test-steam-window` and `test-steam-store` carry into the guest: the scripts that start and watch Steam, its stand-ins, and in `workarounds/` the C shims for kernel gaps, each headed with its gap and the owner of the real fix (`docs/STEAM.md`). |
| `tools/common/n150/` | The N150 box (`docs/N150.md`): `esp-files.sh` builds the box's ESP files from a commit; `intel-checkpoint.sh` runs Mesa's anv and iris on the running box and keeps their output (`docs/INTEL-GPU.md` §10); `card/` holds the bring-up's boot-card and live-session scripts (§13.1), machine-specific and headed so. |
| `tools/common/data/` | The allow-lists, baselines and registers the checks read; `release-licences.toml`, the licences a release may ship and what each file of its image is. |
| `tools/common/release/` | One-off GitHub repository settings, run by the owner (`github-setup.sh`, and `github-flow-setup.sh` for the develop/main rulesets of `docs/REPO-FLOW.md`); the flow's two status writers, `flow-lane.py` (a pull request's lane) and `cert-verdict.py` (the certification verdict); and what a release carries (`docs/LICENSES.md`): `package-desktop.py` packs `cargo xtask release-image`'s x86-64 desktop with `desktop/`'s run scripts and README into the zip the release workflow attaches; `licences.py` writes an image's licence inventory and refuses what it cannot name; `package-sources.py` packs the corresponding sources; `pinned.py` reads the build scripts' pinned downloads and `cpio.py` an initramfs, for both. |
| `tools/vendor/google/pixel7/` | The Pixel 7 launcher app (`android/`), its host helper and the desktop monitor (`monitor/`). Its own repository, ferrix-os/pixel7, checked out here at its pin (`components.toml`). |

## `docs/`

| Path | What |
|---|---|
| `docs/*.md` | Design documents, one per subsystem, `GUIDE.md`, the technical guide, and `INSTALL.md`, the pictured guide to trying Ferrix from a release (its pictures in `docs/brand/screenshots/install/`). |
| `docs/roadmap/`, `docs/sysml/`, `docs/certification/`, `docs/generated/` | The roadmap, the SysML model, the certification evidence, and what is generated from them. |
| `docs/vendor/<vendor>/<device>/` | Notes on one board or phone. |
| `docs/repo-flow/` | The branch maps `docs/REPO-FLOW.md`'s clean-ups write, one TSV per sweep. |
| `docs/brand/`, `docs/marketing/` | The brand kit and the press copy. |
| `docs/website/` | The public website at https://ferrix-os.github.io/. Its own repository, ferrix-os/ferrix-os.github.io, which deploys it, checked out here at its pin (`components.toml`). |

## Not in the repository

| Where | What |
|---|---|
| `build/<arch>/` | Images, initramfs and serial logs from xtask. Git-ignored. A running VM may hold these open. |
| `target/`, `*/target/` | Cargo output. Git-ignored. Worktrees each use their own `CARGO_TARGET_DIR`. |
| `.claude/worktrees/` | Worktrees of the sessions working on this repository. Git-ignored. Remove a worktree with `git worktree remove` once its branch is on `main`. |
| `~/.local/share/ferrix/` | Downloaded reference sources, busybox builds, firmware, per-stream target directories and logs. |

Scratch files belong in `$TMPDIR` or a session's scratch directory, never at
the top of a checkout: a file there is either committed by the next `git add
-A` or left for someone else to wonder about.
