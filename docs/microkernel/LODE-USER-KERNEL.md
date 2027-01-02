# `lode` under a user kernel

**Design for the certification consultant and the customer, 2026-12-10 (d11a), docs only.**
One of the generic platform pieces of [NATIVE-SERVICES.md](NATIVE-SERVICES.md) (NS-1): the customer
chose to solve `lode` under `max` first, since every native service logs through it. It answers the
BOOT-AUTHORITY §3 question that the consultant's review of `wip/d08b-debts-r4` (ledger, 2026-12-09,
questions 3 and 4) left with the customer: who starts `lode` under a user kernel, and who hands it
the processor service token. It touches the item (the description's parser, `first_rows.rs`, the
manager, a kernel object and call), so nothing here is built before the consultant's design review
and the customer's approval, and no id is written before it is reserved (CONVENTIONS).

Read against `develop` 3042e1065: BOOT-AUTHORITY, BTRFSD (BD.6), K9 §4, K15 §2.2, M5-LIFT §12,
FLIP.md, `docs/LOGGING.md` §11, `docs/CORE-QUARANTINE.md` §4, `src/kernel/core/{init.rs,main.rs,
boot_authority.rs,first_rows.rs,console/log.rs}`, `src/user/system/native/{lode,partmgr}`,
`src/user/system/linux/init/init/src/{main.rs,directory.rs}`, `src/lib/proto/native-abi/src/
{bootstrap.rs,directory.rs}`, and agent d08b's state of 2026-12-09.

## 1. What fails today, and why

Under a user kernel `lode` never starts. d08b's sweep on `develop` e29336d25 (`d08b-s1-quarantine`,
`-log-budget`, `-log-pstore`; BACKLOG, "lode under personality=user"; M5-LIFT §12; FLIP.md) logged
three lines:

1. "init making the cgroup /drivers.slice/lode.service: No such file or directory": under a user
   kernel `linuxd`'s cgroup tree has no `drivers.slice`, which is boot authority's job.
2. "lode.service: no processor service token: the kernel gave init no processor service token".
3. "lode.service: could not start a process (errno 22)": init starts a `Type=native` service with
   `process_create`, which is compiled out of `personality=user` (K15 §2.2).

The consultant's ledger (2026-12-09, the review of `wip/d08b-debts-r4`, questions 3 and 4) put
"lode and a processor service token under a user kernel, a BOOT-AUTHORITY §3 row" with the
customer, as a flip precondition nobody owned. The customer has now given it to this project.

## 1a. Until then: `lode` as a Linux program

`lode` makes Linux calls alone (§5a), so `linuxd` can run it as it runs any program. `build --log`
under a `personality=user` profile carries a `lode.service` of its own over the shipped one:
`Type=exec`, `ExecStart=/sbin/lode serve --linux`, which is the service without init's channel.
It is a stopgap for a development image, not NS-1:

* It has what programs and init's units say, and `linuxd`'s `/dev/kmsg`; not what the kernel
  itself or a native service writes on the debug log before Linux starts.
* It becomes uid 91, but its job is no box: whoever is root in the Linux partition can stop it
  and change its store. Nothing the claim relies on may be shown by it (N2).
* **What it says is not lost with it.** `linuxd`'s console is the debug log, so every line init
  or a program prints is in the kernel's log too, marked as a program's. One service unit of the
  image may read that log (`[service] reads-log = "UNIT"`, a `log` link, `DEBUG_READ`, BOOT-AUTHORITY
  §3) and take it off the machine: Linux can add to it, and can neither read nor change what the unit
  has taken. It can push out what the unit has not taken yet, by printing the ring full first
  (`log_buf_len=` makes it longer); the numbers skipped then say so.
  That is NS-2's reader with the debug log's handle in the place of a new object. K1 is
  amended by ledger 12873: `WRITE` and `TRANSFER` stand beside `READ`, for a service unit and not
  a `log` row. K2's lost lines are numbers skipped. K3: the ring holds no kernel virtual address
  (H.BOOT.9); it does hold physical ones and other programs' addresses, and what every program
  prints.
* No processor service token, as §2 has it, and no watchdog: init starts it again when it ends.

## 2. Finding: under `max` there is no processor service token to give

Read in the tree on 3042e1065:

* `src/kernel/core/init.rs`, `give_cpu_service`: the token is written only if `ROOT_CAN_RETURN`
  is set.
* `src/kernel/core/main.rs` 1668-1672: `init::root_can_return()` is called only under
  `#[cfg(ferrix_runtime_settings = "live")]` **and** `#[cfg(not(ferrix_shape = "micro"))]`.
* `max.toml` (and `fast.toml`) set `runtime_settings = "fixed"`, and every `personality=user`
  kernel has the micro shape.
