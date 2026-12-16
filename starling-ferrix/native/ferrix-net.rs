// Ferrix user PAL. Socket state and transport handoff share one lock.
// All queues are bounded. No kernel descriptors or Unix syscalls.
use crate::collections::{BTreeMap,VecDeque};
use crate::io::{self, ErrorKind as E, BorrowedCursor, IoSlice, IoSliceMut};
use crate::net::{SocketAddr,Shutdown,ToSocketAddrs,Ipv4Addr,Ipv6Addr};
use crate::sync::{Mutex,Condvar,LazyLock,Arc};
use crate::time::{Duration,Instant};
use crate::sys::unsupported;
const WINDOW:usize=64*1024;
const MAX_PENDING:usize=128;
const MAX_SOCKETS:usize=512;
type Id=u64;
#[derive(Clone,Copy,PartialEq,Debug)]
enum Kind { Listen, Tcp, Udp }

#[derive(Default)]
struct Options {
    reuse:bool,recv_limit:usize,send_limit:usize,nonblock:bool, read_timeout:Option<Duration>,write_timeout:Option<Duration>,
    nodelay:bool, keepalive:bool, linger:Option<Duration>, broadcast:bool,
    only_v6:bool,ttl:u32,
}
struct Socket {
    kind:Kind,local:SocketAddr,peer:Option<SocketAddr>, other:Option<Id>,remote:Option<u32>,
    accepted:VecDeque<Id>, bytes:VecDeque<u8>, packets:VecDeque<(Vec<u8>,SocketAddr)>,
    fin:bool, read_closed:bool,write_closed:bool, opts:Options,
    read_seq:u64,write_seq:u64,
}
impl Socket {
    fn new(kind:Kind, local:SocketAddr)->Self{
        Self{kind,local,peer:None,other:None,remote:None,accepted:VecDeque::new(),
             bytes:VecDeque::new(),packets:VecDeque::new(),fin:false,read_closed:false,
             write_closed:false,opts:Options{recv_limit:WINDOW,send_limit:WINDOW,ttl:64,..Options::default()},read_seq:1,write_seq:1}
    }
}
type Out=(u32,Option<SocketAddr>,Vec<u8>);
#[derive(Default)]
struct Table {
    next:Id, sockets:BTreeMap<Id,Socket>,epoch:u64, port:u16, wire:Option<u16>, secondary_tcp:Option<u16>, out:VecDeque<Out>,
}
static NET:LazyLock<Mutex<Table>>=LazyLock::new(||Mutex::new(Table::default()));
static CHANGED:Condvar=Condvar::new();
fn err<T>(e:E)->io::Result<T>{Err(e.into())}
impl Table {
    fn notify(&mut self){ self.epoch=self.epoch.wrapping_add(1);CHANGED.notify_all(); }
    fn add(&mut self,s:Socket)->io::Result<Id>{
        if self.sockets.len()>=MAX_SOCKETS{return err(E::OutOfMemory)}
        self.next=self.next.checked_add(1).ok_or(E::OutOfMemory)?;
        self.sockets.insert(self.next,s);
        Ok(self.next)
    }
    fn endpoint(&self,kind:Kind,a:SocketAddr)->Option<Id>{
        self.sockets.iter().find_map(|(&id,s)|{
            (s.kind==kind && a.port()==s.local.port() && s.local.is_ipv4()==a.is_ipv4()
             && (s.local.ip()==a.ip() || s.local.ip().is_unspecified() || a.ip().is_unspecified())).then_some(id)
        })
    }
    fn allocate(&mut self,mut a:SocketAddr)->io::Result<SocketAddr>{
        for _ in 0..16384 {
            self.port=49152+(self.port.wrapping_add(1)%16384);
            a.set_port(self.port);
            if self.sockets.values().all(|s|s.local.port()!=self.port){return Ok(a)}
        }
        err(E::AddrNotAvailable)
    }
    fn drop_id(&mut self,id:Id){
        if let Some(s)=self.sockets.remove(&id) {
            for child in s.accepted {self.drop_id(child);}
            if let Some(other)=s.other.and_then(|k|self.sockets.get_mut(&k)){
                other.fin=true;other.other=None;other.read_seq+=1;other.write_seq+=1;
            }
            if let Some(remote)=s.remote{self.out.push_back((remote,None,Vec::new()));}
            self.notify();
        }
    }
    fn receive(&mut self,id:Id,from:SocketAddr,data:&[u8]){
        let s=self.sockets.get_mut(&id).unwrap();
        if s.packets.len()<MAX_PENDING && s.packets.iter().map(|x|x.0.len()).sum::<usize>()+data.len()<=s.opts.recv_limit && s.peer.is_none_or(|a|a==from) {
            s.packets.push_back((data.to_vec(),from));s.read_seq+=1;self.notify();
        }
    }
}
#[derive(Debug)]
struct Handle(Id);
impl Drop for Handle {
    fn drop(&mut self){ NET.lock().unwrap().drop_id(self.0); }
}
fn bind<A:ToSocketAddrs>(addr:A,kind:Kind)->io::Result<Arc<Handle>>{
    super::each_addr(addr,|a|{
        let mut t=NET.lock().unwrap();
        let addr=if a.port()==0 { t.allocate(*a)? } else {*a};
        if t.endpoint(kind,addr).is_some(){return err(E::AddrInUse)}
        let id=t.add(Socket::new(kind,addr))?;
        t.notify();
        Ok(Arc::new(Handle(id)))
    })
}

