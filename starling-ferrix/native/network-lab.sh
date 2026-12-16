#!/bin/bash
set -euo pipefail
umask 077
: "${FX:?PAL lab checkout}" "${BASE:?Starling lab with private KVM fixtures}"
here=$(cd "$(dirname "$0")" && pwd)
export W=$(mktemp -d /dev/shm/starling-network.XXXXXXXX)
echo "Workspace $W"
export TMPDIR="$W" RUSTUP_TOOLCHAIN=1.99.1 CARGO_NET_OFFLINE=true
cp "$here"/{net-prepare.sh,ferrix-*.rs,mio-port.py,tokio-port.py,mio-proof.rs,tokio-proof.rs,native-check.sh,native-roots.sh,verify-source.py,starling-port.patch} "$W/"
bash "$W/net-prepare.sh"
cd "$W/netport"
mkdir -p db tmp
export TMPDIR=$PWD/tmp CARGO_TARGET_DIR="$PWD/out2" __CARGO_TESTS_ONLY_SRC_ROOT="$PWD/rust" RUSTC_BOOTSTRAP=1
export CARGO_TARGET_X86_64_FERRIX_NONE_RUSTFLAGS='-C relocation-model=static --cfg getrandom_backend="custom"'
export LIBSQLITE3_FLAGS="-DSQLITE_OS_OTHER=1 -USQLITE_ENABLE_LOAD_EXTENSION -DSQLITE_TEMP_STORE=3 -DSQLITE_MUTEX_NOOP -DSQLITE_OMIT_LOCALTIME"
export CFLAGS_x86_64_ferrix_none="-ffreestanding -fno-stack-protector -mno-red-zone -fno-pie -U_FORTIFY_SOURCE"
export CC_x86_64_ferrix_none=gcc AR_x86_64_ferrix_none=ar
python3 "$W/mio-port.py"
python3 "$W/tokio-port.py"
mkdir -p net
cp "$BASE/baseline/Cargo.lock" net/
cp build.rs net/
sed 's/name="ferrix-pal"/name="net-proof"/' Cargo.toml >net/Cargo.toml
sed -i 's/"sync","time"/"sync","time","net","macros","io-util","signal","fs"/' net/Cargo.toml
cat >>net/Cargo.toml <<'EOF'
ferrix-pal={path=".."}
mio={version="=1.2.2",features=["os-poll","net","os-ext"]}
[patch.crates-io]
mio={path="../mio"}
tokio={path="../tokio"}
socket2={path="../socket2"}
[[bin]]
name="net-proof"
path="main.rs"
EOF
cp "$W/ferrix-wire.rs" net/wire.rs
for backend in mio tokio; do
echo "Testing $backend"
cp "$W/$backend-proof.rs" net/main.rs
cargo build --manifest-path net/Cargo.toml -j6 --release -Zbuild-std=std,panic_abort -Zbuild-std-features=compiler-builtins-mem -Zjson-target-spec --target "$PWD/x86_64-ferrix-none.json" >net.log 2>&1 || { grep -E '^error|^ *-->' net.log |head -35; exit 1; }; tail -3 net.log
export GRUB_PC_DIR=${GRUB_PC_DIR:-/tmp/ferrix-native-6293/grub/usr/lib/grub/i386-pc}
export PROBE=$PWD/out2/x86_64-ferrix-none/release/net-proof
export ROOMS=$BASE/deploy/rooms
mkdir -p bios
for d in src tools; do if [[ ! -e bios/$d ]]; then ln -s "$FX/$d" bios/$d; fi; done
export BIOS=$PWD/bios
sed -e 's|^cd "\$FX"|cd "$BIOS"|' -e 's|^lab=build|lab=$FX/build|' -e 's|^here=.*|here="$ROOMS"|' -e 's|^probe=.*|probe="$PROBE"|' -e 's|^out=.*|out=build/x86_64/starling-net-1215|' "$ROOMS/runtime.sh" > net/guest.sh
sed -e 's/if .PAL stage 3. in text/if any(line.rstrip().endswith("PAL stage 3") for line in text.splitlines())/' -e 's|here=Path(__file__).resolve().parent|here=Path(os.environ["ROOMS"])|' "$ROOMS/runtime.py" > net/guest.py
sed -i "s/through native Tokio channel/through Ferrix $backend adapter/" net/guest.py
sed -i 's|"$here/runtime.py"|"$PROOF/net/guest.py"|' net/guest.sh
export PROOF=$PWD
bash net/guest.sh >boot-net.log 2>&1 || { tail -12 boot-net.log; grep -Ei 'PAL stage|app stopped|panic' "$BIOS/build/x86_64/starling-net-1215/console.log" |tail -12;exit 1; }
grep -E "PAL stage|build .*linux_abi=off" "$BIOS/build/x86_64/starling-net-1215/console.log"; tail -5 boot-net.log
sha256sum "$PROBE"
done
