#!/bin/bash
set -Eeuo pipefail
umask 077
cd ~/fx-stage-v2
unit=ferrix-starling
drop=ferrix-starling.service.d/zzz-demand-v1.conf
trial=/run/systemd/system/$drop
final=/etc/systemd/system/$drop
log=/run/ferrix-starling/serial
sudo test ! -e "$trial"
sudo test ! -e "$final"
sudo test -f /etc/systemd/system/ferrix-starling.service.d/zz-cache-v2.conf
sudo systemctl show "$unit" -p ExecStart --value |grep -qF '/opt/ferrix-starling/cache2-launch.sh'
for service in "$unit" ferrix-edge starling-edge;do sudo systemctl is-active --quiet "$service";done
sudo install -d -m755 /run/systemd/system/ferrix-starling.service.d
rollback(){
    trap - ERR
    set +e
    echo 'Rolling back to the untouched cache-v2 disk'
    sudo systemctl stop "$unit"
    for f in "$trial" "$final";do
        if sudo test -f "$f";then sudo mv "$f" "$f.failed";fi
    done
    sudo systemctl daemon-reload
    sudo systemctl start "$unit"
    sudo systemctl start ferrix-edge starling-edge
    exit 1
}
trap rollback ERR
sudo systemctl stop starling-edge ferrix-edge
sudo systemctl stop "$unit"
test "$(systemctl show "$unit" -p MainPID --value)" = 0
sudo -u ferrixdemo python3 -I - <oracle-demand-copy.py
printf '%s\n' '[Service]' 'ExecStart=' 'ExecStart=/bin/bash /opt/ferrix-starling/demand-launch.sh' |sudo install -m644 /dev/stdin "$trial"
sudo systemctl daemon-reload
sudo systemctl start "$unit"
sudo grep -q 'DEMAND detached=11724' "$log"
sudo grep -q 'STARLING-LOGIN' "$log"
before=$(sudo awk -F= '/DEMAND reads=/{n=$2}END{print n+0}' "$log")
echo "Read count before voice $before"
sudo openssl x509 -in starling-public.pem -outform PEM | sudo -u ferrixdemo /opt/ferrix-demo/venv/bin/python -I -u -c "$(cat oracle-voice.py)"
python3 -I oracle-demand-web.py
after=$(sudo awk -F= '/DEMAND reads=/{n=$2}END{print n+0}' "$log")
echo "Read count after voice $after"
test "$after" -gt "$before"
test "$(sudo grep -Ec 'DEMAND refused|app stopped|disk +stopped|STARLING-PANIC|DEMAND-TEST' "$log" || true)" = 0
sudo systemctl is-active --quiet "$unit"
sudo install -m644 "$trial" "$final"
sudo mv "$trial" "$trial.passed"
sudo systemctl daemon-reload
sudo systemctl show "$unit" -p ExecStart --value |grep -qF '/opt/ferrix-starling/demand-launch.sh'
sudo systemctl start ferrix-edge starling-edge
trap - ERR
echo 'PASS Oracle demand paging'
