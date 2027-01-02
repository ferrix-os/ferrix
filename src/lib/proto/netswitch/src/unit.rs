//! What a native service unit and `netd` say on the unit's kernel-made pair, after the
//! kernel's `FXSP` (`docs/microkernel/NATIVE-SERVICES-NET.md` §2, §5; ledger 11596 P2):
//! fixed-width little-endian records, one magic each.
//!
//! * `UNIT_HELLO`, unit to `netd`, each start's first message: `netd` drops any ring of
//!   an earlier start and builds a fresh one (NET.8), then offers it with the net ring's
//!   own `Hello`, which the unit answers `Ready` as a partition's core does.
//! * `AGAIN`, a `netd` that is not the machine's first to unit, on the pair, with one end of
//!   a fresh channel: everything between this `netd` and the unit is said there, and the
//!   unit says `UNIT_HELLO` there at once. The pair outlives a `netd`, and what the last one
//!   and the unit wrote on it is still queued, so nothing on it but `AGAIN` is this one's.
//!   **The last `AGAIN` counts**, and each `UNIT_HELLO` on the pair is answered with one: a
//!   stale one costs a channel nobody uses, and a unit's new start finds its `netd`.
//!   The ring the unit had is over with the `netd` that made it: the unit touches it no more
//!   from here. It cannot unmap it, so its `UNIT_HELLO` may carry the ring's two objects, the
//!   ring and its data, and `netd` then makes its ring in them and offers the bell alone; an
//!   offer with all three is of fresh memory, as ever.
//! * `ADDRESS`, `netd` to unit: the lease the Linux side holds, as a read-only fact: the
//!   address, its prefix, the router (zero for none).
//! * `ADDRESS_GONE`, `netd` to unit: no lease stands; nothing the unit sends in IPv4 leaves.
//! * `ADDRESS_SIX`, `netd` to unit: the machine's IPv6 address and its router, or zero for
//!   none: [`Six`], a longer message, which a unit without IPv6 passes over as unknown.
//!
//! [`first`] is what `devmgr` takes from a unit's pair, once, before any `netd` runs: the
//! unit's declaration, only from the first message, and only if the kernel wrote it. It
//! gives it to each `netd` beside the unit's end ([`given`], [`declared_of`]), so that a
//! `netd` started again knows its units (NET.4, ledger 12919 B1.3). [`later`] is what a
//! `netd` takes from the unit: only these messages, an `FXSP` never.

use ferrix_native_abi::declared::{self, Declared};

use crate::dhcp::Address;
use crate::six;

/// Who wrote a message, as the kernel attests it to the reader: a process's id and its
/// job's, both zero for the kernel.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Writer {
    /// The writing process's id, zero for the kernel.
    pub process: u64,
    /// Its job's id, zero for the kernel.
    pub job: u64,
}

impl Writer {
    /// Whether the kernel wrote it.
    #[must_use]
    pub const fn is_kernel(self) -> bool {
        self.process == 0 && self.job == 0
    }
}

/// Why `netd` refused a message on a unit's pair.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refused {
    /// A declaration a process wrote: only the kernel's is taken.
    NotTheKernels,
    /// The kernel's first message, not a declaration within its bounds.
    OutOfBounds,
    /// A declaration after the first message: the table is the first one's, for good.
    DeclaredAgain,
    /// Not one of the messages a unit says.
    NotAUnitsMessage,
}

/// The first message on a unit's pair, written by `writer`: the unit's declaration if the
/// kernel wrote it and it is within its bounds, otherwise refused. Nothing a process wrote
/// is a declaration, whatever its bytes.
///
/// # Errors
///
/// [`Refused::NotTheKernels`] for a process's message, [`Refused::OutOfBounds`] for the
/// kernel's when it does not parse.
pub fn first(writer: Writer, bytes: &[u8]) -> Result<Declared, Refused> {
    if !writer.is_kernel() {
        return Err(Refused::NotTheKernels);
    }
    Declared::parse(bytes).ok_or(Refused::OutOfBounds)
}

