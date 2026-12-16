#!/bin/bash
# Private experiment only. Copy the PAL-enabled source, never alter the input.
set -euo pipefail
umask 077
: "${FX:?PAL lab checkout}" "${BASE:?Starling lab with private KVM fixtures}"
here=$(cd "$(dirname "$0")" && pwd)
export W=$(mktemp -d /dev/shm/starling-volume.XXXXXXXX)
echo "Workspace $W"
export SRC=$(realpath "$FX") L="$W/volume"
export FX="$L/fx" TMPDIR="$L/tmp" RUSTUP_TOOLCHAIN=1.99.1 CARGO_NET_OFFLINE=true
cp "$here"/volume-* "$here"/volume.rs "$here"/sqlite-{ferrix.c,proof.rs} "$W/"
mkdir -p "$FX" "$TMPDIR" "$L/deploy/rooms" "$L/deploy/ferrix/private"
cp -a "$SRC"/{Cargo.toml,Cargo.lock,src,tools,.cargo} "$FX/"
cp "$BASE/deploy/rooms/kernel.sh" "$L/deploy/rooms/"
cd "$FX"
python3 "$W/volume-lab.py"; export FERRIX_STARLING_DISK=lab-06; bash "$L/deploy/rooms/kernel.sh"
python3 "$W/volume-driver.py"; export FERRIX_STARLING_DISK=lab-06; export RUSTFLAGS='-C relocation-model=static'; cargo build --locked --offline --target x86_64-unknown-none -p ferrix-blk > "$L/blk.log" 2>&1 || { tail -38 "$L/blk.log"; exit 1; }; tail -3 "$L/blk.log"
unset RUSTFLAGS
# Share the pinned PAL, SQLx and schema preparation from the memory test.
sed '/^gcc /,$d' "$here/sqlite-lab.sh" > "$W/prepare-lab.sh"
(cd "$W"; bash prepare-lab.sh)
cd "$W/fullprobe/pal"
gcc -U_FORTIFY_SOURCE -std=c11 -O2 -Wall -ffreestanding -fno-stack-protector -fno-pie -mno-red-zone -I ~/.cargo/registry/src/*/libsqlite3-sys-0.37.0/sqlite3 -c "$W/sqlite-ferrix.c" -o db/bridge.o
touch db/build.rs
unset RUSTFLAGS
cd "$W"
cd fullprobe/pal
mkdir -p db tmp
export TMPDIR=$PWD/tmp CARGO_TARGET_DIR="$PWD/sql-out" __CARGO_TESTS_ONLY_SRC_ROOT="$PWD/rust" RUSTC_BOOTSTRAP=1
export CARGO_TARGET_X86_64_FERRIX_NONE_RUSTFLAGS='-C relocation-model=static --cfg getrandom_backend="custom"'
export LIBSQLITE3_FLAGS="-DSQLITE_OS_OTHER=1 -USQLITE_ENABLE_LOAD_EXTENSION -DSQLITE_TEMP_STORE=3 -DSQLITE_MUTEX_NOOP -DSQLITE_OMIT_LOCALTIME -DSQLITE_OMIT_WAL"
export CFLAGS_x86_64_ferrix_none="-ffreestanding -fno-stack-protector -mno-red-zone -fno-pie -U_FORTIFY_SOURCE"
export CC_x86_64_ferrix_none=gcc AR_x86_64_ferrix_none=ar

cp src/main.rs db/main.rs
sed -i '/let _ = link.write(&\[7, 1/a\    assert_eq!(\&b[..8], b"FX-DB002");check_volume(h[0],\&link);' db/main.rs
cat "$W/volume-probe.rs" >>db/main.rs
cargo build -j6 --manifest-path db/Cargo.toml --release -Zbuild-std=std,panic_abort -Zbuild-std-features=compiler-builtins-mem -Zjson-target-spec --target "$PWD/x86_64-ferrix-none.json" >db.log 2>&1 || { grep -E 'error|undefined symbol' db.log|cut -c1-120|head -22; exit 1; }
bash "$W/volume-pack.sh" >"$L/pack.log" 2>&1 || { tail -12 "$L/pack.log"; exit 1; }; python3 "$W/volume-test.py"
unset RUSTFLAGS
cd "$W"
cd fullprobe/pal
mkdir -p db tmp
export TMPDIR=$PWD/tmp CARGO_TARGET_DIR="$PWD/sql-out" __CARGO_TESTS_ONLY_SRC_ROOT="$PWD/rust" RUSTC_BOOTSTRAP=1
export CARGO_TARGET_X86_64_FERRIX_NONE_RUSTFLAGS='-C relocation-model=static --cfg getrandom_backend="custom"'
export LIBSQLITE3_FLAGS="-DSQLITE_OS_OTHER=1 -USQLITE_ENABLE_LOAD_EXTENSION -DSQLITE_TEMP_STORE=3 -DSQLITE_MUTEX_NOOP -DSQLITE_OMIT_LOCALTIME"
export CFLAGS_x86_64_ferrix_none="-ffreestanding -fno-stack-protector -mno-red-zone -fno-pie -U_FORTIFY_SOURCE"
export CC_x86_64_ferrix_none=gcc AR_x86_64_ferrix_none=ar

python3 "$W/volume-stores.py"
cp src/main.rs db/main.rs
sed -i '/let _ = link.write(&\[7, 1/a\    assert_eq!(\&b[..8], b"FX-DB002");volume::attach(h[0]);exercise_db(\&link);' db/main.rs
cp "$W/volume.rs" db/
echo 'mod volume;' >>db/main.rs
cat "$W/volume-proof.rs" >>db/main.rs
sed '/^static int unavailable/,$d' "$W/sqlite-ferrix.c" > db/bridge.c
cat "$W/volume-sqlite.c" >>db/bridge.c
gcc -U_FORTIFY_SOURCE -std=c11 -O2 -Wall -ffreestanding -fno-stack-protector -fno-pie -mno-red-zone -I ~/.cargo/registry/src/*/libsqlite3-sys-0.37.0/sqlite3 -c db/bridge.c -o db/bridge.o
touch db/build.rs
cargo build -j6 --manifest-path db/Cargo.toml --release -Zbuild-std=std,panic_abort -Zbuild-std-features=compiler-builtins-mem -Zjson-target-spec --target "$PWD/x86_64-ferrix-none.json" >db.log 2>&1 || { grep -E 'error|undefined symbol' db.log|cut -c1-120|head -22; exit 1; }
bash "$W/volume-pack.sh" >"$L/pack.log" 2>&1 || { tail -12 "$L/pack.log"; exit 1; }; python3 "$W/volume-sql.py"
grep -E 'PAL stage|isolated app started|build .*linux_abi=off|VirtIO block' "$FX/build/x86_64/volume-test/wal-recover.log"
sha256sum "$FX"/build/x86_64/volume-test/native/{starling-blk,native-app} "$L/deploy/ferrix/private/KERNEL.ELF"
