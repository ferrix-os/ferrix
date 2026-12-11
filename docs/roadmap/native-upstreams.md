# Native web apps behind a native web server  ·  *≈ 38 points, a first guess; the cross-app link's design first*

Placed after *Large files for native services* without a number of its own,
chosen by the customer on 2026-12-12 over proxying to HTTP servers on the
network. Not started.

The apps component's web server reaches dynamic content today only as an HTTP
reverse proxy, and not yet over the real network. The customer chose the
native route instead: the application is a native Ferrix program on the same
machine, reached over a channel the description creates, with requests
crossing as messages on rings. No TCP, no ports and no cleartext on a wire;
the link exists only because the description says so, and the kernel attests
which job is at its other end. The web server's own design names this as its
native upstreams, outlined and not yet designed.

## The work

**The platform: a link between two apps' services, by grant (about 10 to 13
points).** Today a manifest cannot ask for a link to another app's unit, and the
generator, the checker and the partition manager each refuse one
(`docs/microkernel/NATIVE-SERVICES.md` §3.2 and §4.4). Native upstreams need
exactly that link, so the rule changes, narrowly: an app's manifest offers a
named endpoint on one of its units, another app's manifest asks for that name,
and the image grants the pair (§4.2's granting, the policy's caps of §4.3). The
manifest's tables, the generator, `check-partitions.py` with a refusal and a
FIRED control for each case it still refuses (an ungranted pair, a name offered
twice, an offer or a request by a row that is not a `SERVICE` row, a link to a
safety partition, `devmgr` or `linuxd`), the manager handing both ends at each
start and keeping them across a restart, and a row. It relaxes a reviewed rule
(ledger 11563) and changes the description's format (`ferrix-partition-desc`, an
item crate, to a new version), `first_rows.rs`, the manager and
`check-partitions.py`, the qualified tool, so its design goes to the
consultant's review before any code. That design states what the link's ends
carry (a channel alone, no `DUPLICATE`, and no handle across it unless the
design argues one); that each end is handed only on the manager's attested start
channel and every message is attested by K6 as its unit's job's; that only
`SERVICE` rows may offer or ask, never a platform row; each link's bounds, so
that one app cannot exhaust another's memory or stall it, and the policy's cap
on cross-app links; what a restarted end receives of messages its predecessor
left; and, since requests carry users' plaintext, that the native upstreams the
web server may send to are fixed by the measured description, a live signed plan
choosing only among granted links (ledger 12100 B1), with the pair granted in
the grants file for an image that carries a claim (ND-3).

**The protocol and the web server's side, in the apps component (about 15
points, the web server's own phase estimate).** Requests and their bodies, and
WebSocket streams, as messages on the link's rings; a native upstream as a
service kind in the web server's configuration, named by the granted endpoint
instead of an address; the same limits, timeouts and header rules as an HTTP
upstream.

**A library for writing the app (about 5 points).** The receiving half of that
protocol as a crate a native app links: a request in, a response out, streaming
both ways, so an app author writes handlers rather than ring code.

**A first native web app and its row (about 5 points).** A small dynamic page
served end to end through the link under `max`, with its gate.

**With Rust's `std` for native programs.** Without it, each such app is
`no_std` Rust against the native ABI, with its own allocator and few usable
crates. The two are independent and either may come first; the library's
interface is kept such that it moves to `std` unchanged.

**Exit:** a native web app, in an app of its own, answers requests the web
server sends it over a granted link, under `max` on x86-64; an app given no
grant cannot reach it, and a manifest asking for an ungranted link is refused
by the generator and the checker apart, each with a control; and the app
restarts without the web server's restart.
