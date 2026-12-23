//! A disk behind a virtio-scsi host as a driver of many requests has it: the
//! bytes of each request and what each answer means, and nothing of the
//! queue, which `dma_queues=kernel` leaves to the kernel.
//!
//! The commands are ten-byte ones, so a disk has less than 2^32 blocks, and
//! a block is 512 bytes; any other disk is refused.

use crate::{SECTOR, UNIT_ATTENTION, refusal, writes_through};

pub use crate::{CDB, REQUEST_BYTES, RESPONSE_BYTES, SENSE_BYTES};

/// Bytes of an INQUIRY's standard answer that are asked for.
pub const INQUIRY_BYTES: u32 = 36;
/// Bytes of a READ CAPACITY(10)'s answer.
pub const CAPACITY_BYTES: u32 = 8;
/// Bytes of the caching mode page, with its header.
pub const CACHE_PAGE_BYTES: u32 = 24;

/// The response a host gives for a target that is not there.
const BAD_TARGET: u8 = 3;
/// The sense key of a command the disk refuses.
const ILLEGAL_REQUEST: u8 = 5;

/// What is asked of a LUN: there is nothing else.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ask {
    /// What it is.
    Inquiry,
    /// How large it is.
    Capacity,
    /// Whether it may be written and how it caches.
    CachePage,
    /// `count` blocks from `at`.
    Read {
        /// The first block.
        at: u32,
        /// How many.
        count: u16,
    },
    /// The same, written; not answered before it is durable if `through`.
    Write {
        /// The first block.
        at: u32,
        /// How many.
        count: u16,
        /// Force unit access.
        through: bool,
    },
    /// Make every write that was answered durable.
    Flush,
}

impl Ask {
    /// The most bytes the LUN sends back beside its response.
    #[must_use]
    pub const fn answers(self) -> u32 {
        match self {
            Ask::Inquiry => INQUIRY_BYTES,
            Ask::Capacity => CAPACITY_BYTES,
            Ask::CachePage => CACHE_PAGE_BYTES,
            Ask::Read { count, .. } => count as u32 * SECTOR as u32,
            Ask::Write { .. } | Ask::Flush => 0,
        }
    }

    /// Whether an answer may be shorter than was asked for.
    const fn may_be_short(self) -> bool {
        matches!(self, Ask::Inquiry | Ask::CachePage)
    }

    /// The command itself.
    fn cdb(self) -> [u8; 10] {
        let (operation, flags, at, count) = match self {
            Ask::Inquiry => return [0x12, 0, 0, 0, INQUIRY_BYTES as u8, 0, 0, 0, 0, 0],
            // MODE SENSE(6): no block descriptors, the current caching page.
            Ask::CachePage => return [0x1a, 8, 8, 0, CACHE_PAGE_BYTES as u8, 0, 0, 0, 0, 0],
            Ask::Capacity => (0x25, 0, 0, 0),
            Ask::Read { at, count } => (0x28, 0, at, count),
            Ask::Write { at, count, through } => (0x2a, (through as u8) << 3, at, count),
            Ask::Flush => (0x35, 0, 0, 0),
        };
        let [a, b, c, d] = u32::to_be_bytes(at);
        let [high, low] = u16::to_be_bytes(count);
        [operation, flags, a, b, c, d, 0, high, low, 0]
    }

    /// The request for it to `unit`, called `tag`.
    #[must_use]
    pub fn request(self, unit: Unit, tag: u64) -> [u8; REQUEST_BYTES] {
        let mut request = [0; REQUEST_BYTES];
        let cdb = self.cdb();
        let parts = [
            (0, &unit.address()[..]),
            (8, &tag.to_le_bytes()),
            (CDB, &cdb),
        ];
        for (at, bytes) in parts {
            for (to, from) in request.iter_mut().skip(at).zip(bytes) {
                *to = *from;
            }
        }
        request
    }

