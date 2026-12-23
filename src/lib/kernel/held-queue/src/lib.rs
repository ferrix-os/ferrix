//! Virtqueues the kernel holds, for a machine with no IOMMU
//! (`docs/DMA-MEDIATION.md` §11).
//!
//! A virtio device reads and writes the addresses its queue names and no
//! others. So whoever writes the queue decides what the device reaches, and
//! here that is the kernel alone. A driver has pages pinned and is answered a
//! [`slots::SlotId`], never an address; it submits chains of
//! `(slot, offset, length, direction)`; [`queue`] checks a chain and puts it on
//! the queue, or refuses it and writes nothing.
//!
//! The property, which `proof.rs` proves within a bound and `tests/model`
//! tests past it: **every descriptor written lies inside one page of a live
//! pin of that device, and lets the device write only where the pin does.**
//!
//! What it does not do: hold a device that ignores its queue. Nothing in
//! software can.
//!
//! Everything here is a decision and nothing here is an access: no `unsafe`,
//! no allocation. The caller has copied what the driver wrote before it asks,
//! so that nothing is read twice.

#![no_std]
#![cfg_attr(not(kani), forbid(unsafe_code))]
#![cfg_attr(kani, deny(unsafe_code))]

pub mod features;
#[cfg(kani)]
mod proof;
pub mod queue;
pub mod slots;
