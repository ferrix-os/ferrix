# MIPS32

A first boot, not a supported architecture. The kernel comes up on a 32-bit
little-endian MIPS32 release 2 processor with a software-filled translation
buffer: QEMU's Malta board, and Loongson's GS232 as a simulated soft core. It
is tier 3 (`src/kernel/core/arch/README.md`): it has run no program and not yet
on hardware, `cargo xtask` does not know it, and no gate builds it.

## Building and starting it

    rustup component add llvm-tools rust-src      # once; and dtc, the device tree compiler
    CHECKS=on src/boot/common/mips32/build.sh mips32 malta
    qemu-system-mipsel -M malta -cpu 24KEc -m 256 -display none -serial stdio -monitor none \
        -no-reboot -kernel target/mips/mips32-malta/ferrix.elf

With `CHECKS=on` the boot runs the self-checks and stops with FX-0204: the
control of the write-xor-execute sweep fails, and the sweep never runs (below).
Without it, the default, it ends in `FERRIX-BOOT-UNCHECKED`, then
`FERRIX-POWER-OFF` and `FERRIX-POWER-OFF-FAILED`, and the kernel halts: the port
has no way to switch a machine off, so end QEMU by hand.

For another board, put its device tree beside `boards/malta.dts`: memory, the
serial port (`ns16550a` or `litex,liteuart`) and the counter's rate. Firmware
then copies `ferrix.bin` to `0x8100_0000` and jumps to its first byte; on
LiteX that is `litex_term --kernel ferrix.bin --kernel-adr 0x81000000` or a
`boot.json` for its network boot. `boards/tang-mega-138k.dts` is a LiteX
computer with a GS232 at 25 MHz.

## What it has shown

- With the self-checks, in QEMU, 25 December 2026: stages 1, 4 and 5 (a
  thousand threads scheduled fairly on the one processor) and the shared checks
  after them, up to FX-0204, which stops the boot (below, with what these checks
  do not look at).
- Without them, in a simulation of the complete LiteX computer: started over
  its network port, to the end of stage 12.
- On a chip: not yet. The first chip image had a fault of its own, two memories
  put into one by the chip maker's tool, and the kernel did not come up on it.

### What the self-checks do not check here

A boot with `CHECKS=on` runs the shared checks up to FX-0204. These say `Ok`
or are absent without having looked:

- `check_stack_entry`, `check_switch_state`, `check_root_tags`,
  `check_user_counter`, `check_smt` and the speculation check return `Ok`
  without checking anything.
- `check_exception_entry`, whether an exception is survived wherever the
  processor is, is not written; `check_distributor` says it is skipped.
- The raised-checks crate, and with it every check that runs a program, is not
  in a build without the Linux ABI.
- FX-0204 stops the boot at the control of the write-xor-execute sweep, not at
  the sweep: the control asks whether the sweep can see the loader's identity
  map, which is writable and executable by construction, and this loader makes
  none. So the sweep, the sealed-image check and the reclaim of boot memory
  under the checks have not run on this port.

## What is there

- `src/lib/kernel/paging/src/mips32.rs`: page tables of this port's own format,
  and the refill code that reads them, which loader and kernel share.
- `src/boot/common/mips32/`: the loader. It is one flat image for `0x81000000`
  carrying the kernel and a device tree, because no MIPS firmware offers UEFI.
- `src/kernel/core/arch/mips32/`: the architecture layer.
- `src/kernel/mipsel-ferrix-none.json`: the target.

## The address space

| Range | What |
|---|---|
| `0x0000_0000`–`0x7FFF_FFFF` | a program, translated |
| `0x8000_0000`–`0x9FFF_FFFF` | `kseg0`: the first 512 MiB of memory, cached, never translated. It is the direct map. |
| `0xA000_0000`–`0xBFFF_FFFF` | `kseg1`: the same, uncached. Device registers. |
| `0xC000_0000`–`0xDFFF_FFFF` | the vmap arena, translated |
| `0xF000_0000`– | the kernel image, translated |

So a machine's RAM and devices must be in the first 512 MiB.

The first page of memory holds the exception entry, the two page table roots
and the save area: nothing the entry touches before it leaves exception level
may need a translation, and `kseg0` is what never does. `trap.rs` says why the
entry is in two halves.

## Idle, and what things cost

An idle processor sleeps in `wait` with no tick; the furthest a timer is set
ahead is half a turn of `Count`, 143 s at 15 MHz. `idle.rs` says how an
interrupt that arrives just before the `wait` is not lost.

On a simulated GS232 with memory 20 cycles away, in
processor cycles: 254 for an exception and its return, 13 300 for two task
switches, half of them spent filling cache lines, and one translation miss in a
hundred of those, so the 4 KiB pages under the kernel image cost nothing worth
wiring larger ones for.

## What it does not enforce

**Write-xor-execute does not hold.** Release 2 has no execute permission in a
translation, and `kseg0` maps all memory writable and executable to the kernel
whatever the tables say, the kernel's text included. Release 3's `RIXI` bits
would mend translated pages; nothing would mend `kseg0`. That is the design of the processor, read from its manual. No check here has
measured it: FX-0204 stops the boot before the sweep that would look, for
another reason (above).

The processor offers no randomness, so nothing is randomised and keys made
at boot are guessable. DMA is not mediated.

## What it needs from the toolchain

Rust has no built standard library for bare-metal MIPS and calls its inline
assembly unstable. The build therefore uses `-Z build-std` and
`feature(asm_experimental_arch)` under `RUSTC_BOOTSTRAP=1` on the pinned stable
compiler, which no other architecture does.

The kernel uses 64-bit atomics throughout and MIPS32 has none. The target
states a width of 64, and `arch/mips32/atomics.rs` provides the operations with
interrupts masked. That is correct on one processor only.

## Not written

Programs for the boot checks, signal frames, address space numbers (every
switch empties the translation buffer), a second processor, floating point, a
Linux personality, `cargo xtask` support and a gate row.
