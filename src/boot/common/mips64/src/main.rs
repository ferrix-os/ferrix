//! Ferrix's loader for MIPS64 boards.
//!
//! No MIPS firmware offers UEFI, and what the boards have in common is that
//! something can copy an image into RAM and jump to it: LiteX's BIOS over a
//! serial line, U-Boot's `go`, QEMU's `-kernel`. This program is that image.
//! It carries the kernel and the board's device tree, and does for Ferrix what
//! `src/boot/common/uefi/` does: finds memory, places the kernel, builds its
//! page tables, and hands over a `BootInfo`.
//!
//! It runs in `ckseg0`, the 32-bit cached window onto the first 512 MiB of
//! physical memory, which needs no translation, and assumes nothing of the caches or the
//! translation buffer.

#![no_std]
#![no_main]
#![feature(asm_experimental_arch)]

mod entry;
mod load;
mod log;
/// The map of layers and the allocator over it are the Pixel 7 loader's: both
/// boards have a device tree and nothing else to say what memory there is.
#[path = "../../../vendor/google/pixel7/src/memory.rs"]
mod memory;

use core::panic::PanicInfo;

use ferrix_bootinfo::{MemKind, PAGE_SIZE};
use ferrix_fdt::Fdt;

use log::say;
use memory::Memory;

/// The kernel this loader starts.
#[cfg(payload)]
static KERNEL: &[u8] = include_bytes!(env!("MIPS64_KERNEL"));
/// The board's device tree.
#[cfg(payload)]
static DEVICE_TREE: &[u8] = include_bytes!(env!("MIPS64_DTB"));
/// Built without one.
#[cfg(not(payload))]
static KERNEL: &[u8] = &[];
/// Built without one.
#[cfg(not(payload))]
static DEVICE_TREE: &[u8] = &[];

/// Called from the entry sequence: load Ferrix and start it.
extern "C" fn main() -> ! {
    let Err(reason) = run();
    say!("ferrix-mips64: {reason}");
    entry::halt()
}

fn run() -> Result<core::convert::Infallible, &'static str> {
    let tree = Fdt::parse(DEVICE_TREE).map_err(|_| "this loader carries no valid device tree")?;
    log::init(&tree);
    say!(
        "ferrix-mips64 loader {}, processor {:#010x}, {}",
        env!("CARGO_PKG_VERSION"),
        entry::processor(),
        tree.model().unwrap_or("a board without a name")
    );

    let mut memory = Memory::new();
    memory.add_device_tree(&tree)?;
    // The exception vectors, which are the kernel's for good.
    memory.mark(0, PAGE_SIZE, MemKind::Reserved)?;
    let (base, len) = entry::image();
    memory.mark(base, len, MemKind::Loader)?;
    load::boot(
        &mut memory,
        KERNEL,
        DEVICE_TREE,
        tree.bootargs().unwrap_or(""),
    )
}

#[panic_handler]
fn panic(info: &PanicInfo<'_>) -> ! {
    say!("ferrix-mips64: {info}");
    entry::halt()
}
