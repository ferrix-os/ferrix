//! What the kernel writes on a first process's bootstrap channel
//! (`docs/MICROKERNEL.md` §5, `docs/microkernel/BOOT-AUTHORITY.md` §3): the
//! partition manager's. `devmgr` keeps DEVICES, and `linuxd` its boot page.
//!
//! One message, twenty-four bytes and its handles: the magic, the version, how many
//! images, how many devices, the memory left to the manager and all it starts, and whether
//! the image has a description; then, in this order, the job, the debug log, the
//! description if there is one, each partition's image but the machine's own one's, and each
//! partition's devices, the last two in the description's order.
//!
//! That there is none is said, never left to be inferred from a handle that is missing: a
//! manager that took one for the other would leave a safety partition unstarted and say
//! READY (`docs/microkernel/FIRST-PROCESS.md` §5, S2).

/// The message's first word.
pub const FIRST_MAGIC: u32 = u32::from_le_bytes(*b"FXBA");
/// The one version.
pub const FIRST_VERSION: u32 = 3;
/// Bytes of the message.
pub const FIRST_BYTES: usize = 24;
/// The handles before the images: the job, the debug log, the description.
pub const FIRST_FIXED_HANDLES: usize = 3;
/// All the handles where there is no description: the job and the debug log.
pub const FIRST_HANDLES_ALONE: usize = 2;
/// READY's first word: the manager to the kernel, once every partition it is to
/// start has started. Started, not healthy.
pub const READY_MAGIC: u32 = u32::from_le_bytes(*b"FXRY");

/// The message: how many images and devices follow the fixed handles, and the `share` of
/// the machine's memory, in bytes and said in pages, that is the manager's and its
/// partitions': a promise under `kernel_memory=retyped`, and elsewhere what one would be.
/// Of that, linuxd's arena leaves out the manager's part and one file server's alone
/// (L.object.431): the reserve pages of a description's other rows are in the share and
/// in no arena's way. `described`: whether the image has a description.
#[must_use]
pub fn encode(images: u32, devices: u32, share: u64, described: bool) -> [u8; FIRST_BYTES] {
    let mut out = [0; FIRST_BYTES];
    for (slot, word) in out.as_chunks_mut::<4>().0.iter_mut().zip([
        FIRST_MAGIC,
        FIRST_VERSION,
        images,
        devices,
        (share >> 12) as u32,
        u32::from(described),
    ]) {
        slot.copy_from_slice(&word.to_le_bytes());
    }
    out
}

/// How many images and devices `bytes` says, the share, and whether there is a
/// description; `None` for any other bytes, an image or a device without a description
/// among them.
#[must_use]
pub fn decode(bytes: &[u8]) -> Option<(u32, u32, u64, bool)> {
    if bytes.len() != FIRST_BYTES {
        return None;
    }
    let word = |at: usize| {
        bytes
            .get(at..at + 4)
            .and_then(|four| <[u8; 4]>::try_from(four).ok())
            .map(u32::from_le_bytes)
    };
    (word(0)? == FIRST_MAGIC && word(4)? == FIRST_VERSION).then_some(())?;
    let (images, devices) = (word(8)?, word(12)?);
    let described = match word(20)? {
        0 if images == 0 && devices == 0 => false,
        1 => true,
        _ => return None,
    };
    Some((images, devices, u64::from(word(16)?) << 12, described))
}

#[cfg(test)]
mod tests;
