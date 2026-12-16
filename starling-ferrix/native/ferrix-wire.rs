//! Attach a Ferrix stream and packet endpoint to the socket table.
//! The legacy lab endpoint supplies IPv4 only and omits the TCP source port.
use ferrix_rt::{Kernel,native::{Deadline,Signals,Object,channel::Channel}};
use std::{io,net::{ferrix,SocketAddr},sync::Arc,thread,time::Duration};
pub fn start(link:Arc<Channel<Kernel>>,addr:SocketAddr)->io::Result<()>{
    ferrix::attach(addr.port())?;
    if addr.port()==64738 { ferrix::attach_tcp(64740)?; }
    let rx=link.clone();
    thread::Builder::new().name("fx-ingress".into()).spawn(move||{
        let mut b=[0u8;4096];
        loop {
            let Ok(s)=rx.wait_one(Signals::READABLE|Signals::PEER_CLOSED,Deadline::Never) else{break};
            if !s.intersects(Signals::READABLE){break}
            let Ok(m)=rx.read(&mut b,&mut [])else{break};
            let n=m.bytes;
            if n<5{continue}
            let id=u32::from_le_bytes(b[1..5].try_into().unwrap());
            match b[0] {
                2 | 8 if n==11 || (n==9 && b[0]==2)=>{
                    let mut addr=addr;
                    if b[0]==8 {addr.set_port(64740);}
                    let port=if n==11{u16::from_be_bytes([b[9],b[10]])}else{0};
                    let peer=SocketAddr::from(([b[5],b[6],b[7],b[8]],port));
                    if ferrix::inbound(id,addr,peer).is_err(){
                        let _=rx.write(&[0,b[1],b[2],b[3],b[4]]);
                    }
                }
                1 if n>5=>{
                    if ferrix::incoming(id,Some(&b[5..n])).is_err(){
                        let _=ferrix::incoming(id,None);
                        let _=rx.write(&[0,b[1],b[2],b[3],b[4]]);
                    }
                }
                0 if n==5=>{let _=ferrix::incoming(id,None);}
                4 if n>=7=>{
                    let port=u16::from_be_bytes([b[1],b[2]]);
                    let peer=SocketAddr::from(([b[3],b[4],b[5],b[6]],port));
                    ferrix::datagram(addr,peer,&b[7..n]);
                }
                _=>{}
            }
        }
        ferrix_rt::exit(120)
    })?;
    thread::Builder::new().name("fx-egress".into()).spawn(move||{
        loop{
            let seq=ferrix::epoch();
            let Some((id,dest,bytes))=ferrix::outgoing() else {
                ferrix::wait(seq,None);continue
            };
            let mut out=Vec::with_capacity(bytes.len()+7);
            if let Some(SocketAddr::V4(peer))=dest{
                out.push(4);out.extend(peer.port().to_be_bytes());out.extend(peer.ip().octets());
            }else{
                out.push(u8::from(!bytes.is_empty()));out.extend(id.to_le_bytes());
            }
            out.extend(bytes);
            let mut attempts=0;
            while link.write(&out).is_err(){
                if attempts>=1000{ferrix_rt::exit(121)}
                thread::sleep(Duration::from_millis(1));attempts+=1;
            }
        }
    })?;
    Ok(())
}
