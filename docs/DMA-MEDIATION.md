# Mediated DMA: devices on a machine without an IOMMU

2026-12-22. Branch `feature/dma-mediation`, from `develop` 005433d59. Status: §11, where the kernel
holds the queues of disks and network cards under QEMU on x86-64, is built only when asked for and off in
every profile.
§3 to §10 are the way before it, a mediator process, which was built, measured and taken out again; they
are kept for what was learned. The requirements are in `docs/sysml/27-held-requirements.sysml`. It extends
`docs/DMA-GATE.md` and changes none of its decisions; §9 lists what the customer decides.

## 0. The problem

Without an IOMMU a device reaches all of memory, so whoever can write the addresses it uses
owns the machine. Today there are two answers: devmgr refuses the device, or the boot carries
`ferrix.unisolated` and every driver is trusted with everything (V-03, AoU-8). The second is
what ARMv7-A, the STM32MP157 DK1, the Pixel 7's crosvm and the Oracle appliance
(`docs/ORACLE.md` §3) run with.

This design adds a third: **take the addresses away from the driver.** A small trusted process,
the *mediator*, alone holds the device. The driver asks it for transfers in terms of memory the
driver itself holds, and never sees or writes a physical address.

## 1. What it gives, and what it does not

| Threat | IOMMU | Mediated | `ferrix.unisolated` |
|---|---|---|---|
| A compromised or faulty driver aims the device at other memory | stopped by hardware | stopped by the mediator | not stopped |
| A driver forges another device's interrupt with a DMA write | stopped by remapping | stopped: no request can name that address | not stopped |
| A late write after a driver died | stopped, plus quarantine | reset and quarantine (§5) | quarantine only |
| A flaw in the mediator | does not apply | **all of memory** | does not apply |
| A malicious or faulty device, or its firmware | stopped | **not stopped** | not stopped |
| A device plugged in from outside | stopped | **not stopped**, so refused (§3) | not stopped |

So this is protection from **drivers**, not from **devices**. No software can do the latter:
the device's writes do not pass through the processor. It must never be reported, counted or
claimed as translation.

In a virtual machine the last gap matters less. The device is the hypervisor, which can read the
guest's memory anyway, so there mediation gives nearly what a virtual IOMMU would. On real
hardware the device joins the trusted base, and an assumption of use has to say so.

## 2. Which answer a machine gets

In this order; the first that applies:

1. **A real or virtual IOMMU**: as today. A virtual machine we configure ourselves gets a virtual
   one, not this.
2. **A partial hardware filter**: an SoC firewall (Arm TZASC, ST RISAF) or RISC-V IOPMP that can
   hold a master to a fixed window of memory. All its buffers then live in that window. This also
   holds a faulty device, so it is better than mediation, but it is per-SoC work and nothing in
   the tree drives one. Whether the DK1's can be used for this has not been checked.
3. **No DMA**: the device is driven by programmed I/O and never masters the bus. Slow, but it
   suits a serial port or an SD card. The kernel must be able to show that mastering is off;
   then the node answers `NO_DMA`.
4. **Mediated DMA**: only for a device kind that has a mediator.
5. **Refused.** This is the default for everything else.

`ferrix.unisolated` stays what it is, a development option.

**It is all or nothing.** One driver trusted with a DMA device undoes the mediation of all the
others. So in a build that allows mediation `ferrix.unisolated` admits nothing: a device without a mediator
is refused as if the word were not there.

## 3. Admission

**The kernel answers a fact, not a policy.** `device_isolation` gains one bit, `IOMMU_ABSENT`:
the machine was *shown* to have no IOMMU for this device. It does not say the device is
mediated, because the kernel cannot know what a process in ring 3 does.

* On ACPI: every table validates and none is a DMAR, IVRS, IORT with an SMMU, RIMT or VIOT. This is the
  rule `ferrix.oracle` already applies on x86-64, widened.
* On a device tree, a missing node proves little. The board's build entry says it instead.
* An IOMMU that is present but broken, disabled by an option (`ferrix.vtd=off`) or not driven yet
  is **not** absent. The device is refused. There is no silent downgrade.

**devmgr decides**, in the one place it does today, `admission::admit`, which gains an answer:

| `device_isolation` | Mediation allowed by the build | A mediator for this kind | Answer |
|---|---|---|---|
| as required today | any | any | `Start` |
| `IOMMU_ABSENT` | yes | yes | `Mediate` |
| `IOMMU_ABSENT` | otherwise | | `Refused` |
| anything else, or unreadable | any | any | `Refused` / `Unread` |

`Mediate` carries a token of its own type, which only the launch of a mediator takes. The launch
of an ordinary driver with a device handle does not accept it, so the compiler refuses the
mistake. Each mediated device is announced and audited on every boot, as an unisolated one is.

"Allowed by the build" is a new build flag, off in every profile until the customer says
otherwise. A boot option cannot turn it on.

Bus mastering is off for every function nobody took (`silence_found_masters`). Hot-plugged
devices and devices on external ports are refused under mediation. On an SoC, where there may be no
bus-master switch, a device firmware left running must be held in reset or the boot refused.

## 4. The mediator

```
 driver (untrusted)             mediator (trusted, ring 3)        device
 protocol, retries, policy      device handle, registers
 holds no device handle   --->  real rings, descriptors     --->
 its own buffers (VMOs)         pins, physical addresses
        ^------------- payload, written by the device directly ---+
```

One process per device. It is built from what exists: it pins through the same call drivers use,
and the kernel gains no new call. The driver gets a channel, a request ring in shared memory and
its buffers, and **no device handle**, so it can neither pin, map a register, write
configuration space nor ask for an interrupt.

**A request** names a registered buffer by slot, an offset, a length and a direction, plus the
few device fields its kind needs (for a disk: read, write or flush, and the sector). Never an address.

The mediator:

1. copies the request out of shared memory **once**, and looks only at its copy;
2. checks the slot and its generation, `offset + length` without overflow, the direction against
   the rights the buffer was registered with, and the kind's own fields against an allow-list;
3. builds the descriptors itself, in memory the driver has no mapping of;
4. rings the doorbell;
5. on completion, checks the device's id and length against its own record before it tells the
   driver anything.

Rules that follow:

* **Buffers are registered, then used.** Registration takes a VMO handle, needs WRITE for memory
  the device will write, accepts RAM only (never a device's registers, or one device could be
  aimed at another), and is charged to the device's pin budget. A slot in flight cannot be
  released.
* **No nested pointers from the driver**: no indirect descriptors, and for NVMe the mediator
  writes the PRP lists. A command that carries an address in a field we do not parse is refused.
  Allow-list, never deny-list.
* **Headers and status bytes** live in the mediator's memory and are copied, so nothing of its
  own shares a page with the driver.
* **Payload is zero-copy.** The driver may change it while the device reads it; that harms only
  its own data. Buffers are whole pages, and on a machine without coherent DMA the mediator does the cache
  maintenance.
* **Limits**: the requests in flight, the buffers and the work per wake are bounded, so a driver
  cannot starve the mediator.
* **Written for proof**: the translator is a pure `no_std` crate without `unsafe`, which takes a
  request and the slot table and returns descriptors or a refusal.

**Interrupts.** The kernel alone programs MSI and MSI-X, as today. The mediator holds the
interrupt and wakes the driver.

### Why ring 3, and not the kernel

