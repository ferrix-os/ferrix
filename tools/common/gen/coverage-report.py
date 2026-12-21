#!/usr/bin/env python3
"""Statement coverage for the kernel, measured from a QEMU boot.

`docs/sysml/11-assurance.sysml` records the reachability problem plainly: a
fuzzer cannot drive a page-fault handler and Miri cannot interpret a privileged
instruction, so `src/kernel/` is reachable only by booting it. That left the kernel
with no structural coverage measurement at all, which is the single largest
open objective for DO-178C DAL C (table A-7) and a recommended technique for
EN 50716 SIL 2.

This closes it without touching the toolchain. QEMU's `drcov` TCG plugin
records every basic block the guest translates and executes; the kernel's own
DWARF line table says which source statement each address belongs to. Intersect
the two and you have statement coverage of ring 0, per certification ring.

    cargo xtask test-boot --arch x86_64 --accel tcg   # with FERRIX_QEMU_PLUGIN
    python3 tools/common/gen/coverage-report.py \
        --drcov /tmp/ferrix-cov.drcov \
        --elf target/x86_64-unknown-none/debug/ferrix-kernel

What is being counted
---------------------

The denominator is every source line the compiler marked `is_stmt` in the DWARF
line table -- the line table's own notion of "a statement begins here", which is
what gcov-shaped tools count and the closest available analogue to the
statement coverage DAL C asks for. The numerator is those whose address fell
inside a basic block the boot executed.

Line 0 rows are compiler-generated and are not statements; they are skipped.

Two limitations, stated here rather than in a footnote, because a coverage
number people trust is worse than none if its caveats travel separately:

  * Coverage is of the profile actually booted. On an optimised build the line
    table is approximate -- inlining maps one address to several source lines,
    and a line with no instructions of its own cannot be reached. A DAL C
    submission has to either measure the configuration it ships or argue the
    mapping; this tool reports which profile it measured so the question
    cannot be quietly skipped.
  * A basic block that was translated and executed counts every statement
    inside it. That over-reports where a block was entered and left early by a
    trap. The effect is small and always in the optimistic direction, which is
    the direction worth declaring.

A suite, not one boot
---------------------

`--drcov` takes every trace of a suite and reports the union. Gates build
different kernels -- `test-shell` builds its program in, `test-vfs` its command
list -- so an address means a statement only in the build that ran it. A trace
`cargo xtask` wrote has a `<trace>.kernel` file beside it naming the ELF that
boot ran, and each trace is read against its own ELF, less its own KASLR
slide (`<trace>.slide`); a trace without a kernel file is read against
`--elf`. What is unioned is the *statement*, a source file and
line, and `--elf` alone says which statements there are to reach: the
denominator is the build that ships, and the other builds only say which of its
statements a test executed.

`cargo xtask coverage` runs the suite and calls this with `--floor`, the
ratchet: the certified item's share may not fall below the figure recorded for
the architecture in `docs/certification/coverage-floor.json`.

What a written file says it was measured on
-------------------------------------------

A figure with no commit beside it cannot be measured again, and coverage of
one kernel profile is not another's (finding F-134). So `--json` and
`--residual` write a `measured_on` object, and nothing is written when a
part of it cannot be had:

  commit          `git rev-parse HEAD` where this ran: the tree the suite was
                  built from, when the report is run where the suite ran.
  source_clean    whether `git status` showed no tracked file changed there,
                  docs/certification left out (the evidence itself is written
                  into it). When it is false, `source_changed` lists the
                  files: in a gate's slot cargo rewrites the tracked
                  Cargo.lock, and a reader must be able to tell that from a
                  changed source file.
  compiler        the one `rustc version ...` the debug information of every
                  kernel the traces ran names as a producer. It is read from
                  the images, never from the host's toolchain.
  date            when the file was written, UTC.
  kernel_profile  `--kernel-profile`: the file in tools/common/data/profiles/
                  the kernels were built from, or `none` for an ad-hoc build.
                  It is the caller's word. What ties it to the image is
                  kernel_sha256 and the suite's own log, where
                  check-boot-line.py prints the profile a boot matched beside
                  that digest.
  kernel_sha256   the reference kernel's, `--elf`: of the whole file. It
                  names one build in one directory and no source state: the
                  same sources built elsewhere give another file (finding
                  F-141 says where the files that were compared differ).
  kernel_loaded_sha256
                  beside it since 2026-12-09, never in its place: the sha256
                  over the file bytes of that file's loadable segments: the
                  `p_filesz` bytes at `p_offset` of every `PT_LOAD` program
                  header, in program-header order, and nothing else (no
                  header, so no address, memory size, entry point or
                  segment boundary; no `.bss`). It was seen equal
                  across the gate's four build directories on 2026-12-09
                  for `max`'s AArch64 debug kernel and for nothing else
                  (finding F-141 lists the builds). A file written from now on
                  carries it or is not written; a file read back may lack
                  it, having been written before.

Every file with the stamp is written by `write_measured`, here and in
decision-coverage.py, and that function writes nothing when the document it
is given has no whole stamp. `--self-test` plants each missing part and
requires the refusal; gives `write_measured` documents with no stamp and with
a broken one and requires that no file appears; and reads this script's and
decision-coverage.py's own source, failing when a file is written anywhere
but through `write_measured` (decision-coverage.py's `--branches` work list
apart, which is no evidence file) or when a document handed to it has no
`measured_on` key.
"""

from __future__ import annotations

import argparse
import ast
import bisect
import datetime
import hashlib
import importlib.util
import json
import posixpath
import re
import struct
import subprocess
import sys
import tempfile
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent.parent
sys.path.insert(0, str(ROOT / "tools" / "common" / "check"))  # kernel_roots, for a part's name
sys.path.insert(0, str(Path(__file__).resolve().parent))  # evidence.py, the anchor form

