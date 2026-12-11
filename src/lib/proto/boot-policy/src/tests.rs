//! Tests of the loader's decision (`docs/SIGNING.md` §10.6), on slots the
//! development soft signer signs.
//!
//! Each test's `Verifies:` line names the requirement it checks.

extern crate std;

use std::path::PathBuf;
use std::sync::OnceLock;
use std::vec;
use std::vec::Vec;

use ferrix_sigverify::lms::{self, HSS_PUBLIC_KEY_LEN};
use ferrix_sigverify::{Anchor, Field, Kind};
use ferrix_slots::slot::{HEADER_LEN, SlotError, SlotHeader, VERSION_1, VERSION_2};
use ferrix_softsign::manifest::{Body, assemble};
use ferrix_softsign::token::{CKA_VALUE, CKM_HSS, ObjectHandle, SoftToken, Token};

use crate::{
    BLOCK_LEN, BlockField, Build, ENTRIES_AT, ENTRY_LEN, EV_IPL, EVENTS, Extended, MAX_ANCHORS,
    MEASURED_PCR, Mode, Outcome, Refusal, Rescue, Signed, cap, decide, encode_block, extend_all,
    generic_family, measure_with, measurements, parse_block, rescue,
};

type Sig = ferrix_sigverify::Refusal;

/// A development token and two H10 keys, made once per test run.
struct Keys {
    dir: PathBuf,
    slot: [u8; HSS_PUBLIC_KEY_LEN],
    other: [u8; HSS_PUBLIC_KEY_LEN],
}

fn keys() -> &'static Keys {
    static KEYS: OnceLock<Keys> = OnceLock::new();
    KEYS.get_or_init(|| {
        let dir = std::env::temp_dir().join(std::format!(
            "ferrix-boot-policy-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let mut token = SoftToken::open(&dir, Vec::new()).unwrap();
        let slot = token
            .generate_from("slot", lms::LMS_SHA256_M24_H10, [5; 16], [6; 24])
            .unwrap();
        let other = token
            .generate_from("other", lms::LMS_SHA256_M24_H10, [7; 16], [8; 24])
            .unwrap();
        let key = |h| {
            token
                .get_attribute(h, CKA_VALUE)
                .unwrap()
                .try_into()
                .unwrap()
        };
        Keys {
            slot: key(&slot),
            other: key(&other),
            dir,
        }
    })
}

const SLOT_ID: u16 = 0x8000;

fn anchor() -> Anchor {
    Anchor {
        kind: Kind::Slot,
        id: SLOT_ID,
        public_key: keys().slot,
    }
}

fn block(mode: Mode) -> [u8; BLOCK_LEN] {
    encode_block(mode, &[anchor()])
}

const X86: u8 = 1;
const PC: u32 = 0x0101;
const N150: u32 = 0x0102;
const DESKTOP: Build<'static> = Build {
    profile: 4,
    arch: X86,
    claimed: false,
    families: &[PC],
};

/// A slot image of `version`, with its manifest block when signed.
struct Image {
    header: SlotHeader,
    bytes: Vec<u8>,
}

impl Image {
    fn new(version: u16) -> Image {
        let header = SlotHeader::lay_out(version, 3, "policy test", &[0x7F; 5000], &[1; 300], b"x");
        let mut bytes = vec![0u8; header.needed() as usize];
        bytes[..HEADER_LEN].copy_from_slice(&header.encode());
        Image { header, bytes }
    }

    fn signed(body: &Body) -> Image {
        Image::signed_by("slot", body)
    }

    fn signed_by(key: &str, body: &Body) -> Image {
        let mut image = Image::new(VERSION_2);
        let mut body = body.clone();
        body.payload_sha256 = image.header.seal();
        let manifest = sign(key, &body);
        image.bytes[4096..8192].copy_from_slice(&manifest);
        image
    }

    fn page(&self) -> &[u8] {
        &self.bytes[..HEADER_LEN]
    }

    fn manifest(&self) -> Option<&[u8]> {
        (self.header.version == VERSION_2).then(|| &self.bytes[4096..8192])
    }

