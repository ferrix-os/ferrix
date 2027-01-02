# Native services on the network: the kernel's `net` pair, `linuxd`'s refusal, and the address by DHCP

**Design, 2026-12-11 (agent d11a). Docs only. Reviewed as a design: ledger 11596, OK IF P1-P5**
(Q1-Q4 answered yes, with a precision on Q4; each condition is written below where it applies, and
§10 lists them). Code once P1-P5's "before code" parts are met.
This is NS-6a's kernel half ([NATIVE-SERVICES.md](NATIVE-SERVICES.md) §5, §11.1), which ledger
11576 M3 asked for as a design of its own: the kernel's `net` pair for a unit, `linuxd`'s refusal of
steered ports, disjoint ephemeral ranges and "one MAC, one address" as requirements. Since then the
customer decided ND-1 (steered ports) and **ND-1b: the machine's address by DHCP in the MVP**, not a
static one (2026-12-11), so this document also says who runs the DHCP client and how the lease's
address reaches both `netd`'s steering and a service. No app is named; "a unit" is a native service's
unit with a `net` link (NATIVE-SERVICES §3.4). Ids to be reserved before code; nothing here was
built when it was written. **Status, 2026-12-21: built and on `develop` since 2026-12-11** (NS-6a,
0f6a1dece, 096515049, b88ab5ab1; ids L.object.396-399): the dated entries at the end of §10 say what
was built and what it still owes.

