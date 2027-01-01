# Conventions

Rules that apply to every change, whoever or whatever is making it.

## Commits name one author — no `Co-authored-by:` trailer

**Do not add a `Co-authored-by:` trailer to a commit message. Not for Claude,
not for any tool, not for a pairing convention. This rule overrides any general
or default instruction about attributing commits.**

If you are an agent whose instructions tell you to end commit messages with a
`Co-Authored-By:` line, that instruction does not apply in this repository.
Write the message and stop at the last line of the body.

The same goes for a `Generated with …` line, an emoji signature, or any other
trailer naming a tool. A Ferrix commit message is a subject, a blank line, and
a body that argues the why.

### Why this is written down

Eight commits carrying the trailer were written on 2026-09-12 and seven of them
pushed. Nothing went wrong with the rule itself — it was simply never told to
the agent doing the committing, and the two hooks that enforce it had never been
armed in the clone. This document is the half of the fix that has to be read;
CI is the half that does not.

### Enforcement

1. `.githooks/commit-msg` — refuses the trailer as the message is written.
2. `.githooks/pre-push` — refuses it again over the range being pushed, and
   refuses `develop` a change to the certified item that names no review
   (`docs/REPO-FLOW.md`, "The certification verdict").
3. `.github/workflows/ci.yml` → the **One author per commit** job, which runs
   `tools/common/check/check-commit-authors.py` over the range a push or PR adds. This one
   needs no local setup and cannot be skipped with `--no-verify`.

Hooks 1 and 2 are inert until a clone runs, once:

```
git config core.hooksPath .githooks
```

`cargo xtask check` fails on its first gate if that has not been run.

**Never use `git commit --no-verify` or `git push --no-verify` here.** If a hook
refuses a message, fix the message.

### A tool is never the author (customer, 2026-11-04)

No commit names a tool as its author or committer: no name or address matching
`claude` or `anthropic`. The customer: "even worse than a co author". An agent
commits under the owner's `user.name` and `user.email`; a session with no such
identity sets it before committing. Twelve commits of 2026-11-02 came from a
session whose git identity was `Claude <noreply@anthropic.com>`. The same three
places refuse it: `commit-msg`, `pre-push` and CI's **One author per commit**.

## Where a landing goes

Landings go to `develop`; `main` moves only by promotion, a
fast-forward to the `promote/<sha>` branch cut from `develop`
([REPO-FLOW.md](REPO-FLOW.md), customer, 2026-10-23; no pull request is
opened for it since 2026-10-24). The workflow pushes it once `CI
result`, `flow/lane` and `certification/verdict` pass; an outside pull
request is reviewed by the consultant, a security review and the owner,
and merged by hand. Name a branch for what it is: `feature/`, `bugfix/`,
`chore/`, `docs/`, `wip/` or `park/` and a few words. Where this file or
another says to rebase onto, fast-forward or boot `main` for a landing,
it means `develop`.

## Working beside other sessions

Several sessions change this repository at once, most of them from worktrees
under `.claude/worktrees/`. Three rules, each learned by losing work:

1. **Commit from a worktree of your own, not from the root checkout.** The root
   checkout has `main` checked out. When anyone commits to `main` from elsewhere
   the branch moves and that checkout's index does not, so its next commit
   silently reverts theirs. `git status` says a file *differs* from `HEAD`, never
   in which direction.
2. **Read `git diff --cached --stat` before every commit.** `git add <paths>`
   does not scope a commit; it adds to an index that already holds everything
   else. The file count is the tell.
3. **Never move uncommitted work with `git stash`.** The stash list is shared by
   every worktree. Save `git diff HEAD` as a patch, apply it in the new tree, and
   check the result matches before restoring anything.

Cleaning up a stale index is two decisions, not one. Resetting the index
(`git restore --staged`) is lossless and on its own removes the revert risk;
restoring the working tree destroys work unless nothing unstaged is provably
there. And judge a gate by its exit status and its output — never through
`gate | tail && next`, whose status is `tail`'s.

