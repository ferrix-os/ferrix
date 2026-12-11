//! Each command of the subset: written into a buffer, and its response read.
//! TPM 2.0 Library Specification, Part 3 for the commands, Part 2 for the
//! structures; the field order in each function is the specification's.

use crate::policy::{self, Point, Signature};
use crate::wire::{Reader, Writer};
use crate::{
    ALG_AES, ALG_CFB, ALG_ECC, ALG_ECDSA, ALG_KEYEDHASH, ALG_NULL, ALG_SHA256, CAP_TPM_PROPERTIES,
    CC_CREATE, CC_CREATE_PRIMARY, CC_EVICT_CONTROL, CC_FLUSH_CONTEXT, CC_GET_CAPABILITY,
    CC_GET_RANDOM, CC_LOAD, CC_LOAD_EXTERNAL, CC_NV_DEFINE_SPACE, CC_NV_INCREMENT, CC_NV_READ,
    CC_PCR_READ, CC_POLICY_AUTHORIZE, CC_POLICY_GET_DIGEST, CC_POLICY_NV, CC_POLICY_PCR,
    CC_READ_PUBLIC, CC_START_AUTH_SESSION, CC_UNSEAL, CC_VERIFY_SIGNATURE, COUNTER_ATTRIBUTES,
    COUNTER_INDEX, DIGEST, ECC_NIST_P256, Error, MAX_SEALED, NAME, NONCE, PT_PERMANENT, Pcrs,
    RH_NULL, RH_OWNER, RS_PW, SEALED_ATTRIBUTES, ST_NO_SESSIONS, ST_SESSIONS, ST_VERIFIED,
    STORAGE_ATTRIBUTES, is_policy_fail,
};

/// The most bytes of a sealed object's `TPM2B_PRIVATE`, whole: an integrity
/// digest, an IV and the encrypted sensitive area of at most
/// [`MAX_SEALED`] bytes, with room to spare.
pub(crate) const PRIVATE_MOST: usize = 512;
/// The most bytes of a sealed object's `TPM2B_PUBLIC`, whole.
pub(crate) const PUBLIC_MOST: usize = 256;
/// The most bytes of a response's parameter area this crate reads: more than
/// any answer of the subset carries.
const PARAMETERS_MOST: usize = 4096;

/// A password session with an empty password, as an authorisation area.
fn password(writer: &mut Writer<'_>) {
    writer.u32(9);
    writer.u32(RS_PW);
    writer.sized(&[]);
    writer.u8(0x01);
    writer.sized(&[]);
}

/// A policy session as an authorisation area, ended by the command.
fn policy(writer: &mut Writer<'_>, session: u32) {
    writer.u32(9);
    writer.u32(session);
    writer.sized(&[]);
    writer.u8(0x00);
    writer.sized(&[]);
}

/// A `TPML_PCR_SELECTION` of one bank, SHA-256.
fn selection(writer: &mut Writer<'_>, pcrs: Pcrs) {
    writer.u32(1);
    writer.u16(ALG_SHA256);
    writer.u8(3);
    writer.bytes(&pcrs.select());
}

/// The response's header checked, and a reader at its handles.
///
/// The size field must be the response's length, and a response with sessions
/// must say so; a code that is not success is the TPM's, a failed policy
/// [`Error::NotReleased`].
pub(crate) fn open(response: &[u8], sessions: bool) -> Result<Reader<'_>, Error> {
    let mut reader = Reader::new(response);
    let tag = reader.u16()?;
    let size = reader.u32()?;
    let code = reader.u32()?;
    if usize::try_from(size).ok() != Some(response.len()) {
        return Err(Error::Malformed);
    }
    if code != 0 {
        if is_policy_fail(code) {
            return Err(Error::NotReleased);
        }
        return Err(Error::Tpm(code));
    }
    let wanted = if sessions {
        ST_SESSIONS
    } else {
        ST_NO_SESSIONS
    };
    if tag != wanted {
        return Err(Error::Malformed);
    }
    Ok(reader)
}

/// The parameter area of a response with sessions, bounded by its size field.
fn parameters<'a>(reader: &mut Reader<'a>) -> Result<Reader<'a>, Error> {
    let size = usize::try_from(reader.u32()?).map_err(|_| Error::Malformed)?;
    if size > PARAMETERS_MOST {
        return Err(Error::Malformed);
    }
    Ok(Reader::new(reader.bytes(size)?))
}

