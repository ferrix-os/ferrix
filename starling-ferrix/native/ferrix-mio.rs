use crate::{Interest,Token};
use std::io;
use std::net::ferrix;
use std::sync::{Arc,Mutex};
use std::collections::{VecDeque,BTreeMap};
use std::time::{Duration,Instant};

#[derive(Debug,Clone,Copy)]
pub struct Event(Token,bool,bool,bool,bool);
pub type Events=Vec<Event>;
pub mod event {
    use super::*;
    pub fn token(e:&Event)->Token{e.0}
    pub fn is_readable(e:&Event)->bool{e.1}
    pub fn is_writable(e:&Event)->bool{e.2}
    pub fn is_read_closed(e:&Event)->bool{e.3}
    pub fn is_write_closed(e:&Event)->bool{e.4}
    pub fn is_error(_: &Event)->bool{false}
    pub fn is_priority(_: &Event)->bool{false}
    pub fn is_aio(_: &Event)->bool{false}
    pub fn is_lio(_: &Event)->bool{false}
    pub fn debug_details(f:&mut std::fmt::Formatter<'_>,e:&Event)->std::fmt::Result{write!(f,"{:?}",e)}
}
#[derive(Debug)]
struct Entry{token:Token,interest:Interest,last:(u64,u64)}
#[derive(Default,Debug)]
struct State{by_id:BTreeMap<u64,Entry>,wakes:VecDeque<Token>,after:u64}
#[derive(Debug,Clone)]
pub(crate) struct Selector(Arc<Mutex<State>>);
impl Selector{
    pub fn new()->io::Result<Self>{Ok(Self(Arc::default()))}
    pub fn try_clone(&self)->io::Result<Self>{Ok(self.clone())}
    #[cfg(debug_assertions)]
    pub fn id(&self)->usize{Arc::as_ptr(&self.0) as usize}
    pub fn add(&self,id:u64,token:Token,interest:Interest,replace:bool)->io::Result<()>{
        let mut s=self.0.lock().unwrap();
        if s.by_id.contains_key(&id)!=replace {
            return Err(if replace {io::ErrorKind::NotFound}else{io::ErrorKind::AlreadyExists}.into())
        }
        s.by_id.insert(id,Entry{token,interest,last:(0,0)});
        ferrix::wake();
        Ok(())
    }
    pub fn remove(&self,id:u64)->io::Result<()>{
        self.0.lock().unwrap().by_id.remove(&id).ok_or(io::ErrorKind::NotFound)?;
        ferrix::wake();Ok(())
    }
    pub fn select(&self,events:&mut Events,timeout:Option<Duration>)->io::Result<()>{
        events.clear();
        let start=Instant::now();
        loop {
            let epoch=ferrix::epoch();
            {
                let mut s=self.0.lock().unwrap();
                while events.len()<events.capacity(){
                    let Some(token)=s.wakes.pop_front() else{break};
                    events.push(Event(token,true,false,false,false));
                }
                let after=s.after;
                let State{by_id,after:cursor,..}=&mut *s;
                let mut dead=Vec::new();
                let mut visit=|(&id,e):(&u64,&mut Entry)|{
                    if events.len()>=events.capacity(){return false}
                    let Some((r,w,fin,broken))=ferrix::status(id) else {dead.push(id);return true};
                    let rd=e.interest.is_readable() && r!=0 && r!=e.last.0;
                    let wr=e.interest.is_writable() && w!=0 && w!=e.last.1;
                    e.last=(r,w);
                    if rd||wr{
                        events.push(Event(e.token,rd,wr,rd&&fin,wr&&broken));
                        *cursor=id;
                    }
                    true
                };
                if by_id.range_mut((std::ops::Bound::Excluded(after),std::ops::Bound::Unbounded)).all(&mut visit){
                    by_id.range_mut(..=after).all(visit);
                }
                for id in dead {by_id.remove(&id);}
            }
            if !events.is_empty(){return Ok(())}
            let left=timeout.map(|d|d.saturating_sub(start.elapsed()));
            if left==Some(Duration::ZERO){return Ok(())}
            ferrix::wait(epoch,left);
        }
    }
}
#[derive(Debug)]
pub(crate) struct Waker(Selector,Token);
impl Waker{
    pub fn new(s:&Selector,t:Token)->io::Result<Self>{Ok(Self(s.clone(),t))}
    pub fn wake(&self)->io::Result<()>{
        let mut s=self.0.0.lock().unwrap();
        if !s.wakes.contains(&self.1){s.wakes.push_back(self.1);}
        ferrix::wake();Ok(())
    }
}
pub(crate) struct IoSourceState;
impl IoSourceState{
    pub fn new()->Self{Self}
    pub fn do_io<T,F:FnOnce(&T)->io::Result<R>,R>(&self,f:F,io:&T)->io::Result<R>{f(io)}
}
pub(crate) mod udp{
    use std::{io,net::{SocketAddr,UdpSocket}};
    pub fn bind(a:SocketAddr)->io::Result<UdpSocket>{
        let s=UdpSocket::bind(a)?;s.set_nonblocking(true)?;Ok(s)
    }
    pub fn only_v6(s:&UdpSocket)->io::Result<bool>{Ok(s.local_addr()?.is_ipv6())}
}
pub(crate) mod tcp{
    use std::{io,net::{SocketAddr,TcpListener,TcpStream}};
    pub fn accept(s:&TcpListener)->io::Result<(TcpStream,SocketAddr)>{
        let (c,a)=s.accept()?;c.set_nonblocking(true)?;Ok((c,a))
    }
}
