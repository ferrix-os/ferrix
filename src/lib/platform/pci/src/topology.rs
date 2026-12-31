//! Where a function sits below the bridges enumeration found, as the IOMMU
//! descriptions need it.
//!
//! Firmware names the devices behind an IOMMU by *path*: a start bus and
//! `(device, function)` hops through bridges (the DMAR's device scopes), or
//! by a bridge and everything beneath it (a DMAR sub-hierarchy scope, which is
//! how QEMU's `q35` names a PCIe root port and the slot behind it). The hops
//! after the first are on buses only configuration space numbers, so
//! following them needs the bridges a walk found, which is what this module
//! is given: a slice of [`Bridge`]s, each with the bus range behind it.
//!
//! # Whose requester ID arrives
//!
//! A function's DMA reaches the IOMMU carrying a requester ID, and that ID
//! is not always the function's own. A PCIe port -- a root port, or a
//! switch's upstream or downstream port -- forwards a transaction with the
//! ID it came with. A PCIe-to-PCI bridge, and a conventional PCI bridge, take
//! ownership of what they forward: the IOMMU sees the bridge's alias for
//! every function behind it. [`behind`] answers only the case where the ID
//! is the function's own, and says [`Behind::Aliased`] otherwise, so that a
//! caller never builds a domain for an ID no transaction carries.

use crate::Address;

/// What a function behind a bridge looks like from above it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Bridge {
    /// The bridge.
    pub address: Address,
    /// The bus directly behind it.
    pub secondary: u8,
    /// The highest-numbered bus behind it.
    pub subordinate: u8,
    /// Whether it is a PCIe port, which forwards a requester ID unchanged:
    /// a root port, or a switch's upstream or downstream port.
    pub forwards_requester: bool,
}

impl Bridge {
    /// Whether `bus` is behind the bridge.
    #[must_use]
    pub const fn covers(self, bus: u8) -> bool {
        self.secondary <= bus && bus <= self.subordinate
    }
}

/// Follow a path of `(device, function)` hops from `start_bus` on `segment`
/// to the function it names: the first hop is on the start bus, and each
/// later one on the bus behind the bridge the hop before it named.
///
/// `None` for an empty path, a hop through a function that is not one of
/// `bridges`, or a device or function number out of range.
#[must_use]
pub fn follow_path(
    segment: u16,
    start_bus: u8,
    hops: impl IntoIterator<Item = (u8, u8)>,
    bridges: &[Bridge],
) -> Option<Address> {
    let mut at: Option<Address> = None;
    for (device, function) in hops {
        let bus = match at {
            None => start_bus,
            Some(previous) => {
                bridges
                    .iter()
                    .find(|bridge| bridge.address == previous)?
                    .secondary
            }
        };
        at = Some(Address::new(segment, bus, device, function)?);
    }
    at
}

/// Where `function` stands relative to the bridge at `top`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Behind {
    /// Not below it.
    No,
    /// Below it, and its own requester ID is what arrives above it.
    Own,
    /// Below it, through a bridge that puts its own alias on what it
    /// forwards, or through bus numbers no bridge here explains.
    Aliased,
}

/// Whether `function` is below the bridge at `top`, and with which
/// requester ID its DMA leaves `top`.
///
/// Walks up from the function's bus: each bus is the secondary bus of the
/// bridge directly above it, and every bridge on the way, `top` included,
/// must forward requester IDs unchanged for the answer to be [`Behind::Own`].
/// A walk that does not reach `top` in at most 256 steps -- a loop of bus
/// numbers firmware got wrong -- is [`Behind::Aliased`], never `Own`.
#[must_use]
pub fn behind(function: Address, top: Address, bridges: &[Bridge]) -> Behind {
    let Some(head) = bridges.iter().find(|bridge| bridge.address == top) else {
        return Behind::No;
    };
    if function.segment() != top.segment() || !head.covers(function.bus()) {
        return Behind::No;
    }
    let mut bus = function.bus();
    for _ in 0..=u8::MAX as usize {
        let above = match above(top.segment(), bus, bridges) {
            Above::One(above) if above.forwards_requester => above,
            Above::One(_) | Above::None | Above::Ambiguous => return Behind::Aliased,
        };
        if above.address == top {
            return Behind::Own;
        }
        bus = above.address.bus();
    }
    Behind::Aliased
}

/// The bridge directly above `bus` on `segment`.
enum Above {
    /// None: `bus` is a root bus, or one no bridge explains.
    None,
    /// Exactly one.
    One(Bridge),
    /// Two bridges claim it, as firmware that numbered them wrong could.
    Ambiguous,
}

/// The bridge whose secondary bus is `bus`.
fn above(segment: u16, bus: u8, bridges: &[Bridge]) -> Above {
    let mut found = bridges
        .iter()
        .filter(|bridge| bridge.address.segment() == segment && bridge.secondary == bus);
    match (found.next(), found.next()) {
        (None, _) => Above::None,
        (Some(&bridge), None) => Above::One(bridge),
        (Some(_), Some(_)) => Above::Ambiguous,
    }
}

/// Whether `function` sits directly below a root port: the bridge above it forwards
/// requester IDs and has no bridge above it. A switch's downstream port has one, so that
/// peer-to-peer inside a switch, below any translation, is never in this answer
/// (`docs/microkernel/BOOT-AUTHORITY.md`, BA.3).
#[must_use]
pub fn directly_below_root_port(function: Address, bridges: &[Bridge]) -> bool {
    match above(function.segment(), function.bus(), bridges) {
        Above::One(port) if port.forwards_requester => {
            matches!(
                above(function.segment(), port.address.bus(), bridges),
                Above::None
            )
        }
        _ => false,
    }
}

