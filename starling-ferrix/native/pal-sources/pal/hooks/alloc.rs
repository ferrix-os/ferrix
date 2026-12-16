use crate::alloc::Layout;
unsafe extern "C" {
    fn fx_alloc(bytes: usize, align: usize) -> *mut u8;
    fn fx_free(p: *mut u8, bytes: usize, align: usize);
}
pub unsafe fn alloc(l: Layout) -> *mut u8 {
    unsafe { fx_alloc(l.size(), l.align()) }
}
pub unsafe fn alloc_zeroed(l: Layout) -> *mut u8 {
    let p = unsafe { alloc(l) };
    if !p.is_null() {
        unsafe { p.write_bytes(0, l.size()) }
    }
    p
}
pub unsafe fn dealloc(p: *mut u8, l: Layout) {
    unsafe { fx_free(p, l.size(), l.align()) }
}
pub unsafe fn realloc(p: *mut u8, l: Layout, n: usize) -> *mut u8 {
    unsafe { super::realloc_fallback(p, l, n) }
}
