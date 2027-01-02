//! The Linux side's DHCP lease, as `netd` follows it from the frames that pass through it
//! (`docs/microkernel/NATIVE-SERVICES-NET.md` §5.2), so that a native service gets the
//! machine's one address without asking `linuxd` for it.
//!
//! [`Follower`] is a value with no clock and no I/O: the caller hands it each DHCP frame the
//! Linux side's interface sent ([`Follower::from_client`]) and each one the wire sent
//! ([`Follower::from_wire`], with the time in seconds), and calls [`Follower::tick`] to let
//! a lease run out. It answers what changed.
//!
//! **An ACK is adopted only for a REQUEST seen from the client in the same state**, with that
//! REQUEST's xid and the wire's MAC as `chaddr`, which is the whole of what makes the
//! address the server's answer to the one client and not anyone's word:
//!
//! | REQUEST from the client | State | ACK adopted when |
//! |---|---|---|
//! | `ciaddr` 0, option 50 and option 54 | SELECTING's request | option 54 and the IP source are that server, `yiaddr` is option 50 |
//! | `ciaddr` 0, option 50, no option 54 | INIT-REBOOT | `yiaddr` is option 50 |
//! | `ciaddr` set, no 50 or 54, unicast | RENEWING | the IP source is the REQUEST's destination (and option 54, if any) |
//! | `ciaddr` set, no 50 or 54, broadcast | REBINDING | any server, `yiaddr` not 0.0.0.0 |
//!
//! A NAK for the REQUEST of a client that holds a lease (RENEWING, REBINDING) ends it, as it
//! ends the client's; so do a DECLINE or a RELEASE of the address from the client, and the
//! lease's end. The defaults are the Linux client's (`dhcpc`'s `lease_of`): an hour when the
//! server names no length, a /24 when it names no mask or a mask that is not a prefix.

use crate::Mac;
use crate::dhcp::{self, Address, Around, MAX_DNS, Message, kind};
use crate::kept::{In, Out};

/// The length of a lease whose server named none, in seconds: the Linux client's default.
pub const DEFAULT_SECONDS: u32 = 3600;
/// The prefix of a lease whose server named no mask, or one that is not a prefix.
pub const DEFAULT_PREFIX: u8 = 24;
/// Option 51's "for ever".
pub const FOR_EVER: u32 = u32::MAX;

/// The limited broadcast address.
const BROADCAST: Address = [255; 4];
/// No address.
const NONE: Address = [0; 4];

/// A lease the Linux side holds, as `netd` saw it given.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Lease {
    /// The machine's address.
    pub address: Address,
    /// Its prefix length.
    pub prefix: u8,
    /// The first router, if the server named one.
    pub router: Option<Address>,
    /// The name servers, the first `dns_count`.
    pub dns: [Address; MAX_DNS],
    /// How many of `dns` there are.
    pub dns_count: usize,
    /// The server that gave it.
    pub server: Address,
    /// When it ends, in the caller's seconds; `None` for ever.
    pub ends: Option<u64>,
}

impl Lease {
    /// Whether `other` tells a service anything different: the address, its prefix, the
    /// router or the name servers (the lease's end alone is no news to a service).
    #[must_use]
    pub fn same_for_a_service(&self, other: &Lease) -> bool {
        self.address == other.address
            && self.prefix == other.prefix
            && self.router == other.router
            && self.dns == other.dns
            && self.dns_count == other.dns_count
    }
}

/// What a frame or the time changed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Event {
    /// Nothing for a service: not DHCP, or a client's message that is only remembered.
    Nothing,
    /// A DHCP message that matched no rule: counted, changes nothing.
    Ignored,
    /// A lease where there was none: every service gets `ADDRESS`.
    Bound(Lease),
    /// The lease held was extended; `news` when a service is to be told again (§5.2).
    Renewed {
        /// The lease as it is now.
        lease: Lease,
        /// Whether anything but its end changed.
        news: bool,
    },
    /// The lease held was replaced by one of another address: `ADDRESS_GONE`, then `ADDRESS`.
    Changed {
        /// The lease that ended.
        gone: Lease,
        /// The lease now held.
        now: Lease,
    },
    /// The lease ended: `ADDRESS_GONE`.
    Gone(Lease),
}

