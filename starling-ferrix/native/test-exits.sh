#!/bin/bash
set -euo pipefail
export L="$W/server-volume" FX="$W/server-volume/fx" TMPDIR="$W/server-volume/tmp" FERRIX_STARLING_DISK=lab-06
cd "$W"
mkdir -p failure-only/deploy/ferrix/private
sed 's|^export root=.*|export root="$W/failure-only"|' "$L/deploy/rooms/kernel.sh" > failure-only/build.sh
trap 'python3 "$W/split-kernel.py"; python3 "$W/service-metrics.py"' EXIT
python3 split-kernel.py
python3 service-metrics.py
python3 test-exits.py
bash failure-only/build.sh
python3 split-kernel.py
python3 service-metrics.py
sed -e 's/combined-test/exit-test/g' -e 's/server-volume/failure-only/g' -e '/^bash .*pack.sh/i mkdir -p "$out/native"\nprintf "%s" "$1" > "$out/native/test-fault"\nsed -i "s/starling-runtime |/starling-runtime test-fault |/;s/starling-blk |/starling-blk test-fault |/" "$out/pack.sh"' server-pack.sh > failure-only/pack.sh
for kind in "${@:-web}"; do
 bash failure-only/pack.sh "$kind"
 FX_FRESH_SEED=1 FX_SINGLE_NIC=1 FX_IMAGE=release python3 -u check-exits.py "$kind"
done
