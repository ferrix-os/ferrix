#!/bin/bash
# Build with only the Oracle test certificate. The placeholder is replaced
# on the target, before first boot. Do not copy any host keys to the lab.
set -euo pipefail
umask 077
cd "$W"
mkdir -p oracle/private
ln -sfn ../relay/tree oracle/tree
ln -sfn ../relay/site oracle/site
ln -sfn ../relay/target oracle/target
cp oracle-public.pem oracle/private/chain.pem
cd oracle
openssl x509 -in private/chain.pem -checkend 3600 -noout
openssl x509 -in private/chain.pem -pubkey -noout | openssl pkey -pubin -outform DER > private/spki.der
printf ferrix-oci-metrics-placeholder | openssl dgst -sha256 -binary >private/metrics
sed 's/--bin web --bin signer/--bin web --bin signer --bin native-app/; /if ! openssl/,/^fi$/d' ../build-web.sh >build.sh
bash build.sh >build.log 2>&1 || { tail -12 build.log; exit 1; }
cd "$W"
sed 's/combined-test/oracle-test/g' server-pack.sh >oracle/pack.sh
bash oracle/pack.sh
cd volume/fx/build/x86_64/oracle-test
qemu-img convert -f qcow2 -O raw ferrix-bios-linuxless-web.qcow2 "$W/oracle/check.raw"
python3 - <<'PY'
from pathlib import Path
import os
w=Path(os.environ['W'])
p=(w/'oracle/check.raw').read_bytes()
assert p.count((w/'oracle/private/metrics').read_bytes())==1
assert (w/'relay/private/metrics').read_bytes() not in p
assert b'TEST-EXIT' not in p
for f in ('KERNEL.ELF','native/native-app','native/starling-counter','native/starling-blk','native/net'):
    assert Path(f).read_bytes()==(Path('../combined-test')/f).read_bytes(), f
PY
cp ferrix-bios-linuxless-web.qcow2 "$W/oracle-base.qcow2"
sha256sum "$W/oracle-base.qcow2" "$W/oracle/check.raw"
