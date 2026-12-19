//! The Advanced Interrupt Architecture: an IMSIC interrupt file per hart, and
//! an APLIC that turns wired lines into messages to one of them.
//!
//! QEMU's `virt` with `aia=aplic-imsic` has both, at machine and supervisor
//! level; this is the supervisor level's driver. Every external interrupt
//! reaches a hart as a message to its supervisor interrupt file: an MSI from a
//! PCI function, or one the APLIC sends for a wired line. So there is one way
//! in, `stopei`, whatever raised it.
//!
//! # Numbers
//!
//! An interrupt's number in the kernel's one space is its interrupt identity
//! (EIID) in the file. A wired line keeps its APLIC source number, which the
//! APLIC is told to send as that identity, so a device tree's `interrupts`
//! name the line directly. Identities above the APLIC's last source are the
//! MSIs [`msi_allocate`] hands out.
//!
//! # Where they go
//!
//! Every interrupt goes to the boot hart's file. Each hart enables every
//! identity in its own file at bring-up, so that nothing here has to reach
//! another hart's CSRs. A wired line is masked at the APLIC, through
//! registers any hart may write. An MSI is masked at its device's table, by
//! `device::Vector`, which the controller cannot reach in any case.
//!
//! A level-triggered line the APLIC forwards in MSI mode is sent once per
//! assertion: its pending bit is cleared as the message goes, and it is not
//! raised again while the line stays high. A line still asserted when its
//! holder unmasks it is raised again by hand ([`unmask`]), as Linux's
//! `irq-riscv-aplic-msi` does at its end of interrupt.
//!
//! The machine-level APLIC has delegated these sources to this domain, and
//! the domain's MSI address configuration is the machine level's to write:
//! the firmware (OpenSBI) writes both from the same device tree.

use core::arch::asm;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use ferrix_fdt::{APLIC_COMPATIBLE, Fdt, IMSIC_COMPATIBLE, Node};

use super::mmio;

/// The binding of a hart's local interrupt controller.
const CPU_INTC_COMPATIBLE: &str = "riscv,cpu-intc";
/// The local interrupt a supervisor interrupt file raises.
const SUPERVISOR_EXTERNAL: u32 = 9;

/// The bytes of one hart's interrupt file.
const FILE_BYTES: u64 = 0x1000;
/// An APLIC domain's register window.
const APLIC_WINDOW: u64 = 0x8000;

// The indirectly accessed registers of the supervisor interrupt file.
/// `siselect`.
const SISELECT: u16 = 0x150;
/// `sireg`.
const SIREG: u16 = 0x151;
/// `stopei`.
const STOPEI: u16 = 0x15C;
/// Whether the file delivers at all.
const EIDELIVERY: u64 = 0x70;
/// The priority threshold: zero lets every identity through.
const EITHRESHOLD: u64 = 0x72;
/// The first enable register; on RV64 only the even ones exist, each
/// covering 64 identities.
const EIE0: u64 = 0xC0;

// APLIC registers, offsets from the domain's base.
/// The domain's configuration.
const DOMAINCFG: u64 = 0x0000;
/// `sourcecfg[1]`; source `n`'s is `4 * (n - 1)` past it.
const SOURCECFG: u64 = 0x0004;
/// Set a source's pending bit by number.
const SETIPNUM: u64 = 0x1CDC;
/// The rectified input values, 32 sources a word, read.
const IN_CLRIP: u64 = 0x1D00;
/// Enable a source by number.
const SETIENUM: u64 = 0x1EDC;
/// Disable a source by number.
const CLRIENUM: u64 = 0x1FDC;
/// `target[1]`; as [`SOURCECFG`].
const TARGET: u64 = 0x3004;

/// `domaincfg.IE`: the domain forwards interrupts.
const DOMAINCFG_IE: u32 = 1 << 8;
/// `domaincfg.DM`: by message.
const DOMAINCFG_MSI: u32 = 1 << 2;

/// Source modes.
const SM_INACTIVE: u32 = 0;
/// A rising edge.
const SM_EDGE_RISING: u32 = 4;
/// A falling edge.
const SM_EDGE_FALLING: u32 = 5;
/// While high.
const SM_LEVEL_HIGH: u32 = 6;
/// While low.
const SM_LEVEL_LOW: u32 = 7;

/// The APLIC's highest source number the binding allows.
const MAX_SOURCES: u32 = 1023;
/// The interrupt file's highest identity the binding allows.
const MAX_IDS: u32 = 2047;