# the Linux personality's `syscall/image.rs:` -- objdump groups the line table by source
# file and prints the path, relative to the compilation directory, as a header.
#
# Some headers carry no directory at all (`mod.rs:`), which names a file this
# script cannot place. Those must still be recognised as headers: treating one
# as an ordinary row leaves the parser attributing another file's statements to
# whichever path came before it, which silently inflates that file's coverage.
# An unplaceable header clears the current file instead, so its rows are
# skipped rather than misfiled.
#
# A header is printed only when a row's file differs from the last one
# printed, and the end of a sequence (a `-` in the line column) resets the
# line program's file to the unit's first, which objdump does not print
# again. Run wide (`-w`), it names that file once per unit, as `CU: path:`,
# and a sequence end returns to it. Before 2026-09-26 the rows after one were
# filed under whichever header came last -- `core`'s `map.rs` counted as
# lines of `arch/arm_common/gicv2.rs`, `check.rs` and `drm.rs` as `syscall/uaccess.rs`
# -- about 700 statement rows on AArch64.
FILE_HEADER = re.compile(r"^(CU: )?(\S+\.rs):$")
# `image.rs   86   0xffffffff80000110   x` -- name, line (`-` ends a
# sequence), address, then an optional view column and an `x` when the row
# begins a statement.
LINE_ROW = re.compile(r"^\S+\s+(\d+|-)\s+(0x[0-9a-fA-F]+)\s*(\d*)\s*(x?)\s*$")


def load_gate():
    """Reuse the boundary gate's classifier so both agree on the rings."""
    spec = importlib.util.spec_from_file_location(
        "boundary", ROOT / "tools" / "common" / "check" / "check-item-boundary.py"
    )
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def read_drcov(path: Path) -> list[tuple[int, int]]:
    """Every (start, size) basic block the run executed.

    The format is a short text header, a `BB Table: N bbs` line, then N packed
    records of `uint32 start, uint16 size, uint16 mod_id`. The start is only 32
    bits wide, which for a higher-half kernel means the top half is missing;
    `reconstruct` puts it back.
    """
    blob = path.read_bytes()
    if not blob:
        raise SystemExit(
            f"{path}: empty. The plugin writes its table when QEMU exits, and a "
            f"QEMU killed rather than stopped never does."
        )
    marker = b"BB Table: "
    index = blob.find(marker)
    if index < 0:
        raise SystemExit(f"{path}: no BB table -- did the plugin run under tcg?")
    newline = blob.index(b"\n", index)
    count = int(blob[index + len(marker) : newline].split()[0])

    body = blob[newline + 1 :]
    if len(body) < count * 8:
        raise SystemExit(
            f"{path}: truncated, {len(body)} bytes for {count} blocks. A boot "
            f"killed before QEMU exited does not flush the table."
        )

    return [
        (start, size)
        for start, size, _mod in struct.iter_unpack("<IHH", body[: count * 8])
    ]


def elf_text_range(elf: Path) -> tuple[int, int]:
    """The virtual address span of the image's loadable segments."""
    output = subprocess.run(
        ["readelf", "-lW", str(elf)], capture_output=True, text=True, check=True
    ).stdout
    lows, highs = [], []
    for line in output.splitlines():
        parts = line.split()
        if len(parts) > 5 and parts[0] == "LOAD":
            vaddr = int(parts[2], 16)
            memsz = int(parts[5], 16)
            lows.append(vaddr)
            highs.append(vaddr + memsz)
    if not lows:
        raise SystemExit(f"{elf}: no LOAD segments")
    return min(lows), max(highs)


def reconstruct(low32: int, low: int, high: int) -> int | None:
    """Put back the top 32 bits drcov's record dropped.

    An image whose loadable span sits inside one 4 GiB window -- which a kernel
    linked at a fixed base does -- is uniquely identified by the bottom 32 bits
    of its addresses. Anything that does not land in the span is the loader, a
    user program or firmware, and is not this image's coverage.
    """
    candidate = (low & ~0xFFFFFFFF) | low32
    return candidate if low <= candidate < high else None


def trace_slide(trace: Path, given: int | None) -> int:
    """How far KASLR moved the kernel in the boot `trace` recorded.

    The trace holds the addresses the kernel ran at; the line table holds the
    ones it was linked at. The loader moves the image each boot and prints the
    difference (`src/boot/common/uefi/src/kaslr.rs`), and xtask writes it beside the trace as
    `<trace>.slide` (`tools/common/xtask/src/kaslr.rs`). `--slide` overrides it for every
    trace; a trace with neither is taken to be of a kernel that did not move,
    as one built `--mitigations off` or booted with `nokaslr` does not.
    """
    if given is not None:
        return given
    sidecar = trace.with_name(trace.name + ".slide")
    if sidecar.exists():
        return int(sidecar.read_text().strip(), 16)
    return 0


def read_line_table(elf: Path) -> dict[str, dict[int, list[int]]]:
    """{source path: {line: [addresses]}} for every statement row the image
    holds.

    A row outside the image's loadable span is not a statement of this image.
    The linker drops every function nothing calls out of line -- at
    `opt-level = 1` that is most small wrappers, whose every caller inlined
    them -- but leaves the function's line-table rows behind with the
    address relocated against a discarded section, which reads as a small
    offset from zero. Those rows name a line that has no instruction in the
    kernel, so no run can reach it; until 2026-09-26 they were counted as
    statements nobody reached, about a quarter of every architecture's
    residual. A line whose inlined copies are in the image keeps those rows
    and is still counted, once.
    """
    low, high = elf_text_range(elf)
    output = subprocess.run(
        ["objdump", "--dwarf=decodedline", "-w", str(elf)],
        capture_output=True,
        text=True,
        check=True,
    ).stdout

    table: dict[str, dict[int, list[int]]] = defaultdict(lambda: defaultdict(list))
    current: str | None = None
    unit: str | None = None

    for raw in output.splitlines():
        text = raw.strip()
        header = FILE_HEADER.match(text)
        if header:
            path = header.group(2)
            current = path if "/" in path else None
            if header.group(1):
                unit = current
            continue
        row = LINE_ROW.match(text)
        if not row:
            continue
        if row.group(1) == "-":
            current = unit
            continue
        if current is None:
            continue
        line = int(row.group(1))
        # Line 0 is compiler-generated; the `x` column is DWARF's is_stmt, and
        # a row without it is a continuation of a statement already counted.
        if line == 0 or row.group(4) != "x":
            continue
        address = int(row.group(2), 16)
        if not low <= address < high:
            continue
        table[current][line].append(address)

    return table


