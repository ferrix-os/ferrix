# `btrfsd` by grant (NS-7b): service volumes, read-write and read-only

**Design, 2026-12-12 (sebastian-29). Reviewed: ledger 12342, OK IF N1-N8. Implementation status in §9.** It
takes the parked first slice (`park/d11k-key-store`, 9b03c7090: one read-write grant on a
secrets volume, ledger 11609 OK IF E1-E6) and widens it to what NS-7b names and the first native
apps need (customer, 2026-12-12: "storage", "and also for the webserver"):

* **the share app** (`docs/roadmap/first-native-app.md` item 2): a read-write grant on a volume of
  its own (ledger 12233 F3: its size limit and quota are QM code, so the volume is its own and
  "volume full" is a row);
* **ferrgate's site** (`docs/roadmap/native-upstreams.md`, large files; ledger 12196 G1-G6): a
  read-only grant, so the site's files come from a volume instead of a sealed data image, and
  changing them needs no new TPM approval. The bytes are verified by ferrgate against a signed
  manifest (ledgers 12100, 12145); `btrfsd` does not vouch for them.

The description already carries the grant: `LINK_FILES` (`ferrix-partition-desc`: label 64 bytes,
directory 128 bytes, mode `MODE_READ_ONLY` or `MODE_READ_WRITE`, `to` the `ROLE_FILES` row),
`gen-partitions.py` writes it and `check-partitions.py` renders it. Nothing acts on it yet: the
kernel's rows, the manager and `btrfsd` ignore a `files` link. NS-7b makes it a grant.

## 1. What NS-7b is, and what it is not

* **Is**: a `files` link grants one service unit one directory of one **service volume**, read-write
  or read-only (§3, G.1); the disk carrying a service volume is withheld from `linuxd` whole; a
  unit may hold up to four grants. The first proof retains one holder per label, even for
  reads (L.object.388). Shared readers in G.4 require a later change to that requirement,
  TRACEABILITY, BOOT-AUTHORITY and both parsers (ledger 12378 D2).
* **Is not**: `NARROW` (a holder handing on a narrower grant: NS-7c); grants on a volume `linuxd`
  also mounts; a service volume on a disk that carries anything `linuxd` needs (§7); a
  multi-device volume; content updates while the volume is mounted (ferrgate's site is replaced
  by swapping the volume and restarting the service, the share app writes its own); encryption at
  rest (ND-10: whoever holds the disk reads it).
* **The secrets volume** of the parked slice is kept as a second class of service volume (G.1),
  with its extra rule G.8 (zeroing); its holder, NS-13's key store, is not part of this work.

## 2. What is there today, as read (2026-12-11, d11k; still so on develop b28395473)

* **Every disk is a block ring, and every block ring is `btrfsd`'s.** Under `fs=server` the
  kernel makes `btrfsd`'s two channels when the description has a `ROLE_FILES` row
  (`boot_authority.rs`; since 2027-01-02 when the manager asks for a server, `provide`): the block cores' channel, whose other end goes to
  `devmgr`, and the files channel, whose other end goes to `linuxd`. `devmgr` sends each
  `CORE_OPEN` for `BLOCK_RING_CREATE` on the block cores' channel and every other call's on
  `linuxd`'s (`devmgr` `core_of`), so a disk's ring, its HELLO and its data VMO reach `btrfsd`
  alone. The drivers run in `devmgr`'s job. `linuxd` is shown a device only with `TRANSFER`
  alone (`SHOWN_DEVICE_RIGHTS`, for the chardev core), and `max` builds no driver updates
  (`image.driver_updates = "absent"`; and a measured drivers' job refuses an unsealed image,
  DEVMGR.md §4).
* **`btrfsd` then hands `linuxd` every disk.** At a disk's first HELLO it reads the disk's GUID
  table (`disks::read_partitions`), then tells `linuxd` (`DiskUp` on the events channel,
  `Disks::tell`), and `linuxd` registers a `/dev` node for it (`fs/served.rs` `register`) and
  publishes its partitions by reading the table itself through that node (`fs/partitions.rs`).
  On the control channel `linuxd` names a disk or partition for `OPEN`, `LABEL`, `BLOCK_READ`,
  `BLOCK_WRITE` and `BLOCK_FLUSH` (`Client::answer_control`). So today **every volume on the
  machine is `linuxd`'s to read sector by sector**, and a privileged Linux program reads it
  through `/dev`.