    /// What `response` says of it, the device having written `written` bytes
    /// in all.
    ///
    /// # Errors
    ///
    /// [`Malformed`] for what no working device says.
    pub fn judge(self, response: &[u8; RESPONSE_BYTES], written: u32) -> Result<Answer, Malformed> {
        let [a, b, c, d, e, f, g, h, _, _, status, host, sense @ ..] = response;
        let sensed = u32::from_le_bytes([*a, *b, *c, *d]);
        let residue = u32::from_le_bytes([*e, *f, *g, *h]);
        let own = RESPONSE_BYTES as u32;
        if written < own {
            return Err(Malformed);
        }
        match (*host, *status) {
            (0, 0) => {}
            (0, _) => return Ok(sense_says(sense, sensed)),
            (BAD_TARGET, _) => return Ok(Answer::Absent),
            _ => return Ok(Answer::Failed),
        }
        let sent = written - own;
        let whole = self.answers();
        if self.may_be_short() {
            return if sent <= whole {
                Ok(Answer::Good)
            } else {
                Err(Malformed)
            };
        }
        // A device may count a write's data among what it wrote.
        let counted = matches!(self, Ask::Write { .. });
        if residue != 0 || (sent != whole && !counted) {
            return Ok(Answer::Failed);
        }
        Ok(Answer::Good)
    }
}

/// What sense data of `len` bytes says of a command that did not succeed.
fn sense_says(sense: &[u8; SENSE_BYTES], len: u32) -> Answer {
    let Some(first) = sense.first_chunk().filter(|_| len >= 14) else {
        return Answer::Failed;
    };
    match refusal(first) {
        Some(crate::Answer::Attention) => Answer::Attention,
        Some(crate::Answer::Unknown) => Answer::Unknown,
        // LOGICAL UNIT NOT SUPPORTED.
        _ if first[2] & 15 == ILLEGAL_REQUEST && first[12] == 0x25 => Answer::Absent,
        _ if first[2] & 15 == UNIT_ATTENTION => Answer::Attention,
        _ => Answer::Failed,
    }
}

/// What came of a command.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Answer {
    /// It was done, whole.
    Good,
    /// It was not: the LUN was reset or changed, and says so once.
    Attention,
    /// The LUN has no such command.
    Unknown,
    /// There is no such target or LUN.
    Absent,
    /// It was not done.
    Failed,
}

/// An answer no working device gives.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Malformed;

/// Where a LUN is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Unit {
    /// Its target.
    pub target: u8,
    /// Its number there.
    pub lun: u8,
}

impl Unit {
    /// As a request has it: single level, flat space.
    const fn address(self) -> [u8; 8] {
        [1, self.target, 0x40, self.lun, 0, 0, 0, 0]
    }
}

/// Whether an INQUIRY's `answer` is of a disk that is there: peripheral
/// qualifier and device type both zero, and not a medium to be put in.
#[must_use]
pub const fn is_disk(answer: &[u8; INQUIRY_BYTES as usize]) -> bool {
    answer[0] == 0 && answer[1] & 0x80 == 0
}

/// The disk's blocks, from READ CAPACITY(10)'s `answer`; `None` for one of
/// other blocks than 512 bytes, or of too many.
#[must_use]
pub fn blocks(answer: [u8; CAPACITY_BYTES as usize]) -> Option<u64> {
    let [a, b, c, d, block @ ..] = answer;
    let last = u32::from_be_bytes([a, b, c, d]);
    (last != u32::MAX && u32::from_be_bytes(block) == SECTOR as u32).then(|| u64::from(last) + 1)
}

/// What a caching page says of a disk.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Caching {
    /// It may not be written.
    pub read_only: bool,
    /// It writes through and honours force unit access, so that it needs no
    /// flush.
    pub through: bool,
}

