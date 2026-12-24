//! The canary's steps against the model's controller.

use super::Rig;
use super::model::{FakeClock, Regs};
use crate::command::{self, Command};
use crate::regs;
use ferrix_nvme_regs::canary::{self, FETCH_NANOS, Reached};
use std::rc::Rc;
use std::vec::Vec;

const COMMAND_PAGE: u64 = 0x5000_0000;
const ANSWER_PAGE: u64 = 0x6000_0000;
/// The caller's deadline, from a clock that starts at 1.
const UNTIL: u64 = 15_000_000_000;

fn command_bytes() -> Vec<u8> {
    canary::COMMAND
        .iter()
        .flat_map(|word| word.to_le_bytes())
        .collect()
}

/// The words the kernel writes are the command the driver's own encoder makes.
#[test]
fn the_command_is_get_features() {
    let wanted = Command::get_feature(command::FEATURE_QUEUES);
    assert_eq!(command_bytes(), wanted.0);
}

/// The command where the kernel puts it, the controller made to fetch it.
fn reach(rig: &Rig) -> Reached {
    reach_with(rig, || true)
}

/// [`reach`], with `master` as what lets the controller to memory.
fn reach_with(rig: &Rig, master: impl FnOnce() -> bool) -> Reached {
    for (offset, byte) in command_bytes().iter().enumerate() {
        rig.model
            .borrow_mut()
            .write_byte(COMMAND_PAGE + offset as u64, *byte);
    }
    canary::reach(
        &mut Regs(Rc::clone(&rig.model)),
        &mut FakeClock(Rc::clone(&rig.clock)),
        COMMAND_PAGE,
        ANSWER_PAGE,
        UNTIL,
        master,
    )
}

fn answered(rig: &Rig) -> bool {
    let mut model = rig.model.borrow_mut();
    (0..16).any(|at| model.read_byte(ANSWER_PAGE + at) != 0)
}

/// With nothing in the way the controller answers into the second page, and
/// the one command it saw changes nothing.
#[test]
fn a_controller_let_through_answers() {
    let rig = Rig::new(64, 9);
    assert_eq!(reach(&rig), Reached::Told);
    assert!(answered(&rig));
    let model = rig.model.borrow();
    assert_eq!(model.seen.len(), 1);
    assert_eq!(model.admin_seen(command::ADMIN_GET_FEATURES).len(), 1);
    assert_eq!(model.cc & regs::CC_ENABLE, 0);
    assert_eq!(model.csts & regs::CSTS_READY, 0);
}

/// Refused the first page it fails, which ends the wait at once: a boot whose
/// unit works does not wait for an answer that never comes.
#[test]
fn a_controller_refused_answers_nothing_and_is_quick() {
    let rig = Rig::new(64, 9);
    rig.model.borrow_mut().refused.push(COMMAND_PAGE);
    let began = rig.clock.get();
    assert_eq!(reach(&rig), Reached::Told);
    assert!(!answered(&rig));
    assert!(rig.clock.get() - began < FETCH_NANOS);
    assert!(rig.model.borrow().seen.is_empty());
    assert_eq!(rig.model.borrow().cc & regs::CC_ENABLE, 0);
}

/// `CAP.TO` may ask for two minutes; nothing waits past the caller's deadline.
/// Its `CSTS.RDY` was never one, so that it is zero shows no stop: the pages
/// are the controller's yet.
#[test]
fn a_controller_that_never_gets_ready_is_not_said_to_have_stopped() {
    let rig = Rig::new(64, 9);
    {
        let mut model = rig.model.borrow_mut();
        model.stuck = true;
        model.cap |= 0xFF << 24;
    }
    assert_eq!(reach(&rig), Reached::Running);
    assert!(rig.clock.get() <= UNTIL + 2_000_000);
}

/// One that was left running and does not stop may use the pages yet, and is
/// told nothing.
#[test]
fn a_controller_that_does_not_stop_is_said_to_run() {
    let rig = Rig::new(64, 9);
    {
        let mut model = rig.model.borrow_mut();
        model.cc = regs::CC_ENABLE;
        model.csts = regs::CSTS_READY;
        model.stuck = true;
    }
    assert_eq!(reach(&rig), Reached::Running);
    assert_eq!(rig.model.borrow().asq, 0);
}

/// Firmware's controller, enabled over firmware's queues: it is let to memory
/// only once it is stopped, and before it is told of the kernel's pages.
#[test]
fn a_controller_left_enabled_is_stopped_before_it_reaches_memory() {
    let rig = Rig::new(64, 9);
    {
        let mut model = rig.model.borrow_mut();
        model.cc = regs::CC_ENABLE;
        model.csts = regs::CSTS_READY;
    }
    let mut let_go = 0;
    let reached = reach_with(&rig, || {
        let model = rig.model.borrow();
        assert_eq!(model.cc & regs::CC_ENABLE, 0);
        assert_eq!(model.csts & regs::CSTS_READY, 0);
        assert_eq!(model.asq, 0);
        let_go += 1;
        true
    });
    assert_eq!(reached, Reached::Told);
    assert_eq!(let_go, 1);
}

/// One that does not stop is never let to memory.
#[test]
fn a_controller_that_does_not_stop_never_reaches_memory() {
    let rig = Rig::new(64, 9);
    {
        let mut model = rig.model.borrow_mut();
        model.cc = regs::CC_ENABLE;
        model.csts = regs::CSTS_READY;
        model.stuck = true;
    }
    let reached = reach_with(&rig, || panic!("let to memory while it runs"));
    assert_eq!(reached, Reached::Running);
}

/// Not let to memory, it is told nothing.
#[test]
fn a_controller_kept_from_memory_is_told_nothing() {
    let rig = Rig::new(64, 9);
    assert_eq!(reach_with(&rig, || false), Reached::Untold);
    assert_eq!(rig.model.borrow().asq, 0);
    assert_eq!(rig.model.borrow().cc & regs::CC_ENABLE, 0);
}

#[test]
fn a_controller_that_left_the_bus_is_told_nothing() {
    let rig = Rig::new(64, 9);
    rig.model.borrow_mut().gone = true;
    assert_eq!(reach(&rig), Reached::Untold);
}
