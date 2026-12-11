//! The TPM 2.0 commands a native TPM service sends, and nothing else
//! (`docs/microkernel/TPM-SEALED-KEYS.md` §4): enough to seal a service's
//! secret to this boot's PCRs as a persistent object, to unseal it under the
//! same policy, to read PCRs, the TPM's `TPMA_PERMANENT` and random bytes.
//!
//! Every command is marshalled by this crate into a buffer of the caller's and
//! every response parsed by it, bounded: a response whose size field is not
//! its length, a `TPM2B` longer than the field it fills, or a missing byte is
//! [`Error::Malformed`], never a panic. There is no pass-through: no caller
//! can have this crate send bytes it did not build. The transport (the CRB
//! interface's registers in the service, a socket to `swtpm` in a host test)
//! is the caller's, behind [`Transport`]. Nothing here allocates.
//!
//! The sealed object has no authorisation value, `userWithAuth` clear, so its
//! policy alone releases it: `TPM2_PolicyPCR` over [`SEAL_PCRS`]'s SHA-256
//! values as they were when it was sealed. It is `fixedTPM`, `fixedParent` and
//! `noDA`, made under the owner hierarchy's ECC P-256 storage key (made again
//! from its fixed template each time, so nothing else is kept), and made
//! persistent at a handle of the storage hierarchy's range TCG leaves to operating
//! systems ([`PERSISTENT_AVAILABLE`]).
//!
//! A seal that survives updates (`TPM-SEALED-KEYS.md` §14, NS-14) names no
//! PCR 9: its policy is `TPM2_PolicyAuthorize` under an operator's update key
//! and a slot's `policyRef`, then `TPM2_PolicyPCR` over PCR 4 and 7. Each image
//! is released by a signed [`Approval`] of a policy over an epoch, which a
//! monotonic NV counter at [`COUNTER_INDEX`] bounds, and PCR 9; [`policy`]
//! computes every digest of it without a TPM, as the operator's tools do.

#![no_std]

mod commands;
pub mod crb;
pub mod policy;
mod tpm;
pub mod wire;

#[cfg(test)]
mod crb_tests;
#[cfg(test)]
mod policy_tests;
#[cfg(test)]
mod tests;

pub use policy::{Approval, Point, Signature};
pub use tpm::{KeyHierarchy, Step, Tpm, Transport};

/// A command with no sessions.
pub const ST_NO_SESSIONS: u16 = 0x8001;
/// A command with sessions.
pub const ST_SESSIONS: u16 = 0x8002;

/// `TPM2_EvictControl`.
pub const CC_EVICT_CONTROL: u32 = 0x0120;
/// `TPM2_CreatePrimary`.
pub const CC_CREATE_PRIMARY: u32 = 0x0131;
/// `TPM2_Create`.
pub const CC_CREATE: u32 = 0x0153;
/// `TPM2_Load`.
pub const CC_LOAD: u32 = 0x0157;
/// `TPM2_Unseal`.
pub const CC_UNSEAL: u32 = 0x015E;
/// `TPM2_FlushContext`.
pub const CC_FLUSH_CONTEXT: u32 = 0x0165;
/// `TPM2_ReadPublic`.
pub const CC_READ_PUBLIC: u32 = 0x0173;
/// `TPM2_StartAuthSession`.
pub const CC_START_AUTH_SESSION: u32 = 0x0176;
/// `TPM2_GetCapability`.
pub const CC_GET_CAPABILITY: u32 = 0x017A;
/// `TPM2_GetRandom`.
pub const CC_GET_RANDOM: u32 = 0x017B;
/// `TPM2_PCR_Read`.
pub const CC_PCR_READ: u32 = 0x017E;
/// `TPM2_PolicyPCR`.
pub const CC_POLICY_PCR: u32 = 0x017F;
/// `TPM2_PolicyGetDigest`.
pub const CC_POLICY_GET_DIGEST: u32 = 0x0189;
/// `TPM2_NV_DefineSpace`.
pub const CC_NV_DEFINE_SPACE: u32 = 0x012A;
/// `TPM2_NV_Increment`.
pub const CC_NV_INCREMENT: u32 = 0x0134;
/// `TPM2_PolicyNV`.
pub const CC_POLICY_NV: u32 = 0x0149;
/// `TPM2_NV_Read`.
pub const CC_NV_READ: u32 = 0x014E;
/// `TPM2_LoadExternal`.
pub const CC_LOAD_EXTERNAL: u32 = 0x0167;
/// `TPM2_PolicyAuthorize`.
pub const CC_POLICY_AUTHORIZE: u32 = 0x016A;
/// `TPM2_VerifySignature`.
pub const CC_VERIFY_SIGNATURE: u32 = 0x0177;

/// A `TPMT_TK_VERIFIED` ticket's tag.
pub const ST_VERIFIED: u16 = 0x8022;

