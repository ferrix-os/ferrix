#!/bin/bash
set -euo pipefail
cd "$W"
umask 077
mkdir -p relay
if [[ ! -d relay/tree ]];then
    cp -a tree site relay/
fi
python3 server-relay.py
python3 dashboard-metrics.py
cd relay
sed 's/--bin web --bin signer/--bin web --bin signer --bin native-app/' "$W/build-web.sh" >build-relay.sh
bash build-relay.sh >web.log 2>&1 || { tail -28 web.log; exit 1; }
cp "$W/private/unlock.py" private/
mkdir -p private/config/live/live.ferrix-os.org
ln -sfn ../../../key private/config/live/live.ferrix-os.org/privkey.pem
ln -sfn ../../../chain.pem private/config/live/live.ferrix-os.org/cert.pem
ln -sfn metrics private/metrics.key
tail -3 web.log