/// What `page`, a mode header and the caching page, says.
#[must_use]
pub const fn caching(page: &[u8; CACHE_PAGE_BYTES as usize]) -> Caching {
    Caching {
        read_only: page[2] & 0x80 != 0,
        through: writes_through(page),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UNIT: Unit = Unit { target: 3, lun: 1 };

    fn response(status: u8, host: u8, key: u8, code: u8) -> [u8; RESPONSE_BYTES] {
        let mut response = [0; RESPONSE_BYTES];
        response[10] = status;
        response[11] = host;
        if status != 0 {
            response[0] = 18;
            response[12] = 0x70;
            response[14] = key;
            response[19] = 10;
            response[24] = code;
        }
        response
    }

    #[test]
    fn a_request_names_the_unit_the_blocks_and_the_tag() {
        let ask = Ask::Write {
            at: 0x0102_0304,
            count: 0x0506,
            through: true,
        };
        let request = ask.request(UNIT, 9);
        assert_eq!(request[..8], [1, 3, 0x40, 1, 0, 0, 0, 0]);
        assert_eq!(request[8..16], 9_u64.to_le_bytes());
        assert_eq!(request[16..19], [0; 3], "simple, no priority, no CRN");
        assert_eq!(request[19..29], [0x2a, 8, 1, 2, 3, 4, 0, 5, 6, 0]);
        assert_eq!(request[29..], [0; 22]);
    }

    #[test]
    fn a_read_is_good_only_whole() {
        let ask = Ask::Read { at: 0, count: 2 };
        let own = RESPONSE_BYTES as u32;
        let mut good = response(0, 0, 0, 0);
        assert_eq!(ask.judge(&good, own + 1024), Ok(Answer::Good));
        assert_eq!(ask.judge(&good, own + 512), Ok(Answer::Failed));
        assert_eq!(ask.judge(&good, own - 1), Err(Malformed));
        good[4] = 1;
        assert_eq!(ask.judge(&good, own + 1024), Ok(Answer::Failed), "residue");
    }

    #[test]
    fn a_write_may_count_its_data_or_not() {
        let ask = Ask::Write {
            at: 0,
            count: 1,
            through: false,
        };
        let own = RESPONSE_BYTES as u32;
        let good = response(0, 0, 0, 0);
        assert_eq!(ask.judge(&good, own), Ok(Answer::Good));
        assert_eq!(ask.judge(&good, own + 512), Ok(Answer::Good));
    }

    #[test]
    fn what_the_sense_says() {
        let own = RESPONSE_BYTES as u32;
        let judge = |response| Ask::Flush.judge(&response, own);
        assert_eq!(judge(response(2, 0, 6, 0x29)), Ok(Answer::Attention));
        assert_eq!(judge(response(2, 0, 5, 0x20)), Ok(Answer::Unknown));
        assert_eq!(judge(response(2, 0, 5, 0x25)), Ok(Answer::Absent));
        assert_eq!(judge(response(2, 0, 3, 0x11)), Ok(Answer::Failed));
        assert_eq!(judge(response(8, 0, 0, 0)), Ok(Answer::Failed), "busy");
        assert_eq!(judge(response(0, 3, 0, 0)), Ok(Answer::Absent));
        assert_eq!(judge(response(0, 9, 0, 0)), Ok(Answer::Failed));
    }

    #[test]
    fn a_disk_is_told_from_what_is_not_there() {
        let mut answer = [0; INQUIRY_BYTES as usize];
        assert!(is_disk(&answer));
        answer[0] = 0x7f;
        assert!(!is_disk(&answer), "no such LUN");
        answer[0] = 5;
        assert!(!is_disk(&answer), "a CD drive");
    }

    #[test]
    fn a_capacity_of_other_blocks_or_too_many_is_refused() {
        assert_eq!(blocks([0, 0, 0x10, 0, 0, 0, 2, 0]), Some(0x1001));
        assert_eq!(blocks([0, 0, 0x10, 0, 0, 0, 0x10, 0]), None);
        assert_eq!(blocks([0xff, 0xff, 0xff, 0xff, 0, 0, 2, 0]), None);
    }
}
