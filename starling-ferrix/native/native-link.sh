#!/bin/bash
# Run after the native network lab build with its printed W and the same BASE.
set -euo pipefail
umask 077
export RUSTUP_TOOLCHAIN=1.99.1 CARGO_NET_OFFLINE=true
: "${W:?workspace from volume-build.sh}" "${BASE:?Starling lab}"
here=$(cd "$(dirname "$0")" && pwd)
if [[ $W != "$here" ]]; then cp "$here/native-roots.sh" "$W/"; fi
case "${FX_IMAGE:-lab}" in
    lab) entry="$here/server-entry.rs";;
    release) entry="$here/release-entry.rs"; unset FX_TEST_ADMIN;;
    *) exit 2;;
esac
cd "$W"
mkdir -p netport/full
(
cd netport
sed '/^tokio=/d;s/name="ferrix-pal"/name="starling"/' Cargo.toml >full/Cargo.toml
cat >>full/Cargo.toml <<EOF
ferrix-pal={path=".."}
rustls={version="0.23",features=["ring"]}
mumble-friends={path="$W/native-upstream/crates/plugin-host/plugins/friends"}
mumble-live-doc={path="$W/native-upstream/crates/plugin-host/plugins/live-doc"}
libloading="=0.7.4"
starling-crypto={path="$W/native-upstream/crates/crypto"}
starling={path="$W/native-upstream/crates/starling"}
[[bin]]
name="starling"
path="main.rs"
EOF
cp "$BASE/baseline/Cargo.lock" full/
cp "$here/bundled.rs" full/
install -m 700 "$here/plugin-link.py" full/rust-lld
if [[ ${FX_IMAGE:-lab} == release ]];then
    cp "$here/gateway-ready.rs" full/
else
    cp "$here/mumble-probe.rs" full/
fi
cp "$here/volume.rs" full/
cp "$here/ferrix-wire.rs" full/wire.rs
sed '/^static int unavailable/,$d' "$here/sqlite-ferrix.c" > full/bridge.c
cat "$here/volume-sqlite.c" "$here/catalog.c" >>full/bridge.c
if [[ ${FX_IMAGE:-lab} == release ]];then cat "$here/admin-check.c" >>full/bridge.c; fi
gcc -U_FORTIFY_SOURCE -std=c11 -O2 -Wall -ffreestanding -fno-stack-protector -fno-pie -mno-red-zone -I ~/.cargo/registry/src/*/libsqlite3-sys-0.37.0/sqlite3 -c full/bridge.c -o full/bridge.o
gcc -D_GNU_SOURCE -std=c11 -O2 -Wall -ffreestanding -fno-stack-protector -fno-pie -mno-red-zone -c "$here/aws-lc-ferrix.c" -o full/crypto.o
sed '/^fn main() {/a\    println!("cargo:rustc-link-arg-bins={}/bridge.o",env!("CARGO_MANIFEST_DIR")); println!("cargo:rustc-link-arg-bins={}/crypto.o",env!("CARGO_MANIFEST_DIR")); println!("cargo:rustc-link-arg-bins=--error-limit=0");' build.rs >full/build.rs
{ echo '#![no_main]'; echo '#![feature(ferrix_net)]'; cat "$BASE/baseline/crates/starling/src/main.rs"; cat "$entry"; } >full/main.rs
)
cd netport
mkdir -p db tmp
export TMPDIR=$PWD/tmp CARGO_TARGET_DIR="$PWD/sql-out" __CARGO_TESTS_ONLY_SRC_ROOT="$PWD/rust" RUSTC_BOOTSTRAP=1
export CARGO_TARGET_X86_64_FERRIX_NONE_RUSTFLAGS='-C relocation-model=static --cfg getrandom_backend="custom"'
export LIBSQLITE3_FLAGS="-DSQLITE_OS_OTHER=1 -USQLITE_ENABLE_LOAD_EXTENSION -DSQLITE_TEMP_STORE=3 -DSQLITE_MUTEX_NOOP -DSQLITE_OMIT_LOCALTIME"
export CFLAGS_x86_64_ferrix_none="-ffreestanding -fno-stack-protector -mno-red-zone -fno-pie -U_FORTIFY_SOURCE"
export CC_x86_64_ferrix_none=gcc AR_x86_64_ferrix_none=ar
cp "$here/ferrix-fs.rs" rust/std/src/sys/fs/unsupported.rs
python3 "$here/server-sys.py"
p=rust/std/src
cp "$here/ferrix-futex.rs" "$p/sys/sync/futex/ferrix.rs"
cp "$here/ferrix-park.rs" src/parking.rs
if ! grep -q '^mod parking;' src/lib.rs; then printf '\nmod parking;\n' >>src/lib.rs;fi
sed '/^pub mod ferrix {/,$ { /^\(    \)\?pub /i\#[unstable(feature="ferrix_net",issue="none")]
}' "$here/ferrix-net.rs" > "$p/sys/net/connection/ferrix_net.rs"
export CARGO_TARGET_DIR="$PWD/full-fs-$(cat "$here/ferrix-fs.rs" "$here/server-sys.py" "$here/ferrix-net.rs" "$here/ferrix-futex.rs" |sha256sum|cut -c1-10)"
export CFLAGS_x86_64_ferrix_none="$CFLAGS_x86_64_ferrix_none -D_GNU_SOURCE"
if ! grep -q '^ring=' full/Cargo.toml; then sed -i '/^\[dependencies\]/a ring={version="=0.17.14",features=["less-safe-getrandom-custom-or-rdrand"]}' full/Cargo.toml; fi
bash "$W/native-roots.sh"
cat >>full/Cargo.toml <<'EOF'
mio={path="../mio"}
socket2={path="../socket2"}
tokio={path="../tokio"}
quinn-udp={path="../quinn-udp"}
tonic={path="../tonic"}
filetime={path="../filetime"}
wasmtime={path="../wasmtime"}
libloading={path="../libloading"}
tar={path="../tar"}
wasmtime-wasi={path="../wasmtime-wasi"}
EOF
python3 "$here/plugin-port.py"
python3 "$here/verify-source.py" "${STARLING_GIT:-$HOME/wt-starling-plane}" "$BASE/baseline" "$PWD" "$entry"
WASMTIME_DEBUG_BINDGEN=1 cargo rustc --bin starling -j6 --manifest-path full/Cargo.toml --release -Zbuild-std=std,panic_abort -Zbuild-std-features=compiler-builtins-mem -Zjson-target-spec --target "$PWD/x86_64-ferrix-none.json" -- -C linker="$PWD/full/rust-lld" >platform-build.log 2>&1 || { grep -E '^error:|^error\[' platform-build.log |cut -c1-160|head -24; echo "See $PWD/platform-build.log"; exit 1; }
cp "$CARGO_TARGET_DIR/x86_64-ferrix-none/release/starling" full/server.elf
if [[ ${FX_IMAGE:-lab} == release ]];then
    if grep -aEq '\.lab-login|\.ferrix-lab|/\.diagnostics|FX_TEST_ADMIN' full/server.elf;then
        echo 'Lab artifacts in release';exit 1
    fi
    cp full/server.elf full/release.elf
fi
