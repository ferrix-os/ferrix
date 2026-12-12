//! NS-7b D1. Object ids, sender stamps and the result of holding a VMO
//! are inputs here. The kernel's checks belong to the guest rows.

use super::{APP_LIMIT, ATTACH, GRANT_BYTES, Grant, Mode, Refusal, SECRETS_LIMIT, Session};

const GRANT: Grant<'static> = Grant {
    link: 7,
    job: 0x0807_0605_0403_0201,
    label: b"ferrix-svc-site",
    dir: b"site/www",
    mode: Mode::ReadOnly,
    max_bytes: 2 << 30,
};
const MANAGER: u64 = 10;
const END: u64 = 13;

fn vector() -> [u8; 232] {
    // Literal offsets and byte order, independently of either codec.
    let mut bytes = [0; 232];
    bytes[..8].copy_from_slice(b"FXFG\x01\0\x07\0");
    bytes[8..16].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
    bytes[16..31].copy_from_slice(b"ferrix-svc-site");
    bytes[80..88].copy_from_slice(b"site/www");
    bytes[208] = 1;
    bytes[215] = 0x80;
    bytes
}

#[test]
fn the_manager_and_server_agree_on_the_record() {
    assert_eq!(GRANT.encode(), Ok(vector()));
    let record = vector();
    let (grant, _) = Grant::receive(MANAGER, MANAGER, &record, 1, || Some(END)).expect("grant");
    assert_eq!(grant, GRANT);
    for mode in [Mode::ReadOnly, Mode::ReadWrite] {
        let mut label = [b'a'; 63];
        label[..11].copy_from_slice(b"ferrix-svc-");
        let last = Grant {
            link: 31,
            label: &label,
            dir: &[b'x'; 127],
            mode,
            max_bytes: APP_LIMIT,
            ..GRANT
        };
        let encoded = last.encode().expect("last fields that fit");
        assert_eq!(Grant::decode(&encoded), Ok(last));
    }
    let secrets = Grant {
        link: 0,
        label: b"ferrix-secrets",
        mode: Mode::ReadWrite,
        max_bytes: SECRETS_LIMIT,
        ..GRANT
    };
    let encoded = secrets.encode().expect("secrets writer");
    assert_eq!(Grant::decode(&encoded), Ok(secrets));
    assert_eq!(
        Grant {
            mode: Mode::ReadOnly,
            ..secrets
        }
        .encode(),
        Err(Refusal::Malformed)
    );
    assert_eq!(
        Grant {
            max_bytes: SECRETS_LIMIT + 1,
            ..secrets
        }
        .encode(),
        Err(Refusal::Malformed)
    );
}

#[test]
fn malformed_grants_are_refused_before_using_the_end() {
    let bad = |bytes: &[u8]| {
        assert_eq!(
            Grant::receive(MANAGER, MANAGER, bytes, 1, || panic!("took the end")).err(),
            Some(Refusal::Malformed)
        );
    };
    let bytes = vector();
    for length in 0..GRANT_BYTES {
        bad(&bytes[..length]);
    }
    let mut long = [0; GRANT_BYTES + 1];
    long[..GRANT_BYTES].copy_from_slice(&bytes);
    bad(&long);
    for offset in [0, 4, 5, 33, 89, 209, 211, 220, 231] {
        let mut changed = bytes;
        changed[offset] ^= 1;
        bad(&changed);
    }
    for (field, value) in [
        (6..8, 32),
        (8..16, 0),
        (16..80, b'x'),
        (80..208, b'x'),
        (208..212, 0),
        (212..220, 0),
        (212..220, 255),
    ] {
        let mut changed = bytes;
        changed[field].fill(value);
        bad(&changed);
    }
    for label in [&b"public"[..], b"", b"ferrix-svc-\0x", &[b'x'; 64]] {
        assert_eq!(Grant { label, ..GRANT }.encode(), Err(Refusal::Malformed));
    }
    for dir in [
        &b""[..],
        b"/site",
        b"site/",
        b"a//b",
        b".",
        b"..",
        b"a/../b",
        b"a/./b",
        b"a\0b",
        &[b'x'; 128],
    ] {
        assert_eq!(Grant { dir, ..GRANT }.encode(), Err(Refusal::Malformed));
        let mut changed = bytes;
        changed[80..208].fill(0);
        changed[80..80 + dir.len()].copy_from_slice(dir);
        bad(&changed);
    }
    for limit in [0, APP_LIMIT + 1] {
        let mut changed = bytes;
        changed[212..220].copy_from_slice(&limit.to_le_bytes());
        bad(&changed);
    }
    let mut changed = bytes;
    changed[16] = b'x';
    bad(&changed);
}

