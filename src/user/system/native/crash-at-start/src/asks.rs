//! Partition managers that say READY and then ask for partitions as they may not
//! (`docs/microkernel/FIRST-PROCESS.md` §3.1): `cargo xtask test-first-processes` carries each in
//! the manager's place, so that the kernel's stop is seen. Which of them this is, its name
//! says: `asks-nothing` never asks, `asks-early` does before it was told of the machine,
//! `asks-badly` sends what is no request, `asks-with-a-channel` one with a channel's end, and `asks-for-more` a good one for a partition no
//! description names. Three more ask for one partition as they may, and for `devmgr` as
//! the kernel goes on without it: `asks-no-devmgr` names none, `asks-absent-devmgr` a file the
//! archive lacks, and `asks-bad-devmgr` one that is no program.

#![no_std]
#![no_main]

use ferrix_blkring as _;
use ferrix_native_abi::asked::compose::{header, record};
use ferrix_native_abi::asked::{ASK_HEADER, ASKED_BYTES, Asked, PAGE_BYTES};
use ferrix_native_abi::first::READY_MAGIC;
use ferrix_native_abi::signals::Signals;
use ferrix_rt::native::channel::{self, Channel};
use ferrix_rt::native::handle::{Deadline, Object as _};
use ferrix_rt::native::port;
use ferrix_rt::{Bootstrap, Kernel};

ferrix_rt::entry!(main);

/// A request for two partitions.
static mut ASK: [u8; ASK_HEADER + 2 * ASKED_BYTES] = [0; ASK_HEADER + 2 * ASKED_BYTES];

/// Write a request for `count` partitions, and answer it.
fn request(count: usize) -> Option<&'static [u8]> {
    let place = core::ptr::addr_of_mut!(ASK);
    // SAFETY: this is the process's one thread, it comes here once, and nothing else names
    // the static.
    let ask = unsafe { &mut *place };
    let devmgr: &[u8] = match env!("CARGO_BIN_NAME") {
        "asks-no-devmgr" => b"",
        "asks-absent-devmgr" => b"sbin/nobody",
        "asks-bad-devmgr" => b"sbin/.native-end",
        _ => b"sbin/devmgr",
    };
    let length = header(ask, count, (b"", devmgr), false)?;
    for index in 0..count {
        let asked = Asked {
            image: b"sbin/linuxd",
            frames: 4096,
            page: &[0; PAGE_BYTES],
        };
        record(ask, index, &asked)?;
    }
    ask.get(..length)
}

fn main(bootstrap: Bootstrap) -> i32 {
    let Some(channel): Option<Channel<Kernel>> = bootstrap else {
        return 1;
    };
    // The kernel's first message stays where it is: the next to be read is not it.
    let (mut first, mut handles) = ([0; 64], [ferrix_native_abi::handle::Handle::INVALID; 64]);
    let said = channel.wait_one(Signals::READABLE, Deadline::Never).is_ok()
        && channel.read(&mut first, &mut handles).is_ok()
        && channel.write(&READY_MAGIC.to_le_bytes()).is_ok();
    if !said {
        return 2;
    }
    let told = || channel.wait_one(Signals::READABLE, Deadline::Never).is_ok();
    let asked = match env!("CARGO_BIN_NAME") {
        "asks-early" => request(1).is_some_and(|ask| channel.write(ask).is_ok()),
        "asks-badly" => told() && channel.write(b"FXPA").is_ok(),
        "asks-with-a-channel" => {
            told()
                && channel::create(Kernel).is_ok_and(|(near, _far)| {
                    channel.write_with(b"FXPA", [near.into_owned()]).is_ok()
                })
        }
        "asks-for-more" => told() && request(2).is_some_and(|ask| channel.write(ask).is_ok()),
        "asks-nothing" => true,
        _ => told() && request(1).is_some_and(|ask| channel.write(ask).is_ok()),
    };
    let Ok(nothing_comes) = port::create(Kernel) else {
        return 3;
    };
    if !asked {
        return 4;
    }
    loop {
        let _ = nothing_comes.wait(Deadline::Never);
    }
}