    fn decide(
        &self,
        block: &[u8],
        build: &Build<'_>,
        family: u32,
    ) -> Result<crate::Start, Refusal> {
        decide(
            block,
            build,
            family,
            0,
            self.page(),
            self.manifest(),
            1 << 20,
        )
    }
}

fn sign(label: &str, body: &Body) -> Vec<u8> {
    let mut token = SoftToken::open(&keys().dir, Vec::new()).unwrap();
    let bytes = body.encode();
    let signature = token
        .sign(&ObjectHandle(label.into()), CKM_HSS, &bytes)
        .unwrap();
    assemble(&bytes, &signature)
}

fn body() -> Body {
    Body {
        kind: 1,
        security_version: 3,
        anchor_id: SLOT_ID,
        profile: 4,
        arch: X86,
        family: PC,
        release: 1,
        label: *b"ferrix policy test 000000000000\0",
        payload_len: 4064,
        ..Body::default()
    }
}

fn good() -> &'static Image {
    static IMAGE: OnceLock<Image> = OnceLock::new();
    IMAGE.get_or_init(|| Image::signed(&body()))
}

// ------------------------------------------------------------- the block

/// Verifies: L.bootpolicy.1
#[test]
fn a_short_block_refuses_every_slot() {
    let b = block(Mode::Off);
    assert_eq!(
        Image::new(VERSION_1).decide(&b[..BLOCK_LEN - 1], &DESKTOP, PC),
        Err(Refusal::Block(BlockField::Short))
    );
    assert_eq!(rescue(&b[..10]), Err(Refusal::Block(BlockField::Short)));
}

/// Verifies: L.bootpolicy.1
#[test]
fn an_unknown_block_version_or_mode_refuses_every_slot() {
    let mut b = block(Mode::Off);
    b[0] ^= 1;
    assert_eq!(
        Image::new(VERSION_1).decide(&b, &DESKTOP, PC),
        Err(Refusal::Block(BlockField::Magic))
    );
    let mut b = block(Mode::Off);
    b[8] = 2;
    assert_eq!(
        Image::new(VERSION_1).decide(&b, &DESKTOP, PC),
        Err(Refusal::Block(BlockField::Version))
    );
    let mut b = block(Mode::Off);
    b[10] = 2;
    assert_eq!(
        Image::new(VERSION_1).decide(&b, &DESKTOP, PC),
        Err(Refusal::Block(BlockField::Mode))
    );
    assert_eq!(rescue(&b), Err(Refusal::Block(BlockField::Mode)));
}

/// Verifies: L.bootpolicy.1
#[test]
fn a_count_above_eight_refuses_every_slot() {
    let mut b = block(Mode::Off);
    b[11] = MAX_ANCHORS as u8 + 1;
    assert_eq!(
        good().decide(&b, &DESKTOP, PC),
        Err(Refusal::Block(BlockField::Count))
    );
    // Eight is the most, and is read.
    let eight = [anchor(); MAX_ANCHORS];
    assert_eq!(
        parse_block(&encode_block(Mode::Off, &eight))
            .unwrap()
            .anchors()
            .len(),
        8
    );
}

/// Verifies: L.bootpolicy.1
#[test]
fn non_zero_block_padding_refuses_every_slot() {
    // The reserved bytes, an unused entry, and the tail.
    for at in [
        12,
        15,
        ENTRIES_AT + ENTRY_LEN,
        ENTRIES_AT + 3 * ENTRY_LEN + 9,
        BLOCK_LEN - 1,
    ] {
        let mut b = block(Mode::Off);
        b[at] = 1;
        assert_eq!(
            good().decide(&b, &DESKTOP, PC),
            Err(Refusal::Block(BlockField::Padding)),
            "byte {at}"
        );
    }
}

