#!/usr/bin/env bash
# Requires swtpm and tpm2-tools. Never addresses the host TPM.
set -euo pipefail
umask 077
here=$(dirname "$(realpath "$0")")
scratch=$(mktemp -d)
cd "$scratch"
export TPM2TOOLS_TCTI="swtpm:path=$scratch/io"
swtpm socket --tpm2 --tpmstate dir="$scratch" --ctrl type=unixio,path="$scratch/io.ctrl" \
    --server type=unixio,path="$scratch/io" --flags not-need-init,startup-clear 2>sim.log &
daemon=$!
trap 'kill "$daemon" 2>/dev/null || true; wait "$daemon" || true; rm -rf "$scratch"' EXIT
for n in {1..50}; do test -S "$scratch/io" && break; sleep .05; done
tpm2_createprimary -C o -G rsa2048:rsassa-sha256:null -g sha256 \
    -a 'fixedtpm|fixedparent|sensitivedataorigin|userwithauth|restricted|sign' -c ak.ctx >primary.log
tpm2_readpublic -c ak.ctx -f pem -o ak.pem >pub.log
tpm2_flushcontext -t
printf 'software TPM test only' > manifest
python3 - <<'PY'
import hashlib, json,subprocess
from pathlib import Path
h=lambda b:hashlib.sha256(b).hexdigest()
p={'ak_sha256':h(Path('ak.pem').read_bytes()),'manifest_sha256':h(Path('manifest').read_bytes()),'sha256':{}}
for i in [4,7,9]:
    digest=h(f'test measurement {i}'.encode())
    subprocess.run(['tpm2_pcrextend',f'{i}:sha256={digest}'],check=True)
    p['sha256'][str(i)]=h(bytes(32)+bytes.fromhex(digest))
Path('policy').write_text(json.dumps(p))
PY
challenge(){ python3 "$here/quote.py" manifest state challenge; }
quote(){ tpm2_flushcontext -t; tpm2_quote -c ak.ctx -l sha256:4,7,9 -q "$1" -m quote.bin -s signature -g sha256 >/dev/null; }
verify(){ python3 "$here/quote.py" manifest state verify --ak ak.pem --policy policy --quote quote.bin --signature signature; }
refuse(){ if verify >/dev/null 2>&1; then echo "Unexpected acceptance" >&2; exit 1; fi; }
quote "$(challenge)"
verify
refuse
challenge >/dev/null
refuse
quote "$(challenge)"
printf x > signature
refuse
tpm2_pcrextend "9:sha256=$(openssl rand -hex 32)"
quote "$(challenge)"
refuse
echo "PASS software quote, replay, stale nonce, bad signature, changed PCR"
