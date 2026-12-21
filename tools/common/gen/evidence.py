"""The coverage evidence's two forms, line and anchor (docs/certification/COVERAGE-ANCHORS.md).

The tools that read the evidence work in lines of the working tree, as they
always have. This module is where the files' anchor form
(`"format": "anchors-1"`) meets them: `load` resolves each anchor to its
line on the working tree and hands back the line-shaped document the tools
know; `dump` turns a line-shaped document into anchors on the working tree.
Every rule of resolution is `anchors.py`'s.

A file without `"format"` is the line form, read as it is: the conversion
lands all files at once (landing 1), and the line form stays readable for
the release file's dated record and for landing 2's dual write.

Line shapes, as the tools know them:

* residual: `files: {file: {ring, lines: [n, ...]}}`
* coverage: `verification: {file: {ring, reached: "n-m, k"}}`
* argued: `arguments: [{file, lines: "n-m", category, match, why}]`; in
  anchor form `lines` is `anchors: [{item, digest, offsets}]`, one per item
"""

from __future__ import annotations

import copy
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "check"))
import anchors  # noqa: E402
import kernel_roots  # noqa: E402

ROOT = Path(__file__).resolve().parents[3]
KERNEL = ROOT / "src" / "kernel" / "core"
FORMAT = "anchors-1"


def source_of(file: str) -> Path:
    """The file an evidence name stands for (as gen-coverage-justification.py names it)."""
    if any(file.startswith(root + "/") for root in kernel_roots.others()):
        return ROOT / file
    return KERNEL / file


def parse_lines(text) -> list[int]:
    if isinstance(text, list):
        return [int(n) for n in text]
    out: list[int] = []
    for part in str(text).split(","):
        part = part.strip()
        if "-" in part:
            low, high = part.split("-", 1)
            out.extend(range(int(low), int(high) + 1))
        elif part:
            out.append(int(part))
    return out


def ranges(numbers) -> str:
    numbers = sorted(set(numbers))
    out: list[str] = []
    index = 0
    while index < len(numbers):
        end = index
        while end + 1 < len(numbers) and numbers[end + 1] == numbers[end] + 1:
            end += 1
        out.append(str(numbers[index]) if end == index else f"{numbers[index]}-{numbers[end]}")
        index = end + 1
    return ", ".join(out)


class Tree:
    """Items per evidence file name, read from the working tree or a commit."""

    def __init__(self, read=None):
        self._read = read or (lambda file: source_of(file).read_text(encoding="utf-8", errors="replace"))
        self._items: dict[str, list[anchors.Item] | None] = {}

    def items(self, file: str) -> list[anchors.Item] | None:
        if file not in self._items:
            try:
                text = self._read(file)
            except OSError:
                text = None
            self._items[file] = None if text is None else anchors.items(text)
        return self._items[file]

    def all_items(self) -> dict[str, list[anchors.Item]]:
        """Every kernel source's items, for the cross-file carry (A4)."""
        names = [p.relative_to(KERNEL).as_posix() for p in KERNEL.rglob("*.rs")]
        for root in kernel_roots.others():
            names += [p.relative_to(ROOT).as_posix() for p in (ROOT / root).rglob("*.rs")]
        return {name: found for name in names if (found := self.items(name)) is not None}


# --- lines -> anchors ---------------------------------------------------------


def _anchor_lines(tree: Tree, file: str, lines: list[int], dropped: list[str]) -> dict:
    """`{item: {digest, offsets}}` for lines of a file; lines with no anchor go to `dropped`."""
    found = tree.items(file)
    out: dict[str, dict] = {}
    for line in sorted(set(lines)):
        got = None if found is None else anchors.anchor(found, line)
        if got is None:
            dropped.append(f"{file}:{line}")
            continue
        key, offset, digest = got
        entry = out.setdefault(key, {"digest": digest, "offsets": []})
        entry["offsets"].append(offset)
    return dict(sorted(out.items()))


def to_anchors(kind: str, document: dict, tree: Tree) -> tuple[dict, list[str]]:
    """A line-shaped document as anchors on `tree`, and the lines that had none."""
    out = copy.deepcopy(document)
    dropped: list[str] = []
    if kind == "residual":
        files = {}
        for file, entry in document.get("files", {}).items():
            items = _anchor_lines(tree, file, entry.get("lines", []), dropped)
            if items:
                files[file] = {**{k: v for k, v in entry.items() if k != "lines"}, "items": items}
        out["files"] = dict(sorted(files.items()))
        out["unreached"] = sum(len(i["offsets"]) for f in files.values() for i in f["items"].values())
    elif kind == "coverage":
        verification = {}
        for file, entry in document.get("verification", {}).items():
            items = _anchor_lines(tree, file, parse_lines(entry.get("reached", "")), dropped)
            if items:
                verification[file] = {**{k: v for k, v in entry.items() if k != "reached"}, "items": items}
        out["verification"] = dict(sorted(verification.items()))
    elif kind == "argued":
        arguments = []
        for argument in document.get("arguments", []):
            file = argument.get("file", "")
            items = _anchor_lines(tree, file, parse_lines(argument.get("lines", "")), dropped)
            if not items:
                continue
            converted = {k: v for k, v in argument.items() if k != "lines"}
            converted["anchors"] = [{"item": key, **entry} for key, entry in items.items()]
            arguments.append(converted)
        out["arguments"] = arguments
    else:
        raise ValueError(kind)
    out["format"] = FORMAT
    return out, dropped


