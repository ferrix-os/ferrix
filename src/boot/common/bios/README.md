# Legacy BIOS prototype for QEMU x86-64

This is a local boot experiment. The guest runs Ferrix directly on QEMU.
The host needs the pinned Rust toolchain, the normal Ferrix build prerequisites,
GNU binutils, GRUB's i386-pc modules and utilities, mtools, xorriso, Python 3,
SeaBIOS and QEMU. The control boot also needs OVMF. Set `GRUB_PC_DIR` if
the modules are outside `/usr/lib/grub/i386-pc`. On Ubuntu, the extra
packages are `grub-pc-bin`, `grub-common`, `mtools` and `xorriso`.

From the repository root in an isolated worktree, use a private Cargo target
directory. If the Ubuntu modules and mtools were unpacked locally, export
`GRUB_PC_DIR="$CARGO_TARGET_DIR/grub/usr/lib/grub/i386-pc"` and prepend
`$CARGO_TARGET_DIR/mtools/usr/bin` to `PATH` after setting the target.
Each invocation rebuilds the normal development image under
`build/x86_64` and extracts its kernel and initramfs. Run the modes
sequentially.

```sh
export CARGO_TARGET_DIR="$HOME/.local/share/ferrix/target-fg-bios-prototype"
bash tools/common/test/bios.sh --linuxless-diagnostic
bash tools/common/test/bios.sh
```

The diagnostic selects `linux_abi=off personality=none fs=none` with
`--no-claim`. It keeps `checks=on` and the kernel's mitigations. The
kernel reports `FERRIX-BOOT-UNCHECKED` because the checks that need Linux
programs are absent from this build. It brings up the core, reports that
there is no registered program launcher, then powers off. This demonstrates
a BIOS kernel handoff only. The kernel has no filesystem, init launcher,
devmgr reader or native process maker. It cannot start a server. The hybrid
GRUB image boots as a read-only virtio disk.

