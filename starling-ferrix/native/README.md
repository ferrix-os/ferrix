# Starling and Ferrgate without the Linux ABI

The [Oracle deployment](CUTOVER.md) uses `demo.ferrix-os.org` and
`container.demo.ferrix-os.org`. Both sites are public. The [Starling relay](oracle-edge.py) also serves TCP
and UDP 64738. Live Doc and the unlock interface remain on loopback.
See the [sealed image study](CACHE-STUDY.md) and [demand paging results](DEMAND-STUDY.md).

These optional build overlays run in a prepared lab tree. They leave the
default Ferrix image and upstream Starling checkout unchanged. Source inputs,
certificates, local secrets and generated guest images must be supplied or
built separately. The Oracle scripts record successive one-time migrations
on one host. They assume the corresponding previous disk and pinned hashes.
Do not run them as a generic installer.

The [initial private Oracle deployment](ORACLE.md) ran the [full server](#full-server-status).
Its [KVM and software emulation results](park-verified.txt) and
[service exit controls](exit-verified.txt) are separate from the earlier demo.

## Historical guest-only build

The private x86-64 lab image `cohost.qcow2` boots the same
BIOS kernel and network driver as the DigitalOcean web build. The boot
record says `profile=none`, `personality=none`, `fs=none`, `linux_abi=off`.
This is a development appliance. The named Max profile uses a different
kernel configuration. The native executable `starling.elf` requires the
Ferrix bootstrap channels and cannot launch as a desktop process.

### What ran in the guest-only build

* The native service uses Starling's protocol codecs, voice router, crypto,
  permissions constants and text filter. Up to eight guests can use Root
  and Lounge, send messages, and speak over TLS or encrypted UDP.
* Ferrgate owns the network interface and terminates Mumble TLS separately
  from HTTP. Listener IDs distinguish HTTP/3 datagrams from Mumble audio.
  The new build feature `native-starling` opts into TCP and UDP port 64738.
* The counter and voice service share one isolated application process with
  separate channels. A process failure can affect both. A dedicated storage
  device is unnecessary. Registration, SuperUser login and ACL updates are
  denied. Sessions disappear on reboot. This is unsuitable for public use.

### Verify or rebuild the earlier demo

[Test output](verified.txt) includes checksums for the stored binaries. A
second build from the two patches passed the same functional checks in a
fresh directory. Each build generates a temporary lab certificate and
metrics key. The image alone cannot complete TLS activation. Use the
rebuild procedure to generate a matching lab identity.

On the existing Nazuna lab host, from the directory containing this file,
with Linux line endings and the prepared source and client fixtures present,
run the following commands.

```bash
export DO="$HOME/.local/share/ferrix/http2-7rGEDstA/do-h2-20261215"
export BASE=/tmp/starling-fx-b5921315
export GRUB_PC_DIR=/tmp/ferrix-native-6293/grub/usr/lib/grub/i386-pc
export TMPDIR=/dev/shm
bash rebuild.sh
```

The run needs the prepared Ferrgate HTTP/2 source tree, kernel, net driver,
log forwarder and site in `$DO`, the Starling baseline and Mumble clients
in `$BASE`, Rust 1.99.1 with the offline dependencies, and the lab's
QEMU/KVM, GRUB, OpenSSL, Python, protoc and Xvfb tools. The fixtures in
`/tmp` and `/dev/shm` are volatile. The rebuild copies the existing
activation utility into a fresh private directory and uses only its local
mode with new keys. It does not update the live Droplet.

The test binds the host side of each forward to 127.0.0.1. It starts
one VM with 512 MiB and one CPU, checks the guest policy, moves users
between rooms, verifies voice isolation and replay rejection, and checks
desktop Mumble replies. It exercises both web hosts over HTTP/2 and
fetches the health page over HTTP/3. QEMU exits after testing. No live
log relay, production credentials or public access are required.

## Native database and TLS experiments

These are private, separate KVM images. Neither runs the full service set.
The [volume suite](volume-build.sh) copies the PAL lab checkout to a new
directory, builds a kernel and separate polling virtio-blk driver, and
tests the Starling storage module, IDs and migrations from the baseline.
The [results](volume-verified.txt) include an independent recovery using
the host SQLite library on copies of the three databases and their logs.
The guest test interrupts a running process after commit. Power-loss
durability and torn writes remain unverified.

The private lab needs the existing Starling lab in `BASE`, its PAL-enabled
Ferrix source in `FX`, the SQLx 0.9.0 registry cache and the fixtures
used by the PAL lab. [The PAL source snapshot](pal-sources/) preserves the adapter and the
previous runtime patch. It excludes credentials and build products.
Run in this directory on the lab host.

```bash
bash volume-build.sh
```

The script prints the fresh workspace. Set `W` to that path and use the
following commands in the same shell for the [TLS probe](native-tls.rs).
This creates short-lived test keys and embeds a test identity in the
private probe. Never distribute this image.

```bash
export SRC="$FX" L="$W/volume"
export FX="$L/fx" TMPDIR="$L/tmp" RUSTUP_TOOLCHAIN=1.99.1 CARGO_NET_OFFLINE=true
cp native-roots.sh native-tls.sh native-tls.rs "$W/"
bash "$W/native-tls.sh"
```

The [TLS run](tls-verified.txt) reached stage 91 after a ring-backed
TLS 1.3 handshake, encrypted payload check, hostname mismatch and
untrusted issuer tests. The test uses in-memory TLS records. The PAL
registers Ferrix kernel randomness with getrandom. The verifier uses
the WebPKI root bundle on this target. The test exercises ring only.
AWS-LC still needs link and runtime validation.

The disk design has a conditional internal review for the lab. Its kernel
changes have no implementation approval or landing. The disposable fixture
requires PCI 00:06.0, a 128 MiB boot area and a provisioned 512 MiB second
partition. The test rejects an ambiguous disk, malformed bounds, missing
partition or missing marker. The current single-process VFS permits 96
files of at most 5,591,040 bytes each, including journals and WAL files.
The guest has 512 MiB and one CPU. The native process still has a separate
64 MiB limit and 12 tasks. Both limits need full-server testing.

## Building from the original Starling source

The full build uses [a separate Cargo workspace](native-check.sh).
The [source check](verify-source.py) compares 461 files under `crates/`,
`Cargo.toml` and `Cargo.lock` with Git commit
`b5921315cd9074191176eb50579fd368534adcb1`. The workspace gets its own
lockfile and generated launcher with the original main function.
The [four added lines](starling-port.patch) in the generated source copy
list the available transports and use in-process endpoints on platforms
without Unix sockets or Windows pipes. No changes are written to the
upstream checkout. The larger `starling-native.patch` belongs exclusively
to the earlier guest demo.

The [network lab](network-lab.sh) builds the Rust standard library, Mio,
Socket2 and Tokio adapters from private copies. In addition to the volume
suite prerequisites, use the lab's PAL kernel and current, matching lab
certificate and web binary. Run the following in this directory with
`BASE` and `FX` set as above. Set `STARLING_GIT` to a local repository
containing the pinned commit.

```bash
bash network-lab.sh
export W=/dev/shm/starling-network.REPLACE_WITH_PRINTED_SUFFIX
bash native-check.sh
bash check-services.sh
```

The [VM tests](network-verified.txt) use one CPU and 512 MiB. They
exercise selector wakeups, TCP backpressure and half-close, UDP timeouts
and traffic from the host through the lab's TLS proxy. Current limitations
in the original network probe include a single forwarded port, no outbound Internet connection or DNS,
and no source port in the original TCP accept message. The process adapter
propagates the standard library's unsupported error when asked to launch
an external browser. These tests do not establish production readiness.

## Full server status

The native target builds the upstream Starling 0.2.22 server and invokes
`starling --all-in-one`. The [source check](verify-source.py) compares the
pinned Git tree with the input and verifies the generated entry point.
The [generated delta](starling-port.patch) adds four lines selecting in-process
endpoints on targets without Unix sockets or Windows pipes. One changed
conditional selects the existing slash-based Live Doc data path on Ferrix. Changes to the Rust
standard library and dependency ports live outside the Starling checkout.

The [private lab script](server-lab.sh) uses the DO, BASE and GRUB_PC_DIR
fixtures described above, a populated offline Cargo registry, Rust 1.99.1,
KVM, the pinned Git object in `$HOME/wt-starling-plane`, a C compiler and
host SQLite development headers. Run `bash server-lab.sh` from the directory
containing these files. Only the Python UDP test client comes from the
earlier demo patch. QEMU forwards ports exclusively on host loopback.
Never publish the test images or their credentials.

The [catalog tests](catalog-test.sh) exercise the filesystem adapter with
host SQLite, including recovery from an uncommitted transaction. The
[boot test](server-boot.sh) also checks file replacement and recovery
across two boots using the Ferrix block driver. Ordinary files share a
single catalog limited by the SQLite extent (about 5 MiB). Each service
database has its own extent. The process sees a single-application PID
namespace and a fixed root working directory. Links and external process
launch are unsupported.

## Private cohost validation, 2026-12-16

[Two consecutive boots](release-verified.txt) ran the full server with
the two web sites in one 512 MiB VM. The web counter runs in its own job.
The [relay](server-relay.py) forwards opaque TLS to the server and admits
peers after a private Mumble login reaches ServerSync. It binds the test
ports to host loopback through QEMU user networking. The VM's first network
adapter uses the standard SLIRP forwarding mode to return UDP replies.

The [combined test](server-combined.py) pins the certificate obtained from
the disposable lab disk. It tests HTTP/2 on both sites, HTTP/3 health, UDP
discovery, Mumble login, channel and direct messages, authenticated Opus,
replay rejection, guest and administrator ACLs, kicking a guest and the two
bundled plugins' connection callbacks. It verifies the original certificate
and temporary administrator login after a cold restart. The [test setup](seed-test.py) boots a separate provisioning image,
compacts the administrator database and keeps the transient password on
the lab host. [Provisioning](provision.py) puts only the database on the
fresh disk. The [release entry](release-entry.rs) checks the account
before starting the server. The external test supplies the password over
stdin. [Failure tests](server-faults.py) check an invalid disk marker,
incorrect extent, duplicate disk, read-only media and missing account
database. They verify unchanged disk hashes and continued web service.
The private image and storage are unsuitable for public use.

The [link wrapper](plugin-link.py) scopes two ABI symbols per plugin in
temporary copies of the Rust archives. [Discovery](bundled.rs) registers
only those statically linked exports. A [separate protocol test](plugin-actions.txt) queries the registry, obtains a Live Doc invitation using a temporary client certificate and opens a Friends self-notepad room. [Two boots with WebSocket support](wss-verified.txt) use a dedicated TLS
listener on TCP 64740 for Live Doc. The [wire test](server-livedoc.py)
checks an invalid JWT, a Yjs text update on a second connection and a
snapshot on a third connection for the same identity. The URL uses the
lab certificate name and the test dials loopback. This does not establish
external reachability or multi-user permissions. A [registration run](account-verified.txt)
checks that a separate member certificate recovers the same account
after a cold boot.

Arbitrary native library loading,
WebAssembly runtime execution, other plugin workflows and external
services have not been verified. The [kernel adapter](split-kernel.py)
is for the private PCI topology. The internal review covers the private test topology only. Further disk durability, DMA and channel isolation evidence is required before a general release.
