//! Memory-resident interrupt files: how a PCI function's messages are kept
//! to interrupts of its own when a RISC-V IOMMU translates its DMA.
//!
//! An IMSIC file takes any identity a device writes to it, so a device that
//! may write the doorbell could raise any interrupt the kernel has: the
//! controller does not isolate interrupts (as a `GICv2m` frame does not). A
//! RISC-V IOMMU that takes memory-resident interrupt files (MRIFs) closes
//! that: each function gets a file of its own in memory, its MSI page
//! table sends every message it writes to the doorbell into that file, and
//! the unit then sends one identity the kernel chose, the file's notice, to
//! the real IMSIC file (`iommu::route_interrupt_file`). Whatever the device
//! writes, it sets a pending bit of its own file and raises its own notice.
//!
//! # Numbers
//!
//! A function's vector keeps a number in the kernel's one space, as every
//! MSI's ([`super::aia`]): its handler is registered and dispatched by it.
//! What the device writes is that vector's local identity in its file, 1 to
//! 63; the file maps each back to its number. Only the first 64 identities
//! of a file are used: QEMU 9.2 and 10.2 place the pending doubleword of
//! identity `n` at `(n / 64) * 8` rather than the specification's `* 16`,
//! which is right for the first group alone. A device that writes a larger
//! identity sets a bit elsewhere in its own file, which nothing reads.
//!
//! # A notice
//!
//! A notice ([`take_notice`]) takes the file's pending bits in one atomic
//! swap and dispatches every one that is enabled. The unit sets a bit by
//! read, or and write, and notices after it writes, so a bit set while the
//! swap runs is either taken now or left for the notice that follows it;
//! the worst a race can do is deliver a bit twice, which an MSI's handler
//! takes as a spurious interrupt.

use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};

use ferrix_bootinfo::PAGE_SIZE;
use ferrix_sync::IrqSpinLock;

use super::aia;
use crate::irq::Msi;
use crate::mm;

/// Local identities a file hands out: 1 to 63, identity 0 being none.
const LOCALS: usize = 64;

/// One function's file.
#[derive(Debug)]
struct File {
    /// The function's requester ID.
    device: u32,
    /// Physical address of the file: its first pending and enable
    /// doublewords.
    phys: u64,
    /// The identity the unit raises in the IMSIC file for it.
    notice: u32,
    /// Each local identity's number, 0 where it is free.
    numbers: [u32; LOCALS],
}

/// Every file made, never given back: a function's vectors are kept for
/// its node's life, as the IMSIC's identities are.
static FILES: IrqSpinLock<Vec<File>, super::Irq> = IrqSpinLock::new(Vec::new());

/// Held across the making of a file, which waits on the IOMMU and so cannot
/// be made under [`FILES`]: two first vectors for one function then make
/// one file, never two, and the room reserved for it is still there.
static MAKING: crate::iommu::gate::Gate = crate::iommu::gate::Gate::new();

/// A vector for the function whose requester ID is `device`, sent to its
/// own interrupt file, or `None` when no IOMMU isolates its messages, and
/// its messages go straight to the IMSIC ([`aia::msi_allocate`]).
///
/// # Errors
///
/// No identity, no frame or no memory left, or what the IOMMU refused.
pub(super) fn msi_allocate(device: u32) -> Option<Result<Msi, &'static str>> {
    let doorbell = aia::msi_doorbell()?;
    if !crate::iommu::riscv_routes::routes_interrupts(device) {
        return None;
    }
    Some(allocate(device, doorbell))
}

/// [`msi_allocate`] for a function an IOMMU isolates.
fn allocate(device: u32, doorbell: u64) -> Result<Msi, &'static str> {
    let number = aia::msi_allocate()?.number;
    let mut files = FILES.lock();
    if !files.iter().any(|file| file.device == device) {
        drop(files);
        let _making = MAKING.enter()?;
        // Looked at again inside: another vector of the function may have
        // made its file while this one waited.
        files = FILES.lock();
        if !files.iter().any(|file| file.device == device) {
            crate::fallible::try_reserve(&mut files, 1)
                .map_err(|_| "no memory to record an interrupt file")?;
            drop(files);
            let file = make(device, doorbell)?;
            files = FILES.lock();
            // Room reserved above, and only a holder of MAKING pushes.
            crate::fallible::push_within(&mut files, file)
                .map_err(|_| "no room to record an interrupt file")?;
        }
    }
    let file = files
        .iter_mut()
        .find(|file| file.device == device)
        .ok_or("the interrupt file was not recorded")?;
    let local = (1..LOCALS)
        .find(|&local| file.numbers[local] == 0)
        .ok_or("every identity of the function's interrupt file is taken")?;
    file.numbers[local] = number;
    // Enabled from the start: the vector is masked at the device until its
    // holder unmasks it.
    let _ = enables(file.phys).fetch_or(1 << local, Ordering::AcqRel);
    Ok(Msi {
        number,
        address: doorbell,
        data: local as u32,
    })
}

/// A file for `device`, its notice taken and its messages routed to it.
fn make(device: u32, doorbell: u64) -> Result<File, &'static str> {
    let notice = aia::msi_allocate()?.number;
    let frame = mm::allocate_frames(0).ok_or("no frame for an interrupt file")?;
    mm::zero_frame(frame);
    let phys = frame * PAGE_SIZE;
    match crate::iommu::riscv_routes::route_interrupt_file(device, phys, doorbell, notice) {
        Some(Ok(())) => Ok(File {
            device,
            phys,
            notice,
            numbers: [0; LOCALS],
        }),
        Some(Err(why)) => {
            mm::deallocate_frames(frame, 0);
            Err(why)
        }
        None => {
            mm::deallocate_frames(frame, 0);
            Err("no IOMMU isolates the function's messages")
        }
    }
}

/// If `number` is a file's notice, take the file's pending vectors and
/// answer their numbers, at most [`LOCALS`] of them, the rest 0; `None`
/// for any other number.
pub(super) fn take_notice(number: u32) -> Option<[u32; LOCALS]> {
    let files = FILES.lock();
    let file = files.iter().find(|file| file.notice == number)?;
    let pending =
        pendings(file.phys).swap(0, Ordering::AcqRel) & enables(file.phys).load(Ordering::Acquire);
    let mut numbers = [0; LOCALS];
    for (local, slot) in numbers.iter_mut().enumerate() {
        if pending & (1 << local) != 0 {
            *slot = file.numbers[local];
        }
    }
    Some(numbers)
}

/// The pending doubleword of the file at `phys`.
fn pendings(phys: u64) -> &'static AtomicU64 {
    // SAFETY: (DMA) `phys` is a frame this module took from the frame
    // allocator for a file and never gives back; the direct map covers it,
    // and its first doubleword is aligned. The IOMMU writes it too, which is
    // why every access is atomic.
    unsafe { AtomicU64::from_ptr(mm::direct_map(phys) as *mut u64) }
}

/// The enable doubleword of the file at `phys`, after its pending one.
fn enables(phys: u64) -> &'static AtomicU64 {
    // SAFETY: (DMA) as `pendings`, eight bytes on.
    unsafe { AtomicU64::from_ptr(mm::direct_map(phys + 8) as *mut u64) }
}
