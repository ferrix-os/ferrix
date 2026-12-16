"""Additional bounded service telemetry only for the split private appliance."""
from pathlib import Path
import os
p=Path(os.environ['FX'])/'src/kernel/src/discovery/appliance.rs'
s=p.read_text()
def replace(a,b):
    global s
    assert s.count(a)==1,a
    s=s.replace(a,b)
replace('struct Samples {','''struct Samples {
    extra_peaks: [u64;3],
    extra_starts: [u64;3],''')
replace('impl Samples {','''const EXTRA_BYTES:usize = SAMPLE_BYTES + 8 + 3*6*8;
const _: () = assert!(EXTRA_BYTES==424);
impl Samples {
    fn attached(&mut self, i:usize) {
        self.extra_starts[i]=self.extra_starts[i].saturating_add(1);
        self.extra_peaks[i]=0;
    }''')
replace('        starts: [u64; 3],','''        starts: [u64; 3],
        extra: Option<[Option<(&Service,Option<&job::Job>)>;3]>,''')
replace('        if now < self.sample_at {','''        let mut current=[0u64;3];
        if let Some(rows)=extra {
            for (i,row) in rows.iter().enumerate(){
                if let Some((service,_))=row {
                    current[i]=service.process.core().own_space().resident().total();
                    self.extra_peaks[i]=self.extra_peaks[i].max(current[i]);
                }
            }
        }
        if now < self.sample_at {''')
replace('fallible::try_with_capacity(SAMPLE_BYTES)','fallible::try_with_capacity(if extra.is_some(){EXTRA_BYTES}else{SAMPLE_BYTES})')
needle='        sample.extend_from_slice(&logger.serial_drops.to_le_bytes());'
replace(needle,needle+'''
        if let Some(rows)=extra {
            // NOALLOC: reserved EXTRA_BYTES, 272 + 8 + 3*48 bytes.
            sample.extend_from_slice(b"FX-SVC01");
            for (i,row) in rows.into_iter().enumerate(){
                let (age,cpu)=row.map_or((0,0),|(service,owner)| {
                    let cpu=if let Some(owner)=owner {
                        let (user,system)=owner.cpu_times();
                        user.saturating_add(system)
                    } else {
                        service.thread.task().map_or(0,|t|t.runtime())
                    };
                    (now.saturating_sub(service.at)/1_000_000,cpu)
                });
                for n in [u64::from(row.is_some()),age,cpu,current[i],self.extra_peaks[i],self.extra_starts[i].saturating_sub(1)]{
                    // NOALLOC: six words per service in EXTRA_BYTES.
                    sample.extend_from_slice(&n.to_le_bytes());
                }
            }
        }''')
replace('    let events = Port::new().ok();','''    if split {
        samples.extra_starts=[u64::from(app.is_some()),u64::from(counter.is_some()),u64::from(volume.is_some())];
    }
    let events = Port::new().ok();''')
replace('            reattach=false;','''            if app.is_some(){samples.attached(0);}
            if counter.is_some(){samples.attached(1);}
            reattach=false;''')
replace('            samples.update(now, &services, starts, &mut logger, &status);','''            let extra=split.then(||[
                app.as_ref().map(|a|(&a.service,Some(a._owner.as_ref()))),
                counter.as_ref().map(|a|(&a.service,Some(a._owner.as_ref()))),
                volume.as_ref().map(|v|(&v.driver,None)),
            ]);
            samples.update(now, &services, starts, extra, &mut logger, &status);''')
p.write_text(s)
