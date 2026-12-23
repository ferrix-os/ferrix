//! linuxd's archive and image moved out of the initramfs, each stretch's memory given back
//! before the next is read, for a root kept in memory (`docs/microkernel/K16.md` §4.7,
//! L.object.427). Built under `kernel_memory=retyped` only: any other kernel copies the
//! archive whole and loads the image in one step, [`crate::linuxd_start`]'s.

use alloc::sync::Arc;

use ferrix_bootinfo::PAGE_SIZE;

use crate::console::println;
use crate::linuxd_start::{Further, IMAGE_BASE, PATH, archive_vmo, load_first};
use crate::object::{job, quota};
use crate::user::space::AddressSpace;
use crate::user::vmo::Vmo;

/// The archive linuxd is given, read only, and its length in bytes.
type Archive = (Arc<Vmo>, u64);

/// Where linuxd's image is in the initramfs, when that is all that is left of it.
type Left = Option<core::ops::Range<usize>>;

/// The archive for linuxd: moved for a root kept in memory with no partition beside it,
/// since a further one loads its image from the initramfs after this, and copied for any
/// other. A moved one is `partition`'s own, inside its promise: linuxd lets it go once the
/// root is built, and what it held is then its programs'.
pub(crate) fn hand_archive(
    cmdline: &str,
    further: &[Further],
    partition: &job::Job,
) -> Result<(Archive, Left), &'static str> {
    if root_in_memory(cmdline) && further.is_empty() {
        let (archive, image) = move_archive(partition)?;
        return Ok((archive, Some(image)));
    }
    Ok((archive_vmo()?, None))
}

/// Load linuxd's image, the last thing read of the initramfs. `left` is where it is when
/// it is all that is left ([`move_archive`]).
pub(crate) fn load_last(
    space: &Arc<AddressSpace>,
    left: Left,
) -> Result<crate::syscall::native::EntryPoint, &'static str> {
    match left {
        Some(image) => load_moved(space, &image),
        None => load_first(space),
    }
}

/// Say why linuxd's image was refused.
fn refused(why: &crate::discovery::first_image::Refused) -> &'static str {
    println!("  linuxd   image refused: {why:?}");
    "linuxd's image was refused"
}

/// Whether the archive's file `name` is a program the kernel alone starts, before linuxd
/// or beside it: no Linux program runs one, and a root in memory that held them held every
/// byte of them twice (`docs/microkernel/K16.md` §4.7). `MANIFEST` is linuxd's to read.
/// A server this list lacks is only held twice, as all were.
fn started_by_the_kernel(name: &[u8]) -> bool {
    const PROGRAMS: [&[u8]; 7] = [
        PATH,
        b"sbin/btrfsd",
        b"sbin/devmgr",
        b"sbin/netd",
        b"sbin/partmgr",
        b"sbin/restricted-check",
        b"sbin/tpmd",
    ];
    let driver = name.starts_with(b"lib/drivers/") && name != b"lib/drivers/MANIFEST";
    driver || PROGRAMS.contains(&name)
}

/// Whether `/` is kept in memory by name (`ferrix.root=tmpfs`): the archive is then read
/// once, and let go.
fn root_in_memory(cmdline: &str) -> bool {
    ferrix_bootinfo::option_in(cmdline, "ferrix.root") == Some("tmpfs")
}

/// Write `bytes` to `vmo` from `at` on, a page at a time.
fn write_from(vmo: &Vmo, mut at: usize, mut bytes: &[u8]) -> Result<(), &'static str> {
    while !bytes.is_empty() {
        let offset = at % PAGE_SIZE as usize;
        let (now, later) = bytes.split_at(bytes.len().min(PAGE_SIZE as usize - offset));
        vmo.commit_and_write((at / PAGE_SIZE as usize) as u64, offset, now)
            .map_err(|_| "the initramfs's copy")?;
        at += now.len();
        bytes = later;
    }
    Ok(())
}

/// What of the archive a root in memory is made of, and where linuxd's image is in it.
struct Parts {
    /// The archive's offsets of what linuxd is given, in order; put together they are an
    /// archive.
    kept: alloc::vec::Vec<core::ops::Range<usize>>,
    /// Those of linuxd's image.
    image: core::ops::Range<usize>,
}

/// The archive's [`Parts`]: all but the programs [`started_by_the_kernel`].
fn parts_of(archive: &[u8]) -> Result<Parts, &'static str> {
    let within = |piece: &[u8]| {
        let start = (piece.as_ptr() as usize).checked_sub(archive.as_ptr() as usize)?;
        Some(start..start + piece.len())
    };
    let image = ferrix_cpio::file_named(archive, PATH)
        .and_then(within)
        .ok_or("no such image")?;
    let mut kept: alloc::vec::Vec<core::ops::Range<usize>> = alloc::vec::Vec::new();
    for piece in ferrix_cpio::Archive::new(archive).without(started_by_the_kernel) {
        let piece = within(piece).ok_or("the initramfs's parts")?;
        match kept.last_mut() {
            Some(last) if last.end == piece.start => last.end = piece.end,
            _ => crate::fallible::try_push(&mut kept, piece)
                .map_err(|_| "no memory for the initramfs's parts")?,
        }
    }
    // A second name of the image keeps it among the parts, which could not be moved past it.
    if kept
        .iter()
        .any(|part| part.start < image.end && image.start < part.end)
    {
        return Err("linuxd's image has two names in the initramfs");
    }
    Ok(Parts { kept, image })
}

/// The bytes of the initramfs held twice at a time while it is moved.
const STRETCH: usize = 64 << 10;

