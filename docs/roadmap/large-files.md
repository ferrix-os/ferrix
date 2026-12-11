# Large files for native services  ·  *≈ 40 points, a first guess; NS-7b's 18 of them designed*

Placed after *Rust's `std` for native programs* without a number of its own,
asked for by the customer on 2026-12-12. Not started.

A native service has no storage of its own: what it serves comes in **data
images**, sealed read-only files carried in the initramfs and handed to a unit
by the description (`docs/microkernel/NATIVE-SERVICES.md`, NS-5a). A data image
lives in memory for the whole boot, its digest is named in the description and
so measured into PCR 9, and changing it is a new image and, where a key is
sealed to the TPM, a new approval (`docs/microkernel/TPM-SEALED-KEYS.md` §14).
That fits a small site. It does not fit a release image of a gigabyte or more,
or content that changes daily: the apps component's web server today buffers a
whole answer (at most 16 MiB) in a unit limited to 32 MiB, and answers no
`Range` request.

## The work

**The platform: `btrfsd` by grant, NS-7b (18 points, designed).**
NATIVE-SERVICES.md §6: a unit gets a `files` link carrying a grant from the
description, a volume by label and a directory in it as the channel's root,
read-only or read-write; `btrfsd` reads the grant from the description, not from
the client, answers `EROFS` to every write on a read-only channel, keeps `..` at
the root a wall, and `NARROW` hands a child a channel no wider than its own. The
manifest's `[[service.grant]]`, the generator and the checker go with it. The
description's `LINK_FILES` kind is already in `partition-desc`; nothing reads it
yet. Reviewed as a design (ledger 11563, OK IF B1-B4); the first slice proposed
for a key store is parked (`park/d11k-key-store`, ledger 11609 E1-E6). `btrfsd`
links the item's `ferrix-btrfs` crates, and under `fs=server` it becomes item
code at M7 (docs/microkernel/BTRFSD.md, BD.7), so its code goes to the
consultant's review. A content volume's bytes are hostile input to that parser,
as every volume's are: a grant decides what a unit may reach, not whether the
bytes are the ones published.

**The app's side, in the apps component (about 13 to 20 points).** Its file
unit reads through its `btrfsd` channel instead of a mapped data image; an
answer goes through the units in chunks over the rings' existing flow control
instead of whole, so a file's size is bounded by the volume and not by a
unit's memory; `Range` and `If-Range` with `206` let a large download resume;
and its configuration gains a static service backed by a grant instead of a
bundle's digest.

**What vouches for the bytes (a decision, after the consultant's design review,
and sized there).** A volume is not measured into PCR 9 as a data image is, and
a read-only grant says only what a unit may read, not that the bytes are the
ones published. The route already reviewed for live content is the signed bundle
(ledger 12100 T-A1, A1-A5, and 12145 until NS-7): content is accepted only under
a signature by a content key the release key delegates, checked by one existing
verifier, verified before it is served, and refused below the minimum version
and serial. For a volume that is a signed manifest on the volume naming a digest
for every chunk: the file unit verifies the manifest before it serves the volume
and each chunk as it streams it, and refuses a chunk whose digest differs. The
other choices are per-chunk digests in a sealed data image, which is measured
and so needs a new approval for every change, or no check at the server, only
for files whose consumer checks them itself (release images with published
signatures) and never for a site's pages, which 12100 keeps under T-A1. The
customer's to choose.

**A deployment (about 3 points).** A content volume made with `mkfs.btrfs
--rootdir` (no privilege needed), carrying its signed manifest, and attached as
one more disk. Its contents change by replacing the volume and restarting the
machine, without a new TPM approval, since neither the volume nor its manifest
is in PCR 9: the content key's signature vouches for them instead, and a revoked
content key is refused only once a measured update raises the minimum serial
(ledger 12145 M1). A site's pages may move there only under that signed
manifest.

**Exit**, on the signed-manifest route (another choice rewrites it): a native
service serves a file larger than its machine's memory from a read-only grant; a
resumed download (`Range`) returns the same bytes as a whole one; a write
through the read-only channel answers `EROFS`; a chunk changed on the volume
after signing is refused, and so is a manifest below the minimum version, each
with a control; and the content volume, under a new signed manifest, is replaced
without a new TPM approval; on x86-64 under `max`.