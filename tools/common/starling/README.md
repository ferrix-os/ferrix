# Native Starling lab image

Run `bash tools/common/starling/build.sh /absolute/path/to/new-directory` from a Linux Ferrix checkout. Use Rust 1.99.1 with x86_64-unknown-none, the normal offline Ferrix Cargo dependencies, git, Python 3.11+, protoc, cpio, OpenSSL, GRUB i386-pc and the Ferrix BIOS image tools. Set GRUB_PC_DIR if required. The build downloads pinned source revisions. It applies both patches inside the private output directory. Regular Ferrix images are unchanged.

Start with the command printed by the builder on a Linux KVM host. Use Mumble on 127.0.0.1 port 64738. Check the printed fingerprint before connecting. First launch creates a local SuperUser password in starling/deploy/ferrix/private/admin.token and an accounts-v2.bin volume. Keep both private. Stop the VM before copying the volume. Rebuild before the 30-day lab certificate expires.

This is a single-room port of Fancy-Mumble/starling b5921315cd9074191176eb50579fd368534adcb1 with a native service loop, direct encrypted UDP, account storage and basic ACLs. The optional pal directory contains separate experimental std and Tokio probes. Full upstream --all-in-one is unfinished.

Use only on a trusted lab host. This unchecked Linux-ABI-free BIOS build uses trusted DMA, a disposable TLS key embedded in the signer and a QEMU ivshmem account device. Never publish the disk, use production credentials or expose this fixture publicly. The host forwards TCP and UDP on loopback and permits outbound traffic.

For integration tests run bash deploy/ferrix/setup.sh from the generated Starling checkout on a compatible Linux test machine, then run python3 deploy/ferrix/clients.py with the absolute path to the disk, without STARLING_MANUAL. The four boots use a temporary account volume.
