//! Canonical certificate body shared by the issuer and freestanding client.
extern crate alloc;
use self::alloc::{format, vec, vec::Vec};
// Fixed X.509 v3 profile, no external strings or ASN.1 input.
fn der(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
    let n: usize = parts.iter().map(|p| p.len()).sum();
    let mut out = vec![tag];
    match n {
        0..128 => out.push(n as u8),
        128..256 => out.extend([129, n as u8]),
        _ => out.extend([130, (n >> 8) as u8, n as u8]),
    }
    for p in parts {
        out.extend_from_slice(p);
    }
    out
}
fn date(s: u64) -> Option<Vec<u8>> {
    let d = time::OffsetDateTime::from_unix_timestamp(s.try_into().ok()?).ok()?;
    let text = format!(
        "{:04}{:02}{:02}{:02}{:02}{:02}Z",
        d.year(),
        u8::from(d.month()),
        d.day(),
        d.hour(),
        d.minute(),
        d.second()
    );
    Some(if d.year() < 2050 {
        der(23, &[&text.as_bytes()[2..]])
    } else {
        der(24, &[text.as_bytes()])
    })
}
pub(crate) fn tbs(pk: &[u8; 32], now: u64, automatic: bool) -> Option<Vec<u8>> {
    let alg = b"\x30\x05\x06\x03\x2b\x65\x70";
    let subject = b"\x30\x12\x31\x10\x30\x0e\x06\x03\x55\x04\x03\x0c\x07fg-lode";

    let mut serial = pk[..16].to_vec();
    serial[0] = 1;
    let validity = der(
        48,
        &[
            &date(now.checked_sub(if automatic { 0 } else { 300 })?)?,
            &date(now.checked_add(if automatic { 86400 } else { 7 * 86400 })?)?,
        ],
    );
    let spki = der(48, &[alg, &der(3, &[&[0], pk])]);
    // Critical CA=false, digitalSignature only, id-kp-clientAuth.
    let ext=der(163,&[&der(48,&[
 b"\x30\x0c\x06\x03\x55\x1d\x13\x01\x01\xff\x04\x02\x30\x00",
 b"\x30\x0e\x06\x03\x55\x1d\x0f\x01\x01\xff\x04\x04\x03\x02\x07\x80",
 b"\x30\x13\x06\x03\x55\x1d\x25\x04\x0c\x30\x0a\x06\x08\x2b\x06\x01\x05\x05\x07\x03\x02"])]);
    let tbs = der(
        48,
        &[
            b"\xa0\x03\x02\x01\x02",
            &der(2, &[&serial]),
            alg,
            if automatic {
                b"\x30\x12\x31\x10\x30\x0e\x06\x03\x55\x04\x03\x0c\x07lode-ca"
            } else {
                subject
            },
            &validity,
            subject,
            &spki,
            &ext,
        ],
    );
    Some(tbs)
}
pub(crate) fn certificate(tbs: &[u8], sig: &[u8; 64]) -> Vec<u8> {
    let alg = b"\x30\x05\x06\x03\x2b\x65\x70";
    der(48, &[tbs, alg, &der(3, &[&[0], sig])])
}
