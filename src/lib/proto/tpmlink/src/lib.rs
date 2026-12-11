//! A service unit's `tpm` link to the TPM service
//! (`docs/microkernel/TPM-SEALED-KEYS.md` §4, §5): the four requests a unit
//! may make about its own slot, and their answers. Nothing here names a TPM
//! command: the service sends only the fixed sequences of `ferrix-tpm2`, so a
//! unit cannot make it send anything else.
//!
//! One message each way, little-endian, fixed header, the payload's length in
//! it and checked against the message's own length and the request's bound;
//! a reserved field not zero, an unknown request or status, a slot past
//! [`SLOTS`], or a payload where none belongs is refused. Nothing allocates.
//!
//! ```text
//! request:  0 op u8 | 1 slot u8 | 2 length u16 | 4 flags u8 | 5 reserved, 3 zero bytes | 8 payload
//! answer:   0 status u8 | 1 reserved u8 | 2 length u16 | 4 reserved u32 | 8 payload
//! ```

#![no_std]

#[cfg(test)]
mod tests;

/// The header's bytes, of a request and of an answer.
pub const HEADER: usize = 8;
/// The most bytes a sealed secret has: TPM 2.0's `MAX_SYM_DATA`.
pub const SECRET_MOST: usize = 128;
/// The most random bytes one request asks for.
pub const RANDOM_MOST: usize = 64;
/// The PCRs a [`StateBody`] carries: 4, 7 and 9, the seal's.
pub const STATE_PCRS: usize = 3;
/// A SHA-256 value's bytes.
pub const DIGEST: usize = 32;
/// A [`StateBody`]'s bytes.
pub const STATE_BYTES: usize = 1 + STATE_PCRS * DIGEST;
/// The most bytes of a request.
pub const REQUEST_MOST: usize = HEADER + SECRET_MOST;
/// The most bytes of an answer's payload: a secret or a [`StateBody`].
pub const PAYLOAD_MOST: usize = if STATE_BYTES > SECRET_MOST {
    STATE_BYTES
} else {
    SECRET_MOST
};
/// The most bytes of an answer.
pub const ANSWER_MOST: usize = HEADER + PAYLOAD_MOST;
/// How many slots a description may name: 0 to 7.
pub const SLOTS: u8 = 8;
/// [`Request::Seal`]'s flag: replace what the slot holds.
pub const FLAG_REPLACE: u8 = 1;

/// Why bytes are not a request or an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkError {
    /// The wrong length, a reserved byte set, or an unknown value.
    Malformed,
    /// A payload past its bound, or a slot past [`SLOTS`].
    OutOfBounds,
}

const OP_STATE: u8 = 1;
const OP_UNSEAL: u8 = 2;
const OP_SEAL: u8 = 3;
const OP_RANDOM: u8 = 4;

/// What a unit asks about its slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request<'a> {
    /// Whether the slot holds a sealed object, and this boot's PCR 4, 7, 9.
    State {
        /// The slot.
        slot: u8,
    },
    /// The slot's secret, if this boot's PCRs are the seal's.
    Unseal {
        /// The slot.
        slot: u8,
    },
    /// `secret` sealed to this boot's PCRs in the slot.
    Seal {
        /// The slot.
        slot: u8,
        /// Whether to replace an object the slot holds (the unit's public
        /// `replace-sealed-<slot>` file is there).
        replace: bool,
        /// The secret, at most [`SECRET_MOST`] bytes.
        secret: &'a [u8],
    },
    /// Random bytes from the TPM.
    Random {
        /// How many, at most [`RANDOM_MOST`].
        count: u16,
    },
}

/// Little-endian `u16` at `at`.
fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    let pair = bytes.get(at..at.checked_add(2)?)?;
    let mut two = [0; 2];
    two.copy_from_slice(pair);
    Some(u16::from_le_bytes(two))
}

/// Write `header` and `payload` into `out`: the message's length.
fn put(out: &mut [u8], header: [u8; HEADER], payload: &[u8]) -> Result<usize, LinkError> {
    let total = HEADER
        .checked_add(payload.len())
        .ok_or(LinkError::OutOfBounds)?;
    let place = out.get_mut(..total).ok_or(LinkError::OutOfBounds)?;
    let (head, body) = place.split_at_mut(HEADER);
    head.copy_from_slice(&header);
    body.copy_from_slice(payload);
    Ok(total)
}

impl<'a> Request<'a> {
    /// Its bytes in `out`: how many.
    pub fn encode(&self, out: &mut [u8]) -> Result<usize, LinkError> {
        let (op, slot, flags, payload, length) = match *self {
            Request::State { slot } => (OP_STATE, slot, 0, &[][..], 0),
            Request::Unseal { slot } => (OP_UNSEAL, slot, 0, &[][..], 0),
            Request::Seal {
                slot,
                replace,
                secret,
            } => {
                if secret.len() > SECRET_MOST {
                    return Err(LinkError::OutOfBounds);
                }
                let length = u16::try_from(secret.len()).map_err(|_| LinkError::OutOfBounds)?;
                let flags = if replace { FLAG_REPLACE } else { 0 };
                (OP_SEAL, slot, flags, secret, length)
            }
            Request::Random { count } => {
                if usize::from(count) > RANDOM_MOST {
                    return Err(LinkError::OutOfBounds);
                }
                (OP_RANDOM, 0, 0, &[][..], count)
            }
        };
        if slot >= SLOTS {
            return Err(LinkError::OutOfBounds);
        }
        let [low, high] = length.to_le_bytes();
        put(out, [op, slot, low, high, flags, 0, 0, 0], payload)
    }

