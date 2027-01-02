# Boot authority: who the kernel starts, and with what

`docs/MICROKERNEL.md` §5, §6.3 and §8's M5: under `personality=user` the kernel starts
one program from the initramfs by name, the **partition manager**, and whatever
the manager then asks for: **devmgr** (since 2027-01-02, `FIRST-PROCESS.md` §9.3) and the partitions, **`linuxd`**'s the
first (since 2027-01-01, §3; before, it started both by name), each with exactly the handles of §5's table, so that a safety partition's authority never
passes through init, `linuxd` or devmgr, and device authority never through init or `linuxd`.
Ids from mk-authority's block: L.object.320-328. Native calls 0x10C3-0x10C5. Panic codes
FX-0952-0954. Everything here is `#[cfg(ferrix_personality = "user")]`, not `ferrix_load_built = "none"`, which `personality=none`
also sets (BA.1): `present` and `desktop` build none of it.

**Where it stands:** ledger 5896 **OK IF BA.1-BA.13**, 6564 **OK IF Y.1-Y.8**. This commit, in mk-lift's landing on x86_64 under KVM (`personality=user` does not yet build on aarch64): the manager when a description says (since 2026-12-31 on every boot, `FIRST-PROCESS.md` step 1, ledger 12886), devmgr on its own measured host with a measured drivers' job, then `linuxd`; each with its row (`boot-authority`, `Rows::judge` at each start, L.object.321); a description's filter; each one's death. **Later landings:** K14 §5's grant (so a device with `FLAG_NEEDS_CERTIFIED` stops the boot here, Y.1), `btrfsd`, `netd` and further partitions, M6's cuts, K16.

**Owed:**
* **`linuxd` is neither measured nor sealed (Y.2):** its job is plain and its image is loaded from the archive with no seal or digest, against §1 and K14 §3, since it is the QM personality and builds its programs' code at run time on purpose. Until a BACKLOG row decides, a compromised program in `linuxd` can map new code there; nothing of a safety partition's is in its reach. devmgr's job is measured and not sealed.
* **BA.3 (ledger 6343):** The linked `partition-devices` service selects a node through `PartitionDevices`. The kernel supplies topology facts and retains the selected node. PCI matches location, vendor and device. A device that reaches memory needs a domain of its own, which is the proof that nothing shares its requester id, so that BA.10's listed-driver admission has no held PCI user. It must be alone on its bus and directly below a root port that confines it by its access control services, with every other device below a port confined too (L.iommu.121). Inside the root complex: AoU-45. A tree device is refused outright until D4's closure is read.
* **BA.7:** `linuxd` holds no audit-read handle here, so FAU_SAR.2 holds by nobody reading and FAU_SAR.1 is unmet in this shape: a BACKLOG row. Nothing in the initramfs VMO it holds is a secret.
* **BA.9:** `ferrix-cpio` and `ferrix-partition-held` are in the manifest (`ferrix-partition-desc`, the description's parser, was until 2027-01-02; no kernel links it since, `FIRST-PROCESS.md` §9.4); `partmgr` since 2027-01-01, at level none (`FIRST-PROCESS.md` §3.6, FP.14); `rt` and the process builder wait for M7's document set, as `btrfsd`'s do. BACKLOG row.
* The bootstrap channel is the means by which a first process is told, and not a holding: `Rows::judge` does not see it.

Built on: K2 (spaces), K8 (BIND_DOMAIN, explicit nodes), K14 §2-§4 (sealing, measured spaces),
K15 (`PROCESS_MAKE`/`PROCESS_RUN`, `ferrix-process-builder`, mk-m2's), and mk-lift's first-image
loader (`first_image.rs`, `native_host.rs`, M5-LIFT.md §2, §6), whose "starts `linuxd` alone"
this replaces. The kernel keeps **one** loader: M5-LIFT's and K15's "for the first images".

## 1. The start, in order

After stage checks, memory, processors and the scheduler; in `main.rs`, replacing `devmgr::start`
and `init::run` under this cfg (`boot_authority::start`, item ring):

1. **Read the archive.** The initramfs as the loader delivered it (`A.FIRMWARE`, V-12), through
   `ferrix-cpio`'s read-only walk (already fuzzed; no VFS), stated bounds. `/sbin/partmgr`,
   the image of `devmgr` and of each partition asked for, `/lib/drivers/MANIFEST` and each driver it names,
   `etc/ferrix/partitions`, `.ferrix/certified`, `.ferrix/init/{program,script,commands}`.
2. **Seal.** Each image and the description into an anonymous VMO, sealed by `Vmo::seal` (K14).
   Over `SEAL_MAX_PAGES` fails the build (xtask) long before here; here it stops the boot.
3. **Three jobs**, children of the kernel's root, each **measured** and **sealed** (`H.OBJ.22`):
   `partitions`, `drivers`, `linux`. Their reservations (K12) come from the description for the
   first, and the rest of memory is the others' limit as today.
4. **Start the partition manager first**, with every device the description lists (§2), and wait for its READY message (bounded, as devmgr's
   REPORT), so a safety partition's devices are claimed before there is a devmgr. Before READY it may ask once for what it needs
   (`FIRST-PROCESS.md` §9.4, L.object.448): the promise, files sealed, a file server's channels, network pairs. On every boot
   (2026-12-31, `FIRST-PROCESS.md` §5, step 1): with no description the kernel says so in the first
   message, the manager has two handles and needs nothing; an image with no `/sbin/partmgr` stops.
5. **Tell the manager of the machine and take its one request** (`partition_start.rs`, `FIRST-PROCESS.md` §3.1, L.object.438,
   439): `devmgr`'s image and the partitions. Whoever is named as `devmgr` is given every device but those of §2, so the name is authority: it is
   the manager's to say, and the image is the archive's, sealed, measured, and its digest said (K14's, `check-partitions.py`'s `sha256-k14`: over the
   length and the whole pages, so `sha256sum` of the file is another).
6. **Make them, seal, and start them** (L.object.440-446), with the handles of §3. `devmgr` is made first, its jobs' promises before the rest of
   memory is the machine's partition's: DEVICES carries every node **except** the ones §2 hands to the manager, plus the debug log's
   handle and the cores' channel. The kernel waits for no REPORT: its old end goes to `linuxd`, and the device cores'
   channel with it (*Retired calls*: `CORE_OPEN`, `ferrix-devmgr-proto`). The watch on it is registered before the start. After the seal
   `devmgr` starts, then the partitions, the first the machine's own, which runs `linuxd`, whose first program is init.
7. **The kernel's watch**: §4.

A failure at 1-3, or a first process that does not start, is a stage panic: nothing on this machine can run. It is `FX-0953` for whatever fails before the
manager runs once the archive reads whole (the description's table, the builder's word on it, no memory or promise, a manager that does not load), and `FX-0952` for a damaged
archive and for all that comes after. Each first process is started by the first-image loader into a fresh measured
space, recording its digest (K14 §4); its `grant_starter` is true (K14 §5).

## 2. Which device goes where

`etc/ferrix/partitions` names each safety partition's devices by location (PCI BDF, or tree path and
`compatible`). The kernel reads **only** that list from the description, a table of its own behind the header (`ferrix-partition-held`, §5),
takes every node on it before the manager runs, and at step 5 leaves those nodes out of DEVICES: the filter is the kernel's, so devmgr never holds
them, whatever devmgr does. A name matching no node stops the boot (`FX-0953`): a safety partition
is not started short of its device. So does a device listed twice: two handles of it would be two holders. Handles to them go to the manager as K8's kept handles
(`KEPT_DEVICE_RIGHTS`: `BIND_DOMAIN`, `DUPLICATE`, `TRANSFER`). On a machine with no description the
list is empty and devmgr has everything. An `fs=server` image, so every ordinary `fast` and `max` one,
has a description with `btrfsd`'s row alone, and holds no device back either.

The rest of what the description says (budgets, images, restart rule, services, links) is the manager's to read: the
kernel looks at nothing behind the table.

## 3. What each is handed

Each first process gets a bootstrap channel whose first message is **BOOT-AUTHORITY**: magic `FXBA`,
version, a role, then a fixed table saying which handle slot is what. `ferrix-native-abi::first`.
The manager's says how many devices it carries and how long the description is, 0 for none (a VMO has whole pages, so a file cut short would read as one that ends in zeros); what memory linuxd's arena leaves to the manager and what it starts
(F-166) is in the answer to what it asks for.
This is §5's table, row by row:

| To | Handles |
|---|---|
| partition manager | before it runs: the description's sealed VMO; each listed device (K8's kept handle); its job (`JOB` + `RESERVE`, so K12's reservations are handed out from it); the debug log's write handle. Once it has asked (L.object.448): each file it named as a sealed VMO, a file server's two channels, each unit's network end. No kind is in both, so its row's numbers hold for the two together. K9's windows when K9 lands |
| devmgr | DEVICES, unchanged but for §2's filter and K8's flag; driver images sealed (K14.12); the `drivers` job; a channel to `linuxd` (§5 of `MICROKERNEL.md`, the end `linuxd`'s `/dev` service and the block driver's protocol use); the debug log's write handle |
| `linuxd` | init's three inputs as read-only VMOs, **read by the kernel** from `.ferrix/init/*` (`init.rs`, so L.init.2 stays the kernel's); the initramfs as a read-only VMO; the `linux` job; the audit-read handle pid 1 holds today, which `linuxd` moves into init's private table (K11) and holds no use of itself; the channel's other end to devmgr; the time page's VMO; the debug log's write handle; the command line |

