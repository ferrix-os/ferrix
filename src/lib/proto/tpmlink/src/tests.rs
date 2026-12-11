//! Each record both ways, and each refusal.

extern crate std;

use std::vec::Vec;

use super::{
    ANSWER_MOST, APPROVAL_BYTES, Answer, FLAG_REPLACE, FLAG_UPDATE_KEY, HEADER, KEY_BYTES,
    LinkError, RANDOM_MOST, REQUEST_MOST, Request, SECRET_MOST, STATE_BYTES, StateBody, Status,
};

fn encoded(request: &Request<'_>) -> Vec<u8> {
    let mut out = [0_u8; REQUEST_MOST];
    let length = request.encode(&mut out).unwrap();
    out[..length].to_vec()
}

#[test]
fn every_request_comes_back_as_it_went() {
    let secret = [0x42_u8; 67];
    for request in [
        Request::State { slot: 0 },
        Request::Unseal {
            slot: 7,
            approval: None,
        },
        Request::Seal {
            slot: 3,
            replace: false,
            update_key: None,
            secret: &secret,
        },
        Request::Seal {
            slot: 3,
            replace: true,
            update_key: None,
            secret: &secret[..SECRET_MOST.min(secret.len())],
        },
        Request::Random { count: 64 },
    ] {
        let bytes = encoded(&request);
        assert_eq!(Request::decode(&bytes), Ok(request));
    }
}

#[test]
fn a_seal_says_its_length_and_its_flag() {
    let bytes = encoded(&Request::Seal {
        slot: 1,
        replace: true,
        update_key: None,
        secret: &[9, 8, 7],
    });
    assert_eq!(&bytes, &[3, 1, 3, 0, FLAG_REPLACE, 0, 0, 0, 9, 8, 7]);
}

#[test]
fn bounds_are_refused_both_ways() {
    let mut out = [0_u8; REQUEST_MOST + 8];
    let long = [0_u8; SECRET_MOST + 1];
    let too_long = Request::Seal {
        slot: 0,
        replace: false,
        update_key: None,
        secret: &long,
    };
    assert_eq!(too_long.encode(&mut out), Err(LinkError::OutOfBounds));
    let random = Request::Random {
        count: u16::try_from(RANDOM_MOST + 1).unwrap(),
    };
    assert_eq!(random.encode(&mut out), Err(LinkError::OutOfBounds));
    assert_eq!(
        Request::State { slot: 8 }.encode(&mut out),
        Err(LinkError::OutOfBounds)
    );
    // The same, as bytes a unit wrote by hand.
    let mut seal = std::vec![3_u8, 0, 129, 0, 0, 0, 0, 0];
    seal.resize(HEADER + 129, 0);
    assert_eq!(Request::decode(&seal), Err(LinkError::OutOfBounds));
    assert_eq!(
        Request::decode(&[1, 8, 0, 0, 0, 0, 0, 0]),
        Err(LinkError::OutOfBounds)
    );
    assert_eq!(
        Request::decode(&[4, 0, 65, 0, 0, 0, 0, 0]),
        Err(LinkError::OutOfBounds)
    );
}

#[test]
fn a_malformed_request_is_refused() {
    // Too short; an unknown op; a reserved byte set; a payload where none
    // belongs; a length that is not the payload's; an unknown flag.
    for bytes in [
        &[1_u8, 0, 0, 0][..],
        &[9, 0, 0, 0, 0, 0, 0, 0],
        &[1, 0, 0, 0, 0, 0, 1, 0],
        &[2, 0, 1, 0, 0, 0, 0, 0, 5],
        &[3, 0, 4, 0, 0, 0, 0, 0, 1, 2],
        &[3, 0, 1, 0, 2, 0, 0, 0, 1],
        &[1, 0, 0, 0, FLAG_REPLACE, 0, 0, 0],
        &[4, 2, 8, 0, 0, 0, 0, 0],
    ] {
        assert_eq!(
            Request::decode(bytes),
            Err(LinkError::Malformed),
            "{bytes:?}"
        );
    }
}

#[test]
fn answers_come_back_and_only_a_done_one_carries_bytes() {
    let mut out = [0_u8; ANSWER_MOST];
    let state = StateBody {
        sealed: true,
        pcrs: [[4; 32], [7; 32], [9; 32]],
        epoch: 0x0102_0304,
    }
    .encode();
    let done = Answer {
        status: Status::Done,
        payload: &state,
    };
    let length = done.encode(&mut out).unwrap();
    let back = Answer::decode(&out[..length]).unwrap();
    assert_eq!(back, done);
    let body = StateBody::decode(back.payload).unwrap();
    assert_eq!(body.pcrs[2], [9; 32]);
    assert_eq!(body.epoch, 0x0102_0304);
    for status in [
        Status::Empty,
        Status::NotReleased,
        Status::Occupied,
        Status::Refused,
        Status::Failed,
        Status::OwnerAuthSet,
    ] {
        let length = Answer::bare(status).encode(&mut out).unwrap();
        assert_eq!(Answer::decode(&out[..length]), Ok(Answer::bare(status)));
    }
    let refused = Answer {
        status: Status::NotReleased,
        payload: &[1],
    };
    assert_eq!(refused.encode(&mut out), Err(LinkError::Malformed));
    assert_eq!(
        Answer::decode(&[2, 0, 1, 0, 0, 0, 0, 0, 1]),
        Err(LinkError::Malformed)
    );
    assert_eq!(
        Answer::decode(&[7, 0, 0, 0, 0, 0, 0, 0]),
        Err(LinkError::Malformed)
    );
}