/// Whether `function`'s DMA reaches its root bus carrying its own requester
/// ID: every bridge above it is a PCIe port, up to a bus no bridge has
/// behind it.
///
/// What an IOMMU description naming `function` by a path, a sub-hierarchy or
/// an endpoint on its root bus alike, must also satisfy before a domain is
/// built for that ID: a function behind a PCIe-to-PCI or conventional
/// bridge arrives as the bridge's alias, and two such functions would share
/// a domain. A bus two bridges claim, and a loop of bus numbers that does
/// not end in 256 steps, are not its own.
///
/// # Its premise
///
/// A bus no bridge has behind it is taken for a root bus. That holds for
/// the functions a bridge-following walk found -- the walk reaches a bus
/// only through the bridge whose secondary it is, so every bus it scanned
/// but a root bus has its bridge in `bridges` -- and for nothing else: on a
/// bus inside a bridge's range that no bridge explains, this answers `true`.
/// So it is never the whole answer for a function below a named bridge;
/// [`claims`] asks [`behind`] as well, which calls such a bus aliased.
#[must_use]
pub fn own_to_root(function: Address, bridges: &[Bridge]) -> bool {
    let mut bus = function.bus();
    for _ in 0..=u8::MAX as usize {
        match above(function.segment(), bus, bridges) {
            Above::None => return true,
            Above::One(bridge) if bridge.forwards_requester => bus = bridge.address.bus(),
            Above::One(_) | Above::Ambiguous => return false,
        }
    }
    false
}

/// Whether an IOMMU description's scope naming `named` -- a sub-hierarchy
/// (the bridge and everything below it) if `hierarchy`, an endpoint
/// otherwise -- puts `function` behind its unit under `function`'s own
/// requester ID.
///
/// [`Behind::No`] when the scope does not reach `function`: it is not
/// `named`, nor, for a sub-hierarchy, below it. [`Behind::Own`] only when
/// it does, and every bridge from `function` up to its root bus forwards
/// requester IDs unchanged: for a function below `named`, every bridge up to
/// `named` and `named` itself ([`behind`] says [`Behind::Own`]), and every
/// bridge above `named` as well ([`own_to_root`]). Anything else the scope
/// reaches is [`Behind::Aliased`] -- never given a domain, since a second
/// function behind the same aliasing bridge would share it. In particular,
/// [`behind`]'s `Aliased` is never turned into `Own` here, whatever
/// [`own_to_root`]'s root-bus premise says of the same bus.
#[must_use]
pub fn claims(hierarchy: bool, named: Address, function: Address, bridges: &[Bridge]) -> Behind {
    let below = if hierarchy && named != function {
        behind(function, named, bridges)
    } else {
        Behind::No
    };
    if named != function && below == Behind::No {
        Behind::No
    } else if below == Behind::Aliased || !own_to_root(function, bridges) {
        Behind::Aliased
    } else {
        Behind::Own
    }
}

/// What a DMAR's explicit scopes -- endpoints and sub-hierarchies, of every
/// unit on the segment, refused ones included -- say of one function.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Explicit<U> {
    /// A scope of unit `U` reaches it as its own requester.
    Own(U),
    /// None does, but one reaches it under an alias, or a scope's path could
    /// not be followed: it may be one of those.
    Unfollowed,
    /// No scope reaches it.
    None,
}

/// A segment's catch-all unit, as the DMAR says (`INCLUDE_PCI_ALL`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CatchAll<U> {
    /// None.
    None,
    /// Exactly one: unit `U`.
    One(U),
    /// More than one, which is not allowed: none is believed.
    Several,
}

/// Where a function is placed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Placed<U> {
    /// Behind unit `U`, as its own requester ID.
    Unit(U),
    /// Behind no unit.
    Nothing,
    /// Firmware says something that cannot be followed: never given a domain.
    Unresolved,
}

/// Where `function` is placed, from what the explicit scopes said and the
/// segment's catch-all: the one decision both the discovery report and the
/// domains ask, so the two cannot disagree.
///
/// An explicit scope outranks the catch-all, whether or not its unit came
/// up: a function a refused unit's scope names is behind that unit, not the
/// catch-all. A function no explicit scope reaches is the catch-all's only
/// when its own requester ID reaches its root bus ([`own_to_root`]): one
/// behind a PCIe-to-PCI bridge arrives as the bridge's alias and is
/// unresolved, as two catch-alls make every such function.
#[must_use]
pub fn place<U>(
    explicit: Explicit<U>,
    catch_all: CatchAll<U>,
    function: Address,
    bridges: &[Bridge],
) -> Placed<U> {
    match explicit {
        Explicit::Own(unit) => Placed::Unit(unit),
        Explicit::Unfollowed => Placed::Unresolved,
        Explicit::None => match catch_all {
            CatchAll::None => Placed::Nothing,
            CatchAll::Several => Placed::Unresolved,
            CatchAll::One(unit) if own_to_root(function, bridges) => Placed::Unit(unit),
            CatchAll::One(_) => Placed::Unresolved,
        },
    }
}

/// Whether `placed` puts a function behind `unit`, the unit an RMRR's
/// identity domain was attached on for it at bring-up, from the DMAR alone:
/// only then is that domain the function's. A function enumeration places
/// elsewhere, under an alias or not at all gets none (`L.iommu.78`).
pub fn agrees<U: PartialEq>(placed: Placed<U>, unit: &U) -> bool {
    matches!(placed, Placed::Unit(at) if at == *unit)
}

#[cfg(test)]
mod tests;