/// Verifies: L.bootpolicy.1
#[test]
fn a_non_slot_anchor_kind_refuses_every_slot() {
    let config = Anchor {
        kind: Kind::Config,
        ..anchor()
    };
    let b = encode_block(Mode::Off, &[config]);
    assert_eq!(
        good().decide(&b, &DESKTOP, PC),
        Err(Refusal::Block(BlockField::Kind))
    );
}

// ------------------------------------------------------------ versions

/// Verifies: L.bootpolicy.2
#[test]
fn version_1_starts_unsigned_under_off_and_is_refused_under_required() {
    let image = Image::new(VERSION_1);
    let start = image.decide(&block(Mode::Off), &DESKTOP, PC).unwrap();
    assert_eq!(start.signed, None);
    assert_eq!(start.header, image.header);
    assert_eq!(
        image.decide(&block(Mode::Required), &DESKTOP, PC),
        Err(Refusal::Unsigned)
    );
}

/// Verifies: L.bootpolicy.3
#[test]
fn version_2_with_a_generation_is_refused() {
    let mut header = good().header;
    header.generation = 9;
    let page = header.encode();
    assert_eq!(
        decide(
            &block(Mode::Off),
            &DESKTOP,
            PC,
            0,
            &page,
            good().manifest(),
            1 << 20
        ),
        Err(Refusal::Header(SlotError::Generation))
    );
}

/// Verifies: L.bootpolicy.4
/// Verifies: H.SIGN.7
#[test]
fn version_2_is_verified_against_the_blocks_anchors() {
    for mode in [Mode::Off, Mode::Required] {
        let start = good().decide(&block(mode), &DESKTOP, PC).unwrap();
        assert_eq!(
            start.signed,
            Some(Signed {
                anchor_id: SLOT_ID,
                security_version: 3
            })
        );
    }
    // Another key's signature, under the same anchor id.
    let forged = Image::signed_by("other", &body());
    assert_eq!(
        forged.decide(&block(Mode::Off), &DESKTOP, PC),
        Err(Refusal::Manifest(Sig::BadSignature))
    );
    // A block that does not hold the anchor: an empty release table.
    assert_eq!(
        good().decide(&encode_block(Mode::Off, &[]), &DESKTOP, PC),
        Err(Refusal::Manifest(Sig::UnknownAnchor))
    );
    // The other key as an anchor of its own: still not the signer's.
    let other = Anchor {
        kind: Kind::Slot,
        id: SLOT_ID,
        public_key: keys().other,
    };
    assert_eq!(
        good().decide(&encode_block(Mode::Off, &[other]), &DESKTOP, PC),
        Err(Refusal::Manifest(Sig::BadSignature))
    );
    // A manifest of another kind, signed by the slot key.
    let config = Image::signed(&Body {
        kind: 2,
        subject: [1; 32],
        ..body()
    });
    assert_eq!(
        config.decide(&block(Mode::Off), &DESKTOP, PC),
        Err(Refusal::Manifest(Sig::WrongKind))
    );
}

/// Verifies: L.bootpolicy.5
#[test]
fn version_2_is_never_started_unverified() {
    // No manifest block given, a short one, and a zero one.
    let page = good().page();
    for manifest in [None, Some(&[0u8; 4095][..]), Some(&[0u8; 4096][..])] {
        let refused = decide(&block(Mode::Off), &DESKTOP, PC, 0, page, manifest, 1 << 20);
        assert!(matches!(refused, Err(Refusal::Manifest(_))), "{refused:?}");
    }
    // Every byte of the signed body changed, under off.
    for at in (0..512).step_by(5) {
        let mut bytes = good().bytes.clone();
        bytes[4096 + at] ^= 0x10;
        let refused = decide(
            &block(Mode::Off),
            &DESKTOP,
            PC,
            0,
            &bytes[..HEADER_LEN],
            Some(&bytes[4096..8192]),
            1 << 20,
        );
        assert!(refused.is_err(), "byte {at}");
    }
}

