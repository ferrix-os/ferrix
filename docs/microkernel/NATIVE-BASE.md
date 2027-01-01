# Init and networking without `linuxd`

**Status: 2027-01-02, a design. No code, not reviewed. Part 1 is ready for review; part 2 is decided (B, one init, the
customer, 2027-01-02) and is an outline that needs a design of its own before code.** The customer,
2027-01-01, on `LINUX-RESTART.md`: *"Then I would first remove the Linuxd dependencies. Init and networking should become
native without Linuxd dependencies"*. So this comes before that document's steps, for `fast` and `max`; `present` and
`desktop` keep what they have. Read against `develop` b43ab1819, by reading alone; figures marked *estimate* are guesses.

**The aim, as a test:** an image whose `linuxd` dies at its start (`linuxd-dies`, which `test-partitions` has) gets its
address, and `ferrgate` answers on it for as long as the machine runs.

## Part 1. Networking: the machine's address is `netd`'s

### 1.1 Today

`netd` has the wire. The machine's **address** is Linux's: `dhcpc`, a Linux program, holds the lease, `netd` reads along to learn
it (`NATIVE-SERVICES-NET.md` §5), and Linux's `eth0` answers ARP for it. Each native service has a TCP/IP stack of its own
already. So what is Linux's is small: a lease, ARP and its IPv6 counterpart.

### 1.2 The change

| | Today | Then |
|---|---|---|
| The DHCP client, DHCPv6 and router advertisements | `dhcpc` in Linux | **`netd`** |
| Who answers ARP and Neighbor Solicitations | Linux's `eth0` | **`netd`** |
| How a native service learns the address | `netd` reads Linux's exchange with the server | `netd` holds the lease, and says it as now (`ADDRESS`, `ADDRESS_GONE`) |
| How Linux learns it | from the network's server | **from `netd`, which answers Linux's DHCP itself**, with the machine's own address |
| Outside | one machine, one MAC, one address, one DHCP client | the same |

**`netd` as Linux's DHCP server** is what keeps this small: `dhcpc`, init's units and every Linux program stay as they are, and
it works for any DHCP client. Linux's DHCP frames no longer reach the wire. Its lease is short, so that it asks often, and
when the address changes `netd` takes Linux's link down and up, as a pulled cable would, so that it asks at once.

**What comes free:** a compromised Linux can no longer release or decline the machine's address, or answer ARP falsely for
it, which `NATIVE-SERVICES-NET.md` §5.2 has to accept today. The module that follows Linux's lease, and its rules about
whose word to take, go.

**What it costs in trust:** `netd` then speaks to the LAN's DHCP server, where now it only listens. It parses the same messages
as now. NET.7 is rewritten, and the decision ND-1b ("the Linux side's one DHCP client keeps the machine's one lease")
is replaced by the customer's word above.

### 1.3 The pieces

* **The client is written.** `dhcpc`'s state machines for IPv4 and IPv6 have "no clock and no socket of their own"
  (`dhcp/src/client.rs`, `six.rs`). They use `std` for addresses, durations and a map only. They move into a `no_std` library
  that `dhcpc` and `netd` share, with their tests.
