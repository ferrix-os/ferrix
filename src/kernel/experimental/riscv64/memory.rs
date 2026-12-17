//! Experimental SDRAM allocator bring-up. Boot hart only, interrupts masked during allocator use.
use super::{reg, serial, write};
use core::alloc::{GlobalAlloc, Layout};
use ferrix_bootinfo::{PAGE_SIZE, PHYSMAP_BASE, v10::BootView};
use ferrix_frame::{Frames, PageEntry};
use ferrix_heap::{Backing, Heap, Request};

const BASE: u64 = 0x800000;
const LIMIT: u64 = 0x1000000;
const FIRST: u64 = BASE / PAGE_SIZE;
const IMAGE: u64 = 0xfa0000;
const END: u64 = IMAGE / PAGE_SIZE;
const BANK: usize = (PHYSMAP_BASE + BASE) as usize;
type Check = Result<(), &'static str>;

fn probe() -> Check {
    // All destructive probes finish before the page array is created.
    for bit in 0..64 {
        write(BANK, 1u64 << bit);
        if reg(BANK) != 1u64 << bit {
            return Err("data bit");
        }
    }
    write(BANK, 0);
    for lane in 0..8 {
        // SAFETY: eight independent byte lanes of the first unused word.
        unsafe { ((BANK + lane) as *mut u8).write_volatile(lane as u8 + 1) }
    }
    if reg(BANK) != 0x0807060504030201 {
        return Err("byte mask");
    }
    let last = BANK + 0x7a0000 - 8;
    write(last, 0xaa55aa5555aa55aa);
    for bit in 3..23 {
        write(BANK + (1 << bit), bit as u64)
    }
    for bit in 3..23 {
        if reg(BANK + (1 << bit)) != bit as u64 {
            return Err("address bit");
        }
    }
    if reg(BANK) != 0x0807060504030201 || reg(last) != 0xaa55aa5555aa55aa {
        return Err("bank bounds");
    }
    // A distinct word in each of 7808 free rows. Delay exceeds 64 ms at 27 MHz.
    for i in 0..7808 {
        write(BANK + (i << 10), 0xc0ffee00dead0000 ^ i as u64)
    }
    for _ in 0..400000 {
        core::hint::spin_loop()
    }
    for i in 0..7808 {
        if reg(BANK + (i << 10)) != 0xc0ffee00dead0000 ^ i as u64 {
            return Err("retention");
        }
    }
    Ok(())
}