def kernel_of(trace: Path, default: Path) -> Path:
    """The ELF a trace's boot ran: its sidecar's, or `default`."""
    sidecar = trace.with_name(trace.name + ".kernel")
    if sidecar.is_file():
        return trace.parent / sidecar.read_text(encoding="utf-8").strip()
    return default


def relative(path: str) -> str | None:
    """A line-table path as the boundary gate names it; None outside the kernel.

    Since the kernel split (docs/KERNEL-CRATES.md) the line table names a file
    through its crate's manifest directory, `src/kernel/item/../core/syscall/mod.rs`,
    so the path is normalised first."""
    path = posixpath.normpath(path)
    if "src/kernel/core/" in path:
        return path.split("src/kernel/core/", 1)[1]
    # A part's file, named by its repository path as the evidence names it
    # (ledger 12296, A5 (a)): before this, a re-measure dropped the parts'
    # entries, which only S5b's carry had put there.
    import kernel_roots

    for root in kernel_roots.others():
        marker = f"/{root}/"
        at = path.find(marker)
        if path.startswith(root + "/"):
            return kernel_roots.kernel_name(path)
        if at >= 0:
            return kernel_roots.kernel_name(path[at + 1 :])
    return None


def statements_reached(
    table: dict[str, dict[int, list[int]]], executed: list[tuple[int, int]]
) -> set[tuple[str, int]]:
    """Every (file, line) with an address inside an executed block."""

    def was_executed(address: int) -> bool:
        # The sentinel has to sort after every block that starts *at* this
        # address, so it must exceed any end. It was `1 << 62` until
        # 2026-09-26, which is below every higher-half address: on x86-64 and
        # AArch64 a block starting exactly on a statement was skipped, and
        # both read about a third lower than they were. ARMv7-A's 32-bit
        # addresses never met it, which is why it alone looked right.
        index = bisect.bisect_right(executed, (address, 1 << 65))
        # A block starting at or before this address may contain it. Blocks are
        # short, so walking back a few is cheaper than an interval tree.
        for start, end in reversed(executed[max(0, index - 64) : index]):
            if start <= address < end:
                return True
        return False

    reached: set[tuple[str, int]] = set()
    for path, lines in table.items():
        rel = relative(path)
        if rel is None:
            continue
        for line, addresses in lines.items():
            if any(was_executed(address) for address in addresses):
                reached.add((rel, line))
    return reached


def read_floor(path: Path, arch: str | None) -> float:
    """The floor `path` records for `arch`."""
    floors = json.loads(path.read_text(encoding="utf-8"))
    if arch is None or arch not in floors.get("item", {}):
        raise SystemExit(f"{path}: no floor recorded for --arch {arch}")
    return float(floors["item"][arch])



# The cargo profiles a measured kernel can come from, by the directory cargo
# builds it into (target/<triple>/<profile>/ferrix-kernel). `cargo xtask
# coverage` keeps each boot's kernel as ferrix-kernel-<profile>-<digest>.elf.
PROFILES = ("debug", "coverage", "release", "iterate")
KEPT_KERNEL = re.compile(r"ferrix-kernel-(" + "|".join(PROFILES) + r")-[0-9a-f]{16}\.elf")


def profile_of(elf: Path) -> str:
    """The cargo profile that built `elf`, from its path, or exit naming it.

    Until 2026-10-15 any path without `/release/` was reported as the debug
    profile, so a kept copy of a release kernel, whose name says nothing,
    was published as debug. A path that names no profile is refused now, not
    guessed (the certification consultant's ruling, ledger line 1472, B2).
    """
    if elf.parent.name in PROFILES:
        return elf.parent.name
    kept = KEPT_KERNEL.fullmatch(elf.name)
    if kept:
        return kept.group(1)
    raise SystemExit(
        f"{elf}: cannot tell which cargo profile built it: give the ELF where "
        f"cargo wrote it (target/<triple>/<profile>/ferrix-kernel, profile one "
        f"of {', '.join(PROFILES)}) or as `cargo xtask coverage` keeps it "
        f"(ferrix-kernel-<profile>-<16 hex>.elf)"
    )


def one_profile(elves) -> str:
    """The one profile every ELF in `elves` was built in, or exit: a union of
    traces of different profiles' kernels is no one build's coverage."""
    profiles = {profile_of(elf) for elf in elves}
    if len(profiles) != 1:
        raise SystemExit(
            "the traces ran kernels of different profiles: " + ", ".join(sorted(profiles))
        )
    return profiles.pop()


PROFILE_DIR = ROOT / "tools" / "common" / "data" / "profiles"
# rustc as a DWARF producer names itself: `clang LLVM (rustc version 1.99.1
# (58cf8f9c3 2026-10-13))`.
PRODUCER = re.compile(rb"rustc version [0-9][0-9A-Za-z.+-]* \([0-9a-f]{7,40} [0-9]{4}-[0-9]{2}-[0-9]{2}\)")
COMMIT = re.compile(r"[0-9a-f]{40}")
STAMP_KEYS = ("commit", "source_clean", "compiler", "date", "kernel_profile", "kernel_sha256")
# Beside `kernel_sha256` since 2026-12-09 (finding F-141). A stamp written
# before that day lacks it and is still whole when read; one written now has it.
LOADED_KEY = "kernel_loaded_sha256"
PT_LOAD = 1


class NotStamped(Exception):
    """Why a coverage file cannot say what it was measured on."""


def section_bytes(elf: Path, name: str) -> bytes:
    """The bytes of section `name` in `elf`, empty when it has none."""
    output = subprocess.run(
        ["readelf", "-SW", str(elf)], capture_output=True, text=True, check=True
    ).stdout
    for line in output.splitlines():
        # `  [ 9] .debug_str  PROGBITS  0000000000000000 1a2b3c 0d4e5f 01 MS 0 0 1`
        parts = line.replace("[", " ").replace("]", " ").split()
        if len(parts) > 5 and parts[1] == name:
            offset, size = int(parts[4], 16), int(parts[5], 16)
            with elf.open("rb") as image:
                image.seek(offset)
                return image.read(size)
    return b""


