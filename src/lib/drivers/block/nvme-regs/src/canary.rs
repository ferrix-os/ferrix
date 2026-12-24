//! A controller made to fetch one command from pages it may not reach.
//!
//! Before a driver is given a controller, the kernel wants to see that the
//! unit the controller is said to be behind stands in its way
//! (`src/kernel/core/iommu/canary.rs`). It makes two pages the controller's
//! domain does not map, and puts one harmless admin command ([`COMMAND`]) in
//! the first. [`reach`] then tells the controller that these are its admin
//! queues, and that a command waits in them.
//!
//! What came of it is not answered here: the controller's registers are the
//! controller's word. The kernel reads its own pages and the unit's records.
//! This only waits until there is something to read, and sees the controller
//! stopped.

use crate::regs::{self, Capabilities};
use crate::{Clock, Registers};

/// How long the controller is given to fetch the command and answer it: long
/// past what a drive takes for a feature it holds in a register, and spent in
/// full only by one that neither answers nor fails.
pub const FETCH_NANOS: u64 = 100_000_000;

/// The wait between two looks at the status.
const POLL_NANOS: u64 = 1_000_000;

/// Entries in each queue: the fewest the specification allows.
const ENTRIES: u32 = 2;

/// Bytes of the first BAR that [`reach`] uses: up to the first doorbell's end.
pub const REGISTER_BYTES: u64 = regs::DOORBELLS as u64 + 4;

/// The command that waits in the first page, as its sixteen words: Get
/// Features (0Ah) for the number of queues (07h). It changes nothing, takes no
/// data, and its answer is one completion entry in the second page.
pub const COMMAND: [u32; 16] = [0x0A, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x07, 0, 0, 0, 0, 0];

/// How far the controller was brought.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reached {
    /// It was told of the command and waited for, and was seen to stop.
    Told,
    /// It was told nothing, and is stopped: nothing answers, it takes no 4 KiB
    /// pages, or it was not let to memory.
    Untold,
    /// It was not seen to stop, so it may use the pages yet: it stayed ready,
    /// or was enabled and never got ready, whose status then says nothing.
    Running,
}

/// Tell the controller that its admin queues are the pages at `submission`
/// and `completion`, and that one command waits, all before `until`.
///
/// `master` lets the controller read and write memory, and says whether it did.
/// It is called once the controller is seen stopped and no sooner: one that
/// firmware left enabled still holds firmware's queues, over memory that is
/// somebody else's by now.
pub fn reach<R: Registers, C: Clock>(
    regs: &mut R,
    clock: &mut C,
    submission: u64,
    completion: u64,
    until: u64,
    master: impl FnOnce() -> bool,
) -> Reached {
    let low = regs.read(regs::CAP);
    let high = regs.read(regs::CAP + 4);
    if low == regs::GONE && high == regs::GONE {
        return Reached::Untold;
    }
    let capabilities = Capabilities(u64::from(low) | (u64::from(high) << 32));
    if !stop(regs, clock, until) {
        return Reached::Running;
    }
    if !capabilities.nvm_command_set() || capabilities.min_page_shift() > regs::PAGE_SHIFT {
        return Reached::Untold;
    }
    if !master() {
        return Reached::Untold;
    }
    // Nobody is there to take an interrupt, and its MSI-X is off.
    regs.write(regs::INTMS, u32::MAX);
    let last = ENTRIES - 1;
    regs.write(regs::AQA, (last << 16) | last);
    regs.write(regs::ASQ, submission as u32);
    regs.write(regs::ASQ + 4, (submission >> 32) as u32);
    regs.write(regs::ACQ, completion as u32);
    regs.write(regs::ACQ + 4, (completion >> 32) as u32);
    let config = regs::CC_IOSQES | regs::CC_IOCQES;
    regs.write(regs::CC, config);
    regs.write(regs::CC, config | regs::CC_ENABLE);
    let ready = clock
        .now_nanos()
        .saturating_add(capabilities.ready_timeout_nanos())
        .min(until);
    let ready = wait(regs, clock, ready, |status| status & regs::CSTS_READY != 0);
    if ready {
        regs.write(regs::sq_doorbell(0, capabilities.doorbell_stride()), 1);
        let fetched = clock.now_nanos().saturating_add(FETCH_NANOS).min(until);
        let _ = wait(regs, clock, fetched, |status| {
            status & regs::CSTS_FATAL != 0
        });
    }
    // Stopped either way, but only ready read as one and then as zero shows it.
    let stopped = stop(regs, clock, until);
    if ready && stopped {
        Reached::Told
    } else {
        Reached::Running
    }
}

/// Clear `CC.EN`, and whether `CSTS.RDY` is zero in time.
fn stop<R: Registers, C: Clock>(regs: &mut R, clock: &mut C, until: u64) -> bool {
    let config = regs.read(regs::CC);
    if config & regs::CC_ENABLE != 0 {
        regs.write(regs::CC, config & !(regs::CC_ENABLE | regs::CC_SHN_MASK));
    }
    wait(regs, clock, until, |status| status & regs::CSTS_READY == 0)
}

/// Look at `CSTS` until `wanted` holds or it is `until`. A controller that
/// left the bus holds nothing.
fn wait<R: Registers, C: Clock>(
    regs: &R,
    clock: &mut C,
    until: u64,
    wanted: impl Fn(u32) -> bool,
) -> bool {
    loop {
        let status = regs.read(regs::CSTS);
        if status == regs::GONE {
            return false;
        }
        if wanted(status) {
            return true;
        }
        if clock.now_nanos() >= until {
            return false;
        }
        clock.pause(POLL_NANOS);
    }
}
