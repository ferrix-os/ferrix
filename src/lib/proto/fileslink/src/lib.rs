//! A service unit's files link (NS-7b, BTRFSD-GRANTS.md §4). No allocator,
//! filesystem, or kernel calls. Grant fields come from the manager alone.
//! Sender jobs and registration tokens are supplied by the receiver, never
//! taken from a holder's message. The receiver owns and closes the handles.
//!
//! GRANT v1, little endian, one channel. After the header the payload has
//! the description's field widths. The manager must resolve defaults first.
//!
//! ```text
//!   0 "FXFG"   4 version u16   6 link u16   8 job u64
//!  16 label[64] NUL padded    80 directory[128] NUL padded
//! 208 mode u32               212 max_bytes u64   220 zero[12]
//! ```
//!
//! The holder sends only [`ATTACH`] and a slot VMO. The root reply and
//! subsequent volume messages are ferrix-fsproto's, outside this crate.

#![no_std]

#[cfg(test)]
mod tests;

/// One GRANT, including the reserved tail.
pub const GRANT_BYTES: usize = 232;
/// ATTACH v1, with the reserved word zero.
pub const ATTACH: [u8; 8] = *b"FXFA\x01\0\0\0";
/// Exactly one request's slot, as in ferrix-fsproto.
pub const SLOT_BYTES: usize = 256 * 1024;
/// The largest size an app grant may name (G.10).
pub const APP_LIMIT: u64 = 64 << 30;
/// A secrets grant names this bound exactly.
pub const SECRETS_LIMIT: u64 = 256 << 20;

// The link table's bound, not a count of the holder's own ends.
const LINKS: u16 = 32;
const HEADER: [u8; 6] = *b"FXFG\x01\0";

/// As in the partition description.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum Mode {
    /// No modifying operations.
    ReadOnly = 1,
    /// The sole writer.
    ReadWrite = 2,
}

/// A single files link. Text fields borrow the manager's message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Grant<'a> {
    /// Index in the description's links table.
    pub link: u16,
    /// Object id of this start's holder job.
    pub job: u64,
    /// A reserved service label, without padding.
    pub label: &'a [u8],
    /// Relative to the withheld volume's root.
    pub dir: &'a [u8],
    /// Whether changes are allowed.
    pub mode: Mode,
    /// Maximum volume size, already resolved by the manager.
    pub max_bytes: u64,
}

/// Why the server did not accept a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// Invalid wire form or field.
    Malformed,
    /// Wrong number or kind of handles, or a slot the server cannot hold.
    Handles,
    /// A different job wrote the message (G.5, EACCES).
    Sender,
    /// A notification for an end that has been replaced.
    Stale,
    /// A request before ATTACH, or a second ATTACH.
    Order,
}

/// A field ends at its first NUL and has only zeroes after that.
fn text(bytes: &[u8]) -> Result<&[u8], Refusal> {
    let end = bytes
        .iter()
        .position(|&b| b == 0)
        .ok_or(Refusal::Malformed)?;
    let (value, padding) = bytes.split_at(end);
    if padding.iter().any(|&b| b != 0) {
        return Err(Refusal::Malformed);
    }
    Ok(value)
}

impl<'a> Grant<'a> {
    fn check(&self) -> Result<(), Refusal> {
        let relative = self
            .dir
            .split(|&b| b == b'/')
            .all(|part| !matches!(part, b"" | b"." | b".."));
        let allowed = if self.label.starts_with(b"ferrix-secrets") {
            self.mode == Mode::ReadWrite && self.max_bytes == SECRETS_LIMIT
        } else {
            self.label.starts_with(b"ferrix-svc-") && (1..=APP_LIMIT).contains(&self.max_bytes)
        };
        if self.link >= LINKS
            || self.job == 0
            || !allowed
            || !relative
            || self.label.len() >= 64
            || self.label.contains(&0)
            || self.dir.len() >= 128
            || self.dir.contains(&0)
        {
            return Err(Refusal::Malformed);
        }
        Ok(())
    }

