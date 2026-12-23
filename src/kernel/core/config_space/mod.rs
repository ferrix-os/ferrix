//! Where a PCI function's configuration space is reached: a window firmware
//! described and the kernel mapped, or the x86 port pair.
//!
//! The ports are for one machine: a virtual one whose firmware is shown to
//! describe no window and no IOMMU, under `dma_queues=kernel`
//! (`docs/DMA-MEDIATION.md` §11). One of two files, chosen here as `held` is,
//! so that every other build neither reads nor carries the code.

#[cfg(not(ferrix_dma_queues = "kernel"))]
mod off;
#[cfg(ferrix_dma_queues = "kernel")]
mod on;

#[cfg(not(ferrix_dma_queues = "kernel"))]
pub use off::{Registers, behind, open};
#[cfg(ferrix_dma_queues = "kernel")]
pub use on::{Registers, behind, open};
