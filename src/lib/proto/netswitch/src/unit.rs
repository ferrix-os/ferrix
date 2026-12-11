//! What a native service unit and `netd` say on the unit's kernel-made pair, after the
//! kernel's `FXSP` (`docs/microkernel/NATIVE-SERVICES-NET.md` §2, §5; ledger 11596 P2):
//! fixed-width little-endian records, one magic each.
//!
//! * `UNIT_HELLO`, unit to `netd`, each start's first message: `netd` drops any ring of
//!   an earlier start and builds a fresh one (NET.8), then offers it with the net ring's
//!   own `Hello`, which the unit answers `Ready` as a partition's core does.
//! * `ADDRESS`, `netd` to unit: the lease the Linux side holds, as a read-only fact: the
//!   address, its prefix, the router (zero for none).
//! * `ADDRESS_GONE`, `netd` to unit: no lease stands; nothing the unit sends leaves.

use crate::dhcp::Address;

/// Bytes of every message.
pub const BYTES: usize = 16;
/// `UNIT_HELLO`'s magic.
pub const HELLO: [u8; 4] = *b"FXUH";
/// `ADDRESS`'s magic.
pub const ADDRESS: [u8; 4] = *b"FXAD";
/// `ADDRESS_GONE`'s magic.
pub const ADDRESS_GONE: [u8; 4] = *b"FXAG";

/// One message.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Said {
    /// A unit's start.
    Hello,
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

#[cfg(test)]
mod tests {
    use super::{BYTES, Said};

    #[test]
    fn each_message_reads_back_as_written() {
        for said in [
            Said::Hello,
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
