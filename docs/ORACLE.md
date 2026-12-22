# The Linux-free appliance on an Oracle free-tier VM

What it takes for `discovery/appliance.rs` to start straight from UEFI on Oracle's x86-64
free-tier shape, with one data volume and one application beside the web service. It is the
private overlay that has run there since 2026-12-17, ported: what it learned is kept, its
probes, its lab store and its build-time switches are not.

It extends the appliance the customer kept separate (`docs/microkernel/NATIVE-MAX.md` D8). It
is built where the appliance is: `level=none`, `linux_abi=off`, `personality=none`,
`fs=none`, `checks=on`, and `appliance=on` once that flag lands (`NATIVE-N0-N1.md` §6). It claims nothing, and changes no
profile's image. The customer asked for it on develop on 2026-12-22.

Reviewed before it was written, by the internal consultant (ledger 12767, not an independent
assessment); its conditions are in the text below.

## 1. The machine

i440FX, no MCFG, no IOMMU, one processor, 1 GiB. The NIC is virtio at 00:03.0. The one
virtio-scsi function is at 00:04.0: the boot disk is target 0, the data disk another target.
SeaBIOS is replaced by OVMF, so the loader is `src/boot/common/uefi`, from the ESP.

## 2. Admission

`ferrix.oracle` is asked for beside `ferrix.web` and `ferrix.unisolated`, whose rules stay.
With it, and only with it, `arch::bios::web_requested` takes a boot UEFI began, and then only
where every ACPI table validates and none is an MCFG, a DMAR, an IVRS or a VIOT: a machine
with an IOMMU has devmgr, and this path would bypass it. A table that cannot be read proves
nothing, so it refuses too. `ferrix.panic=reset` is required as well, because nobody is at
the machine. Without the option a UEFI boot is refused as today; with it a BIOS boot is.

The answer is judged once and kept (`ADMITTED`), so PCI discovery and the supervisor cannot
act on two.

`arch::bios::web_disk` admits one disk function, under the same rules as the NIC: i440FX at
00:00.0, class 01/00, virtio device 8, one function, no other virtio-scsi function on the
bus, MSI and MSI-X off and no table in BAR4, BAR4 a 16 KiB memory BAR above 1 GiB that
overlaps neither reserved memory nor the NIC's BARs. Only BAR4 becomes an aperture; the
driver gets no configuration access and no interrupt. Its command word and BARs are read
back on every supervision pass, as the NIC's are, from a record of its own (`DISK`).

Once the function is known to be virtio-scsi its decoding and bus mastering are turned off,
before anything else is judged, so one that is then refused stays off. A slot that holds
something else is not touched. If the image names a volume and the function is refused, or
its driver will not start, the application is not started either: it would run on nothing.

## 3. Trust

With no IOMMU a driver that programs a device reaches all of memory. So the net driver and
the disk driver are both trusted (`ferrix.unisolated` says so on the command line), and
neither the web service nor the application holds a device handle.

That trust is complete, and it is worth saying what it covers. A compromised disk driver can
read the signer's keys and everything else in memory, and write the boot disk. It parses what
the application sends it, so a flaw in that parser is a way from the application to all of
it. A separate job bounds what the driver uses, not what it reaches. A compromised net driver
reaches as much, and it parses what the network sends.

The boot disk is a LUN of the same function as the data disk. Nothing in the kernel stops the
disk driver writing it: that is `ferrix-virtio-scsi`'s to hold, and it builds no write
command before the LUN's capacity and the volume's 512-byte header, a 32-byte id in it,
matched what the image names, nor any outside the volume (its tests,
`another_disk_is_refused_before_anything_is_written`).

## 4. The archive

| Name | What |
|---|---|
| `net`, `web`, `signer`, `fg-lode`, `fg-identity`, `lode-id` | as today |
| `starling-block-v1` | the volume, 72 bytes (`ferrix_virtio_scsi::Volume::parse`): absent, no disk is opened |
| `starling-blk` | the disk driver, `ferrix-scsi`'s `scsi` |
| `starling-counter` | the counter, a small service the web asks: absent, none is started |
| `native-app` | the application: absent, none is started |
| `starling-runtime` | present, the application gets the threaded limits |

