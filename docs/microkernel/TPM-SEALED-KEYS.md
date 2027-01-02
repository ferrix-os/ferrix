# A native service's secret, sealed to the TPM

**Status, 2026-12-21: built and on `develop` since 2026-12-11**: NS-13, the TPM's node, `tpmd`
over the CRB interface, the `tpm` link and the loader's measurement into PCR 9 (28144d492,
38a531e39, 3bc867f94; §13), and NS-14, seals that survive updates (3b05de994, §14's *As built*).
Not built: an operator's own key imported, the key kept and used inside the TPM, the TIS
interface and AArch64 (§8).

**Design, 2026-12-11 (agent d11k). Written as docs only, before any id was reserved. Reviewed as a
design: ledger 11632, OK IF T1-T6, folded in below (T2 and T3 owed before code).**
It replaces NATIVE-SERVICES.md's NS-13 (a `btrfsd` grant on a withheld volume, ledger 11609, now
parked as `park/d11k-key-store`) as ND-10's answer in the MVP. The customer, 2026-12-11: option (e),
TPM sealing, in the MVP; the secret unsealed at the service's start into the key holder's memory
and used there in software, a key kept inside the TPM being a later option only; and **the loader
measures the kernel and the boot description into a PCR in the MVP**, the seal's policy including
it. Read against `develop` 37ce7c037: SIGNING.md §7.2 and §12 Q9, AB-BOOT.md, BOOT-AUTHORITY.md §2,
§3, §5, §8, K6, `src/boot/common/uefi` (`main.rs`, `slots.rs`), `src/kernel/core/{random.rs,
discovery/,device.rs,boot_authority.rs}`, `devmgr`, `partmgr`; the N150's Linux records
(`n150-linux/box-2026-10-16/`: `dmesg.txt`, `iomem.txt`, `dmidecode.txt`).

## 1. What it gives, and against whom

A native service's long-lived secret (the MVP's: one TLS P-256 private key) is kept **sealed by the
machine's TPM 2.0**: the TPM releases it only on a boot whose loader, kernel, command line, boot
description and partition manager are the ones it was sealed under, and only to the platform's TPM
service, which hands it only to the one unit the description links to it.

