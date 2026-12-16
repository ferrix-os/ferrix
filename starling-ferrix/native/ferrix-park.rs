//! Native wait queues, one port per Ferrix thread slot. No heap or std mutex
//! on a synchronization path. The lock orders publication and the final
//! predicate check against wakeup, including a wake before port.wait().
use super::{Kernel, Deadline, port, fx_slot, fx_clock, fx_yield, MAX};
use std::sync::{OnceLock,atomic::{AtomicU32,AtomicUsize,AtomicBool,Ordering::*}};

struct Waiter {
    key: AtomicUsize,
    port: OnceLock<port::Port<Kernel>>,
}
static WAITERS:[Waiter;MAX]=[const{Waiter{key:AtomicUsize::new(0),port:OnceLock::new()}};MAX];
static LOCK:AtomicBool=AtomicBool::new(false);
fn locked<T>(f:impl FnOnce()->T)->T{
    while LOCK.compare_exchange_weak(false,true,Acquire,Relaxed).is_err(){fx_yield()}
    let result=f();
    LOCK.store(false,Release);
    result
}
#[unsafe(no_mangle)]
unsafe extern "C" fn fx_park(ptr:*const AtomicU32,expected:u32,ns:u64)->bool{
    let until=if ns==u64::MAX{Deadline::Never}else{Deadline::At(fx_clock(0).saturating_add(ns))};
    let slot=&WAITERS[fx_slot()];
    let gate=slot.port.get_or_init(||port::create(Kernel).unwrap_or_else(|_|ferrix_rt::exit(122)));
    // SAFETY: the std shim passes a live reference for the duration of this call.
    if !locked(||{
        if unsafe{(*ptr).load(Acquire)}!=expected{return false}
        slot.key.store(ptr.addr(),Relaxed);
        true
    }){return true}
    let received=gate.wait(until).is_ok();
    // A racing timeout may leave one packet behind. It is a legal spurious
    // wake, even if the thread slot is later reused, and carries no pointer.
    locked(||slot.key.store(0,Relaxed));
    received
}
#[unsafe(no_mangle)]
extern "C" fn fx_notify(key:usize,all:bool)->bool{
    locked(||{
        let mut woke=false;
        for slot in &WAITERS {
            if slot.key.load(Relaxed)!=key{continue}
            // A full queue is already readable. The port lives for the process.
            if let Some(p)=slot.port.get(){let _=p.queue(1,[0,0]);}
            slot.key.store(0,Relaxed);
            woke=true;
            if !all {break}
        }
        woke
    })
}
