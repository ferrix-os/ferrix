//! The RISC-V IOMMU, first stage only: a two-level device directory, the
//! command and fault queues, and the Sv48 tables of the domains built on it.
//!
//! Written against the RISC-V IOMMU Architecture Specification 1.0 and
//! checked against QEMU's `hw/riscv/riscv-iommu.c`, which the boot test runs
//! as `-device riscv-iommu-pci`. What this does, and all it does:
//!
//! * **a two-level device directory**, its root one page of 512 entries and
//!   each leaf one page of device contexts, allocated when the first device
//!   it covers is attached. A device with no context reaches nothing: the
//!   unit reports `DDT_INVALID` and stops its access;
//! * **first-stage translation** for an attached device: Sv48 tables, the
//!   same descriptors the processors walk (`ferrix_paging::riscv64`), a
//!   process-context ID of the domain's own, the second stage bare and no
//!   process directory;
//! * **the command queue**, for `IODIR.INVAL_DDT`, `IOTINVAL.VMA` and
//!   `IOFENCE.C`, polled rather than signalled;
//! * **the fault queue**, enabled so a fault is recorded, and read when the
//!   kernel asks ([`Unit::take_fault`]).
//!
//! # Found where firmware put it
//!
//! A unit built into the platform (`riscv,iommu`) has its registers where
//! its node's `reg` says, and is no PCI function. One that is
//! (`riscv,pci-iommu`) has its registers in its first BAR,
//! which firmware assigned; the device tree names the function but not the
//! address. [`locate`] reads the BAR through the host's configuration
//! window, before PCI enumeration, and turns memory decoding and bus
//! mastering on. Enumeration later sizes the BAR as any other, which puts
//! the same address back; its registers are kept from every driver
//! (`device::Reserved`) as every unit's are.
//!
//! # Every domain maps the MSI doorbell
//!
//! With no MSI page table (`msiptp` off) a device's MSI writes are translated
//! like any other write, so every domain maps the IMSIC file's page the
//! kernel sends MSIs to at its own address, or the device's interrupts stop
//! the moment translation is on, as on an `SMMUv3`.
//!
//! A unit that isolates messages never leaves that page reachable as it
//! is: every context it makes valid names an MSI page table, whose one
//! entry is not valid until [`Unit::route_interrupts`] points it at the
//! device's own interrupt file. Until then a write to the doorbell is a
//! message the unit refuses, never one that reaches the IMSIC file with the
//! identity the device chose.
//!
//! # Coherent with the processors
//!
//! The directory, the queues and the tables are written through the cached
//! direct map, and nothing here cleans them: the RISC-V machines this port
//! runs on make a device's reads coherent with the processors' caches, as
//! `arch::clean_for_device` says. A fence orders the writes before the
//! register write that tells the unit about them.

use alloc::collections::BTreeSet;

use ferrix_bootinfo::PAGE_SIZE;
use ferrix_fdt::{EcamHost, Fdt, RiscvIommuNode, RiscvPciIommu};
use ferrix_paging::coherence::Unpublished;
use ferrix_paging::riscv64::Riscv64;
use ferrix_paging::{MapError, MapFlags};
use ferrix_sync::IrqSpinLock;

use super::gate::{self, Gate};
use super::{Cause, Fault};
use crate::mmio::Mmio;
use crate::{arch, mm, timer, vmap};

/// Bytes of registers: the specification's whole register block.
pub(crate) const WINDOW: u64 = 0x1000;

/// Capabilities.
const CAP: u64 = 0x00;
/// Device directory table pointer.
const DDTP: u64 = 0x10;
/// Command queue base.
const CQB: u64 = 0x18;
/// Command queue head, which the unit moves.
const CQH: u64 = 0x20;
/// Command queue tail, which software moves.
const CQT: u64 = 0x24;
/// Fault queue base.
const FQB: u64 = 0x28;
/// Fault queue head, which software moves.
const FQH: u64 = 0x30;
/// Fault queue tail, which the unit moves.
const FQT: u64 = 0x34;
/// Command queue control and status.
const CQCSR: u64 = 0x48;
/// Fault queue control and status.
const FQCSR: u64 = 0x4C;
/// `pqcsr`: the page-request queue's control and status.
const PQCSR: u64 = 0x50;

/// CAP: Sv48 first-stage tables.
const CAP_SV48: u64 = 1 << 10;
/// CAP: the unit takes flat MSI page tables, and so reads device contexts
/// in the extended, 64-byte format.
const CAP_MSI_FLAT: u64 = 1 << 22;
/// CAP: MSI page table entries may name memory-resident interrupt files.
const CAP_MSI_MRIF: u64 = 1 << 23;
/// CAP: physical address bits, bits 37:32.
const CAP_PAS_SHIFT: u32 = 32;

/// DDTP: the mode, bits 3:0.
const DDTP_MODE: u64 = 0xF;
/// DDTP mode: every device's DMA passes untranslated.
const DDTP_BARE: u64 = 1;
/// DDTP mode: a two-level directory.
const DDTP_TWO_LEVEL: u64 = 3;
/// DDTP: a mode change is still under way.
const DDTP_BUSY: u64 = 1 << 4;

