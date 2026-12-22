#!/bin/bash
set -euo pipefail
export CARGO_TARGET_DIR="$FX/target"
cd "$FX"
out=build/x86_64/bios-linuxless-web/native
mkdir -p "$out"
providers=(src/user/apps/*/deploy/lode/Cargo.toml)
test "${#providers[@]}" = 1
provider=${providers[0]%/deploy/lode/Cargo.toml}
cargo build --offline --locked --target x86_64-unknown-none -p ferrix-net-driver --config 'target.x86_64-unknown-none.rustflags=["-C","relocation-model=static"]'
cargo build --offline --locked --target x86_64-unknown-none --manifest-path "$provider/deploy/lode/Cargo.toml" --config 'target.x86_64-unknown-none.rustflags=["-C","relocation-model=static","--cfg","curve25519_dalek_backend=\"serial\"","--cfg","poly1305_force_soft","--cfg","chacha20_force_soft"]'
for p in net fg-lode; do objcopy --strip-all "$CARGO_TARGET_DIR/x86_64-unknown-none/debug/$p" "$out/$p"; done
