#!/bin/bash
set -euo pipefail
umask 077
cd ~/fx-stage-v2
echo 'a37780f0e0f4580b46d3e5d39d1175ebd564619bf5ae487fb90b9682245ec865  oracle-cache-v1.qcow2'|sha256sum -c -
target=/var/lib/ferrix-starling/cache-v2.raw
conf=/etc/systemd/system/ferrix-starling.service.d/zz-cache-v2.conf
sudo test ! -e "$target"
sudo test ! -e "$conf"
test ! -e boot-cache-v2.raw
qemu-img convert -f qcow2 -O raw oracle-cache-v1.qcow2 boot-cache-v2.raw
echo '6cb7fd1214b633796a3c64e12455f599ee27cc640aad0ce0213782980a138ea3  boot-cache-v2.raw'|sha256sum -c -
sudo install -m600 -o ferrixdemo -g ferrixdemo boot-cache-v2.raw "$target"
sudo sed 's@/metrics-v1.raw@/cache-v2.raw@' /opt/ferrix-starling/metrics-launch.sh |sudo install -m640 -o root -g ferrixdemo /dev/stdin /opt/ferrix-starling/cache2-launch.sh
sudo grep -qF "$target" /opt/ferrix-starling/cache2-launch.sh
sudo restorecon "$target" /opt/ferrix-starling/cache2-launch.sh
sudo install -m640 -o root -g ferrixdemo oracle-cache-ready.sh /opt/ferrix-starling/cache-ready.sh
sudo restorecon /opt/ferrix-starling/cache-ready.sh
sudo systemctl show ferrix-starling -p ExecStart --value |grep -qF '/opt/ferrix-starling/metrics-launch.sh'
rollback(){
    if sudo test -f "$conf"; then sudo mv "$conf" "$conf.failed";fi
    sudo systemctl daemon-reload
    sudo systemctl restart --no-block ferrix-starling
}
trap rollback ERR
sudo systemctl stop ferrix-starling
test "$(systemctl show ferrix-starling -p MainPID --value)" = 0
sudo -u ferrixdemo python3 -I - <oracle-cache2-copy.py
printf '%s\n' '[Service]' 'ExecStart=' 'ExecStart=/bin/bash /opt/ferrix-starling/cache2-launch.sh' 'ExecStartPost=' 'ExecStartPost=/bin/bash /opt/ferrix-starling/cache-ready.sh'|sudo install -m644 /dev/stdin "$conf"
sudo systemctl daemon-reload
sudo systemctl start ferrix-starling
sudo grep -q 'IMG-CACHE ready' /run/ferrix-starling/serial
sudo grep -q 'STARLING-LOGIN' /run/ferrix-starling/serial
trap - ERR
systemctl is-active ferrix-starling