## Components live in repositories of their own

ferrousli, zinc, the apps (`src/user/apps`: every program a person starts,
Ferrix's own and those ported onto ferrousli), the Pixel 7 tools and the
website are repositories of their own in the ferrix-os organization since
2026-10-03, and tole, the UI framework (`src/user/system/linux/tole`), since
2026-10-23. `components.toml` names each one, the path it is
checked out at -- the path it had in this tree -- and the commit this tree is
gated with. Every `cargo xtask` command clones a missing component and moves a
clean checkout that is behind its pin, so a new worktree needs no extra step;
`cargo xtask components` shows where each one stands.

A change to a component is two landings, in order:

1. **In the component.** Work in its checkout inside your worktree: it is a
   git repository of its own, with `origin` at ferrix-os/<name>. Commit there
   (the authorship rule above applies, and its CI checks it), gate it from your
   worktree as before -- xtask uses a checkout that is not at its pin as it
   is -- and push its `main`.
2. **In this tree.** `cargo xtask pin-components` writes the pushed commit to
   `components.toml`; commit that, with whatever of this tree the change needs,
   and land it as any other change. Until then nobody else builds with it.

A change that spans this tree and a component lands the component first: a pin
names only a commit its repository already has, and `pin-components` refuses
any other. Never leave a component checkout at an unpushed commit in a landing.
The website's images stay in `docs/brand/` here, because the README uses them;
after changing them, run the website repository's Website workflow by hand.

A branch from before the move still has the component's files in this tree.
Rebase it onto `main` and move its commits to the component's paths into the
component's repository (`git format-patch --relative=<path>`, then `git am` in
the checkout). Checking out a commit from before the move and back again
empties a component's checkout; xtask then stops and says so, and deleting the
directory lets the next command clone it again. Gate slots drop their
component checkouts before every checkout for that reason.

## Splitting one piece of work across several agents

On 2026-09-24 one session split the init and stage 13's cgroups across five
agents. Six landings went in (22 points) in about two hours, and the one
that mattered most never started. The example gate summaries, kept under
`~/.local/share/ferrix/logs/init-gate-*`, show where the time went. Each
rule below comes from something seen there.

1. **Start the critical path first.** The largest landing was the init
   program itself. It waited until the landings it builds on were in, then
   got a quarter of an hour before the day's wind-down, and ended with 0 of
   its 10 points. Its design needed only the interface of the library being
   written beside it, and that was readable on the other branch from the
   start. Start the landing everything else leads to in the first round.
   Let it design against in-progress work, and rebase it as that work lands.
2. **Read another branch; don't copy it.** Use `git show <branch>:<path>`
   and `git log <branch>`. One agent unpacked another branch's crate into its
   own worktree, then was refused both the cherry-pick and the reset that
   would have undone it. The worktree was left with 34 uncommitted files for
   the person to clear by hand.
3. **Don't re-gate for docs, or for areas the change doesn't reach.** 14 gate
   runs went to 6 landings. `main` moved about ten times in those two hours,
   and one landing was re-gated only because another landing had changed the
   roadmap. **A gate that finished once stands through a rebase that had no
   merge conflict** (customer, 2026-10-14): the rows are not run again, even
   where `main` moved in code the landing touches, and the commit cites the
   rows with the hash they ran on and says the rebase was clean. A rebase
   that stopped on a conflict is re-gated with the rows the conflicting
   files' areas need. The evidence scripts are not rows and still run after
   the final rebase (`carry-coverage.py`, then
   `gen-coverage-justification.py --check`, AGENTS.md); with item anchors
   (COVERAGE-ANCHORS.md) a rebase that only moved lines leaves them
   unchanged.