/// What the client asked, in which state.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Asked {
    /// After an OFFER: this address, from this server.
    Selecting { server: Address, requested: Address },
    /// After a reboot: this address, from whoever answers.
    InitReboot { requested: Address },
    /// At T1: from this server.
    Renewing { server: Address },
    /// At T2: from any server.
    Rebinding,
}

/// The last REQUEST the client sent.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Pending {
    xid: u32,
    asked: Asked,
}

/// The lease state.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Follower {
    wire: Mac,
    pending: Option<Pending>,
    lease: Option<Lease>,
}

impl Follower {
    /// No lease yet, for the client whose hardware address is the wire's `wire`.
    #[must_use]
    pub const fn new(wire: Mac) -> Follower {
        Follower {
            wire,
            pending: None,
            lease: None,
        }
    }

    /// The hardware address of the client followed.
    pub(crate) const fn wire(&self) -> Mac {
        self.wire
    }

    /// Write it for the next `netd` ([`crate::kept`]); its wire is the record's.
    pub(crate) fn put(&self, out: &mut Out<'_>) {
        out.put(&[u8::from(self.lease.is_some())]);
        if let Some(lease) = &self.lease {
            out.put(&lease.address);
            out.put(&[lease.prefix]);
            out.put_if(lease.router);
            for server in &lease.dns {
                out.put(server);
            }
            out.put(&[u8::try_from(lease.dns_count).unwrap_or(u8::MAX)]);
            out.put(&lease.server);
            out.put_end(lease.ends);
        }
        let Some(pending) = self.pending else {
            out.put(&[0]);
            return;
        };
        let (state, server, requested) = match pending.asked {
            Asked::Selecting { server, requested } => (1, server, requested),
            Asked::InitReboot { requested } => (2, NONE, requested),
            Asked::Renewing { server } => (3, server, NONE),
            Asked::Rebinding => (4, NONE, NONE),
        };
        out.put(&[state]);
        out.put(&pending.xid.to_le_bytes());
        out.put(&server);
        out.put(&requested);
    }

    /// The one [`Follower::put`] wrote, for the wire's `wire`; `None` for what it never
    /// writes.
    pub(crate) fn kept(wire: Mac, from: &mut In<'_>) -> Option<Follower> {
        let lease = match from.byte()? {
            0 => None,
            1 => {
                let (address, prefix, router) = (from.take()?, from.byte()?, from.take_if()?);
                let mut dns = [NONE; MAX_DNS];
                for server in &mut dns {
                    *server = from.take()?;
                }
                let dns_count = usize::from(from.byte()?);
                if address == NONE || prefix > 32 || dns_count > MAX_DNS {
                    return None;
                }
                Some(Lease {
                    address,
                    prefix,
                    router,
                    dns,
                    dns_count,
                    server: from.take()?,
                    ends: from.take_end()?,
                })
            }
            _ => return None,
        };
        let state = from.byte()?;
        let pending = if state == 0 {
            None
        } else {
            let xid = u32::from_le_bytes(from.take()?);
            let (server, requested) = (from.take()?, from.take()?);
            let asked = match state {
                1 => Asked::Selecting { server, requested },
                2 => Asked::InitReboot { requested },
                3 => Asked::Renewing { server },
                4 => Asked::Rebinding,
                _ => return None,
            };
            Some(Pending { xid, asked })
        };
        Some(Follower {
            wire,
            pending,
            lease,
        })
    }

    /// The lease held now.
    #[must_use]
    pub const fn lease(&self) -> Option<Lease> {
        self.lease
    }

    /// A frame the Linux side's interface sent.
    pub fn from_client(&mut self, frame: &[u8]) -> Event {
        let Some((around, message)) = dhcp::read_frame(frame) else {
            return Event::Nothing;
        };
        if !around.to_server
            || around.source_mac != self.wire
            || message.op != 1
            || message.chaddr != self.wire
        {
            return Event::Ignored;
        }
        match message.kind {
            Some(kind::REQUEST) => self.request(&around, &message),
            Some(kind::RELEASE) if self.holds(message.ciaddr) => self.end(),
            Some(kind::DECLINE) if message.requested.is_some_and(|a| self.holds(a)) => self.end(),
            Some(kind::RELEASE | kind::DECLINE) => Event::Ignored,
            _ => Event::Nothing,
        }
    }

