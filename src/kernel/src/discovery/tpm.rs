//! Stage 10's TPM node (`docs/microkernel/TPM-SEALED-KEYS.md` §4, `L.device.89`,
//! `L.device.90`): under `personality=user`, one node for a TPM 2.0 the ACPI
//! `TPM2` table names with the Command Response Buffer interface alone, at
//! locality 0's page of its control area ([`DeviceNode::tpm_crb`]); nothing
//! for a machine with no table, a table that does not parse, or another start
//! method. Nothing here starts, reads or writes the TPM: the node is the
//! partition manager's to hold for the description's TPM row, and `devmgr`
//! is never given it (`L.device.91`). A table refused is one line and no node,
//! never a failed finder: the boot goes on without a TPM.

use alloc::vec::Vec;
use core::fmt;

use ferrix_bootinfo::BootView;

use crate::device::DeviceNode;
use crate::discovery::description::{self, Description};
use crate::discovery::finder::{Context, Failed, Finder, OutOfMemory};
use crate::fallible;

/// What the table said, for the boot line.
#[derive(Clone, Copy, Debug)]
enum Read {
    /// No `TPM2` table, or no ACPI tables at all.
    None,
    /// A table this finder does not take: its start method, and why.
    Refused(u32, &'static str),
    /// A CRB TPM, its node made at this control area.
    Crb(u64),
}

/// The TPM's finder.
#[derive(Debug)]
pub struct Tpm {
    /// The machine's description, kept for `find`: its TPM2 table is read
    /// there, against the windows the earlier finders' nodes hold.
    machine: Description,
    /// What came of it.
    read: Read,
    /// Whether adding the node ran out of memory.
    out_of_memory: bool,
    /// The page and the memory-map range of the reserved kind lent to it inside the TCG's
    /// TPM window, when the node needed one (ledger 11901 E4).
    lent: Option<(u64, (u64, u64))>,
}

impl Tpm {
    /// The finder for `view`'s machine: its description, opened once at stage 10.
    pub fn new(view: &BootView<'_>) -> Self {
        Tpm {
            machine: description::of(view),
            read: Read::None,
            out_of_memory: false,
            lent: None,
        }
    }
}

impl Finder for Tpm {
    fn name(&self) -> &'static str {
        "tpm"
    }

    fn find(&mut self, cx: &mut Context<'_>, nodes: &mut Vec<DeviceNode>) -> Result<(), Failed> {
        let Description::Acpi(firmware) = &self.machine else {
            return Ok(());
        };
        let Ok(table) = firmware.acpi().tpm2() else {
            return Ok(());
        };
        // Every window an earlier finder's node holds: the TPM's page may overlap none
        // (ledger 11680 A1), and this finder runs last.
        let taken = nodes.iter().flat_map(|node| {
            (0..)
                .map_while(|index| node.aperture_info(index))
                .map(|info| (info.phys, info.phys.saturating_add(info.len)))
        });
        let page = match table.crb_page(taken) {
            Ok(page) => page,
            Err(why) => {
                self.read = Read::Refused(table.start_method, why.says());
                return Ok(());
            }
        };
        match DeviceNode::tpm_crb(page, cx.reserved) {
            Ok(node) => {
                fallible::try_push(nodes, node).map_err(|_| {
                    self.out_of_memory = true;
                    Failed
                })?;
                self.read = Read::Crb(table.control_area);
                let base = page & !0xFFF;
                self.lent = cx.reserved.tpm_lent(base).map(|range| (base, range));
            }
            Err(why) => self.read = Read::Refused(table.start_method, why),
        }
        Ok(())
    }

    fn failure(&self) -> Option<&dyn fmt::Display> {
        self.out_of_memory
            .then_some(&OutOfMemory as &dyn fmt::Display)
    }

    fn report(&self) {
        match self.read {
            Read::None => {}
            Read::Refused(method, why) => crate::console::println!(
                "  tpm      the TPM2 table's TPM, start method {method}, has no node: {why}"
            ),
            Read::Crb(control_area) => crate::console::println!(
                "  tpm      a CRB TPM, its control area at {control_area:#x}: one node, \
                 locality 0's page, for the partition manager alone"
            ),
        }
        if let Some((page, (start, end))) = self.lent {
            crate::console::println!(
                "  tpm      its page {page:#x} lies in the memory map's range {start:#x}..{end:#x} \
                 of the reserved kind, inside the TCG's TPM window: lent to it alone (ledger 11901)"
            );
        }
    }
}
