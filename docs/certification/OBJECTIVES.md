# DO-178C objectives for `max`

A skeleton, started 2026-11-26 (night run, agent sebastian-27d, on
`origin/develop` at 88f5215d2). It is the file `AGENTS.md`'s *Auditing against
the standards* asks for, and it is not yet the audit. The second DO-178C
audit (2026-12-09, agent d08e, of `develop` at e29336d25, ledger 11016) did
not hold the text either: it corrected what had gone stale here, wrote no
row, and added below what it read and ran under each table's subject.

**The standard's text is not held on this host.** Everything here about
DO-178C's Annex A, the table names, the table numbers and the shape of an
objective, is from the author's memory and not checked against the text, as
`FINDINGS.md` says of its own clause numbers. So no row below is written, and
no objective is numbered or worded: writing one from memory and calling it
read is what `AGENTS.md` forbids. Each table has one placeholder row. The
first audit that holds the text replaces it with one row per objective (the
standard's own number and wording; the evidence in the tree by file and
section; a status of met, partly, not met or not assessed), and checks the
table names too.

## Whose claim, and what stands today

Only the `max` profile carries DO-178C, at level A's objectives, on AArch64,
from M7's evidence (the customer, 2026-11-26; `docs/backlog/DECISIONS.md`,
`docs/BUILD-FLAGS.md` §1 and §4). `max` builds on AArch64 since 2026-11-26,
at level `none` (`tools/common/data/profiles/max.toml`,
`docs/microkernel/FLIP.md`), and a profile that builds carries no claim
(`docs/BUILD-FLAGS.md` §2.1). Between the flip and M7's evidence no profile
carries DO-178C. So **no objective is stated as met on `max` in this file**,
and none can be until M7's evidence is taken on `max`'s image and the text
is read. The evidence in the tree today is `present`'s, taken at level C as
the interim claim until the flip, on an image `max`'s is not (F-132: `max`'s
kernel compiles a different set of files, and holds none of the load ring's
checks); it is cited below only as what a later row may start from, never as
`max`'s.

## Status values

* **met**: the evidence is read and is on `max`'s image or process.
* **partly**: the evidence is read and covers some of what the objective asks.
* **not met**: an open finding says so (cited), or the evidence was read and is absent.
* **not assessed**: nobody has read the objective's text against the tree.
* **not read from the text**: the row is a placeholder; the objective itself
  has not been read, so no status is possible.

## Annex A, as remembered

Table names are from memory. The last column names an open finding in
`FINDINGS.md` that the author knows bears on the table and has read in this
register; it is the author's reading of which table a finding touches, not from the text, a pointer and not a status for any objective.