/// `TPM2_GetCapability` for `TPMA_PERMANENT`.
pub(crate) fn get_permanent(buf: &mut [u8]) -> Result<usize, Error> {
    let mut writer = Writer::command(buf, ST_NO_SESSIONS, CC_GET_CAPABILITY);
    writer.u32(CAP_TPM_PROPERTIES);
    writer.u32(PT_PERMANENT);
    writer.u32(1);
    writer.finish()
}

/// `TPMA_PERMANENT`'s bits.
pub(crate) fn read_permanent(response: &[u8]) -> Result<u32, Error> {
    let mut reader = open(response, false)?;
    let _more = reader.u8()?;
    if reader.u32()? != CAP_TPM_PROPERTIES || reader.u32()? < 1 {
        return Err(Error::Malformed);
    }
    if reader.u32()? != PT_PERMANENT {
        return Err(Error::Malformed);
    }
    reader.u32()
}

/// The storage key's `TPM2B_PUBLIC`: ECC P-256, AES-128-CFB, a restricted
/// decryption key, its unique point empty so the TPM derives it.
fn storage_template(writer: &mut Writer<'_>) {
    let size_at = writer.mark();
    writer.u16(0);
    let start = writer.mark();
    writer.u16(ALG_ECC);
    writer.u16(ALG_SHA256);
    writer.u32(STORAGE_ATTRIBUTES);
    writer.sized(&[]);
    writer.u16(ALG_AES);
    writer.u16(128);
    writer.u16(ALG_CFB);
    writer.u16(ALG_NULL);
    writer.u16(ECC_NIST_P256);
    writer.u16(ALG_NULL);
    writer.sized(&[]);
    writer.sized(&[]);
    let length = writer.mark().saturating_sub(start);
    writer.patch_u16(size_at, u16::try_from(length).unwrap_or(u16::MAX));
}

/// `TPM2_CreatePrimary` of the owner hierarchy's storage key.
pub(crate) fn create_primary(buf: &mut [u8]) -> Result<usize, Error> {
    let mut writer = Writer::command(buf, ST_SESSIONS, CC_CREATE_PRIMARY);
    writer.u32(RH_OWNER);
    password(&mut writer);
    // inSensitive: no auth value, no data.
    writer.u16(4);
    writer.sized(&[]);
    writer.sized(&[]);
    storage_template(&mut writer);
    // outsideInfo, creationPCR.
    writer.sized(&[]);
    writer.u32(0);
    writer.finish()
}

/// The handle a response begins with.
pub(crate) fn read_handle(response: &[u8], sessions: bool) -> Result<u32, Error> {
    open(response, sessions)?.u32()
}

/// `TPM2_StartAuthSession`: unsalted, unbound, no symmetric parameter
/// encryption, SHA-256.
pub(crate) fn start_session(buf: &mut [u8], kind: u8, nonce: &[u8; NONCE]) -> Result<usize, Error> {
    let mut writer = Writer::command(buf, ST_NO_SESSIONS, CC_START_AUTH_SESSION);
    writer.u32(RH_NULL);
    writer.u32(RH_NULL);
    writer.sized(nonce);
    writer.sized(&[]);
    writer.u8(kind);
    writer.u16(ALG_NULL);
    writer.u16(ALG_SHA256);
    writer.finish()
}

/// `TPM2_PolicyPCR` with an empty digest: the TPM takes the PCRs' values now.
pub(crate) fn policy_pcr(buf: &mut [u8], session: u32, pcrs: Pcrs) -> Result<usize, Error> {
    let mut writer = Writer::command(buf, ST_NO_SESSIONS, CC_POLICY_PCR);
    writer.u32(session);
    writer.sized(&[]);
    selection(&mut writer, pcrs);
    writer.finish()
}

/// A response with no handles and no parameters.
pub(crate) fn read_done(response: &[u8], sessions: bool) -> Result<(), Error> {
    open(response, sessions).map(|_| ())
}

/// `TPM2_PolicyGetDigest`.
pub(crate) fn policy_digest(buf: &mut [u8], session: u32) -> Result<usize, Error> {
    let mut writer = Writer::command(buf, ST_NO_SESSIONS, CC_POLICY_GET_DIGEST);
    writer.u32(session);
    writer.finish()
}

/// The session's policy digest, exactly a SHA-256's length.
pub(crate) fn read_policy_digest(response: &[u8]) -> Result<[u8; DIGEST], Error> {
    let mut reader = open(response, false)?;
    let digest = reader.sized(DIGEST)?;
    let mut out = [0; DIGEST];
    if digest.len() != DIGEST {
        return Err(Error::Malformed);
    }
    out.copy_from_slice(digest);
    Ok(out)
}