* `docs/CORE-QUARANTINE.md` §4 states the rule behind it (the customer, 2026-10-30): "a build
  that can quarantine can always un-quarantine", so where root cannot bring a core back, `lode`
  gets no door to take one out.

So under `max` the kernel never makes the token, by design and by the customer's rule. The second
failing line above is init reporting a design state, not a defect: init already treats it as
non-fatal (`init/src/main.rs` 988-994: "it starts with the token waiting, or without it and says
so"), and `lode` starts without it, saying "no core will be quarantined"
(`lode/src/quarantine.rs`). **Under `max`, `lode` runs without the processor service token, and
core quarantine is off, said once at its start.** Nothing more is needed for the token half under
`max`.

For a user kernel with `runtime_settings = "live"` (an ad-hoc `--personality user` on `present`'s
other values, which the d08b rows were), the `shape = "micro"` condition removes the token too. If
the customer ever wants core quarantine under a user kernel, two things bind the design, and
neither is proposed now:

* The token would come through the manager's row (a `CpuService` kind with `MANAGE | DUPLICATE |
  TRANSFER`), not through init, which is a Linux program.
* Under `schedule=windows` a processor taken out of service leaves its row of the sealed frame
  unused (K9 §4): quarantine changes every partition's time, a safety partition's included. A QM
  `lode` deciding that alone is a QM process moving a safety partition's budget. The policy would
  have to be the manager's, from the description, with `lode` able only to ask.

## 3. Who starts `lode`: the partition manager, from a `log` row

As for `btrfsd` (BD.6), and as NATIVE-SERVICES.md §3.4 has the manager start every native service:

* A description row `{ name = "lode", image = "sbin/lode", role = "log", restarts = 5 }`, a new
  `ROLE_LOG` (4, after `ROLE_SERVICE`), generated by xtask into every `personality=user` image that
  carries `lode`, as `SERVER_ROW` is for `fs=server`.
* The manager starts it **first**, before `btrfsd` and any native service, so their first records have
  somewhere to go; measured (K14), its own job under the partitions' job, a promise of 64 MiB
  (LOGGING.md §11.2's `MemoryMax=64M`) counted by `promise_for_partitions`, partition 1.
* Restarts by the row's rule (five; the manager's loop already restarts by `restarts`). init's
  policy for `lode` (`RestartSec` doubling, five in ten seconds, LOGGING.md §11.3) moves to the
  manager's rule; the watchdog (`WatchdogSec=10s`) becomes the manager's wait on a PING on `lode`'s
  bootstrap, the one message the manager reads from it.
* **init does not start `lode` under a user kernel.** Its unit set in a `personality=user` image
  leaves `lode.service` out and carries `lode-relay.service` (§6) instead; init's directory
  answers OPEN `ferrix.log` by forwarding it down the door it was handed (§4).

## 4. What `lode` is handed: a `LOG` row in `first_rows.rs`

| Handle | Rights | Made by | Why |
|---|---|---|---|
| its job | `JOB` | the manager | as every row |
| the debug log | `WRITE` | the kernel (via the manager's row) | its own lines when its store is down |
| **the kernel log** | `READ` | the kernel, new (§7) | the kernel's own lines and every first process's `DEBUG_WRITE` lines, which nothing reads under a user kernel today |
| door from `linuxd` | `CHANNEL` | the kernel: a pair, one end in `LINUXD`'s row, one in the manager's for `lode` | init's CONNECTs for `ferrix.log`; `lode-relay`'s records |
| door from `devmgr` | `CHANNEL` | the kernel: a pair, one end in `DEVMGR`'s row | each driver's and `netd`'s channel, as `devmgr` hands drivers `ferrix.log` ends today |
| doors from manager-started rows | `CHANNEL` | the manager, per `log` link (NATIVE-SERVICES.md §3.4) | `btrfsd`, and each native service's started processes |
| its store | `CHANNEL` | a `files` link to `btrfsd` (NATIVE-SERVICES.md §6): read-write, rooted at a log volume's directory | `/var/log/journal`'s equivalent; until `btrfsd` grows grants, the RAM tier alone (§8) |

**Every door survives `lode`'s restart.** The maker keeps a duplicate of `lode`'s end of each door
(the manager for its own and, handed to it by the kernel, the `linuxd` and `devmgr` ones), so a
dead `lode` closes no client's channel: messages wait in the channel's queue (256), senders never
block (they count drops, LOGGING.md §11.4), and the next `lode` is handed the same ends. That is the
native form of init's descriptor store for `lode` (LOGGING.md §11.3's table).

**The links are one mechanism** with every native service's rows: the description gains a links table
(`{from_row, to_row, kind}`), and the manager makes each `channel` or `log` link's pair, hands the
ends on at every start and keeps a duplicate of the end of a row that restarts (NATIVE-SERVICES.md
§3.4, NS-4). `lode`'s doors from `linuxd` and `devmgr` are made by the kernel instead, since those two are
first processes, and handed to the manager to keep.

**The manager reads nothing on a door.** It makes, hands on and keeps; BOOT-AUTHORITY §8's "speaks
no protocol to Linux or to devmgr" holds.

## 5. The door's protocol

The door is the directory's existing CONNECT (`src/lib/proto/native-abi/src/directory.rs`): a
holder makes a channel pair per client, sends `CONNECT { name = "ferrix.log", unit = <client> }`
down the door carrying **`lode`'s end** of the pair, and gives the client the other end. Each record is attributed by
the kernel's attested sender of the client channel's messages (K6: process and job), with the
holder's `unit` name recorded beside it **as a claim**. A native service whose started process
builds children of its own makes one channel per child this way, at each child's start.

## 5a. What `lode` itself must gain: it is not yet native enough

`docs/LOGGING.md` §11.1-§11.2 designs `lode`'s native front (`ferrix.log` channels from init's
CONNECTs) beside a Linux front. **As built, `lode` is a native image that makes Linux calls**:
`src/user/system/native/lode/src/sys.rs` is "the Linux calls lode makes, by number through
`ferrix_rt::linux::call`", and `serve.rs` reads `/dev/kmsg`, makes its store's directories, becomes
the `lode` user, writes segments and `fdatasync`s them, all through those calls, and offers no
`ferrix.log` channel (no OFFER or CONNECT handling was found in its sources). Under a user kernel a
native process has no Linux calls: they are `linuxd`'s. So besides being started, `lode` needs:

* **the native front**: serving client channels handed to it by CONNECT on its doors, records in
  the native protocol LOGGING.md §11.1 names;
* **the kernel log** through §7's reader instead of `/dev/kmsg`;
* **a native store**: `lode-core`'s segment format over a `btrfsd` channel (§8 step 2), or over a
  RAM-tier VMO (§8 step 1), behind the `Store` abstraction LOGGING.md §11.1 describes, instead of
  file descriptors;
* **no identity change**: the `lode` user and `setuid` are a Linux notion; under a user kernel its
  job and its handles are its box (LOGGING.md §11.2's table, read for a native process);
* the Linux-call path kept for the hybrid kernels, selected by the build, as the
  `linux-front` feature already selects a front.

This is the larger half of the work, and it is `lode`'s owner's code, not item code.

## 6. The Linux side: `lode-relay`

`lode`'s Linux front (`/dev/kmsg`, `/dev/log`, the journal sockets, a cargo feature `linux-front`)
cannot run in a native `lode` under a user kernel: those are `linuxd`'s objects. It moves into a
Linux program, `lode-relay` (`src/user/system/linux/lode-relay`), started by init as
`lode-relay.service`, `DefaultDependencies=no` and first, which binds the sockets init hands it
(`LISTEN_FDS`), reads `linuxd`'s `/dev/kmsg`, parses with the same `ferrix-lode-core` parsers, and
writes records on a `ferrix.log` channel init's directory gives it. init's own units' output goes
where it goes today: init writes it to `ferrix.log`. A dead `lode-relay` is restarted by init; a
dead `lode` is invisible to it (the door holds).

## 7. The kernel log's reader

The kernel keeps every byte the console sends in a ring (`src/kernel/core/console/log.rs`) and has
two readers, `syslog(2)` in the Linux personality and a log control channel for a driver
(`logctl`); under the micro shape `LOG_CONTROL_CREATE` is retired and `syslog(2)` is `linuxd`'s own
ring. So under `max` nothing reads the kernel's lines (d10w's note of 2026-12-09: "dmesg shows
`linuxd`'s ring from 10.5 s only"). Proposed:

* a kernel object `KernelLog`, one per kernel, rights `READ` only (never `TRANSFER` from `lode`,
  never `DUPLICATE`), placed only in the `LOG` row;
* `KERNEL_LOG_READ(handle, cursor, buffer, length) → (bytes, next cursor, lost)`: the ring's
  existing cursor arithmetic ("a byte is identified by its place in the sequence"), no lock, no
  wait; `lost` when the cursor fell behind the ring. A native number from a block the PO allots;
* requirements and a boot check: `READ` needed; a handle of another kind refused; a cursor past
  the end answers nothing; the bytes equal the ring's; a negative control for each.

This is a kernel change in the item ring: its own review, ids reserved before writing (CONVENTIONS).

## 8. Storage, in two steps

1. **RAM tier and forwarding only** (`lode`'s `/run/log/journal` mirror in memory, LOGGING.md
   §8.1), until `btrfsd` serves a second client by grant. Records survive a `lode` restart in the
   doors' queues and the kernel ring, not a reboot. Stated as the interim.
2. **Its own volume**: a `files` link to a log volume (or a directory of the system volume,
   narrowed) once `btrfsd` grows grants (NATIVE-SERVICES.md §6, NS-7); `lode`'s `Store` trait already
   abstracts the backing (LOGGING.md §11.1).

Forwarding off the machine (`lode-upload`) is a Linux program today and keeps working in the
Linux partition reading `lode`'s records through the `lode` reader channel init can open; a native
uploader is a later option.

## 9. BOOT-AUTHORITY rows this adds

| Row | Change |
|---|---|
| §3, `LINUXD` | `Channel` (the `lode` door; one more of the kind it holds) |
| §3, `DEVMGR` | `Channel` (the `lode` door) |
| §3, `MANAGER` | `KernelLog` (`READ`, passed on to `LOG` only), the two door ends, `log` and `service` links |
| §3, new `LOG` | `Job` `JOB`; `DebugLog` `WRITE`; `KernelLog` `READ`; `Channel` `CHANNEL` (doors, store) |
| §4, death | `lode`: the manager restarts it by its row; its doors held; nothing else happens. After its restarts are spent it is down for the rest of their five minutes: every holder keeps counting drops, the kernel ring keeps the kernel's lines, and the manager writes one line on the debug log |
| §5, description | `ROLE_SERVICE` (3), `ROLE_LOG` (4), the links table; `check-partitions.py` refuses a `log` row twice, a link to a row that does not exist, a `KernelLog` anywhere but `LOG` |

## 10. Rows and checks

* `test-first-processes` on a user kernel: `lode`'s table checked by a test image of it, as each
  role's is (L.object.321's shape).
* The lode rows of M5-LIFT §12 (`test-quarantine` expecting "no core will be quarantined" under
  `max` rather than a quarantine; `test-log-budget`, `test-log-pstore`, `test-log-remote`,
  `test-removable`) on `--kernel-profile max`, PASSED, with the kernel's own lines read back from
  `lode`.
* Controls: the kernel log handle given to another role (fails `check-first-rows.py` and the boot
  check); a door not kept across a restart (a client's channel closes, the row sees the drop); a
  `lode` killed mid-flood (records counted, none silently lost).
* `test-quarantine`'s expectation under `max` is the customer's rule of CORE-QUARANTINE §4, and the
  row says so in its line, so that a later decision to give `max` the token changes the row on
  purpose.

## 11. Where it stands

* **Reviewed as a design: ledger 11563**, NS-1 (this document's §2-§10) **OK IF N1-N5** and NS-2 (§7)
  **OK IF K1-K4**; the finding of §2 accepted; ND-4 ruled (the manager starts `lode`; the customer
  may overrule). The conditions, before code:
  * N1: BOOT-AUTHORITY.md's §3 rows (`LINUXD`, `DEVMGR`, `MANAGER`, new `LOG`), §4's death row and
    §5's description changes written in BOOT-AUTHORITY itself, with requirement ids reserved on
    `develop`.
  * N2: `lode` is QM; an assumption of use states that nothing the claim relies on (K15's audit
    records included) is shown by `lode`'s store alone.
  * N3: `lode`'s 64 MiB promise counted by `promise_for_partitions`, with K16 §4.4's eighth (ledger
    11407) restated with it.
  * N4: attribution by the kernel's attested sender (K6); the holder's `unit` a claim beside it,
    never the identity.
  * N5: §10's rows and controls before the item code lands.
  * K1: `KernelLog`'s rights `READ` alone, in the `LOG` row alone, refused anywhere else by
    `check-partitions.py`, `check-first-rows.py` and a boot check.
  * K2: the lock-free read's consistency stated and checked: a read racing the writer returns the
    bytes the ring held at those places or reports `lost`, never unflagged bytes of a later lap; a
    boot case with a racing writer, and a control.
  * K3: what the ring holds under `max` read and stated; kernel addresses cut from lines before a QM
    reader sees them.
  * K4: ids and a native number before code; the requirements of §7 each with a negative control.
* **Scheduled after the MVP** (the customer, 2026-12-11: "things like lode should be in a later
  step"; NATIVE-SERVICES.md §11.2). Until then a native service logs through the debug log, bounded
  per service (NATIVE-SERVICES.md §8, NS-12, ledger 11576 M1).
* Design only (2026-12-10/11, d11a, branch `wip/d11a-native-services-2`). Not approved by the
  customer. Not checked: `lode`'s sources beyond `serve.rs`'s head, `sys.rs`'s head and a search for
  CONNECT and OFFER (§5a's reading may miss a native path elsewhere); the cost of the kernel ring's
  reader under load.