/// A queue's control: on.
const QUEUE_ENABLE: u32 = 1 << 0;
/// A queue's status: the unit could not read or write the queue's memory.
const QUEUE_MEMORY_FAULT: u32 = 1 << 8;
/// The fault queue's status: it was full and a fault was dropped.
const FQCSR_OVERFLOW: u32 = 1 << 9;
/// The command queue's status: a command timed out.
const CQCSR_TIMEOUT: u32 = 1 << 9;
/// The command queue's status: a command the unit does not know.
const CQCSR_ILLEGAL: u32 = 1 << 10;
/// A queue's status: the unit has it on.
const QUEUE_ACTIVE: u32 = 1 << 16;
/// A queue's status: a control change is still under way.
const QUEUE_BUSY: u32 = 1 << 17;

/// Commands the queue holds, as bits: 256 of 16 bytes, one page.
const COMMAND_BITS: u32 = 8;
/// Bytes of one command.
const COMMAND_BYTES: u64 = 16;
/// Faults the queue holds, as bits: 128 of 32 bytes, one page.
const FAULT_BITS: u32 = 7;
/// Bytes of one fault record.
const FAULT_BYTES: u64 = 32;

/// Bytes of a device context in the extended format.
const EXTENDED_CONTEXT: u64 = 64;
/// Bytes of a device context in the base format.
const BASE_CONTEXT: u64 = 32;
/// Entries of a directory's non-leaf table: one page of eight-byte entries.
const ROOT_ENTRIES: u64 = PAGE_SIZE / 8;

/// A non-leaf directory entry: valid.
const DDTE_VALID: u64 = 1;
/// Where a page number sits in a directory entry and a queue base.
const PPN_SHIFT: u32 = 10;
/// A device context's translation control: valid.
const TC_VALID: u64 = 1;
/// A device context's `fsc` mode: Sv48.
const FSC_SV48: u64 = 9 << 60;
/// Where a context's process-context ID sits in its `ta`.
const TA_PSCID_SHIFT: u32 = 12;
/// The largest process-context ID: twenty bits.
const PSCID_MAX: u32 = (1 << 20) - 1;

/// A device context's `msiptp` mode: a flat MSI page table.
const MSIPTP_FLAT: u64 = 1 << 60;
/// Where a device context's `msiptp`, `msi_addr_mask` and
/// `msi_addr_pattern` sit: words 4, 5 and 6 of the extended format.
const CONTEXT_MSIPTP: u64 = 32;
/// `msiptp`'s page number of the table, bits 43:0.
const MSIPTP_PPN: u64 = (1 << 44) - 1;
/// An MSI page table entry: valid.
const MSI_PTE_VALID: u64 = 1;
/// An MSI page table entry's mode, bits 2:1: a memory-resident interrupt
/// file.
#[cfg_attr(
    not(target_arch = "riscv64"),
    expect(
        dead_code,
        reason = "only RV64 routes a function's messages to an interrupt file"
    )
)]
const MSI_PTE_MRIF: u64 = 1 << 1;
/// Where an MRIF entry's file address, in units of 512 bytes, sits.
#[cfg_attr(
    not(target_arch = "riscv64"),
    expect(
        dead_code,
        reason = "only RV64 routes a function's messages to an interrupt file"
    )
)]
const MSI_PTE_MRIF_SHIFT: u32 = 7;
/// An MRIF entry's second word: bit 10 of the notice's identity.
#[cfg_attr(
    not(target_arch = "riscv64"),
    expect(
        dead_code,
        reason = "only RV64 routes a function's messages to an interrupt file"
    )
)]
const MSI_NOTICE_HIGH: u64 = 1 << 60;
/// Fault cause: a message to the doorbell found its MSI page table entry
/// not valid, as a device's does before it is routed.
pub(crate) const MSI_PTE_NOT_VALID: u16 = 262;
/// Bytes a memory-resident interrupt file is aligned to.
#[cfg_attr(
    not(target_arch = "riscv64"),
    expect(
        dead_code,
        reason = "only RV64 routes a function's messages to an interrupt file"
    )
)]
pub(crate) const MRIF_ALIGN: u64 = 512;

/// Command: `IOTINVAL.VMA`, function 0 of opcode 1.
const CMD_IOTINVAL_VMA: u64 = 1;
/// `IOTINVAL`: only the process-context ID in bits 31:12.
const IOTINVAL_PSCV: u64 = 1 << 32;
/// Command: `IOTINVAL.GVMA`, function 1 of opcode 1. With no guest and no
/// address named, every cached second-stage and MSI page table entry.
#[cfg_attr(
    not(target_arch = "riscv64"),
    expect(
        dead_code,
        reason = "only RV64 routes a function's messages to an interrupt file"
    )
)]
const CMD_IOTINVAL_GVMA: u64 = 1 | 1 << 7;
/// Command: `IOFENCE.C`, function 0 of opcode 2.
const CMD_IOFENCE_C: u64 = 2;
/// Command: `IODIR.INVAL_DDT`, function 0 of opcode 3.
const CMD_IODIR_INVAL_DDT: u64 = 3;
/// `IODIR`: only the device ID in bits 63:40.
const IODIR_DV: u64 = 1 << 33;
/// Where a command's device ID, and a fault record's, sits.
const DID_SHIFT: u32 = 40;

