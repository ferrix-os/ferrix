#!/usr/bin/env python3
"""Hold the tool register to the tree (finding F-135).

`docs/certification/TOOLS.md` classifies the tools that build, generate or
verify the item, and finding F-19 rests on it naming them. Nothing compared it
with the directory: on 2026-12-09 it named 40 of the 206 scripts the tree
tracks, and 27 of the others wrote or judged evidence or product input.

So every tracked script (`git ls-files`, a name ending `.py` or `.sh`, wherever
it is) is in exactly one of three places:

  a row        a table row of TOOLS.md whose first cell names it: its file
               name stands there as a whole word (`check-lift.py`, not
               `lift`). A mention in another tool's row or in a sentence is
               no row: it gives the script no class;
  `no_row`     `tools/common/data/tools-register.json` lists its path with the
               reason it needs no row: it was read, and it writes or judges
               neither the product nor its evidence;
  `unread`     the same file lists its path with no reason: nobody has read it
               against that question yet. It is not a list of scripts that
               touch no evidence.

and this fails when

  1. a tracked script is in none of the three (a new tool gets a row or a
     reason; it is never added to `unread` to get past this);
  2. a path on `no_row` or `unread` is no tracked script any more, is on both,
     or has a row all the same (a stale entry);
  3. `unread` holds more paths than `unread_at_most`, or `unread_at_most` is
     larger than the list;
  4. TOOLS.md names, anywhere, a `.py` or `.sh` that is no tracked script's
     file name and is not on `outside_the_tree`, the scripts it classifies
     that live on the gate host or in a component's repository, each with
     where; or an entry there is a tracked script's name after all.

What it does not check: that a row's class or a reason is right (that is its
review), `xtask`'s subcommands (TOOLS.md gives `xtask` one row), a tool with
another ending or none (the commit hooks), and two scripts of one file name,
which one row names together. And it does not hold `unread` to shrinking by
itself: `unread_at_most` stands in the same file as the list, so one edit
that raises both passes this check. What holds the list is the review of that
file's diff (tools/common/data is evidence, and a change there needs one).

    python3 tools/common/check/check-tools-register.py
    python3 tools/common/check/check-tools-register.py --list
    python3 tools/common/check/check-tools-register.py --self-test
"""

from __future__ import annotations

import json
import re
import subprocess
import sys
from pathlib import Path, PurePosixPath

ROOT = Path(__file__).resolve().parent.parent.parent.parent
DOCUMENT = "docs/certification/TOOLS.md"
REGISTER = "tools/common/data/tools-register.json"

SCRIPT = re.compile(r"\.(?:py|sh)$")
# A script's file name where a document names one: a whole word, so that
# `run.sh` is not found in `twrun.sh` nor `lift` in `check-lift.py`.
NAMED = re.compile(r"(?<![\w.-])([A-Za-z0-9_][\w.-]*\.(?:py|sh))(?![\w-])")


def tracked_scripts() -> list[str]:
    said = subprocess.run(
        ["git", "ls-files", "-z"], cwd=ROOT, check=True, capture_output=True
    ).stdout.decode("utf-8")
    return sorted(path for path in said.split("\0") if SCRIPT.search(path))


def names_in(document: str) -> set[str]:
    return {match.group(1) for match in NAMED.finditer(document)}


def rows_in(document: str) -> set[str]:
    """The file names a table row classifies: those in a row's first cell."""
    found: set[str] = set()
    for line in document.splitlines():
        if not line.startswith("|"):
            continue
        cells = re.split(r"(?<!\\)\|", line)
        if len(cells) >= 3:
            found |= names_in(cells[1])
    return found


