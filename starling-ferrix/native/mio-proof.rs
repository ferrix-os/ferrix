#![no_main]
#![feature(ferrix_net)]
mod wire;
use ferrix_pal as _;
use std::{io::{Read,Write,ErrorKind},sync::Arc,thread,time::Duration};
use mio::{Poll,Token,Interest,Events,Waker,net::{TcpListener,TcpStream,UdpSocket}};
ferrix_rt::entry!(run);
fn run(link:ferrix_rt::Bootstrap)->i32{
    let Some(link)=link else{return 1};
    let mut b=[0u8;16];let mut h=[ferrix_rt::native::Handle::INVALID];
    if link.read(&mut b,&mut h).is_err(){return 2}
    let link=Arc::new(link);
    link.write(&[7,1,0,0,0]).unwrap();
    let mut poll=Poll::new().unwrap();
    let mut events=Events::with_capacity(8);
    let w=Waker::new(poll.registry(),Token(44)).unwrap();
    let child=thread::spawn(move||{thread::sleep(Duration::from_millis(10));w.wake().unwrap();});
    poll.poll(&mut events,Some(Duration::from_secs(2))).unwrap();
    assert!(events.iter().any(|e|e.token()==Token(44)));
    child.join().unwrap();
    link.write(&[7,51,0,0,0]).unwrap();
    {
        let mut l=TcpListener::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let addr=l.local_addr().unwrap();
        assert_eq!(TcpListener::bind(addr).unwrap_err().kind(),ErrorKind::AddrInUse);
        poll.registry().register(&mut l,Token(9),Interest::READABLE).unwrap();
        assert_eq!(l.accept().unwrap_err().kind(),ErrorKind::WouldBlock);
        let mut a=TcpStream::connect(addr).unwrap();
        poll.poll(&mut events,Some(Duration::from_secs(1))).unwrap();
        assert!(events.iter().any(|e|e.token()==Token(9)&&e.is_readable()));
        let (mut b,_)=l.accept().unwrap();
        poll.registry().register(&mut a,Token(10),Interest::WRITABLE).unwrap();
        let buf=[19u8;4096];
        for _ in 0..16 {a.write_all(&buf).unwrap();}
        assert_eq!(a.write(&buf).unwrap_err().kind(),ErrorKind::WouldBlock);
        poll.poll(&mut events,Some(Duration::ZERO)).unwrap();
        assert!(events.is_empty());
        let mut tmp=[0u8;4096];
        b.read_exact(&mut tmp).unwrap();assert_eq!(tmp,buf);
        poll.poll(&mut events,Some(Duration::from_secs(1))).unwrap();
        assert!(events.iter().any(|e|e.token()==Token(10)&&e.is_writable()));
        poll.registry().deregister(&mut l).unwrap();
        poll.registry().deregister(&mut a).unwrap();
        drop(a);
        for _ in 1..16 {b.read_exact(&mut tmp).unwrap();}
        assert_eq!(b.read(&mut tmp).unwrap(),0);
    }
    link.write(&[7,52,0,0,0]).unwrap();
    let addr="0.0.0.0:64738".parse().unwrap();
    let mut tcp=TcpListener::bind(addr).unwrap();
    let mut udp=UdpSocket::bind(addr).unwrap();
    poll.registry().register(&mut tcp,Token(1),Interest::READABLE).unwrap();
    poll.registry().register(&mut udp,Token(2),Interest::READABLE).unwrap();
    wire::start(link.clone(),"192.0.2.2:64738".parse().unwrap()).unwrap();
    link.write(&[7,3,0,0,0]).unwrap();
    let mut streams=std::collections::BTreeMap::new();
    let mut token=3;
    let mut buf=[0u8;4096];
    loop{
        poll.poll(&mut events,None).unwrap();
        for e in events.iter(){
            match e.token().0 {
                1=>while let Ok((mut s,_))=tcp.accept(){
                    poll.registry().register(&mut s,Token(token),Interest::READABLE).unwrap();
                    streams.insert(token,s);token+=1;
                },
                2=>while let Ok((n,peer))=udp.recv_from(&mut buf){
                    assert_eq!(udp.send_to(&buf[..n],peer).unwrap(),n);
                },
                k=>if let Some(s)=streams.get_mut(&k){
                    loop {
                        match s.read(&mut buf) {
                            Ok(0)=>{poll.registry().deregister(s).unwrap();streams.remove(&k);break;}
                            Ok(n)=>s.write_all(&buf[..n]).unwrap(),
                            Err(e) if e.kind()==ErrorKind::WouldBlock=>break,
                            Err(e)=>panic!("{e}"),
                        }
                    }
                }
            }
        }
    }
}
