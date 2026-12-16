#!/bin/bash
# Keep the original kernel and driver for the storage tests. Same disk,
# task isolation and 80% CPU limit, with space for SQLx connection workers.
set -euo pipefail
umask 077
export L="$W/server-volume"
export FX="$L/fx" TMPDIR="$L/tmp" FERRIX_STARLING_DISK=lab-06
mkdir -p "$FX" "$TMPDIR" "$L/deploy/rooms" "$L/deploy/ferrix/private"
if [[ ! -f "$FX/Cargo.toml" ]];then
    cp -a "$W/volume/fx"/{Cargo.toml,Cargo.lock,src,tools,.cargo} "$FX/"
    cp "$W/volume/deploy/rooms/kernel.sh" "$L/deploy/rooms/"
fi
python3 "$W/split-kernel.py"
python3 "$W/service-metrics.py"
bash "$L/deploy/rooms/kernel.sh"
