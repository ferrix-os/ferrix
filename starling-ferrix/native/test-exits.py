"""Inject a single child exit into a test-only kernel, selected by a test initrd."""
from pathlib import Path
import os
p=Path(os.environ['FX'])/'src/kernel/src/discovery/appliance.rs'
s=p.read_text()
where='    let mut seen_irq = false;'
assert s.count(where)==1
s=s.replace(where,where+'''
    let mut inject_at=crate::timer::now_nanos()+18_000_000_000;
    let fault=mm::with_initrd(|a|ferrix_cpio::file_named(a,b"test-fault").and_then(|b|b.first().copied())).flatten().unwrap_or(0);
''')
where='        let maintenance = now >= check_at;'
assert s.count(where)==1
s=s.replace(where,where+'''
        if split && now>=inject_at {
            inject_at=u64::MAX;
            crate::println!("  TEST-EXIT {}",fault);
            match fault {
                b'w'=> services[1].process.kill(job::KILLED_STATUS),
                b'c'=> counter.as_ref().unwrap().service.process.kill(job::KILLED_STATUS),
                b's'=> app.as_ref().unwrap().service.process.kill(job::KILLED_STATUS),
                b'd'=> volume.as_ref().unwrap().driver.process.kill(job::KILLED_STATUS),
                _=>(),
            };
        }
'''.replace('=> ','=> {').replace('STATUS),','STATUS);},').replace('_=>(),','_=>{},'))
p.write_text(s)
