//! A first image loaded in steps: linuxd's, whose memory in the initramfs is given back as
//! it is copied (`docs/microkernel/K16.md` §4.7).

use alloc::vec::Vec;
use ferrix_bootinfo::PAGE_SIZE;
use ferrix_kernel_first_image::NativeImage;
use ferrix_kernel_interfaces::{FirstImageLoader, ImageTarget};

use super::first_image::{Refused, Target, USER_VIRT_END, place_stack};
use crate::syscall::native::EntryPoint;
use crate::user::space::{AddressSpace, SpaceError};

/// The first image's load in steps, for an image whose memory is given back as it
/// is read ([`crate::linuxd_start`]): the headers judged and every page mapped, writable and empty,
/// with what is left to do written down.
#[derive(Debug, Default)]
pub(crate) struct Steps {
    /// Each piece of the image to copy: where it goes, and the image's offsets of it.
    pub(crate) writes: Vec<(u64, core::ops::Range<usize>)>,
    /// Each run of pages and its `PF_*`, for when all of them are copied.
    protects: Vec<(u64, u64, u32)>,
}

/// The [`Target`] of [`plan_at`]: maps, and writes the rest down.
struct Planned<'a> {
    space: &'a AddressSpace,
    image: &'a [u8],
    steps: core::cell::RefCell<Steps>,
}

impl ImageTarget for Planned<'_> {
    type Error = SpaceError;
    const PAGE_SIZE: u64 = PAGE_SIZE;
    const USER_END: u64 = USER_VIRT_END;

    fn machine() -> u16 {
        Target::machine()
    }

    fn map_zeroed(&self, at: u64, len: u64) -> Result<(), SpaceError> {
        Target(self.space).map_zeroed(at, len)
    }

    fn write_image(&self, at: u64, bytes: &[u8]) -> Result<(), SpaceError> {
        let from = (bytes.as_ptr() as usize)
            .checked_sub(self.image.as_ptr() as usize)
            .filter(|from| from + bytes.len() <= self.image.len())
            .ok_or(SpaceError::BadRange)?;
        let piece = (at, from..from + bytes.len());
        crate::fallible::try_push(&mut self.steps.borrow_mut().writes, piece)
            .map_err(|_| SpaceError::OutOfMemory)
    }

    fn protect_image(&self, at: u64, len: u64, flags: u32) -> Result<(), SpaceError> {
        crate::fallible::try_push(&mut self.steps.borrow_mut().protects, (at, len, flags))
            .map_err(|_| SpaceError::OutOfMemory)
    }
}

/// The first of the load's steps: what is left, and where `image`
/// enters. The caller copies [`Steps::writes`] with [`write_piece`] and ends with [`finish`]; nothing runs in
/// `space` before that.
///
/// # Errors
///
/// As the load in one step's ([`super::first_image`]).
pub(crate) fn plan_at(
    space: &AddressSpace,
    image: &[u8],
    base: u64,
) -> Result<(Steps, u64), Refused> {
    let planned = Planned {
        space,
        image,
        steps: core::cell::RefCell::default(),
    };
    let entry = NativeImage::install(&planned, image, base)?;
    Ok((planned.steps.into_inner(), entry))
}

/// Copy `bytes` of the image to `at`.
///
/// # Errors
///
/// As the load in one step's ([`super::first_image`]), for no memory.
pub(crate) fn write_piece(space: &AddressSpace, at: u64, bytes: &[u8]) -> Result<(), Refused> {
    Ok(Target(space).write_image(at, bytes)?)
}

/// The last step: every page gets its permissions, and the stack is placed.
///
/// # Errors
///
/// As the load in one step's ([`super::first_image`]).
pub(crate) fn finish(
    space: &AddressSpace,
    steps: &Steps,
    entry: u64,
) -> Result<EntryPoint, Refused> {
    for &(at, len, flags) in &steps.protects {
        Target(space).protect_image(at, len, flags)?;
    }
    let stack = place_stack(space)?;
    Ok(EntryPoint { entry, stack })
}
