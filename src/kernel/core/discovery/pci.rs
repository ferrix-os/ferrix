//! Stage 10: finding PCI functions.
//!
//! The kernel enumerates buses and does not drive devices
//! (`docs/ARCHITECTURE.md` §7). This is the enumeration: where firmware said
//! configuration space is, a [`ConfigSpace`] over it, and the walk `src/lib/platform/pci`
//! already proves on the host, run over real devices.
//!
//! # Where configuration space is
//!
//! On a machine with ACPI tables — x86-64, and AArch64 under EDK2 — the MCFG
//! says, and it is authoritative even if a device tree came too. Otherwise the
//! device tree's `pci-host-ecam-generic` nodes say, and its
//! `pci-host-cam-generic` ones, which crosvm writes: the same idea with 256
//! bytes a function and 64 KiB a bus. The two disagree about
//! what their address means — bus zero's for the MCFG, the first bus's for a
//! device tree — and both parsers hand over the first bus's, so nothing here
//! has to remember which it read.
//!
//! Two descriptions of the same buses would enumerate every function on them
//! twice — two device nodes, two drivers, one device — so a host whose segment
//! and buses overlap one already accepted is refused. A device tree host that
//! does not say which segment it is gets the lowest one no other host names,
//! as Linux does, rather than every such host sharing segment zero.
//!
//! # A bus at a time
//!
//! An ECAM window is a megabyte per bus, and a machine describes 256 buses
//! whether or not it has more than one. Mapping all of it would take 256 MiB
//! of the kernel's address space — more than half of what a 32-bit kernel's
//! arena has — and half a megabyte of page tables, to reach a handful of
//! functions on bus zero. So [`Space`] maps a bus's megabyte the first time
//! the walk reads from it, and gives every window back when it is dropped.
//!
//! # Lines, where there are no messages
//!
//! A device tree that describes neither a GICv3 ITS nor a `GICv2m` frame gives
//! its devices no way to signal a message, which is crosvm's machine. There a
//! function's `INTx` pin is followed through its host's `interrupt-map` to the
//! GIC line it drives, and that line becomes the function's one vector
//! (`DeviceNode::pci`). Only functions on a host's root bus are followed,
//! because one behind a bridge has its pin swizzled on the way, which crosvm
//! never needs; and a line two functions share is given to the first, since
//! a vector belongs to one driver.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec::Vec;
use core::cell::RefCell;
use core::fmt;
use ferrix_kernel_interfaces::PciHostPolicy;
use ferrix_kernel_pci_hosts::FirmwareOrder;

use ferrix_bootinfo::BootView;
use ferrix_fdt::{EcamHost, Fdt, GicInterrupt};
use ferrix_pci::acs;
use ferrix_pci::bar::{self, Region};
use ferrix_pci::capability::{
    self as pci_capability, Capabilities, Capability, ExtendedCapabilities, ID_MSI, ID_MSIX, MsiX,
};
use ferrix_pci::ecam::{Layout, Window};
use ferrix_pci::header::{
    BusNumbers, CLASS_BRIDGE, COMMAND, COMMAND_MEMORY_SPACE, Endpoint, HeaderKind,
    SUBCLASS_HOST_BRIDGE,
};
use ferrix_pci::msi::Msi;
use ferrix_pci::msix as pci_msix;
use ferrix_pci::topology::Bridge;
use ferrix_pci::virtio::{SharedMemory, TYPE_ENTROPY, TYPE_GPU, Transport};
use ferrix_pci::walk::{Function, Walk};
use ferrix_pci::window;
use ferrix_pci::{Address, ConfigSpace, PciError};

mod held_off_check;
mod platform;
#[cfg(ferrix_dma_queues = "kernel")]
mod ports;
#[cfg(not(ferrix_personality = "user"))]
mod virtio;

#[cfg(ferrix_dma_queues = "kernel")]
use ports::port_host;

use crate::config_space::{self, Registers};
use crate::device::{self, ConfigFound, DeviceNode, Reserved, Seen};
use crate::discovery::description::{self, Description};
use crate::discovery::fdt;
use crate::discovery::finder::{Context, Failed, Finder};
use crate::vmap;

/// Which description a host came from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Source {
    /// The ACPI MCFG table.
    Mcfg,
    /// A `pci-host-ecam-generic` or `pci-host-cam-generic` device tree node.
    DeviceTree,
    /// Nothing: the x86 port pair, on a virtual machine whose tables are
    /// shown to describe no window and no IOMMU ([`port_host`]).
    Ports,
}

impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Source::Mcfg => "MCFG",
            Source::DeviceTree => "device-tree",
            Source::Ports => "port-pair",
        })
    }
}

/// A configuration window firmware described.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Host {
    /// The functions it reaches.
    pub(crate) window: Window,
    /// The physical address of its first bus, or `None` for the host behind
    /// the port pair, which has none.
    pub(crate) phys: Option<u64>,
    /// The device tree's node for it, which says where its `INTx` pins go.
    /// `None` for an MCFG allocation.
    pub(crate) tree: Option<EcamHost>,
}

/// One description of a host, before it is given a segment and checked
/// against the others.
struct Described {
    /// The segment, if the description names one.
    segment: Option<u16>,
    /// The first bus.
    start_bus: u8,
    /// The last bus.
    end_bus: u8,
    /// The physical address of the first bus.
    phys: u64,
    /// How functions are laid out in the window.
    layout: Layout,
    /// The device tree's node, if that is where it came from.
    tree: Option<EcamHost>,
}

