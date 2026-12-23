//! The kernel's one remaining native loader (`docs/microkernel/K15.md` §2.4).
//!
//! Every process a program starts is mapped by its creator, with the library
//! `ferrix-process-builder`; the kernel parses no image a program can name in a
//! `personality=user` build. The ones it starts itself have no creator: `devmgr`,
//! and in that build the partition manager and `linuxd` (`docs/MICROKERNEL.md`
//! §5). This loads those, from bytes read out of the initramfs, which K14 vouches
//! for. In `present` and `desktop` `ferrix.devmgr=init` still has it parse what
//! pid 1 left at `/sbin/devmgr`, as those shapes always have (§2.4).
//!
//! Every page is anonymous and copied: nothing is mapped from a file, which keeps
//! a driver from faulting on a disk it serves (`docs/DEVMGR.md` §5). No page is
//! both writable and executable, and a malformed image is refused, never a stop.

use ferrix_bootinfo::PAGE_SIZE;
#[cfg(not(ferrix_restricted_window = "on"))]
pub(super) use ferrix_bootinfo::USER_VIRT_END;

/// Below the window's root slot, which no image reaches (`restricted_window`, K11 §2.1).
#[cfg(ferrix_restricted_window = "on")]
pub(super) const USER_VIRT_END: u64 = 255 << 39;
use ferrix_elf::{PF_R, PF_W, PF_X};
use ferrix_kernel_first_image::NativeImage;
use ferrix_kernel_interfaces::{FirstImageLoader, ImageTarget};
use ferrix_native_abi::types::{NATIVE_STACK_GUARD, NATIVE_STACK_SIZE};
use ferrix_vma::VmaFlags;

use crate::syscall::native::EntryPoint;
use crate::syscall::uaccess;
use crate::user::space::{AddressSpace, SpaceError};

/// Where a position-independent first image goes: the Linux loader's place, two
/// thirds of the way up the user half, which the library shares.
const PIE_BASE: u64 = (USER_VIRT_END / 3 * 2) & !(PAGE_SIZE - 1);

/// The top of its stack: as the library places it, below the last page.
const STACK_TOP: u64 = (USER_VIRT_END - PAGE_SIZE) & !15;

/// Why the selected first image could not be installed.
pub(crate) type Refused = ferrix_kernel_first_image::Refused<SpaceError>;

pub(super) struct Target<'a>(pub(super) &'a AddressSpace);

impl ImageTarget for Target<'_> {
    type Error = SpaceError;
    const PAGE_SIZE: u64 = PAGE_SIZE;
    const USER_END: u64 = USER_VIRT_END;

    fn machine() -> u16 {
        crate::arch::ARCH.elf_machine()
    }

    fn map_zeroed(&self, at: u64, len: u64) -> Result<(), SpaceError> {
        self.0
            .map_anonymous(at, len, VmaFlags::READ_WRITE)
            .map(|_| ())
    }

    fn write_image(&self, at: u64, bytes: &[u8]) -> Result<(), SpaceError> {
        uaccess::copy_to_user(self.0, at, bytes).map_err(|_| SpaceError::OutOfMemory)
    }

    fn protect_image(&self, at: u64, len: u64, flags: u32) -> Result<(), SpaceError> {
        self.0.protect(at, len, permissions(flags))
    }
}

/// Load `image` into `space`, which must be empty: every loadable segment,
/// its file bytes copied, then permissions by page; the stack, with a guard
/// either side. Answers where it enters.
///
/// # Errors
///
/// [`Refused`]. The space may then hold part of the image; its process is ended
/// by the caller and never run.
pub(crate) fn load(space: &AddressSpace, image: &[u8]) -> Result<EntryPoint, Refused> {
    load_at(space, image, PIE_BASE)
}

/// [`load`], a position-independent image going to `base`: linuxd's, in its
/// region (`docs/microkernel/M5-LIFT.md` §6).
pub(crate) fn load_at(
    space: &AddressSpace,
    image: &[u8],
    base: u64,
) -> Result<EntryPoint, Refused> {
    let entry = NativeImage::install(&Target(space), image, base)?;
    let stack = place_stack(space)?;
    Ok(EntryPoint { entry, stack })
}

/// The stack and its guard, where the library places a child's. Above it is the user
/// half's last page, which no mapping may take (`user::space::MAP_TOP`), so the space
/// itself is the guard there.
pub(super) fn place_stack(space: &AddressSpace) -> Result<u64, Refused> {
    let low = STACK_TOP - NATIVE_STACK_SIZE;
    let _ = space.map_anonymous(low, NATIVE_STACK_SIZE, VmaFlags::READ_WRITE)?;
    let _ = space.map_anonymous(low - NATIVE_STACK_GUARD, NATIVE_STACK_GUARD, VmaFlags::NONE)?;
    Ok(STACK_TOP)
}

/// `PF_*` as region flags.
fn permissions(flags: u32) -> VmaFlags {
    VmaFlags {
        read: flags & PF_R != 0,
        write: flags & PF_W != 0,
        execute: flags & PF_X != 0,
        ..VmaFlags::NONE
    }
}
