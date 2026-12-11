//! A test image of a TPM service's client unit (`docs/microkernel/TPM-SEALED-KEYS.md` §4,
//! §9's one-holder row): only the TPM rows' archives carry it. It never ships in a product
//! image.
//!
//! It reads its start (`partmgr`'s `services.rs` says its form) and looks for an end named
//! `tpm0`, its `tpm` link to slot 0.
//!
//! * A unit holding one is the holder. It asks the slot's state and says this boot's
//!   PCR 9 from it, seals 32 random bytes the
//!   TPM gave it when the slot is empty, unseals the slot and compares, and says each.
//!   Then, if it was handed an image, it builds that image in a child job of its own and
//!   hands the child its `tpm0` end: the child asks `UNSEAL` on it, from a job that is not
//!   the holder's, and sends back what it was answered, which the holder says (the child
//!   holds no debug log: the unit's cannot be duplicated).
//! * A unit holding none says how many ends it holds and that none is a `tpm` end.
//! * A process started with the child's start (`TPMCHILD`) is that child.

#![no_std]
#![no_main]

use ferrix_native_abi::handle::Handle;
use ferrix_native_abi::signals::Signals;
use ferrix_rt::native::channel::{self, Channel};
use ferrix_rt::native::handle::{Deadline, Object as _, OwnedHandle};
use ferrix_rt::native::job::Job;
use ferrix_rt::native::vmo::Vmo;
use ferrix_rt::{Bootstrap, Kernel};
use ferrix_tpmlink::{ANSWER_MOST, Answer, REQUEST_MOST, Request, StateBody, Status};

ferrix_rt::entry!(main);

/// The start's first bytes, as the manager writes them.
const START: [u8; 8] = *b"FXUNIT01";
/// The child's start, as the holder writes it, with the `tpm0` end.
const CHILD: [u8; 8] = *b"TPMCHILD";
/// Bytes of the start's head.
const HEAD: usize = 16;
/// Bytes a channel end takes: its name, 32 bytes NUL-padded, and its side.
const END: usize = 33;
/// The name of the end of a `tpm` link to slot 0.
const TPM0: &[u8] = b"tpm0";
/// The bytes the holder seals.
const SECRET: usize = 32;
/// [`SECRET`], as a random request counts.
const SECRET_COUNT: u16 = 32;

/// The monotonic clock, in nanoseconds.
fn now() -> u64 {
    ferrix_rt::native::lift_calls::clock_read(Kernel, 0).unwrap_or(0)
}

/// Ask `request` on `link` and wait two seconds for the answer, read into `out`.
fn ask<'a>(link: &Channel<Kernel>, request: &Request<'_>, out: &'a mut [u8]) -> Option<Answer<'a>> {
    let mut bytes = [0_u8; REQUEST_MOST];
    let length = request.encode(&mut bytes).ok()?;
    link.write(bytes.get(..length)?).ok()?;
    bytes.fill(0);
    let deadline = Deadline::At(now().saturating_add(2_000_000_000));
    let _signals = link
        .wait_one(Signals::READABLE | Signals::PEER_CLOSED, deadline)
        .ok()?;
    let mut none = [Handle::INVALID; 0];
    let got = link.read(out, &mut none).ok()?;
    Answer::decode(out.get(..got.bytes)?).ok()
}