/// Every ECAM host `machine` describes, and how many descriptions could not
/// be used.
fn hosts(machine: Description) -> (Vec<Host>, usize, Source) {
    let mut refused = 0;
    let mut described = Vec::new();

    let source = if let Description::Acpi(firmware) = machine {
        if let Ok(mcfg) = firmware.acpi().mcfg() {
            for allocation in mcfg.entries() {
                match allocation.window_base() {
                    // FATAL-ALLOC: boot only: PCI enumeration runs once, at stage 10, before any program runs.
                    Some(phys) => described.push(Described {
                        segment: Some(allocation.segment),
                        start_bus: allocation.start_bus,
                        end_bus: allocation.end_bus,
                        phys,
                        layout: Layout::Ecam,
                        tree: None,
                    }),
                    None => refused += 1,
                }
            }
        }
        Source::Mcfg
    } else {
        if let Description::Tree(tree) = machine {
            for host in tree.ecam_hosts() {
                // FATAL-ALLOC: boot only: PCI enumeration runs once, at stage 10, before any program runs.
                described.push(Described {
                    segment: host.segment,
                    start_bus: host.start_bus,
                    end_bus: host.end_bus,
                    phys: host.window.address,
                    layout: if host.cam { Layout::Cam } else { Layout::Ecam },
                    tree: Some(host),
                });
            }
        }
        Source::DeviceTree
    };

    // FATAL-ALLOC: boot only: PCI enumeration runs once, at stage 10, before any program runs.
    let named: BTreeSet<u16> = described.iter().filter_map(|host| host.segment).collect();
    let mut hosts: Vec<Host> = Vec::new();
    for host in described {
        let Some(window) = FirmwareOrder::admit(
            host.segment,
            |segment| named.contains(&segment),
            hosts.iter().map(|h| (h.window.segment(), h.window.buses())),
            |segment| {
                let window =
                    Window::with_layout(host.layout, segment, host.start_bus, host.end_bus)?;
                Some((window, window.buses()))
            },
        ) else {
            refused += 1;
            continue;
        };
        // FATAL-ALLOC: boot only: PCI enumeration runs once, at stage 10, before any program runs.
        hosts.push(Host {
            window,
            phys: Some(host.phys),
            tree: host.tree,
        });
    }
    (hosts, refused, source)
}

/// No machine is reached by ports in this build.
#[cfg(not(ferrix_dma_queues = "kernel"))]
const fn port_host(_view: &BootView<'_>) -> Option<Host> {
    None
}

/// Where `INTx` lines go on a machine whose device tree describes no MSI
/// controller, and the lines already given out.
struct Lines {
    /// The tree the hosts came from.
    tree: Fdt<'static>,
    /// GIC identifiers already some function's vector.
    taken: BTreeSet<u32>,
}

impl Lines {
    /// The lines of `view`'s machine, if its functions are to be given lines
    /// at all: a device tree machine with no ITS and no `GICv2m` frame.
    fn of(view: &BootView<'_>, source: Source) -> Option<Self> {
        if source != Source::DeviceTree {
            return None;
        }
        let tree = fdt::open(view).ok()?;
        let messages = tree.gicv3_its().is_some() || tree.gicv2m_frames().next().is_some();
        (!messages).then(|| Lines {
            tree,
            taken: BTreeSet::new(),
        })
    }

    /// The line `function`'s `INTx` `pin` drives, if it is on `host`'s root
    /// bus, the map names one, and no function holds it yet.
    fn line(&mut self, host: &Host, function: Address, pin: u8) -> Option<GicInterrupt> {
        let described = host.tree?;
        if function.bus() != described.start_bus {
            return None;
        }
        let line = self.tree.ecam_intx(
            &described,
            function.bus(),
            function.device(),
            function.function(),
            pin,
        )?;
        // `ecam_intx` follows an `interrupt-map` into a GIC alone.
        device::claim_line(line.id, device::GIC_FIRST_SHARED, &mut self.taken).then_some(line)
    }
}

/// One host's configuration space, mapped a bus at a time.
#[derive(Debug)]
struct Space {
    /// The window.
    host: Host,
    /// Every bus touched so far: where its megabyte is mapped, or `None` if
    /// mapping it failed, so a failure is not retried on every read.
    buses: RefCell<BTreeMap<u8, Option<u64>>>,
}

impl Space {
    /// Configuration space for `host`, with nothing mapped yet.
    const fn new(host: Host) -> Self {
        Space {
            host,
            buses: RefCell::new(BTreeMap::new()),
        }
    }

    /// The registers of `bus`, mapping them on first use.
    fn bus(&self, bus: u8) -> Option<Registers> {
        let mut buses = self.buses.borrow_mut();
        if let Some(mapped) = buses.get(&bus) {
            return mapped.map(Registers::at);
        }
        let index = bus.checked_sub(*self.host.window.buses().start())?;
        let per_bus = self.host.window.layout().bytes_per_bus();
        let mapped = u64::from(index)
            .checked_mul(per_bus)
            .and_then(|offset| self.host.phys?.checked_add(offset))
            .and_then(|phys| vmap::map_device(phys, per_bus).ok());
        // FATAL-ALLOC: boot only: PCI enumeration runs once, at stage 10, before any program runs.
        let _ = buses.insert(bus, mapped);
        mapped.map(Registers::at)
    }

