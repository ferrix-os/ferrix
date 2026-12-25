//! `dhcpc -6`: the loop around [`dhcp::six`]'s client. It stays: an address is held by
//! whoever renews it.

use std::io;
use std::net::{Ipv6Addr, UdpSocket};
use std::time::{Duration, Instant};

use dhcp::args::Args;
use dhcp::rtnl::{self, Change};
use dhcp::six::{Action, CLIENT_PORT, Client};

use crate::sys::{self, IPV6_PROTOCOL, Netlink, Packet};
use crate::{EADDRNOTAVAIL, EEXIST, ESRCH, find_link, progress, refused, said};

/// The link-local prefix's length, and an address's of its own: what is on the link is
/// the router's to say, and everything goes through it.
const LINK: u8 = 64;
const ALONE: u8 = 128;

/// The interface being configured.
struct Interface<'a> {
    name: &'a str,
    index: u32,
    netlink: Netlink,
    packet: Packet,
}

/// Configure `args`'s interface, and keep it so.
///
/// # Errors
///
/// The interface is not there, or a socket failed.
pub(crate) fn run(args: &Args) -> Result<u8, String> {
    let mut netlink = Netlink::open().map_err(|error| error.to_string())?;
    let link = find_link(&mut netlink, &args.interface)?;
    let mac = link
        .mac
        .ok_or_else(|| "it has no Ethernet address".to_owned())?;
    refused(
        netlink.call(|seq| rtnl::set_up(seq, link.index), |_, _| {}),
        "bringing it up",
    )?;
    let mut interface = Interface {
        name: &args.interface,
        index: link.index,
        netlink,
        packet: Packet::open(link.index, IPV6_PROTOCOL).map_err(|error| error.to_string())?,
    };
    let mut client = Client::new(mac, sys::seed());
    interface.address(Change::Add, client.link_local(), LINK)?;
    // The packet socket reads what a server sends; this one is only there, so that the
    // stack does not tell the server that nobody is. Without it all goes on the same.
    let _held = UdpSocket::bind((Ipv6Addr::UNSPECIFIED, CLIENT_PORT)).ok();
    let start = Instant::now();
    loop {
        for action in client.tick(start.elapsed()) {
            interface.perform(action);
        }
        let wait = client.wake().saturating_sub(start.elapsed());
        // A timer that is never due still sleeps in bounded pieces.
        let wait = wait.min(Duration::from_secs(3600));
        let ready = interface.packet.wait(Some(wait));
        if !ready.map_err(|error| error.to_string())? {
            continue;
        }
        let (packet, _) = match interface.packet.receive() {
            Ok(received) => received,
            // The interface went down for a moment, or the frame was another reader's.
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => continue,
            Err(error) => return Err(error.to_string()),
        };
        for action in client.receive(start.elapsed(), &packet) {
            interface.perform(action);
        }
    }
}

impl Interface<'_> {
    /// Do what the client said. What fails is said, and the client goes on: the next
    /// answer may be taken.
    fn perform(&mut self, action: Action) {
        let done = match action {
            Action::Send { to, packet, what } => {
                progress(self.name, &format!("sending {what}"));
                self.packet
                    .send(to, &packet)
                    .map_err(|error| error.to_string())
            }
            Action::Address(lease) => {
                said(
                    self.name,
                    &format!("{} by DHCPv6, lease {} s", lease.address, lease.valid),
                );
                self.address(Change::Add, lease.address, ALONE)
            }
            Action::AddressGone(address) => {
                said(self.name, &format!("{address} lost; asking again"));
                self.address(Change::Remove, address, ALONE)
            }
            Action::Router(router) => {
                said(self.name, &format!("IPv6 router {router}"));
                self.route(Change::Add, router)
            }
            Action::RouterGone(router) => {
                said(self.name, &format!("IPv6 router {router} gone"));
                self.route(Change::Remove, router)
            }
        };
        if let Err(error) = done {
            progress(self.name, &error);
        }
    }

    fn address(&mut self, change: Change, address: Ipv6Addr, prefix: u8) -> Result<(), String> {
        let result = self.netlink.call(
            |seq| rtnl::address_six(seq, change, self.index, address, prefix),
            |_, _| {},
        );
        settled(result, change, &format!("the address {address}"))
    }

    fn route(&mut self, change: Change, router: Ipv6Addr) -> Result<(), String> {
        let result = self.netlink.call(
            |seq| rtnl::default_route_six(seq, change, self.index, router),
            |_, _| {},
        );
        settled(result, change, &format!("the route via {router}"))
    }
}

/// A change's result; one that was made already is made.
fn settled(result: io::Result<Result<(), i32>>, change: Change, what: &str) -> Result<(), String> {
    match (change, &result) {
        (Change::Add, Ok(Err(EEXIST))) | (Change::Remove, Ok(Err(ESRCH | EADDRNOTAVAIL))) => Ok(()),
        (Change::Add, _) => refused(result, &format!("adding {what}")),
        (Change::Remove, _) => refused(result, &format!("removing {what}")),
    }
}
