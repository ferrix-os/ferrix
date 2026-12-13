# Legacy BIOS prototype for QEMU x86-64

This is a local boot experiment. The guest runs Ferrix directly on QEMU.
The host needs the pinned Rust toolchain, the normal Ferrix build prerequisites,
GNU binutils, GRUB's i386-pc modules and utilities, mtools, xorriso, Python 3,
SeaBIOS and QEMU. The control boot also needs OVMF. Set `GRUB_PC_DIR` if
the modules are outside `/usr/lib/grub/i386-pc`. On Ubuntu, the extra
packages are `grub-pc-bin`, `grub-common`, `mtools` and `xorriso`.

From the repository root in an isolated worktree, use a private Cargo target
directory. If the Ubuntu modules and mtools were unpacked locally, export
`GRUB_PC_DIR="$CARGO_TARGET_DIR/grub/usr/lib/grub/i386-pc"` and prepend
`$CARGO_TARGET_DIR/mtools/usr/bin` to `PATH` after setting the target.
Each invocation rebuilds the normal development image under
`build/x86_64` and extracts its kernel and initramfs. Run the two modes
sequentially.

```sh
export CARGO_TARGET_DIR="$HOME/.local/share/ferrix/target-fg-bios-prototype"
bash tools/common/test/bios.sh --linuxless-diagnostic
bash tools/common/test/bios.sh
```

The diagnostic selects `linux_abi=off personality=none fs=none` with
`--no-claim`. It keeps `checks=on` and the kernel's mitigations. The
kernel reports `FERRIX-BOOT-UNCHECKED` because the checks that need Linux
programs are absent from this build. It brings up the core, reports that
there is no registered program launcher, then powers off. This demonstrates
a BIOS kernel handoff only. The kernel has no filesystem, init launcher,
devmgr reader or native process maker. It cannot start a server. The hybrid
GRUB image boots as a read-only virtio disk.

The default mode runs the normal `present` kernel, which includes the Linux
ABI. It requires `FERRIX-BOOT-OK stages 1-12`. On a fresh tree the script
first runs the normal UEFI control boot to create xtask's pattern and btrfs
fixtures. The BIOS image then boots on the emulated AHCI controller, leaving
the three virtio slots to the kernel's block and filesystem checks. The
write test uses a disposable snapshot of a blank btrfs volume. Leave
`-boot strict=on` in place. If SeaBIOS also initializes the test disks,
its queues can outlive firmware and the kernel's DMA audit can fail with
FX-1007. The earlier one-CPU trial also hit the stage 9 allocator check
tracked as [FL-114](../../../../docs/backlog/flakes.md#fl-114).

Both modes test the memory-map parser on the host. The script retains
`ferrix.iso` and `serial.log` in `build/x86_64/bios-linuxless/` or
`build/x86_64/bios/`. Each requires the BIOS entry message, VT-d translation,
its own kernel marker, power-off and QEMU debug-exit status 33.

## Handoff and limits

GRUB starts the bridge in 32-bit protected mode. It masks the legacy PIC
before the timer can arrive on vector 8, enables long mode, NX, write
protection and SSE state handling, and calls Rust with the Multiboot2 pointer.
The bridge reads the memory map and copies the ACPI root pointer. It uses
Ferrix's ELF reader, PIE fixups, address randomization, page mapper and
`BootInfo` ABI. The kernel's read-only pages are sealed through the direct
map too. The transient identity map covers just the bridge's text.

The tested machine is QEMU q35 under TCG with 512 MiB RAM, RDRAND, an Intel
IOMMU and COM1. The diagnostic uses one CPU and the normal checks use four. The bridge assumes a trusted local GRUB image,
a contiguous RAM bank starting at 1 MiB, and SeaBIOS's reserved ACPI bank
immediately above it within the first GiB. Additional RAM is ignored. There
is no RTC handoff, framebuffer, SMBIOS copy, pstore, command line, slot
selection or signature verification in this bridge. It is outside the UEFI
release and certification paths. No networking, cloud image import or
hardware deployment has been tested. Do not deploy the image.