| Table | Subject (from memory) | Objectives | Evidence in the tree | Status | Open findings that bear on it |
|---|---|---|---|---|---|
| A-1 | Software planning process | not read from the text | not assessed | not read from the text | F-28 (no quality management system), F-132 (no item definition for `max`), F-135 (the tool register; closed 2026-12-09), F-17, F-18, F-19, F-136 (tools and the compiler) |
| A-2 | Software development processes | not read from the text | not assessed | not read from the text | F-14, F-15, F-16 (the requirements and their trace), F-131 (the trace's profile) |
| A-3 | Verification of the outputs of the requirements process | not read from the text | not assessed | not read from the text | F-27 (no independence) |
| A-4 | Verification of the outputs of the design process | not read from the text | not assessed | not read from the text | F-27 |
| A-5 | Verification of the outputs of the coding and integration process | not read from the text | not assessed | not read from the text | F-17 (the compiler is unqualified), F-136 (its target), F-27 |
| A-6 | Testing of the executable object code | not read from the text | not assessed | not read from the text | F-11 (coverage measures the debug profile; reopened 2026-11-25), F-131 (by the tags in kernel source, 507 ids rest on checks `max`'s kernel does not compile; 476 by every tag in the tree), F-142 (the SysML reader can drop requirements unreported; filed 2026-12-09, after this audit) |
| A-7 | Verification of the verification process results | not read from the text | not assessed | not read from the text | F-10, F-11 (statement coverage), F-13 (no decision or MC/DC coverage), F-56 (the btrfs crates unmeasured), F-118 (no data and control coupling analysis), F-131, F-132 (no coverage of `max`'s image), F-142 (the reader the trace takes its requirements from; filed 2026-12-09, after this audit) |
| A-8 | Software configuration management | not read from the text | not assessed | not read from the text | F-120 (the review record, narrowed 2026-11-26, still open), F-134 (the gate's results and scripts), F-141 (the kernel's digest follows its build directory; filed 2026-12-09, after this audit); F-137 (this register's counts) closed 2026-12-09 |
| A-9 | Software quality assurance | not read from the text | not assessed | not read from the text | F-27, F-28 |
| A-10 | Certification liaison | not read from the text | not assessed | not read from the text | F-132 (nothing names the software a claim on `max` would be made of) |

F-119 (the toolchain's libraries in the item) bears on several tables and is
not assigned to one here; neither was F-133 (the safety manual stated a stop
`max` did not perform; closed 2026-12-09, ledger 11350, when the stop was
built), a defect of a document and of no table the author can name from memory. Which tables carry which objectives at level A, and
which of those the standard asks to be met with independence, is part of what
the text must be read for; this file asserts neither.

## What the second audit read, by table subject (2026-12-09)

Read or run on `develop` at e29336d25 by agent d08e, each item saying which.
The table a thing is put under is the author's memory of the table's subject,
as above. None of it is a status: a status needs the objective's words.
"`present`" is what the tree holds as evidence today; "`max`" is what exists
for the image DO-178C will be claimed of.

**A-1, planning.** Read: no file of the tree is a PSAC, SDP, SVP, SCMP or
SQAP (`git ls-files`, by name; the README says "none drafted"). What plans
exist are `docs/MICROKERNEL.md` §6 and §8 (the certified set and M7, the
milestone that is to take `max`'s evidence), `docs/BUILD-FLAGS.md` (profiles
and levels), [ITEM.md](ITEM.md) and [TOOLS.md](TOOLS.md). `present`: ITEM.md
and the manifest define its item, held by gates. `max`: nothing defines its
item (F-132); TOOLS.md does not name 132 of the 186 Python and shell files
under `tools/common/`, and 27 unnamed tools write or judge evidence by the
auditor's reading, 26 of them among the 132 (F-135, closed 2026-12-09: a
check now holds every tracked script, program under `tools/common/` and
xtask command to a row or a reason); the compiler route
names a target the kernel is not built for (F-136).

**A-2, development.** Run: `check-traceability.py` reads 198 high-level and
1,580 low-level requirements, 1,443 named by a check, 335 in the baseline,
and 1,226 of 6,567 product functions named by no requirement. The
requirements are not written per profile, and the trace does not say which
profile's image verifies one (F-131). Not read tonight: the design
descriptions (`docs/sysml/`, the architecture documents) against anything.

**A-3, A-4, A-5, reviews of requirements, design and code.** Run:
`cert-verdict.py` over aecf83e44..e29336d25, the commits since the first
audit: 72 commits, 56 of them the item's, each naming its review in the
ledger; four of those ledger lines were opened and match. The reviews are
one consultant's, internal (F-27), kept in a file with no copy (F-120). They
are reviews of commits: none is a review of `max`'s requirements, design or
code as a whole. Not assessed: the coding rules' gates (clippy's settings
and the rest of TOOLS.md's list), which this audit did not read.

**A-6, testing.** Run tonight on the audited commit, through the gate:
`max`'s AArch64 release image built and booted, `test-flags` PASSED (gate
`d08e-max-rel-a64`: the build line reads `profile=max level=none ... ; no
claim`, word for word the profile's). Read: the same row on the debug image
by another agent's gate (`d08a-base-flags-a64`, PASSED), and FLIP.md's B.8
sweep of `max` rows, not re-run. `test-flags` judges the flags, not the
requirements: which requirements a `max` boot verifies is not recorded
anywhere (F-131). `present`: its rows are the tree's evidence; none was
re-run tonight.

**A-7, the verification of verification.** Re-derived from the committed
files: statement coverage of the item's kernel files is 11,148 of 13,080
(85.2%) on x86-64 in the `coverage` profile and 6,824 of 7,587 (89.9%) on
AArch64 in a debug build of 2026-09-27, both carried since and neither of
`max`; `coverage-owed.json` lists 68 landings unmeasured. `max`: no coverage
of any kind; 56 of the 126 product source files with code in its AArch64 kernel
have no entry in the AArch64 evidence (F-132); no decision or MC/DC figure
(F-13, Major for `max` as a floor since 2026-12-09, ledger 11051); no coupling analysis
(F-118); the toolchain's libraries are 18.3% of its release kernel's text
and 26.3% of its debug kernel's (F-119).

**A-8, configuration management.** Read: the source is in `develop`'s
history; `gen-soup.py --check` is current for `present`'s item; the
ledger is a local repository with no copy (F-120); the gate's logs and the
gate's own scripts are in none (F-134); this register's counts were kept by
hand (F-137, closed 2026-12-09: a check derives them now). Found in passing: `Cargo.lock` at e29336d25 records
`ferrix-sched-windows` at 0.1.0 where its manifest takes the workspace's
0.3.1; `gen-soup.py`'s `cargo metadata` rewrote the lock in the audit's
worktree (restored). Not filed: a lesser note of the audit's ledger entry.

**A-9, quality assurance.** Read: F-27 and F-28 stand as written; there is
no quality assurance record, and no one independent of the authors.

**A-10, liaison.** Read: no certification authority is named, and no plan,
configuration index or accomplishment summary exists to submit. Not
assessed further.

## Owed by the item, recorded before any audit

Not mapped to a table, since the text is not held; each is for the audit to place.

* `schedule=windows`, `max`'s schedule (ledger 10241 T6, 10361 D6): no task executes outside its
  window beyond a stated bound, judged on `max`'s image on a real core, before M5's flip. Under a
  hypervisor the boot check reads a late pick after a last sample within the bound as the host's
  stall (WH.2), and on AArch64 TCG a starved host was seen running a partition's task in another
  partition's window (n27a-burst4-1); on a real core a stall is the kernel's own (an interrupt held
  off, a long handler) and is judged as an overrun. `docs/BACKLOG.md`'s idle-at-end row (678) holds
  the run.

## What the first audit that holds the text does

1. Replaces each placeholder with one row per objective, from the text, and
   corrects the table names above.
2. For each row, reads the evidence it names and gives the file, the section
   and the gate; or cites the open finding; or says why the objective does
   not apply. A row with none of the three is a new finding.
3. Takes the evidence for `max` from `max`'s image and from M7. Until M7's
   evidence exists, the rows can say what `present`'s evidence is and that
   it is not `max`'s, and what was measured on `max`'s image so far (F-132).
4. Names the text it was written from (title, edition, who supplied it), so
   the next audit knows what was read.
