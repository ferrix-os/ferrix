# The Pixel 7 loader

A second stage that starts Ferrix on a Pixel 7 (`panther`, Tensor G2 /
gs201). The phone's own bootloader, ABL, is signed and stays; with the
bootloader unlocked it will boot an Android boot image whose kernel is this
program, which is to do for Ferrix what `src/boot/common/uefi/` does under UEFI.

**Where it stands (as `HANDOVER.md` records it, 2026-09-27):** Ferrix boots on
the phone to `FERRIX-BOOT-OK stages 1-12` on all eight cores, which start at
EL2 through TF-A's PSCI (the loader no longer passes `nosmp`). The kernel's
generator is seeded from the 8 bytes ABL leaves in `/chosen` (`src/seed.rs`),
and the kernel, the direct map and the vmap arena are placed by KASLR from
TF-A's TRNG (`src/kaslr.rs`). The screen works: the loader takes over the
display ABL left running (`src/display.rs`) and hands its framebuffer to the
kernel, which draws its boot text and its panic screen on the phone. Run as a
guest of the phone's own crosvm, the loader takes the 16550 there as its
console (`src/board.rs`).

## Building and running it

```
cargo xtask flash --arch aarch64 --release --stage <dir>     # KERNEL.ELF, INITRD.IMG
K=<dir>/FERRIX/KERNEL.ELF I=<dir>/FERRIX/INITRD.IMG
FERRIX_PIXEL7_KERNEL=$K FERRIX_PIXEL7_KERNEL_DIGEST=$(sha256sum "$K" | cut -d' ' -f1) \
FERRIX_PIXEL7_INITRD=$I FERRIX_PIXEL7_INITRD_DIGEST=$(sha256sum "$I" | cut -d' ' -f1) \
    cargo build -p ferrix-boot-pixel7 --target aarch64-unknown-none-softfloat --release
llvm-objcopy -O binary target/aarch64-unknown-none-softfloat/release/ferrix-boot-pixel7 Image
python3 src/boot/vendor/google/pixel7/mkbootimg.py Image boot.img
avbtool add_hash_footer --image boot.img --partition_size 67108864 \
        --partition_name boot --algorithm NONE
```

The two `_DIGEST` variables are what makes a changed kernel or archive
rebuild the loader: without them `build.rs` warns, and a file put back
with an older mtime is not embedded. `llvm-objcopy` is in the toolchain's `llvm-tools` component; `avbtool` is
AOSP's `external/avb/avbtool.py`, which needs `/dev/urandom` and so runs under
WSL on Windows. Then, from ABL's fastboot mode:

```
fastboot stage vendor_boot.img     # the stock one, from the factory image
fastboot boot boot.img
```

Nothing is written to the phone. Both steps are required, and neither is
optional in a way that says so: without the staged `vendor_boot`, or without
the AVB footer, ABL accepts the upload, resets within a second, and comes back
up in fastboot mode or in Android. A raw arm64 `Image` is accepted; it need not
be LZ4-compressed as the stock kernel is.

**Never boot an Android kernel through this path.** A boot image without the
stock AVB properties carries no boot security patch level, KeyMint refuses the
user's keys, and Android falls into its "cannot load Android system" rescue
screen. "Try again" recovers it; "Factory data reset" would erase the phone.

## Reading what it did

The loader passes the kernel `console=ramoops,0xfd3ff000,0x200000`, and the
kernel's AArch64 console continues the loader's record instead of using the
PL011 it would look for on QEMU. The record is in the `ramoops` region
(`0xfd3ff000`, 2 MiB, no ECC). A hardware-watchdog reset preserves it, and the
next Android boot shows it, after ABL's own log, in
`/sys/fs/pstore/console-ramoops-0` (root needed). ABL overwrites the record's
header on an ordinary reset, so what survives is the text, found by searching
for `ferrix-pixel7`. `fastboot oem dmesg` prints ABL's log of the current
session, including why the phone last reset.

## What the probe established

| | |
|---|---|
| Load address | `0x80000000`, as the header asks (`text_offset` 0, placement near the base of DRAM) |
| Device tree | at `0x8a000000`, valid, 384 KiB |
| Entry | EL2, MMU and caches off, `HCR_EL2` = `0x80000002` |
| EL2 to EL1 | works with the sequence in `src/entry.rs` |
| Generic timer | 24.576 MHz |
| Watchdogs | both **running** at hand-off (`WTCON` bit 5); the kernel feeds them (`src/kernel/extensions/board/gs201-watchdog/src/platform/google/gs201/watchdog.rs`) and ends a boot by firing one |
| Reboot reason | the PMU register at `0x18060810` ignores a non-secure write |
| Panel | DSI **command mode**, TE-triggered; ABL masks the trigger before hand-off, so a framebuffer write shows only once `TRIG_CON` is unmasked |
| Display | DECON0 running; window 5 from DPP0; framebuffer 1080 x 2400 at `0xfac00000`, bytes B, G, R, unused (measured); display SysMMU reads as off |

## What Ferrix needs before it can run here

The AArch64 kernel is written for QEMU's `virt` machine. On this phone it
would need, besides this loader building a `BootInfo`:

* ~~the GIC found from the device tree rather than ACPI's MADT, and GICv3
  redistributors~~ -- done on `pixel7/stage3`, and boots on the phone;
* ~~a console that is not the PL011~~ -- done: the `ramoops` record;
* ~~PSCI's conduit (`smc`) from the device tree rather than the FADT~~ --
  done with the above; secondaries still need an entry that starts at EL2;
* ~~the watchdogs stopped~~ -- fed instead, so a hang still resets the phone
  with its log: `src/kernel/extensions/board/gs201-watchdog/src/platform/google/gs201/watchdog.rs`;
* and, to be useful, drivers: there is no virtio here.
