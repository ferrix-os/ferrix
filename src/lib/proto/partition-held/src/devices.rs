//! What ring 0 reads of a description: the header and the device table behind it
//! (`docs/microkernel/FIRST-PROCESS.md` §9.4, L.object.447). The devices named here are kept
//! from `devmgr`, whatever anyone in ring 3 does or says; nothing behind the table is looked at.

use crate::{
    DEVICE_BYTES, FLAG_NEEDS_CERTIFIED, HEADER_BYTES, MAGIC, MAX_LISTED, VERSION, half, word,
};

/// The devices a description names, and how long the manager is given. The default is an
/// image's that has none.
#[derive(Clone, Copy, Debug, Default)]
pub struct Devices<'a> {
    table: &'a [[u8; DEVICE_BYTES]],
    /// How long the manager has to say READY, in milliseconds; 0 for the kernel's default.
    pub ready_millis: u32,
}

impl<'a> Devices<'a> {
    /// The table of `file`, or `None` where it is no description, the table does not fit it or
    /// the manager's first message, or a device has a flag nobody knows.
    #[must_use]
    pub fn read(file: &'a [u8]) -> Option<Self> {
        let header = file.first_chunk::<HEADER_BYTES>()?;
        let count = usize::from(half(header, 18));
        let good = header.starts_with(&MAGIC) && half(header, 4) == VERSION && count <= MAX_LISTED;
        let (table, _) = file.get(HEADER_BYTES..)?.as_chunks();
        let read = Self {
            table: table.get(..count)?,
            ready_millis: word(header, 12),
        };
        let known = |device: Device<'_>| device.flags() & !FLAG_NEEDS_CERTIFIED == 0;
        (good && read.iter().all(known)).then_some(read)
    }

    /// Each, in the table's order.
    pub fn iter(&self) -> impl Iterator<Item = Device<'a>> + use<'a> {
        self.table.iter().map(Device)
    }
}

/// One device.
#[derive(Clone, Copy, Debug)]
pub struct Device<'a>(pub &'a [u8; DEVICE_BYTES]);

impl Device<'_> {
    /// One of `KIND_*`.
    #[must_use]
    pub fn kind(&self) -> u32 {
        word(self.0, 0)
    }

    /// Its flags.
    #[must_use]
    pub fn flags(&self) -> u32 {
        word(self.0, 4)
    }

    /// A PCI function's address.
    #[must_use]
    pub fn bdf(&self) -> u32 {
        word(self.0, 8)
    }

    /// A PCI function's vendor, then device, in one word.
    #[must_use]
    pub fn ids(&self) -> u32 {
        word(self.0, 12)
    }

    /// Whether any location field is not zero: what a TPM's record may not do, since
    /// the ACPI TPM2 table, not the description, says where the one TPM is
    /// (TPM-SEALED-KEYS.md §4, L.object.379).
    #[must_use]
    pub fn names_a_place(&self) -> bool {
        self.0.iter().skip(8).any(|&byte| byte != 0)
    }
}