struct Supply(Frames<'static>);
fn page(at: u64) -> u64 {
    (at - PHYSMAP_BASE) / PAGE_SIZE
}
// SAFETY: only free SDRAM frames and one scrubbed loader page are inserted, in a single direct mapping.
// The heap owns the returned blocks until deallocation and accesses links
// only in its own aligned, free objects. No DMA or interrupt can race it.
unsafe impl Backing for Supply {
    fn allocate_pages(&mut self, order: u8) -> Option<u64> {
        self.0.allocate(order).map(|p| PHYSMAP_BASE + p * PAGE_SIZE)
    }
    fn deallocate_pages(&mut self, addr: u64, order: u8) {
        if self.0.deallocate(page(addr), order).is_err() {
            panic!()
        }
    }
    fn read_link(&self, at: u64) -> u64 {
        reg(at as usize)
    }
    fn write_link(&mut self, at: u64, value: u64) {
        write(at as usize, value)
    }
    fn slab_free(&self, at: u64) -> u16 {
        self.0.slab_free(page(at))
    }
    fn set_slab_free(&mut self, at: u64, n: u16) {
        self.0.set_slab_free(page(at), n)
    }
}
struct Manager {
    heap: Heap,
    supply: Supply,
}
const STATE: *mut Option<Manager> = (PHYSMAP_BASE + 0x5000) as *mut _;
const _: () = assert!(size_of::<Option<Manager>>() <= 2048);
struct Global;
#[global_allocator]
static ALLOC: Global = Global;
// SAFETY: a single hart calls start before the first alloc client. The
// first 2048 bytes at 0x5000 hold only the manager. Traps use the last
// 2048 bytes and never allocate. Interrupts stay masked during heap use.
unsafe impl GlobalAlloc for Global {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        // SAFETY: exclusive access under the single-hart contract above.
        let Some(m) = (unsafe { &mut *STATE }) else {
            return core::ptr::null_mut();
        };
        m.heap
            .allocate(&mut m.supply, Request::new(l.size(), l.align()))
            .unwrap_or(0) as *mut u8
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        // SAFETY: as for alloc. Only live allocations reach dealloc.
        if let Some(m) = unsafe { &mut *STATE } {
            m.heap
                .deallocate(&mut m.supply, p as u64, Request::new(l.size(), l.align()))
        }
    }
}
fn stats() -> (u64, usize) {
    // SAFETY: no active allocation or deallocation during this snapshot.
    let m = unsafe { &*STATE }.as_ref().unwrap();
    (m.supply.0.free_frames(), m.heap.allocated_bytes())
}
fn check_heap() -> Check {
    use alloc::{boxed::Box, vec::Vec};
    #[repr(align(8192))]
    struct Aligned([u64; 1024]);
    let small = Box::new(0xfacefeedcafebeeFu64);
    let p = core::ptr::from_ref(&*small);
    core::hint::black_box(p);
    let baseline = stats();
    // SAFETY: the manager returns null on this unsupported request.
    let huge = Layout::from_size_align(0x1000000, 4096).unwrap();
    if !unsafe { ALLOC.alloc(huge) }.is_null() {
        return Err("oversize");
    }
    let mut v = Vec::<Aligned>::with_capacity(2);
    let base = v.as_mut_ptr() as usize;
    if base & 8191 != 0
        || base < BANK
        || base + 16384 > BANK + 0x7a0000
        || (base..base + 16384).contains(&(p as usize))
    {
        return Err("alignment");
    }
    // SAFETY: two reserved elements, written completely before set_len.
    unsafe {
        (base as *mut u64).write_bytes(0, 2048);
        v.set_len(2);
    }
    v[1].0[1023] = 0x1234567887654321;
    core::hint::black_box(&v);
    if *small != 0xfacefeedcafebeef
        || v[1].0[1023] != 0x1234567887654321
        || v[0].0[0] != 0
        || stats().0 + 4 != baseline.0
    {
        return Err("heap data");
    }
    drop(v);
    if stats() != baseline {
        return Err("page return");
    }
    drop(small);
    if stats().1 != 0 {
        return Err("slab release");
    }
    Ok(())
}
pub fn start(view: &BootView<'_>) -> Check {
    // SAFETY: dedicated page, initialized before any allocation.
    unsafe { STATE.write(None) }
    if view.usable_ram() != IMAGE - BASE || view.physmap_limit() != LIMIT {
        return Err("RAM map");
    }
    probe()?;
    serial("SDRAM 7808 KiB: data, lanes, addresses and refresh passed\r\n");
    let n = Frames::entries_needed(4, END);
    let bytes = (n * size_of::<PageEntry>()) as u64;
    let host = view.page_array_host(bytes).ok_or("metadata")?;
    if host.base != BASE || host.end() != IMAGE || bytes != 63936 {
        return Err("metadata placement");
    }
    let first = FIRST + bytes.div_ceil(PAGE_SIZE);
    // SAFETY: these sixteen aligned pages are excluded from insert_free.
    // Zero is a valid reserved PageEntry. No references survive the probe.
    let array = unsafe {
        (BANK as *mut u64).write_bytes(0, bytes as usize / 8);
        core::slice::from_raw_parts_mut(BANK as *mut PageEntry, n)
    };
    let mut f = Frames::new(array, 4);
    f.insert_free(first, END - first);
    if f.managed_frames() != END - first || f.free_frames() != END - first {
        return Err("frame count");
    }
    exhaust(&mut f, first, false)?;
    serial("Frames: 1952 usable, 16 metadata, 1936 recovered\r\n");
    // SAFETY: exclusive installation, no allocator client exists yet.
    unsafe {
        STATE.write(Some(Manager {
            heap: Heap::new(),
            supply: Supply(f),
        }))
    }
    check_heap()?;
    retire()?;
    // The CPU has left the low map and the loader has finished. Scrub its
    // only scratch page before publishing it. The next page holds STATE.
    let scratch = PHYSMAP_BASE as usize + 0x4000;
    for off in (0..4096).step_by(8) {
        write(scratch + off, 0)
    }
    for off in (0..4096).step_by(8) {
        if reg(scratch + off) != 0 {
            return Err("scratch scrub");
        }
    }
    // SAFETY: no allocations occur while this unique borrow is held.
    let m = unsafe { &mut *STATE }.as_mut().unwrap();
    let f = &mut m.supply.0;
    let before = f.free_frames();
    f.insert_free(4, 1);
    if f.free_frames() != before + 1 || f.claim(4) != Some(4) {
        return Err("reclaim");
    }
    write(scratch, 0xface);
    if reg(scratch) != 0xface {
        return Err("BRAM");
    }
    f.deallocate(4, 0).map_err(|_| "BRAM return")?;
    // The heap retains one warm slab. Exhaust every remaining frame.
    exhaust(f, first, true)?;
    serial("Low map retired, W^X checked, 1 loader frame reclaimed\r\n");
    Ok(())
}