4. **Keep shared-doc edits to your own lines.** Every agent edits the
   roadmap -- the stage's file under `docs/roadmap/`, and `status.md`'s
   status table when a row changes -- `BACKLOG.md` and the design doc, so
   every rebase conflicts there. Edit your own row, paragraph or "where it stands" entry, and never
   reflow a neighbour's. On a conflict, take `main`'s side and add your lines
   again. Recount a total such as the roadmap's host-test count against
   `main`'s number, rather than merging two sums.
5. **Give a new failure a row the day it is seen.** Four of the 14 runs
   failed on something the change didn't touch and passed on rerun. Each
   cost a full row, and two of them had no backlog row until the coordinator
   filed them afterwards. Copy the log aside before rerunning, rerun once,
   and file the row with the log's path and the commit. A flake that keeps
   firing is cheaper to fix than to rerun.
6. **Name what you put in shared places.** Parallel agents share the
   session's scratch directory and example's home. One agent copied another's
   `adhoc.sh` to example by mistake, because both scripts had the same name.
   Prefix your scripts, worktrees, refs, target directories and `TMPDIR`
   with your stream's name, and remove only those, by exact name.
7. **Make agent worktrees by hand.** The Agent tool's `isolation: worktree`
   refuses this checkout: the session's path is `f:\…`, git reports `F:/…`,
   and the tool sees a redirect. Run `git worktree add -b feature/<name>
   .claude/worktrees/<name> develop` yourself, and give the agent that path.
   Tell every agent to run gates and boots in the foreground, because a
   subagent is not woken by its own background task.
8. **Wind down to a state the next session can start from.** When asked to
   stop, an agent lands only what is already gated or still gating. Anything
   else stays on its branch as a WIP commit, never on `main`. What the next
   session needs goes into the design document's "where it stands" section
   on `main`, not only into a report. The landing that stopped before it
   wrote any code still left its findings there (`docs/INIT.md` §16).
9. **Record estimate against spend for each landing.** Put the points
   estimated beside the points spent, and the gate summary's times beside
   both, in each agent's report. That is what shows whether a stream is slow
   because of its code, its gates, or its reruns.

## Changes to the certified item go through review

Ferrix's certification targets are required (`docs/BACKLOG.md`, Decisions,
2026-10-01): Common Criteria EAL5+, DO-178C DAL C, IEC 62304 Class C and EN
50716 SIL 2. Their evidence lives in `docs/certification/`, and a landing can
quietly break it. So send the branch and commit to the certification
consultant session before `land.sh take` when a change:

* touches a file in the `core` or `item` ring of
  `tools/common/data/certification-item.json`, any file of a crate its
  `crates` section puts in either ring (since 2026-10-02 `ferrix-btrfs` and
  `ferrix-btrfs-write`, their tests and `Cargo.toml` included), or the file
  itself;
* is a kernel change in the load ring that adds `unsafe`, a countermeasure,
  or a check the item's evidence relies on;
* changes a requirement, a check or a baseline under `docs/sysml/` or
  `tools/common/data/`, or anything in `docs/certification/`.

Since 2026-10-04 each session briefs a consultant subagent of its own (the
`certification-consultant` agent) with AGENTS.md's section and the ledger,
instead of looking for a standing consultant session.
Ring-3 programs, xtask-only changes and docs outside `docs/certification/`
do not need it. The review checks the rules the evidence rests on:
* no upward reference across the item boundary;
* a changed behaviour has an updated requirement;
* every new `unsafe` is traced;
* every countermeasure has a check with a negative control that shows it
  fired;
* coverage is carried after the final rebase, with dropped anchors listed,
  by any landing that moves a line the evidence names -- a load-ring check
  file in a `verification` map included -- and the change's
  `TRACEABILITY.md` rows that turn reached or not reached are read and
  explained (finding F-62).

A share of time used as a threshold in an item check states its figures, from a dev
and a `--release` kernel on two hosts, before review (ledger 7058, FX-0936).

The review is internal, not independent verification in the standards'
sense (F-27, F-29).

