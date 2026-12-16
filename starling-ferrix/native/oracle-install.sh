set -eu
cd ~/fx-stage-v2
d=/opt/ferrix-starling
test ! -e "$d"
sudo install -d -m750 -o root -g ferrixdemo "$d" "$d/config/live/live.ferrix-os.org"
sudo install -m640 -o root -g ferrixdemo cert.pem privkey.pem "$d/config/live/live.ferrix-os.org/"
sudo install -m640 -o root -g ferrixdemo metrics.key oracle-launch.sh "$d/"
sudo install -d -m700 -o ferrixdemo -g ferrixdemo /var/lib/ferrix-starling
sudo install -m600 -o ferrixdemo -g ferrixdemo test.raw /var/lib/ferrix-starling/test.raw
sudo sed 's/39088/39089/g' /opt/ferrix-demo/unlock.py |sudo install -m640 -o root -g ferrixdemo /dev/stdin "$d/unlock.py"
sudo sed 's/39088/39089/g;s/39453/39454/g;s/ferrix-demo/ferrix-starling/g;s|^venv/|/opt/ferrix-demo/venv/|' /opt/ferrix-demo/ready.sh |sudo install -m640 -o root -g ferrixdemo /dev/stdin "$d/ready.sh"
sudo sed 's/ferrix-demo/ferrix-starling/g;s/launch.sh/oracle-launch.sh/;s/Restart=always/Restart=no/;s/Ferrix and Ferrgate private demo/Private Ferrix Starling test/; /ProtectSystem=strict/a ReadWritePaths=/var/lib/ferrix-starling\nMemoryMax=260M\nMemorySwapMax=64M\nIPAddressDeny=any\nIPAddressAllow=localhost' /etc/systemd/system/ferrix-demo.service |sudo install -m644 /dev/stdin /etc/systemd/system/ferrix-starling.service
sudo restorecon -R "$d" /var/lib/ferrix-starling /etc/systemd/system/ferrix-starling.service
sudo systemctl daemon-reload
sudo systemctl start --no-block ferrix-starling
sleep 4
systemctl show ferrix-starling -p SubState -p MemoryCurrent
sudo tail -6 /run/ferrix-starling/serial|cut -c1-130
