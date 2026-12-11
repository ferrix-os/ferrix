//! The Command Response Buffer interface (TCG PC Client Platform TPM Profile,
//! the CRB registers of one locality), as a [`Transport`]: locality 0 only
//! (`TPM-SEALED-KEYS.md` §4, ledger 11632 T4), every wait bounded, and the
//! command and response buffers the TPM names checked to lie inside the
//! aperture the service was handed before a byte goes through them.
//!
//! The registers are reached through [`Registers`], so that the service maps
//! the device's aperture and a host test drives a model of it.

use crate::{Error, Transport};

/// `TPM_LOC_STATE_0`.
pub const LOC_STATE: usize = 0x00;
/// `TPM_LOC_CTRL_0`.
pub const LOC_CTRL: usize = 0x08;
/// `TPM_LOC_STS_0`.
pub const LOC_STS: usize = 0x0C;
/// `TPM_CRB_CTRL_REQ_0`.
pub const CTRL_REQ: usize = 0x40;
/// `TPM_CRB_CTRL_STS_0`.
pub const CTRL_STS: usize = 0x44;
/// `TPM_CRB_CTRL_CANCEL_0`.
pub const CTRL_CANCEL: usize = 0x48;
/// `TPM_CRB_CTRL_START_0`.
pub const CTRL_START: usize = 0x4C;
/// `TPM_CRB_CTRL_CMD_SIZE_0`.
pub const CTRL_CMD_SIZE: usize = 0x58;
/// `TPM_CRB_CTRL_CMD_LADDR_0`.
pub const CTRL_CMD_LADDR: usize = 0x5C;
/// `TPM_CRB_CTRL_CMD_HADDR_0`.
pub const CTRL_CMD_HADDR: usize = 0x60;
/// `TPM_CRB_CTRL_RSP_SIZE_0`.
pub const CTRL_RSP_SIZE: usize = 0x64;
/// `TPM_CRB_CTRL_RSP_ADDR_0`, low word.
pub const CTRL_RSP_LADDR: usize = 0x68;
/// `TPM_CRB_CTRL_RSP_ADDR_0`, high word.
pub const CTRL_RSP_HADDR: usize = 0x6C;

/// `LOC_STATE.locAssigned`: a locality is assigned.
pub const LOC_STATE_ASSIGNED: u32 = 1 << 1;
/// `LOC_STATE.activeLocality`, three bits.
pub const LOC_STATE_ACTIVE_MASK: u32 = 0b111 << 2;
/// `LOC_STATE.tpmRegValidSts`: the other bits mean something.
pub const LOC_STATE_VALID: u32 = 1 << 7;
/// `LOC_CTRL.requestAccess`.
pub const LOC_CTRL_REQUEST: u32 = 1 << 0;
/// `LOC_CTRL.relinquish`.
pub const LOC_CTRL_RELINQUISH: u32 = 1 << 1;
/// `LOC_STS.Granted`.
pub const LOC_STS_GRANTED: u32 = 1 << 0;
/// `CTRL_REQ.cmdReady`.
pub const CTRL_REQ_READY: u32 = 1 << 0;
/// `CTRL_REQ.goIdle`.
pub const CTRL_REQ_IDLE: u32 = 1 << 1;
/// `CTRL_STS.tpmSts`: a fatal error; the TPM needs a reset.
pub const CTRL_STS_FATAL: u32 = 1 << 0;
/// `CTRL_START` and `CTRL_CANCEL`'s one bit.
pub const BIT: u32 = 1;

/// How long a locality's grant, a ready or an idle may take: TCG's
/// `TIMEOUT_C`, 750 ms, with room.
pub const STEP_NANOS: u64 = 1_000_000_000;
/// How long one command may take: TCG gives the longest commands (a key's
/// creation on a slow TPM) minutes, and a firmware TPM is not fast.
pub const COMMAND_NANOS: u64 = 120_000_000_000;

/// A locality's registers and the buffers inside the aperture.
pub trait Registers {
    /// The 32-bit register at `offset` from the aperture's base.
    fn read(&mut self, offset: usize) -> u32;
    /// Write the 32-bit register at `offset`.
    fn write(&mut self, offset: usize, value: u32);
    /// Copy `out.len()` bytes from `offset` in the aperture.
    fn copy_out(&mut self, offset: usize, out: &mut [u8]);
    /// Copy `bytes` to `offset` in the aperture.
    fn copy_in(&mut self, offset: usize, bytes: &[u8]);
}

/// Nanoseconds from any fixed start, and a pause between two looks.
pub trait Clock {
    /// Now.
    fn now(&mut self) -> u64;
    /// Wait a little before looking again.
    fn pause(&mut self);
}

/// Where a buffer lies, as offsets into the aperture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Buffer {
    /// Its offset from the aperture's base.
    offset: usize,
    /// Its bytes.
    size: usize,
}

/// A TPM's CRB interface at physical `base`, `length` bytes mapped.
#[derive(Debug)]
pub struct Crb<R, C> {
    /// The registers.
    registers: R,
    /// The clock the waits are bounded by.
    clock: C,
    /// The aperture's physical address.
    base: u64,
    /// The aperture's bytes.
    length: usize,
}

