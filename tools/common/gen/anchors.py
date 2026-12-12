#!/usr/bin/env python3
"""Coverage evidence anchored to items, not lines (docs/certification/COVERAGE-ANCHORS.md).

An anchor is `(item, offset, digest)` within one file (the consultant's
design review, ledger 12296, A1 and A3):

* `item`: the item's kind and path -- `fn Process::job`, `struct Slot`,
  `const MAX`, `macro_rules check_eq`, `impl Caller` -- with `#n` for the
  n-th later item of the same kind and path in the file (`fn new#1`). A
  nested item's path runs through the items and modules that enclose it; a
  trait impl's part of it names the trait, `fn Display for A::fmt`.
* `offset`: the statement's index among the item's *code lines*: lines that
  still hold text once comments are blanked (attributes and literals are
  code). Doc, comment and blank lines are not counted.
* `digest`: 16 hex digits of SHA-256 over those code lines, each stripped of
  leading and trailing whitespace, joined by newlines. Equal digests mean
  every code line at the same offset holds the same code.

An anchor resolves only where exactly one item in the file has its kind,
path and digest; an item with such a twin (two `fn zero` with one body under
`impl W<u32>` and `impl W<u64>`, whose paths are both `W`) gets no anchor at
all, and a measured statement in it is refused (ledger 12328, K1, replacing
12296 L1's occurrence index, which put one twin's evidence on the other's
statement). A moved item carries; any
change to its code, or a code line added or removed, drops it; comment, doc
and blank lines added, removed or reworded carry. A line with no code has no
anchor: nothing is measured there.

    python3 tools/common/gen/anchors.py --self-test
    python3 tools/common/gen/anchors.py --where FILE ITEM   # each anchor's line, for a person
"""

from __future__ import annotations

import dataclasses
import hashlib
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "check"))
import rustlex  # noqa: E402

DIGITS = 16

# An item's keyword, after its visibility and qualifiers, at the start of a line.
_LEAD = r"^[ \t]*(?:pub(?:\([^)]*\))?[ \t]+)?(?:default[ \t]+)?"
ITEM = re.compile(
    _LEAD
    + r"(?:"
    r"(?P<fnq>(?:const[ \t]+)?(?:async[ \t]+)?(?:unsafe[ \t]+)?(?:extern[ \t]+\"[^\"]*\"[ \t]+)?)fn[ \t]+(?P<fn>\w+)"
    r"|(?:unsafe[ \t]+)?(?P<kind>struct|enum|union|trait|mod|static(?:[ \t]+mut)?|const|type)[ \t]+(?P<name>\w+)"
    r"|macro_rules![ \t]*(?P<macro>\w+)"
    r"|(?:unsafe[ \t]+)?impl\b(?P<impl>)"
    r")",
    re.MULTILINE,
)


@dataclasses.dataclass
class Item:
    key: str  # "fn Process::job", "fn new#1"
    kind: str  # fn, struct, enum, union, trait, mod, static, const, type, macro_rules, impl
    first: int  # first line, its doc comments and attributes included (1-based)
    head: int  # the keyword's line
    last: int
    digest: str
    code: list[int]  # its code lines, in order (1-based)

    @property
    def base(self) -> str:
        """The key without its occurrence index."""
        return self.key.split("#")[0]


def blank_comments(source: str) -> str:
    """The source with comments blanked and newlines kept; literals untouched."""
    out, pos = [], 0
    for kind, start, end in rustlex.spans(source):
        if kind != "comment":
            continue
        out.append(source[pos:start])
        out.append(re.sub(r"[^\n]", " ", source[start:end]))
        pos = end
    out.append(source[pos:])
    return "".join(out)


def _end_of(masked: str, start: int) -> int:
    """The offset just past the item starting at `start`: its matching `}`, or
    the `;` that ends it at depth 0, whichever comes first."""
    depth = 0
    for index in range(start, len(masked)):
        char = masked[index]
        if char in "([{":
            depth += 1
        elif char in ")]}":
            depth -= 1
            if depth == 0 and char == "}":
                return index + 1
            if depth < 0:
                return index
        elif char == ";" and depth == 0:
            return index + 1
    return len(masked)


