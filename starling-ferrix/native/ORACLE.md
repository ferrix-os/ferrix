# Private Oracle server, 2026-12-16

See [the current deployment](CUTOVER.md) for the public web gateway,
updated service telemetry and active disk. The following records the
initial private installation before web publication.

The existing Oracle Always Free instance runs two separate KVM guests.
The original ferrix-demo remains active with its original disk, ports and
certificate. The new ferrix-starling.service runs Starling 0.2.22, Ferrgate,
the counter and both sites in one Ferrix guest. The Oracle Linux host runs
QEMU and the private TLS unlock helper. Starling runs inside Ferrix with
linux_abi=off. This uses the appliance profile (profile=none), not the
named Max preset. DigitalOcean and DNS are unchanged.

## Access

All endpoints are on the Oracle host's IPv4 loopback interface. The
systemd unit restricts IP traffic to localhost in both directions. The
guest uses QEMU user networking with UDP replies enabled. Do not remove
the service IP policy. Host TCP 39089 forwards HTTP. TCP and UDP 39454
forward HTTPS and QUIC. TCP and UDP 64738 carry Mumble, and TCP 64740
carries Live Doc. Ordinary SSH local forwarding carries TCP only.

Run the private chat and administrator check in Windows PowerShell 7
from this directory with `./oracle-login.ps1`. It opens a temporary
SSH tunnel, verifies the server against the public certificate and reads
the password through Windows DPAPI. The operator directory is
`$HOME/.ssh/ferrix-starling-oci-v1`. Keep SuperUser.dpapi and userdata.db
private. Only the salted verifier database was provisioned on the host.
The TLS certificate for the web sites is a separate private test identity.

## Verification

* The [lab evidence](park-verified.txt) covers two KVM boots and one
  software-emulated boot. The [negative controls](exit-verified.txt)
  include disk rejection and individual service exits on one NIC.
* The Oracle base image SHA256 was
  `4c12420a211e0250e0b36317f1f1913488f31e95b0a575060d9df35e3abaddb3`.
  [Packaging](oracle-pack.sh) compares kernel, server, counter, net and
  disk driver bytes with the tested build. The target uses a separate web
  certificate and replaces one metrics placeholder before provisioning.
  [Staging](oracle-stage.py) accepts only this image and certificate.
* Oracle uses pc-i440fx-rhel7.6.0 with split interrupt handling, one
  vCPU, 512 MiB, NIC 03.0 and disk 06.0. The repeated boot measured
  1998.914 MHz against KVM's 1996.250 MHz. The first boot of the new
  guest reached login between 111 and 130 seconds. The second started
  at 17:37:30 UTC and passed readiness at 17:38:50 UTC.
* On both Oracle boots [health checks](oracle-check.py) verified the
  HTTP/2 counter nonce and second host, UDP discovery and the Mumble
  certificate against the guest catalog. The [Windows clients](oracle-login.py)
  exchanged a private message and verified administrator versus guest
  permissions. [Voice clients](oracle-voice.py) checked authenticated
  pings, Opus silence in both directions and duplicate rejection. The lab
  separately decoded a tone and exercised both plugins and HTTP/3.
* At 89 seconds on boot two the Ferrix allocator reported 76,764 KiB used
  out of 465,520 KiB managed. QEMU RSS was 181,288 KiB. These figures
  overlap and measure different layers. The unit limits memory to 260 MiB
  and swap to 64 MiB. No cgroup OOM or automatic restart was observed.

## Operations and limits

The new unit uses /var/lib/ferrix-starling/test.raw. It survives guest
restarts. Treat it as test data only. Do not reprovision a used disk.
There is no established power-loss durability guarantee. The lab PCI
layout trusts device DMA. The static plugin set, bounded SQLite extents
and private networking constrain use. Arbitrary plugin loading, external
services and heavy concurrency have not been qualified.

For rollback, an operator can stop and disable only ferrix-starling.service.
This disconnects the test users and leaves both disks and the original
ferrix-demo.service in place. The original guest is independent of the new
one. The new service uses the original demo's Python environment for
unlocking. Preserve that environment. Automatic DNF metadata refresh on
the host remains disabled following the memory incident. Manual updates
remain available.