/// The initramfs while it is given back a stretch at a time, read by the offsets it had
/// when it was whole.
struct Lent {
    /// The offset of the first byte still lent.
    first: usize,
}

impl Lent {
    /// Lend `part` to `take`.
    fn lend<T>(
        &self,
        part: core::ops::Range<usize>,
        take: impl FnOnce(&[u8]) -> Result<T, &'static str>,
    ) -> Result<T, &'static str> {
        let (start, end) = (
            part.start.checked_sub(self.first),
            part.end.checked_sub(self.first),
        );
        crate::mm::with_initrd(|lent| {
            let part = start.zip(end).and_then(|(start, end)| lent.get(start..end));
            take(part.ok_or("a part of the initramfs that is given back")?)
        })
        .ok_or("no initramfs")?
    }

    /// Give back all but `part`.
    fn keep(&mut self, part: core::ops::Range<usize>) -> Result<(), &'static str> {
        const CUT: &str = "the initramfs could not be cut";
        let start = part.start.checked_sub(self.first).ok_or(CUT)?;
        let end = part.end.checked_sub(self.first).ok_or(CUT)?;
        let now = crate::mm::initrd_cut::narrow_initrd(start..end).ok_or(CUT)?;
        self.first = part.start - now.start;
        Ok(())
    }
}

/// The archive for a root kept in memory, as a VMO without the programs
/// [`started_by_the_kernel`], moved there rather than copied: each stretch's frames go to
/// the allocator once it is written, from both ends towards linuxd's image, so the two
/// copies together never hold more than the archive and a stretch, though the whole of it
/// must be promised first (`docs/microkernel/K16.md` §4.7). What is left of the initramfs
/// is that image; answers where it is in what is.
fn move_archive(partition: &job::Job) -> Result<(Archive, core::ops::Range<usize>), &'static str> {
    let parts = crate::mm::with_initrd(parts_of).ok_or("no initramfs")??;
    let length: usize = parts.kept.iter().map(core::ops::Range::len).sum();
    // The promise first: a job is promised memory only while nothing is charged to it.
    partition
        .set_kernel_reservation((length as u64).next_multiple_of(PAGE_SIZE))
        .map_err(|why| {
            if let quota::ReserveError::Short(short) = why {
                crate::panic::fatal!(
                    crate::panic::catalog::RETYPED,
                    "the machine is too small for kernel_memory=retyped: linuxd's archive of \
                     {length} bytes is {short} frames more than can be promised"
                );
            }
            "no promise for the initramfs's copy"
        })?;
    let (archive, image) =
        quota::charging_to(partition.quota_index(), || move_parts(&parts, length))?;
    Ok(((archive, length as u64), image))
}

/// [`move_archive`]'s move of `parts`, `length` bytes together.
fn move_parts(
    Parts { kept, image }: &Parts,
    length: usize,
) -> Result<(Arc<Vmo>, core::ops::Range<usize>), &'static str> {
    let vmo = Vmo::new_anonymous((length as u64).div_ceil(PAGE_SIZE))
        .map_err(|_| "no memory for the initramfs")?;
    let mut lent = Lent { first: 0 };
    let mut stretch = |from: core::ops::Range<usize>, to: usize, left: core::ops::Range<usize>| {
        lent.lend(from, |bytes| write_from(&vmo, to, bytes))?;
        lent.keep(left)
    };
    let end = kept
        .last()
        .map_or(image.end, |last| last.end.max(image.end));
    let mut to = 0_usize;
    for part in kept.iter().filter(|part| part.start < image.start) {
        let mut from = part.clone();
        while !from.is_empty() {
            let now = from.start..from.end.min(from.start + STRETCH);
            from.start = now.end;
            let written = now.len();
            stretch(now.clone(), to, now.end..end)?;
            to += written;
        }
    }
    let mut to = length;
    for part in kept.iter().rev().filter(|part| part.start >= image.start) {
        let mut from = part.clone();
        while !from.is_empty() {
            let now = from.start.max(from.end.saturating_sub(STRETCH))..from.end;
            from.end = now.start;
            to -= now.len();
            stretch(now.clone(), to, image.start..now.start)?;
        }
    }
    let start = image.start - lent.first;
    Ok((vmo, start..start + image.len()))
}

/// Move the image at `image`, all that is left of the initramfs, into linuxd's pages as
/// the archive was: each stretch's frames given back once it is copied.
fn load_moved(
    space: &Arc<AddressSpace>,
    image: &core::ops::Range<usize>,
) -> Result<crate::syscall::native::EntryPoint, &'static str> {
    use crate::discovery::image_steps::{finish, plan_at, write_piece};
    let (steps, entry) = crate::mm::with_initrd(|lent| {
        let image = lent.get(image.clone()).ok_or("no such image")?;
        plan_at(space, image, IMAGE_BASE).map_err(|why| refused(&why))
    })
    .ok_or("no initramfs")??;
    let mut lent = Lent { first: 0 };
    let mut pieces = steps.writes.iter().peekable();
    while let Some((at, piece)) = pieces.next() {
        // What a later piece reads again stays: segments may share the page between them.
        let next = pieces.peek().map_or(image.len(), |(_, next)| next.start);
        let mut from = piece.clone();
        while !from.is_empty() {
            let now = from.start..from.end.min(from.start + STRETCH);
            from.start = now.end;
            let to = at + (now.start - piece.start) as u64;
            let keep = now.end.min(next);
            lent.lend(image.start + now.start..image.start + now.end, |bytes| {
                write_piece(space, to, bytes).map_err(|why| refused(&why))
            })?;
            lent.keep(image.start + keep..image.end)?;
        }
    }
    finish(space, &steps, entry).map_err(|why| refused(&why))
}
