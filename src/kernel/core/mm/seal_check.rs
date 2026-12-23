//! K16's seal holds itself to its rule, at each boot of a `kernel_memory=retyped` kernel
//! (`docs/microkernel/K16.md` §5).

use core::alloc::GlobalAlloc;

use crate::object::job::Job;
use crate::object::quota;

/// Verifies: H.MEM.32
/// Verifies: L.object.336
/// Verifies: L.object.337
/// Verifies: L.object.338
/// Verifies: L.object.340
/// Verifies: L.object.349
/// What the seal is held to, on the boot's own thread, with `promised` a job with a
/// promise and `bare` one with none, neither holding anything. Answers what failed.
pub fn check(promised: &Job, bare: &Job) -> Result<(), &'static str> {
    // The frames outside every promise were walked at the seal and agreed with the
    // allocator's own count (L.object.349's first part, ledger 10892 P5).
    if !super::seal::walked_and_agreed_at_the_seal() {
        return Err("the frames outside every promise were not counted at the seal");
    }
    // The allocator itself, not `alloc::alloc`: the compiler may drop a pair of calls
    // to that, answer "not null" with no allocation, and so pass or fail this by how it
    // inlined (a boot in eight once read a planted request as served).
    let alloc = |layout| {
        // SAFETY: (KMEM) a plain layout of a non-zero size.
        unsafe { GlobalAlloc::alloc(&super::KernelAllocator, layout) }
    };
    let dealloc = |pointer, layout| {
        // SAFETY: (KMEM) what `alloc` just above answered, for this layout.
        unsafe { GlobalAlloc::dealloc(&super::KernelAllocator, pointer, layout) };
    };
    let small = core::alloc::Layout::new::<[u8; 64]>();
    // A job with no promise is refused, the pool being the kernel's (L.object.336).
    let refused = quota::charging_to(bare.quota_index(), || {
        let planted = alloc(small);
        if planted.is_null() {
            return true;
        }
        dealloc(planted, small);
        false
    });
    if !refused {
        return Err("a planted allocation after the seal was served");
    }
    // One with a promise draws on that, as a wrong charge target would not (L.object.337).
    let entry = quota::charging_to(promised.quota_index(), || {
        let object = alloc(small);
        if object.is_null() {
            return super::NO_RESERVATION;
        }
        let entry = super::heap_drawn_from(object as u64);
        dealloc(object, small);
        entry
    });
    if entry != promised.draws_from() {
        return Err("an object on another job's page");
    }
    // A task with no job pays nothing to whoever the processor last ran (K16.4).
    let drawn = crate::sched::with_running_group_for_check(promised.quota_index(), || {
        let object = alloc(small);
        if object.is_null() {
            return super::NO_RESERVATION;
        }
        let entry = super::heap_drawn_from(object as u64);
        dealloc(object, small);
        entry
    });
    if drawn != super::seal::pool() {
        return Err("a kernel task was charged to whoever was running");
    }
    // A frame goes back to untyped with nothing of its job's on it (K16.8).
    let large = core::alloc::Layout::new::<[u8; 8192]>();
    let kept = quota::charging_to(promised.quota_index(), || {
        let frames = alloc(large);
        if frames.is_null() {
            return true;
        }
        // SAFETY: (KMEM) `frames` is 8192 bytes of this call's.
        unsafe { frames.write_bytes(0xA5, 8192) };
        dealloc(frames, large);
        // SAFETY: (KMEM) the direct map's, so that its address reads after it is given back;
        // another's use of it is not this pattern.
        unsafe { frames.cast::<[u8; 8]>().read_volatile() == [0xA5; 8] }
    });
    if kept {
        return Err("a retyped frame went back with its bytes");
    }
    check_the_cut()?;
    check_arena_refusal()
}

/// Frames another processor may give back between linuxd's promise and the check of
/// it, which would let the admission grant a little more: the check asks for this
/// many past what was admitted, so it judges "not less" and does not flake.
const PROMISE_SLACK: u64 = 256;

