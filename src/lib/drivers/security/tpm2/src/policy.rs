//! The digests of a seal that survives updates (`TPM-SEALED-KEYS.md` §14,
//! ledger 11973 U1-U5, 11984 D1-D5), worked out without a TPM: what the TPM
//! service seals under, and what an operator's `cargo xtask tpm-approve`
//! signs. TPM 2.0 Library Specification Part 3 gives each policy command's
//! update of a session's digest; Part 2 the structures a name is the hash of.
//!
//! * The object's policy: `TPM2_PolicyAuthorize(the update key's name,
//!   policyRef)`, then `TPM2_PolicyPCR` over PCR 4 and 7 as they were at
//!   sealing ([`object_policy`]). `policyRef` names the slot alone
//!   ([`slot_policy_ref`]), and nothing in it changes later (D1).
//! * An approval's policy: `TPM2_PolicyNV` on the epoch counter, "its value at
//!   most the approval's epoch", then `TPM2_PolicyPCR` over PCR 9 alone
//!   ([`approved_policy`]). The update key signs `H(A ‖ policyRef)`
//!   ([`approval_digest`]), which `TPM2_VerifySignature` checks.
//!
//! Nothing here verifies a signature: the TPM does, and its ticket alone
//! lets `TPM2_PolicyAuthorize` through.

use ferrix_sha256::Sha256;

use crate::{
    ALG_ECC, ALG_ECDSA, ALG_NULL, ALG_SHA256, CC_POLICY_AUTHORIZE, CC_POLICY_NV, CC_POLICY_PCR,
    COUNTER_ATTRIBUTES, COUNTER_INDEX, DIGEST, ECC_NIST_P256, EO_UNSIGNED_LE, EPOCH_IN_APPROVAL,
    Error, NAME, NV_WRITTEN, Pcrs, UPDATE_KEY_ATTRIBUTES,
};

/// A P-256 coordinate's, and an ECDSA P-256 signature half's, bytes.
pub const SCALAR: usize = 32;
/// An [`Approval`]'s bytes.
pub const APPROVAL_BYTES: usize = 8 + 8 + 8 + DIGEST + 4 * SCALAR;
/// An [`Approval`]'s first eight bytes: its name and format version 1.
pub const APPROVAL_MAGIC: [u8; 8] = *b"FXAPPRV\x01";
/// A slot's `policyRef`'s bytes.
pub const POLICY_REF: usize = 18;

/// An update key's public point, P-256, each coordinate big-endian.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Point {
    /// x.
    pub x: [u8; SCALAR],
    /// y.
    pub y: [u8; SCALAR],
}

/// An ECDSA signature, each half big-endian and left-padded with zeros.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Signature {
    /// r.
    pub r: [u8; SCALAR],
    /// s.
    pub s: [u8; SCALAR],
}

/// An operator's approval of one image for one slot at one epoch: the public
/// file `approve-slot-<n>` (`TPM-SEALED-KEYS.md` §14). Trusted only through
/// the TPM's ticket; the TPM service and the holder only pass it along.
///
/// ```text
/// 0 magic "FXAPPRV" 1 | 8 slot u8 | 9 seven zero bytes | 16 epoch u64 BE | 24 A [32]
/// 56 x [32] | 88 y [32] | 120 r [32] | 152 s [32]          184 bytes in all
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Approval {
    /// The slot it is for: its `policyRef` is the signed one.
    pub slot: u8,
    /// The epoch it names, which the counter must not have passed.
    pub epoch: u64,
    /// The approved policy, [`approved_policy`] of the epoch and the image's
    /// PCR 9.
    pub approved: [u8; DIGEST],
    /// The update key's public point.
    pub key: Point,
    /// The key's signature over [`approval_digest`].
    pub signature: Signature,
}

/// `bytes` at `at`, as an array.
fn take<const N: usize>(bytes: &[u8], at: usize) -> Result<[u8; N], Error> {
    let end = at.checked_add(N).ok_or(Error::Malformed)?;
    let mut out = [0; N];
    out.copy_from_slice(bytes.get(at..end).ok_or(Error::Malformed)?);
    Ok(out)
}