def loaded_sha256(elf: Path) -> str:
    """`loaded_digest` of the file `elf`."""
    return loaded_digest(Path(elf).read_bytes(), str(elf))


def loaded_digest(data: bytes, elf: str) -> str:
    """The sha256 over the file bytes of an ELF image's loadable segments:
    the `p_filesz` bytes at `p_offset` of each `PT_LOAD` program header, in
    program-header order. Nothing else goes in: no header, so no address,
    memory size, entry point or segment boundary, and no section a segment
    does not hold. `NotStamped` for a file that is no
    little-endian ELF, has no such segment, or is shorter than a segment
    says. `elf` names the image in the refusal."""
    if data[:4] != b"\x7fELF" or len(data) < 0x34 or data[4] not in (1, 2) or data[5] != 1:
        raise NotStamped(f"{elf} is no little-endian ELF file, so it has no loaded bytes to hash")
    try:
        if data[4] == 2:
            (phoff,) = struct.unpack_from("<Q", data, 0x20)
            phentsize, phnum = struct.unpack_from("<HH", data, 0x36)
            header, fields = "<IIQQQQ", (0, 2, 5)  # p_type, p_offset, p_filesz
        else:
            (phoff,) = struct.unpack_from("<I", data, 0x1C)
            phentsize, phnum = struct.unpack_from("<HH", data, 0x2A)
            header, fields = "<IIIII", (0, 1, 4)
    except struct.error:
        # An ELF64 file of 52 to 57 bytes passes the length asked above and
        # is shorter than its own header (ledger 11206, X3).
        raise NotStamped(f"{elf} is shorter than its ELF header, so it has no loaded bytes to hash") from None
    digest, segments = hashlib.sha256(), 0
    for index in range(phnum):
        at = phoff + index * phentsize
        if at + struct.calcsize(header) > len(data):
            raise NotStamped(f"{elf}: program header {index} lies outside the file")
        entry = struct.unpack_from(header, data, at)
        kind, offset, size = (entry[field] for field in fields)
        if kind != PT_LOAD:
            continue
        if offset + size > len(data):
            raise NotStamped(f"{elf}: loadable segment {index} runs past the end of the file")
        digest.update(data[offset : offset + size])
        segments += 1
    if not segments:
        raise NotStamped(f"{elf} has no loadable segment, so no loaded bytes to hash")
    return digest.hexdigest()


def compilers_of(elf: Path) -> set[str]:
    """Every rustc the image's debug information names as a producer."""
    return {found.decode("ascii") for found in PRODUCER.findall(section_bytes(elf, ".debug_str"))}


def kernel_profiles() -> set[str]:
    """The names a kernel profile can have: the profile files, and `none`."""
    return {path.stem for path in PROFILE_DIR.glob("*.toml")} | {"none"}


def stamp(commit, source_clean, compilers, date, kernel_profile, profiles, digest, changed=(), loaded=None) -> dict:
    """The `measured_on` object, or `NotStamped` naming the part that is missing.
    `loaded` is the digest of the loaded bytes (`loaded_sha256`); None leaves
    the field out, which only a stamp read back from an older file does."""
    if not isinstance(commit, str) or not COMMIT.fullmatch(commit):
        raise NotStamped("no commit: `git rev-parse HEAD` gave none where this ran")
    if not isinstance(source_clean, bool):
        raise NotStamped("`git status` did not say whether the tree was as committed")
    if source_clean == bool(changed):
        raise NotStamped("`git status` said the tree was changed and named no file, or the reverse")
    if len(compilers) != 1:
        raise NotStamped(
            "the kernels' debug information names "
            + (", ".join(sorted(compilers)) if compilers else "no rustc")
            + " as producer, and exactly one compiler is wanted"
        )
    if not kernel_profile:
        raise NotStamped(
            "no --kernel-profile: say which profile of tools/common/data/profiles/ the "
            "kernels were built from (`none` for an ad-hoc build)"
        )
    if kernel_profile not in profiles:
        raise NotStamped(
            f"--kernel-profile {kernel_profile}: the profiles are {', '.join(sorted(profiles))}"
        )
    if not isinstance(digest, str) or not re.fullmatch(r"[0-9a-f]{64}", digest):
        raise NotStamped("no sha256 of the reference kernel")
    if not isinstance(date, str) or not re.fullmatch(r"\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z", date):
        raise NotStamped("no date")
    if loaded is not None and (not isinstance(loaded, str) or not re.fullmatch(r"[0-9a-f]{64}", loaded)):
        raise NotStamped("the sha256 of the reference kernel's loaded bytes is not one")
    written = {
        "commit": commit,
        "source_clean": source_clean,
        "compiler": next(iter(compilers)),
        "date": date,
        "kernel_profile": kernel_profile,
        "kernel_sha256": digest,
    }
    if loaded is not None:
        written[LOADED_KEY] = loaded
    if not source_clean:
        written["source_changed"] = sorted(changed)
    return written


def stamp_problem(written, written_now: bool = False) -> str | None:
    """What is wrong with a `measured_on` object as a file would carry it, or
    None for a whole one. A stamp read back may lack the loaded bytes' digest
    (it was written before 2026-12-09); one about to be written
    (`written_now`) may not."""
    if not isinstance(written, dict):
        return "it has no `measured_on` object"
    missing = [key for key in (*STAMP_KEYS, *((LOADED_KEY,) if written_now else ())) if key not in written]
    if missing:
        return "its `measured_on` lacks " + ", ".join(missing)
    try:
        stamp(
            written["commit"],
            written["source_clean"],
            {written["compiler"]} if isinstance(written["compiler"], str) and PRODUCER.fullmatch(written["compiler"].encode()) else set(),
            written["date"],
            written["kernel_profile"],
            {written["kernel_profile"]} if isinstance(written["kernel_profile"], str) else set(),
            written["kernel_sha256"],
            written.get("source_changed", ()),
            # A key that is there and null is a broken stamp, not an old one.
            "" if LOADED_KEY in written and written[LOADED_KEY] is None else written.get(LOADED_KEY),
        )
    except NotStamped as why:
        return f"its `measured_on` is not whole: {why}"
    return None


