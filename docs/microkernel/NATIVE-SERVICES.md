# Native services: what the platform gives an app that runs as a native service under `max`

**Status, 2026-12-21: the MVP's platform is built and on `develop`** (§13): NS-4a (e03fc642a),
NS-5a (299eb2861), NS-6a (0f6a1dece), NS-9a, NS-10a (`cargo xtask test-app`), NS-12 (881467a10),
NS-13 (the TPM-sealed key, [TPM-SEALED-KEYS.md](TPM-SEALED-KEYS.md)), and after the MVP NS-14 (seals
that survive updates), NS-11a (the wall clock, e9f907567) and NS-7b's step 2
([BTRFSD-GRANTS.md](BTRFSD-GRANTS.md)). The apps' Ferrgate is the first app that declares a
`[service]` (cdd91d7a7). Not built: NS-1 (`lode` under a user kernel), NS-2, NS-3, NS-4b to NS-6b,
NS-7b's later steps, NS-8, NS-9b, NS-10b, and the cross-app link
([NATIVE-SERVICES-PEERS.md](NATIVE-SERVICES-PEERS.md)). The text below is the design as reviewed.

**Design, 2026-12-10/11 (agent d11a). Written as docs only, before any id was reserved.
Reviewed as a design: ledger 11563 (NS-1 OK IF N1-N5, NS-2 OK IF K1-K4, NS-4 OK IF D1-D5, NS-5 OK
IF T1-T4, NS-7 OK IF B1-B4; ND-3, ND-4, ND-5, ND-9 ruled), 11576 on the MVP cut (M1-M3), and
11581 on the MVP re-cut (OK IF R1-R4); §11 lists each condition against its item. Not approved by the customer.** The customer's order
(2026-12-11): an MVP first, the rest after (§11). Read against `develop` 3042e1065:
BOOT-AUTHORITY, BTRFSD (BD.3, BD.6), K9 §4, K12, K14, K15, K16, M8 §2, `docs/APPS.md`,
`docs/NET-RING.md`, `docs/LOGGING.md` §11, `src/kernel/core/{boot_authority.rs,first_rows.rs,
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

[NATIVE-SERVICES-PEERS.md](NATIVE-SERVICES-PEERS.md) proposes narrowing the cross-app part of this list to
a named endpoint one app offers, another asks for and the image grants (reviewed: ledger 12217,
OK IF P1-P9; not in force until its code lands).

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

`ferrix-partition-desc` version 2 (NS-4; version 4 since 2027-01-02, `FIRST-PROCESS.md` §9.4), extending BOOT-AUTHORITY §5's fixed-width format:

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
* **`src/kernel/services/boot-authority/lib.rs`**: a `SERVICE` role table (`Job` `JOB` with `RESERVE` under retyped memory for
  its own children; `DebugLog` `WRITE`; `Image` `IMAGE_RIGHTS` for handed images; `Channel`
  `CHANNEL`), and `MANAGER` gains what it hands on. `promise_for_partitions` counts service rows (since 2027-01-02 the manager counts them in what it asks for).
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
promise) says so in a grants file. **For an image that carries a claim the grants file is
required** (ledger 11563 T3, ruling ND-3): the grant is then in this repository's reviewed build
input, not in the app's manifest alone. For images that carry no claim (every image today) it stays
optional.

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
| the manifest schema, the generator's rules, the version 2 format and its parser, the boot-authority service's `SERVICE` table, the manager's links | once, as a design before code, and on every change |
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

* **`netd` in every `personality=user` image that grants a port**, started by `devmgr` with the
  wire's driver: xtask builds it for every such image and the archive carries it exactly when the
  image's description holds a `net` link (`initramfs::netd_wanted`, read from the description's
  bytes), or a test sets `FERRIX_TEST_NETD`, which alone may carry `netd`'s test hooks.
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
* **The address**: by DHCP (the customer, 2026-12-11, ND-1b): the Linux side's one DHCP client
  keeps the machine's one lease, and `netd` learns the leased address from the DHCP server's answer
  on the wire and offers it to service ports as a read-only fact. How, and what the kernel and
  `linuxd` do for it: `NATIVE-SERVICES-NET.md` (NS-6a's kernel half, ledger
  11576 M3).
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
  ([LODE-USER-KERNEL.md](LODE-USER-KERNEL.md), NS-1), with the kernel log's reader (NS-2). **Until
  then (the MVP, §11.1)** a unit logs through the debug log's `WRITE` handle (BOOT-AUTHORITY §3),
  which writes into the kernel's own ring (`console/log.rs`): 128 KiB (`CAPACITY`, 1 << 17), where
  a byte is kept "until byte n + N replaces it", the oldest overwritten first, and whose per-process
  budget today is 1 MiB a second (`DebugBudget::BYTES_A_SECOND`, `object/process.rs`): one process
  can overwrite the whole ring eight times a second. So the MVP's form (NS-12, ledger 11576 M1)
  bounds a service's writes by its row: a budget per service job tree (every process of the
  service's jobs shares it, so children cannot multiply it), in bytes a second with a small burst,
  from the description and capped by the policy (proposed: 2 KiB a second and a 16 KiB burst per
  service, and all services together at most an eighth of the ring per second), with a row in which
  a flooding service leaves the kernel's own lines readable and a control that removes the bound.
  **Built (NS-12)**: the row's `log_rate` (1 KiB a second by default, at most 2 KiB), split evenly
  over the service's units' jobs by the manager (`JOB_DEBUG_RATE`, set once, only lowered), a burst
  of eight seconds of it, and one kernel-wide share of 16 KiB a second for every service together;
  `test-services-flood` is the row (BOOT-AUTHORITY.md §7, L.object.400-404).
* **Entropy** (NS-3): `random.rs` answers reads on a machine with no credited seed and says so only
  at boot. A process that makes long-lived keys must be able to refuse there: a seeded flag on
  `RANDOM_FILL`'s answer, or a call that reads it. Kernel, review.
* **The clock** (NS-11): until NS-11a, only the Linux personality keeps a wall clock
  (`syscall/time.rs`), set from firmware's time at boot: in ring 0 under `personality=kernel`, and
  inside linuxd, from its boot page, under `personality=user`. A kernel without the personality in
  ring 0 (`personality=user` or `none`, `max` among them) says "clock not kept" at boot. `CLOCK_READ`
  is answered under `personality=user` alone (`lift::call`; `ENOSYS` elsewhere, L.object.310): the
  monotonic clock (0) and the lift questions (2-5), and realtime (1) is refused with
  `INVALID_ARGS`. Any service that checks certificates or speaks a protocol with time in it needs
  better. A native time service with the one right to set the clock, by a design of its own, is
  ND-6.
* **NS-11a, the wall clock read, untrusted** (customer, 2026-12-12: ferrgate's `Date`; designed,
  ledger 12243 OK IF W1-W8; **built**: the offset is `timer::WALL_OFFSET`, one word with
  `ferrix_vdso::WALL_UNSET` for unset, its arithmetic `ferrix_vdso::wall_offset` and
  `wall_seconds`; linuxd's copy is its shim's `timer`; the boot's line under `personality=user`
  and `none` names the offset it set, or "firmware has no clock: the wall clock is unset"):
  1. *The core keeps the wall clock.* The offset from the counter, and whether anything ever set
     it, move from the personality's `syscall/time.rs` to a core module built in every kernel,
     whatever its personality (`LINUX-ABI-SEPARATION.md` §7 row 6). The boot sets it from
     firmware's time in every build, as the personality's boot does today; firmware without a
     clock, or a time before the epoch, leaves it unset (`BootView::wall_clock`'s rule). Under
     `personality=kernel` the personality keeps its setters (`clock_settime`, `settimeofday`, the
     settings extension's) and its vDSO publication, and stores through the core's. linuxd
     (`personality=user`) keeps its own copy, from its boot page, so there a Linux program's
     setter, where a profile allows one, moves linuxd's clock and never the core's: nothing sets
     the core's clock after boot in a `personality=user` kernel. `personality=none` is build-only.
  2. *Native programs read it in whole seconds.* Under `personality=user`, where `CLOCK_READ` is
     answered, question 1 (`CLOCK_REALTIME_SECONDS`) answers the wall clock's whole seconds since
     the epoch: one word on every architecture (ARMv7-A's 32 bits reach 2106, where nanoseconds
     would wrap in four seconds), and all that `Date` or "delete after a day" needs; finer
     intervals are the monotonic clock's. A clock nothing set answers `BAD_STATE`, never 1970. No
     native call sets it. The offset and whether it was set are read as one value (one atomic
     word, or the flag stored after the offset with Release and read with Acquire).
  3. *What it is worth.* It is the RTC's time at boot carried forward by the counter: never
     corrected, off by minutes on a bare machine or by hours where the RTC keeps local time, and in
     a virtual machine whatever the host gave. It may be used where a wrong answer is the
     program's own promise (a `Date` header, an expiry that also bounds itself by the monotonic
     clock), never to validate a certificate or anything the item relies on; that stays ND-6.
  4. *Requirements* (`H.SCHED.32`, `L.object.420-421`, reserved): H.SCHED.32, the kernel keeps a
     wall clock set at boot from firmware's time, which a native program may read and none may
     set; L.object.420 (parent H.SCHED.32), the boot sets the core's wall clock from firmware's
     time in a kernel of every personality, and leaves it unset when firmware gave none or a time
     before the epoch; L.object.421 (parent H.SCHED.32), under `personality=user`, `CLOCK_READ` 1
     answers the core's wall clock in whole seconds since the epoch to any native process, and
     `BAD_STATE` while it is unset. Checks: the boot's clock line on the default profile's
     `test-boot` (`personality=kernel`, the line byte-identical to today's) and under `max`;
     `test-services --kernel-profile max` on x86-64 and AArch64, where service-probe reads
     question 1 with the monotonic clock beside it and the row requires the answer to equal, to
     the second, the time the boot's set reading and that monotonic reading give; a host test of
     the core module, unset answering none and set its seconds. H.SCHED.9's vDSO rows pass
     unchanged on the default profile. Controls, each `gate.sh control ... --expect`: question 1
     answered while unset (the host test); the answer one second off (test-services); the boot's
     set removed (test-services, `BAD_STATE`).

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

## 11. The work, as items: an MVP first, the rest after

The customer (2026-12-11): an MVP first, "things like lode should be in a later step". The MVP
is the smallest set that lets **one native service app** serve on the network under `max` on
x86-64 (QEMU, then the N150), measured, isolated, granted by the image and checked. Every item keeps
the no-app rule. The consultant's conditions are not optional in a lite form (11576: 11563's
rulings on NS-4 and NS-5 "are what the MVP's minimal forms owe").

### 11.1 The MVP

| # | What the MVP's form does | What waits | Conditions owed before code | Review | Points (guesses) |
|---|---|---|---|---|---|
| NS-4a | description version 2 with `ROLE_SERVICE`; per row: handed images (sealed, digests in the row), a promise, a restart rule; links of kind `channel` and `net` within one app; the `SERVICE` role table; the manager starts service rows measured. **A unit's death restarts the whole service** (its jobs killed, every unit started again by the rule), so no link end is kept across a restart | kept link ends, `files` and `log` links, levels and windows in rows | **11563 D1-D5**: an explicit version, version 1 still parsed exactly as today or refused by name; every field and the links table bounded in the format, each bound a refusal of the kernel's parser and of the checker's own, `partition_desc.rs` fuzzed on version 2; links join rows that exist, of one app only; `SERVICE` = Job `JOB` (with `RESERVE` only within its row's promise), DebugLog `WRITE`, Image `IMAGE_RIGHTS`, Channel `CHANNEL`, nothing else, refused otherwise by the checker; service promises counted by `promise_for_partitions` and their sum capped by the policy. BOOT-AUTHORITY's §3-§5 rows for `SERVICE`, ids reserved. **11581 R1**: the whole-service restart is clean: the manager ends every job of the service before any unit starts again, so no handle of an old unit is in a new unit's reach; it counts restarts per service against the row's rule, and says on the debug log when a service stays down; a row shows it, with a control | consultant (item) | 10 |
| NS-5a | designed in [NATIVE-SERVICES-MANIFEST.md](NATIVE-SERVICES-MANIFEST.md) (not reviewed): the manifest's MVP subset (`[[service.unit]]`, `[[service.image]]` including **data images**: sealed, non-executable, read-only, `[[service.port]]` with fixed ranges, `[[service.link]]`, `promise`, `restart`); the generator; the rendered description; the policy file; `check-partitions.py` version 2 | grants (`[[service.grant]]`), ephemeral ranges assigned by the build, levels and windows, deployment grants files for images that carry no claim | **11563 T1-T4**: the checker parses the built bytes with its own code, each refusal with a FIRED control, the build fails without it, TOOLS.md's row; `service-policy.toml` to the consultant on its first landing and every change; a grants file required for a claim image (none is built in the MVP: every MVP image is level none); a pin bump that changes a manifest carries the rendered description's difference. **11576 M2**: a data image (the content bundle) is a handed image under D4, its digest in the row, sealed, compared by the unit or the manager; the checker refuses one whose digest is not its file's | consultant (tool and data); PO | 8 |
| NS-6a | steering of declared ports and **declared fixed port ranges** (no ranges assigned by the build): `netd` in images that grant a port, the service port and steering table, ICMP errors about steered ports, ARP/NDP replies copied, `netswitch`'s tests and widened fuzz target; **the machine's address by DHCP** (ND-1b, the customer): `netd` reads the DHCP server's answers to the Linux side's one client, the address goes to service ports as a read-only fact, IPv4 in the MVP (NATIVE-SERVICES-NET.md) | ranges assigned by the build; IPv6 addresses for services | **11576 M3**: the kernel's `net` pair for a unit, and `linuxd`'s refusal of steered ports with disjoint ephemeral ranges, come to the consultant **as a design of their own before their code**, with "one MAC, one address" and disjoint ranges written as requirements. The generator refuses a declared range that overlaps `linuxd`'s ephemeral range (whose bounds `linuxd`'s design states). The kernel half's design is NATIVE-SERVICES-NET.md | `netd`'s and `linuxd`'s owners; consultant (kernel half, its own design first) | 17 (12, and 5 for DHCP) |
| NS-12 | the debug log as a service's log until `lode`: a per-service write budget from the row (§8) | `lode` doors (NS-1) | **11576 M1**: the ring's overwrite rule stated (§8); each service's writes bounded by its row; a row in which a flooding service leaves the kernel's lines readable, with a control | consultant (kernel, item) | 4 |
| NS-13 | **a service's secret sealed to the TPM** (ND-10 (e), the customer, 2026-12-11; [TPM-SEALED-KEYS.md](TPM-SEALED-KEYS.md)): the MVP's one secret is a TLS private key, generated on the device from the TPM's and the kernel's randomness, **sealed to the TPM** under a policy over PCR 4, 7 and 9, kept as a persistent TPM object, and **unsealed at the service's start into the key holder's memory**, where it signs in software. **The loader measures** the kernel, the command line, the boot description and the partition manager into PCR 9 (SIGNING's S5, its TCG2 part). A kernel finder for the ACPI `TPM2` table's CRB interface; the node kept from `devmgr` by the kernel's description filter and handed by the manager to a QM TPM service alone, with no pass-through; `tpm` links from the description to one unit; the certificate brought as a public data file outside PCR 9 (ruled by the product owner). The btrfsd key store first proposed here (NS-7's first slice, BTRFSD-GRANTS.md, ledger 11609 OK IF E1-E6) is parked as `park/d11k-key-store`, its parts going to NS-7b | seals that survive updates, an operator's own key imported, the key kept in the TPM, the TIS interface and AArch64, the loader's TPM seed (NS-14) | **ledger 11632, OK IF T1-T6** on TPM-SEALED-KEYS.md: within a matching boot the secret rests on the isolation and every DMA device's IOMMU domain (T1); the command-line event over exactly the bytes the kernel parses (T2, before code); every initramfs file the kernel or manager reads measured, named by digest or shown unable to change the isolation, held by a check (T3, before code); the TPM node's aperture locality 0's smallest range, locality 0 alone (T4); public data files read-only, non-executable, for the naming row only, never parsed by item code, the replace marker's effect stated (T5); no `TPM2_Clear`, no hierarchy authorisation change, no NV index, each box run naming and evicting its persistent handle (T6). An apps pin bump that changes a service image's digest changes PCR 9, so is a re-provisioning in the MVP (11632, Q4 in the customer's stead). Carried in the TPM's shape: **11581 R2**: no Linux program, `linuxd` included, and no unit without a `tpm` link can send the TPM a command (no node in `devmgr`'s DEVICES, no device handle beyond `TRANSFER` in `linuxd`, the MMIO mapped by the TPM service's handle alone); a row in which a root Linux program tries and is refused, with a control that hands it the TPM in a matching boot. **11581 R3**: the `tpm` link reaches one unit (the checker refuses two links to one slot), its end without `DUPLICATE`, every message attested by K6 as that unit's job's; a case in which another app's unit, given no link, is refused. **11609 E1**'s shape: link ends only from the manager's attested start channel | consultant (the loader's measurement, the kernel's finder and filter, the description's kind and role, `first_rows.rs`, the checker) | 29 |
| NS-9a | the apps rules the MVP's crates need: path dependencies on this tree's `src/lib` crates; an app's vendored `third_party/` skipped by the `asm!`, unsafe and panic audits and held to its own `deny.toml`; host tests of every crate in an app's workspace | the SOUP section (NS-9b) | none of the consultant's | PO | 4 |
| NS-10a | app tests, minimal: `[[test]]` with `guest`, `expect`, `memory`, `profiles`, an optional `host` script; `cargo xtask test-app --app NAME --test NAME`; `gate.sh run ... test-app ...`. No row in this repository names an app: the app's tests are run by name from the command line, and an app's landing cites their tags | app controls by patch, the host-tool registry, the generic gate-table row, fuzz discovery (NS-10b) | none of the consultant's | PO | 5 |
| | **MVP, platform** | | | | **77** |

**Not in the MVP, and why it can wait:**

* **NS-3** (the seeded flag): the MVP's one long-lived key is generated on the device (NS-13), its
  scalar the SHA-256 of 32 bytes of `TPM2_GetRandom` and 32 of `RANDOM_FILL`, so it does not rest on
  the kernel generator's seeded state (the TPM's own generator an assumption of use); the
  generator's state then matters for ephemeral TLS secrets only; the MVP runs where the processor or the
  firmware seeds the generator (KVM on the gate host passes RDRAND/RDSEED; the N150 has them and
  `EFI_RNG_PROTOCOL`, *from memory*: **to be read from the N150's own boot line, the kernel's seed
  report, before any box run that cites the MVP**), stated as an assumption of use (accepted as
  stated, ledger 11581). NS-3 before any service makes
  long-lived keys or runs on a board without a seed.
* **NS-11** (the clock): the MVP validates nobody's certificate (no client certificates, no TLS to
  upstreams, no ACME), so it needs the wall clock only for `Date` headers, log times and a warning
  when the supplied certificate nears its end, all of which the RTC's time from boot serves (RFC 9110
  §6.6.1 asks for `Date` from a server with a clock, which the RTC is).
* **NS-8** (levels by manifest): the MVP's units run at the manager's default level for service rows,
  one fixed value in the policy (proposed 8), and the starvation of partition 1's Linux programs by
  a busy service is stated.

### 11.2 After the MVP, in order

| # | What | Conditions | Points (guesses) |
|---|---|---|---|
| NS-1 | `lode` under a user kernel (LODE-USER-KERNEL.md), then service units get `lode` doors in place of NS-12 | **11563 N1-N5**: BOOT-AUTHORITY's §3/§4/§5 rows written there with ids before code; `lode` QM with an assumption of use; its 64 MiB counted with K16 §4.4's eighth restated; attribution by K6, the unit name a claim; §10's rows and controls before the item code | 35 |
| NS-2 | the kernel log's reader | **11563 K1-K4**: `READ` only, in the `LOG` row only, refused elsewhere by both checkers and a boot check; a racing-writer case and control for the lock-free read; kernel addresses cut from lines a QM reader sees; ids and a native number before code | 6 |
| NS-3 | the seeded flag | a review at code | 3 |
| NS-7b | `btrfsd` by grant: read-write and read-only grants on service volumes withheld from `linuxd`, several grants per unit, content from `btrfsd` instead of data images (ferrgate's site), per-client bounds; designed in [BTRFSD-GRANTS.md](BTRFSD-GRANTS.md) (2026-12-12, for review), from the parked first slice (`park/d11k-key-store`); `NARROW` goes to NS-7c | **11563 B1-B4**; **11609 E1-E6** for the parked parts | 18 |
| NS-4b | kept link ends across one unit's restart; `files` and `log` links; levels and windows in rows | D1-D5 still | 5 |
| NS-5b | grants, assigned ranges, levels, windows in the manifest; deployment grants files | T1-T4 still | 4 |
| NS-6b | ranges assigned by the build; IPv6 addresses for services (learnt by `netd` from the Linux side's SLAAC or DHCPv6, as for IPv4) | NATIVE-SERVICES-NET.md | 4 |
| NS-8 | a level by manifest; `"own"` windows **refused by the generator** until the description can split the frame (11563, ruling ND-5; K9's open row, a design to the consultant then) | | 5 |
| NS-9b | the SOUP section for apps' outside crates | | 2 |
| NS-10b | app controls by patch, the host-tool registry, the generic gate-table row run on each pin bump, apps' fuzz targets by discovery | | 5 |
| NS-11 | a clock under `max` (ND-6) | the customer, then a design | 10 |
| NS-14 | the TPM-sealed secret, the rest (TPM-SEALED-KEYS.md §8): seals that survive updates (`TPM2_PolicyAuthorize`, an operator-held update key, the build signing each image's PCR 9), an operator's own key imported (`TPM2_Import`, a host wrapping tool), the key kept in the TPM and signing there, the TIS interface and AArch64, 32 bytes of the TPM's randomness in the loader's seed | the design's review | 22 |
| | **After the MVP, platform** | | **119** |

The MVP and the rest total 165 points: the first plan's 132, plus NS-12's 4, the split's overheads
of 3, DHCP in the MVP's NS-6a (5, with NS-6b's share of 1 more), and NS-14's 20; NS-13 is NS-7's
first slice.
Since ND-10 moved to the TPM (2026-12-11) the MVP is 77 and the rest 119, 196 in all: NS-13 is the
TPM design's 29 in place of the btrfsd slice's 10, whose 10 go to NS-7b, and NS-14 is the TPM
design's later 22 in place of the 20 guessed before it.
## 12. Decisions

Ruled by the consultant (ledger 11563): **ND-3** a grants file is required for an image that carries
a claim; **ND-4** the partition manager starts `lode` (the customer may overrule); **ND-5** `"own"`
windows refused by the generator until the frame can be split; **ND-9** a native service is QM
(whether one may ever carry a claim of its own is the customer's).

**Decided by the customer, 2026-12-11** (through the coordinator, by AskUserQuestion), and the MVP
started:

| # | Question | Decided |
|---|---|---|
| ND-1 | How a native service reaches the network | **steered ports** through `netd`, one MAC and one address (§5); `linuxd` cannot bind a steered port |
| ND-1b | The machine's address for a service | **DHCP in the MVP**, not a static address (changed from the proposal): the Linux side's one DHCP client keeps the lease, `netd` learns the address from the server's answers and offers it to service ports (NATIVE-SERVICES-NET.md) |
| ND-2 | Where the manifest lives | **`[service]` tables in `app.toml`** |
| ND-7 | Outside crates in an app | **vendored in the app**, held by its own `deny.toml` and NS-9a's checks, **no network fetch at build** |
| ND-10 | Where a service's secret lives in the MVP | **(e) in the MVP** (the customer, 2026-12-11, asked how the one-disk N150 would get its key volume): **sealed to the TPM**, unsealed at the service's start into the key holder's memory and used there in software, the loader measuring the kernel and the boot description into a PCR the seal's policy includes (NS-13, TPM-SEALED-KEYS.md); a key kept in the TPM is a later option only (NS-14). Earlier the same day **(a)**, a `btrfsd` read-write grant on a volume no Linux program can read (11581 R2, R3; BTRFSD-GRANTS.md, ledger 11609), now parked. Not chosen: (b) a separate boot archive for the manager (a loader and boot-authority change), (c) the main initramfs (BA.7: no secret there; a test image at most), (d) a key generated on the device with the kernel's generator alone (needs NS-3); the MVP's key is generated on the device from the TPM's randomness and the kernel's together (§11.1, NS-3) |

The customer's, **later**:

| # | Question | Proposed |
|---|---|---|
| ND-6 | A clock under `max`: RTC only, or a native time service with the one right to set it | a time service, before any service validates certificates |
| ND-8 | A system-wide native socket server | later, when two native services want the network |

## 13. Where it stands

* 2026-12-10: the first version, branch `wip/d11a-native-services` 8430e30f8, reviewed as a design:
  **ledger 11563**, NS-1 OK IF N1-N5, NS-2 OK IF K1-K4, NS-4 OK IF D1-D5, NS-5 OK IF T1-T4, NS-7 OK IF
  B1-B4, the principle accepted, ND-3, ND-4, ND-5 and ND-9 ruled.
* 2026-12-11: this version, branch `wip/d11a-native-services-2`: the MVP cut (§11), **ledger 11576**
  M1 (NS-12), M2 (data images under D4, T1), M3 (NS-6's kernel half as its own design first) folded
  in; ND-10 added. Read by the consultant on 409cd3771: **ledger 11581, OK IF R1-R4, as a design**:
  R1 (NS-4a's clean whole-service restart), R2 and R3 (NS-13's key volume out of every Linux program's
  reach, and its grant to one unit), R4 (ND-10's options with the key's state at rest, and options
  (d) and (e)), all folded in here; NS-12 accepted in principle (ids and its own requirements with
  the code); NS-5a's deferral of grants accepted while no image carries a claim; the MVP's assumptions
  of use accepted as stated.
* 2026-12-11: **the customer decided ND-1, ND-1b (DHCP, not static), ND-2, ND-7 and ND-10 ((a) now,
  (e) as NS-14 later), and started the MVP** (§12). NS-6a re-scoped for DHCP; its kernel half is
  NATIVE-SERVICES-NET.md, to the consultant before its code (11576 M3).
* 2026-12-11: **ND-10 moved to option (e) in the MVP** (the customer, on how the one-disk N150
  would get its key volume): NS-13 is now the TPM-sealed secret, designed in TPM-SEALED-KEYS.md and
  reviewed as a design, **ledger 11632, OK IF T1-T6** (folded into the note; T2 and T3 before
  code), an update in the MVP a re-provisioning (Q4, in the customer's stead); the loader's measurement of the kernel and the boot description into a
  PCR is in the MVP (the customer). The btrfsd key store (BTRFSD-GRANTS.md, ledger 11609, OK IF
  E1-E6) is parked as `park/d11k-key-store`, its parts to NS-7b. The certificate comes as a public
  data file outside PCR 9 (the product owner's ruling).
* Owed before the MVP's code: NS-6a's kernel half as its own design to the consultant (M3,
  `NATIVE-SERVICES-NET.md`), before NS-6a's code; the conditions of §11.1's column, ids reserved,
  for each item before its own code.
* 2026-12-11 to -13: **the MVP's items built and landed** on `develop`, each with its own review
  and ids: NS-4a's rows (872fdcdf7 reserved, e03fc642a), NS-5a's manifest (0cb469e73, 299eb2861),
  NS-6a's steering and DHCP ([NATIVE-SERVICES-NET.md](NATIVE-SERVICES-NET.md) §10, 0f6a1dece), NS-9a's
  apps rules (c45aace24), NS-10a's `test-app` (4e4b46fea), NS-12's log budget (881467a10, F-146),
  NS-13's TPM-sealed key (28144d492, 3bc867f94) and NS-14 (3b05de994). The apps' pin moved to
  Ferrgate's `[service]` (cdd91d7a7). F-147 (a restarted `netd` and a unit's end) was filed and
  closed (5667a8fdd).
* 2026-12-12/13: NS-11a, the core keeps the wall clock for native programs (e9f907567, ledger
  12243); NS-7b designed ([BTRFSD-GRANTS.md](BTRFSD-GRANTS.md), ledger 12342) and its step 2 built
  (9827c02d9, f218d210b); the cross-app link designed (NATIVE-SERVICES-PEERS.md, ledger 12217) and
  its ids reserved (2001eff70).
* Not checked: whether K9 can set a level per job at start; `netd`'s cost per frame with a steering
  table; whether `ferrix-pkg`'s manifest reader needs anything beyond its subset for §3.2;
  `linuxd`'s ephemeral range's bounds; that the N150 seeds the generator (from memory, to be read from
  its boot line before a box run that cites the MVP).