/// Fault causes that refuse an access at an address: an access fault on an
/// instruction fetch, a read or a write, then a first-stage page fault on
/// each. Everything else is a context or a structure the unit refused.
const ACCESS_CAUSES: [u16; 6] = [1, 5, 7, 12, 13, 15];
/// Transaction types that write: an untranslated and a translated write.
const WRITE_TYPES: [u8; 2] = [3, 7];
/// Every fault cause the specification names, by its name there
/// ("Fault/Event-Queue", table 14).
const CAUSE_NAMES: [(u16, &str); 31] = [
    (1, "instruction access fault"),
    (4, "read address misaligned"),
    (5, "read access fault"),
    (6, "write address misaligned"),
    (7, "write access fault"),
    (12, "instruction page fault"),
    (13, "read page fault"),
    (15, "write page fault"),
    (20, "instruction guest page fault"),
    (21, "read guest page fault"),
    (23, "write guest page fault"),
    (256, "all inbound transactions disallowed"),
    (257, "DDT entry load access fault"),
    (258, "DDT entry not valid"),
    (259, "DDT entry misconfigured"),
    (260, "transaction type disallowed"),
    (261, "MSI PTE load access fault"),
    (262, "MSI PTE not valid"),
    (263, "MSI PTE misconfigured"),
    (264, "MRIF access fault"),
    (265, "PDT entry load access fault"),
    (266, "PDT entry not valid"),
    (267, "PDT entry misconfigured"),
    (268, "DDT data corruption"),
    (269, "PDT data corruption"),
    (270, "MSI PT data corruption"),
    (271, "MRIF data corruption"),
    (272, "internal datapath error"),
    (273, "MSI write access fault"),
    (274, "first or second stage PT data corruption"),
    (275, "reserved"),
];

/// How long a command or a control change may take.
const PATIENCE_NANOS: u64 = 100_000_000;

/// PCI configuration: the command register.
const PCI_COMMAND: u64 = 0x04;
/// The command register: memory decoding and bus mastering.
const PCI_COMMAND_MEMORY_MASTER: u16 = 1 << 1 | 1 << 2;
/// PCI configuration: class code, subclass and interface, bits 31:8.
const PCI_CLASS: u64 = 0x08;
/// The class and subclass of an IOMMU: a system peripheral, `0x0806`.
const PCI_CLASS_IOMMU: u32 = 0x0806;
/// PCI configuration: the first BAR.
const PCI_BAR0: u64 = 0x10;
/// A memory BAR's type, bits 2:1: 64 bits wide.
const BAR_64: u32 = 0b10 << 1;
/// Bits of an ECAM window one bus takes.
const ECAM_BUS_SHIFT: u32 = 20;
/// Bits one function's configuration space takes.
const ECAM_FUNCTION_SHIFT: u32 = 12;

/// What a device's MSI doorbell is mapped with: written by the device.
const DOORBELL: MapFlags = MapFlags {
    device: true,
    ..MapFlags::DMA
};

/// One RISC-V IOMMU.
#[derive(Debug)]
pub(crate) struct Unit {
    /// Its registers.
    registers: Mmio,
    /// Physical address of the directory's root table.
    directory: u64,
    /// Bytes of one device context: 64 in the extended format, 32 in the
    /// base one.
    context: u64,
    /// Physical address of the command queue.
    commands: u64,
    /// Physical address of the fault queue.
    faults: u64,
    /// The IMSIC page every domain maps, if the machine has one.
    doorbell: Option<u64>,
    /// Whether MSI page tables may name memory-resident interrupt files:
    /// the unit isolates each device's messages ([`Unit::route_interrupts`]).
    mrif: bool,
    /// Physical address of the tables a device whose messages are routed
    /// but that has no domain yet translates through: the doorbell alone,
    /// under process-context ID 0, which no domain is given.
    doorbell_only: u64,
    /// Held across every change to a device context, so an attachment, a
    /// detachment and a routing of messages never interleave.
    configuring: Gate,
    /// Process-context IDs in use, and the command queue's tail, together.
    /// Held only while they change, never across a wait.
    state: IrqSpinLock<State, arch::Irq>,
    /// Held across a command and its wait, and across a directory leaf's
    /// allocation, so two cannot interleave. A gate, not a lock: the wait is
    /// made with interrupts on.
    commanding: Gate,
}

/// What a unit hands out and where its command queue stands.
#[derive(Debug, Default)]
struct State {
    /// Process-context IDs in use.
    pscids: BTreeSet<u32>,
    /// The next command slot.
    tail: u32,
}

/// A domain on one unit: the device its context is for, its process-context
/// ID, and the root of its Sv48 tables.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Attached {
    /// The device ID.
    device: u32,
    /// The process-context ID.
    pscid: u32,
    /// Physical address of the root table.
    root: u64,
}

impl Attached {
    /// The device ID the unit sees the function as.
    pub(crate) fn stream(&self) -> u32 {
        self.device
    }
}

