//! The unit `test-services-short` starts while the machine's memory is held: a program whose
//! start needs more than the hog (`main.rs`) leaves, by [`WEIGHT`]. It never ships in a
//! product image.
//!
//! Its row's `log` link lets it read the kernel log. Its first start ends when the hog says
//! there that it holds the memory, so the next start falls into the shortage whatever the
//! machine's speed; any later one says that it is up and stays.

#![no_std]
#![no_main]

use core::sync::atomic::{AtomicU64, Ordering};

use ferrix_native_abi::handle::Handle;
use ferrix_native_abi::signals::Signals;
use ferrix_native_abi::types::LogLine;
use ferrix_rt::native::channel::{self, Channel};
use ferrix_rt::native::error::Error;
use ferrix_rt::native::handle::{Deadline, Object as _};
use ferrix_rt::native::lift_calls::{clock_read, debug_read};
use ferrix_rt::{Bootstrap, Kernel};

ferrix_rt::entry!(main);

/// Eight mebibytes of the image that are written data, which each start is given a copy of.
static WEIGHT: [AtomicU64; 1 << 20] = [const { AtomicU64::new(1) }; 1 << 20];

/// What the hog says once it holds the memory.
const HELD: &[u8] = b"service-probe  hog: holds ";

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
    let mut bytes = [0_u8; 64];
    let mut handles = [Handle::INVALID; 8];
    if start.read(&mut bytes, &mut handles).is_err() {
        return 4;
    }
    let log = handles.get(1).copied().unwrap_or(Handle::INVALID);
    ferrix_rt::log::use_debug_log(log);
    let generation = bytes
        .get(8..12)
        .and_then(|four| <[u8; 4]>::try_from(four).ok())
        .map_or(0, u32::from_le_bytes);
    let whole = WEIGHT
        .iter()
        .step_by(512)
        .all(|word| word.load(Ordering::Relaxed) == 1);
    let Ok((quiet, _other)) = channel::create(Kernel) else {
        return 5;
    };
    if !whole {
        ferrix_rt::notice!("service-heavy  FAILED: start {generation}: its data is not whole");
        return 6;
    }
    ferrix_rt::notice!("service-heavy  start {generation}: up");
    if generation > 0 {
        let _ = quiet.wait_one(Signals::READABLE, Deadline::Never);
        return 0;
    }
    let mut next = 0_u64;
    loop {
        let mut line = [0_u8; 512];
        match debug_read(Kernel, log, next, &mut line) {
            Ok(length) => {
                let Some((head, text)) = line.get(..length).and_then(LogLine::decode) else {
                    return 7;
                };
                if text.windows(HELD.len()).any(|window| window == HELD) {
                    ferrix_rt::notice!("service-heavy  start 0: the memory is held, ending");
                    return 3;
                }
                next = head.seq + 1;
            }
            Err(Error::ShouldWait) => {
                let until = clock_read(Kernel, 0)
                    .unwrap_or(0)
                    .saturating_add(10_000_000);
                let _ = quiet.wait_one(Signals::READABLE, Deadline::At(until));
            }
            Err(_) => return 8,
        }
    }
}