* **One client**: `btrfsd`'s start message carries one control channel. Since the note was first
  written the manager **keeps** its end of the file server's start channel
  (`Running::start_channel`, L.object.395) for grants, with a stub where they will be written
  (`partmgr` `after_server_start`), and gives `tpm` links to the TPM service by the same pattern
  this design needs (`services::pend_tpm`, `grant_tpm`: an end in the unit's start, the other with
  its grant on the kept channel, the service taking grants from the manager's job alone, K6). A mount's channel is one
  volume, its node numbers its own (`fsproto::server::Volume`, at most `MAX_NODES` = 65,536 per
  channel; `MOST_VOLUMES` = 32 channels per client). One thread; `serve_volume` reads a channel
  until it is empty before it looks at another.
* **F-143** (open, Moderate; FINDINGS.md): under `max`'s configuration `btrfsd`'s memory ended
  nine gate rows. Since d10m's landing (clean pages given back past a heap mark, BTRFSD.md
  "Departures"; K16 §4.4's kept eighth) none of the nine ends at `btrfsd`'s memory: on dbb0ac585
  `test-restart --boot blk`, `test-wine-sync`, `test-wine-socket` and `test-dxvk` PASSED, and
  `test-nvme`, `test-disk-offline`, `test-clipboard`, `test-wine` and `test-selfhost` FAILED on
  causes of their own. Still owed for its closing: BF.3's allocations that cannot fail (one aborts
  the server past its 512 MiB heap bound) and the starving control. **So "the nine that pass
  today" (ledger 11581) are four that PASS and five that fail elsewhere**; this slice reads it as:
  the four still PASS with the second client present, the five fail on nothing of `btrfsd`'s (no
  kill, no abort), each run on the slice's base first as the "before".

## 3. Requirements (ids reserved: H.STORE.9, L.btrfs.126-136)

