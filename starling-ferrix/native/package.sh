#!/bin/bash
set -euo pipefail
umask 077
here=$PWD
cd tree
src=src/boot/common/bios
out=build/x86_64/cohost
lab="$DO/tree/build/x86_64/bios-linuxless-web"
mkdir -p "$out/native" "$out/iso/boot/grub"
cp "$lab/KERNEL.ELF" "$out/"
cp "$lab/native/"{net,fg-lode} "$out/native/"
for name in signer web; do
    objcopy --strip-all "$here/target/x86_64-unknown-none/debug/$name" "$out/native/$name"
done
cp "$here/deploy/native/target/x86_64-unknown-none/release/starling" "$out/native/native-app"
(cd "$out/native" && printf '%s\n' net web signer fg-lode native-app | cpio --quiet --reproducible -o -H newc > ../INITRD.IMG)
unset FERRGATE_LODE_AUTHORITY
sed -n '/^as --64 /,$p' tools/common/test/bios.sh > "$out/package.sh"
set -- --linuxless-web
(source "$out/package.sh")
cp "$out/ferrix-bios-linuxless-web.qcow2" "$here/cohost.qcow2"
