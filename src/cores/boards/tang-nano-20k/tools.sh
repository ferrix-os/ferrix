#!/bin/sh
set -eu
mkdir -p build/tools
cd build
if ! test -x tools/usr/bin/riscv64-linux-gnu-as || ! test -x tools/usr/bin/iverilog || ! test -x tools/usr/bin/verilator; then
    apt-get download binutils-riscv64-linux-gnu iverilog verilator
    for p in binutils-riscv64-linux-gnu_*.deb iverilog_*.deb verilator_*.deb; do
        dpkg-deb -x "$p" tools
    done
fi
