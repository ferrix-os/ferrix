//! Partition managers that ask for what they need as they may not, before they are ready
//! (`docs/microkernel/FIRST-PROCESS.md` §9.4, L.object.448): `cargo xtask test-first-processes`
//! carries each in the manager's place, so that the kernel's stop is seen. Which it is, its
//! name says.

#![no_std]
#![no_main]

use ferrix_blkring as _;
use ferrix_native_abi::handle::Handle;
use ferrix_native_abi::needs::compose::Writer;
use ferrix_native_abi::needs::{FILE_BYTES, FILE_IMAGE, HEADER};
use ferrix_native_abi::signals::Signals;
use ferrix_rt::native::channel::{self, Channel};
use ferrix_rt::native::handle::{Deadline, Object as _};
use ferrix_rt::native::port;
use ferrix_rt::native::vmo;
use ferrix_rt::{Bootstrap, Kernel};

ferrix_rt::entry!(main);

/// What it asks with, and whether the kernel took it: `None` where it could not be made.
fn ask(channel: &Channel<Kernel>) -> Option<()> {
    let which = env!("CARGO_BIN_NAME");
    let mut room = [0; HEADER + FILE_BYTES];
    let mut writer = Writer::new(&mut room);
    if which == "needs-a-missing-file" {
        writer.file(b"sbin/nobody", FILE_IMAGE)?;
    }
    let fixed = if which == "needs-too-much" {
        1 << 60
    } else {
        0
    };
    let asked = writer.finish((0, fixed), which == "needs-a-server", 0)?;
    match which {
        "needs-badly" => channel.write(b"FXPN").ok()?,
        "needs-with-a-handle" => {
            let memory = vmo::create(Kernel, 4096).ok()?;
            channel.write_with(asked, [memory.into_owned()]).ok()?;
        }
        "needs-with-a-channel" => {
            let (near, _far) = channel::create(Kernel).ok()?;
            channel.write_with(asked, [near.into_owned()]).ok()?;
        }
        "needs-twice" => {
            channel.write(asked).ok()?;
            channel.write(asked).ok()?;
        }
        _ => channel.write(asked).ok()?,
    }
    Some(())
}

fn main(bootstrap: Bootstrap) -> i32 {
    let Some(channel): Option<Channel<Kernel>> = bootstrap else {
        return 1;
    };
    let (mut first, mut handles) = ([0; 64], [Handle::INVALID; 64]);
    let told = channel.wait_one(Signals::READABLE, Deadline::Never).is_ok()
        && channel.read(&mut first, &mut handles).is_ok();
    if !told || ask(&channel).is_none() {
        return 2;
    }
    let Ok(nothing_comes) = port::create(Kernel) else {
        return 3;
    };
    loop {
        let _ = nothing_comes.wait(Deadline::Never);
    }
}