impl<R: Registers, C: Clock> Crb<R, C> {
    /// The interface whose locality-0 registers start the aperture at
    /// physical `base`, `length` bytes.
    pub fn new(registers: R, clock: C, base: u64, length: usize) -> Self {
        Crb {
            registers,
            clock,
            base,
            length,
        }
    }

    /// The registers and the clock back.
    pub fn into_parts(self) -> (R, C) {
        (self.registers, self.clock)
    }

    /// Wait until `done` holds of the register at `offset`, at most `nanos`.
    fn wait(&mut self, offset: usize, nanos: u64, done: impl Fn(u32) -> bool) -> Result<(), Error> {
        let until = self.clock.now().saturating_add(nanos);
        loop {
            if done(self.registers.read(offset)) {
                return Ok(());
            }
            if self.clock.now() > until {
                return Err(Error::Transport);
            }
            self.clock.pause();
        }
    }

    /// The buffer at physical `address`, `size` bytes, if it lies whole in
    /// the aperture and past the registers.
    fn inside(&self, address: u64, size: u32) -> Option<Buffer> {
        let offset = usize::try_from(address.checked_sub(self.base)?).ok()?;
        let size = usize::try_from(size).ok()?;
        let end = offset.checked_add(size)?;
        (offset >= CTRL_RSP_HADDR + 4 && size >= 10 && end <= self.length)
            .then_some(Buffer { offset, size })
    }

    /// The command and response buffers the TPM names, checked.
    fn buffers(&mut self) -> Result<(Buffer, Buffer), Error> {
        let command_address = (u64::from(self.registers.read(CTRL_CMD_HADDR)) << 32)
            | u64::from(self.registers.read(CTRL_CMD_LADDR));
        let command_size = self.registers.read(CTRL_CMD_SIZE);
        let response_address = (u64::from(self.registers.read(CTRL_RSP_HADDR)) << 32)
            | u64::from(self.registers.read(CTRL_RSP_LADDR));
        let response_size = self.registers.read(CTRL_RSP_SIZE);
        let command = self
            .inside(command_address, command_size)
            .ok_or(Error::Refused)?;
        let response = self
            .inside(response_address, response_size)
            .ok_or(Error::Refused)?;
        Ok((command, response))
    }

    /// Locality 0, granted.
    fn request_locality(&mut self) -> Result<(), Error> {
        self.registers.write(LOC_CTRL, LOC_CTRL_REQUEST);
        self.wait(LOC_STATE, STEP_NANOS, |state| {
            state & LOC_STATE_VALID != 0
                && state & LOC_STATE_ASSIGNED != 0
                && state & LOC_STATE_ACTIVE_MASK == 0
        })?;
        if self.registers.read(LOC_STS) & LOC_STS_GRANTED == 0 {
            return Err(Error::Transport);
        }
        Ok(())
    }

    /// The command sent and its response read, with locality 0 held.
    fn exchange(&mut self, command: &[u8], response: &mut [u8]) -> Result<usize, Error> {
        if self.registers.read(CTRL_STS) & CTRL_STS_FATAL != 0 {
            return Err(Error::Transport);
        }
        self.registers.write(CTRL_REQ, CTRL_REQ_READY);
        self.wait(CTRL_REQ, STEP_NANOS, |request| {
            request & CTRL_REQ_READY == 0
        })?;
        let (command_buffer, response_buffer) = self.buffers()?;
        if command.len() > command_buffer.size {
            return Err(Error::TooLong);
        }
        self.registers.copy_in(command_buffer.offset, command);
        self.registers.write(CTRL_START, BIT);
        if self
            .wait(CTRL_START, COMMAND_NANOS, |start| start & BIT == 0)
            .is_err()
        {
            self.registers.write(CTRL_CANCEL, BIT);
            let _ = self.wait(CTRL_START, STEP_NANOS, |start| start & BIT == 0);
            self.registers.write(CTRL_CANCEL, 0);
            return Err(Error::Transport);
        }
        if self.registers.read(CTRL_STS) & CTRL_STS_FATAL != 0 {
            return Err(Error::Transport);
        }
        let mut header = [0_u8; 10];
        self.registers.copy_out(response_buffer.offset, &mut header);
        let [_, _, s0, s1, s2, s3, ..] = header;
        let size =
            usize::try_from(u32::from_be_bytes([s0, s1, s2, s3])).map_err(|_| Error::Malformed)?;
        if size < header.len() || size > response_buffer.size {
            return Err(Error::Malformed);
        }
        let whole = response.get_mut(..size).ok_or(Error::Transport)?;
        self.registers.copy_out(response_buffer.offset, whole);
        Ok(size)
    }
}

impl<R: Registers, C: Clock> Transport for Crb<R, C> {
    fn execute(&mut self, command: &[u8], response: &mut [u8]) -> Result<usize, Error> {
        if let Err(why) = self.request_locality() {
            self.registers.write(LOC_CTRL, LOC_CTRL_RELINQUISH);
            return Err(why);
        }
        let answered = self.exchange(command, response);
        self.registers.write(CTRL_REQ, CTRL_REQ_IDLE);
        let idle = self.wait(CTRL_REQ, STEP_NANOS, |request| request & CTRL_REQ_IDLE == 0);
        self.registers.write(LOC_CTRL, LOC_CTRL_RELINQUISH);
        let length = answered?;
        idle.map(|()| length)
    }
}
