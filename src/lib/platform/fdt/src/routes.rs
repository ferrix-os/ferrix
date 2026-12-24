//! Which IOMMU a PCI function's requests arrive at, and as which ID, by the
//! `iommu-map` of every ECAM host the tree has: one answer, for whoever asks.
//!
//! A domain confines the function it was made for only while no other
//! function's requests arrive as the same ID at the same unit. A tree can say
//! that two do, by a mask, by two entries, or by two hosts that cannot be
//! told apart: [`arrival`] answers [`Arrival::Unclear`] for both, never the
//! one that was found first.

use crate::{Fdt, IdMapping};

/// One thing the tree says of the requester IDs on a segment.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Route {
    /// The segment, or `None` for every segment no other route names: a
    /// host without a number, beside others.
    pub segment: Option<u16>,
    /// What it says.
    pub says: Says,
}

/// What a [`Route`] says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Says {
    /// An entry of the host's map, each requester ID one function's.
    Entry(IdMapping),
    /// That no requester ID of the segment can be told from another.
    Alike,
    /// An entry of such a host's map: an ID it gives at its unit is no one
    /// function's, for the functions of every other host too.
    Merged(IdMapping),
    /// That the host has a map that cannot be read: its requests may arrive
    /// at any unit, as any ID.
    Unreadable,
}

/// Where a function's requests arrive.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Arrival {
    /// At no IOMMU the tree names.
    Nowhere,
    /// At the unit `phandle` names, as `id`, and no other function's do.
    At {
        /// The unit's phandle.
        phandle: u32,
        /// The ID.
        id: u32,
    },
    /// At a unit under an ID another function may have, or that no unit can
    /// be given.
    Unclear,
}

impl Fdt<'_> {
    /// Give `record` every [`Route`] of the tree's ECAM hosts, in tree order.
    pub fn pci_routes(&self, mut record: impl FnMut(Route)) {
        let alone = self.ecam_hosts().nth(1).is_none();
        for (node, host) in self
            .nodes()
            .filter_map(|node| Some((node, crate::ecam_host(&node)?)))
        {
            let segment = host.segment;
            let alike = self
                .ecam_hosts()
                .filter(|other| other.segment == segment)
                .count();
            let has_map = node.property("iommu-map").is_some();
            let map = crate::iommu_map(&node).filter(crate::IdMap::is_whole);
            let merged = alike > 1
                || (segment.is_none() && !alone)
                || map.is_some_and(|map| map.mask & 0xFFFF != 0xFFFF);
            let segment = segment.or(alone.then_some(0));
            let mut say = |says| record(Route { segment, says });
            if merged {
                say(Says::Alike);
            }
            if has_map && map.is_none() {
                say(Says::Unreadable);
            }
            for entry in map.iter().flat_map(crate::IdMap::entries) {
                say(if merged {
                    Says::Merged(entry)
                } else {
                    Says::Entry(entry)
                });
            }
        }
    }
}

/// Where the requests of the function with requester ID `rid` on `segment`
/// arrive, by `routes`: the first entry that covers it, as Linux's
/// `of_map_id` has it, if no other entry gives that ID to another function.
#[must_use]
pub fn arrival(routes: &[Route], segment: u16, rid: u16) -> Arrival {
    let named = routes.iter().any(|route| route.segment == Some(segment));
    let of_segment = |route: &&Route| match route.segment {
        Some(other) => other == segment,
        None => !named,
    };
    let rid = u32::from(rid);
    for route in routes.iter().filter(of_segment) {
        let Says::Entry(mapping) = route.says else {
            return Arrival::Unclear;
        };
        if !covers(mapping.rid_base, mapping.length, rid) {
            continue;
        }
        let phandle = mapping.phandle;
        return match mapping.translate(rid) {
            Some(id) if !shared(routes, segment, rid, phandle, id) => Arrival::At { phandle, id },
            _ => Arrival::Unclear,
        };
    }
    Arrival::Nowhere
}

/// Whether `length` numbers from `first` have `at` among them.
const fn covers(first: u32, length: u32, at: u32) -> bool {
    match at.checked_sub(first) {
        Some(offset) => offset < length,
        None => false,
    }
}

/// Whether a request of a function other than `rid` on `segment` may arrive
/// as `id` at the unit `phandle`. An entry an earlier one hides counts too: a
/// tree that says both is not one to build a domain on.
fn shared(routes: &[Route], segment: u16, rid: u32, phandle: u32, id: u32) -> bool {
    routes.iter().any(|route| {
        let (entry, merged) = match route.says {
            Says::Entry(entry) => (entry, false),
            Says::Merged(entry) => (entry, true),
            Says::Alike => return false,
            Says::Unreadable => return true,
        };
        if entry.phandle != phandle || !covers(entry.id_base, entry.length, id) {
            return false;
        }
        let from = entry.rid_base.saturating_add(id - entry.id_base);
        merged || (u16::try_from(from).is_ok() && (route.segment, from) != (Some(segment), rid))
    })
}

#[cfg(test)]
mod tests {
    use super::{Arrival, Route, Says, arrival};
    use crate::IdMapping;

    const A: u32 = 0x8000;
    const B: u32 = 0x8001;

