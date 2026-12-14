//! Length-prefixed Ethernet frames for the private BIOS appliance channel.
//! Validate a complete message before giving the first frame to either peer.
//! Keep the 6-byte MAC and 8-byte drop reports distinct from all batches.
const MTU: usize = 1514;
const MAX: usize = 16;
const BYTES: usize = MAX * (MTU + 2);

/// One bounded message. Never shared with the device or mapped across processes.
pub struct Batch {
    storage: [u8; BYTES],
    used: usize,
    count: usize,
    cursor: usize,
}

impl core::fmt::Debug for Batch {
    fn fmt(&self, out: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        out.debug_struct("Batch")
            .field("count", &self.count)
            .field("used", &self.used)
            .finish_non_exhaustive()
    }
}
impl Default for Batch {
    fn default() -> Self {
        Self {
            storage: [0; BYTES],
            used: 0,
            count: 0,
            cursor: 0,
        }
    }
}
impl Batch {
    /// Discard the message, including any unsent frames.
    pub fn clear(&mut self) {
        self.used = 0;
        self.count = 0;
        self.cursor = 0;
    }
    /// Which part of the buffer to send.
    pub fn bytes(&self) -> &[u8] {
        self.storage.get(..self.used).unwrap_or_default()
    }
    /// Frames in this message.
    pub const fn count(&self) -> usize {
        self.count
    }
    /// Any more would exceed the per-turn budget.
    pub const fn full(&self) -> bool {
        self.count == MAX
    }
    /// Reserve one contiguous frame in an outgoing message.
    pub fn reserve(&mut self, n: usize) -> Option<&mut [u8]> {
        if self.full() || !(14..=MTU).contains(&n) || self.cursor != 0 {
            return None;
        }
        let end = self.used.checked_add(n.checked_add(2)?)?;
        let dst = self.storage.get_mut(self.used..end)?;
        let (length, frame) = dst.split_first_chunk_mut::<2>()?;
        *length = u16::try_from(n).ok()?.to_le_bytes();
        self.used = end;
        self.count += 1;
        Some(frame)
    }
    /// The fixed length counter report shares this transport.
    pub fn counter(&self) -> u64 {
        let mut bytes = [0; 8];
        bytes.copy_from_slice(&self.storage[..8]);
        u64::from_le_bytes(bytes)
    }
    /// Begin receiving. The caller must pass the actual byte count to decode.
    pub fn buffer(&mut self) -> &mut [u8] {
        self.clear();
        &mut self.storage
    }
    /// Check every extent, including the final one. A rejected message is empty.
    pub fn decode(&mut self, n: usize) -> bool {
        self.clear();
        let Some(mut tail) = self.storage.get(..n) else {
            return false;
        };
        let mut count = 0;
        while !tail.is_empty() {
            let Some((_, rest)) = split(tail) else {
                return false;
            };
            if count == MAX {
                return false;
            }
            count += 1;
            tail = rest;
        }
        self.used = n;
        self.count = count;
        count != 0
    }
    /// Continue reading a message after transmit descriptors become available.
    pub fn take_frame(&mut self) -> Option<&[u8]> {
        let (frame, rest) = split(self.storage.get(self.cursor..self.used)?)?;
        self.cursor = self.used.checked_sub(rest.len())?;
        Some(frame)
    }
}
fn split(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let (prefix, data) = bytes.split_first_chunk::<2>()?;
    let n = usize::from(u16::from_le_bytes(*prefix));
    if !(14..=MTU).contains(&n) {
        return None;
    }
    data.split_at_checked(n)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn full_roundtrip_and_resume() {
        let mut m = Batch::default();
        for j in 0..16u8 {
            m.reserve(MTU).unwrap().fill(j);
        }
        assert!(m.reserve(14).is_none());
        let mut recv = Batch::default();
        recv.buffer().copy_from_slice(m.bytes());
        assert!(recv.decode(BYTES));
        for j in 0..16u8 {
            assert_eq!(recv.take_frame().unwrap(), [j; MTU]);
        }
        assert!(recv.take_frame().is_none());
    }
    #[test]
    fn rejects_partial_or_oversized_messages() {
        let mut m = Batch::default();
        assert!(m.reserve(13).is_none() && m.reserve(1515).is_none());
        m.reserve(14).unwrap().fill(42);
        m.reserve(14).unwrap().fill(24);
        for n in [0, 1, 6, 8, 15, 17, 31, BYTES + 1] {
            assert!(!m.decode(n));
            assert!(m.take_frame().is_none());
        }
        assert!(m.decode(32));
        assert_eq!(m.take_frame().unwrap(), [42; 14]);
        assert_eq!(m.take_frame().unwrap(), [24; 14]);
        let buf = m.buffer();
        for pair in buf[..17 * 16].as_chunks_mut::<16>().0 {
            pair[..2].copy_from_slice(&14u16.to_le_bytes());
        }
        assert!(!m.decode(17 * 16));
        assert!(m.take_frame().is_none());
    }
}
