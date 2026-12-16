use ferrix_rt::{Kernel,native::{channel::Channel,handle::OwnedHandle,Deadline,Signals,Object,Handle,lift_calls}};
use std::sync::Mutex;

static DISK: Mutex<Option<Channel<Kernel>>> = Mutex::new(None);

pub fn attach(h: Handle) {
    let mut slot = DISK.lock().unwrap();
    assert!(slot.is_none());
    *slot=Some(Channel::from_owned(OwnedHandle::from_raw(Kernel,h)));
}

fn request(link:&Channel<Kernel>, op:u8, sector:u32, bytes:&mut [u8])->Option<()> {
    let mut b=[0u8;517];
    b[0]=op;
    b[1..5].copy_from_slice(&sector.to_le_bytes());
    if op==2 { b[5..].copy_from_slice(bytes); }
    link.write(&b[..if op==2 {517} else {5}]).ok()?;
    let until=lift_calls::clock_read(Kernel,0).ok()?.saturating_add(6_000_000_000);
    let status=link.wait_one(Signals::READABLE|Signals::PEER_CLOSED,Deadline::At(until)).ok()?;
    if !status.intersects(Signals::READABLE){return None}
    let n=link.read(&mut b,&mut []).ok()?.bytes;
    if n!=if op==1 {513} else {1} || b[0]!=0 {return None}
    if op==1 { bytes.copy_from_slice(&b[1..513]); }
    Some(())
}

// A single ordered request stream. Once an acknowledgement goes missing,
// close this session so a late reply can never acknowledge a new write.
#[unsafe(no_mangle)]
unsafe extern "C" fn fx_sector(op:u8,sector:u32,p:*mut u8)->i32 {
    let bytes=match op {
        3 if sector==0=> &mut [][..],
        1|2 if !p.is_null() && sector<1048568=>unsafe {std::slice::from_raw_parts_mut(p,512)},
        _=>return -1,
    };
    let mut slot=DISK.lock().unwrap();
    let Some(link)=slot.as_ref() else {return -1};
    if request(link,op,sector,bytes).is_none() {
        *slot=None;
        return -1
    }
    0
}
