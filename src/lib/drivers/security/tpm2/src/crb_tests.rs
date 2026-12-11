//! The CRB transport against a model of one locality's registers: the
//! handshake in order, and each way a TPM or its table can be wrong.

extern crate std;

use std::vec;
use std::vec::Vec;

use crate::crb::{
    BIT, CTRL_CANCEL, CTRL_CMD_HADDR, CTRL_CMD_LADDR, CTRL_CMD_SIZE, CTRL_REQ, CTRL_REQ_IDLE,
    CTRL_REQ_READY, CTRL_RSP_HADDR, CTRL_RSP_LADDR, CTRL_RSP_SIZE, CTRL_START, CTRL_STS,
    CTRL_STS_FATAL, Clock, Crb, LOC_CTRL, LOC_CTRL_RELINQUISH, LOC_CTRL_REQUEST, LOC_STATE,
    LOC_STATE_ASSIGNED, LOC_STATE_VALID, LOC_STS, LOC_STS_GRANTED, Registers,
};
use crate::{Error, Tpm, Transport};

/// QEMU's `tpm-crb` base.
const BASE: u64 = 0xFED4_0000;
/// Locality 0's page.
const PAGE: usize = 0x1000;
/// Where QEMU puts the one buffer both ways.
const BUFFER_AT: usize = 0x80;

/// One locality, as a TPM that behaves, unless told otherwise.
struct Model {
    registers: [u32; 0x20],
    memory: Vec<u8>,
    /// Whether a request for the locality is granted.
    grants: bool,
    /// Whether `START` never clears.
    stuck: bool,
    /// Whether the TPM reports a fatal error.
    fatal: bool,
    /// What the TPM answers to a command.
    answer: fn(&[u8]) -> Vec<u8>,
    /// Each write, in order.
    writes: Vec<(usize, u32)>,
}

impl Model {
    fn new(answer: fn(&[u8]) -> Vec<u8>) -> Model {
        let mut model = Model {
            registers: [0; 0x20],
            memory: vec![0; PAGE],
            grants: true,
            stuck: false,
            fatal: false,
            answer,
            writes: Vec::new(),
        };
        model.set(LOC_STATE, LOC_STATE_VALID);
        model.place(BASE + BUFFER_AT as u64, 0xF80);
        model
    }

    fn set(&mut self, offset: usize, value: u32) {
        self.registers[offset / 4] = value;
    }

    /// Both buffers at physical `address`, `size` bytes.
    fn place(&mut self, address: u64, size: u32) {
        self.set(CTRL_CMD_LADDR, address as u32);
        self.set(CTRL_CMD_HADDR, (address >> 32) as u32);
        self.set(CTRL_CMD_SIZE, size);
        self.set(CTRL_RSP_LADDR, address as u32);
        self.set(CTRL_RSP_HADDR, (address >> 32) as u32);
        self.set(CTRL_RSP_SIZE, size);
    }
}

impl Registers for Model {
    fn read(&mut self, offset: usize) -> u32 {
        self.registers[offset / 4]
    }

    fn write(&mut self, offset: usize, value: u32) {
        self.writes.push((offset, value));
        match (offset, value) {
            (LOC_CTRL, LOC_CTRL_REQUEST) if self.grants => {
                self.set(LOC_STATE, LOC_STATE_VALID | LOC_STATE_ASSIGNED);
                self.set(LOC_STS, LOC_STS_GRANTED);
            }
            (LOC_CTRL, LOC_CTRL_RELINQUISH) => {
                self.set(LOC_STATE, LOC_STATE_VALID);
                self.set(LOC_STS, 0);
            }
            (CTRL_REQ, _) => {
                self.set(CTRL_REQ, 0);
                if self.fatal {
                    self.set(CTRL_STS, CTRL_STS_FATAL);
                }
            }
            (CTRL_START, BIT) if self.stuck => self.set(CTRL_START, BIT),
            (CTRL_START, BIT) => {
                let size = u32::from_be_bytes(
                    self.memory[BUFFER_AT + 2..BUFFER_AT + 6]
                        .try_into()
                        .unwrap(),
                );
                let command = self.memory[BUFFER_AT..BUFFER_AT + size as usize].to_vec();
                let answer = (self.answer)(&command);
                self.memory[BUFFER_AT..BUFFER_AT + answer.len()].copy_from_slice(&answer);
                self.set(CTRL_START, 0);
            }
            (CTRL_CANCEL, BIT) => self.set(CTRL_START, 0),
            _ => {}
        }
    }

    fn copy_out(&mut self, offset: usize, out: &mut [u8]) {
        out.copy_from_slice(&self.memory[offset..offset + out.len()]);
    }

    fn copy_in(&mut self, offset: usize, bytes: &[u8]) {
        self.memory[offset..offset + bytes.len()].copy_from_slice(bytes);
    }
}

/// A clock a millisecond further on at every look.
#[derive(Default)]
struct Ticks(u64);

impl Clock for Ticks {
    fn now(&mut self) -> u64 {
        self.0 += 1_000_000;
        self.0
    }

    fn pause(&mut self) {}
}