def problems(scripts: list[str], document: str, register: dict) -> tuple[list[str], str]:
    found: list[str] = []
    named = names_in(document)
    rowed = rows_in(document)
    no_row = register.get("no_row", {})
    unread = register.get("unread", [])
    outside = register.get("outside_the_tree", {})
    at_most = register.get("unread_at_most")
    tracked = set(scripts)
    file_names = {PurePosixPath(path).name for path in scripts}

    for path in sorted(set(unread)):
        if unread.count(path) > 1:
            found.append(f"{REGISTER}: `unread` lists {path} twice")
    for path in sorted(set(unread) & set(no_row)):
        found.append(f"{REGISTER}: {path} is on `no_row` and on `unread`: one of them")
    for name, listed in (("no_row", no_row), ("unread", unread)):
        for path in sorted(set(listed)):
            if path not in tracked:
                found.append(f"{REGISTER}: `{name}` lists {path}, which is no tracked script")
            elif PurePosixPath(path).name in rowed:
                found.append(
                    f"{REGISTER}: `{name}` lists {path}, and {DOCUMENT} has a row for "
                    f"{PurePosixPath(path).name}: take the entry out"
                )
    for path, reason in sorted(no_row.items()):
        if not isinstance(reason, str) or len(reason.split()) < 4:
            found.append(f"{REGISTER}: `no_row` gives {path} no reason")

    rows = 0
    for path in scripts:
        if PurePosixPath(path).name in rowed:
            rows += 1
        elif path not in no_row and path not in unread:
            found.append(
                f"{path}: no row in {DOCUMENT} and no entry in {REGISTER}: give it a row "
                "with its class, or a `no_row` reason if it writes and judges neither the "
                "product nor its evidence"
                + (
                    " (it is named there outside a row's first cell, which gives it no class)"
                    if PurePosixPath(path).name in named
                    else ""
                )
            )

    if not isinstance(at_most, int):
        found.append(f"{REGISTER}: `unread_at_most` is not a number")
    elif len(set(unread)) > at_most:
        found.append(
            f"{REGISTER}: `unread` holds {len(set(unread))} paths and `unread_at_most` says "
            f"{at_most}: the list only shrinks"
        )
    elif len(set(unread)) < at_most:
        found.append(
            f"{REGISTER}: `unread` holds {len(set(unread))} paths: lower `unread_at_most` "
            f"from {at_most} to it"
        )

    for name in sorted(named - file_names):
        if name not in outside:
            found.append(
                f"{DOCUMENT}: names {name}, which is no tracked script's file name and is "
                f"not on {REGISTER}'s `outside_the_tree`"
            )
    for name, where in sorted(outside.items()):
        if name in file_names:
            found.append(f"{REGISTER}: `outside_the_tree` lists {name}, which the tree tracks")
        elif name not in named:
            found.append(f"{REGISTER}: `outside_the_tree` lists {name}, which {DOCUMENT} does not name")
        elif not isinstance(where, str) or len(where.split()) < 4:
            found.append(f"{REGISTER}: `outside_the_tree` does not say where {name} is")

    counted = (
        f"{len(scripts)} tracked scripts: {rows} with a row in {DOCUMENT}, "
        f"{len(no_row)} read and needing no row, {len(set(unread))} unread"
    )
    return found, counted


