"""Inject into a disposable kernel only. Abort before any service is published."""
from pathlib import Path
import os
p=Path(os.environ['FX'])/'src/kernel/src/user/vmo.rs'
s=p.read_text()
a=s.index('pub mod demand {')+len('pub mod demand {')
s=s[:a]+'\n'+Path('demand-proof.rs').read_text()+s[a:]
s=s.replace('        Ok(())\n    }\n\n    pub(crate) fn target','        proof(v)\n    }\n\n    pub(crate) fn target')
s=s.replace('        let _ticket = Ticket;', '''        let _ticket = Ticket;
        if i==1 && READS.load(Ordering::Acquire)==0{
            while !JOINED.load(Ordering::Acquire){
                if crate::timer::now_nanos().saturating_sub(start)>2_000_000_000{return Err("no contender");}
                sched::yield_now();
            }
        }''')
s=s.replace('            if crate::timer::now_nanos().saturating_sub(start) > 2_000_000_000 {','            JOINED.store(true,Ordering::Release);\n            if crate::timer::now_nanos().saturating_sub(start) > 2_000_000_000 {')
s=s.replace('let status = read(0x1f7);','let status = if super::TIMEOUT.load(core::sync::atomic::Ordering::Acquire){0x80}else{read(0x1f7)};')
assert 'proof(v)' in s and 'JOINED.store' in s and 'super::TIMEOUT' in s
p.write_text(s)
