#!/usr/bin/env bash
# Run in a scratch directory with the patched Ferrix release artifacts.
set -euo pipefail
case "${1:-}" in
    board) size=8 ;;
    8|16) size=$1 ;;
    *) echo "usage: bash nano-replay.sh board|8|16" >&2; exit 2 ;;
esac
src=$(cd "$(dirname "$0")" && pwd)
export PATH="$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | sed -n 's/^host: //p')/bin:$PATH"
release=${CARGO_TARGET_DIR:?set an absolute target directory}/riscv64imac-unknown-none-elf/release
work=$(mktemp -d "$PWD/nano.XXXXXXXX")
echo "Outputs in $work"
cd "$work"
cp "$src"/{firmware.S,nano.dts,rtl/entry.S} .
mkdir -p root/etc/ferrix root/sbin
llvm-objcopy --strip-all "$release/restricted-check" root/sbin/restricted-check
chmod 755 root/sbin/restricted-check
(
    cd root
    echo 'unpacked by the kernel from a cpio archive the loader handed it' >etc/ferrix/initramfs
    ln etc/ferrix/initramfs etc/ferrix/initramfs.link
    ln -s initramfs etc/ferrix/initramfs.symlink
    find etc sbin | LC_ALL=C sort | cpio -o -H newc >../init.cpio
)
echo '#![no_std]
core::arch::global_asm!(include_str!("entry.S"));' >entry.rs
rustc --target riscv64imac-unknown-none-elf --crate-type lib --emit=obj entry.rs
rust-lld -flavor gnu -Ttext=0x80000000 --oformat=binary entry.o -o entry.bin
echo 'cf7cf63edce4735fdba36367508d6d54c60d02093e883e258ba5a3cca92139a9  entry.bin' | sha256sum -c -
llvm-objcopy --strip-all "$release/ferrix-kernel" nano.elf
if [[ $1 == board ]]; then
python3 - <<'PY'
from pathlib import Path
src=Path('firmware.S').read_text().replace('0xb1fb','0xb1ff')
Path('board.rs').write_text('#![no_std]\ncore::arch::global_asm!(r#"'+src+'"#);\n')
PY
rustc --target riscv64imac-unknown-none-elf --crate-type lib --emit=obj board.rs
rust-lld -flavor gnu -Ttext=0x80000000 --oformat=binary board.o -o firmware.bin
dtc -I dts -O dtb nano.dts -o nano.dtb
else
python3 "$src/prepare.py" "$size"
rustc --target riscv64imac-unknown-none-elf --crate-type lib --emit=obj virt.rs
rust-lld -flavor gnu -Ttext=0x80000000 --oformat=binary virt.o -o firmware.bin
dtc -I dts -O dtb virt.dts -o nano.dtb
fi
python3 "$src/fixture.py" "$size"
if [[ $1 == board ]]; then
python3 - <<'PY'
from pathlib import Path
import zlib,struct,hashlib
b=Path('virt.bin').read_bytes()
assert len(b)<=8388608 and len(b)%8==0
packet=struct.pack('<II',len(b)//8,zlib.crc32(b))+b
Path('nano.packet').write_bytes(packet)
Path('nano.packet.sha256').write_text(hashlib.sha256(packet).hexdigest())
PY
else
rc=0
timeout 55 qemu-system-riscv64 -M virt -m "$1"M -cpu rv64,f=false,d=false,v=false,h=false,zfa=false,zfh=false,zfhmin=false,zfbfmin=false,zca=true,zcd=false -smp 1 -nographic -bios none -device loader,file=virt.bin,addr=0x80000000,force-raw=on >"run$1.log" 2>&1 || rc=$?
case $rc in
    0|124) ;;
    *) tail -10 "run$1.log"; exit "$rc" ;;
esac
grep -q '^FERRIX-BOOT-OK stages 1-12' "run$1.log"
! grep -Eq '^FERRIX-(PANIC|BOOT-UNCHECKED)' "run$1.log"
fi
