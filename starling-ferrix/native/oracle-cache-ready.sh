#!/bin/bash
set -euo pipefail
bash /opt/ferrix-starling/ready.sh
for i in {1..210}; do
    if grep -q 'STARLING-LOGIN' /run/ferrix-starling/serial; then
        if python3 -I - <<'PY'
import socket
with socket.socket(socket.AF_INET,socket.SOCK_DGRAM) as s:
    s.settimeout(4)
    s.connect(('127.0.0.1',64738))
    s.send(b'\x01\x08\x2a')
    if s.recv(1024)!=b'\x01\x08\x2a': raise SystemExit(1)
PY
        then exit 0; fi
    fi
    if grep -Eq 'STARLING-STOPPED|STARLING-PANIC|app stopped|disk +stopped' /run/ferrix-starling/serial; then exit 1;fi
    sleep 1
done
exit 1
