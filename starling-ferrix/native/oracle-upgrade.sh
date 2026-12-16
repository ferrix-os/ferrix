#!/bin/bash
set -euo pipefail
umask 077
cd ~/fx-stage-v2
echo 'b87e0a215be06ed218a0d5d4c59e1e803790c3bf1c07a8fadd56071a80de51fa  oracle-metrics-b87e0a21.qcow2'|sha256sum -c -
target=/var/lib/ferrix-starling/metrics-v1.raw
conf=/etc/systemd/system/ferrix-starling.service.d/metrics-v1.conf
sudo test ! -e "$target"
sudo test ! -e "$conf"
test ! -e boot-metrics-v1.raw
qemu-img convert -f qcow2 -O raw oracle-metrics-b87e0a21.qcow2 boot-metrics-v1.raw
echo '1af03691abdcdd81c45b8b2e7c53fcccf1d25298c38a87d62c2367407aef26a9  boot-metrics-v1.raw'|sha256sum -c -
sudo install -m600 -o ferrixdemo -g ferrixdemo boot-metrics-v1.raw "$target"
sudo sed 's@/test.raw@/metrics-v1.raw@' /opt/ferrix-starling/oracle-launch.sh |sudo install -m640 -o root -g ferrixdemo /dev/stdin /opt/ferrix-starling/metrics-launch.sh
sudo grep -qF "$target" /opt/ferrix-starling/metrics-launch.sh
sudo restorecon "$target" /opt/ferrix-starling/metrics-launch.sh
sudo systemctl is-active --quiet ferrix-starling
rollback(){
    if sudo test -f "$conf"; then sudo mv "$conf" "$conf.failed";fi
    sudo systemctl daemon-reload
    sudo systemctl restart --no-block ferrix-starling
}
trap rollback ERR
sudo systemctl stop ferrix-starling
sudo -u ferrixdemo python3 -I - <oracle-upgrade.py
printf '%s\n' '[Service]' 'ExecStart=' 'ExecStart=/bin/bash /opt/ferrix-starling/metrics-launch.sh'|sudo install -m644 /dev/stdin "$conf"
sudo systemctl daemon-reload
sudo systemctl start ferrix-starling
trap - ERR
systemctl is-active ferrix-starling
