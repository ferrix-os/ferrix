#!/bin/bash
set -euo pipefail
umask 077
cd "$W/volume/fx"
export TMPDIR="$W/volume/tmp" GRUB_PC_DIR=/tmp/ferrix-native-6293/grub/usr/lib/grub/i386-pc
unset FERRGATE_LODE_AUTHORITY
src=src/boot/common/bios
out=build/x86_64/oracle-demand-v1
mkdir -p "$out/iso/boot/grub"
cp build/x86_64/demand-test/KERNEL.ELF "$out/"
cp build/x86_64/oracle-metrics/INITRD.IMG "$out/"
echo "2d5d7dbbcddfd79ea9d8271edda7b40dc1274a4b55e31b1b58bf6e37cad3bbc4  $out/KERNEL.ELF" | sha256sum -c -
(source build/x86_64/oracle-metrics/package.sh --linuxless-web)
qemu-img convert -f qcow2 -O raw "$out/ferrix-bios-linuxless-web.qcow2" "$out/check.raw"
python3 - "$out" <<'PY'
from pathlib import Path
import sys,os,hashlib
d=Path(sys.argv[1])
p=(d/'check.raw').read_bytes()
old=(Path(os.environ['W'])/'oracle-metrics/check.raw').read_bytes()
assert hashlib.sha256(old).hexdigest()=='1af03691abdcdd81c45b8b2e7c53fcccf1d25298c38a87d62c2367407aef26a9'
init=(d/'INITRD.IMG').read_bytes()
elf=Path("build/x86_64/demand-test/native/native-app").read_bytes()
assert hashlib.sha256(elf).hexdigest()=="6e7c62f4df9af2676b7703990e369cf96195366e7e4b64f2c4e30849247b7124"
assert init.count(elf)==1 and b'DEMAND-TEST' not in (d/'KERNEL.ELF').read_bytes()
assert init in old and init in p
import subprocess,struct,tempfile
with tempfile.TemporaryDirectory(dir=d) as tmp:
    fs=Path(tmp)/'fs'
    fs.write_bytes(p[struct.unpack_from('<I',p,454)[0]*512:])
    image=subprocess.check_output(['debugfs','-R','cat /boot/ferrix',str(fs)])
    assert init in image
assert (d/'KERNEL.ELF').read_bytes() in image and b'TEST-EXIT' not in p
assert p.count(hashlib.sha256(b'ferrix-oci-metrics-placeholder').digest())==1
assert p[446:512]==old[446:512]
PY
cp "$out/ferrix-bios-linuxless-web.qcow2" "$W/oracle-demand-v1.qcow2"
sha256sum "$W/oracle-demand-v1.qcow2" "$out/check.raw"
