#!/bin/bash
set -euo pipefail
export SRC="$BASE/fx85" L="$W/volume"
export FX="$L/fx" TMPDIR="$L/tmp"
cd "$W"
out="$FX/build/x86_64/combined-test"
mkdir -p "$out"
sed 's,volume-test,combined-test,g;s|cp "$W/fullprobe/pal/sql-out/x86_64-ferrix-none/release/db-proof"|objcopy --strip-all "$W/netport/full/server.elf"|' volume-pack.sh > "$out/pack.sh"
if [[ -f "$W/server-volume/deploy/ferrix/private/KERNEL.ELF" ]];then
    sed -i 's|"$L/deploy/ferrix/private/KERNEL.ELF"|"$W/server-volume/deploy/ferrix/private/KERNEL.ELF"|' "$out/pack.sh"
fi
sed -i '/^cp .*rooms.*web,signer/c\for bin in signer web;do objcopy --strip-all "$W/relay/target/x86_64-unknown-none/debug/$bin" "$out/native/$bin";done' "$out/pack.sh"
sed -i '/^(cd .*native/i objcopy --strip-all "$W/relay/target/x86_64-unknown-none/debug/native-app" "$out/native/starling-counter"' "$out/pack.sh"
sed -i 's/native-app starling-block-v1/native-app starling-counter starling-block-v1/' "$out/pack.sh"
bash "$out/pack.sh" >"$out/pack.log" 2>&1 || { tail -12 "$out/pack.log";exit 1; }
