//! What one `netd` knows of the machine's addresses, kept for the next
//! (`docs/microkernel/NATIVE-SERVICES-NET.md` §5.5): the two followers, whole, in a page
//! `devmgr` makes once and gives to every `netd` and to nobody else.
//!
//! The addresses are learned from frames that pass once, and the next ones may be a day
//! away. So a `netd` keeps what it learned before the frame it learned it from goes on: one
//! that dies between has let nobody else know it either, and the client asks again. The
//! client's last question is kept too, so that the answer to one the last `netd` carried is
//! still taken, by the same rules.
//!
//! The page has two records, written in turn. [`put`] takes a record's number away, writes
//! the rest and gives it its number last, so a `netd` that ends anywhere in it leaves the
//! other one; [`read`] takes the newest that has a number and reads as one. Nothing in it is
//! older than what its times say, as they are the machine's clock's, which no `netd`'s end
//! stops: what ended meanwhile is dropped as [`lease::Follower::tick`] drops it.

use crate::{Mac, lease, six};

/// Bytes of one record.
const RECORD: usize = 512;
/// Bytes of the page that are used: two records.
pub const BYTES: usize = 2 * RECORD;
/// Bytes of a record's number.
const NUMBER: usize = 8;
/// What a record says it is, after its number.
const MAGIC: [u8; 4] = *b"FXKA";

/// What is known: both followers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Known {
    /// The DHCPv4 lease's.
    pub four: lease::Follower,
    /// The IPv6 address's.
    pub six: six::Follower,
}

/// Keep `known` as record number `number`, one past the last's ([`read`] says it, and it
/// begins at 1), by `write`, which writes bytes at an offset of the page and says whether it
/// did. Whether all of it was kept: nothing of two followers of different wires is.
///
/// The record is of the wire the followers follow, whichever card the machine has now: what
/// one card was given is never another's (NET.7).
pub fn put(number: u64, known: &Known, mut write: impl FnMut(usize, &[u8]) -> bool) -> bool {
    let wire = known.four.wire();
    if wire != known.six.wire() {
        return false;
    }
    let mut record = [0_u8; RECORD - NUMBER];
    let mut out = Out {
        room: &mut record,
        whole: true,
    };
    out.put(&MAGIC);
    out.put(&wire);
    known.four.put(&mut out);
    known.six.put(&mut out);
    let whole = out.whole;
    let at = place(number);
    whole
        && write(at, &[0; NUMBER])
        && write(at + NUMBER, &record)
        && write(at, &number.to_le_bytes())
}

/// The newest record in `page` and its number, if one is whole and of the wire whose MAC is
/// `wire`. The caller lets the time reach now.
#[must_use]
pub fn read(page: &[u8; BYTES], wire: Mac) -> Option<(u64, Known)> {
    page.as_chunks::<RECORD>()
        .0
        .iter()
        .filter_map(|record| {
            let (number, rest) = record.split_first_chunk::<NUMBER>()?;
            let number = u64::from_le_bytes(*number);
            let mut from = In(rest);
            let ours = from.take()? == MAGIC && from.take()? == wire;
            let known = Known {
                four: lease::Follower::kept(wire, &mut from)?,
                six: six::Follower::kept(wire, &mut from)?,
            };
            let ends = from.0.iter().all(|&byte| byte == 0);
            (number != 0 && ours && ends).then_some((number, known))
        })
        .max_by_key(|(number, _)| *number)
}

/// Where record number `number` is.
const fn place(number: u64) -> usize {
    if number.is_multiple_of(2) { 0 } else { RECORD }
}

/// Room being written.
pub(crate) struct Out<'a> {
    room: &'a mut [u8],
    /// Whether all of it fitted.
    whole: bool,
}

impl Out<'_> {
    pub(crate) fn put(&mut self, bytes: &[u8]) {
        let room = core::mem::take(&mut self.room);
        match room.split_at_mut_checked(bytes.len()) {
            Some((here, rest)) => {
                here.copy_from_slice(bytes);
                self.room = rest;
            }
            None => self.whole = false,
        }
    }

    /// One byte for whether there is one, then `value` or as many zeros.
    pub(crate) fn put_if<const N: usize>(&mut self, value: Option<[u8; N]>) {
        self.put(&[u8::from(value.is_some())]);
        self.put(&value.unwrap_or([0; N]));
    }

    /// An end, `None` for never.
    pub(crate) fn put_end(&mut self, ends: Option<u64>) {
        self.put_if(ends.map(u64::to_le_bytes));
    }
}

/// Bytes being read.
pub(crate) struct In<'a>(&'a [u8]);

impl In<'_> {
    pub(crate) fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (here, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;
        Some(*here)
    }

    pub(crate) fn byte(&mut self) -> Option<u8> {
        self.take::<1>().map(|[byte]| byte)
    }

    /// What [`Out::put_if`] wrote; the outer `None` is anything else.
    pub(crate) fn take_if<const N: usize>(&mut self) -> Option<Option<[u8; N]>> {
        let there = self.byte()?;
        let value = self.take::<N>()?;
        match there {
            0 if value == [0; N] => Some(None),
            1 => Some(Some(value)),
            _ => None,
        }
    }

    pub(crate) fn take_end(&mut self) -> Option<Option<u64>> {
        Some(self.take_if()?.map(u64::from_le_bytes))
    }
}