/// The APLIC domain's mapped registers, zero before [`init`] or with none.
static APLIC: AtomicU64 = AtomicU64::new(0);
/// Its sources, numbered from one.
static SOURCES: AtomicU32 = AtomicU32::new(0);
/// The file's highest identity, zero before [`init`].
static IDS: AtomicU32 = AtomicU32::new(0);
/// The physical address of the boot hart's supervisor file, where every
/// message is sent.
static TARGET_FILE: AtomicU64 = AtomicU64::new(0);
/// The next identity [`msi_allocate`] gives.
static NEXT_MSI: AtomicU32 = AtomicU32::new(0);
/// Whether each wired source is level-triggered, for [`unmask`]'s raise.
static LEVEL: [AtomicU64; (MAX_SOURCES as usize + 1).div_ceil(64)] =
    [const { AtomicU64::new(0) }; (MAX_SOURCES as usize + 1).div_ceil(64)];
/// Whether the machine has the AIA this drives.
static PRESENT: AtomicBool = AtomicBool::new(false);

/// What [`init`] found, for the boot line.
pub(crate) struct Found {
    /// The APLIC's sources.
    pub(crate) sources: u32,
    /// The interrupt file's identities.
    pub(crate) ids: u32,
}

/// Whether [`init`] found and set up the AIA.
pub(crate) fn present() -> bool {
    PRESENT.load(Ordering::Acquire)
}

/// Find the supervisor-level IMSIC and APLIC in `tree`, send every wired line
/// the tree describes to `boot_hart`'s file, and turn on this hart's file.
/// `Ok(None)` for a machine without them, which keeps only the timer and the
/// IPI.
///
/// # Errors
///
/// An AIA the tree describes in a way this cannot use.
///
/// # Safety
///
/// (DEVICE) Once, on the boot hart, before interrupts are enabled; the
/// tree's registers are the machine's.
pub(crate) unsafe fn init(tree: &Fdt<'_>, boot_hart: u64) -> Result<Option<Found>, &'static str> {
    let Some(imsic) = supervisor_imsic(tree) else {
        return Ok(None);
    };
    let base = imsic
        .reg()
        .next()
        .ok_or("the supervisor IMSIC has no registers")?
        .address;
    let ids = imsic
        .property("riscv,num-ids")
        .and_then(|property| property.as_u32())
        .filter(|&ids| (63..=MAX_IDS).contains(&ids))
        .ok_or("the supervisor IMSIC gives no usable riscv,num-ids")?;
    let index = file_index(tree, &imsic, boot_hart)
        .ok_or("the supervisor IMSIC has no file for the boot hart")?;
    let file = base
        .checked_add(u64::from(index) * FILE_BYTES)
        .ok_or("the boot hart's interrupt file overflows")?;
    let phandle = imsic.phandle();

    // The domain whose messages go to these files.
    let aplic = tree.nodes().find(|node| {
        node.is_compatible(APLIC_COMPATIBLE)
            && phandle.is_some()
            && node
                .property("msi-parent")
                .and_then(|property| property.as_u32())
                == phandle
    });
    let mut sources = 0;
    if let Some(aplic) = aplic {
        let region = aplic
            .reg()
            .next()
            .ok_or("the supervisor APLIC has no registers")?;
        sources = aplic
            .property("riscv,num-sources")
            .and_then(|property| property.as_u32())
            .filter(|&sources| (1..=MAX_SOURCES).contains(&sources) && sources < ids)
            .ok_or("the supervisor APLIC gives no usable riscv,num-sources")?;
        let registers = crate::vmap::map_device(region.address, APLIC_WINDOW)
            .map_err(|_| "could not map the supervisor APLIC")?;
        // SAFETY: (DEVICE) the domain's registers, just mapped.
        unsafe { set_up_domain(tree, &aplic, registers, sources, index) };
        APLIC.store(registers, Ordering::Release);
    }
    SOURCES.store(sources, Ordering::Relaxed);
    IDS.store(ids, Ordering::Relaxed);
    TARGET_FILE.store(file, Ordering::Relaxed);
    NEXT_MSI.store(sources + 1, Ordering::Relaxed);
    PRESENT.store(true, Ordering::Release);
    init_this_hart();
    Ok(Some(Found { sources, ids }))
}

/// The interrupt file group a hart's supervisor external interrupt comes
/// from: the one whose `interrupts-extended` names local interrupt 9.
fn supervisor_imsic<'a>(tree: &Fdt<'a>) -> Option<Node<'a>> {
    tree.nodes().find(|node| {
        node.is_compatible(IMSIC_COMPATIBLE)
            && node
                .property("interrupts-extended")
                .and_then(|property| property.cells().nth(1))
                == Some(SUPERVISOR_EXTERNAL)
    })
}

