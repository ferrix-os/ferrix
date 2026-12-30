//! Who a record is about, when that is somebody across a network: the client's
//! network, read off whatever field or words the program put it in, as the
//! field [`CLIENT`] (`docs/LOGGING.md` §7.6).
//!
//! It is a network -- an IPv4 address's /24, an IPv6 address's /48 -- and not
//! an address, because an access log that names nobody has no more, and only
//! what every program's records have can put them together.

use alloc::string::String;
use core::net::{IpAddr, SocketAddr};

use crate::record::Record;

/// The field the client's network is read from.
pub const CLIENT: &str = "CLIENT";

/// The fields that hold a client's address, or its network.
const FIELDS: [&str; 9] = [
    "FG_FROM",
    "SSH_PEER",
    "REMOTE_ADDR",
    "CLIENT_IP",
    "PEER_ADDR",
    // OpenTelemetry's names for it.
    "CLIENT_ADDRESS",
    "NETWORK_PEER_ADDRESS",
    "SOURCE_ADDRESS",
    "HTTP_CLIENT_IP",
];
/// What a client's address follows in a message.
const BEFORE: [&str; 5] = ["peer=\"", "peer=", " from ", "rhost=", "client="];

/// The network of an address as programs write one: alone, with a port, or as
/// a network already.
#[must_use]
pub fn network(text: &str) -> Option<String> {
    let text = text.trim_matches(|c| matches!(c, '"' | '\'' | ',' | ';' | '(' | ')'));
    let address = text.split_once('/').map_or(text, |(address, _)| address);
    let ip = address
        .parse::<IpAddr>()
        .or_else(|_| address.parse::<SocketAddr>().map(|socket| socket.ip()))
        .ok()?;
    let ip = match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
        IpAddr::V4(_) => ip,
    };
    Some(match ip {
        IpAddr::V4(v4) => {
            let [a, b, c, _] = v4.octets();
            alloc::format!("{a}.{b}.{c}.0/24")
        }
        IpAddr::V6(v6) => {
            let [a, b, c, ..] = v6.segments();
            alloc::format!("{a:x}:{b:x}:{c:x}::/48")
        }
    })
}

/// The network `record`'s client is in, by its fields or by its message; none
/// when it says of no client, or says it itself in [`CLIENT`].
#[must_use]
pub fn of(record: &Record) -> Option<String> {
    if record.get(CLIENT).is_some() {
        return None;
    }
    if let Some(found) = FIELDS
        .iter()
        .find_map(|field| record.get_str(field).and_then(network))
    {
        return Some(found);
    }
    let message = core::str::from_utf8(record.message()).ok()?;
    let word = |text: &str| {
        text.split([' ', '"', '\''])
            .find(|word| !word.is_empty())
            .filter(|word| word.contains(['.', ':']))
            .and_then(network)
    };
    // `192.0.2.1 - - "GET /`, and what a program says of a peer.
    word(message).or_else(|| {
        BEFORE
            .iter()
            .find_map(|before| message.split_once(before).and_then(|(_, rest)| word(rest)))
    })
}
