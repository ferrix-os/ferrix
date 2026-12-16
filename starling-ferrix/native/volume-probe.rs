fn check_volume(h:ferrix_rt::native::Handle,link:&ferrix_rt::native::channel::Channel<ferrix_rt::Kernel>) {
    use ferrix_rt::{Kernel,native::{channel::Channel,handle::OwnedHandle,Deadline,Signals,Object}};
    let db=Channel::from_owned(OwnedHandle::from_raw(Kernel,h));
    let rpc=|b:&[u8]|{
        db.write(b).unwrap();
        let _=db.wait_one(Signals::READABLE|Signals::PEER_CLOSED,Deadline::Never).unwrap();
        let mut out=[0u8;513];
        let n=db.read(&mut out,&mut []).unwrap().bytes;
        out[..n].to_vec()
    };
    assert_eq!(rpc(&[2,0,0,0,0]),[1]);
    let mut invalid=[0xff;517]; invalid[0]=2;
    assert_eq!(rpc(&invalid),[1]);
    invalid[1..5].copy_from_slice(&1048568u32.to_le_bytes());
    assert_eq!(rpc(&invalid),[1]);
    assert_eq!(rpc(&[1,255,255,255,255]),[1]);
    assert_eq!(rpc(&[3,1,0,0,0]),[1]);
    let mut payload=[0u8;517];
    payload[0]=2;
    for (i,p) in payload[5..].iter_mut().enumerate(){ *p=(i as u8).wrapping_mul(31).wrapping_add(3); }
    let old=rpc(&[1,0,0,0,0]);
    if old==[0u8;513] {
        assert_eq!(rpc(&payload),[0]);
        assert_eq!(rpc(&[3,0,0,0,0]),[0]);
        let _=link.write(&[7,71,0,0,0]);
    } else {
        assert_eq!(old[0],0);
        assert_eq!(old[1..],payload[5..]);
        let _=link.write(&[7,72,0,0,0]);
    }
    let check=rpc(&[1,0,0,0,0]);
    assert_eq!(check[0],0);
    assert_eq!(check[1..],payload[5..]);
    let _=link.write(&[7,73,0,0,0]);
}
