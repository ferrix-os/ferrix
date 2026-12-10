# Native services: what the platform gives an app that runs as a native service under `max`

**Design for the customer's approval and the certification consultant's review, 2026-12-10
(agent d11a). Docs only: nothing is built, no id is reserved.** Read against `develop` 3042e1065:
BOOT-AUTHORITY, BTRFSD (BD.3, BD.6), K9 §4, K12, K14, K15, K16, M8 §2, `docs/APPS.md`,
`docs/NET-RING.md`, `docs/LOGGING.md` §11, `src/kernel/src/{boot_authority.rs,first_rows.rs,
random.rs,console/log.rs}`, `src/lib/proto/partition-desc`, `src/user/system/native/{partmgr,netd,
lode,btrfsd}`, `tools/common/xtask/src/{apps.rs,initramfs.rs,kernel_shape.rs}`.

## 1. The principle, and why it is needed

An app (`docs/APPS.md`: a folder in the apps component, described by its `app.toml`) can today be
a native program that a person starts. It cannot be a **native service** under a user kernel:

* **Nothing starts it.** Under `personality=user` only the kernel (three first processes), the
  partition manager (rows of the image's description) and `devmgr` (drivers) start native
  processes; init is a Linux program under `linuxd` and cannot (K15 §2.2: `PROCESS_CREATE` is
  compiled out). `lode`, a native service of this tree, does not start under `max` for that reason
  ([LODE-USER-KERNEL.md](LODE-USER-KERNEL.md)).
* **It cannot reach the network.** The native ABI has no socket; the IP stack is inside `linuxd`,
  and `netd` (M8 §2) is a link-level switch in test images only.
* **It has no storage.** `btrfsd` serves one client, `linuxd`, which mounts by its own word (BD.3's
  mount rows are not built).
* **It has no budget of its own**: no promise under `kernel_memory=retyped`, no level or window
  under `schedule=windows`, no restart rule, no log.

**Principle** (the customer, 2026-12-10, through the coordinator: "why does the main repo need
knowledge of an app"): **this repository provides generic capabilities any native app could use;
an app declares what it needs in its own manifest; the image build turns declarations into the
measured boot description; and this repository learns of a particular app only by pinning an apps
commit, as it does for every app.** No code, table, row or document here names an app. The
examples below use a hypothetical app called `example`.

Four parties, each with one job:

| Party | Does | Where |
|---|---|---|
| **The app** | **asks**: its processes, ports, storage, budgets, restart rule, tests | its `app.toml` (§3) |
| **The image** | **grants**: which apps' services this image carries, and what each may have, within the policy | the image's build input: the profile, `--app`, and an optional grants file (§4.2) |
| **The platform policy** | **caps**: what any service may ever be granted | `tools/common/data/service-policy.toml`, this repository's, reviewed (§4.3) |
| **The checker** | **verifies** the built image's description bytes against the policy and the images | `check-partitions.py`, extended (§4.4) |

The partition manager then starts what the description says, measured, as it starts `btrfsd`
(BD.6). It never reads an app's manifest.

## 2. What a native service is

A native service is one or more **units**: native processes the partition manager starts from
sealed, measured images, each in a job of its own under the partitions' job, each with exactly
the handles its description row and links give it. A unit may be handed further sealed images
(**handed images**) to build children of its own with `ferrix-process-builder` in its own job (K15):
the platform starts units; the app supervises inside its job. It is QM: it carries no
certification claim, and no safety partition may depend on it (an assumption of use, the shape of
M8's AoU-46 for `netd`), unless a later decision makes an app an item of its own (ND-9).

## 3. The manifest

### 3.1 Where

In the app's `app.toml`, as `[service]` tables beside `[package]`, `[build]`, `[image]`,
`[check]` and `[[smoke]]`: the one contract with xtask (APPS.md §3). Like `[build]` and `[image]` it
stays with the build and does not travel in the package. `app.toml` is read by `ferrix-pkg`'s own
small reader (tables, arrays of tables, strings, booleans, arrays of strings), so every number is
written as a string with its unit and parsed by the schema's own code. A separate `service.toml` is
the alternative (ND-2).

### 3.2 The schema

| Table | Key | Meaning |
|---|---|---|
| `[service]` | `restart` | `"never"` or `"up-to N"`, per unit unless a unit overrides |
| | `level` | the K9 level asked for its units (§7), within the policy's range |
| | `window` | `"shared"` (default: partition 1 with everything else) or `"own"` (§7) |
| `[[service.unit]]` | `name` | the unit's name, unique in the app |
| | `image` | a file of the app's package (a native ELF) |
| | `order` | start order among the image's services: `"early"` (before other services) or `"normal"` |
| | `promise`, `limit` | K12 promise and job limit (`"64MiB"`); the promise is counted in the partitions' promise |
| | `handed` | names of `[[service.image]]` entries handed to it sealed |
| | `restart` | overrides `[service]`'s |
| `[[service.image]]` | `name`, `file` | a further image, sealed by the kernel and handed to the units that name it |
| `[[service.port]]` | `unit`, `protocol`, `port` | a TCP or UDP port steered to the unit's network link (§5) |
| | `ephemeral` | how many ephemeral ports the unit wants for its own outbound connections (`"1024"`); the range is assigned by the build, not chosen by the app |
| `[[service.grant]]` | `unit`, `name`, `volume`, `dir`, `mode` | a `btrfsd` mount: a volume by label, a directory in it as the channel's root, `"ro"` or `"rw"` (§6) |
| `[[service.link]]` | `from`, `to`, `name` | a channel between two of the app's units, made by the manager at every start, the restarting side's end kept (§3.3) |
| `[[test]]` | (§10) | the app's QEMU rows |

Every unit gets, without asking: its job, the debug log's `WRITE` handle (bounded, rate-limited,
BOOT-AUTHORITY §3) and a `lode` door (LODE-USER-KERNEL §4).

**What a manifest cannot ask for**, whatever it says (the generator refuses it, the checker
refuses it again, the manager has no way to hand it): a device; the root job, or any job but its
own; a link to another app's unit, to a safety partition, to `devmgr` or to `linuxd`; the kernel
log, the audit reader, the processor service token or the memory scrub token; raw frames (only
steered ports); a volume or directory the policy does not allow; `RESERVE` beyond its own promise;
a level above the policy's.

### 3.3 Example

The hypothetical app `example`, a native service of two units: `front` serves TCP 443 and UDP 443
and builds children from two handed images; `vault` holds secrets and talks only to `front`.

```toml
[service]
restart = "up-to 5"
level = "8"
window = "shared"

[[service.unit]]
name = "front"
image = "sbin/example-front"
order = "normal"
promise = "256MiB"
limit = "256MiB"
handed = ["worker", "parser"]

[[service.unit]]
name = "vault"
image = "sbin/example-vault"
order = "early"
promise = "8MiB"
limit = "8MiB"

[[service.image]]
name = "worker"
file = "lib/example/worker"

[[service.image]]
name = "parser"
file = "lib/example/parser"

[[service.port]]
unit = "front"
protocol = "tcp"
port = "443"

[[service.port]]
unit = "front"
protocol = "udp"
port = "443"
ephemeral = "1024"

[[service.grant]]
unit = "front"
name = "content"
volume = "data"
dir = "services/example/content"
mode = "ro"

[[service.grant]]
unit = "vault"
name = "store"
volume = "data"
dir = "services/example/vault"
mode = "rw"

[[service.link]]
from = "front"
to = "vault"
name = "vault"
```

### 3.4 What it becomes in the description

`ferrix-partition-desc` version 2 (NS-4), extending BOOT-AUTHORITY §5's fixed-width format:

* **Roles**: `ROLE_SERVICE` (3) for a unit, `ROLE_LOG` (4) for `lode` (LODE-USER-KERNEL §3).
* **Per row**, beside today's name, digest, image path, reservation and restart rule: the job limit,
  the level, the partition number (0 until §7's window exists), the app's name (rows of one app are
  one service), and the handed images' paths and digests.
* **A links table**, `{from_row, to_row, kind, name}`, kinds:
  * `channel`: within one app; the manager makes the pair at every start of either end and keeps a
    duplicate of the end belonging to a row that restarts, so the peer's channel survives;
  * `net`: a unit's network link; the kernel makes the pair, one end to `netd` through `devmgr` (as
    `netd_ends` are made for a further Linux partition, `boot_authority.rs`), one to the manager for
    the unit, with the steered ports and the assigned ephemeral range;
  * `files`: a `btrfsd` client channel carrying a grant (§6);
  * `log`: a `lode` door (LODE-USER-KERNEL §5).
* **`first_rows.rs`**: a `SERVICE` role table (`Job` `JOB` with `RESERVE` under retyped memory for
  its own children; `DebugLog` `WRITE`; `Image` `IMAGE_RIGHTS` for handed images; `Channel`
  `CHANNEL`), and `MANAGER` gains what it hands on. `promise_for_partitions` counts service rows.
* **The manager** starts service rows after `lode` and `btrfsd`, in order, measured (K14: it
  compares `PROCESS_IMAGES` with the row's digest, as for every row), makes and keeps link ends,
  restarts by each row's rule, and reads no link. BOOT-AUTHORITY §8's "speaks no protocol" holds.

## 4. The image build

### 4.1 Generating the rows

xtask already generates a description for `fs=server` images from a row it holds
(`kernel_shape.rs`'s `SERVER_ROW`, written to `etc/ferrix/partitions` in `initramfs.rs`). It gains a
generic step, run for every image whose profile has `personality=user`:

1. Take the apps this image carries (`[image] default`, `--app`, `--everything`), and of those the
   ones with a `[service]` table. xtask names no app: it reads manifests by discovery (`apps.rs`).
2. Read the image's **grants**: by default, every service is granted what its manifest asks if
   the policy allows it; a grants file (`--services FILE`, ND-3) can refuse, narrow or remap
   (another port, another volume or directory) per app.
3. Assign each unit's ephemeral range from the policy's pool, disjoint from every other unit's and
   from `linuxd`'s.
4. Put each unit image and handed image in the initramfs under `services/<app>/`, from the app's
   built package.
5. Write the rows and links (§3.4) after the platform's own (`btrfsd`'s, `lode`'s), refusing any
   conflict: one port asked by two units, a unit name twice, a link to a unit of another app.
6. Write `linuxd`'s steered-port list into its boot page (§5) and the `netd` table into the
   description's `net` links.
7. **Render** the description: `build/<arch>/description.txt`, one table per service: units,
   images and digests, ports, ranges, grants, links, budgets, levels, restart rules. The same
   rendering for every image, so a reader never reads bytes.

### 4.2 Granting

The app asks; the image grants. A manifest is the app author's word, and the apps component is
another repository: so nothing in a manifest reaches a description unless the image's build input
allows it. By default, an image grants a service what it asks within the policy (§4.3), and a
deployment that wants less (no port 80, a read-only grant where the app asked read-write, a smaller
promise) says so in a grants file. Whether a grants file is **required** for an image that carries
a claim is ND-3.

### 4.3 The platform policy

`tools/common/data/service-policy.toml`, this repository's, one table, reviewed like any data the
item's evidence relies on:

* the ports a service may be granted (default: any but a reserved list, the ports the platform's
  own Linux side serves), and the ephemeral pool;
* the volumes and directory prefixes a grant may name (default: `services/<app>/` on a volume
  labelled for services; anything else only in a grants file);
* the largest promise and limit per unit and per app, and in all (a share of the machine the
  partitions' promise can carry under K16);
* the levels a unit may ask (§7);
* the most units, handed images and links per app.

### 4.4 Checking, measuring, reviewing

**The generator is uncertified; the checker is the qualified tool**, as BOOT-AUTHORITY §5 already
has it for the description ("`gen-partitions.py` writes it from a TOML, and
`check-partitions.py`, written apart from the generator, parses it with its own code and the built
images and refuses"; T2 / TQL-5, `TOOLS.md`). `check-partitions.py` gains the version 2 format and
the policy: it refuses, on the bytes in the built image, a row whose digest is not its image's, a
handed image whose digest is not its file's, a grant, port, level or budget outside the policy, a
port granted twice, an ephemeral range that overlaps, a link across apps, a unit whose role is not
`SERVICE`, and any `KernelLog`, device or root-job handle in a service row. Each refusal has a
FIRED control. The build fails without it.

**Measurement under `max`** is what it is for every row: the kernel seals the description and every
image it names into anonymous VMOs (BOOT-AUTHORITY §1 step 2), so the description is part of the
measured boot; the manager compares each started unit's image with the row's digest
(`PROCESS_IMAGES`); handed images reach a unit sealed, with their digests in its row, so a unit
that builds children can compare too. Each start writes its audit record (`PROCESS_MADE`, K15).

**What the consultant reviews**, and how often:

| Reviewed | When |
|---|---|
| the manifest schema, the generator's rules, the version 2 format and its parser, `first_rows.rs`'s `SERVICE` table, the manager's links | once, as a design before code, and on every change |
| `check-partitions.py` and the policy file | once, as a T2 / TQL-5 tool and its data, and on every change; the controls |
| **each generated description, as data** | for an image that carries a claim: the rendered description (§4.1 step 7) is a release artefact, checked against the policy by the checker and read by a reviewer, who signs off rows, grants, ports and budgets; never the app's code |
| the app's code | not at all: QM, outside the item, unless ND-9 |

An apps pin bump that changes a service's manifest changes the generated description of every image
that carries it; the commit that bumps the pin carries the rendered difference
(`description.txt` before and after), so the data review reads a diff of rows, not of an app.

## 5. The network: steering declared ports

The customer's rule stands: "the outside network sees one machine, one address, one DHCP client"
(2026-11-04, DECISIONS). So a service does not get a MAC or an address of its own. It gets **ports**
(NS-6):

* **`netd` in every `personality=user` image that grants a port** (today test images only), started
  by `devmgr` with the wire's driver.
* **A service port kind in `netd`** per unit with a `net` link, and a **steering table** built only
  from the description: frames to the wire's MAC whose IPv4/IPv6 TCP or UDP destination port is a
  unit's steered port or in its ephemeral range go to that unit's ring; ICMP and ICMPv6 errors whose
  quoted header names such a source port go there too (path MTU, unreachable); ARP and NDP replies
  are copied to every service port; everything else goes to the first partition's `eth0` as today.
* **From a service port**: the wire's MAC and the machine's address as source, a source port in the
  unit's own set only, ARP and NDP requests only (never replies or advertisements, so `linuxd` stays
  the one owner of the address); anything else dropped and counted.
* **`linuxd`** refuses `bind` on every steered port (`EADDRINUSE`) and keeps its ephemeral range
  disjoint from every service's, from the list in its boot page; so a Linux program can neither take
  a service's port nor see its flows.
* **The address**: static in the image's build input, or learnt by `netd` from the first partition's
  frames and offered to service ports as a read-only fact (ND-1b).
* **What a unit runs over its ring** is its own business: the ring is `docs/NET-RING.md`'s, and a
  unit is its kernel side as `linuxd`'s core is (`ferrix_netring::kernel`); this tree's `ferrix-net`
  stack is the obvious thing to run there. A system-wide native socket server for every native app
  is a later option (ND-8).
* `ferrix-netswitch` gains host tests for each rule and its fuzz target widens from Ethernet to L3/L4
  headers. `netd` stays QM (M8 N.6); the kernel's pair-making is the item's.

## 6. Storage: `btrfsd` by grant

NS-7, `btrfsd`'s owner's design (BD.3's mount rows), with these properties for any client:

* a **second client** (and more), each by a `files` link carrying a grant from the description:
  volume by label, a directory as the channel's root, read-only or read-write. `btrfsd` reads the
  grant from the description it is handed, not from the client;
* **read-only enforced by `btrfsd`**: on a read-only channel every op but `LOOKUP`, `FORGET`,
  `GETATTR`, `READ`, `READDIR`, `READLINK` and `STATFS` answers `EROFS`;
* **the root is a wall**: `LOOKUP` of `..` at the channel's root answers `ENOENT`, `.` and `..` are
  refused as names, and node numbers are per channel (already so);
* **`NARROW(dir, read_only)`** answers a new channel rooted at a directory, never wider than its
  parent channel, so a unit can give a child less than it holds.

`fs=server` makes `btrfsd` item code: the consultant's review.

## 7. Time: a level now, a window when the frame can be split

Under `schedule=windows` every manager-started job is in partition 1 of the default frame, fixed
priority inside a window, native processes at levels 0-9 above Linux programs at 10-39 (K9 §4,
WN.10). NS-8:

* **Level by manifest**: the row's level, within the policy's range for services (proposed 6-9, so
  that drivers, `devmgr`, `btrfsd` and `netd` stay above any service), set when the manager makes
  the unit's job. A unit's children take its level. If K9 cannot set a level per job at start, the
  mechanism is K9's to add.
* **The consequence to state**: under fixed priority a busy service starves every Linux program in
  partition 1. Limits inside a service bound the work an attacker can cause, not a legitimate peak.
* **Window by manifest**: `window = "own"` asks for a partition number and window of the service's
  own, which needs the frame to be split by the description: K9 §4's open BACKLOG row bound to M7
  and R.3 ("where an integrator's frame comes from"). Until then `"own"` is refused by the
  generator with that reason. ND-5.

## 8. Logging, entropy, the clock

* **Logging**: every unit gets a `lode` door; `lode` itself must first start under a user kernel
  ([LODE-USER-KERNEL.md](LODE-USER-KERNEL.md), NS-1), with the kernel log's reader (NS-2).
* **Entropy** (NS-3): `random.rs` answers reads on a machine with no credited seed and says so only
  at boot. A process that makes long-lived keys must be able to refuse there: a seeded flag on
  `RANDOM_FILL`'s answer, or a call that reads it. Kernel, review.
* **The clock** (NS-11): `runtime_settings = "fixed"` makes the clock unsettable at run time, so
  under `max` it is the RTC's from boot, uncorrected. Any service that checks certificates or speaks
  a protocol with time in it needs better. A native time service with the one right to set the
  clock, by a design of its own, is ND-6.

## 9. The apps rules for a native-service app

NS-9, xtask and `docs/APPS.md`:

* **Path dependencies**: APPS.md §3.2 names the runtime as a native app's one outside reference.
  A native service needs more of this tree's libraries (the native ABI, the net ring, the TCP/IP
  stack, the process builder, the file protocol, `lode`'s record format, the restart policy), as
  `lode-viewer` already depends on `ferrix-lode-core`. The sentence widens to "this tree's `src/lib`
  crates, by relative path".
* **Vendored outside crates**: an app that links outside crates (cryptography, say) vendors them in
  its own `third_party/`, builds offline against them, and keeps its own `deny.toml`; xtask's `asm!`
  rule and unsafe and panic audits skip `third_party/` and check instead that the directory is a
  `cargo vendor` output with checksums, that the app's `deny.toml` passes, and that no build script
  of a vendored crate runs a compiler. This tree's root workspace, `deny.toml` and SOUP.md §1 are
  unchanged; `gen-soup.py` lists each app's outside crates in a section of their own (SOUP outside
  the item). ND-7.
* **Host tests** of every crate in an app's workspace, not only one lib target.

## 10. App tests

NS-10. An app's QEMU rows live in the app's repository and run through the same gate, under any
kernel profile, with no named row here:

* **`[[test]]` in `app.toml`**: `name`; `profiles` (`["max"]`); `arches`; `memory`; `image` (the
  app plus any other apps it needs, by name in the apps component); `guest` (what the guest runs, a
  command line); `host` (an optional script in the app's folder that drives the guest through
  xtask's gateway, as `test-log-remote` reaches `lode-receive`); `expect` (lines that must appear,
  as `[[smoke]]`'s); `timeout`; `tools` (host tools it needs, by name from a registry, below).
* **`cargo xtask test-app --app NAME --test NAME [--kernel-profile P] [--arch A]`** builds the image
  with the app's services granted by default, boots it, runs the test, and judges it by its lines,
  as any row. `gate.sh run <hash> <tag> test-app --app NAME --test NAME --kernel-profile max` runs it
  in a slot, as any xtask command.
* **Controls**: a `[[test.control]]` names a patch in the app's folder and the test that must fail
  with it applied; `gate.sh control` gains `--app-patch` for it.
* **The gate table** gets one generic row: "every `[[test]]` of every app at the pinned commit, on
  the profiles it names", run on each `apps` pin bump. A failing app test fails the bump, never
  `develop`'s own rows.
* **Host tools**: `tools/common/data/host-tools.toml`, a registry of pinned host-side test tools
  (an ACME test CA, HTTP conformance suites, headless browsers, ...), each with its version and
  digest, which the gate host provides and a test asks for by name.
* **Fuzzing**: an app's `fuzz/` folder, a cargo-fuzz workspace of its own, is found by discovery
  and run by the fuzz warden's nightly campaigns beside `src/tests/fuzz`'s targets, its corpora
  kept out of both repositories (AGENTS.md, the warden's rules).

## 11. The work, as items

| # | What | Review | Points (guesses) |
|---|---|---|---|
| NS-1 | `lode` under a user kernel: the `log` row, doors held across restarts, `lode-relay`, `lode`'s native front and store (LODE-USER-KERNEL.md) | consultant (item) | 35 |
| NS-2 | the kernel log's reader: `KernelLog`, `KERNEL_LOG_READ` (LODE-USER-KERNEL §7) | consultant (kernel, item) | 6 |
| NS-3 | the random generator's seeded state, readable | consultant (kernel) | 3 |
| NS-4 | description version 2: `ROLE_SERVICE`, `ROLE_LOG`, the links table, `first_rows.rs`'s `SERVICE` table, the manager's starts, links and kept ends, `promise_for_partitions` (§3.4) | consultant (item) | 15 |
| NS-5 | the manifest schema, xtask's generator and rendering, grants files, the platform policy, `check-partitions.py`'s version 2 with its controls (§3, §4) | consultant (tool and data); PO | 12 |
| NS-6 | steering declared ports: `netd` in images that grant ports, the service port and steering table, the kernel's `net` pair, `linuxd`'s refusal and disjoint ranges (§5) | `netd`'s and `linuxd`'s owners; consultant for the kernel half | 15 |
| NS-7 | `btrfsd` by grant: more clients, grants from the description, read-only, the wall, `NARROW` (§6) | `btrfsd`'s owner; consultant (`fs=server` item) | 15 |
| NS-8 | a level by manifest now; a window by manifest when the frame can be split (§7) | consultant | 5 now; the window with K9's row |
| NS-9 | the apps rules for native-service apps: path dependencies, vendored `third_party/`, workspace host tests, the SOUP section (§9) | PO | 6 |
| NS-10 | app tests: `[[test]]`, `test-app`, `gate.sh` support, app controls, the host-tool registry, the generic gate-table row, apps' fuzz targets found by discovery (§10) | PO | 10 |
| NS-11 | a clock under `max`: a native time service with the one right to set the clock, after ND-6 | customer, then consultant | 10 |
| | **Total** | | **132** |

Order: NS-1 and NS-2 first (the customer's order: `lode` before anything that logs through it),
then NS-4 and NS-5 together (format, generator, checker), then NS-6, NS-7 and NS-8, then NS-9 and
NS-10 before the first app's service lands, NS-3 before any app makes long-lived keys, NS-11 before
any app needs a trustworthy clock.

## 12. Decisions for the customer

| # | Question | Options | Proposed |
|---|---|---|---|
| ND-1 | How a native service reaches the network | **steered ports** through `netd`, one MAC and address (§5); a service owning `eth0` (the Linux partition then gets only `int0`); a second MAC and address (reverses "one machine outside") | **steered ports** |
| ND-1b | Where a service learns the machine's address | static in the image's build input; learnt by `netd` from the Linux side | static first, learnt later |
| ND-2 | Where the manifest lives | `[service]` tables in `app.toml`; a `service.toml` beside it | **`app.toml`** |
| ND-3 | Who grants | the manifest within the policy, a grants file optional; a grants file **required** for an image under a claim | **optional now, required under a claim** |
| ND-4 | Who starts `lode` under a user kernel | the partition manager, from a `log` row (LODE-USER-KERNEL §3); the kernel as a fourth first process | **the manager** |
| ND-5 | A service's own time window | always shared; `"own"` once the frame can be split by the description | **`"own"` allowed then** |
| ND-6 | A clock under `max` | RTC only; a native time service with the one right to set it | **a time service** |
| ND-7 | Outside crates in an app | vendored in the app, audited by the app's own `deny.toml` and §9's checks; none | **vendored in the app** |
| ND-8 | A system-wide native socket server | later, when two native services want the network; never (each service runs its own stack on its ring) | **later** |
| ND-9 | Can a native service ever carry a certification claim | no, QM always; yes, as an item of its own with its own evidence | **QM** for now |

## 13. Where it stands

* 2026-12-10: this design and [LODE-USER-KERNEL.md](LODE-USER-KERNEL.md), branch
  `wip/d11a-native-services`. It supersedes this tree's earlier design branch of d11a, which is left in place.
  Not reviewed, not approved, no ids or native numbers reserved.
* Owed before code: the consultant's design review of NS-1, NS-2, NS-4, NS-5 and (with `btrfsd`'s
  owner) NS-7; the customer's answers to §12.
* Not checked: whether K9 can set a level per job at start; `netd`'s cost per frame with a steering
  table; whether `ferrix-pkg`'s manifest reader needs anything beyond its subset for §3.2 (every
  value above is a string, a boolean or an array of strings).