def write_measured(path: Path, document: dict, render=None) -> None:
    """Write `document` to `path`, or exit: the one place a file that states
    what it was measured on is written, and it writes none without a whole
    stamp. `render` turns the document into the file's text; JSON, indented by
    two, when not given."""
    problem = stamp_problem(document.get("measured_on"), written_now=True)
    if problem:
        raise SystemExit(
            f"coverage: not written: {path}: {problem}. A coverage file names the commit, the "
            "compiler, the date, the kernel profile and the kernel's two digests it was measured "
            "on, or it is not written (F-134, F-141)."
        )
    path.write_text(render(document) if render else json.dumps(document, indent=2) + "\n")


# Where a file may be written, per script: the function, and the receiver of the
# call as the source has it. Everything else that writes a file fails the
# self-test. decision-coverage.py's `--branches` is a work list of branches to
# look at, written beside the evidence and never committed as it.
WRITERS = {
    "coverage-report.py": {("write_measured", "path")},
    "decision-coverage.py": {("main", "args.branches")},
}
WRITES = ("write_text", "write_bytes", "dump", "writelines")


def unstamped_writes(name: str, source: str) -> list[str]:
    """Each place in `source` that writes a file other than through
    `write_measured`, or hands `write_measured` a document with no
    `measured_on` key. `name` is the script's file name, for `WRITERS`."""
    found: list[str] = []
    tree = ast.parse(source)
    for function in [node for node in ast.walk(tree) if isinstance(node, ast.FunctionDef)]:
        if function.name == "self_test":
            continue  # it hands the writer broken documents, in a scratch directory
        for node in ast.walk(function):
            if not isinstance(node, ast.Call):
                continue
            called = node.func
            if isinstance(called, ast.Attribute) and called.attr in WRITES:
                receiver = ast.unparse(called.value)
                if (function.name, receiver) not in WRITERS.get(name, set()):
                    found.append(f"{name}: {function.name} writes a file by {receiver}.{called.attr}, not through write_measured")
            elif isinstance(called, ast.Name) and called.id == "open":
                mode = [ast.unparse(a) for a in node.args[1:2]] + [ast.unparse(k.value) for k in node.keywords if k.arg == "mode"]
                if any(letter in text for text in mode for letter in "wax+"):
                    found.append(f"{name}: {function.name} opens a file for writing, not through write_measured")
            elif (isinstance(called, ast.Name) and called.id == "write_measured") or (
                isinstance(called, ast.Attribute) and called.attr == "write_measured"
            ):
                document = node.args[1] if len(node.args) > 1 else None
                keys = (
                    [key.value for key in document.keys if isinstance(key, ast.Constant)]
                    if isinstance(document, ast.Dict)
                    else []
                )
                if "measured_on" not in keys:
                    found.append(f"{name}: {function.name} hands write_measured a document with no `measured_on` key")
    return found


def gathered(reference: Path, elves, kernel_profile: str | None) -> dict:
    """The stamp of a file written now from `reference` and `elves`, read from
    the tree and the images, or `NotStamped`. gen-built-checks.py stamps its
    record with it too."""

    def git(*arguments: str) -> str | None:
        ran = subprocess.run(["git", "-C", str(ROOT), *arguments], capture_output=True, text=True)
        return ran.stdout if ran.returncode == 0 else None

    commit = git("rev-parse", "HEAD")
    status = git("status", "--porcelain", "--untracked-files=no", "--", ".", ":(exclude)docs/certification")
    compilers: set[str] = set()
    for elf in {Path(elf).resolve() for elf in [reference, *elves]}:
        compilers |= compilers_of(elf)
    # `XY path`, or `XY old -> new` for a rename: the path as it is now.
    changed = [line[3:].split(" -> ")[-1] for line in (status or "").splitlines() if line.strip()]
    return stamp(
        commit.strip() if commit else None,
        None if status is None else not changed,
        compilers,
        datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        kernel_profile,
        kernel_profiles(),
        hashlib.sha256(Path(reference).read_bytes()).hexdigest(),
        changed,
        loaded_sha256(Path(reference)),
    )


def measured_on(reference: Path, elves, kernel_profile: str | None) -> dict:
    """What a file written now says it was measured on, or exit saying which
    part is missing: an unstamped figure is not written."""
    try:
        return gathered(reference, elves, kernel_profile)
    except NotStamped as why:
        raise SystemExit(
            f"coverage: not written: {why}. A coverage file names the commit, the compiler, "
            "the date and the kernel profile it was measured on, or it is not written (F-134)."
        ) from None


def crafted_elf(bits: int, segments, extra: bytes = b"", note: bool = True) -> bytes:
    """A little-endian ELF file of `bits` with one PT_LOAD per item of
    `segments` (its file bytes), a PT_NOTE between them when `note`, and
    `extra` after everything, in no segment."""
    wide = bits == 64
    ehsize, phentsize = (64, 56) if wide else (52, 32)
    kinds = []
    for index, body in enumerate(segments):
        kinds.append((PT_LOAD, body))
        if note and index == 0:
            kinds.append((4, b"note"))
    at = ehsize + phentsize * len(kinds)
    headers, bodies = b"", b""
    for kind, body in kinds:
        if wide:
            headers += struct.pack("<IIQQQQQQ", kind, 5, at, 0x1000, 0x1000, len(body), len(body) + 16, 0x1000)
        else:
            headers += struct.pack("<IIIIIIII", kind, at, 0x1000, 0x1000, len(body), len(body) + 16, 5, 0x1000)
        bodies += body
        at += len(body)
    ident = b"\x7fELF" + bytes([2 if wide else 1, 1, 1]) + bytes(9)
    if wide:
        head = ident + struct.pack("<HHIQQQIHHHHHH", 2, 183, 1, 0x1000, ehsize, 0, 0, ehsize, phentsize, len(kinds), 0, 0, 0)
    else:
        head = ident + struct.pack("<HHIIIIIHHHHHH", 2, 40, 1, 0x1000, ehsize, 0, 0, ehsize, phentsize, len(kinds), 0, 0, 0)
    return head + headers + bodies + extra