#[test]
fn only_the_manager_can_give_one_channel() {
    let bytes = vector();
    for (pinned, writer) in [(0, 0), (MANAGER, GRANT.job), (MANAGER, 0)] {
        assert_eq!(
            Grant::receive(pinned, writer, &bytes, 1, || panic!("took the end")).err(),
            Some(Refusal::Sender)
        );
    }
    for handles in [0, 2, usize::MAX] {
        assert_eq!(
            Grant::receive(MANAGER, MANAGER, &bytes, handles, || panic!("took the end")).err(),
            Some(Refusal::Handles)
        );
    }
    for id in [None, Some(0)] {
        assert_eq!(
            Grant::receive(MANAGER, MANAGER, &bytes, 1, || id).err(),
            Some(Refusal::Handles)
        );
    }
}

fn session(end: u64) -> Session {
    Grant::receive(MANAGER, MANAGER, &vector(), 1, || Some(end))
        .expect("grant")
        .1
}

#[test]
fn only_the_holder_can_attach_once_and_then_request() {
    let mut link = session(END);
    let job = GRANT.job;
    let untouched = |_: usize| -> Option<()> { panic!("slot touched") };
    assert_eq!(link.request(END, job, 0), Err(Refusal::Order));
    assert_eq!(
        link.attach(END, MANAGER, &ATTACH, 1, untouched),
        Err(Refusal::Sender)
    );
    assert_eq!(ATTACH, *b"FXFA\x01\0\0\0");
    for length in 0..ATTACH.len() {
        assert_eq!(
            link.attach(END, job, &ATTACH[..length], 1, untouched),
            Err(Refusal::Malformed)
        );
    }
    assert_eq!(
        link.attach(END, job, b"FXFA\x01\0\0\0\0", 1, untouched),
        Err(Refusal::Malformed)
    );
    for offset in 0..ATTACH.len() {
        let mut bad = ATTACH;
        bad[offset] ^= 1;
        assert_eq!(
            link.attach(END, job, &bad, 1, untouched),
            Err(Refusal::Malformed)
        );
    }
    for handles in [0, 2] {
        assert_eq!(
            link.attach(END, job, &ATTACH, handles, untouched),
            Err(Refusal::Handles)
        );
    }
    assert_eq!(
        link.attach(END, job, &ATTACH, 1, |_| None::<()>),
        Err(Refusal::Handles)
    );
    assert_eq!(link.request(END, job, 0), Err(Refusal::Order));
    assert_eq!(link.attach(END, job, &ATTACH, 1, Some), Ok(256 * 1024));
    assert_eq!(
        link.attach(END, job, &ATTACH, 1, untouched),
        Err(Refusal::Order)
    );
    assert_eq!(link.request(END, job, 1), Err(Refusal::Handles));
    assert_eq!(link.request(END, 0, 0), Err(Refusal::Sender));
    assert_eq!(link.request(END, MANAGER, 0), Err(Refusal::Sender));
    assert_eq!(link.request(END, job, 0), Ok(()));
}

#[test]
fn replacing_a_link_forgets_its_attachment_and_refuses_the_old_end() {
    let mut link = session(END);
    let job = GRANT.job;
    assert!(link.attach(END, job, &ATTACH, 1, Some).is_ok());
    // Even the same job cannot use an old notification after replacement.
    let next = END + 1;
    link = session(next);
    assert_eq!(link.request(next, job, 0), Err(Refusal::Order));
    assert_eq!(link.attach(END, job, &ATTACH, 1, Some), Err(Refusal::Stale));
    assert!(link.attach(next, job, &ATTACH, 1, Some).is_ok());
    assert_eq!(link.request(END, job, 0), Err(Refusal::Stale));
    assert_eq!(link.request(next, job, 0), Ok(()));
}
