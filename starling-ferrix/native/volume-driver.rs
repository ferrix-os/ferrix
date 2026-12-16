// Private BIOS volume service. Exactly one RPC outstanding per client.
// Partition 1 is the immutable 127 MiB boot filesystem. Partition 2
// begins at 128 MiB, spans 512 MiB and reserves its first 4 KiB.
use ferrix_rt::native::{
    Handle, Object, Signals, Deadline, channel::Channel, device::Device as Peripheral,
    port, lift_calls, vmo::Vmo,
};
use ferrix_driver::Bind;
use ferrix_blkring::control::{Start, Block};
use ferrix_virtio_blk::{Op, Status};
const FIRST: u64 = 262144;
const LENGTH: u64 = 1048576;
const SECTORS: u64 = LENGTH - 8;
type Link = Channel<Kernel>;

fn take(link:&Link, tag:&[u8]) -> Result<OwnedHandle<Kernel>,i32> {
    let _=link.wait_one(Signals::READABLE | Signals::PEER_CLOSED,Deadline::Never).map_err(|_|40)?;
    let mut b=[0u8;8];
    let mut h=[Handle::INVALID];
    let m=link.read(&mut b,&mut h).map_err(|_|41)?;
    if m.handles!=1 || b.get(..m.bytes)!=Some(tag){return Err(42)}
    Ok(OwnedHandle::from_raw(Kernel,h[0]))
}
fn main(bootstrap: Bootstrap) -> i32 {
    serve(bootstrap).err().unwrap_or(0)
}
fn serve(bootstrap:Bootstrap)->Result<(),i32>{
    let boot=bootstrap.ok_or(43)?;
    let dev=Peripheral::from_owned(take(&boot,b"FX-BLK01")?);
    let i=dev.info().map_err(|_|44)?;
    if i.location!=0x30 || i.vendor_id!=0x1af4 || !matches!(i.device_id,0x1001|0x1042)
        || i.virtio!=1 || i.vectors!=0 {return Err(45)}
    macro_rules! field {
        ($f:ident)=>{ Block{phys:i.$f.phys,offset:i.$f.offset,length:i.$f.length} }
    }
    let start=Start{
        common:field!(common),notify:field!(notify),isr:field!(isr),device:field!(device),
        notify_off_multiplier:i.notify_off_multiplier,msix_table_size:0,
        pci_device_id:i.device_id,location:i.location,name:*b"fxstore\0",
        pci_subsystem_vendor_id:i.subsystem_vendor_id,pci_subsystem_id:i.subsystem_id,
    };
    let p=port::create(Kernel).map_err(|_|46)?;
    let device=Device::bind(dev,&start,&p,1).map_err(|_|47)?;
    let mut disk=VirtioBlk::probe(device).map_err(|e|100+e as i32)?;
    let result=run_disk(&mut disk,&boot);
    let _=block::Device::stop(disk,&mut |_|{});
    result
}
fn transfer(disk:&mut VirtioBlk,op:Op,sector:u64)->Result<(),i32>{
    let count=if op==Op::Flush{0}else{1};
    let request=Request{id:1,op,sector,count,data_offset:0};
    let _=disk.logic.submit(&request).map_err(|_|51)?;
    let end=lift_calls::clock_read(Kernel,0).map_err(|_|52)?.saturating_add(5_000_000_000);
    let mut out=[Completion{id:0,status:Status::Ok,bytes:0}];
    loop {
        let d=disk.logic.on_interrupt(&mut out).map_err(|_|53)?;
        if d.completions==1 {
            if out[0].id!=1 || out[0].status!=Status::Ok || out[0].bytes!=u64::from(count)*512
                || d.more {return Err(54)}
            return Ok(())
        }
        if lift_calls::clock_read(Kernel,0).map_err(|_|52)? >= end {return Err(55)}
        let _=lift_calls::thread_yield(Kernel);
    }
}
fn extent(b:&[u8],offset:usize)->u64{
    u32::from_le_bytes([b[offset],b[offset+1],b[offset+2],b[offset+3]]) as u64
}
fn run_disk(disk:&mut VirtioBlk,boot:&Link)->Result<(),i32>{
    let info=disk.logic.info();
    if info.read_only || !info.flush || info.limits.block_size!=512 ||
        info.limits.capacity<FIRST+LENGTH {return Err(56)}
    let data=Vmo::from_owned(disk.data_share.take().ok_or(57)?);
    let mut b=[0u8;512];
    transfer(disk,Op::Read,0)?;
    data.read(&mut b,0).map_err(|_|58)?;
    if b[510..]!=[0x55,0xaa] || b[446]!=0x80 || b[450]!=0x83 ||
        extent(&b,454)!=2048 || extent(&b,458)!=FIRST-2048 ||
        b[462]!=0 || b[466]!=0xda || extent(&b,470)!=FIRST ||
        extent(&b,474)!=LENGTH || b[478..510].iter().any(|&v|v!=0) {return Err(59)}
    transfer(disk,Op::Read,FIRST)?;
    data.read(&mut b,0).map_err(|_|60)?;
    if &b[..16]!=b"FERRIX-STAR-0001" || extent(&b,16)!=FIRST ||
        extent(&b,20)!=LENGTH || b[24..].iter().any(|&v|v!=0) {return Err(61)}
    transfer(disk,Op::Flush,0)?;
    loop {
        let link=Channel::from_owned(take(boot,b"FX-DB002")?);
        session(disk,&data,&link)?;
        transfer(disk,Op::Flush,0)?;
    }
}
fn session(disk:&mut VirtioBlk,data:&Vmo<Kernel>,link:&Link)->Result<(),i32>{
    let mut b=[0u8;517];
    while let Ok(signals)=link.wait_one(Signals::READABLE|Signals::PEER_CLOSED,Deadline::Never) {
        if !signals.intersects(Signals::READABLE){break}
        let Ok(m)=link.read(&mut b,&mut []) else {break};
        let sector=extent(&b,1);
        let response=match (b[0],m.bytes) {
            (1,5) if sector<SECTORS=>{
                transfer(disk,Op::Read,FIRST+8+sector)?;
                data.read(&mut b[1..513],0).map_err(|_|62)?;
                b[0]=0;
                513
            }
            (2,517) if sector<SECTORS=>{
                data.write(&b[5..],0).map_err(|_|63)?;
                transfer(disk,Op::Write,FIRST+8+sector)?;
                b[0]=0;
                1
            }
            (3,5) if sector==0=>{
                transfer(disk,Op::Flush,0)?;
                b[0]=0;
                1
            }
            _=>{b[0]=1;1}
        };
        if link.write(&b[..response]).is_err(){break}
    }
    Ok(())
}
