//! The operations a TPM service offers, each a fixed sequence of the subset's
//! commands, and every transient object and session it makes flushed again on
//! every path, so that a failure leaves the TPM as it found it.

use crate::commands::{self, PRIVATE_MOST, PUBLIC_MOST, Ticket};
use crate::policy::{self, Approval, Point};
use crate::{
    DIGEST, EPOCH_IN_APPROVAL, Error, MAX_SEALED, NAME, NONCE, PERMANENT_OWNER_AUTH_SET, Pcrs,
    RH_NULL, RH_OWNER, SE_POLICY, SE_TRIAL, is_handle_error, may_hold,
};

/// `TPM_RC_NV_UNINITIALIZED`: an NV index defined and never written.
const RC_NV_UNINITIALIZED: u32 = 0x014A;

/// Where the update key's public point is loaded for `TPM2_VerifySignature`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyHierarchy {
    /// The owner hierarchy, whose ticket `TPM2_PolicyAuthorize` takes: the
    /// TPM service's, always (ledger 11984 D3).
    Owner,
    /// The null hierarchy, whose ticket is a null ticket: only to show that
    /// `TPM2_PolicyAuthorize` refuses it (D3's host case).
    Null,
}

/// The step of an unseal under the update key at which the TPM refused
/// (`TPM-SEALED-KEYS.md` §14), in the sequence's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// `TPM2_PolicyNV`: the counter has passed the approval's epoch, or is not
    /// defined.
    Epoch,
    /// `TPM2_LoadExternal`: the approval's point is not a P-256 point.
    Key,
    /// `TPM2_VerifySignature`: the signature is not the key's over this slot's
    /// approval.
    Signature,
    /// `TPM2_PolicyAuthorize`: this boot's policy is not the approved one (another
    /// image's PCR 9, another epoch), or the ticket is a null one.
    Authorize,
    /// `TPM2_PolicyPCR` over PCR 4 and 7.
    Pcrs,
    /// `TPM2_Unseal`: the object's policy is not this session's (another key,
    /// PCR 4 or 7 changed, `TPM2_PolicyAuthorize` not done).
    Unseal,
}

