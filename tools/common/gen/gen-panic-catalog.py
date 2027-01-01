#!/usr/bin/env python3
"""Render the panic catalog into a document, and check it on the way.

A kernel panic prints the site's own sentence and, when the site names one, an
entry from the shared, non-micro or architecture catalog. The Rust entries are the source of
truth because they are what the machine prints. This writes the same entries as
`docs/generated/PANICS.md`, so they can be read, searched and linked without a
machine that has just stopped.

Validated before anything is written, and failing either way:

  * every code is `FX-` and four digits, and no two entries share one;
  * no code in `WITHDRAWN` is given to any entry but the one that published
    it: a code once printed by a release keeps its meaning for good, so a
    reader's search for it never lands on another failure;
  * each Explanation declaration parses exactly once and has its published
    name and code in tools/common/data/panic-codes.txt, in code order;
  * every title and meaning says something, and every entry has a cause;
  * every path `see` mentions exists in the repository. A pointer to a file
    that was renamed is worse than none: it sends the reader nowhere at the
    moment they most need to be sent somewhere.

The document is made, not committed (since 2026-12-12; docs/TECH-DEBT.md §5
item 2), in the manner of `tools/common/gen/gen-arch-doc.py`: `--check` runs
the validation, renders twice in fresh processes and fails unless the bytes
are the same.

Usage:
    python3 tools/common/gen/gen-panic-catalog.py            # write the document
    python3 tools/common/gen/gen-panic-catalog.py --check    # validate; two renders agree
    python3 tools/common/gen/gen-panic-catalog.py --self-test  # the rules fire
"""

from __future__ import annotations

import argparse
import pathlib
import re
import sys
import textwrap

SOURCE = pathlib.Path("src/kernel/core/panic/catalog.rs")
FULL = SOURCE.with_suffix("") / "full.rs"
ARM = pathlib.Path("src/kernel/core/arch/aarch64/catalog.rs")
X86 = pathlib.Path("src/kernel/core/arch/x86_64/catalog.rs")
OUTPUT = pathlib.Path("docs/generated/PANICS.md")
COMMAND = "python3 tools/common/gen/gen-panic-catalog.py"

CODE = re.compile(r"FX-\d{4}")
STATIC = re.compile(
    r"pub(?:\(crate\))?\s+static\s+(\w+)\s*:\s*Explanation\s*=\s*Explanation\s*\{(.*?)\n\};",
    re.DOTALL,
)
REGISTRY = pathlib.Path("tools/common/data/panic-codes.txt")
# Count declarations independently, even if an initializer stops matching STATIC.
DECLARATION = re.compile(r"(?m)^\s*(?:pub(?:\(crate\))?\s+)?static\s+(\w+)\s*:\s*Explanation\b")
STRING = r'"((?:[^"\\]|\\.)*)"'
FIELD = re.compile(rf"\b(code|title|meaning|see)\s*:\s*{STRING}", re.DOTALL)
CAUSES = re.compile(r"\bcauses\s*:\s*&\[(.*?)\]\s*,", re.DOTALL)
LITERAL = re.compile(STRING, re.DOTALL)

WIDTH = 80

# Codes published and since taken out of the catalog, with the entry that
# published them and why they went. Such a code may come back only under the
# same name, with its old meaning (a re-landing); never under another.
WITHDRAWN: dict[str, tuple[str, str]] = {
    "FX-0984": (
        "BOOT_TABLE_GREW",
        "devmgr's tables', which no `kernel_memory=retyped` kernel has since 2027-01-01 (docs/microkernel/"
        "FIRST-PROCESS.md section 9.2, ledger 12913 A4): it may come back for another table sized at boot, "
        "under this name and with this meaning alone",
    ),
    "FX-0975": (
        "SPARE_ACROSS_A_WAIT",
        "the fault path's (8116d9dad), reverted in c52dd5326; docs/BACKLOG.md's fault-path "
        "row, ledger 7908: withdrawn and never reused for another meaning",
    ),
}


class CatalogError(Exception):
    """Something in the catalog that the document must not be built from."""


def repository_root() -> pathlib.Path:
    return pathlib.Path(__file__).resolve().parent.parent.parent.parent


def unescape(body: str, where: str) -> str:
    """A Rust string literal's value, for the escapes the catalog may use.

    A backslash before a newline is Rust's continuation: it and the whitespace
    that follows vanish. Quotes and backslashes may be escaped. Anything else,
    `\\n` in particular, is refused, because an entry is printed into a report
    one wrapped line at a time and a newline of its own would break the shape.
    """
    out: list[str] = []
    index = 0
    while index < len(body):
        char = body[index]
        if char != "\\":
            if char == "\n":
                raise CatalogError(f"{where}: a raw newline inside a string")
            out.append(char)
            index += 1
            continue
        following = body[index + 1 : index + 2]
        if following == "\n":
            index += 2
            while index < len(body) and body[index] in " \t\n\r":
                index += 1
        elif following in ('"', "\\"):
            out.append(following)
            index += 2
        else:
            raise CatalogError(f"{where}: escape \\{following} is not allowed; keep strings plain")
    return "".join(out)