    /// The request `bytes` are, checked whole.
    pub fn decode(bytes: &'a [u8]) -> Result<Self, LinkError> {
        let header = bytes.get(..HEADER).ok_or(LinkError::Malformed)?;
        let payload = bytes.get(HEADER..).ok_or(LinkError::Malformed)?;
        let [op, slot, _, _, flags, r0, r1, r2] =
            <[u8; HEADER]>::try_from(header).map_err(|_| LinkError::Malformed)?;
        let length = usize::from(u16_at(bytes, 2).ok_or(LinkError::Malformed)?);
        if r0 != 0 || r1 != 0 || r2 != 0 {
            return Err(LinkError::Malformed);
        }
        if slot >= SLOTS {
            return Err(LinkError::OutOfBounds);
        }
        let no_payload = length == 0 && payload.is_empty() && flags == 0;
        match op {
            OP_STATE if no_payload => Ok(Request::State { slot }),
            OP_UNSEAL if no_payload => Ok(Request::Unseal { slot }),
            OP_SEAL => {
                if length > SECRET_MOST {
                    return Err(LinkError::OutOfBounds);
                }
                if length != payload.len() || flags & !FLAG_REPLACE != 0 {
                    return Err(LinkError::Malformed);
                }
                Ok(Request::Seal {
                    slot,
                    replace: flags == FLAG_REPLACE,
                    secret: payload,
                })
            }
            OP_RANDOM => {
                if length > RANDOM_MOST {
                    return Err(LinkError::OutOfBounds);
                }
                if !payload.is_empty() || flags != 0 || slot != 0 {
                    return Err(LinkError::Malformed);
                }
                let count = u16::try_from(length).map_err(|_| LinkError::Malformed)?;
                Ok(Request::Random { count })
            }
            _ => Err(LinkError::Malformed),
        }
    }
}

/// How a request ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Status {
    /// Done; the payload is the answer.
    Done = 0,
    /// The slot holds nothing.
    Empty = 1,
    /// This boot's PCRs are not the seal's: the secret is not released.
    NotReleased = 2,
    /// The slot holds an object and the request did not say to replace it.
    Occupied = 3,
    /// The request was refused: malformed, or not this unit's to make.
    Refused = 4,
    /// The TPM did not do it; the service said why on the debug log.
    Failed = 5,
    /// The TPM's owner hierarchy has an authorisation the service does not
    /// have, so it cannot seal.
    OwnerAuthSet = 6,
}

impl Status {
    /// The status `byte` names.
    fn of(byte: u8) -> Option<Status> {
        Some(match byte {
            0 => Status::Done,
            1 => Status::Empty,
            2 => Status::NotReleased,
            3 => Status::Occupied,
            4 => Status::Refused,
            5 => Status::Failed,
            6 => Status::OwnerAuthSet,
            _ => return None,
        })
    }
}

/// The service's answer to one request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Answer<'a> {
    /// How it ended.
    pub status: Status,
    /// The secret, the random bytes or a [`StateBody`]; empty unless
    /// [`Status::Done`].
    pub payload: &'a [u8],
}

impl<'a> Answer<'a> {
    /// An answer with no payload.
    #[must_use]
    pub const fn bare(status: Status) -> Answer<'static> {
        Answer {
            status,
            payload: &[],
        }
    }

    /// Its bytes in `out`: how many.
    pub fn encode(&self, out: &mut [u8]) -> Result<usize, LinkError> {
        if self.payload.len() > PAYLOAD_MOST {
            return Err(LinkError::OutOfBounds);
        }
        if self.status != Status::Done && !self.payload.is_empty() {
            return Err(LinkError::Malformed);
        }
        let length = u16::try_from(self.payload.len()).map_err(|_| LinkError::OutOfBounds)?;
        let [low, high] = length.to_le_bytes();
        put(
            out,
            [self.status as u8, 0, low, high, 0, 0, 0, 0],
            self.payload,
        )
    }

    /// The answer `bytes` are, checked whole.
    pub fn decode(bytes: &'a [u8]) -> Result<Self, LinkError> {
        let header = bytes.get(..HEADER).ok_or(LinkError::Malformed)?;
        let payload = bytes.get(HEADER..).ok_or(LinkError::Malformed)?;
        let [status, r0, _, _, r1, r2, r3, r4] =
            <[u8; HEADER]>::try_from(header).map_err(|_| LinkError::Malformed)?;
        if r0 != 0 || r1 != 0 || r2 != 0 || r3 != 0 || r4 != 0 {
            return Err(LinkError::Malformed);
        }
        let status = Status::of(status).ok_or(LinkError::Malformed)?;
        let length = usize::from(u16_at(bytes, 2).ok_or(LinkError::Malformed)?);
        if length > PAYLOAD_MOST {
            return Err(LinkError::OutOfBounds);
        }
        if length != payload.len() || (status != Status::Done && length != 0) {
            return Err(LinkError::Malformed);
        }
        Ok(Answer { status, payload })
    }
}