/// Verifies: L.bootpolicy.6
#[test]
fn the_manifest_must_cover_this_header() {
    // A good manifest moved onto another header (another kernel).
    let other = SlotHeader::lay_out(VERSION_2, 0, "policy test", &[0x7E; 5000], &[1; 300], b"x");
    let page = other.encode();
    assert_eq!(
        decide(
            &block(Mode::Off),
            &DESKTOP,
            PC,
            0,
            &page,
            good().manifest(),
            1 << 20
        ),
        Err(Refusal::Manifest(Sig::PayloadMismatch))
    );
    // The right digest with another length: the whole header page.
    let image = Image::signed(&Body {
        payload_len: 4096,
        ..body()
    });
    assert_eq!(
        image.decide(&block(Mode::Off), &DESKTOP, PC),
        Err(Refusal::Manifest(Sig::PayloadMismatch))
    );
}

/// Verifies: L.bootpolicy.7
#[test]
fn another_profile_or_arch_is_refused() {
    let present = Build {
        profile: 3,
        ..DESKTOP
    };
    assert_eq!(
        good().decide(&block(Mode::Off), &present, PC),
        Err(Refusal::Manifest(Sig::WrongProfile))
    );
    let arm = Build {
        arch: 3,
        families: &[PC, 0x0301],
        ..DESKTOP
    };
    assert_eq!(
        good().decide(&block(Mode::Off), &arm, 0x0301),
        Err(Refusal::Manifest(Sig::WrongArch))
    );
}

/// Verifies: L.bootpolicy.8
#[test]
fn families_follow_the_claim() {
    assert_eq!(generic_family(X86), PC);
    let n150_body = Body {
        family: N150,
        ..body()
    };
    let n150 = Image::signed(&n150_body);
    // Without a claim: the machine's own family, then the generic one.
    let desktop = Build {
        families: &[N150, PC],
        ..DESKTOP
    };
    assert!(n150.decide(&block(Mode::Off), &desktop, N150).is_ok());
    assert!(good().decide(&block(Mode::Off), &desktop, N150).is_ok());
    // An N150 manifest on a machine recognised only as generic.
    assert_eq!(
        n150.decide(&block(Mode::Off), &desktop, PC),
        Err(Refusal::Manifest(Sig::WrongFamily))
    );
    // With a claim of the N150 alone: no generic fallback, and an
    // unrecognised machine (generic) accepts nothing.
    let claimed = Build {
        profile: 4,
        claimed: true,
        families: &[N150],
        ..DESKTOP
    };
    assert!(n150.decide(&block(Mode::Off), &claimed, N150).is_ok());
    assert_eq!(
        good().decide(&block(Mode::Off), &claimed, N150),
        Err(Refusal::Manifest(Sig::WrongFamily))
    );
    assert_eq!(
        n150.decide(&block(Mode::Off), &claimed, PC),
        Err(Refusal::Manifest(Sig::WrongFamily))
    );
    // A claim that lists the generic family beside the N150's still gives
    // an N150 no generic fallback: its own family only.
    let both = Build {
        families: &[N150, PC],
        ..claimed
    };
    assert_eq!(
        good().decide(&block(Mode::Off), &both, N150),
        Err(Refusal::Manifest(Sig::WrongFamily))
    );
    assert!(good().decide(&block(Mode::Off), &both, PC).is_ok());
    // A family the profile does not list is never accepted.
    let none = Build {
        families: &[],
        ..DESKTOP
    };
    assert_eq!(
        good().decide(&block(Mode::Off), &none, PC),
        Err(Refusal::Manifest(Sig::WrongFamily))
    );
}

/// Verifies: L.bootpolicy.9
#[test]
fn the_floor_is_the_callers() {
    let page = good().page();
    let at = |floor| {
        decide(
            &block(Mode::Off),
            &DESKTOP,
            PC,
            floor,
            page,
            good().manifest(),
            1 << 20,
        )
    };
    assert!(at(0).is_ok());
    assert!(at(3).is_ok());
    assert_eq!(at(4), Err(Refusal::Manifest(Sig::BelowFloor)));
}

