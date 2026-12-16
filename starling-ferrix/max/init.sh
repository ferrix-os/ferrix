#!/bin/busybox sh
set -eu
umask 077
export PATH=/bin HOME=/tmp/starling RUST_BACKTRACE=0
echo STARLING-MAX-INIT
/bin/busybox mkdir -p "$HOME"
cd "$HOME"
/bin/busybox ip link set lo up
/bin/busybox ip link set eth0 up
/bin/busybox ip addr add 10.0.2.15/24 dev eth0
/bin/busybox ip route add default via 10.0.2.2
# The xtask gateway learns the guest MAC from outbound traffic. A static
# configuration skips DHCP, so announce the interface before host forwarding.
/bin/busybox ping -c 1 -W 2 10.0.2.2
echo STARLING-MAX-NET
/bin/starling --version
echo STARLING-MAX-START
exec /bin/starling --all-in-one
