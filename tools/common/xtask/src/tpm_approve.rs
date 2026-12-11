//! An operator's approval of an image for a TPM slot sealed under an update key
//! (`docs/microkernel/TPM-SEALED-KEYS.md` §14, NS-14; ledger 11973 U1-U5, 11984
//! D1-D5): `cargo xtask tpm-approve --from <ESP> --epoch <E> --key <PEM> --slot <N>
//! --out <FILE>` works out the image's PCR 9 from its own files (`tpm_pcr`), the
//! policy an approval of it at epoch E approves, and has `openssl` sign `H(A ‖
//! policyRef)` with the key: the private key is read by `openssl` alone, never by
//! this program. The approval is the public file `approve-slot-<N>` the slot's
//! holder is handed.
//!
//! The release key is a file outside every repository, under
//! `~/.local/share/ferrix` on the operator's machine (the customer, 2026-12-11; a
//! hardware token later), for example `~/.local/share/ferrix/keys/tpm-update.pem`.
//! The two test keys under `tools/common/data/tpm-fixture` are refused under any
//! profile that carries a claim, here and in every image (`refuse_test_keys`).

use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};

use ferrix_tpm2::policy::{self, Approval, Point, Signature};

use crate::args::Args;
use crate::task::Task;
use crate::{Error, Result};

pub(crate) const TASKS: &[Task] = &[Task {
    name: "tpm-approve",
    help_at: 837,
    help: &[
        "tpm-approve   --from <ESP> --epoch <E> --key <PEM> --slot <N> --out <FILE>: the approval of the image under",
        "              <ESP>/FERRIX for a TPM slot sealed under an update key, signed by openssl (TPM-SEALED-KEYS.md §14)",
    ],
    run: |_, args| run(args),
}];

/// The NS-14 rows' update key: a test key, never a release key.
pub(crate) const TEST_KEY: &str = "tools/common/data/tpm-fixture/test-update-key.pem";
/// The other test key, whose approvals the rows show refused.
pub(crate) const TEST_OTHER_KEY: &str = "tools/common/data/tpm-fixture/test-other-key.pem";
/// The two test keys' public points, x then y, in hex: what no image or approval
/// of a profile that carries a claim may hold.
const TEST_POINTS: [&str; 2] = [
    "84ccda12fd5c5cddc846e5e10357c3e0d1850754ca927637b527abceabb424b0b5e6657e63a946419c6ac553d4d2051c07231bfe19cc01bd5d5d59d519344a8f",
    "bf397820eb3bb51785dc36bfba8094463409efaeb1c352d2e6a9b6cb00ea38fb8b6f19fceb1452cf9f9d1f2d0ee9e42c93dfba97ff1258cf36a54646dd1ecd00",
];
/// An update key file's first bytes, as the holder reads it; x and y follow.
pub(crate) const KEY_FILE_MAGIC: &[u8; 8] = b"FXUPDKEY";

/// `bytes` as lowercase hex.
pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The test keys' points' bytes.
fn test_points() -> Vec<Vec<u8>> {
    TEST_POINTS
        .iter()
        .map(|text| {
            (0..text.len())
                .step_by(2)
                .filter_map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok())
                .collect()
        })
        .collect()
}

/// Refuse `bytes`, named `what`, when they hold a test key's public point and
/// `level` is a claimed one (anything but `none`).
pub(crate) fn refuse_test_keys_at(level: &str, what: &str, bytes: &[u8]) -> Result<()> {
    if level == "none" {
        return Ok(());
    }
    for point in test_points() {
        if bytes
            .windows(point.len())
            .any(|window| window == point.as_slice())
        {
            return Err(Error::new(format!(
                "{what} holds a TPM update test key's public point, and this build is a claimed \
                 profile's (level {level}): the test keys go only into images of level none \
                 (TPM-SEALED-KEYS.md section 14, ledger 11973 U3)"
            )));
        }
    }
    Ok(())
}

