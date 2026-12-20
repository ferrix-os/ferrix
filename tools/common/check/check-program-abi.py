#!/usr/bin/env python3
"""Hold native programs to the system traits: no new way to Linux past them
(docs/microkernel/NATIVE-MAX.md section 5 (5); ledger 12659 C5).

A native program asks the system through `ferrix-sys`'s traits, which
`ferrix_rt::System` implements with the backend the image was built with
(`src/user/system/native/rt/src/system.rs`). What reaches Linux past them
works only in an image whose kernel answers Linux calls, and nothing says so
until the call answers ENOSYS at run time. So this counts, in every Rust file
under `src/user/system/native` but the backends themselves, each way to
Linux that bypasses the traits:

  - a path through `ferrix_rt::linux` or `crate::linux`, `use` lines included;
  - a bare `linux::` path (a module imported by name), and `numbers::`, the
    Linux call numbers;
  - a call of a function imported by name from `ferrix_rt::linux` (lode's
    `call(numbers::OPENAT, ...)`), under its own name or the one `as` gives
    it: the shape a count of paths alone misses;
  - a path through a name the module is imported under (lode's
    `use ferrix_rt::linux as rt;`, then `rt::call(...)`);
  - a trap instruction in an `asm!` string (`ecall`, `syscall`, `svc`,
    `swi`): a call made with no runtime at all.

Programs move onto the traits one at a time, so the record is a debt
register (as F-76's list, ledger 1588 Q1.3; ledger 12674 S4):
`tools/common/data/program-abi.json` holds each file's count. A count above
its record, or a file with any count and no record, fails: a new way to Linux
past the traits. A count below its record fails too, until the record is
lowered, so the record stays the tree's. `--record` rewrites it from the tree.
The record shrinks freely; it grows only with a ledger line that allows it,
named in the commit that raises it.

The backends are not read: `rt/src/linux.rs` (the Linux calls), `rt/src/system.rs`
(the traits' backends) and `rt/src/arch/` (the trap itself).

`--self-test` plants a bare imported `call` in a recorded file, a new file
reaching `ferrix_rt::linux`, a trap in an `asm!` string, a call through the
module imported under another name, a function imported under another name
and a lowered count, and requires each refusal.

Usage:  python3 tools/common/check/check-program-abi.py [--self-test | --record]
"""

from __future__ import annotations

import argparse
import json
import pathlib
import re
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[3]
SCOPE = "src/user/system/native"
RECORD = "tools/common/data/program-abi.json"
BACKENDS = (
    "src/user/system/native/rt/src/linux.rs",
    "src/user/system/native/rt/src/system.rs",
    "src/user/system/native/rt/src/arch/",
)

PATHS = re.compile(r"\b(?:ferrix_rt|crate)::linux\b|(?<![\w:])linux::|(?<![\w:])numbers::")
TRAP = re.compile(r'"[^"\n]*\b(?:ecall|syscall|svc|swi)\b[^"\n]*"')
ASM = re.compile(r"\b(?:global_)?asm!\s*[(\[{]")
IMPORT = re.compile(r"use\s+ferrix_rt::linux::(\{[^}]*\}|\w+(?:\s+as\s+\w+)?)\s*;", re.S)
# The module itself imported under another name: `use ferrix_rt::linux as rt;`,
# or `linux as rt` in a braced `use ferrix_rt::{...}`.
MODULE_ALIAS = re.compile(r"use\s+(?:ferrix_rt|crate)::linux\s+as\s+(\w+)\s*;")
BRACED = re.compile(r"use\s+(?:ferrix_rt|crate)::\{([^}]*)\}\s*;", re.S)
BRACED_ALIAS = re.compile(r"(?<![\w:])linux\s+as\s+(\w+)")


def strip_comments(text: str) -> str:
    """The code without its `//` comments, so prose naming a call is not one."""
    return re.sub(r"//[^\n]*", "", text)


def imported(code: str) -> set[str]:
    """Functions imported by name from `ferrix_rt::linux` (not `self`, not
    `numbers`, which `PATHS` counts where it is used, not constants)."""
    names: set[str] = set()
    for match in IMPORT.finditer(code):
        body = match.group(1).strip("{}")
        for part in body.split(","):
            name = part.strip().split(" as ")[-1].strip()
            if name and name not in ("self", "numbers") and name[0].islower():
                names.add(name)
    return names


def module_aliases(code: str) -> set[str]:
    """Names `ferrix_rt::linux` (or `crate::linux`) is imported under."""
    names = set(MODULE_ALIAS.findall(code))
    for match in BRACED.finditer(code):
        names.update(BRACED_ALIAS.findall(match.group(1)))
    return names


def traps(code: str) -> int:
    """Trap instructions in the strings of each `asm!`, read to its closing bracket."""
    total = 0
    for match in ASM.finditer(code):
        depth, end = 1, match.end()
        while end < len(code) and depth:
            depth += {"(": 1, "[": 1, "{": 1, ")": -1, "]": -1, "}": -1}.get(code[end], 0)
            end += 1
        total += len(TRAP.findall(code[match.end():end]))
    return total


def count(text: str) -> int:
    code = strip_comments(text)
    total = len(PATHS.findall(code)) + traps(code)
    body = IMPORT.sub("", code)
    for name in imported(code):
        total += len(re.findall(rf"(?<![\w:.]){re.escape(name)}\s*\(", body))
    for alias in module_aliases(code) - {"linux"}:
        total += len(re.findall(rf"(?<![\w:]){re.escape(alias)}::", code))
    return total


