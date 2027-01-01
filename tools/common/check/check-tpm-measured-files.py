#!/usr/bin/env python3
"""Every boot-archive path the kernel names is classed for a TPM-sealed secret.

docs/microkernel/TPM-SEALED-KEYS.md §3 (ledger 11632 T3; ids
L.bootpolicy.13-17): a TPM-sealed secret's policy covers PCR 9, which the
loader extends with the kernel, the command line, the boot description and the
partition manager, not the archive whole. That is sound only while every file
of the archive the kernel or the manager reads is measured, named by digest in
the description, or unable to change the TPM's isolation. This check holds the
list: it reads every byte-string literal that looks like an archive path
(`b"sbin/..."`, `b"/etc/..."`, `b".ferrix/..."`, ...) in the Rust files of
every kernel source root (`kernel_roots.py`) and of the partition manager, and
refuses

  * a path tools/common/data/tpm-measured-files.toml does not class,
  * an entry of that file no source names any more,
  * an entry twice, or with a class it does not know, or with no reason;

and, since a path built at run time is no literal (ledger 11645 C1), every
call of an archive lookup (`file_named`, `sealed_file`, `read_file`) whose path
argument, its last, is neither a byte-string literal nor an upper-case
constant: each such call site, by file, enclosing function and argument text,
with how many there are (ledger 11671 K1), must be a `[[call]]`
of the list, classed by where its path comes from (a row's image path:
digest; the drivers' MANIFEST: isolated; a public data file: public; a
check's own: check; a helper passing on its caller's: forward), and none
may be stale.

So a file the kernel comes to read fails the build until it is classed.

`--self-test` plants each failure in a scratch tree and requires the refusal:
the negative control.

Usage:  python3 tools/common/check/check-tpm-measured-files.py [--self-test]
"""

from __future__ import annotations

import argparse
import pathlib
import re
import sys
import tempfile
import tomllib

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import kernel_roots  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parents[3]
LIST = pathlib.Path("tools/common/data/tpm-measured-files.toml")
MANAGER = "src/user/system/native/partmgr"
TOOL = "check-tpm-measured-files"
CLASSES = {"measured", "digest", "isolated", "check", "left-out", "unmeasured"}
CALL_CLASSES = {"digest", "isolated", "public", "check", "forward"}
# A call of an archive lookup; a definition (`fn read_file(`) is not one.
CALL = re.compile(r"(?<!fn )\b(file_named|sealed_file|read_file)\s*\(")
CONSTANT = re.compile(r"[A-Z][A-Z0-9_]*")
# A byte-string literal whose text starts like a path in the archive.
PATH = re.compile(rb'b"(/?(?:sbin|bin|lib|etc|usr|\.ferrix)(?:/[^"\\]*)?)"')


def named_paths(root: pathlib.Path, sources: list[str]) -> dict[str, list[str]]:
    """Each archive-like path literal under `sources`, with the files naming it."""
    found: dict[str, list[str]] = {}
    walked = []
    for base in sources:
        for source in sorted((root / base).rglob("*.rs")):
            walked.append(source)
            text = source.read_bytes()
            for match in PATH.finditer(text):
                path = match.group(1).decode("utf-8", "replace")
                found.setdefault(path, []).append(str(source.relative_to(root)))
    if root == ROOT:
        kernel_roots.note_walked(TOOL, walked)
    return found


def last_argument(text: str, open_at: int) -> str | None:
    """The last top-level argument of the call whose `(` is at `open_at`,
    whitespace squeezed; None if the parentheses never close."""
    depth = 0
    start = open_at + 1
    last = start
    for at in range(open_at, len(text)):
        char = text[at]
        if char in "([{":
            depth += 1
        elif char in ")]}":
            depth -= 1
            if depth == 0:
                return " ".join(text[last:at].split()).rstrip(",").strip()
        elif char == "," and depth == 1:
            last = at + 1
    return None


PARTS = "{parts}"


def listed_name(repo_path: str, parts: str | None) -> str:
    """A file's name in the list: under the kernel's parts' place it is written
    from `{parts}`, so the list names no place kernel_source_roots holds."""
    if parts and repo_path.startswith(parts + "/"):
        return PARTS + repo_path[len(parts):]
    return repo_path


FUNCTION = re.compile(r"\bfn\s+([A-Za-z_][A-Za-z0-9_]*)")


def enclosing_function(text: str, at: int) -> str:
    """The name of the last `fn` declared before `at`: the function a call
    at `at` is in (a closure's calls are its function's), or `-` for none."""
    names = FUNCTION.findall(text, 0, at)
    return names[-1] if names else "-"


