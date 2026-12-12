#!/usr/bin/env python3
"""Convert the line-anchored coverage evidence to item anchors, once.

docs/certification/COVERAGE-ANCHORS.md §7, landing 1 (ledger 12296, A2, A5 (b)).
Each file is converted on the tree it was last written on: the working tree for
the residual, argued and coverage files of the three architectures (they are
carried to it; `carry-coverage.py --check` says so before this runs), and
3f9191c51 for coverage-x86_64-release.json, which nothing has carried since.

An anchor on a line with no code, or in no item, is dropped and listed (the
stale anchors of COVERAGE-ANCHORS.md §2). Every other anchor must come back to
its own line on the same tree, or nothing is written.

    python3 tools/common/gen/convert-coverage-anchors.py            # convert, write, list the dropped
    python3 tools/common/gen/convert-coverage-anchors.py --dry-run  # the same, writing nothing
"""

from __future__ import annotations

import json
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import evidence  # noqa: E402

ROOT = evidence.ROOT
CERT = ROOT / "docs" / "certification"
ARCHES = ("x86_64", "aarch64", "armv7a")
RELEASE = ("coverage-x86_64-release.json", "3f9191c51")
NOTE = {
    "converted": "Converted from line anchors to item anchors on {tree} (COVERAGE-ANCHORS.md §7, landing 1); not re-measured.",
    "release": "Converted on 3f9191c51, the tree it was last carried to (the crate split's S4), and not carried since: a dated record no check reads (COVERAGE-ANCHORS.md §4, ledger 12296 A5 (b)).",
}


def at_commit(commit: str):
    def read(file: str) -> str:
        path = evidence.source_of(file).relative_to(ROOT).as_posix()
        done = subprocess.run(["git", "-C", str(ROOT), "show", f"{commit}:{path}"], capture_output=True, text=True)
        if done.returncode:
            raise OSError(done.stderr)
        return done.stdout
    return read


def same(kind: str, before: dict, after: dict, dropped: list[str]) -> list[str]:
    """What differs between the original lines and the round trip, the dropped aside."""
    gone = set()
    for entry in dropped:
        file, _, rest = entry.partition(":")
        if rest.split(" ")[0].isdigit():
            gone.add((file, int(rest.split(" ")[0])))
    problems = []
    if kind == "argued":
        kept = [a for a in before.get("arguments", []) if not any((a["file"], n) in gone for n in evidence.parse_lines(a["lines"]))]
        if [(a["file"], evidence.parse_lines(a["lines"])) for a in kept] != [
            (a["file"], evidence.parse_lines(a["lines"])) for a in after.get("arguments", [])
        ]:
            problems.append("argued: the round trip differs")
        return problems
    section, field = ("files", "lines") if kind == "residual" else ("verification", "reached")
    want = {
        (file, n)
        for file, entry in before.get(section, {}).items()
        for n in evidence.parse_lines(entry.get(field, []))
    } - gone
    got = {(file, n) for file, entry in after.get(section, {}).items() for n in evidence.parse_lines(entry.get(field, []))}
    if want != got:
        problems.append(f"{kind}: {len(want - got)} lost, {len(got - want)} invented in the round trip")
    return problems


def convert(path: Path, tree: evidence.Tree, note: str) -> tuple[dict, list[str], list[str]]:
    kind = evidence.kind_of(path)
    before = json.loads(path.read_text(encoding="utf-8"))
    if before.get("format") == evidence.FORMAT:
        return before, [], [f"{path.name}: already converted"]
    after, dropped = evidence.to_anchors(kind, before, tree)
    back, lost = evidence.to_lines(kind, after, tree)
    problems = [f"{path.name}: {p}" for p in same(kind, before, back, dropped)]
    problems += [f"{path.name}: lost on the way back: {entry}" for entry in lost]
    comment = after.get("//", [])
    after["//"] = (comment if isinstance(comment, list) else [comment]) + [note]
    return after, dropped, problems


def main() -> int:
    dry = "--dry-run" in sys.argv
    plan = [(CERT / f"coverage-{kind}{arch}.json", None) for arch in ARCHES for kind in ("residual-", "argued-", "")]
    plan.append((CERT / RELEASE[0], RELEASE[1]))
    head = evidence.Tree()
    results, failures = [], []
    for path, commit in plan:
        tree = head if commit is None else evidence.Tree(at_commit(commit))
        note = NOTE["release"] if commit else NOTE["converted"].format(tree="70724b2fd's tree")
        after, dropped, problems = convert(path, tree, note)
        failures += problems
        results.append((path, after, dropped))
        print(f"{path.name}: {len(dropped)} dropped")
        for entry in dropped:
            print(f"  dropped {entry}")
    if failures:
        for failure in failures:
            print(f"convert-coverage-anchors: {failure}", file=sys.stderr)
        return 1
    if not dry:
        for path, after, _ in results:
            path.write_text(evidence.dump(after), encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main())
