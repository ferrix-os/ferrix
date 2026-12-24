# Ferrix on a small machine

How small a machine Ferrix can run on, what stands in the way today, and the
plan to fit it into 8 to 16 MiB. The target that started this is a Sipeed Tang
Nano 20K running a RISC-V core: a GW2AR-18 FPGA with 8 MiB of SDRAM. A trimmed
Rocket RV64IMAC fits that FPGA, at 73% of its logic and 47 MHz. The RAM is what
does not fit (§1).

Nothing here depends on the RISC-V port, which does not exist yet. Every step
is done and gated on armv7a and aarch64 under QEMU, and a RISC-V port inherits
it.

## 1. Where the memory goes (2026-09-27, release, armv7a)

Measured from the release kernel's symbols (`nm -S`, grouped by crate), on
`main` at bfc2e4d3.

| What | Size | Notes |
|---|---|---|
| Kernel text, rodata, data and bss | 5.7 MiB | aarch64: 5.2 MiB. An image built with `--init` adds the program: busybox is 0.9 MiB |
| of which self-checks | 1.44 MiB (21%) | `ferrix.checks=skip` skips running them, but every one is compiled in (since: the build flag `checks=off` compiles them out, b91a85311, 2026-10-17) |
| of which `syscall` and `fs` | 0.97, 0.80 MiB | The core; they stay |
| of which display and render, audio, input | 256, 83, 57 KiB | Not on a small board |
| of which network (kernel and crates) | about 370 KiB | Optional |
| of which btrfs (read and write crates) | about 320 KiB | Optional with a RAM root |
| Fixed buffers: audit store, log, early pool | 296, 128, 64 KiB | Sized for a desktop |
| The kernel file as the loader reads it | 98 MiB | 66 MiB of it is debug information, read into memory whole |
| The initramfs | 6.4 MiB | |

## 2. Phase 0: measure (this landing)

`--strip-kernel` (`tools/common/xtask/src/fat.rs`) puts the kernel on the image as `flash`
writes it to a card: armv7a's is 8.2 MiB rather than 98, and aarch64's is
4.5 MiB. It is off unless asked for. The kernel now prints free and managed
memory at the end of boot, beside stage 2's line.

Since 2026-10-24 it strips the initramfs's programs too, as `flash` does.
Built in the release profile with full DWARF, they had grown to 38 MiB of
the x86-64 archive, lode alone 19, and the 128 MiB row ran out of memory in
the self-checks. Stripped, they come to a few MiB.

The sweep: `test-boot --release --strip-kernel --smp 1 --memory N`, with
self-checks on.

| Arch | Lowest that boots | Free at the end of boot | What fails below it |
|---|---|---|---|
| armv7a | 128 MiB | 82 of 113 MiB managed: the kernel and its checks use about 31 | 64 and 48: the loader, allocating the initramfs. 32 and below: U-Boot, out of memory before the loader starts |
| aarch64 | 128 MiB | 73 of 105 MiB | 64 and below: EDK2 refuses to start (`ASSERT [MemoryInit]`, it needs 128 MiB) |
| x86_64 | 128 MiB | 75 of 107 MiB | 64 and 48: the loader, allocating a file. 32 and below: OVMF page-faults in its own start-up, before the loader |

Under QEMU the firmware sets the floor, as much as Ferrix does. The loader's
share is its peak: it holds the kernel file, the placed kernel and the
initramfs at once, and frees none of them before the kernel starts.
CI's boot job keeps a 128 MiB row on each architecture (`Boot in 128 MiB`), so
the floor cannot rise unseen.

`fast` promises nothing, but since 2026-12-24 linuxd's arena leaves the file
server its share there (F-166). `test-btrfs-pressure` under it on x86_64 KVM, one
run a size: a release image passes its four boots at 384 MiB. At 256 it passes
three; in the fourth, 24,576 names made in one commit, btrfsd held 84 MiB of a
share of 56 and was ended, and on develop ba8dea0e8 it was ended there in all four. So
384 is the least size measured to hold its disk under that load. A development image,
whose root is larger, starts at 384 MiB too, but there its root comes before the
server's share, and it lost its disk under that load in all four boots, as on develop.

