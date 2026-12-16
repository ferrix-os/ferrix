#![no_main]
#![feature(ferrix_net)]
mod wire;
use ferrix_pal as _;
use std::{sync::Arc,time::Duration};
use tokio::{net::{TcpSocket,TcpStream,UdpSocket},io::{AsyncReadExt,AsyncWriteExt}};
ferrix_rt::entry!(run);
fn run(link:ferrix_rt::Bootstrap)->i32{
    let Some(link)=link else{return 1};
    let mut b=[0u8;16];let mut h=[ferrix_rt::native::Handle::INVALID];
    if link.read(&mut b,&mut h).is_err(){return 2}
    let link=Arc::new(link);
    link.write(&[7,1,0,0,0]).unwrap();
    let rt=tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    rt.block_on(async move {
        let local=TcpSocket::new_v4().unwrap();
        local.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let listener=local.listen(8).unwrap();
        let addr=listener.local_addr().unwrap();
        let c=tokio::spawn(async move{
            let mut s=TcpStream::connect(addr).await.unwrap();
            let bytes=vec![0x5bu8;128*1024+15];
            s.write_all(&bytes).await.unwrap();
            s.shutdown().await.unwrap();
            assert_eq!(s.read_u8().await.unwrap(),42);
        });
        let (mut s,_)=listener.accept().await.unwrap();
        let mut v=Vec::new();
        s.read_to_end(&mut v).await.unwrap();
        assert_eq!(v,vec![0x5bu8;128*1024+15]);
        s.write_u8(42).await.unwrap();
        c.await.unwrap();
        link.write(&[7,61,0,0,0]).unwrap();
        let rx=UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let tx=UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let mut buf=[0u8;1500];
        assert!(tokio::time::timeout(Duration::from_millis(10),rx.recv_from(&mut buf)).await.is_err());
        tx.send_to(b"ferrix",rx.local_addr().unwrap()).await.unwrap();
        let (n,from)=rx.recv_from(&mut buf).await.unwrap();
        assert_eq!(from,tx.local_addr().unwrap());
        assert_eq!(&buf[..n],b"ferrix");
        link.write(&[7,62,0,0,0]).unwrap();
        let tcp=tokio::net::TcpListener::bind("0.0.0.0:64738").await.unwrap();
        let udp=UdpSocket::bind("0.0.0.0:64738").await.unwrap();
        wire::start(link.clone(),"192.0.2.2:64738".parse().unwrap()).unwrap();
        link.write(&[7,3,0,0,0]).unwrap();
        loop {
            tokio::select!{
                Ok((s,_))=tcp.accept()=>{
                    tokio::spawn(async move{
                        let (mut r,mut w)=s.into_split();
                        tokio::io::copy(&mut r,&mut w).await.unwrap();
                    });
                }
                Ok((n,peer))=udp.recv_from(&mut buf)=>{
                    assert_eq!(udp.send_to(&buf[..n],peer).await.unwrap(),n);
                }
            }
        }
    })
}
