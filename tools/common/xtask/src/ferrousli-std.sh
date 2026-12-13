# xtask Build::guest, Linux x86-64 and AArch64. Keep cargo's musl ABI target, not its libc.
set -euo pipefail
root=$PWD
while [[ ! -f "$root/components.toml" ]]; do
    [[ "$root" != / ]] || exit 1
    root=$(dirname "$root")
done
src="$root/src/user/system/linux/ferrousli"
target=$1-unknown-linux-musl
shift
tools="$(rustc --print target-libdir)/../bin"
nm=nm
objcopy=objcopy
if [[ -x "$tools/llvm-nm" && -x "$tools/llvm-objcopy" ]]; then
    nm="$tools/llvm-nm"
    objcopy="$tools/llvm-objcopy"
elif [[ "$target" == aarch64-* && "$(uname -m)" != aarch64 ]]; then
    nm=aarch64-linux-gnu-nm
    objcopy=aarch64-linux-gnu-objcopy
elif [[ "$target" == x86_64-* && "$(uname -m)" != x86_64 ]]; then
    nm=x86_64-linux-gnu-nm
    objcopy=x86_64-linux-gnu-objcopy
fi
base=$(realpath -m "$CARGO_TARGET_DIR/../ferrousli-std")
unset RUSTFLAGS CARGO_ENCODED_RUSTFLAGS
cargo build --manifest-path "$src/Cargo.toml" --lib --locked --release --target-dir "$base" --target "$target"
lib="$base/$target/release/libferrousli.a"
unwind="$(rustc --target "$target" --print target-libdir)/self-contained/libunwind.a"
# A change to either archive or the start object must force cargo to relink.
key=$(sha256sum "$lib" "$unwind" "$src/crt/crt1.rs" | sha256sum | cut -d' ' -f1)
out="$base/link-$key"
if [[ ! -d "$out" ]]; then
    work=$(mktemp -d "$base/prepare.XXXXXXXX")
    trap 'rm -rf -- "$work"' EXIT
    rustc --target "$target" --edition=2024 --crate-type=lib --crate-name=crt1 -Cpanic=abort \
        "$src/crt/crt1.rs" --emit="obj=$work/crt1.o"
    # Ferrousli defines a panic handler for C programs. Only that definition
    # yields to std's strong handler. Never permit general duplicate symbols.
    symbol=$("$nm" -g --defined-only "$lib" | awk '/rust_begin_unwind$/ { print $NF }')
    [[ "$symbol" =~ ^[a-zA-Z0-9_]+rust_begin_unwind$ ]]
    "$objcopy" --weaken-symbol="$symbol" "$lib" "$work/libferrousli.a"
    cp "$unwind" "$work/libunwind.a"
    for name in c m rt pthread dl util gcc_s; do
        printf '!<arch>\n' > "$work/lib$name.a"
    done
    mv -T "$work" "$out" || [[ -d "$out" ]]
fi
flags=(-C link-self-contained=no -C target-feature=+crt-static -C relocation-model=static
       -C linker=rust-lld -C linker-flavor=ld.lld -L "native=$out"
       -C "link-arg=$out/crt1.o" -C "link-arg=$out/libferrousli.a")
printf -v CARGO_ENCODED_RUSTFLAGS '%s\x1f' "${flags[@]}"
export CARGO_ENCODED_RUSTFLAGS=${CARGO_ENCODED_RUSTFLAGS%$'\x1f'}
exec cargo "$@"
