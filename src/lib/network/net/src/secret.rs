//! Numbers only this host can make: SipHash-2-4 under a key nobody else has.
//!
//! What a stranger sees of a connection -- its first sequence number, where
//! its timestamps start, a SYN cookie -- must not let them work out the next
//! one. [`crate::rand`] is not that: its state follows from a few of its
//! outputs. Here each number is a keyed hash of what it is for and of the
//! connection's two ends, so knowing any of them says nothing of the others.

use crate::addr::{Endpoint, IpAddress};

/// The key.
#[derive(Clone, Copy, Default)]
pub(crate) struct Secret([u64; 2]);

impl core::fmt::Debug for Secret {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("Secret")
    }
}

/// What a number is for: the same ends give each another one.
#[derive(Clone, Copy)]
pub(crate) enum Purpose {
    /// A connection's first sequence number (RFC 6528).
    Sequence = 1,
    /// Where a connection's timestamps start.
    Stamp = 2,
    /// What hides a SYN cookie's plain part.
    CookieMask = 3,
    /// A SYN cookie's proof.
    CookieProof = 4,
    /// A host's IPv4 identifications.
    Identification = 5,
}

impl Secret {
    /// The key in `bytes`.
    pub(crate) const fn new(bytes: [u8; 16]) -> Secret {
        let whole = u128::from_le_bytes(bytes);
        Secret([whole as u64, (whole >> 64) as u64])
    }

    /// The number for `purpose` between `local` and `remote`, of `extra` too.
    pub(crate) fn number(
        &self,
        purpose: Purpose,
        local: Endpoint,
        remote: Endpoint,
        extra: [u32; 2],
    ) -> u64 {
        let mut message = [0_u8; 48];
        let mut at = message.iter_mut();
        let mut put = |bytes: &[u8]| {
            // The bytes lead: zipped the other way, each end of them would
            // cost the message a place.
            for (from, to) in bytes.iter().zip(at.by_ref()) {
                *to = *from;
            }
        };
        put(&[purpose as u8, u8::from(local.address.is_v4()), 0, 0]);
        for end in [local, remote] {
            match end.address {
                IpAddress::V4(address) => {
                    put(&[0; 12]);
                    put(&address.octets());
                }
                IpAddress::V6(address) => put(&address.octets()),
            }
        }
        put(&local.port.to_be_bytes());
        put(&remote.port.to_be_bytes());
        for word in extra {
            put(&word.to_be_bytes());
        }
        self.hash(&message)
    }

    /// SipHash-2-4 (Aumasson and Bernstein, 2012).
    fn hash(&self, message: &[u8]) -> u64 {
        let [k0, k1] = self.0;
        let mut v = [
            k0 ^ 0x736f_6d65_7073_6575,
            k1 ^ 0x646f_7261_6e64_6f6d,
            k0 ^ 0x6c79_6765_6e65_7261,
            k1 ^ 0x7465_6462_7974_6573,
        ];
        let (words, tail) = message.as_chunks::<8>();
        let mut last = [0; 8];
        for (to, from) in last.iter_mut().zip(tail) {
            *to = *from;
        }
        let last = u64::from_le_bytes(last) | ((message.len() as u64) << 56);
        for word in words
            .iter()
            .map(|word| u64::from_le_bytes(*word))
            .chain([last])
        {
            v[3] ^= word;
            round(&mut v);
            round(&mut v);
            v[0] ^= word;
        }
        v[2] ^= 0xff;
        for _ in 0..4 {
            round(&mut v);
        }
        v[0] ^ v[1] ^ v[2] ^ v[3]
    }
}

/// One `SipRound`.
const fn round(v: &mut [u64; 4]) {
    v[0] = v[0].wrapping_add(v[1]);
    v[1] = v[1].rotate_left(13) ^ v[0];
    v[0] = v[0].rotate_left(32);
    v[2] = v[2].wrapping_add(v[3]);
    v[3] = v[3].rotate_left(16) ^ v[2];
    v[0] = v[0].wrapping_add(v[3]);
    v[3] = v[3].rotate_left(21) ^ v[0];
    v[2] = v[2].wrapping_add(v[1]);
    v[1] = v[1].rotate_left(17) ^ v[2];
    v[2] = v[2].rotate_left(32);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hash_is_the_paper_s() {
        let key: [u8; 16] = core::array::from_fn(|n| n as u8);
        let message: [u8; 15] = core::array::from_fn(|n| n as u8);
        assert_eq!(Secret::new(key).hash(&message), 0xa129_ca61_49be_45e5);
        assert_eq!(Secret::new(key).hash(&[]), 0x726f_db47_dd0e_0e31);
    }

    #[test]
    fn every_part_of_what_it_is_for_counts() {
        use crate::addr::{Ipv4, Ipv6};
        let secret = Secret::new([3; 16]);
        let end = |last, port| Endpoint::new(IpAddress::V4(Ipv4::new([10, 0, 0, last])), port);
        let number = |purpose, local, remote, extra| secret.number(purpose, local, remote, extra);
        let plain = number(Purpose::CookieProof, end(1, 80), end(2, 5), [6, 7]);
        for other in [
            number(Purpose::CookieMask, end(1, 80), end(2, 5), [6, 7]),
            number(Purpose::CookieProof, end(3, 80), end(2, 5), [6, 7]),
            number(Purpose::CookieProof, end(1, 81), end(2, 5), [6, 7]),
            number(Purpose::CookieProof, end(1, 80), end(3, 5), [6, 7]),
            number(Purpose::CookieProof, end(1, 80), end(2, 6), [6, 7]),
            number(Purpose::CookieProof, end(1, 80), end(2, 5), [7, 7]),
            number(Purpose::CookieProof, end(1, 80), end(2, 5), [6, 6]),
            Secret::new([4; 16]).number(Purpose::CookieProof, end(1, 80), end(2, 5), [6, 7]),
        ] {
            assert_ne!(other, plain);
        }
        // An IPv6 address that ends as an IPv4 one does is another host.
        let mut octets = [0; 16];
        octets[12..].copy_from_slice(&[10, 0, 0, 1]);
        let six = Endpoint::new(IpAddress::V6(Ipv6::new(octets)), 80);
        assert_ne!(number(Purpose::CookieProof, six, end(2, 5), [6, 7]), plain);
    }
}
