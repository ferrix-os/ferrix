# `btrfsd` by grant, the first slice: one native client on a withheld volume

**Design, 2026-12-11 (agent d11k). Docs only: nothing is built, no id is reserved. Not reviewed.**
NATIVE-SERVICES.md's NS-13 (on `wip/d11a-native-services-2`, 279c5ac99), the first slice of NS-7:
`btrfsd` serves a second client, a native service unit, by one read-write grant from the
description, with a wall at its root, on a volume that holds only service secrets and that no
Linux program can read. It owes ledger 11563's B1-B4 as far as the slice reaches, and 11581's R2
and R3. Read against `develop` 3042e1065: [BTRFSD.md](BTRFSD.md) (§2, §3, "Departures"),
BOOT-AUTHORITY.md §3 and §5, K6, `src/user/system/native/{btrfsd,partmgr,devmgr}`,
`src/lib/fs/fsproto`, `src/kernel/src/boot_authority.rs`, `src/kernel/src/object/channel.rs`,
`linuxd`'s `fs/served.rs` and `fs/partitions.rs`, and FINDINGS.md's F-143.

## 1. What the slice is, and what it is not

* **Is**: one `files` link from one service unit's row to `btrfsd`'s row, read-write, rooted at a
  directory of one volume whose label marks it as a **secrets volume** (§3, G.1); the disk that
  carries it withheld from `linuxd` whole; per-client bounds (B3).
* **Is not** (NS-7b): read-only grants, `NARROW`, several grants per unit, grants on a volume
  `linuxd` also mounts, a secrets volume on a disk that carries anything `linuxd` needs (§7).
* **The key at rest** is unencrypted on that disk (ND-10, ledger 11581 R4): whoever holds the disk
  reads it. This slice keeps it from every program under `linuxd`, nothing more. NS-14 is the
  later item that seals it.

## 2. What is there today, as read

* **Every disk is a block ring, and every block ring is `btrfsd`'s.** Under `fs=server` the
  kernel makes `btrfsd`'s two channels when the description has a `ROLE_FILES` row
  (`boot_authority.rs`, `manager_transfers`): the block cores' channel, whose other end goes to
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
* **One client**: `btrfsd`'s start message carries one control channel; the manager closes its
  end of `btrfsd`'s start channel after writing it (`partmgr` `start`). A mount's channel is one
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

## 3. Requirements (proposed; ids to be allotted and reserved before code)

