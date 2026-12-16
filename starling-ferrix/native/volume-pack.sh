#!/bin/bash
set -euo pipefail
export GRUB_PC_DIR=${GRUB_PC_DIR:-/tmp/ferrix-native-6293/grub/usr/lib/grub/i386-pc}
cd "$FX"
src=src/boot/common/bios
out=build/x86_64/volume-test
lab="$SRC/build/x86_64/bios-linuxless-web"
mkdir -p "$out/native" "$out/iso/boot/grub"
touch "$out/native/starling-block-v1" "$out/native/starling-runtime"
cp "$L/deploy/ferrix/private/KERNEL.ELF" "$out/"
cp "$lab/native/"{net,fg-lode} "$out/native/"
cp "$BASE/deploy/rooms/private/target/x86_64-unknown-none/debug/"{web,signer} "$out/native/"
objcopy --strip-all target/x86_64-unknown-none/debug/blk "$out/native/starling-blk"
cp "$W/fullprobe/pal/sql-out/x86_64-ferrix-none/release/db-proof" "$out/native/native-app"
(cd "$out/native" && printf '%s\n' net web signer fg-lode native-app starling-block-v1 starling-runtime starling-blk | cpio --quiet --reproducible -o -H newc > ../INITRD.IMG)
unset FERRGATE_LODE_AUTHORITY
sed -n '/^as --64 /,$p' tools/common/test/bios.sh > "$out/package.sh"
set -- --linuxless-web
(source "$out/package.sh")