    /// Whether any bus the walk reached could not be mapped.
    fn unmapped(&self) -> Option<u8> {
        self.buses
            .borrow()
            .iter()
            .find_map(|(bus, mapped)| mapped.is_none().then_some(*bus))
    }

    /// The window and offset of `width` bytes at `offset` in `function`'s
    /// space, or `None` if the access is outside the window, not aligned to
    /// its width, or on a bus that could not be mapped.
    ///
    /// The alignment is refused rather than served because a volatile read of
    /// a misaligned `u16` or `u32` is undefined behaviour; `src/lib/platform/pci` never
    /// asks for one, so a refusal reads as all ones and nothing else changes.
    fn register(&self, function: Address, offset: u16, width: u16) -> Option<(Registers, u64)> {
        if !offset.is_multiple_of(width) {
            return None;
        }
        let at = self.host.window.offset(function, offset, width)?;
        if let Some(registers) = config_space::behind(self.host.phys, function) {
            return Some((registers, u64::from(offset)));
        }
        let registers = self.bus(function.bus())?;
        Some((registers, at % self.host.window.layout().bytes_per_bus()))
    }
}

/// Enumeration's writes -- BAR sizing (`ferrix_pci::bar`), ATS left off
/// ([`keep_ats_off`]) and the virtio entropy check -- go through this, the
/// walk's own mapping, at stage 10 and before any node is published. They
/// are outside `device::ConfigWrites` and its lock, which every write of a
/// *published* node's configuration space takes (`L.object.117`): nothing
/// else can reach a function's space while they run, since no driver, and
/// no node to hand one, exists yet.
impl ConfigSpace for Space {
    fn read8(&self, function: Address, offset: u16) -> u8 {
        self.register(function, offset, 1)
            .map_or(u8::MAX, |(registers, at)| registers.read8(at))
    }

    fn read16(&self, function: Address, offset: u16) -> u16 {
        self.register(function, offset, 2)
            .map_or(u16::MAX, |(registers, at)| registers.read16(at))
    }

    fn read32(&self, function: Address, offset: u16) -> u32 {
        self.register(function, offset, 4)
            .map_or(u32::MAX, |(registers, at)| registers.read32(at))
    }

    fn write16(&mut self, function: Address, offset: u16, value: u16) {
        if let Some((registers, at)) = self.register(function, offset, 2) {
            registers.write16(at, value);
        }
    }

    fn write32(&mut self, function: Address, offset: u16, value: u32) {
        if let Some((registers, at)) = self.register(function, offset, 4) {
            registers.write32(at, value);
        }
    }
}

impl Drop for Space {
    fn drop(&mut self) {
        for mapped in self.buses.get_mut().values().flatten() {
            let _ = vmap::unmap_device(*mapped);
        }
    }
}

/// What enumeration found.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Report {
    /// ECAM hosts described and walked.
    pub(crate) hosts: usize,
    /// Descriptions that could not be turned into a window, or that overlap
    /// one already accepted.
    pub(crate) refused: usize,
    /// Where the hosts were described.
    pub(crate) source: Source,
    /// Functions found.
    pub(crate) functions: usize,
    /// Of those, host bridges.
    pub(crate) host_bridges: usize,
    /// Bridges whose buses the walk did not follow.
    pub(crate) unfollowed: usize,
    /// BARs sized.
    pub(crate) bars: usize,
    /// Bytes of aperture those BARs decode.
    pub(crate) aperture_bytes: u64,
    /// Standard and extended capabilities walked.
    pub(crate) capabilities: usize,
    /// Virtio functions with a complete transport inside their memory BARs.
    pub(crate) virtio: usize,
    /// Functions given an `INTx` line for a vector, on a machine with no MSI
    /// controller.
    pub(crate) intx: usize,
    /// Bytes of entropy virtio-rng devices wrote into memory the kernel gave
    /// them.
    pub(crate) entropy_bytes: u32,
    /// Entropy checks skipped because the device refused or stalled.
    pub(crate) entropy_skipped: usize,
    /// Why the last one was skipped.
    pub(crate) entropy_skip: Option<&'static str>,
    /// Entropy requests whose completion arrived by MSI-X.
    pub(crate) entropy_by_interrupt: usize,
    /// Why the last request that completed without MSI-X was polled instead.
    pub(crate) entropy_polled: Option<&'static str>,
    /// Writes outside a device's translated domain that its unit faulted.
    pub(crate) out_of_domain_faulted: usize,
    /// The completion the device reported for the last faulted write anyway,
    /// if it did: a fact about the device model, printed so a boot log shows
    /// it (`virtio::Faulted`).
    #[cfg(not(ferrix_personality = "user"))]
    pub(crate) out_of_domain_completed: Option<virtio::Completed>,
    /// Why the last out-of-domain write was not shown to fault, if one was not.
    pub(crate) out_of_domain_skip: Option<&'static str>,
}