| # | Requirement | Ledger |
|---|---|---|
| G.1 | A **secrets volume** is a btrfs volume whose label begins with the reserved prefix `ferrix-secrets` (Q1). A disk on which the whole disk or any GUID partition carries one is **withheld**: `btrfsd` decides it at the disk's first HELLO, before `linuxd` is told of the disk, from the primary superblock of the whole disk and of each partition its table publishes; a superblock it cannot read withholds the disk (fail closed, said on the debug log). The decision holds for the boot: a driver that comes back does not change it | R2 |
| G.2 | `btrfsd` never tells `linuxd` of a withheld disk (no `DiskUp`), and answers `ENXIO` to every control op that names it or one of its partitions (`OPEN`, `LABEL`, `BLOCK_READ`, `BLOCK_WRITE`, `BLOCK_FLUSH`), as for a disk that is not there. So `linuxd` has no `/dev` node, no ring and no partition of it, and a node a Linux program makes by hand (`mknod`) names nothing in `linuxd`'s devfs | R2 |
| G.3 | No other path: under `fs=server` a disk reaches the machine only as a block ring opened on `btrfsd`'s cores' channel (§2); `linuxd` holds no driver's job, channel, device handle with a right beyond `TRANSFER`, or ring VMO; `max` takes no driver update. Stated, and listed by the R2 row (§5) from the guest's side | R2 |
| G.4 | A **grant** is a `files` link in the description from one service unit's row to `btrfsd`'s row: a label, a directory, a mode. In this slice the mode is read-write and the label a secrets volume's; the generator and `check-partitions.py` refuse a secrets label granted by more than one link, a grant whose label is not a secrets volume's, and a read-only grant (NS-7b) | R3, T1 |
| G.5 | `btrfsd` takes a grant's channel from the manager alone, one live channel per link, and answers on it only messages the kernel attests (K6, `ChannelReadAttested`) a process in the holder's job wrote: the job id comes with the channel from the manager. Any other writer's message is answered `EACCES` and said. The unit's end carries `READ`, `WRITE`, `WAIT` and `TRANSFER` (a handle is only given with `TRANSFER`), never `DUPLICATE`, so there is one end, and wherever it is moved its messages are the holder job's or refused | R3 |
| G.6 | **The wall** (NS-7, B1): node 1 of a grant's channel is the granted directory. `LOOKUP` of `.` or `..` answers `ENOENT`, at the root and everywhere; `.` and `..` as a name of `CREATE`, `LINK`, `UNLINK`, `RMDIR` or `RENAME` answer `EINVAL`; `LINK` and `RENAME` name only nodes of the same channel (already so); a node number of one channel names nothing on another (already so, `one_channels_node_means_nothing_on_another`), with a case for two grant channels. The granted directory is found by `btrfsd` from the volume's root, component by component, with the same refusals; a directory that is not there refuses the grant (nothing is made) | B1, R3 |
| G.7 | **B2, hard links**: a hard link inside the granted directory to a file outside it reaches that file's content. On a secrets volume every file is a service secret and no client but the holder ever names the volume, so it is accepted as the volume's own doing and written in BTRFSD.md as such; a client cannot make one (`LINK` names only its own channel's nodes) | B2 |
| G.8 | **Key bytes leave `btrfsd` only on the holder's channel**: a withheld volume is mounted only through a grant, as a mount of its own (no `linuxd` channel names its disk); its answers are copied only into the holder's slot VMO; `btrfsd`'s lines carry no file bytes; frames it gives back are zeroed by the kernel before another commit (`user/vmo.rs`); and its heap zeroes an object when it is freed (`heap.rs`'s free lists reuse objects across mounts today), so no answer built later in reused memory can carry a secret even through a fault in an initialising path (Q4: its cost, measured) | R3 |
| G.9 | **Per-client bounds** (B3, F-143's lesson): (a) every channel, `linuxd`'s included, is served at most 8 requests a turn, then put back behind the others on the port, so no client holds the one thread; (b) a grant's channel holds at most 256 nodes (`ENFILE` past it); (c) a grant's mount holds at most 4 MiB of file pages on the heap, past which its `WRITE` answers `ENOSPC` to that channel alone, the cache's give-back counted per mount; (d) a secrets volume larger than 256 MiB is refused at the grant, so what its tree can dirty is bounded by the volume; (e) what queues on an end is the kernel's bound, 256 messages, allocated at the writer's write (`channel.rs` `Endpoint::write`; whose job pays is read again before code). Shown by a row in which a flooding holder does not stop `linuxd`'s I/O on `/`, and a control without (a)-(c) | B3 |
| G.10 | BD.3's mount rows for this slice: `btrfsd` mounts a volume for `linuxd` only by a name it may see (G.2), and for a unit only by a grant | B4 |

These go into BTRFSD.md as its requirements (B4) with the ids, before the code that meets them.

## 4. How a grant reaches `btrfsd` and the unit

Needs NS-4a's description version 2 and the manager's link-making (d11p's): this slice adds the
`files` kind and the manager's part for it, and agrees the format with d11p before either codes.

* **The description**: the links table's kind `files` with a grant record: the label (64 bytes,
  NUL-padded), the directory (128 bytes, NUL-padded, relative, no `.` or `..` components), the
  mode (`u32`, read-write only here). Each bound is a refusal of the kernel's parser and of
  `check-partitions.py`'s own (D2); `to_row` must be the `ROLE_FILES` row (D3: a platform row
  joined by its kind).
