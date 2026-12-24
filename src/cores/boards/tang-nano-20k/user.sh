#!/bin/sh
set -eu
mkdir -p build
for name in user parent child; do
  riscv64-linux-gnu-as -march=rv64i -mabi=lp64 "tests/$name.S" -o "build/$name.o"
  riscv64-linux-gnu-ld -melf64lriscv -s -T tests/user.ld --no-relax -z max-page-size=4096 "build/$name.o" -o "build/$name.elf"
done
