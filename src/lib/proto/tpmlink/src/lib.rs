//! A service unit's `tpm` link to the TPM service
//! (`docs/microkernel/TPM-SEALED-KEYS.md` §4, §5, §14): the requests a unit
//! may make about its own slot, and their answers. A seal under an update
//! key (§14, NS-14) carries the key's public point; its unseal carries the
//! operator's approval, which only the TPM judges; the epoch is raised by
//! the holder's request, on the operator's public marker. Nothing here names a TPM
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
/// A [`StateBody`]'s bytes: the flag, the PCRs, the epoch counter's value.
pub const STATE_BYTES: usize = 1 + STATE_PCRS * DIGEST + 8;
/// An update key's public point's bytes: P-256's x, then y, big-endian.
pub const KEY_BYTES: usize = 64;
/// An approval's bytes (`ferrix_tpm2::policy::APPROVAL_BYTES`), carried
/// whole and never read here.
pub const APPROVAL_BYTES: usize = 184;
/// The most bytes of a request: a seal under an update key.
pub const REQUEST_MOST: usize = HEADER + KEY_BYTES + SECRET_MOST;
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
/// [`Request::Seal`]'s flag: the payload begins with an update key.
pub const FLAG_UPDATE_KEY: u8 = 2;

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
const OP_RAISE_EPOCH: u8 = 5;