/// Bytes of `devmgr`'s word to `netd` with a unit's end: the tag and the declaration.
pub const GIVEN_BYTES: usize = declared::FURTHER_UNIT.len() + declared::BYTES;

/// `devmgr`'s word with the end of the unit whose declaration, relayed by the kernel, is
/// `declaration`.
#[must_use]
pub fn given(declaration: &[u8; declared::BYTES]) -> [u8; GIVEN_BYTES] {
    let mut out = [0_u8; GIVEN_BYTES];
    for (slot, byte) in out
        .iter_mut()
        .zip(declared::FURTHER_UNIT.iter().chain(declaration))
    {
        *slot = *byte;
    }
    out
}

/// The declaration in `word`, if it is [`given`]'s whole. A tag alone is a unit `devmgr`
/// found no declaration for, and no unit to serve.
#[must_use]
pub fn declared_of(word: &[u8]) -> Option<Declared> {
    let declaration = word.strip_prefix(&declared::FURTHER_UNIT[..])?;
    Declared::parse(declaration)
}

/// A later message on a unit's pair: one of a unit's messages, or refused; an `FXSP` here
/// is never a declaration.
///
/// # Errors
///
/// [`Refused::DeclaredAgain`] for anything starting with `FXSP`,
/// [`Refused::NotAUnitsMessage`] for anything else [`Said::parse`] refuses, and for `AGAIN`,
/// which is `netd`'s alone to say.
pub fn later(bytes: &[u8]) -> Result<Said, Refused> {
    if bytes.starts_with(&declared::MAGIC) {
        return Err(Refused::DeclaredAgain);
    }
    match Said::parse(bytes) {
        None | Some(Said::Again) => Err(Refused::NotAUnitsMessage),
        Some(said) => Ok(said),
    }
}

/// Bytes of every message.
pub const BYTES: usize = 16;
/// `UNIT_HELLO`'s magic.
pub const HELLO: [u8; 4] = *b"FXUH";
/// `AGAIN`'s magic.
pub const AGAIN: [u8; 4] = *b"FXAN";
/// `ADDRESS`'s magic.
pub const ADDRESS: [u8; 4] = *b"FXAD";
/// `ADDRESS_GONE`'s magic.
pub const ADDRESS_GONE: [u8; 4] = *b"FXAG";

/// One message.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Said {
    /// A unit's start.
    Hello,
    /// Another `netd` than the one before: its channel comes with it.
    Again,
    /// The machine's address, its prefix and its router (zero: none).
    Address {
        /// The address.
        address: Address,
        /// Its prefix length, at most 32.
        prefix: u8,
        /// The router, or zero.
        router: Address,
    },
    /// No lease stands.
    Gone,
}

impl Said {
    /// As [`BYTES`] bytes.
    #[must_use]
    pub fn encode(&self) -> [u8; BYTES] {
        let mut out = [0_u8; BYTES];
        let body: [u8; BYTES] = match *self {
            Said::Hello => join(HELLO, &[]),
            Said::Again => join(AGAIN, &[]),
            Said::Gone => join(ADDRESS_GONE, &[]),
            Said::Address {
                address,
                prefix,
                router,
            } => {
                let mut fields = [0_u8; 9];
                for (slot, byte) in fields
                    .iter_mut()
                    .zip(address.iter().chain(&[prefix]).chain(router.iter()))
                {
                    *slot = *byte;
                }
                join(ADDRESS, &fields)
            }
        };
        out.copy_from_slice(&body);
        out
    }