* **A `netd` that is started again has to serve its units again.** Today it serves none until the machine boots
  (F-147's limit). With the address in `netd` that is not to be borne, so it comes first. It takes the lease up again by asking
  for the address it had.
  * *Why it cannot today:* the kernel writes each unit's declaration once, as the first message on the unit's pair, and the first
    `netd` reads it. A second finds none, and rightly takes nobody else's word.
  * *Proposed (B1):* **`devmgr` reads that message, once**, before the first `netd` starts, by the sender the kernel stamps on it, as
    it reads the kernel's word on which ends are partitions' (L.object.413). It gives every `netd` the end together with the
    declaration, on the start channel it makes, whose word on `PART` and `UNIT` `netd` takes already. No kernel change. NET.4
    is reworded: the declaration is the kernel's, read attested by `devmgr` and handed on by it alone.
  * *And the unit has to hear of it.* Its channel stays open across a `netd`'s death, and its `UNIT_HELLO` was the dead one's. So a
    new `netd` first says `AGAIN` to each unit, which answers with a `UNIT_HELLO` and gets a fresh ring (NET.8). The unit's stack
    keeps its connections, as over a pulled cable. That is a change in the apps' repository too; a unit that does not know the
    message stays unserved, as today.
* **`netd` in every image with a network** under `personality=user`, and not only where a service is granted a port.
* **While Linux is away** the machine answers ARP and its services; a ping goes unanswered, and every other port is silent.

### 1.4 Not proposed

**Linux's own TCP/IP stack out of `linuxd`.** Every Linux program ends with `linuxd`, and its connections with it, wherever the
stack runs. It would cost a system call path its speed and save nobody's connection.

## Part 2. Init

### 2.1 What init does, and who needs it without Linux

| Init's work today | Without Linux |
|---|---|
| starting native services, and again when they end | **is not init's**: the partition manager does it, native and certified |
| starting drivers | not init's: `devmgr` |
| starting Linux services: cgroups, sandboxes, users, sockets, terminals, `mount` | there is nothing to start: each of them is a Linux program |
| **starting Linux itself, and again when it ends** | **nobody does it.** The kernel starts it once |
| the log | `lode` runs as a Linux program for now; the native one is designed (`LODE-USER-KERNEL.md`) |

So what is missing natively is one thing above all: **somebody over `linuxd`.** That is the starter of `LINUX-RESTART.md` §3, and it
is what a native init is.

The manager's core was made for this. `ferrix-svc` names no system call, and `INIT.md` §3 says of it: "a native init is a new
event loop, not a new manager". The partition manager cannot be that init: it is certified, has no heap, and is to talk to
neither Linux nor `devmgr`.

### 2.2 Two depths

**A. A native init over Linux.** `/sbin/ninit`, native, starts in `linuxd`'s place, with what the starter was to hold. It runs
`ferrix-svc`'s manager with units of its own, read from the image: `linux.service`, with `Restart=` and a start limit, and
what else is native and not certified, the log among it. Linux keeps today's init as its first program, for Linux's own
services. Each start of Linux starts that anew.

**B. One native init for everything.** The same, and it also reads Linux's units and decides over them. In Linux there is only an agent
that does what it is told: make this cgroup, start this program as this user in this sandbox, say when it ended.

| | A | B |
|---|---|---|
| A dead or hung Linux is started again | yes | yes |
| Native programs depend on Linux | no | no |
| Linux's services after a restart | started anew by Linux's init | started anew by the native one |
| `svc status` while Linux is down | of the native units | of all, the Linux ones shown as down |
| One place for all units | no, two, of one code | yes |
| Work | one event loop over ports | also a protocol for some twenty actions, unit files read from a disk natively, and init's 8,100 lines split |
| A broken Linux | can say only how it ended | answers a protocol the native init has to distrust in every message |
| Points, *estimate* | 8 | 8 and about 35 more |

**Decided: B** (the customer, 2027-01-02: "b, one init"). A was recommended, as the smaller; A is B's first half, so it is
built first and nothing of it is thrown away.

### 2.3 The outline of one init

| Part | What |
|---|---|
| **`ninit`**, native, in `linuxd`'s place | `ferrix-svc`'s manager over ports. It starts `linuxd` in an inner job and starts it again. It holds every unit, Linux's and the native ones that are not certified, and answers `svc` |
| **The agent**, Linux's first program | small. It does as it is told and says what happened: the seventeen or so actions of `ferrix-svc`'s `Action` that touch Linux. It mounts, reaps, makes cgroups and sandboxes, and decides nothing |
| **The partition manager** | unchanged: safety partitions and native services that are measured stay its own. So there are still two supervisors, and one **init** |

**What has to be settled in its own design, before code:**

* **Where the units are read from.** Linux's lie on its disk, and `btrfsd` serves Linux alone. Either the agent reads them and hands
  the bytes over, or the native init gets a grant on the volume. The first is small, and a unit file is then no more
  trusted than Linux is.
* **How far the agent's word goes.** All of it comes from a partition that may be broken. What it says may change what is known of
  Linux's units, and never a native unit, the power, or how often Linux is started.
* **What outlives a restart of Linux.** The state of each unit does; whoever waited for a Linux unit is told that it ended. A unit
  that says it needs Linux ends with it, and every Linux unit says so without being asked.
* **`svc`, socket activation and `Type=native`** keep what they say to users.
* **A safety row's view of it**: `ninit` has a heap and a parser, is not certified, and is QM like `linuxd`.

## 3. Order

| Step | What | Points, *estimate* |
|---|---|---:|
| B1 | a `netd` started again serves its units again | 3 |
| B2 | the DHCP clients as a shared `no_std` library | 3 |
| B3 | `netd` holds the IPv4 lease, answers ARP, and is Linux's DHCP server | 8 |
| B4 | the same for IPv6 | 5 |
| B5 | the row of this document's aim, kept in the gates | 2 |
| B6 | `ninit` over `linuxd`, Linux keeping today's init for its own services meanwhile | 8 |
| B7 | the design of §2.3, reviewed | 3 |
| B8 | one init: the agent, its protocol, every unit in `ninit` | about 35 |
| then | `LINUX-RESTART.md`'s R1, R3 and R4, between B6 and B8: Linux can be started again from B6 on. Its R2, the starter, is B6, and its R0' is B6's trial | |

B1 to B5 need nothing of B6 and are worth having alone: a native service then works on a machine whose Linux never came up.

**No kernel change is known to be needed for B1 to B5.** B6 needs the two rights of `LINUX-RESTART.md` §3.

## 4. What stays Linux's after all this

* **Logging in.** There is no native shell and no native SSH. With Linux down the machine can be reached through its services alone.
* **The screen, sound and input**: their cores are in `linuxd`.
* **Files for native services**: `btrfsd` serves Linux alone today; grants for native services are designed
  (`BTRFSD-GRANTS.md`).

## 5. Questions

* **Q1, answered:** B, one init (2027-01-02).
* **For the review, before code:** NET.7's new words; whether `netd` as a DHCP client changes what may be claimed of a machine that
  has a safety partition; the lease's renewal inside `netd`'s one loop; and whether `ninit` in `linuxd`'s place keeps
  L.object.443 as it stands.