The volume's block is the machine owner's: it names their disk, so it is in no repository.
The kernel hands it to the driver unread.

## 5. Services

Each is one process with one bootstrap channel. The three each have a
job of their own, so a limit's kill ends one of them and nothing else.

| Service | Memory | Objects | Tasks | Processor |
|---|---|---|---|---|
| counter | 4 MiB | 32 | 2 | 10 ms in 100 |
| disk driver | 4 MiB | 32 | 2 | 80 ms in 100 |
| application | 4 MiB | 32 | 2 | 10 ms in 100 |
| application, threaded | 256 MiB | 2048 | 96 | 80 ms in 100 |

* The disk driver gets `FX-BLK01`, the device handle and the volume's block. For each client
  the kernel makes a channel and gives it one end and the driver the other, `FX-DB002`; the
  driver serves one client at a time and flushes between two.
* The web gets the application's channel as `FX-CHAT1` and the counter's as `FX-APP01`, over
  its status channel, whichever of them there are. (The overlay sent the application as
  `FX-APP01` where there was no counter.)
* A request the disk does not answer in time: the driver resets the function and exits with
  an error of its own. The kernel then kills what is left of it and turns the function's bus
  mastering off, and off again once the driver has gone, since a call it was in may have
  turned it on, and the pages pinned for DMA are quarantined as `object/pin.rs` does for any
  driver. If bus mastering will not go off, the machine halts: a device that may still write
  memory cannot be left behind a kernel that goes on.
* A driver that ends for any other reason, or a function whose configuration changed, is
  treated the same, and the application is killed: the machine halts only if bus mastering
  does not read back off. Where supervision itself stops, the driver has a second to end
  before the last "off". No second driver is started in this boot:
  what the first had not made durable is unknown. After a restart of the web, an application
  that needs the volume stays away.
* An application or a counter that ends by itself is started again only with the next web.
* The log receiver may send `FX-STAT1` and ten words, its own counts, which the kernel logs at
  most about once a second. On a BIOS boot the message ends the receiver, as before.
* A web that ends takes both, since their channels ended with it. The new one gets new ones
  once both have gone.
* The sample the web gets is today's 272 bytes, and where the archive names any of the three
  it is 424: `FX-SVC01`, then for the application, the counter and the disk driver six words
  each: running, age in ms, processor ns, pages, most pages, restarts.

## 6. A boot that does not come up

The image is replaced over the network, and nobody is at the machine. Under `ferrix.oracle`
the web has 600 s from boot to log a line that begins `TLS-READY ` and says where; past that, or where
supervision stops before it has, the kernel says `FERRIX-WEB-RESETTING` and resets, so that a
boot entry tried once gives way to the one before. A machine that was ready once is never
reset by this.

The line is the web's word. The kernel does not check that anyone can reach it, so a web that
says it and serves nobody stays up. Two more things are not recovered from: a machine that
halts rather than panics, which `web.rs` does where a function's command word will not read
back, and a machine that fails after it was ready and does not panic. Both need the
provider's console.

A boot that is refused (§2) starts nothing and ends as `ferrix.onexit` says, which is a power
off by default. So the command line carries `ferrix.onexit=reset` too: then a refused boot
also gives way to the entry before it. The kernel does not require the word, since a boot
refused for lacking it would be the one that powers off.

## 7. Left out of the overlay

* Its cache of the application's image, shared between restarts, which saved about 50 MiB.
  Each start loads the archive's file again, as every other service's does.
* Its shared-memory account store, which the disk replaced, its timing probes and its debug
  lines.

## 8. Owed

* `tools/common/test/bios.sh`'s own web rows were not run for this change: they need the
  Ferrgate app. A BIOS boot from a GRUB image with stand-in services was, with `ferrix.oracle`
  and without.
* After a BAR was rewritten, the function's memory decoding stays on at the new address.
* No test shows that a service which ignores its closed channel is killed for a new web: the
  stand-ins end by themselves.