The default mode runs the normal `present` kernel, which includes the Linux
ABI. It requires `FERRIX-BOOT-OK stages 1-12`. On a fresh tree the script
first runs the normal UEFI control boot to create xtask's pattern and btrfs
fixtures. The BIOS image then boots on the emulated AHCI controller, leaving
the three virtio slots to the kernel's block and filesystem checks. The
write test uses a disposable snapshot of a blank btrfs volume. Leave
`-boot strict=on` in place. If SeaBIOS also initializes the test disks,
its queues can outlive firmware and the kernel's DMA audit can fail with
FX-1007. The earlier one-CPU trial also hit the stage 9 allocator check
tracked as [FL-114](../../../../docs/backlog/flakes.md#fl-114).

Both modes test the memory-map parser on the host. The script retains
`ferrix.iso` and `serial.log` in `build/x86_64/bios-linuxless/` or
`build/x86_64/bios/`. Each requires the BIOS entry message, VT-d translation,
its own kernel marker, power-off and QEMU debug-exit status 33.

## Persistent Linux-free console

Use `bash tools/common/test/bios.sh --linuxless-console` to build
`build/x86_64/bios-linuxless-console/ferrix-bios-linuxless-console.qcow2`
and `SHA256SUMS`. This also requires sfdisk, e2fsprogs and qemu-img. The
128 MiB disk has a DOS partition table, an embedded GRUB i386-pc core and
an ext4 boot partition. GRUB reads the partition. Ferrix needs no filesystem.
The builder checks GRUB's embedded block list, reads the kernel back, checks
the QCOW2 and compares its virtual contents with the raw disk.

To see the console locally on a KVM host, run

```sh
qemu-system-x86_64 -machine pc-i440fx-6.1 -accel kvm -cpu host -m 512 -smp 1 \
  -drive file=build/x86_64/bios-linuxless-console/ferrix-bios-linuxless-console.qcow2,if=virtio,format=qcow2,snapshot=on \
  -nic none -vga std -serial stdio
```

Only this menu entry passes the exact word `ferrix.diagnostic`. The bridge
uses fixed arguments for the kernel and requests an optional 32-bit RGB
framebuffer. Unsupported or absent video leaves serial active. The diagnostic
reports `FERRIX-BOOT-UNCHECKED` and then `FERRIX-DIAGNOSTIC-READY`. Watch
the wake count advance every 30 seconds. Stop the VM externally when done.

On i440FX the kernel reads PCI identities through CF8/CFC only after it
can rule out MCFG and identify the expected host bridge. It restores the
selector and never writes configuration data. This inventory does not
publish devices, grant DMA or start drivers. Q35 keeps its usual ECAM path.
Neither Linux-free mode provides networking, cloud-init, SSH or HTTP.

## Handoff and limits

GRUB starts the bridge in 32-bit protected mode. It masks the legacy PIC
before the timer can arrive on vector 8, enables long mode, NX, write
protection and SSE state handling, and calls Rust with the Multiboot2 pointer.
The bridge reads the memory map and copies the ACPI root pointer. It uses
Ferrix's ELF reader, PIE fixups, address randomization, page mapper and
`BootInfo` ABI. The kernel's read-only pages are sealed through the direct
map too. The transient identity map covers just the bridge's text.

The automatic tests use QEMU q35 under TCG with 512 MiB RAM, an Intel
IOMMU and COM1. The diagnostic uses one CPU and the normal checks use four.
The loader requires three successful RDRAND words or three RDSEED words
and refuses entry if both sources fail. It assumes a trusted local GRUB image,
a contiguous RAM bank starting at 1 MiB, and SeaBIOS's reserved ACPI bank
immediately above it within the first GiB. Additional RAM is ignored. There
is no RTC handoff, SMBIOS copy, pstore, arbitrary command line, slot
selection or signature verification in this bridge. It is outside the UEFI
release and certification paths. The 2026-12-13 internal design review
(ledger 12414) is conditional. Local boot tests establish neither DigitalOcean
provisioning compatibility nor suitability for production.

## Linux-free web diagnostic

The BIOS supervisor in `discovery/appliance.rs` is privileged item code.
It selects native initrd images through the K15 first-image loader and
grants the NIC to net and signing authority to signer. No additional
core loader or architecture interface is needed. The BIOS image assumes
trusted boot media, driver and console. Lode is diagnostic only. No
safety function depends on its availability, contents or delivery.

The same supervisor starts from UEFI, with a disk, an application and a counter, on a
machine as Oracle's free tier has it: `docs/ORACLE.md`. None of those is started here.

The receiver runs in a separate child job limited to one task, 32 objects,
16 MiB and 10 ms per 100 ms. Supervisor channel allocation and console
work are separate costs. The supervisor drains at most two 1024-byte
records per 100 ms tick and attempts launch at most three times per
minute. HTTP startup does not wait for logging. See the pinned Ferrgate
`docs/LODE-BIOS.md` for reset and loss semantics. These limits are
configuration values. Resource margins and failure coverage remain
open under the conditional BIOS review.

## Network interrupts for the Linux-free BIOS web image

The ordinary web image tries MSI-X on the admitted i440FX NIC at
00:03.0. If there is no MSI-X capability or the disabled device lacks
the dedicated BAR layout, the same image uses polling. An active MSI
or MSI-X capability, MSI-X structures in the driver aperture or failed
safety checks during BAR probing still reject the NIC.

Use separate results directories to check the default, the same build
with no vectors, and a forced polling control on the original device.

```sh
bash tools/common/test/run-replica.sh /tmp/ferrix-auto
bash tools/common/test/run-replica.sh /tmp/ferrix-absent --no-vectors
bash tools/common/test/run-replica.sh /tmp/ferrix-poll --poll
```

The default replica requires the first MSI-X port wake. Polling cases
require the polling boot message. Each run uses curl with HTTP/2 support to
check two HTTPS responses on one connection, then checks HTTP outcomes
and recovery.
The older --msix variant remains available with its separate image path.
The --linuxless-web-poll build is a diagnostic control.

BAR1 must be a dedicated 4 KiB memory page
with disjoint vector table and pending array. Only BAR4 enters the
driver's apertures. The kernel masks all entries and offers entry zero
to both queues. Its private config path controls the enable bit and
function mask. Interrupt binding precedes queue activation. The driver
acknowledges dequeued interrupts and drains both queues. A 100 ms
deadline covers missed device notifications. With a one-shot channel
registration armed, a watchdog pass still drains both rings but skips
an empty channel read. The registration reserves space for the packet
that signals input or peer closure. Without MSI-X there is no such
registration, so the existing polling fallback is unchanged.
Web replacement keeps the NIC
and uses a new channel notification key. Driver death stops the guest
service and does not trigger a device restart.

On one 1-vCPU, 512 MiB KVM replica, the net task used 0.072% of one
CPU during a 10 s quiet interval with MSI-X and 0.779% with polling.
For 60 loopback health requests spaced by 45 ms, median and p95 round
trips were 0.82 and 11.80 ms with MSI-X, 1.28 and 10.79 ms with polling.
These are short local observations. They do not predict hosted latency,
validate a cloud PCI layout or establish deployment or certification
approval.

## Idle CPU on the private Ferrgate replica

Measured on 2026-12-21 with one x86-64 KVM vCPU and 1 GiB, i440FX,
a VirtIO NIC and an isolated user network. The build started from max
with the Linux ABI, personality and filesystem off, heap memory, fair
scheduling and no claim. The boot line says `profile=none`. This is the
four-service replica (net, web, signer and Lode). It omits the additional
Starling, counter and disk services on the public Oracle guest.

| Network mode | Guest busy before | Guest busy after | Switches/s before | Switches/s after |
|---|---:|---:|---:|---:|
| MSI-X confirmed by first port wake | 1.201% | 0.390% | 641 | 46 |
| No vectors, confirmed polling | 1.651% | 1.089% | 1,159 | 273 |

Two boots per cell, in opposite orders. Sum the scheduler busy and idle
deltas over both intervals, divide busy by their sum. Each interval began
at the first sample after 12 s uptime and ended at least 30 s later. A
temporary probe in Samples::update reported the deltas after the interval.
An HTTPS metrics request and connection close preceded each quiet period,
and a fresh successful HTTPS request followed it. No client polled during
the measurement. The host was shared and load varied. These are guest
measurements, not host CPU or a prediction for the public VM.

The original product files were from c65acf92f. The first fixed pair used
e9985214b and the repeat used 43375517a. The latter factors the same wait
policy into helpers. Both used the same pinned apps with the local ferrix-sys
path dependency resolved offline in both appliance lock files. The later
traceability and compile-time assertion edits do not change runtime logic.

### Seven-service Starling replica

The four-service numbers above describe the earlier paired-read version.
The separate demo build uses the Starling overlay on 85fa76093, the
native lab from apps d7287b8 and Starling b5921315. It adds Starling,
counter and starling-blk. With one KVM CPU, 1 GiB, MSI-X, UEFI and
VirtIO-SCSI, two original boots measured 2.812% and 2.389% busy. Two
boots with the final overlay measured 0.592% and 0.559%. Summing the
deltas gives 2.601% to 0.575% and 1,799 to 70 switches/s. The final
overlay uses the same fixed readback for the disk as for the NIC.

The probe started after 20 s uptime and measured at least 30 s per boot.
The guest reached Starling login, served both HTTP/2 hosts and reported
all seven services without restarts before and after the quiet interval.
The lab uses disposable keys, a fresh database and local logging.
The shared host load varied. This Linux-free demo also reports
`profile=none`. These measurements apply only to the private replica.

### Where it stands

The kernel trusts channel notifications for nonempty subsets of
READABLE and PEER_CLOSED, and thread notifications for TERMINATED alone.
A listed waiter sleeps to its actual deadline. A waiter that could not
be listed still rechecks after 5 ms (F-23). Other waits retain their
previous policy. The checks cover write, peer close, worker exit, a
second join, kill, finite deadline and quiet waits. The old sliced
policy fails the quiet checks. L.object.422 and L.object.423 remain
in the raised object checks until those checks move down with M5.

Web readback saves and restores the PCI selector once per device,
reducing port operations from 48 to 22 with MSI-X and 28 to 16 without
it. Diagnostic inventory still saves and restores on each dword. The
100 ms supervision cadence, PCI checks and missed IRQ recovery remain.
VirtIO configuration events do not cover arbitrary PCI command, BAR
or MSI-X changes. A separate BIOS and VirtIO-blk run timed 301 checks
over 30.05 s, with 46.5 ms in NIC and 33.6 ms in disk verification.
Those elapsed times can include host descheduling.

The no-vector driver still polls with a delay capped at 8 ms to bound
receive latency. DMA transfers buffers in both modes. Only an interrupt
can notify the sleeping driver of an unsolicited receive without polling
on this transport.

Internal design and code reviews are recorded in the 2026-12-21
idle-native ledger entries 12738 through 12742, 12744, 12746 and 12748, conditional on
the evidence and outstanding landing gates. No deployment or certification
claim follows from the replica.
