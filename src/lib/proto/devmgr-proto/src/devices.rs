//! DEVICES as the kernel sends it, which is all a kernel with `devmgr` outside it
//! writes itself.

use super::*;

/// DEVICES as the kernel sends it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Devices<'a> {
    /// Devices in this message's handle array, two handles each.
    pub devices: u32,
    /// Devices still to come in later DEVICES messages.
    pub more: u32,
    /// Whether this is the first message: the job leads the handle array
    /// and the images follow the devices.
    pub first: bool,
    /// The drivers' names, one per image handle; empty unless `first`.
    pub names: &'a [[u8; NAME_BYTES]],
    /// Whether the boot carries `ferrix.unisolated` ([`FLAG_UNISOLATED_ALLOWED`]).
    pub unisolated_allowed: bool,
    /// Whether devmgr must bind what it admits ([`FLAG_EXPLICIT_BIND`]).
    pub explicit_bind: bool,
    /// Whether the first message ends with the debug log's handle.
    pub debug_log: bool,
    /// Whether the first message's handles end with the cores' channel.
    pub cores: bool,
    /// Whether the block cores' channel comes after that.
    pub block_cores: bool,
    /// Whether a partition's cores' channel for `netd` comes after that.
    pub net_cores: bool,
}

impl Devices<'_> {
    /// Bytes this message takes.
    #[must_use]
    pub const fn len(&self) -> usize {
        DEVICES_HEADER_BYTES + self.names.len() * NAME_BYTES
    }

    /// Whether the message carries nothing at all.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.devices == 0 && self.names.is_empty() && !self.first
    }

    /// Handles the message carries: the job if first, two per device, one
    /// per driver.
    #[must_use]
    pub const fn handles(&self) -> usize {
        (self.first as usize)
            + 2 * self.devices as usize
            + self.names.len()
            + (self.first && self.debug_log) as usize
            + (self.first && self.cores) as usize
            + (self.first && self.block_cores) as usize
            + (self.first && self.net_cores) as usize
    }

    /// Encode into `out`, answering the bytes written, or `None` if `out` is
    /// too small, the message names more drivers than [`MAX_DRIVERS`], or
    /// names drivers without being the first message.
    #[must_use]
    pub fn encode(&self, out: &mut [u8]) -> Option<usize> {
        if self.names.len() > MAX_DRIVERS || (!self.first && !self.names.is_empty()) {
            return None;
        }
        let len = self.len();
        let out = out.get_mut(..len)?;
        put(out, 0, &DEVICES.to_le_bytes());
        put(out, 4, &(len as u32).to_le_bytes());
        put(out, 8, &self.devices.to_le_bytes());
        put(out, 12, &(self.names.len() as u32).to_le_bytes());
        put(out, 16, &self.more.to_le_bytes());
        let flags = if self.first { FLAG_FIRST } else { 0 }
            | if self.unisolated_allowed {
                FLAG_UNISOLATED_ALLOWED
            } else {
                0
            }
            | if self.explicit_bind {
                FLAG_EXPLICIT_BIND
            } else {
                0
            }
            | if self.debug_log { FLAG_DEBUG_LOG } else { 0 }
            | if self.cores { FLAG_CORES } else { 0 }
            | if self.block_cores {
                FLAG_BLOCK_CORES
            } else {
                0
            }
            | if self.net_cores { FLAG_NET_CORES } else { 0 };
        put(out, 20, &flags.to_le_bytes());
        for (i, name) in self.names.iter().enumerate() {
            put(out, DEVICES_HEADER_BYTES + i * NAME_BYTES, name);
        }
        Some(len)
    }
}

pub(super) fn put(out: &mut [u8], at: usize, source: &[u8]) {
    if let Some(slot) = out.get_mut(at..) {
        for (to, from) in slot.iter_mut().zip(source) {
            *to = *from;
        }
    }
}
