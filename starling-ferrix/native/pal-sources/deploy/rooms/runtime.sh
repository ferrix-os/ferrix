#!/usr/bin/env bash
set -euo pipefail
umask 077
: "${FX:?set FX to the lab Ferrix checkout}"
here=$(cd "$(dirname "$0")" && pwd)
probe="$here/../../pal/out/x86_64-unknown-none/release/ferrix-pal"
cd "$FX"
src=src/boot/common/bios
out=build/x86_64/starling-runtime
lab=build/x86_64/bios-linuxless-web
mkdir -p "$out/native" "$out/iso/boot/grub"
touch "$out/native/starling-store" "$out/native/starling-runtime"
cp "$here/private/KERNEL.ELF" "$out/"
cp "$lab/native/"{net,fg-lode} "$out/native/"
cp "$here/private/target/x86_64-unknown-none/debug/"{web,signer} "$out/native/"
cp "$probe" "$out/native/native-app"
(cd "$out/native" && printf '%s\n' net web signer fg-lode native-app starling-store starling-runtime | cpio --quiet --reproducible -o -H newc > ../INITRD.IMG)
unset FERRGATE_LODE_AUTHORITY
# Use Ferrix's own BIOS packaging with an isolated output directory.
sed -n '/^as --64 /,$p' tools/common/test/bios.sh > "$out/package.sh"
set -- --linuxless-web
(source "$out/package.sh")
python3 "$here/runtime.py" "$out/ferrix-bios-linuxless-web.qcow2"
