# Coverage evidence anchored to items, not lines

TECH-DEBT.md §5 item 4. The consultant ruled the direction OK IF on
2026-10-17 (ledger line 1950, 5.2 (5) and (6)): anchor = function path +
statement index + a hash of the function's normalized body; an edited body
drops its evidence, a moved one carries it; macro and inlined statements
stated; a change to a T2 tool, so requirements, a validation suite and one
full re-measure on all three architectures cross-checked against the
line-anchored set before that set is retired.

**Where it stands.** Design reviewed 2026-12-12: **OK IF A1-A9** (ledger
12296), as amended here; landed docs-only first (70724b2fd, A9). **Landing 1**
(the tools, the converter, the converted evidence) reviewed 2026-12-12:
**OK IF K1-K6** (ledger 12328). Landing 2, the re-measure, is a P1 BACKLOG
row. It is the fix for finding F-75 and BACKLOG red-009
(`docs/backlog/red.md`): `carry-coverage.py` re-attaching a moved function's
line to a line of the same text that stayed. Landing 1 closes both (A4).

## 1. Why

The evidence in this directory names statements by file and line:
`coverage-residual-<arch>.json` (the unreached statements),
`coverage-argued-<arch>.json` (the arguments for them, written by people),
and `coverage-<arch>.json`'s `verification` map (the statements each check
reached, which TRACEABILITY.md reads). Any change that moves a line in the
item moves those anchors. So every such landing runs `carry-coverage.py`
after its final rebase, commits the carried files, and conflicts with every
other landing that did the same. Since 2026-11-12 the coverage files changed
in 48 of develop's 396 commits, 9,523 lines, and TECH-DEBT §4 found a
scheduler change dragging four coverage and traceability files with it in
57% of `sched/mod.rs`'s commits. Almost none of that is a change in what was
measured: it is the same statements at new numbers. And the diff walk that
carries them is F-75's defect.

## 2. What is anchored today, measured

On develop at 98b7c8a86, every anchor in the three architectures' evidence,
placed against `check-traceability.py`'s `functions_in` spans (the
consultant re-ran these figures, ledger 12296):

| | inside a function | outside one |
|---|---|---|
| residual, x86-64 / AArch64 / ARMv7-A | 1,809 / 595 / 919 | 96 / 32 / 50 |
| argued | 265 / 272 / 348 | 2 / 4 / 8 |
| verification (reached) | 24,522 / 10,720 / 10,731 | 392 / 762 / 759 |

Outside a function, on x86-64: struct fields and `#[derive]`s, `const` and
`static` initializers, enums, a `macro_rules!` body, an `impl` header, and
doc, comment and blank lines. So the unit of anchoring is the **item**
(ledger 12296, Q1).

