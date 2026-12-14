#!/usr/bin/env bash
# Build in a private, fresh directory. The generated signer holds a disposable lab key.
set -euo pipefail
umask 077
here=$(cd "$(dirname "$0")" && pwd)
repo=$(git -C "$here" rev-parse --show-toplevel)
dest=$(realpath -m "${1:?supply a new output directory}")
mkdir -m 700 "$dest"
export FX="$dest/ferrix" RUSTUP_TOOLCHAIN=1.99.1
mkdir "$FX"
git -C "$repo" archive HEAD | tar xf - -C "$FX"
git -C "$FX" apply "$here/guest.patch"
apps=$(python3 -c 'import sys,tomllib;print(tomllib.load(open(sys.argv[1],"rb"))["apps"]["commit"])' "$FX/components.toml")
git clone --no-checkout https://github.com/ferrix-os/apps "$FX/src/user/apps"
git -C "$FX/src/user/apps" checkout --detach "$apps"
git clone --no-checkout https://github.com/Fancy-Mumble/starling "$dest/starling"
cd "$dest/starling"
git checkout --detach b5921315cd9074191176eb50579fd368534adcb1
git apply "$here/starling.patch"
export CARGO_INCREMENTAL=0
bash deploy/ferrix/kernel.sh
bash "$here/drivers.sh"
bash deploy/ferrix/front.sh
bash deploy/ferrix/build.sh probe
STARLING_BUILD_ONLY=1 bash deploy/ferrix/lab.sh
cp "$FX/build/x86_64/starling-clients/ferrix-bios-linuxless-web.qcow2" "$dest/starling.qcow2"
echo "Private lab image $dest/starling.qcow2"
echo "STARLING_MANUAL=1 python3 $PWD/deploy/ferrix/clients.py $dest/starling.qcow2"