/// [`Request::State`]'s payload: whether the slot holds an object, and this
/// boot's PCR 4, 7 and 9, which the unit says on its log so that an operator
/// can see which changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StateBody {
    /// Whether the slot holds a sealed object.
    pub sealed: bool,
    /// PCR 4, 7 and 9, SHA-256.
    pub pcrs: [[u8; DIGEST]; STATE_PCRS],
}

impl StateBody {
    /// Its bytes.
    #[must_use]
    pub fn encode(&self) -> [u8; STATE_BYTES] {
        let mut out = [0; STATE_BYTES];
        let (flag, values) = out.split_at_mut(1);
        if let Some(first) = flag.first_mut() {
            *first = u8::from(self.sealed);
        }
        for (place, value) in values
            .as_chunks_mut::<DIGEST>()
            .0
            .iter_mut()
            .zip(&self.pcrs)
        {
            *place = *value;
        }
        out
    }

    /// The body `bytes` are: exactly [`STATE_BYTES`], the flag 0 or 1.
    pub fn decode(bytes: &[u8]) -> Result<StateBody, LinkError> {
        if bytes.len() != STATE_BYTES {
            return Err(LinkError::Malformed);
        }
        let (flag, values) = bytes.split_first().ok_or(LinkError::Malformed)?;
        let sealed = match *flag {
            0 => false,
            1 => true,
            _ => return Err(LinkError::Malformed),
        };
        let mut pcrs = [[0; DIGEST]; STATE_PCRS];
        for (slot, value) in pcrs.iter_mut().zip(values.as_chunks::<DIGEST>().0) {
            *slot = *value;
        }
        Ok(StateBody { sealed, pcrs })
    }
}

/// What the partition manager writes to the TPM service, on the service's
/// start channel, with the far end of a unit's `tpm` link: the link, the slot
/// and mode the description gives it, and the job of the unit that holds the
/// near end, whose messages alone the service answers on it (K6; ledger 11609
/// E1's shape, 11632). The service takes it only from the manager's job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Grant {
    /// The link's index in the description's links table.
    pub link: u16,
    /// The slot, below [`SLOTS`].
    pub slot: u8,
    /// The mode: [`MODE_SEAL_AND_UNSEAL`], the MVP's only one.
    pub mode: u8,
    /// The holding unit's job id, as `OBJECT_ID` answers it.
    pub job: u64,
}

/// A [`Grant`]'s first four bytes.
pub const GRANT_MAGIC: [u8; 4] = *b"TPMG";
/// A [`Grant`]'s bytes.
pub const GRANT_BYTES: usize = 16;
/// The `tpm` link's one mode in the MVP: seal and unseal.
pub const MODE_SEAL_AND_UNSEAL: u8 = 1;

impl Grant {
    /// Its bytes: magic, link, slot, mode, job, little-endian.
    #[must_use]
    pub fn encode(&self) -> [u8; GRANT_BYTES] {
        let [m0, m1, m2, m3] = GRANT_MAGIC;
        let [l0, l1] = self.link.to_le_bytes();
        let [j0, j1, j2, j3, j4, j5, j6, j7] = self.job.to_le_bytes();
        [
            m0, m1, m2, m3, l0, l1, self.slot, self.mode, j0, j1, j2, j3, j4, j5, j6, j7,
        ]
    }

    /// The grant `bytes` are: exactly [`GRANT_BYTES`], the magic, a slot
    /// below [`SLOTS`], the one mode, and a job that is not zero (the kernel's).
    pub fn decode(bytes: &[u8]) -> Result<Grant, LinkError> {
        let whole = <[u8; GRANT_BYTES]>::try_from(bytes).map_err(|_| LinkError::Malformed)?;
        let [
            m0,
            m1,
            m2,
            m3,
            l0,
            l1,
            slot,
            mode,
            j0,
            j1,
            j2,
            j3,
            j4,
            j5,
            j6,
            j7,
        ] = whole;
        if [m0, m1, m2, m3] != GRANT_MAGIC || mode != MODE_SEAL_AND_UNSEAL {
            return Err(LinkError::Malformed);
        }
        if slot >= SLOTS {
            return Err(LinkError::OutOfBounds);
        }
        let job = u64::from_le_bytes([j0, j1, j2, j3, j4, j5, j6, j7]);
        if job == 0 {
            return Err(LinkError::Malformed);
        }
        Ok(Grant {
            link: u16::from_le_bytes([l0, l1]),
            slot,
            mode,
            job,
        })
    }
}