def _impl_name(header: str) -> str:
    header = header.split("{")[0]
    header = re.split(r"\bwhere\b", header)[0].strip()
    if header.startswith("<"):
        depth = 0
        for index, char in enumerate(header):
            depth += {"<": 1, ">": -1}.get(char, 0)
            if depth == 0:
                header = header[index + 1 :]
                break
    trait = ""
    if re.search(r"\bfor\b", header):
        trait, header = re.split(r"\bfor\b", header, maxsplit=1)
        trait = trait.strip().lstrip("!").split("<")[0].strip().split("::")[-1]
    header = re.sub(r"^(?:&|mut\s+|dyn\s+|'\w+\s+)+", "", header.strip()).strip()
    name = header.split("<")[0].strip().split("::")[-1] or "?"
    return f"{trait} for {name}" if trait else name


def _attribute_lines(masked: str) -> set[int]:
    """Lines (1-based) that an outer attribute `#[...]` covers."""
    covered: set[int] = set()
    for match in re.finditer(r"#\[", masked):
        depth, index = 0, match.start() + 1
        while index < len(masked):
            depth += {"[": 1, "]": -1}.get(masked[index], 0)
            if depth == 0:
                break
            index += 1
        first = masked.count("\n", 0, match.start()) + 1
        last = masked.count("\n", 0, index) + 1
        covered.update(range(first, last + 1))
    return covered


def items(source: str) -> list[Item]:
    """Every item of the source, in source order."""
    masked = rustlex.mask(source)
    code = blank_comments(source).split("\n")
    raw = source.split("\n")
    attrs = _attribute_lines(masked)
    found: list[tuple[int, int, int, str, str]] = []  # (start offset, end offset, head line, kind, name)
    for match in ITEM.finditer(masked):
        if match.group("fn"):
            kind, name = "fn", match.group("fn")
        elif match.group("kind"):
            kind = match.group("kind").split()[0]
            name = match.group("name")
            if kind == "const" and name == "_":
                name = "_"
        elif match.group("macro"):
            kind, name = "macro_rules", match.group("macro")
        else:
            kind = "impl"
            brace = masked.find("{", match.end())
            semi = masked.find(";", match.end())
            if brace < 0 or (0 <= semi < brace):
                continue
            name = _impl_name(masked[match.end() : brace])
        start = match.start() + (len(match.group(0)) - len(match.group(0).lstrip()))
        end = _end_of(masked, match.end())
        head = masked.count("\n", 0, start) + 1
        found.append((start, end, head, kind, name))

    result: list[Item] = []
    seen: dict[str, int] = {}
    for index, (start, end, head, kind, name) in enumerate(found):
        path = [
            other[4]
            for other in found[:index]
            if other[0] < start < other[1] and other[3] in ("fn", "mod", "impl", "trait")
        ]
        base = f"{kind} {'::'.join(path + [name])}"
        count = seen.get(base, 0)
        seen[base] = count + 1
        key = base if count == 0 else f"{base}#{count}"
        first = head
        while first > 1:
            above = raw[first - 2].strip()
            if above.startswith("///") or above.startswith("/**") or (first - 1) in attrs:
                first -= 1
            else:
                break
        last = masked.count("\n", 0, max(start, end - 1)) + 1
        code_lines = [n for n in range(first, last + 1) if code[n - 1].strip()]
        text = "\n".join(code[n - 1].strip() for n in code_lines)
        digest = hashlib.sha256(text.encode()).hexdigest()[:DIGITS]
        result.append(Item(key, kind, first, head, last, digest, code_lines))
    return result


def innermost(found: list[Item], line: int) -> Item | None:
    """The smallest item whose lines hold `line`."""
    holding = [item for item in found if item.first <= line <= item.last]
    return min(holding, key=lambda item: item.last - item.first) if holding else None


def anchor(found: list[Item], line: int) -> tuple[str, int, str] | None:
    """`(item, offset, digest)` for a code line; None for a line in no item or
    with no code, where nothing can have been measured."""
    item = innermost(found, line)
    if item is None or line not in item.code:
        return None
    if sum(1 for other in found if other.base == item.base and other.digest == item.digest) > 1:
        return None
    return (item.key, item.code.index(line), item.digest)


def _match(found: list[Item], key: str, digest: str) -> Item | None:
    """The one item in the file with the anchor's kind, path and digest; none
    when there is none or more than one (ledger 12328, K1)."""
    base = key.split("#")[0]
    same = [item for item in found if item.base == base and item.digest == digest]
    return same[0] if len(same) == 1 else None


def resolve(found: list[Item], key: str, offset: int, digest: str) -> int | None:
    """The line an anchor names on this source, or None if its item changed."""
    item = _match(found, key, digest)
    if item is None or not 0 <= offset < len(item.code):
        return None
    return item.code[offset]