/// `TPM2_Create` of a sealed data object under `parent`: `secret` as its
/// data, `policy` as its only authorisation.
pub(crate) fn create_sealed(
    buf: &mut [u8],
    parent: u32,
    secret: &[u8],
    policy_digest: &[u8; DIGEST],
) -> Result<usize, Error> {
    if secret.len() > MAX_SEALED {
        return Err(Error::TooLong);
    }
    let mut writer = Writer::command(buf, ST_SESSIONS, CC_CREATE);
    writer.u32(parent);
    password(&mut writer);
    // inSensitive: no auth value, the secret as data.
    writer.u16(u16::try_from(secret.len() + 4).map_err(|_| Error::TooLong)?);
    writer.sized(&[]);
    writer.sized(secret);
    // inPublic.
    let size_at = writer.mark();
    writer.u16(0);
    let start = writer.mark();
    writer.u16(ALG_KEYEDHASH);
    writer.u16(ALG_SHA256);
    writer.u32(SEALED_ATTRIBUTES);
    writer.sized(policy_digest);
    writer.u16(ALG_NULL);
    writer.sized(&[]);
    let length = writer.mark().saturating_sub(start);
    writer.patch_u16(size_at, u16::try_from(length).map_err(|_| Error::TooLong)?);
    writer.sized(&[]);
    writer.u32(0);
    writer.finish()
}

/// The new object's `TPM2B_PRIVATE` and `TPM2B_PUBLIC`, whole, copied into
/// `private` and `public`: their lengths.
pub(crate) fn read_created(
    response: &[u8],
    private: &mut [u8; PRIVATE_MOST],
    public: &mut [u8; PUBLIC_MOST],
) -> Result<(usize, usize), Error> {
    let mut reader = open(response, true)?;
    let mut parameters = parameters(&mut reader)?;
    let whole_private = parameters.sized_whole(PRIVATE_MOST - 2)?;
    let whole_public = parameters.sized_whole(PUBLIC_MOST - 2)?;
    private
        .get_mut(..whole_private.len())
        .ok_or(Error::Malformed)?
        .copy_from_slice(whole_private);
    public
        .get_mut(..whole_public.len())
        .ok_or(Error::Malformed)?
        .copy_from_slice(whole_public);
    Ok((whole_private.len(), whole_public.len()))
}

/// `TPM2_Load` of an object `TPM2_Create` made, under `parent`.
pub(crate) fn load(
    buf: &mut [u8],
    parent: u32,
    private: &[u8],
    public: &[u8],
) -> Result<usize, Error> {
    let mut writer = Writer::command(buf, ST_SESSIONS, CC_LOAD);
    writer.u32(parent);
    password(&mut writer);
    writer.bytes(private);
    writer.bytes(public);
    writer.finish()
}

/// `TPM2_EvictControl`: a transient `object` made persistent at `persistent`,
/// or, with both the same persistent handle, that object evicted.
pub(crate) fn evict_control(buf: &mut [u8], object: u32, persistent: u32) -> Result<usize, Error> {
    let mut writer = Writer::command(buf, ST_SESSIONS, CC_EVICT_CONTROL);
    writer.u32(RH_OWNER);
    writer.u32(object);
    password(&mut writer);
    writer.u32(persistent);
    writer.finish()
}

/// `TPM2_Unseal` of `item`, authorised by the policy session `session`.
pub(crate) fn unseal(buf: &mut [u8], item: u32, session: u32) -> Result<usize, Error> {
    let mut writer = Writer::command(buf, ST_SESSIONS, CC_UNSEAL);
    writer.u32(item);
    policy(&mut writer, session);
    writer.finish()
}

/// The unsealed bytes, copied into `out`: their length.
pub(crate) fn read_unsealed(response: &[u8], out: &mut [u8]) -> Result<usize, Error> {
    let mut reader = open(response, true)?;
    let mut parameters = parameters(&mut reader)?;
    let data = parameters.sized(MAX_SEALED)?;
    out.get_mut(..data.len())
        .ok_or(Error::TooLong)?
        .copy_from_slice(data);
    Ok(data.len())
}

/// `TPM2_ReadPublic`, to learn whether a handle names an object.
pub(crate) fn read_public(buf: &mut [u8], handle: u32) -> Result<usize, Error> {
    let mut writer = Writer::command(buf, ST_NO_SESSIONS, CC_READ_PUBLIC);
    writer.u32(handle);
    writer.finish()
}

