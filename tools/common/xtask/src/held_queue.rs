//! `cargo xtask test-held-queue`: a device's queues held by the kernel on a
//! virtual machine without an IOMMU (`docs/DMA-MEDIATION.md` §11), with honest
//! drivers and with ones that attack. The machines and the cases are
//! `tools/common/test/held_queue.py`'s, which builds its own images.

use std::process::Command;

use crate::args::Args;
use crate::paths::{self, Arch};
use crate::task::Task;
use crate::{Error, Result};

/// This module's `cargo xtask` command (`crate::task`).
pub(crate) const TASKS: &[Task] = &[Task {
    name: "test-held-queue",
    help_at: 1236,
    help: &[
        "test-held-queue  fast with dma_queues=kernel on x86_64 KVM machines without an IOMMU: disks and a network card",
        "              work through queues the kernel holds, and a hostile driver of each gets nothing else",
    ],
    run: |_, args| test_held_queue(args),
}];

/// Verifies: H.DMA.11, L.held.1, L.held.2, L.held.3, L.held.4, L.held.5
/// Verifies: L.held.6, L.held.7, L.held.8, L.held.9, `L.x86_64.293`, L.device.96
fn test_held_queue(args: &Args) -> Result<()> {
    if !args.arches()?.contains(&Arch::X86_64) {
        println!("  test-held-queue: x86_64 only; skipped");
        return Ok(());
    }
    let root = paths::workspace_root();
    let script = root.join("tools/common/test/held_queue.py");
    // For a control, which breaks one thing and looks at the case that sees it.
    let only = std::env::var("FERRIX_TEST_HELD_QUEUE_ONLY").unwrap_or_default();
    let cases = only.split(',').filter(|case| !case.is_empty());
    let status = Command::new("python3")
        .arg(&script)
        .args(cases.flat_map(|case| ["--case", case]))
        .current_dir(&root)
        .status()
        .map_err(|error| Error::new(format!("running {}: {error}", script.display())))?;
    if status.success() && !only.is_empty() {
        return Err(Error::new(format!(
            "test-held-queue: only {only} ran, and held: no result of the row"
        )));
    }
    if status.success() {
        println!("  x86_64: test-held-queue: every case held");
        return Ok(());
    }
    Err(Error::new(format!(
        "test-held-queue: a case failed ({status})"
    )))
}