def computed_calls(
    root: pathlib.Path, sources: list[str], parts: str | None = None
) -> dict[tuple[str, str, str], int]:
    """Each lookup call whose path argument is not a literal or a constant,
    counted: (file as the list names it, enclosing function, argument text)."""
    found: dict[tuple[str, str, str], int] = {}
    for base in sources:
        for source in sorted((root / base).rglob("*.rs")):
            text = source.read_text(encoding="utf-8", errors="replace")
            for match in CALL.finditer(text):
                argument = last_argument(text, match.end() - 1)
                if argument is None or argument.startswith('b"'):
                    continue
                if CONSTANT.fullmatch(argument):
                    continue
                key = (
                    listed_name(source.relative_to(root).as_posix(), parts),
                    enclosing_function(text, match.start()),
                    argument,
                )
                found[key] = found.get(key, 0) + 1
    return found


def call_problems(
    listed: dict, root: pathlib.Path, sources: list[str], parts: str | None
) -> list[str]:
    """The `[[call]]` entries against the computed lookups in the sources: each
    keyed by file, enclosing function and argument text, with how many such
    calls there are (ledger 11671 K1), so a second call like one classed fails."""
    out: list[str] = []
    classed: dict[tuple[str, str, str], int] = {}
    for entry in listed.get("call", []):
        key = (
            str(entry.get("file", "")),
            str(entry.get("function", "")),
            str(entry.get("argument", "")),
        )
        if not all(key):
            out.append(f"{LIST}: a call entry with no file, function or argument")
            continue
        where = f"{key[2]!r} in {key[0]}'s {key[1]}"
        if key in classed:
            out.append(f"{LIST}: the call {where} is listed twice")
        count = entry.get("count")
        if not isinstance(count, int) or isinstance(count, bool) or count < 1:
            out.append(f"{LIST}: the call {where} has no count of one or more")
            count = 0
        if entry.get("class") not in CALL_CLASSES:
            out.append(
                f"{LIST}: the call {where} has class {entry.get('class')!r}, "
                f"not one of {sorted(CALL_CLASSES)}"
            )
        if not str(entry.get("why", "")).strip():
            out.append(f"{LIST}: the call {where} gives no reason")
        classed[key] = count
    computed = computed_calls(root, sources, parts)
    for key in sorted(set(computed) | set(classed)):
        file, function, argument = key
        made, listed_count = computed.get(key, 0), classed.get(key)
        if listed_count is None:
            out.append(
                f"{file} looks up an archive path from {argument!r} in {function}, "
                f"a call not classed in {LIST}"
            )
        elif made == 0:
            out.append(f"{LIST}: the call {argument!r} in {file}'s {function} is made by no source any more")
        elif made != listed_count:
            out.append(
                f"{file} looks up an archive path from {argument!r} in {function} {made} times, "
                f"and {LIST} classes {listed_count}"
            )
    return out


def problems(root: pathlib.Path, sources: list[str], parts: str | None = None) -> list[str]:
    """What is wrong with the list against the sources, in words."""
    out: list[str] = []
    try:
        listed = tomllib.loads((root / LIST).read_text())
    except (OSError, tomllib.TOMLDecodeError) as error:
        return [f"{LIST}: {error}"]
    entries = listed.get("file", [])
    classed: dict[str, str] = {}
    for entry in entries:
        path = entry.get("path")
        if not isinstance(path, str) or not path:
            out.append(f"{LIST}: an entry with no path")
            continue
        if path in classed:
            out.append(f"{LIST}: {path} is listed twice")
        if entry.get("class") not in CLASSES:
            out.append(f"{LIST}: {path} has class {entry.get('class')!r}, not one of {sorted(CLASSES)}")
        if not str(entry.get("why", "")).strip():
            out.append(f"{LIST}: {path} gives no reason")
        classed[path] = str(entry.get("class"))
    named = named_paths(root, sources)
    for path, naming in sorted(named.items()):
        if path not in classed:
            out.append(
                f"{path} is named by {', '.join(sorted(set(naming)))} and not classed in {LIST}"
            )
    # A path only left out is safe in the one file that leaves it out: a reader is another.
    for entry in entries:
        path, only = entry.get("path"), entry.get("only_in")
        if entry.get("class") != "left-out":
            continue
        if not only:
            out.append(f"{LIST}: {path} is left out by no file it names (only_in)")
        for source in sorted(set(named.get(path, [])) - {only}):
            out.append(f"{path} is classed as only left out by {only}, and {source} names it")
    for path in sorted(classed):
        if path not in named:
            out.append(f"{LIST}: {path} is named by no source any more")
    out.extend(call_problems(listed, root, sources, parts))
    return out