Later that day linuxd gave memory back while the machine is short of it (L.object.434,
`docs/microkernel/M5-LIFT.md` §13, "What may go back"). A development image at 384 MiB then came
through three of the four boots. The fourth still loses its disk: there a program holds what is
free, linuxd has no cache left to give, and btrfsd needs 30 MiB more, so a process has to end and the
kernel ends the largest, which is btrfsd (`docs/BACKLOG.md`). So a development image
does not hold its disk at 384 MiB either.

`max`, whose kernel promises memory at boot, is another matter
(`docs/microkernel/K16.md` §4.6). Its smallest rows run at 128 MiB. The least sizes
that started, once each, on x86_64 KVM with one processor through a BIOS
loader (2026-12-23, development boots) were 88 MiB to `multi-user.target` with `/` on a
disk, where 80 was refused by name, and 56 MiB for an archive cut to what
starts the system, where 48 was. Nothing between was tried, no other
architecture was, and F-163 is open for machines this small: these are
sightings, not a floor. Later that day the second image, with `/` kept in memory
by name (`ferrix.root=tmpfs`), built with `--small --set checks=off`,
started in 16 MiB and not in 15, and the first in 72 and not in 64
(`docs/microkernel/K16.md` §4.7).

The second image is `cargo xtask build --kernel-profile max --minimal --set
checks=off` since 2026-12-24 (`tools/common/xtask/src/minimal.rs`, which names
the eight programs and three drivers it keeps), and `cargo xtask test-minimal
--kernel-profile max --set checks=off` is its row: on x86_64 with one
processor, through the BIOS loader, `multi-user.target` in 16 MiB with no
program ended for want of memory, and 12 MiB refused by name. A program added
to the start of the system goes into that list, and the row says whether 16 MiB
still hold it.

The kernel's own floor still has no number. Measuring it needs a boot path
without U-Boot or EDK2 (phase 1), which is also what an FPGA board has:
OpenSBI, then the kernel.

## 3. The plan, in points

| Phase | Step | Points |
|---|---|---|
| 0 | `--strip-kernel` and the end-of-boot memory line | 2, landed |
| 0 | The sweep above | 2, done |
| 0 | The 128 MiB CI row | 2, landed |
| 1 | The loader reads only the loaded segments, straight to where they go, rather than the whole file and then a copy | 3 |
| 1 | A boot path without firmware under QEMU (`-kernel`), to measure the kernel's own floor | 3 |
| 1 | A minimal initramfs (init and a shell) or none (since: `--minimal`, without a shell) | 1 |
| 2 | The self-checks as a build option, at the seams `checks::run()` already marks: about 1.4 MiB (since: built as the flag `checks=off`, b91a85311, 2026-10-17; ad-hoc builds only, no profile carries it) | 5 |
| 2 | Subsystems as build options: display, render, audio, input, network, btrfs write, PCI, IOMMU: about 1 MiB | 8 |
| 2 | `opt-level = "s"` for the small profile, overflow checks kept, measured (since: `--small`, for every release build of a run) | 1 |
| 3 | Fixed buffers sized per build: audit store, log, early pool, per-CPU reserves | 3 |
| 3 | Runtime memory: heap growth, page cache, per-process costs, from phase 1's measurements | 5 |

The expected result is about 3 MiB of kernel on armv7a (2.8 on aarch64 or
RV64). That makes 16 MiB comfortable. 8 MiB would leave about 5 MiB for the
heap and programs: possible, and phase 1's numbers will say.

## 4. Open decisions (the customer's)

1. Cargo features on the kernel, or an xtask `--small` build on top of them.
   (`--small` exists since 2026-12-23 and only optimises for size.)
2. How to gate a build without self-checks. The proposal: gate the small
   profile with its checks at 64 MiB, and use the build without them only on
   the board.
3. What the small profile may drop: display, audio and btrfs write, and
   whether network is optional.