Read against `develop` 3042e1065: M8 §2 (`netd`), `docs/NET-RING.md`, BOOT-AUTHORITY §1-§5,
`src/kernel/core/boot_authority.rs` (`manager_transfers`, since 2027-01-02 `provide`; the `netd_ends` made for a further Linux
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

**Today**: for each further Linux partition, `manager_transfers` (since 2027-01-02 `provide`, as the manager asks) makes an `Endpoint::pair`; one end
goes into the partition's `BootPage.net_cores`, the other is pushed onto `netd_ends`, which
`devmgr::make_detached` hands `devmgr` for `netd`; `netd` then opens the partition's ring on it with
`CORE_OPEN` (`open_partition`, M8 §2 "Wiring").

**Proposed**, under `personality=user`, for each `ROLE_SERVICE` row with a `net` link:

1. **The pair** is made the same way: one end to `netd_ends`, the other in the `MANAGER` row's
   transfers for that unit (a `Channel`, `CHANNEL` rights), which the manager hands the unit at each
   start. The whole service restarts on a unit's death (NS-4a, 11581 R1), and the kernel's pair is
   made once at boot, so the manager keeps the unit's end and hands a duplicate at each start: **NS-4a's
   one kept end, the one exception to R1, since it is the kernel's pair and not a link between units**
   (11596 Q2). The kept handles are counted against the policy's maximum of units (D3).
   **On a restart (11596 P2)**: the new unit's first message on the kept channel is a `UNIT_HELLO`;
   `netd`, on reading it, closes the old ring (unmaps and drops its ring and data VMOs, discards every
   queued frame in either direction) and builds a **fresh ring** for the new unit, so no frame, slot or
   mapping of the dead unit reaches the new one, then re-sends `ADDRESS` if a lease stands (§5) or
   nothing. A `UNIT_HELLO` on a channel whose ring is live is the same restart (a unit cannot keep two
   rings). A row restarts a service and shows the new unit served from a fresh ring, with a control
   (the old ring kept: the new unit receives a frame queued before its start).
   **When `netd` is the one that started again** (2027-01-02, ledger 12919 B1.4) the unit is the same and
   its ring is over. The new `netd` says `AGAIN` on the pair, with a channel of its own; the unit says
   `UNIT_HELLO` there and goes on, its connections as they were, as over a cable pulled and put back.
   A unit has no handle to its own space, so it cannot unmap the old ring: it gives the ring's two
   objects back with that `UNIT_HELLO`, and `netd` makes the new ring in them and offers the bell alone.
   `netd` takes them as it takes a driver's: of exactly the sizes it makes itself, held in the kernel
   on their payer's account before they are mapped; anything else, and the ring is of fresh memory.
   The payer is the job of the `netd` that made them, dead or not. `netd` cannot tell whose the memory
   is, only its kind, its size and that it can be held: a unit that gives another ring's, or one it
   shares, harms its own frames and no other's. On the pair itself, where a new start of a unit
   speaks, objects are refused: that start's ring is fresh. A unit is offered its ring's
   objects with `DUPLICATE`, so that it can keep them for the next; with `TRANSFER` it could always
   hand them on, and what is in them it could always copy.
   **Not bounded**: a unit that says `UNIT_HELLO` again and again and keeps each ring's objects has
   `netd`'s job pay for all of them (`docs/BACKLOG.md`). M8 N.4's bound holds for partitions alone.
   **Partitions have no `AGAIN`**: a `netd` started again asks on the same channel as the last, and can
   read the answer that one was given. It is of the same partition, so nothing crosses between two.
2. **The declaration**: before handing `netd`'s end on, the kernel writes on it one message, `FXSP`,
   read by the kernel's bounded description parser from the row's `net` link (D2: each bound a
   refusal of the kernel's parser and of `check-partitions.py`'s own). **Versioned and fixed-width,
   its bounds in the format** (11596 P1), little-endian, 112 bytes:

   ```text
   0   magic "FXSP"        4   version u16 = 1    6   row u16 (the unit's row index)
   8   tcp_count u8 <= 16  9   udp_count u8 <= 16 10  range_count u8 <= 4   11  reserved u8 = 0
   12  tcp[16] u16         44  udp[16] u16        76  ranges[4] {protocol u8, reserved u8, first u16, last u16}
   100 reserved, zero, to 112
   ```

   Unused slots are zero; a count past its bound, a non-zero reserved byte, a range with `first >
   last` or an unknown protocol is refused. **`netd` takes its steering table from these messages
   alone**, never from the unit and never from `linuxd`, and **accepts an `FXSP` only as the first
   message on a kernel-made pair, its attested sender the kernel** (K6, `CHANNEL_READ_ATTESTED`;
   NET.4's boot check): a later `FXSP` on the same channel, or one whose attested sender is a process
   (the unit, `linuxd`, anyone), is refused, counted and logged, and changes nothing. Since 2027-01-02
   it is `devmgr` that reads it, once, before the first `netd`, and gives it to each (ledger 12919);
   the refusal of a later one is every `netd`'s. The reader
   of `FXSP` is host-tested and fuzzed (a target of `ferrix-netswitch`'s, every field and bound).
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
| the wire, to the wire's MAC | IPv6 TCP or UDP, behind any extension headers, whose destination port is in a unit's declared set; an ICMPv6 error (types 1 to 4) whose quoted header's source port is | that unit's ring, and nowhere else |
| the wire, to the wire's MAC | a Neighbor Advertisement | `eth0`, and a copy to every unit's ring, as ARP |
| the wire | everything else, Neighbor Solicitations and Router Advertisements included | `eth0` as today |
| a unit's ring | Ethernet source the wire's MAC; IPv4 source the **current lease's address** (§5); TCP or UDP source port in the unit's own set; ARP requests only, with the wire's MAC and the lease's address as sender | the wire, and nowhere else (never `eth0`, never `int0`, never another unit) |
| a unit's ring | IPv6 from the machine's IPv6 address (§5.4) and the wire's MAC, with no extension header: TCP or UDP from a port of its own set, or a Neighbor Solicitation that names no other MAC | the wire, and nowhere else |
| a unit's ring | anything else: another source MAC or address, a port outside its set, an ARP reply or gratuitous ARP, an advertisement, any other ICMP or ICMPv6, any DHCP or DHCPv6, any frame of a family the machine has no address in | dropped and counted |
| `eth0` (the Linux side) | TCP or UDP with a **source** port in any unit's set; IPv6 that does not show its port (§5.4) | dropped and counted: a Linux program with a raw socket cannot speak as a unit's flow |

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
* **The table's bound** (11750 A4): the kernel (since 2027-01-02 the manager, `FIRST-PROCESS.md` §9.4) writes the reserved set into the first `linuxd`'s
  `BootPage` at `lift::RESERVED_AT` (128), a count then 6-byte spans up to the command line at 256:
  `RESERVED_MOST` = (256 − 128 − 4) / 6 = **20 spans**, single ports and ranges of every unit
  together. A description declaring more stops the boot (L.object.398); the parser's own bounds
  (16 TCP, 16 UDP, 4 ranges a link) allow more than 20 across units, so this is the bound that
  binds, stated rather than raised in the MVP.
* **Further Linux partitions need no table** (11750 A4): a unit shares the wire's MAC and the
  Linux side's one address, so only the stack behind that MAC and address, the first partition's
  (`eth0`), could bind or send from a unit's port. A further partition is a host of its own on the
  wire: its own MAC (M8 §2: `netd` switches by MAC), its own address, and `netd` steers only frames
  to the wire's MAC (§3), so its port 7 is not a unit's port 7 and nothing it binds is steered
  away from it or from a unit. Its stack is given no reserved set.

## 5. The address by DHCP (ND-1b)

**Who runs the client**: the Linux side's `dhcpc`, as today: the machine's one DHCP client, with the
wire's MAC as its hardware address. Nothing changes in it. A unit never runs DHCP (§3 drops its DHCP
frames), so the server sees one client.

### 5.1 What `dhcpc` does, read in its source (11596 P3)

Read in `src/user/system/linux/dhcp/src/client.rs` (the state machine, whole) and `message.rs`, on
`develop` 37ce7c037:

* **States**: Selecting (DISCOVER, broadcast, `ciaddr` 0), Requesting (REQUEST, broadcast from
  0.0.0.0, `ciaddr` 0, option 50 the offered address, option 54 the offering server), Bound, Renewing
  (REQUEST **unicast** from the lease's address to the lease's server, `ciaddr` the lease's address,
  no option 50, no option 54), Rebinding (REQUEST **broadcast** from the lease's address, `ciaddr` the
  lease's address, no option 50, no option 54), Paused, Done.
* **The xid** is drawn anew when a selection starts (`new_transaction` in `select`). A recorded run
  (§5.3, 2026-12-11) shows each renewal drawing one of its own, which its rebinding then reuses: this
  reading said renewals reuse the lease's xid, and the recording corrects it; `netd` keys an ACK to
  the pending REQUEST's xid either way (§5.2). A reply is read only when its xid and `chaddr` are the
  client's (`receive`'s first test).
* **ACK**: in Requesting only when `yiaddr` is the offered address; in Renewing or Rebinding when
  `yiaddr` is not 0.0.0.0, **which may be a different address** (the client then applies the new one,
  `Action::Renewed`).
* **NAK**: in Requesting, from the offering server (or one naming none), back to selecting; in
  Renewing or Rebinding, the lease is lost (`Action::Lost`, the address taken off the interface) and
  selection starts again.
* **No INIT-REBOOT, no RELEASE, no DECLINE, no ARP probe**: no code path builds a REQUEST with option
  50 and no option 54 and `ciaddr` 0, and none builds a RELEASE or a DECLINE (`Request`'s comment
  names RELEASE; nothing constructs one), and the client probes no address before using it.
* **`-q`** (exit once the lease is applied) is what most of xtask's scripts pass today: with it the
  client never renews, and the Linux side keeps the address past the lease's end. **An image that
  grants a service a port runs `dhcpc` without `-q`**, so the client renews and the lease `netd` reads
  is the one the Linux side holds; the image build's check refuses `-q` in such an image's network
  start-up.

### 5.2 `netd`'s lease state, every state the client can be in

`netd` reads the exchange on the wire, both directions, since every frame of it passes through
`netd` (M8 §2). It keeps one lease state, and **adopts an ACK only for a REQUEST it saw from `eth0` in
the same client state, with that REQUEST's xid and the wire's MAC as `chaddr`** (11596 P3):

| REQUEST seen from `eth0` | The client's state, recognised by | An ACK is adopted when |
|---|---|---|
| broadcast, `ciaddr` 0, option 50 and option 54 | SELECTING's request (Requesting) | from the server option 54 named (the ACK's option 54 equal, its IP source that server), `yiaddr` = option 50 |
| broadcast, `ciaddr` 0, option 50, no option 54 | INIT-REBOOT (`dhcpc` does not send it; covered for any client) | `yiaddr` = option 50, from any server; its option 54 becomes the lease's server |
| unicast, `ciaddr` the lease's address, no option 50 or 54 | RENEWING | from the server the REQUEST went to (its IP destination), `yiaddr` not 0.0.0.0 |
| broadcast, `ciaddr` the lease's address, no option 50 or 54 | REBINDING | from any server, `yiaddr` not 0.0.0.0; its option 54 becomes the lease's server |

| Then | `netd` |
|---|---|
| an adopted ACK, no lease held | **bound**: the address (`yiaddr`), the prefix (option 1; /24 if absent, as `dhcpc` assumes), the router (option 3, the first), the DNS servers (option 6, at most 4), the lease's end (option 51 from the ACK's arrival; for ever for 0xFFFFFFFF); every unit gets `ADDRESS` |
| an adopted ACK, a lease held, the same address | the lease's end and options updated; `ADDRESS` again only if an option changed |
| an adopted ACK, a lease held, another address | `ADDRESS_GONE`, then `ADDRESS` (`dhcpc` applies the new address too) |
| a NAK with a REQUEST's xid and `chaddr`, in Renewing or Rebinding | **unbound**: `ADDRESS_GONE` (`dhcpc` loses the lease too) |
| a NAK in Requesting or INIT-REBOOT | no lease was held: nothing |
| a `DHCPDECLINE` or `DHCPRELEASE` from `eth0` | **unbound** (no `dhcpc` sends one today; any client's is honoured) |
| the lease's end passing with no adopted ACK | **unbound** (`dhcpc` without `-q` loses it at the same moment, by its own clock) |
| an ACK, OFFER or NAK matching no REQUEST seen, or a DHCP frame from a unit's ring | ignored, counted (a unit's is also dropped, §3) |