impl Approval {
    /// Its bytes.
    #[must_use]
    pub fn encode(&self) -> [u8; APPROVAL_BYTES] {
        let mut out = [0; APPROVAL_BYTES];
        let parts: [&[u8]; 8] = [
            &APPROVAL_MAGIC,
            &[self.slot, 0, 0, 0, 0, 0, 0, 0],
            &self.epoch.to_be_bytes(),
            &self.approved,
            &self.key.x,
            &self.key.y,
            &self.signature.r,
            &self.signature.s,
        ];
        let mut at = 0;
        for part in parts {
            if let Some(place) = out.get_mut(at..at + part.len()) {
                place.copy_from_slice(part);
            }
            at += part.len();
        }
        out
    }

    /// The approval `bytes` are: exactly [`APPROVAL_BYTES`], the magic, the
    /// reserved bytes zero. Anything else is [`Error::Malformed`].
    pub fn decode(bytes: &[u8]) -> Result<Approval, Error> {
        if bytes.len() != APPROVAL_BYTES || take::<8>(bytes, 0)? != APPROVAL_MAGIC {
            return Err(Error::Malformed);
        }
        let [slot, reserved @ ..] = take::<8>(bytes, 8)?;
        if reserved != [0; 7] {
            return Err(Error::Malformed);
        }
        Ok(Approval {
            slot,
            epoch: u64::from_be_bytes(take(bytes, 16)?),
            approved: take(bytes, 24)?,
            key: Point {
                x: take(bytes, 56)?,
                y: take(bytes, 88)?,
            },
            signature: Signature {
                r: take(bytes, 120)?,
                s: take(bytes, 152)?,
            },
        })
    }
}

/// SHA-256 of `parts`, in order.
fn hash(parts: &[&[u8]]) -> [u8; DIGEST] {
    let mut sha = Sha256::new();
    for part in parts {
        sha.update(part);
    }
    sha.finish()
}

/// A name: SHA-256's algorithm id, then the digest.
fn name(digest: [u8; DIGEST]) -> [u8; NAME] {
    let mut out = [0; NAME];
    let (algorithm, rest) = out.split_at_mut(2);
    algorithm.copy_from_slice(&ALG_SHA256.to_be_bytes());
    rest.copy_from_slice(&digest);
    out
}

/// A slot's `policyRef`: `ferrix ns14 slot <n>`, for slots 0 to 9.
#[must_use]
pub fn slot_policy_ref(slot: u8) -> Option<[u8; POLICY_REF]> {
    if slot > 9 {
        return None;
    }
    let mut out = *b"ferrix ns14 slot 0";
    if let Some(last) = out.last_mut() {
        *last = b'0' + slot;
    }
    Some(out)
}

/// The epoch counter's `TPMS_NV_PUBLIC` as the TPM holds it once written,
/// marshalled.
#[must_use]
pub fn counter_public(attributes: u32) -> [u8; 14] {
    let mut out = [0; 14];
    let [i0, i1, i2, i3] = COUNTER_INDEX.to_be_bytes();
    let [n0, n1] = ALG_SHA256.to_be_bytes();
    let [a0, a1, a2, a3] = attributes.to_be_bytes();
    // authPolicy empty; dataSize 8.
    out.copy_from_slice(&[i0, i1, i2, i3, n0, n1, a0, a1, a2, a3, 0, 0, 0, 8]);
    out
}

/// The epoch counter's name once written (`TPMA_NV_WRITTEN` set), which every
/// approval names: fixed from its first increment on (ledger 11984 D2).
#[must_use]
pub fn counter_name() -> [u8; NAME] {
    name(hash(&[&counter_public(COUNTER_ATTRIBUTES | NV_WRITTEN)]))
}

/// The update key's `TPMT_PUBLIC` as `TPM2_LoadExternal` takes it, marshalled:
/// ECC, SHA-256, [`UPDATE_KEY_ATTRIBUTES`], no policy, no symmetric scheme,
/// ECDSA with SHA-256, P-256, no KDF, the point.
#[must_use]
pub fn key_public(key: &Point) -> [u8; 88] {
    let mut out = [0; 88];
    let mut at = 0;
    let mut put = |bytes: &[u8]| {
        if let Some(place) = out.get_mut(at..at + bytes.len()) {
            place.copy_from_slice(bytes);
        }
        at += bytes.len();
    };
    put(&ALG_ECC.to_be_bytes());
    put(&ALG_SHA256.to_be_bytes());
    put(&UPDATE_KEY_ATTRIBUTES.to_be_bytes());
    put(&0_u16.to_be_bytes());
    put(&ALG_NULL.to_be_bytes());
    put(&ALG_ECDSA.to_be_bytes());
    put(&ALG_SHA256.to_be_bytes());
    put(&ECC_NIST_P256.to_be_bytes());
    put(&ALG_NULL.to_be_bytes());
    // The two coordinates, each a TPM2B of 32 bytes.
    put(&[0, 32]);
    put(&key.x);
    put(&[0, 32]);
    put(&key.y);
    out
}

