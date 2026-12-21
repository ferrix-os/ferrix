#!/usr/bin/env python3
"""Keep the coverage evidence's item anchors resolving across a change to the kernel.

The evidence in docs/certification -- coverage-<arch>.json's `verification`
map, coverage-residual-<arch>.json and coverage-argued-<arch>.json -- names
statements by item anchors (docs/certification/COVERAGE-ANCHORS.md;
tools/common/gen/anchors.py has the rules). A change that only moves item
code, or edits comment, doc or blank lines, leaves every anchor resolving and
needs nothing from this tool. A change that edits an item leaves that item's
anchors resolving nowhere: this drops them and prints them, so the landing
can say so. An item moved to another file is carried there when exactly one
item in the kernel has its kind, path and digest (ledger 12296, A4; the fix
for finding F-75, which the line carry's per-file diff walk could not see).

    python3 tools/common/gen/carry-coverage.py            # drop what no longer resolves, carry what moved file
    python3 tools/common/gen/carry-coverage.py --check    # fail unless every anchor resolves in its own file
    python3 tools/common/gen/gen-coverage-justification.py   # then regenerate the pages
    python3 tools/common/gen/gen-coverage-justification.py --check

It carries, it does not measure. An edited item is new code, unmeasured until
the next run of `cargo xtask coverage`, and an argument written for the old
text is not evidence for the new one. The figures in coverage-<arch>.json are
counts and stay as measured; a renamed file keeps its figures under its new
name, by git's rename detection, because counts name no statement.
"""

import argparse
import json
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import evidence  # noqa: E402

ROOT = evidence.ROOT
CERT = ROOT / "docs" / "certification"
ARCHES = ("x86_64", "aarch64", "armv7a")
SRC = "src/kernel/core/"
EVIDENCE = tuple(f"coverage-{kind}{arch}.json" for arch in ARCHES for kind in ("", "residual-", "argued-"))


def key_of(repo_path):
    """The evidence's name for a repo path."""
    return repo_path[len(SRC):] if repo_path.startswith(SRC) else repo_path


def renamed_files(name):
    """Old evidence name -> new, for kernel files git says were renamed since
    the commit that last wrote `name`: only for the per-file figures."""
    base = subprocess.run(
        ["git", "-C", str(ROOT), "log", "-1", "--format=%H", "--", f"docs/certification/{name}"],
        capture_output=True, text=True,
    ).stdout.strip()
    if not base:
        return {}
    listing = subprocess.run(
        ["git", "-C", str(ROOT), "diff", "-M", "--name-status", base, "--", "src/kernel"],
        capture_output=True, text=True,
    ).stdout
    out = {}
    for row in listing.splitlines():
        fields = row.split("\t")
        if fields[0].startswith("R") and len(fields) == 3:
            out[key_of(fields[1])] = key_of(fields[2])
    return out


def carry(name, tree, check):
    """(new text or None if unchanged, what was dropped, what moved file)."""
    path = CERT / name
    if not path.is_file():
        return None, [], []
    before = path.read_text(encoding="utf-8")
    document = json.loads(before)
    if document.get("format") != evidence.FORMAT:
        return None, [f"{name}: not in anchor form (convert-coverage-anchors.py)"], []
    kind = evidence.kind_of(path)
    lines, lost = evidence.to_lines(kind, document, tree, carry_files=not check)
    if check:
        return None, lost, []
    after, unanchored = evidence.to_anchors(kind, lines, tree)
    if kind == "coverage" and "files" in after:
        moves = renamed_files(name)
        after["files"] = {moves.get(file, file): entry for file, entry in after["files"].items()}
    moved = []
    section = {"residual": "files", "coverage": "verification"}.get(kind)
    if section:
        moved = sorted(set(after.get(section, {})) - set(document.get(section, {})))
    text = evidence.dump(after)
    return (None if text == before else text), lost + unanchored, moved


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--check", action="store_true", help="fail unless every anchor resolves in its own file; write nothing")
    options = parser.parse_args()
    tree = evidence.Tree()
    dropped_all, written = [], 0
    for name in EVIDENCE:
        text, dropped, moved = carry(name, tree, options.check)
        for entry in dropped:
            dropped_all.append(f"{name}: {entry}")
        for file in moved:
            print(f"carry-coverage: {name}: anchors carried into {file} (moved there, A4)")
        if text is not None:
            (CERT / name).write_text(text, encoding="utf-8", newline="\n")
            written += 1
    if options.check:
        for line in dropped_all:
            print(f"carry-coverage: {line} resolves nowhere in its file", file=sys.stderr)
        if dropped_all:
            print("carry-coverage: an item the evidence names was edited, renamed or moved; drop or carry with\n"
                  "  python3 tools/common/gen/carry-coverage.py", file=sys.stderr)
            return 1
        print("carry-coverage: every anchor resolves")
        return 0
    for line in dropped_all:
        print(f"dropped {line}")
    print(f"carry-coverage: {written} evidence file(s) rewritten, {len(dropped_all)} anchor(s) dropped as unmeasured")
    return 0


if __name__ == "__main__":
    sys.exit(main())
