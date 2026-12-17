#!/bin/sh
set -eu
mkdir -p build
verilator --cc --exe --build -j 4 -Wno-fatal --public-flat-rw --top-module top --Mdir build/schedobj ../../riscv64/cpu.v sdram.v front.v top.v "$PWD/tests/sim.cpp"
run=build/schedobj/Vtop
$run corrupt rejected
$run badsize rejected
$run badcrc rejected
if [ "${1:-}" = early ]; then exec "$run" earlyboot verified; fi
$run ok 'Ferrix RV64 stage 8: FERRIX-BOOT-OK stages 1-8' & a=$!
$run padding 'boot failed initrd padding' & l=$!
$run short rejected & t=$!
$run digest 'boot failed initrd digest' & h=$!
$run badelf 'boot failed user ELF' & z=$!
$run nx 'boot failed user origin' & x=$!
$run nofault 'boot failed user syscall' & y=$!
$run drop 'boot failed SMP' & b=$!
$run stale 'boot failed SMP' & c=$!
$run early 'boot failed SMP' & d=$!
$run duplicate 'boot failed task context' & j1=$!
$run restore 'boot failed task context' & j2=$!
$run wake 'boot failed task context' & j3=$!
$run timer 'boot failed task context' & j4=$!
fail=0
for job in "$a" "$b" "$c" "$d" "$x" "$y" "$z" "$l" "$t" "$h" "$j1" "$j2" "$j3" "$j4"; do wait "$job" || fail=1; done
echo "simulation failures flag $fail"
exit "$fail"
