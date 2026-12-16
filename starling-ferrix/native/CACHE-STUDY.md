# Starling executable sharing on Ferrix

Private x86_64 KVM trial, 2026-12-16. The opt-in build specializes the split
appliance in a separate source tree. It makes no Starling source changes.
Oracle subsequently ran this kernel and then [demand paging](DEMAND-STUDY.md).

## Results

Median of five post-workload samples per boot, in KiB. Each variant started
with a new lab disk and rebooted once on the same disk. The 512 MiB guest
used a single vCPU and NIC, with Linux ABI disabled. All nine archive
payloads were byte-identical across variants.

| Boot | Free before | Free after | Gain | Starling RSS before | RSS after |
|---|---:|---:|---:|---:|---:|
| Fresh | 385304 | 431420 | 46116 | 70412 | 70416 |
| Persisted | 386512 | 432212 | 45700 | 69268 | 69536 |

Mean gain across the two paired medians was 44.83 MiB. Managed memory grew
from 465520 to 515120 KiB. Compare free frames across the whole guest.
Subtracting free from managed leaves out the original reserved archive.
RSS still counts resident mappings into the shared image. These measurements
do not establish Oracle host memory use or a reduction in VM size.

The original loader retained the boot archive and populated anonymous pages
from its ELF files. The trial validates the entire static ELF, stages a sealed
VMO, maps its read-only and executable pages with separate permission ceilings,
and copies exactly the writable file bytes into private zero-filled memory.
Small files survive in a bounded restart catalog. The system releases the
archive after sealing and publishing the owned data. The image charge is
subtracted from the app's 256 MiB budget. This is eager staging with shared
backing. It does not provide disk paging or eviction.

The first staging snapshot went from 464840 to 413912 KiB free while both
copies existed. Returning 49612 KiB raised free memory to 463524 KiB before
service startup. Boot snapshots do not establish peak use. Web sampling
begins later.

## Reproduction

Use the prepared private native lab with W and BASE set, the pinned toolchain,
offline dependencies and lab keys. Run from W with no other guest using the
test ports. Use Bash with errexit and pipefail enabled.

```bash
export FX_FRESH_SEED=1 FX_SINGLE_NIC=1 FX_IMAGE=release FX_TEST_BOOTS=2
bash cache-study.sh reference
bash cache-study.sh cached
diff -qr volume/fx/build/x86_64/{reference,cached}-test/native
python3 -u cache-bench.py baseline session udp admin plugins
python3 -u cache-bench.py cached session udp admin plugins
bash cache-study.sh exits
FX_IMAGE=test python3 -u cache-negative.py
```

The measured baseline used combined-test. The separately rebuilt reference-test
kernel matched its SHA-256. See cache-verified.txt for samples and checks.
The first counter exit run lost the start of its serial log when the negative
test initialized the shared log. The isolated rerun passed unchanged. The
negative harness now redirects initialization and output to a scratch log.

Internal consultant review allowed private measurements only. Before a landing,
cover allocation failure, seal size bounds, double release, stale mappings and
repeated restart accounting, then run the repository review and full gates.
The exit-injection kernel is test-only. Never deploy it.