| | Ring 3 process | In the kernel |
|---|---|---|
| Ring 0 size (`TINY-KERNEL.md`'s target) | unchanged, but for one bit | grows with every device kind |
| A crash in it | devmgr restarts it, the device is reset | the kernel goes down |
| A compromise of it | all of memory, through the device | all of memory |
| Cost | process switches per batch | cheaper |

Being in ring 3 does not make it less trusted, and the certification documents must count it in
the trusted base. It wins on size and on crashes.

### Is it worth it?

Only if the mediator is clearly smaller and simpler than the driver it takes out of the trusted
base. For virtio that is not a given. The shared queue and PCI code alone is about 1,600 lines
with comments, `virtio-blk`'s logic about 1,400, and its request format about 1,050. One virtio
mediator serves several kinds, which is where it pays. **Phase 1 ends with the count.** If the
mediator is not less than half of the driver code it replaces in the trusted base, stop: harden the driver and keep
calling it trusted.

## 5. Death and restart

* **The driver dies**: the mediator stops taking requests, resets the device and waits for the
  read-back, then releases the buffers. Then a new driver may start.
* **The mediator dies**: the kernel turns bus mastering off and reads it back. Its pins go to
  quarantine, as `object/pin.rs` does now, until a new mediator has reset the device.
* **The reset or the switch does not read back**: the pages stay held and the device is refused
  until reboot. Where mastering cannot be shown to be off, the machine halts, as
  `docs/ORACLE.md` §5 does.

An untranslated pin closed by a *living* process is given back at once today (F-59), on the
ground that such a driver is trusted with everything anyway. Under mediation that ground still
holds for the mediator, so its own order (reset or completion first, then unpin) is what
protects the frames. The translator's slot states must enforce it.

## 6. Which devices

| Device | Answer | Why |
|---|---|---|
| virtio-blk, virtio-scsi, virtio-net, console, input | mediate, first | one ring format; virtual machines are where it is strongest |
| NVMe | mediate, second | few commands needed; the mediator builds the PRP lists |
| AHCI, RTL8169, YT6801, dwmac, SD host | later, one by one | simple rings, each with a format of its own |
| virtio-gpu, virtio-snd | later, if wanted | backing pages are attached by address inside commands |
| xHCI, EHCI, DWC3 | refuse at first | many linked structures, and contexts full of pointers |
| Intel, NVIDIA and GC400 GPUs, Wi-Fi | refuse | command streams or firmware that name addresses themselves |

So the DK1 as a desktop, with USB and its GPU, still needs `ferrix.unisolated`. A headless DK1
would not, once its SD host and network have mediators.

## 7. Evidence

* Host tests and a fuzz target of the translator. The property: every descriptor lies inside a
  registered buffer, with its rights, or inside the mediator's own memory. A bounded proof if
  the tools carry it.
* A model of the slot states: no frame is released while a request may still use it.
* A hostile driver under QEMU without an IOMMU: ranges past the end, overflow, stale slots,
  wrong direction, a request rewritten while it is read, floods, death with requests in flight.
  A canary page elsewhere stays unchanged.
* Controls: the bounds check, the single copy and the reset wait each removed in turn; the test
  must fail each time.
* Admission: a broken DMAR, `ferrix.vtd=off`, an unreadable answer and `ferrix.unisolated`
  beside mediation each refuse.
* Cost: disk and network throughput, latency and processor time against the same driver with
  `ferrix.unisolated`. The cost is unknown until measured.

## 8. Order of work

| Phase | What | Ends when |
|---|---|---|
| 0 | the consultant's review; the customer's answers to §9; ids reserved | OK recorded |
| 1 | the translator crate and the virtio-blk mediator, host tests, fuzzing | the line count of §4 decides whether to go on |
| 2 | `IOMMU_ABSENT`, `Mediate`, the launch; QEMU without an IOMMU | §7's hostile driver and controls pass |
| 3 | virtio-net and virtio-scsi; the cost measured | a machine with disk and network, no `ferrix.unisolated` |
| 4 | the Oracle appliance's disk and network behind mediators | its own review: it has no devmgr |
| 5 | NVMe, then a NIC, for real hardware | the assumption about devices accepted |

Phase 4 makes the appliance safer. It does not by itself make `max` boot there: that machine also has
no MCFG and only 1 GiB.

Documents that change with phase 2: `DMA-GATE.md`, `DEVMGR.md`, the safety manual (a new
assumption: under mediation the device and its firmware are trusted), `SECURITY-TARGET.md`
(the mediator is in the trusted base) and V-03, whose statement of the unmediated case stays.

## 9. Decisions

For the customer (answered 2026-12-22: M1 and M2, look for something more secure, fit for `max`:
§11; M3, virtual machines only is fine):

* **M1.** Is protection from drivers alone, with the device trusted, acceptable as a named mode?
  *Recommended: yes, as a separate mode that is never called isolation.*
* **M2.** May a certified profile allow it? *Recommended: not now. Build it for development
  profiles, and decide on `max` with phase 3's evidence.*
* **M3.** On real hardware, or in virtual machines only? *Recommended: virtual machines first;
  real hardware per device, by an integrator's list.*

For the consultant:

* **C1.** Is a board's build entry enough to show there is no IOMMU on a device-tree machine?
* **C2.** May the mediator be a ring-3 part of the trusted base, and at which level of evidence?
* **C3.** Does "no request can name that address" suffice where admission asks for
  `INTERRUPTS_ISOLATED` today?
* **C4.** A virtio device that offers `ACCESS_PLATFORM` says its accesses may be translated. On a
  machine shown to have no IOMMU, is that a contradiction to refuse?

## 10. What was built first

Taken out for §11 on 2026-12-22; the code is in the branch's history at 6f2becbc2.

A prototype of phases 1 and 2 for virtio-blk. It is built only with `FERRIX_MEDIATED=on` in the
environment of `cargo xtask build`; no profile sets it.

**The shape changed.** §4 has the driver send requests in a format of our own. The prototype keeps
the driver's virtqueue instead, and is in effect an IOMMU in software for one device's queues:

* The driver is lent memory under **made-up addresses**, which mean nothing to a device. Every page
  is followed by a hole, so running past one page never reaches the next.
* It builds an ordinary virtqueue out of them. The mediator copies each published descriptor once,
  turns its address into the physical one or refuses it, and puts the result on **a queue of its
  own**, which the driver has no mapping of.
* It reads and writes registers by asking over a channel, against an allow-list. A queue address or
  an MSI-X vector is never passed through.
* Anything no honest driver sends (an address outside the lent memory, an indirect table, a
  register off the list) ends the driver. The device is reset and read back before its memory is
  given up; if it does not reset, the memory stays held.

This is better than §4 for virtio: **the driver is the same binary** with and without an IOMMU, and
the mediator does not know what a disk request is. It is one more copy of each descriptor. §4's
request format remains the answer for devices whose rings cannot be relayed this way.

| Part | Where |
|---|---|
| Every decision, without `unsafe` | `src/lib/drivers/mediator` |
| The process that carries them out | `src/user/system/native/drivers/mediator` |
| The driver's end | `src/user/system/native/driver/src/link.rs`, and `Reach` in `virtio.rs` |
| Admission | `admit_mediated` in `ferrix-devmgr-proto`; `start_mediated` in devmgr |
| The fact `IOMMU_ABSENT` | `ferrix_acpi::confirmed_no_iommu`, `iommu::proven_absent` |
| The hostile driver | `src/user/system/native/blk-rogue` |

**The count §4 asks for**, in lines without comments and blanks, tests left out: 958 are the
mediator's alone, against about 4,060 that are the driver's alone and leave the trusted base: 24 %.
With the 1,409 lines both use it is 2,370 against about 5,470: 43 %. Both are under half.

**The runs** (`tools/common/test/mediated.py`, KVM, q35, 2026-12-22, all passed):

| Case | Shows |
|---|---|
| `honest`, `written` | the ordinary driver works behind the mediator: the kernel's check of the test disk passes, and writes land where they should and nowhere else |
| `attacked` | four attacks (reading memory it was not given onto its disk, an indirect table, moving the queue's address, running past a page) are each refused by name, and no disk changes |
| `control` | the first of those attacks, with no mediator under `ferrix.unisolated`, **does** steal the secret |
| `refused` | no IOMMU, no mediation, no opt-out: nothing starts the driver |
| `translated` | with an IOMMU the same image never mediates |
| `switched_off` | `ferrix.vtd=off` is refused, not mediated |
| `opted_out` | `ferrix.unisolated` beside mediation admits nothing more |

**The cost**: 76 MiB/s against 103 for reads and writes of 1 MiB, and 72 against 99 for reads of
4 KiB: about a quarter. Three boots of each, within 2 MiB/s of one another. Processor time was not
measured, nor anything done to lower the cost.

**A hole it found, older than this work**: where devmgr refused every disk, the kernel started their
drivers itself. Fixed on its own as finding F-154 (`L.device.95`, `test-dma-refused`); `attacked` and
`refused` depend on that fix.

**Not done**: any device but one-queue virtio-blk; any architecture but x86-64 (`proven_absent` is
false elsewhere); a fuzz target and a proof; §7's controls that take a check out; a mediator killed
with requests in flight; hot plug; audit events; real hardware.

## 11. For `fast`: the kernel holds the queues

2026-12-23. Status: **in the tree, in no
profile**, for a virtio disk, a SCSI host's first disk and a network card; built only when asked for, `--kernel-profile
fast --set dma_queues=kernel`. Internal review: of the design, OK IF Q1-Q12 (ledger 12776), each marked below
where it is met in the text or owed; of the code, OK IF B1-B9 (ledger 12785). The customer asked for something more secure than §10
that suits `max`, and accepts virtual machines only. Then, the same day: **`fast` gets it, and `max`
stays with an IOMMU alone.** So:

| Profile | A machine with an IOMMU | A virtual machine shown to have none | Real hardware with none |
|---|---|---|---|
| `max` | the IOMMU | refused, as today | refused |
| `fast` | the IOMMU | the kernel holds the queues | refused |

It is a build flag, `dma_queues` (`off`, `kernel`); `kernel` is allowed at `sc2` and `none` only, so
`max` and `present` cannot carry it. Under `fast` an IOMMU still comes first, and one that is there and
broken or switched off is refused. `ferrix.unisolated` beside it is to refuse the boot (Q7); today it does not, and
that is **owed before a profile sets the flag**. A held node's driver gets nothing more by the word, but the
driver of any other bus master is then trusted with all of memory, so H.DMA.11 does not hold in such a boot.

**How it joins the kernel** (ledger 12778, amending Q9). `held/mod.rs` takes one of two files, chosen by the
flag there and nowhere else, since the item's gate reads no `#[path]`: the code, or `off.rs`, whose constant functions answer "not held" and whose held type has no
value, so that `max` gains call lines and no reachable code. The flag is a commit of its own before the
code, and `max`'s image is compared across the two ("What the landing shows", below). The kernel rings the doorbell, so no notify page is
mapped either.

**A held node's driver maps no register at all** (2026-12-22, tighter than Q1's allow-list). The kernel rings the doorbell, sets the vectors, and reads the device's configuration for the driver,
so there is nothing left that a driver needs a page for, and no layout of a BAR that has to be judged. The
checker's code for judging one is gone with it. The code is `src/kernel/core/held/on.rs`, in the item crate
beside the native calls.

**The calls** are six, on the device's own handle with `MANAGE` (`ferrix_native_abi::queue`, 0x10F0 to
0x10F5): open, pin, submit, complete, config, close. They are no `NativeCall`: a number nobody serves
reaches `held::call`, which under `off` is the constant `ENOSYS`. The review asked for a queue object of
its own, ended by its last close. There is none: a new object
kind would be in `max`'s handle table, signals and dispose, while the state has to outlive every driver
anyway. Instead a static unit a device holds the epoch, the pins and the queue's tables, and remembers
the process that opened it. What the object would have given is given so:

* *Another holder of the device's handle* is refused while the opener lives.
* *The opener's death* leaves the device on. It can write only into pages the unit still holds, which
  nobody else has, as the quarantine of `pin.rs` has it today. The quiesce before the next driver, or that
  driver's open, resets it, reads that back and lets them go. Where no driver follows, it stays on, and those
  pages held, for the rest of the boot.
* *A device that does not reset*, at its first start too, loses its bus mastering, keeps ring and pages in its
  unit for good, and every later call is `BAD_STATE`.

**What is refused on a held node**: mapping registers, naming an aperture, reading and writing
configuration space (virtio has a window to the registers there), and an ordinary pin; `device_info`
gives no address. `device_isolation` says `HELD`, by which devmgr admits it.

**What keeps `max` as it is.** O.DMA's text and meaning do not change. Its evidence is not untouched for
free, since a new flag changes every image's build line and audit record, and devmgr, `native-abi` and
the driver library are in `max`'s item too: those rows are run again or carried by argument (Q9). And:

* the code is in files or a crate `max`'s build never reads, not behind a `cfg` inside `device.rs`,
  `pin.rs` or `native.rs`, which count A reads whole. The prototype's `IOMMU_ABSENT` was
  unconditional and follows the flag since (Q9);
* checks hold it, each with a control: the flag refused for `max` and `present`; no `off` image reads
  the files or carries the symbols; `max`'s loaded bytes compared before and after with every
  difference named; the new call numbers unknown under `off`; a `max` boot without an IOMMU refuses
  every device (Q10);
