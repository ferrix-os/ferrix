//! The wire format and each command's bytes and response checks, on fixtures
//! written here; `tests/swtpm.rs` runs the operations against a TPM.

extern crate std;

use std::vec::Vec;

use crate::commands::{
    self, PRIVATE_MOST, PUBLIC_MOST, create_primary, open, read_created, read_pcrs, read_unsealed,
};
use crate::wire::{Reader, Writer};
use crate::{
    Error, MAX_SEALED, Pcrs, SEAL_PCRS, ST_NO_SESSIONS, ST_SESSIONS, is_handle_error,
    is_policy_fail,
};

/// A response: the header, then `body`.
fn response(tag: u16, code: u32, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&tag.to_be_bytes());
    out.extend_from_slice(&u32::try_from(10 + body.len()).unwrap().to_be_bytes());
    out.extend_from_slice(&code.to_be_bytes());
    out.extend_from_slice(body);
    out
}

#[test]
fn a_command_that_does_not_fit_is_too_long_not_a_panic() {
    let mut small = [0_u8; 12];
    let mut writer = Writer::command(&mut small, ST_NO_SESSIONS, 0x17B);
    writer.u32(7);
    assert_eq!(writer.finish(), Err(Error::TooLong));
}

#[test]
fn a_reader_refuses_past_its_end_and_past_a_fields_bound() {
    let mut reader = Reader::new(&[0, 3, 1, 2]);
    assert_eq!(reader.clone().sized(2), Err(Error::Malformed));
    assert_eq!(reader.sized(3), Err(Error::Malformed));
    assert_eq!(Reader::new(&[1]).u16(), Err(Error::Malformed));
}

#[test]
fn the_storage_keys_create_primary_is_the_specifications_bytes() {
    let mut buf = [0_u8; 256];
    let length = create_primary(&mut buf).unwrap();
    let expected: &[u8] = &[
        0x80, 0x02, 0x00, 0x00, 0x00, 0x43, 0x00, 0x00, 0x01, 0x31, // header
        0x40, 0x00, 0x00, 0x01, // the owner hierarchy
        0x00, 0x00, 0x00, 0x09, 0x40, 0x00, 0x00, 0x09, 0x00, 0x00, 0x01, 0x00,
        0x00, // password
        0x00, 0x04, 0x00, 0x00, 0x00, 0x00, // inSensitive
        0x00, 0x1A, 0x00, 0x23, 0x00, 0x0B, 0x00, 0x03, 0x04, 0x72, 0x00, 0x00, // inPublic
        0x00, 0x06, 0x00, 0x80, 0x00, 0x43, 0x00, 0x10, 0x00, 0x03, 0x00, 0x10, 0x00, 0x00, 0x00,
        0x00, // AES-128-CFB, no scheme, P-256, no KDF, an empty point
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // outsideInfo, creationPCR
    ];
    assert_eq!(&buf[..length], expected);
}

#[test]
fn the_seals_pcrs_are_four_seven_and_nine() {
    assert_eq!(SEAL_PCRS.select(), [0b1001_0000, 0b0000_0010, 0]);
    assert_eq!(SEAL_PCRS.count(), 3);
    assert!(SEAL_PCRS.holds(9) && !SEAL_PCRS.holds(8) && !SEAL_PCRS.holds(30));
    assert_eq!(Pcrs::of(&[4, 24]).count(), 0);
}

#[test]
fn a_response_whose_size_is_not_its_length_is_refused() {
    let mut bytes = response(ST_NO_SESSIONS, 0, &[0, 0]);
    bytes.push(0);
    assert_eq!(open(&bytes, false).err(), Some(Error::Malformed));
}

#[test]
fn a_response_with_the_wrong_tag_is_refused() {
    let bytes = response(ST_NO_SESSIONS, 0, &[]);
    assert_eq!(open(&bytes, true).err(), Some(Error::Malformed));
}

#[test]
fn a_failed_policy_is_not_released_and_other_codes_are_the_tpms() {
    assert!(is_policy_fail(0x99D) && is_policy_fail(0x09D) && !is_policy_fail(0x18B));
    assert!(is_handle_error(0x18B) && !is_handle_error(0x99D));
    let failed = response(ST_NO_SESSIONS, 0x99D, &[]);
    assert_eq!(open(&failed, true).err(), Some(Error::NotReleased));
    let other = response(ST_NO_SESSIONS, 0x101, &[]);
    assert_eq!(open(&other, false).err(), Some(Error::Tpm(0x101)));
}

/// A `PCR_Read` response for `select` with `count` values of `size` bytes.
fn pcr_response(select: [u8; 3], count: u32, size: u16) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&7_u32.to_be_bytes());
    body.extend_from_slice(&1_u32.to_be_bytes());
    body.extend_from_slice(&0x000B_u16.to_be_bytes());
    body.push(3);
    body.extend_from_slice(&select);
    body.extend_from_slice(&count.to_be_bytes());
    for index in 0..count {
        body.extend_from_slice(&size.to_be_bytes());
        body.extend(core::iter::repeat_n(
            u8::try_from(index).unwrap(),
            usize::from(size),
        ));
    }
    response(ST_NO_SESSIONS, 0, &body)
}