/// Why enumeration failed.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Failure {
    /// A host's window was described but nothing answered on its root bus.
    NothingAnswered {
        /// The physical address the window was mapped from.
        phys: u64,
    },
    /// A bus the walk reached could not be mapped.
    Unmapped {
        /// The physical address of the host's window.
        phys: u64,
        /// The bus.
        bus: u8,
    },
    /// `src/lib/platform/pci` refused what a function presented.
    Refused(PciError),
    /// A virtio queue said something impossible about a request in flight.
    Queue(ferrix_virtqueue::QueueError),
    /// The entropy self-check saw a completion that cannot be right.
    Entropy(&'static str),
    /// A function kept ATS on after it was switched off, so its device could
    /// translate for itself past an unpin (`docs/certification/SAFETY-MANUAL.md`,
    /// AoU-12).
    AtsOn {
        /// The function.
        function: Address,
    },
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Failure::NothingAnswered { phys } => {
                write!(f, "no function answered in the ECAM window at {phys:#x}")
            }
            Failure::Unmapped { phys, bus } => {
                write!(
                    f,
                    "bus {bus:#04x} of the ECAM window at {phys:#x} could not be mapped"
                )
            }
            Failure::Refused(error) => write!(f, "{error}"),
            Failure::Queue(error) => write!(f, "virtio queue: {error:?}"),
            Failure::Entropy(what) => write!(f, "virtio-rng: {what}"),
            Failure::AtsOn { function } => write!(
                f,
                "{function} kept address translation services on after it was switched off"
            ),
        }
    }
}

impl From<PciError> for Failure {
    fn from(error: PciError) -> Self {
        Failure::Refused(error)
    }
}

impl From<ferrix_virtqueue::QueueError> for Failure {
    fn from(error: ferrix_virtqueue::QueueError) -> Self {
        Failure::Queue(error)
    }
}

/// PCI enumeration, as a [`Finder`]: find every function behind the ECAM
/// hosts firmware describes, size its BARs, walk its capabilities, and build
/// a device node for each from what its BARs decode.
///
/// A failure halts the boot, as it did before there were finders: the walk
/// is where a broken configuration space or DMA path shows first.
pub struct Enumeration {
    #[cfg(ferrix_linux_abi = "off")]
    web: bool,
    /// The hosts still to walk.
    hosts: Vec<Host>,
    /// Their ECAM windows, which no aperture may overlap.
    ecam: Vec<(u64, u64)>,
    /// What the walk found.
    report: Report,
    /// Where `INTx` lines go, on a machine that needs them.
    lines: Option<Lines>,
    /// Why the walk failed, once it has.
    failure: Option<Failure>,
}

impl Enumeration {
    /// The hosts `view`'s machine describes, ready to walk.
    pub fn new(view: &BootView<'_>) -> Self {
        let (mut hosts, refused, mut source) = hosts(description::of(view));
        if hosts.is_empty()
            && refused == 0
            && let Some(host) = port_host(view)
        {
            // FATAL-ALLOC: boot only: PCI enumeration runs once, at stage 10, before any program runs.
            hosts.push(host);
            source = Source::Ports;
        }
        let ecam: Vec<(u64, u64)> = hosts
            .iter()
            .filter_map(|host| Some((host.phys?, host.phys?.saturating_add(host.window.len()))))
            // FATAL-ALLOC: boot only: PCI enumeration runs once, at stage 10, before any program runs.
            .collect();
        let report = Report {
            hosts: hosts.len(),
            refused,
            source,
            functions: 0,
            host_bridges: 0,
            unfollowed: 0,
            bars: 0,
            aperture_bytes: 0,
            capabilities: 0,
            virtio: 0,
            intx: 0,
            entropy_bytes: 0,
            entropy_skipped: 0,
            entropy_skip: None,
            entropy_by_interrupt: 0,
            entropy_polled: None,
            out_of_domain_faulted: 0,
            #[cfg(not(ferrix_personality = "user"))]
            out_of_domain_completed: None,
            out_of_domain_skip: None,
        };
        let lines = Lines::of(view, source);
        Enumeration {
            #[cfg(ferrix_linux_abi = "off")]
            web: crate::arch::bios::web_requested(view) && super::devmgr::unisolated_allowed(),
            hosts,
            ecam,
            report,
            lines,
            failure: None,
        }
    }
}

impl fmt::Debug for Enumeration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Enumeration")
            .field("hosts", &self.hosts.len())
            .field("ecam", &self.ecam)
            .finish_non_exhaustive()
    }
}