/// `TPM2_GetRandom`'s answer: the bytes asked for, each 0x5A.
fn random_answer(command: &[u8]) -> Vec<u8> {
    let count = usize::from(u16::from_be_bytes([command[10], command[11]]));
    let mut out = Vec::new();
    out.extend_from_slice(&0x8001_u16.to_be_bytes());
    out.extend_from_slice(&u32::try_from(12 + count).unwrap().to_be_bytes());
    out.extend_from_slice(&0_u32.to_be_bytes());
    out.extend_from_slice(&u16::try_from(count).unwrap().to_be_bytes());
    out.extend(core::iter::repeat_n(0x5A, count));
    out
}

/// An answer whose size field claims more than the buffer holds.
fn oversized_answer(_: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&0x8001_u16.to_be_bytes());
    out.extend_from_slice(&0x1_0000_u32.to_be_bytes());
    out.extend_from_slice(&0_u32.to_be_bytes());
    out
}

fn crb(model: Model) -> Crb<Model, Ticks> {
    Crb::new(model, Ticks::default(), BASE, PAGE)
}

/// What the transport left the model with.
fn model_of(crb: Crb<Model, Ticks>) -> Model {
    crb.into_parts().0
}

#[test]
fn a_command_goes_through_the_handshake_in_order_and_the_locality_is_given_back() {
    let mut tpm = Tpm::new(crb(Model::new(random_answer)));
    let mut out = [0_u8; 40];
    tpm.random(&mut out).unwrap();
    assert!(out.iter().all(|&byte| byte == 0x5A));
    let model = model_of(tpm.into_transport());
    let order: Vec<(usize, u32)> = model.writes.iter().copied().take(5).collect();
    assert_eq!(
        order,
        [
            (LOC_CTRL, LOC_CTRL_REQUEST),
            (CTRL_REQ, CTRL_REQ_READY),
            (CTRL_START, BIT),
            (CTRL_REQ, CTRL_REQ_IDLE),
            (LOC_CTRL, LOC_CTRL_RELINQUISH),
        ]
    );
    assert_eq!(model.registers[LOC_STS / 4], 0, "locality 0 given back");
}

#[test]
fn a_buffer_outside_the_aperture_is_refused_and_nothing_is_started() {
    for (address, size) in [
        (BASE - 0x1000, 0x100),
        (BASE + 0x40, 0x100),
        (BASE + 0x80, 0x1000),
        (BASE + 0x2000, 0x80),
    ] {
        let mut model = Model::new(random_answer);
        model.place(address, size);
        let mut transport = crb(model);
        let mut response = [0_u8; 64];
        let command = [0x80, 1, 0, 0, 0, 12, 0, 0, 1, 0x7B, 0, 8];
        assert_eq!(
            transport.execute(&command, &mut response),
            Err(Error::Refused)
        );
        let model = model_of(transport);
        assert!(!model.writes.contains(&(CTRL_START, BIT)), "{address:#x}");
        assert_eq!(model.writes.last(), Some(&(LOC_CTRL, LOC_CTRL_RELINQUISH)));
    }
}

#[test]
fn a_command_that_never_ends_is_cancelled_within_its_bound() {
    let mut model = Model::new(random_answer);
    model.stuck = true;
    let mut transport = crb(model);
    let mut response = [0_u8; 64];
    let command = [0x80, 1, 0, 0, 0, 12, 0, 0, 1, 0x7B, 0, 8];
    assert_eq!(
        transport.execute(&command, &mut response),
        Err(Error::Transport)
    );
    let model = model_of(transport);
    let cancels: Vec<u32> = model
        .writes
        .iter()
        .filter(|(offset, _)| *offset == CTRL_CANCEL)
        .map(|&(_, value)| value)
        .collect();
    assert_eq!(cancels, [BIT, 0]);
}

#[test]
fn a_response_longer_than_its_buffer_is_malformed() {
    let mut transport = crb(Model::new(oversized_answer));
    let mut response = [0_u8; 64];
    let command = [0x80, 1, 0, 0, 0, 12, 0, 0, 1, 0x7B, 0, 8];
    assert_eq!(
        transport.execute(&command, &mut response),
        Err(Error::Malformed)
    );
}

#[test]
fn no_locality_or_a_fatal_tpm_is_a_transport_failure() {
    let command = [0x80, 1, 0, 0, 0, 12, 0, 0, 1, 0x7B, 0, 8];
    let mut response = [0_u8; 64];
    let mut refused = Model::new(random_answer);
    refused.grants = false;
    assert_eq!(
        crb(refused).execute(&command, &mut response),
        Err(Error::Transport)
    );
    let mut fatal = Model::new(random_answer);
    fatal.fatal = true;
    assert_eq!(
        crb(fatal).execute(&command, &mut response),
        Err(Error::Transport)
    );
}

#[test]
fn a_command_longer_than_the_buffer_is_too_long() {
    let mut model = Model::new(random_answer);
    model.place(BASE + 0x80, 0x10);
    let mut response = [0_u8; 64];
    let command = [0_u8; 0x11];
    assert_eq!(
        crb(model).execute(&command, &mut response),
        Err(Error::TooLong)
    );
}
