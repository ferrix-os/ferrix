#!/bin/bash
# Rehearse the Oracle hostnames on disposable media. No production keys.
set -euo pipefail
umask 077
cd "${W:?private native lab}"
d="$W/demo-container"
mkdir -p "$d"/{relay/private,h3/src,netport/full}
export TMPDIR="$W/netport/tmp"
cp -a relay/{tree,site} "$d/relay/"
cp -a h3/{Cargo.lock,Cargo.toml,src} "$d/h3/"
cp server-{combined,admin,livedoc,session,plugins}.py fresh-seed.py provision.py userdata-schema.sql "$d/"
for name in native-upstream deploy; do ln -sfn "$W/$name" "$d/$name"; done
cp private/unlock.py "$d/relay/private/"
cp build-web.sh "$d/relay/"
cp server-pack.sh "$d/"
sed -i 's/live\.ferrix-os\.org/demo.ferrix-os.org/g;s/nginx\.demo\.ferrix-os\.org/container.demo.ferrix-os.org/g' "$d"/relay/tree/src/user/apps/ferrgate/deploy/bios/src/{main,h3,signer}.rs "$d"/relay/{site/status.html,private/unlock.py,build-web.sh} "$d"/server-{combined,livedoc}.py "$d"/h3/src/main.rs
sed -i "s/alt='nginx\\.'/alt='container.'/" "$d/server-combined.py"
grep -qF "alt='container.'+site" "$d/server-combined.py"
sed -i 's/--bin web --bin signer/--bin web --bin signer --bin native-app/' "$d/relay/build-web.sh"
(
 cd "$d/relay"
 bash build-web.sh >web.log 2>&1 || { tail -12 web.log; exit 1; }
 openssl x509 -in private/chain.pem -noout -checkhost container.demo.ferrix-os.org |grep -q 'does match'
 mkdir -p private/config/live/demo.ferrix-os.org
 ln -sfn ../../../key private/config/live/demo.ferrix-os.org/privkey.pem
 ln -sfn ../../../chain.pem private/config/live/demo.ferrix-os.org/cert.pem
 ln -sfn metrics private/metrics.key
)
CARGO_PROFILE_DEV_DEBUG=0 cargo build --manifest-path "$d/h3/Cargo.toml" --locked --offline -j 4 >"$d/h3.log" 2>&1 || { tail -10 "$d/h3.log";exit 1; }
# Use the existing sysroot and isolated build output. Leave the old release intact.
sed -e 's|cp "$here/bundled.rs" full/|sed "s/live\\.ferrix-os\\.org/demo.ferrix-os.org/g" "$here/bundled.rs" >full/bundled.rs|' -e 's|full/server.elf|"$W/demo-container/netport/full/server.elf"|g;s|full/release.elf|"$W/demo-container/netport/full/release.elf"|g' native-link.sh > native-demo-link.sh
FX_IMAGE=release bash native-demo-link.sh
sed -i 's/combined-test/demo-container/g;s|$W/relay/target|$W/demo-container/relay/target|g;s|$W/netport/full/server.elf|$W/demo-container/netport/full/server.elf|g' "$d/server-pack.sh"
bash "$d/server-pack.sh"
mkdir -p "$d/volume/fx/build/x86_64"
ln -sfn "$W/volume/fx/build/x86_64/demo-container" "$d/volume/fx/build/x86_64/combined-test"
cd "$d"
export W="$d" FX_FRESH_SEED=1 FX_SINGLE_NIC=1 FX_IMAGE=release FX_TEST_BOOTS=2
python3 -u server-combined.py session udp admin plugins