impl Finder for Enumeration {
    fn name(&self) -> &'static str {
        "pci"
    }

    fn reads(&self) -> &[(u64, u64)] {
        &self.ecam
    }

    fn find(&mut self, cx: &mut Context<'_>, nodes: &mut Vec<DeviceNode>) -> Result<(), Failed> {
        #[cfg(ferrix_linux_abi = "off")]
        if self.web && self.hosts.is_empty() && self.report.refused == 0 {
            if let Some(node) = crate::arch::bios::web_nic(cx.reserved) {
                crate::fallible::try_reserve(nodes, 1).map_err(|_| Failed)?;
                crate::fallible::push_within(nodes, node).map_err(|_| Failed)?;
                if let Some(disk) = crate::arch::bios::web_disk(cx.reserved) {
                    crate::fallible::try_reserve(nodes, 1).map_err(|_| Failed)?;
                    crate::fallible::push_within(nodes, disk).map_err(|_| Failed)?;
                }
            } else if crate::arch::bios::NIC_ON_PCI {
                crate::println!("  web      expected modern VirtIO NIC at 00:03.0 unavailable");
            }
        }
        for host in core::mem::take(&mut self.hosts) {
            if let Err(failure) = check_host(
                host,
                cx.reserved,
                &mut self.report,
                nodes,
                self.lines.as_mut(),
            ) {
                self.failure = Some(failure);
                return Err(Failed);
            }
        }
        Ok(())
    }

    fn failure(&self) -> Option<&dyn fmt::Display> {
        self.failure
            .as_ref()
            .map(|failure| failure as &dyn fmt::Display)
    }

    fn report(&self) {
        let report = &self.report;
        if report.hosts == 0 {
            crate::println!(
                "  pci      no ECAM host described, {} descriptions refused",
                report.refused
            );
            return;
        }
        crate::println!(
            "  pci      {} functions from {} {} hosts ({} descriptions refused), {} host bridges, \
             {} unfollowed bridges; {} BARs sized ({} KiB), {} capabilities, {} virtio transports, \
             {} entropy bytes read by DMA, {} completions by MSI-X, {} out-of-domain writes faulted",
            report.functions,
            report.hosts,
            report.source,
            report.refused,
            report.host_bridges,
            report.unfollowed,
            report.bars,
            report.aperture_bytes / 1024,
            report.capabilities,
            report.virtio,
            report.entropy_bytes,
            report.entropy_by_interrupt,
            report.out_of_domain_faulted,
        );
        if report.intx > 0 {
            crate::println!(
                "  pci      {} functions interrupt by INTx lines: the machine has no MSI controller",
                report.intx
            );
        }
        if let Some(why) = &report.out_of_domain_skip {
            crate::println!("  pci      an out-of-domain write was not shown to fault: {why}");
        }
        #[cfg(not(ferrix_personality = "user"))]
        if let Some(completed) = &report.out_of_domain_completed {
            crate::println!(
                "  pci      the device completed the faulted write anyway: {} bytes that never \
                 reached the page, seen {} the fault, {} further faults recorded for it",
                completed.written,
                if completed.before_fault {
                    "before"
                } else {
                    "after"
                },
                completed.further_faults,
            );
        }
        if let Some(why) = &report.entropy_polled {
            crate::println!("  pci      an entropy request was polled, not interrupted: {why}");
        }
        if let Some(why) = &report.entropy_skip {
            crate::println!(
                "  pci      {} entropy checks skipped: {why}",
                report.entropy_skipped
            );
        }
    }
}

/// Turn on the access control services of every function of `found`, before a
/// driver has any, and tell the IOMMU about every bridge among them, before any function is
/// examined: it follows a DMAR scope through them to a function below a root
/// port, and the entropy check asks it for such a function's domain.
///
/// # Errors
///
/// What a bridge's capability walk refused.
fn learn_bridges(space: &mut Space, found: &[Function]) -> Result<(), Failure> {
    for function in found {
        // Whatever is wrong here stops no boot: a port that says nothing is
        // taken for one that holds nothing back.
        let services = acs::turn_on(space, function.address).unwrap_or_default();
        if !services.held() {
            crate::println!(
                "  pci      {}: some of the access control services it offers do not stay on",
                function.address
            );
        }
        let Ok(numbers) = BusNumbers::read(space, function.address) else {
            continue;
        };
        let forwards_requester = pci_capability::forwards_requester(space, function.address)?;
        crate::iommu::learn_bridge(
            Bridge {
                address: function.address,
                secondary: numbers.secondary,
                subordinate: numbers.subordinate,
                forwards_requester,
            },
            acs::Port {
                address: function.address,
                secondary: numbers.secondary,
                kind: acs::kind(space, function.address).unwrap_or(acs::Kind::Other),
                services,
            },
        );
    }
    Ok(())
}

/// Walk one host and examine everything it reaches.
fn check_host(
    host: Host,
    reserved: &Reserved,
    report: &mut Report,
    nodes: &mut Vec<DeviceNode>,
    mut lines: Option<&mut Lines>,
) -> Result<(), Failure> {
    let mut space = Space::new(host);

    // Collected first: the walk borrows the space, and sizing writes to it.
    let mut found: Vec<Function> = Vec::new();
    for item in Walk::new(&space, host.window.segment(), host.window.buses()) {
        match item {
            // FATAL-ALLOC: boot only: PCI enumeration runs once, at stage 10, before any program runs.
            Ok(function) => found.push(function),
            Err(_) => report.unfollowed += 1,
        }
    }
    if let Some(bus) = space.unmapped() {
        return Err(Failure::Unmapped {
            phys: host.phys.unwrap_or(0),
            bus,
        });
    }
    if found.is_empty() {
        let phys = host.phys.unwrap_or(0);
        return Err(Failure::NothingAnswered { phys });
    }

    learn_bridges(&mut space, &found)?;

    let (examined, spans) = examine_all(&mut space, found, reserved, report)?;
    for (function, (regions, msix, decoding, transport, host_visible)) in examined {
        let decoding =
            decoding || turn_decoding_on(&mut space, &function, &regions, &spans, reserved);
        // Where the function's configuration space is, which minting one of
        // its MSI-X vectors writes to turn MSI-X on.
        let config_phys = host
            .window
            .offset(function.address, 0, 1)
            .and_then(|offset| host.phys?.checked_add(offset));
        // What sysfs shows beside the identity: the board's ids for an
        // endpoint, the bus behind a bridge.
        let endpoint = Endpoint::read(&space, function.address).ok();
        let subsystem = endpoint.as_ref().map_or((0, 0), |endpoint| {
            (endpoint.subsystem_vendor, endpoint.subsystem)
        });
        let intx = endpoint.as_ref().and_then(|endpoint| {
            lines
                .as_deref_mut()?
                .line(&host, function.address, endpoint.interrupt_pin)
        });
        report.intx += usize::from(intx.is_some());
        let secondary_bus = BusNumbers::read(&space, function.address)
            .ok()
            .map(|numbers| numbers.secondary);
        let seen = Seen {
            config_phys,
            identity: &function.identity,
            transport: transport.as_ref(),
            subsystem,
            secondary_bus,
            msi: None,
            host_visible: host_visible.as_ref(),
            intx,
            msix_held_off: false,
            config: &for_the_window(&space, &function, host.window.layout().function_bytes()),
        };
        // FATAL-ALLOC: boot only: PCI enumeration runs once, at stage 10, before any program runs.
        nodes.push(node_of(
            &mut space,
            &function,
            &seen,
            &regions,
            msix.as_ref(),
            decoding,
            reserved,
        ));
    }
    Ok(())
}