def parse(source: str, path: pathlib.Path = SOURCE) -> list[dict]:
    entries = []
    for match in STATIC.finditer(source):
        name, body = match.group(1), match.group(2)
        line = source.count("\n", 0, match.start()) + 1
        where = f"{path}:{line} ({name})"
        entry: dict = {"name": name, "where": where}
        for field in FIELD.finditer(body):
            key = field.group(1)
            if key in entry:
                raise CatalogError(f"{where}: `{key}` given twice")
            entry[key] = unescape(field.group(2), where)
        causes = CAUSES.search(body)
        if causes is None:
            raise CatalogError(f"{where}: no `causes` list")
        entry["causes"] = [unescape(text, where) for text in LITERAL.findall(causes.group(1))]
        for key in ("code", "title", "meaning", "see"):
            if key not in entry:
                raise CatalogError(f"{where}: no `{key}`")
        entries.append(entry)

    names = [entry["name"] for entry in entries]
    if names != DECLARATION.findall(source) or len(set(names)) != len(names):
        raise CatalogError(f"{path}: missing, duplicate or unparsed Explanation declaration")
    return entries


def validate(entries: list[dict], registry: list[str], root: pathlib.Path) -> list[str]:
    problems: list[str] = []
    if not entries:
        problems.append(f"{SOURCE}: no entries found")

    if len({entry["name"] for entry in entries}) != len(entries):
        problems.append("duplicate Explanation name across catalogs")
    seen_codes: dict[str, str] = {}
    for entry in entries:
        where = entry["where"]
        code = entry["code"]
        if not CODE.fullmatch(code):
            problems.append(f"{where}: code {code!r} is not FX- and four digits")
        if code in seen_codes:
            problems.append(f"{where}: code {code} is already {seen_codes[code]}'s")
        if code in WITHDRAWN and WITHDRAWN[code][0] != entry["name"]:
            owner, why = WITHDRAWN[code]
            problems.append(
                f"{where}: code {code} is withdrawn ({owner}'s: {why}); give "
                f"{entry['name']} a new code"
            )
        seen_codes.setdefault(code, entry["name"])
        if not entry["title"].strip():
            problems.append(f"{where}: empty title")
        if not entry["meaning"].strip():
            problems.append(f"{where}: empty meaning")
        if not entry["causes"]:
            problems.append(f"{where}: no causes")
        if any(not cause.strip() for cause in entry["causes"]):
            problems.append(f"{where}: an empty cause")
        for part in entry["see"].split(";"):
            words = part.split()
            if not words:
                problems.append(f"{where}: an empty reference in `see`")
                continue
            path = words[0]
            if pathlib.PurePath(path).is_absolute() or ".." in pathlib.PurePath(path).parts:
                problems.append(f"{where}: `see` path {path} is not inside the repository")
            elif not (root / path).exists():
                problems.append(f"{where}: `see` names {path}, which does not exist")

    published = sorted(f"{entry['code']} {entry['name']}" for entry in entries)
    if registry != published:
        problems.append(f"{REGISTRY}: expected each published code and name once in code order")
    return problems


def wrap(text: str, first: str = "", rest: str = "") -> str:
    return textwrap.fill(
        text,
        width=WIDTH,
        initial_indent=first,
        subsequent_indent=rest,
        break_long_words=False,
        break_on_hyphens=False,
    )


def render(entries: list[dict]) -> str:
    ordered = sorted(entries, key=lambda entry: entry["code"])

    lines = [
        "# Ferrix — panic codes",
        "",
        f"> Generated from {SOURCE.as_posix()}, {FULL.as_posix()}, {ARM.as_posix()} and {X86.as_posix()} by tools/common/gen/gen-panic-catalog.py. Do not edit: "
        f"change the catalog and regenerate with `{COMMAND}`.",
        "",
        wrap(
            "When the kernel stops on a fatal condition it prints a report beginning "
            "with a `FERRIX-PANIC` line that carries the failing site's own message. A "
            "site that names a catalog entry adds, below the trace, the entry's code and "
            "title on a `code` line, then `means`, `causes` and `see` lines with the text "
            "below. The message says what happened this time; the entry says what the "
            "check was for and where to look."
        ),
        "",
        wrap(
            "A code is `FX-SSNN`. `SS` is the stage of `docs/ROADMAP.md` whose check or "
            "bring-up failed: `00` for anything before stage 1 or outside any stage, `90` "
            "for the trap path's reports. `NN` numbers the entries within it. Codes are "
            "never reused, so a code in an old log still means what is written here."
        ),
        "",
        wrap("Causes are listed most likely first."),
        "",
        "| Code | What failed |",
        "| --- | --- |",
    ]
    for entry in ordered:
        anchor = entry["code"].lower()
        lines.append(f"| [{entry['code']}](#{anchor}) | {entry['title']} |")

    for entry in ordered:
        lines += [
            "",
            f'<a id="{entry["code"].lower()}"></a>',
            "",
            f"## {entry['code']} — {entry['title']}",
            "",
            wrap(entry["meaning"]),
            "",
        ]
        for number, cause in enumerate(entry["causes"], 1):
            marker = f"{number}. "
            lines.append(wrap(cause, marker, " " * len(marker)))
        lines += ["", wrap(f"See: {entry['see']}.")]
    return "\n".join(lines) + "\n"


