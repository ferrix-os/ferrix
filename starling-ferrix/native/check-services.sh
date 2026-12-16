#!/bin/bash
# Secondary diagnostic. The all-in-one build must still pass independently.
set -euo pipefail
export RUSTUP_TOOLCHAIN=1.99.1 CARGO_NET_OFFLINE=true
cd "$W"
cd netport
mkdir -p db tmp
export TMPDIR=$PWD/tmp CARGO_TARGET_DIR="$PWD/sql-out" __CARGO_TESTS_ONLY_SRC_ROOT="$PWD/rust" RUSTC_BOOTSTRAP=1
export CARGO_TARGET_X86_64_FERRIX_NONE_RUSTFLAGS='-C relocation-model=static --cfg getrandom_backend="custom"'
export LIBSQLITE3_FLAGS="-DSQLITE_OS_OTHER=1 -USQLITE_ENABLE_LOAD_EXTENSION -DSQLITE_TEMP_STORE=3 -DSQLITE_MUTEX_NOOP -DSQLITE_OMIT_LOCALTIME"
export CFLAGS_x86_64_ferrix_none="-ffreestanding -fno-stack-protector -mno-red-zone -fno-pie -U_FORTIFY_SOURCE"
export CC_x86_64_ferrix_none=gcc AR_x86_64_ferrix_none=ar
export CARGO_TARGET_DIR="$PWD/full-out"
export CFLAGS_x86_64_ferrix_none="$CFLAGS_x86_64_ferrix_none -D_GNU_SOURCE"
typeset -a packages
packages=(-p starling-runtime -p starling-gateway -p starling-operator-api)
for manifest in "$W/native-upstream"/crates/services/*/Cargo.toml; do
    name=$(sed -n 's/^name = "\(starling-[^"]*\)"/\1/p' "$manifest"|head -1)
    if [[ $name != starling-plugins ]]; then packages+=(-p "$name"); fi
done
echo "Checking ${packages[*]}"
cargo check "${packages[@]}" --manifest-path full/Cargo.toml --release -Zbuild-std=std,panic_abort -Zbuild-std-features=compiler-builtins-mem -Zjson-target-spec --target "$PWD/x86_64-ferrix-none.json" -j6 >services.log 2>&1 || { tail -14 services.log; exit 1; }
tail -3 services.log