    /// A frame from the wire, at `now`.
    pub fn from_wire(&mut self, frame: &[u8], now: u64) -> Event {
        let Some((around, message)) = dhcp::read_frame(frame) else {
            return Event::Nothing;
        };
        if around.to_server || message.op != 2 || message.chaddr != self.wire {
            return Event::Nothing;
        }
        let Some(pending) = self.pending.filter(|p| p.xid == message.xid) else {
            return Event::Ignored;
        };
        match message.kind {
            Some(kind::ACK) => match adopted(pending.asked, &around, &message) {
                Some(server) => {
                    self.pending = None;
                    self.take(lease_of(&message, server, now))
                }
                None => Event::Ignored,
            },
            Some(kind::NAK) => self.refused(pending.asked, &around),
            _ => Event::Ignored,
        }
    }

    /// Let the time reach `now`: a lease whose end has passed is gone.
    pub fn tick(&mut self, now: u64) -> Event {
        match self.lease {
            Some(lease) if lease.ends.is_some_and(|ends| now >= ends) => self.end(),
            _ => Event::Nothing,
        }
    }

    /// Whether the lease held is for `address`.
    fn holds(&self, address: Address) -> bool {
        self.lease.is_some_and(|lease| lease.address == address)
    }

    /// Remember a REQUEST, by the state its fields say the client is in.
    fn request(&mut self, around: &Around, message: &Message) -> Event {
        let asked = match (message.ciaddr, message.requested, message.server) {
            (NONE, Some(requested), Some(server)) => Asked::Selecting { server, requested },
            (NONE, Some(requested), None) => Asked::InitReboot { requested },
            (ciaddr, None, None) if ciaddr != NONE && around.destination == BROADCAST => {
                Asked::Rebinding
            }
            (ciaddr, None, None) if ciaddr != NONE => Asked::Renewing {
                server: around.destination,
            },
            _ => return Event::Ignored,
        };
        self.pending = Some(Pending {
            xid: message.xid,
            asked,
        });
        Event::Nothing
    }

    /// A NAK for the pending REQUEST: it ends a lease only where the client held one.
    fn refused(&mut self, asked: Asked, around: &Around) -> Event {
        let ends_lease = match asked {
            Asked::Renewing { server } => around.source == server,
            Asked::Rebinding => true,
            Asked::Selecting { .. } | Asked::InitReboot { .. } => false,
        };
        self.pending = None;
        if ends_lease {
            self.end()
        } else {
            Event::Nothing
        }
    }

    /// Hold `new`, saying what it changed.
    fn take(&mut self, new: Lease) -> Event {
        let event = match self.lease {
            None => Event::Bound(new),
            Some(old) if old.address == new.address => Event::Renewed {
                lease: new,
                news: !old.same_for_a_service(&new),
            },
            Some(old) => Event::Changed {
                gone: old,
                now: new,
            },
        };
        self.lease = Some(new);
        event
    }

    /// The lease ends.
    fn end(&mut self) -> Event {
        self.pending = None;
        match self.lease.take() {
            Some(lease) => Event::Gone(lease),
            None => Event::Nothing,
        }
    }
}

/// The server an ACK is adopted from, for the REQUEST asked, or `None`.
fn adopted(asked: Asked, around: &Around, message: &Message) -> Option<Address> {
    if message.yiaddr == NONE {
        return None;
    }
    match asked {
        Asked::Selecting { server, requested } => (message.server == Some(server)
            && around.source == server
            && message.yiaddr == requested)
            .then_some(server),
        Asked::InitReboot { requested } => {
            (message.yiaddr == requested).then_some(message.server.unwrap_or(around.source))
        }
        Asked::Renewing { server } => (around.source == server
            && message.server.is_none_or(|named| named == server))
        .then_some(server),
        Asked::Rebinding => Some(message.server.unwrap_or(around.source)),
    }
}

/// The lease an adopted ACK gives, at `now`, from `server`.
fn lease_of(message: &Message, server: Address, now: u64) -> Lease {
    let seconds = message.lease.unwrap_or(DEFAULT_SECONDS);
    Lease {
        address: message.yiaddr,
        prefix: message
            .netmask
            .and_then(dhcp::prefix_of)
            .unwrap_or(DEFAULT_PREFIX),
        router: message.router,
        dns: message.dns,
        dns_count: message.dns_count,
        server,
        ends: (seconds != FOR_EVER).then(|| now.saturating_add(u64::from(seconds))),
    }
}
