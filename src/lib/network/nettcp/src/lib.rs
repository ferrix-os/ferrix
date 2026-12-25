//! The TCP state machine, as a pure function of segments and time.
//!
//! `src/lib/network/netwire` reads and writes a TCP header. This crate is what decides
//! which headers to write, in what order, and what to do with the ones that
//! arrive: the eleven states of RFC 9293, reassembly of what came out of
//! order, retransmission when nothing is acknowledged, and the congestion
//! arithmetic of RFC 5681 and RFC 6582.
//!
//! # Nothing here touches a network
//!
//! A [`Connection`] is driven by four calls and holds no clock, no socket and
//! no address:
//!
//! * [`Connection::on_segment`] takes a segment that arrived, with the time it
//!   arrived at.
//! * [`Connection::poll_transmit`] answers the next segment to send, copying
//!   its payload into a buffer the caller owns.
//! * [`Connection::poll_at`] says when the connection next has something to do.
//! * [`Connection::on_timer`] lets the clock reach a moment.
//!
//! Addresses belong to the layer above, which is why the header this crate
//! produces is checksummed by its caller against a pseudo-header the caller
//! knows and this one does not.
//!
//! That shape is the whole point. `cargo test` drives two connections against
//! each other over a channel it controls, dropping, delaying and reordering
//! segments as it likes, at a clock it advances by hand -- a loss recovery
//! test that would need a lossy network is a loop in this crate's tests
//! instead.
//!
//! # What it implements
//!
//! * The state machine of RFC 9293 section 3.10, in its order, including
//!   simultaneous open and simultaneous close.
//! * Reassembly of out-of-order data, bounded by the receive buffer.
//! * Window scaling (RFC 7323 section 2) and the maximum segment size option.
//! * Selective acknowledgment (RFC 2018), both ways: blocks for what arrived
//!   out of order, and a retransmission that leaves out what the peer reported.
//! * Timestamps (RFC 7323): a round trip measured across a retransmission, and
//!   PAWS, which refuses a segment from before the numbers wrapped.
//! * Path-MTU discovery: a smaller segment when the network says one did not
//!   fit, and when full ones go unanswered without anybody saying why.
//! * A receive window that starts at 64 KiB and grows as the program reads.
//! * Slow start, congestion avoidance, fast retransmit and fast recovery.
//! * Retransmission timing by RFC 6298, with Karn's algorithm and Linux's
//!   bounds.
//! * Nagle's algorithm, delayed acknowledgments, silly-window avoidance and
//!   the zero-window probe.
//! * `TIME-WAIT`, and a `FIN-WAIT-2` that does not wait for ever.
//!
//! # What it does not
//!
//! * Urgent data. The urgent pointer is parsed and ignored, as RFC 6093
//!   recommends every implementation now do.
//! * Explicit congestion notification, keepalives, and TCP fast open.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod congestion;
pub mod conn;
mod deliver;
mod input;
mod output;
pub mod ring;
pub mod rtt;
mod scoreboard;
pub mod seq;
pub mod state;

pub use conn::{Config, Connection, Progress, Request};
pub use output::Transmit;
pub use rtt::Millis;
pub use seq::SeqNumber;
pub use state::{Failure, State};

#[cfg(test)]
mod tests;