/// Verifies: L.bootpolicy.10
#[test]
fn the_rescue_path_follows_the_mode() {
    assert_eq!(rescue(&block(Mode::Off)), Ok(Rescue::UnsignedFiles));
    assert_eq!(rescue(&block(Mode::Required)), Ok(Rescue::SlotImage));
}

/// Verifies: L.bootpolicy.11
#[test]
fn start_names_the_anchor_and_version() {
    let start = good().decide(&block(Mode::Required), &DESKTOP, PC).unwrap();
    assert_eq!(start.header, good().header);
    let signed = start.signed.unwrap();
    assert_eq!((signed.anchor_id, signed.security_version), (SLOT_ID, 3));
}

/// Verifies: L.bootpolicy.12
/// Every input gives an answer: arbitrary headers and manifests, short and
/// long, never panic.
#[test]
fn every_input_gives_an_answer() {
    let mut seed = 0x1234_5678_u32;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    for _ in 0..300 {
        let mut bytes = good().bytes.clone();
        for _ in 0..8 {
            let at = (next() as usize) % 8192;
            bytes[at] = next() as u8;
        }
        let cut = (next() as usize) % 4200;
        for (page, manifest) in [
            (&bytes[..HEADER_LEN], Some(&bytes[4096..8192])),
            (
                &bytes[..cut.min(HEADER_LEN)],
                Some(&bytes[4096..4096 + cut.min(4096)]),
            ),
        ] {
            let _ = decide(&block(Mode::Off), &DESKTOP, PC, 0, page, manifest, 1 << 20);
        }
    }
    let _ = Field::Block;
}

/// Verifies: L.bootpolicy.1
/// The four blocks gen-anchors.py writes for the loader parse here, with
/// the mode their names give, and the development ones hold the
/// development slot anchor: the script and `encode_block` lay a block out
/// alike.
#[test]
fn the_generated_blocks_parse_as_named() {
    let dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../boot/common/uefi/anchors");
    for (name, mode, development) in [
        ("release-off", Mode::Off, false),
        ("release-required", Mode::Required, false),
        ("development-off", Mode::Off, true),
        ("development-required", Mode::Required, true),
    ] {
        let bytes = std::fs::read(dir.join(std::format!("{name}.bin"))).unwrap();
        let policy = parse_block(&bytes).unwrap();
        assert_eq!(policy.mode, mode, "{name}");
        assert_eq!(
            policy.anchors().iter().any(|a| a.id == 0x8000),
            development,
            "{name}"
        );
        assert_eq!(
            encode_block(mode, policy.anchors())[..],
            bytes[..],
            "{name}"
        );
    }
}

/// A newc archive of `files`, as the image's initramfs is laid out.
fn archive(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut entry = |name: &str, mode: usize, data: &[u8]| {
        let fields = [
            1,
            mode,
            0,
            0,
            1,
            0,
            data.len(),
            0,
            0,
            0,
            0,
            name.len().saturating_add(1),
            0,
        ];
        out.extend_from_slice(b"070701");
        for field in fields {
            out.extend_from_slice(std::format!("{field:08X}").as_bytes());
        }
        out.extend_from_slice(name.as_bytes());
        out.push(0);
        while out.len() % 4 != 0 {
            out.push(0);
        }
        out.extend_from_slice(data);
        while out.len() % 4 != 0 {
            out.push(0);
        }
    };
    for (name, data) in files {
        entry(name, 0o100_644, data);
    }
    entry("TRAILER!!!", 0, &[]);
    out
}

/// The archive's two measured files and one that is not.
fn measured_archive(description: &[u8], manager: &[u8], other: &[u8]) -> Vec<u8> {
    archive(&[
        ("sbin/devmgr", other),
        ("etc/ferrix/partitions", description),
        ("sbin/partmgr", manager),
    ])
}

