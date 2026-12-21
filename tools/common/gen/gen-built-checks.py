#!/usr/bin/env python3
"""Which tagged in-kernel checks one profile's kernel image holds (finding F-131).

docs/certification/TRACEABILITY.md says which check names a requirement, and
per architecture whether a coverage run reached the check. It named no
profile. A check counts for a profile only if that profile's kernel holds it,
and the profiles do not hold the same checks: under `personality=user` the
load's crates are no dependency of the kernel, and the linker drops every
check function nothing in the image calls.

This reads one kernel image and says, for every function of a kernel check
file that carries a `/// Verifies:` tag (check-traceability.py's own list),
whether the image holds an instruction of it: a statement row of the image's
line table (DWARF `.debug_line`, read as coverage-report.py reads it, rows
outside the loaded text left out) that lies inside the function's lines.

  held     at least one instruction of the function is in the image, its own
           or an inlined copy's;
  absent   none is: the function was not compiled into this image or the
           linker dropped it, and no boot of the image can run it.

It writes docs/certification/built-checks-<profile>-<arch>.json:

  measured_on    the commit, whether the tree was as committed, the compiler
                 the image's debug information names, the date, the kernel
                 profile, the image's sha256 and the sha256 over its loaded
                 bytes (coverage-report.py's stamp, refused the same way
                 when a part is missing);
  built          where that one image was built: the directory its
                 compilation units name (`DW_AT_comp_dir`), and the gate row
                 (gate.sh's tag) when this script ran in that directory;
  cargo_profile  debug, release, ... from the image's path;
  arch           from the image's ELF header;
  checks         per check file, the tagged functions `held` and `absent`.

`--check` compares three things of the record with the image it is given:
the architecture, the cargo profile and the two lists of every file. It does
not compare the commit and it does not compare the sha256: the kernel's
digest follows the directory it was built in (finding F-141), so a gate slot
other than the record's builds the same lists under another digest. It
prints the digest of the image it read and whether that is the record's, as
a line and never as a failure, and it refuses a record whose `measured_on`
is not whole.

The second digest (`measured_on.kernel_loaded_sha256`, coverage-report.py's
`loaded_digest`) is over the file bytes of the image's loadable segments: the
`p_filesz` bytes of each `PT_LOAD` program header, in program-header order.
No address, memory size, entry point or segment boundary is in it, so two
images of one such digest hold the same segment bytes and are not shown to
load alike.
It was seen equal across the gate's four build directories on 2026-12-09 for
`max`'s AArch64 debug kernel, and for nothing else (finding F-141 lists the
builds). `--check` prints it and whether it is the
record's, as a second line that fails nothing: between two commits it
differs whenever the kernel does, which is no fault of a record of the
lists. `--same-loaded` makes that line a verdict, for a row that asks
whether a build's loadable segments hold the record's bytes: it fails when
those bytes differ or the record names no such digest, and compares nothing
else of the two images.

What it does not say. `held` is not "ran": whether a boot of the profile
executes the check is a coverage run's to say, and a record is no coverage
run. `held` is the widest reading: one statement row inside the function's
lines is enough, so a remnant of a function is credited and a held check is
never missed; the count of held checks is an upper bound. The kernel profile is the caller's word (`cargo xtask
test-built-checks` passes the profile it built with); the image does not name
it in a form this reads. A function is matched by file, name and first line
in the tree the script runs in, so the image must be that tree's build: the
stamp says whether the tree was as committed, and `--check` is how a gate
holds the record to a build of its own commit. Two functions of one name in
one file are recorded under that name once, `held` if either is.

    python3 tools/common/gen/gen-built-checks.py --elf <kernel> --kernel-profile max           # write the record
    python3 tools/common/gen/gen-built-checks.py --elf <kernel> --kernel-profile max --print   # print it, between two marker lines
    python3 tools/common/gen/gen-built-checks.py --elf <kernel> --kernel-profile max --check   # fail if the record is not this image's
    python3 tools/common/gen/gen-built-checks.py --elf <kernel> --kernel-profile max --check --same-loaded   # and if its loaded bytes are not
    python3 tools/common/gen/gen-built-checks.py --self-test
"""

from __future__ import annotations

