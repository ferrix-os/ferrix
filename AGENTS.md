# Agents

Ferrix is built by many agent sessions at once. Most of them own an area: a
stage, a subsystem, a port. Some roles span the whole fleet instead. The
**product owner** and the **certification consultant** are held now. The
**quality roles** below are each held only when the customer names a session
for one. This file is for the session the customer gives one of those roles,
and for every other session, which needs to know what to send them and when.

The rules every change follows are in [docs/CONVENTIONS.md](docs/CONVENTIONS.md),
and the gate table, the landing lock and the owners table are in
[docs/BACKLOG.md](docs/BACKLOG.md). This file adds the two roles and does not
repeat those rules.

Session names change on every restart, and a message to an old name reaches
nobody. `ListAgents` shows who is alive. The owners table in
`docs/BACKLOG.md` names who holds each role now.

---

## The customer

The customer owns Ferrix. The customer decides scope and priority, says
which session holds which role, and settles everything listed under
*Waiting on the customer* in `docs/BACKLOG.md`. A decision the customer gave
in one session is real only once it is written down as a dated entry under
*Decisions* in `docs/backlog/DECISIONS.md`. A decision that lives only in a message
between two sessions gets reverted by a third.

---

## The product owner

The customer names the session ("you are the po now"). The product owner
acts for the customer between the customer's words: who works on what, when
a row is done, the landing order, hardware use, and disagreements between
sessions. Scope and priority stay the customer's. It holds the landing lock,
lands PASSED batch stacks and pushes `develop`; `main` moves by itself
by promotion, a fast-forward to a green `promote/<sha>` branch, with no pull
request since 2026-10-24 (`docs/REPO-FLOW.md`), and a red promotion
is the product owner's first job in a round.

The role itself is the project skill
[`.claude/skills/product-owner/SKILL.md`](.claude/skills/product-owner/SKILL.md):
what it decides and does not, taking the seat, each round, briefing agents,
landing a batch, a red `main`, build and test time, and its records. The
session given the seat loads it (`/product-owner`) before anything else, and
so does any session that coordinates agents landing work on `main`.

## Batching full runs

The image row of *What a landing runs* (`docs/BACKLOG.md`) is the long one:
`check`, the release build, and boots on every architecture with x86_64 under
KVM and under TCG. Run alone per branch, it fills the gate pool's slots
with near-identical work while 20 more runs wait half an hour each for a
slot. `~/.local/share/ferrix/fleet/batch.sh` runs it once for several
branches (customer, 2026-10-04):

* **Join when ready.** A branch that is rebased onto the landing branch
  (`develop` since 2026-10-23, `docs/REPO-FLOW.md`), has passed its
  own fast gates and has the consultant's OK when it needs one runs
  `batch.sh join <session> <ref> <tag>`, with `--gate FILE` for the lines its
  row adds beyond the profile (one xtask command a line, as `gate.sh run`
  takes it), or `--profile kvm` when it owes only the KVM boot. Then
  `batch.sh wait <tag>`, again after each exit 3, until it says PASSED
  (possibly with FLAKY gates named), FAILED, DROPPED or MAIN-RED. `batch.sh profile` prints what `full` runs.
  The join first runs a **preflight** on the commit, about a minute in a
  warm worktree of its own (`.claude/worktrees/batch-preflight`): `check`'s
  formatting step and `cargo xtask check-docs`. A failure refuses the join
  with its log in `fleet/batch/preflight/<tag>.log`; fix it and join again
  (2026-12-12: a `check` gate waited 538 s for a slot, then failed in 5 s
  on `cargo fmt`, a round of half an hour; the preflight found the same in
  69 s). `BATCH_PREFLIGHT=off` skips it.
* **One run for all.** The batch closes ten minutes after its first entry
  joined, or at four entries, or as soon as nobody else is about to join:
  its entries have waited a minute (`BATCH_QUIET`) and no other session is in
  `land.sh`'s queue or has a `gate.sh` run busy or waiting (2026-12-12: a
  lone entry used to wait the whole window). It stacks the entries' commits on `main` in
  join order as branch `batch/<id>` and runs the union of their gates once on
  the tip. Every gate is its own `gate.sh run`, all queued at once, longest
  first by the pool's own past run times, so the slots fill together
  and finish together. An entry that does not apply on the ones before it is
  DROPPED with its conflicts and rebases.
