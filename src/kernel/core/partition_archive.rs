//! The archive the partitions are given, made of the initramfs's own pages and handed on as
//! they lie (L.object.427, `docs/microkernel/FIRST-PROCESS.md` §3.5).

use alloc::sync::Arc;

use ferrix_bootinfo::PAGE_SIZE;

use crate::mm::{self, initrd_cut};
use crate::object::quota;
use crate::user::vmo::Vmo;

/// The archive, read only to whoever is given it, and its length in bytes.
pub(crate) type Archive = (Arc<Vmo>, u64);

/// Hand the initramfs on, the last thing done with it, at `payer`'s expense: what follows the
/// contents of the file `behind`, or all of it where that is empty. What is before goes back
/// to the allocator. No page is copied but the last, which the archive may share with what the
/// loader put behind it.
pub(crate) fn hand_on(behind: &[u8], payer: u32) -> Result<Archive, &'static str> {
    quota::charging_to(payer, || {
        let (from, vmo, length) = mm::with_initrd(|archive| {
            let from = if behind.is_empty() {
                0
            } else {
                ferrix_cpio::file_named(archive, behind)
                    .ok_or("the file the archive begins behind is not in it")?
                    .as_ptr_range()
                    .end as usize
                    - archive.as_ptr() as usize
            };
            let (whole, last) = archive
                .get(from..)
                .unwrap_or(&[])
                .as_chunks::<{ PAGE_SIZE as usize }>();
            let whole = whole.len() as u64;
            let vmo = Vmo::new_anonymous(whole + u64::from(!last.is_empty()))
                .map_err(|_| "no memory for the archive")?;
            if !last.is_empty() {
                vmo.commit_and_write(whole, 0, last)
                    .map_err(|_| "the archive's last page")?;
            }
            Ok::<_, &'static str>((from, vmo, (archive.len() - from) as u64))
        })
        .ok_or("no initramfs")??;
        let frames = initrd_cut::take_from(from).ok_or("the archive does not begin a page")?;
        for (index, frame) in (0..).zip(frames) {
            if !(initrd_cut::adopt(frame) && vmo.insert_absent(index, frame)) {
                return Err("a page of the initramfs could not be handed on");
            }
        }
        initrd_cut::finish();
        Ok((vmo, length))
    })
}