/// The owner hierarchy.
pub const RH_OWNER: u32 = 0x4000_0001;
/// No handle.
pub const RH_NULL: u32 = 0x4000_0007;
/// The password session.
pub const RS_PW: u32 = 0x4000_0009;

/// SHA-256.
pub const ALG_SHA256: u16 = 0x000B;
/// AES.
pub const ALG_AES: u16 = 0x0006;
/// A keyed hash object: what a sealed data object is.
pub const ALG_KEYEDHASH: u16 = 0x0008;
/// None.
pub const ALG_NULL: u16 = 0x0010;
/// Elliptic curves.
pub const ALG_ECC: u16 = 0x0023;
/// CFB mode.
pub const ALG_CFB: u16 = 0x0043;
/// NIST P-256.
pub const ECC_NIST_P256: u16 = 0x0003;
/// ECDSA.
pub const ALG_ECDSA: u16 = 0x0018;

/// `TPM2_PolicyNV`'s operation "the index's value is at most the operand",
/// unsigned: `TPM_EO_UNSIGNED_LE`.
pub const EO_UNSIGNED_LE: u16 = 0x0009;

/// A policy session.
pub const SE_POLICY: u8 = 0x01;
/// A trial session: computes a policy's digest and authorises nothing.
pub const SE_TRIAL: u8 = 0x03;

/// The TPM's properties, for `TPM2_GetCapability`.
pub const CAP_TPM_PROPERTIES: u32 = 6;
/// `TPMA_PERMANENT`'s property.
pub const PT_PERMANENT: u32 = 0x0200;
/// `TPMA_PERMANENT.ownerAuthSet`.
pub const PERMANENT_OWNER_AUTH_SET: u32 = 1 << 0;
/// `TPMA_PERMANENT.lockoutAuthSet`.
pub const PERMANENT_LOCKOUT_AUTH_SET: u32 = 1 << 2;
/// `TPMA_PERMANENT.disableClear`.
pub const PERMANENT_DISABLE_CLEAR: u32 = 1 << 8;

/// `fixedTPM`.
pub const OBJECT_FIXED_TPM: u32 = 1 << 1;
/// `fixedParent`.
pub const OBJECT_FIXED_PARENT: u32 = 1 << 4;
/// `sensitiveDataOrigin`.
pub const OBJECT_SENSITIVE_DATA_ORIGIN: u32 = 1 << 5;
/// `userWithAuth`.
pub const OBJECT_USER_WITH_AUTH: u32 = 1 << 6;
/// `noDA`.
pub const OBJECT_NO_DA: u32 = 1 << 10;
/// `restricted`.
pub const OBJECT_RESTRICTED: u32 = 1 << 16;
/// `decrypt`.
pub const OBJECT_DECRYPT: u32 = 1 << 17;
/// `sign`.
pub const OBJECT_SIGN: u32 = 1 << 18;

/// The update key's attributes, as it is loaded by its public point alone: a
/// signing key, nothing fixed to this TPM.
pub const UPDATE_KEY_ATTRIBUTES: u32 = OBJECT_USER_WITH_AUTH | OBJECT_NO_DA | OBJECT_SIGN;

/// `TPMA_NV_OWNERWRITE`.
pub const NV_OWNERWRITE: u32 = 1 << 1;
/// `TPM_NT_COUNTER` in `TPMA_NV`'s type field.
pub const NV_COUNTER: u32 = 1 << 4;
/// `TPMA_NV_AUTHREAD`.
pub const NV_AUTHREAD: u32 = 1 << 18;
/// `TPMA_NV_NO_DA`.
pub const NV_NO_DA: u32 = 1 << 25;
/// `TPMA_NV_WRITTEN`: set by the TPM at the index's first increment.
pub const NV_WRITTEN: u32 = 1 << 29;
/// The epoch counter's attributes as it is defined (`TPM-SEALED-KEYS.md` §14,
/// ledger 11984 D2): a counter; only the owner's authorisation, which the TPM
/// service holds empty, increments it; any session reads it with its empty
/// auth value, which is how `TPM2_PolicyNV` reads it; no dictionary-attack
/// lockout. No `POLICY_DELETE`: Ferrix never undefines it.
pub const COUNTER_ATTRIBUTES: u32 = NV_OWNERWRITE | NV_COUNTER | NV_AUTHREAD | NV_NO_DA;
/// The epoch counter's NV index, in the owner's range, beside the slots'
/// persistent handles: the one NV index Ferrix defines.
pub const COUNTER_INDEX: u32 = 0x0180_FF00;
/// Whether an approval names the epoch (ledger 11984 D1). Never false in a
/// product; the row's control plants false, which takes `TPM2_PolicyNV` out
/// of both the approval an operator signs and the TPM service's sequence, to
/// show the row's refusal of an old epoch fail without it (D5).
pub const EPOCH_IN_APPROVAL: bool = true;

