# Native services on the network: the kernel's `net` pair, `linuxd`'s refusal, and the address by DHCP

**Design for the certification consultant, 2026-12-11 (agent d11a), before any code. Docs only.**
This is NS-6a's kernel half ([NATIVE-SERVICES.md](NATIVE-SERVICES.md) §5, §11.1), which ledger
11576 M3 asked for as a design of its own: the kernel's `net` pair for a unit, `linuxd`'s refusal of
steered ports, disjoint ephemeral ranges and "one MAC, one address" as requirements. Since then the
customer decided ND-1 (steered ports) and **ND-1b: the machine's address by DHCP in the MVP**, not a
static one (2026-12-11), so this document also says who runs the DHCP client and how the lease's
address reaches both `netd`'s steering and a service. No app is named; "a unit" is a native service's
unit with a `net` link (NATIVE-SERVICES §3.4). Ids to be reserved before code; nothing here is built.

Read against `develop` 3042e1065: M8 §2 (`netd`), `docs/NET-RING.md`, BOOT-AUTHORITY §1-§5,
`src/kernel/src/boot_authority.rs` (`manager_transfers`, the `netd_ends` made for a further Linux
partition), `src/lib/proto/native-abi/src/lift.rs` (`BootPage`, `net_cores`), `src/user/system/native/
netd/src/main.rs` (`open_partition`, `CoreOpen`), `src/lib/proto/netswitch`, `src/lib/network/net/src/
ports.rs` (`FIRST` 32,768, `LAST` 60,999: Linux's default `ip_local_port_range`), `stack.rs`
(`Stack::bind`), and `src/user/system/linux/dhcp` (`dhcpc`, the Linux side's DHCP client).

## 1. The shape

```text
 wire ─ driver ═ring═ netd ═ring═ linuxd's core (eth0): the Linux side, its one DHCP client, its ARP
                        ║
                        ╚ring═ a unit's ring (one per unit with a `net` link): the unit's own stack
   netd steers by destination port (the description's declared ports and ranges); everything else
   goes to eth0 as today. The machine keeps one MAC (the wire's) and one IPv4 address (the Linux
   side's lease).
```

Four pieces, each below: the kernel makes the pair and declares the ports (§2); `netd` steers and
polices (§3); `linuxd` refuses the steered ports and keeps its range apart (§4); the address comes
from the Linux side's lease, read by `netd` from the DHCP server's answers (§5).

## 2. The kernel's `net` pair

**Today**: for each further Linux partition, `manager_transfers` makes an `Endpoint::pair`; one end
goes into the partition's `BootPage.net_cores`, the other is pushed onto `netd_ends`, which
`devmgr::start_detached` hands `devmgr` for `netd`; `netd` then opens the partition's ring on it with
`CORE_OPEN` (`open_partition`, M8 §2 "Wiring").

**Proposed**, under `personality=user`, for each `ROLE_SERVICE` row with a `net` link:

1. **The pair** is made the same way: one end to `netd_ends`, the other in the `MANAGER` row's
   transfers for that unit (a `Channel`, `CHANNEL` rights), which the manager hands the unit at each
   start. A unit restarted keeps no end: the whole service restarts (NS-4a, 11581 R1), and the
   kernel's pair is made once at boot, so the manager keeps the unit's end (one kept handle per `net`
   link, bounded by the policy's maximum of units, D3) and hands a duplicate at each start. (This is the
   one kept end NS-4a has; it is the kernel's pair, not a link between units.)
2. **The declaration**: before handing `netd`'s end on, the kernel writes on it one message of a fixed
   format, `FXSP` (version, the unit's row index, the declared TCP ports, UDP ports and port ranges, at
   most 16 ports and 4 ranges), read by the kernel's bounded description parser from the row's `net`
   link (D2: each bound a refusal of the kernel's parser and of `check-partitions.py`'s own). **`netd`
   takes its steering table from these messages alone**: never from the unit, never from `linuxd`.
3. **The union for `linuxd`**: the kernel writes every declared port and range into `linuxd`'s
   `BootPage` (a new count field and a fixed table at a new offset, as `DeviceFact`s are at
   `DEVICES_AT`), so that `linuxd` can refuse them (§4).
4. **The kernel refuses** (stage panic `FX-…`, as a malformed description does today): two rows
   declaring one port or overlapping ranges; a declared port or range that overlaps `linuxd`'s
   ephemeral range (32,768-60,999); port 0; ports 67 and 68 (DHCP's, §5) and 546-547 (DHCPv6's);
   more than the bounds. The generator and the checker refuse the same, apart, so the kernel's refusal
   is the last line, not the first.

What the kernel does **not** do: read a frame, hold a steering table, or know an address. Its new
code is the pair (as for a partition), one fixed message, and a bounded table copied into a page.

## 3. `netd`: steering and policing

`netd` is QM (M8 N.6) and stays so; these are its rules, each a host test of `ferrix-netswitch` and a
case of its fuzz target (widened from Ethernet to IPv4, TCP, UDP, ICMP and DHCP headers):

| From | Frame | To |
|---|---|---|
| the wire, to the wire's MAC | IPv4 TCP or UDP whose destination port is in a unit's declared set | that unit's ring, and nowhere else |
| the wire | ICMP destination-unreachable, time-exceeded or fragmentation-needed whose quoted header's source port is in a unit's set | that unit's ring |
| the wire | ARP replies to the wire's MAC; ARP requests | `eth0` as today, **and a copy** to every unit's ring (read-only in effect: §3's rules forbid a unit to answer) |
| the wire | DHCP server-to-client (UDP 67 → 68) | `eth0` as today; `netd` reads it for §5 |
| the wire | everything else, including every IPv6 frame in the MVP | `eth0` as today |
| a unit's ring | Ethernet source the wire's MAC; IPv4 source the **current lease's address** (§5); TCP or UDP source port in the unit's own set; ARP requests only, with the wire's MAC and the lease's address as sender | the wire, and nowhere else (never `eth0`, never `int0`, never another unit) |
| a unit's ring | anything else: another source MAC or address, a port outside its set, an ARP reply or gratuitous ARP, any DHCP or DHCPv6, any IPv6, any frame while there is no lease | dropped and counted |
| `eth0` (the Linux side) | TCP or UDP with a **source** port in any unit's set | dropped and counted: a Linux program with a raw socket cannot speak as a unit's flow |

Consequences that hold by construction: a Linux program's packet socket sees nothing steered,
since steered frames never reach `eth0`; a unit sees nothing of the Linux side's traffic but the ARP
copies; units do not see each other's frames.

**Budgets** (M8 N.4's shape): each unit's ring takes at most `BUDGET` frames a turn like a partition's;
the steering lookup is a bounded table (at most 16 ports and 4 ranges per unit, at most the policy's
units), a compare per entry.

## 4. `linuxd`: the refusal, and disjoint ranges

* `linuxd` reads the union of §2 step 3 from its `BootPage` at start and gives it to its stack as a
  **reserved set** (`ferrix-net`'s `Stack` gains one, empty by default, so `present`'s kernel, which
  links the same crate in ring 0, is unchanged): `bind` to a reserved port (TCP or UDP, any address)
  answers `EADDRINUSE`, as on Linux when another socket holds it; an implicit bind never picks one.
* **Disjoint by construction**: `linuxd`'s ephemeral range is `ports.rs`'s `FIRST`-`LAST`
  (32,768-60,999); the kernel, the generator and the checker refuse a declared port or range inside
  it (§2 step 4); so an outbound connection of the Linux side never takes a unit's port, and a unit's
  fixed range (NATIVE-SERVICES §11.1: declared, not assigned, in the MVP) never takes the Linux side's.
* A writable `ip_local_port_range` under a user kernel, if `linuxd` ever offers one, refuses a range
  that overlaps the reserved set.
* What this does not stop, stated: a Linux program can send from any port with a raw socket; `netd`
  drops such frames from `eth0` (§3's last row), so they never reach the wire.

## 5. The address by DHCP (ND-1b)

**Who runs the client**: the Linux side's `dhcpc`, as today: the machine's one DHCP client, with the
wire's MAC as its hardware address. Nothing changes in it. A unit never runs DHCP (§3 drops its DHCP
frames), so the server sees one client.

**How the address reaches `netd` and the units**: `netd` reads the DHCP exchange on the wire, both
directions, since every frame of it passes through `netd` (M8 §2), and keeps one lease state:

| Seen | From | `netd` |
|---|---|---|
| `DHCPREQUEST` with a transaction id and a server identifier | `eth0` (the Linux client) | remembers the xid and the server it asked |
| `DHCPACK` with that xid, from that server, `chaddr` the wire's MAC | the wire | **bound**: the address (`yiaddr`), the prefix (option 1), the router (option 3), the DNS servers (option 6, at most 4), the lease's end (option 51 from now); sends every unit `ADDRESS` with them |
| `DHCPNAK` for that xid | the wire | **unbound**: sends `ADDRESS_GONE` |
| `DHCPDECLINE` or `DHCPRELEASE` | `eth0` | **unbound** (the Linux client refused or gave back the address) |
| the lease's end passing with no renewing `DHCPACK` | the clock | **unbound** |
| a renewing `DHCPACK` (same xid rule) | the wire | the lease's end moved; a changed address is `ADDRESS_GONE` then `ADDRESS` |

`ADDRESS` and `ADDRESS_GONE` are fixed little-endian messages on the unit's control channel (the
pair of §2), in `ferrix-netring`'s control protocol beside `Hello`. The DHCP reader is a new module
of `ferrix-netswitch`: bounded (options walked within the packet, at most 64 options, the overload
option refused), host-tested with recorded exchanges and fuzzed.

**Why read the wire, and not ask the Linux side**: the address then comes from the DHCP server's
answer to the one client, which is what the machine's address is, and not from `linuxd`'s word. A
compromised Linux side can still **deny** the unit its address (by releasing or declining it, or by
answering ARP wrongly), as it can deny the machine's; it cannot make `netd` adopt an address the server
did not lease to the wire's MAC for a request it saw. The other designs: `netd` running the client
itself and configuring `linuxd`'s `eth0` (moves address authority into `netd`, changes how `linuxd`
learns its address: larger, a possible later step); a unit running its own client (two clients for
one MAC: refused by the one-machine rule); `linuxd` telling `netd` the lease over a channel (the
address on `linuxd`'s word, which ND-1's "no `linuxd` in its path" rules out).

**What a unit does with it**: binds its listeners to the address when it comes, sends `ARP` requests
for the router and on-link peers with it as the sender, drops its connections and rebinds when it
changes, and serves nothing while it has none. Before the first lease, `netd` drops every frame from
the unit (§3).

**IPv6**: not in the MVP; every IPv6 frame goes to `eth0`, and a unit's IPv6 frames are dropped.
NS-6b brings it the same way: `netd` reads the Linux side's SLAAC (its DAD neighbour solicitations and
the router advertisements) or DHCPv6 exchange, never a unit's.

## 6. Requirements (ids to be reserved before code)

| # | Requirement | Check | Control |
|---|---|---|---|
| NET.1 | **One MAC**: no frame reaches the wire from a unit with a source MAC other than the wire's | `netswitch` host test; the row of §7 | the source-MAC rule removed: a frame with another MAC reaches the wire |
| NET.2 | **One address**: no frame reaches the wire from a unit with an IPv4 source other than the current lease's, none before a lease, and no unit frame is an ARP reply, a gratuitous ARP, DHCP or DHCPv6 | host tests; row | the address rule removed |
| NET.3 | **Steering**: a frame to a declared port reaches only the declaring unit's ring; a unit's frame reaches only the wire; no steered frame reaches `eth0`; a frame from `eth0` with a source port in a unit's set never reaches the wire | host tests; fuzz property; row | each rule removed in turn |
| NET.4 | **The declaration is the kernel's**: `netd`'s table comes only from the `FXSP` messages on the kernel's pairs; a unit's or `linuxd`'s message cannot change it | host test of `netd`'s table; boot check that each pair's first message is the kernel's (K6's attested sender: the kernel) | a table built from a unit's message |
| NET.5 | **Disjoint ranges**: no declared port or range overlaps another unit's or `linuxd`'s ephemeral range, refused by the kernel's parser, the generator and the checker, each apart | kernel boot case with a planted overlap (`FX-…`); checker case; generator case | each refusal removed |
| NET.6 | **`linuxd`'s refusal**: `bind` to a reserved port answers `EADDRINUSE`; an implicit bind never picks one | `ferrix-net` host test; a Linux program in the row tries | the reserved set left empty |
| NET.7 | **The lease**: `netd`'s address comes only from a `DHCPACK` answering the Linux client's `DHCPREQUEST` (xid, server, `chaddr`), and is withdrawn on NAK, DECLINE, RELEASE or expiry | `netswitch` host tests over recorded exchanges; fuzz; row | the xid rule removed: an unsolicited ACK is adopted |

NET.4's boot check and NET.5's kernel refusal are item code; NET.1-NET.3, NET.6 and NET.7 are QM
(`netd`, `linuxd`), each with its check and control all the same.

## 7. Rows

A generic test service, `src/tests/native-service-echo` (a native test program, not an app; test
images only), with a `net` link declaring TCP 7 and a fixed range 61,000-61,099, and a test Linux
program, on `--kernel-profile max`, x86-64 under KVM, QEMU's user network giving the DHCP lease:

1. The Linux side takes its lease; the echo unit receives `ADDRESS` with the same address; a TCP echo
   from the host through xtask's gateway to port 7 is answered by the unit, not by `linuxd` (which has
   no listener there and answers RST for any unsteered port).
2. The Linux test program's `bind` to port 7 and to 61,050 answers `EADDRINUSE`; its outbound
   connections take ports in 32,768-60,999.
3. The unit's planted spoof (another MAC, another source address, an ARP reply, a DHCP DISCOVER, a
   port outside its set) does not reach the host's capture (QEMU's `filter-dump`), and `netd`'s
   counters say so.