/// A failure of the TPM's at `step` as [`Error::Withheld`]; any other kept.
fn at(step: Step) -> impl FnOnce(Error) -> Error {
    move |why| match why {
        Error::Tpm(_) | Error::NotReleased => Error::Withheld(step),
        other => other,
    }
}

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
        if !may_hold(handle) {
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

    /// The epoch counter's value: `None` when it is not defined, zero when it
    /// is defined and was never incremented.
    pub fn counter(&mut self) -> Result<Option<u64>, Error> {
        let response = self.run(commands::read_counter)?;
        match commands::read_count(response) {
            Ok(count) => Ok(Some(count)),
            Err(Error::Tpm(RC_NV_UNINITIALIZED)) => Ok(Some(0)),
            Err(Error::Tpm(code)) if is_handle_error(code) => Ok(None),
            Err(why) => Err(why),
        }
    }

    /// The epoch counter incremented once: its new value.
    pub fn increment_counter(&mut self) -> Result<u64, Error> {
        let response = self.run(commands::increment_counter)?;
        commands::read_done(response, true)?;
        self.counter()?.ok_or(Error::Absent)
    }

    /// The epoch counter, defined and incremented once if it is not yet
    /// (ledger 11984 D2: its name, with `TPMA_NV_WRITTEN`, is fixed from then
    /// on): its value. Refused if the owner hierarchy has an authorisation value.
    pub fn ensure_counter(&mut self) -> Result<u64, Error> {
        match self.counter()? {
            Some(count) if count > 0 => Ok(count),
            Some(_) => self.increment_counter(),
            None => {
                if self.permanent()? & PERMANENT_OWNER_AUTH_SET != 0 {
                    return Err(Error::OwnerAuthSet);
                }
                let response = self.run(commands::define_counter)?;
                commands::read_done(response, true)?;
                self.increment_counter()
            }
        }
    }

    /// Seal `secret` at `handle` under the update key `key` and `policy_ref`
    /// (`TPM-SEALED-KEYS.md` §14, U1): its policy is `TPM2_PolicyAuthorize(key,
    /// policy_ref)` then PCR 4 and 7 as they are now. PCR 9 is not named: an
    /// approval of each image's PCR 9 releases it. Refused as [`Tpm::seal`] is.
    pub fn seal_authorized(
        &mut self,
        handle: u32,
        secret: &[u8],
        key: &Point,
        policy_ref: &[u8],
    ) -> Result<(), Error> {
        if secret.len() > MAX_SEALED {
            return Err(Error::TooLong);
        }
        if self.permanent()? & PERMANENT_OWNER_AUTH_SET != 0 {
            return Err(Error::OwnerAuthSet);
        }
        if self.present(handle)? {
            return Err(Error::Occupied);
        }
        let mut values = [[0; DIGEST]; 2];
        if self.pcrs(Pcrs::of(&[4, 7]), &mut values)? != 2 {
            return Err(Error::Malformed);
        }
        let [pcr4, pcr7] = values;
        let policy = policy::object_policy(key, policy_ref, &pcr4, &pcr7);
        let response = self.run(commands::create_primary)?;
        let parent = commands::read_handle(response, true)?;
        let sealed = self.seal_under(parent, handle, secret, &policy);
        self.flush(parent);
        sealed
    }

    /// The secret sealed at `handle` under the update key, released by
    /// `approval` for `policy_ref`, into `out`: its length. Every check is the
    /// TPM's: `TPM2_PolicyNV` on the counter with the approval's epoch,
    /// `TPM2_PolicyPCR` over 9, the key loaded into the owner hierarchy,
    /// `TPM2_VerifySignature`, `TPM2_PolicyAuthorize`, `TPM2_PolicyPCR` over 4
    /// and 7, `TPM2_Unseal`. A refusal is [`Error::Withheld`] with its step, and
    /// nothing is deleted.
    pub fn unseal_authorized(
        &mut self,
        handle: u32,
        approval: &Approval,
        policy_ref: &[u8],
        out: &mut [u8],
    ) -> Result<usize, Error> {
        self.unseal_authorized_in(KeyHierarchy::Owner, handle, approval, policy_ref, out)
    }

    /// [`Tpm::unseal_authorized`] with the key loaded into `hierarchy`.
    pub fn unseal_authorized_in(
        &mut self,
        hierarchy: KeyHierarchy,
        handle: u32,
        approval: &Approval,
        policy_ref: &[u8],
        out: &mut [u8],
    ) -> Result<usize, Error> {
        if !self.present(handle)? {
            return Err(Error::Absent);
        }
        let session = self.start_session(SE_POLICY)?;
        let unsealed = self.release(session, hierarchy, handle, approval, policy_ref, out);
        // A successful Unseal ended the session (continueSession clear); a
        // failed step may not have.
        if unsealed.is_err() {
            self.flush(session);
        }
        unsealed
    }

    /// The approved part of the sequence on `session`, then the object's.
    fn release(
        &mut self,
        session: u32,
        hierarchy: KeyHierarchy,
        handle: u32,
        approval: &Approval,
        policy_ref: &[u8],
        out: &mut [u8],
    ) -> Result<usize, Error> {
        if EPOCH_IN_APPROVAL {
            let response = self.run(|buf| commands::policy_nv(buf, session, approval.epoch))?;
            commands::read_done(response, true).map_err(at(Step::Epoch))?;
        }
        self.policy_pcr(session, Pcrs::of(&[9]))
            .map_err(at(Step::Pcrs))?;
        let (name, ticket) = self.ticket(hierarchy, approval, policy_ref)?;
        let authorized = self.policy_authorize(session, approval, policy_ref, &name, &ticket);
        authorized.map_err(at(Step::Authorize))?;
        self.policy_pcr(session, Pcrs::of(&[4, 7]))
            .map_err(at(Step::Pcrs))?;
        let response = self.run(|buf| commands::unseal(buf, handle, session))?;
        commands::read_unsealed(response, out).map_err(at(Step::Unseal))
    }

    /// The approval's key loaded into `hierarchy`, its signature over `H(A ‖
    /// policy_ref)` verified by the TPM, and the key flushed: its name and the
    /// ticket.
    fn ticket(
        &mut self,
        hierarchy: KeyHierarchy,
        approval: &Approval,
        policy_ref: &[u8],
    ) -> Result<([u8; NAME], Ticket), Error> {
        let hierarchy = match hierarchy {
            KeyHierarchy::Owner => RH_OWNER,
            KeyHierarchy::Null => RH_NULL,
        };
        let response = self.run(|buf| commands::load_external(buf, &approval.key, hierarchy))?;
        let (key, name) = commands::read_loaded(response).map_err(at(Step::Key))?;
        let digest = policy::approval_digest(&approval.approved, policy_ref);
        let ticket = self
            .run(|buf| commands::verify_signature(buf, key, &digest, &approval.signature))
            .and_then(commands::read_ticket)
            .map_err(at(Step::Signature));
        self.flush(key);
        Ok((name, ticket?))
    }

    /// `TPM2_PolicyAuthorize` on `session`.
    fn policy_authorize(
        &mut self,
        session: u32,
        approval: &Approval,
        policy_ref: &[u8],
        name: &[u8; NAME],
        ticket: &Ticket,
    ) -> Result<(), Error> {
        let response = self.run(|buf| {
            commands::policy_authorize(buf, session, &approval.approved, policy_ref, name, ticket)
        })?;
        commands::read_done(response, false)
    }
}
