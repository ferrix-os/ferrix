# Evidence for live.ferrix-os.org · eee77174

On 13 December 2026 the operator deployed the BIOS image identified below to the 1 vCPU, 512 MiB Ferrix experiment. This is a signed statement by the local builder. No hardware evidence ties that image to the running Droplet. The boot excerpt comes from a local KVM test of the same QCOW2.

The image runs the native net, web and signer programs. The Linux ABI is disabled, the kernel uses heap memory and the NIC driver can DMA into all guest memory. The profile carries no certification claim. The signer receives the certificate key in RAM after a console fingerprint check. A reboot needs another handoff. HTTP/3 is experimental, including incomplete packet loss recovery. HTTP/1.1 over TLS announces HTTP/3 with Alt-Svc.

## Verify the signed package

Use Python 3.11+ and OpenSSL 3. Obtain the expected SHA-256 of the publisher's PEM from the operator over a separate trusted channel. Review the verifier before running it. It checks signatures and the signed file digests. The bundled public key alone cannot establish publisher identity.

```sh
E=docs/evidence/live-eee77174
python3 tools/common/release/assurance/evidence.py "$E" verify --pin "$TRUSTED_PEM_SHA256"
# Operators with a private copy can additionally pass --image /path/to/copy.qcow2
```

The expected compressed disk SHA-256 is `eee771747fb435f9153a60662968834c01ec9683b268842ae6f509a9c3e3458b`. The [in-toto statement](provenance.json) uses the [SLSA provenance predicate](https://slsa.dev/spec/v1.2/provenance). The build was local. No SLSA build level is claimed.

## Rebuild and compare components

Run from the root of this evidence branch with the Ferrix build prerequisites, GRUB i386-pc modules, grub-mkimage, grub-fstest, binutils, cpio, mtools, dosfstools, e2fsprogs, sfdisk and qemu-img. See the [tool versions and base revisions](manifest.json). Use isolated networking in a test VM. The IP settings reproduce the deployed boot and must never be attached to a public or bridged NIC.

```sh
set -eu
E="$PWD/docs/evidence/live-eee77174"
git worktree add --detach ../replica 567cacaf04911f96b5a8e4ce0f2d7bf16ff13318
cd ../replica
cargo xtask components
git apply "$E/ferrix.patch"
git -C src/user/apps apply "$E/apps.patch"
git -C docs/website apply "$E/website.patch"
export CARGO_TARGET_DIR="$PWD/target"
export FERRGATE_SITE="$PWD/build/replica-pages"
export FERRGATE_CIDR=142.93.111.12/20 FERRGATE_GATEWAY=142.93.96.1
export FERRGATE_ACME_ACCOUNT="$E/account.txt" FERRGATE_CHAIN="$E/fullchain.pem"
export FERRGATE_SPKI="$E/spki.der"
umask 077
export FERRGATE_METRICS_KEY="$(mktemp)"
openssl rand -out "$FERRGATE_METRICS_KEY" 32
sh docs/website/build.sh "$FERRGATE_SITE"
bash tools/common/test/bios.sh --linuxless-web
cd build/x86_64/bios-linuxless-web
sha256sum KERNEL.ELF native/net native/signer native/web INITRD.IMG *.qcow2
```

Compare the kernel with manifest.json and individual native programs with services.json. Independent bit-for-bit reproducibility is still open. The public rebuild generates its own telemetry key, so web, initrd and image hashes will differ. Filesystem identifiers, timestamps and build paths can also vary. Never share a private disk, account key or TLS key. The public certificate, SPKI and ACME account thumbprint are public inputs. The replica cannot use the live TLS identity without the operator's key.

## Boot evidence

The [RATS](https://www.rfc-editor.org/rfc/rfc9334.html) verifier prototype is a separate experiment. Run `bash tools/common/release/assurance/qtest.sh` with tpm2-tools and swtpm. It generates an independent test policy, binds a fresh nonce and manifest digest to a signed quote of SHA-256 PCRs 4, 7 and 9, rejects replay and changed measurements, and discards the simulator.

A verifier must first verify the signed manifest and independently enroll an attestation key and trusted reference PCRs. Its private policy file contains `manifest_sha256`, `ak_sha256` (the hash of the enrolled public PEM) and `sha256` mapping "4", "7" and "9" to expected hex PCRs. Never accept these values from the claimant. Use `quote.py MANIFEST PRIVATE_STATE challenge` and pass its 32-byte hexadecimal output as TPM qualifying data. On the same verifier within 90 seconds run `quote.py MANIFEST PRIVATE_STATE verify --policy POLICY --ak AK.pem --quote quote.bin --signature signature`. Challenge state is single use. Hardware enrollment, an authenticated event log, platform-specific reference values, runtime endpoint binding and a live TPM quote on the BIOS host remain outstanding.