* the ring-0 baselines are lowered first. `test-ring0-budget` was red (red-016), and `max`'s AArch64
  baseline was about 7,000 lines above the count, so growth would not have shown (Q11). Done: cc2f6bdb6.

**More than one queue** (2026-12-23). A kind has a fixed list of held queues, named by
their place in it: a block device its one, a SCSI host its first request queue and neither its control nor
its event queue, a network card one to receive and one to send and no control queue. They share the
device's pins, its one vector and its reset. The features a card may agree on are its MAC, MTU, status and
speed: no offload, so no header names a length the kernel would have to judge. A SCSI host's are none.

**A machine with no window onto configuration space** (2026-12-23). An i440FX machine,
which is what an older cloud gives, describes no MCFG, so the kernel found no PCI device there. With this
flag, on a guest with no IOMMU and no window described, enumeration goes through the port pair 0xCF8 and
0xCFC (`arch/x86_64/config_ports.rs`). The kernel alone has the ports. Without the flag nothing changes.

**What was seen** (QEMU 10.2.1 on x86-64 under KVM, `cargo xtask test-held-queue`; no result of a claim):

| Case | Seen |
|---|---|
| The honest driver | a 64 MiB disk reads as it is, and a copy of 80 MiB in all lands where it should and nowhere else |
| The driver killed under a read, twice | the device is taken back, the next driver starts, the disk is intact |
| The hostile driver, held | an honest request works, then none of over 300 attacks is let through, and the queue still works |
| Two processes with the disk's handle | what one turned on the other cannot use: over 20,000 calls refused, and the first goes on working |
| The hostile driver under `ferrix.unisolated`, flag off | the secret is stolen: the control |
| No flag and no opt-out | no driver is started |
| Flag and opt-out | held all the same, 0 attacks let through. Q7 asks that the boot be refused: owed, as above |
| No IOMMU, and the processor does not say it is a guest's | nothing is held, no driver is started |
| `max` on either machine without an IOMMU | no driver is started |
| An IOMMU that works | nothing is held; the IOMMU faults the read of the secret |
| An IOMMU switched off | refused, not held |
| An IOMMU the disk goes round (F-156) | no driver is started |
| An IOMMU whose addresses the hostile driver declines | the secret is not stolen |
| i440FX, one processor, a SCSI disk and a card | both are held: the disk reads as it is, writes land where they should, the card has a lease and is answered |
| The same, each driver killed twice under load | taken back, started again, the disk intact |
| The same with hostile drivers | an honest request works for each, and none of over 300 attacks of either is let through |