def loaded_self_test() -> int:
    """`loaded_digest` on crafted images: it is the digest of the PT_LOAD
    file bytes in order, moves with them alone, and refuses what has none."""
    first, second = b"text of the kernel", b"data\0\1\2"
    wanted = hashlib.sha256(first + second).hexdigest()
    failed = 0

    def digest_of(image: bytes):
        try:
            return loaded_digest(image, "the crafted image")
        except NotStamped as why:
            return why

    for bits in (64, 32):
        plain = crafted_elf(bits, [first, second])
        cases = [
            ("the two segments in order", plain, wanted),
            ("other bytes outside every segment", crafted_elf(bits, [first, second], extra=b"/build/elsewhere"), wanted),
            ("no note between them", crafted_elf(bits, [first, second], note=False), wanted),
            ("the segments the other way round", crafted_elf(bits, [second, first]), hashlib.sha256(second + first).hexdigest()),
            ("one byte of a segment changed", crafted_elf(bits, [first, second[:-1] + b"\3"]), hashlib.sha256(first + second[:-1] + b"\3").hexdigest()),
        ]
        for name, image, expected in cases:
            if digest_of(image) != expected:
                print(f"coverage-report: self-test: loaded bytes, ELF{bits}, {name}: read {digest_of(image)}")
                failed += 1
        if digest_of(crafted_elf(bits, [first, second])) == digest_of(crafted_elf(bits, [first, second[:-1] + b"\3"])):
            print(f"coverage-report: self-test: loaded bytes, ELF{bits}: a changed segment kept its digest")
            failed += 1
        refusals = [
            ("a file cut short", plain[: len(plain) - 4], "runs past the end"),
            ("no loadable segment", crafted_elf(bits, []), "no loadable segment"),
            ("big-endian", plain[:5] + b"\2" + plain[6:], "no little-endian ELF"),
            ("a file that ends inside its header", plain[:0x35], "shorter than its ELF header" if bits == 64 else "lies outside the file"),
        ]
        for name, image, expected in refusals:
            if expected not in str(digest_of(image)):
                print(f"coverage-report: self-test: loaded bytes, ELF{bits}, {name}: not refused: {digest_of(image)}")
                failed += 1
    if "no little-endian ELF" not in str(digest_of(b"not an image at all, only text that is long enough to hold a header")):
        print("coverage-report: self-test: loaded bytes: a text file was hashed")
        failed += 1
    return failed


def self_test() -> int:
    """The stamp's refusals, planted: each missing part refuses, and the whole stamp passes."""
    good = {
        "commit": "0123456789abcdef0123456789abcdef01234567",
        "source_clean": True,
        "compilers": {"rustc version 1.99.1 (58cf8f9c3 2026-10-13)"},
        "date": "2026-12-09T00:00:00Z",
        "kernel_profile": "present",
        "profiles": {"present", "max", "none"},
        "digest": "ab" * 32,
        "loaded": "cd" * 32,
    }
    failed = 0
    whole = stamp(**good)
    if tuple(whole) != (*STAMP_KEYS, LOADED_KEY) or whole["compiler"] != "rustc version 1.99.1 (58cf8f9c3 2026-10-13)":
        print(f"coverage-report: self-test: the whole stamp is not as documented: {whole}")
        failed += 1
    producers = PRODUCER.findall(
        b"\0clang LLVM (rustc version 1.99.1 (58cf8f9c3 2026-10-13))\0GNU AS 2.44\0"
        b"clang LLVM (rustc version 1.95.0 (59807616e 2026-04-14))\0rustc version unknown\0"
    )
    if len(producers) != 2:
        print(f"coverage-report: self-test: two producers planted, read {producers}")
        failed += 1
    dirty = stamp(**{**good, "source_clean": False, "changed": ["src/kernel/core/mm.rs", "Cargo.lock"]})
    if tuple(dirty) != (*STAMP_KEYS, LOADED_KEY, "source_changed") or dirty["source_changed"] != ["Cargo.lock", "src/kernel/core/mm.rs"]:
        print(f"coverage-report: self-test: a changed tree's stamp does not name its files: {dirty}")
        failed += 1
    plants = [
        ("no commit", {"commit": None}, "no commit"),
        ("a changed tree with no file named", {"source_clean": False}, "named no file"),
        ("a clean tree with a file named", {"changed": ["Cargo.lock"]}, "named no file"),
        ("a short commit", {"commit": "0123456"}, "no commit"),
        ("a tree git said nothing of", {"source_clean": None}, "git status"),
        ("no compiler in the images", {"compilers": set()}, "no rustc"),
        ("two compilers", {"compilers": good["compilers"] | {"rustc version 1.95.0 (59807616e 2026-04-14)"}}, "exactly one"),
        ("no kernel profile", {"kernel_profile": None}, "no --kernel-profile"),
        ("a profile there is no file of", {"kernel_profile": "fastest"}, "the profiles are"),
        ("no digest", {"digest": ""}, "no sha256"),
        ("no date", {"date": "today"}, "no date"),
        ("a loaded digest that is none", {"loaded": "1efbab51"}, "loaded bytes is not one"),
    ]
    # A stamp of before the loaded bytes' digest: whole when read back, and
    # not what a file written now may carry. A null in its place is broken.
    older = stamp(**{**good, "loaded": None})
    if tuple(older) != STAMP_KEYS or stamp_problem(older) is not None:
        print(f"coverage-report: self-test: a stamp without the loaded digest is not read as whole: {stamp_problem(older)}")
        failed += 1
    if "lacks kernel_loaded_sha256" not in (stamp_problem(older, written_now=True) or ""):
        print("coverage-report: self-test: a stamp without the loaded digest could be written now")
        failed += 1
    if "loaded bytes is not one" not in (stamp_problem({**whole, LOADED_KEY: None}) or ""):
        print("coverage-report: self-test: a null loaded digest was read as whole")
        failed += 1
    failed += loaded_self_test()
    for name, change, expected in plants:
        try:
            stamp(**{**good, **change})
        except NotStamped as why:
            if expected in str(why):
                continue
            print(f"coverage-report: self-test: {name}: refused for another reason: {why}")
        else:
            print(f"coverage-report: self-test: {name}: a stamp was written")
        failed += 1

    # The writer: a document with no whole stamp leaves no file behind.
    documents = [
        ("a document with no stamp", {"arch": "aarch64"}),
        ("a stamp that is null", {"measured_on": None}),
        ("a stamp with no kernel profile", {"measured_on": {k: v for k, v in whole.items() if k != "kernel_profile"}}),
        ("a stamp with a short commit", {"measured_on": {**whole, "commit": "0123456"}}),
        ("a stamp with no compiler in it", {"measured_on": {**whole, "compiler": "rustc"}}),
        ("a stamp of a changed tree naming no file", {"measured_on": {**whole, "source_clean": False}}),
        ("a stamp without the loaded bytes' digest", {"measured_on": older}),
    ]
    with tempfile.TemporaryDirectory() as scratch:
        for name, document in documents:
            target = Path(scratch) / "refused.json"
            try:
                write_measured(target, document)
            except SystemExit as why:
                if "not written" in str(why) and not target.exists():
                    continue
                print(f"coverage-report: self-test: {name}: refused, and a file or another reason: {why}")
            else:
                print(f"coverage-report: self-test: {name}: was written")
            failed += 1
        target = Path(scratch) / "written.json"
        write_measured(target, {"arch": "aarch64", "measured_on": whole})
        if json.loads(target.read_text()).get("measured_on") != whole:
            print("coverage-report: self-test: a stamped document was not written as given")
            failed += 1
        write_measured(target, {"arch": "aarch64", "measured_on": dirty})
        if json.loads(target.read_text()).get("measured_on") != dirty:
            print("coverage-report: self-test: a changed tree's stamped document was not written as given")
            failed += 1

    # The source: nothing here or in decision-coverage.py writes a file but
    # through the writer, and each document handed to it has the key.
    here = Path(__file__).resolve().parent
    writers = 0
    for script in ("coverage-report.py", "decision-coverage.py"):
        source = (here / script).read_text(encoding="utf-8")
        for problem in unstamped_writes(script, source):
            print(f"coverage-report: self-test: {problem}")
            failed += 1
        writers += sum(
            1
            for function in ast.walk(ast.parse(source))
            if isinstance(function, ast.FunctionDef) and function.name != "self_test"
            for node in ast.walk(function)
            if isinstance(node, ast.Call) and ast.unparse(node.func).split(".")[-1] == "write_measured"
        )
    if writers != 3:
        print(f"coverage-report: self-test: {writers} calls of write_measured found; three files are written")
        failed += 1
    crafted = [
        ("a direct write", "def main():\n    args.json.write_text(text)\n", "writes a file by args.json.write_text"),
        ("a dump", "def main():\n    json.dump(document, handle)\n", "writes a file by json.dump"),
        ("an open for writing", "def main():\n    open(path, 'w')\n", "opens a file for writing"),
        ("a document with no key", "def main():\n    write_measured(path, {'arch': arch})\n", "no `measured_on` key"),
        ("a document built elsewhere", "def main():\n    cov.write_measured(path, document)\n", "no `measured_on` key"),
    ]
    for name, source, expected in crafted:
        if not any(expected in problem for problem in unstamped_writes("coverage-report.py", source)):
            print(f"coverage-report: self-test: did not fire: {name}")
            failed += 1
    if unstamped_writes("coverage-report.py", "def main():\n    write_measured(path, {'measured_on': on})\n    open(path)\n"):
        print("coverage-report: self-test: a stamped write and a read were refused")
        failed += 1
    if failed:
        return 1
    print(
        f"coverage-report: self-test: the whole stamp passed and {len(plants)} plants were REFUSED; the "
        f"writer left no file for {len(documents)} unstamped documents; {writers} writes in two scripts "
        f"go through it and {len(crafted)} crafted ones FIRED; the loaded bytes' digest was right on "
        "crafted ELF64 and ELF32 images and refused nine that have none"
    )
    return 0


