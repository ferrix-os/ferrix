//! `/dev/tpm-test`: R2's pass-through control's route to the TPM, and nothing else
//! (`docs/microkernel/TPM-SEALED-KEYS.md` section 9; ledger 11847 amended by 12038 A1 and
//! 12057's B1).
//!
//! The control shows that R2's refusals, not section 3's PCR policy, are what keep a root
//! Linux program of a matching boot from the holder's secret: given a route to the TPM, the
//! program unseals slot 0, and R2's row fails. This node is that route, and it is dead in
//! every landed tree:
//!
//! - [`R2_PASSTHROUGH`] is false. Only a source edit sets it, the control's one plant in
//!   `gate.sh control`, and a host test of xtask holds the landed value to false, so a
//!   planted tree fails `check` and never lands.
//! - Even planted, the node needs a page: `linuxd` gives one only when its boot page names a
//!   handle to the TPM's node ([`ferrix_native_abi::lift::tpm_test_published`]), which the
//!   landed kernel never writes (the control's side commit does, ledger 12057 C1).
//!
//! While either is missing the node is not listed and its name is `ENOENT`, and an open
//! of its number made with `mknod` is `ENOENT` too. Present, it is root's, mode 0600, and
//! serves `pread` and `pwrite` of one aligned 32-bit word at an offset inside the TPM's one
//! page; any other offset, length or alignment is `EINVAL`. There is no `mmap`: the page is
//! mapped in `linuxd` alone.

use ferrix_vfs::{Errno, Result};

use crate::sync::SpinLock;

/// Whether this tree carries R2's pass-through route. False in every landed tree; the
/// control's plant alone makes it true (ledger 12038 A1, B2).
pub const R2_PASSTHROUGH: bool = false;

/// The node's number: `misc`'s major, and a minor Linux leaves for local use (not `tpm0`'s
/// 224).
pub(crate) const MAJOR: u32 = 10;
/// See [`MAJOR`].
pub(crate) const MINOR: u32 = 240;

/// The bytes of the page the node reaches: the TPM's locality-0 page.
pub const PAGE_BYTES: usize = 4096;

/// The TPM's page as `linuxd` mapped it: 32-bit loads and stores at an aligned offset
/// below [`PAGE_BYTES`], which [`read`] and [`write`] have checked.
pub trait Page: Sync {
    /// The 32-bit word at `offset`.
    fn read(&self, offset: usize) -> u32;
    /// Store `value` at `offset`.
    fn write(&self, offset: usize, value: u32);
}

/// The page, once `linuxd` has given it.
static PAGE: SpinLock<Option<&'static dyn Page>> = SpinLock::new(None);

/// Give the node its page: refused, and the node stays absent, unless [`R2_PASSTHROUGH`]
/// holds. Whether it was taken.
pub fn give(page: &'static dyn Page) -> bool {
    if !R2_PASSTHROUGH {
        return false;
    }
    *PAGE.lock() = Some(page);
    true
}

/// Whether the node is in `/dev` on this boot.
pub(crate) fn present() -> bool {
    R2_PASSTHROUGH && PAGE.lock().is_some()
}

/// The page, or `ENOENT` while the node is absent.
fn page() -> Result<&'static dyn Page> {
    if !R2_PASSTHROUGH {
        return Err(Errno::ENOENT);
    }
    (*PAGE.lock()).ok_or(Errno::ENOENT)
}

/// The offset of one aligned word inside the page, or `EINVAL`.
fn word_at(offset: u64, length: usize) -> Result<usize> {
    let offset = usize::try_from(offset).map_err(|_| Errno::EINVAL)?;
    if length != 4 || offset % 4 != 0 || offset >= PAGE_BYTES {
        return Err(Errno::EINVAL);
    }
    Ok(offset)
}

/// An open's check: the node's page is there.
pub(crate) fn open() -> Result<()> {
    page().map(|_| ())
}

/// `pread` of one word.
pub(crate) fn read(offset: u64, buf: &mut [u8]) -> Result<usize> {
    let page = page()?;
    let at = word_at(offset, buf.len())?;
    buf.copy_from_slice(&page.read(at).to_ne_bytes());
    Ok(4)
}

/// `pwrite` of one word.
pub(crate) fn write(offset: u64, data: &[u8]) -> Result<usize> {
    let page = page()?;
    let at = word_at(offset, data.len())?;
    let word: [u8; 4] = data.try_into().map_err(|_| Errno::EINVAL)?;
    page.write(at, u32::from_ne_bytes(word));
    Ok(4)
}
