#!/bin/bash
# Run after the native network lab build with its printed W and the same BASE.
set -euo pipefail
umask 077
export RUSTUP_TOOLCHAIN=1.99.1 CARGO_NET_OFFLINE=true
: "${W:?workspace from volume-build.sh}" "${BASE:?Starling lab}"
here=$(cd "$(dirname "$0")" && pwd)
if [[ $W != "$here" ]]; then cp "$here/native-roots.sh" "$W/"; fi
cd "$W"
mkdir -p netport/full
(
cd netport
sed '/^tokio=/d;s/name="ferrix-pal"/name="starling"/' Cargo.toml >full/Cargo.toml
cat >>full/Cargo.toml <<EOF
ferrix-pal={path=".."}
starling={path="$W/native-upstream/crates/starling"}
[[bin]]
name="starling"
path="main.rs"
EOF
cp "$BASE/baseline/Cargo.lock" full/
cp build.rs full/
{ echo '#![no_main]'; cat "$BASE/baseline/crates/starling/src/main.rs"; cat "$BASE/pal/entry.rs"; } >full/main.rs
)
cd netport
mkdir -p db tmp
export TMPDIR=$PWD/tmp CARGO_TARGET_DIR="$PWD/sql-out" __CARGO_TESTS_ONLY_SRC_ROOT="$PWD/rust" RUSTC_BOOTSTRAP=1
export CARGO_TARGET_X86_64_FERRIX_NONE_RUSTFLAGS='-C relocation-model=static --cfg getrandom_backend="custom"'
export LIBSQLITE3_FLAGS="-DSQLITE_OS_OTHER=1 -USQLITE_ENABLE_LOAD_EXTENSION -DSQLITE_TEMP_STORE=3 -DSQLITE_MUTEX_NOOP -DSQLITE_OMIT_LOCALTIME"
export CFLAGS_x86_64_ferrix_none="-ffreestanding -fno-stack-protector -mno-red-zone -fno-pie -U_FORTIFY_SOURCE"
export CC_x86_64_ferrix_none=gcc AR_x86_64_ferrix_none=ar
export CARGO_TARGET_DIR="$PWD/full-out"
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
python3 "$here/verify-source.py" "${STARLING_GIT:-$HOME/wt-starling-plane}" "$BASE/baseline" "$PWD"
WASMTIME_DEBUG_BINDGEN=1 cargo check --keep-going -j6 --manifest-path full/Cargo.toml --release -Zbuild-std=std,panic_abort -Zbuild-std-features=compiler-builtins-mem -Zjson-target-spec --target "$PWD/x86_64-ferrix-none.json" >platform-check.log 2>&1 || { grep -E '^error:|^error\[' platform-check.log |head -24; echo "See $PWD/platform-check.log"; exit 1; }