def resolve_elsewhere(sources: dict[str, list[Item]], key: str, offset: int, digest: str) -> tuple[str, int] | None:
    """Where an anchor that no longer resolves in its own file went: the one
    other file with exactly one item of its kind, path and digest (ledger
    12296, A4; F-75's moved function). None when none has it or more than one."""
    base = key.split("#")[0]
    hits = [
        (name, item)
        for name, found in sources.items()
        for item in found
        if item.base == base and item.digest == digest
    ]
    if len(hits) != 1:
        return None
    name, item = hits[0]
    return (name, item.code[offset]) if 0 <= offset < len(item.code) else None


# --- the validation suite (COVERAGE-ANCHORS.md §6) ---------------------------

_BASE = """\
use core::fmt;

/// A process.
#[derive(Debug)]
pub struct Slot {
    a: u32,
    b: u32,
}

const MAX: usize = 4;

macro_rules! check_eq {
    ($a:expr, $b:expr) => {
        if $a != $b { panic!("unequal") }
    };
}

impl Slot {
    /// The job.
    #[inline]
    pub fn job(&self) -> u32 {
        // the sum
        let s = self.a + self.b;
        s * 2
    }

    pub fn new() -> Self {
        Slot { a: 0, b: 0 }
    }
}

fn new() -> u32 {
    7
}
"""


def _line_of(source: str, text: str) -> int:
    return next(n for n, line in enumerate(source.split("\n"), 1) if text in line)


def _carry(before: str, after: str, text: str) -> int | None:
    """Anchor the line holding `text` in `before`; resolve it in `after`."""
    got = anchor(items(before), _line_of(before, text))
    return "no anchor" if got is None else resolve(items(after), *got)