fn attempt<T>(id:Id,write:bool,mut op:impl FnMut(&mut Table)->io::Result<T>)->io::Result<T>{
    let mut t=NET.lock().unwrap();
    let opts=&t.sockets[&id].opts;
    let limit=if write{opts.write_timeout}else{opts.read_timeout};
    let start=Instant::now();
    loop{
        match op(&mut t) {
            Err(e) if e.kind()==E::WouldBlock && !t.sockets[&id].opts.nonblock=>{},
            result=>return result,
        }
        if let Some(d)=limit {
            let left=d.saturating_sub(start.elapsed());
            if left.is_zero(){return err(E::TimedOut)}
            t=CHANGED.wait_timeout(t,left).unwrap().0;
        }else{t=CHANGED.wait(t).unwrap();}
    }
}
macro_rules! options {
    ($($set:ident,$get:ident,$ty:ty);*)=>{$(
        pub fn $set(&self,x:$ty)->io::Result<()>{self.edit(|s|s.opts.$get=x);Ok(())}
        pub fn $get(&self)->io::Result<$ty>{Ok(self.edit(|s|s.opts.$get))}
    )*}
}
macro_rules! socket {
    ($ty:ident)=>{
        #[derive(Debug)]
        pub struct $ty(Arc<Handle>);
        impl $ty {
            pub fn id(&self)->Id{self.0.0}
            fn edit<T>(&self,f:impl FnOnce(&mut Socket)->T)->T{
                f(NET.lock().unwrap().sockets.get_mut(&self.id()).unwrap())
            }
            pub fn duplicate(&self)->io::Result<Self>{Ok(Self(self.0.clone()))}
            pub fn set_nonblocking(&self,x:bool)->io::Result<()>{self.edit(|s|s.opts.nonblock=x);Ok(())}
            pub fn take_error(&self)->io::Result<Option<io::Error>>{Ok(None)}
            pub fn socket_addr(&self)->io::Result<SocketAddr>{Ok(self.edit(|s|s.local))}
            options!(set_ttl,ttl,u32);
        }
    }
}
socket!(TcpListener);
socket!(TcpStream);
socket!(UdpSocket);
macro_rules! timeouts {
    () => {
        pub fn peer_addr(&self)->io::Result<SocketAddr>{self.edit(|s|s.peer).ok_or(E::NotConnected.into())}
        pub fn set_read_timeout(&self,x:Option<Duration>)->io::Result<()>{
            if x==Some(Duration::ZERO){return err(E::InvalidInput)}
            self.edit(|s|s.opts.read_timeout=x);Ok(())
        }
        pub fn set_write_timeout(&self,x:Option<Duration>)->io::Result<()>{
            if x==Some(Duration::ZERO){return err(E::InvalidInput)}
            self.edit(|s|s.opts.write_timeout=x);Ok(())
        }
        pub fn read_timeout(&self)->io::Result<Option<Duration>>{Ok(self.edit(|s|s.opts.read_timeout))}
        pub fn write_timeout(&self)->io::Result<Option<Duration>>{Ok(self.edit(|s|s.opts.write_timeout))}
    }
}