pub fn demand_frames(take: bool) -> Check {
    // SAFETY: sole hart outside the trap and probe, no other allocator client.
    let f = &mut unsafe { &mut *STATE }.as_mut().unwrap().supply.0;
    let before = f.free_frames();
    for p in 0x820..0x823 {
        if take {
            if f.claim(p) != Some(p) {
                return Err("demand claim");
            }
            for off in (0..4096).step_by(8) {
                write((p * 4096) as usize + off, 0)
            }
        } else {
            rights(
                ferrix_bootinfo::KERNEL_VMAP_BASE + (p - 0x820) * 4096,
                u64::MAX,
                0,
            )?;
            f.deallocate(p, 0).map_err(|_| "demand free")?;
        }
    }
    if before.abs_diff(f.free_frames()) != 3 {
        return Err("frame delta");
    }
    Ok(())
}

// 1000 bounded jobs, six spinners and two 32 KiB scheduler stacks.
pub fn stacks(take: bool) -> Result<u64, &'static str> {
    // SAFETY: only hart zero, with the peer waiting or already quiescent.
    let f = &mut unsafe { &mut *STATE }.as_mut().unwrap().supply.0;
    let before = f.free_frames();
    for p in (0x900..0xcee).chain(0xd00..0xd10) {
        if take {
            if f.claim(p) != Some(p) {
                return Err("stack claim");
            }
        } else {
            f.deallocate(p, 0).map_err(|_| "stack return")?;
        }
    }
    if before.abs_diff(f.free_frames()) != 1022 {
        return Err("stack count");
    }
    Ok(f.free_frames())
}

// User backing is excluded from all other allocations while mapped.
// The scheduler has acknowledged its peer's final quiescent state.
pub fn user_frame(p: u64, take: bool) -> Check {
    if !(0x830..=0x832).contains(&p) && !(0x900..0xb00).contains(&p) {
        return Err("user page");
    }
    // SAFETY: the boot hart is the only remaining allocator client.
    let f = &mut unsafe { &mut *STATE }.as_mut().unwrap().supply.0;
    if take {
        if f.claim(p) != Some(p) {
            return Err("user claim");
        }
    } else {
        f.deallocate(p, 0).map_err(|_| "user free")?;
    }
    Ok(())
}
pub fn available() -> u64 {
    stats().0
}

fn exhaust(f: &mut Frames<'_>, first: u64, bram: bool) -> Check {
    let count = f.free_frames();
    let mut seen = [0u64; 32];
    let mut scratch = false;
    for _ in 0..count {
        let p = f.allocate(0).ok_or("early OOM")?;
        if bram && !scratch && p == 4 {
            scratch = true;
            continue;
        }
        if !(first..END).contains(&p) {
            return Err("reserved");
        }
        let i = (p - FIRST) as usize;
        let bit = 1u64 << (i & 63);
        if seen[i >> 6] & bit != 0 {
            return Err("duplicate");
        }
        seen[i >> 6] |= bit;
    }
    if scratch != bram || f.allocate(0).is_some() || f.free_frames() != 0 {
        return Err("exhaustion");
    }
    for p in first..END {
        let i = (p - FIRST) as usize;
        if seen[i >> 6] & (1u64 << (i & 63)) != 0 {
            f.deallocate(p, 0).map_err(|_| "free")?
        }
    }
    if scratch {
        f.deallocate(4, 0).map_err(|_| "BRAM free")?
    }
    if f.free_frames() != count {
        return Err("recovery");
    }
    Ok(())
}

fn rights(va: u64, pa: u64, bits: u64) -> Check {
    write(0x2028, va);
    if reg(0x2038) != bits || reg(0x2028) != pa {
        return Err("mapping permissions");
    }
    Ok(())
}

fn retire() -> Check {
    use ferrix_bootinfo::KERNEL_VIRT_BASE as K;
    rights(0, u64::MAX, 0)?;
    rights(0x4000, 0x4000, 3)?;
    // Single hart, no outstanding load or store can cross the MEM stall.
    write(0x2030, 1);
    write(0x2030, 0);
    if reg(0x2030) != 1 {
        return Err("low map live");
    }
    for p in (0..LIMIT).step_by(4096) {
        rights(p, u64::MAX, 0)?;
        if p == 0x2000 {
            continue;
        }
        let bits = match p {
            0x4000..=0x7fff | BASE..=0xf9ffff => 3,
            IMAGE..=0xffffff | 0x18000 => 1,
            _ => 0,
        };
        rights(PHYSMAP_BASE + p, if bits == 0 { u64::MAX } else { p }, bits)?;
    }
    for p in (0x2000..0x2040).step_by(8) {
        rights(p, u64::MAX, 0)?;
        rights(PHYSMAP_BASE + p, p, if p == 0x2038 { 1 } else { 3 })?;
    }
    for off in (0..0x20000).step_by(4096) {
        rights(K + off, 0xfe0000 + off, 5)?;
    }
    for va in [
        K - 1,
        K + 0x20000,
        PHYSMAP_BASE + LIMIT,
        PHYSMAP_BASE + 0x2040,
        u64::MAX,
    ] {
        rights(va, u64::MAX, 0)?;
    }
    Ok(())
}
