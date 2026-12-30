//! Whose a network is, and in which country: a table of address ranges read
//! once and looked up in, the fields [`COUNTRY`] and [`OWNER`] of a record with
//! a client ([`crate::client`]; `docs/LOGGING.md` §7.6).
//!
//! The table is iptoasn.com's `ip2asn-combined.tsv` (public domain): a line a
//! range, `FIRST LAST AS COUNTRY OWNER` parted by tabs. It says how things are
//! on its day. A network is given to somebody else in time, so who keeps
//! records puts this on them as they come, and who reads them later leaves
//! what is there.

use alloc::borrow::ToOwned as _;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use core::net::IpAddr;

use crate::client::CLIENT;
use crate::record::Record;

/// The field a client's country is read from: two letters.
pub const COUNTRY: &str = "CLIENT_COUNTRY";
/// The field its network's owner is read from.
pub const OWNER: &str = "CLIENT_OWNER";

/// A range: its first and last address, and its place in the names.
type Range<A> = (A, A, u32);

/// The table.
#[derive(Debug, Default)]
pub struct Nets {
    /// IPv4 ranges, in order.
    v4: Vec<Range<u32>>,
    /// IPv6 ranges, in order.
    v6: Vec<Range<u128>>,
    /// Countries and owners, each pair once.
    names: Vec<(String, String)>,
}

impl Nets {
    /// The table in `text`; a line that is none is left out, and so are the
    /// ranges nobody announces.
    #[must_use]
    pub fn read(text: &str) -> Nets {
        let mut nets = Nets::default();
        let mut known: BTreeMap<(&str, &str), u32> = BTreeMap::new();
        for line in text.lines() {
            let mut words = line.splitn(5, '\t');
            let (Some(first), Some(last), Some(number), Some(country), Some(owner)) = (
                words.next(),
                words.next(),
                words.next(),
                words.next(),
                words.next(),
            ) else {
                continue;
            };
            if number == "0" {
                continue;
            }
            let (Ok(first), Ok(last)) = (first.parse::<IpAddr>(), last.parse::<IpAddr>()) else {
                continue;
            };
            // `OVH OVH SAS`, `GOOGLE - Google LLC`: a short name, then the
            // owner's own.
            let owner = owner
                .split_once(' ')
                .map_or(owner, |(_, name)| name)
                .trim_start_matches(['-', ' '])
                .trim_end();
            let name = *known.entry((country, owner)).or_insert_with(|| {
                nets.names.push((country.to_owned(), owner.to_owned()));
                u32::try_from(nets.names.len() - 1).unwrap_or(u32::MAX)
            });
            match (first, last) {
                (IpAddr::V4(first), IpAddr::V4(last)) => {
                    nets.v4.push((first.to_bits(), last.to_bits(), name));
                }
                (IpAddr::V6(first), IpAddr::V6(last)) => {
                    nets.v6.push((first.to_bits(), last.to_bits(), name));
                }
                _ => {}
            }
        }
        nets.v4.sort_unstable();
        nets.v6.sort_unstable();
        nets
    }

    /// How many ranges it has.
    #[must_use]
    pub fn len(&self) -> usize {
        self.v4.len() + self.v6.len()
    }

    /// Whether it has none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The country and the owner of `network`, an address or `ADDRESS/BITS`.
    #[must_use]
    pub fn of(&self, network: &str) -> Option<(&str, &str)> {
        let address = network
            .split_once('/')
            .map_or(network, |(address, _)| address);
        let name = match address.parse::<IpAddr>().ok()? {
            IpAddr::V4(address) => find(&self.v4, address.to_bits()),
            IpAddr::V6(address) => find(&self.v6, address.to_bits()),
        }?;
        let (country, owner) = self.names.get(usize::try_from(name).ok()?)?;
        Some((country, owner))
    }

    /// Put on `record` whose its client's network is, if it does not say.
    pub fn add_to(&self, record: &mut Record) {
        if record.get(COUNTRY).is_some() || record.get(OWNER).is_some() {
            return;
        }
        if let Some((country, owner)) = record.get_str(CLIENT).and_then(|client| self.of(client)) {
            let (country, owner) = (country.to_owned(), owner.to_owned());
            record.push(COUNTRY, country.as_bytes());
            record.push(OWNER, owner.as_bytes());
        }
    }
}

/// The name of the range `address` is in.
fn find<A: Ord + Copy>(ranges: &[Range<A>], address: A) -> Option<u32> {
    let after = ranges.partition_point(|&(first, _, _)| first <= address);
    let &(_, last, name) = ranges.get(after.checked_sub(1)?)?;
    (address <= last).then_some(name)
}