* **Against a program under `linuxd`, root included** (11581 R2's adversary): it has no path to the
  TPM in this boot (§4), and a boot it prepares (another kernel, a description that hands it the
  TPM, another loader) does not unseal (§3).
* **Against a stolen disk**: nothing on any disk is the secret. The sealed object lives in the TPM's
  own non-volatile memory (§6). Whoever holds the disk *and* the machine and boots the very same
  image gets what that image's services get, as for any measured boot.
* **Not against**: the firmware (it is the root of what it measures, PCR 0-2 are left out of the
  policy, §3), a physical attack on the TPM or the bus (Intel PTT is inside the chipset; a discrete
  TPM's bus can be read), or the key holder's own compromise while it runs (it holds the key in its
  memory; a key kept in the TPM is §8's later option). Nor against firmware set not to measure with
  its TPM still reachable (no TCG2 protocol offered, the TPM left on): then every PCR is at its
  reset value and replayable, PCR 4, 7 and 9 included. Setting that needs the firmware's setup,
  whose settings are measured into PCR 1, which the policy leaves out (ledger 11803 M2).
* **The update key (§14, ledger 11984 D4):** anyone who reads the release key's file can approve
  any image for every slot of every machine it provisioned; recovery is re-provisioning every
  machine under a new key. The epoch (§14) protects against an image the operator withdrew, not
  against a stolen key. Approvals are P-256 for now; post-quantum approvals are a future item.

## 2. What is there today, as read

* **No TPM code runs after the firmware.** SIGNING.md's S5 (the loader's NV floors through
  `EFI_TCG2_PROTOCOL.SubmitCommand`) is designed, not built: "the loader holds no TPM code"
  (AB-BOOT.md). No kernel or native driver speaks to a TPM; the kernel's device finders are PCI, the
  device tree, the firmware framebuffer, power control and boards (`discovery/`), with no ACPI
  device; `device::Location` is `Pci`, `VirtioMmio` or `Tree`.
* **What the firmware measures stops at the loader.** The firmware measures itself, its
  configuration and each EFI application it starts (PCR 0-7); the loader then extends nothing. On
  the gate host, OVMF (`/usr/share/OVMF/OVMF_CODE_4M.fd`) with QEMU's `tpm-crb` and `swtpm` 0.10.1
  sent 26 `TPM2_PCR_Extend`s, a `Startup` and a `SelfTest` in 20 s of a diskless boot (swtpm's
  command log, `d11k-scratch/d11k-ovmf-tpm-commands.txt`): the QEMU rows have a measuring firmware.
* **`max` boots unsigned files.** `slot_signing = "off"` and `max` is updated by a fresh install
  (SIGNING.md §10.1, §12 Q9), so nothing but a measurement can tell this boot's kernel from another.
  A root Linux program can write the ESP: that is the attack a firmware-only policy lets through.
* **The N150 has a firmware TPM.** `dmidecode`: "TPM Device, Vendor ID INTC, Specification Version
  2.0, Firmware Revision 600.18" (Intel PTT); the ACPI `TPM2` table (AMI, 0x4C bytes); `iomem`:
  `fed40000-fed44fff : MSFT0101:00`, the CRB interface's five localities; a TPM event log and final
  log in the EFI configuration table. No TPM command has been sent to it from Ferrix.
* **Randomness** (`random.rs`): the loader's 32 bytes of `EFI_RNG_PROTOCOL`, the processor's
  `RDSEED`/`RDRAND`, and timing; the seeded state is said only at boot (NS-3 open).

## 3. Measurement and the seal's policy

**The loader measures, into PCR 9, before it starts the kernel** (SIGNING's S5, its TCG2 part):
four events, `EV_IPL`, each through `EFI_TCG2_PROTOCOL.HashLogExtendEvent` over a 32-byte SHA-256
digest the loader computed of the bytes **it hands over** (the copies it loaded, as H.SIGN.7 has it
for a slot), in this order. The digest is the data `HashLogExtendEvent` hashes, so each event extends
PCR 9 by **SHA-256 of that SHA-256**: PCR 9 = SHA-256(PCR 9 ‖ SHA-256(SHA-256(item))) per event, from
zero (ledger 11803 A3). An offline seal, `tpm-pcr9` and the rows compute it that way; a tool that
extends by the item's single digest gets another value.

| # | Event | Why it is needed |
|---|---|---|
| 1 | the kernel image | the kernel enforces every boundary of §4 |
| 2 | the command line, **exactly the bytes the kernel parses** (11632 T2): the boot information area's command line as the loader hands it over, after `load_cmdline` has joined `CMDLINE.TXT` and `DEFAULTS.TXT` (the owner's first, a space between), or the slot's command line on the slot path; measured after the last write to it | a boot option can change what the kernel does (`max` narrows them, but the policy should not rest on that list) |
| 3 | the boot description, `etc/ferrix/partitions` in the initramfs | it decides who gets the TPM's device and links (§4), and carries the digest of every row's image, so the TPM service's and the key holder's images are covered through it (K14 compares them at start) |
| 4 | the partition manager's image, `/sbin/partmgr` | it is a first process, so its digest is in no row, and it is what hands the TPM out |

The initramfs is **not** measured whole: `linuxd`, `devmgr`, the drivers and the Linux userland
cannot reach the TPM whatever they are (§4), and leaving them out keeps a certificate or a
userland change from breaking the seal. A file the description does not name by digest is outside
the policy by construction. **Every file of the initramfs the kernel or the manager reads** (11632
T3, before code), read in `develop` a2e0b247d's kernel (`boot_authority.rs`, `linuxd_start.rs`,
`init.rs`, `discovery/devmgr.rs`, the lift's `discovery/devmgr.rs`); the manager reads no file of
the archive, only the description's VMO and the images the kernel hands it:

| File | Read by | Class |
|---|---|---|
| `sbin/partmgr` | the kernel, the manager's image | in PCR 9 (event 4) |
| `etc/ferrix/partitions` | the kernel (its header and device table), the manager (the rest) | in PCR 9 (event 3) |
| each row's image but the machine's own partition's, handed image and data image | the kernel seals them for the manager, which compares each with the row's digest (K14) | named by digest in the description |
| a row's public data files (§6) | handed to the naming row alone | cannot change §4: read-only, not executable, never parsed by item code (T5) |
| `etc/ferrix/certified` | the kernel (K14 §5's grant list) | cannot change §4: it admits a driver's image to a device flagged `needs_certified`, and the TPM's node is in no driver's reach (the description filter keeps it from `devmgr`) |
| the image the manager names as `devmgr` (`sbin/devmgr`), `lib/drivers/MANIFEST` and each driver it names | the kernel, for `devmgr`'s start | cannot change §4: `devmgr` and its drivers never hold the TPM's node or a channel to `tpmd` or a holder, and a DMA-capable device is in a domain of its own (T1) |
| the machine's own partition's image (`sbin/linuxd`, or `sbin/ninit`, which reads `sbin/linuxd` itself: the description's `ROLE_MACHINE` row names it, without a digest), `.ferrix/init/{program,script,commands}`, a further Linux partition's image | the kernel, for `linuxd`'s start | cannot change §4: the Linux side holds no device handle beyond `TRANSFER`, no physical mapping, no link to `tpmd` |
| `/sbin/restricted-check` (check builds), `/sbin/init` and every program `linuxd` runs | the kernel's region check; `linuxd` | cannot change §4, as `linuxd`'s row |

A check holds this list (`tools/common/check/check-tpm-measured-files.py`, run by `check`, reading
every archive-like byte-string path in the kernel's source roots and the manager's against the
classed list `tools/common/data/tpm-measured-files.toml`), so a file the kernel comes to read
fails the build until it is classed there; and every lookup of the archive by a computed path
(`file_named`, `sealed_file`, `read_file`), by file, enclosing function and argument, with their
count (ledger 11671 K1), classed by where its path comes from
(a row's image path: digest; devmgr's or linuxd's side: isolated; a public data file: public),
so a new computed read fails too (ledger 11645 C1). "Isolated" there means for the TPM's argument
only. xtask's `tpm-pcr9 --from <ESP>` works out the PCR 9 an
image's ESP leaves, apart from the loader's code, for the rows of §9.

**Within a boot that matches, the secret's confidentiality rests on §4's isolation, not on the
measurement** (11632 T1): on the kernel keeping the TPM's node from everything but `tpmd`, and on
every DMA-capable device being in an IOMMU domain of its own, so that no driver can reach the TPM's
registers or `tpmd`'s or the holder's memory by DMA (`max` never takes `ferrix.unisolated`). §9's
R2 row and its control are that dependence's evidence. Which files the loader takes from the archive, and the event list, are
one pure function in `ferrix-boot-policy` (item, host-tested), the loader keeping the protocol
binding; the archive is read by `ferrix-cpio`, already the kernel's. A loader that finds no
TCG2 protocol computes no digest (`measure_with`), says so on its boot line and starts the kernel. One that finds it extends the
events in order, and at the first that fails extends a fixed cap event (`ferrix-boot-policy`'s
`cap`, `extend_all`; ledger 11803 M1) and starts the kernel: at least one extend has moved PCR 9
off its reset value, and an extend is one-way, so no later program can bring it to a seal's value.
If no extend at all succeeded, the cap's included, PCR 9 is still at its reset value, from which
a later program that reaches the TPM could extend the four digests (each public, the image's own)
and unseal; the loader says so and does not start the kernel. An extend whose log is full
(`EFI_VOLUME_FULL`) has extended the PCR and counts as done. With no protocol at all, PCR 9 is
reachable at its reset value only through firmware set not to measure while its TPM stays
reachable, which §1 leaves out.

**Cost.** One SHA-256 pass over the kernel, the description (at most 17,040 bytes in version 1, `MAX_BYTES`) and the
manager (the slot path already hashes the kernel), a walk of the cpio headers to find two files,
and four TCG2 calls, all after the protocol is found: a machine without one computes no digest.
Measured under QEMU with KVM and swtpm (`test-tpm-holder`, the loader's own line): 231,823,504 to
388,670,304 counter ticks for the hashing and the four calls together, the TSC's ticks, on a host
under load; no time on the N150 is cited here until its figure is read on the box.

**The policy**: `TPM2_PolicyPCR` over the SHA-256 bank's **PCR 4** (the firmware's measurement of
each boot application: our loader, and nothing started before it), **PCR 7** (Secure Boot's state
and keys) and **PCR 9** (above). The sealed object has no auth value, `userWithAuth` clear (the
policy alone authorises), `noDA` set (a failed policy is not a dictionary attack), `fixedTPM`,
`fixedParent`. PCR 0-2 (firmware code and settings) are left out so that a firmware update does not
lose the key: the firmware is the root of the measurement either way. On swtpm the whole of it runs
as designed: an object sealed to PCR 4, 7, 9 came back on a `Load`, `StartAuthSession`,
`PolicyPCR`, `Unseal`, and after one extend of PCR 9 the same sequence answered `0x99d`
(`TPM_RC_POLICY_FAIL`) (§10, measured).

**A mismatch** (any of the three changed): the TPM service answers the holder "not released: this
boot's PCR 4, 7, 9 are not the seal's", says it on the debug log with the three values, and the
holder does not serve. Nothing is deleted.

**A legitimate update** changes PCR 9 (a new kernel, description or manager) or PCR 4 (a new
loader). `max` is updated by a fresh install today, so in the MVP **an update is a re-provisioning**
(§6): the operator asks for it with a marker (§6), the holder gets a new key, and the operator a new
certificate (11632 Q4, answered in the customer's stead). **An apps pin bump that changes a
service's image digest changes the description, and so PCR 9: in the MVP it is a re-provisioning
too.** A seal that survives updates needs the build to sign each image's expected PCR 9 with
an operator-held key and the TPM to check it (`TPM2_PolicyAuthorize`, the old seal's policy reading
"PCR 4 and 7 as at provisioning, and a PCR 9 the update key approved"): §8, after the MVP.

**What the policy does not do**: stop other software of *this* boot. Everything that runs after
the loader in a boot that matches can unseal, if it reaches the TPM. That is §4's job, and §9's
control shows it: with the TPM handed to a Linux program in a matching boot, the program reads the
secret.

## 4. The TPM service, and that nothing else reaches the TPM

**The device.** A new kernel finder reads the ACPI `TPM2` table: start method 7 (CRB) only in the
MVP (the N150's PTT and QEMU's `tpm-crb`); its control area's address, and the command and response
buffers the control area names. **The node's aperture is the smallest page-aligned range that holds
locality 0's control area and both buffers** (11632 T4), normally locality 0's one page, not the
five localities' 0x5000 bytes; it must lie outside RAM and outside every other node's apertures, or
there is no node. QEMU's `tpm-crb` keeps both buffers in locality 0's page; whether the N150's PTT
does is read from its `TPM2` table and control area on the box and stated here (Linux's `iomem`
shows only the whole region, `fed40000-fed44fff`); a buffer outside that page widens the aperture
to it alone, by name. It makes one device node with that MMIO aperture, no interrupt (the service
polls) and no DMA (CRB moves bytes through MMIO, so the node needs no domain). As built
(`discovery/tpm.rs`, `DeviceNode::tpm_crb`): the node is at `Location::Tree(base)` with the binding
`TREE_TPM_CRB`, as the firmware framebuffer's and the power node are, not a location kind of its
own; its window is locality 0's page alone (T4's one-page rule stands), and `tpmd`'s CRB transport
refuses a buffer outside it; `devmgr` is never given it, held or not (L.device.91). The page is
refused where it overlaps memory the kernel uses, with one exemption for this node alone (ledger
11901): inside the TCG PC Client's fixed TPM window, `0xFED40000`-`0xFED44FFF`, a memory-map range
of the reserved kind that holds the page whole is lent to it, because firmware marks platform MMIO
there `Reserved` (the N150's `fed20000-fed7ffff`, its PTT at `0xfed40040`). A CRB page outside the
window is lent nothing, since a reserved range may be RAM elsewhere (the ME's, stolen graphics,
SMRAM); any other range the page overlaps still refuses it (RAM and every other memory-map kind,
the kernel's device windows, the IOMMU units, the console, ECAM, the framebuffer), and another
node's aperture is the finder's refusal (11680 A1). When the exemption is used the boot says so,
with the page, the range and its kind. The description names it as a device of a
new kind, `KIND_TPM`, its record's location fields all zero: there is one TPM, and the table says
where it is.

**Who gets it.** The description's TPM row, role `ROLE_TPM` (at most one), names that device. So
BOOT-AUTHORITY §2's filter, which is the kernel's, leaves it out of `devmgr`'s DEVICES, and the
manager hands it to the TPM service alone, with `MANAGE` (to map the aperture) and nothing to bind.
A description with no TPM row hands nobody the node and the service does not run: then nothing
seals or unseals, the holder's start says so. `check-partitions.py` refuses a `KIND_TPM` device in
any row but the TPM row, and a second TPM row.

**The service** (`tpmd`, `src/user/system/native/tpmd`, no heap): the CRB transport (**locality 0 alone**,
requested and relinquished per command, `start`, a bounded poll, `cancel` past the bound), and a
fixed subset of TPM 2.0 commands it marshals itself: `GetCapability` (`TPMA_PERMANENT`),
`CreatePrimary` (an ECC P-256 storage key, the owner hierarchy's, made again at each start from its
fixed template), `StartAuthSession` (policy and trial), `PolicyPCR`, `PolicyGetDigest`, `Create`,
`Load`, `Unseal`, `EvictControl`, `ReadPublic`, `PCR_Read`, `GetRandom`, `FlushContext`. Every
response is parsed bounded and refused on any size or tag it does not expect (fuzzed). It sends no
command a holder names: there is **no pass-through**.

**Its clients.** A new link kind, `tpm`, from one service unit's row to the TPM row, carrying a
**slot** (0-7): the persistent handle the slot's sealed object lives at (§6). The manager makes the
pair at each start of the unit (NS-4a's whole-service restart, R1) and gives `tpmd` its end with the
unit's job id, as 11609 E1 has it for `btrfsd`'s grants: `tpmd` takes link ends only from the
manager's end of its start channel, attested by K6 as the manager's job, and answers on a link only
messages K6 attests a process of that unit's job wrote (`EACCES` otherwise, said). The unit's end
has no `DUPLICATE`. The checker refuses two `tpm` links naming one slot.

**The protocol** (fixed little-endian records, one in flight per link):

| Request | Answer |
|---|---|
| `STATE(slot)` | `empty`, `sealed`, or `sealed, not released` (a mismatch), with PCR 4, 7, 9's values |
| `UNSEAL(slot)` | the sealed bytes (at most 128, TPM 2.0's `MAX_SYM_DATA`), or `not released` |
| `SEAL(slot, bytes)` | sealed to this boot's PCR 4, 7, 9 and made persistent; refused if the slot holds an object, unless the replace marker of §6 is present for it |
| `RANDOM(n ≤ 64)` | `TPM2_GetRandom`'s bytes |

**No path for anything else** (11581 R2's wording, for the TPM): no Linux program, `linuxd`
included, and no unit without a `tpm` link, can send the TPM a command: the node never reaches
`devmgr` (the kernel's filter), so no driver and no chardev core sees it; `linuxd` holds no device
handle with a right beyond `TRANSFER` and no physical mapping (its `Region` is K11's shared address
range, not memory it names); its MMIO is mapped only by `tpmd`'s handle; `tpmd`'s channels are the
manager's and the `tpm` links'. Before `ExitBootServices` the firmware and the loader use it; after,
`tpmd` alone.

**Its ring**: `tpmd` is QM, as `netd` is (M8 N.6): no safety function depends on it, and an
assumption of use says so. What R2's claim rests on is the item's: the finder, the node, the
kernel's filter, the boot-authority service's `TPM` row (`DeviceKept` with `MANAGE`, `DebugLog` `WRITE`,
`Channel` `CHANNEL`, nothing else), the description's kind and role in both parsers (D2), and the
checker's refusals. The loader's measurement is SIGNING's: its decisions in `ferrix-boot-policy`.

## 5. The key holder's side: a narrow key source

The holder is the app's (it is QM, NATIVE-SERVICES §2), the platform gives it a small client crate
for the protocol above. What the holder sees, to pass to its owner:

* **At start**: `STATE(slot)`. `sealed` → `UNSEAL(slot)` → at most 128 bytes, zeroised when
  dropped: the holder's `KeySource` reads one name and gets these bytes. A PKCS#8 P-256 key with
  its optional public key is about 138 bytes, over the TPM's 128, so the sealed payload is **PKCS#8
  without the public key** (`ECPrivateKey` with no `publicKey`, 67 bytes) or the 32-byte scalar;
  the holder derives the public point. `sealed, not released` → it serves nothing and says so.
  `empty` → provisioning (§6).
* **Signing** stays in the holder, in software, behind the request it already has: the TLS process
  sends a transcript hash, the holder builds the CertificateVerify content and signs. No key byte
  goes back. The TPM is touched once a start, never per handshake.
* **Randomness for a long-lived key**: `RANDOM(32)` from the TPM, hashed with 32 bytes of
  `RANDOM_FILL`, then reduced to a scalar by rejection (§7).

## 6. Provisioning, and where the sealed object lives

**The sealed object lives in the TPM**, made persistent (`TPM2_EvictControl`) at slot *s*'s handle
`0x8100FF00` + *s*, in the storage hierarchy's range that TCG's *Registry of Reserved TPM 2.0
Handles and Localities* (version 1.9, December 7, 2026, Table 12, "Key Handles for Persistent
Objects") marks Available "for use by platform manufacturers, Hypervisor or Operating systems (or
applications)", `0x81008000`-`0x8100FFFF`, at its top, away from the storage, endorsement and
platform primary keys' ranges, the Infrastructure WG's, and every Reserved range;
`ferrix_tpm2::may_hold` refuses any handle outside it. So nothing sealed is on any disk, and
nothing needs writing back after provisioning. It is not secret anyway: a sealed object opens only
inside this TPM under the policy, and the same design could keep it as a public file. A TPM clear
(not done by Ferrix; at the machine, or by the owner) deletes it: the next start finds `empty`.

**Generated on the machine** (the MVP's way): on a start that finds the slot `empty`, the holder
draws the scalar (§5, §7), `SEAL`s it, and writes a PKCS#10 request for it (its `csr` purpose) as
PEM on the debug log, refusing to serve until it has a certificate. The plaintext exists only in
the holder's memory and the TPM. The operator has the request signed and puts the chain into the
image as a **public data file**: a file of the initramfs the description names *without a digest*,
handed to the unit read-only and not executable, which the checker allows only for a row's
`public` files. **Public data files** (11632 T5): read-only and not executable, handed only to the
row that names them, never parsed by item code (the manager hands the sealed VMO on and reads none
of it); the checker refuses one named by a row whose role may not hold one (in the MVP only
`ROLE_SERVICE` may). It is outside PCR 9 (§3), so adding it keeps the seal; it is no secret, and the
holder checks that the leaf's public key is its key before it serves, so a wrong one costs only
service.

**Brought by the operator** (after the MVP, §8): the operator wraps an existing key offline to this
TPM's storage key (TPM 2.0's import format, a host tool of ours), with a PCR policy computed from
the values `STATE` printed; the wrapped blob is a public data file; `tpmd` imports it once. The
plaintext never reaches the machine.

**Replacing a key** (after an update, §3, or by choice): a public data file
`replace-sealed-<slot>` makes `SEAL` replace the slot's object. It is a public data file (T5) of
the holder's row, so `tpmd` learns of it from the holder's request, never by reading the archive.
Its effect is to **force a replacement**: anyone who can write the image can put it there and so
make the key be replaced, which costs service (a new key, a new certificate), never the secret; the
holder says when it replaced one. The holder's check that the leaf's public key is its own stays,
so a wrong chain costs service only.

**The TPM's owner authorisation** must be empty (the factory state) or SIGNING §7.2's S5 owner policy, which
allows `CreatePrimary` and `EvictControl` through `TPM2_PolicyCommandCode`, a session `tpmd` then
satisfies; `tpmd` reads `TPMA_PERMANENT` and, with an owner
authorisation it does not have, refuses to seal and says so. **It changes no hierarchy's
authorisation, defines no NV index but §14's epoch counter, and never sends `TPM2_Clear`** (11632
T6); what it writes to the TPM's state is a persistent object per slot and, once a slot is sealed
under an update key, that counter (§14).

## 7. Randomness, and NS-3

The MVP now **generates a long-lived key on the device**, which 11581 accepted the MVP would not
("no long-lived key generated, so NS-3 waits"). The design keeps NS-3 waiting by not resting that
key on the kernel's generator: its scalar is SHA-256 of 32 bytes of `TPM2_GetRandom` and 32 of
`RANDOM_FILL`, so it is as strong as the stronger of the two. The TPM's generator is its own DRBG
seeded from its own entropy source (TPM 2.0 Part 1, its RNG module); on a firmware TPM that source
is the platform's: **an assumption of use**, *the firmware TPM's generator is seeded from an
entropy source the platform provides*, stated, not measured (accepted, ledger 11632). Ephemeral TLS secrets still come
from `RANDOM_FILL`, under the RDRAND/RDSEED assumption 11581 accepted. Later, and cheaply: the
loader could put 32 bytes of `TPM2_GetRandom` beside `EFI_RNG_PROTOCOL`'s in the seed it hands over,
credited, which narrows NS-3 on every TPM machine; not needed for the MVP.

## 8. Not in the MVP

| Item | Why it waits | Points (guesses) |
|---|---|---|
| Seals that survive updates (`PolicyAuthorize`, an operator update key, the build signs each image's PCR 9) | `max` is updated by a fresh install; re-provisioning is the MVP's update | 6 |
| An operator's own key, imported (`TPM2_Import`, the host wrapping tool) | the MVP generates its key | 5 |
| The key kept in the TPM, signing per handshake | the customer's later option; costs a TPM round trip per handshake on a TPM whose speed on the N150 is unmeasured (§10) | 5 |
| TIS interface, AArch64 (`max`'s claim architecture; QEMU `virt` has `tpm-tis-device`) | the MVP is x86-64 | 4 |
| The loader's TPM seed for `random.rs` | §7 | 2 |

## 9. Rows, cases and controls

QEMU rows with `swtpm` (one TPM state directory per row, made fresh, so a seal of one row is never
another's) and OVMF, which measures (§2); `--kernel-profile max`, x86-64 KVM.

| What | Expected | Control |
|---|---|---|
| **The measurement**: `tpmd` prints PCR 9; xtask computes it from the image's kernel, command line, description and manager | equal; the loader's line with its ticks | a loader that skips the description's event: not equal (*FIRED*) |
| **R2 for the TPM**: a root Linux program finds no `/dev/tpm0`, `/dev/tpmrm0` or `/sys/class/tpm`; makes `c 10 224` and opens it; reads `0xfed40000` through `/dev/mem`; each refused or absent | no TPM command reaches swtpm but `tpmd`'s (swtpm's command count against `tpmd`'s) | the same image with a route to the TPM's page for the Linux side (`/dev/tpm-test`, the control's run only): the program unseals the holder's slot in the same boot (*FIRED*: the policy alone does not stop it, §3) |
| **One holder**: another app's unit holds no `tpm` end (its handle table); the holder's child in another job sends `UNSEAL`, answered `EACCES`; the checker refuses two links to one slot | each | K6's check removed: the child gets the bytes (*FIRED*); each checker refusal removed |
| **Provisioning, then use**: boot 1 finds `empty`, seals, prints a request; the row signs it with a test CA, adds the chain as a public file; boot 2 unseals and serves a TLS handshake whose key matches | both boots' lines | the public file's leaf for another key: the holder refuses to serve |
| **Mismatch**: boot 3 with one byte of the description changed (a test row's name) | `not released`, the three PCRs said, nothing deleted | the policy's PCR 9 left out: boot 3 unseals (*FIRED*) |
| **Replace**: boot 4 with `replace-sealed-0` | a new key sealed, said | |
| Unchanged | `test-boot` (default), `test-first-processes`, `test-n150 --kernel-profile max` | |

**R2's pass-through control (ledger 11847, OK IF P1-P5; amended by 12038 A1-A3 and B1-B4,
12057 C1-C3).** What it shows: §3's policy does not stop software of a matching boot that reaches
the TPM; R2's refusals are what hold. So the control gives the Linux side a route to the TPM,
unseals the holder's slot in the same boot, and R2's row must then fail. `devmgr` still never gets
the node: the route is the Linux personality's own.

* *What linuxd holds (B1).* Under `personality=user` the devfs is `linuxd`'s, a ring-3 process
  whose table is `partition_start`'s alone (`Made::finish`, which writes `asked::Numbers::never` as 0 over whatever the manager has there), held to `first_rows::LINUXD` at the kernel's
  hand: no device kind at all. Devices reach it as facts and as `devmgr` drivers' channels.
* *The plant, whole (12057 C1, C2; 11860 S1-S3's form).* A never-landed side commit holds the
  item's two hunks: `LINUXD` gains a `DeviceKept` row (`MANAGE`, at most 1), and `boot_page` gives
  the TPM's node into `BootPage::tpm_test`, while the manager keeps its own handle for the TPM
  row. `check-first-rows.py` fails on that commit (the design's row has no such kind). The gate's
  one plant, on that commit, is `R2_PASSTHROUGH: bool = false` to `true` in
  `fs::tpm_test`; a host test of xtask (`the_landed_r2_passthrough_is_false`) fails on it, so no
  planted tree lands. The record names the side commit, its parent and the plant.
* *The node.* `/dev/tpm-test` (c 10 240, root's, 0600): `pread`/`pwrite` of one aligned 32-bit
  word at an offset inside the TPM's one page, made by `linuxd` on its own uncached mapping of the
  node's aperture 0 (`io_mapping_create`); any other offset, length or alignment is `EINVAL`, and
  there is no `mmap`. It exists only when `R2_PASSTHROUGH` is true and the boot page names a
  handle (`lift::tpm_test_published`, host test
  `tpm_test_is_never_published_while_the_constant_is_false`); otherwise its name and its number
  are `ENOENT`. The landed kernel writes 0 in the field.
* *The Linux side, and when (P2).* `tpm-r2-unseal` (`src/tests/tpm-r2-unseal`), a static root
  program, drives CRB on locality 0 through the node with `ferrix-tpm2`'s own `Crb` and `Tpm`,
  sending what `tpmd` sends for an unseal of slot 0 (`StartAuthSession`, `PolicyPCR` over 4, 7 and
  9, `Unseal` of 0x8100FF00), and says one line: the secret's SHA-256's first bytes, or why it was
  refused. The row types it at the shell as R2's `passthrough` ask, after the holder's seal and
  its child's answer, so `tpmd` is idle. In the real run it can only be refused ("no node") and
  must exit non-zero. The control's expected text is the digest judge's line, that the program's
  digest equals the holder's, and nothing else.
* *The same judges in both runs (P3).* R2 and its control share one judge: the Linux side's
  refusals, the digest comparison, and the count. The count: swtpm logs one `SWTPM_IO_Read` line
  per command at log level 20; the row counts them when the kernel's first line is said (the
  baseline: firmware's and the loader's commands, all made before the loader left boot services)
  and again at the end, and the difference must equal `tpmd`'s last "commands started at the TPM
  so far" line. Host tests of the count judge: equal passes, one more or one fewer fails
  (`tpm_rows`' `the_count_judge_wants_tpmds_commands_alone`).
* *Never in a profile's image (A3).* Every initramfs build calls
  `tpm_rows::refuse_unseal_program`, which refuses `bin/tpm-r2-unseal`, or any file holding the
  program's unsealed line, unless `test-tpm-r2` is building the image; nothing else sets the
  allowance. Host test: `the_unseal_program_is_refused_outside_its_row`.
* *Test code, and what it verifies (P5).* The node and the program are test code: outside the
  item, outside the coverage evidence and outside every profile's lists. R2's row and its control
  name L.device.91 and ledger 11581 R2, and the row carries `Verifies: L.device.91`.

The N150 (the customer allows TPM tests on it, `TPM2_Clear` excepted; each box run with the
coordinator's OK and its plan): the measurement row, provisioning and mismatch, and the times of
§10 read on its PTT. Its TPM state is the machine's (11632 T6): each run's plan names the
persistent handle it writes before it runs, and how it is evicted (`TPM2_EvictControl`) when the
test is done, so the TPM is left as found but for what the operator keeps; no `TPM2_Clear`, no
hierarchy authorisation changed, no NV index defined but §14's epoch counter at 0x0180FF00, the one
the customer allowed (2026-12-11), which is never undefined.

## 10. Measured on swtpm, for the choice the customer made

`d11k-scratch/d11k-tpmbench.py` (raw TPM 2.0 commands over swtpm's socket, no tools), on the gate
host, swtpm 0.10.1, host load 16.66 at the run (`d11k-tpmbench-1.txt`):

| Operation | Median | n |
|---|---|---|
| `TPM2_Sign`, ECDSA P-256, SHA-256 | 0.367 ms | 200 |
| `Load`, `StartAuthSession`, `PolicyPCR`, `Unseal` (a start's unseal) | 0.079 ms | 50 |
| `CreatePrimary`, ECC P-256 | 0.356 ms | 10 |
| `GetRandom`, 32 bytes | 0.011 ms | 200 |
| software ECDSA P-256 sign (OpenSSL through Python's `cryptography`), same host | 0.019 ms | 2000 |

swtpm is libtpms, the TPM reference code, on the host's processor: these say what the commands cost there,
nothing about a firmware TPM. **The N150's PTT is unmeasured**; it runs in the chipset's own
engine, and its figures are read on the box (§9) before anything cites them. A key kept in the TPM
would put that unmeasured figure, and a policy session, into every handshake; unsealing once per
start puts it into the start alone.

## 11. Points, against NS-13's 10

| Piece | Points (guesses) |
|---|---|
| The loader's measurement (TCG2 binding, the event list in `ferrix-boot-policy`, every boot path, its line) | 4 |
| The kernel's `TPM2` finder, the `TREE_TPM_CRB` node, `KIND_TPM`, `ROLE_TPM`, the filter, the boot-authority service's row, both parsers, the checker | 5 |
| `tpmd`: CRB, the command subset, bounded parsing, host tests against recorded transcripts, a fuzz target | 8 |
| The `tpm` link with NS-4a (the manager's part, K6 checks) and the client crate | 3 |
| Public data files (no digest, read-only, `public` rows only, the checker) | 2 |
| xtask: swtpm-backed rows, the PCR 9 computation, the rows and controls of §9 | 5 |
| Requirements, ids, BOOT-AUTHORITY and SIGNING edits | 2 |
| **MVP** | **29** |

So the MVP's key storage costs about 19 points more than NS-13's 10. Of the parked
BTRFSD-GRANTS (ledger 11609, OK IF E1-E6): the withholding of secrets volumes, zero-on-free and the
per-client bounds are NS-7b's whenever `btrfsd` serves a second client (a content volume, a
service's own data); none is needed for this design, and the TPM path reuses its E1 (link ends only
from the manager's attested channel) and G.5 (K6 per message) unchanged.

## 12. Questions, answered

* **Q1** (the measured set, PCR 0-2 left out): accepted, ledger 11632, with T1-T3.
* **Q2** (`tpmd` QM, the item holding the finder, filter, row, checker and the loader's event
  list, each with requirements and ids before code): accepted, ledger 11632, with T4.
* **Q3** (public data files for the certificate): ruled by the product owner, agreed in 11632 with
  T5.
* **Q4** (an update in the MVP): a re-provisioning, `PolicyAuthorize` after the MVP; answered in
  the customer's stead, overnight and reversible (11632).

## 13. Where it stands

* 2026-12-11: this note, f41672b47 on `wip/d11k-tpm-sealed-keys`, reviewed as a design: **ledger
  11632, OK IF T1-T6**. T1 (§3's dependence on §4 and the IOMMU), T4 (the aperture, locality 0),
  T5 (public data files, the replace marker) and T6 (the TPM's state) are folded in above; T2 (the
  command line's bytes) and T3 (the initramfs files, and the check that holds the list) are written
  in §3 and owed in code before the loader's and the kernel's code. Ids are reserved before item
  code.
* 2026-12-11: the item's half (the kernel's node and filter, the manager's TPM row and grants) on
  `develop` at 4fe02eea9, ledger 11680; its first row, `test-tpm-node` (the node at the control
  area's page, kept from `devmgr`, mapped by `tpmd`).
* §9's one-holder row is `test-tpm-holder`: an app's `[[service.tpm]]` is rendered by the
  manifest's generator (the TPM row first, and a `tpm` link named `tpm<slot>`), its unit seals
  and unseals its slot, its child in a job of its own is refused by `tpmd`, and another app's
  unit holds no `tpm` end; control: `tpmd`'s job check removed, the child gets the slot's bytes.
  The checker's refusal of two links to one slot is its self-test's plant.
* The loader's events (H.SIGN.8, L.bootpolicy.13-17): `ferrix-boot-policy`'s `measurements`
  gives the four events, the loader extends PCR 9 with them through `HashLogExtendEvent` just
  before it hands over and says so on its boot line (or says why not, and starts the kernel).
  The measurement row is folded into `test-tpm-holder`: the PCR 9 `tpmd` reads equals `tpm_pcr`'s
  own computation from the image's kernel and archive. Owed: R2 and its pass-through control,
  provisioning, mismatch and replace.

## 14. Seals that survive updates (NS-14, design before code; ledger 11973 U1-U5)

The customer wants to change the image (content, configuration, kernel, description, manager)
without re-keying (§3's "after the MVP"; 11803's note). PCR 9 stops being named in the seal; an
operator's **update key** approves each image's PCR 9 instead.

**The object's policy (U1).** `TPM2_PolicyAuthorize(keySign = the update key's name, policyRef)`
followed by `TPM2_PolicyPCR` over PCR 4 and 7 with the values read when the object is sealed:
authPolicy = H(H(H(0^32 ‖ CC_PolicyAuthorize ‖ keyName) ‖ policyRef) ‖ CC_PolicyPCR ‖ sel(4, 7) ‖
H(PCR 4 ‖ PCR 7)). PCR 4 (the loader, as firmware measures it) and PCR 7 (Secure Boot's state and
keys) are enforced as today, by the TPM, with nothing computed offline: **a firmware, loader or
Secure Boot change still means re-provisioning** (§6's replace marker), as in the MVP. `policyRef`
names the slot alone (`ferrix ns14 slot <n>`, so one slot's approval cannot open another's): it is
hashed into the object's policy at sealing, so nothing in it may change later (ledger 11984 D1).

**PCR 4 is bound by `PolicyPCR`, so the loader's bytes are part of the key (2026-12-11, the
N150).** Any change to `ferrix.efi`, even with its source unchanged, changes PCR 4, and the TPM then
refuses the unseal (`fg-keys`: "slot 0 holds a key this boot's PCRs do not release"); no approval
can help, since the approval covers PCR 9 alone. Until 2026-12-11 the loader was not reproducible:
lld-link's `/Brepro` signature hashed the PDB, which names the target directory's absolute paths,
so the same tree built in two gate slots gave two loaders (f0880b84 and c2be6d36 on the N150, the
COFF timestamp and the CodeView signature alone differing). The loader now links with
`/DEBUG:NONE` (`src/boot/common/uefi/build.rs`), and `cargo xtask loader-repro` builds it twice into
two target directories and requires the same bytes (its control, the flag removed, fails with the
offsets above). What follows from it:
* A rebuild of an unchanged loader keeps PCR 4, and with it the key.
* **A real loader change (its source, its dependencies, the toolchain or its link flags) still
  needs a re-key**: re-provisioning by §6's replace marker, as the MVP. The first image built after
  the `/DEBUG:NONE` change is such a change for every box sealed before it.
* Moving PCR 4 under `PolicyAuthorize` as PCR 9 is (an approval naming the loader's PCR 4 too)
  would let a signed loader update keep the key; it would also let the update key, not the
  firmware's measurement alone, vouch for the code that measures PCR 9. Left for the consultant;
  not changed here.

**The approval (U1, U4; ledger 11984 D1).** A policy digest over the epoch and **PCR 9 alone**:
A = H(H(0^32 ‖ CC_PolicyNV ‖ H(E ‖ offset 0 ‖ TPM_EO_UNSIGNED_LE) ‖ the counter's name) ‖
CC_PolicyPCR ‖ sel(9) ‖ H(PCR 9)), that is `PolicyNV` (the counter, operand the approval's epoch
E, "counter ≤ E") then `PolicyPCR` over 9, PCR 9 computed offline from the image's own files by
`tpm-pcr9` (§3, the double hash); and the update key's ECDSA signature over H(A ‖ policyRef). It is
a public handed file of the holder's row, `approve-slot-<n>` (T5: named in the description, its
bytes outside PCR 9, so a new approval does not itself change PCR 9), carrying: format version,
slot, epoch E, A, the key's public point (x, y) and the signature (r, s). It is trusted only
through the TPM's ticket: `tpmd` and the holder only pass it along. `cargo xtask tpm-approve
--from <ESP> --epoch <E> --key <key>` writes it, the counter's name computed from its fixed
public area (D2).

**Unseal.** `tpmd`, given the approval in the holder's `UNSEAL` (from the holder's request, never
from the archive, as the replace marker comes): a policy session; `PolicyNV` on the counter with
the approval's epoch (fails once the counter is past E); `PolicyPCR` over 9 (the session's digest
is now this boot's A); `LoadExternal` of the update key's public point **into the owner hierarchy**
(D3: a key loaded into the null hierarchy gets a null ticket from `VerifySignature`, which
`PolicyAuthorize` refuses); `VerifySignature` of H(A ‖ policyRef), which gives a ticket only for
that key's signature; `PolicyAuthorize(A, policyRef, keyName, ticket)`, which succeeds only when
the session's digest is the approved A; `PolicyPCR` over 4 and 7; `Unseal`. The TPM makes every
check; `tpmd` holds no signature code. **Fails closed (U4):** an approval missing, malformed, signed by another key, of another image's
PCR 9, of another slot or (U2) another epoch, or PCR 4 or 7 changed: the TPM refuses, `tpmd`
answers `NotReleased`, says which step refused, and nothing is deleted.

**Rollback (U2: the customer chose an epoch the TPM enforces, 2026-12-11; ledger 11984 D1, D2).**
An approval names its epoch E inside A (above), and the TPM compares it with a **monotonic NV
counter**: raising the counter past E withdraws every image approved for E or before, which then
answers "not released" with nothing deleted; an approval for the new epoch unseals.
The counter (D2): an NV index of type `TPMA_NV_COUNTER`, defined by `tpmd` at provisioning in the
owner range at **0x0180FF00** (beside the slots' persistent handles), name algorithm SHA-256, eight
bytes; `OWNERWRITE` (only `tpmd`, holding the owner's empty authorisation, increments it, at the
operator's request), `AUTHREAD` with an empty auth value (any policy session may read it through
`PolicyNV`), `NO_DA`; no `POLICYDELETE` and Ferrix never undefines it. `tpmd` increments it once
right after defining it, so `TPMA_NV_WRITTEN` is set and its name, which every approval names, is
fixed from then on. A counter index cannot be rolled back by deleting and redefining it: the TPM
2.0 Library Specification (Part 1, the clause on NV counter indices) has a newly defined counter
start at the highest count any counter index on that TPM has held: TPM 2.0 Library Part 1,
clause 37.2.6.3 "NV Counter Index" (the same number in revisions 1.59 and 1.83): on the first
`TPM2_NV_Increment` "the TPM will initialize the 8-octet counter value such that the first
increment will set a value that is greater than any value that a counter Index with the same
Name has had over the lifetime of the TPM", and its NOTE 4, "a counter with a particular Name
cannot be rolled back by deleting it and redefining it". `ferrix-tpm2`'s swtpm case
`a_counter_undefined_and_defined_again_does_not_go_back` shows it (incremented four times,
undefined, defined again: its first increment reads above the old count). On the N150 this is the one NV index the customer allowed (2026-12-11), at 0x0180FF00;
§9's "no NV index defined" now reads "this one alone". Not taken: a stated residual with no
revocation.

**The update key (U3).** ECDSA P-256 with SHA-256 (the TPM verifies that; it cannot verify a
post-quantum or hybrid signature; the customer accepts P-256 for now, and post-quantum approvals
are a future item). It lives off the build host, CI,
every repository and every device; images carry only its public point. The MVP's rows use a
named **test key**, committed with the rows and refused under any claim: `tpm-approve` and the
image build refuse its public point in a profile that carries a claim (as the development slot
anchor is, `signing-anchors`). The release key is held offline on nazuna under `~/.local/share/ferrix` (outside any repository),
a hardware token later (the customer, 2026-12-11): a PEM file such as
`~/.local/share/ferrix/keys/tpm-update.pem`, made once with `openssl ecparam -name prime256v1
-genkey -noout -out <file>` on nazuna. Ferrix never creates it. `tpm-approve` calls `openssl` to
sign, so the private key never enters xtask's memory.

**Moving the N150 (U5).** Its slot was sealed under §3's PolicyPCR; it moves by **re-provisioning
once** (the replace marker, a new key, a new certificate) into the new policy. After that, an
image that changes only what PCR 9 covers needs an approval, not a new key.

**What changes.** `ferrix-tpm2` (QM, not item): `LoadExternal`, `VerifySignature`,
`PolicyAuthorize`, `PolicyGetDigest` (and `PolicyNV`, `NV_DefineSpace`, `NV_Increment` under
U2 (a)) builders with host tests, and sealing under an authPolicy; `ferrix-tpmlink`: `SEAL`'s
update key, `UNSEAL`'s approval (the request bound grows); `tpmd`, `tpm-probe`; xtask
`tpm-approve` and the test key's refusal. No loader or kernel change: §3's measurement stands
and the item is untouched.

**Rows and controls (U4, ledger 11984 D5; QEMU and one swtpm).** Boot image A: `tpmd` defines
and increments the counter, the holder seals under the update key's policy (the test key).
Boot B, another description (a changed data file, a renamed row), with its approval for epoch E
(the counter's value): the same secret unseals. Refused, each with nothing deleted: B with A's
approval (another image's PCR 9), B's approval signed by another key, another slot's
`policyRef`; then the counter is incremented once: B's approval for E is refused, and a new
approval for E+1 unseals. Host cases on swtpm: the update key loaded into the null hierarchy
gives a ticket `PolicyAuthorize` refuses, into the owner hierarchy one it takes (D3); a counter
undefined and redefined reads at least its old count (D2). Controls: the row's approval built
without `PolicyNV` (and the object's policy to match), so the old epoch unseals after the
increment (D5); B's approval swapped for A's planted in xtask, failing the "same secret" line;
and `tpmd` planted to skip `PolicyAuthorize`, which the TPM then refuses at `Unseal`.

**As built (NS-14 code, agent d11v, 2026-12-11).** What the design left to the code:

* *The key reaches `tpmd`* in the holder's `SEAL` (the link's `FLAG_UPDATE_KEY`, x and y before
  the secret). The holder reads it from a handed **data** file (`FXUPDKEY`, x, y): its digest is
  in the description, so PCR 9 covers which key a new seal is made under; the approval is a
  **public** file, outside PCR 9 (T5), which the row checks (the image written with a stand-in
  approval and with the real one has one PCR 9). `policyRef` is `ferrix ns14 slot <n>`, made by
  `tpmd` from the link's slot, never taken from the approval.
* *The counter* is defined (and incremented once) by `tpmd` at the first `SEAL` under a key,
  not at every start; `STATE` says its value. *Raising it* is the holder's `RAISE_EPOCH(to)`,
  asked when it is handed the operator's public marker `ferrix raise-epoch <N>`: done when the
  counter is at N, one increment when it is at N-1, refused otherwise, so a marker left in later
  images is harmless and no request can raise it by more than one step.
  **Residual (ledger 12005 L3):** there is one counter per machine, so a compromised holder of
  any slot, or anyone who can change an image's public raise marker, raises it and withdraws
  every slot's approvals until approvals for the new epoch are signed. That is denial of service
  only: a raised epoch releases nothing, and no secret is deleted.
* *Failing closed*: `ferrix_tpm2::Error::Withheld(step)` names the TPM's refusal (`Epoch`,
  `Key`, `Signature`, `Authorize`, `Pcrs`, `Unseal`); `tpmd` answers `NotReleased`, says the step
  and deletes nothing. A malformed approval is `NotReleased` before any command.
* *Commands*: `TPM2_LoadExternal` (public area alone, owner hierarchy), `VerifySignature`,
  `PolicyAuthorize`, `PolicyNV` (`TPM_EO_UNSIGNED_LE`, offset 0, the counter's eight bytes),
  `NV_DefineSpace`, `NV_Increment`, `NV_Read`; `NV_UndefineSpace` only in the swtpm case. The
  digests (`ferrix_tpm2::policy`) are shared by `tpmd` and `tpm-approve`, and checked against
  values worked out apart with Python's `hashlib`, and on swtpm.
* *Rows*: host cases on swtpm (`ferrix-tpm2/tests/swtpm.rs`): the whole sequence with A, B,
  another key, another slot, a point off the curve, PCR 4 changed, the null hierarchy's ticket
  refused (D3), an old epoch refused and the next unsealed (D5); the counter's redefinition (D2).
  The QEMU row `test-tpm-update --kernel-profile max` boots seven images on one swtpm (its doc
  comment lists them). Controls (D5): `EPOCH_IN_APPROVAL` planted false (the approval and
  `tpmd`'s sequence without `PolicyNV`): the old epoch unseals; B's approval swapped for A's in
  the row; `tpmd`'s `PolicyAuthorize` skipped: the TPM refuses at `Unseal`.

