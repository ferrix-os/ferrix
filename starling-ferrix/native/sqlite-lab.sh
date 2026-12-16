#!/usr/bin/env bash
# Private KVM lab proof. FX must be the PAL-enabled Ferrix lab checkout.
set -euo pipefail
umask 077
: "${FX:?Ferrix PAL lab tree}" "${BASE:?Starling lab with baseline and deploy/rooms}"
export W=${W:-$(mktemp -d /dev/shm/sql-proof.XXXXXXXX)}
here=$(cd "$(dirname "$0")" && pwd)
if [[ $W != "$here" ]]; then cp "$here"/sqlite-{ferrix.c,proof.rs} "$W/"; fi
cd "$W"
export RUSTUP_TOOLCHAIN=1.99.1 CARGO_NET_OFFLINE=true
mkdir -p fullprobe/pal
cp -r "$BASE/pal"/{src,hooks,prepare.py,build.rs,Cargo.toml.in} fullprobe/pal/
cd fullprobe/pal
mkdir -p db tmp
export TMPDIR=$PWD/tmp CARGO_TARGET_DIR="$PWD/sql-out" __CARGO_TESTS_ONLY_SRC_ROOT="$PWD/rust" RUSTC_BOOTSTRAP=1
export CARGO_TARGET_X86_64_FERRIX_NONE_RUSTFLAGS='-C relocation-model=static --cfg getrandom_backend="custom"'
export LIBSQLITE3_FLAGS="-DSQLITE_OS_OTHER=1 -USQLITE_ENABLE_LOAD_EXTENSION -DSQLITE_TEMP_STORE=3 -DSQLITE_MUTEX_NOOP -DSQLITE_OMIT_LOCALTIME -DSQLITE_OMIT_WAL"
export CFLAGS_x86_64_ferrix_none="-ffreestanding -fno-stack-protector -mno-red-zone -fno-pie -U_FORTIFY_SOURCE"
export CC_x86_64_ferrix_none=gcc AR_x86_64_ferrix_none=ar

sed "s|@FX@|$FX|g" Cargo.toml.in >Cargo.toml
if [[ ! -d db/core ]]; then
    cp -r ~/.cargo/registry/src/*/sqlx-core-0.9.0 db/core
    sed -i '/^    "net",/d' db/core/Cargo.toml
    sed -i '1i #[cfg(not(target_os="none"))]' db/core/src/rt/rt_tokio/mod.rs
    sed -i '189s/cfg(feature = "_rt-tokio")/cfg(all(feature = "_rt-tokio",not(target_os="none")))/' db/core/src/net/socket/mod.rs
fi
sed 's/name="ferrix-pal"/name="db-proof"/' Cargo.toml >db/Cargo.toml
cat >>db/Cargo.toml <<'EOF'
ferrix-pal={path=".."}
sqlx={version="0.9",default-features=false,features=["sqlite","any","runtime-tokio"]}
[patch.crates-io]
sqlx-core={path="core"}
[[bin]]
name="db-proof"
path="main.rs"
EOF
cp "$BASE/baseline/Cargo.lock" db/
sed '/fn main() {/a\    println!("cargo:rustc-link-arg-bins={}/bridge.o",env!("CARGO_MANIFEST_DIR"));' build.rs >db/build.rs
rustc -Zunstable-options --print target-spec-json --target x86_64-unknown-none | python3 -c 'import json,sys; p=json.load(sys.stdin);del p["rustc-abi"];p["features"]="+sse,+sse2";p.pop("metadata",None);print(json.dumps(p))' > x86_64-ferrix-none.json
sed -i 's/from_micros(unsafe { fx_clock(6) })/from_secs(unsafe { fx_clock(1) })/' prepare.py
python3 prepare.py
cp src/main.rs db/main.rs
sed -i '/let _ = link.write(&\[7, 1/a\    exercise_db();' db/main.rs
cat "$W/sqlite-proof.rs" >>db/main.rs
python3 - "$BASE/baseline/crates/services" <<'PY'
import re,sys,pathlib,json
schemas=[]
for file in ['userdata/src/accounts.rs','permissions/src/lib.rs','moderation/src/lib.rs']:
    s=(pathlib.Path(sys.argv[1])/file).read_text()
    schemas.extend(re.findall(r'"(CREATE [^"]+)"',re.sub(r'\\\n\s*','',s)))
assert all(any(' '+name+' (' in sql for sql in schemas) for name in ['account','ban','channel_acl'])
pathlib.Path('db/schema.rs').write_text(json.dumps(schemas))
print('Testing',len(schemas),'DDL statements')
PY
gcc -std=c11 -O2 -Wall -ffreestanding -fno-stack-protector -fno-pie -mno-red-zone -I ~/.cargo/registry/src/*/libsqlite3-sys-0.37.0/sqlite3 -c "$W/sqlite-ferrix.c" -o db/bridge.o
touch db/build.rs
cargo build -j6 --manifest-path db/Cargo.toml --release -Zbuild-std=std,panic_abort -Zbuild-std-features=compiler-builtins-mem -Zjson-target-spec --target "$PWD/x86_64-ferrix-none.json" >db.log 2>&1 || { grep -E 'error|undefined symbol' db.log|cut -c1-120|head -22; exit 1; }
export GRUB_PC_DIR=${GRUB_PC_DIR:-/tmp/ferrix-native-6293/grub/usr/lib/grub/i386-pc}
export PROBE=$PWD/sql-out/x86_64-ferrix-none/release/db-proof
export ROOMS=$BASE/deploy/rooms
mkdir -p bios
for d in src tools; do if [[ ! -e bios/$d ]]; then ln -s "$FX/$d" bios/$d; fi; done
export BIOS=$PWD/bios
sed -e 's|^cd "\$FX"|cd "$BIOS"|' -e 's|^lab=build|lab=$FX/build|' -e 's|^here=.*|here="$ROOMS"|' -e 's|^probe=.*|probe="$PROBE"|' -e 's|^out=.*|out=build/x86_64/starling-sqlite-1215|' "$ROOMS/runtime.sh" > db/guest.sh
sed -e 's/if .PAL stage 3. in text/if any(line.rstrip().endswith("PAL stage 3") for line in text.splitlines())/' -e 's|here=Path(__file__).resolve().parent|here=Path(os.environ["ROOMS"])|' "$ROOMS/runtime.py" > db/guest.py
sed -i 's|"$here/runtime.py"|"$PROOF/db/guest.py"|' db/guest.sh
export PROOF=$PWD
bash db/guest.sh >boot-db.log 2>&1 || { tail -12 boot-db.log; grep -Ei 'PAL stage|app stopped|panic' "$BIOS/build/x86_64/starling-sqlite-1215/console.log" |tail -12;exit 1; }
tail -5 boot-db.log
grep -E 'PAL stage|isolated app started|build .*linux_abi=off' bios/build/x86_64/starling-sqlite-1215/console.log
sha256sum "$PROBE" "$W"/sqlite-{ferrix.c,proof.rs}