def counts(root: pathlib.Path) -> dict[str, int]:
    found: dict[str, int] = {}
    for path in sorted((root / SCOPE).rglob("*.rs")):
        relative = path.relative_to(root).as_posix()
        if "/target" in relative or any(relative.startswith(b) for b in BACKENDS):
            continue
        n = count(path.read_text(encoding="utf-8"))
        if n:
            found[relative] = n
    return found


def load(root: pathlib.Path) -> dict[str, int]:
    return json.loads((root / RECORD).read_text(encoding="utf-8"))["files"]


def problems(root: pathlib.Path) -> list[str]:
    record = load(root)
    tree = counts(root)
    out = []
    for path in sorted(set(record) | set(tree)):
        have, allowed = tree.get(path, 0), record.get(path, 0)
        if have > allowed:
            out.append(f"{path}: {have} ways to Linux past the traits, {allowed} recorded: "
                       "ask through ferrix_rt::System (ferrix-sys) instead")
        elif have < allowed:
            out.append(f"{path}: {have} ways to Linux, {allowed} recorded: lower the record "
                       f"with --record")
    return out


def write_record(root: pathlib.Path, files: dict[str, int]) -> None:
    body = {
        "//": [
            "Each native program file's ways to Linux past ferrix-sys's traits,",
            "as tools/common/check/check-program-abi.py counts them. A debt",
            "register (ledger 12674 S4): a count may fall and is then lowered",
            "here; it rises only with a ledger line that allows it, named in",
            "the commit (docs/microkernel/NATIVE-MAX.md section 5 (5)).",
        ],
        "files": dict(sorted(files.items())),
    }
    (root / RECORD).write_text(json.dumps(body, indent=2) + "\n", encoding="utf-8", newline="\n")


def self_test() -> int:
    recorded = "src/user/system/native/lode/src/sys.rs"
    clean = "src/user/system/native/devmgr/src/main.rs"
    with tempfile.TemporaryDirectory(prefix="check-program-abi-") as scratch:
        root = pathlib.Path(scratch)
        for path, text in (
            (recorded, "use ferrix_rt::linux::{call, numbers};\n"
                       "use ferrix_rt::linux as rt;\n"
                       "use ferrix_rt::linux::getpid as pid;\n"
                       "fn a() { let _ = unsafe { call(numbers::GETPID, [0; 6]) }; }\n"
                       "// call(numbers::OPENAT) in a comment is no call\n"),
            (clean, "fn b() { let _ = ferrix_rt::monotonic_nanos(); }\n"),
            ("src/user/system/native/rt/src/linux.rs", "pub fn call() {}\n"),
        ):
            (root / path).parent.mkdir(parents=True, exist_ok=True)
            (root / path).write_text(text, encoding="utf-8")
        (root / RECORD).parent.mkdir(parents=True)
        write_record(root, counts(root))
        # Three `use` paths, `numbers::` and the imported `call`: the aliases
        # are recorded with no call through them yet.
        if load(root) != {recorded: 5}:
            print(f"program-abi: self-test: counted {load(root)}, wanted 5 in {recorded}",
                  file=sys.stderr)
            return 1
        if problems(root):
            print(f"program-abi: self-test: the recorded tree was refused: {problems(root)}",
                  file=sys.stderr)
            return 1
        plants = [
            (recorded, "fn c() { let _ = unsafe { call(39, [0; 6]) }; }\n",
             "a bare imported call"),
            (clean, "fn d() { let _ = ferrix_rt::linux::getpid(); }\n",
             "a new file reaching ferrix_rt::linux"),
            (clean, 'fn e() { unsafe { core::arch::asm!("ecall") } }\n',
             "a trap in an asm! string"),
            (recorded, "fn f() { let _ = rt::getpid(); }\n",
             "a call through the module imported under another name"),
            (recorded, "fn g() { let _ = pid(); }\n",
             "a function imported under another name"),
        ]
        for path, line, what in plants:
            before = (root / path).read_text(encoding="utf-8")
            (root / path).write_text(before + line, encoding="utf-8")
            if not problems(root):
                print(f"program-abi: self-test: {what} was NOT refused", file=sys.stderr)
                return 1
            print(f"program-abi: self-test: FIRED on {what}")
            (root / path).write_text(before, encoding="utf-8")
        (root / recorded).write_text("fn a() {}\n", encoding="utf-8")
        if not problems(root):
            print("program-abi: self-test: a count below its record was NOT refused",
                  file=sys.stderr)
            return 1
        print("program-abi: self-test: FIRED on a count below its record")
    print("program-abi: self-test passed")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--self-test", action="store_true")
    group.add_argument("--record", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        return self_test()
    if args.record:
        write_record(ROOT, counts(ROOT))
        print(f"program-abi: recorded {RECORD}")
        return 0
    found = problems(ROOT)
    for line in found:
        print(f"program-abi: {line}", file=sys.stderr)
    if found:
        return 1
    tree = counts(ROOT)
    print(f"program-abi: {sum(tree.values())} ways to Linux past the traits in "
          f"{len(tree)} files, none above its record")
    return 0


if __name__ == "__main__":
    sys.exit(main())