# --- anchors -> lines -----------------------------------------------------------


def _resolve(tree: Tree, file: str, key: str, digest: str, offsets: list[int], lost: list[str], everywhere=None):
    """`(file, lines)` the anchors name now; a lost anchor goes to `lost`."""
    found = tree.items(file)
    lines = []
    for offset in offsets:
        line = None if found is None else anchors.resolve(found, key, offset, digest)
        if line is None:
            break
        lines.append(line)
    else:
        return file, lines
    if everywhere is not None:
        moved = [anchors.resolve_elsewhere(everywhere, key, offset, digest) for offset in offsets]
        if all(moved) and len({name for name, _ in moved}) == 1:
            return moved[0][0], [line for _, line in moved]
    lost.append(f"{file} {key} {digest} offsets {offsets}")
    return None, []


def to_lines(kind: str, document: dict, tree: Tree, carry_files: bool = False) -> tuple[dict, list[str]]:
    """An anchor document as lines on `tree`, and the anchors that resolve nowhere.

    With `carry_files`, an anchor that no longer resolves in its own file is
    looked for in every kernel source (A4); without, it is lost.
    """
    if document.get("format") != FORMAT:
        return document, []
    everywhere = tree.all_items() if carry_files else None
    out = copy.deepcopy(document)
    out.pop("format", None)
    lost: list[str] = []
    if kind in ("residual", "coverage"):
        section = "files" if kind == "residual" else "verification"
        merged: dict[str, dict] = {}
        for file, entry in document.get(section, {}).items():
            meta = {k: v for k, v in entry.items() if k != "items"}
            for key, anchor in entry.get("items", {}).items():
                where, lines = _resolve(tree, file, key, anchor["digest"], anchor["offsets"], lost, everywhere)
                if where is None:
                    continue
                target = merged.setdefault(where, {**meta, "_lines": set()})
                target["_lines"].update(lines)
        result = {}
        for file in sorted(merged):
            entry = merged[file]
            lines = sorted(entry.pop("_lines"))
            if kind == "residual":
                result[file] = {**entry, "lines": lines}
            else:
                result[file] = {**entry, "reached": ranges(lines)}
        out[section] = result
        if kind == "residual":
            out["unreached"] = sum(len(e["lines"]) for e in result.values())
    elif kind == "argued":
        arguments = []
        for argument in document.get("arguments", []):
            places, lines = set(), []
            for anchor in argument["anchors"]:
                where, got = _resolve(
                    tree, argument["file"], anchor["item"], anchor["digest"], anchor["offsets"], lost, everywhere
                )
                if where is not None:
                    places.add(where)
                    lines += got
            if len(places) != 1:
                if len(places) > 1:
                    lost.append(f"{argument['file']}: an argument's items went to {sorted(places)}")
                continue
            restored = {k: v for k, v in argument.items() if k != "anchors"}
            restored.update(file=places.pop(), lines=ranges(lines))
            arguments.append(restored)
        out["arguments"] = arguments
    else:
        raise ValueError(kind)
    return out, lost


def kind_of(path: Path) -> str:
    name = path.name
    if name.startswith("coverage-residual-"):
        return "residual"
    if name.startswith("coverage-argued-"):
        return "argued"
    return "coverage"


def load(path: Path, tree: Tree | None = None, carry_files: bool = False) -> tuple[dict, list[str]]:
    """The file as the tools know it (lines on the working tree), and what is lost."""
    document = json.loads(path.read_text(encoding="utf-8"))
    return to_lines(kind_of(path), document, tree or Tree(), carry_files)


def dump(document: dict) -> str:
    """Two-space JSON with every list of numbers on one line, so an item's
    offsets are one line of the file and a moved offset one line of a diff."""
    import re

    text = json.dumps(document, indent=2, ensure_ascii=False)
    text = re.sub(
        r"\[\s*(-?\d+(?:\s*,\s*-?\d+)*)\s*\]",
        lambda m: "[" + ", ".join(re.split(r"\s*,\s*", m.group(1).strip())) + "]",
        text,
    )
    return text + "\n"
