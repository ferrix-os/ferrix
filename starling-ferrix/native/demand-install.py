from pathlib import Path
import os
w=Path(os.environ['W'])
d=Path(os.environ['FX'])/'src/kernel/src'
assert d.resolve()==w/'demand-study/fx/src/kernel/src'
src=w/'server-volume/fx/src/kernel/src'
def patch(name,old,new):
    p=d/name
    s=p.read_text()
    assert s.count(old)==1,(name,old)
    p.write_text(s.replace(old,new))
for name in ['mm.rs','user/vmo.rs','user/space.rs']:
    (d/name).write_text((src/name).read_text())
with (d/'user/vmo.rs').open('a') as f:f.write('\n'+Path('demand.rs').read_text())
patch('mm.rs','    let owner = crate::object::quota::charge_target();\n    crate::object::quota::charge_frame(owner).ok()?;', '''    allocate_image_frame(crate::object::quota::charge_target())
}
pub(crate) fn allocate_image_frame(owner:u32)->Option<Frame>{
    crate::object::quota::charge_frame(owner).ok()?;''')
patch('discovery/first_image.rs','        let _ = self.backing.seal().map_err(|_| "image seal")?;', '''        let _ = self.backing.seal().map_err(|_| "image seal")?;
        crate::user::vmo::demand::prepare(&self.backing,|i|{
            let pos=i*4096;
            i!=0 && self.runs.iter().any(|r|r.flags & PF_W==0 && pos>=r.offset && pos+4096<=r.offset+r.bytes)
                && !self.runs.iter().any(|r|r.flags & PF_W!=0 && pos<r.offset+r.bytes && pos+4096>r.offset)
        })?;''')
patch('discovery/appliance.rs','        let managed = mm::managed_frames();','''        crate::user::vmo::demand::report();
        let managed = mm::managed_frames();''')
patch('user/space.rs','            self.fill_file_page(address)?;', '''            self.fill_file_page(address)?;
            let demand={
                let inner=self.inner.lock();
                let found=inner.map.find(address).and_then(|r|{
                    let Backing::Anonymous{id,offset}=r.backing else{return None};
                    let v=inner.objects.get(&id)?;
                    if !crate::user::vmo::demand::target(v){return None;}
                    Some((Arc::clone(v),(offset+(address-r.range.start()))/PAGE_SIZE))
                });
                if found.is_some(){let _=permitted(&inner,address,access)?;}
                found
            };
            if let Some((v,index))=demand{
                if let Err(e)=crate::user::vmo::demand::fill(&v,index){
                    crate::println!("  DEMAND refused {} {}",index,e);
                    return Err(SpaceError::Unreadable(address));
                }
            }''')

for name in ['arch/x86_64/mod.rs','arch/x86_64/diagnostic.rs']:
    (d/name).write_text((src/name).read_text())
with (d/'arch/x86_64/diagnostic.rs').open('a') as f:f.write("""
pub(super) fn page_controller()->bool{
    Address::new(0,0,1,1).is_some_and(|a| Ports.read32(a,0)==0x7010_8086 && Ports.read16(a,4)&1==1 && Ports.read16(a,10)==0x0101 && Ports.read8(a,9)&1==0)
}
""")
with (d/'arch/x86_64/mod.rs').open('a') as f:f.write("""
pub(crate) fn page_controller()->bool{diagnostic::page_controller()}
""")