/// Which of `imsic`'s files is `hart`'s: the position, in its
/// `interrupts-extended`, of the local controller of the hart whose `reg` is
/// `hart`. A hart's controller is its node's child, which a depth-first walk
/// meets right after the hart.
fn file_index(tree: &Fdt<'_>, imsic: &Node<'_>, hart: u64) -> Option<u32> {
    let mut this_hart = None;
    let mut controller = None;
    for node in tree.nodes() {
        if node.device_type() == Some("cpu") {
            this_hart = node.reg().next().map(|region| region.address);
        } else if node.is_compatible(CPU_INTC_COMPATIBLE) && this_hart == Some(hart) {
            controller = node.phandle();
            break;
        }
    }
    let controller = controller?;
    let mut cells = imsic.property("interrupts-extended")?.cells();
    let mut index = 0;
    while let (Some(parent), Some(_local)) = (cells.next(), cells.next()) {
        if parent == controller {
            return Some(index);
        }
        index += 1;
    }
    None
}

/// Put the domain in MSI mode and every source the tree's nodes name on it
/// in their mode, aimed at file `hart_index` under its own number, disabled.
///
/// # Safety
///
/// (DEVICE) `registers` maps the domain.
unsafe fn set_up_domain(
    tree: &Fdt<'_>,
    aplic: &Node<'_>,
    registers: u64,
    sources: u32,
    hart_index: u32,
) {
    // SAFETY: (DEVICE) the caller's mapping, for every access below.
    unsafe {
        mmio::write32(registers + DOMAINCFG, DOMAINCFG_MSI);
        for source in 1..=sources {
            mmio::write32(registers + CLRIENUM, source);
            mmio::write32(source_register(registers, SOURCECFG, source), SM_INACTIVE);
        }
    }
    let domain = aplic.phandle();
    let root_parent = tree
        .root()
        .and_then(|root| root.property("interrupt-parent"))
        .and_then(|property| property.as_u32());
    for node in tree.nodes() {
        let parent = node
            .property("interrupt-parent")
            .and_then(|property| property.as_u32())
            .or(root_parent);
        if domain.is_none() || parent != domain {
            continue;
        }
        let Some(mut cells) = node.interrupts() else {
            continue;
        };
        while let (Some(source), Some(flags)) = (cells.next(), cells.next()) {
            if !(1..=sources).contains(&source) {
                continue;
            }
            let mode = match flags & 0xF {
                1 => SM_EDGE_RISING,
                2 => SM_EDGE_FALLING,
                8 => SM_LEVEL_LOW,
                _ => SM_LEVEL_HIGH,
            };
            if matches!(mode, SM_LEVEL_HIGH | SM_LEVEL_LOW)
                && let Some(word) = LEVEL.get(source as usize / 64)
            {
                let _ = word.fetch_or(1 << (source % 64), Ordering::Relaxed);
            }
            // SAFETY: (DEVICE) as above.
            unsafe {
                mmio::write32(source_register(registers, SOURCECFG, source), mode);
                mmio::write32(
                    source_register(registers, TARGET, source),
                    (hart_index << 18) | source,
                );
            }
        }
    }
    // SAFETY: (DEVICE) as above.
    unsafe { mmio::write32(registers + DOMAINCFG, DOMAINCFG_IE | DOMAINCFG_MSI) };
}

/// Source `source`'s word in the array at `first`.
const fn source_register(registers: u64, first: u64, source: u32) -> u64 {
    registers + first + 4 * (source as u64 - 1)
}

/// Turn on this hart's supervisor file: delivery, no threshold, and every
/// identity enabled (see the module's comment). Then its external interrupt.
pub(crate) fn init_this_hart() {
    if !present() {
        return;
    }
    let ids = IDS.load(Ordering::Relaxed);
    // SAFETY: (SYSREG) the file's own registers, which only this hart reaches.
    unsafe {
        write_indirect(EIDELIVERY, 1);
        write_indirect(EITHRESHOLD, 0);
        let mut first = 0;
        while first <= ids {
            let mut bits = u64::MAX;
            if first == 0 {
                // Identity zero is never an interrupt.
                bits &= !1;
            }
            let last = first + 63;
            if last > ids {
                bits &= (1_u64 << (ids - first + 1)) - 1;
            }
            write_indirect(EIE0 + u64::from(first / 32), bits);
            first += 64;
        }
    }
    super::cpu::enable_sources(super::cpu::SIE_EXTERNAL);
}