/// Where firmware put the registers of the unit the tree names `unit`, its
/// configuration space read through `tree`'s windows for its host, with
/// memory decoding and bus mastering turned on.
///
/// # Errors
///
/// Why the unit cannot be reached: a CAM host, a function that is not an
/// IOMMU, a BAR firmware left unassigned or outside the host's windows.
pub(crate) fn locate(tree: &Fdt<'_>, unit: &RiscvPciIommu) -> Result<u64, &'static str> {
    let host = &unit.host;
    if host.cam {
        return Err("its host's configuration space is CAM, not ECAM");
    }
    if unit.bus < host.start_bus || unit.bus > host.end_bus {
        return Err("its bus is outside its host's window");
    }
    let offset = u64::from(unit.bus - host.start_bus) << ECAM_BUS_SHIFT
        | u64::from(unit.device) << (ECAM_FUNCTION_SHIFT + 3)
        | u64::from(unit.function) << ECAM_FUNCTION_SHIFT;
    let base = vmap::map_device(host.window.address + offset, PAGE_SIZE)
        .map_err(|_| "its configuration space could not be mapped")?;
    let space = Mmio::at(base);
    let found = bar(space).and_then(|address| {
        on_bus(tree, host, address)
            .ok_or("its registers are outside every window of its host")
            .inspect(|_| {
                let command = space.read16(PCI_COMMAND);
                space.write16(PCI_COMMAND, command | PCI_COMMAND_MEMORY_MASTER);
            })
    });
    let _ = vmap::unmap_device(base);
    found
}

/// Why a unit the tree describes as a platform device is left alone, if its
/// description is wrong: registers that are not a page of their own, or
/// inputs that are not named by one cell, the device ID `iommu-map` gives;
/// or if it is [`incoherent`].
pub(crate) fn platform_refusal(unit: &RiscvIommuNode) -> Option<&'static str> {
    let region = unit.region;
    if region.address == 0 || !region.address.is_multiple_of(WINDOW) || region.size < WINDOW {
        Some("its node gives it no page of registers")
    } else if unit.iommu_cells != Some(1) {
        Some("its node does not name an input by one cell")
    } else {
        incoherent(unit.coherent)
    }
}

/// Why a unit the tree does not call coherent is left alone: nothing here
/// cleans the tables it reads out of the processors' caches.
pub(crate) fn incoherent(coherent: bool) -> Option<&'static str> {
    (!coherent).then_some("its reads are not coherent with the processors")
}

/// The bus address in the first BAR of the IOMMU function whose
/// configuration space is `space`.
fn bar(space: Mmio) -> Result<u64, &'static str> {
    if space.read32(PCI_CLASS) >> 16 != PCI_CLASS_IOMMU {
        return Err("the function its node names is not an IOMMU");
    }
    let low = space.read32(PCI_BAR0);
    let high = if low & 0b110 == BAR_64 {
        space.read32(PCI_BAR0 + 4)
    } else {
        0
    };
    let address = u64::from(low & !0xF) | u64::from(high) << 32;
    if low & 1 != 0 || address == 0 {
        return Err("firmware assigned its registers no memory address");
    }
    Ok(address)
}

/// Where the processor reaches bus address `address` through `host`'s
/// windows.
fn on_bus(tree: &Fdt<'_>, host: &EcamHost, address: u64) -> Option<u64> {
    tree.ecam_hosts_with_windows()
        .find(|found| found.host == *host)?
        .windows
        .find_map(|window| window.translate(address, WINDOW))
}