    /// `bytes`, if they are exactly one message within its bounds: [`BYTES`] long, a known
    /// magic, a prefix of at most 32, and every unused byte zero.
    #[must_use]
    pub fn parse(bytes: &[u8]) -> Option<Said> {
        let bytes = <[u8; BYTES]>::try_from(bytes).ok()?;
        let magic = <[u8; 4]>::try_from(bytes.get(..4)?).ok()?;
        let zero_from = |at: usize| {
            bytes
                .get(at..)
                .is_some_and(|rest| rest.iter().all(|&b| b == 0))
        };
        match magic {
            HELLO if zero_from(4) => Some(Said::Hello),
            AGAIN if zero_from(4) => Some(Said::Again),
            ADDRESS_GONE if zero_from(4) => Some(Said::Gone),
            ADDRESS if zero_from(13) => {
                let address = <[u8; 4]>::try_from(bytes.get(4..8)?).ok()?;
                let prefix = *bytes.get(8)?;
                let router = <[u8; 4]>::try_from(bytes.get(9..13)?).ok()?;
                (prefix <= 32).then_some(Said::Address {
                    address,
                    prefix,
                    router,
                })
            }
            _ => None,
        }
    }
}

/// `magic`, then `fields`, zero-padded to [`BYTES`].
fn join(magic: [u8; 4], fields: &[u8]) -> [u8; BYTES] {
    let mut out = [0_u8; BYTES];
    for (slot, byte) in out.iter_mut().zip(magic.iter().chain(fields)) {
        *slot = *byte;
    }
    out
}

/// `ADDRESS_SIX`'s magic.
pub const ADDRESS_SIX: [u8; 4] = *b"FXA6";
/// Bytes of an `ADDRESS_SIX`.
pub const SIX_BYTES: usize = 36;

/// The machine's IPv6 address as `netd` says it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Six(pub Option<six::Known>);

impl Six {
    /// As [`SIX_BYTES`] bytes.
    #[must_use]
    pub fn encode(&self) -> [u8; SIX_BYTES] {
        let address = self.0.map_or([0; 16], |known| known.address);
        let router = self.0.and_then(|known| known.router).unwrap_or([0; 16]);
        let mut out = [0_u8; SIX_BYTES];
        let bytes = ADDRESS_SIX.iter().chain(&address).chain(&router);
        for (slot, byte) in out.iter_mut().zip(bytes) {
            *slot = *byte;
        }
        out
    }

    /// `bytes`, if they are exactly one; a router without an address is not.
    #[must_use]
    pub fn parse(bytes: &[u8]) -> Option<Six> {
        let bytes = <[u8; SIX_BYTES]>::try_from(bytes).ok()?;
        let (magic, rest) = bytes.split_first_chunk::<4>()?;
        let (address, router) = rest.split_first_chunk::<16>()?;
        let router = <six::Address>::try_from(router).ok()?;
        if *magic != ADDRESS_SIX || (*address == [0; 16] && router != [0; 16]) {
            return None;
        }
        Some(Six((*address != [0; 16]).then_some(six::Known {
            address: *address,
            router: (router != [0; 16]).then_some(router),
        })))
    }
}

#[cfg(test)]
mod tests {
    use ferrix_native_abi::declared;

    use super::{
        BYTES, GIVEN_BYTES, Refused, SIX_BYTES, Said, Six, Writer, declared_of, first, given, later,
    };
    use crate::six::Known;

    const KERNEL: Writer = Writer { process: 0, job: 0 };

    /// A declaration of TCP 7 for row 3, as the kernel writes one.
    fn declaration() -> [u8; declared::BYTES] {
        let mut ports = [0_u8; declared::PORTS_BYTES];
        ports[0] = 1;
        ports[4..6].copy_from_slice(&7_u16.to_le_bytes());
        declared::encode(3, &ports)
    }

    /// Verifies: L.object.397
    #[test]
    fn only_the_kernels_first_message_declares() {
        let bytes = declaration();
        let taken = first(KERNEL, &bytes).expect("the kernel's declaration");
        assert_eq!(taken.row(), 3);
        assert!(taken.tcp().eq([7]), "TCP 7 alone");
        for writer in [
            Writer { process: 9, job: 4 },
            Writer { process: 0, job: 4 },
            Writer { process: 9, job: 0 },
        ] {
            assert_eq!(
                first(writer, &bytes),
                Err(Refused::NotTheKernels),
                "the same bytes from {writer:?}"
            );
        }
        let mut wide = bytes;
        wide[8] = 17;
        assert_eq!(first(KERNEL, &wide), Err(Refused::OutOfBounds));
        assert_eq!(first(KERNEL, &bytes[..100]), Err(Refused::OutOfBounds));
    }

