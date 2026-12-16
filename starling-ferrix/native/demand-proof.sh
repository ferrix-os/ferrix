#!/bin/bash
set -euo pipefail
cd "$W"
sed -e '/^bash .*kernel.sh/i python3 demand-proof.py' -e 's/demand-test/demand-proof/g' demand-study.sh > demand-study/proof.sh
bash demand-study/proof.sh
FX_IMAGE=test FX_SINGLE_NIC=1 python3 -u demand-proof-run.py