/// [`refuse_test_keys_at`] at this run's level; a run whose flags do not resolve is
/// treated as claimed.
pub(crate) fn refuse_test_keys(what: &str, bytes: &[u8]) -> Result<()> {
    let level =
        crate::flags::this_run().map_or_else(|_| "present".to_owned(), |run| run.level.clone());
    refuse_test_keys_at(&level, what, bytes)
}

/// `key`'s public point, from `openssl pkey -pubout`: the last 65 bytes of its
/// `SubjectPublicKeyInfo`, an uncompressed P-256 point.
pub(crate) fn public_point(key: &Path) -> Result<Point> {
    let out = Command::new("openssl")
        .args(["pkey", "-pubout", "-outform", "DER", "-in"])
        .arg(key)
        .output()
        .map_err(|error| Error::new(format!("openssl could not be started: {error}")))?;
    if !out.status.success() {
        return Err(Error::new(format!(
            "openssl pkey -in {}: {}",
            key.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    let der = &out.stdout;
    let tail = der
        .len()
        .checked_sub(65)
        .and_then(|at| der.get(at..))
        .ok_or_else(|| Error::new(format!("{}: no public point", key.display())))?;
    let (first, coordinates) = tail.split_first().unwrap_or((&0, &[]));
    let (x, y) = coordinates.split_at(32.min(coordinates.len()));
    match (*first, <[u8; 32]>::try_from(x), <[u8; 32]>::try_from(y)) {
        (4, Ok(x), Ok(y)) => Ok(Point { x, y }),
        _ => Err(Error::new(format!(
            "{}: not an uncompressed P-256 point: is it an EC P-256 key?",
            key.display()
        ))),
    }
}

/// One DER INTEGER of at most 33 bytes at the start of `der`, left-padded to 32:
/// the value and what follows it.
fn integer(der: &[u8]) -> Option<([u8; 32], &[u8])> {
    let (&[2, length], rest) = der.split_first_chunk::<2>()? else {
        return None;
    };
    let (value, rest) = rest.split_at_checked(usize::from(length))?;
    let value = value.strip_prefix(&[0]).unwrap_or(value);
    let mut out = [0_u8; 32];
    out.get_mut(32_usize.checked_sub(value.len())?..)?
        .copy_from_slice(value);
    Some((out, rest))
}

/// An ECDSA signature's DER, `SEQUENCE { r INTEGER, s INTEGER }`, as r and s.
fn signature_of(der: &[u8]) -> Option<Signature> {
    let (&[0x30, length], body) = der.split_first_chunk::<2>()? else {
        return None;
    };
    if usize::from(length) != body.len() {
        return None;
    }
    let (r, rest) = integer(body)?;
    let (s, rest) = integer(rest)?;
    rest.is_empty().then_some(Signature { r, s })
}

/// `digest` signed by `key` with `openssl pkeyutl -sign`: ECDSA over the digest as
/// it is, which is what `TPM2_VerifySignature` checks. The key stays in openssl.
pub(crate) fn sign(key: &Path, digest: &[u8; 32]) -> Result<Signature> {
    let mut child = Command::new("openssl")
        .args(["pkeyutl", "-sign", "-inkey"])
        .arg(key)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| Error::new(format!("openssl could not be started: {error}")))?;
    if let Some(mut input) = child.stdin.take() {
        input.write_all(digest)?;
    }
    let out = child.wait_with_output()?;
    if !out.status.success() {
        return Err(Error::new(format!(
            "openssl pkeyutl -sign -inkey {}: {}",
            key.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    signature_of(&out.stdout)
        .ok_or_else(|| Error::new("openssl's signature is not an ECDSA signature's DER"))
}

/// The approval of `pcr9` at `epoch` for `slot`, signed by `key`.
pub(crate) fn approve(key: &Path, slot: u8, epoch: u64, pcr9: &[u8; 32]) -> Result<Approval> {
    let reference = policy::slot_policy_ref(slot)
        .ok_or_else(|| Error::new(format!("slot {slot}: a slot is 0 to 7")))?;
    let point = public_point(key)?;
    let approved = policy::approved_policy(epoch, pcr9);
    let signature = sign(key, &policy::approval_digest(&approved, &reference))?;
    Ok(Approval {
        slot,
        epoch,
        approved,
        key: point,
        signature,
    })
}

/// The update key's file as an image carries it for the holder (a data file, so
/// its digest is in the description): [`KEY_FILE_MAGIC`], x, y.
pub(crate) fn key_file(point: &Point) -> Vec<u8> {
    let mut out = KEY_FILE_MAGIC.to_vec();
    out.extend_from_slice(&point.x);
    out.extend_from_slice(&point.y);
    out
}

fn run(args: &Args) -> Result<()> {
    let need = |given: &Option<String>, what: &str| {
        given
            .clone()
            .ok_or_else(|| Error::new(format!("tpm-approve needs {what}")))
    };
    let esp = need(&args.from, "--from <ESP>, the directory holding FERRIX/")?;
    let key = need(&args.approve.key, "--key <PEM>, the update key's file")?;
    let out = need(&args.approve.out, "--out <FILE>, where the approval goes")?;
    let epoch: u64 = need(&args.approve.epoch, "--epoch <E>")?
        .parse()
        .map_err(|_| Error::new("--epoch: a whole number"))?;
    let slot: u8 = need(&args.approve.slot, "--slot <N>")?
        .parse()
        .ok()
        .filter(|slot| *slot < 8)
        .ok_or_else(|| Error::new("--slot: 0 to 7"))?;
    let key = Path::new(&key);
    let point = public_point(key)?;
    let mut public = point.x.to_vec();
    public.extend_from_slice(&point.y);
    refuse_test_keys(&format!("the key {}", key.display()), &public)?;
    let pcr9 = crate::tpm_pcr::pcr9_of_esp(Path::new(&esp))?;
    let approval = approve(key, slot, epoch, &pcr9)?;
    std::fs::write(&out, approval.encode())
        .map_err(|error| Error::new(format!("{out}: {error}")))?;
    println!(
        "tpm-approve slot {slot} epoch {epoch} PCR 9 {} approved {} -> {out}",
        hex(&pcr9),
        hex(&approval.approved)
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_signatures_der_is_r_and_s_left_padded() {
        let mut der = vec![0x30, 0x45, 0x02, 0x21, 0x00];
        der.extend_from_slice(&[0x81; 32]);
        der.extend_from_slice(&[0x02, 0x20]);
        der.extend_from_slice(&[0x11; 32]);
        let signature = signature_of(&der).unwrap();
        assert_eq!(signature.r, [0x81; 32]);
        assert_eq!(signature.s, [0x11; 32]);
        let short = [0x30, 0x06, 0x02, 0x01, 0x05, 0x02, 0x01, 0x07];
        let signature = signature_of(&short).unwrap();
        assert_eq!(signature.r[31], 5);
        assert_eq!(signature.r[..31], [0; 31]);
        assert_eq!(signature.s[31], 7);
        assert!(signature_of(&der[..der.len() - 1]).is_none());
        assert!(signature_of(&[0x30, 0x00]).is_none());
    }

    #[test]
    fn the_test_keys_are_refused_only_under_a_claim() {
        let points = test_points();
        let mut image = b"some files".to_vec();
        image.extend_from_slice(&points[1]);
        assert!(refuse_test_keys_at("none", "an image", &image).is_ok());
        let refused = refuse_test_keys_at("present", "an image", &image).unwrap_err();
        assert!(refused.to_string().contains("test key"), "{refused}");
        assert!(refuse_test_keys_at("present", "an image", b"no key").is_ok());
    }

    /// The points written above are the committed keys', where openssl is installed.
    #[test]
    fn the_test_points_are_the_committed_keys() {
        let root = crate::paths::workspace_root();
        for (path, point) in [TEST_KEY, TEST_OTHER_KEY].iter().zip(test_points()) {
            let Ok(public) = public_point(&root.join(path)) else {
                return;
            };
            let mut both = public.x.to_vec();
            both.extend_from_slice(&public.y);
            assert_eq!(both, point, "{path}");
        }
    }
}
