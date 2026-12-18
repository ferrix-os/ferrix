# RISC-V RV64 port (QEMU `virt`)

Status, 2026-12-18: the real UEFI loader and kernel boot on QEMU's `virt`
machine (OpenSBI, then EDK2), and the kernel brings up stages 1 to 12 and
powers off, in the minimal configuration: `personality=none fs=none
linux_abi=off board_glue=off checks=off`. Not in any profile or claim; level
`none`. Separate from the Tang Nano 20K fixed-map experiment
(`src/kernel/experimental/riscv64/`, whose machine-mode assembly now sits in
`machine/` beside it).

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
per-CPU register, `time` counter and SBI timer (rate from
`/cpus/timebase-frequency`), IPIs and remote fences through the SBI, the
context switch, SBI console, power through SRST, hart list from `/cpus`.

Not yet, each stopping with its name through `arch::riscv64::not_yet`: user
mode (entry, system calls, signals, FP state), secondary harts (needs a
physical-address trampoline), the PLIC/APLIC, a UART driver, the boot checks'
programs, ACPI on RISC-V (boot with `acpi=off` for now).

## Running it

Build on a machine with the pinned toolchain (flags as xtask gives them,
`FERRIX_BUILD_FLAGS`/`FERRIX_FLAG_VALUES` for the configuration above):

    RUSTC_BOOTSTRAP=1 cargo build --release -p ferrix-boot --target riscv64gc-unknown-none-elf \
      -Z build-std=core,alloc -Z build-std-features=compiler-builtins-mem \
      --config 'target.riscv64gc-unknown-none-elf.linker="rust-lld"' \
      --config 'target.riscv64gc-unknown-none-elf.rustflags=["-C","relocation-model=pie","-C","linker-flavor=ld.lld","-C","link-arg=-pie","-C","link-arg=--no-dynamic-linker","-C","link-arg=-znotext","-C","link-arg=-zmax-page-size=4096"]'
    RUSTC_BOOTSTRAP=1 cargo build --release -p ferrix-kernel --target riscv64imac-unknown-none-elf \
      -Z build-std=core,alloc -Z build-std-features=compiler-builtins-mem \
      --config 'target.riscv64imac-unknown-none-elf.rustflags=["-C","relocation-model=static","-C","force-frame-pointers=yes","--cfg=ferrix_personality=\"none\"","--cfg=ferrix_linux_abi=\"off\"","--cfg=ferrix_board_glue=\"off\"","--cfg=ferrix_board_watchdog=\"none\"","--cfg=ferrix_board_uart=\"none\""]'

Then `tools/riscv64/elf2pe64.py <loader ELF> $RV_DIR/esp/EFI/BOOT/BOOTRISCV64.EFI`,
the kernel to `$RV_DIR/esp/FERRIX/KERNEL.ELF`, and `tools/riscv64/run-qemu.sh`
(needs `qemu-system-riscv64` and `qemu-efi-riscv64`).

## Next

1. The converter into `tools/common/xtask/src/pe.rs`, and `--arch riscv64` in
   xtask (`paths::Arch`, `qemu.rs`), so `cargo xtask run` builds and boots it.
2. User mode: `enter_user`/`resume_user`, `ecall` system calls, FP state, the
   kernel's `tp` across user entry.
3. Secondary harts through SBI HSM; the PLIC; a 16550 driver.
4. A softcore with Sv48 on the Tang Mega 138K.
