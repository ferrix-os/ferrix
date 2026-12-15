#!/usr/bin/env bash
# Package the stock development image's kernel and initramfs for a BIOS smoke test.
set -euo pipefail
cd "$(dirname "$0")/../../.."
src=src/boot/common/bios
out=build/x86_64/bios
options=()
# Normal web builds select MSI-X at discovery. Keep comparison images separate.
unset FERRIX_BIOS_NET
if [[ ${1:-} == --linuxless-web-msix ]]; then
    export FERRIX_BIOS_NET=msix
    out="$out-msix"
    set -- --linuxless-web
elif [[ ${1:-} == --linuxless-web-poll ]]; then
    export FERRIX_BIOS_NET=poll
    out="$out-poll"
    set -- --linuxless-web
fi
case "${1:-}" in
    "") ;;
    --linuxless-diagnostic|--linuxless-console|--linuxless-web)
        out="$out-linuxless"
        if [[ "$1" == --linuxless-web ]]; then out="$out-web"; fi
        if [[ "$1" == --linuxless-console ]]; then out="$out-console"; fi
        options=(--set linux_abi=off --set personality=none --set fs=none --no-claim)
        ;;
    *) echo "usage: $0 [--linuxless-diagnostic|--linuxless-console|--linuxless-web|--linuxless-web-msix|--linuxless-web-poll]" >&2; exit 2 ;;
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
if [[ "${1:-}" == --linuxless-web ]]; then
    # Separate native NIC, web/TLS and signing processes.
    mkdir -p "$out/native"
    test -n "${CARGO_TARGET_DIR:-}"
    # Require exactly one app providing both appliance manifests.
    providers=()
    for app in src/user/apps/*; do
        if [[ -f $app/app.toml && -f $app/deploy/bios/Cargo.toml && -f $app/deploy/lode/Cargo.toml ]]; then
            providers+=("$app")
        fi
    done
    if (( ${#providers[@]} != 1 )); then
        echo "Expected exactly one BIOS web app, found ${#providers[@]}" >&2
        exit 1
    fi
    web_app=${providers[0]}
    (cd "$web_app" && cargo build --locked --offline --manifest-path deploy/bios/Cargo.toml \
        --target x86_64-unknown-none --config 'target.x86_64-unknown-none.rustflags=["-C","relocation-model=static"]')
    live=()
    if [[ -n ${FERRGATE_LODE_ADDR:-} ]]; then live=(--features live); fi
    # No SIMD state on this freestanding target. Use the scalar backends.
    cargo build --locked --offline "${live[@]}" --manifest-path "$web_app/deploy/lode/Cargo.toml" \
        --target x86_64-unknown-none --config 'target.x86_64-unknown-none.rustflags=["-C","relocation-model=static","--cfg","curve25519_dalek_backend=\"serial\"","--cfg","poly1305_force_soft","--cfg","chacha20_force_soft"]'
    programs=(net web signer fg-lode)
    archive=()
    if [[ -n ${FERRGATE_LODE_AUTHORITY:-} ]]; then
        test -n "${FERRGATE_LODE_ADDR:-}"
        programs+=(fg-identity)
        printf FXEMPTY1 > "$out/native/lode-id"
        truncate -s 512 "$out/native/lode-id"
        archive+=(lode-id)
    fi
    for program in "${programs[@]}"; do
        objcopy --strip-all "$CARGO_TARGET_DIR/x86_64-unknown-none/debug/$program" "$out/native/$program"
    done
    (cd "$out/native" && printf '%s\n' "${archive[@]}" "${programs[@]}" | cpio --quiet --reproducible -o -H newc > ../INITRD.IMG)
fi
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
if [[ "${1:-}" == --linuxless-console || "${1:-}" == --linuxless-web ]]; then
    mode=console
    args=ferrix.diagnostic
    if [[ "$1" == --linuxless-web ]]; then
        mode=web
        args="ferrix.web ferrix.unisolated"
    fi
    identity=""
    if [[ $mode == web && -n ${FERRGATE_LODE_AUTHORITY:-} ]]; then
        identity='module2 (hd1)0+1 lode-id'
    fi
    cat > "$out/iso/boot/grub/grub.cfg" <<GRUB
serial --unit=0 --speed=115200
terminal_output console serial
insmod all_video
set gfxpayload=1024x768x32,800x600x32,auto
multiboot2 /boot/ferrix $args
$identity
boot
GRUB
    # Embed GRUB's contiguous i386-pc core in the MBR gap. No mounts
    # or host block devices. Verify all offsets before patching sector 0.
    src="$PWD/$out/iso"
    g=$(realpath "${GRUB_PC_DIR:-/usr/lib/grub/i386-pc}")
    name=ferrix-bios-linuxless-$mode.qcow2
    if [[ ${FERRIX_BIOS_NET:-} == msix ]]; then name=ferrix-bios-linuxless-web-msix.qcow2; fi
    if [[ ${FERRIX_BIOS_NET:-} == poll ]]; then name=ferrix-bios-linuxless-web-poll.qcow2; fi
    work=$(mktemp -d "$out/disk.XXXXXXXX")
    trap 'rm -rf -- "$work"' EXIT
    (
        cd "$work"
        mkdir -p disk/boot/grub
        objcopy --strip-debug "$src/boot/ferrix" disk/boot/ferrix
        grub-file --is-x86-multiboot2 disk/boot/ferrix
        cp "$src/boot/grub/grub.cfg" disk/boot/grub/
        cp "$g/boot.img" .
        grub-mkimage -O i386-pc -d "$g" -o core.img -p '(hd0,msdos1)/boot/grub' biosdisk part_msdos ext2 normal serial multiboot2 echo all_video vbe
        truncate -s 128M ferrix.raw
        printf 'label: dos\nstart=2048, type=83, bootable\n' | sfdisk --no-reread --no-tell-kernel ferrix.raw
        truncate -s 127M ferrix.ext4
        mkfs.ext4 -q -F -L FERRIX -m 0 -d disk ferrix.ext4
        e2fsck -fn ferrix.ext4
        dd if=ferrix.ext4 of=ferrix.raw bs=1M seek=1 conv=notrunc status=none
        python3 - <<'MBR'
from pathlib import Path
from struct import unpack_from

boot = Path('boot.img').read_bytes()
core = Path('core.img').read_bytes()
if boot[510:] != b'\x55\xaa' or unpack_from('<Q', boot, 92)[0] != 1:
    raise SystemExit('unexpected GRUB first-sector address')
if not 512 <= len(core) <= 2047 * 512:
    raise SystemExit('GRUB core does not fit the MBR gap')
if unpack_from('<QHH', core, 500) != (2, (len(core) - 1) // 512, 0x820):
    raise SystemExit('unexpected GRUB core block list')
with open('ferrix.raw', 'r+b') as disk:
    mbr = disk.read(512)
    if unpack_from('<I', mbr, 454)[0] != 2048:
        raise SystemExit('unexpected partition offset')
    disk.seek(0)
    disk.write(boot[:440] + mbr[440:])
    disk.write(core)
MBR
        grub-fstest -r loop0,msdos1 ferrix.raw cmp /boot/ferrix disk/boot/ferrix
        file ferrix.raw
        qemu-img convert -f raw -O qcow2 -o compat=1.1 -c ferrix.raw "$name"
        qemu-img check -f qcow2 "$name"
        qemu-img compare -f raw -F qcow2 ferrix.raw "$name"
    )
    mv "$work/$name" "$out/$name"
    (cd "$out" && sha256sum "$name" > SHA256SUMS)
    echo "Linux-free $mode built in $out/$name"
    exit 0
fi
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
