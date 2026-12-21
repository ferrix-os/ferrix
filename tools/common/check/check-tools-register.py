#!/usr/bin/env python3
"""Hold the tool register to the tree (finding F-135).

`docs/certification/TOOLS.md` classifies the tools that build, generate or
verify the item, and finding F-19 rests on it naming them. Nothing compared it
with the directory: on 2026-12-09 it named 40 of the 206 scripts the tree
tracks, and 27 of the others wrote or judged evidence or product input.

So every tracked script is in exactly one of three places. A tracked file
(`git ls-files`) is a script here when

  - its name ends `.py` or `.sh`, wherever it is; or, under `tools/common/`,
  - its name ends `.bash` or `.ps1` (a program its interpreter runs by
    name: bash sources it, PowerShell runs it), or `.c` (a one-file program
    a gate compiles and runs), or `.rs` outside every Cargo package there
    (a source a script compiles: `game/load-crate.rs`); or
  - git records it executable, or its first two bytes are `#!`: a program
    the host or a guest runs as it is, whatever its name.

Why that reaches every program under `tools/common/`: a file is run there
in one of three ways, and each has a mark this reads. Run by its
interpreter named on a command line, it has that interpreter's ending;
run as it is (exec), it needs `#!` or the executable bit, or a loader that
copies it with a mode of its own (xtask's `include_bytes!` of the Steam
stand-ins), and every such file carries a `#!` too; compiled first, it is
C or Rust, and the Rust under `tools/common/` is three Cargo packages, each
with its own row (`xtask`, whose commands are held below, `vtier` and
`ferrix-softsign`), and one crate file outside them. What it does not
reach: a program of another ending run by an interpreter it does not
name (none on 2026-12-09), and the parts of a Cargo package one by one.
Outside `tools/common/` only `.py` and `.sh` are read: there the
executable bit is set on Rust sources by accident (`src/kernel/core/sched/`)
and `#!` opens Rust inner attributes.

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

`cargo xtask`'s commands are held the same way, in two links. The first is
not this script's: `tools/common/data/xtask-subcommands.txt` lists the
commands, and a host test of xtask (`task.rs`,
`the_register_s_list_of_commands_is_this_table_s`) fails when the file and
xtask's table differ; that test runs in `check` and not in `check-docs`. The
second is here. Every name of that file is in exactly one of two places: a
row of TOOLS.md's section 3b, the name in backticks in the row's first cell,
or `xtask_no_row` of the register with the reason it needs no row. This
fails when

  5. a listed command is in neither, or in both, or in two rows;
  6. a row of section 3b or an entry of `xtask_no_row` names what is no
     listed command, or an entry gives no reason, or the file names a
     command twice.

What it does not check: that a row's class or a reason is right (that is its
review); that the list of commands is xtask's table (the host test above
does, and this script reads no Rust); a tool with another ending or none
(the commit hooks); and two scripts of one file name, which one row names
together. And it does not hold `unread` to shrinking by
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
COMMANDS = "tools/common/data/xtask-subcommands.txt"
# The heading of TOOLS.md's section for xtask's commands: only its rows class
# a command, since `build` or `check` in another row's first cell names none.
COMMAND_ROWS = "## 3b."
COMMAND = re.compile(r"`([a-z0-9][a-z0-9-]*\*?)`")

SCRIPT = re.compile(r"\.(?:py|sh)$")
# Under tools/common/ a program may end otherwise (the module docstring).
TOOLS = "tools/common/"
PROGRAM = re.compile(r"\.(?:bash|ps1|c|rs)$")
# A script's file name where a document names one: a whole word, so that
# `run.sh` is not found in `twrun.sh` nor `lift` in `check-lift.py`.
NAMED = re.compile(r"(?<![\w.-])([A-Za-z0-9_][\w.-]*\.(?:py|sh))(?![\w-])")


def is_script(path: str, executable: bool, head: bytes, packages: set[str]) -> bool:
    """Whether a tracked file is a script by the module docstring's rule.
    `executable` is git's mode, `head` the file's first two bytes, and
    `packages` the directories under tools/common/ that hold a Cargo.toml."""
    if SCRIPT.search(path):
        return True
    if not path.startswith(TOOLS):
        return False
    if path.endswith(".rs"):
        return not any(path.startswith(package + "/") for package in packages)
    return bool(PROGRAM.search(path)) or executable or head == b"#!"


def tracked_scripts() -> list[str]:
    said = subprocess.run(
        ["git", "ls-files", "-s", "-z"], cwd=ROOT, check=True, capture_output=True
    ).stdout.decode("utf-8")
    entries = []
    for entry in said.split("\0"):
        if not entry:
            continue
        meta, path = entry.split("\t", 1)
        entries.append((path, meta.split()[0] == "100755"))
    packages = {
        str(PurePosixPath(path).parent)
        for path, _ in entries
        if path.startswith(TOOLS) and PurePosixPath(path).name == "Cargo.toml"
    }
    found = []
    for path, executable in entries:
        head = b""
        if path.startswith(TOOLS) and not SCRIPT.search(path):
            try:
                with open(ROOT / path, "rb") as file:
                    head = file.read(2)
            except OSError:
                head = b""
        if is_script(path, executable, head, packages):
            found.append(path)
    return sorted(found)


def names_in(document: str) -> set[str]:
    return {match.group(1) for match in NAMED.finditer(document)}


# A name in backticks in a first cell: for a program with an ending this
# check reads under tools/common/ alone (`run.ps1`), its file name; for one
# whose name has no ending (`lsof`, `run`), the last two parts of its path
# (`steam/lsof`, `ferrix_direct/run`), since a bare `run` in a first cell is
# section 3b's xtask command, not this file.
QUOTED = re.compile(r"`([^`\s]+)`")


def row_key(path: str) -> str:
    """What a first cell must name for `path` to have a row."""
    parts = PurePosixPath(path).parts
    if "." in parts[-1]:
        return parts[-1]
    return "/".join(parts[-2:])


def quoted_keys(cell: str) -> set[str]:
    keys: set[str] = set()
    for token in QUOTED.findall(cell):
        parts = PurePosixPath(token).parts
        if not parts:
            continue
        if "." in parts[-1]:
            keys.add(parts[-1])
        elif len(parts) >= 2:
            keys.add("/".join(parts[-2:]))
    return keys


def rows_in(document: str) -> set[str]:
    """The file names a table row classifies: those in a row's first cell,
    as a whole word with a script's ending, or in backticks (a path's last
    part counts as its file name)."""
    found: set[str] = set()
    for line in document.splitlines():
        if not line.startswith("|"):
            continue
        cells = re.split(r"(?<!\\)\|", line)
        if len(cells) >= 3:
            found |= names_in(cells[1])
            found |= quoted_keys(cells[1])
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
            elif row_key(path) in rowed:
                found.append(
                    f"{REGISTER}: `{name}` lists {path}, and {DOCUMENT} has a row for "
                    f"{row_key(path)}: take the entry out"
                )
    for path, reason in sorted(no_row.items()):
        if not isinstance(reason, str) or len(reason.split()) < 4:
            found.append(f"{REGISTER}: `no_row` gives {path} no reason")

    rows = 0
    for path in scripts:
        if row_key(path) in rowed:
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


def listed_commands(text: str) -> list[str]:
    """The commands of the list: one a line, `#` lines apart."""
    return [line for line in text.splitlines() if line and not line.startswith("#")]


def command_rows(document: str) -> list[str]:
    """The commands section 3b's rows class: every name in backticks in a
    row's first cell, each as often as it stands there."""
    found: list[str] = []
    inside = False
    for line in document.splitlines():
        if line.startswith("## "):
            inside = line.startswith(COMMAND_ROWS)
        elif inside and line.startswith("|"):
            cells = re.split(r"(?<!\\)\|", line)
            if len(cells) >= 3:
                found += COMMAND.findall(cells[1])
    return found