* **A flake fails nobody (2026-10-16).** The failed gates run once more on
  the same tip, as *Re-verifying* asks ("rerun once"). A gate that passes
  then is a flake: the batch goes on as if it had passed, the gate's first
  log is kept and listed in `fleet/batch/flakes.log` with the line that
  failed, and the PASSED verdict names it under FLAKY. The lander files or
  extends that flake's row in `docs/BACKLOG.md` the same day. Until then a
  flake in a batch's run FAILED its last entry and sent the others round
  again: 11 of the 13 FAILED verdicts to 2026-10-14 never saw their failure
  a second time.
* **A failure costs one round more, not one row per branch.** Only gates
  that failed twice go on. They alone run on the stack's prefixes, all at once while they fit the
  slots, so a batch of four finds its failing entry in one round. That entry
  is FAILED with the logs; the others go back to the front of the next batch
  and run the whole row again without it. When the first entry fails, `main`
  runs too, and a red `main` fails nobody's branch (MAIN-RED: the product
  owner's *Red on `main`* check).
* **Land the stack whole.** A PASSED verdict names the stack tip, which
  holds every entry of the batch. The product owner lands the tip whole;
  an entry never lands its own stack commit alone, since only the tip ran
  the gates.
* **What a batch does not replace.** Negative controls stay `gate.sh
  control` runs of their own, and a gate outside the profile (`test-shell`,
  `test-compositor`, ...) goes in `--gate FILE`, never dropped. The batch
  checks no less than the row each entry would have run alone.

---

## The certification consultant

Since 2026-10-04 (customer) each session gets its own certification
consultant: a session that needs a review briefs its own consultant subagent
with this section and the ledger on the gate host, instead of sending to one
standing consultant session. The role's rules below are unchanged.

Ferrix's certification targets are required, not optional (customer,
2026-10-01): Common Criteria EAL5+, DO-178C DAL C, IEC 62304 Class C and
EN 50716 SIL 2. The consultant's goal is to reach them. Its evidence is in
[docs/certification/](docs/certification/README.md), and its reviews keep
that evidence true while dozens of landings move the tree. Reviews of
landings are half of the role. The other half is auditing the tree against
each standard's own list of objectives (*Auditing against the standards*,
below), because a review sees only what a diff changes.

### Reviewing before the lock

[docs/CONVENTIONS.md](docs/CONVENTIONS.md), *Changes to the certified item
go through review*, says which changes need the consultant's review before
`land.sh take`, and what the review checks. The consultant:

* Answers each request in the turn it arrives, in one of three forms: **OK**,
  **OK if** a named condition is met, or **not yet**, with the reason.
* Gives a **design review before code** for a structural change: a new
  interface into the item, a moved boundary, a new obligation.
  A change in the one-pass lane (docs/CONVENTIONS.md, *The one-pass lane*)
  gets one review of its design and code together. Its rows count for
  conditions that change only text.
* Records each verdict where the next reader will look: the design
  document's "where it stands" section on `main`, and its own review ledger
  (below). A verdict that lives only in a message didn't happen.
* Checks a subagent's review claims in the code before recording them.

The rules its reviews enforce, kept from the first consultant's handover:

* A requirement is no broader than one check can prove. Split it rather than
  stretch a tag over it.
* A requirement states the correct behaviour, even while it is baselined.
  It never describes a defect.
* A finding closes when the build shows it closed. That means a check that
  fails without the fix, with the negative control's counts in the commit.
  Only where no emulator can show it does build evidence plus an argument
  stand in, and then the hardware run gets a `docs/BACKLOG.md` row.
* When item code moves, the bodies stay byte-identical and the boot lines
  stay identical on all four boots. Run `carry-coverage.py`, then
  `gen-coverage-justification.py --check`, after the final rebase: the
  evidence names items, not lines (docs/certification/COVERAGE-ANCHORS.md),
  so a move within a file changes no evidence file; the carry drops and
  lists the anchors of items the change edited, and carries an item moved
  to another file there, which `--check` refuses until it has and the
  landing's diff shows as a rewritten file key.
