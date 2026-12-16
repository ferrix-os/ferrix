#!/bin/bash
set -euo pipefail
export SRC="$BASE/fx85" L="$W/volume"
export FX="$L/fx" TMPDIR="$L/tmp"
cd "$W"
out="$FX/build/x86_64/server-test"
mkdir -p "$out"
sed 's,volume-test,server-test,g;s|cp "$W/fullprobe/pal/sql-out/x86_64-ferrix-none/release/db-proof"|objcopy --strip-all "$W/netport/full/server.elf"|' volume-pack.sh > "$out/pack.sh"
if [[ -f "$W/server-volume/deploy/ferrix/private/KERNEL.ELF" ]];then
    sed -i 's|"$L/deploy/ferrix/private/KERNEL.ELF"|"$W/server-volume/deploy/ferrix/private/KERNEL.ELF"|' "$out/pack.sh"
fi
bash "$out/pack.sh" >"$out/pack.log" 2>&1 || { tail -12 "$out/pack.log";exit 1; }
sed 's,volume-test,server-test,g;s/range(160)/range(650)/;/original=digest/,$d' volume-sql.py > "$out/boot.py"
cat >> "$out/boot.py" <<'PY'
    boot(disk,"catalog-write",["PAL stage 111"])
    boot(disk,"starling",["PAL stage 112","PAL stage 118"])
    import sqlite3
    with disk.open('rb') as f:
        f.seek(start+4096)
        headers=[f.read(512) for _ in range(96)]
        print('database objects',sum(h[:8]==b'FXSQL001' for h in headers))
        for i,h in enumerate(headers):
            if h[12:].split(b'\0')[0]==b'fx-catalog.db':
                f.seek(start+4096+512*(96+i*10920))
                c=sqlite3.connect(':memory:')
                c.deserialize(f.read(int.from_bytes(h[8:12],'little')))
                assert c.execute("pragma integrity_check").fetchone()==('ok',)
                messages=c.execute("select data from files where name='/.diagnostics'").fetchone()[0].decode()
                for line in dict.fromkeys(messages.splitlines()):
                    if "error" in line.lower() or "fail" in line.lower():print(line[:190])
    assert 'PAL stage 206' in (root/'starling.log').read_text()
PY
python3 "$out/boot.py"
