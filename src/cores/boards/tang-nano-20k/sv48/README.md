# Tang Nano 20K experimental RV64IMAC boot

This directory is an opt-in bench for one 27 MHz hart, Sv48, 8 MiB of
SDRAM and no F or D. It is outside the product profiles and certification
claim. Physical boot is unfinished. The open problem as of 2026-12-21
is a stage 9 bare-program timeout after the CPU quota check. Instrument
the individual bare cases before changing a workload or deadline.

## Separate worktree

The patch changes limits and policies throughout the checkout where it is
applied. Keep it out of the landing checkout. Use the Ferrix toolchain,
LLVM tools, GNU cpio, dtc and QEMU with RV64 IMAC support. From the
repository root, use a fresh path for both the worktree and target.

    bench=$PWD/src/cores/boards/tang-nano-20k/sv48
    git worktree add --detach ../nano-lab c65acf92f0dc54642c406064cd8129a57795c99e
    cd ../nano-lab
    git apply --check "$bench/nano-8.patch"
    git apply "$bench/nano-8.patch"
    export CARGO_TARGET_DIR="$PWD/target-nano"
    CARGO_PROFILE_RELEASE_OPT_LEVEL=z cargo xtask build --arch riscv64 --release --set personality=kernel --set linux_abi=on --set board_uart=none --set board_watchdog=none
    python3 "$bench/audit.py"
    mkdir -p build
    cd build
    bash "$bench/nano-replay.sh" 8
    bash "$bench/nano-replay.sh" 16
    bash "$bench/nano-replay.sh" board

The fixture pins the stripped ELF and relocation count. A change of build
inputs may require a new review of the ELF. Do not remove the checks.
The host applies relative relocations outside SDRAM. Each run creates a
fresh directory. The board command builds a packet without accessing USB.
QEMU has no SBI shutdown in this fixture. The harness requires the checked
stages 1-12 marker before termination and rejects a panic or unchecked boot.

## What changes in the patched tree

The Linux ABI probes run embedded programs. The archive carries the native
restricted-mode test. The negative FP probe requires an illegal instruction.
Multicore-only tests retain their existing applicability rules. The boot
checks remain enabled. This bench has no interactive shell or firmware entropy.

The allocator has a 256 KiB block ceiling and a 64-frame floor. The handle
limit is 512 and the crash queue has two slots. Large-object probes still
cross the allocator boundary. Only the initialized suffix of a new stack
is copied. RV64 uses a word-sized atomic task state to avoid subword LR/SC
retries. Scheduler slices have a 1 ms floor and timer arms a 2 ms floor.
Short wakeups can be delayed. Block scheduling holds a group for 16 ms.
Work counts and sample sizes differ from the product. The stale-arm test
uses 40 ms instead of 3 ms for the replacement. The 20-timer batch is
registered before a one-second countdown and must be armed before expiry.
The packet wait stays at 500 ms. The restricted-mode load probes an aligned
word in the protected code page so misalignment cannot mask a mapping fault.

## FPGA and serial

In a separate checkout of SpinalHDL/VexiiRiscv at 7ccd0f3c with SpinalHDL
d6adb711, apply rtl/sv48.patch with git apply, then run

    sbt -batch "runMain vexiiriscv.Generate --xlen 64 --with-rvm --with-rva --with-rvc --with-fetch-l1 --fetch-l1-sets 64 --fetch-l1-ways 2 --with-lsu-l1 --lsu-l1-sets 64 --lsu-l1-ways 2 --with-supervisor --rv64-mmu sv48 --with-rdtime"

Copy rtl to scratch space, put VexiiRiscv.v there, run python3 walker.py
to check non-leaf physical widths in the generated logic and build with
Gowin build.tcl there. Review timing including generic clock routing.
No external timing or hardware qualification is claimed.

Get product-owner clearance before hardware access. The loader is limited
to volatile SRAM programming on JTAG 385 with FTDI channels 385 and 386,
COM7 at 921600, SDRAM 0x80000000 through 0x807fffff, UART 0x10000000 and
timer compare 0x10000008. Use a trusted host. Copy the PowerShell files,
project.fs, project_tr_content.html, nano.packet and its .sha256 file to
one directory. Save the verified bitstream digest with
`(Get-FileHash project.fs).Hash | Set-Content -Encoding ascii project.fs.sha256`.
Use two PowerShell windows there. Supply the entire FTDI interface serial
ending in B from the COM7 instance ID.

    ./watch-uart.ps1
    ./load.ps1 -Serial <interface-serial>

The viewer follows the log without opening COM7. The loader checks the free
FTDI interfaces directly, avoids the hanging Gowin cable scan and opens
COM7 after programming. It never resets USB or writes flash.
