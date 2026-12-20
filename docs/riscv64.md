# RISC-V RV64 port (QEMU `virt`)

Status, 2026-12-18: the real UEFI loader and kernel boot on QEMU's `virt`
machine (OpenSBI, then EDK2), and the kernel brings up stages 1 to 12 and
powers off, in the minimal configuration: `personality=none fs=none
linux_abi=off board_glue=off checks=off`. Not in any profile or claim; level
`none`. Separate from the Tang Nano 20K fixed-map experiment
(`src/core/boards/tang-nano-20k/kernel/`, beside the board that builds it,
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
  kernel); the loader is `riscv64gc-unknown-none-elf`. Both build `core` and
  `alloc` from `rust-src` (`-Z build-std`, `RUSTC_BOOTSTRAP=1` on the pinned
  1.99.1), since rust-std for RISC-V is not installed.

## What the arch layer does (`src/kernel/src/arch/riscv64/`)

Real: trap vector (`stvec`, `sscratch` convention), interrupts, `tp` as the
per-CPU register, secondary harts (SBI HSM `hart_start` into an identity page
of a bring-up copy of the kernel's root; the boot hart from
`/chosen/boot-hartid`, since OpenSBI boots on any hart), `time` counter and SBI timer (rate from
`/cpus/timebase-frequency`), IPIs and remote fences through the SBI, the
context switch, SBI console, power through SRST, hart list from `/cpus`.

Not yet, each stopping with its name through `arch::riscv64::not_yet`: user
mode (entry, system calls, signals, FP state), the PLIC/APLIC, a UART driver, the boot checks'
programs, ACPI on RISC-V (boot with `acpi=off` for now).

## Running it

`cargo xtask` builds and boots it like the other architectures
(`--arch riscv64`, or `rv64`). It is not in `--arch all` until it boots what
`all`'s rows ask of the others. Until its user mode is written it boots in the
configuration above:

    cargo xtask test-boot --arch riscv64 --set personality=none --set fs=none \
      --set linux_abi=off --set board_glue=off --set checks=off \
      --set board_watchdog=none --set board_uart=none

which ends at `FERRIX-BOOT-UNCHECKED` (the checks are compiled out); `--smp
8` brings all eight harts online. The
loader is built for `riscv64gc-unknown-none-elf` and the kernel and native
programs for `riscv64imac-unknown-none-elf`, both from rustup's `rust-std`
for the pinned toolchain (`rustup target add --toolchain 1.99.1
riscv64gc-unknown-none-elf riscv64imac-unknown-none-elf
riscv64gc-unknown-linux-musl`); `pe.rs` converts the loader's ELF64 to a
PE32+, and the image writes it as `EFI/BOOT/BOOTRISCV64.EFI` with a long-name
entry, the one name of the image that is not 8.3. Firmware is QEMU's own
`edk2-riscv-code.fd` or Debian's `qemu-efi-riscv64`.

What builds for RV64 but does nothing yet, each to be written with the kernel
half it needs:

* `restricted-check` runs no case (restricted mode, as on ARMv7-A).
* A native program's Linux calls use the generic table, `nr::riscv64`:
  AArch64's without `renameat`, so `lode` renames through `renameat2`.

## Next

1. Done: `pe.rs` and `--arch riscv64` in xtask.
2. User mode: `enter_user`/`resume_user`, `ecall` system calls, FP state, the
   kernel's `tp` across user entry.
3. Done: secondary harts through SBI HSM. The PLIC; a 16550 driver.
4. A softcore with Sv48 on the Tang Mega 138K.