/// linuxd's promise is taken once the initramfs is given back, as large as the
/// reservation's own admission allows then, and its arena is made from it
/// (`docs/microkernel/K16.md`, R.2's sizing; ledger 10128 Y1). Asked by
/// `linuxd_start` on every checked boot of a `kernel_memory=retyped` kernel, with
/// whether the initramfs was still held when the promise was taken, what the
/// admission allowed and the arena it made; it stops the boot by name.
///
/// Verifies: L.object.343
pub fn check_linuxd_promise(job: &Job, held_at_promise: bool, arena_admitted: (u64, u64)) {
    let (admitted, arena) = arena_admitted;
    check_the_move();
    if held_at_promise {
        crate::panic::fatal!(
            crate::panic::catalog::RETYPED,
            "linuxd's promise was taken while the initramfs was held"
        );
    }
    // The admission's own body once more, not a copy of its sum: a promise that took
    // all it could is refused this much more.
    let entry = job.draws_from();
    if !matches!(
        super::reservation_resize(entry, admitted + PROMISE_SLACK),
        Err(super::Refused::Short(_))
    ) {
        crate::panic::fatal!(
            crate::panic::catalog::RETYPED,
            "linuxd's promise was short of what the admission allowed"
        );
    }
    let (size, _) = super::reservation_usage(entry);
    if arena != size / 8 * 7 {
        crate::panic::fatal!(
            crate::panic::catalog::RETYPED,
            "linuxd's arena was not made from its promise"
        );
    }
}

/// `mm::initrd_cut::cut_initrd` on made-up archives: what is kept is the part with the pages it begins
/// and ends in, never past the archive's own ends, and nothing for a part outside. Asked
/// with the seal's checks, which `max` runs; stage 2's it does not.
///
/// Its negative control rounds the kept part's end down.
///
/// Verifies: L.object.427
pub(crate) fn check_the_cut() -> Result<(), &'static str> {
    let cut =
        |archive, start: usize, end: usize| super::initrd_cut::cut_initrd(archive, &(start..end));
    let whole = (0x10_0000, 0x5000);
    let ragged = (0x10_0100, 0x4e00);
    let held = cut(whole, 0x1000, 0x2000) == Some((0x10_1000, 0x10_2000))
        && cut(whole, 0x1fff, 0x2001) == Some((0x10_1000, 0x10_3000))
        && cut(whole, 0, 0x5000) == Some((0x10_0000, 0x10_5000))
        && cut(ragged, 0, 1) == Some((0x10_0100, 0x10_1000))
        && cut(ragged, 0x4d00, 0x4e00) == Some((0x10_4000, 0x10_4f00))
        && cut(whole, 0x2000, 0x2000) == Some((0x10_2000, 0x10_2000))
        && cut(whole, 0x3000, 0x2000).is_none()
        && cut(whole, 0, 0x5001).is_none();
    held.then_some(())
        .ok_or("a cut of the initramfs did not keep the part and its pages")
}

/// An initramfs moved into linuxd's archive leaves nothing behind: every whole page of it is
/// the allocator's once linuxd's image is loaded. A stretch the cut lost would be memory
/// nobody has. Asked with the promise's check, after the last of it is given back; a boot
/// that moves nothing has nothing to judge.
///
/// Its negative control gives back what is before linuxd's image and not what is after.
///
/// Verifies: L.object.427
fn check_the_move() {
    let Some((base, len)) = super::initrd_cut::whole() else {
        return;
    };
    let lost = super::reserved_in(super::initrd_frames(base, len));
    crate::println!("  linuxd   the initramfs moved: {lost} of its frames kept back");
    if lost != 0 {
        crate::panic::fatal!(
            crate::panic::catalog::RETYPED,
            "a frame of the moved initramfs was not given back"
        );
    }
}

/// An arena under what linuxd's root and programs need is refused, and one of
/// exactly that is not: the figures `linuxd_start` refuses a machine by (R.5).
///
/// Verifies: L.object.345
pub(crate) fn check_arena_refusal() -> Result<(), &'static str> {
    use super::seal::{ARENA_LEAST_FRAMES, UNPACK_FRAMES, arena_needed, arena_refused};
    const ROOT: u64 = 100 << 20;
    let needed = arena_needed(ROOT);
    if !arena_refused(needed - 1, ROOT) || arena_refused(needed, ROOT) {
        return Err("an arena was not refused at exactly what linuxd's root and programs need");
    }
    if needed <= ROOT >> 12 {
        return Err("the arena linuxd needs did not count its root");
    }
    // Under 128 MiB: the root, the kept eighth and the figure for programs fill it exactly.
    const SMALL_ROOT: u64 = 1 << 20;
    let small = arena_needed(SMALL_ROOT);
    if !arena_refused(small - 1, SMALL_ROOT)
        || arena_refused(small, SMALL_ROOT)
        || small - ferrix_native_abi::lift::arena_kept(small)
            != (SMALL_ROOT >> 12) + ARENA_LEAST_FRAMES
    {
        return Err("a small arena was not refused at exactly its root, its floor and the least");
    }
    // A larger root needs the room of a second while it is unpacked.
    const TWICE: u64 = 12 << 20;
    if arena_needed(TWICE) != (TWICE >> 12) * 2 + UNPACK_FRAMES {
        return Err("a small arena did not count the archive beside its root");
    }
    Ok(())
}