    #[test]
    fn each_netd_is_given_the_declaration_the_kernel_wrote() {
        let bytes = declaration();
        let word = given(&bytes);
        assert_eq!(declared_of(&word), first(KERNEL, &bytes).ok());
        // A unit's end with no declaration, a partition's, and anything else: no unit.
        for none in [
            &declared::FURTHER_UNIT[..],
            &declared::FURTHER_PARTITION[..],
            &word[..GIVEN_BYTES - 1],
            &bytes[..],
            &[],
        ] {
            assert_eq!(declared_of(none), None);
        }
        let mut partition = word;
        partition[..8].copy_from_slice(&declared::FURTHER_PARTITION);
        assert_eq!(declared_of(&partition), None);
        let mut broken = word;
        broken[8 + declared::PORTS_AT] = 2;
        assert_eq!(declared_of(&broken), None, "a count with no port for it");
    }

    #[test]
    fn a_unit_cannot_say_it_is_another_netd() {
        assert_eq!(later(&Said::Hello.encode()), Ok(Said::Hello));
        assert_eq!(later(&Said::Again.encode()), Err(Refused::NotAUnitsMessage));
    }

    #[test]
    fn a_declaration_after_the_first_message_is_refused() {
        assert_eq!(later(&declaration()), Err(Refused::DeclaredAgain));
        assert_eq!(
            later(&declaration()[..BYTES]),
            Err(Refused::DeclaredAgain),
            "cut to a unit message's length"
        );
        assert_eq!(later(&Said::Hello.encode()), Ok(Said::Hello));
        assert_eq!(later(&[0_u8; BYTES]), Err(Refused::NotAUnitsMessage));
    }

    #[test]
    fn each_message_reads_back_as_written() {
        for said in [
            Said::Hello,
            Said::Again,
            Said::Gone,
            Said::Address {
                address: [10, 0, 2, 15],
                prefix: 24,
                router: [10, 0, 2, 2],
            },
        ] {
            assert_eq!(Said::parse(&said.encode()), Some(said));
        }
    }

    #[test]
    fn the_ipv6_address_reads_back_and_no_ipv4_unit_takes_it() {
        let known = |router| {
            Some(Known {
                address: [0x20; 16],
                router,
            })
        };
        for six in [None, known(None), known(Some([0xFE; 16]))].map(Six) {
            let bytes = six.encode();
            assert_eq!(Six::parse(&bytes), Some(six));
            assert_eq!(Said::parse(&bytes), None);
            assert_eq!(Six::parse(&bytes[..SIX_BYTES - 1]), None);
        }
        let mut routed = Six(None).encode();
        routed[SIX_BYTES - 1] = 1;
        assert_eq!(Six::parse(&routed), None, "a router and no address");
        assert_eq!(Six::parse(&[0; SIX_BYTES]), None);
    }

    #[test]
    fn what_is_not_one_message_is_refused() {
        let address = Said::Address {
            address: [10, 0, 2, 15],
            prefix: 24,
            router: [0; 4],
        }
        .encode();
        let mut wide = address;
        wide[8] = 33;
        assert_eq!(Said::parse(&wide), None, "a prefix past 32");
        let mut tail = address;
        tail[13] = 1;
        assert_eq!(Said::parse(&tail), None, "a byte past the fields");
        let mut hello = Said::Hello.encode();
        hello[4] = 1;
        assert_eq!(Said::parse(&hello), None, "a hello carries nothing");
        assert_eq!(Said::parse(&address[..BYTES - 1]), None, "short");
        let mut unknown = address;
        unknown[0] = b'Z';
        assert_eq!(Said::parse(&unknown), None, "another magic");
    }
}