/// The storage key's attributes: a restricted decryption key, made by the TPM.
pub const STORAGE_ATTRIBUTES: u32 = OBJECT_FIXED_TPM
    | OBJECT_FIXED_PARENT
    | OBJECT_SENSITIVE_DATA_ORIGIN
    | OBJECT_USER_WITH_AUTH
    | OBJECT_NO_DA
    | OBJECT_RESTRICTED
    | OBJECT_DECRYPT;
/// The sealed object's attributes: no `userWithAuth`, so its policy alone
/// releases it; no `sensitiveDataOrigin`, since the caller gives the data.
pub const SEALED_ATTRIBUTES: u32 = OBJECT_FIXED_TPM | OBJECT_FIXED_PARENT | OBJECT_NO_DA;

/// The most bytes a sealed data object holds: TPM 2.0's `MAX_SYM_DATA`.
pub const MAX_SEALED: usize = 128;
/// A SHA-256 digest's bytes.
pub const DIGEST: usize = 32;
/// A SHA-256 `TPM2B_NAME`'s bytes: the algorithm, then the digest.
pub const NAME: usize = 2 + DIGEST;
/// The bytes of a session's caller nonce this crate sends.
pub const NONCE: usize = 16;

/// The storage hierarchy's persistent handles TCG leaves to operating systems and
/// applications: "Available" in Table 12 of the *Registry of Reserved TPM 2.0 Handles
/// and Localities*, version 1.9 (December 7, 2026). The storage, endorsement and
/// platform primary keys', the Infrastructure WG's and every Reserved range lie
/// outside it.
pub const PERSISTENT_AVAILABLE: core::ops::RangeInclusive<u32> = 0x8100_8000..=0x8100_FFFF;

/// Whether a sealed object may be made persistent at `handle`, or looked for or
/// evicted there: [`PERSISTENT_AVAILABLE`] alone.
#[must_use]
pub const fn may_hold(handle: u32) -> bool {
    handle >= *PERSISTENT_AVAILABLE.start() && handle <= *PERSISTENT_AVAILABLE.end()
}

/// The PCRs a seal's policy names (`TPM-SEALED-KEYS.md` §3): the loader as the
/// firmware measured it, Secure Boot's state, and what the loader measured.
pub const SEAL_PCRS: Pcrs = Pcrs::of(&[4, 7, 9]);

/// Why a command did not do what was asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// A command did not fit its buffer, or an argument passed its bound.
    TooLong,
    /// A response this crate refuses: a wrong size, tag or count.
    Malformed,
    /// The TPM answered with this response code.
    Tpm(u32),
    /// The seal's policy failed: this boot's PCRs are not the ones it was
    /// sealed under (`TPM_RC_POLICY_FAIL`).
    NotReleased,
    /// No object at the handle.
    Absent,
    /// The handle already holds an object.
    Occupied,
    /// The owner hierarchy has an authorisation value this crate does not have.
    OwnerAuthSet,
    /// A handle [`may_hold`] refuses, or no PCR.
    Refused,
    /// The transport failed.
    Transport,
    /// A seal under the update key was not released: the TPM refused at this
    /// step of the sequence (`TPM-SEALED-KEYS.md` §14), and nothing was
    /// deleted.
    Withheld(Step),
}

/// A set of PCRs 0 to 23, of the SHA-256 bank.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pcrs(u32);

impl Pcrs {
    /// The set of `indices`; an index past 23 leaves the set empty, which
    /// every command here refuses.
    #[must_use]
    pub const fn of(indices: &[u8]) -> Pcrs {
        let mut bits = 0_u32;
        let mut rest = indices;
        while let [index, tail @ ..] = rest {
            if *index > 23 {
                return Pcrs(0);
            }
            bits |= 1_u32 << *index;
            rest = tail;
        }
        Pcrs(bits)
    }

    /// How many PCRs it holds.
    #[must_use]
    pub const fn count(self) -> usize {
        self.0.count_ones() as usize
    }

    /// Whether it holds `index`.
    #[must_use]
    pub const fn holds(self, index: u8) -> bool {
        index < 24 && self.0 & (1 << index) != 0
    }

    /// Its `pcrSelect` bytes, PCR 0 in the first byte's lowest bit.
    #[must_use]
    pub const fn select(self) -> [u8; 3] {
        let [low, middle, high, _] = self.0.to_le_bytes();
        [low, middle, high]
    }
}

/// Whether `code` is the response code of a failed policy, whichever session
/// or parameter it names.
#[must_use]
pub const fn is_policy_fail(code: u32) -> bool {
    code & 0x80 != 0 && code & 0x3F == 0x1D
}

/// Whether `code` is the response code of a handle that names nothing.
#[must_use]
pub const fn is_handle_error(code: u32) -> bool {
    code & 0x80 != 0 && code & 0x3F == 0x0B
}
