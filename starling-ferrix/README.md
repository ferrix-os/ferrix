# Starling 0.2.22 on Ferrix Max

For the separate combined **Linux-ABI-off** guest and Ferrgate image,
see [the native lab](native/README.md). The Max instructions below run
the upstream all-in-one executable and require the Linux ABI.

The Max package runs the upstream all-in-one executable through the Max
Linux ABI. It uses x86-64 KVM, a static musl executable and the Ferrix
development profile at level none. The test guest boots straight into
Starling. It has a disposable data directory, a generated certificate and
a one-time admin password on its console. Keep the console private. This
package is for a dedicated lab guest only. It supplies its own BusyBox.

## Build

Use the Ferrix tree with x86-64 Max support and the Starling 0.2.22
workspace. The older November Ferrix checkout predates x86-64 Max.
The test host used Rust 1.99.1, the x86_64-unknown-linux-musl target, a
musl C compiler, protoc, Ferrix's patched QEMU, OVMF and KVM.
Use absolute paths. Start with an unused app directory in a lab checkout.

```bash
export FX=/path/to/ferrix STARLING_SOURCE=/path/to/starling
export CC_x86_64_unknown_linux_musl=/path/to/musl-gcc
export STARLING_BUSYBOX=/path/to/x86_64/bin/busybox.static
export RUSTUP_TOOLCHAIN=1.99.1 CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0
export CARGO_TARGET_DIR=/path/to/ferrix-target
export STARLING_TARGET=/path/to/starling-target
bash build-max.sh
```

The build stages the app in `$FX/src/user/apps/starling` and creates the
package and image. The generated package stays outside Git. Rebuild it from the pinned source. See [results.txt](results.txt)
for the boot flags and checksums.

## Run and test

```bash
cd "$FX"
cargo xtask run --arch x86_64 --kernel-profile max --memory 2048 \
  --app starling --init-path /bin/starling-init --forward 64739:64738
```

Once the gateway listens, connect Mumble to 127.0.0.1 port 64739 with
TCP mode enabled. Run `python smoke-max.py` from this folder in a separate
terminal. The lab used pymumble 1.6.1, protobuf 3.12.2, opuslib 3.0.1 and
libopus. The test uses credential-free guest accounts and checks both
connections see the same ephemeral certificate. It does not authenticate
the first certificate. Use only with a local disposable guest.

For the optional desktop check set `STARLING_DESKTOP_TEST` to the absolute
path of `desktop-max.sh` and run the test from the existing Starling
clients lab. It expects the extracted Mumble 1.5 desktop under `desktop/`,
Xvfb, xdotool and ImageMagick. It uses a temporary client profile.

## Direct UDP

Stop the TCP test VM first. The optional QEMU wrapper switches the lab
NIC to user networking with TCP and UDP forwards bound to loopback.
This permits outbound guest traffic through NAT. The restricted variant
timed out waiting for an encrypted UDP ping. The wrapper requires the
patched Ferrix QEMU with its user networking backend installed.

```bash
chmod +x ./qemu-system-x86_64
wrapper="$PWD/qemu-system-x86_64"
cd "$FX"
FERRIX_QEMU="$wrapper" cargo xtask run --arch x86_64 --kernel-profile max \
  --memory 2048 --app starling --init-path /bin/starling-init --net
```

In another terminal run `python udp-max.py` from this directory with
`STARLING_SOURCE` pointing to the Starling tree. The test uses protoc to
load MumbleUDP.proto and verifies decoded voice, replay rejection and
legacy to modern interoperability. It uses the same local-only trust
assumption as the TCP test.

## Separate native port

[rooms.patch](rooms.patch) applies to the prior Starling workspace with
`deploy/ferrix` already present. Apply it there using `git apply rooms.patch`.
It adds Lounge below Root, with the same account and access policy. The
five native test boots exercise account creation, restart, desktop clients,
UDP and room separation. This patch belongs to the Linux-ABI-off prototype.
The Max package uses upstream Starling's own channel implementation.
