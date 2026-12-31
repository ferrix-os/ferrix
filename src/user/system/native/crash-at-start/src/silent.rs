//! A program that starts and says nothing, ever: `cargo xtask test-first-processes`
//! carries it in the partition manager's place, so that the kernel's bounded wait for
//! READY is seen to end (`docs/microkernel/BOOT-AUTHORITY.md` §1, step 4). Its
//! bootstrap channel stays open, since a closed one is another refusal.

#![no_std]
#![no_main]

use ferrix_blkring as _;
use ferrix_native_abi as _;
use ferrix_rt::Bootstrap;
use ferrix_rt::native::handle::Deadline;
use ferrix_rt::native::port;

ferrix_rt::entry!(main);

fn main(bootstrap: Bootstrap) -> i32 {
    let _held = core::mem::ManuallyDrop::new(bootstrap);
    let Ok(nothing_comes) = port::create(ferrix_rt::Kernel) else {
        return 1;
    };
    loop {
        let _ = nothing_comes.wait(Deadline::Never);
    }
}