    /// The manager's message, to be sent with one fresh channel end.
    pub fn encode(&self) -> Result<[u8; GRANT_BYTES], Refusal> {
        self.check()?;
        let mut out = [0; GRANT_BYTES];
        out[..6].copy_from_slice(&HEADER);
        out[6..8].copy_from_slice(&self.link.to_le_bytes());
        out[8..16].copy_from_slice(&self.job.to_le_bytes());
        out[16..80]
            .iter_mut()
            .zip(self.label)
            .for_each(|(to, b)| *to = *b);
        out[80..208]
            .iter_mut()
            .zip(self.dir)
            .for_each(|(to, b)| *to = *b);
        out[208..212].copy_from_slice(&(self.mode as u32).to_le_bytes());
        out[212..220].copy_from_slice(&self.max_bytes.to_le_bytes());
        Ok(out)
    }

    fn decode(bytes: &'a [u8]) -> Result<Self, Refusal> {
        let bytes: &[u8; GRANT_BYTES] = bytes.try_into().map_err(|_| Refusal::Malformed)?;
        if bytes[..6] != HEADER || bytes[220..].iter().any(|&b| b != 0) {
            return Err(Refusal::Malformed);
        }
        let grant = Self {
            link: u16::from_le_bytes([bytes[6], bytes[7]]),
            job: u64::from_le_bytes(bytes[8..16].try_into().map_err(|_| Refusal::Malformed)?),
            label: text(&bytes[16..80])?,
            dir: text(&bytes[80..208])?,
            mode: match bytes[208..212] {
                [1, 0, 0, 0] => Mode::ReadOnly,
                [2, 0, 0, 0] => Mode::ReadWrite,
                _ => return Err(Refusal::Malformed),
            },
            max_bytes: u64::from_le_bytes(
                bytes[212..220].try_into().map_err(|_| Refusal::Malformed)?,
            ),
        };
        grant.check()?;
        Ok(grant)
    }

    /// Receive on the kept start channel. Compare the pinned manager job
    /// with the kernel's stamp before inspecting the sole transferred end.
    /// After verifying the handle is a channel, `channel` assigns a fresh
    /// nonzero registration token and binds it to the port notification.
    /// Never reuse a token. Return None on overflow, a wrong kind or a
    /// failed registration. Keep only the newest session at each link.
    pub fn receive(
        manager: u64,
        writer: u64,
        bytes: &'a [u8],
        handles: usize,
        channel: impl FnOnce() -> Option<u64>,
    ) -> Result<(Self, Session), Refusal> {
        if manager == 0 || writer != manager {
            return Err(Refusal::Sender);
        }
        let grant = Self::decode(bytes)?;
        if handles != 1 {
            return Err(Refusal::Handles);
        }
        let end = channel().filter(|&id| id != 0).ok_or(Refusal::Handles)?;
        Ok((
            grant,
            Session {
                end,
                holder: grant.job,
                attached: false,
            },
        ))
    }
}

/// Server-side state for one current link end. Replacing it discards the
/// previous attachment. Pass the notification's registration token as
/// `end` and the kernel's separate `writer.job` stamp as `writer`.
/// A reusable handle number cannot identify a registration.
#[derive(Debug)]
pub struct Session {
    end: u64,
    holder: u64,
    attached: bool,
}

impl Session {
    fn check(&self, end: u64, writer: u64) -> Result<(), Refusal> {
        if end != self.end {
            return Err(Refusal::Stale);
        }
        if writer != self.holder {
            return Err(Refusal::Sender);
        }
        Ok(())
    }

    /// Validate ATTACH before calling `hold` on the one handle. It must
    /// check the VMO, hold and map exactly the requested size, returning
    /// the held mapping. A refusal leaves this session unattached.
    pub fn attach<T>(
        &mut self,
        end: u64,
        writer: u64,
        bytes: &[u8],
        handles: usize,
        hold: impl FnOnce(usize) -> Option<T>,
    ) -> Result<T, Refusal> {
        self.check(end, writer)?;
        if self.attached {
            return Err(Refusal::Order);
        }
        if bytes != ATTACH {
            return Err(Refusal::Malformed);
        }
        if handles != 1 {
            return Err(Refusal::Handles);
        }
        let held = hold(SLOT_BYTES).ok_or(Refusal::Handles)?;
        self.attached = true;
        Ok(held)
    }

    /// Check every subsequent message before reading the slot or handing
    /// its bytes to the volume decoder. Volume requests carry no handles.
    pub fn request(&self, end: u64, writer: u64, handles: usize) -> Result<(), Refusal> {
        self.check(end, writer)?;
        if !self.attached {
            return Err(Refusal::Order);
        }
        if handles != 0 {
            return Err(Refusal::Handles);
        }
        Ok(())
    }
}
