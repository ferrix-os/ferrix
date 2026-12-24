#!/bin/sh
set -eu
mkdir -p build
ivl=build/tools/usr/lib/x86_64-linux-gnu/ivl
for tb in arbiter_tb cache_tb rx_tb; do
    iverilog -B "$ivl" -g2012 -s "$tb" -o "build/$tb" ../../riscv64/cpu.v sdram.v front.v top.v "tests/$tb.v"
    vvp -M "$ivl" "build/$tb"
done
