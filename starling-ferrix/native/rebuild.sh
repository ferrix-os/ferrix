#!/bin/bash
# Run in a new lab directory. Build only with lab keys and loopback forwarding.
set -euo pipefail
umask 077
here=$(cd "$(dirname "$0")" && pwd)
: "${DO:?path to the prepared Ferrgate HTTP/2 DO build}"
: "${BASE:?path to the Starling lab with baseline/ and clients/}"
: "${GRUB_PC_DIR:?path to the i386-pc GRUB modules}"
: "${LAB_UNLOCK:=$HOME/.local/share/ferrix/live-acme/unlock.py}"
export BASE DO GRUB_PC_DIR
export RUSTUP_TOOLCHAIN=1.99.1 CARGO_NET_OFFLINE=true
unset CARGO_TARGET_DIR
work=$(mktemp -d "${TMPDIR:-/dev/shm}/native-starling.XXXXXXXX")
echo "Lab directory $work"
cd "$work"
mkdir tree
(cd "$DO/tree" && tar --exclude=target --exclude=build --exclude=.git --exclude=private -cf - src tools .cargo Cargo.lock Cargo.toml rust-toolchain.toml) | tar xf - -C tree
cp -r "$DO/site" .
cp -r "$BASE/baseline"/{crates,Cargo.toml,Cargo.lock} .
git apply "$here/starling-native.patch"
(cd tree/src/user/apps/ferrgate && git apply "$here/ferrgate-native.patch")
sed "s|@FX@|$work/tree|g" deploy/native/Cargo.toml.in >deploy/native/Cargo.toml
(
    export CARGO_TARGET_X86_64_UNKNOWN_NONE_RUSTFLAGS='-C relocation-model=static --cfg sha1_backend="soft" --cfg aes_backend="soft" --cfg sha2_backend="soft" --cfg chacha20_backend="soft" --cfg poly1305_backend="soft"'
    cargo build --manifest-path deploy/native/Cargo.toml --release --locked --target x86_64-unknown-none --bin starling
)
bash "$here/build-web.sh"
bash "$here/package.sh"
cp "$LAB_UNLOCK" private/unlock.py
mkdir -p private/config/live/live.ferrix-os.org
ln -s ../../../key private/config/live/live.ferrix-os.org/privkey.pem
ln -s ../../../chain.pem private/config/live/live.ferrix-os.org/cert.pem
ln -s metrics private/metrics.key
mkdir -p h3/src
cp "$here/h3.toml" h3/Cargo.toml
cp "$here/h3.rs" h3/src/main.rs
cp "$here/Cargo.lock" h3/Cargo.lock
CARGO_PROFILE_DEV_DEBUG=0 cargo build --manifest-path h3/Cargo.toml --locked --offline -j 6
python3 -u "$here/test.py"
