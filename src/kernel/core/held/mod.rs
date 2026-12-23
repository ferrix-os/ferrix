//! The queues the kernel holds for a device (`docs/DMA-MEDIATION.md` §11), or
//! that it holds none: one of two files, chosen here and nowhere else, so
//! that a kernel built with `dma_queues=off` neither reads nor carries the
//! code.

#[cfg(not(ferrix_dma_queues = "kernel"))]
mod off;
#[cfg(ferrix_dma_queues = "kernel")]
mod on;

#[cfg(not(ferrix_dma_queues = "kernel"))]
pub(crate) use off::quiesce;
#[cfg(not(ferrix_dma_queues = "kernel"))]
pub use off::{call, holds, init};
#[cfg(ferrix_dma_queues = "kernel")]
pub(crate) use on::quiesce;
#[cfg(ferrix_dma_queues = "kernel")]
pub use on::{call, holds, init};
