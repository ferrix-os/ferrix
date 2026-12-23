//! The PCI host behind the x86 port pair: read by a build with
//! `dma_queues=kernel` alone (`docs/DMA-MEDIATION.md` §11).

use ferrix_bootinfo::BootView;
use ferrix_pci::Address;
use ferrix_pci::ecam::{Layout, Window};

use super::Host;
use crate::arch::ConfigPorts as Ports;
use crate::discovery::description::{self, Description};

/// The host behind the x86 port pair, for a machine whose firmware describes
/// no window: only under `dma_queues=kernel`, whose devices are the only ones
/// it is for (`docs/DMA-MEDIATION.md` §11), only on a virtual machine whose
/// tables all validate and name neither a window nor an IOMMU, and only where
/// the pair is there and a host bridge answers through it.
pub(super) fn port_host(view: &BootView<'_>) -> Option<Host> {
    let Description::Acpi(firmware) = description::of(view) else {
        return None;
    };
    let shown = firmware.acpi().confirmed_no_mcfg_or_iommu() && crate::arch::hypervisor_seen(view);
    if !shown || !Ports::present() {
        return None;
    }
    let bridge = Ports::of(Address::new(0, 0, 0, 0)?)?;
    if bridge.read16(0) == u16::MAX {
        return None;
    }
    Some(Host {
        window: Window::with_layout(Layout::Cam, 0, 0, u8::MAX)?,
        phys: None,
        tree: None,
    })
}
