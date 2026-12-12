"""Generate twice in fresh processes and require the same bytes.

The documents under `docs/generated/` are made, not committed (docs/TECH-DEBT.md
§5 item 2; the consultant's ledger, lines 1950 and 1956, condition (1)): only
output made deterministically from the tree may leave it, and `check-docs`
holds that by generating twice and comparing. Two processes, each with its own
hash seed, so that an order taken from a set or a dict of strings -- which one
process repeats faithfully and the next does not -- shows as a difference.
"""

from __future__ import annotations

import os
import pathlib
import subprocess
import sys
import tempfile


def differences(script: pathlib.Path, out_flag: str = "--out", extra: tuple[str, ...] = ()) -> list[str]:
    """Run `script <out_flag> DIR` twice; what differs between the two DIRs."""
    with tempfile.TemporaryDirectory(prefix="ferrix-twice-") as scratch:
        runs = []
        for seed in ("1", "2"):
            out = pathlib.Path(scratch) / f"run-{seed}"
            done = subprocess.run(
                [sys.executable, str(script), out_flag, str(out), *extra],
                capture_output=True,
                text=True,
                env={**os.environ, "PYTHONHASHSEED": seed},
            )
            if done.returncode != 0:
                return [f"{script.name} failed (hash seed {seed}):\n{done.stdout}{done.stderr}"]
            runs.append(out)
        first, second = (
            {p.relative_to(run).as_posix(): p.read_bytes() for p in sorted(run.rglob("*")) if p.is_file()}
            for run in runs
        )
    if not first:
        return [f"{script.name} wrote nothing"]
    problems = [f"{name}: only in one run" for name in sorted(set(first) ^ set(second))]
    problems += [f"{name}: not the same bytes twice" for name in sorted(set(first) & set(second)) if first[name] != second[name]]
    return problems
