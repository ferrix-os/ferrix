#!/bin/bash
set -euo pipefail
umask 077
cd "$W"
export L="$W/demand-study" FX="$W/demand-study/fx" TMPDIR="$W/demand-study/tmp" FERRIX_STARLING_DISK=lab-06 FERRIX_STARLING_STORE=1
mkdir -p "$FX" "$L/deploy/rooms" "$L/deploy/ferrix/private" "$TMPDIR"
if [[ ! -f "$FX/Cargo.toml" ]];then
    cp -a "$W/server-volume/fx"/{Cargo.toml,Cargo.lock,src,tools,.cargo} "$FX/"
    cp "$W/server-volume/deploy/rooms/kernel.sh" "$L/deploy/rooms/"
fi
mode=${1:-cached}
case $mode in
    cached|exits) ;;
    *) exit 2 ;;
esac
cp "$W/server-volume/fx/src/kernel/src/discovery/first_image.rs" "$FX/src/kernel/src/discovery/"
python3 split-kernel.py
python3 service-metrics.py
if [[ $mode == exits ]]; then python3 test-exits.py;fi
if [[ $mode != reference ]]; then sed s/cache-study/demand-study/g install-cache.py > "$L/stage.py"; python3 "$L/stage.py";python3 demand-install.py;fi
bash "$L/deploy/rooms/kernel.sh"
if [[ $mode == exits ]];then
    sed -n '/^sed -e .*exit-test/,$p' test-exits.sh | sed 's|failure-only|demand-study|g;s|exit-test|demand-exit-test|g;s|check-exits.py|demand-exit.py|g' > "$L/exits.sh"
    shift; bash "$L/exits.sh" "${@:-web}"
else
    sed "s/combined-test/demand-test/g;s/server-volume/demand-study/g" server-pack.sh > "$L/pack.sh"
    bash "$L/pack.sh"
fi