def command_problems(commands: list[str], document: str, register: dict) -> tuple[list[str], str]:
    found: list[str] = []
    rowed = command_rows(document)
    no_row = register.get("xtask_no_row", {})
    known = set(commands)
    for name in sorted(known):
        if commands.count(name) > 1:
            found.append(f"{COMMANDS}: lists {name} twice")
        if rowed.count(name) > 1:
            found.append(f"{DOCUMENT}: section 3b names `{name}` {rowed.count(name)} times: one row, one class")
        if name in rowed and name in no_row:
            found.append(
                f"{REGISTER}: `xtask_no_row` lists {name}, and {DOCUMENT} section 3b has a row for "
                "it: take the entry out"
            )
        elif name not in rowed and name not in no_row:
            found.append(
                f"cargo xtask {name}: no row in {DOCUMENT} section 3b and no entry in {REGISTER}'s "
                "`xtask_no_row`: give the command a row with its class, or a reason if it builds "
                "and judges nothing"
            )
    for name in sorted(set(rowed) - known):
        found.append(f"{DOCUMENT}: section 3b names `{name}`, which is no command of {COMMANDS}")
    for name, reason in sorted(no_row.items()):
        if name not in known:
            found.append(f"{REGISTER}: `xtask_no_row` lists {name}, which is no command of {COMMANDS}")
        elif not isinstance(reason, str) or len(reason.split()) < 4:
            found.append(f"{REGISTER}: `xtask_no_row` gives {name} no reason")
    counted = (
        f"{len(known)} xtask commands: {len(known & set(rowed))} with a row in section 3b, "
        f"{len(known & set(no_row))} needing none"
    )
    return found, counted


