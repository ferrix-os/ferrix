#!/bin/bash
set -euo pipefail
umask 077
here=$PWD
cd tree/src/user/apps/ferrgate
export CARGO_TARGET_DIR="$here/target" FERRGATE_SITE="$here/site"
export FERRGATE_CIDR=192.0.2.2/24 FERRGATE_GATEWAY=192.0.2.1
export FERRGATE_CHAIN="$here/private/chain.pem" FERRGATE_SPKI="$here/private/spki.der" FERRGATE_METRICS_KEY="$here/private/metrics"
export FERRGATE_DIAGNOSTICS=on FERRGATE_NET_DIAGNOSTICS=on FERRGATE_NATIVE_VHOST=on
mkdir -p "$here/private"
if ! openssl x509 -in "$FERRGATE_CHAIN" -checkend 600 -noout 2>/dev/null || ! openssl x509 -in "$FERRGATE_CHAIN" -noout -ext basicConstraints | grep -q CA:FALSE; then
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:secp384r1 -nodes -keyout "$here/private/key" -out "$FERRGATE_CHAIN" -subj /CN=live.ferrix-os.org -addext 'basicConstraints=critical,CA:FALSE' -addext "subjectAltName=DNS:live.ferrix-os.org,DNS:nginx.live.ferrix-os.org,DNS:localhost,IP:127.0.0.1" -days 1
openssl pkey -in "$here/private/key" -pubout -outform DER -out "$FERRGATE_SPKI"
openssl rand 32 > "$FERRGATE_METRICS_KEY"
fi
cargo build --locked --offline --features native-starling --manifest-path deploy/bios/Cargo.toml --target x86_64-unknown-none --config 'target.x86_64-unknown-none.rustflags=["-C","relocation-model=static"]' --bin web --bin signer