/// Verifies: L.bootpolicy.13
/// Four events, in order: the kernel, the command line, the description, the
/// manager, each with its own text, into PCR 9 as `EV_IPL`.
#[test]
fn four_events_in_order_kernel_command_line_description_manager() {
    let image = measured_archive(b"description", b"manager", b"devmgr");
    let events = measurements(b"kernel", b"console=ttyS0", Some(&image));
    let texts: Vec<&[u8]> = events.iter().map(|event| event.text).collect();
    assert_eq!(
        texts,
        [
            b"ferrix kernel".as_slice(),
            b"ferrix command line",
            b"ferrix boot description",
            b"ferrix partition manager"
        ]
    );
    let digests: Vec<[u8; 32]> = events.iter().map(|event| event.digest).collect();
    let items: [&[u8]; 4] = [b"kernel", b"console=ttyS0", b"description", b"manager"];
    assert_eq!(digests, items.map(ferrix_sha256::digest));
    assert_eq!((MEASURED_PCR, EV_IPL, EVENTS), (9, 0x0D, 4));
}

/// Verifies: L.bootpolicy.14
/// Each digest is the SHA-256 of exactly the bytes given: one byte more of the
/// command line, a trailing space, changes its event and no other (11632 T2).
#[test]
fn the_command_line_is_measured_byte_for_byte() {
    let image = measured_archive(b"d", b"m", b"o");
    let plain = measurements(b"k", b"quiet", Some(&image));
    let spaced = measurements(b"k", b"quiet ", Some(&image));
    assert_ne!(plain[1], spaced[1]);
    for at in [0, 2, 3] {
        assert_eq!(plain[at], spaced[at]);
    }
}

/// Verifies: L.bootpolicy.15
/// Only the description and the manager are taken from the archive, by name:
/// another file changed, added or moved changes no event (11632 T3); either
/// of the two changed changes its own.
#[test]
fn only_the_description_and_the_manager_are_read_from_the_archive() {
    let first = measurements(b"k", b"c", Some(&measured_archive(b"d", b"m", b"one")));
    let other = measurements(b"k", b"c", Some(&measured_archive(b"d", b"m", b"two")));
    assert_eq!(first, other);
    let moved = archive(&[
        ("sbin/partmgr", b"m"),
        ("usr/bin/zsh", b"z"),
        ("etc/ferrix/partitions", b"d"),
    ]);
    assert_eq!(first, measurements(b"k", b"c", Some(&moved)));
    let description = measurements(b"k", b"c", Some(&measured_archive(b"D", b"m", b"one")));
    assert_ne!(first[2], description[2]);
    assert_eq!(first[3], description[3]);
    let manager = measurements(b"k", b"c", Some(&measured_archive(b"d", b"M", b"one")));
    assert_ne!(first[3], manager[3]);
    assert_eq!(first[2], manager[2]);
}

/// Verifies: L.bootpolicy.16
/// A file the archive does not hold, or no archive, is measured as no bytes.
#[test]
fn a_missing_file_or_archive_is_measured_as_no_bytes() {
    let empty = ferrix_sha256::digest(b"");
    let none = measurements(b"k", b"c", None);
    assert_eq!((none[2].digest, none[3].digest), (empty, empty));
    let lacking = archive(&[("etc/ferrix/partitions", b"d")]);
    let events = measurements(b"k", b"c", Some(&lacking));
    assert_eq!(events[2].digest, ferrix_sha256::digest(b"d"));
    assert_eq!(events[3].digest, empty);
}

/// Verifies: L.bootpolicy.16
/// Every archive answers, whole, truncated or damaged at any byte, without a
/// panic: 300 of them.
#[test]
fn every_archive_answers() {
    let image = measured_archive(b"description", b"manager", b"devmgr");
    let mut state: u32 = 0x1234_5678;
    for round in 0..300_usize {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        let mut damaged = image.clone();
        let at = (state as usize) % damaged.len();
        damaged[at] ^= (state >> 24) as u8 | 1;
        let cut = if round % 2 == 0 { damaged.len() } else { at };
        let _ = measurements(b"k", b"c", Some(&damaged[..cut]));
    }
}

