# Demand paging for Starling on Ferrix

Private x86_64 KVM study, 2026-12-16. No Starling code changes. Oracle switched from the sealed-image kernel to the measured demand-paging
kernel on 2026-12-16. See [measurements](demand-verified.txt).

## Paired observations

Free guest memory and Starling RSS in KiB are medians of five idle samples
after the workload. Readiness is seconds from QEMU launch to observed login
readiness, including the test harness's TLS setup and web checks.

| Disk state | Free sealed | Free paged | Net MiB saved | RSS sealed | RSS paged | Ready sealed | Ready paged |
|---|---:|---:|---:|---:|---:|---:|---:|
| Fresh | 431244 | 458748 | 26.86 | 70548 | 42628 | 7.895 | 9.392 |
| Persisted | 432680 | 460868 | 27.53 | 69232 | 40572 | 7.291 | 8.040 |

Mean gain was 27.19 MiB of free physical memory inside the same 512 MiB guest.
Managed RAM was 515120 KiB sealed and 515104 KiB paged. Both configurations
had one CPU, one NIC, Linux ABI disabled, the same native binaries and the same
read-only medium attached. Each used a fresh lab data volume followed by a
second boot on that volume. Work included login, chat, voice, administration,
plugins, Live Doc, HTTP/2 and HTTP/3. Two runs do not establish a latency
distribution, peak savings or host RAM use.

## Mechanism and limits

The private build overlays the sealed-image study in an isolated kernel tree.
The loader initially stages and seals the entire ELF. Before mapping it, the
kernel hashes and releases 11724 full R/RX pages. Writable data, partial pages
and headers stay resident. The dedicated QEMU primary master is a read-only
ATAPI image of the same ELF, padded to 4096 bytes on a disk-backed filesystem.
The initial word-at-a-time transfer missed the 72-second readiness bound.
Bulk PIO passed without changing that bound.

On first access Ferrix checks the mapping and reads two optical sectors
into a fresh frame charged to the image owner. It checks the SHA-256 digest
for that page index before publishing the frame. The final observed counts
were 4577 and 4385 fills. Frames remain cached. More code paths can grow
the resident set. Initial sealing still incurs the full staging cost.

The negative controls verified a clean login and rejection of the wrong serial,
truncated medium, modified first code page and reordered pages through the
stop marker. A separate forced web exit boot restarted Starling and reached
login twice. The injected exit kernel must stay out of deployment.

## Oracle deployment on 2026-12-16

The internal review covered this single demo. It does not establish a general
release or certification. The full repository landing gates remain separate.
The measured kernel SHA-256 starts with 2d5d7dbb. The custom boot image SHA-256
is 12642562b39573f2f47b177ddc9b95e948d3677d13b5a98f996382db7cbbd0bf.

A separate injection kernel passed contention, simulated loss after supply,
bounded busy-status timeout and subsequent offline rejection. To repeat, run
`bash demand-proof.sh` after the normal build. Never deploy the proof image.

The Oracle VM kept its existing E2.1.Micro shape and disk allocation. The
48,091,136-byte medium is a read-only file in /opt/ferrix-starling. The
deployment verified the copied 512 MiB Starling partition before startup.
It kept the cache-v2.raw disk and original configuration. A runtime override
became persistent only after the private smoke test. For a future rollback,
preserve writes after cutover by copying the current data partition onto a
fresh copy of the old boot disk while the guest is stopped.

On Oracle the guest detached 11,724 pages and recorded 3,852 fills before
the voice check and 3,857 after. HTTP/2, both sites, counter and discovery
passed privately. Public verification covered dashboard, counter, two logins,
authenticated UDP in both directions and replay rejection. Live Doc stayed
on loopback. At 116 seconds the guest reported 515104 KiB managed, 463916
KiB free and 37524 KiB of Starling RSS, zero restarts. The pre-switch sample
was 515120 KiB managed, 429980 KiB free and 71964 KiB RSS after 35 minutes.
These unequal uptimes make the paired lab observations above a better
estimate of steady-state savings.

## Reproduce

From the prepared Nazuna native lab with W, BASE and pinned offline toolchain
set, use the existing sealed build from [the cache study](CACHE-STUDY.md).
Run one guest at a time.

```bash
set -euo pipefail
export FX_FRESH_SEED=1 FX_SINGLE_NIC=1 FX_IMAGE=release FX_TEST_BOOTS=2
bash demand-study.sh
diff -qr volume/fx/build/x86_64/{cached,demand}-test/native
python3 -u demand-bench.py cached session udp admin plugins
python3 -u demand-bench.py demand session udp admin plugins
python3 -u demand-negative.py
bash demand-study.sh exits web
```