impl Unit {
    /// Map the unit whose registers are at `phys`, require it to be able to
    /// do what this driver asks, and point it at an empty directory: from
    /// then on a device with no domain reaches nothing.
    ///
    /// # Errors
    ///
    /// Why the unit is left alone.
    pub(crate) fn open(phys: u64, doorbell: Option<u64>) -> Result<Unit, &'static str> {
        let base =
            vmap::map_device(phys, WINDOW).map_err(|_| "its registers could not be mapped")?;
        let registers = Mmio::at(base);
        let refuse = |why: &'static str| -> Result<Unit, &'static str> {
            let _ = vmap::unmap_device(base);
            Err(why)
        };
        let cap = read64(registers, CAP);
        if cap & CAP_SV48 == 0 {
            return refuse("it has no Sv48 first stage");
        }
        if (cap >> CAP_PAS_SHIFT) & 0x3F < u64::from(super::TRANSLATED_BITS) {
            return refuse("it addresses less physical memory than a domain can pin");
        }
        if read64(registers, DDTP) & DDTP_MODE > DDTP_BARE {
            return refuse("firmware left it translating");
        }
        // A queue left on would be moved while the unit writes to it.
        if [CQCSR, FQCSR, PQCSR]
            .iter()
            .any(|&queue| registers.read32(queue) & (QUEUE_ENABLE | QUEUE_ACTIVE) != 0)
        {
            return refuse("firmware left one of its queues on");
        }
        let Some(directory) = frames() else {
            return refuse("no frame for its directory");
        };
        let Some(commands) = frames() else {
            return refuse("no frame for its command queue");
        };
        let Some(faults) = frames() else {
            return refuse("no frame for its fault queue");
        };
        let Some(doorbell_only) = frames() else {
            return refuse("no frame for the doorbell's own tables");
        };
        let unit = Unit {
            registers,
            directory,
            context: if cap & CAP_MSI_FLAT != 0 {
                EXTENDED_CONTEXT
            } else {
                BASE_CONTEXT
            },
            commands,
            faults,
            doorbell,
            mrif: cap & (CAP_MSI_FLAT | CAP_MSI_MRIF) == CAP_MSI_FLAT | CAP_MSI_MRIF,
            doorbell_only,
            configuring: Gate::new(),
            state: IrqSpinLock::new(State::default()),
            commanding: Gate::new(),
        };
        if let Some(doorbell) = doorbell
            && unit
                .map_root(doorbell_only, doorbell, doorbell, DOORBELL)
                .is_err()
        {
            return Err("the doorbell's own tables could not be written");
        }
        unit.program()?;
        Ok(unit)
    }

    /// Turn the queues on and point the unit at its directory.
    fn program(&self) -> Result<(), &'static str> {
        write64(
            self.registers,
            CQB,
            self.commands >> 12 << PPN_SHIFT | u64::from(COMMAND_BITS - 1),
        );
        self.registers.write32(CQT, 0);
        self.registers.write32(CQCSR, QUEUE_ENABLE);
        self.wait(
            || self.registers.read32(CQCSR) & (QUEUE_ACTIVE | QUEUE_BUSY) == QUEUE_ACTIVE,
            "it never started its command queue",
        )?;
        write64(
            self.registers,
            FQB,
            self.faults >> 12 << PPN_SHIFT | u64::from(FAULT_BITS - 1),
        );
        self.registers.write32(FQH, 0);
        self.registers.write32(FQCSR, QUEUE_ENABLE);
        self.wait(
            || self.registers.read32(FQCSR) & (QUEUE_ACTIVE | QUEUE_BUSY) == QUEUE_ACTIVE,
            "it never started its fault queue",
        )?;
        arch::dma_barrier();
        write64(
            self.registers,
            DDTP,
            self.directory >> 12 << PPN_SHIFT | DDTP_TWO_LEVEL,
        );
        self.wait(
            || read64(self.registers, DDTP) & DDTP_BUSY == 0,
            "it never took its directory",
        )?;
        if read64(self.registers, DDTP) & DDTP_MODE != DDTP_TWO_LEVEL {
            return Err("it would not take a two-level directory");
        }
        // Whatever it cached in bare mode is forgotten.
        self.command([CMD_IODIR_INVAL_DDT, 0])
    }

    /// The next fault in the queue, consumed, or `None` when the queue holds
    /// none.
    ///
    /// An access fault or a page fault is a refused access at the address the
    /// record gives, [`Cause::Access`]; any other cause is
    /// [`Cause::RiscV`], which names the device but no access. An overflow
    /// comes back first, as [`Cause::RiscVLost`], and is acknowledged in the same
    /// step.
    pub(crate) fn take_fault(&self) -> Option<Fault> {
        let status = self.registers.read32(FQCSR);
        if status & (FQCSR_OVERFLOW | QUEUE_MEMORY_FAULT) != 0 {
            // Write one to clear, the queue left on.
            self.registers.write32(
                FQCSR,
                QUEUE_ENABLE | (status & (FQCSR_OVERFLOW | QUEUE_MEMORY_FAULT)),
            );
            return Some(Fault {
                stream: 0,
                page: 0,
                write: false,
                cause: Cause::RiscVLost,
            });
        }
        let mask = (1_u32 << FAULT_BITS) - 1;
        let head = self.registers.read32(FQH) & mask;
        if head == self.registers.read32(FQT) & mask {
            return None;
        }
        let at = self.faults + u64::from(head) * FAULT_BYTES;
        let header = read_entry(at);
        let address = read_entry(at + 16);
        self.registers.write32(FQH, (head + 1) & mask);
        let cause = (header & 0xFFF) as u16;
        let kind = ((header >> 34) & 0x3F) as u8;
        Some(Fault {
            stream: (header >> DID_SHIFT) as u32,
            page: address & !0xFFF,
            write: WRITE_TYPES.contains(&kind),
            cause: if ACCESS_CAUSES.contains(&cause) {
                Cause::Access
            } else {
                Cause::RiscV(cause)
            },
        })
    }

    /// Where `device`'s context is, if its leaf of the directory exists.
    fn context_of(&self, device: u32) -> Option<u64> {
        let (upper, lower) = self.split(device)?;
        let entry = read_entry(self.directory + upper * 8);
        (entry & DDTE_VALID != 0).then(|| (entry >> PPN_SHIFT << 12) + lower * self.context)
    }

    /// `device`'s index into the root table and into its leaf, if the
    /// directory reaches it.
    fn split(&self, device: u32) -> Option<(u64, u64)> {
        let per_leaf = PAGE_SIZE / self.context;
        let upper = u64::from(device) / per_leaf;
        (upper < ROOT_ENTRIES).then_some((upper, u64::from(device) % per_leaf))
    }

    /// Whether `device`'s context translates: an attachment holds it.
    #[cfg_attr(
        not(target_arch = "riscv64"),
        expect(
            dead_code,
            reason = "only RV64 routes a function's messages to an interrupt file"
        )
    )]
    pub(crate) fn holds(&self, device: u32) -> bool {
        self.context_of(device)
            .is_some_and(|context| self.attached_at(context))
    }

    /// Whether the context at `context` is a domain's: valid, and through
    /// tables other than the doorbell's own.
    fn attached_at(&self, context: u64) -> bool {
        read_entry(context) & TC_VALID != 0
            && read_entry(context + 24) != FSC_SV48 | self.doorbell_only >> 12
    }

    /// Whether the context at `context` routes its device's messages: its
    /// MSI page table's entry is valid.
    fn routed(&self, context: u64) -> bool {
        self.msi_table(context)
            .is_some_and(|table| read_entry(table) & MSI_PTE_VALID != 0)
    }

    /// The MSI page table the context at `context` names, if it names one:
    /// only an extended context has the words.
    fn msi_table(&self, context: u64) -> Option<u64> {
        if self.context != EXTENDED_CONTEXT {
            return None;
        }
        let msiptp = read_entry(context + CONTEXT_MSIPTP);
        (msiptp != 0).then_some((msiptp & MSIPTP_PPN) << 12)
    }

    /// Name `table` as the context at `context`'s MSI page table, matched
    /// by the doorbell's page alone. The context must not be valid yet, or
    /// name a table already.
    fn name_msi_table(context: u64, table: u64, doorbell: u64) {
        // Mask 0: the doorbell's page alone is a message.
        write_entry(context + CONTEXT_MSIPTP + 8, 0);
        write_entry(context + CONTEXT_MSIPTP + 16, doorbell >> 12);
        write_entry(context + CONTEXT_MSIPTP, MSIPTP_FLAT | table >> 12);
    }

    /// For a check: take the MSI page table out of `device`'s context, as a
    /// unit that names none leaves it, and answer the word to put back with
    /// [`Unit::rename_for_check`]. The unit is not told: the check makes the
    /// device send nothing meanwhile, and reads only the context.
    ///
    /// # Errors
    ///
    /// A device with no extended context, or a unit busy past its patience.
    pub(crate) fn unname_for_check(&self, device: u32) -> Result<u64, &'static str> {
        let _configuring = self.configuring.enter()?;
        let context = self
            .context_of(device)
            .filter(|_| self.context == EXTENDED_CONTEXT)
            .ok_or("the device has no extended context")?;
        let word = read_entry(context + CONTEXT_MSIPTP);
        write_entry(context + CONTEXT_MSIPTP, 0);
        Ok(word)
    }

    /// Put back the word [`Unit::unname_for_check`] took from `device`'s
    /// context.
    ///
    /// # Errors
    ///
    /// A unit busy past its patience, or a device with no context.
    pub(crate) fn rename_for_check(&self, device: u32, word: u64) -> Result<(), &'static str> {
        let _configuring = self.configuring.enter()?;
        let context = self.context_of(device).ok_or("the device has no context")?;
        write_entry(context + CONTEXT_MSIPTP, word);
        Ok(())
    }

    /// Whether `device`'s messages can reach only its own interrupt file: its
    /// context is not valid, so it reaches nothing, or names an MSI page
    /// table, so a write to the doorbell is routed to its file or refused.
    pub(crate) fn confines_messages(&self, device: u32) -> bool {
        self.context_of(device).is_none_or(|context| {
            read_entry(context) & TC_VALID == 0 || self.msi_table(context).is_some()
        })
    }

    /// Whether the unit isolates each device's messages: it takes MSI page
    /// tables that name memory-resident interrupt files, and the machine
    /// has an interrupt file for their notices.
    pub(crate) fn isolates_interrupts(&self) -> bool {
        self.mrif && self.doorbell.is_some()
    }

    /// Send `device`'s messages to the memory-resident interrupt file at
    /// `file` rather than to the interrupt file they are written to: an MSI
    /// page table of one entry, matched by the doorbell page alone, whose
    /// notice is interrupt identity `notice` in the IMSIC file at
    /// `notice_page`. A device with no domain yet gets the doorbell's own
    /// tables, so its messages arrive and nothing else does.
    ///
    /// Its messages can then set only its own file's pending bits, and
    /// raise only its own notice: the device's interrupts are isolated.
    ///
    /// # Errors
    ///
    /// A unit that does not isolate messages, a device the directory does
    /// not reach, no frame for the table, or a unit that never finished.
    #[cfg_attr(
        not(target_arch = "riscv64"),
        expect(
            dead_code,
            reason = "only RV64 routes a function's messages to an interrupt file"
        )
    )]
    pub(crate) fn route_interrupts(
        &self,
        device: u32,
        file: u64,
        notice_page: u64,
        notice: u32,
    ) -> Result<(), &'static str> {
        let Some(doorbell) = self.doorbell.filter(|_| self.mrif) else {
            return Err("the unit does not isolate messages");
        };
        if !file.is_multiple_of(MRIF_ALIGN) || notice >= 1 << 11 {
            return Err("an interrupt file or a notice the unit cannot name");
        }
        let _configuring = self.configuring.enter()?;
        let context = self.leaf_for(device)?;
        if self.routed(context) {
            return Err("the device's messages are already routed");
        }
        // A domain's context names its table already, its entry not valid.
        let named = self.msi_table(context);
        let table = match named {
            Some(table) => table,
            None => frames().ok_or("no frame for an MSI page table")?,
        };
        // The notice before the valid bit: a unit reading the entry while
        // it changes finds it not valid, or whole.
        write_entry(
            table + 8,
            u64::from(notice & 0x3FF)
                | notice_page >> 12 << PPN_SHIFT
                | if notice & 0x400 != 0 {
                    MSI_NOTICE_HIGH
                } else {
                    0
                },
        );
        arch::dma_barrier();
        write_entry(
            table,
            MSI_PTE_VALID | MSI_PTE_MRIF | (file / MRIF_ALIGN) << MSI_PTE_MRIF_SHIFT,
        );
        if read_entry(context) & TC_VALID == 0 {
            write_entry(context + 8, 0);
            write_entry(context + 16, 0);
            write_entry(context + 24, FSC_SV48 | self.doorbell_only >> 12);
        }
        if named.is_none() {
            Self::name_msi_table(context, table, doorbell);
        }
        arch::dma_barrier();
        write_entry(context, TC_VALID);
        self.command([
            CMD_IODIR_INVAL_DDT | IODIR_DV | u64::from(device) << DID_SHIFT,
            0,
        ])?;
        // The specification lets a unit cache an entry that was not valid.
        self.command([CMD_IOTINVAL_GVMA, 0])
    }

    /// Give `device` a domain of its own: an empty Sv48 tree with the MSI
    /// doorbell mapped, which its context points at.
    ///
    /// # Errors
    ///
    /// Why not: a device the directory does not reach, one already attached,
    /// no process-context ID or no frame left, or a unit that never finished
    /// a command.
    pub(crate) fn attach(&self, device: u32) -> Result<Attached, &'static str> {
        let _configuring = self.configuring.enter()?;
        let context = self.leaf_for(device)?;
        if self.attached_at(context) {
            return Err("the device already has a domain");
        }
        let root = frames().ok_or("no frame for a domain's tables")?;
        let pscid = {
            let mut state = self.state.lock();
            let pscid = (1..=PSCID_MAX).find(|candidate| !state.pscids.contains(candidate));
            // No memory to record it is no ID to give.
            pscid.filter(|&pscid| {
                crate::fallible::reserve().is_ok_and(|held| {
                    crate::fallible::insert_into_set_held(&held, &mut state.pscids, pscid)
                })
            })
        };
        let Some(pscid) = pscid else {
            mm::deallocate_frames(root / PAGE_SIZE, 0);
            return Err("the unit has no process-context ID left");
        };
        let attached = Attached {
            device,
            pscid,
            root,
        };
        if let Some(doorbell) = self.doorbell
            && self.map(&attached, doorbell, doorbell, DOORBELL).is_err()
        {
            self.release(attached);
            return Err("the MSI doorbell could not be mapped");
        }
        // On a unit that isolates messages the context names an MSI page
        // table before it is valid, its entry not valid until the device is
        // routed: the doorbell is mapped, but no write to it is a message
        // the unit lets through as it was written.
        let unnamed = self.isolates_interrupts() && self.msi_table(context).is_none();
        if unnamed {
            let (Some(doorbell), Some(table)) = (self.doorbell, frames()) else {
                self.unmap_doorbell(&attached);
                self.release(attached);
                return Err("no frame for an MSI page table");
            };
            Self::name_msi_table(context, table, doorbell);
        }
        // The walk before the valid bit, so the unit never reads a valid
        // context with a stale table. Words: `tc`, `iohgatp`, `ta`, `fsc`;
        // a routing of the device's messages, in the words after them, is
        // kept. A context the doorbell's tables held is rewritten while
        // valid, `ta` before `fsc`: a walk between the two finds the doorbell
        // alone through either root, which is all both map yet.
        write_entry(context + 8, 0);
        write_entry(context + 16, u64::from(pscid) << TA_PSCID_SHIFT);
        write_entry(context + 24, FSC_SV48 | root >> 12);
        arch::dma_barrier();
        write_entry(context, TC_VALID);
        self.command([
            CMD_IODIR_INVAL_DDT | IODIR_DV | u64::from(device) << DID_SHIFT,
            0,
        ])?;
        Ok(attached)
    }

    /// The context of `device`, its leaf of the directory allocated if this
    /// is the first device it covers.
    fn leaf_for(&self, device: u32) -> Result<u64, &'static str> {
        let (upper, _) = self
            .split(device)
            .ok_or("the device is past the directory this driver keeps")?;
        let _entered = self.commanding.enter()?;
        if let Some(context) = self.context_of(device) {
            return Ok(context);
        }
        let leaf = frames().ok_or("no frame for a leaf of the directory")?;
        arch::dma_barrier();
        write_entry(
            self.directory + upper * 8,
            leaf >> 12 << PPN_SHIFT | DDTE_VALID,
        );
        self.context_of(device)
            .ok_or("the directory did not take its leaf")
    }

    /// Put `attached`'s device back to reaching nothing, make the unit forget
    /// it, and give back its tables. Every page but the doorbell must have
    /// been unmapped.
    ///
    /// # Errors
    ///
    /// A unit that never finished; the tables are then kept.
    pub(crate) fn detach(&self, attached: Attached) -> Result<(), &'static str> {
        let _configuring = self.configuring.enter()?;
        let context = self
            .context_of(attached.device)
            .ok_or("the device has no context")?;
        if !self.routed(context) {
            write_entry(context, 0);
            write_entry(context + 16, 0);
            write_entry(context + 24, 0);
        } else {
            // Its messages stay routed: back to the doorbell's own tables.
            write_entry(context + 16, 0);
            write_entry(context + 24, FSC_SV48 | self.doorbell_only >> 12);
        }
        arch::dma_barrier();
        self.command([
            CMD_IODIR_INVAL_DDT | IODIR_DV | u64::from(attached.device) << DID_SHIFT,
            0,
        ])?;
        self.forget(&attached)?;
        // The device reaches nothing and the unit has forgotten its
        // translations: nothing walks these tables any more.
        self.unmap_doorbell(&attached);
        self.release(attached);
        Ok(())
    }

    /// Take the doorbell out of `attached`'s tables and give back the tables
    /// that held it. Only once nothing walks them: no valid context names
    /// them, or the unit has forgotten them.
    fn unmap_doorbell(&self, attached: &Attached) {
        if let Some(doorbell) = self.doorbell {
            let mut tables = mm::UnlinkedTables::of(mm::TableOwner::Device);
            let _ = self.unmap(attached, doorbell, &mut tables);
            tables.release();
        }
    }

    /// Give back `attached`'s process-context ID and root table.
    fn release(&self, attached: Attached) {
        let _ = self.state.lock().pscids.remove(&attached.pscid);
        mm::deallocate_frames(attached.root / PAGE_SIZE, 0);
    }

    /// Map the page at `phys` at I/O address `iova` in `attached`'s tables.
    /// Every leaf is a user page: a device's access with no process ID is
    /// made at user privilege.
    ///
    /// # Errors
    ///
    /// What the tables refused.
    pub(crate) fn map(
        &self,
        attached: &Attached,
        iova: u64,
        phys: u64,
        flags: MapFlags,
    ) -> Result<(), MapError> {
        self.map_root(attached.root, iova, phys, flags)
    }

    /// [`Unit::map`] into the tables at `root`.
    fn map_root(&self, root: u64, iova: u64, phys: u64, flags: MapFlags) -> Result<(), MapError> {
        let flags = MapFlags {
            user: true,
            ..flags
        };
        mm::map_io::<Riscv64>(root, iova, phys, flags, &mut Unpublished::new(true))
    }

    /// Take the page at `iova` out of `attached`'s tables, holding every table
    /// that empties in `tables`. The unit may still reach the page, and walk
    /// the tables, until [`Unit::flush`] returns.
    ///
    /// # Errors
    ///
    /// What the tables refused.
    pub(crate) fn unmap(
        &self,
        attached: &Attached,
        iova: u64,
        tables: &mut mm::UnlinkedTables,
    ) -> Result<(), MapError> {
        mm::unmap_io::<Riscv64>(attached.root, iova, tables, &mut Unpublished::new(true))
    }

    /// Where `attached`'s tables send an access to `iova`.
    pub(crate) fn resolve(&self, attached: &Attached, iova: u64) -> Option<u64> {
        mm::translate_io::<Riscv64>(attached.root, iova)
    }

    /// Make the unit forget what it cached of `attached`'s tables. After a map
    /// too: the specification lets a unit cache an entry that was not valid.
    ///
    /// # Errors
    ///
    /// A unit that never finished.
    pub(crate) fn flush(&self, attached: &Attached) -> Result<(), &'static str> {
        self.forget(attached)
    }

    /// `IOTINVAL.VMA` for `attached`'s process-context ID, every address.
    fn forget(&self, attached: &Attached) -> Result<(), &'static str> {
        arch::dma_barrier();
        self.command([
            CMD_IOTINVAL_VMA | IOTINVAL_PSCV | u64::from(attached.pscid) << TA_PSCID_SHIFT,
            0,
        ])
    }

    /// Queue `command`, then an `IOFENCE.C`, and wait until the unit has
    /// consumed both.
    fn command(&self, command: [u64; 2]) -> Result<(), &'static str> {
        let _entered = self.commanding.enter()?;
        let mask = (1_u32 << COMMAND_BITS) - 1;
        let tail = {
            let mut state = self.state.lock();
            for words in [command, [CMD_IOFENCE_C, 0]] {
                let at = self.commands + u64::from(state.tail) * COMMAND_BYTES;
                write_entry(at, words[0]);
                write_entry(at + 8, words[1]);
                state.tail = (state.tail + 1) & mask;
            }
            state.tail
        };
        arch::dma_barrier();
        self.registers.write32(CQT, tail);
        let stopped = CQCSR_ILLEGAL | CQCSR_TIMEOUT | QUEUE_MEMORY_FAULT;
        self.wait(
            || {
                self.registers.read32(CQH) & mask == tail
                    || self.registers.read32(CQCSR) & stopped != 0
            },
            "it never finished a command",
        )?;
        if self.registers.read32(CQCSR) & stopped != 0 {
            return Err("it refused a command");
        }
        Ok(())
    }

    /// Wait for `ready`, up to [`PATIENCE_NANOS`], with interrupts on
    /// wherever the caller may block: see `gate`.
    fn wait(&self, ready: impl Fn() -> bool, why: &'static str) -> Result<(), &'static str> {
        let deadline = timer::now_nanos().saturating_add(PATIENCE_NANOS);
        if gate::poll(ready, deadline) {
            Ok(())
        } else {
            Err(why)
        }
    }
}

