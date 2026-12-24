//! Access control services (PCIe base 6.0 §6.12): what a port is told to
//! stop, and whether a function's requests are held to the way through its
//! root port by it.
//!
//! An IOMMU knows a request by its requester ID and only sees one that
//! reaches the root complex. A port without these services passes a request
//! that names another function's ID, and a switch turns one for a peer's
//! address back before any IOMMU has it. [`turn_on`] sets what stops both, in
//! every function that has the capability, and [`reach`] says what holds.
//!
//! # What it says, and of whom
//!
//! [`Reach::Confined`] is of the function asked about: *its* requests carry an
//! ID of the range of buses behind the port above it and go up to the root
//! complex. Source validation compares with that range, secondary to
//! subordinate, not with one bus, so the answer relies on firmware giving no
//! two ports ranges that overlap, which nothing here checks. It says nothing of
//! what another function may do to this one, which is that function's own
//! answer. And it is what the ports' registers say: that they do it is the
//! hardware's word.
//!
//! # What is left out
//!
//! The enhanced controls (a peer's access to a port's own BAR, requests no
//! window claims) stay as they are and are not read. Some IDT switches flag a
//! source validation error on the first configuration read after a reset below
//! them, until the device has seen a write; the kernel resets no function below
//! a port, so it does nothing about them.

use crate::capability::{
    self, EXPRESS_CAPABILITIES, EXPRESS_DOWNSTREAM_PORT, EXPRESS_ROOT_PORT, EXPRESS_UPSTREAM_PORT,
    EXTENDED_ID_ACS, ExtendedCapabilities, ID_PCI_EXPRESS,
};
use crate::{Address, ConfigSpace, PciError};

/// The capability register, from the capability.
const CAPABILITY: u16 = 0x04;
/// The control register.
const CONTROL: u16 = 0x06;
/// Source validation: a request whose requester ID is not of a bus behind the
/// port is stopped.
const SOURCE_VALIDATION: u16 = 1 << 0;
/// Translation blocking: a request that says it is translated is stopped.
/// Nothing sends one: the kernel leaves address translation services off.
const TRANSLATION_BLOCKING: u16 = 1 << 1;
/// Peer-to-peer requests go up instead of across.
const REQUEST_REDIRECT: u16 = 1 << 2;
/// And their completions.
const COMPLETION_REDIRECT: u16 = 1 << 3;
/// What comes back down for the port it came from is sent up again.
const UPSTREAM_FORWARDING: u16 = 1 << 4;
/// Egress control: peers let through by a vector.
const EGRESS_CONTROL: u16 = 1 << 5;
/// Peer-to-peer let through for a request that says it is translated.
const DIRECT_TRANSLATED: u16 = 1 << 6;
/// What keeps requests from turning before the root complex.
const UPWARD: u16 = REQUEST_REDIRECT | COMPLETION_REDIRECT | UPSTREAM_FORWARDING;
/// Everything [`turn_on`] asks for.
const WANTED: u16 = SOURCE_VALIDATION | TRANSLATION_BLOCKING | UPWARD;

/// What a function that has buses behind it is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// A root port.
    Root,
    /// A switch's upstream port.
    Upstream,
    /// A switch's downstream port.
    Downstream,
    /// Any other bridge.
    Other,
}

/// A function's services: what it offers of what was wanted, and what holds.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Services {
    /// What its capability register offers of the bits asked for.
    offered: u16,
    /// What its control register held of them when read back.
    on: u16,
}

impl Services {
    /// Whether everything offered holds. `true` for a function with no such
    /// capability, which offers nothing.
    #[must_use]
    pub const fn held(self) -> bool {
        self.offered & !self.on == 0
    }
}

/// A bridge, by what its services stop.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Port {
    /// The bridge.
    pub address: Address,
    /// The bus directly behind it.
    pub secondary: u8,
    /// What it is.
    pub kind: Kind,
    /// Its services.
    pub services: Services,
}

impl Port {
    /// Whether what comes up through the port has its own bus's requester ID
    /// and goes on to the root complex. A root port that does not offer to
    /// redirect sends nothing across (§6.12.1.1); a switch's port has to say
    /// that it redirects.
    const fn stops(&self) -> bool {
        let Services { offered, on } = self.services;
        let upward = match self.kind {
            Kind::Root => offered & UPWARD & !on == 0,
            Kind::Downstream => on & UPWARD == UPWARD,
            Kind::Upstream | Kind::Other => false,
        };
        on & SOURCE_VALIDATION != 0 && upward
    }
}

/// How far a function's requests are held.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reach {
    /// They carry an ID of the buses behind the port above it, it is alone on
    /// its bus, and every port above sends them up to the root complex.
    Confined,
    /// Some port, or a neighbour on some bus, leaves another way.
    Open,
    /// The function is in the root complex, which says nothing of itself.
    Unknown,
}