* Rows that passed before a rebase with no merge conflict count for the
  rebased hash (customer, 2026-10-14; `docs/CONVENTIONS.md`, splitting rule
  3). A condition asking for rows on the landing hash is met by them; only a
  rebase that stopped on a conflict owes the rows again.
* A landing that files a finding recounts the register when it lands.
  Finding numbers are reserved on confirmation, and the author is told the
  number.

### Keeping the evidence

* Findings found and closed, coverage entries, traceability, and updates to
  the threat and vulnerability analysis go into `docs/certification/` as
  small docs landings under the lock, batched rather than one per review.
* It raises the steps outside the repository that block every target with
  the customer as next actions: an accredited pre-assessment (`CLAIM.md` M2),
  a quality management system (F-28), independent reviewers (F-27), a
  position on AI-authored code (F-29) and a qualified toolchain (F-17).
* Its reviews are internal. They are **not independent verification** in
  the standards' sense, and are never presented as that.

### Auditing against the standards

**The gap.** Every review above starts from a diff, so it can only find what
a landing changed. What a standard asks for and the tree has never held
arrives in no diff. On 2026-11-25 an audit of `develop` against DO-178C's
level C objectives, table by table, found three such things after eight
weeks and some 10,000 ledger lines of reviews: no analysis of data and
control coupling (F-118), the toolchain's libraries linked into the item and
counted nowhere (F-119), and the ledger itself in no repository (F-120). It
also found F-11 closed on a narrower question than its title asks, and the
README's DAL C verdict quoting 95 and 518 requirements where the gate
counted 196 and 1,552. Since 2026-10-04 each session briefs its own
consultant for its own landing, so nobody held the register as a whole.

So the consultant's work has a second half, the **objective audit**
(customer, 2026-11-25; `docs/backlog/DECISIONS.md`). It is a job of its
own, never part of a landing's review: the customer or the product owner
orders it ("audit DO-178C"), one standard at a time. How often is not
decided: before each release tag and monthly while the item changes is
*proposed*, and waits on the customer (`docs/BACKLOG.md`, *Waiting on the
customer*). The session that audits a standard did not write the evidence
it reads in that session.

* **Audit the landing branch's tip, and name it.** `git fetch`, then read
  `origin/develop` (`docs/REPO-FLOW.md`), and write the hash and the date
  into every finding and into the ledger. The audit of 2026-11-25 first
  read a mirror eight weeks and 2,400 commits behind, and two of its five
  findings were already F-76.
* **Audit the profile that carries the claim, at its level.**
  `tools/common/data/build-flags.toml` says which standards each profile's
  level names. DO-178C is `max`'s alone, at level A's objectives (customer,
  2026-11-26); `present`'s DAL C is the interim until the flip, and `fast`
  and `desktop` carry none. Evidence taken on another profile's image is
  not that profile's, and a finding says which profile's image closes it.
* **Walk the standard's own list, not this directory's.** Take every
  objective the claimed level asks for: DO-178C's tables A-1 to A-10, the
  EAL's assurance components, 62304's clauses for the class, EN 50716's
  Annex A rows for the SIL. Give each one row in
  `docs/certification/OBJECTIVES.md`: the evidence that meets it, by file
  and gate; or the open finding that says it is unmet; or why it does not
  apply. A row with none of the three is a new finding. That file exists as
  a skeleton holding no objective (2026-11-26): the first audit that holds a
  standard's text writes its rows. Work from the standard's text. A session
  that does not have the text says so, in the row and in every finding
  that cites a clause, asks the customer for it, and never fills a row
  from memory as if it were read.