#[test]
fn a_state_body_is_exactly_its_size_and_its_flag_a_bool() {
    let mut bytes = [0_u8; STATE_BYTES];
    assert!(StateBody::decode(&bytes).is_ok_and(|body| !body.sealed));
    bytes[0] = 2;
    assert_eq!(StateBody::decode(&bytes), Err(LinkError::Malformed));
    assert_eq!(
        StateBody::decode(&bytes[..STATE_BYTES - 1]),
        Err(LinkError::Malformed)
    );
}

#[test]
fn a_grant_comes_back_and_each_bad_field_is_refused() {
    use super::{GRANT_BYTES, Grant, MODE_SEAL_AND_UNSEAL};
    let grant = Grant {
        link: 3,
        slot: 2,
        mode: MODE_SEAL_AND_UNSEAL,
        job: 0x1234_5678,
    };
    let bytes = grant.encode();
    assert_eq!(&bytes[..4], b"TPMG");
    assert_eq!(Grant::decode(&bytes), Ok(grant));
    let mut slot = bytes;
    slot[6] = 8;
    assert_eq!(Grant::decode(&slot), Err(LinkError::OutOfBounds));
    let mut mode = bytes;
    mode[7] = 0;
    assert_eq!(Grant::decode(&mode), Err(LinkError::Malformed));
    let mut kernel = bytes;
    kernel[8..].fill(0);
    assert_eq!(Grant::decode(&kernel), Err(LinkError::Malformed));
    let mut magic = bytes;
    magic[0] = b'X';
    assert_eq!(Grant::decode(&magic), Err(LinkError::Malformed));
    assert_eq!(
        Grant::decode(&bytes[..GRANT_BYTES - 1]),
        Err(LinkError::Malformed)
    );
}

#[test]
fn an_answer_holds_a_whole_secret() {
    use super::PAYLOAD_MOST;
    let secret = [7_u8; SECRET_MOST];
    let mut out = [0_u8; ANSWER_MOST];
    let answer = Answer {
        status: Status::Done,
        payload: &secret,
    };
    let length = answer.encode(&mut out).unwrap();
    assert_eq!(length, HEADER + SECRET_MOST);
    assert_eq!(PAYLOAD_MOST, SECRET_MOST.max(STATE_BYTES));
    assert_eq!(Answer::decode(&out[..length]).unwrap().payload, &secret[..]);
}

#[test]
fn a_seal_under_an_update_key_and_its_approved_unseal_come_back() {
    let key = [0x5A_u8; KEY_BYTES];
    let approval = [0xA5_u8; APPROVAL_BYTES];
    let secret = [3_u8; SECRET_MOST];
    for request in [
        Request::Seal {
            slot: 2,
            replace: true,
            update_key: Some(&key),
            secret: &secret,
        },
        Request::Unseal {
            slot: 2,
            approval: Some(&approval),
        },
        Request::RaiseEpoch { slot: 2, to: 7 },
    ] {
        let bytes = encoded(&request);
        assert!(bytes.len() <= REQUEST_MOST);
        assert_eq!(Request::decode(&bytes), Ok(request));
    }
    let bytes = encoded(&Request::Seal {
        slot: 0,
        replace: false,
        update_key: Some(&key),
        secret: &[1],
    });
    assert_eq!(&bytes[..8], &[3, 0, 65, 0, FLAG_UPDATE_KEY, 0, 0, 0]);
    assert_eq!(&bytes[8..8 + KEY_BYTES], &key[..]);
}

#[test]
fn a_short_key_a_short_approval_or_a_bad_epoch_request_is_refused() {
    let mut out = [0_u8; REQUEST_MOST];
    let short = Request::Seal {
        slot: 0,
        replace: false,
        update_key: Some(&[1; KEY_BYTES - 1]),
        secret: &[1],
    };
    assert_eq!(short.encode(&mut out), Err(LinkError::Malformed));
    let approval = Request::Unseal {
        slot: 0,
        approval: Some(&[1; APPROVAL_BYTES - 1]),
    };
    assert_eq!(approval.encode(&mut out), Err(LinkError::Malformed));
    // A keyed seal shorter than its key; an approval one byte short; an epoch
    // of seven bytes; a keyed seal past its bound.
    let mut keyed = std::vec![3_u8, 0, 10, 0, FLAG_UPDATE_KEY, 0, 0, 0];
    keyed.resize(HEADER + 10, 0);
    assert_eq!(Request::decode(&keyed), Err(LinkError::Malformed));
    let mut unseal = std::vec![2_u8, 0, 183, 0, 0, 0, 0, 0];
    unseal.resize(HEADER + 183, 0);
    assert_eq!(Request::decode(&unseal), Err(LinkError::Malformed));
    assert_eq!(
        Request::decode(&[5, 0, 7, 0, 0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7]),
        Err(LinkError::Malformed)
    );
    let mut long = std::vec![3_u8, 0, 193, 0, FLAG_UPDATE_KEY, 0, 0, 0];
    long.resize(HEADER + 193, 0);
    assert_eq!(Request::decode(&long), Err(LinkError::OutOfBounds));
}
