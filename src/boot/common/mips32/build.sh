#!/usr/bin/env bash
# build.sh mips32|mips64 BOARD: the kernel for one of the two MIPS ports, and the loader that carries it and BOARD's device tree
# (boards/BOARD.dts beside the port's loader). docs/mips32.md and docs/mips64.md say how to start the result.
#
# `cargo xtask` does not know these architectures, so this gives the build what xtask would: the build flags and their values.
# CHECKS=on builds the boot self-checks in. OUT names another output directory than target/mips. EARLY_UART=18003004: the
# physical address of a LiteX serial port for an exception before the device tree is read (MIPS32 only).
set -euo pipefail
usage() { sed -n '2,3s/^# //p' "$0"; exit 2; }
[ $# = 2 ] || usage
port=$1 board=$2
cd "$(dirname "$0")/../../../.."
case $port in
    mips32) target=mipsel-ferrix-none prefix=MIPS32 ;;
    mips64) target=mips64el-ferrix-none prefix=MIPS64 ;;
    *) usage ;;
esac
tree=src/boot/common/$port/boards/$board.dts
[ -f "$tree" ] || { echo "no $tree"; exit 2; }
out=$(realpath -m "${OUT:-target/mips}")/$port-$board
mkdir -p "$out"

# Rust has no built `core` for these targets and calls MIPS inline assembly unstable (docs/mips32.md).
export RUSTC_BOOTSTRAP=1
std=(-Z build-std=core,alloc,compiler_builtins -Z build-std-features=compiler-builtins-mem
    -Z json-target-spec --target "src/kernel/$target.json")
export FERRIX_BUILD_FLAGS="profile=none level=none personality=none fs=none mitigations=on partition_speculation=not_applicable ipc_fastpath=off restricted_fastpath=not_applicable kernel_memory=heap schedule=fair checks=${CHECKS:-off} program_barrier=switch ssbd=always fault_ahead=not_applicable restricted_window=not_applicable smt=stibp runtime_trades=none linux_abi=off runtime_settings=live board_glue=off frame=default board_watchdog=none board_uart=none dma_queues=off"
export FERRIX_FLAG_VALUES="profile=desktop,fast,max,present,none level=none,present,sc2,sc4 personality=user,kernel,none fs=server,kernel,none,lift mitigations=on,off partition_speculation=exit,partition,not_applicable ipc_fastpath=off,on restricted_fastpath=off,on,not_applicable kernel_memory=retyped,heap schedule=windows,edf,fair checks=on,off program_barrier=switch,session ssbd=always,on_request fault_ahead=off,on,not_applicable restricted_window=off,on,not_applicable smt=off,stibp runtime_trades=none,game_mode linux_abi=on,off runtime_settings=fixed,live board_glue=on,off frame=default,staggered board_watchdog=gs201,none board_uart=stm32,none dma_queues=off,kernel"
flags=
for flag in personality=none linux_abi=off board_glue=off board_watchdog=none board_uart=none dma_queues=off; do
    flags+="\"--cfg\",\"ferrix_${flag%%=*}=\\\"${flag#*=}\\\"\","
done
cargo build --release -p ferrix-kernel --config "target.$target.rustflags=[$flags]" "${std[@]}"

tools=$(dirname "$(find "$(rustc --print sysroot)" -name llvm-objcopy | head -n 1)")
[ -x "$tools/llvm-objcopy" ] || { echo "llvm-objcopy: rustup component add llvm-tools"; exit 1; }
built=${CARGO_TARGET_DIR:-target}/$target/release
"$tools/llvm-objcopy" --strip-all "$built/ferrix-kernel" "$out/kernel.elf"
dtc -q -I dts -O dtb -o "$out/board.dtb" "$tree"
export "FERRIX_${prefix}_KERNEL=$out/kernel.elf" "FERRIX_${prefix}_DTB=$out/board.dtb"
if [ -n "${EARLY_UART:-}" ]; then export MIPS32_EARLY_UART=$EARLY_UART; fi
cargo build --release -p "ferrix-boot-$port" "${std[@]}"
cp "$built/ferrix-boot-$port" "$out/ferrix.elf"
"$tools/llvm-objcopy" -O binary "$out/ferrix.elf" "$out/ferrix.bin"
ls -l "$out"
