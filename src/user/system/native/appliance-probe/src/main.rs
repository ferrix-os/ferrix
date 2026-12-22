//! The appliance's web, signer, application and counter, as far as its supervisor and its
//! disk driver can tell (`docs/ORACLE.md`; `tools/common/test/oracle.py`).
//!
//! One program under four names, which learns from its first message which it is. The web
//! asks the application to use the disk and says on the console what came of it; after the
//! disk's first ever use it ends, so that the supervisor has to start another.

#![no_std]
#![no_main]

use ferrix_rt::native::channel::Channel;
use ferrix_rt::native::handle::OwnedHandle;
use ferrix_rt::native::{Deadline, Handle, Object, Signals};
use ferrix_rt::{Bootstrap, Kernel};

ferrix_rt::entry!(main);

type Link = Channel<Kernel>;

const SECTOR: usize = 512;
/// The volume `oracle.py` makes, less its header.
const SECTORS: u32 = 2048 - 8;
/// The sector that counts the disk's uses, and the last, that a pattern goes to.
const COUNT: u32 = 0;
const LAST: u32 = SECTORS - 1;
/// What the web asks the application, and the counter.
const ASK: &[u8] = b"ask";
/// The web's exit status once it has seen the disk's first use.
const AGAIN: i32 = 7;

fn main(bootstrap: Bootstrap) -> i32 {
    let Some(boot) = bootstrap else { return 1 };
    let mut bytes = [0; 512];
    let Some((len, handle)) = next(&boot, &mut bytes) else {
        return 2;
    };
    match (bytes.get(..len).unwrap_or_default(), handle) {
        (b"FX-DB002", Some(disk)) => application(&boot, &disk),
        (b"FX-PEER1", peer) => signer(&boot, peer),
        (ASK, None) => counter(&boot),
        (seed, Some(status)) if seed.len() == 8 => web(&status),
        _ => 3,
    }
}

/// The next message on `link`, and its handle if it has one; `None` once its other end is
/// gone.
fn next(link: &Link, bytes: &mut [u8]) -> Option<(usize, Option<Link>)> {
    let signals = link
        .wait_one(Signals::READABLE | Signals::PEER_CLOSED, Deadline::Never)
        .ok()?;
    if !signals.intersects(Signals::READABLE) {
        return None;
    }
    let mut handles = [Handle::INVALID];
    let read = link.read(bytes, &mut handles).ok()?;
    let handle =
        (read.handles == 1).then(|| Link::from_owned(OwnedHandle::from_raw(Kernel, handles[0])));
    Some((read.bytes, handle))
}

/// Hold the current web's channel until the next one's comes.
fn signer(boot: &Link, mut peer: Option<Link>) -> i32 {
    while let Some((_, handle)) = next(boot, &mut [0; 8]) {
        drop(core::mem::replace(&mut peer, handle));
    }
    0
}

fn counter(boot: &Link) -> i32 {
    loop {
        if boot.write(b"counter answers").is_err() || next(boot, &mut [0; 8]).is_none() {
            return 0;
        }
    }
}

fn application(boot: &Link, disk: &Link) -> i32 {
    while next(boot, &mut [0; 8]).is_some() {
        let answer = match exercise(disk) {
            Ok(uses) => [b'0' + uses.min(9)],
            Err(why) => [why],
        };
        if boot.write(&answer).is_err() {
            break;
        }
    }
    0
}

/// Use the disk once: count it, write the last sector and read it back, and ask for what
/// must be refused. Answers how often it has been used, or a letter for what failed.
fn exercise(disk: &Link) -> Result<u8, u8> {
    let count = read(disk, COUNT).ok_or(b'a')?;
    let uses = count[0].saturating_add(1);
    if uses > 1 && read(disk, LAST) != Some([uses - 1; SECTOR]) {
        return Err(b'b');
    }
    if !write(disk, COUNT, uses) || !write(disk, LAST, uses) {
        return Err(b'c');
    }
    if ask(disk, &message(3, 0, 0), 5, &mut [0; 1]) != Some(1) {
        return Err(b'd');
    }
    if read(disk, LAST) != Some([uses; SECTOR]) {
        return Err(b'e');
    }
    if write(disk, SECTORS, 1) || read(disk, SECTORS).is_some() || write(disk, u32::MAX, 1) {
        return Err(b'f');
    }
    Ok(uses)
}

fn message(operation: u8, sector: u32, fill: u8) -> [u8; 5 + SECTOR] {
    let mut message = [fill; 5 + SECTOR];
    let [a, b, c, d] = sector.to_le_bytes();
    message[..5].copy_from_slice(&[operation, a, b, c, d]);
    message
}

/// Send the first `len` bytes of `message`, and answer how long the answer is if it is a
/// good one.
fn ask(disk: &Link, message: &[u8; 5 + SECTOR], len: usize, answer: &mut [u8]) -> Option<usize> {
    disk.write(message.get(..len)?).ok()?;
    let (len, _) = next(disk, answer)?;
    (answer.first() == Some(&0)).then_some(len)
}

fn read(disk: &Link, sector: u32) -> Option<[u8; SECTOR]> {
    let mut answer = [0; 1 + SECTOR];
    let len = ask(disk, &message(1, sector, 0), 5, &mut answer)?;
    (len == answer.len()).then_some(())?;
    answer.get(1..)?.try_into().ok()
}

fn write(disk: &Link, sector: u32, fill: u8) -> bool {
    ask(disk, &message(2, sector, fill), 5 + SECTOR, &mut [0; 1]) == Some(1)
}

/// Say on the console what each service answers, one line at a time as the supervisor
/// prints them.
fn web(status: &Link) -> i32 {
    let mut bytes = [0; 512];
    let mut services = [None, None];
    let mut sampled = false;
    if status.write(b"TLS-READY probe").is_err() {
        return 4;
    }
    while let Some((len, handle)) = next(status, &mut bytes) {
        let Some(message) = bytes.get(..len) else {
            return 5;
        };
        match (message, handle) {
            (b"FX-CHAT1", Some(link)) => {
                let mut answer = [0; 16];
                if link.write(ASK).is_err() {
                    return 6;
                }
                let line: &[u8] = match next(&link, &mut answer) {
                    Some((1, None)) if answer[0] == b'1' => b"probe: disk used once",
                    Some((1, None)) if answer[0].is_ascii_digit() => b"probe: disk used again",
                    Some((1, None)) => b"probe: disk FAILED",
                    _ => b"probe: no application",
                };
                let _ = status.write(line);
                // The next web gets an application again, unless the disk has failed.
                if !matches!(answer[0], b'2'..=b'9') {
                    return AGAIN;
                }
                services[0] = Some(link);
            }
            (b"FX-APP01", Some(link)) => {
                let answered = link.write(ASK).is_ok()
                    && matches!(next(&link, &mut [0; 16]), Some((15, None)));
                let _ = status.write(if answered {
                    b"probe: counter answers"
                } else {
                    b"probe: counter FAILED"
                });
                services[1] = Some(link);
            }
            // Today's sample, then the application's, the counter's and the disk's.
            (sample, None) if sample.len() == 424 && !sampled => {
                let alive = |service: usize| sample.get(280 + 48 * service) == Some(&1);
                let good = sample.get(272..280) == Some(b"FX-SVC01") && alive(1);
                let _ = status.write(match (good, alive(0), alive(2)) {
                    (true, true, true) => b"probe: sample has all three",
                    (true, false, false) => b"probe: sample has the counter",
                    _ => b"probe: sample FAILED",
                });
                sampled = services[1].is_some();
            }
            _ => {}
        }
    }
    0
}