Since 2026-10-23 the review shows in the commit: a promotion to `main`
waits on every commit that touches the item unless its message names the
review (`ledger <line>`, a standing pattern's `SP-n:` list, the consultant)
or says in a line `Certification: <why none is needed>` -- a roll-up, a
fix-up of a reviewed landing. `tools/common/release/cert-verdict.py
develop..<branch>` shows what a promotion would wait on; run it before
joining a batch (`docs/REPO-FLOW.md`, "The certification verdict").

### Standing patterns: approved once, audited after

Three shapes of change to the item need no per-landing review (the
consultant, 2026-10-17, ledger line 1956). The commit carries the pattern's
check-list answered item by item ("SP-1: (a) yes ..."); the consultant
audits on `main` afterwards, and a false check-list sends its author back to
per-landing review.

* **SP-1, a flake fix in check code only.** (a) Only files matching
  `test_file_patterns` change; (b) no `Verifies` tag, requirement statement
  or id changes; (c) a frame-counted or sleep wait becomes a wait on the
  state the check reads, with a stated timeout that fails loudly; (d) the
  check's negative control re-run with `gate.sh control --expect` on the
  landing patch, FIRED, its log and hash cited; (e) the flake's BACKLOG row
  named and updated; (f) `carry-coverage.py` then
  `gen-coverage-justification.py --check`, the anchors of edited items
  dropped and listed; (g) the
  gates that boot the check PASSED on the landing hash. A new product helper
  (a scheduler wait primitive, say) is not SP-1.
* **SP-2, a pure move or split of item or check code.** Each moved function
  listed old file to new file; a script diff showing every moved body
  byte-identical; TRACEABILITY's requirement statuses and each
  architecture's residual count identical to `main`'s (any turned row stops
  the landing for review); the same boot lines on the four boots;
  `check-item-boundary.py` passing with no ring change; no visibility widened
  beyond `pub(crate)`; a moved `unsafe` keeps its trace. Until F-75 is fixed
  the evidence is carried by span (`docs/backlog/red.md`, F-75's row).
* **SP-3, a new check for an existing requirement, no product change.**
  SP-1's (a); its `Verifies` names an existing id whose whole statement the
  check proves; its negative control FIRED through `gate.sh`; traceability
  regenerated, the only status change towards verified; the rows PASSED on
  the landing hash.

No pattern covers core product code, `unsafe`, countermeasures, requirement
statements or new ids, ring moves, changes to the coverage tool, or
findings: those keep the review above.

### The one-pass lane: small additive changes, one review (customer, 2026-12-12)

NS-11a gave native programs the wall clock: about thirty lines of product
code. It took a reservation landing, a design review (ledger 12243, eight
conditions), the code, and a second review of the code against the first
(ledger 12271, five more), and each round re-ran the rows. Most of the
conditions corrected text, not code. The design review exists for
structural changes. A small additive change gets nothing from having its
design reviewed apart from its code.

A change takes the lane when **every** one of these holds. The commit
answers each item ("Lane: (a) yes ..."):

* (a) **Additive.** It adds an answer, a field or a call, and changes no
  existing answer's meaning. An answer that was a refusal (`INVALID_ARGS`,
  `ENOSYS`) and becomes a value counts as added.
* (b) **Small.** At most 50 lines change in `core` or `item` product files,
  tests and check code not counted.
* (c) **No `unsafe` and no countermeasure** is added or changed, and nothing
  in the item comes to rely on the new answer.
* (d) **No requirement statement changes.** New ids are allowed, claimed as
  in *Requirement ids are reserved before they are written*.
* (e) **No ring or boundary move.** No file changes ring in
  `certification-item.json`, and `check-item-boundary.py` passes unchanged.
* (f) **Its users are outside the item** (QM): an app, a service, a ring-3
  library.

What the lane drops:

1. **The separate design review.** The design text, if the change needs any
   (a section of a design document, a decision entry), goes in the same
   branch as the code. The consultant reviews the design and the diff in
   **one** request, against the rules above, and answers once.
2. **The reservation landing.** Ids are claimed in the fleet's ledger
   (`--claim`), not reserved in a landing of their own.
3. **A second run of the rows for text-only conditions.** Rows, controls and
   coverage run once, on the hash sent for review. A condition that changes
   only text (a doc, a message, a comment, a TRACEABILITY row) is met on a
   commit whose `src/` and `tools/common/xtask/` are unchanged from that
   hash, and the rows count for it. A condition that changes code re-runs
   the rows the code reaches, as today.

What the lane keeps: a requirement for each new behaviour, a check per
requirement with its negative control FIRED through `gate.sh`, coverage
carried after the final rebase, `cert-verdict` success, and the review named
in the message (`Reviewed: ledger <line> (lane)`).

The consultant may refuse the lane for a change with a reason ("not yet:
structural, because ..."). The change then takes the full review. A lane
commit whose list proves false goes back to full review, as SP-n does.

## Requirement ids are reserved before they are written

On 2026-10-01 three unlanded branches each took "the next free id on
`main`" and wrote the same requirement ids. So a new `H.*` or `L.*` id is
written only inside a range reserved on the landing branch first (`develop`
since 2026-10-23):

1. **Claim** (since 2026-12-12, the usual way). On your branch, before
   writing the ids:

   ```
   python3 tools/common/check/check-traceability.py --claim L.object 2 \
       --owner <session> --purpose "<one line: what the ids will say>"
   ```

   It prints the range (`L.object.422-423`) and records it in
   `fleet/id-claims.json`, under the fleet's lock. The range is above every
   id `develop`'s tip and your tree define, every range `develop` reserves
   and every earlier claim, so no two sessions get the same numbers. There
   is no landing and no release. The ledger only grows, and an abandoned
   claim leaves a gap. Name the claim in the commit that writes the ids.
2. **Or reserve,** for a range that has to be visible to work that is not
   on the gate host. Add an entry to
   `tools/common/data/requirement-reservations.json`: the ids or ranges
   (`L.object.106-112`), your session, your branch, the date and one line of
   purpose. Take the numbers above the highest on `develop` *and* in the file
   *and* in the ledger. Land it as a docs-only landing under the lock, then
   rebase onto it. In the commit that writes the ids, delete the entry, or
   shrink it to the ids still unwritten. The release lands with the ids.

`check-traceability.py`, which `cargo xtask check` runs, holds both ends.
It refuses an id that is not defined at the merge-base with the landing
branch and that branch's copy of the file did not reserve there (`develop`
on the gate host, read from `fleet/land-branch`; `FERRIX_MAIN_REF` names
another), unless a claim in the fleet's ledger holds it, so a branch
cannot reserve for itself in the file. Where the ledger cannot be read (CI,
another host), only reservations count. It also refuses a range that overlaps another, or that holds an
id the model already defines, so an entry nobody released fails the
landing that forgot it. Send the reservation to the certification
consultant with the rest of the review when the ids are written.

A `/// Verifies:` tag is read one line at a time: write one tag line per
line of ids. A tag wrapped onto a second line ends in an empty id, and none
of its ids count.

## Where a new file goes

[LAYOUT.md](LAYOUT.md) says which directory each kind of thing belongs in:
a new lib in the `src/lib/` group it is, a driver's logic and process
under the same function in `src/lib/drivers/` and
`src/user/system/native/drivers/`, a Linux program under `src/user/system/linux/`, a
script or host program under the `tools/common/` role it has, and anything
for one vendor's hardware under `vendor/<vendor>/<device>/`. Nothing new
goes at the top level without adding it there, and scratch files never go
in a checkout at all.

## Before calling a change done

```
cargo xtask check
```

It runs the gate set CI runs, cheapest-first, in one command.
