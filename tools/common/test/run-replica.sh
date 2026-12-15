#!/usr/bin/env bash
# From the Ferrix tree. Use a Python with cryptography.hazmat.primitives.hpke.
set -euo pipefail
umask 077
out=${1:?pass an unused directory for local results}
mkdir -m 700 "$out"
out=$(realpath "$out")
lab=$(mktemp -d)
cleanup() {
  if [[ -n ${vm:-} ]]; then
    kill "$vm" 2>/dev/null || true
    wait "$vm" || true
  fi
  # Generated lab inputs only.
  rm -rf -- "$lab"
}
trap cleanup EXIT
py=${PYTHON:-python3}
"$py" -c 'from cryptography.hazmat.primitives import hpke'
ldir="$lab/config/live/live.ferrix-os.org"
mkdir -p "$ldir"
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:secp384r1 -noenc \
  -subj '/CN=live.ferrix-os.org' -addext 'subjectAltName=DNS:live.ferrix-os.org' \
  -days 1 -keyout "$ldir/privkey.pem" -out "$ldir/cert.pem"
openssl x509 -in "$ldir/cert.pem" -pubkey -noout | openssl pkey -pubin -outform DER -out "$lab/spki.der"
for purpose in metrics boot activate acme; do
    openssl rand -out "$lab/$purpose.key" 32
done
export FERRGATE_BOOT_KEY="$lab/boot.key" FERRGATE_ACTIVATE_KEY="$lab/activate.key"
export FERRGATE_ACME_KEY="$lab/acme.key"
"$py" -c 'import secrets; print(secrets.token_urlsafe(32), end="")' > "$lab/account.txt"
export FERRGATE_CHAIN="$ldir/cert.pem" FERRGATE_SPKI="$lab/spki.der"
export FERRGATE_METRICS_KEY="$lab/metrics.key" FERRGATE_ACME_ACCOUNT="$lab/account.txt"
export FERRGATE_SITE="$lab/pages" FERRGATE_CIDR=142.93.111.12/20 FERRGATE_GATEWAY=142.93.96.1
sh docs/website/build.sh "$FERRGATE_SITE"
mode=--linuxless-web
image=build/x86_64/bios-linuxless-web/ferrix-bios-linuxless-web.qcow2
nic=virtio-net-pci,netdev=e0,addr=03.0
expect_irq=yes
case "${2:-}" in
    --poll)
        mode=--linuxless-web-poll
        image=build/x86_64/bios-poll-linuxless-web/ferrix-bios-linuxless-web-poll.qcow2
        expect_irq=no ;;
    --no-vectors)
        nic+=,vectors=0
        expect_irq=no ;;
    --msix)
        mode=--linuxless-web-msix
        image=build/x86_64/bios-msix-linuxless-web/ferrix-bios-linuxless-web-msix.qcow2 ;;
    "") ;;
    *) echo "expected an output directory and optional --msix, --poll or --no-vectors" >&2; exit 2 ;;
esac
bash tools/common/test/bios.sh "$mode" >"$out/build.log" 2>&1 || { tail -25 "$out/build.log"; exit 1; }
sha256sum "$image" > "$out/image.sha256"
# No bridge, outbound access or non-loopback listener.
qemu-system-x86_64 -machine pc-i440fx-6.1 -accel kvm -cpu host -smp 1 -m 512 \
  -vga std -display none -nic none -serial file:"$out/boot.log" -no-reboot \
  -drive file="$image",if=none,id=os,format=qcow2,snapshot=on \
  -device virtio-blk-pci,drive=os,bootindex=1,addr=06.0 \
  -netdev user,id=e0,restrict=on,net=142.93.96.0/20,host=142.93.96.1,hostfwd=tcp:127.0.0.1:18088-142.93.111.12:80,hostfwd=tcp:127.0.0.1:18453-142.93.111.12:443 \
  -device "$nic" -netdev user,id=e1,restrict=on \
  -device virtio-net-pci,netdev=e1,addr=04.0 >"$out/qemu.log" 2>&1 &
vm=$!
cp docs/website/edge/unlock.py "$lab/"
for ((i=0;i<60;i++)); do
  sleep .5
  kill -0 "$vm" || { cat "$out/qemu.log"; exit 1; }
  fp=$(sed -n 's/.*TLS key fingerprint \([0-9a-f]*\).*/\1/p' "$out/boot.log" | tail -1)
  [[ ${#fp} == 32 ]] && break
done
[[ ${#fp} == 32 ]]
"$py" "$lab/unlock.py" --local --fingerprint "$fp"
sleep 2
# Require ALPN and connection reuse. --http2 alone allows HTTP/1 fallback.
host=live.ferrix-os.org
curl -q -fsS --noproxy '*' --http2 --max-time 8 --cacert "$ldir/cert.pem" \
  --resolve "$host:18453:127.0.0.1" -H "Host: $host" \
  -w '%{http_version} %{http_code} %{num_connects}\n' \
  -o /dev/null "https://$host:18453/health.txt" \
  -o /dev/null "https://$host:18453/metrics.json" >"$out/http2.log"
printf '2 200 1\n2 200 0\n' | diff -u - "$out/http2.log"
"$py" tools/common/test/measure-replica.py "$ldir/cert.pem" "$out/results.json" | tee "$out/benchmark.log"

if [[ $expect_irq == yes ]]; then
    grep -Fq 'first MSI-X port wake' "$out/boot.log" || { echo 'No IRQ observed' >&2; exit 1; }
else
    grep -Fq 'VirtIO network, polling' "$out/boot.log" || { echo 'Polling not observed' >&2; exit 1; }
fi
"$py" - "$out/results.json" <<'PY'
import json, sys
with open(sys.argv[1]) as results:
    report = json.load(results)
for phase in ('baseline', 'demand', 'normal'):
    rows = report[phase]['rows']
    if not rows or not all(row['correct'] for row in rows):
        sys.exit(f'Unexpected HTTP outcome in {phase}')
if report['recovery']['confirmedBySeconds'] is None:
    sys.exit('Recovery missed')
PY
