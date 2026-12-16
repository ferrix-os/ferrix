#!/bin/bash
set -euo pipefail
# In the private PAL workspace, use Mozilla roots for a target without
# an OS trust store. Keep WebPKI hostname, time and chain validation.
if [[ ! -d verifier ]]; then
    cp -r ~/.cargo/registry/src/*/rustls-platform-verifier-0.7.0 verifier
    sed -i 's/any(unix, target_arch = "wasm32")/any(unix, target_arch = "wasm32",target_os="none")/g' verifier/src/verification/mod.rs
fi
if ! grep -q '^\[dependencies.webpki-roots\]' verifier/Cargo.toml; then
    printf '\n[dependencies.webpki-roots]\nversion="=1.0.12"\n' >>verifier/Cargo.toml
    sed -i '/^        #\[cfg(any(target_arch = "wasm32",target_os="none"))\]/c\        #[cfg(target_arch = "wasm32")]' verifier/src/verification/others.rs
    sed -i '/^        #\[cfg(target_arch = "wasm32")\]/i\        #[cfg(target_os="none")]\n        root_store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());' verifier/src/verification/others.rs
    grep -q 'TLS_SERVER_ROOTS' verifier/src/verification/others.rs
fi
# Enable ring's shipped, CPU-only ELF assembly for this freestanding target.
if [[ ! -d ring-fx ]]; then
    cp -r ~/.cargo/registry/src/*/ring-0.17.14 ring-fx
    sed -i '/^    "redox",/a\    "none",' ring-fx/build.rs
fi
if [[ -f full/Cargo.toml ]]; then
    if ! grep -q '^rustls-platform-verifier=' full/Cargo.toml; then
        printf '\n[patch.crates-io]\nrustls-platform-verifier={path="../verifier"}\n' >>full/Cargo.toml
    fi
    if ! grep -q '^ring={path=' full/Cargo.toml; then
        printf 'ring={path="../ring-fx"}\n' >>full/Cargo.toml
    fi
fi
