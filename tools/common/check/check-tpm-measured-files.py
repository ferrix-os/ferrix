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
  * an entry twice, or with a class it does not know, or with no reason.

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
CLASSES = {"measured", "digest", "isolated", "check"}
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


def problems(root: pathlib.Path, sources: list[str]) -> list[str]:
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
    for path in sorted(classed):
        if path not in named:
            out.append(f"{LIST}: {path} is named by no source any more")
    return out


def self_test() -> int:
    """Plant each failure; every one must be refused."""
    good_list = (
        '[[file]]\npath = "sbin/partmgr"\nclass = "measured"\nwhy = "event 4"\n'
    )
    good_source = 'const MANAGER_PATH: &[u8] = b"sbin/partmgr";\n'
    cases = {
        "a clean tree": (good_list, good_source, False),
        "an unclassed path": (good_list, good_source + 'const X: &[u8] = b"etc/new";\n', True),
        "a stale entry": (
            good_list + '[[file]]\npath = "etc/gone"\nclass = "isolated"\nwhy = "x"\n',
            good_source,
            True,
        ),
        "an entry twice": (good_list + good_list, good_source, True),
        "an unknown class": (good_list.replace("measured", "trusted"), good_source, True),
        "no reason": (good_list.replace('why = "event 4"', 'why = ""'), good_source, True),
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
    found = problems(ROOT, sources)
    for line in found:
        print(f"check-tpm-measured-files: {line}", file=sys.stderr)
    if found:
        return 1
    named = named_paths(ROOT, sources)
    print(f"check-tpm-measured-files: {len(named)} archive paths named, each classed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
