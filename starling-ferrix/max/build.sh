#!/bin/bash
set -euo pipefail
test "$1" = x86_64
out=$2
: "${STARLING_ELF:?set STARLING_ELF to the static musl executable}"
busybox=${STARLING_BUSYBOX:-"$HOME/.local/share/ferrix/busybox/x86_64/bin/busybox.static"}
for file in "$STARLING_ELF" "$busybox"; do
    test -x "$file"
    headers=$(LC_ALL=C readelf -h -l "$file")
    grep -q 'Advanced Micro Devices X86-64' <<<"$headers"
    if grep -q INTERP <<<"$headers"; then
        echo "Expected a static executable: $file" >&2
        exit 1
    fi
done
install -m 755 "$STARLING_ELF" "$out/starling"
install -m 755 "$busybox" "$out/busybox"