* **The manager** keeps its end of `btrfsd`'s start channel (today it closes it). At each start
  of the holder's service (NS-4a's whole-service restart, R1) it makes a channel pair, puts one end
  in the unit's start message, and writes to `btrfsd`, on the kept channel, `GRANT {link, job id,
  label, dir, mode}` with the other end. The grant's fields are the manager's parse of the sealed,
  measured description: `btrfsd` takes no grant from a client (NS-7). (Q3: or `btrfsd` gets the
  description's VMO and reads the record itself, which changes the manager's kernel row.)
* **`btrfsd`** checks the record again (label a secrets volume's, mode, bounds), finds the volume
  among the withheld disks by label (two volumes with the label: the grant is refused, said, and
  both stay withheld), mounts it writable as its own `Mounted` entry if it is not already, walks
  to the directory, and keeps the channel under the link's number. A later `GRANT` for the same
  link supersedes the earlier channel (the manager restarts a service only after ending its jobs,
  R1; a message the old job queued is refused by G.5 anyway). The channel's peer closing forgets
  its nodes, and the mount goes with its last channel, committed, as a `linuxd` mount does.
* **The unit** says `ATTACH` first, with its slot VMO (`SLOT_BYTES`, held by `VMO_HOLD`, charged to
  the unit), and is answered the root's answer; then the volume ops of BTRFSD.md §3's table. It
  never sees the control ops.

## 5. Rows, cases and controls

| What | Where | Expected | Control |
|---|---|---|---|
| **R2**: a root Linux program lists `/sys/block` and `/dev`, makes a block node for every minor of major 254 and reads each, tries `mount -L` with the secrets label, and reads every block device whole for a marker written in the secrets volume's file | a QEMU row, a third disk carrying a secrets volume (a fixture made by `gen-btrfs-fixtures.py` with real `mkfs.btrfs`), `--kernel-profile max`, x86-64 KVM | the marker found nowhere; the disk absent from `linuxd`; `btrfsd`'s line that it withheld it | the withholding removed: the marker read through `/dev` (*FIRED*) |
| **R3**: the holder reads the marker through its grant; another app's unit lists its handle table and holds no `files` end; the holder moves its end to a child in another job, whose request is answered `EACCES` | the same image with a test service (NS-4a's rows) | each line | G.5's check removed: the child's request answered with data (*FIRED*) |
| **R3, the description**: a secrets label granted twice, to a unit of another app, or a grant on a non-secrets label | `check-partitions.py`, host and in the build | refused, each by name | each refusal removed (*FIRED*), T1 |
| **The wall** (G.6, B1) | `ferrix-fsproto` host tests over a tmpfs, the fuzz target `fsproto_serve` with a rooted volume | `..` at the root `ENOENT`, `.`/`..` names refused, numbers per channel | each refusal removed |
| **B3**: a holder floods its grant (a full queue kept full, nodes to the bound, writes to the bound) while a Linux program writes, syncs and reads back a file on `/` | QEMU, `max`, `--smp 2` | `linuxd`'s I/O done within its deadline; the holder answered `ENFILE`, `ENOSPC` | (a)-(c) removed (*FIRED*: the deadline missed, or an `ENOMEM`) |
| **F-143** | `test-restart --boot blk`, `test-wine-sync`, `test-wine-socket`, `test-dxvk` with a test holder reading and writing its grant beside them; the other five likewise | the four PASS; the five end on their own causes, no `btrfsd` kill or abort | the same rows on the slice's base, run first |
| Unchanged | `test-btrfsd`, `test-btrfsd-restart`, `test-btrfs`, `test-powerfail`, `test-rustc` (`--set fs=server`), `test-n150 --kernel-profile max`, `test-boot` (default) | PASS as on the base | |

## 6. Order

1. **This note**, to the consultant (B4: these properties as requirements before code); ids from
   the product owner, reserved.
2. **The `btrfsd` side, no NS-4a needed**: G.1-G.3 (withholding) with the R2 row and its control
   and the fixture; G.6 (`Volume::rooted` in `ferrix-fsproto`) with host tests and the fuzz
   target; G.8's zeroing; G.9 (a). One landing.
3. **With NS-4a's version 2**: the `files` kind, the manager's part, `GRANT`/`ATTACH`, G.5, G.9
   (b)-(d), the R3 and B3 rows, the F-143 rows with the second client present.

## 7. Stated, not solved here

* **A disk of its own.** The secrets volume must be on a disk that carries nothing `linuxd` needs,
  since the whole disk is withheld. A secrets partition beside `/` on one disk would need `btrfsd`
  to refuse `linuxd`'s sectors of it and every write to the disk's GUID tables (else a privileged
  program rewrites the table and the next boot hands the sectors out under another partition),
  and `linuxd` to publish partitions from `btrfsd`'s word: a design of its own (Q2).
* **Provisioning** is offline: the operator makes the volume (`mkfs.btrfs -L ferrix-secrets...`)
  and puts the key on it on another machine. A path through any Linux program would have given
  that program the key.
* **Squatting the label**: a root Linux program can write a secrets label on a disk it holds,
  which then is withheld at the next boot, and two volumes with the granted label refuse the
  grant: availability, never the key's confidentiality.
* **One device per volume**: a multi-device btrfs volume is not a secrets volume here.
* **Only under `fs=server`**: the generator refuses a grant in an image without `btrfsd`; under
  `fs=lift` `linuxd` holds the rings.
* **`btrfsd`'s restart** is started again with no channels today (`partmgr` passes `None`), so its
  restart rule does not bring the files service back; that gap is the file server's, unchanged.

## 8. Questions

* **Q1** (product owner): the prefix, `ferrix-secrets`.
* **Q2** (the customer, through the product owner): the N150 has one disk. The MVP's box run needs
  a second disk for the secrets volume, or the shared-disk design of §7 first.
* **Q3** (consultant): the grant's fields from the manager's parse (proposed), or `btrfsd`'s own
  read of the description's VMO.
* **Q4** (consultant): zeroing on free in `btrfsd`'s heap (G.8), its cost on `test-rustc`'s and
  `test-btrfsd`'s times read before it is kept; or zeroing the secrets mount's pages alone, which
  leaves a small file's bytes inline in a tree node uncovered.

## 9. Where it stands

* 2026-12-11: this note, for review before any code (branch `wip/d11k-key-store`).
