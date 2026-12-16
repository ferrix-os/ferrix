#!/bin/bash
# Private one-CPU KVM with loopback forwarding. No production access.
set -euo pipefail
umask 077
: "${BASE:?pinned private Starling lab}"
: "${DO:?path to prepared Ferrgate HTTP/2 source and site}"
: "${LAB_UNLOCK:=$HOME/.local/share/ferrix/live-acme/unlock.py}"
unset CARGO_TARGET_DIR FX_TEST_ADMIN FX_IMAGE
here=$(cd "$(dirname "$0")" && pwd)
export W=$(mktemp -d /dev/shm/starling-server.XXXXXXXX)
echo "Workspace $W"
export SRC="$BASE/fx85" L="$W/volume"
export FX="$L/fx" TMPDIR="$L/tmp" RUSTUP_TOOLCHAIN=1.99.1 CARGO_NET_OFFLINE=true
mkdir -p "$FX" "$TMPDIR" "$L/deploy/rooms" "$L/deploy/ferrix/private"
cp "$here"/{build-web.sh,release-entry.rs,gateway-ready.rs,admin-check.c,provision.py,fresh-seed.py,userdata-schema.sql,seed-test.py,volume-*,volume.rs,server-*,test-exits.*,check-exits.py,split-kernel.py,service-metrics.py,cache-*.sh,cache-*.py,install-cache.py,sealed-image.rs,image-catalog.rs,demand-*.sh,demand-*.py,demand*.rs,dashboard-metrics.py,bundled.rs,plugin-link.py,catalog.c,catalog-test.sh,aws-lc-ferrix.c,sqlite-ferrix.c,ferrix-*.rs,wasi-*.rs,mumble-probe.rs,net-prepare.sh,mio-port.py,tokio-port.py,plugin-port.py,native-link.sh,native-roots.sh,verify-source.py,starling-port.patch} "$W/"
cp -a "$SRC"/{Cargo.toml,Cargo.lock,src,tools,.cargo} "$FX/"
cp "$BASE/deploy/rooms/kernel.sh" "$L/deploy/rooms/"
cd "$FX"
python3 "$W/volume-lab.py"
python3 "$W/volume-driver.py"
FERRIX_STARLING_DISK=lab-06 RUSTFLAGS='-C relocation-model=static' cargo build --locked --offline --target x86_64-unknown-none -p ferrix-blk > "$L/blk.log" 2>&1 || { tail -20 "$L/blk.log"; exit 1; }
cd "$W"
bash server-kernel.sh
FX="$SRC" bash net-prepare.sh
(cd netport; python3 "$W/mio-port.py"; python3 "$W/tokio-port.py")
bash catalog-test.sh
mkdir tree private
(cd "$DO/tree" && tar --exclude=target --exclude=build --exclude=.git --exclude=private -cf - src tools .cargo Cargo.lock Cargo.toml rust-toolchain.toml) | tar xf - -C tree
cp -r "$DO/site" .
cp "$LAB_UNLOCK" private/unlock.py
(cd tree/src/user/apps/ferrgate && git apply "$here/ferrgate-native.patch")
# Extract only the host-side Python test client from the old demo patch.
git apply --include=deploy/native/udp.py "$here/starling-native.patch"
test -s deploy/native/udp.py
mkdir -p h3/src
cp "$here/h3.toml" h3/Cargo.toml
cp "$here/h3.rs" h3/src/main.rs
cp "$here/Cargo.lock" h3/Cargo.lock
CARGO_PROFILE_DEV_DEBUG=0 cargo build --manifest-path h3/Cargo.toml --locked --offline -j 6
bash server-web.sh
FX_TEST_ADMIN=1 bash native-link.sh
bash server-pack.sh
cp "$FX/build/x86_64/combined-test/ferrix-bios-linuxless-web.qcow2" relay/lab-admin.qcow2
python3 -u seed-test.py
FX_IMAGE=release bash native-link.sh
bash server-pack.sh
FX_FRESH_SEED=1 FX_SINGLE_NIC=1 FX_IMAGE=release FX_TEST_BOOTS=2 python3 -u server-combined.py session udp admin plugins
FX_SINGLE_NIC=1 python3 -u server-faults.py
bash test-exits.sh server counter disk web
