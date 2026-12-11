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
    /// The table's start method and, for the CRB interface alone, its control
    /// area: if the machine has a table that parses (`ferrix_acpi::tpm2`).
    table: Option<(u32, Option<u64>)>,
    /// What came of it.
    read: Read,
    /// Whether adding the node ran out of memory.
    out_of_memory: bool,
}

impl Tpm {
    /// Read `view`'s machine's `TPM2` table, once, at stage 10.
    pub fn new(view: &BootView<'_>) -> Self {
        let table = match description::of(view) {
            Description::Acpi(firmware) => firmware
                .acpi()
                .tpm2()
                .ok()
                .map(|table| (table.start_method, table.crb_control_area())),
            _ => None,
        };
        Tpm {
            table,
            read: Read::None,
            out_of_memory: false,
        }
    }
}

impl Finder for Tpm {
    fn name(&self) -> &'static str {
        "tpm"
    }

    fn find(&mut self, cx: &mut Context<'_>, nodes: &mut Vec<DeviceNode>) -> Result<(), Failed> {
        let Some((start_method, crb)) = self.table else {
            return Ok(());
        };
        let Some(control_area) = crb else {
            self.read = Read::Refused(start_method, "not the CRB interface alone");
            return Ok(());
        };
        match DeviceNode::tpm_crb(control_area, cx.reserved) {
            Ok(node) => {
                fallible::try_push(nodes, node).map_err(|_| {
                    self.out_of_memory = true;
                    Failed
                })?;
                self.read = Read::Crb(control_area);
            }
            Err(why) => self.read = Read::Refused(start_method, why),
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
    }
}
