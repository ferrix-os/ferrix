#![feature(ferrix_net)]
// Ferrix adapter for the socket2 API used by Tokio, Hyper and QUIC.
use std::{io,net::{ferrix,SocketAddr,TcpStream,TcpListener,UdpSocket},time::Duration};
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Domain(bool);
impl Domain {
    pub const IPV4:Self=Self(false);pub const IPV6:Self=Self(true);
    pub fn for_address(a:SocketAddr)->Self{Self(a.is_ipv6())}
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Type(bool);
impl Type{pub const STREAM:Self=Self(false);pub const DGRAM:Self=Self(true);}
#[derive(Clone,Copy,Debug)]
pub struct Protocol(bool);
impl Protocol{pub const TCP:Self=Self(false);pub const UDP:Self=Self(true);}
#[derive(Clone,Debug)]
pub struct SockAddr(SocketAddr);
impl From<SocketAddr> for SockAddr{fn from(s:SocketAddr)->Self{Self(s)}}
impl SockAddr {pub fn as_socket(&self)->Option<SocketAddr>{Some(self.0)}}
#[derive(Clone,Debug,Default)]
pub struct TcpKeepalive{time:Option<Duration>,interval:Option<Duration>,retries:Option<u32>}
impl TcpKeepalive {
    pub const fn new()->Self{ Self{time:None,interval:None,retries:None} }
    pub fn with_time(mut self,d:Duration)->Self{self.time=Some(d);self}
    pub fn with_interval(mut self,d:Duration)->Self{self.interval=Some(d);self}
    pub fn with_retries(mut self,n:u32)->Self{self.retries=Some(n);self}
}
pub type MaybeUninitSlice<'a>=io::IoSliceMut<'a>;
#[derive(Debug)]
pub enum Socket { Tcp(TcpStream), Udp(UdpSocket) }
pub trait AsSocket {
    fn fx_id(&self)->u64;
    fn fx_udp(&self)->io::Result<&UdpSocket>{Err(io::ErrorKind::InvalidInput.into())}
}
impl AsSocket for TcpStream{fn fx_id(&self)->u64{ferrix::stream(self)}}
impl AsSocket for TcpListener{fn fx_id(&self)->u64{ferrix::listener(self)}}
impl AsSocket for UdpSocket{
    fn fx_id(&self)->u64{ferrix::udp(self)}
    fn fx_udp(&self)->io::Result<&UdpSocket>{Ok(self)}
}
impl AsSocket for Socket{
    fn fx_id(&self)->u64{match self{Self::Tcp(s)=>s.fx_id(),Self::Udp(s)=>s.fx_id()}}
    fn fx_udp(&self)->io::Result<&UdpSocket>{match self{Self::Udp(s)=>Ok(s),_=>Err(io::ErrorKind::InvalidInput.into())}}
}
pub struct SockRef<'a>(&'a dyn AsSocket);
impl<'a,S:AsSocket> From<&'a S> for SockRef<'a>{fn from(s:&'a S)->Self{Self(s)}}
impl AsSocket for SockRef<'_>{
    fn fx_id(&self)->u64{self.0.fx_id()}
    fn fx_udp(&self)->io::Result<&UdpSocket>{self.0.fx_udp()}
}
macro_rules! options {
    () => {
    fn get(&self,k:u8)->io::Result<usize>{ferrix::option(self.fx_id(),k,None)}
    fn put(&self,k:u8,v:usize)->io::Result<()>{ferrix::option(self.fx_id(),k,Some(v)).map(|_|())}
    pub fn tos_v4(&self)->io::Result<u32>{Err(io::ErrorKind::Unsupported.into())}
    pub fn set_tos_v4(&self,_:u32)->io::Result<()>{Err(io::ErrorKind::Unsupported.into())}
    pub fn set_nonblocking(&self,b:bool)->io::Result<()>{self.put(2,b as _)}
    pub fn nonblocking(&self)->io::Result<bool>{Ok(self.get(2)?!=0)}
    pub fn reuse_address(&self)->io::Result<bool>{Ok(self.get(0)?!=0)}
    pub fn set_reuse_address(&self,b:bool)->io::Result<()>{self.put(0,b as _)}
    pub fn keepalive(&self)->io::Result<bool>{Ok(self.get(1)?!=0)}
    pub fn set_keepalive(&self,b:bool)->io::Result<()>{self.put(1,b as _)}
    pub fn set_tcp_keepalive(&self,k:&TcpKeepalive)->io::Result<()>{
        if k.time.is_some()||k.interval.is_some()||k.retries.is_some(){return Err(io::ErrorKind::Unsupported.into())}
        self.set_keepalive(true)
    }
    pub fn recv_buffer_size(&self)->io::Result<usize>{self.get(3)}
    pub fn send_buffer_size(&self)->io::Result<usize>{self.get(4)}
    pub fn set_recv_buffer_size(&self,n:usize)->io::Result<()>{self.put(3,n)}
    pub fn set_send_buffer_size(&self,n:usize)->io::Result<()>{self.put(4,n)}
    pub fn set_linger(&self,d:Option<Duration>)->io::Result<()>{self.put(5,d.map_or(usize::MAX,|n|n.as_millis() as usize))}
    pub fn linger(&self)->io::Result<Option<Duration>>{let d=self.get(5)?;Ok((d!=usize::MAX).then(||Duration::from_millis(d as u64)))}
    pub fn only_v6(&self)->io::Result<bool>{Ok(self.get(6)?!=0)}
    pub fn set_only_v6(&self,v:bool)->io::Result<()>{self.put(6,v as _)}
    pub fn send_to(&self,data:&[u8],to:&SockAddr)->io::Result<usize>{self.fx_udp()?.send_to(data,to.0)}
    pub fn peek_sender(&self)->io::Result<SockAddr>{Ok(self.fx_udp()?.peek_from(&mut [0])?.1.into())}
    pub fn recv_from_vectored(&self,bufs:&mut[MaybeUninitSlice<'_>])->io::Result<(usize,u32,SockAddr)>{
        let mut tmp=vec![0u8;bufs.iter().map(|b|b.len()).sum::<usize>().min(65535)];
        let (n,from)=self.fx_udp()?.recv_from(&mut tmp)?;
        let mut at=0;
        for buf in bufs {let count=buf.len().min(n-at);buf[..count].copy_from_slice(&tmp[at..at+count]);at+=count;}
        Ok((n,0,from.into()))
    }
    }
}
impl SockRef<'_>{options!();}
impl Socket {
    options!();
    pub fn new(domain:Domain,ty:Type,proto:Option<Protocol>)->io::Result<Self>{
        if proto.is_some_and(|p|p.0!=ty.0){return Err(io::ErrorKind::InvalidInput.into())}
        let a=if domain.0 {SocketAddr::from(([0u16;8],0))}else{SocketAddr::from(([0u8;4],0))};
        if ty.0 {return Err(io::ErrorKind::Unsupported.into())}
        Ok(Self::Tcp(ferrix::unconnected(a)?))
    }
    fn tcp(&self)->io::Result<&TcpStream>{match self{Self::Tcp(s)=>Ok(s),_=>Err(io::ErrorKind::InvalidInput.into())}}
    pub fn tcp_nodelay(&self)->io::Result<bool>{self.tcp()?.nodelay()}
    pub fn set_tcp_nodelay(&self,v:bool)->io::Result<()>{self.tcp()?.set_nodelay(v)}
    pub fn bind(&self,a:&SockAddr)->io::Result<()>{ferrix::tcp_bind(self.tcp()?,a.0)}
    pub fn connect(&self,a:&SockAddr)->io::Result<()>{ferrix::tcp_connect(self.tcp()?,a.0)}
    pub fn ferrix_listen(&self)->io::Result<TcpListener>{ferrix::tcp_listen(self.tcp()?)}
    pub fn local_addr(&self)->io::Result<SockAddr>{Ok(match self{Self::Tcp(s)=>s.local_addr()?,Self::Udp(s)=>s.local_addr()?}.into())}
    pub fn take_error(&self)->io::Result<Option<io::Error>>{match self{Self::Tcp(s)=>s.take_error(),Self::Udp(s)=>s.take_error()}}
}
impl From<UdpSocket> for Socket{fn from(s:UdpSocket)->Self{Self::Udp(s)}}
impl From<TcpStream> for Socket{fn from(s:TcpStream)->Self{Self::Tcp(s)}}
impl From<Socket> for UdpSocket{fn from(s:Socket)->Self{match s{Socket::Udp(u)=>u,_=>panic!("expected UDP socket")}}}
impl From<Socket> for TcpStream{fn from(s:Socket)->Self{match s{Socket::Tcp(t)=>t,_=>panic!("expected TCP socket")}}}
impl<T:AsSocket> AsSocket for &T {
    fn fx_id(&self)->u64{T::fx_id(*self)}
    fn fx_udp(&self)->io::Result<&UdpSocket>{T::fx_udp(*self)}
}