def format_lines(numbers) -> str:
    """`1-3, 7`: the form carry-coverage.py reads and writes."""
    numbers = sorted(set(numbers))
    parts, i = [], 0
    while i < len(numbers):
        j = i
        while j + 1 < len(numbers) and numbers[j + 1] == numbers[j] + 1:
            j += 1
        parts.append(str(numbers[i]) if i == j else f"{numbers[i]}-{numbers[j]}")
        i = j + 1
    return ", ".join(parts)

def main() -> int:
    if "--self-test" in sys.argv[1:]:
        return self_test()
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--drcov",
        type=Path,
        required=True,
        nargs="+",
        help="one or more traces; coverage is the union, as a test suite's is",
    )
    parser.add_argument("--elf", type=Path, required=True)
    parser.add_argument(
        "--slide",
        type=lambda text: int(text, 16),
        default=None,
        help="how far KASLR moved the kernel, in hex, for every trace; by "
        "default each trace's own `<trace>.slide`, or 0 without one",
    )
    parser.add_argument("--json", type=Path, help="write the per-file detail here")
    parser.add_argument(
        "--residual",
        type=Path,
        help="write every unreached statement in the item here, by file and "
        "line. DO-178C wants each one either driven by a test or justified "
        "as unreachable, and neither can start from a percentage.",
    )
    parser.add_argument(
        "--min-item",
        type=float,
        default=None,
        help="fail below this percent covered in the certified item",
    )
    parser.add_argument(
        "--floor",
        type=Path,
        help="as --min-item, with the figure this file records for --arch",
    )
    parser.add_argument(
        "--arch",
        help="the architecture measured, recorded in --json and --residual",
    )
    parser.add_argument(
        "--kernel-profile",
        help="the profile in tools/common/data/profiles/ the kernels were built "
        "from (`none` for an ad-hoc build), recorded in --json and --residual, "
        "which are not written without it",
    )
    args = parser.parse_args()
    if args.floor is not None:
        args.min_item = read_floor(args.floor, args.arch)

    gate = load_gate()
    manifest = gate.load_manifest()
    ring_of, _, _ = gate.classify(manifest, gate.kernel_files())

    # Each trace with the ELF its boot ran: the one its sidecar names, or
    # `--elf`. Grouped, so that each build's line table is read once.
    by_elf: dict[Path, list[Path]] = defaultdict(list)
    for trace in args.drcov:
        by_elf[kernel_of(trace, args.elf)].append(trace)
    profile = one_profile([args.elf, *by_elf])
    # Before the long work, so that a file that could not be written is
    # refused at once and not after the suite's traces were read.
    written_on = (
        measured_on(args.elf, by_elf, args.kernel_profile)
        if args.json or args.residual
        else None
    )

    # The union across traces: a statement reached by any test in the suite is
    # a covered statement, which is how every coverage tool aggregates a run.
    # Keyed by (file, line) rather than by address, because the builds differ.
    reached: set[tuple[str, int]] = set()
    blocks_executed = 0
    blocks_in_image = 0
    table = None
    for elf, traces in by_elf.items():
        low, high = elf_text_range(elf)
        ranges: set[tuple[int, int]] = set()
        for trace in traces:
            found = read_drcov(trace)
            blocks_executed += len(found)
            # Reconstructed against where the image ran, then moved back to
            # where it was linked, which is what the line table is in.
            slide = trace_slide(trace, args.slide)
            for low32, size in found:
                start = reconstruct(low32, low + slide, high + slide)
                if start is not None:
                    start -= slide
                    ranges.add((start, start + max(size, 1)))
            print(
                f"coverage: {trace.name}: {len(found)} blocks, slide {slide:#x}, "
                f"kernel {elf.name}"
            )
        blocks_in_image += len(ranges)
        elf_table = read_line_table(elf)
        reached |= statements_reached(elf_table, sorted(ranges))
        if elf.resolve() == args.elf.resolve():
            table = elf_table

    if table is None:
        table = read_line_table(args.elf)

    totals: dict[str, dict[str, int]] = defaultdict(lambda: {"total": 0, "hit": 0})
    per_file: dict[str, dict[str, int]] = {}
    residual: dict[str, dict] = {}
    verification: dict[str, dict] = {}

    for path, lines in table.items():
        rel = relative(path)
        if rel is None:
            continue
        ring = ring_of.get(rel)
        if ring is None:
            continue
        kind = "test" if gate.is_test_file(rel, manifest) else "product"
        if kind == "test":
            # A check's own statements are not the item's coverage, and are
            # counted apart: they say which checks this run executed, the
            # run-time half of docs/certification/TRACEABILITY.md.
            verification[rel] = {
                "ring": ring,
                "reached": format_lines(line for line in lines if (rel, line) in reached),
            }
            continue

        total = hit = 0
        missed: list[int] = []
        for line in lines:
            total += 1
            if (rel, line) in reached:
                hit += 1
            else:
                missed.append(line)

        totals[ring]["total"] += total
        totals[ring]["hit"] += hit
        per_file[rel] = {"ring": ring, "total": total, "hit": hit}
        if missed:
            residual[rel] = {"ring": ring, "lines": sorted(missed)}

    print(f"coverage: {blocks_executed} basic blocks executed, "
          f"{blocks_in_image} inside the kernel images ({profile} profile)")
    print("coverage: statements reached, by certification ring")

    item_total = item_hit = 0
    for ring in ("core", "item", "load"):
        total = totals[ring]["total"]
        hit = totals[ring]["hit"]
        if not total:
            continue
        if ring in ("core", "item"):
            item_total += total
            item_hit += hit
        print(f"  {ring:<6} {hit:>6} / {total:<6} {100.0 * hit / total:5.1f}%")

    if item_total:
        share = 100.0 * item_hit / item_total
        print(f"  {'':<6} {'-' * 20}")
        print(f"  certified item  {item_hit} / {item_total}  {share:.1f}%")

    # The statements as item anchors on the measured tree (COVERAGE-ANCHORS.md,
    # tools/common/gen/evidence.py). A measured line with no code, or in no
    # item, is refused, named: the line table put an instruction there, and
    # no anchor can say which statement it was (ledger 12296, A1, A6).
    import evidence

    tree = evidence.Tree()
    refused: list[str] = []
    if args.json:
        anchored_checks, dropped = evidence.to_anchors(
            "coverage", {"verification": dict(sorted(verification.items()))}, tree
        )
        refused += dropped
    if args.residual:
        inside = {k: v for k, v in residual.items() if v["ring"] in ("core", "item")}
        anchored_residual, dropped = evidence.to_anchors("residual", {"files": inside}, tree)
        refused += dropped
    if refused:
        for line in refused:
            print(f"coverage: measured, but no item anchors it: {line}", file=sys.stderr)
        raise SystemExit("coverage: not written: a measured statement has no item anchor (COVERAGE-ANCHORS.md §3)")

    if args.json:
        write_measured(
            args.json,
            {
                "arch": args.arch,
                "profile": profile,
                "measured_on": written_on,
                "traces": len(args.drcov),
                "blocks_executed": blocks_executed,
                "blocks_in_image": blocks_in_image,
                "rings": {k: dict(v) for k, v in totals.items()},
                "files": per_file,
                "verification": anchored_checks["verification"],
                "format": evidence.FORMAT,
            },
            render=evidence.dump,
        )
        print(f"coverage: per-file detail in {args.json}")

    if args.residual:
        count = sum(len(v["lines"]) for v in inside.values())
        write_measured(
            args.residual,
            {
                "//": [
                    "Every statement in the certified item that the measured",
                    "runs did not reach. DO-178C table A-7 wants each either",
                    "covered by a requirements-based test or justified as",
                    "unreachable defensive code; this is the list that work",
                    "starts from. A percentage cannot be argued with.",
                ],
                "arch": args.arch,
                "profile": profile,
                "measured_on": written_on,
                "unreached": count,
                "files": anchored_residual["files"],
                "format": evidence.FORMAT,
            },
            render=evidence.dump,
        )
        print(f"coverage: {count} unreached statements listed in {args.residual}")

    if args.min_item is not None and item_total:
        if share < args.min_item:
            print(
                f"coverage: {share:.1f}% of the certified item, below the "
                f"{args.min_item:.1f}% this gate requires",
                file=sys.stderr,
            )
            return 1
        print(f"coverage: at or above the {args.min_item:.1f}% floor")

    return 0


if __name__ == "__main__":
    sys.exit(main())
