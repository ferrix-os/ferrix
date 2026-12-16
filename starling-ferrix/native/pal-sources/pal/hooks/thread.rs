use crate::{ffi::CStr, io, num::NonZero, thread::ThreadInit, time::Duration};
unsafe extern "C" {
    fn fx_spawn(stack: usize, entry: extern "C" fn(usize), arg: usize) -> usize;
    fn fx_join(thread: usize);
    fn fx_detach(thread: usize);
    fn fx_sleep(ns: u64);
    fn fx_yield();
    fn fx_slot() -> usize;
}
pub const DEFAULT_MIN_STACK_SIZE: usize = 512 * 1024;
pub struct Thread(usize);
extern "C" fn run(arg: usize) {
    let init = unsafe { Box::from_raw(arg as *mut ThreadInit) };
    let main = init.init();
    main();
    crate::sys::thread_local::key::cleanup();
}
impl Thread {
    pub unsafe fn new(stack: usize, init: Box<ThreadInit>) -> io::Result<Self> {
        let p = Box::into_raw(init);
        let h = unsafe { fx_spawn(stack, run, p as usize) };
        if h == 0 {
            drop(unsafe { Box::from_raw(p) });
            return Err(io::ErrorKind::WouldBlock.into());
        }
        Ok(Self(h))
    }
    pub fn join(self) {
        unsafe { fx_join(self.0) };
        core::mem::forget(self);
    }
}
impl Drop for Thread {
    fn drop(&mut self) {
        unsafe { fx_detach(self.0) }
    }
}
pub fn available_parallelism() -> io::Result<NonZero<usize>> {
    Ok(NonZero::<usize>::MIN)
}
pub fn current_os_id() -> Option<u64> {
    Some(unsafe { fx_slot() } as u64 + 1)
}
pub fn yield_now() {
    unsafe { fx_yield() }
}
pub fn set_name(_: &CStr) {}
pub fn sleep(d: Duration) {
    unsafe { fx_sleep(d.as_nanos().min(u64::MAX as u128) as u64) }
}