**No process gets the root job.** No handle goes to more than its row. A first process that needs to
start a child starts it in its own job, by K15.

**The debug log's handle** is a new small object: `Object::DebugLog`, one per kernel, rights
`WRITE | TRANSFER | DUPLICATE` (the manager's with `READ` too, below), and **`DEBUG_WRITE` (0x10B0): `(log, *bytes, len)`**, needing
`WRITE`, bounded per call and rate-limited (a line prefix naming the process; bytes the console's
filter passes). 0x10C3 is `DEVICE_SERVED` (ledger 6542, R9); the one debug log is this call. A driver gets a duplicate from devmgr; a Linux program never does.

**`DEBUG_READ` (0x10B1): `(log, seq, *bytes, len)`**, needing `READ`, answers one line of the kernel
log: its number, when it began, its whole length, its priority and its text (`types::LogLine`). Facility
0 is the kernel's own word: a measured program's line, which the kernel prefixes with the process's
number and keeps to one line whatever it holds, among them. What an unmeasured program prints, `linuxd`'s and so every Linux program's, has
facility 1, so it cannot be taken for the kernel's. The manager alone is given `READ`, and hands it on
to the one unit a description's `log` link names (`LogReader`, L.object.435, L.object.436).

**The time page's VMO**: `TIME_PAGE` as a handle in the table, read-only, so `linuxd` needs no call.
M5-LIFT's 0x10B7 is withdrawn before release, agreed by reading mk-lift's branch (BA.9).

**The rows are one const table in the kernel per role, and handles are built from it, so the check reads the real source (BA.5).**
The linked service in `src/kernel/services/boot-authority/lib.rs` holds them.
`src/kernel/core/first_rows.rs` selects the grant tables and classifies each object for `BootAuthority::judge`.
`MANY` is the channel handle limit. `MANAGER_CHANNELS` is two plus `netd`'s further ends. Every right given is that table's, in a const expression, so that a kind outside the row does not
compile; `check-first-rows.py` holds the source's tables to this one and each start site to the source's. The row for a further partition
comes from M8 (N.9). What a role is given today (the prose table above says what is still owed: init's inputs, audit-read, the time page):

| Role | Kind | Rights | Maximum |
|---|---|---|---|
| `MANAGER` | `Job` | `Rights::JOB` | `1` |
| `MANAGER` | `DebugLog` | `LOG_TO_PASS_ON_AND_READ` | `1` |
| `MANAGER` | `Description` | `Rights(Rights::READ.0 | Rights::MAP.0 | Rights::TRANSFER.0)` | `1` |
| `MANAGER` | `Image` | `IMAGE_RIGHTS` | `MANY` |
| `MANAGER` | `Handed` | `HANDED_IMAGE_RIGHTS` | `MANY` |
| `MANAGER` | `Data` | `HANDED_DATA_RIGHTS` | `MANY` |
| `MANAGER` | `DeviceKept` | `Self::KEPT_DEVICE_RIGHTS` | `MANY` |
| `MANAGER` | `Channel` | `Rights::CHANNEL` | `MANAGER_CHANNELS` |
| `DEVMGR` | `Job` | `Self::DRIVERS_JOB` | `1` |
| `DEVMGR` | `DebugLog` | `LOG_TO_PASS_ON` | `1` |
| `DEVMGR` | `Image` | `IMAGE_RIGHTS` | `MANY` |
| `DEVMGR` | `DeviceGiven` | `Self::GIVEN_DEVICE_RIGHTS` | `MANY` |
| `DEVMGR` | `DeviceKept` | `Self::KEPT_DEVICE_RIGHTS` | `MANY` |
| `DEVMGR` | `Channel` | `Rights::CHANNEL` | `3` |
| `LINUXD` | `Job` | `Rights::JOB` | `1` |
| `LINUXD` | `DebugLog` | `LOG_TO_PASS_ON` | `1` |
| `LINUXD` | `Region` | `Rights::REGION` | `1` |
| `LINUXD` | `Archive` | `ARCHIVE` | `1` |
| `LINUXD` | `Console` | `Rights(Rights::READ.0 | Rights::DUPLICATE.0 | Rights::TRANSFER.0)` | `1` |
| `LINUXD` | `Channel` | `Rights::CHANNEL` | `4` |
| `FURTHER` | `Job` | `Rights::JOB` | `1` |
| `FURTHER` | `DebugLog` | `Rights::WRITE` | `1` |
| `FURTHER` | `Region` | `Rights::REGION` | `1` |
| `FURTHER` | `Archive` | `ARCHIVE` | `1` |
| `FURTHER` | `Channel` | `Rights::CHANNEL` | `1` |
| `SERVICE` | `Job` | `Rights::JOB` | `1` |
| `SERVICE` | `DebugLog` | `UNIT_LOG_RIGHTS` | `1` |
| `SERVICE` | `LogReader` | `UNIT_LOG_READER_RIGHTS` | `1` |
| `SERVICE` | `Image` | `IMAGE_RIGHTS` | `4` |
| `SERVICE` | `Data` | `UNIT_DATA_RIGHTS` | `4` |
| `SERVICE` | `Channel` | `Rights::CHANNEL` | `32` |
| `SERVICE` | `Network` | `UNIT_NET_RIGHTS` | `1` |
| `TPM` | `DebugLog` | `UNIT_LOG_RIGHTS` | `1` |
| `TPM` | `DeviceGiven` | `TPM_DEVICE_RIGHTS` | `1` |
| `TPM` | `Channel` | `Rights::CHANNEL` | `8` |

**`SERVICE`** (`docs/microkernel/NATIVE-SERVICES.md` §3.4, NS-4a; ledger 11563 D4) is what the
manager, not the kernel, hands each start of a native service's unit: a measured job of its own
(`JOB`, no `RESERVE`: its frames come from the partitions' promise, its row's limit set on the job),
the debug log with `UNIT_LOG_RIGHTS` (`WRITE | TRANSFER`: never duplicated), or for the one unit
the description's `log` link names `UNIT_LOG_READER_RIGHTS` in its place (`READ` besides), each image its row hands
it with `IMAGE_RIGHTS` and each data or public data file with `UNIT_DATA_RIGHTS` (`READ | MAP |
TRANSFER`: never written or executed; a public file is named without a digest, ledger 11632 T5),
four handed files at most, and an end of each of its row's `channel` links (at most 32), and
nothing else: no device, no root job, no other app's channel. The kernel hands the manager each handed
image as `Handed` (`HANDED_IMAGE_RIGHTS`: `IMAGE_RIGHTS` and `DUPLICATE`) and each data or public file
as `Data` (`HANDED_DATA_RIGHTS`: `READ | MAP | TRANSFER | DUPLICATE`, never `EXECUTE`, ledger 11656 H1),
so that the manager keeps it and gives each start a duplicate. The table is in the boot-authority service as the others are; the kernel judges
no unit's handles, so it is held from two sides: `check-first-rows.py` holds it to this table, and
`test-services`' units check their own start against it.

**`TPM`** (`docs/microkernel/TPM-SEALED-KEYS.md` §4; ledger 11632) is what the manager hands the
description's one TPM row, the TPM service: the debug log with `UNIT_LOG_RIGHTS`, the TPM's node with
`TPM_DEVICE_RIGHTS` (`MANAGE | TRANSFER`: to map its one window, moved only as it was given, never
duplicated or bound), and
one channel end for each unit's `tpm` link, at most eight, and nothing else: no job, no image. The
kernel hands the manager the TPM's node among its kept devices (`KEPT_DEVICE_RIGHTS`); the manager
binds no domain for it (it reaches no memory) and gives each start of the row a duplicate. The
kernel gives `devmgr` no TPM node, held or not. The row is held as `SERVICE`'s is: by
`check-first-rows.py` against this table, and by the TPM service's own start.

`DRIVERS_JOB` is `Rights::JOB`, with `RESERVE` under `kernel_memory=retyped` alone, for the jobs `devmgr` makes (K16 §4). Nothing but free memory bounds what a compromised `devmgr` promises, but it runs only once `linuxd`'s own is taken (since 2027-01-02; before, it started first): a QM denial on QM, no claim, K16.9.

**`linuxd`'s audit-read handle (BA.7):** it can read every audit record, safety partitions' included, on a promise outside the TSF. ST
FAU_SAR and AUDIT.md name the authorised reader under `max`, or the handle is filtered, with a V row. Nothing in the initramfs VMO is a
secret, stated.

## 4. If one of them dies

| Who | What the kernel does | Why |
|---|---|---|
| partition manager | safe state: the kernel's panic path, `FX-0954`, stated as the safe state in an AoU; a clean exit takes the same path (BA.8) | the supervisor of the safety partitions is gone, and K4's channels with it; nothing else may hold their authority. On a machine with no description too, which has a manager since 2026-12-31: it supervises nothing there yet, and is to be asked for `linuxd` (`FIRST-PROCESS.md`) |
| devmgr | its `drivers` job is killed. T0's quiesce is devmgr's own act, so the kernel does it: `disable_dma` per node, pin quarantine with no HELLO coming, bounded (BA.8). **No restart until K13**, a BACKLOG row: a line, and `linuxd` sees the channel close and its disk gone, answering `EIO` | the reference configuration "does not move to a devmgr the kernel does not start"; a kernel-driven restart is K13's row |
| `linuxd` | `linux` job killed (its programs with it, K13's row), the `onexit` policy decides (M5-LIFT §6.4) | §3's K13: a `linuxd` that dies takes its partition's programs with it |
| `ninit`, where the machine's row names it in `linuxd`'s place (`NINIT.md`) | the same: it is the machine's own partition. It ends with what `linuxd` ended with, a signal as 128 and its number; the record of a first process's end then names `ninit`, and a `linuxd` that faulted has its job's record (`JOB_KILLED`) besides | the partition is one, whoever of it is first |
| a native service's unit | nothing: the manager's watch. It kills every job of the unit's service and waits until each is empty, and only then, by the rows' one restart rule, starts every unit again, each `channel` link made anew; a service with no restart left is down until the five minutes its restarts are counted in are over, and is then started again; one whose job would not empty stays down; both said on the debug log (NS-4a, ledger 11581 R1). A start that failed is such an end, counted once, the units that did start ended with it, and the next start comes a second later (2027-01-02, `RECOVERY.md` RC-b0): so a service of several units whose rule is none stays down whole where one of them cannot start. A TPM link whose grant did not reach the TPM service fails no start: the unit finds its link's peer gone. A plain partition's failed start is the same, in the count of its row, but for one the manager could make no job for, which is a line. A file server is started once alone, since its channels go with its start. A partition stays down whose device's domain could not be bound; one bound already, or a device that reaches no memory, is no refusal (`fs-ctl-domain`: the first made a refusal, and the partition stays down). Before READY each service whose start failed can hold the manager for the 5 s a job has to empty, inside READY's 20 s: four such would stop the boot with `FX-0952`, on the safe side. **What the rate allows** (ledger 12933): a client that can end a unit ends its service 16 times in every 300 s and without end, about 4,600 times a day, each start at the same load address, and turns the audit ring over with it, which counts what it loses; and each end holds the manager, one thread, for up to the 5 s a job has to empty, with a safety partition's restart waiting behind it | a unit restarted beside what is left of its last start could reach a handle of it; the whole service is the unit of restart |

The watch is a kernel task on each process's exit, with a stated stack, charged to nothing, and writes
one audit record each (`FIRST_PROCESS_ENDED`).

The kernel's own loader is K14 §3's one named exception (ledger 6316 P1.3, L.object.334): "executable only from sealed" holds of what a program
asks for; a first process has no creator, so the kernel makes its pages anonymously from the sealed VMO's own bytes (`boot_authority::load_sealed`),
and the digest on its record is that VMO's.

## 5. The description, and who checks it

**Version 4, the one version** (2027-01-02, `FIRST-PROCESS.md` §9.4, ledger 12929): a 32-byte header with the partitions', the links' and the
devices' counts; **the device table**, every partition's devices in the rows' order, 112 bytes each; the partitions, each with a
service part (the app, the job's limit, up to 4 handed images with their digests, zero in a row that is no service) and the
number of the table's next devices that are its; and a links table (`channel` between two units of one app, `net` a unit's own
network link with its declared ports, `files` a unit's grant on the file server, `log`, `tpm`), each record 256 bytes, at most 32. One row
at most is the machine's own partition, `ROLE_MACHINE` (6): an image's path and its frames, or 0 for the rest, and no digest
(L.object.445). Any other version stops the boot, 1 to 3 among them: an image carries its description with the kernel and the
manager that read it. Every field and count is bounded in `ferrix-partition-desc`'s parser, each bound a refusal, the same bounds held apart by
`check-partitions.py` (its `--self-test` plants one breach of each, in `check`); the fuzz target `partition_desc` holds the
parser's properties, and that the kernel and the manager read the same devices.

**Who reads what.** The kernel reads the header and the device table with `ferrix-partition-held` (L.object.325), and the manager
the whole file with `ferrix-partition-desc`. What is wrong in the kernel's part stops the boot with `FX-0953`; what is wrong behind it the manager says in a
line, by the rule it breaks, and ends, which stops the machine with `FX-0954` (L.object.326). **What is lost by that for now:** the rules behind the table are
held by a program at level none, where the kernel held them before; §7 lists them.

**`etc/ferrix/partitions`**: magic `FXPD`, version, count, then per partition: name (32), image digest
(32), image path (64), reservation in pages, budget and window (K9, zero until it lands), restart rule
(never, or up to n), and up to 8 devices by `(kind, BDF or path hash and compatible)`. Fixed-width,
little-endian, no pointers, one parser in a no-std crate, `ferrix-partition-desc`, the manager's and the build's, host-tested and
fuzzed; free of allocation. Its ring: the manager's, none until F-132's evidence; the kernel's reader of the table, `ferrix-partition-held`, is **item**; `ferrix-cpio` and `ferrix-elf` enter the manifest at the
profile's level, the cpio walk being ring-0 parsing with its own requirement, check and control (BA.9). Each device carries a
`needs_certified` flag a description can add and never remove (BA.10).

**The generator is uncertified and the checker is qualified (§5's "the plan proposes the second")**:
`tools/common/gen/gen-partitions.py` writes it from a TOML, and `tools/common/check/check-partitions.py`,
written apart from the generator, parses it with its own code and the built images and refuses: a digest
that is not the image's; a device twice; a device the TOML's board has none of; a reservation over the
board's memory. T2 / TQL-5 for the checker, T3 is not claimed for the generator. The description is
security-policy data: `A.ADMIN` in the Security Target. The checker runs on the bytes in the built image, the build fails without it,
every refusal has a FIRED control, a TOOLS.md row at T2 / TQL-5; "written apart" means separate code, not F-27 independence (BA.11).

## 6. What `present` and `desktop` see

Nothing compiled (BA.1). `DebugLog` and `ferrix-partition-desc`'s lines run on a `personality=user` kernel; until its stage checks
run: host tests, the fuzz target and an owed BACKLOG row. The first-processes path is exercised by `test-first-processes` on a `--personality user`
image, in the gate table and judged by its own lines since this kernel prints `FERRIX-BOOT-UNCHECKED` (BA.13): all three up, a line from each with its
handle table checked by the program itself (a test image of the manager reads its table and asks the kernel what each handle is; test images never
ship), devmgr's drivers bound, `linuxd`'s hello, and then each refusal below.

## 7. Requirements

**H.DEV.12**: *device authority and safety-partition authority pass from the kernel to their holders directly.* **H.DEV.13**: *each first
process holds exactly its row, and none the root job.*

| Id | Rule | Check | Control |
|---|---|---|---|
| L.object.320 | the three start in order, each measured where its job is, narrowed by Y.2's head, with its image sealed and its digest on its record; a partition's image is one the manager asked for, and that its digest is its row's rests on the manager | `test-first-processes` reads `PROCESS_IMAGES` of its children from the manager, and asks each its table | a job left unmeasured: *a first process's job is not measured* |
| L.object.321 | each holds exactly §3's row: a test image in each role lists its handle table and each object's rights; what the manager is given once it runs is held to its row before it is sent, once | the table compared with §3 | one more handle given: *a first process holds a handle its row does not name* |
| L.object.322 | no first process holds the root job, and devmgr no safety device | the same; DEVICES' count | the filter removed: *devmgr was handed a safety partition's device* |
| L.object.323 | a description whose header or device table is malformed, which lists a device twice or one that is no real device, stops the boot before any process runs | `test-first-processes`: a made-up location, a shared bus, another version, a header cut short, too many devices, one twice: `FX-0953`, each by its reason | test removed: *a partition's device matches no node* |
| L.object.324 | `DEBUG_WRITE` (0x10B0) needs `WRITE`, is bounded, is rate-limited; the kernel gives a Linux program no handle, and the machine's partition's may be handed on, which `linuxd` gives up first of all (L.object.450, `NINIT.md` N3) | `debug_log_check`, every boot | each removed |
| L.object.325 | the kernel reads the header and the device table alone: bad magic, another version, more than the first message carries, a table the file does not hold, an unknown flag refused; never reads past the end | host tests; the fuzz target `partition_desc`; `test-first-processes`; `check-kernel-shape.py`: no such kernel links the parser | a bound removed: *the description was read past its end* |
| L.object.326 | `FX-0954` on the manager's death | row kills it from a test image | the watch removed: *the manager died and the machine ran on* |
| L.object.327 | the `linux` job killed on `linuxd`'s death | the same | removed: its text |
| L.object.328 | the `drivers` job killed and every node quiesced on devmgr's death, bounded | the same | removed: its text |

**Native services (NS-4a; ledger 11563 D1-D5, 11581 R1).** **H.DEV.15**: *a native service's unit
holds exactly what its description row and links give it, and a unit's death ends its whole service
before any unit of it starts again.* L.object.324 and 325 are item code and in the model (ledger
11750 N1a, A1). **Since 2027-01-02 L.object.378, 386-388, 390, 398, 399, 436 and 445 are the manager's** (`FIRST-PROCESS.md` §9.4, ledger
12929 E8): they were the item's and in the model while the kernel linked the description's parser; the code, its host tests,
its fuzz target and its plants are the same, run by a program at level none. L.object.389 and 391-395 with H.DEV.15, and those nine, stay reserved
(`requirement-reservations.json`) until the manager's place in the item's manifest is settled
(`partmgr` is in no ring of `certification-item.json` today, so a requirement whose unit is the
manager's cannot name it; F-132), and until then this table is their statement. L.object.380-383, the TPM
row's (TPM-SEALED-KEYS.md §4, ledger 11632), are the manager's too, reserved and stated here on the
same terms; the kernel's half of the TPM's path (L.device.89-92, L.object.379, H.DEV.14) is in
the model.

| Id | Rule | Check | Control |
|---|---|---|---|
| L.object.386 | *the manager's:* a description's version is explicit: version 4 is read, any other refused as `Version`; the kernel refuses it first (L.object.325) | `ferrix-partition-desc` host tests; the fuzz target; `test-first-processes` boots one of version 3 | the version test removed: a version-3 file parses |
| L.object.387 | *the manager's:* every field and count is bounded and each bound refused by the parser: header, devices, service part, handed files, links, ports, grants, the TPM link; the rows' device counts together are the table's | host tests, one per bound, a path's printable bytes and `netd`'s seven ends among them; the fuzz target `partition_desc`; `check-partitions.py --self-test` plants each, apart; `test-first-processes`: a row of no role and a file cut short, each said by its rule | the checker's 55 plants, each refused, in `check`; each parser bound's own control owed |
| L.object.378 | *the manager's:* a description has at most one TPM row, and no TPM device outside it; that a TPM's record names no place is the kernel's (L.object.379) | host tests; the checker's plants | owed |
| L.object.388 | *the manager's:* a link joins rows that exist: `channel` two units of one app, `net` a unit to itself, `files` a unit to the file server, `tpm` a unit to the TPM row; one name a row, one network link a unit, one holder a grant label or a TPM slot, no port declared twice | host tests; the checker's plants | the app rule removed (`d11p-c2-388`): the host test FAILED |
| L.object.389 | a unit holds exactly `SERVICE`'s handles (§3): its job, the log without `DUPLICATE`, with `READ` only where the row's `log` link says so, its handed files with their rights, its channel ends | `test-services`: each unit checks its own start and says so, at each start | owed: a handle more, or the log given `DUPLICATE`: the unit's line FAILED |
| L.object.390 | *the manager's:* the services' promises together are bounded by the parser, and counted in what the manager asks for; the kernel holds the whole against the machine's memory (L.object.448) | host test (`the_services_promises_together_are_bounded`) | the sum's bound removed (`d11p-c2-390`): the host test FAILED |
| L.object.391 | a unit's image and each handed file are sealed by the kernel, by the path the manager asks with, and their digests compared with the row's by the manager before it starts the unit; a public data file has no digest, is compared with none, and is handed read-only and not executable | `test-services` (an image and a public file handed); host tests of the handed flags; the checker | owed: a digest changed: the unit is not started |
| L.object.392 | a unit's end ends every job of its service, and no unit of it starts again until each is empty | `test-services`: no line of an earlier start after a later one began, three times | the end skipped (`d11p-ns4a-ctl-r1-*`): FIRED, "R1: back start 0 was alive after start 1 began" |
| L.object.393 | restarts are counted per service against its rows' one rule, within five minutes of the first of them; a spent service is down until those are over, says for how long, and is then started again; one whose rule is none, or whose jobs would not empty, stays down and says so; a start that failed is one such end, its units that did start ended with it, and the next comes a second later | `test-services`: three starts, then "is down: no restart left"; `test-services-return`: the fourth start, five minutes after the second; `test-services-failed`: a unit and a partition never to be started, as many tries as the rule allows, a second apart; a start planted to fail once, and the next one answered (`fs9-recovers`), which stands for a shortage that passes: that has no row until F-173 is mended, and was seen in `fs7-short1` to `3` and `fs8-short1`, `2`, `5`; `ferrix-restart`'s host tests | the count ignored: a fourth start at once (`rr2-ctl-count`); the window's end ignored: started again at once (`rr2-ctl-early`); the wait without a deadline: no return in 420 s, the machine up (`rr2-ctl-never`); a failed start left down: none comes up (`fs9-ctl-down`); not counted: tried without end (`fs-ctl-count`); its other unit left running (`fs-ctl-left`); the next not waited for (`fs-ctl-pause`); a partition's failures not counted (`fs-ctl-plain`), and not waited for (`fs-ctl-plain-pause`) |
| L.object.394 | each start of a service makes its `channel` links anew, so no end of an earlier start is in a new unit's reach | `test-services`: the front's question answered by its own start, each start | owed: the old channel kept: answered by an earlier start |
| L.object.395 | the manager keeps its end of the file server's start channel, where a grant goes (BTRFSD-GRANTS.md §4) | `test-btrfsd` unchanged; the grant's own rows (NS-13) | -- |
| L.object.380 | the manager hands the TPM row the debug log without `DUPLICATE`, the TPM's node with `MANAGE` and `TRANSFER` alone, and nothing else but one channel end a `tpm` link, at most eight (the `TPM` row of §3) | `check-first-rows.py`; `test-tpm-node` and `test-tpm-holder`: `tpmd`'s start, its node mapped | owed with §9's rows |
| L.object.381 | the manager keeps the TPM row's start channel of each start, and starts the row again by its rule with its node again | `test-tpm-holder`: `tpmd     link 0 holds slot 0` after the TPM row's start | owed |
| L.object.382 | at each start of a service the manager makes each `tpm` link of its units a new channel, hands the unit its end among its channel ends, and writes the other to the TPM row's start channel with the link's index, slot, mode and the id of the unit's job (`ferrix-tpmlink`'s `Grant`), or closes it where no TPM row runs | `ferrix-tpmlink`'s host test of the grant's bytes; `test-tpm-holder`: the holder seals and unseals its slot, its child in another job is refused | the grant's job id changed (`id ^ 1`, `d11k-holder-ctl-grant`): FIRED, "holder: slot 0's state not answered"; `tpmd`'s job check removed (`d11k-holder-ctl-k6`): FIRED, the child got the slot's bytes |
| L.object.383 | the manager makes a `tpm` link's channel only for the link's `from` unit, in its own service's start, and no channel to the TPM row for any other row | `test-tpm-holder`: another app's unit holds no `tpm` end | owed |

**A service's debug-log budget (NS-12; ledger 11576 M1, 11583).** **H.DEV.16**: *no native
service can make the kernel's own lines unreadable through the debug log.* The ring is 128 KiB
(`console/log.rs`, `CAPACITY`), its oldest bytes overwritten first; a process outside any service
keeps its own 1 MiB a second (BA.6). A service's processes are held to its row instead: its row's
rate in bytes a second (`log_rate`, 1,024 by default, at most 2,048), split evenly over its units'
jobs by the manager and set on each job before its unit runs (`job_set_limit` of
`JOB_DEBUG_RATE`), with a burst of eight seconds of it; every process of a unit's job tree writes
from that job's bucket, so children cannot multiply it, and no job with a rated job above it
may be given a rate (a unit's child would otherwise have a bucket of its own); and every service's write is also taken
from one kernel-wide share of an eighth of the ring a second (16 KiB, with a 16 KiB burst), so all
services together cannot overwrite the ring in under eight seconds whatever their rows say. A
refused write answers `SHOULD_WAIT`, as BA.6's does. The ids are reserved
(`requirement-reservations.json`); as for NS-4a's, this table is their statement until the
manager's place in the item's manifest is settled.

| Id | Rule | Check | Control |
|---|---|---|---|
| L.object.400 | a service row carries its debug-log rate (zero: the default); past 2,048 bytes a second, rows of one service disagreeing, or every service's rate together past 16,384 is refused by the parser (the manager's) and the checker | `ferrix-partition-desc` host tests (`a_services_debug_log_rate_is_its_rows_its_apps_and_bounded`, `every_services_debug_log_rate_together_is_at_most_an_eighth_of_the_ring`, the description's most equal to the kernel's); `check-partitions.py --self-test`'s two plants | the checker's plants, each refused, in `check` |
| L.object.401 | the manager sets each unit's job's rate from its row, split over the service's units, before the unit runs; the kernel takes a job's rate once and then only lower, never zero or past 2,048, and never on a job with a rated job above it (ledger 11694 J1) | `test-services-flood`: the unit held to it; the unit's raise of its own job's rate and its rate on its own child job both refused | the raise allowed; a rate inside a service allowed: each FIRED, the row FAILED |
| L.object.435 | `DEBUG_READ` through a handle with `READ` answers a line of the kernel log, cut to the room, with its number, time, length and priority; a measured writer's text is one line (ledger 12873) | `test-services`: the back reads to the end with its own line in it, the front is refused | the right not asked for; the facility, the length, a newline let through: the back's or front's line FAILED |
| L.object.436 | *the manager's:* a description names one reader of the kernel log at most, by a `log` link of its own row with no payload (ledger 12873) | `ferrix-partition-desc` host test; `check-partitions.py`'s plants | a second reader; a payload |
| L.object.402 | `DEBUG_WRITE` from a process charges the nearest job of its line with a rate, so every process of a unit's job tree shares it | `test-services-flood`: the flooder's bytes, as the kernel's flood check counts them, within its burst before the marker and its rate after it | the service path removed (the process's own 1 MiB a second instead): FIRED as L.object.404's |
| L.object.403 | every write charged to a service's job is also taken from one kernel-wide share of an eighth of the ring a second | `test-services-share --kernel-profile max`: eight services at 2,048 each (their rates together the share, their bursts together the ring) took together no more than the share's burst and rate; eight, since nine at the most are refused by L.object.400 | the share removed: past it, the row FAILED |
| L.object.404 | a service flooding the debug log leaves the kernel's own lines readable: under `checks=on` the kernel says a marker line at a process's first refused write, or once a service's process has had 8 KiB taken; then "overwritten" as soon as the ring passes the marker, or "still readable" once at least a second has gone by in which the process offered twice the ring's bytes; the line says what every service together took since the first took | `test-services-flood --kernel-profile max`: "the kernel's marker is still readable", and the flooder's counts within its bound | the service path removed: the marker said at 8 KiB, then overwritten, the row FAILED |

**A unit's network pair (NS-6a's item half; NATIVE-SERVICES-NET.md §2, §6; ledger 11596 P1, P2, Q4).**
Written in the model (`docs/sysml/14-object-requirements.sysml`, ledger 11750 A1) where they are the kernel's: 396, 397 and 413. 398 and 399 are
the manager's since 2027-01-02, and so is 445, the machine's own row.

| Id | Rule | Check | Control |
|---|---|---|---|
| L.object.396 | for each unit's network declaration the manager asks with (L.object.448) the kernel makes one pair at boot: one end to `netd` through `devmgr`, the other to the manager, which keeps it across the service's starts and hands each start a duplicate without `DUPLICATE` (`SERVICE`'s `Network`, `UNIT_NET_RIGHTS`); partitions' and units' ends together at most `devmgr`'s seven, refused past them | `test-services --kernel-profile max --net --init ferrousli`: the kernel's line, the echo unit served on its end at both of its starts | the manager hands no end (`d11p-n-396-end`): the unit says it has none |
| L.object.397 | the first message on `netd`'s end is one `FXSP` within its bounds, its attested sender the kernel: what the manager asked with, relayed unchanged; one that is none stops the boot. That it is what the description's `net` link says rests on the manager | `ferrix-native-abi`'s host tests of `needs` and `declared`, the fuzz targets `native_needs` and `native_declared`; `devmgr` takes it only so (attested, parsed), once, before the first `netd`, and gives it to each (ledger 12919 B1.3); each `netd`'s line in `test-services --net`, one started again too | the kernel writes other bytes (`c3f-ctlnet`): the unit is not served; the reader's writer rule removed (`d11p-s2-writer-2`): `ferrix-netswitch`'s `only_the_kernels_first_message_declares` FAILED |
| L.object.398 | *the manager's:* every declared port and range is written into `linuxd`'s boot page at `RESERVED_AT`, at most `RESERVED_MOST`, refused past it | `test-services --net`: the manager's and `linuxd`'s counts; `linuxd`'s binds of 7 and 61,050 refused | the table not written (`d11p-n-398-table`): `linuxd` says nothing |
| L.object.399 | *the manager's:* a description declaring a port twice, inside 32,768-60,999, or one of 67, 68, 546, 547, is refused as malformed, which stops the machine | the parser's host tests (`a_net_link_declares_only_what_it_may`); `test-services --net`'s planted boot case | the parser's range rule removed (`d11p-n-net5-parser`): the host test FAILED |
| L.object.445 | *the manager's:* one row at most is the machine's own partition, an image's path and its frames or the rest, no digest; without one it is `sbin/linuxd` with the rest, and the manager says which of the two it was | `ferrix-partition-desc` host tests; `test-first-processes`: another image and a figure by the row, and an image that is not there | -- |
| L.object.413 | with `netd`'s further ends the kernel tells `devmgr`, as its own message, how many from the first are partitions' cores, counted before any unit's end is pushed; a word it cannot form is the zero word, which `devmgr` refuses (F-147, ledger 11874) | `ferrix-native-abi`'s `the_kernels_word_on_further_ends_reads_back_and_refuses_the_rest`; `test-services --net`'s restarted-`netd` boot: the partitions and the units the first `netd` knew, no more of either | the count planted as every end (`d11p-l1-ctl`): the unit is no unit, the row FAILED |

**The machine's own partition and its starter** ([NINIT.md](NINIT.md), ledger 12935):

| Id | Rule | Check | Control |
|---|---|---|---|
| L.object.450 | the machine's own partition alone, of those the manager asks for, is given the log and the console with `DUPLICATE` and `TRANSFER`, so that a starter in it can hand them on; a further one's log has `WRITE` alone, and it has no console | the row, held on every boot and by `check-first-rows.py`; `test-ninit` | the log given with `WRITE` alone: the starter says it could not copy a handle, the row FAILED |

## 8. The partition manager

`src/user/system/native/partmgr`: `no_std` on `ferrix-rt` with no heap (a static arena sized by
`MAX_PARTITIONS`), `ferrix-process-builder`, `ferrix-partition-desc`. **A few thousand lines with the
loader is the plan's *guess***, and it counts.

For each partition, in the description's order: re-read its digest from the description; `VMO_DIGEST` of
its sealed image and compare; make a child job (measured, K17's level when it lands); `PROCESS_MAKE`,
build, `PROCESS_RUN`; `PROCESS_IMAGES` and compare to exactly that digest; attach K4's exception channel;
hand its devices, each bound first (`device_bind_domain`; **an untranslated safety device is admitted only if its driver passes K14's grant**,
`dma_none` being D6 in disguise and removed, BA.10); and its reservation. Then the native services (NS-4a): every
`ROLE_SERVICE` row, a service an app, in the order of each service's first row, each unit's image
and handed images compared with the row's digests, each in a measured job of its own with its row's
limit, `SERVICE`'s handles (§3) and its `channel` links' ends made for this start. Then READY to the
kernel. Then a loop on
one port: an exception or an exit, by the partition's restart rule: restart up to n, or leave down;
a unit's end ends its whole service first (§4). It keeps its end of the file server's start channel,
where a grant goes (BTRFSD-GRANTS.md §4). It
says each thing on the debug log. It holds no secret; it speaks no protocol to Linux or to devmgr at all,
which is what keeps it small (AoU: *no safety partition calls an uncertified server*).

## 9. Questions

Answered, ledger 5896. **Q1**: the wait is OK; the bound comes from the description, a miss stops the boot, and READY means started, not healthy.
**Q2**: no, not compiled into `present`. **Q3**: OK until K13, a BACKLOG row. **Q4**: agreed; the kernel reads only magic, bounds and the device list (built so since 2027-01-02, `FIRST-PROCESS.md` §9.4).

## Temporary native driver logging demand (2026-12-13)

After REPORT, devmgr creates a separate channel and sends its writer
once to the primary linuxd over their existing bootstrap connection.
The receiving side strips transfer rights. Additional partitions do
not get this capability. No new ring-zero call, first-process row,
device authority, debug-log handle or service token is handed to Linux.
This is a new privileged interface in linuxd. It does not change
`runtime_settings=fixed` or require a settings writer.

The primary partition exposes `/proc/ferrix-lode-interest` with mode
0600. Rendering, reading and writing require effective uid 0 in the
initial user namespace. Reads give a snapshot of four queued priorities
in source order (net, ahci, nvme, usbhid). An exact seven-byte write
contains LV, version 1, source index, syslog priority 4 through 7 and
a little-endian 16-bit lifetime in seconds (1 through 600, or zero with
notice to reset). The endpoint serializes changes, enforces 250 ms per
source with an immediate cancellation exception, and reports busy on
queue failure. Its table changes only after successful enqueue.

The private native request carries one index and the eight-byte INT
frame described in LOGGING.md. Treat linuxd as untrusted. Devmgr checks
size, source, priority and absolute monotonic deadline independently,
handles at most eight requests per wake, and gives each participating
driver only the matching snapshot. A valid expired replacement clears
prior demand. Malformed commands cannot bind, start or kill a device.
This path grants no raw HID selector and cannot lower the warning floor.
It does not reach safety partitions. A compromised primary linuxd can
request repeated diagnostics for the listed drivers. The existing job
limits still apply.

Devmgr sends the separate reader beside the debug-log handle before
START. The runtime drops transfer rights. A dead driver loses the reader
and its successor gets a fresh pair with the original lease deadline.
A driver caches only a drained snapshot and checks expiry when emitting.
A closed stream or clock failure restores the default. Driver control,
publication and INTEREST have separate queues. Failed sends never block
the device manager. Full queues use the earlier of the pending retry and
the existing restart deadline. No application command is accepted on
a driver reader.