def command_self_test() -> tuple[int, int]:
    """The plants of the commands' half: how many did not fire, and how many there are."""
    commands = ["build", "run", "test-boot", "test-n150*"]
    document = (
        "## 3. Tools\n"
        "| `xtask` | the driver; `run` boots | T2 |\n"
        "## 3b. Commands\n"
        "| Commands | What | Class |\n|---|---|---|\n"
        "| `test-boot`, `test-n150*` | gates | T2 |\n"
        "| `build` | builds, as `run` does not | T3 |\n"
        "## 4. Crates\n"
    )
    register = {"xtask_no_row": {"run": "boots for a person, no verdict"}}
    failed = 0
    clean, _ = command_problems(commands, document, register)
    if clean:
        print(f"check-tools-register: self-test: the clean list of commands did not pass: {clean}")
        failed += 1
    plants = [
        ("a new command in no row", commands + ["test-new"], document, register, "cargo xtask test-new: no row"),
        ("a command named in another section's row alone", commands, document, {"xtask_no_row": {}}, "cargo xtask run: no row"),
        ("a command named outside a first cell alone", commands, document.replace("| `build` | builds, as `run` does not | T3 |\n", "| the builder | `build` | T3 |\n"), register, "cargo xtask build: no row"),
        ("a command with a row and a reason", commands, document, {"xtask_no_row": {**register["xtask_no_row"], "build": "it builds, which is no reason"}}, "take the entry out"),
        ("a command in two rows", commands, document.replace("## 4.", "| `build` | again | T2 |\n## 4."), register, "`build` 2 times"),
        ("a row for a command that is gone", commands[1:], document, register, "names `build`, which is no command"),
        ("a reason for a command that is gone", commands, document, {"xtask_no_row": {**register["xtask_no_row"], "walk": "it is gone from the table"}}, "lists walk, which is no command"),
        ("a reason left empty", commands, document, {"xtask_no_row": {"run": "none"}}, "gives run no reason"),
        ("a command listed twice", commands + ["build"], document, register, "lists build twice"),
        ("a stem's star dropped from its row", commands, document.replace("`test-n150*`", "`test-n150`"), register, "cargo xtask test-n150*: no row"),
    ]
    for name, planted_commands, planted_document, planted_register, expected in plants:
        said, _ = command_problems(planted_commands, planted_document, planted_register)
        if not any(expected in problem for problem in said):
            print(f"check-tools-register: self-test: did not fire: {name} (wanted {expected!r}, got {said})")
            failed += 1
    return failed, len(plants)