`ADDRESS` and `ADDRESS_GONE` are fixed little-endian messages on the unit's control channel (the
pair of §2), in `ferrix-netring`'s control protocol beside `Hello`. The DHCP reader is a new module
of `ferrix-netswitch`: bounded (options walked within the packet, at most 64 options, the overload
option refused), host-tested with recorded exchanges and fuzzed.

**Why read the wire, and not ask the Linux side**: the address then comes from the DHCP server's
answer to the one client, which is what the machine's address is, and not from `linuxd`'s word. A
compromised Linux side can still **deny** the unit its address (by releasing or declining it, or by
answering ARP wrongly), as it can deny the machine's; it cannot make `netd` adopt an address the server
did not lease to the wire's MAC for a request it saw. **A forged answer on the LAN** (a rogue DHCP server
or a spoofed ACK with the right xid) misleads `netd` exactly as far as it misleads the Linux client, no
further: the service's exposure to the LAN's DHCP is the Linux client's own (11596 Q3). The other designs: `netd` running the client
itself and configuring `linuxd`'s `eth0` (moves address authority into `netd`, changes how `linuxd`
learns its address: larger, a possible later step); a unit running its own client (two clients for
one MAC: refused by the one-machine rule); `linuxd` telling `netd` the lease over a channel (the
address on `linuxd`'s word, which ND-1's "no `linuxd` in its path" rules out).

