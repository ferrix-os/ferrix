//! The policy digests against values worked out apart, with Python's
//! `hashlib` from Part 2's structures and Part 3's updates (the script is in
//! the commit's message), and the approval's bytes both ways.

extern crate std;

use std::vec::Vec;

use crate::policy::{
    APPROVAL_BYTES, Approval, Point, Signature, approval_digest, approved_policy, counter_name,
    key_name, object_policy, policy_authorize, slot_policy_ref,
};
use crate::{EPOCH_IN_APPROVAL, Error};

fn hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(text.get(at..at + 2).unwrap(), 16).unwrap())
        .collect()
}

fn key() -> Point {
    let mut x = [0_u8; 32];
    let mut y = [0_u8; 32];
    for (index, byte) in x.iter_mut().enumerate() {
        *byte = u8::try_from(index + 1).unwrap();
    }
    for (index, byte) in y.iter_mut().enumerate() {
        *byte = u8::try_from(index + 33).unwrap();
    }
    Point { x, y }
}

#[test]
fn the_counters_name_is_its_written_public_areas() {
    assert_eq!(
        counter_name().to_vec(),
        hex("000b9ba84cdec004bee17b21d36e0017e1f09ab24af08d94c0d3fac4f7a67025dec5")
    );
}

#[test]
fn the_update_keys_name_is_its_public_areas() {
    assert_eq!(
        key_name(&key()).to_vec(),
        hex("000b2666a2904e6edbb891116315b72ec55dbcf52a8b849768210a208c7036fdc7a4")
    );
}

#[test]
fn the_object_policy_is_authorize_then_pcr_4_and_7() {
    let reference = slot_policy_ref(3).unwrap();
    assert_eq!(&reference, b"ferrix ns14 slot 3");
    assert_eq!(
        policy_authorize(&key_name(&key()), &reference).to_vec(),
        hex("448e9ba087915e892c5535579c52d3a3f85e7eb18a5c32adf8039e045dd66d55")
    );
    assert_eq!(
        object_policy(&key(), &reference, &[0x44; 32], &[0x77; 32]).to_vec(),
        hex("a397b43392accb64c45b7e568a4b8107c6ae6ac8efb6a3938aeb8eaf6ede32c8")
    );
}

#[test]
fn an_approval_is_the_epoch_then_pcr_9_signed_with_its_slot() {
    let approved = approved_policy(5, &[0x99; 32]);
    assert_eq!(
        approved.to_vec(),
        hex("656657014367208be1f1f977a350bce5f0805b6cbbd847ef946a3929149323de")
    );
    assert_eq!(
        approval_digest(&approved, &slot_policy_ref(3).unwrap()).to_vec(),
        hex("08bc9a041e4c7951fd6f0b7dd2d0bb6bd78fe45e6b7816cbd86d68805d4c02c9")
    );
    assert_ne!(approved_policy(6, &[0x99; 32]), approved);
    assert_ne!(approved_policy(5, &[0x98; 32]), approved);
    assert_eq!(slot_policy_ref(10), None);
}

#[test]
fn an_approval_comes_back_as_it_went_and_nothing_else_is_one() {
    let approval = Approval {
        slot: 2,
        epoch: 0x0102_0304_0506_0708,
        approved: [0xA1; 32],
        key: key(),
        signature: Signature {
            r: [0xB2; 32],
            s: [0xC3; 32],
        },
    };
    let bytes = approval.encode();
    assert_eq!(bytes.len(), APPROVAL_BYTES);
    assert_eq!(&bytes[..8], b"FXAPPRV\x01");
    assert_eq!(&bytes[16..24], &[1, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!(Approval::decode(&bytes), Ok(approval));
    assert_eq!(Approval::decode(&bytes[..183]), Err(Error::Malformed));
    let mut longer = bytes.to_vec();
    longer.push(0);
    assert_eq!(Approval::decode(&longer), Err(Error::Malformed));
    let mut reserved = bytes;
    reserved[12] = 1;
    assert_eq!(Approval::decode(&reserved), Err(Error::Malformed));
    let mut version = bytes;
    version[7] = 2;
    assert_eq!(Approval::decode(&version), Err(Error::Malformed));
}

/// Ledger 12005 L2: the epoch is in every approval of a build that can land.
/// The row's control plants `EPOCH_IN_APPROVAL = false`; this test fails
/// `check` on that plant, so it can never land.
#[test]
fn the_epoch_is_in_every_approval() {
    assert!(
        std::hint::black_box(EPOCH_IN_APPROVAL),
        "EPOCH_IN_APPROVAL is false: approvals would not name the epoch (ledger 11984 D1)"
    );
}
