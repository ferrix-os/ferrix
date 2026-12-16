#!/bin/bash
set -euo pipefail
nic=user,id=e0,ipv6=off,restrict=off,net=192.0.2.0/24,host=192.0.2.1
for rule in tcp:39089:80 tcp:39454:443 udp:39454:443 tcp:64738:64738 udp:64738:64738 tcp:64740:64740; do
    IFS=: read -r proto port dest <<< "$rule"
    nic+=",hostfwd=$proto:127.0.0.1:$port-192.0.2.2:$dest"
done
exec /usr/libexec/qemu-kvm -machine pc,accel=kvm,kernel-irqchip=split -cpu host -smp 1 -m 512 -vga std -display none -monitor none -nic none -serial file:/run/ferrix-starling/serial -no-reboot \
 -drive file=/var/lib/ferrix-starling/test.raw,if=none,id=os,format=raw -device virtio-blk-pci,drive=os,bootindex=1,addr=06.0 \
 -netdev "$nic" -device virtio-net-pci,netdev=e0,addr=03.0