def self_test() -> list[str]:
    failures: list[str] = []

    def expect(name: str, got, want) -> None:
        if got != want:
            failures.append(f"{name}: got {got!r}, expected {want!r}")

    keys = [item.key for item in items(_BASE)]
    expect(
        "keys",
        keys,
        ["struct Slot", "const MAX", "macro_rules check_eq", "impl Slot", "fn Slot::job", "fn Slot::new", "fn new"],
    )
    job = next(item for item in items(_BASE) if item.key == "fn Slot::job")
    expect("doc and attribute lines belong to the fn", job.first, _line_of(_BASE, "/// The job."))
    expect("a field anchors in its struct", anchor(items(_BASE), _line_of(_BASE, "a: u32"))[0], "struct Slot")
    expect("a macro body anchors in the macro", anchor(items(_BASE), _line_of(_BASE, "panic!"))[0], "macro_rules check_eq")
    expect("a line between items is in none", anchor(items(_BASE), _line_of(_BASE, "use core::fmt")), None)

    moved = _BASE.replace("use core::fmt;\n", "use core::fmt;\nuse core::mem;\n\n\n")
    expect("moved down: carries", _carry(_BASE, moved, "let s ="), _line_of(moved, "let s ="))
    expect("moved: a field carries", _carry(_BASE, moved, "b: u32"), _line_of(moved, "b: u32"))
    into_mod = _BASE.replace("fn new() -> u32 {\n    7\n}\n", "mod m {\n    fn new() -> u32 {\n        7\n    }\n}\n")
    expect("moved into a mod: drops (its path changed)", _carry(_BASE, into_mod, "    7"), None)
    reindented = _BASE.replace("        let s = self.a + self.b;", "            let s = self.a + self.b;")
    expect("reindented: carries", _carry(_BASE, reindented, "let s ="), _line_of(reindented, "let s ="))
    expect("one token edited: drops", _carry(_BASE, _BASE.replace("s * 2", "s * 3"), "let s ="), None)
    # Same length, so a mask that blanks literals (rustlex.mask keeps their
    # length) would see no change: the case the literal-keeping digest is for.
    expect("a literal edited: drops", _carry(_BASE, _BASE.replace('"unequal"', '"inequal"'), "panic!"), None)
    expect("a line added inside: drops", _carry(_BASE, _BASE.replace("        s * 2", "        let t = 1;\n        s * 2"), "let s ="), None)
    reworded = _BASE.replace("// the sum", "// the total")
    expect("a comment's words in place: carries", _carry(_BASE, reworded, "let s ="), _line_of(reworded, "let s ="))
    more = _BASE.replace("// the sum", "// the sum\n        // of both\n")
    expect("a comment and a blank line added: carry (A1)", _carry(_BASE, more, "let s ="), _line_of(more, "let s ="))
    tagged = _BASE.replace("    /// The job.", "    /// The job.\n    ///\n    /// Verifies: L.mm.1")
    expect("a Verifies line added: carries (A1)", _carry(_BASE, tagged, "s * 2"), _line_of(tagged, "s * 2"))
    expect("a doc line has no anchor (A1)", anchor(items(_BASE), _line_of(_BASE, "/// The job.")), None)
    expect("a comment line has no anchor (A1)", anchor(items(_BASE), _line_of(_BASE, "// the sum")), None)
    expect("a doc line's words in place: carries", _carry(_BASE, _BASE.replace("/// The job.", "/// Its job."), "let s ="), _line_of(_BASE, "let s ="))
    expect("renamed: drops", _carry(_BASE, _BASE.replace("pub fn job(", "pub fn work("), "let s ="), None)
    expect("a field edited: drops", _carry(_BASE, _BASE.replace("b: u32", "b: u64"), "a: u32"), None)
    twins = _BASE.replace("fn new() -> u32 {\n    7\n}\n", "fn new() -> u32 {\n    7\n}\n\nfn new() -> u32 {\n    8\n}\n")
    expect("a second same-named fn is #1", [i.key for i in items(twins)][-1], "fn new#1")
    swapped = twins.replace("    7\n", "    @\n").replace("    8\n", "    7\n").replace("    @\n", "    8\n")
    expect("same-named fns swapped: each carries to its own body", _carry(twins, swapped, "    7"), _line_of(swapped, "    7"))
    generic = (
        "impl W<u32> {\n    fn zero(&self) -> u32 {\n        0\n    }\n}\n\n"
        "impl W<u64> {\n    fn zero(&self) -> u32 {\n        0\n    }\n}\n"
    )
    expect("twins with one path and one body get no anchor (K1)", anchor(items(generic), 3), None)
    halves = generic.split("\n\n")
    expect(
        "twins swapped: neither resolves onto the other (K1)",
        resolve(items(halves[1] + "\n" + halves[0] + "\n"), "fn W::zero", 0, items(generic)[1].digest),
        None,
    )
    traits = (
        "impl fmt::Display for A {\n    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {\n        f.write_str(\"a\")\n    }\n}\n\n"
        "impl fmt::Debug for A {\n    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {\n        f.write_str(\"a\")\n    }\n}\n"
    )
    expect("a trait impl names its trait (A3)", [i.key for i in items(traits)], ["impl Display for A", "fn Display for A::fmt", "impl Debug for A", "fn Debug for A::fmt"])
    first, second = traits.split("\n\n")
    flipped = second + "\n" + first + "\n"
    shown = anchor(items(traits), 3)
    expect(
        "identical fmts swapped: Display's goes with Display (A3)",
        None if shown is None else resolve(items(flipped), *shown),
        9,
    )
    other = "fn helper() -> u32 {\n    1\n}\n" + _BASE[_BASE.index("fn new() -> u32"):]
    gone = _BASE[: _BASE.index("fn new() -> u32")]
    moved_away = anchor(items(_BASE), _line_of(_BASE, "    7")) or ("fn new", -1, "")
    expect("moved to another file: not in its own (A4)", resolve(items(gone), *moved_away), None)
    expect(
        "moved to another file: found where one item has it (A4, F-75)",
        resolve_elsewhere({"a.rs": items(gone), "b.rs": items(other)}, *moved_away),
        ("b.rs", _line_of(other, "    7")),
    )
    edited_copy = other.replace("    7", "    9")
    expect(
        "moved and edited: not carried to the edited copy (A4)",
        resolve_elsewhere({"a.rs": items(gone), "b.rs": items(edited_copy)}, *moved_away),
        None,
    )
    expect(
        "two files with it: carried to neither (A4)",
        resolve_elsewhere({"b.rs": items(other), "c.rs": items(other)}, *moved_away),
        None,
    )
    return failures


def main() -> int:
    if "--self-test" in sys.argv:
        failures = self_test()
        for failure in failures:
            print(f"anchors: self-test: {failure}", file=sys.stderr)
        if not failures:
            print("anchors: self-test passes (keys, doc lines, fields, macros, moves, edits, comments, renames, twins)")
        return 1 if failures else 0
    if len(sys.argv) == 4 and sys.argv[1] == "--where":
        path, key = Path(sys.argv[2]), sys.argv[3]
        for item in items(path.read_text(encoding="utf-8")):
            if item.key == key:
                print(f"{path}:{item.first}-{item.last} {item.key} digest {item.digest}")
                return 0
        print(f"anchors: no item {key!r} in {path}", file=sys.stderr)
        return 1
    print(__doc__)
    return 2


if __name__ == "__main__":
    sys.exit(main())
