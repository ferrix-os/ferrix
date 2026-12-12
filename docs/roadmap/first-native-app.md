# The first native web app: private shares  ·  *≈ 67 points, a first guess*

Placed after *Native web apps behind a native web server* without a number of its own, chosen by
the customer on 2026-12-12. Not started. It is the plan that orders that page's work, *Large files
for native services*' storage, and the clock towards one useful app.

**The app.** A share service behind the apps component's web server: its owner writes text and
files, each kept for a chosen time, and anyone with a share's link reads it. Writing needs the
owner's token; reading needs only the link. It is the smallest app that uses what most useful apps
need, storage and time, without the abuse an anonymous upload service invites: nobody but the owner
can put anything on the site.

## What it needs, in order

**1. The cross-app link (about 10 to 13 points).**
[NATIVE-SERVICES-PEERS.md](../microkernel/NATIVE-SERVICES-PEERS.md), reviewed (ledger 12217, OK
IF P1-P9): its requirement ids reserved in a docs-only landing, then the description's `LINK_PEER`,
the manager, the generator and the checker with their controls, and P1's and P4's rows, to the
consultant before it lands.

**2. Storage: `btrfsd` by grant, read-write (NS-7b, 18 points).**
`docs/microkernel/NATIVE-SERVICES.md` §6: the app's unit gets a read-write grant on a directory of a
services volume, which `btrfsd` enforces. The same work serves [Large files for native
services](large-files.md). A share's bytes are user data, not published content, so ledger 12100's
signed route does not apply to them; they are still hostile input to the item's btrfs parser, as
every volume's are (ledger 12196 G1). The grant is read-write, which NS-7b's parked first slice
brings (ledger 11609 E1-E6) under 11563 B1-B4, B3's per-client bounds included, with F-143's state
cited when it lands. The app's size limit and quota are QM code and guard no one else's space, so
the share app's grant is on a volume of its own, and a full volume answering `ENOSPC` through the
item's write path is one of its rows.

**3. Time: read, not trusted (NS-11a, about 3 platform points).** Corrected 2026-12-12: until
NS-11a, `CLOCK_READ` refuses realtime to a native process (`INVALID_ARGS`), and a `max` kernel keeps
none of its own (linuxd keeps one for Linux programs), saying "clock not kept" at boot. NS-11a
(NATIVE-SERVICES.md §8, ledger 12243) moves the wall clock into the core and answers its whole
seconds to `CLOCK_READ` question 1. Under `max` it is then the RTC's time from boot, never
corrected and unsettable at run time. That is enough for "delete after a day" as the app's
own promise, never the platform's: on a machine the RTC may be off by minutes, or by hours where it
keeps local time, and in a virtual machine it is whatever the host gives. A wrong clock fails open
here, keeping a share readable past its expiry when the clock runs behind, so the app keeps on its
volume the latest time it has read and never uses an earlier one, counts a share's age within a boot
by the monotonic clock as well and deletes it at whichever expiry comes first, and says on its write
API that expiry is by the machine's clock. A trusted clock, ND-6 and NS-11's time service, is needed
when something checks certificates or relies on exact times, and stays the customer's decision.

**4. The apps component's side (about 30 points).**
* The native upstream protocol and the web server's side (about 15, its own phase estimate).
* The app's library for the protocol (about 5).
* The share app itself (about 10): a write API that takes the owner's token: at least 128 random
  bits made on the owner's side, its SHA-256 alone in the app's measured configuration, never the
  token, compared in constant time and never logged; anyone who reads the image reads the digest,
  which the token's entropy makes harmless, and changing the token changes the description and so
  PCR 9, a new approval where a key is sealed (TPM-SEALED-KEYS.md §14); a share's id of 128 random
  bits from `RANDOM_FILL`; expiry; a size limit per share and a quota in all; shares served as
  plain text or as downloads, never rendered as HTML, under a strict `Content-Security-Policy`.

**5. A deployment (about 3 points).** A volume of the share app's own made with `mkfs.btrfs` (no
privilege needed) and attached to the machine as a disk that outlives its restarts, the app's grant
on it, the link granted between the two apps, and the shares kept across a reboot.

## Not needed for it

Rust's `std` for native programs (it makes the app easier to write; the app can be `no_std`),
outbound connections, a trusted clock, and large files beyond what one share holds in a unit's
memory (Large files' streaming comes with that page).

## Exit

The owner creates a share with the token and gets its link; a reader without the token fetches it
by the link and cannot create one; a share past its expiry answers `404` and its bytes are gone
from the volume; the shares survive the app's restart and the machine's reboot; the app's
restart leaves the web server serving; under `max` on x86-64, over the post-quantum TLS the web
server already requires.
