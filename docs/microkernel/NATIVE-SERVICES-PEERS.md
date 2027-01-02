# Native services as peers: a granted link between two apps' services

**Design for the certification consultant, 2026-12-12. Reviewed: ledger 12217, OK IF P1-P9**,
applied here; the first code landing goes to the consultant with the ids reserved and P1's and P4's
rows. Written against `develop` `a3b223b47`. The roadmap's *Native web apps behind a native web
server* ([native-upstreams.md](../roadmap/native-upstreams.md), ledger 12208) is its reason;
`NATIVE-SERVICES.md` (§3.2, §3.4, §4) is what it changes. **Status, 2026-12-21:** its item
requirements are reserved as L.object.414-419 (2001eff70, 2026-12-12), for the branch
`peers/cross-app-links`; no code is on `develop`.

## 1. What it is for, and what it changes

Today a native service talks only to its own units, to `netd` through its `net` link, to `btrfsd`
through a grant, and to the TPM service through a `tpm` link. A manifest **cannot ask for a link
to another app's unit**: NATIVE-SERVICES.md §3.2 lists it, the generator refuses it (§4.1 step 5),
`check-partitions.py` refuses "a link across apps" (§4.4), and the partition manager has no way to
hand one.

The customer's chosen route for dynamic web content needs exactly that: a native web app in an app
of its own, answering the apps component's web server over a channel, with no TCP, no port and no
cleartext on a wire (ledger 12208). This design narrows the rule instead of lifting it:

* one app's manifest **offers** a named endpoint on one of its units;
* another app's manifest **asks** for that name on one of its units;
* the **image grants** the pair, within the platform policy's caps;
* the manager makes the channel and hands the two ends, and nothing else crosses between the
  apps.

Everything §3.2 refuses stays refused, the platform's own rows included (§5).

## 2. The manifest

Two tables beside NATIVE-SERVICES.md §3.2's:

| Table | Key | Meaning |
|---|---|---|
| `[[service.offer]]` | `unit`, `name` | the unit serves the endpoint `name` (an app-qualified name, `<app>/<name>`, written as `name` alone: the app is the manifest's own) |
| `[[service.use]]` | `unit`, `app`, `name` | the unit asks for `<app>/<name>`, another app's offer |

An offer and a use are only asks. Neither reaches the description unless the image grants it (§3).
An offer that no image grants is not an error; a use that no image grants is refused, because the
unit asked for something it will not get and would wait for it (§4's refusal, with its control).

## 3. Granting, and the policy

As for every other grant (NATIVE-SERVICES.md §4.2): **the app asks, the image grants**.

* **By default** an image grants a use when exactly one carried app offers the name it asks for,
  and the policy allows the pair. The pair is then in the generated rows and in the rendered
  description the pin bump shows.
* **A grants file** can refuse a pair, and for an image that carries a claim it is **required**:
  a peer link exists there only if the reviewed grants file names it (ND-3, ledger 11563 T3).
* **The policy** (`tools/common/data/service-policy.toml`, reviewed data, T2) gains a
  `[peers]` table: the most peer links per app (`per-app`) and per image (`all`), and per app the
  apps it may reach (`allow`, empty by default: no pair exists unless the policy lists it). The
  policy's existing `[counts] links` keeps counting every link of an app, peer links included.

## 4. In the description

`ferrix-partition-desc` **version 2, one more link kind**, as `LINK_TPM` (4) was added inside
version 2 without a version bump (ledger 12217 P7): no new read path in the kernel, which links the
crate (`boot_authority.rs`, `first_rows.rs`, `kernel_item.rs`) and reads the links table already.

**The link budget.** `MAX_LINKS` (32) is shared by every link kind. The largest image today, the
apps component's web server as deployed, has 9 (7 `channel`, 1 `net`, 1 `tpm`) in 8 of the 16
rows; the policy's `[counts] links` caps each app at 16. The policy's `[peers] all` is set so that
it, plus every other link of the largest image a policy allows, fits 32. Raising `MAX_LINKS`
changes `MAX_BYTES` and the manager's static buffer, an item change of its own, not part of this.

* **`LINK_PEER` (5)**: `from` is the asking unit's row, `to` the offering unit's row, `name` the
  endpoint's name (the link's existing 32 bytes, `<app>/<name>` NUL-padded). The payload is zero.
* **The parser refuses** (D3's per-kind check): `from` or `to` not `ROLE_SERVICE`; `from` and `to`
  of the same app (that is a `channel` link); `from` equal to `to`; a non-zero payload; a name
  whose app part is not the offering row's app; the same `(from, to, name)` twice; and the same
  name offered by two rows.
* `check-partitions.py`, written apart, refuses the same on the built bytes, and also a pair the
  policy does not allow, more peer links than the policy's caps, and a peer link in an image that
  carries a claim and whose grants file does not name it. **Each refusal has a FIRED control**,
  through `gate.sh control`, and the build fails without the checker (T2 / TQL-5, `TOOLS.md`).
* The generator writes `LINK_PEER` rows only for granted pairs and refuses the rest, each with its
  own message, apart from the checker.

## 5. What the link's ends carry, and who may hold them

* **A channel alone.** The manager makes one channel pair per peer link and start (§6). Each end
  is handed with **`READ | WRITE | WAIT | TRANSFER`: no `DUPLICATE`**, as a unit's `net` end is
  (`UNIT_NET_RIGHTS`): a channel write that carries a handle needs `TRANSFER` on it, and the
  handle arrives with the rights it had, so an end without `TRANSFER` could not be handed at all.
  An end therefore cannot be copied, and can be moved only to a process its holder already
  reaches, which is its own app's; a moved end writes under another job, which the K6 check below
  refuses.
* **No handle across it unless the protocol argues for one.** The web server's rings are shared
  memory made by the ring's reader and held by its writer with `VMO_HOLD` (BTRFSD BD.2, the
  pattern `btrfsd` and the web server's own units use). So the one handle a peer message may carry
  is **a VMO the sending side made, with `READ | WRITE | MAP | TRANSFER` and nothing else (no
  `DUPLICATE`, never mapped executable)**, at most a size the protocol fixes. The kernel does not
  limit what handles a channel carries, so this is the **receiver's** rule: a unit that reads a
  peer message with any other handle, more than one, a VMO with other rights or past the size,
  closes them all and ends the link (§7's refusal row). The receiver takes `VMO_HOLD` on it before
  it maps it, and ends the link when the hold is refused (a pager-backed, file, physical or
  write-combining VMO, BTRFSD BD.2), so a peer can neither park nor fault it. While both ends are
  QM this receiver's rule is enough (ledger 12217, Q1); a kernel option on a channel refusing any
  handle but such a VMO would be a change to the channel object, for its own review if it is ever
  wanted.
* **Who may offer or ask.** Only `ROLE_SERVICE` rows. Never a platform row: not `btrfsd`, `lode`,
  `netd`, `devmgr`, the TPM service, the manager, `linuxd` or a safety partition. The parser and
  the checker refuse both ways (§4).
* **K6.** The manager reads the peer unit's job id with `object_id` on the job it made for that
  unit, as it does for a `tpm` link's grant (`services::grant_tpm`, L.object.382-383), and writes
  it beside the end in the start message and in `PEER`. Each side reads its peer end with
  `channel_read_attested` and accepts only a message whose writer's job is that id; any other, the
  kernel's `{0, 0}` included, ends the link. This is 11581 R3's every message attested as that
  unit's job's.

## 6. The manager: starting, restarting, and what a new end receives

NATIVE-SERVICES.md §4 restarts a **service** whole: a unit's end ends every job of its app, and
every `channel` link between its units is made anew. Two apps restart **independently**: the web
server must not restart because a web app did, nor the reverse.

* **The manager keeps its end of every unit's start channel** that has a peer link (today it drops
  it once the start message is written). This is the pattern it already follows for `btrfsd`,
  whose start channel end it keeps to deliver grants later (BOOT-AUTHORITY §8). It **writes** on
  these ends and never reads them: BOOT-AUTHORITY §8's "speaks no protocol" holds, as it does for
  `btrfsd`'s. A unit's end of its start channel is handed without `WRITE` (replaced to `READ |
  WAIT`, with `TRANSFER` only if handing it needs it), so that no unit can queue messages on the
  manager's end, which is never read; a QM unit could otherwise hold 256 messages of 64 KiB, and
  their handles, there, charged to no job, for as long as it runs. A row shows a unit's write on
  its start channel refused. A unit takes `PEER` only from its start channel, read attested, from
  the manager's job (11609 E1's shape). No unit's runtime writes on its start channel today
  (`ferrix-rt`'s start reads its log handle from it; the apps' unit library reads its start
  message), so the narrower end changes nothing they do; a unit with no peer link keeps today's
  dropped end.
* **At a start of either app**, for each peer link with an end in it: a new channel pair. The
  starting unit gets its end in its start message (as `channel` ends today, a byte saying which
  side it is). If the other app's unit is running, the manager writes it **one message, `PEER`**,
  on that unit's kept start channel: the link's name, the generation of the start that made the
  pair, and the new end. If the other unit is not running yet, the end waits and goes into its
  start message.
* **What a new end receives**: nothing of its predecessor's. The old pair is gone with the
  restarted side; the surviving side sees its old end's peer close, drops every request in flight
  on it (the web server answers them `502`, at most once), and takes the new end from `PEER`. No
  message crosses a restart; a request is delivered at most once.
* **A web app that is down** leaves the web server running, its route answering `503` until a
  `PEER` arrives; a web app out of restarts is down until their five minutes are over and says so, as every
  service does.
* The manager's state for this is bounded by the description: one kept start channel per unit
  (at most `MAX_PARTITIONS`), one pending end per peer link (at most the policy's `all`).

## 7. Bounds, so that one app cannot exhaust or stall another

* **Kernel memory**: queued messages are charged to no job. A channel pair counts as two objects
  against the job that made it, the manager's, and an endpoint's queue, at most 256 messages of 64
  KiB and 64 handles each (`object/channel.rs` `MAX_QUEUED`, `CHANNEL_MAX_BYTES`,
  `CHANNEL_MAX_HANDLES`), is kernel heap no job pays for: a peer can hold up to 16 MiB of it in
  the other side's queue while that side does not read. So each side reads its peer end whenever
  it is signalled, the policy's `all` is capped so that `all` x 16 MiB fits the kernel heap
  budget, and that figure is written in docs/certification/MEMORY-AND-TIMING.md. A smaller limit
  per channel is a change to the channel object, for its own review if wanted.
* **Shared memory**: every ring is made by its reader, in the reader's own job, under its own
  limit, so a peer cannot make the other side allocate; the writer holds it with `VMO_HOLD`, whose
  pages stay charged to the maker.
* **Stalls**: the receiving side's rules, stated here so the protocol's design keeps them: never
  block on a peer (rings and doorbells only, as the web server's units do today), a deadline per
  request, credits per request (the rings' existing `Credits`) so one stalled request cannot fill a
  ring for the others, and a bound on requests in flight per link, set in the web server's
  configuration within a cap the protocol fixes.
* **The policy's caps** (§3): peer links per app and per image.

## 8. Plaintext, who chooses the destination, and what changing a link costs

A request on a peer link carries a user's plaintext (ledger 12100 A3). So, under 12100 B1:

* **the endpoints the web server may send to are fixed by the measured description**: the
  granted `LINK_PEER` rows, which are in PCR 9 with the description;
* the web server's configuration, measured too, names a route's upstream by a granted endpoint's
  name, and a name not granted is refused at its start;
* a live signed plan (12100 T-A2) may choose **only among the granted links**, never add one;
* for an image that carries a claim, the pair is granted in the grants file (ND-3).

Every `LINK_PEER` row is in PCR 9 with the description, so adding, removing or renaming a peer link
is a new description and, where a key is sealed, a new approval (TPM-SEALED-KEYS.md §14). A web app
sees users' plaintext, so its code is T-C under ledger 12100 Q1: a measured service row, never
updated live.

## 9. The item, the tools, the requirements

**Files this changes, and their standing:**

| File | Standing | Change |
|---|---|---|
| `src/lib/proto/partition-desc` | item crate under `personality=user` | `LINK_PEER` (5) inside version 2, its parser checks |
| the kernel's reading of it (`boot_authority.rs`, `first_rows.rs`, `kernel_item.rs`) | item | none expected: the kernel reads the links table already and hands no peer end; the landing carries coverage, and the rows that boot a description pass |
| `src/user/system/native/partmgr` | the manager: measured in every boot, item at M7 (BOOT-AUTHORITY BA.9) | kept start channel ends for units with a peer link, those ends handed `READ \| WAIT`, `PEER`, peer link ends at start, the peer's job id by `object_id` |
| `tools/common/gen/gen-partitions.py` | generator, uncertified | offers, uses, grants, refusals |
| `tools/common/check/check-partitions.py` | the qualified tool (T2 / TQL-5) | `LINK_PEER`, the refusals of §4, each with a control |
| `tools/common/data/service-policy.toml` | reviewed data (T2) | `[peers]` |
| `src/lib/proto/pkg` (the manifest reader) | uncertified | `[[service.offer]]`, `[[service.use]]` |

**The item's requirements** (L.object range), reserved in `requirement-reservations.json` in a
docs-only landing before the code, and released by the landing that writes them:

| | Requirement | Held by |
|---|---|---|
| PEER.1 | A unit holds a peer end only for a granted `LINK_PEER` row, and only `SERVICE` rows hold one | parser, checker, the row |
| PEER.2 | A peer end carries `READ`, `WRITE`, `WAIT` and `TRANSFER`, never `DUPLICATE` | the manager's handing; a row in which a duplicate of the end is refused |
| PEER.4 | A peer link survives the other app's restart through `PEER`, and nothing crosses the restart | the manager; a row restarting the web app |
| PEER.5 | No unit of an app without a grant can reach an offer | the checker; a row with an ungranted app |
| PEER.7 | The manager names, beside each peer end, the job id of the unit at its other end | the manager; a row reading the named id against the peer's attested writes |
| PEER.8 | A unit with a peer link holds its start channel without `WRITE`, and takes `PEER` only from the manager's job on it | the manager's handing; a row in which a unit's write on its start channel is refused |

**The apps component's own requirements**, not the item's: PEER.3 (a peer message from any job
but the named one ends the link) and PEER.6 (the web server's peer destinations are the
description's granted links). Both are held by the apps' code, which is QM and outside the item
(NATIVE-SERVICES.md §4.4), so they are the apps component's requirements and rows, not L.object
ones.

**Rows** (an app test of the apps component, run by name, under `max` on x86-64): the web server
and a test web app over a granted link answer a request; the web app restarts and the next request
is answered without the web server's restart (PEER.4); an image whose second app asks without a
grant is refused at build by the generator and the checker apart, each with its control (PEER.5);
a duplicate of a peer end is refused (PEER.2); a unit's write on its start channel is refused
(PEER.8); and, in the apps component's rows, a planted writer under another job is refused
(PEER.3).

## 10. The review's answers (ledger 12217)

* **Q1**, a kernel "VMOs only" option on a channel: not needed while both ends are QM; the
  receiver's rule of §5 holds, with `VMO_HOLD` before mapping.
* **Q2**, the peer's job: the manager reads it with `object_id` and names it (§5, PEER.7).
* **Q3**, who pays for queued messages: no job; §7 caps the figure and writes it down.
* **Q4**, the manager's kept start channel: within BOOT-AUTHORITY §8 only with the unit's end held
  without `WRITE` (§6, PEER.8).

## 11. Points

About 10 to 13, as the roadmap sized it: the format and its parser 3, the manager 3, the generator
and the checker with their controls 4, the policy and the manifest reader 1, the rows 2. The
protocol, the web server's side and the app's library are the apps component's (about 25 more,
ledger 12208's roadmap page).
