unsafe extern "C" {
    fn fx_random(out: *mut u8, n: usize);
}
pub fn fill_bytes(buf: &mut [u8]) {
    unsafe { fx_random(buf.as_mut_ptr(), buf.len()) }
}