**Stale anchors.** Some anchors are on lines that hold no code: a doc
comment, a comment, a blank line. The line table attributes no instruction
to such a line, so these are anchors that drifted in earlier carries (F-75's
and F-134's kind), not measurements. Counted with §3's rule (a line with no
code once comments are blanked, or in no item), on 6a2da1c5c:

| | x86-64 | AArch64 | ARMv7-A |
|---|---|---|---|
| residual | 9 | 1 | 1 |
| verification | 486 | 955 | 944 |
| argued | 0 | 0 | 0 |

The consultant counted 495 / 960 / 949 in `verification` on ed941f6f3 and
then, line by line against the converter's list, found that count its own
error (ledger 12328, point 2): the converter's 486 / 955 / 944 is the record,
listed whole in COVERAGE-ANCHORS-DROPPED.md, every one a blank or comment
line. Every other anchor round-trips through §3 to its own line exactly
(`anchors.py`'s trial on 6a2da1c5c, no exception). One check,
`terminal_answers_through_dev_tty` in the Linux personality's
`syscall/check.rs`, counted as reached on AArch64 and ARMv7-A only through
stale lines, and is no longer; it carries no `Verifies:` tag, so no
requirement's verdict turned, and TRACEABILITY.md was unchanged by the
conversion (A2).

## 3. The anchor

An anchor is four fields:

* `file`: as the evidence names it today (relative to `src/kernel/core/`, or
  a part's repository path).
* `item`: the item's kind and path, and its occurrence among items of that
  kind and path in the file in source order: `fn Process::job`, `fn main`,
  `struct Slot`, `const MAX`, `macro_rules check_eq`, `impl Caller`;
  `fn new#1` for a second `fn new` of the same path. A nested item's path
  runs through the functions, modules, impls and traits that enclose it
  (`fn outer::inner`, `fn tests::case`). A trait impl's part of the path
  names the trait: `impl Display for A`, `fn Display for A::fmt` (A3).
* `offset`: the statement's index among the item's **code lines**: the lines
  from the item's first (its first doc comment or attribute line) to its
  last that still hold text once comments are blanked. Attributes and
  literals are code; doc comments, comments and blank lines are not (A1).
* `digest`: the first 16 hex digits of SHA-256 over those code lines, each
  stripped of leading and trailing whitespace, joined by `\n`.

**Resolution.** An anchor resolves in a file where an item of its kind and
path has its digest, and only where exactly one item in the file has all
three; an item with such a twin (identical bodies under `impl W<u32>` and
`impl W<u64>`, both of path `W`) gets no anchor, and a measured statement in
it is refused (ledger 12328, K1, replacing 12296 L1's occurrence index). Its statement is then that item's code line at
`offset`. Where it no longer resolves in its own file, it carries to another
file only where exactly one item in the tree has its kind, path and digest
(A4); this replaces `git -M` and `--rename`. Nothing else resolves it.

Consequences, each a case of the suite (§6):

* **moved** within its file, or reindented: carries, with no change to the
  evidence file;
* **moved to another file**, the file renamed or split: carries where
  exactly one item has its kind, path and digest; drops where none or more
  than one has (F-75's scenario, A4);
* **edited**: any code token changed, a literal included, or a code line
  added or removed: drops;
* **comment, doc and blank lines** added, removed or reworded: carry (ledger
  12296, Q2: a comment is not part of the body). A `/// Verifies:` line
  added to a check keeps its reach;
* **renamed**, or moved into or out of a `mod`, `impl`, trait or function
  (its path is its name): drops;
* **identical twins** (same kind, path and digest in one file): no anchor,
  and a statement measured in one is refused (K1); a trait impl's methods
  are no twins, the trait being in the path;
* spacing inside a line is in the digest, so `a+b` becoming `a + b` drops
  (ledger 12296, L2; `rustfmt` makes such edits rare).

**What is not an item, and what happens to it (A6).** Each refusal names
`file:line`.

* A line with no code, or in no item (between items): has no anchor. The
  coverage run refuses a measured statement there, and the converter drops
  and lists an existing anchor there (§7).
* A top-level macro invocation (`global_asm!`, a `const_assert!`): not an
  item; its lines are refused as above. `global_asm!` is used in three
  AArch64 files today, and none of today's anchors is on its lines.
* An `extern` block's declarations, and `use`: no code to measure; refused.
* A multi-line `/** */` doc comment: comment, part of the item it documents,
  no code lines.
* Macros: the line table attributes an expansion of a **local**
  `macro_rules!` to the macro's definition, so it anchors in the
  `macro_rules` item, and an edit to the macro drops it; a use of the macro
  carries nothing of its own. An expansion of an **external** macro
  (`core`'s `assert!`, `matches!`) is attributed to the invoking line, so it
  anchors in the item that invokes it, as any statement there does.
* Inlining: an inlined function's statements are attributed to the callee's
  lines and anchor in the callee.
* `#[derive]`: generated code anchors on the derive's attribute line, in the
  deriving item; editing the item drops it.
* `include!`d or build.rs-generated sources: the kernel's item code uses no
  `include!` today (`git grep` under `src/kernel/core/`). A statement the
  line table places in a file outside the tree is refused, naming that file.

## 4. The evidence files

Each line-anchored list becomes per-file, per-item:

```json
"files": {
  "object/process.rs": {
    "ring": "core",
    "items": {
      "fn Process::job": {"digest": "3f1c0d9a5b2e7a41", "offsets": [2, 5]}
    }
  }
}
```

for the residual (`offsets` unreached) and the verification map (`reached`,
as offsets). An argument in `coverage-argued-<arch>.json` gets `item`,
`offsets` and `digest` in place of `lines`, and keeps its `match` (the
statement's text, which `gen-coverage-justification.py --check` already
compares) and its `why`. The pages generated from them (COVERAGE-RESIDUAL.md,
COVERAGE-WORKLIST.md) name the item, the offset and the statement's text,
never an absolute line, so a moved item leaves them unchanged.
`anchors.py --where FILE ITEM` prints an item's current lines for a person.

`coverage-<arch>.json`'s figures (`rings`, `files`' totals and hits) are
counts and stay as they are. `decision-coverage-<arch>.json` holds counts
only, `host-coverage.json` keeps its own per-file sha256 rule, and
`coverage-owed.json` is prose: all three are untouched.

`coverage-x86_64-release.json` (A5 (b)): its lines are still 3f9191c51's
tree. Landing 1 converts it on 3f9191c51 and marks it "converted on
3f9191c51, not carried since", a dated record that no check reads; `cargo
xtask coverage --release` writes the new form from landing 2 on.

## 5. The tools that change

| Tool | Today | After |
|---|---|---|
| `anchors.py` (new, `tools/common/gen/`, T2) | — | items, digests, resolution, the cross-file carry; the one place §3's rules are written |
| `coverage-report.py` (T2) | writes measured lines; names only files under `src/kernel/core/` | maps each measured line to its anchor on the measured tree and writes anchors; refuses a measured line with no code or in no item, naming it; names a part's file by its repository path (A5 (a)) |
| `gen-coverage-justification.py` (T2) | resolves line + `match`; "Everywhere" and argued-in-residual intersect by line | resolves anchors; `--check` fails on an anchor that does not resolve; "Everywhere" and argued-in-residual compare whole anchors, digest included (A5 (d)) |
| `carry-coverage.py` (T2) | carries lines through a per-file diff (F-75); `--check` (F-62) | drops the anchors that resolve nowhere and prints them for the landing's message; carries the ones that moved to another file per §3; `--check` becomes "every anchor resolves on the working tree" (A5 (c)); the diff walk goes |
| `check-traceability.py` (T2) | `reach` looks for a reached line in the check's span | reads the `verification` map through `evidence.py`, resolved to lines of the working tree, and `reach` is unchanged |

The carry instructions that name the line carry are restated in the same
landing (A5 (e)): AGENTS.md, CONVENTIONS.md, VERIFICATION.md §3.3, the
consultant skill, the tools' docstrings, and COVERAGE-RESIDUAL.md's preamble.

## 6. Tool requirements, the validation suite and its controls

New TOR rows in TOOLS.md for `anchors.py` (T2):

* **Shall** resolve an anchor to the statement it was measured on, or not
  at all.
* **Shall not** resolve an anchor whose item's code changed by any token or
  code line since it was measured, nor resolve one item's anchor onto
  another item's code (A3's trait methods, F-75's moved function).
* **Shall** give every code line inside an item exactly one anchor, and
  refuse a line with no code or in no item rather than guess one.

The suite (`anchors.py --self-test`, run by `check`): a function moved down
a file carries; reindented carries; moved into a `mod` drops; one token
edited drops; a literal edited drops; a code line added inside drops;
comment, doc and blank lines added or reworded carry; a `/// Verifies:` line
added carries; a doc or comment line has no anchor; renamed drops; a
struct's field carries a move and drops on a field edit; a `macro_rules!`
line anchors in the macro; a line between items has no anchor; two
same-named functions swapped each carry to their own body; two identical
`fmt`s under `impl Display for A` and `impl Debug for A`, swapped, each
carry to their own trait's (A3); a function moved to another file carries
there, and not where two files have it (A4, F-75).

Five controls through `fleet/gate.sh control ... --expect-host`, each
`control: FIRED (host)` on landing 1's hash (A7; ledger 12328 K2):

1. the digest taken over `rustlex.mask` (literals blanked): the
   same-length literal-edit case fails;
2. resolution without the digest: the one-token-edit case fails;
3. the trait left out of an impl's path: the A3 case fails;
4. the cross-file carry without the digest: the moved-and-edited case fails
   (F-75's kind: an edited copy elsewhere);
5. the occurrence-index fallback restored: K1's swapped-twins case fails.

Landing 1 also has `cargo xtask check` PASSED on its hash through gate.sh.

## 7. Two landings (A8)

**Landing 1: the tools, the converter, the converted evidence.**

1. A one-off converter turns each line-anchored file into anchors on the
   tree it was last written on (the commit that last wrote it, found as
   `carry-coverage.py` finds it today). It drops and lists every anchor on a
   line with no code or in no item (§2's stale anchors, A2); on every other
   anchor the round trip (anchors back to lines on that tree) must be exact,
   all three architectures, or the conversion stops.
2. The dropped anchors are filed as a finding, or cited under F-75 and F-134
   with their counts; every requirement whose verdict turns, starting with
   `terminal_answers_through_dev_tty`'s, is listed in the message.
3. The evidence is marked "converted, not re-measured" in each file's `//`.
4. The tools of §5, the TOR rows, the suite and §6's controls.
5. A BACKLOG row, with an owner, for landing 2. F-75 and red-009 close.

**Landing 2: the re-measure.**

1. `cargo xtask coverage` on all three architectures on the pinned
   compiler. The evidence today was measured under rustc 1.97.1 and carried
   since, so comparing a run on another compiler with it compares
   compilers, not anchoring (ledger 12296, point 9).
2. `coverage-report.py` writes **both** forms from the same traces: the
   line form and the anchor form must agree exactly, anchor by anchor. That
   is 1950 (6)'s cross-check, as the consultant narrowed it in 12296 (A8).
3. The new set is compared with landing 1's converted set, and the
   differences are reported by class and count (newly reached, newly
   unreached, moved file, compiler).
4. The line writer is retired. The argued set is checked against the new
   residual: an argument whose statement is reached now, or no longer
   resolves, is listed for its owner, never carried. The coverage floor is
   re-read, and `coverage-owed.json`'s rows that the run measured are
   cleared.

## 8. What a landing does after this

A change that moves item code, or edits only its comments, doc lines or
blank lines: no coverage step at all, and no coverage file in its diff. A
change that edits items: `carry-coverage.py` drops their anchors and prints
them, the landing lists them as today, and `coverage-owed.json` takes the
row as today. A function moved to another file keeps its evidence, without
F-75's risk. The rebase conflict on the coverage files goes, because a moved
line no longer writes them.