def program_self_test() -> tuple[int, int]:
    """The rule of what is a script, and the rows of programs of other
    endings: how many cases went wrong, and how many there are."""
    failed, cases = 0, 0
    packages = {"tools/common/pkg"}
    rule = [
        ("a new PowerShell script", "tools/common/n150/new.ps1", False, b"<#", True),
        ("a new bash file a script sources", "tools/common/steam/new.bash", False, b"# ", True),
        ("a new one-file C program", "tools/common/test/new.c", False, b"/*", True),
        ("a program of no ending with #!", "tools/common/steam/new-tool", False, b"#!", True),
        ("a program of no ending, executable", "tools/common/steam/new-tool", True, b"\x7fE", True),
        ("a crate file outside every package", "tools/common/game/new-crate.rs", False, b"//", True),
        ("a Python script anywhere", "src/user/x/new.py", False, b"im", True),
        ("data under tools/common", "tools/common/data/new.json", False, b"{\n", False),
        ("a header", "tools/common/test/new.h", False, b"/*", False),
        ("a source of a Cargo package there", "tools/common/pkg/src/lib.rs", False, b"//", False),
        ("a Rust source outside tools/common, executable", "src/kernel/core/new.rs", True, b"#!", False),
    ]
    for name, path, executable, head, wanted in rule:
        cases += 1
        if is_script(path, executable, head, packages) is not wanted:
            print(f"check-tools-register: self-test: the rule of scripts is wrong for {name} ({path})")
            failed += 1
    register = {"no_row": {}, "unread": [], "unread_at_most": 0, "outside_the_tree": {}}
    programs = ["tools/common/steam/lsof", "tools/common/release/desktop/run.ps1"]
    document = "| `lsof` (`tools/common/steam/lsof`) | a stand-in | T2 |\n| `run.ps1` (`tools/common/release/desktop/`) | boots it | T3 |\n"
    rows = [
        ("the clean rows", document, None),
        ("a program of no ending named bare", document.replace("(`tools/common/steam/lsof`)", ""), "tools/common/steam/lsof: no row"),
        ("a bare `run` for a file `run`", document + "| `run` | an xtask command | T1 |\n", "tools/common/steam/ferrix_direct/run: no row"),
        ("a .ps1 with no row", document.replace("`run.ps1`", "the Windows script"), "tools/common/release/desktop/run.ps1: no row"),
    ]
    for name, planted, expected in rows:
        cases += 1
        scripts = programs + (["tools/common/steam/ferrix_direct/run"] if "bare `run`" in name else [])
        said, _ = problems(sorted(scripts), planted, register)
        if expected is None and said:
            print(f"check-tools-register: self-test: {name} did not pass: {said}")
            failed += 1
        elif expected is not None and not any(expected in problem for problem in said):
            print(f"check-tools-register: self-test: did not fire: {name} (wanted {expected!r}, got {said})")
            failed += 1
    return failed, cases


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
    unfired, command_plants = command_self_test()
    failed += unfired
    wrong, program_cases = program_self_test()
    failed += wrong
    if failed:
        return 1
    print(
        f"check-tools-register: self-test: the clean register passed and {len(plants)} "
        f"plants FIRED; the clean list of commands passed and {command_plants} plants FIRED; "
        f"the rule of scripts and the rows of programs of other endings held in {program_cases} cases"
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
            if row_key(path) in rowed:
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
    commands = listed_commands((ROOT / COMMANDS).read_text(encoding="utf-8"))
    command_found, commands_counted = command_problems(commands, document, register)
    found += command_found
    for problem in found:
        print(problem)
    if found:
        print(f"check-tools-register: {len(found)} problem(s); {counted}; {commands_counted}")
        return 1
    print(f"check-tools-register: {counted}; {commands_counted}; every one is in exactly one place")
    return 0


if __name__ == "__main__":
    sys.exit(main())