/// The node for `seen`'s function, with its MSI capability found here: its
/// MSI-X held off first if it is to be ([`held_off`]), and the MSI
/// capability and configuration window read again, fresh, since the check
/// case may have written the function and put it back. An MSI capability is
/// offered only where no MSI-X table is (`DeviceNode::pci`).
fn node_of(
    space: &mut Space,
    function: &Function,
    seen: &Seen<'_>,
    regions: &[Region],
    msix: Option<&(Capability, MsiX)>,
    decoding: bool,
    reserved: &Reserved,
) -> DeviceNode {
    let capability = pci_capability::find(&*space, function.address, ID_MSI)
        .ok()
        .flatten();
    let read = |space: &Space| capability.map(|found| Msi::read(space, function.address, found));
    let seen = &Seen {
        msi: read(space),
        ..*seen
    };
    let msix_held_off = held_off(space, function, seen, regions, msix, decoding, reserved);
    let msi = read(space);
    let config = for_the_window(space, function, seen.config.bytes);
    DeviceNode::pci(
        function.address,
        &Seen {
            msi,
            msix_held_off,
            config: &config,
            ..*seen
        },
        regions,
        msix,
        decoding,
        reserved,
    )
}

/// Whether `seen`'s function has its MSI-X held off, holding it off if so:
/// only a function with both capabilities, its configuration space placed,
/// no line and its memory decoded, and in `MSI_PREFERRED`. Anything else
/// keeps today's path, the table withheld and MSI-X offered. Before that,
/// QEMU's `e1000e` with QEMU's subsystem gets stage 10's check of the path
/// ([`held_off_check::held_off_check`]), under `ferrix.checks`.
fn held_off(
    space: &mut Space,
    function: &Function,
    seen: &Seen<'_>,
    regions: &[Region],
    msix: Option<&(Capability, MsiX)>,
    decoding: bool,
    reserved: &Reserved,
) -> bool {
    let eligible = msix.is_some()
        && seen.msi.is_some()
        && seen.config.bytes != 0
        && seen.intx.is_none()
        && decoding;
    if !eligible {
        return false;
    }
    let identity = function.identity;
    if crate::checks::run()
        && pci_msix::held_off_check_case(identity.vendor, identity.device, seen.subsystem)
    {
        let scratch = Seen {
            msix_held_off: true,
            ..*seen
        };
        held_off_check::held_off_check(space, function, &scratch, regions, msix, reserved);
    }
    pci_msix::msi_preferred(identity.vendor, identity.device)
        && hold_msix_off(space, function.address, msix)
}

/// Hold the MSI-X of a function in `ferrix_pci::msix::MSI_PREFERRED` off
/// (`ferrix_pci::msix::hold_off`): Enable 0 and Function Mask 1, written
/// and read back here, at stage 10, before its node is built or published.
/// A function that does not read back so keeps today's path -- its table
/// withheld and its MSI-X offered -- and one line says so.
fn hold_msix_off(space: &mut Space, function: Address, msix: Option<&(Capability, MsiX)>) -> bool {
    let Some((capability, _)) = msix else {
        return false;
    };
    let held = pci_msix::hold_off(space, function, capability.offset);
    if !held {
        crate::println!(
            "  pci      {function} would not hold its MSI-X off: its table stays withheld and \
             MSI-X offered"
        );
    }
    held
}

/// Where `msix`'s table and pending-bit array lie, as `(phys, len)` each,
/// through the BARs in `regions`.
fn table_ranges(regions: &[Region], msix: &MsiX) -> [(u64, u64); 2] {
    let place = |at: ferrix_pci::capability::BarOffset, len: u64| {
        regions
            .iter()
            .find(|region| region.index == at.bar)
            .and_then(|region| match region.bar {
                bar::Bar::Memory { address, .. } => address.checked_add(u64::from(at.offset)),
                bar::Bar::Io { .. } => None,
            })
            .map_or((0, 0), |phys| (phys, len))
    };
    [
        place(msix.table, msix.table_len()),
        place(msix.pending, msix.pending_len()),
    ]
}

/// What `function`'s configuration window starts from: its `bytes` of
/// configuration space, the bytes of them its driver may write
/// (`ferrix_pci::window`), and its command register as enumeration leaves it,
/// which the kernel's writes to it start from.
fn for_the_window(space: &Space, function: &Function, bytes: u16) -> ConfigFound {
    ConfigFound {
        bytes,
        command: space.read16(function.address, COMMAND),
        writable: window::writable(space, function.address, function.identity.vendor),
    }
}

