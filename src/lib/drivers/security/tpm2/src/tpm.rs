//! The operations a TPM service offers, each a fixed sequence of the subset's
//! commands, and every transient object and session it makes flushed again on
//! every path, so that a failure leaves the TPM as it found it.

use crate::commands::{self, PRIVATE_MOST, PUBLIC_MOST};
use crate::{
    DIGEST, Error, MAX_SEALED, NONCE, PERMANENT_OWNER_AUTH_SET, PERSISTENT_OWNER, Pcrs, SE_POLICY,
    SE_TRIAL, is_handle_error,
};

/// The bytes of a command or a response this crate handles: more than any
/// command of the subset needs, and less than a CRB buffer's 3968.
const BUFFER: usize = 2048;
/// The most random bytes one `TPM2_GetRandom` is asked for: a SHA-256's
/// length, which every TPM answers whole.
const RANDOM_STEP: usize = DIGEST;

/// How commands reach the TPM and responses come back.
pub trait Transport {
    /// Send `command`, wait for the TPM's response, copy it into `response`,
    /// and answer its length. A response longer than `response` is
    /// [`Error::Transport`].
    fn execute(&mut self, command: &[u8], response: &mut [u8]) -> Result<usize, Error>;
}

/// A TPM, through a transport, with the buffers its commands use.
#[derive(Debug)]
pub struct Tpm<T> {
    /// The transport.
    transport: T,
    /// The command being sent.
    command: [u8; BUFFER],
    /// The last response.
    response: [u8; BUFFER],
}

impl<T: Transport> Tpm<T> {
    /// A TPM reached through `transport`.
    pub fn new(transport: T) -> Self {
        Tpm {
            transport,
            command: [0; BUFFER],
            response: [0; BUFFER],
        }
    }

    /// The transport back.
    pub fn into_transport(self) -> T {
        self.transport
    }

    /// Build a command with `build`, send it, and answer the response.
    fn run(
        &mut self,
        build: impl FnOnce(&mut [u8]) -> Result<usize, Error>,
    ) -> Result<&[u8], Error> {
        let length = build(&mut self.command)?;
        let command = self.command.get(..length).ok_or(Error::TooLong)?;
        let got = self.transport.execute(command, &mut self.response)?;
        self.response.get(..got).ok_or(Error::Transport)
    }

    /// Flush a transient object or session, whatever comes of it: on a path
    /// that has already failed, the first failure is the one to answer.
    fn flush(&mut self, handle: u32) {
        let _ = self
            .run(|buf| commands::flush_context(buf, handle))
            .and_then(|response| commands::read_done(response, false));
    }

    /// `TPMA_PERMANENT`'s bits.
    pub fn permanent(&mut self) -> Result<u32, Error> {
        let response = self.run(commands::get_permanent)?;
        commands::read_permanent(response)
    }

    /// Fill `out` with the TPM's random bytes.
    pub fn random(&mut self, out: &mut [u8]) -> Result<(), Error> {
        for chunk in out.chunks_mut(RANDOM_STEP) {
            let count = u16::try_from(chunk.len()).map_err(|_| Error::TooLong)?;
            let response = self.run(|buf| commands::get_random(buf, count))?;
            if commands::read_random(response, chunk)? != chunk.len() {
                return Err(Error::Malformed);
            }
        }
        Ok(())
    }

    /// The SHA-256 values of `pcrs`, lowest first, into `out`: how many.
    pub fn pcrs(&mut self, pcrs: Pcrs, out: &mut [[u8; DIGEST]]) -> Result<usize, Error> {
        if pcrs.count() == 0 {
            return Err(Error::Refused);
        }
        let response = self.run(|buf| commands::pcr_read(buf, pcrs))?;
        commands::read_pcrs(response, pcrs, out)
    }

    /// Whether an object is persistent at `handle`.
    pub fn present(&mut self, handle: u32) -> Result<bool, Error> {
        if !PERSISTENT_OWNER.contains(&handle) {
            return Err(Error::Refused);
        }
        let response = self.run(|buf| commands::read_public(buf, handle))?;
        match commands::read_done(response, false) {
            Ok(()) => Ok(true),
            Err(Error::Tpm(code)) if is_handle_error(code) => Ok(false),
            Err(why) => Err(why),
        }
    }