def self_test() -> int:
    scripts = [
        "tools/common/check/check-lift.py",
        "tools/common/game/run.sh",
        "tools/common/game/twrun.sh",
        "tools/common/gen/gen-anchors.py",
        "tools/common/n150/box-go.sh",
    ]
    document = (
        "| `check-lift.py` | the lift | T2 |\n"
        "| `gen-anchors.py` (`tools/common/gen/`) | blocks | T3 |\n"
        "| `gate.sh` (`~/.local/share/ferrix/fleet/gate.sh`) | the gate | T2 |\n"
        "| `twrun.sh` (`tools/common/game/`) | a game, run once; beside `run.sh` | T3 |\n"
        "It is started by `tools/common/n150/box-go.sh` on the box.\n"
    )
    register = {
        "no_row": {"tools/common/game/run.sh": "starts a game for a benchmark, no evidence"},
        "unread": ["tools/common/n150/box-go.sh"],
        "unread_at_most": 1,
        "outside_the_tree": {"gate.sh": "on the gate host, outside the repository"},
    }

    def changed(**parts: object) -> dict:
        return {**register, **parts}

    failed = 0
    clean, _ = problems(scripts, document, register)
    if clean:
        print("check-tools-register: self-test: the clean register did not pass:")
        for problem in clean:
            print("  " + problem)
        failed += 1
    plants = [
        ("a new script with no row", scripts + ["tools/common/check/check-new.py"], document, register, "check-new.py: no row"),
        ("a row taken out", scripts, document.replace("| `check-lift.py` | the lift | T2 |\n", ""), register, "check-lift.py: no row"),
        ("a name that only ends alike, and one in another's row", scripts, document, changed(no_row={}), "tools/common/game/run.sh: no row"),
        ("a script named in a sentence alone", scripts, document, changed(unread=[], unread_at_most=0), "box-go.sh: no row"),
        ("a row whose first cell lost the name", scripts, document.replace("| `twrun.sh` (`tools/common/game/`) |", "| the game (`twrun.sh`) | `twrun.sh` |").replace("| the game (`twrun.sh`) |", "| the game |"), register, "twrun.sh: no row"),
        ("a listed script that is gone", scripts[:-1], document, register, "which is no tracked script"),
        ("a listed script that has a row", scripts, document + "| `box-go.sh` | the box | T1 |\n", register, "take the entry out"),
        ("a script on both lists", scripts, document, changed(no_row={**register["no_row"], "tools/common/n150/box-go.sh": "a box script, no evidence at all"}), "one of them"),
        ("a reason left empty", scripts, document, changed(no_row={"tools/common/game/run.sh": ""}), "no reason"),
        ("the unread list grown", scripts + ["tools/common/n150/new.sh"], document, changed(unread=["tools/common/n150/box-go.sh", "tools/common/n150/new.sh"]), "only shrinks"),
        ("the unread list shrunk, its count not", scripts, document + "`box-go.sh`\n", changed(unread=[]), "lower `unread_at_most`"),
        ("a row for a script the tree lacks", scripts, document + "| `gen-gone.py` | nothing | T3 |\n", register, "names gen-gone.py"),
        ("an outside script the tree tracks", scripts + ["tools/common/check/gate.sh"], document, register, "which the tree tracks"),
        ("an outside script no row names", scripts, document.replace("`gate.sh` (`~/.local/share/ferrix/fleet/gate.sh`)", "the gate"), register, "does not name"),
    ]
    for name, planted_scripts, planted_document, planted_register, expected in plants:
        said, _ = problems(sorted(planted_scripts), planted_document, planted_register)
        if not any(expected in problem for problem in said):
            print(f"check-tools-register: self-test: did not fire: {name} (wanted {expected!r}, got {said})")
            failed += 1
    if failed:
        return 1
    print(
        f"check-tools-register: self-test: the clean register passed and {len(plants)} "
        "plants FIRED"
    )
    return 0


def main() -> int:
    if "--self-test" in sys.argv[1:]:
        return self_test()
    scripts = tracked_scripts()
    document = (ROOT / DOCUMENT).read_text(encoding="utf-8")
    register = json.loads((ROOT / REGISTER).read_text(encoding="utf-8"))
    if "--list" in sys.argv[1:]:
        rowed = rows_in(document)
        for path in scripts:
            if PurePosixPath(path).name in rowed:
                where = "row"
            elif path in register.get("no_row", {}):
                where = "no_row"
            elif path in register.get("unread", []):
                where = "unread"
            else:
                where = "NONE"
            print(f"{where}\t{path}")
        return 0
    found, counted = problems(scripts, document, register)
    for problem in found:
        print(problem)
    if found:
        print(f"check-tools-register: {len(found)} problem(s); {counted}")
        return 1
    print(f"check-tools-register: {counted}; every one is in exactly one place")
    return 0


if __name__ == "__main__":
    sys.exit(main())