/// `TPM2_PCR_Read` of `pcrs`, SHA-256.
pub(crate) fn pcr_read(buf: &mut [u8], pcrs: Pcrs) -> Result<usize, Error> {
    let mut writer = Writer::command(buf, ST_NO_SESSIONS, CC_PCR_READ);
    selection(&mut writer, pcrs);
    writer.finish()
}

/// The PCRs' values, lowest index first, into `out`: how many. The selection
/// the TPM answers with must be the one asked for, whole.
pub(crate) fn read_pcrs(
    response: &[u8],
    pcrs: Pcrs,
    out: &mut [[u8; DIGEST]],
) -> Result<usize, Error> {
    let mut reader = open(response, false)?;
    let _update_counter = reader.u32()?;
    if reader.u32()? != 1 || reader.u16()? != ALG_SHA256 || reader.u8()? != 3 {
        return Err(Error::Malformed);
    }
    if reader.bytes(3)? != pcrs.select() {
        return Err(Error::Malformed);
    }
    let count = usize::try_from(reader.u32()?).map_err(|_| Error::Malformed)?;
    if count != pcrs.count() || count > out.len() {
        return Err(Error::Malformed);
    }
    for slot in out.iter_mut().take(count) {
        let value = reader.sized(DIGEST)?;
        if value.len() != DIGEST {
            return Err(Error::Malformed);
        }
        slot.copy_from_slice(value);
    }
    Ok(count)
}

/// `TPM2_GetRandom` of `count` bytes.
pub(crate) fn get_random(buf: &mut [u8], count: u16) -> Result<usize, Error> {
    let mut writer = Writer::command(buf, ST_NO_SESSIONS, CC_GET_RANDOM);
    writer.u16(count);
    writer.finish()
}

/// The random bytes, copied into `out`: how many; none past `out`'s length.
pub(crate) fn read_random(response: &[u8], out: &mut [u8]) -> Result<usize, Error> {
    let mut reader = open(response, false)?;
    let bytes = reader.sized(out.len())?;
    out.get_mut(..bytes.len())
        .ok_or(Error::Malformed)?
        .copy_from_slice(bytes);
    Ok(bytes.len())
}

/// `TPM2_FlushContext` of a transient object or a session.
pub(crate) fn flush_context(buf: &mut [u8], handle: u32) -> Result<usize, Error> {
    let mut writer = Writer::command(buf, ST_NO_SESSIONS, CC_FLUSH_CONTEXT);
    writer.u32(handle);
    writer.finish()
}

/// The most bytes of a ticket's digest: an HMAC of the TPM's context hash,
/// SHA-512 at most.
pub(crate) const TICKET_MOST: usize = 64;

/// A `TPMT_TK_VERIFIED`, as `TPM2_VerifySignature` gave it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Ticket {
    /// The hierarchy whose proof made it; the null hierarchy's is a null
    /// ticket, which `TPM2_PolicyAuthorize` refuses (ledger 11984 D3).
    pub(crate) hierarchy: u32,
    /// Its digest's bytes, the first `length` of them.
    pub(crate) digest: [u8; TICKET_MOST],
    /// How many.
    pub(crate) length: usize,
}

/// `TPM2_LoadExternal` of `key`'s public area alone into `hierarchy`.
pub(crate) fn load_external(buf: &mut [u8], key: &Point, hierarchy: u32) -> Result<usize, Error> {
    let mut writer = Writer::command(buf, ST_NO_SESSIONS, CC_LOAD_EXTERNAL);
    // inPrivate: none.
    writer.u16(0);
    writer.sized(&policy::key_public(key));
    writer.u32(hierarchy);
    writer.finish()
}

/// The loaded key's handle and name.
pub(crate) fn read_loaded(response: &[u8]) -> Result<(u32, [u8; NAME]), Error> {
    let mut reader = open(response, false)?;
    let handle = reader.u32()?;
    let name = reader.sized(NAME)?;
    let mut out = [0; NAME];
    if name.len() != NAME {
        return Err(Error::Malformed);
    }
    out.copy_from_slice(name);
    Ok((handle, out))
}

