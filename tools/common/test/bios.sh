#!/usr/bin/env bash
# Package the stock development image's kernel and initramfs for a BIOS smoke test.
set -euo pipefail
cd "$(dirname "$0")/../../.."
src=src/boot/common/bios
out=build/x86_64/bios
options=()
case "${1:-}" in
    "") ;;
    --linuxless-diagnostic)
        out="$out-linuxless"
        options=(--set linux_abi=off --set personality=none --set fs=none --no-claim)
        ;;
    *) echo "usage: $0 [--linuxless-diagnostic]" >&2; exit 2 ;;
esac
mkdir -p "$out/iso/boot/grub"
rustc --edition 2024 --test "$src/multiboot.rs" -o "$out/map-test"
"$out/map-test"
if [[ -z "${1:-}" && ( ! -f build/test-disk.img || ! -f build/btrfs-test.img ) ]]; then
    # Generate the very same fixtures the stock driver's checks expect.
    cargo xtask test-boot --arch x86_64 --accel tcg --strip-kernel
fi
cargo xtask build --arch x86_64 --strip-kernel "${options[@]}"
mcopy -o -i build/x86_64/ferrix.img ::FERRIX/KERNEL.ELF ::FERRIX/INITRD.IMG "$out/"
as --64 -I "$out" "$src/entry.S" -o "$out/entry.o"
flags=(--edition 2024 --target x86_64-unknown-none -C panic=abort -C opt-level=s -C relocation-model=static)
libs=()
for lib in kernel/paging platform/elf proto/bootinfo; do
    crate="ferrix_${lib#*/}"
    rustc "${flags[@]}" --crate-type rlib --crate-name "$crate" "src/lib/$lib/src/lib.rs" --out-dir "$out"
    libs+=(--extern "$crate=$out/lib$crate.rlib")
done
rustc "${flags[@]}" "${libs[@]}" "$src/main.rs" -C link-arg="$out/entry.o" \
    -C link-arg="-T$src/bios.ld" -o "$out/iso/boot/ferrix"
grub-file --is-x86-multiboot2 "$out/iso/boot/ferrix"
cat > "$out/iso/boot/grub/grub.cfg" <<'GRUB'
serial --unit=0 --speed=115200
terminal_output serial
echo Loading Ferrix BIOS prototype
multiboot2 /boot/ferrix
boot
GRUB
grub-mkrescue -d "${GRUB_PC_DIR:-/usr/lib/grub/i386-pc}" -o "$out/ferrix.iso" "$out/iso"
# The checked profile reads the pattern disk as vda, mounts vdb and
# exercises writes on vdc. Keep the BIOS disk separate on q35's AHCI port.
if [[ "${1:-}" == --linuxless-diagnostic ]]; then
    cpus=1
    disks=(-drive "file=$out/ferrix.iso,format=raw,if=none,id=boot,readonly=on"
           -device virtio-blk-pci,drive=boot,bootindex=0)
else
    cpus=4
    python3 - "$out/blank.img" <<'PY'
# xtask's btrfs_disk.rs packs each 4 KiB block after its byte offset.
import pathlib, struct, sys
packed = pathlib.Path("src/lib/fs/btrfs/format/testdata/blank.img.packed").read_bytes()
with open(sys.argv[1], "wb") as image:
    image.truncate(128 << 20)
    for offset, block in struct.iter_unpack("<Q4096s", packed):
        image.seek(offset)
        image.write(block)
PY
    disks=(-drive "file=$out/ferrix.iso,format=raw,if=none,id=boot,snapshot=on"
           -device ide-hd,drive=boot,bus=ide.0,bootindex=0
           -drive file=build/test-disk.img,format=raw,if=none,id=pattern,readonly=on
           -drive file=build/btrfs-test.img,format=raw,if=none,id=tree,readonly=on
           -drive "file=$out/blank.img,format=raw,if=none,id=blank,snapshot=on")
    for disk in pattern tree blank; do
        disks+=(-device "virtio-blk-pci,drive=$disk,disable-legacy=on,iommu_platform=on")
    done
fi
# Ask SeaBIOS to initialize only the designated boot disk. Otherwise its
# virtqueues on the fixtures can outlive firmware and fault under VT-d.
serial=$(mktemp "$out/boot.XXXXXXXX")
status=0
timeout 120 qemu-system-x86_64 -machine q35 -accel tcg -cpu max -m 512 -smp "$cpus" \
    -boot strict=on -display none -serial stdio -monitor none -no-reboot -nic none \
    -device intel-iommu,intremap=on,eim=off,aw-bits=39 \
    -device virtio-rng-pci,disable-legacy=on,iommu_platform=on \
    -device isa-debug-exit,iobase=0xf4,iosize=0x04 \
    "${disks[@]}" | tee "$serial" || status=$?
mv "$serial" "$out/serial.log"
echo "BIOS QEMU status $status"
grep -Fq 'Ferrix BIOS: entering kernel' "$out/serial.log"
grep -Fq 'FERRIX-POWER-OFF' "$out/serial.log"
grep -Fq '1 VT-d units and 0 SMMUv3s translating' "$out/serial.log"
[[ "$status" == 33 ]]
if [[ "${1:-}" == --linuxless-diagnostic ]]; then
    grep -Eq 'personality=none fs=none .*checks=on .*linux_abi=off' "$out/serial.log"
    grep -Fq 'FERRIX-BOOT-UNCHECKED' "$out/serial.log"
    echo "Diagnostic only. This kernel omits checks that run Linux programs."
else
    grep -Fq '0 DMA faults recorded that no check provoked' "$out/serial.log"
    grep -Fq 'FERRIX-BOOT-OK stages 1-12' "$out/serial.log"
fi
