//! Which volume: the block a machine's owner writes, and the header the disk must carry.

use crate::SECTOR;

/// Bytes in a volume's configuration block.
///
/// `FXVOL001`; target, LUN and six zeroes; the LUN's capacity, the volume's first sector
/// and its length, each a little-endian `u64` of 512-byte sectors; the 32-byte id.
pub const CONFIG_BYTES: usize = 72;
/// Sectors a volume keeps for its header, which no session reaches.
pub const HEADER_SECTORS: u64 = 8;

const MAGIC: &[u8; 8] = b"FXVOL001";
/// What the header on the disk begins with.
const HEADER_MAGIC: &[u8; 16] = b"FERRIX-STAR-0001";

/// One volume of one LUN. Only [`Volume::parse`] makes one, so its extent is inside its
/// LUN and every sector of it has a ten-byte command's 32-bit address.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Volume {
    target: u8,
    lun: u8,
    capacity: u64,
    first: u32,
    length: u32,
    id: [u8; 32],
}

impl Volume {
    /// The volume `config` describes, or `None` if it describes none.
    ///
    /// A volume at sector 0 is refused, where a partition table is, and so is an id of
    /// zeroes, which a blank block would have, and a LUN of 2^32 sectors or more, whose
    /// size READ CAPACITY(10) cannot say.
    #[must_use]
    pub fn parse(config: &[u8; CONFIG_BYTES]) -> Option<Volume> {
        let word = |at: usize| {
            let bytes = config.get(at..at + 8)?;
            Some(u64::from_le_bytes(bytes.try_into().ok()?))
        };
        let (capacity, first, length) = (word(16)?, word(24)?, word(32)?);
        let id: [u8; 32] = config.get(40..)?.try_into().ok()?;
        let end = first.checked_add(length)?;
        if !config.starts_with(MAGIC)
            || config.get(10..16)? != [0; 6]
            || first == 0
            || length <= HEADER_SECTORS
            || end > capacity
            || capacity > u64::from(u32::MAX)
            || id == [0; 32]
        {
            return None;
        }
        Some(Volume {
            target: *config.get(8)?,
            lun: *config.get(9)?,
            capacity,
            first: u32::try_from(first).ok()?,
            length: u32::try_from(length).ok()?,
            id,
        })
    }

    /// The LUN's sectors.
    pub(crate) fn capacity(&self) -> u64 {
        self.capacity
    }

    /// Its virtio-scsi address: single level, flat space.
    pub(crate) fn lun(&self) -> [u8; 8] {
        [1, self.target, 0x40, self.lun, 0, 0, 0, 0]
    }

    /// The LUN's sector its header is in.
    pub(crate) fn header_at(&self) -> u32 {
        self.first
    }

    /// The header its first sector must be, to the byte.
    pub(crate) fn header(&self) -> [u8; SECTOR] {
        let mut header = [0; SECTOR];
        header[..16].copy_from_slice(HEADER_MAGIC);
        header[16..20].copy_from_slice(&self.first.to_le_bytes());
        header[20..24].copy_from_slice(&self.length.to_le_bytes());
        header[24..56].copy_from_slice(&self.id);
        header
    }

    /// The LUN's sector that `sector`, counted from after the header, is; `None` past
    /// the volume's end.
    pub(crate) fn sector(&self, sector: u64) -> Option<u32> {
        let inside = sector.checked_add(HEADER_SECTORS)?;
        if inside >= u64::from(self.length) {
            return None;
        }
        u32::try_from(u64::from(self.first).checked_add(inside)?).ok()
    }
}
