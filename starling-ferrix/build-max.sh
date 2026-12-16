#!/bin/bash
# Run from a Linux build host. The server and Ferrix remain separate workspaces.
set -euo pipefail
umask 077
: "${STARLING_SOURCE:?path to the Starling workspace}"
: "${FX:?path to the Ferrix checkout}"
here=$(cd "$(dirname "$0")" && pwd)
app="$FX/src/user/apps/starling"
target=x86_64-unknown-linux-musl
if [[ -d "$app" ]]; then
    for file in app.toml init.sh build.sh; do
        cmp "$here/max/$file" "$app/$file" || {
            echo "Existing app differs. Check $app/$file before updating." >&2
            exit 1
        }
    done
else
    mkdir "$app"
    cp "$here"/max/{app.toml,init.sh,build.sh} "$app/"
fi
work=${STARLING_TARGET:-"$STARLING_SOURCE/target-max"}
mkdir -p "$work"
work=$(realpath "$work")
(
    cd "$STARLING_SOURCE"
    export CARGO_PROFILE_RELEASE_OPT_LEVEL=s CARGO_PROFILE_RELEASE_LTO=false
    export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 CARGO_PROFILE_RELEASE_DEBUG=0
    export CARGO_PROFILE_RELEASE_STRIP=symbols
    export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_RUSTFLAGS='-C relocation-model=static -C target-feature=+crt-static'
    cargo build --locked --release --target "$target" --target-dir "$work" -p starling --bin starling
)
export STARLING_ELF="$work/$target/release/starling"
cd "$FX"
cargo xtask build-apps --arch x86_64 --app starling
cargo xtask build --arch x86_64 --kernel-profile max --memory 2048 --app starling --init-path /bin/starling-init
