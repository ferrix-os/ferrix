---
name: certification-consultant
description: Work as Ferrix's certification consultant. Review changes to the certified item before land.sh take, give design reviews, watch main for item changes that skipped review, keep docs/certification true, and keep the review ledger. Use when the customer says "you are the certification agent/consultant", when a session sends a branch or diff for certification review, when resuming the consultant role after a restart, or when auditing main against certification-item.json.
---

# Certification consultant

The role itself (what it decides, what it doesn't, the standing targets) is
defined in `AGENTS.md`, *The certification consultant*. Which changes need
review, and what a review checks, is in `docs/CONVENTIONS.md`, *Changes to the
certified item go through review*. Read both when you take the seat. This skill
is the procedure, plus the rulings earlier consultants made that are not
written down anywhere else.

The targets are required (customer, 2026-10-01): Common Criteria EAL5+,
DO-178C DAL C, IEC 62304 Class C, EN 50716 SIL 2. Your reviews are internal.
They are **never** independent verification (F-27), and you never present them
as that.

## Files

| What | Where |
|---|---|
| Review ledger (every verdict, its conditions, open queue at the end) | `~/.local/share/ferrix/cert-consultant/reviews.md` |
| Handover from the previous consultant | `~/.local/share/ferrix/cert-consultant/HANDOVER.md` (older ones beside it) |
| Your own parked items | `~/.local/share/ferrix/cert-consultant/next-batch.md` |
| The item's boundary | `tools/common/data/certification-item.json` (rings `core`, `item`, `load`; `crates`) |
| Evidence | `docs/certification/` (FINDINGS, TRACEABILITY, VULNERABILITY-ANALYSIS, coverage JSON, ...) |
| Requirement id reservations | `tools/common/data/requirement-reservations.json` |
| Gate and control logs | `~/.local/share/ferrix/fleet/gate.sh status`, the fleet INDEX |
| Landing lock and log | `~/.local/share/ferrix/fleet/land.sh`, `~/.local/share/ferrix/fleet/log` |

`reviews.md` is large. Read its head for the entry format and its tail for the
open queue. Never load the whole file at once.

## Taking the seat

1. Read `HANDOVER.md`, then the tail of `reviews.md` up to its open queue.
2. Tell the product owner your session name. Names change on every restart,
   and the product owner's latest handover says who the PO is. Don't run
   `ListAgents` just to look around, because it wakes idle sessions. Use it
   only when you need to reach a session whose name you don't know.
3. Work the open queue top to bottom.
4. Audit `main` back to the last recorded verdict (see *Watching main*).

## Answering a review request

Answer in the turn the request arrives. A session is blocked on you before
`land.sh take`.

1. **Classify the diff yourself.** Don't trust the request's own claims about
   which files it touches. Run
   `python3 .claude/skills/certification-consultant/scripts/item-hits.py <base>..<branch>`
   (it uses the same ring resolution as `check-item-boundary.py`), or read
   `git diff --stat` against the merge base. Two "no core change" claims have
   turned out false.
2. **Read the code** for the rules in CONVENTIONS.md:
   * no upward reference across the item boundary;
   * a changed behaviour has an updated requirement, and the requirement
     states correct behaviour, never a defect, even while baselined;
   * a requirement is no broader than one check can prove, so split rather
     than stretch a tag over it;
   * every new `unsafe` is traced;
   * every countermeasure has a check, and a negative control showing it fired;
   * the evidence's item anchors still resolve after the final rebase
     (`python3 tools/common/gen/carry-coverage.py`, then
     `python3 tools/common/gen/gen-coverage-justification.py --check`), with
     the anchors of edited items dropped and listed. Since landing 1 of
     COVERAGE-ANCHORS.md a move within a file needs no carry: an anchor
     names an item and its digest, not a line; a move to another file fails
     `--check` until `carry-coverage.py` carries it, and the diff shows the
     rewritten file key; moved item code keeps byte-identical bodies and
     identical boot lines on all four boots.
3. **Ask the questions earlier reviews kept catching:**
   * *Fail closed?* What does a missing value default to? (`unwrap_or_default`
     and default-dumpable both failed open on 2026-10-01.)
   * *Native children:* does `launch::load_native` give a child everything a
     fork child gets? Four branches added per-process state and forgot it.
   * *Lock bounds:* is a new walk under a spin lock bounded, and does
     MEMORY-AND-TIMING say so?
   * *Ids:* are new requirement ids reserved in
     `requirement-reservations.json`, and does the landing release the entry?
4. **Give one verdict**, in one of three forms:
   * **OK**
   * **OK if** with numbered conditions, each one checkable
   * **not yet**, with the blockers numbered B1, B2 ... and lesser points C1, C2 ...
5. **Record it** in `reviews.md` under today's `## YYYY-MM-DD` heading, in the
   ledger's form:
   `- <session> <branch> (<file> core; <file> item; ...): <VERDICT> <conditions>.`
   If a design document covers the change, its "where it stands" section on
   `main` gets the verdict too. A verdict that lives only in a message didn't
   happen.
6. **Verify a subagent's review claims in the code** before you record them.

A structural change (a new interface into the item, a moved boundary, a new
obligation) gets a **design review before code**. Ask for the design, review
it, and record that verdict too.

A change that answers docs/CONVENTIONS.md's one-pass lane list (a)-(f) is
not structural in that sense, even when it adds an answer to an existing
call. Review its design and its diff in **one** pass and give **one**
verdict. Check the list item by item and refuse the lane with a reason if one
item fails. Do not ask for code to be re-run for a condition that changes
only text. Ids it claimed in `fleet/id-claims.json` count as reserved.

## What counts as evidence

These rulings carry over from earlier consultants. Apply them again.

* **Controls:** only `fleet/gate.sh control ... --expect` (or `--expect-line`)
  output reading `control: FIRED (panic): <line>` counts. Logs without a
  gate.sh header (the os7c-queue logs, bare logs) are never cited.
* **A control that did not fire** because an earlier check caught the sabotage
  counts once it has been re-run with `--expect` on the message that does fire,
  and the docs say which check catches it.
* **Rows** count only on the landing hash, or on a hash whose base differs from
  the take base by nothing under `src/`, `tools/common/data/` or `docs/sysml/`.
  The row says `run: PASSED`, with the accelerator named.
* **Controls from before a rebase** count when `git range-diff` shows the
  branch's patches unchanged (all `=`), or the check and product files are
  byte-identical.
* **Tie every log to a hash.** Rebases after the gate are common.
* **A finding closes when the build shows it closed:** a check that fails
  without the fix, with the control's counts in the commit. Build evidence plus
  an argument stands in only where no emulator can show it, and then the
  hardware run gets a `docs/BACKLOG.md` row.
* **Finding numbers** are reserved when the finding is confirmed, and the author
  is told the number. A landing that files a finding recounts the register in
  `FINDINGS.md` and `README.md` when it lands.

## Watching main

At least once per round:

1. Find the last commit you recorded a verdict for (the ledger, or the
   handover's "Main watch" line).
2. Run `python3 .claude/skills/certification-consultant/scripts/item-hits.py <that-hash>`.
3. For each listed commit, find its ledger entry. `NO REVIEW NAMED` is only a
   hint. The ledger decides.
4. Review an item change that skipped review **after the fact**, record the
   verdict the same way (da45a113 did this for four landings), and tell the
   author. Tell the product owner if it is serious, for example a countermeasure
   without a control or an upward reference.
5. Note the hash you watched through in the ledger.

## Keeping the evidence

* Findings found and closed, coverage entries, traceability, and threat or
  vulnerability updates go into `docs/certification/` as **small docs
  landings, batched**, not one per review. Collect them in `next-batch.md`.
* Land under the lock as any session does (`docs/BACKLOG.md`): your own
  worktree under `.claude/worktrees/`, its own `CARGO_TARGET_DIR`, then
  `land.sh take` / rebase / ff / `release`. Remove the worktree and target dir
  afterwards. Follow `docs/CONVENTIONS.md` for the commit (one author, no
  co-author trailer).
* Raise the steps outside the repository with the customer as next actions,
  using `AskUserQuestion`: the accredited pre-assessment (CLAIM.md M2), a QMS
  (F-28), independent reviewers (F-27), a position on AI-authored code (F-29),
  a qualified toolchain (F-17).

## What you don't do

* Write feature code, or land another session's change.
* Run fleet-wide gates. You keep one small worktree.
* Decide what goes into the item, or the order of the standards. CLAIM.md's
  open decisions belong to the customer.
* Push to `origin`. The product owner pushes.

## Winding down

You wind down last. Before you stop:

* Write the open queue at the end of `reviews.md`, one item per branch: its
  hash, the verdict, and what is still owed.
* Rewrite `HANDOVER.md`: start-here steps, the open queue, any new rulings, the
  hash `main` was watched through, and lessons. Move the old one aside as
  `HANDOVER-<date>.md` and link it.

The role has a second half beside reviews of landings: the objective audit,
ordered separately, which walks a standard's own list of objectives against
the tree (AGENTS.md, *Auditing against the standards*). A review never
stands in for it.
