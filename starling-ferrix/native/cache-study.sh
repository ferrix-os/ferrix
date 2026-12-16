#!/bin/bash
set -euo pipefail
umask 077
cd "$W"
export L="$W/cache-study" FX="$W/cache-study/fx" TMPDIR="$W/cache-study/tmp" FERRIX_STARLING_DISK=lab-06 FERRIX_STARLING_STORE=1
mkdir -p "$FX" "$L/deploy/rooms" "$L/deploy/ferrix/private" "$TMPDIR"
if [[ ! -f "$FX/Cargo.toml" ]];then
    cp -a "$W/server-volume/fx"/{Cargo.toml,Cargo.lock,src,tools,.cargo} "$FX/"
    cp "$W/server-volume/deploy/rooms/kernel.sh" "$L/deploy/rooms/"
fi
mode=${1:-cached}
case $mode in
    reference|cached|exits) ;;
    *) exit 2 ;;
esac
cp "$W/server-volume/fx/src/kernel/src/discovery/first_image.rs" "$FX/src/kernel/src/discovery/"
python3 split-kernel.py
python3 service-metrics.py
if [[ $mode == exits ]]; then python3 test-exits.py;fi
if [[ $mode != reference ]]; then python3 install-cache.py;fi
bash "$L/deploy/rooms/kernel.sh"
if [[ $mode == exits ]];then
    sed -n '/^sed -e .*exit-test/,$p' test-exits.sh | sed 's|failure-only|cache-study|g' > "$L/exits.sh"
    bash "$L/exits.sh" web server disk counter
else
    sed "s/combined-test/$mode-test/g;s/server-volume/cache-study/g" server-pack.sh > "$L/pack.sh"
    bash "$L/pack.sh"
fi