/// What examining one function yields: its sized BARs, its MSI-X capability
/// if it has one, whether firmware left its memory decoding on, its virtio
/// transport, and a virtio GPU's host-visible window.
type Examined = (
    Vec<Region>,
    Option<(Capability, MsiX)>,
    bool,
    Option<Transport>,
    Option<SharedMemory>,
);

/// Walk a function's extended capability list, counting each, and leave its
/// address translation services off if it has them ([`keep_ats_off`]).
///
/// # Errors
///
/// What the walk refused, and [`Failure::AtsOn`].
fn walk_extended(space: &mut Space, function: Address, report: &mut Report) -> Result<(), Failure> {
    let mut ats = None;
    for capability in ExtendedCapabilities::new(&*space, function) {
        let capability = capability?;
        report.capabilities += 1;
        if capability.id == pci_capability::EXTENDED_ID_ATS {
            ats = Some(capability.offset);
        }
    }
    match ats {
        Some(at) => keep_ats_off(space, function, at),
        None => Ok(()),
    }
}

/// Leave a function's address translation services off, as the kernel
/// assumes (`docs/certification/SAFETY-MANUAL.md`, AoU-12): a device that
/// cached translations of its own could reach a page after its unpin, which
/// invalidates the IOMMU's translations and not a device's. Firmware may have
/// switched it on; it is switched off here, before any driver runs.
///
/// # Errors
///
/// [`Failure::AtsOn`] for a function that keeps it on.
fn keep_ats_off(space: &mut Space, function: Address, at: u16) -> Result<(), Failure> {
    let control = at + pci_capability::ATS_CONTROL;
    let value = space.read16(function, control);
    if value & pci_capability::ATS_CONTROL_ENABLE == 0 {
        return Ok(());
    }
    space.write16(
        function,
        control,
        value & !pci_capability::ATS_CONTROL_ENABLE,
    );
    if space.read16(function, control) & pci_capability::ATS_CONTROL_ENABLE != 0 {
        return Err(Failure::AtsOn { function });
    }
    crate::println!("  pci      {function}: address translation services switched off");
    Ok(())
}

/// Size every BAR of one function and walk both its capability lists,
/// returning the BARs it decodes, its MSI-X capability if it has one, and
/// whether firmware left its memory decoding on.
fn check_function(
    space: &mut Space,
    function: Function,
    reserved: &Reserved,
    report: &mut Report,
) -> Result<Examined, Failure> {
    let Function { address, identity } = function;
    report.functions += 1;
    if identity.class.base == CLASS_BRIDGE && identity.class.sub == SUBCLASS_HOST_BRIDGE {
        report.host_bridges += 1;
    }
    // Read before sizing, which switches decoding off and back to this.
    let decoding = space.read16(address, COMMAND) & COMMAND_MEMORY_SPACE != 0;

    for capability in Capabilities::new(&*space, address) {
        let _ = capability?;
        report.capabilities += 1;
    }
    walk_extended(space, address, report)?;

    let msix = match pci_capability::find(&*space, address, ID_MSIX)? {
        Some(capability) => Some((capability, MsiX::read(&*space, capability)?)),
        None => None,
    };

    let mut regions = Vec::new();
    for index in 0..identity.kind.bar_slots() {
        match bar::size(space, address, identity.kind, index) {
            Ok(Some(region)) => {
                report.bars += 1;
                report.aperture_bytes = report.aperture_bytes.saturating_add(region.size);
                // FATAL-ALLOC: boot only: PCI enumeration runs once, at stage 10, before any program runs.
                regions.push(region);
            }
            // An unimplemented slot, or the upper half of a 64-bit BAR.
            Ok(None) | Err(PciError::NoSuchBar { .. }) => {}
            Err(error) => return Err(error.into()),
        }
    }

    // Only a virtio device's vendor capabilities are virtio's: an Intel
    // bridge carries one of its own, shorter than virtio's format, and
    // reading it as virtio's would refuse a perfectly ordinary chipset.
    let subsystem = if identity.kind == HeaderKind::Endpoint {
        Endpoint::read(&*space, address)?.subsystem
    } else {
        0
    };
    let mut found_transport = None;
    let mut host_visible = None;
    // Before anything asks for its domain, the entropy check below first.
    if let Some((kind, transport)) =
        platform::virtio(space, address, &identity, subsystem, &regions, reserved)?
    {
        report.virtio += 1;
        found_transport = Some(transport);
        // The window a virtio GPU's host maps blob resources into
        // (`docs/GPU.md` §6.1). Taken only whole inside a BAR: the render
        // core maps its pages into programs, and a window that ran past its
        // BAR would hand them whatever lies beyond.
        if kind == TYPE_GPU {
            host_visible =
                SharedMemory::find(&*space, address, ferrix_virtio::gpu::SHM_ID_HOST_VISIBLE)?
                    .filter(|window| regions.iter().any(|region| window.fits(region)));
        }
        // A driver's work played once at stage 10, in a hybrid only: under this shape no
        // kernel plays driver (`docs/microkernel/M6.md` §2).
        #[cfg(not(ferrix_personality = "user"))]
        if kind == TYPE_ENTROPY {
            match virtio::entropy(
                space,
                address,
                &transport,
                &regions,
                msix.as_ref(),
                reserved,
            )? {
                virtio::Entropy::Read {
                    bytes,
                    polled,
                    out_of_domain,
                } => {
                    report.entropy_bytes = report.entropy_bytes.saturating_add(bytes);
                    match polled {
                        None => report.entropy_by_interrupt += 1,
                        Some(why) => report.entropy_polled = Some(why),
                    }
                    match out_of_domain {
                        Some(Ok(faulted)) => {
                            report.out_of_domain_faulted += 1;
                            report.out_of_domain_completed =
                                faulted.completed.or(report.out_of_domain_completed);
                        }
                        Some(Err(why)) => report.out_of_domain_skip = Some(why),
                        None => {}
                    }
                }
                virtio::Entropy::Skipped(why) => {
                    report.entropy_skipped += 1;
                    report.entropy_skip = Some(why);
                }
            }
        }
    }
    Ok((regions, msix, decoding, found_transport, host_visible))
}