Speed, three boots each, through linuxd with one request at a time: 81 to 82 MiB/s for reads of 1 MiB
against 83 to 84 with the driver trusted, writes 82 to 83 against 83 to 84, reads of 4 KiB 77 against 77 to
78. The rest of that path is most of the time, so this bounds what a user of `vda` loses and does not
measure the calls themselves.

**Found beside it, and not this mechanism's: a virtio device can go round a working IOMMU.** One that does
not offer `ACCESS_PLATFORM` uses physical addresses, which is how QEMU and libvirt make them unless told
`iommu_platform=on`. The kernel takes such a function for translated, since a unit's scope covers it: the
boot said `0 bypassing`, the driver was started with no `UNISOLATED` line, and the hostile driver stole the
secret. Seen under `fast`; the rule that admits it is not `fast`'s own. That is F-156, closed 2026-12-23.

### What was looked at

| Way | Holds a bad driver | Holds a bad device | Verdict |
|---|---|---|---|
| An IOMMU, real or virtual | hardware, or the host's software | yes | as today, and first wherever there is one |
| AMD SEV-SNP (its peers: Intel TDX, Arm CCA) | hardware: a device reaches only pages the guest shares, but any of them, another driver's too | yes, and the host too | the strongest without an IOMMU of our own. A large port. Oracle names it for E5 and E6 shapes; whether for their virtual machines is unconfirmed, and nothing says the free shapes have it |
| Plain AMD SEV | reads give ciphertext, but a write still lands | no | not enough |
| No DMA (IDE by port I/O) | yes, if the grant leaves out the IDE bus-master ports and CF8/CFC | only where a bridge holds bus mastering off | meets today's rule as `NO_DMA`. Disk only: Oracle's emulated NIC, an E1000, needs DMA. Needs port I/O granted to a driver, which the kernel does not have |
| **The kernel holds the queues** (below) | the kernel | no | **chosen, for `fast`** |
| The mediator of §10 | a ring-3 process trusted with all of memory | no | for no profile |

**Why not §10.** Its mediator can write any address into the device's queue, so a flaw
in it is a flaw in the whole system. It is about 2,370 lines, reads messages from the driver it
distrusts, and is outside the kernel, whose evidence both profiles rest on.

### The design

The dangerous act is one: writing an address where the device will read it. Only the kernel does it.

