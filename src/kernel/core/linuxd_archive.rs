//! linuxd's archive made of the initramfs's own pages, handed on as they lie, and its image
//! loaded before that (L.object.427, `docs/microkernel/FIRST-PROCESS.md` §3.5). Built under
//! `kernel_memory=retyped` only: any other kernel copies the archive whole.

use alloc::sync::Arc;

use ferrix_bootinfo::PAGE_SIZE;

use crate::linuxd_start::{Further, PATH, archive_vmo, load_first};
use crate::mm::{self, initrd_cut};
use crate::object::{job, quota};
use crate::syscall::native::EntryPoint;
use crate::user::space::AddressSpace;
use crate::user::vmo::Vmo;

/// The archive linuxd is given, read only, and its length in bytes.
type Archive = (Arc<Vmo>, u64);

/// What is still to be done once linuxd's image is loaded: the archive to fill with the
/// initramfs from this byte on, at whose expense.
type Unfilled = Option<(Arc<Vmo>, usize, u32)>;

/// The file the image's builder puts behind the programs the kernel or the manager starts:
/// what follows its contents is an archive of its own, all that a root kept in memory is
/// made of, and begins a page.
const NATIVE_END: &[u8] = b"sbin/.native-end";

/// The archive for linuxd. For a root kept in memory (`ferrix.root=tmpfs`) it is what follows
/// [`NATIVE_END`]; for any other root, or with no such file, all of the initramfs. Empty
/// yet, since linuxd's image is still to be read ([`load_last`]); a copy where a further
/// partition loads its own image after this.
///
/// A root kept in memory lets the archive go once it is built, so it is charged to
/// `partition`, whose programs then have its frames. Any other keeps it mapped, and it is
/// nobody's: inside the promise it would be counted into an arena that never has it.
pub(crate) fn hand_archive(
    cmdline: &str,
    further: &[Further],
    partition: &job::Job,
) -> Result<(Archive, Unfilled), &'static str> {
    if !further.is_empty() {
        return Ok((archive_vmo()?, None));
    }
    let in_memory = ferrix_bootinfo::option_in(cmdline, "ferrix.root") == Some("tmpfs");
    let payer = if in_memory {
        partition.quota_index()
    } else {
        quota::NONE
    };
    let (from, length) = mm::with_initrd(|archive| {
        let from = if in_memory { rest_at(archive) } else { 0 };
        (from, archive.len() - from)
    })
    .ok_or("no initramfs")?;
    let vmo = Vmo::new_anonymous((length as u64).div_ceil(PAGE_SIZE))
        .map_err(|_| "no memory for the initramfs")?;
    let unfilled = Some((Arc::clone(&vmo), from, payer));
    Ok(((vmo, length as u64), unfilled))
}

/// Where in `archive` what follows [`NATIVE_END`] begins: its start, with no such file.
fn rest_at(archive: &[u8]) -> usize {
    ferrix_cpio::file_named(archive, NATIVE_END)
        .and_then(|end| (end.as_ptr_range().end as usize).checked_sub(archive.as_ptr() as usize))
        .filter(|at| at.is_multiple_of(PAGE_SIZE as usize))
        .unwrap_or(0)
}

/// Load linuxd's image, the last thing read of the initramfs, then fill its archive and give
/// back what is left.
pub(crate) fn load_last(
    space: &Arc<AddressSpace>,
    unfilled: Unfilled,
) -> Result<EntryPoint, &'static str> {
    let entry = load_first(space)?;
    if let Some((vmo, from, payer)) = unfilled {
        quota::charging_to(payer, || fill(&vmo, from))?;
    }
    initrd_cut::finish();
    if mm::with_initrd(|_| ()).is_some() {
        return Err("the initramfs could not be given back before linuxd's promise");
    }
    Ok(entry)
}

/// Make the initramfs's pages from its byte `from` on the pages of `vmo`. No page is copied
/// but the last, which the archive may share with what the loader put behind it; or all,
/// where `from` begins no page or the allocator does not describe each.
fn fill(vmo: &Vmo, from: usize) -> Result<(), &'static str> {
    let handed_on = initrd_cut::pages(from);
    let first_copied = handed_on
        .as_ref()
        .map_or(0, |pages| pages.end - pages.start);
    mm::with_initrd(|archive| {
        let rest = archive.get(from..).unwrap_or(&[]);
        for (index, page) in (0..).zip(rest.chunks(PAGE_SIZE as usize)) {
            if index >= first_copied {
                vmo.commit_and_write(index, 0, page)
                    .map_err(|_| "the initramfs's copy")?;
            }
        }
        Ok(())
    })
    .ok_or("no initramfs")??;
    if handed_on.is_none() {
        return Ok(());
    }
    let frames = initrd_cut::take_from(from).ok_or("the initramfs could not be taken")?;
    for (index, frame) in (0..).zip(frames) {
        if !(initrd_cut::adopt(frame) && vmo.insert_absent(index, frame)) {
            return Err("a page of the initramfs could not be handed on");
        }
    }
    Ok(())
}

/// Refuse by name, before its image is loaded, a machine with no room for that and an eighth
/// of what is free, linuxd's first promise, beside what the others were promised: loading
/// would end the servers beside linuxd to make room (L.object.345). By the image file's
/// length, its symbols included and its zeroed memory not.
pub(crate) fn refuse_too_small() {
    let image = mm::with_initrd(|archive| {
        ferrix_cpio::file_named(archive, PATH).map_or(0, <[u8]>::len) as u64
    });
    let needed = image.unwrap_or(0).div_ceil(PAGE_SIZE) + mm::free_frames() / 8;
    let unpromised = mm::free_frames().saturating_sub(mm::program_floor());
    if unpromised < needed {
        crate::panic::fatal!(
            crate::panic::catalog::RETYPED,
            "the machine is too small for kernel_memory=retyped: linuxd's image and its first \
             promise need {needed} frames, and {unpromised} are free and nobody's"
        );
    }
}
