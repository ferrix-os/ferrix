//! An NVMe controller asked, before a driver has it, whether its IOMMU is in
//! its way.
//!
//! Firmware's tables say which unit a function is behind, and finding F-156's
//! disk was behind one by the tables and beside it on the bus. So when
//! `devmgr` binds a controller's domain (`device_bind_domain`), the kernel
//! makes the controller fetch one harmless command from a page of the
//! kernel's own that the domain does not map:
//!
//! * the unit refused that read, and nothing was answered: the unit is in the
//!   way, and a driver may have the controller;
//! * the controller answered, or was refused only its answer: it read the
//!   page, so it goes round its unit, whatever the tables say;
//! * neither: nothing was shown.
//!
//! In the last two cases the function's domain is not one that confines it:
//! no register, interrupt or pin of it is given out, and bus mastering is not
//! turned on for a driver, unless the boot carries `ferrix.unisolated`. The
//! answer is given once and holds for the boot.
//!
//! Under `max` a function below a switch that may turn its requests to another
//! device (`iommu::turned`) is held back in the same way, whatever its class,
//! and nothing is asked of it: its unit does not see those requests.
//!
//! What is shown is that a read was refused, not a write. Only this one class
//! is asked: any other function's domain rests on what firmware says and on
//! what virtio offers.

use core::sync::atomic::{AtomicBool, Ordering};

use ferrix_bootinfo::PAGE_SIZE;
use ferrix_nvme_regs::canary::{self, Reached};
use ferrix_nvme_regs::{Clock, Registers as Controller};
use ferrix_pci::capability::{self, ExtendedCapabilities, ID_MSIX, ID_PCI_EXPRESS};
use ferrix_sync::Once;

use super::{COMMAND, COMMAND_BUS_MASTER, ConfigWrites, DeviceNode, msix};
use crate::iommu::canary::{Pages, Refused, Watch};
use crate::iommu::{self, Domain};
use crate::mmio::Mmio;
use crate::{arch, mm, println, sched, timer, vmap};

/// Mass storage, non-volatile memory, NVMe I/O.
const PCI_CLASS_NVME: u32 = 0x01_08_02;
/// The most the whole of it takes, every try included.
const PATIENCE_NANOS: u64 = 15_000_000_000;
/// How often a controller that did as it was told and showed nothing is told
/// again.
const TRIES: u32 = 3;
/// How many times more, a millisecond apart, the unit's records are read when
/// they and the pages say nothing.
const LATE_LOOKS: u32 = 5;
/// The Address Translation Services capability, its control register, and the
/// bit that has the function send addresses its unit does not look at.
const ID_ATS: u16 = 0x000F;
const ATS_CONTROL: u16 = 0x06;
const ATS_ENABLE: u16 = 1 << 15;
/// The Express device status register, and its transactions pending bit.
const EXPRESS_DEVICE_STATUS: u16 = 0x0A;
const TRANSACTIONS_PENDING: u16 = 1 << 5;

/// What a node's controller has shown.
const NOT_ASKED: u8 = 0;
/// Being asked, with no lock held.
const ASKING: u8 = 1;
/// Its unit is in its way.
const SHOWN: u8 = 2;
/// It is not, or that was not shown.
const NOT_SHOWN: u8 = 3;
/// As [`NOT_SHOWN`], and `ferrix.unisolated` admits it all the same.
const EXCUSED: u8 = 4;
/// Its domain is bound and there is nothing to ask of it.
const NOT_ONE: u8 = 5;

/// The two pages, made at boot and kept: the first one's frame.
static FRAMES: Once<Option<u64>> = Once::new();
/// Whether they are in use. One controller is asked at a time, and one that was
/// not seen to stop has them for good, so that nobody is asked after it.
static TAKEN: AtomicBool = AtomicBool::new(false);

/// Set the pages aside, before any program runs.
pub fn init() {
    if super::EXPLICIT_BIND {
        let _ = FRAMES.call_once(|| mm::allocate_frames(1));
    }
}