* **What the driver may map is an allow-list** (Q1): whole pages that lie wholly inside the notify,
  interrupt-status and device-configuration structures. Every other byte of every BAR is withheld: the
  common configuration with the queue addresses, a second one, shared-memory regions. I/O decoding,
  through which the transitional interface has a queue register of its own, is turned off and read back.
  All of it when the node is made, before a mapping can exist.
* **Configuration space** (Q2): drivers cannot write through virtio's window (`L.device.26`), but
  `config_read` refuses nothing today, so one could aim it and read the queue addresses. The read is
  refused as well.
* **A pin lasts until the device is reset** (Q3), and answers a slot, never a physical address. So
  every descriptor ever written points into a live pin, whatever the device completes or claims to, and
  the proof is about ranges alone. Closing a handle takes the driver's right and leaves the frames.
  Three rules of today's do not hold for such a node: the immediate give-back of an untranslated pin
  (F-59), the release at the next driver's HELLO, and bus mastering turned on at the first pin.
* **A submission** (Q6) is chains of `(slot and generation, offset, length, direction)`. Under one lock a
  device, the kernel copies a chain whole, once, and looks at the copy: the slot's index held against
  speculation, no zero length, no crossing past the pin, lengths summed without overflow, readable
  buffers before writable ones. The work of one call is bounded. Anything else is refused and nothing is
  written. Nothing the device puts in the used ring can panic the kernel.
* **The kernel holds the feature list** (Q5): `VERSION_1` required; indirect descriptors, packed rings,
  ring reset, the admin queue, SR-IOV and notification data never negotiated; a device that offers
  `ACCESS_PLATFORM` is refused, which answers C4. Kinds are admitted one at a time out of blk, scsi, net,
  console and entropy. One that is not listed is refused: gpu, balloon and memory devices, say, whose
  payloads name memory.
* **Interrupts**: pins are RAM only, and the kernel alone writes the MSI-X table and both vector
  registers. `vmo_pin_addresses` is refused on such a node.
* **Reset** (Q4): on a driver's death the kernel resets the device, reads it back, and only then
  releases the pins. That a read-back means the device has stopped has to be shown for each kind, since QEMU's
  virtio-snd writes a buffer after its reset (F-38). It is **not shown** for a disk, a SCSI host or a card yet:
  it is what virtio 1.2 §2.4 asks of a device, and that evidence is owed before a profile sets the flag. With no read-back within a bound, bus mastering goes
  off, the frames stay held and the node is refused. The end of a process never waits without a bound.
* **Every starter and every bus master is covered** (Q7): devmgr, the kernel's own block start (F-154),
  the appliance, and the kernel's own use of virtio-rng in `discovery/pci/virtio.rs`.

The mediator process, its channel protocol and its whole-memory authority all go away.

**It fits what is there.** In QEMU's modern virtio devices the queue registers are a 4 KiB page of
their own, apart from the notify, status and configuration pages (seen on blk, scsi and net); one
laid out otherwise is refused. The kernel already withholds single pages of a BAR for MSI-X tables.

**Size, estimated**: about 600 lines in ring 0, which the review thinks low (past 900 it goes back to
review), of which the MVP's relay and window, 229 lines, exist
and are tested. It is in `fast`'s ring 0
only. It goes against the target of a smaller ring 0, and buys the removal of a trusted process four times that size. The cost in speed
is about one part in fifty or less as a program sees it (above).

**Proof.** The checker is `src/lib/kernel/held-queue`, pure and without `unsafe` (330 lines of code), so
its one property is proved by a bounded model checker (Kani 0.68.0) and not only tested: every descriptor
written lies in one page of a live pin of that device, with its direction. `proof.rs` states each bound:
the sizes are parameters of the one code, 4 slots and 16 pages where the kernel's are 8 and 256, from every
state a table can be in; chains of 3 buffers; and the contents of a ring of 2, for one chain in it empty, and
for a chain, any bytes at all in the used ring, a completion and a chain again. Past the bounds a model with
its own arithmetic is driven by seeded bytes and by the fuzz target `held_queue`. Each check taken out
fails a test or a proof, except two that a second check stands behind: a chain longer than the queue, which
only the proof sees, and the end of the epochs, which only a test sees. Not proved: that the kernel frees no
frame before the reset, that it calls the checker under one lock, and anything of the device. The prover is
run by hand and is in no gate yet. The approach has a precedent: a hypervisor's monitor that keeps a NIC
in its memory without an IOMMU has been verified in HOL4, for that NIC's model and not for virtio (Haglund
and Guanciale, "Trustworthy isolation of DMA devices", 2020).

