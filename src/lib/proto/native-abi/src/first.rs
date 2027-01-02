//! What the kernel writes on a first process's bootstrap channel
//! (`docs/MICROKERNEL.md` §5, `docs/microkernel/BOOT-AUTHORITY.md` §3): the
//! partition manager's. `devmgr` keeps DEVICES, and `linuxd` its boot page.
//!
//! One message, sixteen bytes and its handles: the magic, the version, how many devices, and
//! how many bytes the image's description has, none at all where there is none; then, in this order, the job, the debug log, the
//! description if there is one, and every device the description lists, in its table's order.
//! What else the manager needs it asks for (`needs`).
//!
//! Its length is said, since a VMO has whole pages and a file cut short would read as one
//! that ends in zeros. That there is none is said, never left to be inferred from a handle that is missing: a
//! manager that took one for the other would leave a safety partition unstarted and say
//! READY (`docs/microkernel/FIRST-PROCESS.md` §5, S2).

/// The message's first word.
pub const FIRST_MAGIC: u32 = u32::from_le_bytes(*b"FXBA");
/// The one version.
pub const FIRST_VERSION: u32 = 4;
/// Bytes of the message.
pub const FIRST_BYTES: usize = 16;
/// The handles before the devices: the job, the debug log, the description.
pub const FIRST_FIXED_HANDLES: usize = 3;
/// All the handles where there is no description: the job and the debug log.
pub const FIRST_HANDLES_ALONE: usize = 2;
/// READY's first word: the manager to the kernel, once every partition it is to
/// start has started. Started, not healthy.
pub const READY_MAGIC: u32 = u32::from_le_bytes(*b"FXRY");

/// The message: how many devices follow the fixed handles, and `described`, the bytes of the
/// image's description, 0 without one.
#[must_use]
pub fn encode(devices: u32, described: usize) -> [u8; FIRST_BYTES] {
    let mut out = [0; FIRST_BYTES];
    let described = u32::try_from(described).unwrap_or(u32::MAX);
    let words = [FIRST_MAGIC, FIRST_VERSION, devices, described];
    for (slot, word) in out.as_chunks_mut::<4>().0.iter_mut().zip(words) {
        *slot = word.to_le_bytes();
    }
    out
}

/// How many devices `bytes` says, and how long the description is; `None` for any other
/// bytes, a device without a description among them.
#[must_use]
pub fn decode(bytes: &[u8]) -> Option<(u32, u32)> {
    let words = bytes.as_chunks::<4>().0;
    let words = <&[[u8; 4]; 4]>::try_from(words).ok()?;
    let [magic, version, devices, described] = words.map(u32::from_le_bytes);
    let good = bytes.len() == FIRST_BYTES && magic == FIRST_MAGIC && version == FIRST_VERSION;
    let agrees = described != 0 || devices == 0;
    (good && agrees).then_some((devices, described))
}

#[cfg(test)]
mod tests;
