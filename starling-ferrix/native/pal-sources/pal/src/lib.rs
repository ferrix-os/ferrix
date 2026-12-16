use ferrix_rt::{
    Kernel,
    native::{Deadline, Object, Signals, lift_calls, port, region},
};
use std::{
    alloc::{GlobalAlloc, Layout},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering::*},
    },
};
mod heap;
#[unsafe(no_mangle)]
unsafe extern "C" fn fx_alloc(n: usize, a: usize) -> *mut u8 {
    unsafe { heap::HEAP.alloc(Layout::from_size_align_unchecked(n, a)) }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn fx_free(p: *mut u8, n: usize, a: usize) {
    unsafe { heap::HEAP.dealloc(p, Layout::from_size_align_unchecked(n, a)) }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn fx_random(p: *mut u8, n: usize) {
    for b in unsafe { std::slice::from_raw_parts_mut(p, n) }.chunks_mut(256) {
        if lift_calls::random_fill(Kernel, b).is_err() {
            ferrix_rt::exit(111)
        }
    }
}
#[unsafe(no_mangle)]
extern "C" fn fx_clock(id: usize) -> u64 {
    lift_calls::clock_read(Kernel, id).unwrap_or_else(|_| ferrix_rt::exit(112))
}
#[unsafe(no_mangle)]
extern "C" fn fx_yield() {
    let _ = lift_calls::thread_yield(Kernel);
}
#[unsafe(no_mangle)]
extern "C" fn fx_sleep(ns: u64) {
    let end = fx_clock(0).saturating_add(ns);
    let p = port::create(Kernel).ok();
    while fx_clock(0) < end {
        if let Some(p) = &p {
            let _ = p.wait(Deadline::At(end));
        } else {
            fx_yield()
        }
    }
}
const MAX: usize = 32;
struct Slot {
    lo: AtomicUsize,
    hi: AtomicUsize,
}
static SLOTS: [Slot; MAX] = [const {
    Slot {
        lo: AtomicUsize::new(0),
        hi: AtomicUsize::new(0),
    }
}; MAX];
#[unsafe(no_mangle)]
extern "C" fn fx_slot() -> usize {
    let local = 0u8;
    let here = &local as *const u8 as usize;
    for (i, s) in SLOTS.iter().enumerate().skip(1) {
        let hi = s.hi.load(Acquire);
        if here < hi && here >= s.lo.load(Acquire) && hi == s.hi.load(Acquire) {
            return i;
        }
    }
    0
}
struct Worker {
    slot: usize,
    base: usize,
    len: usize,
    task: region::Thread<Kernel>,
}
impl Worker {
    fn done(&self, deadline: Deadline) -> bool {
        self.task
            .wait_one(Signals::TERMINATED, deadline)
            .is_ok_and(|s| s.intersects(Signals::TERMINATED))
    }
    fn retire(self) {
        SLOTS[self.slot].hi.store(0, Release);
        unsafe {
            std::alloc::dealloc(
                self.base as *mut u8,
                Layout::from_size_align_unchecked(self.len, 4096),
            )
        }
    }
}
static DETACHED: Mutex<Vec<Worker>> = Mutex::new(Vec::new());
struct Start {
    entry: extern "C" fn(usize),
    arg: usize,
}
extern "C" fn start(p: usize) -> ! {
    let Start { entry, arg } = *unsafe { Box::from_raw(p as *mut Start) };
    entry(arg);
    let _ = region::thread_exit(Kernel, 0, false);
    ferrix_rt::exit(113)
}
#[unsafe(no_mangle)]
extern "C" fn fx_spawn(stack: usize, entry: extern "C" fn(usize), arg: usize) -> usize {
    {
        let mut workers = DETACHED.lock().unwrap();
        for i in (0..workers.len()).rev() {
            if workers[i].done(Deadline::At(0)) {
                workers.swap_remove(i).retire()
            }
        }
    }
    let len = stack.max(128 * 1024);
    let Ok(layout) = Layout::from_size_align(len, 4096) else {
        return 0;
    };
    let Some(slot) =
        (1..MAX).find(|&i| SLOTS[i].hi.compare_exchange(0, 1, AcqRel, Acquire).is_ok())
    else {
        return 0;
    };
    let base = unsafe { std::alloc::alloc(layout) } as usize;
    if base == 0 {
        SLOTS[slot].hi.store(0, Release);
        return 0;
    }
    let top = (base + len) & !15;
    SLOTS[slot].lo.store(base, Release);
    SLOTS[slot].hi.store(top, Release);
    let bootstrap = Box::into_raw(Box::new(Start { entry, arg }));
    // SYSRET enters without a return address. Supply the SysV entry alignment.
    match region::thread_create(
        Kernel,
        start as *const () as usize,
        top - 8,
        bootstrap as usize,
    ) {
        Ok(task) => Box::into_raw(Box::new(Worker {
            slot,
            base,
            len,
            task,
        })) as usize,
        Err(_) => {
            SLOTS[slot].hi.store(0, Release);
            unsafe {
                drop(Box::from_raw(bootstrap));
                std::alloc::dealloc(base as *mut u8, layout)
            }
            0
        }
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn fx_join(h: usize) {
    let w = *unsafe { Box::from_raw(h as *mut Worker) };
    if !w.done(Deadline::Never) {
        ferrix_rt::exit(114)
    }
    w.retire()
}
#[unsafe(no_mangle)]
unsafe extern "C" fn fx_detach(h: usize) {
    let w = *unsafe { Box::from_raw(h as *mut Worker) };
    DETACHED.lock().unwrap().push(w);
}

// getrandom 0.4.3 uses the same symbol name as 0.3.
#[unsafe(no_mangle)]
unsafe fn __getrandom_v03_custom(dest: *mut u8, len: usize) -> Result<(), getrandom::Error> {
    unsafe { fx_random(dest, len) };
    Ok(())
}
fn random02(dest: &mut [u8]) -> Result<(), getrandom02::Error> {
    unsafe { fx_random(dest.as_mut_ptr(), dest.len()) };
    Ok(())
}
getrandom02::register_custom_getrandom!(random02);
use std::ffi::OsString;
static ARGS: std::sync::OnceLock<Vec<OsString>> = std::sync::OnceLock::new();
pub fn set_args(args: &[&str]) {
    ARGS.set(args.iter().map(OsString::from).collect())
        .expect("already initialized");
}
#[unsafe(no_mangle)]
fn fx_args() -> Vec<OsString> {
    ARGS.get().cloned().unwrap_or_default()
}
pub mod transport;
