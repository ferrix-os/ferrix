# MIPS64

A first boot, not a supported architecture. The kernel comes up on a
little-endian 64-bit MIPS processor with a software-filled translation buffer:
QEMU's Malta board, and Cambridge's BERI as a soft core on an FPGA board. It is
tier 3 (`src/kernel/core/arch/README.md`): it has run no program, `cargo xtask`
does not know it, and no gate builds it.

## Building and starting it

    rustup component add llvm-tools rust-src      # once; and dtc, the device tree compiler
    CHECKS=on src/boot/common/mips32/build.sh mips64 malta
    qemu-system-mips64el -M malta -cpu 5Kc -m 256 -display none -serial stdio -monitor none \
        -no-reboot -kernel target/mips/mips64-malta/ferrix.elf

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
computer with a BERI at 25 MHz.

## What it has shown

- With the self-checks, in QEMU and in a simulation of the complete LiteX
  computer with a BERI, 25 December 2026: stages 1, 4 and 5 (a thousand threads
  scheduled fairly on the one processor) and the shared checks
  after them, up to FX-0204, which stops the boot (below, with what these checks
  do not look at).
- Without them, on a BERI in a Tang Mega 138K, 25 December 2026: one start,
  through stage 12 to `FERRIX-POWER-OFF`.

### What the self-checks do not check here

A boot with `CHECKS=on` runs the shared checks up to FX-0204. These say `Ok`
or are absent without having looked:

- `check_stack_entry`, `check_switch_state`, `check_root_tags`,
  `check_user_counter`, `check_smt` and the speculation check return `Ok`
  without checking anything. On this port tags are in use, so the root tag check
  would have something to look at.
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

- `src/lib/kernel/paging/src/mips64.rs`: page tables of this port's own format,
  and the refill code that reads them, which loader and kernel share.
- `src/boot/common/mips64/`: the loader. It is one flat image for physical
  `0x0100_0000` carrying the kernel and a device tree.
- `src/kernel/core/arch/mips64/`: the architecture layer.
- `src/kernel/mips64el-ferrix-none.json`: the target. It asks for MIPS IV:
  BERI is a MIPS64 without `clz`, `clo`, `dclz` and `dclo`, and has nothing of
  release 2.

## The address space

| Range | What |
|---|---|
| below `2^38` | a program, translated |
| `0x9800_0000_0000_0000`– | `xkphys`: 64 GiB of memory, cached, never translated. It is the direct map. |
| `0x9000_0000_0000_0000`– | `xkphys`, uncached. Device registers. |
| `0xC000_0050_0000_0000`– | the vmap arena, translated |
| `0xFFFF_FFFF_C000_0000`– | the kernel image, translated |

Three levels of 512 entries over 4 KiB pages: 39 bits. The low word of a leaf
is what the processor's `EntryLo` takes.

The refill code and exception entry stand in the first page of memory, in
`ckseg0`, with the save area and the table roots: nothing the entry touches
before it leaves exception level may need a translation.

BERI has 16 entries any address can use and 256 more found by a hash of the
address, off at reset. The kernel turns the second kind on where the processor
is BERI. A switch between programs changes the 8-bit address space number and
flushes nothing until the numbers run out (`tags.rs`). No program has run, so
that path is built and not proven.

## Idle

There is no tick. An idle processor waits for an interrupt; the furthest a
timer is set ahead is half a turn of `Count`, 86 s at 25 MHz. The wait is a
marked range of instructions: an interrupt taken inside it returns past its
end, so one that comes just before the `wait` is not lost. BERI's `wait` does
nothing, so there an idle processor goes round three instructions. It does no
work, and it saves no power.

## What it does not enforce

**Write-xor-execute does not hold.** This processor has no execute permission
in a translation, and `xkphys` and `ckseg0` map all memory writable and
executable to the kernel whatever the tables say, the kernel's text included.
That is the design of the processor, read from its manual. No check here has
measured it: FX-0204 stops the boot before the sweep that would look, for
another reason (above).

The processor offers no randomness, so nothing is randomised and keys made at
boot are guessable. DMA is not mediated.

## What it needs from the toolchain

As for MIPS32: `-Z build-std` and `feature(asm_experimental_arch)` under
`RUSTC_BOOTSTRAP=1` on the pinned stable compiler.

## Not written

Device interrupts other than the console's (`Fdt::line_controller()` knows no
MIPS controller), so no network; programs for the boot checks, signal frames, a
second processor, floating point, a Linux personality, `cargo xtask` support
and a gate row.

## Measured costs

Processor cycles, measured on the simulated BERI with 272 translation entries: 778 for an exception and its return, 5 920 for two task
switches in the complete simulated computer, 5 639 for a flush of every translation. In a sleep of 100 ms the processor spent 98.4 % in
the waiting loop, most of the rest printing. At 25 MHz a thousand cycles are 40 us.
