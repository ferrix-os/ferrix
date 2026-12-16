use crate::{sync::atomic::AtomicU32,time::Duration};
pub type Futex=AtomicU32;
pub type SmallFutex=AtomicU32;
pub type Primitive=u32;
pub type SmallPrimitive=u32;
unsafe extern "C" {
    fn fx_park(word:*const AtomicU32,expected:u32,ns:u64)->bool;
    fn fx_notify(key:usize,all:bool)->bool;
}
pub fn futex_wait(word:&Futex,expected:u32,timeout:Option<Duration>)->bool {
    let ns=timeout.map_or(u64::MAX,|d|d.as_nanos().min((u64::MAX-1) as u128) as u64);
    unsafe{fx_park(word,expected,ns)}
}
pub fn futex_wake(word:&Futex)->bool {
    unsafe{fx_notify((word as *const Futex).addr(),false)}
}
pub fn futex_wake_all(word:&Futex) {
    unsafe{fx_notify((word as *const Futex).addr(),true);}
}
