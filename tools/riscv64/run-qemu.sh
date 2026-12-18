#!/bin/bash
# run.sh [seconds] -- boot ${RV_DIR:-/tmp/rv}/esp under EDK2 on QEMU virt; serial to serial.log
cd ${RV_DIR:-/tmp/rv}; cp /usr/share/qemu-efi-riscv64/RISCV_VIRT_VARS.fd vars.fd
timeout ${1:-40} qemu-system-riscv64 -M virt,acpi=off,pflash0=pf0,pflash1=pf1 -cpu rv64 -smp ${SMP:-1} -m ${MEM:-1G} -nographic \
 -blockdev node-name=pf0,driver=file,read-only=on,filename=/usr/share/qemu-efi-riscv64/RISCV_VIRT_CODE.fd \
 -blockdev node-name=pf1,driver=file,filename=vars.fd \
 -drive file=fat:rw:${RV_DIR:-/tmp/rv}/esp,format=raw,if=virtio -serial mon:stdio -monitor none $QEMU_EXTRA > serial.log 2>&1
echo "qemu-exit=$?"
tr -d '\r' < serial.log | sed 's/\x1b\[[0-9;?=]*[a-zA-Z]//g' | strings | sed -n '/Ferrix loader/,$p'
