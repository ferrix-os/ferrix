#!/bin/bash
set -eu
cd ~/fx-stage-v2
sudo install -o root -g ferrixdemo -m640 oracle-ready.sh /opt/ferrix-starling/oracle-ready.sh
sudo install -d -m755 /etc/systemd/system/ferrix-starling.service.d
printf '%s\n' '[Service]' 'ExecStartPost=' 'ExecStartPost=/bin/bash /opt/ferrix-starling/oracle-ready.sh' 'TimeoutStartSec=360' 'Restart=on-failure' 'RestartSec=30' |sudo install -m644 /dev/stdin /etc/systemd/system/ferrix-starling.service.d/health.conf
sudo systemctl daemon-reload
sudo systemctl restart --no-block ferrix-starling
systemctl show ferrix-starling -p SubState -p Restart