### What the landing shows

**`max`'s image before and after** (B3), the flag's commit 7fde1aece against the held queues' 8416c6c2d,
whose kernel sources are the landed ones but for `sched/check.rs`; release, 2026-12-23. Functions were
compared by name and by their instructions with addresses masked: long ones on both architectures, and on
AArch64 every immediate, so a function there in which only a constant changed would not show.

* *x86_64:* 20 of 2,443 differ, `.text` 2,085,732 to 2,086,516 bytes. All are of the change: `DeviceNode`'s
  configuration, `pci` and DMA calls; the PCI walk (`Enumeration`, `Space`, `Source`, `held_off`, the new
  `RawVec<Described>`); `PciError`'s words; `iommu::bring_up`; `check_devices` and `device::check::deliver`; and
  `native::dispatch` and `quiesce_while`.
* *AArch64:* 106 of 2,246 differ, `.text` 1,731,584 to 1,732,856 bytes. The ones whose size changed are the
  same functions as above. The others keep their length: they load addresses of data that moved, by reading
  and not traced one by one.
* *Control:* a planted change, `off.rs` answering otherwise, was found in both comparisons: `vmo_pin` and its neighbours differ.
* No kernel of `max` carries `SplitQueueDevice`, by `nm`.
* The hook for a second process on one device (`start_second`, B8) is in no devmgr built without its test's word.
  `nm` cannot show it, since the function is inlined where it is built. The debug information can: the release
  x86_64 devmgr names it with the word `shares` and not without, 101,524 and 100,852 bytes of text.

**The proofs** (V6): Kani 0.68.0 on 23f295ee0, all 7 harnesses of `ferrix-held-queue` successful, every cover
satisfied. The crate's sources have not changed since; its tests have.

### What it does not give

**The device is still trusted.** Nothing in software stops one that ignores its queue. In a virtual
machine this adds no trust: the device is the host, which can read the guest's memory anyway, and a
virtual IOMMU is the same host's software. On real
hardware it does add trust, so there it is refused, by policy: the kernel cannot tell a virtual device
from a real one passed through. CPUID's hypervisor bit is required, which refuses bare metal and no more.

**`fast` cannot claim it as it stands.** O.DMA says every device is confined "to an IOMMU domain the
TOE programmed". `fast` carries no claim yet; its target is SC 2 / ASIL B, from M7. It needs an objective
of its own in `fast`'s Security Target, never in O.DMA's words, and an assumption (Q8): every function
that masters the bus is the host's own and none is passed through. That is stated in signed build or slot
configuration, never by a boot option. For SC 2 or ASIL B the host must itself carry integrity to that
level. The review knows of no public cloud host that says so, so no safety claim is made on one.

`fast` claims AArch64 alone, and the proof that a machine has no IOMMU exists on x86-64 alone. Until
AArch64 has one, this is outside every claim.

**Which machine gains.** The Oracle machine that started this has a virtio-scsi disk, no MCFG and 1 GiB.
A machine like it under QEMU boots `fast` with its disk and its network held (above). On Oracle's own it
has not run yet. What it does not have there: a second disk (the driver serves the first one a SCSI host
has), blocks of any size but 512 bytes, and a kept root, which is in memory.

### Order

1. Requirement ids, the objective and the assumption; the ring-0 baselines lowered (Q11).
2. The checker crate from the MVP's, with its proof, the proof's bound stated, and a fuzz target.
3. The flag and its checks (Q9, Q10), then the kernel's calls and one disk kind. The MVP's process is
   deleted.
4. The hostile driver (Q12): Q1 to Q6, death and handle close with chains in flight, two handles, stale
   slots. A control for each check taken out: bounds, direction, single copy, page withholding,
   configuration read, reset wait, feature mask, kind list; each fires on a canary or a named refusal.
   The same attack succeeds without the mechanism. A broken and a switched-off IOMMU are refused.
5. The network, then the other disk kind; speed measured.
6. `fast`'s value of the flag, with its evidence.

SEV-SNP is the step after, for a machine whose host is not trusted either. It and this do not
exclude each other: SNP bounds what every device can reach, and this keeps one driver's device out of
another's shared pages.