    fn route(segment: u16, rid_base: u32, phandle: u32, id_base: u32, length: u32) -> Route {
        Route {
            segment: Some(segment),
            says: Says::Entry(IdMapping {
                rid_base,
                phandle,
                id_base,
                length,
            }),
        }
    }

    fn at(phandle: u32, id: u32) -> Arrival {
        Arrival::At { phandle, id }
    }

    #[test]
    fn one_map_gives_each_function_its_own_id_and_leaves_out_what_it_leaves_out() {
        let qemu = [route(0, 0, A, 0, 8), route(0, 9, A, 9, 0xFFF7)];
        assert_eq!(arrival(&qemu, 0, 0x10), at(A, 0x10));
        assert_eq!(arrival(&qemu, 0, 8), Arrival::Nowhere);
        assert_eq!(arrival(&qemu, 1, 0x10), Arrival::Nowhere);
        assert_eq!(arrival(&[], 0, 0), Arrival::Nowhere);
    }

    #[test]
    fn the_first_entry_wins_whichever_unit_it_names() {
        let both = [route(0, 0x10, B, 0, 8), route(0, 0, A, 0, 0x1_0000)];
        assert_eq!(arrival(&both, 0, 0x11), at(B, 1));
        assert_eq!(arrival(&both, 0, 0x20), at(A, 0x20));
    }

    #[test]
    fn one_unit_serves_two_hosts_whose_ids_differ_and_neither_where_they_meet() {
        let apart = [route(0, 0, A, 0, 0x100), route(1, 0, A, 0x100, 0x100)];
        assert_eq!(arrival(&apart, 0, 0x10), at(A, 0x10));
        assert_eq!(arrival(&apart, 1, 0x10), at(A, 0x110));
        let meet = [route(0, 0, A, 0, 0x100), route(1, 0, A, 0x80, 0x100)];
        assert_eq!(arrival(&meet, 0, 0x90), Arrival::Unclear);
        assert_eq!(arrival(&meet, 1, 0x10), Arrival::Unclear);
        assert_eq!(arrival(&meet, 0, 0x10), at(A, 0x10));
        assert_eq!(arrival(&meet, 1, 0x90), at(A, 0x110));
        // The same IDs at two units are two devices.
        let units = [route(0, 0, A, 0, 0x100), route(1, 0, B, 0, 0x100)];
        assert_eq!(arrival(&units, 1, 0x10), at(B, 0x10));
    }

    #[test]
    fn two_entries_that_give_one_id_to_two_functions_give_it_to_neither() {
        let one = [route(0, 0, A, 5, 1), route(0, 1, A, 5, 1)];
        assert_eq!(arrival(&one, 0, 0), Arrival::Unclear);
        assert_eq!(arrival(&one, 0, 1), Arrival::Unclear);
        // The same thing said twice is not two functions.
        let twice = [route(0, 0, A, 0, 8), route(0, 0, A, 0, 8)];
        assert_eq!(arrival(&twice, 0, 3), at(A, 3));
    }

    #[test]
    fn an_id_past_the_last_one_is_not_passed_to_the_next_entry() {
        let over = [route(0, 0, A, u32::MAX, 8), route(0, 0, B, 0, 8)];
        assert_eq!(arrival(&over, 0, 1), Arrival::Unclear);
    }

    #[test]
    fn a_host_that_cannot_be_told_apart_has_no_clear_function() {
        let alike = |segment| Route {
            segment,
            says: Says::Alike,
        };
        let named = [route(0, 0, A, 0, 0x100), alike(Some(1)), alike(None)];
        assert_eq!(arrival(&named, 0, 1), at(A, 1));
        assert_eq!(arrival(&named, 1, 1), Arrival::Unclear);
        assert_eq!(arrival(&named, 2, 1), Arrival::Unclear);
    }

    #[test]
    fn an_id_such_a_host_gives_is_no_other_host_s_function_s_either() {
        let merged = |phandle, id_base| Route {
            segment: Some(1),
            says: Says::Merged(IdMapping {
                rid_base: 0,
                phandle,
                id_base,
                length: 0x80,
            }),
        };
        let clear = route(0, 0, A, 0, 0x100);
        assert_eq!(arrival(&[clear, merged(A, 0)], 0, 0x10), Arrival::Unclear);
        assert_eq!(arrival(&[clear, merged(A, 0)], 0, 0x90), at(A, 0x90));
        assert_eq!(arrival(&[clear, merged(A, 0x100)], 0, 0x10), at(A, 0x10));
        assert_eq!(arrival(&[clear, merged(B, 0)], 0, 0x10), at(A, 0x10));
    }

    #[test]
    fn a_map_that_cannot_be_read_leaves_no_id_anyone_s() {
        let unreadable = Route {
            segment: Some(1),
            says: Says::Unreadable,
        };
        let both = [route(0, 0, A, 0, 0x100), unreadable];
        assert_eq!(arrival(&both, 0, 0x10), Arrival::Unclear);
        assert_eq!(arrival(&both, 1, 0x10), Arrival::Unclear);
        assert_eq!(arrival(&both, 2, 0x10), Arrival::Nowhere);
    }
}
