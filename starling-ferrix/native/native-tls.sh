#!/bin/bash
set -euo pipefail
umask 077
cd "$W"
cd fullprobe/pal
mkdir -p db tmp
export TMPDIR=$PWD/tmp CARGO_TARGET_DIR="$PWD/sql-out" __CARGO_TESTS_ONLY_SRC_ROOT="$PWD/rust" RUSTC_BOOTSTRAP=1
export CARGO_TARGET_X86_64_FERRIX_NONE_RUSTFLAGS='-C relocation-model=static --cfg getrandom_backend="custom"'
export LIBSQLITE3_FLAGS="-DSQLITE_OS_OTHER=1 -USQLITE_ENABLE_LOAD_EXTENSION -DSQLITE_TEMP_STORE=3 -DSQLITE_MUTEX_NOOP -DSQLITE_OMIT_LOCALTIME -DSQLITE_OMIT_WAL"
export CFLAGS_x86_64_ferrix_none="-ffreestanding -fno-stack-protector -mno-red-zone -fno-pie -U_FORTIFY_SOURCE"
export CC_x86_64_ferrix_none=gcc AR_x86_64_ferrix_none=ar

bash "$W/native-roots.sh"
mkdir -p tls
sed 's/name="ferrix-pal"/name="tls-proof"/' Cargo.toml >tls/Cargo.toml
cat >>tls/Cargo.toml <<'EOF'
ferrix-pal={path=".."}
rustls={version="=0.23.46",default-features=false,features=["std","ring"]}
ring={version="=0.17.14",features=["less-safe-getrandom-custom-or-rdrand"]}
rustls-platform-verifier={path="../verifier"}
[[bin]]
name="tls-proof"
path="main.rs"
[patch.crates-io]
ring={path="../ring-fx"}
EOF
cp "$BASE/baseline/Cargo.lock" tls/
cp build.rs tls/
cp src/main.rs tls/main.rs
sed -i '/let _ = link.write(&\[7, 1/a\    exercise_tls(); let _=link.write(\&[7,91,0,0,0]);' tls/main.rs
cat "$W/native-tls.rs" >>tls/main.rs
(
cd tls
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -keyout ca.key -out ca.pem -subj /CN=FerrixLabCA -days 1 -addext basicConstraints=critical,CA:TRUE
openssl req -new -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -keyout leaf.key -out leaf.csr -subj /CN=local.invalid
printf '%s\n' 'subjectAltName=DNS:local.invalid' 'basicConstraints=critical,CA:FALSE' 'extendedKeyUsage=serverAuth' > ext
openssl x509 -req -in leaf.csr -CA ca.pem -CAkey ca.key -CAcreateserial -days 1 -extfile ext -outform DER -out leaf.der
openssl x509 -in ca.pem -outform DER -out ca.der
openssl pkcs8 -topk8 -nocrypt -in leaf.key -outform DER -out leaf.key.der
)
cargo build -j6 --manifest-path tls/Cargo.toml --release -Zbuild-std=std,panic_abort -Zbuild-std-features=compiler-builtins-mem -Zjson-target-spec --target "$PWD/x86_64-ferrix-none.json" >tls.log 2>&1 || { grep -E 'error|undefined symbol' tls.log|cut -c1-120|head -22; exit 1; }
export GRUB_PC_DIR=${GRUB_PC_DIR:-/tmp/ferrix-native-6293/grub/usr/lib/grub/i386-pc}
export PROBE=$PWD/sql-out/x86_64-ferrix-none/release/tls-proof
sed 's|^cp .*db-proof.*|cp "$PROBE" "$out/native/native-app"|' "$W/volume-pack.sh" >tls/pack.sh
bash tls/pack.sh > "$L/tls-pack.log" 2>&1 || { tail -10 "$L/tls-pack.log";exit 1; }
sed '/^with tempfile.TemporaryDirectory/,$d' "$W/volume-test.py" >tls/run.py
cat >>tls/run.py <<'PY'
with tempfile.TemporaryDirectory(dir=root) as tmp:
    disk=Path(tmp)/'tls.raw'
    sp.run(['qemu-img','convert','-f','qcow2','-O','raw',str(image),str(disk)],check=True)
    with disk.open('r+b',buffering=0) as f:
        f.truncate(end)
        f.seek(462)
        f.write(struct.pack('<B3xB3xII',0,0xda,first,length))
        f.seek(start)
        f.write(b'FERRIX-STAR-0001'+struct.pack('<II',first,length))
    boot(disk,'tls',['PAL stage 91','PAL stage 3'])
    print("PASS TLS 1.3, protected payload, hostname mismatch and untrusted root refusal")
PY
python3 tls/run.py
