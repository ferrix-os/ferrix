# Oracle web cutover, 2026-12-16

[Dashboard](https://demo.ferrix-os.org/) and [counter](https://container.demo.ferrix-os.org/)
are public on 92.6.24.78. Both authoritative nameservers returned the
Oracle IPv4 address with no AAAA records. The old DigitalOcean sites and
rollback image remain intact. Billing continues there until retirement.

## Public gateway

The Oracle host runs [ferrix-edge.service](ferrix-edge.service) with
[Caddy 2.11.9](Caddyfile). Its official Linux amd64 release archive had
SHA256 5b8cb7faf8726a2028ad96a66e54e6e81e8f361bc6175e5d22bbd997cc5177fb.
Oracle ingress and the host firewall allow TCP 80/443 and UDP 443.
Caddy redirects HTTP, terminates public TLS, provides HTTP/2 and HTTP/3
and connects to Ferrgate via HTTPS on 127.0.0.1:39454 with a dedicated
trust file. The dashboard HTML comes from the guest. The gateway updates
the location and counter hostname. Browser protocol and round trip times
describe the public connection to Caddy. Guest request counters and
handshake statistics describe the internal connection. The [Starling service](starling-edge.service)
forwards public TCP and UDP 64738 to the private guest. Live Doc and the
unlock interface remain private.

Both hostnames passed external HTTPS validation and HTTP redirects.
Brave displayed live HTTP/3 samples. The gateway obtained Let's Encrypt
certificates for both names expiring 2027-03-16 and received renewal
windows. Keep /var/lib/ferrix-edge private and persistent. The service
starts automatically. Future renewal has not yet been observed.
The private guest certificate expires 2027-12-16. Its chain is compiled
into the Ferrgate BIOS build. Replace that identity and gateway trust
before expiry. Native fg-acme remains a Ferrgate design item.

## Guest instrumentation and rollback

[Service samples](service-metrics-verified.txt) cover private KVM boots,
the status frame, exits and reattachment.
The live guest now uses `demand-v1.raw` and a read-only paging file on the
existing host filesystem. See the [deployment record](DEMAND-STUDY.md).
The earlier `cache-v2.raw` remains available for rollback. Stop new writes
and preserve the current data partition before reverting. Older snapshots
do not contain data written since their respective cutovers.
