//! Fuzz the queue the kernel holds for a device with no IOMMU
//! (`docs/DMA-MEDIATION.md` §11).
//!
//! What a driver may ask for here is what a device then reads and writes with
//! nothing in between, so one wrong answer is any memory in the machine. The
//! crate's proof covers chains of three buffers in a ring that starts empty;
//! this goes on from there: chains as long as the ring, a ring that wraps,
//! completions in any order, resets, stale names and a device that lies.
//!
//! The input is a ring size and then operations until the bytes run out. The
//! properties are the model's, `src/lib/kernel/held-queue/tests/model`, which
//! the crate's seeded test drives as well.

#![no_main]

use libfuzzer_sys::fuzz_target;

#[path = "../../../lib/kernel/held-queue/tests/model/mod.rs"]
mod model;

fuzz_target!(|data: &[u8]| {
    if let Err(violation) = model::run(data) {
        panic!("{violation:?}");
    }
});
