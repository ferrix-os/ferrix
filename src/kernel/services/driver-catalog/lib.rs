//! Driver image selection and restart consistency checks.
#![no_std]
#![forbid(unsafe_code)]

use ferrix_kernel_interfaces::DriverCatalog;

/// The initramfs driver manifest and its FNV-1a restart check.
#[derive(Debug)]
pub struct Catalog;

/// FNV-1a's 64-bit offset basis and prime.
const FNV_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// `hash` carried over `bytes`, FNV-1a.
fn fnv(hash: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(hash, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(FNV_PRIME)
    })
}

impl DriverCatalog for Catalog {
    const PROGRAM: &[u8] = b"/sbin/devmgr";
    const MANIFEST: &[u8] = b"/lib/drivers/MANIFEST";
    const DIRECTORY: &[u8] = b"/lib/drivers";

    fn names<const N: usize>(text: &[u8]) -> impl Iterator<Item = [u8; N]> {
        text.split(|&byte| byte == b'\n')
            .filter(|line| !line.is_empty() && line.len() <= N)
            .map(|line| {
                let mut name = [0; N];
                for (slot, byte) in name.iter_mut().zip(line) {
                    *slot = *byte;
                }
                name
            })
    }

    fn name_bytes(name: &[u8]) -> &[u8] {
        name.split(|&b| b == 0).next().unwrap_or_default()
    }

    fn fingerprint<T>(
        program: &[u8],
        images: &[T],
        pages: &[u64],
        page_size: usize,
        mut read: impl FnMut(&T, u64, usize, &mut [u8]) -> Option<()>,
    ) -> Option<u64> {
        const PIECE: usize = 512;
        let mut hash = fnv(FNV_BASIS, program);
        let mut piece = [0_u8; PIECE];
        for (image, &count) in images.iter().zip(pages) {
            for index in 0..count {
                for offset in (0..page_size).step_by(PIECE) {
                    read(image, index, offset, &mut piece)?;
                    hash = fnv(hash, &piece);
                }
            }
        }
        Some(hash)
    }
}

#[cfg(test)]
mod driver_catalog_check;