/// The four events of a fixed image, and a recorder of what was extended, each
/// answered by `answer` in turn.
fn run_extends(answers: &[Extended]) -> (Outcome, Vec<[u8; 32]>) {
    let events = measurements(b"kernel", b"line", None);
    let mut extended = Vec::new();
    let mut next = answers.iter();
    let outcome = extend_all(&events, |event| {
        extended.push(event.digest);
        next.next().copied().unwrap_or(Extended::Done)
    });
    (outcome, extended)
}

/// Verifies: L.bootpolicy.17
/// Every extend done, or done with the log full: the four events, no cap, and
/// the kernel starts.
#[test]
fn four_extends_done_start_the_kernel_with_no_cap() {
    let events = measurements(b"kernel", b"line", None).map(|event| event.digest);
    let (outcome, extended) = run_extends(&[]);
    assert_eq!(
        (outcome, extended.as_slice()),
        (Outcome::Whole, events.as_slice())
    );
    let (outcome, extended) = run_extends(&[Extended::LogFull; 4]);
    assert_eq!((outcome, extended.len()), (Outcome::Whole, 4));
    assert!(outcome.starts());
}

/// Verifies: L.bootpolicy.17
/// The first extend failing and the cap's too: PCR 9 is at its reset value, and the
/// kernel does not start (ledger 11803 M1); the cap extended instead: it starts.
#[test]
fn no_extend_at_all_stops_the_boot_and_a_cap_alone_does_not() {
    let (outcome, extended) = run_extends(&[Extended::Failed, Extended::Failed]);
    assert_eq!(outcome, Outcome::Unmeasured);
    assert!(!outcome.starts());
    assert_eq!(extended.len(), 2);
    assert_eq!(extended[1], cap().digest);
    let (outcome, extended) = run_extends(&[Extended::Failed, Extended::Done]);
    assert_eq!(
        outcome,
        Outcome::Partial {
            failed: 0,
            capped: true
        }
    );
    assert!(outcome.starts());
    assert_eq!(extended.last(), Some(&cap().digest));
}

/// Verifies: L.bootpolicy.17
/// A later event failing: the cap is extended once after it and nothing more, and the
/// kernel starts whether the cap took or not (PCR 9 has moved off its reset value).
#[test]
fn a_later_failure_is_capped_once_and_the_rest_left_out() {
    let (outcome, extended) = run_extends(&[Extended::Done, Extended::Done, Extended::Failed]);
    assert_eq!(
        outcome,
        Outcome::Partial {
            failed: 2,
            capped: true
        }
    );
    assert_eq!(extended.len(), 4);
    assert_eq!(extended[3], cap().digest);
    let (outcome, _) = run_extends(&[Extended::Done, Extended::Failed, Extended::Failed]);
    assert_eq!(
        outcome,
        Outcome::Partial {
            failed: 1,
            capped: false
        }
    );
    assert!(outcome.starts());
    let events = measurements(b"kernel", b"line", None);
    assert!(events.iter().all(|event| event.digest != cap().digest));
    assert_eq!(cap().text, b"ferrix measurement failed");
}

/// Verifies: L.bootpolicy.17
/// No protocol: the events are never made, so no digest is computed and nothing extended;
/// a protocol: the events are made once and extended as `extend_all` does.
#[test]
fn no_protocol_computes_no_digest() {
    let mut made = 0_u32;
    let mut extended = 0_u32;
    let outcome = measure_with(
        None::<()>,
        || {
            made += 1;
            measurements(b"kernel", b"line", None)
        },
        |(), _| {
            extended += 1;
            Extended::Done
        },
    );
    assert_eq!((outcome, made, extended), (None, 0, 0));
    let outcome = measure_with(
        Some(()),
        || {
            made += 1;
            measurements(b"kernel", b"line", None)
        },
        |(), _| {
            extended += 1;
            Extended::Done
        },
    );
    assert_eq!((outcome, made, extended), (Some(Outcome::Whole), 1, 4));
    let failing = measure_with(
        Some(()),
        || measurements(b"kernel", b"line", None),
        |(), _| Extended::Failed,
    );
    assert_eq!(failing, Some(Outcome::Unmeasured));
}