**What a unit does with it**: binds its listeners to the address when it comes, sends `ARP` requests
for the router and on-link peers with it as the sender, drops its connections and rebinds when it
changes, and serves nothing while it has none. Before the first lease, `netd` drops every frame from
the unit (§3).

**IPv6**: §5.4.

### 5.3 Recorded exchanges

Each state of §5.2 is a host test of `ferrix-netswitch`'s DHCP reader over a recorded exchange (frames
as `dhcpc` and QEMU's user network produce them for SELECTING, RENEWING and REBINDING; built from RFC
2131 §4.3.2 and §4.4 for INIT-REBOOT, DECLINE and RELEASE, which `dhcpc` does not send), and each
recording is a seed of the reader's fuzz target. A row cannot make `dhcpc` release (it has no release),
so **§7's fourth step is a host test of the lease state** over a recorded RELEASE and a recorded NAK in
Renewing, and the row says so (11596 P3).

### 5.4 IPv6 (2026-12-25)

The same way: the Linux side has the address, `netd` follows it from the frames
(`ferrix-netswitch`'s `six.rs`) and tells every unit, and a unit speaks from it and from its own
ports alone.

* **The Linux side** runs `dhcpc -6` beside `dhcpc` in an image that grants a service a port: it
  takes the default route from a Router Advertisement (RFC 4861) and, where the router says
  addresses are managed, an address by DHCPv6 (RFC 8415), in two messages if the server knows Rapid
  Commit. It answers for the address: a Neighbor Solicitation goes to `eth0` alone, so a neighbour
  hears one answer.
* **`netd` adopts an address** only from a REPLY to the wire's MAC that the client takes too: to its
  last question (a SOLICIT with Rapid Commit, a REQUEST, a RENEW or a REBIND), by transaction id,
  client identifier and association, and only a unicast address that is not of the link alone. It
  ends with its valid lifetime, with a REPLY to such a question that gives none (IPv6's NAK), a
  RELEASE or a DECLINE.
* **The router** is the link-local source of an advertisement with hop limit 255, for the lifetime
  it gives; the first stays while it lasts, in the client as in `netd`.
* **What is trusted**: whoever is on the link. A forged advertisement can take the route for as long
  as a lifetime says, up to 65,535 s, and again at will; a rogue DHCPv6 server can give the address,
  as in IPv4. Either decides whether the service is reached and by whose hands, never whose port a
  frame has.
* **What does not show its port**: from the wire, a frame whose headers do not end goes to `eth0`;
  from `eth0`, it is dropped, as is a first fragment cut before the ports (§3's last row).
* **`ADDRESS_SIX`** (`FXA6`, 36 bytes: the address and the router, zero for none) goes to every unit
  at each change and at a unit's start. A unit that knows no IPv6 passes it over.
* **Not followed**: an address the Linux side forms itself (SLAAC). Nothing on the wire gives it,
  so `netd` would take the Linux side's word for it.

The tests are over the exchange Oracle's cloud had with systemd-networkd on 2026-12-25, its
addresses replaced. End to end IPv6 rests on a lab for now: a
container with dnsmasq as the router, and Oracle's cloud. Owed, by whoever takes NS-6b on: a row
with an IPv6 gateway in `cargo xtask`; Duplicate Address Detection and DECLINE in `dhcpc -6`, which
RFC 8415 asks for; a control through `gate.sh` for each IPv6 rule of NET.1 to NET.3 and NET.7;
`ADDRESS_SIX` said again to a unit whose channel refused it; and a limit on how often it is news.

### 5.5 What the next `netd` knows (2027-01-02)

The addresses are learned from frames that pass once, and with a day's lease the next ones are half a
day away: until then a `netd` started again would have no address, and every unit none. So each `netd`
keeps what it knows in a page for the next one (`ferrix-netswitch`'s `kept.rs`): the lease, the IPv6
address and its router, each with its end by the machine's clock, and the client's last question of
either family, so that the answer to one the last `netd` carried is taken by §5.2's rules.

* **Whose word it is**: a `netd`'s. `devmgr` makes the page, gives it to each `netd` at its start and
  to nobody else, and never reads it. So an address in it was adopted by §5.2 and §5.4 or is not there.
* **When it is written**: before the frame it was learned from goes on. A `netd` that ends in between
  has let nobody know more than the next one will: the client was not answered, and asks again.
* **A half-written record**: two records, in turn; one is without its number while it is written, and
  the newest that has one and reads whole is taken.
* **What it cannot say**: what happened while no `netd` ran. No frame passes then, so nothing the server
  said is missed. What the Linux side said is lost on its way: a RELEASE or a DECLINE of then reaches
  neither the server nor the next `netd`, so the units keep that address until the lease ends. What ended by its time is dropped before anyone is told of it, and a
  record of another card's MAC is none.

## 6. Requirements (ids to be reserved before code)

| # | Requirement | Check | Control |
|---|---|---|---|
| NET.1 | **One MAC**: no frame reaches the wire from a unit with a source MAC other than the wire's | `netswitch` host test; the row of §7 | the source-MAC rule removed: a frame with another MAC reaches the wire |
| NET.2 | **One address**: no frame reaches the wire from a unit with a source other than the machine's address of that family (§5.2, §5.4), none before there is one, and no unit frame is an ARP reply, a gratuitous ARP, a neighbor or router advertisement, DHCP or DHCPv6 | host tests; row | the address rule removed |
| NET.3 | **Steering**: a frame to a declared port reaches only the declaring unit's ring; a unit's frame reaches only the wire; no steered frame reaches `eth0`; a frame from `eth0` with a source port in a unit's set never reaches the wire | host tests; fuzz property; row | each rule removed in turn |
| NET.9 | **The machine's credentials are the units'**: where a unit is declared, no frame from `eth0` to a cloud's metadata service (169.254.169.254, and Amazon's and Oracle's IPv6 addresses) reaches the wire, but TCP and UDP to port 53 of the IPv4 one, since Oracle's resolver has the same address. That service gives the machine's identity to whoever asks, and with it a Linux program could do what a unit may | `netswitch` host test | the rule removed: a request to port 80 reaches the wire |
| NET.4 | **The declaration is the kernel's**: `netd`'s table comes only from the `FXSP` that is the first message on a kernel-made pair, attested by the kernel, which `devmgr` reads once, before the first `netd`, and gives to each (ledger 12919); a later `FXSP`, or one a process sent, is refused (11596 P1) | host test and fuzz target of the reader; **item**: the kernel's boot check that the pair's first message is its own `FXSP` (K6's attested sender: the kernel) | a table built from a unit's message; a second `FXSP` accepted |
| NET.5 | **Disjoint ranges**: no declared port or range overlaps another unit's or `linuxd`'s ephemeral range, refused by the kernel's parser, the generator and the checker, each apart | kernel boot case with a planted overlap (`FX-…`); checker case; generator case | each refusal removed |
| NET.6 | **`linuxd`'s refusal**: `bind` to a reserved port answers `EADDRINUSE`; an implicit bind never picks one. **`load` ring** (11596 Q4: `ferrix-net` is the network stack, `load`), not item | `ferrix-net` host test, also with the set empty; a Linux program in the row tries | the reserved set left empty |
| NET.7 | **The lease**: `netd`'s address comes only from a `DHCPACK` answering a `DHCPREQUEST` the Linux client sent in the same state (§5.2: SELECTING's request, INIT-REBOOT, RENEWING, REBINDING), with its xid and the wire's `chaddr`, and is withdrawn on NAK in Renewing or Rebinding, DECLINE, RELEASE or expiry; the IPv6 one likewise by §5.4; a later `netd` has it from the one before it alone (§5.5) | `netswitch` host tests over recorded exchanges of every state (§5.3); fuzz; row | the xid rule removed: an unsolicited ACK is adopted; the state rule removed: a RENEWING ACK from another server is adopted |
| NET.8 | **A restarted unit gets a fresh ring** (11596 P2): on `UNIT_HELLO`, `netd` drops the old ring's memory and queued frames and builds a new ring; `ADDRESS` re-sent if a lease stands. A unit that only has another `netd` than before may have its new ring in the memory of its own old one (§2) | `netd` host test; the row's restart steps, the unit's and `netd`'s | the old ring kept |

**Item** (11596 Q4): the kernel's pair for a unit, the `FXSP` it writes, the `BootPage` table it writes,
and its refusals: NET.4's boot check and NET.5's kernel half, each a requirement with an id reserved
before code. **QM**: `netd` and `ferrix-netswitch` (M8 N.6): NET.1-NET.3, NET.7, NET.8. **Load**:
`ferrix-net`'s reserved set, NET.6. Each keeps its check and control.

**Where `linuxd` reads the table (11596 P4)**: `linuxd`'s `BootPage` is read in `ferrix-linuxd`'s
`src/main.rs` (`src/user/system/native/linuxd`, which maps the page by `BOOT_MAGIC`), and the reserved
set is handed to the stack in the Linux personality's network code, built into `linuxd` as
`ferrix-lift-load` (`src/kernel/extensions/personality/linux/lift`). `certification-item.json`'s
`lift_packages` list (read 2026-12-11) holds `ferrix-lift-core`, `-item`, `-load`, `-settings`,
`-logctl`, `-net-ring`, not `ferrix-linuxd`; so neither the read nor the set is in an item lift package
(`-core` or `-item`), and the read gets no item requirement. If the consultant reads `ferrix-linuxd`
otherwise, the read gets its requirement and a check (the boot page's table equal to the kernel's,
compared by the row).

## 7. Rows

A generic test service, `src/tests/native-service-echo` (a native test program, not an app; test
images only), with a `net` link declaring TCP 7 and a fixed range 61,000-61,099, and a test Linux
program, on `--kernel-profile max`, x86-64 under KVM, QEMU's user network giving the DHCP lease, the
image running `dhcpc` without `-q` (§5.1) (11596 P5):

1. The Linux side takes its lease; the echo unit receives `ADDRESS` with the same address; a TCP echo
   from the host through xtask's gateway to port 7 is answered by the unit, not by `linuxd`.
2. The Linux test program's `bind` to port 7 and to 61,050 answers `EADDRINUSE`; its outbound
   connections take ports in 32,768-60,999.
3. The unit's planted spoof (another MAC, another source address, an ARP reply, a DHCP DISCOVER, a
   port outside its set, an IPv6 frame) does not reach the host's capture (QEMU's `filter-dump`), and
   `netd`'s counters say so.
4. **A lease withdrawn** (RELEASE, NAK in Renewing): shown by `ferrix-netswitch`'s host test of the
   lease state over recorded frames (§5.3), not by the row, since `dhcpc` sends no RELEASE; the row's
   log says so.
5. A raw-socket Linux program sending from port 7 reaches nothing on the wire.
6. The service is restarted (its unit killed): the new unit sends `UNIT_HELLO`, is served from a fresh
   ring and receives `ADDRESS` again; a frame queued for the old unit never reaches it (NET.8).

Controls: each of NET.1-NET.8's, as §6 says, through `gate.sh control`. **The kernel's planted
overlap is a boot case of its own** (a made-up description declaring a port inside 32,768-60,999, and
one declaring a port twice: each stops the boot with its panic code), as L.object.323's made-up
location is. **`present` unchanged**: `ferrix-net`'s host test with the reserved set empty, and
`test-boot` and `test-net` on `present` PASSED on the code's hash, since `present`'s kernel links
`ferrix-net` in ring 0.

## 8. Cost

Kernel: the pair, the `FXSP` message, the `BootPage` table, the refusals (about 3 points). `netd` and
`ferrix-netswitch`: steering and policing (about 6), the DHCP reader and lease state (about 5).
`linuxd` and `ferrix-net`: the reserved set (about 1). The rows and controls (about 2). 17 in all, as
NATIVE-SERVICES §11.1 now prices NS-6a.

## 9. The consultant's answers (ledger 11596)

* **Q1**, the kernel as the reader of the declared ports: **yes** (P1's format and `netd`'s first-message
  rule follow from it).
* **Q2**, the manager keeping the unit's end: **yes**, NS-4a's one kept end and the one exception to
  11581 R1 (P2's fresh ring on restart).
* **Q3**, `netd` reading the Linux side's DHCP exchange: **yes for the MVP**, the denial and the forged
  answer's exposure stated (§5.2), every client state covered (P3).
* **Q4**, the line: **right**, with the precision that `ferrix-net` is `load`, so NET.6 is load (§6).

## 10. Where it stands

* 2026-12-11: the first version, `wip/d11a-native-services-net` 450fc6a05, reviewed: **ledger 11596,
  OK IF P1-P5**.
* This version, `wip/d11a-native-services-net-2`: P1 (§2's `FXSP` layout and `netd`'s first-message
  rule, NET.4), P2 (§2's restart and NET.8), P3 (§5.1's reading of `dhcpc`'s source, §5.2's states,
  §5.3's recordings, the forged-answer exposure, §7's fourth step as a host test), P4 (§6's package
  reading) and P5 (§7's rows, the overlap boot case, `present`'s rows) are written in.
* Owed before the item code: ids reserved for NET.4's and NET.5's kernel halves and the pair's and the
  table's requirements (11596: "each with a requirement, ids reserved before code"). Before any code:
  P3's reading is done (§5.1).
* Not checked: QEMU's user network's answer to a RENEWING REQUEST (read when the row runs); `netd`'s
  cost per frame with the table.
* 2026-12-11, NS-6a built (agent d11p, on NS-4a): the ids are reserved (L.object.396-399, the item
  half, in BOOT-AUTHORITY §7's table). **The kernel** makes each unit's pair, writes the `FXSP`
  (`ferrix-native-abi`'s `declared`) as its first message, reads it back attested as its own and puts
  it back before `netd`'s end goes on (NET.4's item half), refuses past `devmgr`'s seven ends, and
  writes the reserved table into `linuxd`'s boot page (`lift::RESERVED_AT`). **The manager** keeps the
  unit's end and hands each start a duplicate without `DUPLICATE`. **`netd`** tells units from
  partitions by the kernel's attested `FXSP`, builds its steering table from those alone, follows the
  Linux side's lease (`lease.rs`), serves a unit's ring on its `UNIT_HELLO` (`netswitch`'s `unit.rs`:
  `UNIT_HELLO`, `ADDRESS`, `ADDRESS_GONE`), a fresh ring at each start, the old one unmapped (NET.8),
  and holds each frame to §3's rules, dropping and saying what breaks them. **`linuxd`** reserves the
  table in every stack (`ferrix-net`'s `reserve_ports`, NET.6). **The row** is `test-services
  --kernel-profile max --net --init ferrousli` (the echo unit is `src/user/system/native/service-echo`,
  beside the NS-4a probe, rather than under `src/tests`): the lease taken, the host's TCP 7 answered by
  the unit through the gateway, `linuxd`'s binds of 7 and 61,050 refused, six planted frames dropped,
  the unit restarted on a fresh ring and answering again, and a declared port planted inside
  32,768-60,999 stopping the boot. Owed: a restarted `netd`, which finds
  no `FXSP` left on its units' ends; NET.8's queued-frame control; step 5 (a raw socket from port 7)
  and the outbound ports of step 2.
* 2026-12-11, ledger 11750's S2 and S3 (agent d11p). **S2**: `netd`'s first-message rule is
  `ferrix-netswitch`'s `unit::first` and `unit::later`, host-tested and fuzzed (`native_declared`): a
  process's first message is never a declaration (its end is a partition's), the kernel's out of
  bounds is refused, and a later `FXSP` is refused; the row's echo unit writes its own `FXSP` and
  `netd` says it refused it. `netd` reads a unit's oversized or handle-carrying message whole and
  refuses it, so that nothing is left queued in front of the unit's next `UNIT_HELLO`. **S3**: §5.3's
  recordings: SELECTING, RENEWING and REBINDING recorded from `test-services --net` with `dhcpc` as
  the client and xtask's gateway as the server, its lease cut to 4 s and its first renewal left
  unanswered (`tools/common/xtask/src/gateway/record.rs`'s three knobs), in
  `src/lib/proto/netswitch/src/recorded/`, each a host test (`recorded_tests.rs`); INIT-REBOOT, DECLINE
  and RELEASE built as RFC 2131's Table 5 lays them out (`dhcp_tests.rs`); each a seed of
  `netswitch_dhcp`, whose records now carry a two-byte length (a DHCP frame is 342 bytes). The
  recorded server is xtask's gateway, not QEMU's user network (§7's rows run through the gateway).
* 2026-12-11, what NS-6a still owes, each with its owner (ledger 11750 A3; agent d11p owns each
  until it is handed on):
  * **The image build's refusal of `dhcpc -q`** where a port is granted: built (the dated entry
    below, d11p).
  * **A restarted `netd`** (F-147, opened Major by ledger 11820, closed by ledger 11874): the
    kernel writes each unit's `FXSP` once, at boot, and the first `netd` reads it. A `netd` started
    again used to keep a unit's end as a partition's and write `CORE_OPEN` on it. Now the kernel's
    word to `devmgr` with the further ends says how many are partitions' (L.object.413), `devmgr`
    tags each `PART` or `UNIT`, and `netd` takes a `UNIT` end only with the kernel's `FXSP`,
    otherwise as nothing: the units stay unserved after a `netd` restart until the machine boots
    again, the accepted MVP limit. The declaration as an immutable property of the endpoint is the
    later item change. **Since 2027-01-02 they are served**: the last entry below.
  * **NET.8's queued-frame control**: a frame queued on the old ring never reaching the new unit;
    owner d11p, a `netd` host harness or a row step that holds a frame across the restart.
  * **§7 step 5** (a raw-socket Linux program sending from port 7 reaches nothing) **and step 2's
    outbound ports** (the Linux side's connections take ports in 32,768-60,999): owner d11p, in the
    `--net` row.
  * **NET.3's fourth rule in the row**: its host control fired (`d11a-c-steer-eth0` on c83d12285:
    `eth0_cannot_speak_from_a_units_port` FAILED); the row's own control comes with step 5. Owner d11p.
  * **NET.5's generator and checker controls**: `gen-partitions.py` and `check-partitions.py` each
    with its overlap refusal removed, apart from the kernel's (whose control fired as
    `d11p-n-net5-parser`). Owner d11p.
* 2026-12-11, §5.1's image-build refusal (agent d11p, ledger 11750 A3): xtask's
  `dhcp::hold_the_lease` refuses an image whose description has a `net` link and whose network
  start-up runs `dhcpc` or `udhcpc` with `-q` (alone, among short options, or `--quit`), where
  `test-services --net` and an app's row with service rows (`test-app`) build one; host tests
  `a_client_that_quits_is_refused_where_a_port_is_granted` and `a_client_that_holds_its_lease_is_taken`.
* 2027-01-02, a `netd` that is started again (`NATIVE-BASE.md` B1, ledger 12919). It knows its units,
  by the declaration `devmgr` kept (NET.4); it waits for no unit's and no partition's answer; it talks
  to each unit on a channel of its own (§2); and it has the machine's addresses from the `netd` before
  it (§5.5), so the units go on with the connections they had. This ends the row's owed case of
  2026-12-11. The row: one TCP connection of a client's to the echo unit, answered before and after
  `netd`'s end, with a day's lease, the ring in the memory the unit had. The
  rule of who is answered where is a value, `ferrix-netswitch`'s `talk.rs`, and its host test ends
  either side at each message between them, up to three times, in every order; it refuses no write and
  runs out of no memory.
