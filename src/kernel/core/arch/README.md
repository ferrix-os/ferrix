# Architectures and how well each is supported

One folder here per instruction set architecture, `arm_common/` for what both
Arm architectures share. An architecture's tier says what a landing promises
for it, after the model of rustc's target tiers. It is no certification claim:
what is claimed, and for which machine, is in `docs/certification/`.

| Tier | What it means |
|---|---|
| **1** | Every landing that changes the image builds, lints and boots it. A failure stops the landing. |
| **2** | It boots with the kernel's self-checks and runs programs. Its rows are run for changes to it, not for every landing, so a landing for another architecture can break it. A break is a defect to repair. |
| **3** | It is in the tree and has booted once or more. No gate builds it and it may not build today. Whoever works on it keeps it going. |

| Architecture | Tier | Folder | Has run on | Missing |
|---|---|---|---|---|
| x86-64 | 1 | `x86_64/` | QEMU, the N150 mini PC with the desktop | |
| AArch64 | 1 | `aarch64/` | QEMU, a Pixel 7 on all eight cores | |
| ARMv7-A | 1 | `armv7a/` | QEMU, an STM32MP157D-DK1 board | no IOMMU, so a driver's device reaches all memory and needs `ferrix.unisolated` |
| RISC-V RV64 | 2 | `riscv64/` | QEMU, `max` included; a soft core on a Tang Mega 138K with the web appliance, without Linux programs | not in `--arch all`; `check` lints neither its kernel nor its programs; `--kernel-profile fast` does not build |

## Changing a tier

- **Up to 2:** test-boot passes with the self-checks on, at one processor and,
  where the machine has them, more; a program runs; `docs/<arch>.md` says how to
  build and boot it.
- **Up to 1:** it is in `Arch::ALL` (`tools/common/xtask/src/paths.rs`), and every
  row `--arch all` asks for passes.
- **Down:** a tier 1 row that is red for longer than its repair takes, or a
  tier 2 boot nobody repairs. Say so here in the same landing.

A new architecture starts at tier 3. Its landing changes no other
architecture's code paths, and says in its row what it has not shown.