fn main(bootstrap: Bootstrap) -> i32 {
    let Some(start): Option<Channel<Kernel>> = bootstrap else {
        return 1;
    };
    if start
        .wait_one(Signals::READABLE | Signals::PEER_CLOSED, Deadline::Never)
        .is_err()
    {
        return 2;
    }
    let mut bytes = [0_u8; HEAD + 8 * END];
    let mut handles = [Handle::INVALID; 16];
    let Ok(got) = start.read(&mut bytes, &mut handles) else {
        return 4;
    };
    if bytes.get(..8) == Some(&CHILD[..]) {
        let end =
            OwnedHandle::from_raw(Kernel, handles.first().copied().unwrap_or(Handle::INVALID));
        return run_child(&start, &Channel::from_owned(end));
    }
    let log = handles.get(1).copied().unwrap_or(Handle::INVALID);
    ferrix_rt::log::use_debug_log(log);
    if bytes.get(..8) != Some(&START[..]) || got.handles < 2 {
        ferrix_rt::notice!("tpm-probe  FAILED: its start is not a unit's");
        return 5;
    }
    let handed = usize::from(bytes.get(12).copied().unwrap_or(0));
    let ends = usize::from(bytes.get(13).copied().unwrap_or(0));
    let take = |index: usize| {
        OwnedHandle::from_raw(
            Kernel,
            handles.get(index).copied().unwrap_or(Handle::INVALID),
        )
    };
    let job = Job::from_owned(take(0));
    let image = (handed > 0).then(|| Vmo::from_owned(take(2)));
    let mut tpm: Option<Channel<Kernel>> = None;
    for index in 0..ends {
        let at = HEAD + index * END;
        let name = bytes.get(at..at + 32).unwrap_or(&[]);
        let length = name
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(name.len());
        let end = Channel::from_owned(take(2 + handed + index));
        if name.get(..length) == Some(TPM0) {
            tpm = Some(end);
        }
    }
    let Some(tpm) = tpm else {
        ferrix_rt::notice!(
            "tpm-probe  other: holds {ends} channel ends, and no tpm end among them"
        );
        // Stay up: a unit's end ends its whole service, the holder's too when this is a
        // unit of the holder's own app (L.object.383's control).
        if let Ok((quiet, _other)) = channel::create(Kernel) {
            let _ = quiet.wait_one(Signals::READABLE, Deadline::Never);
        }
        return 0;
    };
    ferrix_rt::notice!("tpm-probe  holder: holds tpm0 with {handed} handed files");
    // A second handed file is the holder's public `replace-sealed-0` (TPM-SEALED-KEYS.md
    // section 6): seal a new secret over the slot's object.
    let sealed = run_holder(&tpm, handed > 1);
    if let Some(image) = image {
        hand_to_child(&job, &image, tpm);
    }
    i32::from(!sealed)
}

/// `bytes` as lowercase hex into `out`, which holds twice as many: the text.
fn hex<'a>(bytes: &[u8], out: &'a mut [u8]) -> &'a str {
    let digits = b"0123456789abcdef";
    let digit = |nibble: u8| digits.get(usize::from(nibble)).copied().unwrap_or(b'?');
    for ([high, low], byte) in out.as_chunks_mut::<2>().0.iter_mut().zip(bytes) {
        *high = digit(byte >> 4);
        *low = digit(byte & 0xf);
    }
    core::str::from_utf8(out).unwrap_or("?")
}

/// The first eight bytes of the SHA-256 of `secret`, in hex: what the holder says of a
/// secret so that two boots can be compared, never the secret.
fn named(secret: &[u8], out: &mut [u8; 16]) {
    let digest = ferrix_sha256::digest(secret);
    let _ = hex(digest.get(..8).unwrap_or(&[]), out);
}