def self_test(root: pathlib.Path) -> int:
    """The withdrawn-code rule fires on another name and lets the owner back."""
    entry = {
        "where": f"{SOURCE}:1",
        "title": "t",
        "meaning": "m",
        "causes": ["c"],
        "see": "",
    }
    failures = []
    for name, wanted in (("ANOTHER_MEANING", True), ("SPARE_ACROSS_A_WAIT", False)):
        problems = validate([dict(entry, name=name, code="FX-0975")], [f"FX-0975 {name}"], root)
        fired = any("is withdrawn" in problem for problem in problems)
        if fired != wanted:
            failures.append(f"FX-0975 under {name}: withdrawn rule fired={fired}, wanted {wanted}")
    source = (root / SOURCE).read_text(encoding="utf-8")
    registry = (root / REGISTRY).read_text(encoding="utf-8").splitlines()
    shared = parse(source)
    full = parse((root / FULL).read_text(encoding="utf-8"), FULL)
    arm = parse((root / ARM).read_text(encoding="utf-8"), ARM)
    x86 = parse((root / X86).read_text(encoding="utf-8"), X86)
    if not validate(shared + full + x86, registry, root):
        failures.append("missing AArch64 catalog accepted")
    shared += arm
    if not validate(shared + x86, registry, root):
        failures.append("missing non-micro catalog accepted")
    if validate(shared + full + x86, registry, root):
        failures.append("complete catalog refused")
    if not validate(shared + full, registry, root):
        failures.append("missing architecture catalog accepted")
    duplicate = dict(x86[0], name=shared[0]["name"])
    combined = shared + full + [duplicate] + x86[1:]
    if not any("duplicate Explanation name" in p for p in validate(combined, registry, root)):
        failures.append("duplicate name across catalogs accepted")
    first = STATIC.search(source).group()
    for label, replacement in (
        ("deleted", ""),
        ("duplicate", first + "\n" + first),
        ("malformed", first.replace("= Explanation", "= Broken", 1)),
        ("renamed", first.replace(STATIC.search(first).group(1), "OTHER_NAME", 1)),
    ):
        try:
            if not validate(parse(source.replace(first, replacement, 1)) + arm + full + x86, registry, root):
                failures.append(f"{label} entry accepted")
        except CatalogError:
            pass
    for failure in failures:
        print(f"gen-panic-catalog --self-test: {failure}", file=sys.stderr)
    if failures:
        return 1
    print("gen-panic-catalog --self-test: the withdrawn-code rule fires and lets the owner back")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(
        description=f"Render {SOURCE}, {FULL}, {ARM} and {X86} into {OUTPUT}.",
    )
    parser.add_argument(
        "--check",
        action="store_true",
        help="do not write; exit 1 unless the catalog validates and two renders agree",
    )
    parser.add_argument("--out", type=pathlib.Path, default=None, help=f"write here, not {OUTPUT}")
    parser.add_argument(
        "--self-test",
        action="store_true",
        help="check that the validation's rules fire, and exit",
    )
    arguments = parser.parse_args()

    root = repository_root()
    if arguments.self_test:
        return self_test(root)
    try:
        entries = parse((root / SOURCE).read_text(encoding="utf-8"))
        entries.extend(parse((root / FULL).read_text(encoding="utf-8"), FULL))
        entries.extend(parse((root / ARM).read_text(encoding="utf-8"), ARM))
        entries.extend(parse((root / X86).read_text(encoding="utf-8"), X86))
        registry = (root / REGISTRY).read_text(encoding="utf-8").splitlines()
    except (CatalogError, OSError) as error:
        print(f"gen-panic-catalog: {error}", file=sys.stderr)
        return 1

    problems = validate(entries, registry, root)
    if problems:
        print("gen-panic-catalog: the catalog is not fit to publish.\n", file=sys.stderr)
        for problem in problems:
            print(f"  {problem}", file=sys.stderr)
        return 1

    text = render(entries)
    output = root / OUTPUT

    if arguments.check:
        import reproducible

        problems = reproducible.differences(pathlib.Path(__file__).resolve())
        if problems:
            print("gen-panic-catalog: two renders of the same catalog disagree.\n")
            for line in problems:
                print(f"  {line}")
            return 1
        return 0
    if arguments.out is not None:
        output = arguments.out / OUTPUT.name

    output.parent.mkdir(parents=True, exist_ok=True)
    # newline="\n" so a Windows checkout does not produce CRLF and fail the
    # line-endings gate on a file nobody typed.
    output.write_text(text, encoding="utf-8", newline="\n")
    print(f"gen-panic-catalog: {len(entries)} entries, wrote {output}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