| # | Requirement | Ledger |
|---|---|---|
| G.1 | A **service volume** is a btrfs volume whose label begins with a reserved prefix: `ferrix-svc-` (an app's volume) or `ferrix-secrets` (a secrets volume) (Q1). A disk on which the whole disk or any GUID partition carries one is **withheld**: `btrfsd` decides it at the disk's first HELLO, before `linuxd` is told of the disk, from the primary superblock of the whole disk and of each partition its table publishes; a superblock it cannot read withholds the disk (fail closed, said on the debug log): only a read that fails withholds; a superblock read that succeeds with no btrfs magic or another label does not. The decision holds for the boot | R2 |
| G.2 | `btrfsd` never tells `linuxd` of a withheld disk (no `DiskUp`), and answers `ENXIO` to every control op that names it or one of its partitions, as for a disk that is not there | R2 |
| G.3 | No other path: under `fs=server` a disk reaches the machine only as a block ring on `btrfsd`'s cores' channel; `linuxd` holds no driver's job, channel, device handle beyond `TRANSFER`, or ring VMO; `max` takes no driver update. Stated, and listed by the R2 row from the guest's side | R2 |
| G.4 | A **grant** is a `files` link from one service unit's row to the `ROLE_FILES` row: a label, a directory, a mode and a size bound. The generator and `check-partitions.py` (and the kernel's parser, for what it can see) refuse: a label not of a service volume; a label granted read-write by more than one link, or granted read-write and read-only both; a secrets label granted read-only, or to more than one link; more than four grants on one unit; two grants of one unit on one label | R3, T1 |
| G.5 | `btrfsd` takes a grant's channel from the manager alone, one live channel per link, and answers on it only messages the kernel attests (K6) a process in the holder's job wrote; any other writer's is answered `EACCES` and said. The unit's end carries `READ`, `WRITE`, `WAIT`, `TRANSFER`, never `DUPLICATE`. `btrfsd` takes `GRANT` only on its end of its start channel, from a message K6 attests the manager's job wrote, and refuses any other writer by name; the manager writes `GRANT` and reads nothing on that channel (BOOT-AUTHORITY §8's "speaks no protocol") | R3 |
| G.6 | **The wall** (B1): node 1 of a grant's channel is the granted directory. `LOOKUP` of `.` or `..` answers `ENOENT` everywhere; `.` and `..` as a name of `CREATE`, `LINK`, `UNLINK`, `RMDIR` or `RENAME` answer `EINVAL`; a node number of one channel names nothing on another. The directory is walked from the volume's root with the same refusals; one that is not there refuses the grant. `btrfsd` never follows a symbolic link: `LOOKUP` of a symlink answers the link node, `READLINK` its text, and the client resolves it inside its own grant; the granted directory's walk refuses a symlink on its path | B1, R3 |
| G.7 | **Read-only** (new): on a read-only grant's channel every op that would change the volume (`WRITE`, `SETATTR`, `SETLEN`, `CREATE`, `MKDIR`, `SYMLINK`, `MKNOD`, `LINK`, `UNLINK`, `RMDIR`, `RENAME`, `FSYNC` of a dirty node) answers `EROFS`; a volume all of whose grants are read-only is mounted read-only, so not even `btrfsd`'s own commit writes it (no transaction, no superblock write, on any path). A read-only mount replays no log tree: a volume whose superblock names a log tree is mounted read-only without replay and says so; no orphan cleanup, free-space cache or quota write happens on a read-only mount | R3 |
| G.8 | **Hard links** (B2): a hard link inside the granted directory to a file outside it reaches that file's content; on a service volume every file is its app's (one app writes it, G.4), so it is the volume's own doing and written so in BTRFSD.md; a client cannot make one across channels | B2 |
| G.9 | **Bytes of a service volume leave `btrfsd` only on its grants' channels**: answers are copied only into the holder's slot VMO; `btrfsd`'s lines carry no file bytes. `btrfsd`'s heap zeroes every object when it is freed, whatever its mount, and the pages it gives back are zeroed by the kernel before reuse (H.MEM.6), so that no stale byte of a service volume, a file page, a tree node or an inline extent, reaches another client's answer; its cost on `test-rustc --set fs=server` and `test-btrfsd` is read on the slice's base and stated here before landing 3. If the cost is not accepted, a service volume's mount allocates from an arena of its own, zeroed on free and serving no other mount (11609 E2 (b)) | R3 |
| G.10 | **Per-client bounds** (B3): (a) every channel, `linuxd`'s included, is served at most 8 requests a turn, then put back behind the others; (b) a grant's channel holds at most 256 nodes (`ENFILE`); (c) a read-write grant's mount holds at most 4 MiB of dirty file pages, past which its `WRITE` answers `ENOSPC` to that channel alone, and a volume's own space limit answers `ENOSPC` as `linuxd`'s does; (d) a service volume larger than its bound is refused at the grant: a secrets volume's is 256 MiB; an app volume's is the grant's own `max_bytes`, a field of the `files` record set from the app's `[service]` table, 2 GiB by default and at most 64 GiB by the platform's policy (`check-partitions.py`), so changing it regenerates the description alone (the customer, 2026-12-12; to be reviewed with landing 3); (e) a message a holder queues on its grant's channel is kernel heap no job pays for (ledger 12217 P5): at most 256 messages of 64 KiB per end, 16 MiB. With at most four grants a unit, a unit can park 64 MiB; `btrfsd` therefore reads every grant channel's queue down each turn it is signalled (after (a)'s eight served, the rest are read and answered `EAGAIN`, never left queued), the image's total grants are capped so that grants x 16 MiB fits the kernel heap budget, and that figure is written in MEMORY-AND-TIMING.md | B3 |
| G.11 | BD.3's mount rows: `btrfsd` mounts a volume for `linuxd` only by a name it may see (G.2), and for a unit only by a grant | B4 |

Ids, reserved with this note (N7): **H.STORE.9** (a service unit's files reach it only by a grant the description names), **L.btrfs.126-136** for G.1-G.11 in order. They go into BTRFSD.md as its requirements (B4) before the code that meets them, and the `files` record's bounds are named in both parsers, the kernel's and `check-partitions.py`'s (11609 D2).

## 4. How a grant reaches `btrfsd` and the unit

* **The manager**, at each start of a holder's service (NS-4a's whole-service restart), makes per
  `files` link a channel pair, puts one end in the unit's start message as a link end, and writes
  to `btrfsd` on the start channel it already keeps `GRANT {link, job id, label, dir, mode, max_bytes}` with
  the other end: `pend_tpm`/`grant_tpm`'s pattern for a second kind, in `after_server_start`'s
  place. The fields are the manager's parse of the sealed, measured description: `btrfsd` takes no grant from
  a client (Q3).
* **`btrfsd`** checks the record again (label class, mode, bounds), finds the volume among the
  withheld disks by label (two volumes with one label: refused, said, both stay withheld), mounts it
  (read-only if every grant on it is, G.7) as its own `Mounted` entry if it is not already, walks to
  the directory, and keeps the channel under the link. A later `GRANT` for the same link supersedes
  the earlier channel. A channel's peer closing forgets its nodes; the mount goes with its last
  channel, committed if it was writable.
* **The unit** says `ATTACH` with its slot VMO (charged to the unit) and is answered the root's
  answer. `btrfsd` takes `VMO_HOLD` on the slot VMO before it maps it (BD.2) and refuses `ATTACH`
  with a pager-backed, file, physical or write-combining VMO, or one whose hold is refused, so
  that no unit can stall `btrfsd`'s one thread by a fault on its slot; then BTRFSD.md §3's volume ops. A native library in `ferrix-fsproto` (a client half beside
  the server's) gives a unit `open`, `read`, `write`, `readdir`, `create`, `unlink`, `rename`,
  `fsync` on its grant.
* **ferrgate** (apps component, QM): `fg-files` holds a read-only grant on `ferrix-svc-<site>` and
  reads the site's files and its signed manifest from it; it serves a file only after the manifest's
  signature (the content key the release key delegates, ledger 12145) and each chunk's digest check
  (12196 G1). The sealed data image stays as the other way to give a site.
* **The share app** holds a read-write grant on `ferrix-svc-shares` (first-native-app.md item 2).

### Version 1 messages (D1)

`ferrix-fileslink` carries the handshake without a filesystem dependency. All integers
are little endian. Message lengths, versions, zero padding and handle counts are exact.

| Message | Bytes | Handles |
|---|---|---|
| GRANT | 232 bytes. At 0, `FXFG`. At 4, u16 version 1. At 6, u16 link index 0–31. At 8, u64 nonzero holder job id. At 16, the 216-byte payload below. | One fresh channel end |
| ATTACH | 8 bytes. At 0, `FXFA`. At 4, u16 version 1. At 6, two zero bytes. | One slot VMO of exactly 256 KiB |
| ATTACH reply | The existing 136-byte `ferrix-fsproto` answer. On success, node 1 and its directory attributes. On refusal, a positive errno alone. Unused bytes are zero. | None |

Payload offsets are relative to byte 16. The label at 0 occupies 64 bytes, the
directory at 64 occupies 128 bytes. Both end in NUL with zeroes to the end of their
fields. A directory is a nonempty relative path with no empty, `.` or `..` component.
At 192, u32 mode 1 means read-only and 2 means read-write. At 196, u64 `max_bytes`
is the resolved cap, with 12 trailing zeroes at 204. App grants use a positive
bound up to 64 GiB (default 2 GiB). Secrets require mode 2 and exactly 256 MiB.
The manager must resolve the description's default before sending. A zero cap on
the channel is invalid. The description format and its parser have not changed.

The server checks the manager's stamp before accepting the transferred channel.
After verifying the handle is a channel, the server assigns a fresh nonzero
registration token to that end and binds it to the port notification. Tokens
are never reused. If the counter would overflow, refuse the registration.
`OBJECT_ID` accepts processes and jobs only. On ATTACH and every request,
before touching the slot, compare the notification token to the current
registration and the kernel's `writer.job` separately to the holder job. A replacement
starts unattached. An old end's notification is stale even for the same job.
A failed hold leaves the session unattached. A request before attachment, a
second attachment and handles on an ordinary volume request are refused.

## 5. Rows, cases and controls

| What | Where | Expected | Control |
|---|---|---|---|
| **R2**: a root Linux program lists `/sys/block` and `/dev`, makes block nodes for every minor of the block major and reads each, tries `mount -L` with a service label, and reads every block device whole for a marker written on a service volume | QEMU, `max`, x86-64 KVM, a third disk with a service volume (`gen-btrfs-fixtures.py`, real `mkfs.btrfs`) | the marker found nowhere; the disk absent from `linuxd`; `btrfsd`'s withheld line | the withholding removed (*FIRED*) |
| **R3**: a holder reads the marker through its grant; another app's unit holds no `files` end; the holder moves its end to another job, whose request is `EACCES` | the same image with a test service (`service-probe`'s files role) | each line | G.5's check removed (*FIRED*) |
| **Read-only** (G.7): a read-only holder's every mutating op answers `EROFS`; the volume (its fixture with a log tree) unchanged after the boot | the same image | each line; the superblock generation and every byte of the device equal before and after | one op's refusal removed (*FIRED*); the read-only mount removed (*FIRED*: the generation moved) |
| **The slot** (N4): `ATTACH` with a pager-backed VMO | the same image | refused; `linuxd` unaffected | the check removed (*FIRED*, or the row hangs at its deadline) |
| **The description** (G.4) | `check-partitions.py`, host and in the build | each refusal by name | each removed (*FIRED*) |
| **The wall** (G.6) | `ferrix-fsproto` host tests, the fuzz target `fsproto_serve` with a rooted volume | `..` at the root `ENOENT`, `.`/`..` names refused, numbers per channel, a symlink never followed and refused on the granted path | each removed |
| **B3**: a holder floods its grant, and another queues 256 messages without reading, while a Linux program writes, syncs and reads back on `/` | QEMU, `max`, `--smp 2` | `linuxd`'s I/O within its deadline; the holder `ENFILE`, `ENOSPC` | (a)-(c) removed (*FIRED*) |
| **ferrgate from a volume** (QM, apps repo) | `test-app --app ferrgate --test https-volume`: the site on `ferrix-svc-site`, a read-only grant | the page served; a chunk changed after signing refused | the manifest check removed (*FIRED*) |
| **F-143** | `test-restart --boot blk`, `test-wine-sync`, `test-wine-socket`, `test-dxvk` with a holder beside them; the other five likewise | as on the base | the same rows on the base, first |
| Unchanged | `test-btrfsd`, `test-btrfsd-restart`, `test-btrfs`, `test-powerfail`, `test-rustc --set fs=server`, `test-n150 --kernel-profile max`, `test-boot` | PASS as on the base | |

## 6. Order

1. **This note**, to the consultant (B4: these as requirements before code); ids claimed.
2. **`btrfsd` alone, no manager change**: G.1-G.3 (withholding) with the R2 row and fixture; G.6
   (`Volume::rooted`) and G.7 (a read-only channel) in `ferrix-fsproto` with host tests and the fuzz
   target; G.10 (a). One landing.
3. **The grant**: the manager's part, `GRANT`/`ATTACH`, G.5, G.10 (b)-(d), the client library, the
   R3, read-only and B3 rows, the F-143 rows. One landing.
4. **ferrgate from a volume** (apps component, QM): `fg-files` on a read-only grant with the
   manifest check; the deployment's site volume on holo.
5. **The share app's volume** comes with the app (first-native-app.md items 4 and 5).

## 7. Stated, not solved here

* **A disk of its own.** A service volume must be on a disk that carries nothing `linuxd` needs,
  since the whole disk is withheld. A secrets partition beside `/` on one disk would need `btrfsd`
  to refuse `linuxd`'s sectors of it and every write to the disk's GUID tables (else a privileged
  program rewrites the table and the next boot hands the sectors out under another partition),
  and `linuxd` to publish partitions from `btrfsd`'s word: a design of its own (Q2).
* **Provisioning** is offline: the operator makes the volume (`mkfs.btrfs -L ferrix-svc-site ...`)
  and puts its files on it on another machine; ferrgate's site is a signed bundle the release
  tooling writes. A path through any Linux program would have given that program the volume.
* **Squatting the label**: a root Linux program can write a service label on a disk it holds,
  which then is withheld at the next boot, and two volumes with a granted label refuse the grant:
  availability, never another volume's confidentiality.
* **One device per volume**: a multi-device btrfs volume is not a service volume here.
* **Only under `fs=server`**: the generator refuses a grant in an image without `btrfsd`; under
  `fs=lift` `linuxd` holds the rings.
* **`btrfsd`'s restart** is started again with no channels today (`partmgr` passes `None`), so its
  restart rule does not bring the files service back; that gap is the file server's, unchanged.

## 8. Questions

* **Q1**, answered (the customer, 2026-12-12): `ferrix-svc-` and `ferrix-secrets`.
* **Q2** (the customer): one disk per service volume. Under QEMU (holo, the rows) a disk is a
  `-drive`; the N150 has one disk, so a box run needs a second disk or §7's shared-disk design.
* **Q5**, answered (the customer, 2026-12-12): a bound per grant in the description, 2 GiB by default, changed without a rebuild (G.10 (d)); the `files` record gains `max_bytes` (u64, in its 20 spare payload bytes), named in both parsers (N7).

Q2 blocks only a run on the N150 box, not the rows. Q3 and Q4 were answered by the review (N1, N2).

## 9. Where it stands

* 2026-12-11: the first slice's note, parked (`park/d11k-key-store`, ledger 11609 OK IF E1-E6).
* 2026-12-12: widened to NS-7b (sebastian-29). Reviewed: ledger 12342, OK IF N1-N8, as a design: it
  covers §6's landings 2 and 3, each of which comes back for its own code review with
  `item-hits.py`, its rows and FIRED controls; landing 4 (ferrgate, QM) needs no item review.
* 2026-12-13: §6 step 2 adds disk withholding, rooted and read-only channel support,
  bounded turns and `test-btrfsd-withheld`. The [server requirements](BTRFSD.md#service-volumes-and-grants-ns-7b)
  list the parts still owed. No unit gets a grant in this step.
  Reviewed on 2026-12-13 for NS-7b step 2, ledger 12359 and register follow-up
  12368, OK IF C1-C3. Step 3 requires its own review under 12342 N8.

  Gate logs use the prefix `ns7b-fg-`. At `90b6d5e94`, `btrfsd-1`,
  `restart-1`, `btrfs-1` and `pf-1` passed on x86-64 KVM with `max`.
  At `85deaf96c` the guest code and disk fixture were unchanged. On the same
  profile `n150-2` (OVMF) and `r2-3` passed. Withholding disabled
  for the fixture's prefix, `r2-control-2` FIRED on the marker on `/dev/vdd`.
  The guest used BusyBox's `mount -t btrfs -o ro LABEL=ferrix-svc-r2` for the
  label probe. R2 exercised a whole disk. It did not inject a read failure or
  put a service volume on a partition. The standard `test-boot` (`boot-3`)
  passed with `FERRIX-BOOT-OK`. An earlier attempt with BusyBox as init
  (`boot-2`) lacked the marker. `rustc-2` passed with the pinned Rust 1.99.1
  volume and `--personality user --set fs=server`.

  The command register, `check-docs` (`docs-2`) and `host-test` (`host-2`,
  125 binaries) passed. Controls `root-2`, `symlink-2`, `dot-2`, `name-2`,
  `node-2` and `ro-3` FIRED on the directory, symlink walk, dot lookup,
  dot mutation, channel-local node and write refusal assertions respectively.
  The updated `fsproto_serve` fuzz target ran 2,722,021 cases in 91 seconds
  without a failure.
* 2026-12-13, NS-7b step 3 design review, ledger 12378, OK IF D1-D6 under
  12342 N8. D1 defines the inert §4 contract, including the resolved `max_bytes`
  and a fresh channel per link. The host tests of `ferrix-fileslink` and
  `ferrix-fsproto` passed (5 and 15). They cover wire vectors, malformed
  records, sender and ordering refusals, replacement, a rooted marker read and
  a refused write. Both crates built and passed Clippy on x86-64, AArch64 and
  ARMv7 freestanding targets. No unit gets an end. Sender ids and the result of
  holding a slot are inputs to these tests. D2-D5 still owe description policy,
  manager and server integration, actual K6 stamps, mapping and revocation,
  read-only mounts, bounds and guest rows. This design review does not cover
  the code. A separate landing requires review of its diff (D6).
* 2026-12-13, NS-7b D1 inert files-link code review. Reviewed: ledger 12389
  (OK IF C1-C3). The §4 correction in `cf81a1f9a` distinguishes the server's
  registration token from the kernel-stamped holder job. Only comments and
  documentation changed after the tests at `2c7fe371d`. Queue logs prefixed
  `ns7b-fg-d1-` record `host-1` (126 binaries, including 5 fileslink and 15
  fsproto tests) and `docs-1` PASS. Six `gate.sh control` runs FIRED as follows.

  | Queue suffix | Check removed or weakened | Host test that failed |
  |---|---|---|
  | `manager-1` | Manager job match | `only_the_manager_can_give_one_channel` |
  | `sender-1` | Holder job match | `only_the_holder_can_attach_once_and_then_request` |
  | `stale-1` | Registration token match | `replacing_a_link_forgets_its_attachment_and_refuses_the_old_end` |
  | `order-1` | Attachment before a request | `only_the_holder_can_attach_once_and_then_request` and `replacing_a_link_forgets_its_attachment_and_refuses_the_old_end` |
  | `malformed-1` | Zero reserved tail in GRANT | `malformed_grants_are_refused_before_using_the_end` |
  | `reply-1` | ATTACH must name node one | `the_attach_reply_is_only_a_directory_root_or_a_refusal` |

  D2-D6 remain open for the rest of step 3 under 12378. Activation needs
  its own review under 12342 N8.
