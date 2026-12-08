#!/usr/bin/env python3
"""Hold the findings register's counts to its entries (finding F-137).

`docs/certification/FINDINGS.md` states how many findings are open and closed
four times by hand: the sentence at its head, the severity row, the id lists
under the row, and the line in `docs/certification/README.md`. Two audits
found them disagreeing (22 of 33 on 2026-11-25; 37, 88 and 125 against 37, 91
and 128 on 2026-12-09), and open entries had collected under "## Closed".

So every entry states its state in one form, on the line after its heading:

    ### F-137 — this register's counts are held by nothing, ...
    *State: open, Minor.*

    ### F-00 — the kernel had no structural coverage measurement
    *State: closed.*

and this derives the counts from those lines and fails when

  1. a `### ` heading is not an entry's (`### F-<id> — <title>`), an id is
     headed twice, or an entry has no State line of exactly that form;
  2. the head's sentence ("N findings are open and M are closed, of T"), the
     severity row or a severity's id list differs from what the entries give;
  3. the README's line ("N open findings and M closed, of T") differs;
  4. an open entry stands under "## Closed", or a "## " heading is there twice;
  5. a State line and the entry's own head disagree: an open entry whose
     first paragraph says "closed" in bold, or a closed one that says it
     nowhere in bold. A finding opened again says "Reopened" in bold, which
     this reads as open.

What it does not check: whether a finding is in fact open or closed. That is
the entry's argument and its reviewer's. It checks that the four counts are
the entries' and that an entry's one-line state is not contradicted by the
paragraph under it. Ids reserved and not yet filed have no heading and are
not counted, as the register's head says.

    python3 tools/common/check/check-findings-register.py
    python3 tools/common/check/check-findings-register.py --self-test
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent.parent
REGISTER = "docs/certification/FINDINGS.md"
README = "docs/certification/README.md"

SEVERITIES = ("Blocking", "Major", "Moderate", "Minor", "Informational")
HEADING = re.compile(r"^### (F-[0-9A-Za-z]+) — \S")
STATE = re.compile(
    r"^\*State: (?:open, (" + "|".join(SEVERITIES) + r")|(closed))\.\*$"
)
TALLY = re.compile(r"^(\d+) findings are open and (\d+) are closed, of (\d+)\b", re.M)
ROW_HEAD = "| | " + " | ".join(SEVERITIES) + " |"
ROW = re.compile(r"^\| Open \|" + r" (\d+) \|" * len(SEVERITIES) + "$", re.M)
ID_LIST = re.compile(
    r"\b(" + "|".join(SEVERITIES) + r"):\s+((?:F-[0-9A-Za-z]+(?:,\s+)?)+)\."
)
README_LINE = re.compile(r"(\d+) open findings and (\d+) closed, of (\d+)\b")
BOLD = re.compile(r"\*\*(.+?)\*\*", re.S)
CLOSED_SECTION = "## Closed"


class Entry:
    def __init__(self, ident: str, line: int, section: str) -> None:
        self.ident = ident
        self.line = line
        self.section = section
        self.severity: str | None = None
        self.closed: bool | None = None
        self.head = ""


def entries_of(text: str, found: list[str]) -> list[Entry]:
    """The register's entries in file order, with what is wrong with their
    headings and State lines appended to `found`."""
    lines = text.split("\n")
    entries: list[Entry] = []
    sections: dict[str, int] = {}
    section = ""
    for index, line in enumerate(lines):
        if line.startswith("## "):
            if line in sections:
                found.append(
                    f"{REGISTER}:{index + 1}: the heading {line!r} is at line "
                    f"{sections[line]} already, so which entries stand under it is not said"
                )
            sections.setdefault(line, index + 1)
            section = line
            continue
        if not line.startswith("### "):
            continue
        heading = HEADING.match(line)
        if not heading:
            found.append(
                f"{REGISTER}:{index + 1}: a heading that is no entry's "
                "(`### F-<id> — <title>`), so the counts would pass it by"
            )
            continue
        entry = Entry(heading.group(1), index + 1, section)
        entries.append(entry)
        state = STATE.match(lines[index + 1]) if index + 1 < len(lines) else None
        if not state:
            found.append(
                f"{REGISTER}:{index + 2}: {entry.ident} has no State line under its heading "
                "(`*State: open, <severity>.*` or `*State: closed.*`)"
            )
            continue
        entry.severity = state.group(1)
        entry.closed = state.group(2) is not None
        paragraph: list[str] = []
        for later in lines[index + 2 :]:
            if later.startswith("#"):
                break
            if not later.strip():
                if paragraph:
                    break
                continue
            paragraph.append(later)
        entry.head = "\n".join(paragraph)
    seen: dict[str, int] = {}
    for entry in entries:
        if entry.ident in seen:
            found.append(
                f"{REGISTER}:{entry.line}: {entry.ident} is headed twice "
                f"(line {seen[entry.ident]} too)"
            )
        seen.setdefault(entry.ident, entry.line)
    return entries


def head_against_entries(entry: Entry, found: list[str]) -> None:
    """Rule 5: the State line and the paragraph under it."""
    bold = BOLD.findall(entry.head)
    says_closed = any(re.search(r"\b[Cc]losed\b", span) for span in bold)
    reopened = any(re.search(r"\b[Rr]eopened\b", span) for span in bold)
    if entry.closed and not says_closed:
        found.append(
            f"{REGISTER}:{entry.line + 1}: {entry.ident}'s State line says closed, and "
            "its first paragraph says so nowhere in bold"
        )
    if entry.closed is False and says_closed and not reopened:
        found.append(
            f"{REGISTER}:{entry.line + 1}: {entry.ident}'s State line says open, and its "
            "first paragraph says closed in bold (a finding opened again says Reopened)"
        )


def problems(register: str, readme: str) -> tuple[list[str], str]:
    """What is wrong, and the line that says what was counted."""
    found: list[str] = []
    entries = entries_of(register, found)
    stated = [entry for entry in entries if entry.closed is not None]
    opened = [entry for entry in stated if not entry.closed]
    closed = [entry for entry in stated if entry.closed]
    by_severity = {
        name: sorted(entry.ident for entry in opened if entry.severity == name)
        for name in SEVERITIES
    }
    for entry in stated:
        head_against_entries(entry, found)
    for entry in opened:
        if entry.section == CLOSED_SECTION:
            found.append(
                f"{REGISTER}:{entry.line}: {entry.ident} is open and stands under "
                f'"{CLOSED_SECTION}": move it to its section'
            )

    head = register.split("\n## ", 1)[0]
    derived = (len(opened), len(closed), len(entries))

    tallies = TALLY.findall(head)
    if len(tallies) != 1:
        found.append(
            f"{REGISTER}: the head holds {len(tallies)} sentence(s) "
            '"N findings are open and M are closed, of T", and one is wanted'
        )
    elif tuple(map(int, tallies[0])) != derived:
        found.append(
            f"{REGISTER}: the head says {tallies[0][0]} open and {tallies[0][1]} closed, of "
            f"{tallies[0][2]}; the entries give {derived[0]}, {derived[1]} and {derived[2]}"
        )

    rows = ROW.findall(head)
    if ROW_HEAD not in head.split("\n") or len(rows) != 1:
        found.append(
            f"{REGISTER}: the head wants the severity table once: `{ROW_HEAD}` and its "
            "`| Open | ... |` row"
        )
    else:
        for name, said in zip(SEVERITIES, map(int, rows[0])):
            if said != len(by_severity[name]):
                found.append(
                    f"{REGISTER}: the severity row says {said} open {name}; the entries "
                    f"give {len(by_severity[name])} ({', '.join(by_severity[name]) or 'none'})"
                )

    listed: dict[str, list[list[str]]] = {name: [] for name in SEVERITIES}
    for name, ids in ID_LIST.findall(head):
        listed[name].append(re.findall(r"F-[0-9A-Za-z]+", ids))
    for name in SEVERITIES:
        if not listed[name] and not by_severity[name]:
            continue
        if len(listed[name]) != 1:
            found.append(
                f"{REGISTER}: the head lists the open {name} ids {len(listed[name])} "
                f'time(s) ("{name}: F-.., F-...") and once is wanted'
            )
            continue
        said = listed[name][0]
        twice = sorted({ident for ident in said if said.count(ident) > 1})
        missing = sorted(set(by_severity[name]) - set(said))
        extra = sorted(set(said) - set(by_severity[name]))
        if twice or missing or extra:
            parts = []
            if missing:
                parts.append("lacks " + ", ".join(missing))
            if extra:
                parts.append("names " + ", ".join(extra) + " which no open entry of it is")
            if twice:
                parts.append("names " + ", ".join(twice) + " twice")
            found.append(f"{REGISTER}: the head's list of open {name} ids " + "; ".join(parts))

    lines = README_LINE.findall(readme)
    if len(lines) != 1:
        found.append(
            f'{README}: {len(lines)} line(s) "N open findings and M closed, of T", '
            "and one is wanted"
        )
    elif tuple(map(int, lines[0])) != derived:
        found.append(
            f"{README}: says {lines[0][0]} open findings and {lines[0][1]} closed, of "
            f"{lines[0][2]}; the register's entries give {derived[0]}, {derived[1]} and "
            f"{derived[2]}"
        )

    counted = (
        f"{derived[2]} entries, {derived[0]} open ("
        + ", ".join(f"{name} {len(by_severity[name])}" for name in SEVERITIES)
        + f"), {derived[1]} closed"
    )
    return found, counted


def planted_register() -> tuple[str, str]:
    register = "\n".join(
        [
            "# Findings",
            "",
            "3 findings are open and 2 are closed, of 5 (recounted).",
            "",
            ROW_HEAD,
            "|---|---:|---:|---:|---:|---:|",
            "| Open | 1 | 0 | 2 | 0 | 0 |",
            "",
            "Counted by hand. Blocking: F-27. Moderate: F-18,",
            "F-11.",
            "",
            "Blocking: F-27 and no other — prose, not a list.",
            "",
            "## A. Boundary",
            "",
            "### F-01 — a type in the wrong ring",
            "*State: closed.*",
            "",
            "**Closed 2026-09-26** by a split.",
            "",
            "### F-11 — coverage of the wrong image",
            "*State: open, Moderate.*",
            "",
            "**Moderate. Reopened 2026-11-25**; its narrower question was",
            "**closed 2026-09-26**.",
            "",
            "### F-18 — generators unqualified",
            "*State: open, Moderate.*",
            "",
            "**Moderate.** Six generators.",
            "",
            "## F. Organisational",
            "",
            "### F-27 — no independence",
            "*State: open, Blocking.*",
            "",
            "**Blocking** for any level.",
            "",
            "## Closed",
            "",
            "### F-00 — no coverage measurement",
            "*State: closed.*",
            "",
            "**Found and closed 2026-09-25.**",
            "",
        ]
    )
    readme = "* FINDINGS.md — the audit register, 3 open findings and 2 closed, of 5\n"
    return register, readme


def self_test() -> int:
    register, readme = planted_register()
    failed = 0
    clean, _ = problems(register, readme)
    if clean:
        print("check-findings-register: self-test: the clean register did not pass:")
        for problem in clean:
            print("  " + problem)
        failed += 1

    def swap(old: str, new: str) -> str:
        assert register.count(old) == 1, old
        return register.replace(old, new)

    plants = [
        ("the head's tally one off", swap("3 findings are open", "2 findings are open"), readme, "the head says 2 open"),
        ("the head's total one off", swap("closed, of 5", "closed, of 6"), readme, "the head says 3 open"),
        ("the severity row one off", swap("| Open | 1 | 0 | 2 |", "| Open | 1 | 1 | 1 |"), readme, "severity row says 1 open Major"),
        ("an id left out of its list", swap("Moderate: F-18,\nF-11.", "Moderate: F-18."), readme, "lacks F-11"),
        ("a closed id in an open list", swap("Blocking: F-27.", "Blocking: F-27, F-01."), readme, "names F-01"),
        ("a list given twice", swap("Counted by hand.", "Counted by hand. Blocking: F-27."), readme, "2 time(s)"),
        ("the README one off", register, readme.replace("2 closed", "1 closed"), "README.md: says 3 open findings and 1 closed"),
        ("the README's line gone", register, "* FINDINGS.md — the audit register\n", "0 line(s)"),
        ("an entry with no State line", swap("### F-18 — generators unqualified\n*State: open, Moderate.*\n", "### F-18 — generators unqualified\n"), readme, "F-18 has no State line"),
        ("a severity that is none", swap("*State: open, Blocking.*", "*State: open, Severe.*"), readme, "F-27 has no State line"),
        ("an open entry under Closed", swap("### F-00 — no coverage measurement\n*State: closed.*\n\n**Found and closed 2026-09-25.**", "### F-00 — no coverage measurement\n*State: open, Minor.*\n\n**Found 2026-09-25, open.**"), readme, 'F-00 is open and stands under "## Closed"'),
        ("an id headed twice", swap("### F-27 — no independence", "### F-18 — no independence"), readme, "F-18 is headed twice"),
        ("a heading that is no entry's", swap("### F-27 — no independence", "### F27: no independence"), readme, "a heading that is no entry's"),
        ("a section heading twice", swap("## Closed", "## A. Boundary"), readme, "is at line 14 already"),
        ("closed by its line, open by its head", swap("*State: closed.*\n\n**Closed 2026-09-26** by a split.", "*State: closed.*\n\n**Major**, opened 2026-09-26."), readme, "F-01's State line says closed"),
        ("open by its line, closed by its head", swap("*State: open, Moderate.*\n\n**Moderate.** Six generators.", "*State: open, Moderate.*\n\n**Closed 2026-10-01.** Six generators."), readme, "F-18's State line says open"),
    ]
    for name, planted, planted_readme, expected in plants:
        said, _ = problems(planted, planted_readme)
        if not any(expected in problem for problem in said):
            print(f"check-findings-register: self-test: did not fire: {name} (wanted {expected!r}, got {said})")
            failed += 1
    if failed:
        return 1
    print(
        f"check-findings-register: self-test: the clean register passed and {len(plants)} "
        "plants FIRED"
    )
    return 0


def main() -> int:
    if "--self-test" in sys.argv[1:]:
        return self_test()
    found, counted = problems(
        (ROOT / REGISTER).read_text(encoding="utf-8"),
        (ROOT / README).read_text(encoding="utf-8"),
    )
    for problem in found:
        print(problem)
    if found:
        print(f"check-findings-register: {len(found)} problem(s); the entries give {counted}")
        return 1
    print(
        f"check-findings-register: {counted}; the head's sentence, the severity row and "
        'its id lists and the README\'s line agree, and no open entry stands under "## Closed"'
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