import argparse
import importlib.util
import json
import os
import posixpath
import re
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
CERT = ROOT / "docs" / "certification"
MARK_BEGIN = "built-checks: record begins"
MARK_END = "built-checks: record ends"
# `readelf -h`'s name for the machine, and the architecture as xtask names it.
MACHINES = {"AArch64": "aarch64", "Advanced Micro Devices X86-64": "x86_64", "ARM": "armv7a"}


def _load(name: str, path: Path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


def record_path(profile: str, arch: str) -> Path:
    return CERT / f"built-checks-{profile}-{arch}.json"


def arch_of(elf: Path) -> str:
    """The architecture the image is for, from its ELF header."""
    said = subprocess.run(["readelf", "-h", str(elf)], capture_output=True, text=True, check=True).stdout
    for line in said.splitlines():
        name, _, value = line.partition(":")
        if name.strip() == "Machine":
            machine = value.strip()
            if machine in MACHINES:
                return MACHINES[machine]
            raise SystemExit(f"built-checks: {elf}: an image for {machine}, which is no kernel architecture")
    raise SystemExit(f"built-checks: {elf}: readelf names no machine")


def lines_by_file(table: dict, roots, is_ours) -> dict[str, set[int]]:
    """The image's statement lines per kernel source file, the file named from
    the repository's root. The line table names a kernel file through its
    crate's directory (the item's `syscall/mod.rs` as `<kernel>/item/../core/syscall/mod.rs`),
    under whatever directory the build ran in. `roots` are the kernel's
    source roots (kernel_roots.roots()); `is_ours(path)` says whether the
    tree has the file, so that a library's file under a directory of the same
    name is not taken for one."""
    out: dict[str, set[int]] = {}
    for path, lines in table.items():
        path = posixpath.normpath(path)
        for root in roots:
            at = path.find(root + "/")
            if at >= 0 and (at == 0 or path[at - 1] == "/") and is_ours(path[at:]):
                out.setdefault(path[at:], set()).update(lines)
                break
    return out


def sort_checks(tagged, lines: dict[str, set[int]], spans) -> dict[str, dict[str, list[str]]]:
    """`tagged` is `(file, function, fn line)` for every tagged kernel check;
    `spans(file)` gives `(name, first line, last line, owner)` for the file's
    functions. Returns `{file: {"held": [...], "absent": [...]}}`."""
    held: dict[str, set[str]] = {}
    seen: dict[str, set[str]] = {}
    for file, function, line in tagged:
        seen.setdefault(file, set()).add(function)
        present = lines.get(file, set())
        for name, first, last, _ in spans(file):
            if name == function and first == line:
                if any(first <= number <= last for number in present):
                    held.setdefault(file, set()).add(function)
                break
    return {
        file: {
            "held": sorted(held.get(file, set())),
            "absent": sorted(names - held.get(file, set())),
        }
        for file, names in sorted(seen.items())
    }


def counted(checks: dict) -> dict[str, int]:
    held = sum(len(entry["held"]) for entry in checks.values())
    absent = sum(len(entry["absent"]) for entry in checks.values())
    return {"files": len(checks), "functions": held + absent, "held": held, "absent": absent}


def differences(recorded: dict, found: dict) -> list[str]:
    """What a record says of an image that the image does not bear out."""
    problems = []
    for key in ("arch", "cargo_profile"):
        if recorded.get(key) != found.get(key):
            problems.append(f"the record is of {key} {recorded.get(key)}, this image of {found.get(key)}")
    was, now = recorded.get("checks", {}), found.get("checks", {})

    def state(checks: dict, file: str, function: str) -> str:
        entry = checks.get(file, {})
        if function in entry.get("held", []):
            return "held"
        if function in entry.get("absent", []):
            return "absent"
        return "not a tagged check"

    for file in sorted(set(was) | set(now)):
        names = set()
        for checks in (was, now):
            entry = checks.get(file, {})
            names.update(entry.get("held", []))
            names.update(entry.get("absent", []))
        for function in sorted(names):
            before, after = state(was, file, function), state(now, file, function)
            if before != after:
                problems.append(f"{file}::{function}: the record says {before}, this image {after}")
    return problems


def derive(elf: Path, profile: str | None, cov, trace, kernel_roots) -> dict:
    """The record of `elf`, stamped, or exit saying what is missing."""
    arch = arch_of(elf)
    cargo_profile = cov.profile_of(elf)
    try:
        stamp = cov.gathered(elf, [elf], profile)
    except cov.NotStamped as why:
        raise SystemExit(
            f"built-checks: not written: {why}. A record names the commit, the compiler, the "
            "date and the kernel profile of the image it was read from, or it is not written."
        ) from None
    verifiers, problems = trace.all_verifiers()
    if problems:
        raise SystemExit("built-checks: check-traceability.py finds the tags wrong:\n  " + "\n  ".join(problems))
    tagged = sorted({(v.file, v.function, v.line) for v in verifiers if v.kind == "kernel"})
    cache: dict[str, list] = {}

    def spans(file: str):
        if file not in cache:
            cache[file] = trace.functions_in((ROOT / file).read_text(encoding="utf-8", errors="replace"))
        return cache[file]

    lines = lines_by_file(cov.read_line_table(elf), kernel_roots.roots(), lambda file: (ROOT / file).is_file())
    checks = sort_checks(tagged, lines, spans)
    units = subprocess.run(
        ["readelf", "--debug-dump=info", "--dwarf-depth=1", str(elf)], capture_output=True, text=True, check=True
    ).stdout
    return {
        "about": (
            "Which functions carrying a `/// Verifies:` tag in a kernel check file this profile's "
            "kernel image holds an instruction of, by the image's own line table. Written by "
            "tools/common/gen/gen-built-checks.py; held by `cargo xtask test-built-checks`. `held` "
            "is not `ran`: that is a coverage run's to say (finding F-131). `held` is the widest "
            "reading: an instruction of the function or of an inlined copy, so it can credit a "
            "remnant and cannot miss a check the image holds. `measured_on.kernel_sha256` is the "
            "digest of the one image these lists were read from, which `built` places: the gate "
            "row that built it and the directory it was built in. It names no source state: the "
            "same commit built in another directory has another digest (finding F-141). "
            "`measured_on.kernel_loaded_sha256` is the sha256 over the file bytes of that image's "
            "loadable segments: the `p_filesz` bytes of each PT_LOAD program header, in "
            "program-header order, and no address, memory size, entry point or segment boundary. "
            "A digest of this kind was seen equal across the gate's four build directories "
            "on 2026-12-09, for `max`'s AArch64 debug kernel and for no other image (finding "
            "F-141 lists the builds). The check compares `arch`, `cargo_profile` and the lists "
            "of `checks`, never the commit or a digest; it prints both digests, and fails on the "
            "loaded one only when asked (`--same-loaded`)."
        ),
        "measured_on": stamp,
        "built": built_where(build_directories(units)),
        "cargo_profile": cargo_profile,
        "arch": arch,
        "counts": counted(checks),
        "checks": checks,
    }


COMP_DIR = re.compile(r"DW_AT_comp_dir\s*:\s*(?:\([^)]*\):\s*)?(\S.*?)\s*$")


def build_directories(units: str) -> set[str]:
    """The directories the image's compilation units say they were compiled
    in (`DW_AT_comp_dir`, from `readelf --debug-dump=info --dwarf-depth=1`),
    without the standard library's, which names the toolchain's own build."""
    found = {m.group(1) for line in units.splitlines() if (m := COMP_DIR.search(line))}
    return {directory for directory in found if not directory.startswith("/rustc/")}


def built_where(built_in: set[str]) -> dict:
    """Where the image was built. `directory` is the image's own word: the
    one directory its compilation units name, None when they name none or
    several. `gate_tag` is the gate row this script runs in (gate.sh exports
    its tag), and is the row that built the image only when the directory is
    this checkout; otherwise it is left out."""
    directory = next(iter(built_in)) if len(built_in) == 1 else None
    here = directory == str(ROOT)
    return {"gate_tag": (os.environ.get("FERRIX_GATE_TAG") or None) if here else None, "directory": directory}


def image_line(recorded: dict, found: dict) -> str:
    """Which image `--check` read, and whether it is the one the record's lists
    were read from. A line, never a failure: the lists are what is compared."""
    was = (recorded.get("measured_on") or {}).get("kernel_sha256")
    now = found["measured_on"]["kernel_sha256"]
    where = found.get("built", {}).get("directory")
    if was == now:
        same = "the image the record's lists were read from"
    else:
        same = (
            f"not the image the record's lists were read from ({was}): another build, and the "
            "digest follows the build directory (finding F-141); the lists are what is compared"
        )
    return f"the image read has sha256 {now}, built in {where}: {same}"


def loaded_line(recorded: dict, found: dict) -> tuple[str, bool]:
    """The image's loaded bytes against the record's: the line `--check`
    prints, and whether they are the same bytes. A record of before the
    digest names none, and nothing is then said to be the same."""
    was = (recorded.get("measured_on") or {}).get("kernel_loaded_sha256")
    now = found["measured_on"]["kernel_loaded_sha256"]
    head = f"the image's loaded bytes (its PT_LOAD segments' file bytes, in order) have sha256 {now}"
    if not was:
        return f"{head}; the record names no such digest, so they are compared with nothing", False
    if was == now:
        return (
            f"{head}, the record's: the file bytes of this image's loadable segments are the "
            "record's; no address, memory size, entry point or segment boundary was compared"
        ), True
    return (
        f"{head}, not the record's ({was}): this is not the record's kernel byte for byte; "
        "the lists are what is compared"
    ), False


def closing(problems: list[str], other_build: bool, summary: str, record: str) -> tuple[list[str], bool]:
    """What `--check` prints last, and whether it fails. `problems` are the
    differences between the record and the image; `other_build` is
    `--same-loaded` having found other loaded bytes than the record's. The two
    get different advice: a record that differs from the image is written
    again, and a build that is not the record's is no fault of the record."""
    lines = list(problems)
    if other_build:
        lines.append("--same-loaded: the loaded bytes of this image are not the record's")
    if problems:
        lines.append(
            f"{len(problems)} difference(s): {record} is not this image's; write it again from this build "
            "and regenerate TRACEABILITY.md"
        )
    elif other_build:
        lines.append(
            f"{summary}; the lists are {record}'s, and this build is not the build the record was read "
            "from: --same-loaded asked that, and the row fails on it. The record is not shown stale by this"
        )
    else:
        lines.append(f"{summary}; {record} says the same")
    return lines, bool(problems) or other_build


def self_test() -> int:
    table = {
        "/build/kernel/item/../core/mm/check.rs": {12: [0x1000], 40: [0x1040]},
        "kernel/parts/linux/fs/check.rs": {7: [0x2000]},
        "/rustc/abc/library/kernel/core/mod.rs": {12: [0x3000]},
        "/build/notkernel/core/x.rs": {1: [0x4000]},
    }
    ours = {"kernel/core/mm/check.rs", "kernel/parts/linux/fs/check.rs"}
    lines = lines_by_file(table, ["kernel/core", "kernel/parts/linux"], lambda file: file in ours)
    failed = []
    if set(lines) != ours:
        failed.append(f"the line table's files were read as {sorted(lines)}")
    units = (
        "    <c>   DW_AT_comp_dir    : (indirect string, offset: 0x2a): /build/slot\n"
        "    <1f>   DW_AT_comp_dir    : (indirect line string, offset: 0x9): /rustc/0123abcd\n"
        "    <2a>   DW_AT_name        : (indirect string, offset: 0x51): /elsewhere/src/lib.rs\n"
    )
    built_in = build_directories(units)
    if built_in != {"/build/slot"} or built_where(built_in) != {"gate_tag": None, "directory": "/build/slot"}:
        failed.append(f"the build directory was read as {sorted(built_in)}, placed as {built_where(built_in)}")
    if built_where({"/a", "/b"})["directory"] is not None:
        failed.append("two build directories were given as one")
    functions = {
        "kernel/core/mm/check.rs": [("zeroed", 10, 20, ""), ("sealed", 30, 35, ""), ("inlined", 38, 44, "")],
        "kernel/core/object/check.rs": [("quota", 5, 9, "")],
        "kernel/parts/linux/fs/check.rs": [("mounted", 1, 9, ""), ("mounted", 20, 29, "")],
    }
    tagged = [
        ("kernel/core/mm/check.rs", "zeroed", 10),
        ("kernel/core/mm/check.rs", "sealed", 30),
        ("kernel/core/mm/check.rs", "inlined", 38),
        ("kernel/core/object/check.rs", "quota", 5),
        ("kernel/parts/linux/fs/check.rs", "mounted", 20),
    ]
    checks = sort_checks(tagged, lines, lambda file: functions[file])
    wanted = {
        "kernel/parts/linux/fs/check.rs": {"held": [], "absent": ["mounted"]},
        "kernel/core/mm/check.rs": {"held": ["inlined", "zeroed"], "absent": ["sealed"]},
        "kernel/core/object/check.rs": {"held": [], "absent": ["quota"]},
    }
    if checks != wanted:
        failed.append(f"the checks were sorted as {checks}")
    if counted(wanted) != {"files": 3, "functions": 5, "held": 2, "absent": 3}:
        failed.append(f"counted as {counted(wanted)}")
    record = {"arch": "aarch64", "cargo_profile": "debug", "checks": wanted}
    if differences(record, record):
        failed.append("a record differs from itself")
    plants = [
        ("a check the image lost", {"kernel/core/mm/check.rs": {"held": ["inlined"], "absent": ["sealed", "zeroed"]}}, "zeroed: the record says held, this image absent"),
        ("a check the image gained", {"kernel/core/object/check.rs": {"held": ["quota"], "absent": []}}, "quota: the record says absent, this image held"),
        ("a check tagged since", {"kernel/core/object/check.rs": {"held": [], "absent": ["quota", "newer"]}}, "newer: the record says not a tagged check, this image absent"),
        ("a check file gone", {"kernel/core/object/check.rs": {"held": [], "absent": []}}, "quota: the record says absent, this image not a tagged check"),
    ]
    for name, change, expected in plants:
        found = {"arch": "aarch64", "cargo_profile": "debug", "checks": {**wanted, **change}}
        said = differences(record, found)
        if not any(expected in line for line in said):
            failed.append(f"did not fire: {name} (wanted {expected!r}, got {said})")
    for name, found, expected in (
        ("another architecture's image", {**record, "arch": "x86_64"}, "the record is of arch aarch64, this image of x86_64"),
        ("a release image", {**record, "cargo_profile": "release"}, "the record is of cargo_profile debug, this image of release"),
    ):
        said = differences(record, found)
        if not any(expected in line for line in said):
            failed.append(f"did not fire: {name} (wanted {expected!r}, got {said})")
    stamped = lambda digest: {"measured_on": {"kernel_sha256": digest}, "built": {"directory": "/slot"}}  # noqa: E731
    lines = 0
    for name, recorded, expected in (
        ("the record's own image", stamped("ab" * 32), ": the image the record's lists were read from"),
        ("another directory's build", stamped("cd" * 32), "not the image the record's lists were read from (" + "cd" * 32 + ")"),
        ("a record with no digest", {}, "not the image the record's lists were read from (None)"),
    ):
        said = image_line(recorded, stamped("ab" * 32))
        lines += 1
        if expected not in said or "sha256 " + "ab" * 32 + ", built in /slot" not in said:
            failed.append(f"the image's line for {name}: {said}")
    loaded = lambda digest: {"measured_on": {"kernel_loaded_sha256": digest}}  # noqa: E731
    loaded_lines = 0
    for name, recorded, expected, same in (
        ("the record's own loaded bytes", loaded("ab" * 32), ", the record's: the file bytes of this image's loadable segments are the record's; no address,", True),
        ("other loaded bytes", loaded("cd" * 32), "not the record's (" + "cd" * 32 + ")", False),
        ("a record of before the digest", {"measured_on": {"kernel_sha256": "ab" * 32}}, "the record names no such digest", False),
        ("a record with no stamp", {}, "the record names no such digest", False),
    ):
        said, equal = loaded_line(recorded, loaded("ab" * 32))
        loaded_lines += 1
        if expected not in said or "have sha256 " + "ab" * 32 not in said or equal is not same:
            failed.append(f"the loaded bytes' line for {name}: {said} ({equal})")
    closings = 0
    for name, problems, other_build, fails, wanted, unwanted in (
        ("a record that is the image's", [], False, False, "says the same", "write it again"),
        ("a list that differs", ["a.rs::f: the record says held, this image absent"], False, True, "write it again", "not shown stale"),
        ("another build with the record's lists", [], True, True, "The record is not shown stale by this", "write it again"),
        ("another build whose lists differ too", ["a.rs::f: the record says held, this image absent"], True, True, "write it again", "not shown stale"),
    ):
        said, failing = closing(problems, other_build, "profile max", "the-record.json")
        closings += 1
        if failing is not fails or wanted not in said[-1] or unwanted in " ".join(said):
            failed.append(f"the closing lines for {name}: {said} ({failing})")
        if other_build and not any(line.startswith("--same-loaded: the loaded bytes of this image") for line in said):
            failed.append(f"the closing lines for {name} do not say what --same-loaded found: {said}")
    for failure in failed:
        print(f"built-checks: self-test: {failure}")
    if failed:
        return 1
    print(
        f"built-checks: self-test: the planted image sorted as written, {len(plants) + 2} plants FIRED, "
        f"the image's line was right {lines} times, the loaded bytes' line {loaded_lines} times and the "
        f"closing lines {closings} times"
    )
    return 0


def main() -> int:
    if "--self-test" in sys.argv[1:]:
        return self_test()
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--elf", type=Path, required=True, help="the kernel image, where cargo wrote it")
    parser.add_argument("--kernel-profile", help="the profile of tools/common/data/profiles/ it was built from")
    parser.add_argument("--arch", help="the architecture the caller built for; refused if the image is another's")
    parser.add_argument("--check", action="store_true", help="fail if the committed record is not this image's")
    parser.add_argument(
        "--same-loaded",
        action="store_true",
        help="with --check: fail too when the image's loaded bytes are not the record's",
    )
    parser.add_argument("--print", action="store_true", help="print the record between two marker lines")
    args = parser.parse_args()
    if args.same_loaded and not args.check:
        parser.error("--same-loaded asks a question of --check; without it nothing is compared")

    cov = _load("coverage_report", HERE / "coverage-report.py")
    sys.path.insert(0, str(ROOT / "tools" / "common" / "check"))
    trace = _load("check_traceability", ROOT / "tools" / "common" / "check" / "check-traceability.py")
    import kernel_roots  # tools/common/check, on the path since the line above

    found = derive(args.elf, args.kernel_profile, cov, trace, kernel_roots)
    if args.arch and args.arch != found["arch"]:
        raise SystemExit(f"built-checks: {args.elf} is an image for {found['arch']}, not for {args.arch}")
    profile = found["measured_on"]["kernel_profile"]
    path = record_path(profile, found["arch"])
    counts = found["counts"]
    summary = (
        f"profile {profile}, {found['arch']}, {found['cargo_profile']}: {counts['held']} of "
        f"{counts['functions']} tagged in-kernel checks held, {counts['absent']} absent"
    )
    text = json.dumps(found, indent=1, ensure_ascii=False) + "\n"
    if args.print:
        print(MARK_BEGIN)
        print(text, end="")
        print(MARK_END)
        print(f"built-checks: {summary}; printed, nothing written")
        return 0
    if args.check:
        if not path.exists():
            print(f"built-checks: no {path.relative_to(ROOT)}: no record of {profile} on {found['arch']} to hold")
            return 1
        recorded = json.loads(path.read_text(encoding="utf-8"))
        print(f"built-checks: {image_line(recorded, found)}")
        line, same_loaded = loaded_line(recorded, found)
        print(f"built-checks: {line}")
        unstamped = cov.stamp_problem(recorded.get("measured_on"))
        problems = differences(recorded, found)
        if unstamped:
            problems.append(f"the record does not say which image it was read from: {unstamped}")
        lines, failed = closing(problems, args.same_loaded and not same_loaded, summary, str(path.relative_to(ROOT)))
        for said in lines:
            print(f"built-checks: {said}")
        return 1 if failed else 0
    path.write_text(text, encoding="utf-8")
    print(f"built-checks: {summary}; wrote {path.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