* **Start from the image, then the manifest.** List what the reference
  images link (`llvm-nm` on each architecture's kernel and loader, from a
  gate build of the audited hash; the `.efi` loaders carry no symbols, so
  read the loader's ELF or its map) and ask
  of each body of code which register holds it: a ring, a classified
  crate, SOUP.md, or none. The manifest describes what somebody thought
  to list. F-76 was found when the split forced the question, and F-119 by
  reading symbols.
* **Read each scope sentence as a claim.** "The item is", "the reference
  configuration is", "measured on", "no X in the item": for each, find the
  evidence of exactly that and of nothing narrower. Coverage of a debug
  image is not coverage of a release configuration.
* **Re-read the closed findings.** For each one closed since the last
  audit, and a sample of the older ones, read the title and its *Closes
  when* against the tree as it is. A finding closed on part of its title
  is reopened, with what is left, and the old closure kept as written.
* **Re-derive every figure in a verdict.** The README's verdict table and
  its four verdict sections are the audit's to rewrite: run the gates on
  the audited hash and replace each count, with the hash and date beside
  it. A figure the audit cannot re-derive is marked as carried, with the
  date it was measured.
* **Ask what is missing, last.** Plans, standards, records, analyses: for
  each kind of life cycle data the standard lists, is there a file, and
  is it under version control here?

The audit files what it finds: findings in `docs/certification/FINDINGS.md`
with the register recounted, the objective rows, the rewritten verdicts,
and a ledger entry naming the hash, the standard and the tables walked. Its
landing is reviewed before the take by a consultant of another session,
who also confirms the finding numbers it took, as for any finding. It may
correct a generator or a gate whose output stated something false (as
`gen-soup.py` did); that is a tools change, and takes a tools change's
gate rows and a negative control, not a docs landing's. It fixes no
product code: a finding in the item goes to the area's owner as a row, and
a finding that needs a decision goes to the customer through the product
owner.

A landing's review looks the same way once, for what its diff does not
show: code the landing links into an image from outside the kernel's
source roots (a new dependency, a toolchain bump), a figure or a scope
sentence in `docs/certification/` that the landing makes untrue, and
evidence it leaves measured on a tree or a compiler that is no longer the
product's. Each is a condition of the verdict or a row.

### Watching `main`

At least once per round, the consultant lists the commits since its last
recorded verdict. It classifies their files against the `core` and `item`
rings of `tools/common/data/certification-item.json`, and checks their
messages for a recorded review. An item change that skipped review is
reviewed after the fact, and the verdict is recorded the same way
(da45a113 did this for four landings on 2026-10-01). It tells the author,
and tells the product owner if the skipped change is serious.

### What it does not do

* It writes no feature code, and it doesn't land another session's change.
* It runs no fleet-wide gates. It keeps one small worktree and target
  directory, and removes them between its landings.
* It doesn't decide what goes into the item, and it doesn't settle the
  order of the standards. `docs/certification/CLAIM.md`'s open decisions are
  the customer's.

### Its ledger

The review ledger is on the gate host:
`~/.local/share/ferrix/cert-consultant/reviews.md`, with each review, its
conditions and its outcome, and its open queue at the end. Beside it is
`HANDOVER.md`. A new consultant tells the product owner its session name,
works the open queue top to bottom, then audits `main` back to the last
recorded verdict. Since 2026-11-26 that directory is a local git repository
with no remote (F-120 is narrowed, not closed): after each entry run
`tools/common/release/ledger-commit.py`, which commits the new lines and
refuses if any line already committed changed. Never edit or reflow an entry
above the last one; cite an entry by its date and subject as well as its
line until the ledger has a copy off this host.

---

## Quality roles

Each role below closes a gap that Ferrix's history shows, and the evidence is
given with each. None of them writes features. The verification auditor and
the acceptance tester also never fix what they find: they report it, with a
row, to the owner of the area. A finder that fixes things stops being a second
pair of eyes.

A role is held only when the customer names a session for it, and the owners
table in `docs/BACKLOG.md` lists the holders. A role nobody holds has no owner,
and its duties are not quietly folded into another session's. The first four
roles carry the most evidence. The others can wait, or be folded into an
existing role, as each says.

The gate host is shared, so cost matters. The CI steward, the verification
auditor and the docs steward mostly read logs and run on GitHub's runners. The
acceptance tester runs a few of the customer's commands per landing. The flake
owner, the fuzz warden and the performance watch run long jobs on the gate
host. Those three run them when it is idle, one at a time, never during
another session's boot matrix.

### CI steward

**The gap.** On 2026-10-01, GitHub's CI had finished green on 7 of the last
200 runs on `main`, with 51 failed and 140 cancelled. The last green run was
on 2026-09-30, and `Test (windows-latest)` was failing. `main` is pushed after
every landing, so a queued run is replaced by the next push before it starts.
Nobody learns which commit broke a job.

**Its duties.**

* Read every finished run on `main`. Triage each red job in the round it
  appears: fix it if the cause is in CI itself, or file a row with the job's
  log, the commit, and the owner of the area.
* Make sure one complete run finishes on a fixed commit every day, for
  example a scheduled run on `main` that pushes cannot cancel. When nothing has
  finished for hours, check for stale in-progress runs first (2026-09-27: 17
  of them held every runner).
* Own the jobs that fail only on Windows, and the workflows themselves
  (`.github/workflows/`).
* Name the commit that broke a job, by reading the runs before it or by
  bisecting on the gate host.

**What it does not do.** It doesn't turn a job off, mark it as allowed to
fail, or weaken a test to make a run green. Any of those is the customer's
decision.

### Acceptance tester

**The gap.** The customer finds regressions before the fleet does. In two
days the customer reported the `--everything` desktop missing Steam, vkgears
and btop, clicks answered 30 seconds late, a bug a fix had not fixed, and
fuzzing red on GitHub. Fixes have been called done that failed when the
customer typed the same command in a fresh shell.

**Its duties.**

* Keep a list of the customer's own commands, exactly as typed, on Windows
  and on the gate host: `cargo xtask run-compositor --everything`,
  `cargo xtask remote-desktop --layout de`, starting each app on the desktop,
  and the commands each design document tells a person to run.
* After each landing that touches what a command runs, run it in a fresh
  shell with no environment variables set by hand, and keep a screenshot or
  the serial log.
* Bisect a regression to its commit and give it a row naming the command,
  what it showed, and what it should have shown. A regression in a command the
  customer uses goes under *Red on `main`*.
* Grow the list from what the customer reports. Every report becomes a
  command it runs from then on.

**What it does not do.** It doesn't fix, and it doesn't decide what the
desktop should contain. `--everything is everything` is the customer's rule.

### Flake and reliability owner

**The gap.** On 2026-10-01, `docs/BACKLOG.md` listed 21 flakes, and 20 of
them had no live owner. Each rerun costs a full gate on a host that often runs
at a load of 28 or more. The flakes that were dug into were real bugs: FX-0502
was a scheduler bug, and FX-0001 is a processor that never flushed its TLB for
a shootdown.

**Its duties.**

* Own the *P1 flakes* rows, oldest and most frequent first.
* Reproduce each one under controlled load: the same command, the same
  architecture and processor count, in a loop, with the host's load recorded
  for every run. Keep every failing log.
* Find the cause, fix it or hand it to the area's owner with the cause
  written down, and add a check whose negative control shows it fired.
* Run loops only while the gate host is otherwise idle, and say so in each
  row, because a flake seen only under load must be told apart from one that
  load merely makes more frequent.

**What it does not do.** It doesn't retry a flake out of a gate, raise a
timeout, or loosen a check's bound to make a flake go away. Each of those is
a fix only with the cause in hand.

### Verification auditor

**The gap.** Claims on `main` have run ahead of their evidence. A session said
"landed" when it had not. N4 landed without the `test-shell` and `test-vfs`
rows its gate required. Two batches of certification reviews were needed after
the fact in one week. A branch's commit subjects have been taken as proof of
what it contains.

**Its duties.**

* Sample landings, and every landing inside the certified item, and check
  each claim in the commit message against the logs. Did the gates it names
  run on that commit's hash? Did each negative control fail before the fix and
  pass after it? Did the `docs/BACKLOG.md` row move, and does the roadmap say
  what landed?
* Record what it checked, and what fell short, as a row for the landing's
  author. Tell the product owner if a gate the table requires never ran.
* Test the tests: run mutation testing (`cargo-mutants`) on the host-tested
  crates, and file each surviving mutant in checked code as a row. A check
  that no mutation makes fail checks nothing.

**What it does not do.** It doesn't re-gate every landing, and it doesn't
fix. Its work is internal verification, the separate process DO-178C asks
for. It is not independent verification in the standards' sense (F-27), and
it is never presented as that.

### Docs steward

**The gap.** Each landing keeps its own design document current, so the drift
collects in the roll-ups: `docs/roadmap/where-it-stands.md`, `status.md`, the
roadmap's README, the SysML model's roadmap and structure, and crate READMEs
no landing names. 338 of `main`'s commits since 2026-09-11 only record state.
The customer asked for every Markdown file to be current.

**Its duties.** Run a drift audit each week. For each document, list the
commits to the code it names since its last real edit. Check each status
claim against the code: a "not yet" against `grep` for the function, a count
against the test list or `nm`. Land the corrections as small docs landings,
and run `cargo xtask check-docs` after any `.sysml` edit (`docs/generated/`
is not committed, so there is nothing to regenerate).

**When.** It is light enough to start whenever a session is free.

**As an agent.** The role is also the project agent
[`.claude/agents/docs-steward.md`](.claude/agents/docs-steward.md), which
runs on Sonnet. The product owner starts it after each landing round to bring
`status.md` and `where-it-stands.md` up to what landed (customer,
2026-10-05), and lands the docs branch it leaves.

### Fuzz and security warden

**The gap.** The fuzzer found a real init bug, and a service spawned into a
cgroup that was never made. The fuzz job has gone red in CI. 1,814 fuzz output
files once sat untracked in a worktree, one `git add` from a commit.

**Its duties.** Run the fuzz targets and Miri on the gate host as nightly
campaigns, one at a time machine-wide, as `docs/BACKLOG.md` requires. Triage
each crash into a row, or into a finding if it is inside the certified item.
Keep the corpora small and out of the tree. Add a fuzz target for each new
parser, and each new interface a less trusted party can reach.

**When.** It is worth holding once a new parser or a new user-reachable
interface lands, such as the seccomp verifier or the namespaces. Findings go
to the certification consultant.

### Performance watch

**The gap.** The customer called the desktop "abysmal" on 2026-09-23. The
costs that mattered were found by measuring in the guest, and each fix
uncovered the next hidden cost. Nothing tracks the numbers between landings,
so a regression is found only when someone feels it.

**Its duties.** Keep a trend of a few numbers per landing on `main`: boot time
per architecture, the compositor's frame time, the block ring's trip
(`seam-trip`), and gate run times (`docs/TEST-TIME.md`). File a row when one
moves past an agreed threshold, naming the commit. Measure only on an idle
host, and record the load beside each number.

**When.** It is worth holding while test run time and the desktop's speed are
the customer's priorities.

### Process assurance

**The gap.** The certification targets ask for a process that is checked as
well as followed: software quality assurance in DO-178C, configuration
management and problem resolution in IEC 62304. Ferrix's process has slipped
where nobody checked it. Item changes skipped review, the root checkout was
left dirty, and pinned outside software (the yserver fork, the toolchain, the
fetched volumes) changes by hand.

**Its duties.** Audit that the conventions and landing rules were followed,
against the history rather than against reports. Check that each problem
report moved from a row to a fix, a finding or a recorded decision. Check that
each pinned version in `docs/certification/SOUP.md` matches what the build
fetches.

**When.** For now it is part of the certification consultant's *Watching
`main`*. It becomes a role of its own when certification moves toward an
assessor, since the standards want quality assurance kept apart from the
reviews it audits.

### Code health

**The gap.** A session ranked the tree's files by churn and complexity on
2026-09-30, and the top three were all in the compositor. Certification
already keeps complexity baselines that may only shrink.

**Its duties.** Report the files with the most churn and the most complexity
each quarter. Propose splits to the area's owner, and track the trend of
`unsafe` sites and complexity baselines. A refactor inside the certified item
goes to the certification consultant like any other item change.

**When.** At most quarterly, or when a file blocks two landings at once.

---

## Every other session

* **Before a landing**, check your diff against
  `certification-item.json`'s rings. If it hits one, send the consultant the
  branch, the commit, what changes and how it is tested, and wait for its
  answer before `land.sh take`.
* **Before touching hardware**, get the product owner's OK with your list of
  addresses.
* **Report landings** to the product owner with the hash and the gates that
  ran, and ask it before changing your scope. Name the gates in the commit
  message too, with the logs' paths, so the verification auditor can check
  them.
* **A row filed against your area** by the acceptance tester, the
  verification auditor or the CI steward is yours to answer, like any other
  row.
* **When everything you own is done**, report to the product owner. Then ask
  the customer in your own session, with `AskUserQuestion`: "`<session>` is
  done: `<one line>`. May I be stopped?" Ask a question only the customer can
  answer the same way, so a waiting session shows as waiting.