def self_test() -> int:
    """Plant each failure; every one must be refused."""
    good_list = (
        '[[file]]\npath = "sbin/partmgr"\nclass = "measured"\nwhy = "event 4"\n'
    )
    good_source = 'const MANAGER_PATH: &[u8] = b"sbin/partmgr";\n'
    good_call = (
        '[[call]]\nfile = "kernel-root/boot.rs"\nfunction = "start"\n'
        'argument = "row.image()"\ncount = 1\nclass = "digest"\nwhy = "a row image, by its digest"\n'
    )
    cases = {
        "a clean tree": (good_list, good_source, False),
        "an unclassed path": (good_list, good_source + 'const X: &[u8] = b"etc/new";\n', True),
        "a stale entry": (
            good_list + '[[file]]\npath = "etc/gone"\nclass = "isolated"\nwhy = "x"\n',
            good_source,
            True,
        ),
        "a path only left out": (
            good_list
            + '[[file]]\npath = "sbin/x"\nclass = "left-out"\nonly_in = "kernel-root/boot.rs"\nwhy = "x"\n',
            good_source + 'const X: &[u8] = b"sbin/x";\n',
            False,
        ),
        "a path left out by another file": (
            good_list
            + '[[file]]\npath = "sbin/x"\nclass = "left-out"\nonly_in = "kernel-root/other.rs"\nwhy = "x"\n',
            good_source + 'const X: &[u8] = b"sbin/x";\n',
            True,
        ),
        "an entry twice": (good_list + good_list, good_source, True),
        "an unknown class": (good_list.replace("measured", "trusted"), good_source, True),
        "no reason": (good_list.replace('why = "event 4"', 'why = ""'), good_source, True),
        "a computed lookup unlisted": (
            good_list,
            good_source + "fn start(row: &Row) { file_named(archive, row.image()); }\n",
            True,
        ),
        "a computed lookup classed": (
            good_list + good_call,
            good_source + "fn start(row: &Row) { file_named(archive, row.image()); }\n",
            False,
        ),
        "a stale call": (good_list + good_call, good_source, True),
        "a call of an unknown class": (
            good_list + good_call.replace('class = "digest"', 'class = "measured"'),
            good_source + "fn start(row: &Row) { file_named(archive, row.image()); }\n",
            True,
        ),
        "a second call like a classed one": (
            good_list + good_call,
            good_source
            + "fn start(row: &Row) { file_named(archive, row.image()); file_named(a, row.image()); }\n",
            True,
        ),
        "the same call in another function": (
            good_list + good_call,
            good_source
            + "fn start(row: &Row) { file_named(archive, row.image()); }\n"
            + "fn again(row: &Row) { file_named(archive, row.image()); }\n",
            True,
        ),
        "a call with no count": (
            good_list + good_call.replace("count = 1\n", ""),
            good_source + "fn start(row: &Row) { file_named(archive, row.image()); }\n",
            True,
        ),
        "a literal and a constant need no call entry": (
            good_list,
            good_source + 'fn f() { sealed_file(MANAGER_PATH); file_named(a, b"sbin/partmgr"); }\n',
            False,
        ),
    }
    failed = []
    for name, (listing, source, refused) in cases.items():
        with tempfile.TemporaryDirectory(prefix="tpm-measured-") as scratch:
            root = pathlib.Path(scratch)
            (root / LIST).parent.mkdir(parents=True)
            (root / LIST).write_text(listing)
            sources = ["kernel-root", "manager"]
            for base in sources:
                (root / base).mkdir(parents=True)
            (root / sources[0] / "boot.rs").write_text(source)
            found = problems(root, sources)
            if bool(found) != refused:
                failed.append(f"{name}: expected {'a refusal' if refused else 'none'}, got {found}")
    for line in failed:
        print(f"check-tpm-measured-files self-test: {line}", file=sys.stderr)
    if failed:
        return 1
    print(f"check-tpm-measured-files self-test: {len(cases)} cases, each as expected")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        return self_test()
    sources = [*kernel_roots.roots(), MANAGER]
    parts = kernel_roots.parts_place()
    found = problems(ROOT, sources, parts)
    for line in found:
        print(f"check-tpm-measured-files: {line}", file=sys.stderr)
    if found:
        return 1
    named = named_paths(ROOT, sources)
    calls = computed_calls(ROOT, sources, parts)
    print(
        f"check-tpm-measured-files: {len(named)} archive paths named and "
        f"{sum(calls.values())} computed lookups at {len(calls)} places, each classed"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
