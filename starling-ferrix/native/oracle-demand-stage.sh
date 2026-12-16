#!/bin/bash
set -euo pipefail
umask 077
cd ~/fx-stage-v2
bin=/opt/ferrix-starling
dest=/var/lib/ferrix-starling/demand-v1.raw
sudo test ! -e "$dest"
sudo test ! -e "$bin/pages-v1.raw"
echo '12642562b39573f2f47b177ddc9b95e948d3677d13b5a98f996382db7cbbd0bf  oracle-demand-v1.qcow2'|sha256sum -c -
qemu-img check -f qcow2 oracle-demand-v1.qcow2
qemu-img convert -f qcow2 -O raw oracle-demand-v1.qcow2 boot-demand-v1.raw
echo '9220f07d09079ddc32cf46dca9028ddea9427795cbe8735f2cb0cddf9d6a66d8  boot-demand-v1.raw' | sha256sum -c -
python3 -I - <<'PY'
from pathlib import Path
import hashlib,shutil
with open('boot-demand-v1.raw','rb') as src, open('page-store-v1.raw','xb') as out:
    src.seek(19311964)
    h=hashlib.sha256()
    left=48088528
    while left:
        b=src.read(min(left,1048576))
        assert b
        h.update(b)
        out.write(b)
        left-=len(b)
    assert h.hexdigest()=='6e7c62f4df9af2676b7703990e369cf96195366e7e4b64f2c4e30849247b7124'
    out.truncate(48091136)
PY
sudo install -m440 -o root -g ferrixdemo page-store-v1.raw "$bin/pages-v1.raw"
echo "655d15fcad6e795a86146b34d819f55b882d7ee4393135343726456e8b7dece0  $bin/pages-v1.raw"|sudo sha256sum -c -
sudo install -m600 -o ferrixdemo -g ferrixdemo boot-demand-v1.raw "$dest"
sudo sed 's@/cache-v2.raw@/demand-v1.raw@;s@ -netdev @ -drive file=/opt/ferrix-starling/pages-v1.raw,if=none,id=pages,format=raw,readonly=on,cache=none -device ide-cd,drive=pages,bus=ide.0,unit=0,serial=FXPAGE001 -netdev @' "$bin/cache2-launch.sh" | sudo install -m640 -o root -g ferrixdemo /dev/stdin "$bin/demand-launch.sh"
sudo grep -qF "$dest" "$bin/demand-launch.sh"
sudo grep -qF 'serial=FXPAGE001' "$bin/demand-launch.sh"
sudo restorecon "$dest" "$bin/demand-launch.sh" "$bin/pages-v1.raw"
sudo -u ferrixdemo bash -n "$bin/demand-launch.sh"
sudo -u ferrixdemo qemu-img info -f raw "$bin/pages-v1.raw"