/// Every function in `found` examined ([`check_function`]), and every memory
/// BAR of them all by function, so that turning one's decoding on can be
/// weighed against every other function's BARs on the host.
///
/// # Errors
///
/// The first function's examination that failed.
fn examine_all(
    space: &mut Space,
    found: Vec<Function>,
    reserved: &Reserved,
    report: &mut Report,
) -> Result<(Vec<(Function, Examined)>, Spans), Failure> {
    let mut examined: Vec<(Function, Examined)> = Vec::new();
    for function in found {
        let seen = check_function(space, function, reserved, report)?;
        // FATAL-ALLOC: boot only: PCI enumeration runs once, at stage 10, before any program runs.
        examined.push((function, seen));
    }
    let spans = examined
        .iter()
        .flat_map(|(function, (regions, ..))| {
            memory_spans(regions).map(move |span| (function.address, span))
        })
        // FATAL-ALLOC: boot only: PCI enumeration runs once, at stage 10, before any program runs.
        .collect();
    Ok((examined, spans))
}

/// Every memory BAR on a host, as `(base, size)`, by the function it is one of.
type Spans = Vec<(Address, (u64, u64))>;

/// The `(base, size)` of each memory BAR in `regions`, assigned or not.
fn memory_spans(regions: &[Region]) -> impl Iterator<Item = (u64, u64)> + Clone + '_ {
    regions.iter().filter_map(|region| match region.bar {
        bar::Bar::Memory { address, .. } => Some((address, region.size)),
        _ => None,
    })
}

/// Why memory decoding may not be turned on for a function whose memory BARs
/// are `own`, as `(base, size)`, if it may not: a BAR not assigned, one that
/// overlaps a reserved range -- RAM, firmware's, the kernel's own devices --
/// or one that overlaps `others`, every other function's assigned memory BAR
/// on the host. Firmware's stale assignment is not decoded over memory that
/// is already something else's.
pub fn decoding_refusal(
    mut own: impl Iterator<Item = (u64, u64)> + Clone,
    others: &(impl Iterator<Item = (u64, u64)> + Clone),
    reserved: &Reserved,
) -> Option<&'static str> {
    if own.clone().next().is_none() {
        return Some("it has no memory BAR");
    }
    if own.clone().any(|(base, _)| base == 0) {
        return Some("a memory BAR is not assigned");
    }
    if own
        .clone()
        .any(|(base, size)| reserved.overlaps(base, size))
    {
        return Some("a memory BAR overlaps reserved memory or RAM");
    }
    let overlap = |(base, size): (u64, u64), (from, len): (u64, u64)| {
        from != 0 && base < from.saturating_add(len) && from < base.saturating_add(size)
    };
    if own.any(|mine| others.clone().any(|other| overlap(mine, other))) {
        return Some("a memory BAR overlaps another function's");
    }
    None
}

/// Turn memory decoding on for an endpoint firmware left it off for, when
/// [`decoding_refusal`] finds nothing against its memory BARs: firmware with
/// no driver of its own for a device -- a NIC on a board with no UEFI
/// network stack -- leaves it undecoded, and an undecoded function publishes
/// no apertures. Memory decoding only: bus mastering stays the driver's to
/// ask for. Whether it was turned on, or why not, said on the console.
fn turn_decoding_on(
    space: &mut Space,
    function: &Function,
    regions: &[Region],
    spans: &[(Address, (u64, u64))],
    reserved: &Reserved,
) -> bool {
    let address = function.address;
    if function.identity.kind != HeaderKind::Endpoint {
        return false;
    }
    let own = memory_spans(regions);
    let count = own.clone().count();
    if count == 0 {
        return false;
    }
    let others = spans
        .iter()
        .filter_map(|&(owner, span)| (owner != address).then_some(span));
    if let Some(why) = decoding_refusal(own, &others, reserved) {
        crate::println!("  pci      {address}: firmware left memory decoding off; left off: {why}");
        return false;
    }
    let command = space.read16(address, COMMAND);
    space.write16(address, COMMAND, command | COMMAND_MEMORY_SPACE);
    let on = space.read16(address, COMMAND) & COMMAND_MEMORY_SPACE != 0;
    crate::println!(
        "  pci      {address}: firmware left memory decoding off; {} it on for {} assigned BARs",
        if on { "turned" } else { "could not turn" },
        count
    );
    on
}