/// What a unit asks about its slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request<'a> {
    /// Whether the slot holds a sealed object, and this boot's PCR 4, 7, 9.
    State {
        /// The slot.
        slot: u8,
    },
    /// The slot's secret, if this boot's PCRs are the seal's, or, for a seal
    /// under an update key, if the TPM takes `approval`.
    Unseal {
        /// The slot.
        slot: u8,
        /// The operator's approval, exactly [`APPROVAL_BYTES`], for a seal
        /// under an update key.
        approval: Option<&'a [u8]>,
    },
    /// `secret` sealed to this boot's PCRs in the slot, or under `update_key`.
    Seal {
        /// The slot.
        slot: u8,
        /// Whether to replace an object the slot holds (the unit's public
        /// `replace-sealed-<slot>` file is there).
        replace: bool,
        /// The update key's public point, exactly [`KEY_BYTES`]: seal under it
        /// and PCR 4 and 7 instead of PCR 4, 7 and 9 (§14).
        update_key: Option<&'a [u8]>,
        /// The secret, at most [`SECRET_MOST`] bytes.
        secret: &'a [u8],
    },
    /// The epoch counter raised to `to`, if it is one below: done at once if
    /// it is there already, refused if it is further below (§14; the holder
    /// asks it on the operator's public `raise-epoch-<slot>` marker).
    RaiseEpoch {
        /// The slot whose holder asks.
        slot: u8,
        /// The epoch wanted.
        to: u64,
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

/// Write `header` and the payload's `parts`, in order, into `out`: the
/// message's length.
fn put_parts(out: &mut [u8], header: [u8; HEADER], parts: &[&[u8]]) -> Result<usize, LinkError> {
    let mut at = HEADER;
    for part in parts {
        let end = at.checked_add(part.len()).ok_or(LinkError::OutOfBounds)?;
        out.get_mut(at..end)
            .ok_or(LinkError::OutOfBounds)?
            .copy_from_slice(part);
        at = end;
    }
    out.get_mut(..HEADER)
        .ok_or(LinkError::OutOfBounds)?
        .copy_from_slice(&header);
    Ok(at)
}

impl<'a> Request<'a> {
    /// Its bytes in `out`: how many.
    pub fn encode(&self, out: &mut [u8]) -> Result<usize, LinkError> {
        let epoch;
        let (op, slot, flags, payload): (u8, u8, u8, [&[u8]; 2]) = match *self {
            Request::State { slot } => (OP_STATE, slot, 0, [&[], &[]]),
            Request::Unseal { slot, approval } => {
                let approval = approval.unwrap_or_default();
                if !approval.is_empty() && approval.len() != APPROVAL_BYTES {
                    return Err(LinkError::Malformed);
                }
                (OP_UNSEAL, slot, 0, [approval, &[]])
            }
            Request::Seal {
                slot,
                replace,
                update_key,
                secret,
            } => {
                if secret.len() > SECRET_MOST {
                    return Err(LinkError::OutOfBounds);
                }
                let mut flags = if replace { FLAG_REPLACE } else { 0 };
                if let Some(key) = update_key {
                    if key.len() != KEY_BYTES {
                        return Err(LinkError::Malformed);
                    }
                    flags |= FLAG_UPDATE_KEY;
                }
                (
                    OP_SEAL,
                    slot,
                    flags,
                    [update_key.unwrap_or_default(), secret],
                )
            }
            Request::Random { count } => {
                if usize::from(count) > RANDOM_MOST {
                    return Err(LinkError::OutOfBounds);
                }
                let [low, high] = count.to_le_bytes();
                return put_parts(out, [OP_RANDOM, 0, low, high, 0, 0, 0, 0], &[]);
            }
            Request::RaiseEpoch { slot, to } => {
                epoch = to.to_le_bytes();
                (OP_RAISE_EPOCH, slot, 0, [&epoch[..], &[]])
            }
        };
        if slot >= SLOTS {
            return Err(LinkError::OutOfBounds);
        }
        let total = payload.iter().map(|part| part.len()).sum::<usize>();
        let length = u16::try_from(total).map_err(|_| LinkError::OutOfBounds)?;
        let [low, high] = length.to_le_bytes();
        put_parts(out, [op, slot, low, high, flags, 0, 0, 0], &payload)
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
        let whole = length == payload.len() && flags == 0;
        match op {
            OP_STATE if no_payload => Ok(Request::State { slot }),
            OP_UNSEAL if no_payload => Ok(Request::Unseal {
                slot,
                approval: None,
            }),
            OP_UNSEAL if whole && length == APPROVAL_BYTES => Ok(Request::Unseal {
                slot,
                approval: Some(payload),
            }),
            OP_SEAL => {
                let keyed = flags & FLAG_UPDATE_KEY != 0;
                let key_length = if keyed { KEY_BYTES } else { 0 };
                if length > SECRET_MOST + key_length {
                    return Err(LinkError::OutOfBounds);
                }
                if length != payload.len()
                    || length < key_length
                    || flags & !(FLAG_REPLACE | FLAG_UPDATE_KEY) != 0
                {
                    return Err(LinkError::Malformed);
                }
                let (key, secret) = payload
                    .split_at_checked(key_length)
                    .ok_or(LinkError::Malformed)?;
                Ok(Request::Seal {
                    slot,
                    replace: flags & FLAG_REPLACE != 0,
                    update_key: keyed.then_some(key),
                    secret,
                })
            }
            OP_RAISE_EPOCH if whole && length == 8 => {
                let eight = <[u8; 8]>::try_from(payload).map_err(|_| LinkError::Malformed)?;
                Ok(Request::RaiseEpoch {
                    slot,
                    to: u64::from_le_bytes(eight),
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
    /// The epoch counter's value: 0 when it is not defined (§14).
    pub epoch: u64,
}

impl StateBody {
    /// Its bytes.
    #[must_use]
    pub fn encode(&self) -> [u8; STATE_BYTES] {
        let mut out = [0; STATE_BYTES];
        let (flag, rest) = out.split_at_mut(1);
        let (values, epoch) = rest.split_at_mut(STATE_PCRS * DIGEST);
        epoch.copy_from_slice(&self.epoch.to_le_bytes());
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
        let (flag, rest) = bytes.split_first().ok_or(LinkError::Malformed)?;
        let (values, epoch) = rest
            .split_at_checked(STATE_PCRS * DIGEST)
            .ok_or(LinkError::Malformed)?;
        let epoch =
            u64::from_le_bytes(<[u8; 8]>::try_from(epoch).map_err(|_| LinkError::Malformed)?);
        let sealed = match *flag {
            0 => false,
            1 => true,
            _ => return Err(LinkError::Malformed),
        };
        let mut pcrs = [[0; DIGEST]; STATE_PCRS];
        for (slot, value) in pcrs.iter_mut().zip(values.as_chunks::<DIGEST>().0) {
            *slot = *value;
        }
        Ok(StateBody {
            sealed,
            pcrs,
            epoch,
        })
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