/// What kind of bridge `function` is, by its PCI Express capability.
///
/// # Errors
///
/// What the capability walk refused.
pub fn kind<C: ConfigSpace + ?Sized>(space: &C, function: Address) -> Result<Kind, PciError> {
    let Some(express) = capability::find(space, function, ID_PCI_EXPRESS)? else {
        return Ok(Kind::Other);
    };
    let kind = (space.read16(function, express.offset + EXPRESS_CAPABILITIES) >> 4) & 0xF;
    Ok(match kind as u8 {
        EXPRESS_ROOT_PORT => Kind::Root,
        EXPRESS_UPSTREAM_PORT => Kind::Upstream,
        EXPRESS_DOWNSTREAM_PORT => Kind::Downstream,
        _ => Kind::Other,
    })
}

/// Turn on what `function` offers of the services wanted, and off the two that
/// let a peer through; every other bit of the register is left as it was. The
/// answer is what it reads back, nothing for a function without them.
///
/// # Errors
///
/// What the capability walk refused.
pub fn turn_on<C: ConfigSpace + ?Sized>(
    space: &mut C,
    function: Address,
) -> Result<Services, PciError> {
    let mut found = None;
    for capability in ExtendedCapabilities::new(&*space, function) {
        let capability = capability?;
        if capability.id == EXTENDED_ID_ACS {
            found = Some(capability.offset);
            break;
        }
    }
    let Some(at) = found else {
        return Ok(Services::default());
    };
    let offered = space.read16(function, at + CAPABILITY) & WANTED;
    let old = space.read16(function, at + CONTROL);
    let new = (old | offered) & !(EGRESS_CONTROL | DIRECT_TRANSLATED);
    if new != old {
        space.write16(function, at + CONTROL, new);
    }
    let now = space.read16(function, at + CONTROL);
    // A peer still let through is no redirection.
    let on = if now & (EGRESS_CONTROL | DIRECT_TRANSLATED) == 0 {
        now & offered
    } else {
        now & offered & !UPWARD
    };
    Ok(Services { offered, on })
}

/// How far `function`'s requests are held, by every bridge enumeration found
/// and every function.
///
/// Up from the function's bus: a bus below a root or downstream port has one
/// function on it, since a port tells two on one bus apart by nothing; a bus
/// inside a switch has downstream ports alone; and on the root bus the port's
/// slot has root ports alone. As [`crate::topology::own_to_root`], a bus no
/// bridge has behind it is taken for a root bus.
#[must_use]
pub fn reach(
    function: Address,
    functions: &(impl Iterator<Item = Address> + Clone),
    ports: &[Port],
) -> Reach {
    let kind_of = |address: Address| {
        ports
            .iter()
            .find(|port| port.address == address)
            .map(|port| port.kind)
    };
    let beside = |at: Address| {
        functions.clone().filter(move |other| {
            other.segment() == at.segment() && other.bus() == at.bus() && *other != at
        })
    };
    let mut at = function;
    for _ in 0..=u8::MAX as usize {
        let mut above = ports
            .iter()
            .filter(|port| port.address.segment() == at.segment() && port.secondary == at.bus());
        let (port, second) = (above.next(), above.next());
        let Some(port) = port else {
            if at == function {
                return Reach::Unknown;
            }
            let alone = beside(at)
                .filter(|other| other.device() == at.device())
                .all(|other| kind_of(other) == Some(Kind::Root));
            return if alone && kind_of(at) == Some(Kind::Root) {
                Reach::Confined
            } else {
                Reach::Open
            };
        };
        let held = second.is_none()
            && match port.kind {
                Kind::Root | Kind::Downstream => port.stops() && beside(at).next().is_none(),
                Kind::Upstream => {
                    kind_of(at) == Some(Kind::Downstream)
                        && beside(at).all(|other| kind_of(other) == Some(Kind::Downstream))
                }
                Kind::Other => false,
            };
        if !held {
            return Reach::Open;
        }
        at = port.address;
    }
    Reach::Open
}

/// Whether a switch above `function` may hand its requests to a device beside
/// it, or let them pass under another's ID, before the root complex and any
/// IOMMU there has them: a downstream port that does not stop both, a place
/// inside a switch beside its ports, a bridge of a bus its devices share, or
/// buses numbered so that no way up is told.
///
/// It is less than not [`Reach::Confined`]: a root port, and the functions
/// beside this one on its own bus, are not asked about.
#[must_use]
pub fn turned(function: Address, ports: &[Port]) -> bool {
    let mut at = function;
    for _ in 0..=u8::MAX as usize {
        // No bridge has bus 0 behind it: firmware left one that says so without
        // numbers, and it is above nothing.
        let mut above = ports.iter().filter(|port| {
            port.secondary != 0
                && port.address.segment() == at.segment()
                && port.secondary == at.bus()
        });
        let (port, second) = (above.next(), above.next());
        let Some(port) = port else {
            return false;
        };
        let stopped = match port.kind {
            Kind::Root => true,
            // A switch's own bus is for its downstream ports: what else is on
            // it is behind none of them.
            Kind::Upstream => ports
                .iter()
                .any(|below| below.address == at && below.kind == Kind::Downstream),
            Kind::Downstream => port.stops(),
            Kind::Other => false,
        };
        if !stopped || second.is_some() {
            return true;
        }
        at = port.address;
    }
    true
}

#[cfg(test)]
mod tests;