#[test]
fn pcr_values_are_read_only_for_the_selection_asked() {
    let mut out = [[0_u8; 32]; 3];
    let good = pcr_response(SEAL_PCRS.select(), 3, 32);
    assert_eq!(read_pcrs(&good, SEAL_PCRS, &mut out), Ok(3));
    assert_eq!(out[2], [2; 32]);
    let other = pcr_response(Pcrs::of(&[0, 7, 9]).select(), 3, 32);
    assert_eq!(
        read_pcrs(&other, SEAL_PCRS, &mut out),
        Err(Error::Malformed)
    );
    let short = pcr_response(SEAL_PCRS.select(), 2, 32);
    assert_eq!(
        read_pcrs(&short, SEAL_PCRS, &mut out),
        Err(Error::Malformed)
    );
    let sha1 = pcr_response(SEAL_PCRS.select(), 3, 20);
    assert_eq!(read_pcrs(&sha1, SEAL_PCRS, &mut out), Err(Error::Malformed));
}

/// A response with sessions carrying `parameters`, and an empty auth area.
fn with_parameters(parameters: &[u8]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&u32::try_from(parameters.len()).unwrap().to_be_bytes());
    body.extend_from_slice(parameters);
    body.extend_from_slice(&[0, 0, 1, 0, 0]);
    response(ST_SESSIONS, 0, &body)
}

#[test]
fn an_unsealed_secret_past_the_tpms_bound_is_refused() {
    let mut out = [0_u8; 256];
    let mut parameters = Vec::new();
    parameters.extend_from_slice(&u16::try_from(MAX_SEALED + 1).unwrap().to_be_bytes());
    parameters.resize(2 + MAX_SEALED + 1, 0xAA);
    assert_eq!(
        read_unsealed(&with_parameters(&parameters), &mut out),
        Err(Error::Malformed)
    );
    let fits = [0, 2, 0x11, 0x22];
    assert_eq!(read_unsealed(&with_parameters(&fits), &mut out), Ok(2));
    assert_eq!(&out[..2], &[0x11, 0x22]);
}

#[test]
fn a_parameter_size_past_the_response_is_refused() {
    let mut body = Vec::new();
    body.extend_from_slice(&100_u32.to_be_bytes());
    body.extend_from_slice(&[0, 0]);
    let bytes = response(ST_SESSIONS, 0, &body);
    let mut out = [0_u8; 8];
    assert_eq!(read_unsealed(&bytes, &mut out), Err(Error::Malformed));
}

#[test]
fn a_created_objects_parts_past_their_bounds_are_refused() {
    let mut private = [0_u8; PRIVATE_MOST];
    let mut public = [0_u8; PUBLIC_MOST];
    let mut parameters = Vec::new();
    parameters.extend_from_slice(&u16::try_from(PRIVATE_MOST).unwrap().to_be_bytes());
    parameters.resize(2 + PRIVATE_MOST, 1);
    parameters.extend_from_slice(&[0, 1, 9]);
    let refused = read_created(&with_parameters(&parameters), &mut private, &mut public);
    assert_eq!(refused, Err(Error::Malformed));
    let good = [0, 2, 5, 6, 0, 1, 9, 0, 0];
    assert_eq!(
        read_created(&with_parameters(&good), &mut private, &mut public),
        Ok((4, 3))
    );
    assert_eq!(&private[..4], &[0, 2, 5, 6]);
    assert_eq!(&public[..3], &[0, 1, 9]);
}

#[test]
fn a_secret_past_the_tpms_bound_is_not_sent() {
    let mut buf = [0_u8; 1024];
    let secret = [0_u8; MAX_SEALED + 1];
    assert_eq!(
        commands::create_sealed(&mut buf, 0x8000_0000, &secret, &[0; 32]),
        Err(Error::TooLong)
    );
}

#[test]
fn only_the_storage_hierarchys_available_handles_may_hold_a_seal() {
    // TCG's registry v1.9, Table 12: storage "Available" is 81 00 80 00 to 81 00 FF FF.
    assert!(crate::may_hold(0x8100_8000) && crate::may_hold(0x8100_FF07));
    assert!(crate::may_hold(0x8100_FFFF));
    // Storage primary keys, storage Reserved, endorsement, Infrastructure WG, the
    // remainder above, and the platform's.
    for refused in [
        0x8100_0001,
        0x8100_0F00,
        0x8100_7FFF,
        0x8101_0001,
        0x8101_8000,
        0x8102_0000,
        0x817F_FF00,
        0x8180_0000,
        0x80FF_FFFF,
    ] {
        assert!(!crate::may_hold(refused), "{refused:#x}");
    }
}