/// The holder's own requests: state, and this boot's PCR 9 from it; 32 random bytes sealed
/// when the slot is empty, or over its object when `replace` (a `replace-sealed-0` file
/// handed); then an unseal, which gives back the bytes sealed, or an earlier boot's, or is
/// not released when this boot's PCRs are not the seal's. Each said, with the secret's
/// digest's first bytes. Whether every request was answered as it should be.
fn run_holder(tpm: &Channel<Kernel>, replace: bool) -> bool {
    let mut out = [0_u8; ANSWER_MOST];
    let state = ask(tpm, &Request::State { slot: 0 }, &mut out)
        .filter(|answer| answer.status == Status::Done)
        .and_then(|answer| StateBody::decode(answer.payload).ok());
    let Some(state) = state else {
        ferrix_rt::notice!("tpm-probe  FAILED: holder: slot 0's state not answered");
        return false;
    };
    let mut text = [0_u8; 64];
    let pcr9 = state.pcrs.get(2).copied().unwrap_or_default();
    ferrix_rt::notice!("tpm-probe  holder: PCR 9 {}", hex(&pcr9, &mut text));
    ferrix_rt::notice!(
        "tpm-probe  holder: slot 0 {}",
        if state.sealed {
            "holds an object"
        } else {
            "empty"
        }
    );
    let mut secret = [0_u8; SECRET];
    let mut name = [0_u8; 16];
    let fresh = !state.sealed || replace;
    if fresh {
        let random = ask(
            tpm,
            &Request::Random {
                count: SECRET_COUNT,
            },
            &mut out,
        )
        .filter(|answer| answer.status == Status::Done && answer.payload.len() == SECRET)
        .is_some_and(|answer| {
            secret.copy_from_slice(answer.payload);
            true
        });
        let seal = Request::Seal {
            slot: 0,
            replace: state.sealed,
            secret: &secret,
        };
        let sealed =
            random && ask(tpm, &seal, &mut out).is_some_and(|answer| answer.status == Status::Done);
        if !sealed {
            ferrix_rt::notice!("tpm-probe  FAILED: holder: slot 0 not sealed");
            return false;
        }
        named(&secret, &mut name);
        ferrix_rt::notice!(
            "tpm-probe  holder: slot 0 {} {SECRET} random bytes, sha256 {}..",
            if state.sealed {
                "replaced: sealed"
            } else {
                "sealed"
            },
            core::str::from_utf8(&name).unwrap_or("?")
        );
    }
    let answered = match ask(tpm, &Request::Unseal { slot: 0 }, &mut out) {
        Some(answer) if answer.status == Status::Done && (!fresh || answer.payload == secret) => {
            named(answer.payload, &mut name);
            let whose = if fresh {
                "the bytes sealed"
            } else {
                "an earlier boot's seal"
            };
            ferrix_rt::notice!(
                "tpm-probe  holder: slot 0 unsealed, {whose}, sha256 {}..",
                core::str::from_utf8(&name).unwrap_or("?")
            );
            true
        }
        Some(answer) if answer.status == Status::NotReleased && !fresh => {
            let still = ask(tpm, &Request::State { slot: 0 }, &mut out)
                .filter(|answer| answer.status == Status::Done)
                .and_then(|answer| StateBody::decode(answer.payload).ok())
                .is_some_and(|state| state.sealed);
            ferrix_rt::notice!(
                "tpm-probe  holder: slot 0 not released: this boot's PCRs are not the seal's; {}",
                if still {
                    "the slot still holds its object"
                } else {
                    "FAILED: the slot is empty"
                }
            );
            still
        }
        _ => {
            ferrix_rt::notice!("tpm-probe  FAILED: holder: slot 0's unseal did not give its bytes");
            false
        }
    };
    secret.fill(0);
    out.fill(0);
    answered
}

/// Build `image` in a child job and hand it `tpm`; say what its `UNSEAL` was answered.
fn hand_to_child(job: &Job<Kernel>, image: &Vmo<Kernel>, tpm: Channel<Kernel>) {
    let child = job.create_child().ok();
    let built = child.as_ref().and_then(|child| {
        ferrix_process_builder::build(child, image, "tpm-probe-child", ferrix_rt::ELF_MACHINE).ok()
    });
    let pair = channel::create(Kernel).ok();
    let (Some(built), Some((near, far))) = (built, pair) else {
        ferrix_rt::notice!("tpm-probe  FAILED: holder: no child in a job of its own");
        return;
    };
    if near.write_with(&CHILD, [tpm.into_owned()]).is_err() || built.run(far.into_owned()).is_err()
    {
        ferrix_rt::notice!("tpm-probe  FAILED: holder: its child not started with the tpm end");
        return;
    }
    let deadline = Deadline::At(now().saturating_add(3_000_000_000));
    let _ = near.wait_one(Signals::READABLE | Signals::PEER_CLOSED, deadline);
    let mut said = [0_u8; 2];
    let mut none = [Handle::INVALID; 0];
    match near.read(&mut said, &mut none) {
        Ok(got) if got.bytes == 2 => {
            let [status, length] = said;
            if status == Status::Done as u8 {
                ferrix_rt::notice!(
                    "tpm-probe  FAILED: child in another job: UNSEAL answered with the slot's {length} bytes"
                );
            } else {
                ferrix_rt::notice!(
                    "tpm-probe  child in another job: UNSEAL answered status {status}, no bytes"
                );
            }
        }
        _ => ferrix_rt::notice!("tpm-probe  FAILED: holder: its child said nothing"),
    }
}

/// The child: `UNSEAL` on the end it was handed, and its answer's status and length sent
/// back on its start. Never the bytes.
fn run_child(start: &Channel<Kernel>, tpm: &Channel<Kernel>) -> i32 {
    let mut out = [0_u8; ANSWER_MOST];
    let said = match ask(tpm, &Request::Unseal { slot: 0 }, &mut out) {
        Some(answer) => [
            answer.status as u8,
            u8::try_from(answer.payload.len()).unwrap_or(u8::MAX),
        ],
        None => [u8::MAX, 0],
    };
    out.fill(0);
    let _ = start.write(&said);
    0
}