/// `TPM2_VerifySignature` of `digest` by the key at `key`: ECDSA, SHA-256.
pub(crate) fn verify_signature(
    buf: &mut [u8],
    key: u32,
    digest: &[u8; DIGEST],
    signature: &Signature,
) -> Result<usize, Error> {
    let mut writer = Writer::command(buf, ST_NO_SESSIONS, CC_VERIFY_SIGNATURE);
    writer.u32(key);
    writer.sized(digest);
    writer.u16(ALG_ECDSA);
    writer.u16(ALG_SHA256);
    writer.sized(&signature.r);
    writer.sized(&signature.s);
    writer.finish()
}

/// The ticket a verified signature gives.
pub(crate) fn read_ticket(response: &[u8]) -> Result<Ticket, Error> {
    let mut reader = open(response, false)?;
    if reader.u16()? != ST_VERIFIED {
        return Err(Error::Malformed);
    }
    let hierarchy = reader.u32()?;
    let digest = reader.sized(TICKET_MOST)?;
    let mut ticket = Ticket {
        hierarchy,
        digest: [0; TICKET_MOST],
        length: digest.len(),
    };
    ticket
        .digest
        .get_mut(..digest.len())
        .ok_or(Error::Malformed)?
        .copy_from_slice(digest);
    Ok(ticket)
}

/// `TPM2_PolicyAuthorize` on `session`: `approved` under `policy_ref`, signed
/// by the key named `key_name`, as `ticket` says.
pub(crate) fn policy_authorize(
    buf: &mut [u8],
    session: u32,
    approved: &[u8; DIGEST],
    policy_ref: &[u8],
    key_name: &[u8; NAME],
    ticket: &Ticket,
) -> Result<usize, Error> {
    let mut writer = Writer::command(buf, ST_NO_SESSIONS, CC_POLICY_AUTHORIZE);
    writer.u32(session);
    writer.sized(approved);
    writer.sized(policy_ref);
    writer.sized(key_name);
    writer.u16(ST_VERIFIED);
    writer.u32(ticket.hierarchy);
    writer.sized(ticket.digest.get(..ticket.length).ok_or(Error::Malformed)?);
    writer.finish()
}

/// `TPM2_PolicyNV` on `session`: the epoch counter's value at most `epoch`,
/// the counter read with its own empty auth value.
pub(crate) fn policy_nv(buf: &mut [u8], session: u32, epoch: u64) -> Result<usize, Error> {
    let mut writer = Writer::command(buf, ST_SESSIONS, CC_POLICY_NV);
    writer.u32(COUNTER_INDEX);
    writer.u32(COUNTER_INDEX);
    writer.u32(session);
    password(&mut writer);
    writer.sized(&epoch.to_be_bytes());
    writer.u16(0);
    writer.u16(crate::EO_UNSIGNED_LE);
    writer.finish()
}

/// `TPM2_NV_DefineSpace` of the epoch counter, by the owner, no auth value.
pub(crate) fn define_counter(buf: &mut [u8]) -> Result<usize, Error> {
    let mut writer = Writer::command(buf, ST_SESSIONS, CC_NV_DEFINE_SPACE);
    writer.u32(RH_OWNER);
    password(&mut writer);
    writer.sized(&[]);
    writer.sized(&policy::counter_public(COUNTER_ATTRIBUTES));
    writer.finish()
}

/// `TPM2_NV_Increment` of the epoch counter, by the owner.
pub(crate) fn increment_counter(buf: &mut [u8]) -> Result<usize, Error> {
    let mut writer = Writer::command(buf, ST_SESSIONS, CC_NV_INCREMENT);
    writer.u32(RH_OWNER);
    writer.u32(COUNTER_INDEX);
    password(&mut writer);
    writer.finish()
}

/// `TPM2_NV_Read` of the epoch counter's eight bytes, with its own empty auth
/// value.
pub(crate) fn read_counter(buf: &mut [u8]) -> Result<usize, Error> {
    let mut writer = Writer::command(buf, ST_SESSIONS, CC_NV_READ);
    writer.u32(COUNTER_INDEX);
    writer.u32(COUNTER_INDEX);
    password(&mut writer);
    writer.u16(8);
    writer.u16(0);
    writer.finish()
}

/// The counter's value, big-endian, exactly eight bytes.
pub(crate) fn read_count(response: &[u8]) -> Result<u64, Error> {
    let mut reader = open(response, true)?;
    let mut parameters = parameters(&mut reader)?;
    let data = parameters.sized(8)?;
    let eight = <[u8; 8]>::try_from(data).map_err(|_| Error::Malformed)?;
    Ok(u64::from_be_bytes(eight))
}