impl TcpListener {
    options!(set_only_v6,only_v6,bool);
    pub fn bind<A:ToSocketAddrs>(a:A)->io::Result<Self>{bind(a,Kind::Listen).map(Self)}
    pub fn accept(&self)->io::Result<(TcpStream,SocketAddr)>{
        attempt(self.id(),false,|t|{
            let id=t.sockets.get_mut(&self.id()).unwrap().accepted.pop_front().ok_or(E::WouldBlock)?;
            Ok((TcpStream(Arc::new(Handle(id))),t.sockets[&id].peer.unwrap()))
        })
    }
}
impl TcpStream {
    timeouts!();
    options!(set_keepalive,keepalive,bool;set_nodelay,nodelay,bool;set_linger,linger,Option<Duration>);
    pub fn connect<A:ToSocketAddrs>(a:A)->io::Result<Self>{
        super::each_addr(a, |addr| {
            if !addr.ip().is_loopback() && !addr.ip().is_unspecified(){return err(E::NetworkUnreachable)}
            let mut t=NET.lock().unwrap();
            let listener=t.endpoint(Kind::Listen,*addr).ok_or(E::ConnectionRefused)?;
            if t.sockets[&listener].accepted.len()>=MAX_PENDING {return err(E::ConnectionRefused)}
            let client=t.allocate(*addr)?;
            let mut a=Socket::new(Kind::Tcp,client);
            let mut b=Socket::new(Kind::Tcp,*addr);
            a.peer=Some(*addr);
            b.peer=Some(client);
            let local=t.add(a)?;
            b.other=Some(local);
            let peer=match t.add(b){ Ok(i)=>i, Err(e)=>{t.drop_id(local);return Err(e)} };
            t.sockets.get_mut(&local).unwrap().other=Some(peer);
            let l=t.sockets.get_mut(&listener).unwrap();
            l.accepted.push_back(peer);l.read_seq+=1;t.notify();
            Ok(Self(Arc::new(Handle(local))))
        })
    }
    pub fn connect_timeout(a:&SocketAddr,d:Duration)->io::Result<Self>{
        if d.is_zero(){return err(E::InvalidInput)}
        Self::connect(a)
    }
    fn receive(&self,buf:&mut [u8],peek:bool)->io::Result<usize>{
        attempt(self.id(),false, |t|{
            let s=t.sockets.get_mut(&self.id()).unwrap();
            if buf.is_empty() || s.read_closed{return Ok(0)}
            if s.bytes.is_empty(){return if s.fin {Ok(0)} else {err(E::WouldBlock)}}
            let n=buf.len().min(s.bytes.len());
            for (dst,src) in buf.iter_mut().zip(&s.bytes){*dst=*src;}
            if !peek {
                let full=!s.bytes.is_empty();
                s.bytes.drain(..n);
                if full && let Some(other)=s.other.and_then(|k|t.sockets.get_mut(&k)){other.write_seq+=1;}
                if full {t.notify();}
            }
            Ok(n)
        })
    }
    pub fn read(&self,b:&mut [u8])->io::Result<usize>{self.receive(b,false)}
    pub fn peek(&self,b:&mut [u8])->io::Result<usize>{self.receive(b,true)}
    pub fn read_buf(&self,mut b:BorrowedCursor<'_,u8>)->io::Result<()>{
        let mut bytes=[0u8;4096];let cap=b.capacity().min(bytes.len());
        let n=self.read(&mut bytes[..cap])?;b.append(&bytes[..n]);Ok(())
    }
    pub fn read_vectored(&self,b:&mut [IoSliceMut<'_>])->io::Result<usize>{
        match b.iter_mut().find(|x|!x.is_empty()){Some(v)=>self.read(v),None=>Ok(0)}
    }
    pub fn is_read_vectored(&self)->bool{false}
    pub fn write(&self,buf:&[u8])->io::Result<usize>{
        if buf.is_empty(){return Ok(0)}
        attempt(self.id(),true,|t|{
            let s=&t.sockets[&self.id()];
            if s.write_closed{return err(E::BrokenPipe)}
            let n=if let Some(remote)=s.remote {
                if t.out.len()>=MAX_PENDING{return err(E::WouldBlock)}
                let n=buf.len().min(1400);
                t.out.push_back((remote,None,buf[..n].to_vec()));n
            }else{
                let id=s.other.ok_or(E::BrokenPipe)?;
                let dest=t.sockets.get_mut(&id).ok_or(E::BrokenPipe)?;
                if dest.read_closed{return err(E::BrokenPipe)}
                let n=buf.len().min(dest.opts.recv_limit.saturating_sub(dest.bytes.len()));
                if n==0{return err(E::WouldBlock)}
                dest.bytes.extend(&buf[..n]);dest.read_seq+=1;n
            };
            t.notify();Ok(n)
        })
    }
    pub fn write_vectored(&self,b:&[IoSlice<'_>])->io::Result<usize>{
        match b.iter().find(|x|!x.is_empty()){Some(v)=>self.write(v),None=>Ok(0)}
    }
    pub fn is_write_vectored(&self)->bool{false}
    pub fn shutdown(&self,how:Shutdown)->io::Result<()>{
        let mut t=NET.lock().unwrap();
        let s=t.sockets.get_mut(&self.id()).unwrap();
        let read=how!=Shutdown::Write;
        let write=how!=Shutdown::Read;
        if read{s.read_closed=true;s.read_seq+=1;s.bytes.clear();}
        if write{s.write_closed=true;s.write_seq+=1;}
        let remote=if write{s.remote.take()}else{None};
        if let Some(other)=s.other.and_then(|k|t.sockets.get_mut(&k)){
            if write{other.fin=true;other.read_seq+=1;}
            if read{other.write_seq+=1;}
        }
        if let Some(k)=remote{t.out.push_back((k,None,Vec::new()));}
        t.notify();Ok(())
    }
}

impl UdpSocket {
    timeouts!();
    options!(set_broadcast,broadcast,bool);
    pub fn bind<A:ToSocketAddrs>(addr:A)->io::Result<Self>{bind(addr,Kind::Udp).map(Self)}
    pub fn connect<A:ToSocketAddrs>(&self,addr:A)->io::Result<()>{
        super::each_addr(addr,|a|{
            self.edit(|s|{
                if s.local.is_ipv4()!=a.is_ipv4(){return err(E::InvalidInput)}
                s.peer=Some(*a);
                s.packets.retain(|(_,src)|src==a);
                Ok(())
            })
        })
    }
    fn receive(&self,buf:&mut[u8],peek:bool)->io::Result<(usize,SocketAddr)>{
        attempt(self.id(),false,|t|{
            let s=t.sockets.get_mut(&self.id()).unwrap();
            let (bytes,from)=s.packets.front().ok_or(E::WouldBlock)?;
            let n=buf.len().min(bytes.len());
            buf[..n].copy_from_slice(&bytes[..n]);
            let src=*from;
            if !peek {s.packets.pop_front();}
            Ok((n,src))
        })
    }
    pub fn recv_from(&self,b:&mut[u8])->io::Result<(usize,SocketAddr)>{self.receive(b,false)}
    pub fn peek_from(&self,b:&mut[u8])->io::Result<(usize,SocketAddr)>{self.receive(b,true)}
    pub fn recv(&self,b:&mut[u8])->io::Result<usize>{Ok(self.recv_from(b)?.0)}
    pub fn peek(&self,b:&mut[u8])->io::Result<usize>{Ok(self.peek_from(b)?.0)}
    pub fn send(&self,b:&[u8])->io::Result<usize>{self.send_to(b,&self.peer_addr()?)}
    pub fn send_to(&self,data:&[u8],to:&SocketAddr)->io::Result<usize>{
        if data.len()>65507{return err(E::InvalidInput)}
        attempt(self.id(),true,|t|{
            let mut src=t.sockets[&self.id()].local;
            if src.is_ipv4()!=to.is_ipv4(){return err(E::InvalidInput)}
            if to.ip().is_loopback() || to.ip().is_unspecified(){
                if src.ip().is_unspecified(){src.set_ip(to.ip());}
                if let Some(id)=t.endpoint(Kind::Udp,*to){t.receive(id,src,data);}
            }else if t.wire==Some(src.port()) && !src.ip().is_loopback() && to.is_ipv4() {
                if data.len()>1472{return err(E::InvalidInput)}
                if t.out.len()>=MAX_PENDING {return err(E::WouldBlock)}
                t.out.push_back((0,Some(*to),data.to_vec()));t.notify();
            }else{return err(E::NetworkUnreachable)}
            Ok(data.len())
        })
    }
    pub fn set_multicast_loop_v4(&self,_:bool)->io::Result<()>{unsupported()}
    pub fn multicast_loop_v4(&self)->io::Result<bool>{unsupported()}
    pub fn set_multicast_ttl_v4(&self,_:u32)->io::Result<()>{unsupported()}
    pub fn multicast_ttl_v4(&self)->io::Result<u32>{unsupported()}
    pub fn set_multicast_loop_v6(&self,_:bool)->io::Result<()>{unsupported()}
    pub fn multicast_loop_v6(&self)->io::Result<bool>{unsupported()}
    pub fn join_multicast_v4(&self,_:&Ipv4Addr,_:&Ipv4Addr)->io::Result<()>{unsupported()}
    pub fn leave_multicast_v4(&self,_:&Ipv4Addr,_:&Ipv4Addr)->io::Result<()>{unsupported()}
    pub fn join_multicast_v6(&self,_:&Ipv6Addr,_:u32)->io::Result<()>{unsupported()}
    pub fn leave_multicast_v6(&self,_:&Ipv6Addr,_:u32)->io::Result<()>{unsupported()}
}
pub type LookupHost=crate::vec::IntoIter<SocketAddr>;
pub fn lookup_host(host:&str,port:u16)->io::Result<LookupHost>{
    if host.eq_ignore_ascii_case("localhost"){
        return Ok(vec![SocketAddr::from(([127,0,0,1],port)),SocketAddr::from((Ipv6Addr::LOCALHOST,port))].into_iter())
    }
    unsupported()
}

pub mod ferrix {
    use super::*;
    use crate::sys::AsInner;

    use crate::sys::FromInner;
    pub fn unconnected(addr:SocketAddr)->io::Result<crate::net::TcpStream>{
        let mut t=NET.lock().unwrap();
        let id=t.add(Socket::new(Kind::Tcp,addr))?;
        Ok(crate::net::TcpStream::from_inner(TcpStream(Arc::new(Handle(id)))))
    }
    pub fn tcp_bind(s:&crate::net::TcpStream,mut a:SocketAddr)->io::Result<()>{
        let mut t=NET.lock().unwrap();
        let id=stream(s);
        let old=&t.sockets[&id];
        if old.local.port()!=0||old.local.is_ipv4()!=a.is_ipv4()||old.peer.is_some(){return err(E::InvalidInput)}
        if a.port()==0{a=t.allocate(a)?;}
        if t.endpoint(Kind::Listen,a).is_some(){return err(E::AddrInUse)}
        t.sockets.get_mut(&id).unwrap().local=a;Ok(())
    }
    pub fn tcp_connect(s:&crate::net::TcpStream,addr:SocketAddr)->io::Result<()>{
        if !addr.ip().is_loopback() && !addr.ip().is_unspecified(){return err(E::NetworkUnreachable)}
        let mut t=NET.lock().unwrap();
        let id=stream(s);
        if t.sockets[&id].peer.is_some(){return err(E::AlreadyExists)}
        let listener=t.endpoint(Kind::Listen,addr).ok_or(E::ConnectionRefused)?;
        if t.sockets[&listener].accepted.len()>=MAX_PENDING {return err(E::ConnectionRefused)}
        let mut src=t.sockets[&id].local;
        if src.is_ipv4()!=addr.is_ipv4(){return err(E::InvalidInput)}
        if src.ip().is_unspecified(){src.set_ip(addr.ip());}
        if src.port()==0{src=t.allocate(src)?;}
        let mut peer=Socket::new(Kind::Tcp,addr);
        peer.peer=Some(src);peer.other=Some(id);
        let child=t.add(peer)?;
        let c=t.sockets.get_mut(&id).unwrap();
        c.other=Some(child);c.local=src;c.peer=Some(addr);
        let l=t.sockets.get_mut(&listener).unwrap();
        l.accepted.push_back(child);l.read_seq+=1;t.notify();Ok(())
    }
    pub fn tcp_listen(s:&crate::net::TcpStream)->io::Result<crate::net::TcpListener>{
        let a=s.local_addr()?;
        let socket=TcpListener::bind(a)?;
        let mut t=NET.lock().unwrap();
        let nonblock=t.sockets[&stream(s)].opts.nonblock;
        t.sockets.get_mut(&socket.id()).unwrap().opts.nonblock=nonblock;
        Ok(crate::net::TcpListener::from_inner(socket))
    }
    pub fn option(id:u64,which:u8,value:Option<usize>)->io::Result<usize>{
        let mut t=NET.lock().unwrap();
        let s=t.sockets.get_mut(&id).ok_or(E::NotConnected)?;
        let o=&mut s.opts;
        if let Some(v)=value{
            match which{
                0=>o.reuse=v!=0,1=>o.keepalive=v!=0,2=>o.nonblock=v!=0,
                3=>o.recv_limit=v.clamp(1,2*1024*1024),
                4=>o.send_limit=v.clamp(1,2*1024*1024),
                5=>o.linger=if v==usize::MAX{None}else{Some(Duration::from_millis(v as u64))},
                6=>o.only_v6=v!=0,
                _=>return unsupported()
            }
        }
        Ok(match which{0=>o.reuse as usize,1=>o.keepalive as usize,2=>o.nonblock as usize,
            3=>o.recv_limit,4=>o.send_limit,5=>o.linger.map_or(usize::MAX,|d|d.as_millis() as usize),
            6=>o.only_v6 as usize,_=>return unsupported()})
    }
    pub fn stream(s:&crate::net::TcpStream)->u64{s.as_inner().id()}
    pub fn listener(s:&crate::net::TcpListener)->u64{s.as_inner().id()}
    pub fn udp(s:&crate::net::UdpSocket)->u64{s.as_inner().id()}
    pub fn epoch()->u64{ NET.lock().unwrap().epoch }
    pub fn wake(){ NET.lock().unwrap().notify(); }
    pub fn wait(epoch:u64,timeout:Option<Duration>){
        let t=NET.lock().unwrap();
        if t.epoch!=epoch{return}
        match timeout {
            None=>drop(CHANGED.wait(t).unwrap()),
            Some(d)=>drop(CHANGED.wait_timeout(t,d).unwrap()),
        }
    }
    // Readiness generation 0 means blocked. Nonzero generations represent
    // transitions which may have occurred since the last selector pass.
    pub fn status(id:u64)->Option<(u64,u64,bool,bool)>{
        let t=NET.lock().unwrap();
        let s=t.sockets.get(&id)?;
        let closed=s.fin||s.read_closed;
        let r=match s.kind{
            Kind::Listen=>!s.accepted.is_empty(),
            Kind::Udp=>!s.packets.is_empty(),
            Kind::Tcp=>closed || !s.bytes.is_empty(),
        };
        let other=s.other.and_then(|k|t.sockets.get(&k));
        let broken=s.kind==Kind::Tcp && (s.write_closed || (s.remote.is_none() && other.is_none_or(|x|x.read_closed)));
        let w=match s.kind{
            Kind::Listen=>false,
            Kind::Udp=>t.out.len()<MAX_PENDING || t.wire!=Some(s.local.port()),
            Kind::Tcp if s.remote.is_some()=>t.out.len()<MAX_PENDING,
            Kind::Tcp=>broken||other.is_some_and(|x|x.bytes.len()<x.opts.recv_limit),
        };
        Some((if r{s.read_seq}else{0},if w{s.write_seq}else{0},closed,broken))
    }
    pub fn attach(port:u16)->io::Result<()>{
        let mut t=NET.lock().unwrap();
        if t.wire.is_some(){return err(E::AlreadyExists)}
        t.wire=Some(port);
        Ok(())
    }
    pub fn attach_tcp(port:u16)->io::Result<()>{
        let mut t=NET.lock().unwrap();
        if port==0 || t.wire.is_none() || t.wire==Some(port) || t.secondary_tcp.is_some(){return err(E::InvalidInput)}
        t.secondary_tcp=Some(port);
        Ok(())
    }
    pub fn inbound(key:u32,local:SocketAddr,peer:SocketAddr)->io::Result<()>{
        let mut t=NET.lock().unwrap();
        if key==0 || (Some(local.port())!=t.wire && Some(local.port())!=t.secondary_tcp) || local.ip().is_loopback() ||
           t.sockets.values().any(|s|s.remote==Some(key)){return err(E::InvalidInput)}
        let id=t.endpoint(Kind::Listen,local).ok_or(E::ConnectionRefused)?;
        if t.sockets[&id].local.ip().is_loopback() || t.sockets[&id].accepted.len()>=MAX_PENDING
           || t.out.len()>=MAX_PENDING{return err(E::ConnectionRefused)}
        let mut s=Socket::new(Kind::Tcp,local);s.peer=Some(peer);s.remote=Some(key);
        let child=t.add(s)?;
        let l=t.sockets.get_mut(&id).unwrap();
        l.accepted.push_back(child);l.read_seq+=1;t.notify();Ok(())
    }
    pub fn incoming(key:u32,data:Option<&[u8]>)->io::Result<()>{
        let mut t=NET.lock().unwrap();
        let s=t.sockets.values_mut().find(|s|s.remote==Some(key)).ok_or(E::NotConnected)?;
        if let Some(b)=data{
            if s.read_closed{return err(E::BrokenPipe)}
            if b.len()>s.opts.recv_limit.saturating_sub(s.bytes.len()){return err(E::WouldBlock)}
            s.bytes.extend(b);
        }else{s.fin=true;s.remote=None;s.write_seq+=1;}
        s.read_seq+=1;t.notify();Ok(())
    }
    pub fn datagram(local:SocketAddr,from:SocketAddr,data:&[u8]){
        let mut t=NET.lock().unwrap();
        if Some(local.port())==t.wire && !local.ip().is_loopback() && data.len()<=1472
            && let Some(id)=t.endpoint(Kind::Udp,local) && !t.sockets[&id].local.ip().is_loopback(){
            t.receive(id,from,data);
        }
    }
    pub fn outgoing()->Option<(u32,Option<SocketAddr>,Vec<u8>)>{
        let mut t=NET.lock().unwrap();
        let v=t.out.pop_front()?;
        if t.out.len()==MAX_PENDING-1 {
            for s in t.sockets.values_mut(){if s.remote.is_some() || s.kind==Kind::Udp {s.write_seq+=1;}}
            t.notify();
        }
        Some(v)
    }
}