4. The Linux side releases its lease (by whatever release `dhcpc` offers; not read): the unit receives `ADDRESS_GONE` and its frames
   are dropped; a new lease brings `ADDRESS` back.
5. A raw-socket Linux program sending from port 7 reaches nothing on the wire.

Controls: each of NET.1-NET.7's, as the table says, through `gate.sh control`. The kernel's planted
overlap is a boot case of its own (a made-up description), as L.object.323's made-up location is.

## 8. Cost

Kernel: the pair, the `FXSP` message, the `BootPage` table, the refusals (about 3 points). `netd` and
`ferrix-netswitch`: steering and policing (about 6), the DHCP reader and lease state (about 5).
`linuxd` and `ferrix-net`: the reserved set (about 1). The rows and controls (about 2). 17 in all, as
NATIVE-SERVICES §11.1 now prices NS-6a.

## 9. Questions for the consultant

* **Q1.** Is the kernel the right reader of the declared ports (§2 step 2), against handing `netd`
  the description, which `netd` (QM) would then parse? The proposal keeps the measured description's
  reader the kernel's bounded parser and gives `netd` a fixed message.
* **Q2.** The manager keeps the unit's end of the kernel's pair across the service's restarts (§2 step
  1): acceptable as NS-4a's one kept end, bounded by the policy?
* **Q3.** Reading the Linux side's DHCP exchange in `netd` (§5): acceptable as the source of a
  native service's address, with the denial a compromised Linux side can still cause stated, or
  should `netd` own the client (the larger change)?
* **Q4.** NET.4 and NET.5's kernel halves are item code; NET.1-NET.3, NET.6, NET.7 are QM: is the line
  drawn right?

## 10. Where it stands

2026-12-11: written for the consultant's design review (11576 M3), branch
`wip/d11a-native-services-net`. Not reviewed. No ids reserved, nothing built. Not checked: how
`dhcpc` behaves on `DHCPNAK` and renewal (read in its module heads only); whether QEMU's user network
answers `DHCPRELEASE` as a real server would; `netd`'s cost per frame with the table.
