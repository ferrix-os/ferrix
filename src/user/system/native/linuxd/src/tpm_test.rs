//! R2's pass-through control's page (ledger 11847 amended by 12038 A1, 12057's B1): in that
//! control's run alone, the boot page names a handle to the TPM's node, and linuxd maps its
//! first aperture, locality 0's page, here, uncached, for `/dev/tpm-test`
//! (`ferrix_kernel_load::fs::tpm_test`). Nothing of it is mapped into a Linux program.
//!
//! In every landed tree nothing here runs: `R2_PASSTHROUGH` is false, and the landed kernel
//! writes no handle (`ferrix_native_abi::lift::tpm_test_published`).

use ferrix_kernel_core::console;
use ferrix_kernel_load::fs::tpm_test::{self, PAGE_BYTES, Page};
use ferrix_native::device::Device;
use ferrix_native::handle::OwnedHandle;
use ferrix_native_abi::handle::Handle;
use ferrix_native_abi::types::IoMappingSpec;
use ferrix_rt::Kernel;

/// The page, mapped at `base` in linuxd's own space for the life of the program.
struct Mapped {
    /// Its first byte's address.
    base: usize,
}

impl Page for Mapped {
    fn read(&self, offset: usize) -> u32 {
        // SAFETY: (DEVICE) `fs::tpm_test` checked `offset` aligned and below the page's
        // length; the mapping is the page's, uncached, and is never unmapped.
        unsafe { core::ptr::read_volatile((self.base + offset) as *const u32) }
    }

    fn write(&self, offset: usize, value: u32) {
        // SAFETY: as `read`.
        unsafe { core::ptr::write_volatile((self.base + offset) as *mut u32, value) }
    }
}

/// Map the TPM node `handle` names and give its page to `/dev/tpm-test`, or say why not.
pub(crate) fn give(handle: u32) {
    let device = Device::from_owned(OwnedHandle::from_raw(Kernel, Handle(handle)));
    let mapped = device
        .aperture(0)
        .ok()
        .filter(|aperture| aperture.len == PAGE_BYTES as u64)
        .and_then(|aperture| {
            device
                .io_mapping(IoMappingSpec {
                    phys: aperture.phys,
                    len: aperture.len,
                })
                .ok()
        })
        .and_then(|mapping| {
            let base = mapping.map(None).ok()?;
            #[expect(
                clippy::mem_forget,
                reason = "kept mapped for the program's life: its handle stays open"
            )]
            core::mem::forget(mapping);
            Some(base)
        });
    let Some(base) = mapped else {
        console::write_bytes(b"  linuxd   the TPM's page could not be mapped: no /dev/tpm-test\n");
        return;
    };
    let page: &'static Mapped = alloc::boxed::Box::leak(alloc::boxed::Box::new(Mapped { base }));
    if tpm_test::give(page) {
        console::write_bytes(
            b"  linuxd   R2 pass-through control: /dev/tpm-test serves the TPM's page\n",
        );
    }
}
