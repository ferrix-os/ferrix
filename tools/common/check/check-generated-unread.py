#!/usr/bin/env python3
"""Fail if a check or generator reads the made-not-committed documents.

`docs/generated/` (but `KERNEL-INTERFACE.md`, which stays committed) is made
by `cargo xtask model-doc` and the panic catalog's renderer and kept out of
git since 2026-12-12 (docs/TECH-DEBT.md §5 item 2). The consultant's
condition (7) (ledger line 1956, Q3): `check-docs` fails if any script under
tools/common/check or tools/common/gen starts reading them. What is not
committed is no input: a check that read it would pass or fail on whatever a
checkout last generated.

Each script that names the directory is listed below with why it may; any
other script naming it fails.

    python3 tools/common/check/check-generated-unread.py
    python3 tools/common/check/check-generated-unread.py --self-test
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
SCANNED = ("tools/common/check", "tools/common/gen")
NAMES = re.compile(r"""docs/generated|["']docs["']\s*/\s*["']generated["']""")
KEPT = re.compile(r"docs/generated/KERNEL-INTERFACE\.md")

# Script -> why it may name docs/generated/.
ALLOWED = {
    "tools/common/gen/gen-arch-doc.py": "writes the architecture document there",
    "tools/common/gen/gen-panic-catalog.py": "writes PANICS.md there",
    "tools/common/gen/debt-report.py": "classifies paths in git history as generated; reads no file",
    "tools/common/gen/split-roadmap.py": "excludes the directory from its link check; reads no file",
    "tools/common/gen/kernel-interface.py": "reads and writes KERNEL-INTERFACE.md, which stays committed",
    "tools/common/gen/reproducible.py": "names the directory in its docstring; reads no file",
    "tools/common/check/check-generated-unread.py": "this check",
}


def offenders(files: dict[str, str]) -> list[str]:
    found = []
    for path, text in sorted(files.items()):
        if path in ALLOWED:
            continue
        for number, line in enumerate(text.splitlines(), 1):
            if NAMES.search(KEPT.sub("", line)):
                found.append(f"{path}:{number}: names docs/generated/, which is made, not committed")
    return found


def self_test() -> list[str]:
    files = {
        "a.py": 'OUT = Path("docs/generated/model.json")\n',
        "b.py": 'p = ROOT / "docs" / "generated" / "PANICS.md"\n',
        "c.py": 'KI = "docs/generated/KERNEL-INTERFACE.md"\n',
        "tools/common/gen/gen-arch-doc.py": 'OUT_DIR = Path("docs/generated")\n',
    }
    got = offenders(files)
    want = ["a.py:1:", "b.py:1:"]
    if len(got) != len(want) or not all(any(g.startswith(w) for g in got) for w in want):
        return [f"self-test: {got}"]
    return []


def main() -> int:
    failures = self_test()
    if failures or "--self-test" in sys.argv:
        for failure in failures:
            print(f"check-generated-unread: {failure}", file=sys.stderr)
        if not failures:
            print("check-generated-unread: self-test passes")
        return 1 if failures else 0
    files = {
        path.relative_to(ROOT).as_posix(): path.read_text(encoding="utf-8", errors="replace")
        for base in SCANNED
        for path in (ROOT / base).rglob("*")
        if path.is_file() and path.suffix in (".py", ".sh", ".rs") and "__pycache__" not in path.parts
    }
    found = offenders(files)
    for line in found:
        print(line, file=sys.stderr)
    if found:
        print("check-generated-unread: read the model or the catalog, not their renderings", file=sys.stderr)
        return 1
    print(f"check-generated-unread: {len(files)} scripts, none reads docs/generated/")
    return 0


if __name__ == "__main__":
    sys.exit(main())
