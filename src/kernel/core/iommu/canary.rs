//! The one access a canary probe is waiting to see refused.
//!
//! A unit can say it translates a function's DMA and be gone round: finding
//! F-156's disk was behind a unit by the tables and beside it on the bus.
//! A canary probe asks the device itself. It is given two of the kernel's own
//! pages at their physical address, which its domain does not map, and is made
//! to use them. A unit that is in the way refuses the access and records the
//! stream and the page; one that is not lets the device through, and the page
//! shows it.
//!
//! What is here is the first half: which stream and pages are waited for, and
//! whether a unit has refused one of them. The slot is fixed and there is one,
//! so a probe needs no memory and the end of a boot has nothing to clean up. A
//! second probe is refused while one waits.
//!
//! Nobody's faults are cleared for it. Every fault is read as it always was,
//! by whoever reads the unit, and passes [`noted`] on the way: a fault of the
//! probe's is noted here and is not stray, and any other still counts.

use crate::println;
use crate::sync::SpinLock;

use super::{Cause, Domain, Fault};

/// The two pages of a probe, by their physical address.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pages {
    /// Where the device's command waits: it can only read this one.
    pub(crate) command: u64,
    /// Where it would write its answer, once it has read the command.
    pub(crate) answer: u64,
}

/// What a unit has refused the device so far.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) struct Refused {
    /// The read of the command: the unit is in the way.
    pub(crate) command: bool,
    /// The write of its answer. It got as far as having one, so it has read the
    /// command: the unit was not in the way of that.
    pub(crate) answer: bool,
}

/// The most records one look reads: what [`Domain::clear_faults`] is bounded
/// by, so a device faulting without end cannot keep the caller.
const MOST_READ: usize = 256;

/// The accesses waited for.
#[derive(Clone, Copy)]
struct Awaited {
    /// The stream the unit knows the device by.
    stream: u32,
    /// The pages.
    pages: Pages,
    /// What the unit has refused the stream of them.
    refused: Refused,
}

/// The one slot.
static AWAITED: SpinLock<Option<Awaited>> = SpinLock::new(None);

/// The slot, held for one device's probe. Dropping it empties the slot: a
/// fault that comes later is stray, so it is dropped only once the device was
/// reset.
#[derive(Debug)]
pub(crate) struct Watch {
    /// Kept private, so that a watch comes only from [`Watch::begin`].
    _held: (),
}

impl Watch {
    /// Wait for the unit to refuse `domain`'s device one of `pages`. What the
    /// unit holds already is read first, and counted as it always is, so that
    /// its records have room.
    ///
    /// `None` when no unit translates the domain, or another probe waits.
    pub(crate) fn begin(domain: &Domain, pages: Pages) -> Option<Watch> {
        let stream = domain.stream()?;
        read_all(domain);
        {
            let mut awaited = AWAITED.lock();
            if awaited.is_some() {
                return None;
            }
            *awaited = Some(Awaited {
                stream,
                pages,
                refused: Refused::default(),
            });
        }
        // Said before the device is told anything: `xtask` holds every fault
        // the emulated unit traces over a whole run to these lines.
        for page in [pages.command, pages.answer] {
            println!(
                "  iommu    stream {stream:#x} is made to reach page {page:#x} outside its domain, \
                 on purpose"
            );
        }
        Some(Watch { _held: () })
    }

    /// What the unit has refused the device of the pages, its records read
    /// first.
    pub(crate) fn refused(&self, domain: &Domain) -> Refused {
        read_all(domain);
        AWAITED
            .lock()
            .map_or(Refused::default(), |awaited| awaited.refused)
    }
}

/// Read every record `domain`'s unit holds, as many as a look may.
fn read_all(domain: &Domain) {
    for _ in 0..MOST_READ {
        if domain.take_fault().is_none() {
            return;
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        *AWAITED.lock() = None;
    }
}

/// Whether `fault` is of a probe that waits, noted if it is.
///
/// An overflow whose full record held the probe's access is the probe's too,
/// as for the out-of-domain check ([`super::provoked`]), but shows nothing:
/// only a refused access does.
///
/// Which page tells the read of the command from the write of the answer, and
/// not the record's word for which it was: the device writes nothing to the
/// first page, and QEMU 9.2.4's RISC-V IOMMU calls a refused read a write.
pub(super) fn noted(fault: Fault) -> bool {
    let mut slot = AWAITED.lock();
    let Some(awaited) = slot.as_mut() else {
        return false;
    };
    let command = fault.page == awaited.pages.command;
    if fault.stream != awaited.stream || !(command || fault.page == awaited.pages.answer) {
        return false;
    }
    match fault.cause {
        Cause::Access if command => awaited.refused.command = true,
        Cause::Access => awaited.refused.answer = true,
        Cause::Overflow => {}
        _ => return false,
    }
    true
}
