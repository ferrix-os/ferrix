# RISC-V RV64 port (QEMU `virt`)

Status, 2026-12-20: the UEFI loader and the kernel boot the max profile on
QEMU's `virt` machine (OpenSBI, then EDK2). On `--kernel-profile max` the
rows AArch64 max passed at its flip (`docs/microkernel/FLIP.md`) pass:
test-boot, test-linuxd, test-init, test-shell, test-vfs, test-threads
`--smp 2`, test-seat, test-btrfs and test-net. Landed on develop at 69c6e7d10
(ledger 12594, 12612). test-vfs's last command, F-153, passed at 88c8a27e2
(ledger 12623). RV64 is not in `--arch all` yet (`Arch::ALL` in
`tools/common/xtask/src/paths.rs`), and no certification claim names it.
Since 017bc860f (2026-12-25) the web appliance, without Linux programs, also
runs on a soft core in a Tang Mega 138K. The max profile has run on no RISC-V
hardware; open is BACKLOG P3's "RV64's interrupt isolation on hardware". Its
support tier is in `src/kernel/core/arch/README.md`. The handover for the FPGA work is
`docs/handover/2026-12-20-rv64-fpga.md`.

It is separate from the Tang Nano 20K fixed-map experiment
(`src/cores/boards/tang-nano-20k/kernel/`, beside the board that builds it,
with its machine-mode assembly in `machine/`; out of `src/kernel/`, which holds
Ferrix's kernel source alone).

## Decisions (customer, 2026-12-18)

* **Boot path: a UEFI loader**, as on the other three architectures. rustc
  has no RISC-V UEFI target, so the loader is an ELF64 static PIE
  (`src/boot/common/uefi/linker/riscv64.ld`) converted to PE32+ (machine
  0x5064, `R_RISCV_RELATIVE` as `DIR64` base relocations).
* **Paging: Sv48**, so `LAYOUT_64` holds unchanged
  (`ferrix_paging::riscv64`). No Svpbmt: memory types are the platform's PMAs;
  the two software PTE bits record device/uncached.
* **Boot protocol version 10**: `Arch::Riscv64 = 3`, ELF machine 243.
* **Kernel target `riscv64imac-unknown-none-elf`** (soft-float, as AArch64's
  kernel); the loader is `riscv64gc-unknown-none-elf`. At first both built
  `core` and `alloc` from `rust-src` (`-Z build-std`). Now both come from
  rustup's `rust-std` for the pinned 1.99.1 (see "Running it").

## Decision (customer, 2026-12-19)

* **Interrupt isolation stays strict on RV64.** AArch64's partial rule is
  not used, and `ferrix.unisolated` is never allowed under max.

## What the arch layer does (`src/kernel/core/arch/riscv64/`)

* **Traps and CPUs.** The trap vector (`stvec`, the `sscratch`
  convention), `tp` as the per-CPU register, and the context switch with the
  F and D state.
* **Secondary harts.** They start through SBI HSM `hart_start`, into an
  identity page of a bring-up copy of the kernel's root. The boot hart comes
  from `/chosen/boot-hartid`, since OpenSBI boots on any hart.
* **The timer.** The `time` counter (rate from `/cpus/timebase-frequency`).
  Where every hart lists `Sstc`, the kernel writes `stimecmp` itself; the
  firmware must then have opened it to the supervisor (`menvcfg.STCE`), as
  OpenSBI does wherever it finds the extension. There is no fallback: if it
  has not, the first write is an illegal instruction and the boot stops. On
  other machines the timer is the SBI's.
* **The SBI.** IPIs and remote fences, power through SRST,
  and the console through the legacy `putchar` and `getchar` (`console.rs`).
  The hart list comes from `/cpus`.
* **User mode.** Entry and return, `ecall` system calls on the generic
  table (`nr::riscv64`), signals with the D extension's frame (`signal.rs`),
  and restricted mode (`restricted.rs`, a port of AArch64's). RISC-V has
  separate load (13) and store (15) page-fault causes, and
  `restricted-check` tests both.
* **Interrupts: the AIA** (`aia.rs`). An APLIC in MSI mode, one S-mode
  IMSIC file per hart, and 2-cell interrupt specifiers. The hart needs Ssaia
  and Smaia.
* **The RISC-V IOMMU** (`src/kernel/core/iommu/riscv.rs`). A 2-level device
  directory, extended 64-byte contexts, first stage Sv48 with a PSCID, and
  an MSI page table per device. The unit's own PCI function is behind a unit
  of its own, as with AMD-Vi, so no function is left bypassing.
* **Interrupt isolation** (`mrif.rs`, L.iommu.111). Each function's
  messages go to a memory-resident interrupt file of its own. The unit then
  raises only the notice the kernel chose. The doorbell is mapped at
  attach, with its MSI page-table entry not valid until routing (ledger
  12594 B1). The rule is strict, by the customer's decision of 2026-12-19.

Not written yet:

* **The PLIC.** An interrupt the port does not enable stops the kernel
  with `not_yet`.
* **A UART driver.** There is none for the 16550 on `virt` or for a
  softcore's UART: the console is the SBI's.
* **ACPI on RISC-V.** Boot with `acpi=off`: the kernel reads the device
  tree.

### The MRIF layout (open, BACKLOG P3)

QEMU 9.2 and 10.2 place identity *n*'s pending doubleword at `(n / 64) * 8`.
The specification places it at `(n / 64) * 16`. The two agree for the first
group alone, so `mrif::LOCALS` holds a file to identities 1 to 63. No unit
that follows the specification has run it, nor a real APLIC or IMSIC.

## Running it

`cargo xtask` builds and boots it like the other architectures
(`--arch riscv64`, or `rv64`):

    cargo xtask test-boot --arch riscv64 --kernel-profile max
    cargo xtask test-vfs --arch riscv64 --kernel-profile max --memory 768 \
      --init "$HOME/.local/share/ferrix/busybox/{arch}/bin/busybox.static"

* The rows that run busybox take `--init` with Alpine's riscv64
  `busybox-static`, since ferrousli has no riscv64 port.
* A max `test-boot` ends at `FERRIX-BOOT-UNCHECKED`, as on the other
  architectures under max. gate.sh reads that line as FAILED, so the row
  stays out of batch gate files.
* The minimal configuration still boots, for a machine with no AIA or
  IOMMU. It ends at `FERRIX-BOOT-UNCHECKED` too (the checks are compiled
  out). `--smp 8` brings all eight harts online.

      cargo xtask test-boot --arch riscv64 --set personality=none --set fs=none \
        --set linux_abi=off --set board_glue=off --set checks=off \
        --set board_watchdog=none --set board_uart=none

The machine (`riscv_machine` in `tools/common/xtask/src/qemu.rs`) is
`virt,acpi=off,aia=aplic-imsic`, with the CPU `rv64,ssaia=on,smaia=on` and a
RISC-V IOMMU, `riscv-iommu-pci,addr=1.0,off=false`. `off=false` starts the
unit bare, so firmware's own DMA to the PCI disks passes until the kernel
points it at a directory. With the unit off, EDK2 hangs.

A board's IOMMU may instead be built into the platform (`riscv,iommu`), no PCI
function: `FERRIX_RISCV_IOMMU=platform` boots `virt` with that one
(`iommu-sys=on`, and `-global riscv-iommu.off=false` for the same reason).
QEMU has it from 10.0 on; `FERRIX_QEMU` names such a build where the
installed one is older. `cargo xtask test-riscv-iommu --kernel-profile max`
is its row: QEMU's tree, one whose host names no unit, and one whose unit is
described wrongly.

* A unit the kernel leaves alone keeps its registers from every driver, and
  the functions behind it get none under `max`.
* Two functions a tree gives one device ID get no domain, neither of them
  (L.iommu.117).
* **Not run:** a machine with both kinds of unit (QEMU's drops the built-in one
  when the PCI one is added), two PCI hosts, any hardware.
* **Not done:** masters that are no PCI function and that the tree puts behind
  the unit (`iommus`). They get no domain, and once the unit translates it
  stops their DMA. Nor ACPI's RIMT.

The loader is built for `riscv64gc-unknown-none-elf`. The kernel and native
programs are built for `riscv64imac-unknown-none-elf`, and the Linux
programs for `riscv64gc-unknown-linux-musl`. All three come from rustup's
`rust-std` for the pinned toolchain:

    rustup target add --toolchain 1.99.1 riscv64gc-unknown-none-elf \
      riscv64imac-unknown-none-elf riscv64gc-unknown-linux-musl

`pe.rs` converts the loader's ELF64 to a PE32+. The image writes it as
`EFI/BOOT/BOOTRISCV64.EFI` with a long-name entry, the one name in the image
that is not 8.3. The firmware is QEMU's own `edk2-riscv-code.fd` or Debian's
`qemu-efi-riscv64`.

## Next

1. Done: `pe.rs` and `--arch riscv64` in xtask.
2. Done: user mode, `ecall`, signals and FP state.
3. Done: secondary harts, the AIA, and the RISC-V IOMMU with MRIF
   isolation. Not done: the PLIC, and a 16550 driver.
4. Done: the max profile and its rows.
5. `--arch all`, once the customer wants RV64's rows in every run.
6. Hardware: a softcore with Sv48 on the Tang Mega 138K. See
   `docs/handover/2026-12-20-rv64-fpga.md` for what it has to provide.
