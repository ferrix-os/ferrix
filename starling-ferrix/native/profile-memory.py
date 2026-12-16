"""Only in the disposable lab. Emit aggregates, never addresses or heap contents."""
from pathlib import Path
import subprocess as sp
root=Path.cwd()
pal=root/'netport/src'
heap=pal/'heap.rs'
lib=pal/'lib.rs'
voice=root/'relay/tree/src/user/apps/ferrgate/deploy/bios/src/voice.rs'
saved={p:p.read_bytes() for p in (heap,lib,voice)}
def edit(s,a,b):
    assert s.count(a)==1,a
    return s.replace(a,b)
try:
    s=heap.read_text().replace('    mapped: 0,','    mapped: 0,live:0,reserved:0,peak:0,').replace('    mapped: usize,','    mapped: usize,live:usize,reserved:usize,peak:usize,')
    a=s.index('        self.0\n',s.index('unsafe fn alloc('))
    b=s.index('\n    }',a)
    s=s[:a]+'''        let mut state=self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let x=state.allocate(index,bytes).unwrap_or_default();
        if x!=0 {
            state.live+=layout.size();state.reserved+=bytes;
            state.peak=state.peak.max(state.live);
        }
        x as *mut u8'''+s[b:]
    s=edit(s,'        let Some((index, _))','        let Some((index, bytes))')
    s=edit(s,'        if let Some(head) = state.free','        state.live-=layout.size();state.reserved-=bytes;\n        if let Some(head) = state.free')
    heap.write_text(s+'''
pub fn stats()->[usize;4] {
    let h=HEAP.0.lock().unwrap_or_else(PoisonError::into_inner);
    [h.mapped,h.live,h.reserved,h.peak]
}
''')
    lib.write_text(lib.read_text()+'''
pub fn lab_memory()->[usize;7] {
    let mut threads=0;let mut total=0;let mut rounded=0;
    for s in SLOTS.iter().skip(1){
        let size=s.hi.load(Acquire).saturating_sub(s.lo.load(Acquire));
        if size>1 {threads+=1;total+=size;rounded+=size.next_power_of_two();}
    }
    let [mapped,live,reserved,peak]=heap::stats();
    [mapped,live,reserved,peak,threads,total,rounded]
}
''')
    k='            if link.write(&[7,206,0,0,0]).is_err(){return 9}'
    Path('memory-entry.rs').write_text(edit(Path('release-entry.rs').read_text(),k,k+'''
            for _ in 0..10 {
                let mut packet=[0u8;57];packet[0]=201;
                for (n,x) in ferrix_pal::lab_memory().into_iter().enumerate(){
                    packet[1+n*8..9+n*8].copy_from_slice(&x.to_le_bytes());
                }
                let _=link.write(&packet);
                std::thread::sleep(std::time::Duration::from_secs(2));
            }'''))
    k='            if buf[0]==7 && m.bytes==5 {'
    voice.write_text(edit(voice.read_text(),k,'''            if buf[0]==201 && m.bytes==57 {
                let mut a=[0u64;7];
                for (v,b) in a.iter_mut().zip(buf[1..57].chunks_exact(8)){*v=u64::from_le_bytes(b.try_into().unwrap());}
                let _=report.write(alloc::format!("LAB-MEM {:?}",a).as_bytes());continue;
            }
'''+k))
    s=Path('native-link.sh').read_text().replace('release-entry.rs','memory-entry.rs').replace('full/server.elf','full/memory.elf').replace('    cp full/memory.elf full/release.elf','    :')
    Path('memory-link.sh').write_text(s)
    sp.run(['bash','memory-link.sh'],check=True)
    sp.run(['bash','build-relay.sh'],cwd='relay',check=True)
    Path('memory-pack.sh').write_text(Path('server-pack.sh').read_text().replace('combined-test','memory-test').replace('full/server.elf','full/memory.elf'))
    sp.run(['bash','memory-pack.sh'],check=True)
    Path('memory-boot.py').write_text(Path('server-combined.py').read_text().replace('combined-test','memory-test').replace('        check_services()', '        check_services()\n        time.sleep(11)\n        check_services()'))
    sp.run(['python3','-u','memory-boot.py','session','udp','admin','plugins'],check=True)
finally:
    for p,data in saved.items():p.write_bytes(data)