/// The specification's name for fault cause `cause`, or `"reserved"`.
pub(crate) fn cause_name(cause: u16) -> &'static str {
    CAUSE_NAMES
        .iter()
        .find(|&&(number, _)| number == cause)
        .map_or("reserved", |&(_, name)| name)
}

/// One zeroed frame, by physical address.
fn frames() -> Option<u64> {
    let frame = mm::allocate_frames(0)?;
    mm::zero_frame(frame);
    Some(frame * PAGE_SIZE)
}

/// Read the eight bytes at physical address `at`.
fn read_entry(at: u64) -> u64 {
    // SAFETY: (DMA) `at` is a whole, aligned eight bytes inside a directory
    // table or queue this unit took from the frame allocator for itself and
    // never gave back; the direct map covers every frame of RAM. The unit
    // reads and writes them too, which is why the access is volatile.
    unsafe { core::ptr::read_volatile(mm::direct_map(at) as *const u64) }
}

/// Write the eight bytes at physical address `at`.
fn write_entry(at: u64, value: u64) {
    // SAFETY: (DMA) as `read_entry`: a whole, aligned eight bytes in memory only
    // this unit's code writes.
    unsafe { core::ptr::write_volatile(mm::direct_map(at) as *mut u64, value) };
}

/// Read a 64-bit register as two 32-bit halves, low first.
fn read64(registers: Mmio, at: u64) -> u64 {
    u64::from(registers.read32(at)) | u64::from(registers.read32(at + 4)) << 32
}

/// Write a 64-bit register as two 32-bit halves, high first: the low half
/// holds `DDTP`'s mode, and the unit acts on a mode written with the address
/// it is for.
fn write64(registers: Mmio, at: u64, value: u64) {
    registers.write32(at + 4, (value >> 32) as u32);
    registers.write32(at, value as u32);
}