/// The pages, or why there are none for this controller.
fn take_pages() -> Result<Pages, &'static str> {
    let first = FRAMES
        .get()
        .copied()
        .flatten()
        .ok_or("the kernel has no pages for it")?;
    if TAKEN.swap(true, Ordering::AcqRel) {
        return Err("a controller asked before it has not stopped");
    }
    Ok(Pages {
        command: first * PAGE_SIZE,
        answer: (first + 1) * PAGE_SIZE,
    })
}

/// The controller's registers, mapped for the kernel while it is asked.
struct Window {
    registers: Mmio,
    virt: u64,
}

impl Controller for Window {
    fn read(&self, offset: u32) -> u32 {
        self.registers.read32(u64::from(offset))
    }
    fn write(&mut self, offset: u32, value: u32) {
        self.registers.write32(u64::from(offset), value);
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = vmap::unmap_device(self.virt);
    }
}

/// The kernel's clock, slept on between two looks.
struct Sleeping;

impl Clock for Sleeping {
    fn now_nanos(&self) -> u64 {
        timer::now_nanos()
    }
    fn pause(&mut self, nanos: u64) {
        sched::sleep_for(nanos);
    }
}

/// Why nothing was shown, or what was.
enum Asked {
    Shown,
    GoesRound(&'static str),
    Nothing(&'static str),
}

impl DeviceNode {
    /// Whether the node's controller is one that is asked, and has not shown
    /// that its unit is in its way: nothing of it is a driver's yet, or ever.
    pub fn unproven(&self) -> bool {
        match self.canary.load(Ordering::Acquire) {
            SHOWN | EXCUSED | NOT_ONE => false,
            ASKING | NOT_SHOWN => true,
            _ => self.is_asked() || self.is_turned(),
        }
    }

    /// Whether the node was asked and its domain does not confine it, though
    /// the boot admits it.
    pub fn excused(&self) -> bool {
        self.canary.load(Ordering::Acquire) == EXCUSED
    }

    /// A function whose requests a switch may turn before its unit has them,
    /// under a kernel that gives no driver one.
    fn is_turned(&self) -> bool {
        iommu::TURNED_REFUSED
            && self.explicit_bind()
            && self.pci_function().is_some_and(|_| {
                matches!(self.location, super::Location::Pci(function) if iommu::turned(function))
            })
    }

    /// An NVMe controller behind a unit, under a kernel whose `devmgr` binds.
    fn is_asked(&self) -> bool {
        self.explicit_bind()
            && self
                .pci
                .as_ref()
                .is_some_and(|function| function.class == PCI_CLASS_NVME)
            && self.domain_made().is_some_and(|domain| domain.translated())
    }

    /// Ask the node's controller, if it is one that is asked and was not yet:
    /// its domain is bound, and until this ends nothing of it is given out.
    /// `unisolated` is the boot's `ferrix.unisolated`.
    pub fn ask_canary(&self, unisolated: bool) {
        let turned = self.is_turned();
        let first = if turned || self.is_asked() {
            ASKING
        } else {
            NOT_ONE
        };
        if self
            .canary
            .compare_exchange(NOT_ASKED, first, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
            || first == NOT_ONE
        {
            return;
        }
        let began = timer::now_nanos();
        // Before the pages are taken: what is not asked is to leave them free.
        let asked = if turned {
            Asked::Nothing(
                "a switch above it may turn its requests to another device before its unit",
            )
        } else {
            self.ask_with_pages()
        };
        let took = timer::now_nanos().saturating_sub(began) / 1_000_000;
        let (shown, word, what) = match asked {
            Asked::Shown => (
                true,
                "shown",
                "its unit refused it a page outside its domain",
            ),
            Asked::GoesRound(why) => (false, "GOES ROUND ITS UNIT", why),
            Asked::Nothing(why) => (false, "NOT SHOWN", why),
        };
        let answer = match (shown, unisolated) {
            (true, _) => SHOWN,
            (false, true) => EXCUSED,
            (false, false) => NOT_SHOWN,
        };
        println!(
            "  iommu    canary {}: {word}: {what}; {took} ms",
            self.location,
        );
        self.canary.store(answer, Ordering::Release);
    }

    /// [`DeviceNode::ask_quietly`] with the two pages, given back once the
    /// controller was seen to stop.
    fn ask_with_pages(&self) -> Asked {
        let Some(domain) = self.domain_made() else {
            return Asked::Nothing("it has no domain");
        };
        let pages = match take_pages() {
            Ok(pages) => pages,
            Err(why) => return Asked::Nothing(why),
        };
        let (asked, stopped) = self.ask_quietly(&domain, pages);
        if stopped {
            TAKEN.store(false, Ordering::Release);
        }
        asked
    }

    /// [`DeviceNode::ask`] with the function's MSI-X off, which is on again after
    /// if the kernel had it on.
    fn ask_quietly(&self, domain: &Domain, pages: Pages) -> (Asked, bool) {
        let were_on = match self.messages_off() {
            Ok(were_on) => were_on,
            Err(why) => return (Asked::Nothing(why), true),
        };
        let asked = self.ask(domain, pages);
        if were_on {
            self.messages_on();
        }
        asked
    }

    /// Ask with `pages`: what came of it, and whether the controller was seen
    /// to be done with them.
    fn ask(&self, domain: &Domain, pages: Pages) -> (Asked, bool) {
        let mut window = match self.canary_window() {
            Ok(window) => window,
            Err(why) => return (Asked::Nothing(why), true),
        };
        let mapped = |page| domain.resolve(page).is_some();
        if mapped(pages.command) || mapped(pages.answer) {
            return (Asked::Nothing("its domain maps the kernel's page"), true);
        }
        let until = timer::now_nanos().saturating_add(PATIENCE_NANOS);
        for _ in 0..TRIES {
            fill(pages);
            let Some(watch) = Watch::begin(domain, pages) else {
                return (Asked::Nothing("another controller is being asked"), true);
            };
            let mut kept_off = None;
            let reached = canary::reach(
                &mut window,
                &mut Sleeping,
                pages.command,
                pages.answer,
                until,
                || {
                    kept_off = self.set_bus_master(true).err();
                    kept_off.is_none()
                },
            );
            // Off, read back and nothing on its way: only then is what the
            // pages and the unit say all there will be.
            let done = self.set_bus_master(false).is_ok()
                && self.canary_quiet(until)
                && reached != Reached::Running;
            let refused = late_look(&watch, domain, pages);
            if answered(pages) {
                return (
                    Asked::GoesRound("it answered from a page outside its domain"),
                    done,
                );
            }
            if refused.answer {
                return (Asked::GoesRound("only its answer was refused it"), done);
            }
            if !done {
                return (Asked::Nothing("it was not seen to stop"), false);
            }
            if refused.command {
                return (Asked::Shown, true);
            }
            if reached == Reached::Untold {
                return (
                    Asked::Nothing(kept_off.unwrap_or("it takes no command")),
                    true,
                );
            }
        }
        (
            Asked::Nothing("it neither read the page nor was refused it"),
            true,
        )
    }

    /// Hold the function's MSI-X off while it is asked: the interrupt mask among
    /// the controller's registers is not to be used with it on, which firmware
    /// may have left it. Whether the kernel had turned it on.
    #[allow(clippy::disallowed_methods, reason = "a part of device.rs")]
    fn messages_off(&self) -> Result<bool, &'static str> {
        let mut config = self.config_writes()?;
        let msix = capability::find(&config, ConfigWrites::FUNCTION, ID_MSIX)
            .map_err(|_| "its capabilities do not read")?;
        let Some(msix) = msix else {
            return Ok(false);
        };
        if !msix::hold_off(&mut config, ConfigWrites::FUNCTION, msix.offset) {
            return Err("its MSI-X does not go off");
        }
        // Off is what the register is to read until it is on again.
        Ok(core::mem::take(&mut config.state.msix_on))
    }

    /// Turn on again the MSI-X that [`DeviceNode::messages_off`] found on by the
    /// kernel's own hand: its table is mapped once in a boot, and whoever has a
    /// vector of it next expects it on. Every entry nobody holds is masked.
    #[allow(clippy::disallowed_methods, reason = "a part of device.rs")]
    fn messages_on(&self) {
        if let Ok(mut config) = self.config_writes()
            && let Ok(Some(found)) = capability::find(&config, ConfigWrites::FUNCTION, ID_MSIX)
        {
            msix::turn_on(&mut config, ConfigWrites::FUNCTION, found.offset);
            config.state.msix_on = true;
        }
    }

    /// The controller's registers up to its first doorbell, of a function
    /// whose every access its unit is to look at.
    #[allow(clippy::disallowed_methods, reason = "a part of device.rs")]
    fn canary_window(&self) -> Result<Window, &'static str> {
        if !self.dma_shape().coherent {
            return Err("it does not see the caches");
        }
        {
            let config = self.config_writes()?;
            let ats = ExtendedCapabilities::new(&config, ConfigWrites::FUNCTION)
                .filter_map(Result::ok)
                .find(|capability| capability.id == ID_ATS);
            if ats
                .is_some_and(|ats| config.space.read16(ats.offset + ATS_CONTROL) & ATS_ENABLE != 0)
            {
                return Err("it translates its own addresses");
            }
        }
        self.decode_only()?;
        let bar = self.bars[0]
            .filter(|bar| bar.address != 0 && bar.size >= canary::REGISTER_BYTES)
            .ok_or("its registers have no memory BAR")?;
        let virt = vmap::map_device(bar.address, canary::REGISTER_BYTES)
            .map_err(|_| "its registers could not be mapped")?;
        Ok(Window {
            registers: Mmio::at(virt),
            virt,
        })
    }

    /// Whether the function reads back as no bus master, with none of its
    /// requests unanswered, before `until`.
    #[allow(clippy::disallowed_methods, reason = "a part of device.rs")]
    fn canary_quiet(&self, until: u64) -> bool {
        loop {
            let quiet = self.config_writes().is_ok_and(|config| {
                let off = config.space.read16(COMMAND) & COMMAND_BUS_MASTER == 0;
                let express = capability::find(&config, ConfigWrites::FUNCTION, ID_PCI_EXPRESS);
                off && match express {
                    Ok(Some(express)) => {
                        let status = config.space.read16(express.offset + EXPRESS_DEVICE_STATUS);
                        status & TRANSACTIONS_PENDING == 0
                    }
                    Ok(None) => true,
                    Err(_) => false,
                }
            });
            if quiet || timer::now_nanos() >= until {
                return quiet;
            }
            sched::sleep_for(1_000_000);
        }
    }
}

/// What the unit refused, looked for a little longer while the unit and the
/// pages say nothing: a record may come after the access it is of, and one that
/// comes when nobody waits for it is a stray fault.
fn late_look(watch: &Watch, domain: &Domain, pages: Pages) -> Refused {
    let mut refused = watch.refused(domain);
    for _ in 0..LATE_LOOKS {
        if refused.command || refused.answer || answered(pages) {
            break;
        }
        sched::sleep_for(1_000_000);
        refused = watch.refused(domain);
    }
    refused
}

/// The command in its page, and nothing in the other.
fn fill(pages: Pages) {
    mm::zero_frame(pages.command / PAGE_SIZE);
    mm::zero_frame(pages.answer / PAGE_SIZE);
    let at = mm::direct_map(pages.command) as *mut u32;
    for (index, word) in canary::COMMAND.iter().enumerate() {
        // SAFETY: (DMA) sixteen words at the start of a page that is the
        // kernel's alone while [`TAKEN`] is held and the controller is off.
        unsafe { at.wrapping_add(index).write_volatile(word.to_le()) };
    }
    arch::dma_barrier();
}

/// Whether the controller wrote its answer: any of the completion entry's four
/// words, whose last is never zero.
fn answered(pages: Pages) -> bool {
    arch::dma_barrier();
    let at = mm::direct_map(pages.answer) as *const u32;
    (0..4).any(|index| {
        // SAFETY: (DMA) one of four words at the start of the kernel's page.
        // The controller may be writing it: one aligned access.
        unsafe { at.wrapping_add(index).read_volatile() != 0 }
    })
}