    /// A session of `kind`, its caller nonce from the TPM.
    fn start_session(&mut self, kind: u8) -> Result<u32, Error> {
        let mut nonce = [0; NONCE];
        self.random(&mut nonce)?;
        let response = self.run(|buf| commands::start_session(buf, kind, &nonce))?;
        commands::read_handle(response, false)
    }

    /// `session`'s policy made `TPM2_PolicyPCR` over `pcrs` as they are now.
    fn policy_pcr(&mut self, session: u32, pcrs: Pcrs) -> Result<(), Error> {
        let response = self.run(|buf| commands::policy_pcr(buf, session, pcrs))?;
        commands::read_done(response, false)
    }

    /// The digest of the policy "`pcrs` as they are now".
    fn pcr_policy_digest(&mut self, pcrs: Pcrs) -> Result<[u8; DIGEST], Error> {
        let trial = self.start_session(SE_TRIAL)?;
        let digest = self.policy_pcr(trial, pcrs).and_then(|()| {
            let response = self.run(|buf| commands::policy_digest(buf, trial))?;
            commands::read_policy_digest(response)
        });
        self.flush(trial);
        digest
    }

    /// Seal `secret` (at most [`MAX_SEALED`] bytes) to `pcrs` as they are now,
    /// as a persistent object at `handle`. Refused if the owner hierarchy has
    /// an authorisation value, or if `handle` holds an object already (it is
    /// [`Tpm::evict`]ed first, by a caller that means to replace it).
    pub fn seal(&mut self, handle: u32, secret: &[u8], pcrs: Pcrs) -> Result<(), Error> {
        if secret.len() > MAX_SEALED {
            return Err(Error::TooLong);
        }
        if pcrs.count() == 0 {
            return Err(Error::Refused);
        }
        if self.permanent()? & PERMANENT_OWNER_AUTH_SET != 0 {
            return Err(Error::OwnerAuthSet);
        }
        if self.present(handle)? {
            return Err(Error::Occupied);
        }
        let policy = self.pcr_policy_digest(pcrs)?;
        let response = self.run(commands::create_primary)?;
        let parent = commands::read_handle(response, true)?;
        let sealed = self.seal_under(parent, handle, secret, &policy);
        self.flush(parent);
        sealed
    }

    /// The sealed object made under `parent`, loaded, and made persistent.
    fn seal_under(
        &mut self,
        parent: u32,
        handle: u32,
        secret: &[u8],
        policy: &[u8; DIGEST],
    ) -> Result<(), Error> {
        let mut private = [0; PRIVATE_MOST];
        let mut public = [0; PUBLIC_MOST];
        let response = self.run(|buf| commands::create_sealed(buf, parent, secret, policy))?;
        let (private_len, public_len) =
            commands::read_created(response, &mut private, &mut public)?;
        let private = private.get(..private_len).ok_or(Error::Malformed)?;
        let public = public.get(..public_len).ok_or(Error::Malformed)?;
        let response = self.run(|buf| commands::load(buf, parent, private, public))?;
        let object = commands::read_handle(response, true)?;
        let persistent = self
            .run(|buf| commands::evict_control(buf, object, handle))
            .and_then(|response| commands::read_done(response, true));
        self.flush(object);
        persistent
    }

    /// The secret sealed at `handle`, into `out`: its length. A boot whose
    /// `pcrs` are not the seal's is [`Error::NotReleased`]; no object there is
    /// [`Error::Absent`].
    pub fn unseal(&mut self, handle: u32, pcrs: Pcrs, out: &mut [u8]) -> Result<usize, Error> {
        if !self.present(handle)? {
            return Err(Error::Absent);
        }
        let session = self.start_session(SE_POLICY)?;
        let unsealed = self.policy_pcr(session, pcrs).and_then(|()| {
            let response = self.run(|buf| commands::unseal(buf, handle, session))?;
            commands::read_unsealed(response, out)
        });
        // A successful Unseal ended the session (continueSession clear); a
        // failed one may not have.
        if unsealed.is_err() {
            self.flush(session);
        }
        unsealed
    }

    /// The persistent object at `handle` evicted.
    pub fn evict(&mut self, handle: u32) -> Result<(), Error> {
        if !self.present(handle)? {
            return Err(Error::Absent);
        }
        let response = self.run(|buf| commands::evict_control(buf, handle, handle))?;
        commands::read_done(response, true)
    }
}
