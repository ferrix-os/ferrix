use crate::sync::atomic::{AtomicPtr, Ordering::*};
pub type Key = usize;
type Dtor = unsafe extern "C" fn(*mut u8);
const KEYS: usize = 256;
const THREADS: usize = 32;
static DTORS: [AtomicPtr<u8>; KEYS] = [const { AtomicPtr::new(core::ptr::null_mut()) }; KEYS];
static VALUES: [[AtomicPtr<u8>; KEYS]; THREADS] =
    [const { [const { AtomicPtr::new(core::ptr::null_mut()) }; KEYS] }; THREADS];
unsafe extern "C" {
    fn fx_slot() -> usize;
}
fn slot() -> usize {
    unsafe { fx_slot() }
}
unsafe extern "C" fn noop(_: *mut u8) {}
pub fn create(dtor: Option<Dtor>) -> Key {
    let f = dtor.unwrap_or(noop) as *mut u8;
    for (i, p) in DTORS.iter().enumerate().skip(1) {
        if p.compare_exchange(core::ptr::null_mut(), f, AcqRel, Acquire)
            .is_ok()
        {
            return i;
        }
    }
    crate::process::abort()
}
pub unsafe fn destroy(k: Key) {
    DTORS[k].store(core::ptr::null_mut(), Release);
}
pub unsafe fn get(k: Key) -> *mut u8 {
    VALUES[slot()][k].load(Relaxed)
}
pub unsafe fn set(k: Key, p: *mut u8) {
    VALUES[slot()][k].store(p, Relaxed)
}
pub(crate) fn cleanup() {
    let row = &VALUES[slot()];
    for _ in 0..4 {
        let mut any = false;
        for (v, d) in row.iter().zip(&DTORS) {
            let p = v.swap(core::ptr::null_mut(), Relaxed);
            let f = d.load(Acquire);
            if !p.is_null() && !f.is_null() {
                any = true;
                // Only valid C function pointers are stored by create.
                unsafe { core::mem::transmute::<*mut u8, Dtor>(f)(p) }
            }
        }
        if !any {
            break;
        }
    }
    for v in row {
        v.store(core::ptr::null_mut(), Relaxed);
    }
}