/// Write `value` to the file's indirect register `register`.
///
/// # Safety
///
/// (SYSREG) `register` is one of the supervisor file's.
unsafe fn write_indirect(register: u64, value: u64) {
    // SAFETY: (SYSREG) the caller's.
    unsafe {
        asm!(
            "csrw {select}, {register}",
            "csrw {data}, {value}",
            select = const SISELECT,
            data = const SIREG,
            register = in(reg) register,
            value = in(reg) value,
            options(nostack),
        );
    }
}

/// Claim the highest-priority pending identity of this hart's file, if any:
/// `stopei`'s read and clear, in one instruction.
pub(crate) fn claim() -> Option<u32> {
    let top: u64;
    // SAFETY: (SYSREG) a read-and-write of this hart's own file.
    unsafe {
        asm!(
            "csrrw {top}, {stopei}, zero",
            top = out(reg) top,
            stopei = const STOPEI,
            options(nostack),
        );
    }
    let identity = ((top >> 16) & 0x7FF) as u32;
    (identity != 0).then_some(identity)
}

/// Whether `number` is one of this controller's.
pub(crate) fn owns(number: u32) -> bool {
    present() && (1..=IDS.load(Ordering::Relaxed)).contains(&number)
}

/// Whether `number` is a wired line.
fn wired(number: u32) -> bool {
    APLIC.load(Ordering::Acquire) != 0 && (1..=SOURCES.load(Ordering::Relaxed)).contains(&number)
}

/// Mask `number`: a wired line at the APLIC. An MSI is its device's to mask,
/// which the controller cannot do, so it answers that it did nothing.
pub(crate) fn mask(number: u32) -> Result<(), &'static str> {
    if wired(number) {
        // SAFETY: (DEVICE) the domain [`init`] mapped.
        unsafe { mmio::write32(APLIC.load(Ordering::Acquire) + CLRIENUM, number) };
        return Ok(());
    }
    if owns(number) {
        return Ok(());
    }
    Err("not an interrupt the AIA delivers")
}

/// Unmask `number`, and raise a level line that is still asserted again,
/// which the APLIC would not send a second time on its own.
pub(crate) fn unmask(number: u32) -> Result<(), &'static str> {
    if wired(number) {
        let registers = APLIC.load(Ordering::Acquire);
        // SAFETY: (DEVICE) the domain [`init`] mapped.
        unsafe {
            mmio::write32(registers + SETIENUM, number);
            if is_level(number) {
                let word = mmio::read32(registers + IN_CLRIP + 4 * u64::from(number / 32));
                if word & (1 << (number % 32)) != 0 {
                    mmio::write32(registers + SETIPNUM, number);
                }
            }
        }
        return Ok(());
    }
    if owns(number) {
        return Ok(());
    }
    Err("not an interrupt the AIA delivers")
}

/// Whether wired source `source` is level-triggered.
fn is_level(source: u32) -> bool {
    LEVEL
        .get(source as usize / 64)
        .is_some_and(|word| word.load(Ordering::Relaxed) & (1 << (source % 64)) != 0)
}

/// An identity above the wired lines, and the message that raises it in the
/// boot hart's file. Identities are never given back: a device's vectors live
/// as long as the machine, as on the other controllers.
///
/// # Errors
///
/// No AIA, or every identity is taken.
pub(crate) fn msi_allocate() -> Result<crate::irq::Msi, &'static str> {
    if !present() {
        return Err("the machine has no IMSIC to send messages to");
    }
    let ids = IDS.load(Ordering::Relaxed);
    let number = NEXT_MSI
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |next| {
            (next <= ids).then_some(next + 1)
        })
        .map_err(|_| "every interrupt identity of the IMSIC is taken")?;
    Ok(crate::irq::Msi {
        number,
        address: TARGET_FILE.load(Ordering::Relaxed),
        data: number,
    })
}

/// The page MSIs are written to, which an IOMMU domain must map.
pub(crate) fn msi_doorbell() -> Option<u64> {
    present().then(|| TARGET_FILE.load(Ordering::Relaxed))
}
