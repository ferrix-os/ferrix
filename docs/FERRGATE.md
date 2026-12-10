# ferrgate: Ferrix's web server, and the work it needs in this repository

**Design, 2026-12-10 (agent d11a), for the customer's approval and the certification consultant's
review. Docs only: nothing is built.**

## What it is

ferrgate is a web server for the `max` profile: a static file server, a reverse proxy with load
balancing, Traefik-style rule-based routing and a TLS terminator, over HTTP/1.1, HTTP/2, HTTP/3,
WebSockets and WebTransport. It is a native Ferrix program (no `linuxd` in its path), written in
Rust from scratch, in thirteen processes each holding only the handles its job needs: private keys
in a key holder that signs one purpose per key, TLS in processes that hold traffic keys only, HTTP
parsing in processes that hold no key, no file and no socket. TLS 1.3 only, with hybrid
post-quantum key exchange (X25519MLKEM768), rustls's state machine over two crypto providers of
independent, partly formally verified lineage (libcrux; graviola with fiat-crypto), selectable by
configuration. ACME built in. One TOML file, validated whole, applied atomically.

## Where it lives

**In the apps component** (the customer's decision, 2026-12-10): `github.com/ferrix-os/apps`,
checked out at `src/user/apps` (`components.toml`), folder `ferrgate/`: its code, its tests and its
full design, starting at `ferrgate/docs/DESIGN.md`. The design's branch there is
`wip/d11a-ferrgate-design`. It is a QM program, outside the certified item; no safety partition may
depend on it (an assumption of use, proposed, D-21).

What follows is the work only this repository can do. Each item is a landing of its own, with its
owner's design and review, before the ferrgate phase that needs it; ferrgate's own landings then go
to the apps repository first and reach this tree by the `apps` pin (CONVENTIONS, *Components live in
repositories of their own*). The phase names (P0, P1, ...) and decisions (D-n) are those of the
design's `PHASES.md`.

## The work in this repository

### M-1. `lode` under a user kernel (P0.1, about 35 points)

The customer chose to solve this first. Under `personality=user` nothing starts `lode` (M5-LIFT
§12's failing lode rows; BACKLOG, "lode under personality=user"; the consultant's open question of
2026-12-09). The design is [microkernel/LODE-USER-KERNEL.md](microkernel/LODE-USER-KERNEL.md). Its
points: under `max` no processor service token exists, by the customer's rule of
CORE-QUARANTINE §4 and by the kernel's own cfg, so none is needed; the partition manager starts
`lode` from a `log` description row, as it starts `btrfsd` (BD.6); `lode` gets a `LOG` row of
handles and **doors** (channels from `linuxd`, `devmgr` and the manager's rows) held across its
restarts; `lode-relay`, a Linux program, takes `lode`'s Linux front; and `lode` gains a native
front and a native store, since as built it reads `/dev/kmsg` and writes its store through Linux
calls. Item change (description, `first_rows.rs`, manager): the consultant's design review first.

### M-2. The kernel log's reader (P0.5a, about 6 points)

Under the micro shape nothing reads the kernel's log ring (`console/log.rs`): `LOG_CONTROL_CREATE`
is retired and `syslog(2)` is `linuxd`'s own ring. A `KernelLog` object with `READ`, only in the
`LOG` row, and `KERNEL_LOG_READ(handle, cursor, buffer, length)` over the ring's existing cursors
(LODE-USER-KERNEL §7). Kernel, item ring; a native number from the PO's block; ids reserved.

### M-3. Whether the random generator was seeded (P0.5b, about 3 points)

`random.rs` answers reads on a machine with no credited seed and says so only at boot. ferrgate's
key holder must refuse to generate keys there: a way for a process to read the seeded state (a
flag on `RANDOM_FILL`'s answer, or a call). Kernel; review.

### M-4. Service rows in the description (P0.4, about 15 points)

`ferrix-partition-desc` version 2: `ROLE_SERVICE` (3) and `ROLE_LOG` (4), and a **links table**
`{from_row, to_row, kind}` with kinds `channel` (the manager makes a pair at every start, keeping a
duplicate of the end of a row that restarts), `net` (the kernel makes the pair, one end to `netd`
through `devmgr`, as `netd_ends` are made for a further Linux partition), `files` (a `btrfsd` client
channel with a mount grant, M-6) and `log` (a `lode` door, M-1). `first_rows.rs`'s `MANAGER` row
hands on service images and link ends; `promise_for_partitions` counts service and log rows; the
manager makes, hands on and keeps link ends and reads none of them (BOOT-AUTHORITY §8's "speaks no
protocol" holds); `gen-partitions.py` and `check-partitions.py` learn the new role and links. ferrgate
uses two service rows: its supervisor's and its key holder's (kept apart so a compromised supervisor
cannot start a forged key holder with the key store). Item change: the consultant's design review.

### M-5. A network path for a native program (P0.2, about 15 points)

A native program has no socket under `max`: the IP stack is inside `linuxd`, and `netd` (M8 §2) is a
link-level switch in test images only. Proposed (D-1, the customer's choice among four):

* **N-1** `netd` in `max`'s image, started by `devmgr` with the wire's driver; M8's N.7 release row.
* **N-2** a **service port** in `netd` and a static **steering table** from the description's `net`
  link: TCP and UDP to the service's ports and ephemeral range, and ICMP errors quoting them, go to
  the service port; ARP and NDP replies are copied to it; everything else goes to `eth0` as today.
  From the service port: the wire's MAC and the machine's address as source, the service's ports
  only, ARP and NDP requests only, never replies. One MAC, one address, `linuxd`'s one DHCP client:
  the customer's "one machine outside" (2026-11-04) holds. `ferrix-netswitch` host tests for every
  rule, and its fuzz target widened from Ethernet to L3/L4 headers.
* **N-3** the kernel's `net` link pair (M-4).
* **N-4** `linuxd` refuses `bind` on the steered ports with `EADDRINUSE` and keeps its ephemeral range
  disjoint from ferrgate's, so a Linux program can neither take ferrgate's ports nor see its flows.

ferrgate's `fg-net` then runs this tree's `ferrix-net` stack over that ring, as `linuxd` does. QM
(M8 N.6) for `netd`; the kernel half is the item's.

### M-6. `btrfsd` by grant (P0.3, about 15 points)

ferrgate reads static content and keeps state through `btrfsd`, which today serves one client,
`linuxd`, mounting by the client's word (BTRFSD §3; BD.3's mount rows are not built). Needed: a
second client by a `files` link; the mount granted by the description (volume, directory, read-only),
not asked by the client; read-only enforced by `btrfsd` (every op but `LOOKUP`, `FORGET`, `GETATTR`,
`READ`, `READDIR`, `READLINK`, `STATFS` answers `EROFS`); the channel's root a wall (`..` at the root
`ENOENT`; `.` and `..` refused as names); and `NARROW(dir, read_only)` answering a channel rooted
lower. `btrfsd`'s owner designs it; `fs=server` item: the consultant's review. Until then ferrgate
can serve sealed site bundles from the initramfs.

### M-7. Time on the processors (with P1; a window later)

Under `schedule=windows` every manager-started job is in partition 1, fixed priority inside it,
native processes at levels 0-9 above Linux programs (K9 §4). A busy ferrgate would starve every Linux
program in the partition. Needed: the level a service's processes run at (K9's mechanism, or the
default stated), and, by the customer's decision D-15, a window of ferrgate's own when the frame can
be split (K9's open BACKLOG row bound to M7 and R.3).

### M-8. Image and description wiring in xtask (with P1)

An app's files go into an image's root by its package (`docs/APPS.md` §6). ferrgate's images must
instead be in the initramfs, sealed by the kernel and named by the description's rows. Proposed:
`app.toml` gains a `[service]` table (its images, role, links, promise, steered ports), which xtask
reads by discovery (never by the app's name), putting the images into the initramfs and generating
the rows as it generates `SERVER_ROW` for `btrfsd`, when an image carries the app (`--app ferrgate`;
`[image] default = false`).

### M-9. xtask's apps rules, for an app like ferrgate (P0.6, P1)

* `docs/APPS.md` §3.2 names the runtime as a native app's one outside reference; ferrgate also
  depends by path on `ferrix-native-abi`, `ferrix-net`, `nettcp`, `netwire`, `ferrix-netring`,
  `ferrix-process-builder`, `ferrix-fsproto`, `ferrix-lode-core`, `ferrix-argon2` and the restart
  policy, as `lode-viewer` already depends on `ferrix-lode-core`. The sentence widens, or the PO
  says otherwise.
* Its outside crates (rustls, rustls-webpki, libcrux, graviola, the RustCrypto and dalek crates,
  miniz_oxide, brotli) are vendored in `ferrgate/third_party/` and built offline: the `asm!` rule and
  the unsafe and panic audits skip that directory, which the app's own `deny.toml` and vendoring rules
  hold instead (D-17). This tree's root workspace, `deny.toml` and SOUP.md §1 are unchanged.
* `check-apps` runs the host tests of every crate in an app's workspace, not only one lib target.

### M-10. Rows, gates and tools (P1 onward)

`test-ferrgate-start`, `-static`, `-tls`, `-proxy`, `-h2`, `-h3`, `-ws`, `-wt`, `-acme`, `-reload`,
`-limits`, `-isolation`, `-restart`, on `--kernel-profile max` (x86-64 KVM and AArch64), each in the
gate table with its controls; the fuzz warden's discovery of `ferrgate/fuzz/`; Pebble, h2spec,
h3spec, tlsfuzzer, TLS-Anvil, Autobahn and headless browsers on the gate host, pinned (the design's
`VERIFICATION.md`).

### M-11. The pin and the register (each phase)

`cargo xtask pin-components` after each ferrgate landing in the apps repository; `gen-soup.py` gains
a section for the app's outside crates (SOUP outside the item, advisories evaluated).

### M-12. A clock under `max` (before P5)

`runtime_settings = "fixed"` makes the clock unsettable at run time, so under `max` it is the RTC's
from boot, uncorrected. Certificate validity and ACME depend on it. Whether `max` gets a time
service is the customer's decision (D-13), then a design for the consultant.

## Totals

P0 (M-1 to M-6 with the crypto builds) is about 97 points of this repository's work; ferrgate's own
phases P1 to P11 about 337, in the apps repository, each with its rows here. All figures are guesses
(the design's `PHASES.md`).

## Where it stands

* 2026-12-10: this file and [microkernel/LODE-USER-KERNEL.md](microkernel/LODE-USER-KERNEL.md) on
  branch `wip/d11a-ferrgate-design`; the full design in the apps repository, same branch name,
  `ferrgate/docs/`. Not reviewed, not approved, no ids reserved.
* Owed before code: the consultant's design review of M-1, M-2, M-4 and (with `btrfsd`'s owner) M-6;
  the customer's answers to the design's 34 decisions (`ferrgate/docs/PHASES.md` §3).