/// The update key's name.
#[must_use]
pub fn key_name(key: &Point) -> [u8; NAME] {
    name(hash(&[&key_public(key)]))
}

/// `TPM2_PolicyNV`'s update of `previous`: `H(previous ‖ CC ‖ H(operandB ‖
/// offset ‖ operation) ‖ the index's name)` (Part 3, `PolicyNV`).
#[must_use]
pub fn policy_nv(
    previous: &[u8; DIGEST],
    operand: &[u8],
    offset: u16,
    operation: u16,
    index_name: &[u8],
) -> [u8; DIGEST] {
    let args = hash(&[operand, &offset.to_be_bytes(), &operation.to_be_bytes()]);
    hash(&[previous, &CC_POLICY_NV.to_be_bytes(), &args, index_name])
}

/// `TPM2_PolicyPCR`'s update of `previous` with `values`, the selected PCRs'
/// SHA-256 values, lowest index first: `H(previous ‖ CC ‖ the selection ‖
/// H(values))` (Part 3, `PolicyPCR`). `None` when the count is not the
/// selection's.
#[must_use]
pub fn policy_pcr(
    previous: &[u8; DIGEST],
    pcrs: Pcrs,
    values: &[[u8; DIGEST]],
) -> Option<[u8; DIGEST]> {
    if pcrs.count() == 0 || values.len() != pcrs.count() {
        return None;
    }
    let mut sha = Sha256::new();
    for value in values {
        sha.update(value);
    }
    let of_values = sha.finish();
    let [s0, s1, s2] = pcrs.select();
    let [h0, h1] = ALG_SHA256.to_be_bytes();
    let selection = [0, 0, 0, 1, h0, h1, 3, s0, s1, s2];
    Some(hash(&[
        previous,
        &CC_POLICY_PCR.to_be_bytes(),
        &selection,
        &of_values,
    ]))
}

/// `TPM2_PolicyAuthorize`'s digest, whatever came before it: `H(H(0 ‖ CC ‖
/// keyName) ‖ policyRef)` (Part 3, `PolicyAuthorize`).
#[must_use]
pub fn policy_authorize(key_name: &[u8; NAME], policy_ref: &[u8]) -> [u8; DIGEST] {
    let reset = hash(&[&[0; DIGEST], &CC_POLICY_AUTHORIZE.to_be_bytes(), key_name]);
    hash(&[&reset, policy_ref])
}

/// The policy an approval of `epoch` and the image's `pcr9` approves (ledger
/// 11984 D1): `TPM2_PolicyNV(the counter, epoch, offset 0, UNSIGNED_LE)` from
/// zero, then `TPM2_PolicyPCR` over PCR 9.
#[must_use]
pub fn approved_policy(epoch: u64, pcr9: &[u8; DIGEST]) -> [u8; DIGEST] {
    let start = if EPOCH_IN_APPROVAL {
        policy_nv(
            &[0; DIGEST],
            &epoch.to_be_bytes(),
            0,
            EO_UNSIGNED_LE,
            &counter_name(),
        )
    } else {
        [0; DIGEST]
    };
    policy_pcr(&start, Pcrs::of(&[9]), &[*pcr9]).unwrap_or([0; DIGEST])
}

/// What the update key signs for an approval: `H(A ‖ policyRef)`, the
/// `aHash` `TPM2_PolicyAuthorize` checks the ticket against.
#[must_use]
pub fn approval_digest(approved: &[u8; DIGEST], policy_ref: &[u8]) -> [u8; DIGEST] {
    hash(&[approved, policy_ref])
}

/// A sealed object's policy (U1): `TPM2_PolicyAuthorize(key, policyRef)`, then
/// `TPM2_PolicyPCR` over PCR 4 and 7 with `pcr4` and `pcr7`.
#[must_use]
pub fn object_policy(
    key: &Point,
    policy_ref: &[u8],
    pcr4: &[u8; DIGEST],
    pcr7: &[u8; DIGEST],
) -> [u8; DIGEST] {
    let authorized = policy_authorize(&key_name(key), policy_ref);
    policy_pcr(&authorized, Pcrs::of(&[4, 7]), &[*pcr4, *pcr7]).unwrap_or([0; DIGEST])
}
